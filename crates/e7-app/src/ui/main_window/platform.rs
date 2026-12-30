use super::*;

/// 当设置了环境变量 `E7_STARTUP_DIAG` 时，把启动自检结果写到该路径。
///
/// GUI 是 windows 子系统程序、没有控制台，遇到「界面能打开但某个能力不可用」
/// 这类问题时没有日志可查会非常难定位（本项目排查 OCR 不可用就吃过这个亏）。
/// 把关键探测结果落到文件里，排查时直接读文件即可。
pub(super) fn write_startup_diagnostics(installed_font: Option<String>) {
    let Ok(path) = std::env::var("E7_STARTUP_DIAG") else {
        return;
    };

    let price_reader = match e7_vision::DialogVerify::embedded() {
        Ok(verify) => {
            let (width, height) = verify.digit_canvas();
            format!("ok（数字模板 {width}x{height}）")
        }
        Err(error) => format!("error: {error}"),
    };

    let report = format!(
        "exe          : {}\ncwd          : {}\n价格识别      : {}\n字体加载      : {}\n",
        std::env::current_exe()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| "<未知>".into()),
        std::env::current_dir()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| "<未知>".into()),
        price_reader,
        installed_font.unwrap_or_else(|| "<未找到系统中文字体>".into()),
    );

    match std::fs::write(&path, report) {
        Ok(()) => log::info!("[UI] 启动自检已写入 {path}"),
        Err(error) => log::warn!("[UI] 写入启动自检失败 {path}: {error}"),
    }
}

/// 显式加载系统中文字体，并把它设为默认 sans-serif 族。
///
/// **为什么必须做**：iced 的字体系统把默认族名硬编码为 `Fira Sans`
/// （见 `iced_graphics::text::font_system()` 里的 `set_sans_serif_family("Fira Sans")`），
/// 而 Windows 默认并不安装 Fira Sans。族名解析不到时，字形回退会落到 iced 内置的
/// `Iced-Icons.ttf` 上——它有拉丁字形、**没有中日韩字形**，于是界面里所有中文
/// 都渲染成豆腐块（□□□），而数字与标点正常。
///
/// 这与渲染后端无关（wgpu / tiny-skia 实测同样如此），必须在启动时主动补字体。
/// 字体从系统目录读取而非编进二进制：中文字体动辄十几 MB，编进去会让 exe 体积翻倍。
///
/// 返回实际使用的字体族名，便于诊断页展示。
/// 把主窗口显示出来。
///
/// iced 0.14 没有「显示窗口」的公开 API（0.13 的 `window::change_visibility` 已被移除），
/// 所以主窗口用 `visible: false` 创建，收到 `Message::RevealMain` 再自己调 `ShowWindow`。
///
/// 为什么要绕这一圈：iced 建完窗口就立刻显示（`iced_winit` 的 open 分支末尾
/// `set_visible(true)`），而 wgpu 首帧要等交换链初始化。空档里 Windows 先画一个只有
/// 标题栏的半透明空壳，一两百毫秒后才刷出内容——就是「启动时整个窗口闪一下」。
/// 抓帧实测：600 ms 时是空壳，660 ms 才有内容，约 60~100 ms。
#[cfg(windows)]
pub(super) fn show_main_window() -> usize {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::Graphics::Gdi::CreateSolidBrush;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GCLP_HBRBACKGROUND, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
        SW_SHOW, SetClassLongPtrW, ShowWindow,
    };

    struct Search {
        found: HWND,
        fallback: HWND,
    }

    unsafe extern "system" fn find_main(hwnd: HWND, lparam: LPARAM) -> i32 {
        let search = unsafe { &mut *(lparam as *mut Search) };
        let mut owner = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut owner) };
        if owner != std::process::id() {
            return 1;
        }
        if unsafe { IsWindowVisible(hwnd) } != 0 {
            return 1;
        }

        let mut buffer = [0u16; 128];
        let len = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
        if len <= 0 {
            return 1;
        }
        if String::from_utf16_lossy(&buffer[..len as usize]) == MAIN_TITLE {
            search.found = hwnd;
            return 0;
        }
        // 标题可能因为编译期文案变化而匹配不上；退而求其次记下第一个候选，
        // 保证窗口不会永远藏着（宁可显示得早一点，也不能让程序看不见）。
        if search.fallback.is_null() {
            search.fallback = hwnd;
        }

        1
    }

    let mut search = Search {
        found: std::ptr::null_mut(),
        fallback: std::ptr::null_mut(),
    };
    unsafe {
        EnumWindows(Some(find_main), (&mut search as *mut Search) as LPARAM);
        let hwnd = if !search.found.is_null() {
            search.found
        } else {
            search.fallback
        };
        if !hwnd.is_null() {
            // 窗口「显示出来」到「第一帧画出来」之间，Windows 用**类背景刷**填客户区，
            // 默认是白色——启动时那一下白闪就是这么来的。把类背景刷换成界面底色，
            // 空档就只是一块和界面同色的区域，看起来像窗口在展开而不是闪。
            // 颜色是 `epic_style::BG`（0x0B0F14）的 COLORREF（0x00BBGGRR）。
            let brush = CreateSolidBrush(0x0014_0F0B);
            if !brush.is_null() {
                SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush as isize);
            }

            ShowWindow(hwnd, SW_SHOW);
        }
        hwnd as usize
    }
}

#[cfg(not(windows))]
pub(super) fn show_main_window() -> usize {
    0
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct WorkArea {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub primary: bool,
}

impl WorkArea {
    fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    fn height(self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    fn intersection_area(self, x: f32, y: f32, width: f32, height: f32) -> f32 {
        let left = self.left.max(x);
        let top = self.top.max(y);
        let right = self.right.min(x + width);
        let bottom = self.bottom.min(y + height);
        (right - left).max(0.0) * (bottom - top).max(0.0)
    }
}

const MIN_MAIN_SIZE: (f32, f32) = (1000.0, 680.0);
const MAX_MAIN_SIZE: (f32, f32) = (3840.0, 2160.0);
// 预留原生标题栏与边框余量，防止客户区填满工作区后标题栏或底边超出屏幕。
const WINDOW_CHROME_W: f32 = 16.0;
const WINDOW_CHROME_H: f32 = 44.0;

#[cfg(windows)]
pub(super) fn is_main_window_normal(hwnd: usize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsZoomed};
    if hwnd == 0 {
        return true;
    }
    unsafe { IsIconic(hwnd as _) == 0 && IsZoomed(hwnd as _) == 0 }
}

#[cfg(not(windows))]
pub(super) fn is_main_window_normal(_hwnd: usize) -> bool {
    true
}

#[cfg(windows)]
fn display_work_areas() -> Vec<WorkArea> {
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetDC, GetDeviceCaps, GetMonitorInfoW, HDC, HMONITOR, LOGPIXELSX,
        MONITORINFO, ReleaseDC,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

    struct Collect {
        scale: f32,
        areas: Vec<WorkArea>,
    }

    unsafe extern "system" fn callback(
        monitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> i32 {
        let state = unsafe { &mut *(lparam as *mut Collect) };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..unsafe { std::mem::zeroed() }
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
            let work = info.rcWork;
            state.areas.push(WorkArea {
                left: work.left as f32 / state.scale,
                top: work.top as f32 / state.scale,
                right: work.right as f32 / state.scale,
                bottom: work.bottom as f32 / state.scale,
                primary: (info.dwFlags & MONITORINFOF_PRIMARY) != 0,
            });
        }
        1
    }

    let dpi = unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if dc.is_null() {
            96
        } else {
            let value = GetDeviceCaps(dc, LOGPIXELSX as i32);
            ReleaseDC(std::ptr::null_mut(), dc);
            value
        }
    };
    let scale = if dpi >= 96 { dpi as f32 / 96.0 } else { 1.0 };
    let mut collect = Collect {
        scale,
        areas: Vec::new(),
    };
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(callback),
            (&mut collect as *mut Collect) as LPARAM,
        );
    }
    collect.areas
}

#[cfg(not(windows))]
fn display_work_areas() -> Vec<WorkArea> {
    Vec::new()
}

/// 校验并钳制持久化的主窗口位置和大小：
/// - 防止过小（低于最小可用尺寸）或过大（撑破当前显示器工作区）；
/// - 防止多屏断开或坐标损坏导致窗口落到屏幕外无法拖回（自动回退到主屏居中）。
pub(super) fn resolve_main_window_geometry(
    saved: Option<MainWindowGeometry>,
    monitors: &[WorkArea],
) -> (Size, Position) {
    let primary = monitors
        .iter()
        .copied()
        .find(|m| m.primary)
        .or_else(|| monitors.first().copied());

    let clamp_size = |w: f32, h: f32, work: Option<WorkArea>| -> Size {
        let (max_w, max_h) = work.map_or(MAX_MAIN_SIZE, |area| {
            (
                (area.width() - WINDOW_CHROME_W)
                    .max(400.0)
                    .min(MAX_MAIN_SIZE.0),
                (area.height() - WINDOW_CHROME_H)
                    .max(300.0)
                    .min(MAX_MAIN_SIZE.1),
            )
        });
        let min_w = MIN_MAIN_SIZE.0.min(max_w);
        let min_h = MIN_MAIN_SIZE.1.min(max_h);
        Size::new(w.clamp(min_w, max_w), h.clamp(min_h, max_h))
    };

    let Some(saved) = saved.filter(|g| g.width > 0 && g.height > 0) else {
        return (
            clamp_size(MAIN_WINDOW_SIZE.0, MAIN_WINDOW_SIZE.1, primary),
            Position::Centered,
        );
    };

    let raw_w = saved.width as f32;
    let raw_h = saved.height as f32;
    let raw_x = saved.x as f32;
    let raw_y = saved.y as f32;

    if monitors.is_empty() {
        let size = clamp_size(raw_w, raw_h, None);
        if raw_x < -4000.0 || raw_y < -4000.0 || raw_x > 8000.0 || raw_y > 8000.0 {
            return (size, Position::Centered);
        }
        return (size, Position::Specific(IcedPoint::new(raw_x, raw_y)));
    }

    let best = monitors
        .iter()
        .copied()
        .map(|area| (area, area.intersection_area(raw_x, raw_y, raw_w, raw_h)))
        .max_by(|a, b| a.1.total_cmp(&b.1));

    let Some((target, overlap)) = best else {
        return (clamp_size(raw_w, raw_h, primary), Position::Centered);
    };

    if overlap <= 0.0 {
        return (clamp_size(raw_w, raw_h, primary), Position::Centered);
    }

    let size = clamp_size(raw_w, raw_h, Some(target));
    let max_x = (target.right - (size.width + WINDOW_CHROME_W)).max(target.left);
    let max_y = (target.bottom - (size.height + WINDOW_CHROME_H)).max(target.top);
    let x = raw_x.clamp(target.left, max_x);
    let y = raw_y.clamp(target.top, max_y);
    (size, Position::Specific(IcedPoint::new(x, y)))
}

pub(super) fn install_cjk_font() -> Option<String> {
    // 幂等：启动自检与正常运行都会调用，避免重复把字体塞进字体库。
    static INSTALLED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    INSTALLED
        .get_or_init(|| {
            let family = load_cjk_font();
            // 标题子集单独注册，不覆盖正文的默认中文字体。
            iced::advanced::graphics::text::font_system()
                .write()
                .expect("font system lock")
                .load_font(std::borrow::Cow::Borrowed(include_bytes!(
                    "../../../../../assets/ui/loom-hint-bold.otf"
                )));
            family
        })
        .clone()
}

pub(super) fn load_cjk_font() -> Option<String> {
    // 按优先级排列：微软雅黑是 Windows Vista 起的默认中文字体，覆盖最广。
    const CANDIDATES: &[(&str, &str)] = &[
        (r"C:\Windows\Fonts\msyh.ttc", "Microsoft YaHei"),
        (r"C:\Windows\Fonts\msyh.ttf", "Microsoft YaHei"),
        (r"C:\Windows\Fonts\msyhbd.ttc", "Microsoft YaHei"),
        (r"C:\Windows\Fonts\deng.ttf", "DengXian"),
        (r"C:\Windows\Fonts\simhei.ttf", "SimHei"),
        (r"C:\Windows\Fonts\simsun.ttc", "SimSun"),
    ];

    for (path, family) in CANDIDATES {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let mut font_system = iced::advanced::graphics::text::font_system()
            .write()
            .expect("font system lock");
        font_system.load_font(std::borrow::Cow::Owned(bytes));
        // 粗体是独立文件：不加载的话 `Weight::Bold` 会回退成常规体，标题没有层次。
        if *family == "Microsoft YaHei"
            && let Ok(bold) = std::fs::read(r"C:\Windows\Fonts\msyhbd.ttc")
        {
            font_system.load_font(std::borrow::Cow::Owned(bold));
        }
        // 把默认 sans-serif 指向刚加载的字体，否则族名仍解析到缺失的 "Fira Sans"。
        font_system.raw().db_mut().set_sans_serif_family(*family);
        log::info!("[UI] 已加载中文字体: {path} ({family})");
        return Some((*family).to_string());
    }

    log::warn!("[UI] 未能找到任何系统中文字体，界面中文会显示为方块");
    None
}

/// 启动应用；`open_overlay` 为真时启动即打开悬浮统计窗。
pub fn run(config: BotConfig, open_overlay: bool, restart: Option<&str>) -> Result<(), String> {
    let settings = restart.map(restart::Settings::parse).transpose()?;
    let open_overlay = open_overlay || settings.as_ref().is_some_and(|s| s.overlay);
    // 字体必须在任何渲染之前装好，且**与诊断开关无关**——
    // 之前把它塞进诊断函数里，导致未设环境变量时中文全变豆腐块。
    let installed_font = install_cjk_font();
    write_startup_diagnostics(installed_font);
    overlay_dock::init_trace();

    // 0.14 的入口是 `daemon(boot, update, view)`：**boot 必须实现 `Fn`**（不是
    // `FnOnce`），所以状态不能在闭包外先建好再 move 进去——在闭包内构造即可，
    // `config` 只被不可变借用（clone 一次，启动期一次性开销）。
    iced::daemon(
        move || {
            let mut app = ShopBotApp::new(config.clone());
            app.enable_profile_persistence(crate::app::default_profile_path());
            if let Some(settings) = &settings {
                settings.restore(&mut app);
            }
            let overlay_task = if open_overlay {
                app.open_overlay()
            } else {
                Task::none()
            };
            let (initial_size, initial_position) =
                resolve_main_window_geometry(config.main_window, &display_work_areas());
            let (id, open_task) = window::open(window::Settings {
                // 先藏着，等 `Message::RevealMain`（首帧画完）再显示，
                // 避免「半透明空壳 → 突然刷出内容」的启动闪烁。
                visible: false,
                size: initial_size,
                position: initial_position,
                min_size: Some(Size::new(MIN_MAIN_SIZE.0, MIN_MAIN_SIZE.1)),
                resizable: true,
                decorations: true,
                icon: app_icon(),
                exit_on_close_request: false,
                ..window::Settings::default()
            });
            app.fitting.recover_hotspot();
            app.main_window = Some(id);
            (
                app,
                Task::batch([open_task.map(Message::MainWindowOpened), overlay_task]),
            )
        },
        ShopBotApp::update,
        ShopBotApp::view,
    )
    .title(ShopBotApp::title)
    .font(include_bytes!("../../../../../assets/ui/lucide.ttf").as_slice())
    .subscription(ShopBotApp::subscription)
    .theme(ShopBotApp::theme)
    .run()
    .map_err(|e| e.to_string())
}
