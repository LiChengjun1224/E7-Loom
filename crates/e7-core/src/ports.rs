//! 端口（trait）定义 —— 由 `e7-vision` 实现。
//!
//! 依赖方向：`e7-vision` 依赖 `e7-core`，因此这里只放抽象接口，
//! 具体实现（Win32 截图、模板匹配、点击）留在视觉层。

use image::RgbImage;

use crate::config::Point;
use crate::detection::{Decision, Detection};
use crate::item::ItemKind;

/// 商店页面级信号。
///
/// 这些信号对应 Android 版 Lua 工作流里的 `shop.screen` / `shop.obtained` /
/// `shop.row_anchor` / `shop.bottom` / `shop.rows_ready` /
/// `shop.diamonds_insufficient`。每个字段都是**正向证据**：
/// - `Some(true)`：规则明确命中；
/// - `None`：规则没有命中，或当前视觉层还没有实现这条规则。
///
/// 用 `Option` 而不是裸 `bool` 是有意的：桌面版与移动版的 UI 布局并不完全一致，
/// 某条颜色规则在桌面上不命中时，状态机应回退到通用启发式，而不是把画面判成
/// 「不在商店」。因此视觉层只上报命中的正向证据，负向判断交给状态机。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PageSignals {
    pub screen: Option<bool>,
    pub obtained: Option<bool>,
    pub anchor: Option<bool>,
    pub bottom: Option<bool>,
    pub rows_ready: Option<bool>,
    pub diamonds_insufficient: Option<bool>,
}

/// 一帧检测结果。
#[derive(Debug, Clone, Default)]
pub struct ScanOutcome {
    /// 已通过多证据门控的候选；其中 `decision` 区分 Confirmed / Probable。
    pub detections: Vec<Detection>,
    /// 是否可靠地判定为「空」——用于决定是否可以滚动 / 刷新。
    pub reliable_empty: bool,
    pub best_score: f32,
    /// 整帧的判定等级：
    /// - `InvalidFrame` 截图链路 / 尺寸异常，不能作为识别依据；
    /// - `Unknown` 可靠空（没有任何可执行目标）；
    /// - `Confirmed` 至少有一个 Confirmed 候选；
    /// - `Probable` 只有可疑候选，可记录不可执行。
    pub frame_decision: Decision,
}

impl ScanOutcome {
    /// 只保留「可执行」的 Confirmed 候选。
    pub fn confirmed(&self) -> impl Iterator<Item = &Detection> {
        self.detections
            .iter()
            .filter(|detection| detection.decision.is_confirmed())
    }

    /// 帧是否因无效而不可信（InvalidFrame）。
    pub fn is_invalid_frame(&self) -> bool {
        matches!(self.frame_decision, Decision::InvalidFrame)
    }
}

/// 一次危险动作（点击购买 / 确认 / 刷新按钮）的细分结果。
///
/// Why: 旧的 `Option<bool>` 只能表达三种含义，而且 `None` / `Some(false)`
///      的语义边界模糊——无法区分「窗口已变化（应立刻放弃）」「动作被拒绝
///      （坐标不可用）」和「无法判定（应再观察一帧）」。这里拆成显式枚举，
///      让状态机能按语义选择「放弃目标 / 取消弹窗 / 继续等待」，
///      而不是把所有非真值都当成「点击失败」。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActionOutcome {
    /// 动作已成功发出（输入层确认投递 / 合成完成）。
    #[default]
    Succeeded,
    /// 动作被拒绝：目标点不可用、坐标越界、策略禁止等。可安全重试或放弃。
    Rejected,
    /// 动作未完成，因为目标窗口身份 / 客户区 / 前台状态已变化。
    /// 调用方应立即放弃当前操作，而不是等待一个不会出现的弹窗。
    WindowChanged,
    /// 无法判定动作是否生效（例如 dry-run、输入回执缺失）。调用方应保守处理。
    Unknown,
}

impl ActionOutcome {
    /// 是否已确认动作发出。
    pub fn succeeded(self) -> bool {
        matches!(self, Self::Succeeded)
    }

    /// 供审计日志使用的稳定字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Rejected => "rejected",
            Self::WindowChanged => "window_changed",
            Self::Unknown => "unknown",
        }
    }
}

/// 货架的 64 行、每行 24 个灰度样本。不同长度的观测无法比较。
pub type ShelfSamples = [u8; 64 * 24];

/// 图标检测器。
pub trait Detector: Send {
    /// 购买前定位的按钮所在行是否出现售罄标志。
    fn sold_at(&self, _image: &RgbImage, _button_y: u32) -> bool {
        false
    }

    /// 残留图标所在行是否出现售罄标志（按图标中心对齐，不依赖购买按钮）。
    fn sold_icon(&self, image: &RgbImage, y: u32, height: u32) -> bool {
        self.sold_at(image, y.saturating_add(height))
    }

    fn shelf(&self, _image: &RgbImage) -> Option<ShelfSamples> {
        None
    }

    fn scan(&self, image: &RgbImage) -> ScanOutcome;

    /// 状态机独占检测器。缓存命中时可共享只读证据，仅在需要补扫时复制。
    fn scan_shared(&mut self, image: &RgbImage) -> std::sync::Arc<ScanOutcome> {
        std::sync::Arc::new(self.scan(image))
    }

    /// 快路径只找到不可购买的商品时，复核是否遗漏了其他种类。
    fn complete_scan(&self, _image: &RgbImage, _scan: &mut ScanOutcome) {}

    /// 页面级信号（商店页/已获得遮罩/行锚点/底部/四行就绪/钻石不足）。
    ///
    /// 默认返回全 `None`：旧实现或测试桩不需要页面信号时仍可编译，
    /// 状态机会回退到通用启发式（例如「滚动过且可靠为空」视为到底）。
    fn page_signals(&self, _image: &RgbImage) -> PageSignals {
        PageSignals::default()
    }

    /// 视为命中所需的置信度。
    fn icon_confidence(&self) -> f32;
}

/// 截图失败的原因。
///
/// 区分「窗口暂时不可用」（可恢复，应等待窗口回来）与「其他错误」（终止运行），
/// 对应 Python 版里 `GameWindowUnavailableError` 与普通异常的区别。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    /// 窗口最小化 / 句柄失效等可恢复情况。
    WindowUnavailable(String),
    /// 其余不可恢复的错误。
    Other(String),
}

impl CaptureError {
    pub fn message(&self) -> &str {
        match self {
            Self::WindowUnavailable(m) | Self::Other(m) => m,
        }
    }

    pub fn is_recoverable(&self) -> bool {
        matches!(self, Self::WindowUnavailable(_))
    }
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for CaptureError {}

/// 让 `?` 能把底层返回的普通错误字符串直接转成 `Other` 分支。
impl From<String> for CaptureError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

impl From<&str> for CaptureError {
    fn from(message: &str) -> Self {
        Self::Other(message.to_string())
    }
}

/// 截图源。
pub trait Capture: Send {
    fn grab(&mut self) -> Result<RgbImage, CaptureError>;
    /// 在验证新帧后可取走旧帧的存储。不能把旧帧当成新的采集结果。
    fn grab_reusing(&mut self, _previous: &mut Option<RgbImage>) -> Result<RgbImage, CaptureError> {
        self.grab()
    }
    /// 预览帧禁止写入状态机的 last_image。
    fn grab_preview(&mut self) -> Result<RgbImage, CaptureError> {
        self.grab()
    }
}

/// 鼠标操作 + 弹窗判定。
///
/// 高层动作（`purchase` / `confirm_refresh` / …）都带默认实现，
/// 由底层的 `click` / `drag` / 校准坐标组合而成；实现方可按需覆写。
pub trait Actions: Send {
    // --- 窗口 ---
    fn activate_window(&mut self) -> Result<(), String>;
    fn window_size(&self) -> Option<(u32, u32)>;

    // --- 输入 ---
    fn click(&mut self, x: i32, y: i32) -> Result<(), String>;
    fn drag(&mut self, from: Point, to: Point, duration_ms: u32) -> Result<(), String>;
    fn sleep_ms(&mut self, ms: u64);

    /// 是否空跑模式（只记录、不发送真实输入）。
    ///
    /// 空跑时 [`ActionOutcome::Unknown`] 是预期结果，工作流应继续观察；
    /// 真实运行时同样的 `Unknown` 表示物理结果未知，必须保守停止。
    fn is_dry_run(&self) -> bool {
        false
    }

    /// 告知输入层「决策所依据的是这一帧」。
    ///
    /// 实现方据此刷新自己的坐标系（内容区/黑边/缩放），保证：
    /// 颜色规则命中的位置、比例兜底算出的位置、实际点击的位置，
    /// 全部来自**同一帧、同一个** [`crate::layout::FrameGeometry`]。
    /// 默认实现什么也不做——没有窗口的测试桩不需要坐标系。
    fn observe_frame(&mut self, _image: &RgbImage) {}

    // --- 校准坐标 ---
    fn refresh_point(&self) -> Option<Point>;
    fn refresh_confirm_point(&self) -> Option<Point>;
    fn purchase_confirm_point(&self) -> Option<Point>;
    fn scroll_start(&self) -> Option<Point>;
    fn scroll_end(&self) -> Option<Point>;

    // --- 弹窗判定（只读） ---
    fn purchase_dialog_open(&self, image: &RgbImage) -> bool;
    fn refresh_dialog_open(&self, image: &RgbImage) -> bool;

    /// 弹窗内物品是否与期望一致。`None` 表示无法判定。
    fn purchase_dialog_matches(&self, image: &RgbImage, expected: ItemKind) -> Option<bool>;

    /// 购买已完成（弹窗消失且列表发生变化）。
    fn purchase_completed(&self, image: &RgbImage) -> bool;

    /// 刷新已完成。
    fn refresh_completed(&self, image: &RgbImage) -> bool;

    /// 弹窗是否已完全加载、按钮可点。
    ///
    /// Python 版这里用「连续 N 帧都检测到按钮」的自适应判定，
    /// 具体实现由视觉层覆写；默认退化为单帧判定。
    fn purchase_dialog_ready(&self, image: &RgbImage) -> bool {
        self.purchase_dialog_open(image)
    }

    fn refresh_dialog_ready(&self, image: &RgbImage) -> bool {
        self.refresh_dialog_open(image)
    }

    // --- 高层动作（默认由底层原语组合） ---

    /// 点击某个检测目标的购买按钮。
    ///
    /// 返回 `WindowChanged` 表示窗口状态异常（如尺寸变化），调用方**不应**继续
    /// 等待一个不会出现的购买弹窗；`Rejected` 表示目标点不可用。
    fn purchase(&mut self, point: Point) -> ActionOutcome {
        match self.click(point.0, point.1) {
            Ok(()) => ActionOutcome::Succeeded,
            Err(_) => ActionOutcome::Rejected,
        }
    }

    /// 点击购买弹窗的确认按钮。
    fn confirm_purchase(&mut self, _image: &RgbImage) -> ActionOutcome {
        match self.purchase_confirm_point() {
            Some(p) => match self.click(p.0, p.1) {
                Ok(()) => ActionOutcome::Succeeded,
                Err(_) => ActionOutcome::Rejected,
            },
            None => ActionOutcome::Rejected,
        }
    }

    /// 取消购买弹窗（弹窗内物品与目标不符时）。
    fn cancel_purchase(&mut self, _image: &RgbImage) -> ActionOutcome {
        ActionOutcome::Rejected
    }

    /// 点击刷新按钮。
    ///
    /// 传入当前帧，实现方应优先在画面上**实时定位**刷新按钮；
    /// 定位不到才回退到本轮学到的比例、用户校准值、出厂比例锚点。
    fn refresh_shop(&mut self, _image: Option<&RgbImage>) -> ActionOutcome {
        match self.refresh_point() {
            Some(p) => match self.click(p.0, p.1) {
                Ok(()) => ActionOutcome::Succeeded,
                Err(_) => ActionOutcome::Rejected,
            },
            None => ActionOutcome::Rejected,
        }
    }

    /// 点击刷新确认按钮。
    fn confirm_refresh(&mut self, _image: &RgbImage) -> ActionOutcome {
        match self.refresh_confirm_point() {
            Some(p) => match self.click(p.0, p.1) {
                Ok(()) => ActionOutcome::Succeeded,
                Err(_) => ActionOutcome::Rejected,
            },
            None => ActionOutcome::Rejected,
        }
    }

    /// 向下滚动商店列表。
    fn scroll_down(&mut self) -> Result<(), String> {
        let from = self.scroll_start().ok_or("上滑起点不可用")?;
        let to = self.scroll_end().ok_or("上滑终点不可用")?;
        self.drag(from, to, 300)
    }
    /// 列表是否已静止（默认恒为真，视觉层可覆写做帧差判定）。
    fn list_stable(&self, _image: &RgbImage) -> bool {
        true
    }

    // --- 失效回调（停滞保护用） ---
    fn invalidate_purchase_point(&mut self) {}
    fn invalidate_purchase_confirm_point(&mut self) {}
    fn invalidate_refresh_point(&mut self) {}
    fn invalidate_refresh_confirm_point(&mut self) {}
}
