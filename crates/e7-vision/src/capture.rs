use e7_core::ports::{Capture as CapturePort, CaptureError};
use image::RgbImage;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureBackend {
    PrintWindow,
    Screen,
    /// 屏幕共享（Windows Graphics Capture）实际产出的帧。
    GraphicsCapture,
}

/// 采集方式选择。两种方式**共存**，互不影响识别与点击逻辑（它们产出的都是
/// 客户区 `RgbImage`）：
///
/// - [`CaptureMode::ScreenShare`]（默认）：常驻 Graphics Capture 会话从 DWM
///   推送帧。目标窗口不在前台、被其他窗口遮挡时也能拿到本窗口画面，并且
///   不激活窗口、不动鼠标，用户在其他窗口的操作不受影响。会话不可用时
///   自动回退到原方式（见 [`WindowCapture::grab`]）。
/// - [`CaptureMode::PrintWindow`]：原有截图方式（`PrintWindow` + 前台
///   `BitBlt` 回退）。老系统、或屏幕共享不支持的目标窗口上使用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaptureMode {
    #[default]
    ScreenShare,
    PrintWindow,
}

impl CaptureMode {
    /// 配置字符串 → 模式。未知值回落到默认（`ScreenShare`），与配置加载时的
    /// 归一化一致；调用方需要严格校验时用 [`CaptureMode::from_name`]。
    pub fn parse(value: &str) -> Self {
        Self::from_name(value).unwrap_or_default()
    }

    pub fn from_name(value: &str) -> Option<Self> {
        match value {
            "screen_share" | "graphics_capture" => Some(Self::ScreenShare),
            "print_window" | "printwindow" => Some(Self::PrintWindow),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ScreenShare => "screen_share",
            Self::PrintWindow => "print_window",
        }
    }

    pub fn from_config(config: &e7_core::config::BotConfig) -> Self {
        if config.capture.is_print_window() {
            Self::PrintWindow
        } else {
            Self::ScreenShare
        }
    }
}

#[derive(Debug)]
pub struct Capture {
    pub image: RgbImage,
    pub backend: CaptureBackend,
}

fn decode_client(
    bgra: &[u8],
    frame_width: u32,
    frame_height: u32,
    offset: (i32, i32),
    client: (u32, u32),
) -> Result<RgbImage, String> {
    let (offset_x, offset_y) = offset;
    if frame_width == 0
        || frame_height == 0
        || client.0 == 0
        || client.1 == 0
        || offset_x < 0
        || offset_y < 0
        || offset_x as u32 >= frame_width
        || offset_y as u32 >= frame_height
        || client.0 > frame_width - offset_x as u32
        || client.1 > frame_height - offset_y as u32
    {
        return Err("client rectangle lies outside captured bitmap".into());
    }
    let pitch = frame_width.checked_mul(4).ok_or("invalid bitmap pitch")?;
    if bgra.len() != pitch as usize * frame_height as usize {
        return Err("bitmap buffer size does not match its dimensions".into());
    }
    let start = offset_y as usize * pitch as usize + offset_x as usize * 4;
    crate::screen_share::bgra_rows_to_rgb(&bgra[start..], client.0, client.1, pitch)
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::mem::size_of;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetWindowDC, HBITMAP, HDC, HGDIOBJ,
        ReleaseDC, SRCCOPY, SelectObject,
    };
    use windows_sys::Win32::Storage::Xps::PrintWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetForegroundWindow, GetSystemMetrics, GetWindowRect, IsIconic, IsWindow,
        IsWindowVisible, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    struct Dc {
        owner: HWND,
        source: HDC,
        memory: HDC,
        bitmap: HBITMAP,
        previous: HGDIOBJ,
    }

    impl Dc {
        /// 创建兼容 DC 与位图。内部封装全部 Win32 不安全调用，
        /// 对外保持安全签名，避免调用方散落 `unsafe`。
        fn new(owner: HWND, width: i32, height: i32) -> Result<Self, String> {
            unsafe {
                let source = GetWindowDC(if owner.is_null() { null_mut() } else { owner });
                if source.is_null() {
                    return Err("GetWindowDC failed".into());
                }
                let memory = CreateCompatibleDC(source);
                let bitmap = CreateCompatibleBitmap(source, width, height);
                if memory.is_null() || bitmap.is_null() {
                    if !memory.is_null() {
                        DeleteDC(memory);
                    }
                    if !bitmap.is_null() {
                        DeleteObject(bitmap);
                    }
                    ReleaseDC(owner, source);
                    return Err("failed to create compatible bitmap".into());
                }
                let previous = SelectObject(memory, bitmap);
                if previous.is_null() || previous as isize == -1 {
                    DeleteObject(bitmap);
                    DeleteDC(memory);
                    ReleaseDC(owner, source);
                    return Err("SelectObject failed".into());
                }
                Ok(Self {
                    owner,
                    source,
                    memory,
                    bitmap,
                    previous,
                })
            }
        }

        fn bits(&mut self, width: i32, height: i32) -> Result<Vec<u8>, String> {
            // GetDIBits 要求位图先从内存 DC 上摘下来，否则可能拿到空数据。
            unsafe {
                SelectObject(self.memory, self.previous);
                self.previous = null_mut();

                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader.biSize =
                    size_of::<windows_sys::Win32::Graphics::Gdi::BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = width;
                // 负高度 = 自上而下的 DIB，省去后续翻转。
                info.bmiHeader.biHeight = -height;
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                info.bmiHeader.biCompression = BI_RGB;

                let mut pixels = vec![0u8; width as usize * height as usize * 4];
                // GetDIBits 返回实际写入的扫描行数（i32）；height 同为 i32，直接比较。
                let copied = GetDIBits(
                    self.source,
                    self.bitmap,
                    0,
                    height as u32,
                    pixels.as_mut_ptr().cast(),
                    &mut info,
                    DIB_RGB_COLORS,
                );
                if copied != height {
                    return Err("GetDIBits failed".into());
                }
                Ok(pixels)
            }
        }
    }

    impl Drop for Dc {
        fn drop(&mut self) {
            unsafe {
                if !self.previous.is_null() && !self.memory.is_null() {
                    SelectObject(self.memory, self.previous);
                }
                if !self.bitmap.is_null() {
                    DeleteObject(self.bitmap);
                }
                if !self.memory.is_null() {
                    DeleteDC(self.memory);
                }
                if !self.source.is_null() {
                    ReleaseDC(self.owner, self.source);
                }
            }
        }
    }

    pub fn capture(handle: u64, allow_screen_fallback: bool) -> Result<Capture, CaptureError> {
        let hwnd = handle as HWND;
        // 所有 Win32 查询集中在单个 unsafe 块内，块外全部是安全代码。
        let (frame, client, origin, foreground) = unsafe {
            if hwnd.is_null() || IsWindow(hwnd) == 0 {
                // 句柄失效：用户可能只是关掉了游戏窗口，属于可恢复状态。
                return Err(CaptureError::WindowUnavailable(
                    "已选择的游戏窗口不存在或不可见，请重新选择窗口。".into(),
                ));
            }
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                // 最小化：等待窗口恢复即可，不应终止整个运行。
                return Err(CaptureError::WindowUnavailable(
                    "游戏窗口已最小化，等待恢复后继续运行。".into(),
                ));
            }
            let mut frame: RECT = std::mem::zeroed();
            let mut client: RECT = std::mem::zeroed();
            let mut origin = POINT { x: 0, y: 0 };
            if GetWindowRect(hwnd, &mut frame) == 0
                || GetClientRect(hwnd, &mut client) == 0
                || ClientToScreen(hwnd, &mut origin) == 0
            {
                return Err(CaptureError::WindowUnavailable(
                    "窗口几何信息读取失败，等待窗口恢复。".into(),
                ));
            }
            (frame, client, origin, GetForegroundWindow())
        };

        let width = frame.right - frame.left;
        let height = frame.bottom - frame.top;
        let client_width = client.right - client.left;
        let client_height = client.bottom - client.top;
        if width <= 0
            || height <= 0
            || client_width <= 0
            || client_height <= 0
            || width > 16384
            || height > 16384
        {
            return Err(CaptureError::WindowUnavailable(
                "窗口尺寸无效，等待窗口恢复。".into(),
            ));
        }
        let offset = (origin.x - frame.left, origin.y - frame.top);

        let print_result = (|| {
            let mut dc = Dc::new(hwnd, width, height)?;
            // PW_RENDERFULLCONTENT = 2：带 DWM 合成内容的完整渲染，
            // 否则部分窗口（含加速渲染的游戏）会截到空白。
            if unsafe { PrintWindow(hwnd, dc.memory, 2) } == 0 {
                return Err("PrintWindow failed".into());
            }
            let pixels = dc.bits(width, height)?;
            decode_client(
                &pixels,
                width as u32,
                height as u32,
                offset,
                (client_width as u32, client_height as u32),
            )
        })();

        if let Ok(image) = print_result {
            return Ok(Capture {
                image,
                backend: CaptureBackend::PrintWindow,
            });
        }
        let error = print_result.unwrap_err();
        if !allow_screen_fallback {
            return Err(CaptureError::WindowUnavailable(error));
        }

        // 屏幕回退：只允许截取「前台且完整可见」的窗口，
        // 否则截到的会是遮挡它的其他窗口内容，导致误识别。
        let (vx, vy, vw, vh) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        if foreground != hwnd
            || origin.x < vx
            || origin.y < vy
            || origin.x.saturating_add(client_width) > vx.saturating_add(vw)
            || origin.y.saturating_add(client_height) > vy.saturating_add(vh)
        {
            return Err(CaptureError::WindowUnavailable(format!(
                "{error}; screen fallback requires an onscreen foreground window"
            )));
        }

        let mut dc = Dc::new(null_mut(), client_width, client_height)
            .map_err(CaptureError::WindowUnavailable)?;
        if unsafe {
            BitBlt(
                dc.memory,
                0,
                0,
                client_width,
                client_height,
                dc.source,
                origin.x,
                origin.y,
                SRCCOPY,
            )
        } == 0
        {
            return Err(CaptureError::WindowUnavailable(
                "屏幕回退截图失败，等待窗口恢复。".into(),
            ));
        }
        let pixels = dc
            .bits(client_width, client_height)
            .map_err(CaptureError::WindowUnavailable)?;
        let image = decode_client(
            &pixels,
            client_width as u32,
            client_height as u32,
            (0, 0),
            (client_width as u32, client_height as u32),
        )
        .map_err(CaptureError::WindowUnavailable)?;
        Ok(Capture {
            image,
            backend: CaptureBackend::Screen,
        })
    }
}

/// 通过 Win32 抓取指定窗口的画面源。
///
/// 两种采集方式共存（见 [`CaptureMode`]）：`ScreenShare` 用常驻屏幕共享会话，
/// `PrintWindow` 用原截图路径。屏幕共享**会话级失败**（系统/窗口不支持、
/// 首帧超时）时自动回退原方式并在本轮运行内记住，不反复建注定失败的会话；
/// 但瞬时失败（窗口最小化、正在重建等）不会触发回退——那仍是原方式同样会报
/// 的可恢复错误，直接报给上层等待恢复。
///
/// 把「窗口暂时不可用」与「其他错误」区分开：前者交由上层等待窗口恢复，
/// 后者终止运行。
pub struct WindowCapture {
    handle: u64,
    allow_screen_fallback: bool,
    mode: CaptureMode,
    screen_share: Option<crate::screen_share::ScreenShareCapture>,
    screen_share_disabled: bool,
    last_backend: Option<CaptureBackend>,
}

impl WindowCapture {
    /// 默认方式：屏幕共享（不可用时自动回退原截图方式）。
    pub fn new(handle: u64) -> Self {
        Self::with_mode(handle, CaptureMode::ScreenShare)
    }

    pub fn with_mode(handle: u64, mode: CaptureMode) -> Self {
        Self {
            handle,
            allow_screen_fallback: true,
            mode,
            screen_share: None,
            screen_share_disabled: false,
            last_backend: None,
        }
    }

    /// 按 `profile.json` 的 `capture.backend` 选择方式（GUI/CLI 运行入口用）。
    pub fn from_config(config: &e7_core::config::BotConfig, handle: u64) -> Self {
        Self::with_mode(handle, CaptureMode::from_config(config))
    }

    pub fn mode(&self) -> CaptureMode {
        self.mode
    }

    /// 最近一帧的实际后端（诊断/日志用：区分共享帧与回退截图）。
    pub fn backend(&self) -> Option<CaptureBackend> {
        self.last_backend
    }

    fn grab_print_window(&mut self) -> Result<RgbImage, CaptureError> {
        let captured = capture_window(self.handle, self.allow_screen_fallback)?;
        self.last_backend = Some(captured.backend);
        Ok(captured.image)
    }
}

impl CapturePort for WindowCapture {
    fn grab(&mut self) -> Result<RgbImage, CaptureError> {
        self.grab_reusing(&mut None)
    }

    fn grab_reusing(&mut self, previous: &mut Option<RgbImage>) -> Result<RgbImage, CaptureError> {
        if self.mode == CaptureMode::PrintWindow || self.screen_share_disabled {
            return self.grab_print_window();
        }
        let capture = self
            .screen_share
            .get_or_insert_with(|| crate::screen_share::ScreenShareCapture::new(self.handle));
        match capture.grab_reusing(previous) {
            Ok(image) => {
                self.last_backend = Some(CaptureBackend::GraphicsCapture);
                Ok(image)
            }
            Err(error) if capture.is_fatal() => {
                let reason = error.message();
                log::warn!(
                    "[采集] 屏幕共享不可用（{reason}），本轮回退到原截图方式（PrintWindow）"
                );
                eprintln!("[采集] 屏幕共享不可用（{reason}），本轮回退到原截图方式（PrintWindow）");
                self.screen_share_disabled = true;
                self.screen_share = None;
                self.grab_print_window()
            }
            Err(error) => Err(error),
        }
    }
}

/// 原截图方式（`PrintWindow`，失败时在前台窗口上回退屏幕 `BitBlt`）。
/// 保留不变，与屏幕共享方式共存；[`crate::screen_share`] 不可用时经
/// [`capture_window_with_mode`] 回退到这里。
pub fn capture_window(handle: u64, allow_screen_fallback: bool) -> Result<Capture, CaptureError> {
    #[cfg(windows)]
    {
        win32::capture(handle, allow_screen_fallback)
    }
    #[cfg(not(windows))]
    {
        let _ = (handle, allow_screen_fallback);
        Err(CaptureError::Other(
            "window capture is available only on Windows".into(),
        ))
    }
}

/// 按指定方式抓一帧（一次性诊断探针用；运行期请用常驻的 [`WindowCapture`]）。
///
/// `ScreenShare` 在会话级失败时回退原截图方式并把回退结果的后端如实报出来。
pub fn capture_window_with_mode(
    handle: u64,
    mode: CaptureMode,
    allow_screen_fallback: bool,
) -> Result<Capture, CaptureError> {
    match mode {
        CaptureMode::PrintWindow => capture_window(handle, allow_screen_fallback),
        CaptureMode::ScreenShare => {
            let mut capture = crate::screen_share::ScreenShareCapture::new(handle);
            match capture.grab() {
                Ok(image) => Ok(Capture {
                    image,
                    backend: CaptureBackend::GraphicsCapture,
                }),
                Err(error) if capture.is_fatal() => {
                    log::warn!(
                        "[采集] 屏幕共享探针失败（{}），回退到原截图方式",
                        error.message()
                    );
                    eprintln!(
                        "[采集] 屏幕共享探针失败（{}），回退到原截图方式",
                        error.message()
                    );
                    capture_window(handle, allow_screen_fallback)
                }
                Err(error) => Err(error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_bgra_and_crops_client_exactly() {
        let bytes = [
            1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0, 10, 11, 12, 0, 13, 14, 15, 0, 16, 17, 18, 0,
        ];
        let result = decode_client(&bytes, 3, 2, (1, 0), (2, 2)).unwrap();
        assert_eq!(result.dimensions(), (2, 2));
        assert_eq!(result.get_pixel(0, 0).0, [6, 5, 4]);
        assert_eq!(result.get_pixel(1, 1).0, [18, 17, 16]);
    }

    #[test]
    fn capture_mode_parsing_defaults_to_screen_share() {
        assert_eq!(CaptureMode::parse("screen_share"), CaptureMode::ScreenShare);
        assert_eq!(CaptureMode::parse("print_window"), CaptureMode::PrintWindow);
        assert_eq!(CaptureMode::parse("nonsense"), CaptureMode::ScreenShare);
        assert_eq!(CaptureMode::default(), CaptureMode::ScreenShare);
        assert_eq!(CaptureMode::from_name("nonsense"), None);
        let config = e7_core::config::BotConfig::default();
        assert_eq!(CaptureMode::from_config(&config), CaptureMode::ScreenShare);
    }

    #[test]
    fn refuses_invalid_bitmaps() {
        assert!(decode_client(&[0; 23], 3, 2, (0, 0), (3, 2)).is_err());
        assert!(decode_client(&[0; 24], 3, 2, (1, 0), (3, 2)).is_err());
    }
}
