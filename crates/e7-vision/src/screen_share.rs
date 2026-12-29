//! 屏幕共享采集方式：Windows Graphics Capture（`GraphicsCaptureSession`）。
//!
//! 与原有截图方式（`PrintWindow`，见 `capture` 模块）共存，由
//! `CaptureMode` 选择。屏幕共享本质上是系统级的窗口帧流：
//!
//! - **不抢前台、不动鼠标**：会话创建与帧推送都不要求目标窗口成为前台窗口，
//!   也不调用任何激活/Mouse API。用户在其他窗口里打字、点鼠标，完全不受影响；
//! - **被遮挡也能拿到本窗口画面**：帧由 DWM 合成后推送，窗口被别的窗口盖住
//!   时内容不变（与「截屏幕」的 `BitBlt` 回退不同，后者会截到遮挡物）；
//! - **包含硬件加速内容**：走 DWM 合成面而不是 `WM_PRINT`，加速渲染的游戏
//!   窗口不会截到空白帧。
//!
//! 实现是常驻会话：帧通过 `FrameArrived` 事件推送到共享状态，`grab()` 只取
//! 最新的未消费帧。静止时等不到新帧就返回可恢复错误，不重放上一帧。
//! 窗口尺寸变化时在 `grab()` 里重建会话（重建不激活窗口）。
//!
//! 关闭两项会改变像素的东西以与原截图同源：不捕获鼠标光标
//! （`SetIsCursorCaptureEnabled(false)`，`PrintWindow` 也不画光标），以及在
//! 支持的系统上关掉捕获黄边（`SetIsBorderRequired(false)`，仅 Win11 24H2+）。

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use e7_core::ports::CaptureError;
use image::RgbImage;

/// 首帧等待上限：会话刚启动时系统需要一小段时间产出第一帧，超过它基本等于
/// 「这台机器/这个窗口不支持屏幕共享」，交给调用方回退原截图方式。
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_millis(1500);

/// 窗口几何（物理像素）。`offset` 是客户区左上角相对窗口左上角的偏移，
/// 与原截图路径（`window_geometry` in capture）同一含义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowGeometry {
    pub client: (u32, u32),
    pub window: (u32, u32),
    pub offset: (i32, i32),
    /// DWM 可见边框范围（`DWMWA_EXTENDED_FRAME_BOUNDS`）：不含窗口阴影/不可见缩放边。
    /// 屏幕共享帧的尺寸通常等于它（而非整窗矩形），`frame_offset` 是客户区
    /// 左上角在该范围内坐标。读取失败时退回整窗矩形（`window`/`offset`）。
    pub frame: (u32, u32),
    pub frame_offset: (i32, i32),
}

/// 把整窗帧（可能包含窗口边框/标题栏）裁到客户区。
///
/// 屏幕共享帧的尺寸有两种可能（取决于系统版本）：等于客户区，或等于整个
/// 窗口矩形（含非客户区）。两种都处理，与原截图路径的裁剪结果同源；
/// 其余尺寸组合说明坐标系对不上，宁可报错也不能拿错位画面做识别。
fn client_origin((raw_w, raw_h): (u32, u32), geom: &WindowGeometry) -> Result<(u32, u32), String> {
    let (client_w, client_h) = geom.client;
    if (raw_w, raw_h) == geom.client {
        return Ok((0, 0));
    }
    for (expected, offset) in [(geom.window, geom.offset), (geom.frame, geom.frame_offset)] {
        if (raw_w, raw_h) == expected {
            let (ox, oy) = offset;
            if ox < 0 || oy < 0 {
                return Err(format!(
                    "客户区偏移 ({ox},{oy}) 不在窗口内（帧 {raw_w}x{raw_h}，客户区 {client_w}x{client_h}）"
                ));
            }
            let (ox, oy) = (ox as u32, oy as u32);
            if ox.checked_add(client_w).is_none_or(|end| end > raw_w)
                || oy.checked_add(client_h).is_none_or(|end| end > raw_h)
            {
                return Err(format!(
                    "帧 {raw_w}x{raw_h} 内放不下客户区 {client_w}x{client_h}（偏移 {ox},{oy}）"
                ));
            }
            return Ok((ox, oy));
        }
    }
    Err(format!(
        "屏幕共享帧尺寸 {raw_w}x{raw_h} 与客户区 {client_w}x{client_h} / 窗口 {:?} / 可见边框 {:?} 都不一致",
        geom.window, geom.frame
    ))
}

#[cfg(test)]
fn crop_to_client(raw: &RgbImage, geom: &WindowGeometry) -> Result<RgbImage, String> {
    let (x, y) = client_origin(raw.dimensions(), geom)?;
    Ok(image::imageops::crop_imm(raw, x, y, geom.client.0, geom.client.1).to_image())
}

/// 把 D3D11 映射出来的 BGRA 行块（含行_pitch_）转成紧凑 RGB 图像。
///
/// `pitch` 是映射后的行步长，可能大于 `width*4`（驱动对齐），不能假设紧凑。
pub(crate) fn bgra_rows_to_rgb(
    bytes: &[u8],
    width: u32,
    height: u32,
    pitch: u32,
) -> Result<RgbImage, String> {
    decode_rows(bytes, width, height, pitch, &mut None)
}

fn bgra_length(width: u32, height: u32, pitch: u32) -> Result<usize, String> {
    if width == 0 || height == 0 {
        return Err("帧尺寸为空".into());
    }
    width
        .checked_mul(4)
        .filter(|&n| n <= pitch)
        .and_then(|row| {
            (pitch as usize)
                .checked_mul(height as usize - 1)?
                .checked_add(row as usize)
        })
        .filter(|&size| size <= isize::MAX as usize)
        .ok_or_else(|| "帧缓冲长度与尺寸/行步长不一致".into())
}

fn decode_rows(
    bytes: &[u8],
    width: u32,
    height: u32,
    pitch: u32,
    previous: &mut Option<RgbImage>,
) -> Result<RgbImage, String> {
    if bytes.len() < bgra_length(width, height, pitch)? {
        return Err("帧缓冲长度与尺寸/行步长不一致".into());
    }
    let pitch = pitch as usize;
    let row_bytes = width as usize * 4;
    let mut rgb = previous
        .take()
        .filter(|img| {
            img.dimensions() == (width, height)
                && img.as_raw().len() == width as usize * height as usize * 3
        })
        .unwrap_or_else(|| RgbImage::new(width, height));
    for (source, target) in bytes
        .chunks(pitch)
        .zip(rgb.chunks_exact_mut(width as usize * 3))
    {
        for (pixel, output) in source[..row_bytes]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(target.as_chunks_mut::<3>().0)
        {
            *output = [pixel[2], pixel[1], pixel[0]];
        }
    }
    Ok(rgb)
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::ffi::c_void;

    use windows::Foundation::TypedEventHandler as FoundationTypedEventHandler;
    use windows::Graphics::Capture::{
        Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
        GraphicsCaptureSession,
    };
    use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
    use windows::Graphics::DirectX::DirectXPixelFormat;
    use windows::Win32::Foundation::{HMODULE, HWND};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
        D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    };
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::Win32::System::WinRT::Direct3D11::{
        CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
    };
    use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    use windows::core::{Error as WinError, HRESULT, IInspectable, Interface, Ref};

    #[derive(Default)]
    struct Latest {
        pending: Option<(Instant, Direct3D11CaptureFrame)>,
        error: Option<String>,
    }

    struct Shared {
        latest: Mutex<Latest>,
        ready: Condvar,
    }

    struct Session {
        // 字段名带 `_` 的是「必须活着捕获会话才活着」的 COM 对象：
        // 顺序即释放顺序，drop 时先关会话、再回收帧池、最后放捕获项。
        _session: GraphicsCaptureSession,
        _pool: Direct3D11CaptureFramePool,
        _item: GraphicsCaptureItem,
        shared: Arc<Shared>,
        // GPU 回读只发生在取图线程。回调仅传送帧句柄。
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        staging: Option<(u32, u32, ID3D11Texture2D)>,
        starved_since: Option<Instant>,
        received_frame: bool,
        client_size: (u32, u32),
        // 必须在上一组 COM 资源都释放之后再清理。
        _winrt: WinrtGuard,
    }

    impl Drop for Session {
        fn drop(&mut self) {
            let _ = self._session.Close();
            let pending = self
                .shared
                .latest
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pending
                .take();
            if let Some((_, frame)) = pending {
                let _ = frame.Close();
            }
            let _ = self._pool.Close();
        }
    }

    fn err_text(context: &str, error: &WinError) -> String {
        format!("{context}: {error}")
    }

    /// 初始化当前线程的 WinRT（MTA）。线程已被别的 apartment 占用时
    /// （`RPC_E_CHANGED_MODE`）不是失败——自由线程帧池不依赖 apartment。
    struct WinrtGuard(Option<std::thread::ThreadId>);
    impl Drop for WinrtGuard {
        fn drop(&mut self) {
            // 采集源可跨线程移动，不能在别的线程上递减初始化计数。
            if self.0 == Some(std::thread::current().id()) {
                unsafe { RoUninitialize() };
            }
        }
    }

    fn ensure_winrt() -> Result<WinrtGuard, String> {
        const RPC_E_CHANGED_MODE: HRESULT = HRESULT(0x8001_0106u32 as i32);
        match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            Ok(()) => Ok(WinrtGuard(Some(std::thread::current().id()))),
            Err(error) if error.code() == RPC_E_CHANGED_MODE => Ok(WinrtGuard(None)),
            Err(error) => Err(format!("RoInitialize 失败（屏幕共享不可用）: {error}")),
        }
    }

    fn create_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
        // BGRA_SUPPORT 是帧池的要求（捕获帧是 B8G8R8A8）；硬件设备失败（虚拟机/远程桌面）
        // 时退 WARP 软件设备，像素通路完全一样，只是慢一点。
        let mut last_error = String::new();
        for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            let result = unsafe {
                D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            };
            if let (Ok(_), Some(device), Some(context)) = (&result, device, context) {
                return Ok((device, context));
            }
            if let Err(error) = &result {
                last_error = format!("driver={driver:?}: {error}");
            }
        }
        Err(format!(
            "D3D11CreateDevice 失败（硬件与 WARP 均不可用），屏幕共享不可用: {last_error}"
        ))
    }

    fn frame_to_image(
        session: &mut Session,
        previous: &mut Option<RgbImage>,
        frame: &windows::Graphics::Capture::Direct3D11CaptureFrame,
        geometry: &WindowGeometry,
        preview: Option<(u32, u32)>,
    ) -> Result<RgbImage, String> {
        let surface = frame
            .Surface()
            .map_err(|e| err_text("读取捕获帧表面失败", &e))?;
        let access = surface
            .cast::<IDirect3DDxgiInterfaceAccess>()
            .map_err(|e| err_text("捕获帧转 DXGI 接口失败", &e))?;
        let texture: ID3D11Texture2D = unsafe {
            access
                .GetInterface()
                .map_err(|e| err_text("捕获帧取纹理失败", &e))?
        };
        let mut desc: D3D11_TEXTURE2D_DESC = unsafe { std::mem::zeroed() };
        unsafe { texture.GetDesc(&mut desc) };
        let (width, height) = (desc.Width, desc.Height);
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return Err(format!("捕获帧尺寸无效: {width}x{height}"));
        }

        // GPU 只复制客户区。直接按映射行距读取，避免转换后再次裁剪/克隆整帧。
        let (x, y) = client_origin((width, height), geometry)?;
        let (width, height) = geometry.client;
        let area = windows::Win32::Graphics::Direct3D11::D3D11_BOX {
            left: x,
            top: y,
            front: 0,
            right: x + width,
            bottom: y + height,
            back: 1,
        };
        let staging = {
            let slot = &mut session.staging;
            let reuse = slot
                .as_ref()
                .is_some_and(|(w, h, _)| *w == width && *h == height);
            if !reuse {
                let mut staging_desc = desc;
                staging_desc.Width = width;
                staging_desc.Height = height;
                staging_desc.Usage = D3D11_USAGE_STAGING;
                staging_desc.BindFlags = 0;
                staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                staging_desc.MiscFlags = 0;
                staging_desc.MipLevels = 1;
                staging_desc.ArraySize = 1;
                let mut created: Option<ID3D11Texture2D> = None;
                unsafe {
                    session
                        .device
                        .CreateTexture2D(&staging_desc, None, Some(&mut created))
                }
                .map_err(|e| err_text("创建回读纹理失败", &e))?;
                let created = created.ok_or_else(|| "创建回读纹理返回空".to_string())?;
                *slot = Some((width, height, created));
            }
            &slot.as_ref().unwrap().2
        };

        unsafe {
            session
                .context
                .CopySubresourceRegion(staging, 0, 0, 0, 0, &texture, 0, Some(&area));
            let mut mapped: D3D11_MAPPED_SUBRESOURCE = std::mem::zeroed();
            let map_result = session
                .context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped));
            if let Err(error) = map_result {
                return Err(err_text("映射捕获帧失败", &error));
            }
            struct UnmapGuard<'a> {
                context: &'a ID3D11DeviceContext,
                staging: &'a ID3D11Texture2D,
            }
            impl Drop for UnmapGuard<'_> {
                fn drop(&mut self) {
                    unsafe {
                        self.context.Unmap(self.staging, 0);
                    }
                }
            }
            let _unmap = UnmapGuard {
                context: &session.context,
                staging,
            };
            if mapped.pData.is_null() {
                return Err("映射捕获帧返回空指针".into());
            }
            let pitch = mapped.RowPitch as usize;
            // 只借用最后一行实际存在的像素，不假设结尾也有 pitch 对齐填充。
            let total_bytes = bgra_length(width, height, mapped.RowPitch)?;
            let slice = std::slice::from_raw_parts(mapped.pData as *const u8, total_bytes);
            if let Some((w, h)) = preview {
                // 预览不参与决策，跳过全尺寸 RGB 分配和格式转换。
                if w == 0 || h == 0 || w > width || h > height || pitch < width as usize * 4 {
                    Err("预览尺寸与客户区不符".into())
                } else {
                    Ok(RgbImage::from_fn(w, h, |x, y| {
                        let offset =
                            (y * height / h) as usize * pitch + (x * width / w) as usize * 4;
                        image::Rgb([slice[offset + 2], slice[offset + 1], slice[offset]])
                    }))
                }
            } else {
                decode_rows(slice, width, height, mapped.RowPitch, previous)
            }
        }
    }

    fn create_session(handle: u64, client_size: (u32, u32)) -> Result<Session, String> {
        let winrt = ensure_winrt()?;
        match GraphicsCaptureSession::IsSupported() {
            Ok(true) => {}
            Ok(false) => return Err("当前系统不支持屏幕共享捕获（Graphics Capture）".into()),
            Err(error) => return Err(err_text("查询屏幕共享支持失败", &error)),
        }

        // 先建捕获项、再建 D3D 设备：项创建不依赖设备，拆开后报错位置也更清楚。
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| err_text("创建捕获项工厂失败", &e))?;
        let item: GraphicsCaptureItem = unsafe {
            interop
                .CreateForWindow(HWND(handle as *mut c_void))
                .map_err(|e| format!("创建屏幕共享捕获项失败（hwnd=0x{handle:x}）: {e}"))?
        };

        let (device, context) = create_d3d11_device()?;
        let dxgi_device = device
            .cast::<IDXGIDevice>()
            .map_err(|e| err_text("D3D11 设备转 DXGI 失败", &e))?;
        let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }
            .map_err(|e| err_text("创建 Direct3D 设备失败", &e))?;
        let direct3d_device = inspectable
            .cast::<IDirect3DDevice>()
            .map_err(|e| err_text("转换 Direct3D 设备失败", &e))?;
        let size = item
            .Size()
            .map_err(|e| err_text("读取捕获项尺寸失败", &e))?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(format!("捕获项尺寸无效: {}x{}", size.Width, size.Height));
        }

        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &direct3d_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .or_else(|_| {
            Direct3D11CaptureFramePool::Create(
                &direct3d_device,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                size,
            )
        })
        .map_err(|e| err_text("创建帧池失败", &e))?;

        let shared = Arc::new(Shared {
            latest: Mutex::new(Latest::default()),
            ready: Condvar::new(),
        });

        let handler_shared = Arc::clone(&shared);
        let handler = FoundationTypedEventHandler::new(
            move |pool: Ref<'_, Direct3D11CaptureFramePool>, _args: Ref<'_, IInspectable>| {
                let Some(pool) = pool.as_ref() else {
                    return Ok(());
                };
                let mut latest = handler_shared
                    .latest
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let Ok(mut newest) = pool.TryGetNextFrame() else {
                    return Ok(());
                };
                // 两个缓冲中最多留一个待取帧，取图线程按需回读。
                if let Ok(next) = pool.TryGetNextFrame() {
                    let _ = newest.Close();
                    newest = next;
                }
                let previous = latest.pending.replace((Instant::now(), newest));
                drop(latest);
                if let Some((_, previous)) = previous {
                    let _ = previous.Close();
                }
                handler_shared.ready.notify_all();
                Ok(())
            },
        );
        pool.FrameArrived(&handler)
            .map_err(|e| err_text("注册帧到达回调失败", &e))?;

        let closed_shared = Arc::clone(&shared);
        let closed_handler = FoundationTypedEventHandler::new(
            move |_item: Ref<'_, GraphicsCaptureItem>, _args: Ref<'_, IInspectable>| {
                let mut latest = closed_shared
                    .latest
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if latest.error.is_none() {
                    latest.error = Some("目标窗口已关闭，屏幕共享会话结束".into());
                }
                closed_shared.ready.notify_all();
                Ok(())
            },
        );
        let _ = item.Closed(&closed_handler);

        let session = pool
            .CreateCaptureSession(&item)
            .map_err(|e| err_text("创建捕获会话失败", &e))?;
        // 与原截图路径同源：不画鼠标光标；支持的系统上不要黄色捕获边框打扰用户。
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session
            .StartCapture()
            .map_err(|e| err_text("启动屏幕共享失败", &e))?;

        Ok(Session {
            _winrt: winrt,
            starved_since: None,
            received_frame: false,
            _session: session,
            _pool: pool,
            _item: item,
            shared,
            device,
            context,
            staging: None,
            client_size,
        })
    }

    /// 与截图路径相同的窗口几何/可用性判定（失效、最小化均为可恢复错误）。
    ///
    /// 最小化单独判的原因：最小化窗口没有新帧推送，缓存帧会冒充现时画面；
    /// 与原路径一致，这里直接报「等待恢复」。
    fn window_geometry(handle: u64) -> Result<WindowGeometry, CaptureError> {
        use windows_sys::Win32::Foundation::{POINT, RECT};
        use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetClientRect, GetWindowRect, IsIconic, IsWindow, IsWindowVisible,
        };
        let hwnd = handle as windows_sys::Win32::Foundation::HWND;
        unsafe {
            if hwnd.is_null() || IsWindow(hwnd) == 0 {
                return Err(CaptureError::WindowUnavailable(
                    "已选择的游戏窗口不存在或不可见，请重新选择窗口。".into(),
                ));
            }
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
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
            let (client_w, client_h) = (client.right - client.left, client.bottom - client.top);
            let (win_w, win_h) = (frame.right - frame.left, frame.bottom - frame.top);
            if client_w <= 0
                || client_h <= 0
                || win_w <= 0
                || win_h <= 0
                || win_w > 16384
                || win_h > 16384
            {
                return Err(CaptureError::WindowUnavailable(
                    "窗口尺寸无效，等待窗口恢复。".into(),
                ));
            }
            // 可见边框范围：屏幕共享帧通常按这个范围生成（不含透明阴影边）。
            // 读不到就退回整窗矩形，裁剪逻辑两种尺寸都支持。
            use windows_sys::Win32::Graphics::Dwm::{
                DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
            };
            let mut ext: RECT = std::mem::zeroed();
            let (frame_size, frame_offset) = if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                &mut ext as *mut RECT as *mut std::ffi::c_void,
                std::mem::size_of::<RECT>() as u32,
            ) == 0
                && ext.right > ext.left
                && ext.bottom > ext.top
            {
                (
                    ((ext.right - ext.left) as u32, (ext.bottom - ext.top) as u32),
                    (origin.x - ext.left, origin.y - ext.top),
                )
            } else {
                (
                    (win_w as u32, win_h as u32),
                    (origin.x - frame.left, origin.y - frame.top),
                )
            };
            Ok(WindowGeometry {
                client: (client_w as u32, client_h as u32),
                window: (win_w as u32, win_h as u32),
                offset: (origin.x - frame.left, origin.y - frame.top),
                frame: frame_size,
                frame_offset,
            })
        }
    }

    /// 屏幕共享采集源：常驻一个捕获会话，反复 `grab()` 取最新帧。
    pub struct ScreenShareCapture {
        handle: u64,
        session: Option<Session>,
        /// 会话级致命错误（创建失败 / 首帧超时）：置位后调用方回退原截图方式，
        /// 本轮运行内不再反复尝试创建注定失败的会话。
        fatal: Option<String>,
    }

    impl ScreenShareCapture {
        pub fn new(handle: u64) -> Self {
            Self {
                handle,
                session: None,
                fatal: None,
            }
        }

        pub fn is_fatal(&self) -> bool {
            self.fatal.is_some()
        }

        pub fn grab(&mut self) -> Result<RgbImage, CaptureError> {
            self.grab_reusing(&mut None)
        }

        pub fn grab_reusing(
            &mut self,
            previous: &mut Option<RgbImage>,
        ) -> Result<RgbImage, CaptureError> {
            self.read_frame(None, previous)
        }

        pub fn preview(&mut self, size: (u32, u32)) -> Result<RgbImage, CaptureError> {
            self.read_frame(Some(size), &mut None)
        }

        fn read_frame(
            &mut self,
            preview: Option<(u32, u32)>,
            previous: &mut Option<RgbImage>,
        ) -> Result<RgbImage, CaptureError> {
            // 几何查询（客户区/边框）与捕获帧必须同为物理像素：进程声明过
            // PMv2 时这里是无操作（系统返回已声明），没声明时在这里补上，
            // 避免逻辑/物理坐标混算出负偏移这类难查的错位。
            static DPI_ONCE: std::sync::Once = std::sync::Once::new();
            DPI_ONCE.call_once(|| {
                let _ = crate::windows::enable_per_monitor_dpi();
            });
            let geometry = window_geometry(self.handle)?;
            let needs_session = match &self.session {
                Some(session) => session.client_size != geometry.client,
                None => true,
            };
            if needs_session {
                // 重建/新建会话。此调用只触到目标窗口的捕获项，不激活、不前台化，
                // 用户当前在任何其他窗口的操作都不受影响。
                match create_session(self.handle, geometry.client) {
                    Ok(session) => {
                        self.session = Some(session);
                        self.fatal = None;
                    }
                    Err(error) => {
                        self.fatal = Some(error.clone());
                        return Err(CaptureError::WindowUnavailable(error));
                    }
                }
            }

            let session = self.session.as_mut().expect("session just created");
            let raw = match wait_latest_frame(session, &geometry, preview, previous) {
                Ok(Some(raw)) => raw,
                // 静止窗口可能不推帧，保留会话供下次重试。
                Ok(None) => {
                    return Err(CaptureError::WindowUnavailable(
                        "屏幕共享暂未收到新帧".into(),
                    ));
                }
                Err(error) => {
                    // 丢弃旧会话，使下一次读帧能够干净重建（例如窗口缩放竞态或会话关闭后），
                    // 避免单次瞬态错误把屏幕共享永久锁死在 fatal 状态。
                    self.session = None;
                    if !matches!(error, CaptureError::WindowUnavailable(_)) {
                        self.fatal = Some(error.message().to_string());
                    }
                    return Err(error);
                }
            };
            Ok(raw)
        }
    }

    fn wait_latest_frame(
        session: &mut Session,
        geometry: &WindowGeometry,
        preview: Option<(u32, u32)>,
        previous: &mut Option<RgbImage>,
    ) -> Result<Option<RgbImage>, CaptureError> {
        const NEXT_FRAME_TIMEOUT: Duration = Duration::from_millis(100);
        let deadline = Instant::now()
            + if session.received_frame {
                NEXT_FRAME_TIMEOUT
            } else {
                FIRST_FRAME_TIMEOUT
            };
        let mut latest = session.shared.latest.lock().unwrap();
        loop {
            if let Some(error) = &latest.error {
                return Err(CaptureError::WindowUnavailable(error.clone()));
            }
            if let Some((received, frame)) = latest.pending.take() {
                drop(latest);
                // 长等待期间最后一张未读帧也可能已经过期，不能当作当前画面。
                if received.elapsed() > Duration::from_millis(250) {
                    let _ = frame.Close();
                    latest = session.shared.latest.lock().unwrap();
                    continue;
                }
                let result = frame_to_image(session, previous, &frame, geometry, preview);
                let _ = frame.Close();
                let image = result.map_err(CaptureError::Other)?;
                session.starved_since = None;
                session.received_frame = true;
                return Ok(Some(image));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                if session.received_frame {
                    // 从实际请求新帧开始计时，暂停和纯计时等待不算断流。
                    if session
                        .starved_since
                        .get_or_insert_with(Instant::now)
                        .elapsed()
                        >= FIRST_FRAME_TIMEOUT
                    {
                        return Err(CaptureError::WindowUnavailable("屏幕共享持续无新帧".into()));
                    }
                    return Ok(None);
                }
                // 首帧超时交由外层回退，避免循环创建 D3D 设备和帧池。
                return Err(CaptureError::Other(format!(
                    "屏幕共享在 {}ms 内未收到首帧（该窗口/系统可能不支持捕获）",
                    FIRST_FRAME_TIMEOUT.as_millis()
                )));
            }
            let (guard, _) = session
                .shared
                .ready
                .wait_timeout(latest, remaining)
                .unwrap();
            latest = guard;
        }
    }
}

#[cfg(windows)]
pub use win32::ScreenShareCapture;

#[cfg(not(windows))]
pub struct ScreenShareCapture;

#[cfg(not(windows))]
impl ScreenShareCapture {
    pub fn grab_reusing(
        &mut self,
        _previous: &mut Option<RgbImage>,
    ) -> Result<RgbImage, CaptureError> {
        self.grab()
    }
    pub fn preview(&mut self, _size: (u32, u32)) -> Result<RgbImage, CaptureError> {
        self.grab()
    }
    pub fn new(_handle: u64) -> Self {
        Self
    }

    pub fn is_fatal(&self) -> bool {
        true
    }

    pub fn grab(&mut self) -> Result<RgbImage, CaptureError> {
        Err(CaptureError::Other(
            "screen share capture is available only on Windows".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn bgra_rows_skip_pitch_padding_and_swap_channels() {
        // 宽 2、高 2、pitch=12（每行尾有 4 字节填充垃圾）。
        let px = |b: u8, g: u8, r: u8| [b, g, r, 255];
        let mut bytes = Vec::new();
        bytes.extend(px(1, 2, 3));
        bytes.extend(px(4, 5, 6));
        bytes.extend([99, 99, 99, 99]);
        bytes.extend(px(7, 8, 9));
        bytes.extend(px(10, 11, 12));
        bytes.extend([88, 88, 88, 88]);
        let image = bgra_rows_to_rgb(&bytes, 2, 2, 12).unwrap();
        assert_eq!(bgra_rows_to_rgb(&bytes[..20], 2, 2, 12).unwrap(), image);
        assert!(bgra_rows_to_rgb(&bytes[..19], 2, 2, 12).is_err());
        assert_eq!(image.get_pixel(0, 0).0, [3, 2, 1]);
        assert_eq!(image.get_pixel(1, 0).0, [6, 5, 4]);
        assert_eq!(image.get_pixel(1, 1).0, [12, 11, 10]);
        assert!(bgra_rows_to_rgb(&bytes, 2, 2, 4).is_err());
    }

    #[test]
    fn pitch_truncation_never_mutates_the_previous_frame() {
        assert!(bgra_length(u32::MAX, 1, 4).is_err());
        assert!(bgra_length(1, u32::MAX, u32::MAX).is_err());
        let mut seed = 0xdafa_35b3u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for case in 0..10_000 {
            let (w, h) = (1 + next() % 22, 1 + next() % 17);
            let pitch = w * 4 + next() % 31;
            let n = (pitch * (h - 1) + w * 4) as usize;
            let bytes: Vec<_> = (0..n).map(|_| next() as u8).collect();
            let mut previous = Some(RgbImage::new(w, h));
            let ptr = previous.as_ref().unwrap().as_ptr();
            assert!(decode_rows(&bytes[..n - 1], w, h, pitch, &mut previous).is_err());
            assert!(previous.as_ref().unwrap().as_raw().iter().all(|&v| v == 0));
            let image = decode_rows(&bytes, w, h, pitch, &mut previous).unwrap();
            assert_eq!(ptr, image.as_ptr());
            for (x, y, pixel) in image.enumerate_pixels() {
                let i = (y * pitch + x * 4) as usize;
                assert_eq!(
                    pixel.0,
                    [bytes[i + 2], bytes[i + 1], bytes[i]],
                    "seed=0xdafa35b3 case={case}"
                );
            }
        }
    }

    #[test]
    fn crop_handles_client_sized_and_window_sized_frames() {
        let geom = WindowGeometry {
            client: (2, 2),
            window: (4, 3),
            offset: (1, 1),
            frame: (3, 3),
            frame_offset: (0, 1),
        };
        let frame = RgbImage::from_pixel(4, 3, Rgb([9, 9, 9]));
        let cropped = crop_to_client(&frame, &geom).unwrap();
        assert_eq!(cropped.dimensions(), (2, 2));

        let client_frame = RgbImage::from_pixel(2, 2, Rgb([1, 1, 1]));
        assert_eq!(
            crop_to_client(&client_frame, &geom).unwrap().dimensions(),
            (2, 2)
        );

        // 可见边框尺寸（1972x1186 那种帧）同样要能裁：偏移在边框范围内。
        let ext_frame = RgbImage::from_pixel(3, 3, Rgb([2, 2, 2]));
        assert_eq!(
            crop_to_client(&ext_frame, &geom).unwrap().dimensions(),
            (2, 2)
        );

        let odd = RgbImage::from_pixel(5, 5, Rgb([0, 0, 0]));
        assert!(crop_to_client(&odd, &geom).is_err());
    }
}
