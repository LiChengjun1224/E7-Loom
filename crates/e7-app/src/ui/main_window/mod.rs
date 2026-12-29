//! 主界面：把 `e7-core` 的 runner 接到 iced 上。
//!
//! 采用 `iced::daemon`（多窗口）架构：
//! - **主窗口**：控制面板 + 任务概览与运行诊断；
//! - **悬浮统计窗**：运行时可开一个无边框、置顶、透明的小窗，只显示关键统计，
//!   对应 Python 版运行中隐藏主窗口并显示统计悬浮层的行为。
//!
//! runner 跑在后台线程里，UI 线程只通过 `Arc<Mutex<RunnerShared>>` 读快照，
//! 避免把耗时的截图/识别放进渲染线程。
//!
//! 本文件只放共享类型与常量；`ShopBotApp` 的实现按职责拆进同目录下的子模块。
//! 子模块是本模块的后代，可直接访问结构体的私有字段，无需放宽可见性。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::epic_style::{self as epic, ButtonKind};
use super::overlay_dock;
use crate::diagnostics::{self, DoctorReport, ExportReport};
use e7_core::config::{BotConfig, MainWindowGeometry, StopConditions};
use e7_core::forge::{Forge, Metrics, Observation, Options, Scene};
use e7_core::runner::{AutomationRunner, RunnerEvent, StatsDelta};
use e7_core::state_machine::context::ActionAuditEntry;
use e7_core::stats::RunStats;
use iced::futures::channel::mpsc;
use iced::futures::{Stream, StreamExt};
use iced::widget::{
    Column, Space, container, image, mouse_area, row, scrollable, stack, text, text_input, toggler,
};
use iced::window::{self, Level, Position};
use iced::{Element, Length, Point as IcedPoint, Size, Subscription, Task, Theme};

/// 统计页紧凑日志只显示最近这么多条。
///
/// **这是运行中卡顿的主因**，实测：统计页 31% 单核，切到没有日志的诊断页只剩 9%。
/// 日志一来，每行位置上的文字都变了，iced 要把整个面板重新整形（中文很贵）并重绘。
/// 渲染 60 行 = 180 段文字，14 行 = 42 段，开销按比例降；
/// 完整记录在「全部日志」窗口里看（那里是追加式、位置稳定，且只在打开时才有成本）。
const COMPACT_LOG_LINES: usize = 14;

/// 分段控件里每个标签的固定尺寸（逻辑像素）。
const TAB_W: f32 = 112.0;
const TAB_H: f32 = 34.0;
/// 主窗口左侧栏宽度。
const SIDEBAR_WIDTH: u16 = 316;
const MAIN_TITLE: &str = "E7-Loom";
/// 日志面板保留的最大条数。
const MAX_LOG_LINES: usize = 500;
/// 主窗口初始尺寸。
const MAIN_WINDOW_SIZE: (f32, f32) = (1220.0, 760.0);
/// 悬浮统计窗尺寸。
///
/// 高度按内容实测（tiny-skia + 中文字形行高 ~1.5×字号）：内边距 20 + 状态行 ~22 +
/// 三格指标 ~52 + 底行 ~16 + 控制按钮 ~36 + 间距 9×3 ≈ 173，给 176 留 3px 余量。
/// 旧值 164 里控制按钮只能显示半截（「开始委托」按钮上缘被裁，看起来像没按钮）。
/// 宽度 312 比 300 多留一格指标卡的呼吸量，三个 4 位数字也不再换行。
///
/// 实际数值定义在 [`overlay_dock::CARD_SIZE`]：辅助线程要用它判断「窗口当前是哪种形态」
/// （见 `overlay_dock` 的 `shape_for_size`），两处各写一份迟早会漂移。
const OVERLAY_WINDOW_SIZE: (f32, f32) = overlay_dock::CARD_SIZE;
/// 悬浮窗收起成圆球后的直径。
///
/// 取 80 而不取 76：椭圆裁剪在奇数像素上会偏半像素显得略扁，偶数直径对称；
/// 同时 80×80 的触控面积比 76 大约 11%，单击命中更宽松。
/// 悬浮窗的窗口标题。辅助线程（`overlay_dock`）靠它找到窗口，所以必须唯一、固定。
const OVERLAY_TITLE: &str = "E7-Loom 悬浮窗";

// ---------------------------------------------------------------------------
// 后台共享状态
// ---------------------------------------------------------------------------

/// 后台线程与 UI 线程之间共享的运行快照。
#[derive(Debug, Default)]
pub struct RunnerShared {
    metrics: Metrics,
    pub running: bool,
    pub paused: bool,
    pub stop_requested: bool,
    pub park_requested: bool,
    pub parked: bool,
    parking: bool,
    pub stats: RunStats,
    pub last_state: String,
    /// 每条记录都带上 `HH:MM:SS` 时间戳，便于事后复盘。
    pub logs: Vec<LogLine>,
    /// 结束原因；`Some` 表示线程已退出。
    pub finished: Option<String>,
    /// 运行模式描述（模拟 / 真实）。
    pub mode: String,
    /// 最近一次窗口尺寸（真实模式）。
    pub window_size: Option<(u32, u32)>,
    /// 运行期间出现的最近一条错误。
    pub last_error: Option<String>,
    pub action_audit: Vec<ActionAuditEntry>,
    /// 变更计数：**任何**写入都必须在同一个锁块里调用 [`RunnerShared::bump`]，
    /// UI 侧靠它判断快照有没有变，从而在空闲时跳过整份克隆和页面重建。
    /// 用 `pub` 只是为了让各写方的锁块都能调到，外部不应读它做别的用途。
    pub revision: u64,
}

impl RunnerShared {
    /// 标记快照已变更并唤醒 UI。所有写入点都必须调用，否则界面会「卡住不刷新」。
    pub fn bump(&mut self) {
        trim_logs(&mut self.logs);
        self.revision = self.revision.wrapping_add(1);
        notify_ui();
    }
}

// ---------------------------------------------------------------------------
// 后台 → UI 的唤醒通道
// ---------------------------------------------------------------------------
//
// 旧实现是 UI 每 800ms 轮询一次：数字平均晚 400ms、最坏晚 800ms 才出现，
// 点「暂停/停止」后状态也要等下一次轮询才变——这就是「高延迟」的来源。
// 现在由写方在 `bump()` 时推一个信号，UI 立即同步。
//
// `PENDING` 做合并：UI 还没处理上一个信号时，后续 bump 不再发送，
// 所以无论 runner 跑多快，UI 每帧最多同步一次，不会被消息淹没。

struct Notifier {
    tx: mpsc::UnboundedSender<()>,
    rx: Mutex<Option<mpsc::UnboundedReceiver<()>>>,
}

static PENDING: AtomicBool = AtomicBool::new(false);

fn notifier() -> &'static Notifier {
    static NOTIFIER: OnceLock<Notifier> = OnceLock::new();
    NOTIFIER.get_or_init(|| {
        let (tx, rx) = mpsc::unbounded();
        Notifier {
            tx,
            rx: Mutex::new(Some(rx)),
        }
    })
}

fn notify_ui() {
    if !PENDING.swap(true, Ordering::AcqRel) {
        let _ = notifier().tx.unbounded_send(());
    }
}

/// 订阅流：只会被 iced 启动一次（`Subscription::run` 按函数指针去重），
/// 因此接收端只需 `take` 一次。
fn runner_updates() -> impl Stream<Item = Message> {
    let rx = notifier().rx.lock().ok().and_then(|mut slot| slot.take());
    // 节流：信号到达立即放行（点击后的状态变化零延迟），放行后、等下一个信号前
    // 先歇 UI_SYNC_MIN_GAP；期间的写入由 PENDING 合并成一个信号。
    // 不节流时模拟模式 60ms 一个 tick，整窗软渲染约 16 帧/秒，运行中吃掉 ~25% 单核。
    iced::futures::stream::unfold((rx, false), |(rx, throttle)| async move {
        let mut rx = rx?;
        if throttle {
            tokio::time::sleep(UI_SYNC_MIN_GAP).await;
        }
        rx.next()
            .await
            .map(|()| (Message::RunnerUpdated, (Some(rx), true)))
    })
}

/// 圆球单击事件流：辅助线程一检测到单击就推一个 `()`，UI 立刻展开卡片。
///
/// 旧实现是 `time::every(60ms)` 轮询一个原子量：球态下 16.7 次/秒的 UI 消息，
/// 而 iced 在定时器到期时会对**所有窗口** `request_redraw`，代价远大于取回的那个 bool。
fn overlay_clicks() -> impl Stream<Item = Message> {
    let rx = overlay_dock::take_click_receiver();
    iced::futures::stream::unfold(rx, |mut rx| async move {
        rx.next().await.map(|()| (Message::OverlayBallClicked, rx))
    })
}

/// 两次 UI 同步之间的最小间隔，见 [`runner_updates`]。
const UI_SYNC_MIN_GAP: Duration = Duration::from_millis(400);

type Shared = Arc<Mutex<RunnerShared>>;

/// 一条带时间戳的日志。
///
/// 字段用 `Arc<str>` 而不是 `String`：快照每轮都要整份克隆，日志面板最多留
/// [`MAX_LOG_LINES`] 条，`String` 的深拷贝会让每次轮询白白做上千次堆分配，
/// 而 `Arc<str>` 的克隆只是加一次引用计数。
#[derive(Debug, Clone)]
pub struct LogLine {
    /// `HH:MM:SS` 本地时间。
    pub stamp: Arc<str>,
    pub message: Arc<str>,
}

fn trim_logs(logs: &mut Vec<LogLine>) {
    let overflow = logs.len().saturating_sub(MAX_LOG_LINES);
    if overflow != 0 {
        logs.drain(..overflow);
    }
}

impl LogLine {
    fn now(message: String) -> Self {
        Self {
            stamp: local_hhmmss().into(),
            message: message.into(),
        }
    }
}

/// 本地时区 `HH:MM:SS`。
///
/// 只为日志打秒级时间戳，没引入 `chrono`/`time`：Windows 下直接调
/// `GetLocalTime`（项目已经依赖 `windows-sys`），其他平台走 UTC 近似，
/// 反正本应用主要跑在 Windows 上。
fn local_hhmmss() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::SYSTEMTIME;
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        // SAFETY: `GetLocalTime` 只写不读，传入零初始化结构体合法。
        let st: SYSTEMTIME = unsafe {
            let mut value = std::mem::zeroed();
            GetLocalTime(&mut value);
            value
        };
        format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
    }
    #[cfg(not(windows))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let h = (secs / 3600) % 24;
        let m = (secs / 60) % 60;
        let s = secs % 60;
        format!("{h:02}:{m:02}:{s:02}")
    }
}

/// UI 侧使用的快照（从共享状态拷贝出来，避免持锁渲染）。
struct UiSnapshot {
    metrics: Metrics,
    paused: bool,
    stats: RunStats,
    last_state: String,
    logs: Vec<LogLine>,
    finished: Option<String>,
    mode: String,
    window_size: Option<(u32, u32)>,
    last_error: Option<String>,
}

impl RunnerShared {
    fn take_snapshot(&mut self) -> UiSnapshot {
        UiSnapshot {
            metrics: self.metrics,
            paused: self.paused,
            stats: self.stats.clone(),
            last_state: self.last_state.clone(),
            logs: std::mem::take(&mut self.logs),
            finished: self.finished.clone(),
            mode: self.mode.clone(),
            window_size: self.window_size,
            last_error: self.last_error.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// 消息
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum Message {
    Gear(fitting::Event),
    ForgeMode(bool),
    ForgeOption(ForgeSetting, bool),
    SellThreshold(String),
    Preview,
    #[cfg(windows)]
    MirrorFailed(u64, i32),
    PreviewReady(
        u64,
        u64,
        Result<(DoctorReport, Option<image::Handle>), String>,
    ),
    // 主窗口/悬浮窗生命周期
    MainWindowOpened(window::Id),
    OverlayWindowOpened(window::Id),
    ShowOverlay,
    HideOverlay,
    /// 悬浮窗：收起成圆球 / 展开成卡片。
    SetOverlayBall(bool),
    /// 按住悬浮卡片的标题行拖动窗口。
    DragOverlay,
    /// 圆球被单击（辅助线程检测，事件驱动，见 [`overlay_clicks`]）。
    OverlayBallClicked,
    ShowLogDetails,
    ShowDiagnostics,
    Dismiss,
    FilterPanel(String),
    ShowWindowPicker,
    WindowCloseRequested(window::Id),
    MainWindowMoved(IcedPoint),
    MainWindowResized(Size),
    MainWindowUnfocused,

    // 控制面板
    Start,
    RestartElevated,
    Stop,
    TogglePark,
    TogglePause,
    ToggleFakeMode(bool),
    ToggleFriendship(bool),
    ToggleForeground(bool),
    SelectPage(Page),
    /// 首帧已经画好：把主窗口显示出来。
    RevealMain,

    // 停止条件
    ApplyRefreshPreset(RefreshPreset),
    MysticTargetChanged(String),
    CovenantTargetChanged(String),
    MaxRefreshesChanged(String),
    MaxSkystonesChanged(String),

    // 窗口选择
    SelectWindow(u64),

    /// 后台快照有变更（事件驱动，见 [`runner_updates`]）。
    RunnerUpdated,
    ExportDiagnostics,
    ExportFinished(Result<ExportReport, String>),
    OpenExport,
    /// 运行中每秒一次，只用于刷新「已运行」计时。
    ClockTick,
}

/// 右侧页面。
///
/// **没有「坐标校准」页**：动作坐标由「实时识别 → 本轮学到 → 用户校准 →
/// 安卓坐标 → 比例兜底」五级链解析，用户不需要（也不应该）手工填像素坐标。
/// 内置的比例锚点已用真实截图验证过（见 `e7-vision/tests/ratio_anchor_consistency.rs`）。
/// `profile.json` 里仍保留 `calibration` 段以便与 Python 版互通，
/// 但界面上不再暴露——那是给排障用的后门，不是给用户的必填项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Stats,
    Gear,
    Library,
}

impl Page {
    fn label(self) -> &'static str {
        match self {
            Self::Stats => "任务概览",
            Self::Gear => "智能配装",
            Self::Library => "资源库",
        }
    }

    const ALL: [Page; 3] = [Page::Stats, Page::Gear, Page::Library];
}

// ---------------------------------------------------------------------------
// 应用状态
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshPreset {
    Refreshes(u32),
    Skystones(u32),
}

#[derive(Debug, Clone, Copy)]
pub enum ForgeSetting {
    Upgrade,
    Fever,
    Claim,
    Challenge,
    Sell,
}

pub struct ShopBotApp {
    fitting: fitting::Fitting,
    forge_mode: bool,
    forge: Options,
    sell_threshold: String,
    metrics: Metrics,
    preview: Option<image::Handle>,
    preview_busy: bool,
    main_hwnd: usize,
    mirror_failed: bool,
    preview_seq: u64,
    close_wait_started: Option<Instant>,
    profile_path: Option<PathBuf>,
    main_bounds: Option<MainWindowGeometry>,
    config: BotConfig,
    shared: Shared,
    theme: Theme,
    assets: UiAssets,
    status: String,
    paused: bool,
    /// 本次运行开始时刻；`None` 表示未在运行。
    started_at: Option<Instant>,
    /// 最近一次运行的时长（运行结束后保留显示）。
    elapsed: Duration,
    page: Page,

    main_window: Option<window::Id>,
    overlay_window: Option<window::Id>,
    overlay_ball: bool,
    panel: Option<Panel>,
    filter: String,

    // 停止条件输入
    mystic_target: String,
    covenant_target: String,
    max_refreshes: String,
    max_skystones: String,
    fake_mode: bool,

    // 窗口列表
    windows: Vec<e7_vision::windows::WindowInfo>,
    selected_window: Option<u64>,
    input_access: e7_vision::windows::InputAccess,
    /// 已绑定的进程失效后，禁止自动切到另一实例。
    require_selection: bool,

    // 从后台同步过来的只读快照
    stats: RunStats,
    logs: Vec<LogLine>,
    last_state: String,
    /// 结束原因整句（「已停止：已达到神秘奖牌目标」）。单独一行显示，不塞进状态行。
    finish_detail: Option<String>,
    /// 主窗口是否已经从「隐藏」切到「显示」。
    ///
    /// 启动时窗口先以不可见方式创建，等第一帧真的画出来再显示——否则 Windows
    /// 会先弹出一个半透明空壳（只有标题栏），一两百毫秒后才刷出内容，看起来就是
    /// 「启动时整个窗口闪一下」。
    main_revealed: bool,
    is_running: bool,
    mode: String,
    window_size: Option<(u32, u32)>,
    last_error: Option<String>,
    /// 最近一次 GUI 自检结果。
    doctor_report: Option<DoctorReport>,
    export_busy: bool,
    export_report: Option<ExportReport>,
    diagnostics_message: String,
    /// 上一次同步过的快照版本号，见 [`RunnerShared::revision`]。
    ///
    /// 轮询发现版本号没变就直接返回：空闲时既不做整份克隆，也不改任何 UI
    /// 状态，iced 自然就不会重建页面。
    synced_revision: u64,
}

impl Default for ShopBotApp {
    fn default() -> Self {
        Self::new(crate::app::default_shop_config())
    }
}

// 主界面按职责拆开：app = 状态与事件，view* = 界面构建，
// runner = 后台线程，widgets = 无状态小组件，platform = 字体/窗口/启动。
mod app;
mod fitting;
mod platform;
mod restart;
mod runner;
#[cfg(test)]
mod tests;
mod view;
mod view_pages;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Panel {
    Vault,
    Windows,
    DiagnosticWindows,
    Diagnostics,
    Logs,
    Heroes,
    Artifacts,
    GearSets(fitting::SetPicker),
    GearTags,
    GearRoster,
    BatchRefine,
    CloudSync,
    Hotspot,
}
#[cfg(windows)]
mod mirror;
mod motion;
use motion::{button, tooltip};
mod widgets;
mod workspace;

// 子模块之间互相调用的无状态组件 / 后台入口，在父模块统一重导出：
// 各子模块只需 `use super::*;` 就能拿到，不必逐文件写一长串模块路径。
pub use platform::run;
use platform::show_main_window;
use runner::spawn_runner;
use widgets::*;
