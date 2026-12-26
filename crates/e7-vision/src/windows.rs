use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    Stove,
    Emulator,
    Other,
}

impl ClientKind {
    fn from_path(path: &str) -> Self {
        let path = path.replace('/', "\\").to_ascii_lowercase();
        if path.ends_with(r"\games\epicseven\epicseven.exe") {
            return Self::Stove;
        }
        match path.rsplit('\\').next().unwrap_or_default() {
            "dnplayer.exe"
            | "ldplayer.exe"
            | "mumuplayer.exe"
            | "mumuplayerglobal.exe"
            | "nemuplayer.exe"
            | "mumunxmain.exe"
            | "hd-player.exe"
            | "nox.exe"
            | "memu.exe" => Self::Emulator,
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Stove => "STOVE · ",
            Self::Emulator => "模拟器 · ",
            Self::Other => "",
        }
    }
}

#[cfg(windows)]
fn classify_process(pid: u32) -> ClientKind {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return ClientKind::Other;
    }
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(process) };
    if ok == 0 {
        return ClientKind::Other;
    }
    ClientKind::from_path(&String::from_utf16_lossy(&path[..len as usize]))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowInfo {
    pub client: ClientKind,
    pub handle: u64,
    pub pid: u32,
    pub class_name: String,
    pub title: String,
    pub client_width: u32,
    pub client_height: u32,
    pub dpi: u32,
}

pub fn unique_stove(windows: &[WindowInfo]) -> Option<&WindowInfo> {
    let mut matches = windows.iter().filter(|window| {
        window.client == ClientKind::Stove
            && window.client_width >= 640
            && window.client_height >= 360
            && window.client_width > window.client_height
    });
    let game = matches.next()?;
    matches.next().is_none().then_some(game)
}

impl WindowInfo {
    pub fn display_title(&self) -> String {
        format!(
            "{}{} [{}×{}]",
            self.client.label(),
            self.title,
            self.client_width,
            self.client_height
        )
    }
}

/// 只检查进程权限差异，不向窗口发送探测消息。权限相容也不能保证游戏接收输入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputAccess {
    Compatible,
    ElevationRequired,
    Unknown,
}

pub const ELEVATION_HINT: &str =
    "游戏窗口权限高于助手，Windows 会拦截输入。请以管理员身份重启助手，或用普通权限启动游戏。";

impl InputAccess {
    pub fn for_process(pid: u32) -> Self {
        Self::compare(integrity_level(std::process::id()), integrity_level(pid))
    }

    fn compare(own: Option<u32>, target: Option<u32>) -> Self {
        match (own, target) {
            (Some(own), Some(target)) if own < target => Self::ElevationRequired,
            (Some(_), Some(_)) => Self::Compatible,
            _ => Self::Unknown,
        }
    }
}

#[cfg(windows)]
fn integrity_level(pid: u32) -> Option<u32> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, IsValidSid,
        SECURITY_MAX_SID_SIZE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
    };
    // TokenIntegrityLevel 将 SID 写在标签后面。用结构体保证首地址满足指针对齐要求。
    #[repr(C)]
    struct LabelBuffer {
        label: TOKEN_MANDATORY_LABEL,
        sid: [u8; SECURITY_MAX_SID_SIZE as usize],
    }
    use windows_sys::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    // 仅请求查询权限。受保护的进程可能拒绝查询，不能据此推断需要管理员权限。
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut token = std::ptr::null_mut();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token);
        CloseHandle(process);
        if opened == 0 {
            return None;
        }
        let mut buffer: LabelBuffer = std::mem::zeroed();
        let mut returned = 0;
        let ok = GetTokenInformation(
            token,
            TokenIntegrityLevel,
            (&raw mut buffer).cast(),
            size_of::<LabelBuffer>() as u32,
            &mut returned,
        );
        CloseHandle(token);
        let sid = buffer.label.Label.Sid;
        if ok == 0 || sid.is_null() || IsValidSid(sid) == 0 {
            return None;
        }
        let last = (*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, u32::from(last)))
    }
}

#[cfg(not(windows))]
fn integrity_level(_pid: u32) -> Option<u32> {
    None
}

/// 在任何危险输入前重新读取并比较的窗口身份快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowIdentity {
    pub handle: u64,
    pub pid: u32,
    pub class_name: String,
    pub client_width: u32,
    pub client_height: u32,
    pub dpi: u32,
}

impl WindowIdentity {
    pub fn summary(&self) -> String {
        format!(
            "hwnd={}, pid={}, class={}, client={}x{}, dpi={}",
            self.handle, self.pid, self.class_name, self.client_width, self.client_height, self.dpi
        )
    }
}

/// 声明进程为 Per-Monitor DPI Aware（V2）。
///
/// 不做这一步的后果是**坐标和位图不同源**：DPI 不感知的进程里，
/// `GetClientRect` 返回被系统虚拟化过的逻辑像素，而 `PrintWindow` 截到的位图
/// 尺寸又取决于 DC 的缩放——两者一旦不一致，颜色命中的位置和点击位置
/// 就会整体差一个缩放系数，而且看起来"识别正常、就是点不中"。
///
/// 已经声明过（清单/manifest 或别处调用）时返回 `Ok`：
/// Win32 在这种情况下返回 `ERROR_ACCESS_DENIED`，那不是失败。
#[cfg(windows)]
pub fn enable_per_monitor_dpi() -> Result<(), String> {
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    const ERROR_ACCESS_DENIED: i32 = 5;
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0 {
            return Ok(());
        }
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_ACCESS_DENIED) {
        return Ok(());
    }
    Err(format!("声明 Per-Monitor DPI Aware 失败: {error}"))
}

#[cfg(not(windows))]
pub fn enable_per_monitor_dpi() -> Result<(), String> {
    Ok(())
}

/// 进程当前的 DPI 感知级别（诊断展示用）。
///
/// `per-monitor-v2` 才是我们要的：`GetClientRect` 与截图位图都按物理像素算，
/// 因此不需要再做 DPI 换算。其它取值意味着坐标和像素不同源，
/// 应当在 `doctor` 里直接提示用户。
#[cfg(windows)]
pub fn dpi_awareness() -> &'static str {
    use windows_sys::Win32::UI::HiDpi::{
        AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_SYSTEM_AWARE,
        DPI_AWARENESS_UNAWARE, GetAwarenessFromDpiAwarenessContext, GetThreadDpiAwarenessContext,
    };
    unsafe {
        let context = GetThreadDpiAwarenessContext();
        if AreDpiAwarenessContextsEqual(context, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0 {
            return "per-monitor-v2";
        }
        if AreDpiAwarenessContextsEqual(context, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE) != 0 {
            return "per-monitor";
        }
        match GetAwarenessFromDpiAwarenessContext(context) {
            DPI_AWARENESS_UNAWARE => "unaware",
            DPI_AWARENESS_SYSTEM_AWARE => "system",
            _ => "unknown",
        }
    }
}

#[cfg(not(windows))]
pub fn dpi_awareness() -> &'static str {
    "n/a"
}

#[cfg(windows)]
pub fn list_windows() -> Result<Vec<WindowInfo>, String> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetClientRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };
    use windows_sys::core::BOOL;

    unsafe extern "system" fn collect(hwnd: HWND, parameter: LPARAM) -> BOOL {
        if unsafe { IsWindowVisible(hwnd) } == 0 || unsafe { IsIconic(hwnd) } != 0 {
            return 1;
        }
        let length = unsafe { GetWindowTextLengthW(hwnd) };
        if !(1..=4096).contains(&length) {
            return 1;
        }
        let mut title = vec![0u16; length as usize + 1];
        let copied = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
        if copied <= 0 {
            return 1;
        }
        let mut class_name = vec![0u16; 256];
        let class_len =
            unsafe { GetClassNameW(hwnd, class_name.as_mut_ptr(), class_name.len() as i32) };
        if class_len <= 0 {
            return 1;
        }
        let mut pid = 0u32;
        if unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } == 0 || pid == 0 {
            return 1;
        }
        let mut rect: RECT = unsafe { std::mem::zeroed() };
        if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
            return 1;
        }
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        if width <= 0 || height <= 0 {
            return 1;
        }
        let windows = unsafe { &mut *(parameter as *mut Vec<WindowInfo>) };
        windows.push(WindowInfo {
            client: classify_process(pid),
            handle: hwnd as usize as u64,
            pid,
            class_name: String::from_utf16_lossy(&class_name[..class_len as usize]),
            title: String::from_utf16_lossy(&title[..copied as usize]),
            client_width: width as u32,
            client_height: height as u32,
            dpi: unsafe { GetDpiForWindow(hwnd) }.max(96),
        });
        1
    }

    let mut windows: Vec<WindowInfo> = Vec::new();
    if unsafe {
        EnumWindows(
            Some(collect),
            (&mut windows as *mut Vec<WindowInfo>) as LPARAM,
        )
    } == 0
    {
        return Err("EnumWindows failed".into());
    }
    windows.sort_by_key(|window| window.client);
    Ok(windows)
}

#[cfg(not(windows))]
pub fn list_windows() -> Result<Vec<WindowInfo>, String> {
    Err("window enumeration is available only on Windows".into())
}

#[cfg(windows)]
pub fn window_identity(handle: u64) -> Result<WindowIdentity, String> {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetClientRect, GetWindowThreadProcessId, IsIconic, IsWindow,
    };
    let hwnd = handle as HWND;
    unsafe {
        if IsWindow(hwnd) == 0 {
            return Err(format!("目标窗口句柄无效: {handle}"));
        }
        if IsIconic(hwnd) != 0 {
            return Err("目标窗口已最小化".into());
        }
        let mut pid = 0u32;
        if GetWindowThreadProcessId(hwnd, &mut pid) == 0 || pid == 0 {
            return Err("无法读取目标窗口 PID".into());
        }
        let mut class = [0u16; 256];
        let class_len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        if class_len <= 0 {
            return Err("无法读取目标窗口类名".into());
        }
        let mut rect: RECT = std::mem::zeroed();
        if GetClientRect(hwnd, &mut rect) == 0 || rect.right <= 0 || rect.bottom <= 0 {
            return Err("无法读取目标窗口客户区尺寸".into());
        }
        Ok(WindowIdentity {
            handle,
            pid,
            class_name: String::from_utf16_lossy(&class[..class_len as usize]),
            client_width: rect.right as u32,
            client_height: rect.bottom as u32,
            dpi: GetDpiForWindow(hwnd).max(96),
        })
    }
}

#[cfg(not(windows))]
pub fn window_identity(_handle: u64) -> Result<WindowIdentity, String> {
    Err("window identity is available only on Windows".into())
}

#[cfg(windows)]
pub fn is_foreground(handle: u64) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    unsafe { GetForegroundWindow() as usize as u64 == handle }
}

#[cfg(not(windows))]
pub fn is_foreground(_handle: u64) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_confirmed_elevation_gap_blocks_input() {
        use InputAccess::*;
        for (own, target) in [(0x1000, 0x2000), (0x2000, 0x3000)] {
            assert_eq!(
                InputAccess::compare(Some(own), Some(target)),
                ElevationRequired
            );
            assert_eq!(InputAccess::compare(Some(target), Some(own)), Compatible);
            assert_eq!(InputAccess::compare(Some(target), Some(target)), Compatible);
        }
        assert_eq!(InputAccess::compare(Some(0x2000), None), Unknown);
        assert_eq!(InputAccess::compare(None, Some(0x3000)), Unknown);
    }

    #[cfg(windows)]
    #[test]
    fn current_process_can_query_its_own_elevation() {
        assert_eq!(
            InputAccess::for_process(std::process::id()),
            InputAccess::Compatible
        );
        assert_eq!(InputAccess::for_process(0), InputAccess::Unknown);
    }

    #[test]
    fn only_one_game_client_can_be_selected_automatically() {
        let game = WindowInfo {
            client: ClientKind::from_path(r"D:\stove\Games\EpicSeven\EpicSeven.exe"),
            handle: 7,
            pid: 1,
            title: "Epic Seven".into(),
            class_name: String::new(),
            client_width: 1280,
            client_height: 720,
            dpi: 96,
        };
        let emulator = WindowInfo {
            client: ClientKind::from_path(r"C:\MuMu\MuMuPlayer.exe"),
            handle: 8,
            ..game.clone()
        };
        assert_eq!(emulator.client, ClientKind::Emulator);
        assert_eq!(
            ClientKind::from_path(r"C:\Temp\EpicSeven.exe"),
            ClientKind::Other
        );
        assert!(unique_stove(std::slice::from_ref(&emulator)).is_none());
        assert_eq!(unique_stove(&[emulator, game.clone()]), Some(&game));
        assert!(unique_stove(&[game.clone(), WindowInfo { handle: 9, ..game }]).is_none());
    }
}
