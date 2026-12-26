//! 悬浮窗的「窗口行为」：圆球形状、拖动与点击、空闲贴边隐藏、悬停滑出。
//!
//! **为什么不用 iced 做**：本程序只编了 tiny-skia 软渲染，窗口不支持逐像素透明
//! （softbuffer 的 Windows 后端用 BitBlt 上屏，没有 alpha），所以「圆形窗口」只能靠
//! `SetWindowRgn` 把窗口裁成椭圆/圆角矩形；贴边滑动需要按物理像素移动窗口、
//! 读全局鼠标位置，这些 iced 的窗口 API 都不方便（还要换算缩放比例）。
//! 因此由一个轻量的辅助线程按窗口标题找到悬浮窗，直接用 Win32 管理它的几何。
//!
//! UI 侧只通过两个原子量和这里的函数交互，窗口内容仍然由 iced 绘制。
//!
//! 输入是**事件驱动**的：悬停/按下/抬起由窗口过程（子类化）直接读出来，
//! 只有拖动、贴边滑动这类需要连续位置的短窗口才按 8ms 轮询。空闲时 150ms 心跳，
//! 实测常驻开销从 0.70% 单核降到 0.0x% 量级。
//!
//! 贴边规则：
//! - 窗口距离屏幕左/右/上边缘不超过 [`EDGE_THRESHOLD`] 逻辑像素，且鼠标静止、
//!   没有按键超过 [`IDLE_BEFORE_DOCK`]，就滑到边缘外，只露出一条窄边；
//! - 鼠标移到露出的窄边上，窗口滑出；鼠标离开 [`IDLE_BEFORE_REHIDE`] 后再缩回去；
//! - 拖离边缘即取消贴边；
//! - 边缘外侧如果还有另一块显示器，就不贴边（否则窗口会滑到隔壁屏幕上）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

/// 圆球模式（UI → 辅助线程）。
static BALL_MODE: AtomicBool = AtomicBool::new(false);
/// 辅助线程是否在运行，避免重复开。
#[cfg(windows)]
static HELPER_RUNNING: AtomicBool = AtomicBool::new(false);

/// 鼠标是否停在悬浮窗内（窗口过程维护，**事件驱动**）。
///
/// 旧实现用 `GetAsyncKeyState` + `GetCursorPos` 每 16ms 轮询「在哪、按没按」，
/// 空闲时也要 62.5 次唤醒/秒（实测 0.70% 单核，见 README 的悬浮窗能耗一节）。
/// 现在悬停/按下/抬起都由窗口过程读出来，轮询只在拖动、滑动这类真正需要
/// 连续位置的短窗口里跑。
static HOVER: AtomicBool = AtomicBool::new(false);
/// 左键是否在窗口内按着（窗口过程维护）。
static BTN_DOWN: AtomicBool = AtomicBool::new(false);
/// 窗口过程捕获到的「刚按下」上升沿，辅助线程消费后清除。
///
/// 不用 `GetAsyncKeyState` 的最低位：那是全局、读取即清除的边沿位，
/// 会被别的程序读走（未带焦点的悬浮球按下时尤其明显）。
static PRESS_EDGE: AtomicBool = AtomicBool::new(false);
/// 是否已挂上 `WM_MOUSELEAVE` 跟踪（`TrackMouseEvent` 只需挂一次）。
static MOUSE_TRACKING: AtomicBool = AtomicBool::new(false);

/// 辅助线程的唤醒通道：窗口过程收到鼠标事件就敲一下，线程立即醒来 tick。
///
/// 容量 1，`try_send` 满了就丢——事件只需要「有个新的」，
/// 连续移动不会被放大成鼠标采样率的 tick（循环里还有 16ms 的限速）。
static WAKE: Mutex<Option<mpsc::SyncSender<()>>> = Mutex::new(None);

/// 圆球单击 → UI 的事件通道（当前订阅者的发送端）。
///
/// 旧实现是 UI 每 60ms 轮询一个原子量：球态下 16.7 次/秒的 UI 消息，
/// 而 iced 在每次定时器到期时会对**所有窗口** `request_redraw`（见
/// `iced_winit-0.13/src/program.rs` 的 `ResumeTimeReached` 分支），
/// 代价远大于它取回来的那个 bool。改成事件流后球态也回到零轮询。
///
/// 通道**每次订阅时重建**：悬浮窗关掉再打开会重新 `Subscription::run`，
/// 旧的接收端随旧订阅一起被丢弃，复用同一个 sender 会让之后所有点击都石沉大海。
static CLICK_TX: Mutex<Option<iced::futures::channel::mpsc::UnboundedSender<()>>> =
    Mutex::new(None);

/// 为一次订阅建立全新的点击通道，返回接收端。
pub fn take_click_receiver() -> iced::futures::channel::mpsc::UnboundedReceiver<()> {
    let (tx, rx) = iced::futures::channel::mpsc::unbounded();
    if let Ok(mut slot) = CLICK_TX.lock() {
        *slot = Some(tx);
    }
    rx
}

fn notify_click() {
    if let Ok(slot) = CLICK_TX.lock()
        && let Some(tx) = slot.as_ref()
    {
        let _ = tx.unbounded_send(());
    }
}

/// 形态切换时叫醒辅助线程，让补间立刻开始（否则要等下一个心跳）。
pub fn nudge() {
    wake();
}

fn wake() {
    if let Ok(slot) = WAKE.lock()
        && let Some(tx) = slot.as_ref()
    {
        // 容量 1：满了说明已经有一次待处理的唤醒，丢掉即可。
        let _ = tx.try_send(());
    }
}

/// 卡片拖动授权（UI → 辅助线程），一次性令牌。
///
/// **为什么卡片拖动要由 UI 授权**：卡片上还有按钮（收起 / × / 暂停 / 开始委托），
/// 不能像圆球那样「按在窗口里就算拖」——那样点按钮也会变成拖窗口。所以用
/// `mouse_area` 包住整张卡片：控件先收到按下事件并捕获（`mouse_area` 会提前返回），
/// 只有没落在任何控件上的按下才会走到授权。
///
/// 令牌是**一次性**的：即使某次点击短过一次轮询、辅助线程没赶上，令牌也会在下一个
/// tick 被消费掉，不会残留到下一次按按钮时误触发拖动。
static DRAG_ARMED: AtomicBool = AtomicBool::new(false);

/// 授权一次卡片拖动。
///
/// 起点用辅助线程消费令牌时的光标位置（与圆球拖动同一套逻辑），所以不需要在这里
/// 传坐标——`mouse_area::on_press` 本身也拿不到按下位置。最多损失一个 tick 的位移，
/// 后面还有 6px 的防抖阈值兜着。
pub fn arm_drag() {
    DRAG_ARMED.store(true, Ordering::Release);
    wake();
}

fn take_drag_arm() -> bool {
    DRAG_ARMED.swap(false, Ordering::AcqRel)
}

/// 悬浮窗标题（UTF-16、以 0 结尾）。`spawn` 记下，供 [`pre_resize`] 查窗口。
#[cfg(windows)]
static TITLE_W: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();

/// 形态切换（圆球 ⇄ 卡片）前，先把裁剪区域放大到覆盖「当前尺寸 ∪ 目标尺寸」。
///
/// **必须在 `window::resize` 之前调用**：`SetWindowRgn` 装的区域**不会随窗口长大而
/// 自动跟随**。窗口变大的那一瞬间，如果区域还停在旧的小尺寸上，新露出的那块会被裁掉；
/// 而 iced 只在「画面有变化」时才 `present()`（见 `iced_tiny_skia` 的 damage 早退），
/// 那一帧它已经画完并算过 damage，此后不会再补画——于是那块永远停在覆盖前的背景上。
/// 用户看到的就是「圆球展开后卡住、贴图不显示」。
///
/// 先放大区域、再改窗口尺寸，就不存在「区域比窗口小」的中间态。
///
/// `target` 是目标形态的**逻辑**尺寸，按窗口当前 DPI 换算成物理像素。
#[cfg(windows)]
pub fn pre_resize(target: (f32, f32)) {
    let Some(title) = TITLE_W.get() else {
        return;
    };
    let hwnd = win::find_window(title);
    if !hwnd.is_null() {
        win::enlarge_region_for(hwnd, target);
    }
}

#[cfg(not(windows))]
pub fn pre_resize(_target: (f32, f32)) {}

/// 指针判定诊断开关（环境变量 `E7_OVERLAY_TRACE=1`）。
///
/// 「点圆球没反应」这类问题从外部只能看到「窗口没变」，看不出是点击没被识别、
/// 还是识别了但展开命令没走到。打开后辅助线程会把每次按下/抬起及判定依据打到
/// stderr，UI 侧消费到点击也会打一行。正常运行时完全静默。
static TRACE: AtomicBool = AtomicBool::new(false);

/// 诊断是否打开，供 UI 侧复用同一个开关。
pub fn trace_enabled() -> bool {
    TRACE.load(Ordering::Relaxed)
}

/// 距离边缘多少逻辑像素以内算「贴着边」。
pub const EDGE_THRESHOLD: f32 = 16.0;
/// 静止多久后开始贴边隐藏。
pub const IDLE_BEFORE_DOCK: Duration = Duration::from_millis(2500);
/// 鼠标离开多久后重新缩回去。
pub const IDLE_BEFORE_REHIDE: Duration = Duration::from_millis(1200);
/// 隐藏时露出的宽度（逻辑像素）：圆球露多一点，才看得出是个球。
pub const SLIVER_BALL: f32 = 20.0;
pub const SLIVER_CARD: f32 = 8.0;
/// 隐藏态下「悬停触发滑出」的热区余量（**逻辑像素**，用前乘缩放）。
///
/// 比 `SLIVER_*` 略宽，鼠标不用精确贴 1px 边也能唤醒。
/// 注意和 `sliver` 一样要乘 DPI 缩放：早先按物理像素直接相加，
/// 200% DPI 下热区只剩 3 逻辑像素，比设计意图窄一半。
const HOVER_SLIVER: f32 = 6.0;

/// 悬浮窗两种形态的逻辑尺寸。
///
/// **放在这里而不是 UI 层**：辅助线程在形状切换时必须知道「窗口最终应该变成多大」，
/// 才能在 `window::resize`（异步）真正生效后立刻重建裁剪区域。否则它只能每 tick
/// 被动发现尺寸变了——而 `SetWindowRgn` 的区域**不会随窗口尺寸自动缩放**，
/// 这中间的每个 tick 窗口都处在「区域与窗口不匹配」的状态，表现为圆角/圆形裁剪消失、
/// 露出未裁剪的矩形（用户看到的「变成原始 UI / 闪烁」）。
pub const BALL_SIZE: (f32, f32) = (80.0, 80.0);
/// 卡片尺寸。
pub const CARD_SIZE: (f32, f32) = (312.0, 176.0);

/// 某种形态对应的窗口尺寸（逻辑像素）。
pub fn shape_size(ball: bool) -> (f32, f32) {
    if ball { BALL_SIZE } else { CARD_SIZE }
}

pub fn set_ball_mode(ball: bool) {
    BALL_MODE.store(ball, Ordering::Relaxed);
}

/// 初始化诊断开关：读一次环境变量，之后只读原子量。
pub fn init_trace() {
    let on = std::env::var("E7_OVERLAY_TRACE")
        .map(|v| v != "0" && !v.is_empty())
        .unwrap_or(false);
    TRACE.store(on, Ordering::Relaxed);
    if on {
        eprintln!("[overlay_dock] trace enabled (E7_OVERLAY_TRACE)");
    }
}

// ---------------------------------------------------------------------------
// 纯几何（可测试）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(self) -> i32 {
        self.right - self.left
    }
    pub fn height(self) -> i32 {
        self.bottom - self.top
    }
    pub fn contains(self, x: i32, y: i32, margin: i32) -> bool {
        x >= self.left - margin
            && x < self.right + margin
            && y >= self.top - margin
            && y < self.bottom + margin
    }
}

/// 离窗口最近的、在阈值内的边缘；窗口已有一部分在屏幕外也算「贴着」。
pub fn nearest_edge(window: Rect, work: Rect, threshold: i32) -> Option<Edge> {
    [
        (Edge::Left, window.left - work.left),
        (Edge::Right, work.right - window.right),
        (Edge::Top, window.top - work.top),
    ]
    .into_iter()
    .filter(|(_, distance)| *distance <= threshold)
    .min_by_key(|(_, distance)| *distance)
    .map(|(edge, _)| edge)
}

fn clamp_along(value: i32, low: i32, high: i32) -> i32 {
    // 窗口比可用区域还大时 high < low，贴着 low 即可。
    value.min(high).max(low)
}

/// 把窗口夹回可用区域内（不贴边）。圆球展开成卡片时，右/下方可能放不下。
pub fn clamp_into(size: (i32, i32), at: (i32, i32), work: Rect) -> (i32, i32) {
    (
        clamp_along(at.0, work.left, work.right - size.0),
        clamp_along(at.1, work.top, work.bottom - size.1),
    )
}

/// 完全露出（紧贴边缘）时的左上角位置；沿边方向的坐标保持不变但夹在屏幕内。
pub fn flush_pos(size: (i32, i32), at: (i32, i32), work: Rect, edge: Edge) -> (i32, i32) {
    let (w, h) = size;
    let y = clamp_along(at.1, work.top, work.bottom - h);
    let x = clamp_along(at.0, work.left, work.right - w);
    match edge {
        Edge::Left => (work.left, y),
        Edge::Right => (work.right - w, y),
        Edge::Top => (x, work.top),
    }
}

/// 隐藏时的左上角位置：只在屏幕内留 `sliver` 像素。
pub fn hidden_pos(
    size: (i32, i32),
    at: (i32, i32),
    work: Rect,
    edge: Edge,
    sliver: i32,
) -> (i32, i32) {
    let (w, h) = size;
    let (fx, fy) = flush_pos(size, at, work, edge);
    match edge {
        Edge::Left => (work.left - w + sliver, fy),
        Edge::Right => (work.right - sliver, fy),
        Edge::Top => (fx, work.top - h + sliver),
    }
}

/// 隐藏态的悬停热区：只覆盖露出屏幕的那条窄边（再加 `hot` 像素余量）。
///
/// 不能用整张窗口矩形：窗口大部分在屏幕外，但 `Rect::contains` 不区分屏内外，
/// 鼠标只要落在窗口的「隐形投影」上就会唤醒——表现为「没碰那条边它自己滑出来了」。
/// 热区被夹在 work 内，且沿边方向不超出窗口自身范围。
pub fn sliver_hotspot_rect(rect: Rect, work: Rect, edge: Edge, sliver: i32) -> Rect {
    match edge {
        Edge::Left => Rect {
            left: work.left.max(rect.left),
            top: rect.top.max(work.top),
            right: (work.left + sliver).min(rect.right).min(work.right),
            bottom: rect.bottom.min(work.bottom),
        },
        Edge::Right => Rect {
            left: (work.right - sliver).max(rect.left).max(work.left),
            top: rect.top.max(work.top),
            right: work.right.min(rect.right),
            bottom: rect.bottom.min(work.bottom),
        },
        Edge::Top => Rect {
            left: rect.left.max(work.left),
            top: work.top.max(rect.top),
            right: rect.right.min(work.right),
            bottom: (work.top + sliver).min(rect.bottom).min(work.bottom),
        },
    }
}

// ---------------------------------------------------------------------------
// Win32 辅助线程
// ---------------------------------------------------------------------------

/// 按标题找到悬浮窗并接管它的几何行为。重复调用是安全的。
#[cfg(windows)]
pub fn spawn(title: &str) {
    if HELPER_RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    // 记下标题：`pre_resize` 要在形态切换前用它找到窗口把区域先放大。
    let _ = TITLE_W.set(title.clone());
    // 唤醒通道：窗口过程敲一下，线程立刻醒。容量 1 自带合并。
    let (wake_tx, wake_rx) = mpsc::sync_channel::<()>(1);
    if let Ok(mut slot) = WAKE.lock() {
        *slot = Some(wake_tx);
    }
    std::thread::spawn(move || {
        eprintln!("[overlay_dock] helper thread start");
        win::run(&title, wake_rx);
        eprintln!("[overlay_dock] helper thread exit");
        HELPER_RUNNING.store(false, Ordering::Release);
    });
}

#[cfg(not(windows))]
pub fn spawn(_title: &str) {}

#[cfg(windows)]
mod win {
    use crate::ui::{SLIDE_MS, SWITCH_MS, ease_out};
    use std::sync::OnceLock;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateEllipticRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, GetMonitorInfoW,
        GetRgnBox, GetWindowRgn, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO,
        MonitorFromPoint, MonitorFromWindow, SetWindowRgn,
    };
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_LBUTTON,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, EnumWindows, GWL_EXSTYLE, GWLP_WNDPROC, GetCursorPos, GetWindowLongPtrW,
        GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, HWND_TOPMOST, IsWindow,
        IsWindowVisible, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW,
        SetWindowPos, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCACTIVATE, WM_NCPAINT,
        WNDPROC, WS_EX_TOPMOST,
    };

    /// `WM_MOUSELEAVE`（0x02A3）：windows-sys 的 WindowsAndMessaging 没有导出，
    /// 只在 UI::Input 里按消息名用过。值来自 winuser.h。
    const WM_MOUSELEAVE: u32 = 0x02A3;

    use super::{
        BALL_MODE, BTN_DOWN, EDGE_THRESHOLD, Edge, HOVER, HOVER_SLIVER, IDLE_BEFORE_DOCK,
        IDLE_BEFORE_REHIDE, MOUSE_TRACKING, PRESS_EDGE, Rect, SLIVER_BALL, SLIVER_CARD, clamp_into,
        flush_pos, hidden_pos, nearest_edge, shape_size, sliver_hotspot_rect,
    };

    /// 拖动 / 滑动中的轮询间隔（连续位置更新，跟手程度由它决定）。
    const TICK_FAST: Duration = Duration::from_millis(8);
    /// **空闲心跳**。
    ///
    /// 旧实现固定 16ms（62.5 次唤醒/秒，实测 0.70% 单核）。现在悬停/按下/抬起
    /// 都由窗口过程事件驱动，空闲时只剩「窗口还在不在 / 区域有没有被系统清掉」
    /// 这类低频检查，150ms 足够——鼠标一进窗口就有事件把线程叫醒。
    const TICK_IDLE: Duration = Duration::from_millis(150);
    /// 事件唤醒后的最小间隔。
    ///
    /// 鼠标在窗口上移动时 `WM_MOUSEMOVE` 会按设备采样率刷屏（100~1000Hz）；
    /// 直接把事件当作 tick 节奏会把 CPU 打回原形。16ms ≈ 一边 60Hz，
    /// 既保证悬停滑出的响应，又不被消息洪水带着跑。
    const EVENT_FLOOR: Duration = Duration::from_millis(16);
    /// 判定「窗口尺寸等于某个形态的目标尺寸」时允许的误差（物理像素）。
    /// 吸收 DPI 缩放取整；两种形态相差 232×96，4px 不会误判。
    const SIZE_TOLERANCE: i32 = 4;
    /// 窗口出现过之后消失多久，辅助线程退出。
    const GONE_AFTER: Duration = Duration::from_secs(3);
    /// 从启动辅助线程到窗口**第一次**出现允许等多久。
    ///
    /// `--overlay` 启动时线程比窗口先起来：窗口要等 iced 事件循环跑起来才会创建。
    const FIRST_SIGHTING: Duration = Duration::from_secs(20);
    /// 补间圆角半径的量化步长（**物理像素**）。
    ///
    /// `SetWindowRgn` 之后区域的所有权归系统，无法复用，每调用一次
    /// `apply_morph_region` 就要新建一个 GDI 区域。球半径 40 逻辑 px、卡片
    /// 14 逻辑 px，整段变化只有 26×scale 像素：按 2px 分档最多约 13×scale 档，
    /// 相邻档圆角只差 2px，160ms 里看不出台阶，GDI 对象却不再逐帧创建。
    /// 区域不随窗口 resize 自动缩放（见 `apply_region`），所以尺寸与区域必须
    /// 同帧更新：档没变时两者一起跳过。
    const MORPH_RADIUS_STEP: i32 = 2;

    /// 补间时长（毫秒）。`E7_SHAPE_MS` 可覆盖，用来逐帧检查过渡是否真的连贯
    /// （正常运行时没有理由改它）。
    fn shape_ms() -> f32 {
        std::env::var("E7_SHAPE_MS")
            .ok()
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|value| value.is_finite() && *value > 0.)
            .unwrap_or(SWITCH_MS)
    }

    /// 裁剪区域完整性复查的间隔（见 [`State::apply_region`]）。
    ///
    /// 区域只会在窗口尺寸变化、或系统丢弃它时失效；62.5Hz 地探测等于每秒
    /// 创建/销毁 187 个 GDI 对象，纯浪费。
    const REGION_RECHECK: Duration = Duration::from_secs(2);

    #[derive(Clone, Copy, PartialEq)]
    enum Dock {
        Free,
        Docked { edge: Edge, hidden: bool },
    }

    #[derive(Clone, Copy)]
    struct Drag {
        cursor0: (i32, i32),
        pos0: (i32, i32),
        moved: bool,
    }

    /// 一次形态补间：尺寸与圆角半径同时插值。
    #[derive(Clone, Copy)]
    struct Tween {
        from: (i32, i32),
        to: (i32, i32),
        started: Instant,
        duration_ms: f32,
        start_radius: i32,
        end_radius: i32,
        /// 上一次真正重建窗口区域时的量化半径档；`None` = 还没建过（首帧必建）。
        region_key: Option<i32>,
    }

    impl Tween {
        fn retarget(
            previous: Option<Self>,
            from: (i32, i32),
            to: (i32, i32),
            ball: bool,
            scale: f32,
            now: Instant,
        ) -> Option<Self> {
            if from == to {
                return None;
            }
            let card_radius = (crate::ui::epic_style::OVERLAY_RADIUS * scale).round() as i32;
            let ball_radius = (super::BALL_SIZE.1 * scale / 2.).round() as i32;
            let (start_radius, end_radius) = if ball {
                (card_radius, ball_radius)
            } else {
                (ball_radius, card_radius)
            };
            // 反向时使用上一次真正提交给系统的尺寸和圆角，避免第一帧跳回端点。
            let region_key = previous.and_then(|tween| tween.region_key);
            Some(Self {
                from,
                to,
                started: now,
                duration_ms: shape_ms(),
                start_radius: region_key.map_or(start_radius, |key| key * MORPH_RADIUS_STEP),
                end_radius,
                region_key,
            })
        }

        fn sample(self, now: Instant) -> (i32, i32, i32, bool) {
            let t = (now.saturating_duration_since(self.started).as_secs_f32() * 1000.
                / self.duration_ms)
                .min(1.);
            let eased = ease_out(t);
            (
                lerp_i(self.from.0, self.to.0, eased).max(16),
                lerp_i(self.from.1, self.to.1, eased).max(16),
                lerp_i(self.start_radius, self.end_radius, eased),
                t >= 1.,
            )
        }
    }

    /// 一次贴边滑动（按时间插值，由 tick 推进）。
    #[derive(Clone, Copy)]
    struct Slide {
        from: (i32, i32),
        to: (i32, i32),
        started: Instant,
    }

    impl Slide {
        /// 三次缓出：先快后慢，看起来像「吸」进去。
        fn position(&self, now: Instant) -> (i32, i32) {
            let dur = SLIDE_MS as f32;
            let t = (now.duration_since(self.started).as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
            let eased = ease_out(t);
            (
                self.from.0 + ((self.to.0 - self.from.0) as f32 * eased).round() as i32,
                self.from.1 + ((self.to.1 - self.from.1) as f32 * eased).round() as i32,
            )
        }

        fn finished(&self, now: Instant) -> bool {
            now.duration_since(self.started) >= Duration::from_millis(SLIDE_MS)
        }
    }

    struct State {
        hwnd: HWND,
        ball: bool,
        /// 窗口当前的实际形状（`None` = 尺寸正处在两种形态之间）。
        shape: Option<bool>,
        /// UI 侧想要的形态（`BALL_MODE`）。和 `ball` 的区别见 [`State::tick`]。
        want_ball: bool,
        size: (i32, i32),
        /// 上一 tick 的窗口左上角；位置变了就重新问一次光标（窗口移到光标底下时
        /// 系统不一定会补发 `WM_MOUSEMOVE`）。
        last_pos: (i32, i32),
        dock: Dock,
        last_active: Instant,
        drag: Option<Drag>,
        /// 正在进行的贴边滑动。
        slide: Option<Slide>,
        /// 已经装到窗口上的裁剪区域规格（物理尺寸 + 形状；`None` 形状表示过渡帧的整窗矩形）。
        ///
        /// `SetWindowRgn` 的区域**不会随窗口尺寸自动缩放**：窗口被 resize 之后，
        /// 旧区域要么裁掉新多出来的部分、要么整块被系统丢弃（窗口变回未裁剪的矩形，
        /// 也就是用户看到的「变成原始 UI」）。所以要记住装的是什么，
        /// 定期校验一次、丢了就补。
        region: Option<((i32, i32), Option<bool>)>,
        /// 下一次裁剪区域完整性复查的时刻（见 [`REGION_RECHECK`]）。
        last_region_check: Instant,
        /// 形态补间（圆球 ⇄ 卡片）。
        tween: Option<Tween>,
        /// 裁剪区域被重建的累计次数，只用于诊断输出。
        region_rebuilds: u64,
        /// 规格没变、但区域被系统清掉/夹小的次数（「变成原始 UI」的直接指标）。
        region_lost: u64,
    }

    pub fn run(title: &[u16], wake: std::sync::mpsc::Receiver<()>) {
        let mut state = State {
            hwnd: std::ptr::null_mut(),
            ball: false,
            shape: None,
            want_ball: false,
            size: (0, 0),
            last_pos: (0, 0),
            dock: Dock::Free,
            last_active: Instant::now(),
            drag: None,
            slide: None,
            region: None,
            last_region_check: Instant::now(),
            tween: None,
            region_rebuilds: 0,
            region_lost: 0,
        };
        let mut missing_since: Option<Instant> = None;
        let mut seen = false;
        loop {
            // 有鼠标事件就立刻醒（悬停滑出要跟手）；否则按当前节奏睡。
            // 事件被限速到 EVENT_FLOOR，`WM_MOUSEMOVE` 的洪水不会放大成 tick 频率。
            let timeout = state.tick_interval();
            let started = Instant::now();
            if wake.recv_timeout(timeout).is_ok() {
                let elapsed = started.elapsed();
                if elapsed < EVENT_FLOOR {
                    std::thread::sleep(EVENT_FLOOR - elapsed);
                }
            }

            // 窗口失效检测：`IsWindow` 是微秒级查询，比每 tick `FindWindowW`
            // （按标题枚举顶层窗口）便宜得多。
            let alive = !state.hwnd.is_null() && unsafe { IsWindow(state.hwnd) } != 0;
            if !alive {
                state.hwnd = std::ptr::null_mut();
                let found = find_window(title);
                if found.is_null() || !is_ready(found) {
                    let since = *missing_since.get_or_insert_with(Instant::now);
                    let limit = if seen { GONE_AFTER } else { FIRST_SIGHTING };
                    if since.elapsed() > limit {
                        return;
                    }
                    continue;
                }
                missing_since = None;
                seen = true;
                eprintln!("[overlay_dock] took over hwnd={found:?}");
                state.init(found);
            }
            state.tick();
        }
    }

    /// 窗口是否已经「画好」可以接管：可见，并且已经存在了一小会儿。
    ///
    /// `FindWindowW` 在窗口刚创建、还在 winit 初始化中途时就能找到它；这时从别的线程
    /// 设区域、改 Z 序会让窗口停在半初始化状态（有原生标题栏、客户区一片黑，实测过）。
    /// iced 在首帧准备好之后才 `set_visible(true)`，所以「可见」之后再多等一个 tick 即可。
    ///
    /// 注意**不能**用 `WS_CAPTION` 判断「无边框是否已生效」：winit 为了支持 Aero Snap，
    /// 无边框窗口也始终带着这个位，边框是靠 `WM_NCCALCSIZE` 隐藏的。
    fn is_ready(hwnd: HWND) -> bool {
        // SAFETY: 纯查询。
        unsafe { IsWindowVisible(hwnd) != 0 }
    }

    fn scale_of(hwnd: HWND) -> f32 {
        // SAFETY: 句柄有效。
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
    }

    fn window_rect(hwnd: HWND) -> Rect {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: 句柄由 FindWindowW 刚返回；失败时保持全 0。
        unsafe { GetWindowRect(hwnd, &mut rect) };
        Rect {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }

    fn work_area(hwnd: HWND) -> Rect {
        let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        // SAFETY: info 已初始化 cbSize。
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, &mut info);
        }
        let r = info.rcWork;
        Rect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }

    fn cursor() -> (i32, i32) {
        let mut point = POINT { x: 0, y: 0 };
        // SAFETY: 只写 point。
        unsafe { GetCursorPos(&mut point) };
        (point.x, point.y)
    }

    /// 按本进程 PID + 窗口标题找窗口，避免多实例或提权重启期间误匹配到另一进程的悬浮窗。
    pub(super) fn find_window(title: &[u16]) -> HWND {
        struct Search<'a> {
            pid: u32,
            target: &'a [u16],
            found: HWND,
        }
        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
            let search = unsafe { &mut *(lparam as *mut Search<'_>) };
            let mut owner = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, &mut owner) };
            if owner != search.pid {
                return 1;
            }
            let mut buffer = [0u16; 128];
            let len = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
            if len > 0 && &buffer[..len as usize] == search.target {
                search.found = hwnd;
                return 0;
            }
            1
        }
        let target = match title.last() {
            Some(&0) => &title[..title.len() - 1],
            _ => title,
        };
        let mut search = Search {
            pid: std::process::id(),
            target,
            found: std::ptr::null_mut(),
        };
        unsafe {
            EnumWindows(Some(enum_proc), (&mut search as *mut Search<'_>) as LPARAM);
        }
        search.found
    }

    /// 形态切换**之前**，把裁剪区域放大到能覆盖「当前尺寸 ∪ 目标尺寸」。
    ///
    /// 区域只会变大不会变小，因此紧接着的 `window::resize` 无论变大还是变小都不会
    /// 出现「区域比窗口小」的窗口期——那正是新露出区域永远不被重绘的成因
    /// （详见 [`super::pre_resize`] 的说明）。
    ///
    /// 之后辅助线程会按新尺寸重建正确的形状（椭圆 / 圆角矩形），所以这里用整窗矩形
    /// 兜底就够了，形状只是过渡帧。
    pub(super) fn enlarge_region_for(hwnd: HWND, target: (f32, f32)) {
        if hwnd.is_null() || unsafe { IsWindowVisible(hwnd) } == 0 {
            return;
        }
        let rect = window_rect(hwnd);
        let scale = scale_of(hwnd);
        let want_w = (target.0 * scale).round() as i32;
        let want_h = (target.1 * scale).round() as i32;
        let w = rect.width().max(want_w).max(1);
        let h = rect.height().max(want_h).max(1);
        // SAFETY: 创建的区域在 SetWindowRgn 成功时交给系统，失败时手动 DeleteObject 避免 GDI 泄漏。
        unsafe {
            let region = CreateRectRgn(0, 0, w + 1, h + 1);
            if !region.is_null() && SetWindowRgn(hwnd, region, 0) == 0 {
                DeleteObject(region);
            }
        }
    }

    /// 读鼠标左键状态：`(此刻是否按下, 距上次读取之间是否按下过)`。
    ///
    /// 第二个值来自 `GetAsyncKeyState` 的最低位。**它不可靠**，微软文档明确写着
    /// 「should not be relied upon because it can report false negatives」，
    /// 因为「另一个程序可以抢先把这个『最近按过』位读走」——它是个全局、读取即清除
    /// 的边沿位。实测的后果：悬浮球不带焦点时按下鼠标，那个位被系统交给了刚被激活的
    /// 前台窗口，本线程读到的 `pressed` 恒为 false，于是「先点一下才能拖」。
    /// 所以它只能当**快速点击的补充**（有则更好），绝不能作为起拖的唯一触发条件。
    ///
    /// 注意该位是全局的、读取即清除，本进程只有这里读 `VK_LBUTTON`，不会互相干扰。
    fn button_state() -> (bool, bool) {
        // SAFETY: 纯查询；最高位为 1 表示当前按下，最低位表示期间按过。
        let raw = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) };
        (raw < 0, raw & 1 != 0)
    }

    /// 本 tick 是否「刚按下」：`(现在按着, 上一 tick 按着, 最低位)` → 是否算作新的一次按下。
    ///
    /// 主判据是自己比较前后状态（`down && !prev_down`），因为最低位会被别的程序读走、
    /// 会漏报；最低位只作为补充，用来兜住「按下与抬起都落在同一个 tick 内」的极快点击
    /// （那种情况前后两次采样都是「没按」，只有边沿位能看出来）。
    ///
    /// 抽出成纯函数是为了能被单元测试直接钉住，不必真的去动鼠标。
    #[cfg(test)]
    fn press_edge(prev_down: bool, down: bool, pressed_bit: bool) -> bool {
        pressed_bit || (down && !prev_down)
    }

    /// 线性插值（四舍五入）。
    fn lerp_i(from: i32, to: i32, t: f32) -> i32 {
        (from as f32 + (to - from) as f32 * t).round() as i32
    }

    /// 只改尺寸，不动位置 / 层级 / 焦点。
    fn resize_to(hwnd: HWND, width: i32, height: i32) {
        // SAFETY: 句柄有效；只改尺寸。
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                width,
                height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    /// 补间帧的裁剪区域：圆角矩形，半径随帧插值——半径等于高的一半时就是正圆。
    ///
    /// `CreateRoundRectRgn` 的椭圆参数是**直径**，所以传 `2 * radius`；
    /// 半径上限夹到短边，避免长宽接近时出现自交的畸形区域。
    fn apply_morph_region(hwnd: HWND, width: i32, height: i32, radius: i32) {
        let diameter = (radius.max(1) * 2).min(width.min(height));
        // SAFETY: 区域创建后立即交给 SetWindowRgn，所有权转移给系统。
        let region = unsafe { CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter) };
        if region.is_null() {
            return;
        }
        // SAFETY: region 非空；成功时所有权转移给系统，失败时必须 DeleteObject。
        unsafe {
            if SetWindowRgn(hwnd, region, 1) == 0 {
                DeleteObject(region);
            }
        }
    }

    fn move_to(hwnd: HWND, x: i32, y: i32) {
        // SAFETY: 只移动，不改尺寸/层级/焦点。
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    /// 保证窗口置顶。
    ///
    /// winit 是在窗口创建**之后**才异步设置置顶的，而本线程的 `init` 会读-改-写扩展样式
    /// （为了隐藏任务栏图标）。两者交错时 TOPMOST 位会被覆盖掉，悬浮窗就掉到主窗口后面去了
    /// （实测出现过）。所以不依赖时序：每个 tick 检查，丢了就补。
    fn ensure_topmost(hwnd: HWND) {
        // SAFETY: 句柄有效；只读样式、必要时只改 Z 序，不抢焦点。
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if ex & WS_EX_TOPMOST as isize == 0 {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    // -----------------------------------------------------------------------
    // 窗口子类化：吞掉 WM_NCACTIVATE / WM_NCPAINT，阻止系统绘制原生框架
    // -----------------------------------------------------------------------

    /// 原来的窗口过程地址（winit 的）。子类化后链式调用时必须用它。
    ///
    /// 同一个窗口类只注册一次，所以所有悬浮窗（先后创建的那些）共享同一个原过程，
    /// 这个值记一次就够——但它**不能**用来判断「当前窗口装过没有」。
    static ORIG_WNDPROC: OnceLock<isize> = OnceLock::new();

    /// 统计拦下多少次（诊断用，只在 TRACE 打开时打印）。
    static NC_BLOCKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// 挂在悬浮窗上的窗口过程。
    ///
    /// **要解决的问题**：无边框窗口（`decorations: false`）之所以看不出边框，靠的是
    /// winit 在 `WM_NCCALCSIZE` 里返回 0 把非客户区抹平。但 winit 对
    /// `WM_NCACTIVATE` 的处理是原样转给 `DefWindowProc`（见 winit 的
    /// `event_loop.rs`），而 `DefWindowProc` 在窗口**失去/获得激活**时正好会去绘制
    /// 非客户区——于是 DWM 在悬浮窗顶部画出一条灰白标题栏（图标 + 最小化/最大化/关闭）。
    ///
    /// 这个绘制发生在客户端之**外**、且晚于 iced 那一帧，所以任何「客户端重绘」都盖不住
    /// 它——表现为**一闪而过**：DWM 画上去，iced 下一帧再盖回来。用户看到的就是
    /// 「标题栏闪一下」。实测：把前台切走再切回，条带平均亮度 32.7 → 174.7 再回落，
    /// 8/8 必现；`RedrawWindow`、`DwmSetWindowAttribute`、`DwmExtendFrameIntoClientArea`、
    /// `WS_EX_NOACTIVATE` 全部无效。
    ///
    /// 修法是**在源头拦住**：子类化窗口过程，把 `WM_NCACTIVATE`（以及配套的
    /// `WM_NCPAINT`）吃掉，不转给 `DefWindowProc`，系统就没有时机去画那条标题栏。
    /// 只对「窗口顶部/底部各若干行」做局部重绘的做法治标不治本，因为这个绘制
    /// 根本不经过窗口自身。
    ///
    /// **安全性**：winit 在 `WM_NCACTIVATE` 里只是记账（`set_active` /
    /// `gain_active_focus` / `lose_active_focus`），没有任何渲染依赖；`WM_SETFOCUS` /
    /// `WM_KILLFOCUS` 会独立更新焦点状态。所以这里吞掉它不影响 winit 的状态机。
    /// 其余消息一律链到原窗口过程。
    unsafe extern "system" fn overlay_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            // 返回 TRUE 表示「已处理激活状态变更」，系统就不会再画非客户区。
            // 不能返回 FALSE——那等于告诉系统「我没处理，你来」，反而会触发绘制。
            WM_NCACTIVATE => {
                NC_BLOCKED.fetch_add(1, Ordering::Relaxed);
                1
            }
            // 非客户区绘制请求：直接吞掉（返回 0 表示已处理）。
            WM_NCPAINT => {
                NC_BLOCKED.fetch_add(1, Ordering::Relaxed);
                0
            }
            // ---- 鼠标输入：事件驱动，替掉原来的 62.5Hz 轮询 ----
            //
            // 只记录状态并叫醒辅助线程，**仍然转发给原窗口过程**——
            // iced 的按钮要靠这些消息工作。
            WM_MOUSEMOVE => {
                // 第一次移动才挂 WM_MOUSELEAVE；否则光标离开时收不到通知，
                // HOVER 会永远停在 true。
                if !MOUSE_TRACKING.swap(true, Ordering::Relaxed) {
                    let mut track: TRACKMOUSEEVENT = unsafe { std::mem::zeroed() };
                    track.cbSize = std::mem::size_of::<TRACKMOUSEEVENT>() as u32;
                    track.dwFlags = TME_LEAVE;
                    track.hwndTrack = hwnd;
                    // SAFETY: track 已初始化；失败也只是收不到 leave，不影响其它逻辑。
                    unsafe { TrackMouseEvent(&mut track) };
                }
                HOVER.store(true, Ordering::Relaxed);
                super::wake();
                chain(hwnd, msg, wparam, lparam)
            }
            WM_MOUSELEAVE => {
                MOUSE_TRACKING.store(false, Ordering::Relaxed);
                HOVER.store(false, Ordering::Relaxed);
                super::wake();
                chain(hwnd, msg, wparam, lparam)
            }
            WM_LBUTTONDOWN => {
                HOVER.store(true, Ordering::Relaxed);
                BTN_DOWN.store(true, Ordering::Relaxed);
                PRESS_EDGE.store(true, Ordering::Relaxed);
                super::wake();
                chain(hwnd, msg, wparam, lparam)
            }
            WM_LBUTTONUP => {
                BTN_DOWN.store(false, Ordering::Relaxed);
                super::wake();
                chain(hwnd, msg, wparam, lparam)
            }
            _ => chain(hwnd, msg, wparam, lparam),
        }
    }

    /// 把消息原样交给 winit 装的窗口过程。
    ///
    /// `ORIG_WNDPROC` 由 `install_no_nc_paint` 在子类化前写入；取不到时返回 0
    /// （窗口正在销毁，没人需要这个结果）。
    fn chain(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let orig = ORIG_WNDPROC.get().copied().unwrap_or(0);
        if orig == 0 {
            return 0;
        }
        let proc: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(orig) };
        // SAFETY: proc 是有效的窗口过程指针（见上）。
        unsafe { CallWindowProcW(proc, hwnd, msg, wparam, lparam) }
    }

    /// 该不该往这个窗口上装 [`overlay_wndproc`]。
    ///
    /// 只看窗口**当前**的过程指针，不看任何「上一个窗口装过没有」的全局标志——
    /// 悬浮窗关掉再打开是全新的 HWND，带着 winit 的原始过程；而 `ORIG_WNDPROC`
    /// 仍是上一个窗口留下的值，拿它当「已装过」的证据就会漏装新窗口，于是失焦时
    /// 又冒出原生标题栏（实测：全新窗口 0 帧变化，关掉重开的窗口 300 帧变化、
    /// 峰值差 21.9）。也不能按 HWND 数值记账：系统会复用已释放的句柄值。
    ///
    /// `current == 0` 表示窗口还没建好；`current == ours` 是稳态（每 tick 都走这条）。
    fn needs_subclass(current: isize, ours: isize) -> bool {
        current != 0 && current != ours
    }

    /// 子类化悬浮窗，装上 [`overlay_wndproc`]。
    ///
    /// **必须在窗口创建好、winit 也装好自己的窗口过程之后再调**——所以在 `init`
    /// 里做，而不是 `spawn`。抢早了会被 winit 覆盖回去。
    ///
    /// 每个 tick 都会调用（见 [`State::tick`]），因此窗口过程万一被改回去也能自愈。
    fn install_no_nc_paint(hwnd: HWND) {
        if hwnd.is_null() {
            return;
        }
        // SAFETY: 句柄有效；GWLP_WNDPROC 是窗口过程指针，SetWindowLongPtrW 是标准做法。
        unsafe {
            let current = GetWindowLongPtrW(hwnd, GWLP_WNDPROC);
            let ours = overlay_wndproc as *const () as usize as isize;
            if !needs_subclass(current, ours) {
                return;
            }
            // 先取原过程再替换，顺序不能反。`ORIG_WNDPROC` 记的是 winit 的窗口过程，
            // 同一个窗口类下所有窗口共用；已设置过就保留原值，不必覆盖。
            let _ = ORIG_WNDPROC.set(current);
            let installed = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, ours);
            if super::trace_enabled() {
                eprintln!(
                    "[overlay_dock] subclassed wndproc hwnd={hwnd:?}: orig={current:#x} \
                     new={ours:#x} (返值 {installed:#x})"
                );
            }
        }
    }

    impl State {
        /// 接管一个新窗口。任务栏图标由创建时的 `skip_taskbar` 处理，这里不碰窗口样式。
        fn init(&mut self, hwnd: HWND) {
            self.hwnd = hwnd;
            self.size = (0, 0);
            self.ball = false;
            self.shape = None;
            self.want_ball = BALL_MODE.load(Ordering::Relaxed);
            self.dock = Dock::Free;
            self.drag = None;
            self.last_active = Instant::now();
            self.region = None;
            self.tween = None;
            self.slide = None;
            self.last_pos = (0, 0);
            self.last_region_check = Instant::now();
            // 换窗口时把事件状态清零：旧窗口的 HOVER / 按下状态对新窗口没有意义。
            super::HOVER.store(false, Ordering::Relaxed);
            super::BTN_DOWN.store(false, Ordering::Relaxed);
            super::PRESS_EDGE.store(false, Ordering::Relaxed);
            super::MOUSE_TRACKING.store(false, Ordering::Relaxed);
            // 关键：子类化窗口过程，拦住 WM_NCACTIVATE / WM_NCPAINT，
            // 从源头阻止系统在失焦时画那条原生标题栏。详见 overlay_wndproc。
            // 必须在这里（窗口已建好、winit 的过程已装好）做，不能更早。
            install_no_nc_paint(hwnd);
        }

        /// 下一次轮询前要睡多久。
        ///
        /// - 拖动 / 滑动 / 等 `window::resize`：8ms（连续位置更新，跟手）；
        /// - 其它：150ms 心跳。
        ///
        /// 悬停**不需要**更快的节奏：光标进出、按下抬起都是事件，会立刻把线程叫醒
        /// （见 [`super::wake`]）。鼠标停着不动时本来就没有东西要算。
        fn tick_interval(&self) -> Duration {
            if self.drag.is_some() || self.tween.is_some() || self.slide.is_some() {
                TICK_FAST
            } else {
                TICK_IDLE
            }
        }

        /// 开始一次贴边滑动（按时间插值，不阻塞 tick）。
        fn start_slide(&mut self, to: (i32, i32)) {
            let from = self.last_pos;
            if from == to {
                self.slide = None;
                return;
            }
            self.slide = Some(Slide {
                from,
                to,
                started: Instant::now(),
            });
        }

        fn scale(&self) -> f32 {
            // SAFETY: 句柄有效。
            let dpi = unsafe { GetDpiForWindow(self.hwnd) };
            if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
        }

        /// 某形态对应的窗口物理尺寸。
        fn target_size(&self, ball: bool) -> (i32, i32) {
            let scale = self.scale();
            let (w, h) = shape_size(ball);
            ((w * scale).round() as i32, (h * scale).round() as i32)
        }

        /// 按窗口实际尺寸反推它应该是哪种形态。
        ///
        /// 只认「足够接近某个目标尺寸」的情况（容差 [`SIZE_TOLERANCE`] 吸收 DPI 舍入）。
        /// 处在两者之间（`window::resize` 的过渡帧）时返回 `None`，由调用方保持上一次
        /// 的判定——**不能**改成「更接近哪个就取哪个」：那会在过渡帧提前换成目标形态的
        /// 区域，而窗口还没缩到位，正好造成「区域比窗口小、窗口被裁掉一大块」的闪烁。
        fn shape_for_size(&self, size: (i32, i32)) -> Option<bool> {
            for ball in [true, false] {
                let target = self.target_size(ball);
                if (size.0 - target.0).abs() <= SIZE_TOLERANCE
                    && (size.1 - target.1).abs() <= SIZE_TOLERANCE
                {
                    return Some(ball);
                }
            }
            None
        }

        /// 圆球裁成椭圆，卡片裁成圆角矩形。区域的所有权在 `SetWindowRgn` 之后归系统。
        ///
        /// `shape` 为 `None` 表示窗口尺寸正处在两种形态之间（`window::resize` 的过渡帧）：
        /// 这时装**整窗矩形**兜底，暂时没有圆角，但内容完整。绝不能继续沿用上一次的
        /// 小区域——那会用球的小椭圆去裁还没缩小的卡片窗口，把窗口裁掉一大块，
        /// 也就是用户看到的剧烈闪烁。
        ///
        /// **必须每 tick 校验，不能只在「尺寸变了」时重建**：`SetWindowRgn` 装的区域
        /// 不随窗口 resize 自动缩放，而窗口尺寸还会被别的东西改动（iced 的 resize、
        /// winit 处理 `WM_SIZE`、DPI 变化）。区域一旦与窗口不匹配，窗口就变回未裁剪的
        /// 矩形——正是用户看到的「时不时变成原始 UI」。所以这里读回当前区域的实际
        /// 包围盒，和期望值比对，不一致（或读不到）就重建。
        ///
        /// `bRedraw` 只在真正需要重画时置 1：每 tick 强制整窗重绘在软渲染下就是
        /// 「一直闪」的来源。裁剪区域变化本身会由系统触发必要的重绘。
        fn apply_region(&mut self, scale: f32, shape: Option<bool>) {
            let (w, h) = self.size;
            if w <= 0 || h <= 0 {
                return;
            }
            let want = ((w, h), shape);
            let spec_same = self.region == Some(want);
            if spec_same && self.region_is_intact() {
                return;
            }
            // `spec_same` 却走到这里，说明我们装过的区域被系统清掉或夹小了——
            // 这正是「时不时变成原始 UI」的直接来源，单独计数便于定位。
            // 规格真的变了（形态切换、窗口 resize）是正常路径，不计入。
            if spec_same {
                self.region_lost += 1;
                if self.region_lost <= 10 {
                    eprintln!(
                        "[overlay_dock] region lost #{}, rebuilding size={w}x{h} shape={shape:?}",
                        self.region_lost
                    );
                }
            }
            // SAFETY: 创建的区域立即交给 SetWindowRgn，不再自行释放。
            unsafe {
                let region = match shape {
                    None => CreateRectRgn(0, 0, w + 1, h + 1),
                    Some(true) => CreateEllipticRgn(0, 0, w + 1, h + 1),
                    Some(false) => {
                        let r = (crate::ui::epic_style::OVERLAY_RADIUS * scale).round() as i32 * 2;
                        CreateRoundRectRgn(0, 0, w + 1, h + 1, r, r)
                    }
                };
                if region.is_null() {
                    eprintln!("[overlay_dock] region create failed size={w}x{h} shape={shape:?}");
                    return;
                }
                // 首次接管、或形状（球 <-> 卡片）变化时立刻重画，否则新轮廓要等
                // 下一次窗口自身重绘才出现。仅因尺寸跟随而重建时，窗口会自己重画，
                // 不必再强制一次——每 tick 强制整窗重绘在软渲染下就是「一直闪」。
                let redraw = match self.region {
                    None => 1,
                    Some((_, prev)) if prev != shape => 1,
                    Some(_) => 0,
                };
                let ok = SetWindowRgn(self.hwnd, region, redraw);
                if ok == 0 {
                    DeleteObject(region);
                    let err = windows_sys::Win32::Foundation::GetLastError();
                    eprintln!("[overlay_dock] SetWindowRgn failed err={err} size={w}x{h}");
                    return;
                }
            }
            // 正常情况下区域一旦装上就保持完好，这里不会触发。若频繁触发，说明
            // 有别的代码在清除区域——那正是「时不时变成原始 UI」的来源，
            // 限流打印出来便于定位（正常时几乎不输出，不会拖慢主循环）。
            self.region_rebuilds += 1;
            // 规格变化（形态切换、窗口 resize）次数很少，全打；
            // 同规格重复重建才节流——那种情况正常时根本不该发生。
            if self.region_rebuilds <= 10 || self.region_rebuilds.is_multiple_of(200) {
                eprintln!(
                    "[overlay_dock] region #{} size={w}x{h} shape={shape:?}",
                    self.region_rebuilds
                );
            }
            self.region = Some(want);
        }

        /// 窗口当前装的裁剪区域是否还是我们上次装的那个。
        ///
        /// 系统在窗口尺寸变化时可能把区域丢掉（此时 `GetWindowRgn` 返回 `ERROR`），
        /// 或把它夹到新的窗口范围里。两种都算「不完整」，需要重建。
        fn region_is_intact(&self) -> bool {
            // SAFETY: 句柄有效；临时区域用完即删。
            unsafe {
                let probe = CreateRectRgn(0, 0, 0, 0);
                if probe.is_null() {
                    return false;
                }
                let kind = GetWindowRgn(self.hwnd, probe);
                // ERROR = 0：窗口没有区域（被系统丢弃）。
                let mut intact = kind != 0;
                if intact {
                    let mut box_rect = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    if GetRgnBox(probe, &mut box_rect) == 0 {
                        intact = false;
                    } else {
                        // 包围盒必须覆盖整个窗口；被夹小说明区域没跟上尺寸。
                        intact = box_rect.left <= 0
                            && box_rect.top <= 0
                            && box_rect.right >= self.size.0
                            && box_rect.bottom >= self.size.1;
                    }
                }
                DeleteObject(probe);
                intact
            }
        }

        /// 隐藏位置的外侧如果还有显示器，就不能贴这条边。
        fn edge_is_outermost(&self, rect: Rect, work: Rect, edge: Edge) -> bool {
            let (x, y) = match edge {
                Edge::Left => (work.left - 4, (rect.top + rect.bottom) / 2),
                Edge::Right => (work.right + 4, (rect.top + rect.bottom) / 2),
                Edge::Top => ((rect.left + rect.right) / 2, work.top - 4),
            };
            // SAFETY: 纯查询。
            unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL).is_null() }
        }

        fn sliver(&self, scale: f32) -> i32 {
            ((if self.ball { SLIVER_BALL } else { SLIVER_CARD }) * scale).round() as i32
        }

        fn tick(&mut self) {
            let now = Instant::now();

            // 1) 先推进贴边滑动：只改窗口位置，不参与这一帧的判定。
            if let Some(slide) = self.slide {
                if slide.finished(now) {
                    move_to(self.hwnd, slide.to.0, slide.to.1);
                    self.slide = None;
                } else {
                    let (x, y) = slide.position(now);
                    move_to(self.hwnd, x, y);
                }
            }

            ensure_topmost(self.hwnd);
            // 复查子类化：正常只在换窗口时要装（init 里已装一次），这里兜底。
            // 万一窗口过程被谁改回去（或 init 那次抢在 winit 之前、被覆盖了），
            // 一个 tick 之内就会补上，不会留下「失焦时冒出原生标题栏」。
            install_no_nc_paint(self.hwnd);

            let mut rect = window_rect(self.hwnd);
            let mut size = (rect.width(), rect.height());
            let mut pos = (rect.left, rect.top);
            // 窗口刚被移动过时，光标很可能没动——系统不一定会补发 WM_MOUSEMOVE，
            // 所以要重新问一次光标，否则滑出后 hover 状态是陈旧的。
            let moved = pos != self.last_pos;
            self.last_pos = pos;
            let want_ball = BALL_MODE.load(Ordering::Relaxed);
            let scale = self.scale();

            // 形态（球/卡片）**由实际尺寸决定**，不是由 BALL_MODE 决定。
            let mut shape = self.shape_for_size(size);

            // 形态切换：由辅助线程自己驱动一次补间（逐帧改窗口尺寸 + 圆角半径）。
            // 不再等 iced 的异步 `window::resize`——那个是瞬跳，没有过渡。
            if want_ball != self.want_ball {
                self.want_ball = want_ball;
                let target = self.target_size(want_ball);
                self.tween = Tween::retarget(self.tween, size, target, want_ball, scale, now);
                if self.tween.is_none() {
                    self.last_region_check = now;
                }
            }
            if let Some(tween) = self.tween {
                let (w, h, radius, finished) = tween.sample(now);
                // 圆角半径量化成 2 物理像素一档：档没变就沿用已装的区域，
                // 不再新建 GDI 对象。区域不随窗口 resize 自动缩放，所以
                // `resize_to` 与区域重建必须同帧发生——只跳过区域会让窗口
                // 先变大、右下角被旧区域裁掉一小块（见 `apply_region` 注释）。
                let key = radius / MORPH_RADIUS_STEP;
                let changed = tween.region_key != Some(key);
                // 末帧无条件执行：即使最后一帧恰好落在同一档，也要把窗口和
                // 区域推到精确终值，不能停在中间尺寸 / 中间半径。
                if changed || finished {
                    resize_to(self.hwnd, w, h);
                    // 中间帧用量化后的半径（台阶严格 ≤ 步长）；末帧用精确终值，
                    // 与随后 `apply_region` 装的最终形态半径一致。
                    let applied_radius = if finished {
                        radius
                    } else {
                        key * MORPH_RADIUS_STEP
                    };
                    apply_morph_region(self.hwnd, w, h, applied_radius);
                    if let Some(active) = self.tween.as_mut() {
                        active.region_key = Some(key);
                    }
                }
                if finished {
                    // 末帧 resize_to 刚把窗口拉到终值，必须重读当前矩形/尺寸/形态，
                    // 否则紧接着的 apply_region 会用缩放前的过渡尺寸和 shape=None 把最终圆角覆写成直角矩形。
                    self.tween = None;
                    rect = window_rect(self.hwnd);
                    size = (rect.width(), rect.height());
                    pos = (rect.left, rect.top);
                    shape = self.shape_for_size(size);
                }
            }

            let shape_changed = size != self.size || shape != self.shape;
            self.size = size;
            self.shape = shape;
            // 过渡帧保持上一次的形态判定（用于贴边宽度、单击判定等几何逻辑）。
            if let Some(ball) = shape {
                self.ball = ball;
            }
            // 区域：尺寸/形态变了立即重建；否则每 REGION_RECHECK 复查一次。
            // 补间期间区域由 `apply_morph_region` 逐帧负责；结束后再走正常路径。
            if self.tween.is_none() && (shape_changed || now >= self.last_region_check) {
                self.last_region_check = now + REGION_RECHECK;
                self.apply_region(scale, shape);
            }

            // 2) 指针状态。
            //
            // 悬停/按下/抬起由窗口过程事件维护（见 overlay_wndproc），不再 62.5Hz 轮询。
            // 任一指针意图或隐藏贴边态（需检测 HOVER_SLIVER 外扩热区）都必须读取真实光标，
            // 绝不把哨兵值 `(i32::MIN, i32::MIN)` 交给拖动或单击逻辑。
            let need_cursor = super::HOVER.load(Ordering::Relaxed)
                || super::DRAG_ARMED.load(Ordering::Relaxed)
                || super::BTN_DOWN.load(Ordering::Relaxed)
                || super::PRESS_EDGE.load(Ordering::Relaxed)
                || matches!(self.dock, Dock::Docked { hidden: true, .. })
                || moved
                || self.drag.is_some()
                || self.slide.is_some();
            let cursor = if need_cursor {
                cursor()
            } else {
                (i32::MIN, i32::MIN)
            };
            let hovered = rect.contains(cursor.0, cursor.1, 3);
            // 拖动中左键的真实状态以系统为准：松手可能发生在窗口外，
            // 这时收不到 WM_LBUTTONUP。
            let down = if self.drag.is_some() {
                // 最高位是「此刻是否按下」，可靠（最低位的边沿位才不可靠）。
                button_state().0
            } else {
                super::BTN_DOWN.load(Ordering::Relaxed)
            };

            // 形状 / 尺寸变化（圆球 <-> 卡片）：上面已用新尺寸重设窗口区域，
            // 这里只需把窗口拉回屏幕内。
            if shape_changed {
                match self.dock {
                    Dock::Free => {
                        let work = work_area(self.hwnd);
                        let (x, y) = clamp_into(size, pos, work);
                        if (x, y) != pos {
                            move_to(self.hwnd, x, y);
                        }
                    }
                    Dock::Docked { edge, .. } => {
                        // 贴边状态下换形态：直接以新尺寸完全露出。
                        let work = work_area(self.hwnd);
                        let (x, y) = flush_pos(size, pos, work, edge);
                        move_to(self.hwnd, x, y);
                        self.dock = Dock::Docked {
                            edge,
                            hidden: false,
                        };
                    }
                }
                self.last_active = now;
                return;
            }

            // 空闲判定：悬停不再重置空闲计时（见旧注释：人真要交互会点、会拖）。
            if down || self.drag.is_some() {
                self.last_active = now;
            }

            // 按下上升沿无论哪种形态都先消费掉，避免残留到下一次按下。
            let pressed = super::PRESS_EDGE.swap(false, Ordering::AcqRel);
            if self.ball {
                self.ball_pointer(rect, cursor, down, hovered, pressed, scale);
            } else {
                self.card_pointer(rect, cursor, down, hovered, scale);
            }

            let at = pos;
            match self.dock {
                Dock::Free => {
                    let idle = now.duration_since(self.last_active);
                    if !down && self.drag.is_none() && idle > IDLE_BEFORE_DOCK {
                        let work = work_area(self.hwnd);
                        let threshold = (EDGE_THRESHOLD * scale).round() as i32;
                        if let Some(edge) = nearest_edge(rect, work, threshold)
                            && self.edge_is_outermost(rect, work, edge)
                        {
                            let target = hidden_pos(size, at, work, edge, self.sliver(scale));
                            self.start_slide(target);
                            self.dock = Dock::Docked { edge, hidden: true };
                        }
                    }
                }
                Dock::Docked { edge, hidden: true } => {
                    // 只认露出的那条窄边，而不是整张（大部分在屏外的）窗口矩形。
                    let work = work_area(self.hwnd);
                    let hotspot = sliver_hotspot_rect(
                        rect,
                        work,
                        edge,
                        self.sliver(scale) + (HOVER_SLIVER * scale).round() as i32,
                    );
                    if hotspot.contains(cursor.0, cursor.1, 0) {
                        let target = flush_pos(size, at, work, edge);
                        self.start_slide(target);
                        self.dock = Dock::Docked {
                            edge,
                            hidden: false,
                        };
                        self.last_active = Instant::now();
                    }
                }
                Dock::Docked {
                    edge,
                    hidden: false,
                } => {
                    let work = work_area(self.hwnd);
                    let flush = flush_pos(size, at, work, edge);
                    let away = (8.0 * scale) as i32;
                    if (at.0 - flush.0).abs() > away || (at.1 - flush.1).abs() > away {
                        // 被拖离边缘：取消贴边。
                        self.dock = Dock::Free;
                    } else if !hovered
                        && !down
                        && now.duration_since(self.last_active) > IDLE_BEFORE_REHIDE
                    {
                        let target = hidden_pos(size, at, work, edge, self.sliver(scale));
                        self.start_slide(target);
                        self.dock = Dock::Docked { edge, hidden: true };
                    }
                }
            }
        }

        /// 卡片拖动。
        ///
        /// **为什么不用 `window::drag`**（原来的做法）：它走的是 Win32
        /// `WM_NCLBUTTONDOWN` + `HTCAPTION`，也就是系统的**模态移动循环**。两个后果：
        ///
        /// 1. **拖动期间程序完全停止重绘**——模态循环独占消息处理，iced 拿不到
        ///    `RedrawRequested`，窗口内容整段拖动期间是冻结的。
        /// 2. **只认标题栏语义区域**。卡片是 `decorations: false`，没有真正的标题栏。
        ///
        /// 改由辅助线程按 8ms 的 tick 直接 `SetWindowPos`，跟圆球拖动走同一条路：
        /// 跟手，且不阻塞渲染。授权由 UI 侧给（[`super::arm_drag`]）：
        /// 卡片上有按钮，不能「按在窗口里就算拖」。
        fn card_pointer(
            &mut self,
            rect: Rect,
            cursor: (i32, i32),
            down: bool,
            hovered: bool,
            scale: f32,
        ) {
            let trace = super::trace_enabled();
            // 一次性令牌：UI 已判定这一下没落在任何控件上。起点取「消费令牌时的光标」。
            if super::take_drag_arm() && self.drag.is_none() {
                if trace {
                    eprintln!(
                        "[overlay_dock] card drag armed cursor={cursor:?} rect=({},{})-({},{})",
                        rect.left, rect.top, rect.right, rect.bottom
                    );
                }
                self.drag = Some(Drag {
                    cursor0: cursor,
                    pos0: (rect.left, rect.top),
                    moved: false,
                });
            }
            let Some(mut drag) = self.drag else {
                return;
            };
            if down {
                let dx = i64::from(cursor.0) - i64::from(drag.cursor0.0);
                let dy = i64::from(cursor.1) - i64::from(drag.cursor0.1);
                // 拖动阈值按逻辑像素算：6 逻辑像素在高 DPI 下也是 6 逻辑像素，
                // 不会出现「3 逻辑像素就开始拖」。
                let slop = i64::from((6.0 * scale) as i32);
                if !drag.moved && dx * dx + dy * dy > slop * slop {
                    drag.moved = true;
                    // 一旦开始拖动就脱离贴边状态。
                    self.dock = Dock::Free;
                }
                if drag.moved {
                    move_to(
                        self.hwnd,
                        drag.pos0.0.saturating_add(dx as i32),
                        drag.pos0.1.saturating_add(dy as i32),
                    );
                }
                self.drag = Some(drag);
            } else {
                if trace {
                    eprintln!(
                        "[overlay_dock] card release cursor={cursor:?} hovered={hovered} moved={}",
                        drag.moved
                    );
                }
                self.drag = None;
            }
        }

        /// 圆球拖动与单击。
        ///
        /// 按下上升沿来自窗口过程（`WM_LBUTTONDOWN` → `PRESS_EDGE`），不再读
        /// `GetAsyncKeyState` 的最低位——那个边沿位是全局、读取即清除的，会被别的
        /// 程序抢走（未带焦点的悬浮球按下时尤其明显，表现为「先点一下才能拖」）。
        /// 松手可能发生在窗口外（收不到 `WM_LBUTTONUP`），所以拖动期间仍看系统按键状态。
        fn ball_pointer(
            &mut self,
            rect: Rect,
            cursor: (i32, i32),
            down: bool,
            hovered: bool,
            pressed: bool,
            scale: f32,
        ) {
            let trace = super::trace_enabled();
            if pressed && self.drag.is_none() && hovered {
                if trace {
                    eprintln!(
                        "[overlay_dock] press cursor={cursor:?} rect=({},{})-({},{}) hovered={hovered}",
                        rect.left, rect.top, rect.right, rect.bottom
                    );
                }
                self.drag = Some(Drag {
                    cursor0: cursor,
                    pos0: (rect.left, rect.top),
                    moved: false,
                });
            }
            let Some(mut drag) = self.drag else {
                return;
            };
            if down {
                let dx = i64::from(cursor.0) - i64::from(drag.cursor0.0);
                let dy = i64::from(cursor.1) - i64::from(drag.cursor0.1);
                let slop = i64::from((6.0 * scale) as i32);
                if !drag.moved && dx * dx + dy * dy > slop * slop {
                    drag.moved = true;
                    // 一旦开始拖动就脱离贴边状态。
                    self.dock = Dock::Free;
                }
                if drag.moved {
                    move_to(
                        self.hwnd,
                        drag.pos0.0.saturating_add(dx as i32),
                        drag.pos0.1.saturating_add(dy as i32),
                    );
                }
                self.drag = Some(drag);
            } else {
                // 单击成立的条件：按下起点在球内，**抬起时仍在球内**、且没拖动。
                let fired = !drag.moved && hovered;
                if trace {
                    eprintln!(
                        "[overlay_dock] release cursor={cursor:?} hovered={hovered} moved={} -> click={fired}",
                        drag.moved
                    );
                }
                if fired {
                    super::notify_click();
                }
                self.drag = None;
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{
            Duration, Instant, MORPH_RADIUS_STEP, Tween, needs_subclass, overlay_wndproc,
            press_edge,
        };

        #[test]
        fn reversing_morph_keeps_the_visible_radius_and_lands_exactly() {
            let now = Instant::now();
            let card = (312, 176);
            let ball = (80, 80);
            let mut tween = Tween::retarget(None, card, ball, true, 1., now).unwrap();
            tween.duration_ms = 160.;
            let mid = now + Duration::from_millis(40);
            let (w, h, radius, finished) = tween.sample(mid);
            assert!(!finished);
            let key = radius / MORPH_RADIUS_STEP;
            tween.region_key = Some(key);
            let mut reversed = Tween::retarget(Some(tween), (w, h), card, false, 1., mid).unwrap();
            reversed.duration_ms = 160.;
            assert_eq!(reversed.sample(mid), (w, h, key * MORPH_RADIUS_STEP, false));
            let end = mid + Duration::from_millis(200);
            assert_eq!(
                reversed.sample(end),
                (card.0, card.1, reversed.end_radius, true)
            );
            assert!(Tween::retarget(Some(tween), card, card, false, 1., now).is_none());
        }

        /// 起拖不能依赖 `GetAsyncKeyState` 的最低位。
        ///
        /// 那个「最近按过」位是全局、读取即清除的，微软文档明说不可靠、会漏报
        /// （会被别的程序抢先读走）。悬浮球未带焦点时按下鼠标，位落到刚被激活的前台
        /// 窗口手里，本线程读到 false——用户报的就是「收纳成球后要先点一下才能拖」。
        /// 所以主判据必须是自己比较前后状态算出的上升沿。
        #[test]
        fn a_press_is_detected_even_when_the_async_edge_bit_is_stolen() {
            // 失焦后第一次按下：边沿位被别人读走（false），但前后状态差分照样认出来。
            assert!(press_edge(false, true, false));
            // 一直按着不放：不是新的一次按下，不能反复起拖。
            assert!(!press_edge(true, true, false));
            // 松开了：也不是按下。
            assert!(!press_edge(true, false, false));
            assert!(!press_edge(false, false, false));
            // 极快点击（按下与抬起落在同一 tick）：只有边沿位能看出来。
            assert!(press_edge(false, false, true));
        }

        /// 重开的悬浮窗必须重新子类化。
        ///
        /// 曾经拿「`ORIG_WNDPROC` 是否已设置」当「装过没有」的证据：关掉悬浮窗再打开
        /// 会创建**新 HWND**，而那个全局值仍是上一个窗口留下的，于是新窗口被误判成
        /// 「已装过」而漏装，失焦时系统照旧画出原生标题栏（实测 300 帧变化、峰值差
        /// 21.9；全新打开的窗口则是 0 帧变化）。判定必须基于窗口**当前**的过程指针。
        #[test]
        fn a_reopened_window_is_subclassed_again() {
            let ours = overlay_wndproc as *const () as usize as isize;
            // winit 自己装的过程：新窗口、以及关掉后重开的窗口，都是这个值，都必须装。
            let winit_proc = 0x7ff6_c1b1_4b80_isize;
            assert!(needs_subclass(winit_proc, ours));
            // 已经是我们自己的过程：稳态，每 tick 复查时不该重复装。
            assert!(!needs_subclass(ours, ours));
            // 窗口还没建好：装不了。
            assert!(!needs_subclass(0, ours));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };

    fn rect(left: i32, top: i32, w: i32, h: i32) -> Rect {
        Rect {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    #[test]
    fn nearest_edge_picks_the_closest_within_threshold() {
        assert_eq!(
            nearest_edge(rect(10, 400, 300, 200), WORK, 32),
            Some(Edge::Left)
        );
        assert_eq!(
            nearest_edge(rect(1610, 400, 300, 200), WORK, 32),
            Some(Edge::Right)
        );
        assert_eq!(
            nearest_edge(rect(800, 12, 300, 200), WORK, 32),
            Some(Edge::Top)
        );
        // 离每条边都远：不贴边。
        assert_eq!(nearest_edge(rect(800, 400, 300, 200), WORK, 32), None);
        // 底边不参与贴边（任务栏一侧，滑出去会和任务栏打架）。
        assert_eq!(nearest_edge(rect(800, 830, 300, 200), WORK, 32), None);
    }

    #[test]
    fn partially_offscreen_window_still_counts_as_docked_to_that_edge() {
        assert_eq!(
            nearest_edge(rect(-250, 300, 300, 200), WORK, 32),
            Some(Edge::Left)
        );
    }

    #[test]
    fn hidden_position_leaves_only_a_sliver_on_screen() {
        let size = (300, 200);
        assert_eq!(
            hidden_pos(size, (10, 400), WORK, Edge::Left, 8),
            (-292, 400)
        );
        assert_eq!(
            hidden_pos(size, (1610, 400), WORK, Edge::Right, 8),
            (1912, 400)
        );
        assert_eq!(hidden_pos(size, (800, 12), WORK, Edge::Top, 8), (800, -192));
    }

    #[test]
    fn flush_position_touches_the_edge_and_stays_inside_the_screen() {
        let size = (300, 200);
        assert_eq!(flush_pos(size, (10, 400), WORK, Edge::Left), (0, 400));
        assert_eq!(flush_pos(size, (1610, 400), WORK, Edge::Right), (1620, 400));
        // 沿边方向越界时夹回屏幕内。
        assert_eq!(flush_pos(size, (10, 5000), WORK, Edge::Left), (0, 840));
        assert_eq!(flush_pos(size, (5000, 12), WORK, Edge::Top), (1620, 0));
    }

    #[test]
    fn clamp_into_pulls_an_expanded_window_back_on_screen() {
        // 圆球贴在右下角展开成卡片：右/下超出的部分被拉回。
        assert_eq!(clamp_into((300, 200), (1880, 1000), WORK), (1620, 840));
        assert_eq!(clamp_into((300, 200), (100, 100), WORK), (100, 100));
        assert_eq!(clamp_into((300, 200), (-50, -20), WORK), (0, 0));
    }

    #[test]
    fn oversized_window_does_not_panic_when_clamping() {
        let size = (3000, 2000);
        assert_eq!(flush_pos(size, (50, 50), WORK, Edge::Left), (0, 0));
    }

    #[test]
    fn contains_respects_margin() {
        let r = rect(100, 100, 50, 50);
        assert!(r.contains(100, 100, 0));
        assert!(!r.contains(99, 100, 0));
        assert!(r.contains(98, 100, 3));
    }

    /// 隐藏态的悬停热区只能是露出的那条窄边。
    ///
    /// 旧实现直接用整张窗口矩形（含屏幕外部分）当热区，鼠标在屏幕另一侧
    /// 接近隐形边界时也会把窗口唤出——表现是「明明没碰那条边它自己滑出来了」。
    /// 热区必须贴着 work 边、宽度约等于 sliver，超出部分不响应。
    #[test]
    fn sliver_hotspot_is_only_the_exposed_strip() {
        // 向右贴边已隐藏的卡片：露出右边缘 14px（SLIVER_CARD 8 + HOVER_SLIVER 6）。
        let hidden_card = rect(1912, 300, 300, 176); // 大部分在屏外
        let hot = sliver_hotspot_rect(hidden_card, WORK, Edge::Right, 14);
        // 热区被夹在屏幕内：右缘贴 work.right，左缘是窗口自身的 left
        // （窗口露出的部分本来就只有 8px < sliver 14，所以取窗口边界而不是 work.right-14）。
        assert_eq!(hot.right, WORK.right);
        assert_eq!(hot.left, hidden_card.left);
        // 热区内唤醒（窗口实际露出的 8px 范围里）。
        assert!(hot.contains(1915, 400, 0));
        // 窗口隐形投影（left 以左的部分）不唤醒。
        assert!(!hot.contains(hidden_card.left - 1, 400, 0));
        // 屏幕外坐标不唤醒。
        assert!(!hot.contains(WORK.right + 10, 400, 0));
        // 热区沿边方向也夹在窗口范围内（top/bottom 是窗口自身）。
        assert_eq!(hot.top, hidden_card.top);
        assert_eq!(hot.bottom, hidden_card.bottom);

        // 向左贴边：露出左缘 8px。
        let hidden_left = rect(-292, 300, 300, 176); // right=8
        let hot = sliver_hotspot_rect(hidden_left, WORK, Edge::Left, 14);
        assert_eq!(hot.left, WORK.left);
        assert_eq!(hot.right, hidden_left.right);
        assert!(hot.contains(WORK.left + 4, 400, 0));
        assert!(!hot.contains(hidden_left.right + 5, 400, 0));

        // 向上贴边：露出顶缘 16px（这里窗口高度 176、top=-160，露出 16px > sliver 14）。
        let hidden_top = rect(400, -160, 300, 176); // bottom=16
        let hot = sliver_hotspot_rect(hidden_top, WORK, Edge::Top, 14);
        assert_eq!(hot.top, WORK.top);
        assert_eq!(hot.bottom, WORK.top + 14);
        assert!(hot.contains(500, WORK.top + 7, 0));
        assert!(!hot.contains(500, WORK.top + 15, 0));
    }
}
