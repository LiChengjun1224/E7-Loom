//! Windows 原生输入层 + 真实模式的 `Actions` 实现。
//!
//! 与 Python 版 `automation/actions.py` 对齐：
//! - 默认走 **窗口消息**（`PostMessage`）而不是抢前台，避免打断用户操作；
//! - 坐标一律是**客户区坐标**，与截图裁剪出来的图像坐标系一致；
//! - 每次点击/拖拽后等待 `click_delay_ms`，给 UI 反应时间。

use std::time::Duration;

use e7_core::config::{BotConfig, Point};
use e7_core::item::ItemKind;
use e7_core::layout::{
    self, Anchor, AspectMode, ContentRect, FrameGeometry, LearnedAnchors, PointPolicy, PointSource,
    ResolvedPoint, cancel_point, normalize,
};
use e7_core::ports::{ActionOutcome, Actions};
use image::RgbImage;

use crate::dialog::{
    DialogVerifier, MatchState, find_purchase_confirm_button, find_shop_refresh_button,
};
use crate::dialog_verify::DialogVerify;
use crate::refresh::{RefreshVerifier, find_confirm_button};
use crate::windows::{WindowIdentity, is_foreground, window_identity};

/// 点击方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickMode {
    /// 向目标窗口投递鼠标消息（默认，不抢前台）。
    WindowMessage,
    /// 把鼠标移到屏幕坐标后合成点击（游戏拒绝窗口消息时的回退）。
    Foreground,
}

/// 视觉层用 `(u32,u32)` 表达像素坐标，输入层用 `(i32,i32)`。
///
/// 像素坐标不可能超过 `i32::MAX`，但转换仍走 `try_into` 而不是 `as`，
/// 避免将来某个定位器返回异常大值时静默变成负数。
fn to_point(found: Option<(u32, u32)>) -> Option<Point> {
    let (x, y) = found?;
    Some((i32::try_from(x).ok()?, i32::try_from(y).ok()?))
}

/// 用户校准坐标（已按当前客户区尺寸缩放）。`None` 表示这一项没填。
#[derive(Debug, Clone, Copy, Default)]
struct Calibrated {
    refresh: Option<Point>,
    refresh_confirm: Option<Point>,
    purchase_confirm: Option<Point>,
    scroll_start: Option<Point>,
    scroll_end: Option<Point>,
}

/// 真实窗口的 `Actions` 实现。
///
/// 动作坐标走**四级解析链**（见 `e7_core::layout::resolve_point`）：
/// 实时识别 → 本轮学到 → 用户校准 → 比例兜底。
/// 因此校准是**可选**的：没做过校准也能跑，识别到的位置会逐步把坐标补全。
pub struct WindowActions {
    handle: u64,
    click_delay_ms: u32,
    click_mode: ClickMode,
    /// 用户校准值（已按当前客户区尺寸缩放）。
    calibrated: Calibrated,
    /// 游戏画面在客户区里占据的矩形。
    content: ContentRect,
    /// 这一帧的统一几何（`observe_frame` 时刷新；没有截图时由客户区推）。
    frame: Option<FrameGeometry>,
    /// 内容区映射模式（`auto` 时按截图推断黑边）。
    aspect: AspectMode,
    /// 本轮从画面上实测到的锚点比例（窗口尺寸变了也有效）。
    learned: LearnedAnchors,
    /// 定位策略（是否允许比例兜底、是否缓存实测值）。
    ///
    /// 逻辑本体在 `e7_core::layout::PointPolicy` 里——那样才能在**没有窗口**
    /// 的环境下回归测试「缺校准会退到哪一级」。
    policy: PointPolicy,
    dialog: DialogVerifier,
    refresh: RefreshVerifier,
    /// 弹窗内容校验器（图标模板 + 数字模板价格）。模板全部内嵌，不依赖外部运行时。
    verify: DialogVerify,
    /// 是否允许用价格做二次校验（对应 `purchase_price_check_enabled`）。
    price_check_enabled: bool,
    /// 空跑模式：只记录将要执行的动作，不真的发送输入。
    ///
    /// 用于在真实游戏画面上验证「识别 + 决策」是否正确，而**不冒任何点击风险**。
    dry_run: bool,
    client_size: (u32, u32),
    identity: WindowIdentity,
    /// 按住时长（毫秒）：`PostMessage` 的 down/up 之间等这么久再抬手。
    tap_hold_ms: u32,
    /// 抖动半径（设计像素，0 = 关闭）。
    tap_jitter_px: u32,
    /// 抖动用的确定性序列号（不引入 `rand` 依赖，也让回放可复现）。
    tap_seq: u64,
}

impl WindowActions {
    /// 依据配置与窗口句柄构建。
    ///
    /// **校准坐标缺失不再是错误**：缺哪一项，那一项就走「实时识别 → 比例兜底」。
    /// 只有在窗口小到无法建立坐标系（客户区 < 16px）时才拒绝构建。
    pub fn new(config: &BotConfig, handle: u64) -> Result<Self, String> {
        let client_size = client_size(handle).ok_or_else(|| {
            format!("无法获取窗口客户区尺寸（句柄={handle}），请确认窗口仍然存在")
        })?;
        let content = ContentRect::fit(client_size.0, client_size.1, config.layout.aspect())
            .ok_or_else(|| {
                format!(
                    "窗口客户区太小（{}x{}），无法建立动作坐标系",
                    client_size.0, client_size.1
                )
            })?;
        let calibration = &config.calibration;
        let scale = |point: Option<Point>| {
            normalize(calibration.scale_point(point, client_size.0, client_size.1))
        };
        let calibrated = Calibrated {
            refresh: scale(calibration.refresh_point),
            refresh_confirm: scale(calibration.refresh_confirm_point),
            purchase_confirm: scale(calibration.purchase_confirm_point),
            scroll_start: scale(calibration.scroll_start),
            scroll_end: scale(calibration.scroll_end),
        };

        let policy = PointPolicy {
            allow_ratio_fallback: config.layout.allow_ratio_fallback,
            learn_from_detection: config.layout.learn_from_detection,
        };
        let missing = [
            ("刷新按钮", calibrated.refresh),
            ("刷新确认", calibrated.refresh_confirm),
            ("购买确认", calibrated.purchase_confirm),
            ("上滑起点", calibrated.scroll_start),
            ("上滑终点", calibrated.scroll_end),
        ];
        let unfilled: Vec<&str> = missing
            .iter()
            .filter(|(_, point)| point.is_none())
            .map(|(name, _)| *name)
            .collect();
        if !unfilled.is_empty() {
            if policy.allow_ratio_fallback {
                log::info!(
                    "[输入] 未校准的坐标项 {:?} 将走「实时识别 → 比例兜底」，无需预先设置坐标",
                    unfilled
                );
            } else {
                log::warn!(
                    "[输入] 未校准的坐标项 {:?} 且已禁用比例兜底，相关动作会失败",
                    unfilled
                );
            }
        }

        Ok(Self {
            handle,
            click_delay_ms: 35,
            click_mode: if config.window.foreground_input {
                ClickMode::Foreground
            } else {
                ClickMode::WindowMessage
            },
            calibrated,
            content,
            frame: FrameGeometry::from_content(content),
            aspect: config.layout.aspect(),
            learned: LearnedAnchors::default(),
            policy,
            dialog: DialogVerifier::embedded().map_err(|e| e.to_string())?,
            refresh: RefreshVerifier::embedded().map_err(|e| e.to_string())?,
            verify: DialogVerify::embedded()?,
            price_check_enabled: config.advanced_timing.purchase_price_check_enabled,
            dry_run: false,
            client_size,
            identity: window_identity(handle)?,
            tap_hold_ms: config.advanced_timing.effective_tap_hold_ms(),
            tap_jitter_px: config.advanced_timing.effective_tap_jitter_px(),
            tap_seq: 0,
        })
    }

    /// 当前这一帧的几何（`observe_frame` 之后是真实帧；否则由客户区推）。
    pub fn geometry(&self) -> Option<FrameGeometry> {
        self.frame
            .or_else(|| FrameGeometry::from_content(self.content))
    }

    /// 当前使用的游戏内容区（截图/客户区坐标）。
    pub fn content(&self) -> ContentRect {
        self.content
    }

    /// 用这一帧重算内容区与几何。
    ///
    /// `auto` 模式下会看像素：黑边/绿条决定了内容区到底在哪，
    /// 因此颜色规则、比例兜底、实际点击三者不会在非 16:9 窗口上错开。
    fn refresh_frame(&mut self, image: &RgbImage) {
        if !self.aspect.wants_image_inference() {
            return;
        }
        let Some(geometry) = crate::shop_signals::geometry_for(image) else {
            return;
        };
        let content = geometry.content;
        if content != self.content {
            log::debug!(
                "[输入] 内容区更新: {:?}（客户区 {:?}，模式 {}）",
                content,
                self.client_size,
                self.aspect.as_str()
            );
            self.content = content;
        }
        self.frame = Some(geometry);
    }

    /// 四级解析。比例兜底被关掉且没有更好的来源时返回 `None`（宁可不点，也不猜）。
    fn resolve(
        &self,
        anchor: Anchor,
        detected: Option<Point>,
        calibrated: Option<Point>,
    ) -> Option<ResolvedPoint> {
        self.policy
            .resolve(detected, &self.learned, anchor, calibrated, &self.content)
    }

    /// 把一次实测结果记成本轮锚点（存比例，窗口尺寸变化后仍然有效）。
    fn learn(&mut self, anchor: Anchor, point: Point, source: PointSource) {
        if self.policy.should_learn(source) {
            self.learned.record(anchor, point, &self.content);
        }
    }

    /// 当前坐标系下所有动作点的解析结果，供 `doctor` / 空跑日志展示。
    ///
    /// 用途是让用户**看得出这个点是量的还是猜的**——`比例兜底` 占多数时
    /// 说明识别没命中，应该去看截图而不是直接开跑。
    pub fn resolution_report(&self) -> Vec<(String, Option<Point>, &'static str)> {
        let mut out = Vec::new();
        for (name, anchor, calibrated) in [
            ("刷新按钮", Anchor::Refresh, self.calibrated.refresh),
            (
                "刷新确认",
                Anchor::RefreshConfirm,
                self.calibrated.refresh_confirm,
            ),
            (
                "购买确认",
                Anchor::PurchaseConfirm,
                self.calibrated.purchase_confirm,
            ),
        ] {
            out.push(match self.resolve(anchor, None, calibrated) {
                Some(ResolvedPoint { point, source }) => {
                    (name.to_string(), Some(point), source.label())
                }
                None => (name.to_string(), None, "不可用"),
            });
        }
        for (name, calibrated, design) in [
            (
                "上滑起点",
                self.calibrated.scroll_start,
                layout::SCROLL_FROM,
            ),
            ("上滑终点", self.calibrated.scroll_end, layout::SCROLL_TO),
        ] {
            out.push(
                match self.policy.resolve_plain(calibrated, design, &self.content) {
                    Some(ResolvedPoint { point, source }) => {
                        (name.to_string(), Some(point), source.label())
                    }
                    None => (name.to_string(), None, "不可用"),
                },
            );
        }
        out
    }

    /// 打开空跑模式：所有输入只记录不发送。
    pub fn with_dry_run(mut self, dry_run: bool) -> Self {
        self.dry_run = dry_run;
        self
    }

    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    pub fn prepare_input(&self) -> Result<(), String> {
        if self.dry_run {
            return Ok(());
        }
        self.validate_target(None, false)?;
        // 后台消息和前台合成输入都受 Windows 权限隔离限制。先检查，再考虑激活窗口。
        use crate::windows::{ELEVATION_HINT, InputAccess};
        if InputAccess::for_process(self.identity.pid) == InputAccess::ElevationRequired {
            return Err(ELEVATION_HINT.into());
        }
        if matches!(self.click_mode, ClickMode::Foreground) && !is_foreground(self.handle) {
            activate(self.handle)?;
        }
        Ok(())
    }

    pub fn handle(&self) -> u64 {
        self.handle
    }

    fn wait_after_action(&self) {
        if self.click_delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(self.click_delay_ms as u64));
        }
    }

    fn validate_target(
        &self,
        point: Option<Point>,
        require_foreground: bool,
    ) -> Result<(), String> {
        let current = window_identity(self.handle)?;
        if current != self.identity {
            return Err(format!(
                "目标窗口身份或客户区已变化，已拒绝输入（启动时: {}; 当前: {}）",
                self.identity.summary(),
                current.summary()
            ));
        }
        if require_foreground && !is_foreground(self.handle) {
            return Err("前台输入要求目标窗口处于前台，已拒绝输入".into());
        }
        // 边界检查：比例兜底算出来的点也是走这条路径，而它是「猜」的，
        // 因此这里必须真的挡住越界坐标，不能靠上游算对。
        if let Some((x, y)) = point
            && (x < 0 || y < 0 || x as u32 >= self.client_size.0 || y as u32 >= self.client_size.1)
        {
            return Err(format!(
                "输入坐标超出客户区边界: ({x},{y}) / {:?}",
                self.client_size
            ));
        }
        Ok(())
    }

    /// 抖动的确定实现：设计像素 → 内容像素，序列号 + 目标点做种子（可回放）。
    ///
    /// 默认 `tap_jitter_px = 0` 时直接返回原点：桌面 UI 的按钮通常比移动端小，
    /// 抖动只会降低命中率。开着时也保证不把点抖出客户区。
    fn jittered(&mut self, point: Point) -> Point {
        if self.tap_jitter_px == 0 {
            return point;
        }
        let Some(geometry) = self.geometry() else {
            return point;
        };
        let radius = geometry.relative(self.tap_jitter_px as f32, self.tap_jitter_px as f32);
        self.tap_seq = self.tap_seq.wrapping_add(1);
        jitter_offset(self.tap_seq, point, radius, self.client_size)
    }

    fn dispatch_click(&mut self, point: Point) -> Result<(), String> {
        if self.dry_run {
            let point = self.jittered(point);
            log::info!("[空跑] 本应点击 {point:?}（按住 {}ms）", self.tap_hold_ms);
            return Ok(());
        }
        // 先校验原始目标点在客户区内，避免抖动把越界坐标夹回窗口边缘而误点。
        self.validate_target(
            Some(point),
            matches!(self.click_mode, ClickMode::Foreground),
        )?;
        let point = self.jittered(point);
        match self.click_mode {
            ClickMode::WindowMessage => post_click(self.handle, point.0, point.1, self.tap_hold_ms),
            ClickMode::Foreground => {
                foreground_click(self.handle, point.0, point.1, self.tap_hold_ms)
            }
        }
    }

    fn dispatch_drag(&mut self, from: Point, to: Point, duration_ms: u32) -> Result<(), String> {
        if self.dry_run {
            log::info!("[空跑] 本应拖拽 {from:?} -> {to:?} ({duration_ms}ms)");
            return Ok(());
        }
        self.validate_target(Some(from), matches!(self.click_mode, ClickMode::Foreground))?;
        self.validate_target(Some(to), matches!(self.click_mode, ClickMode::Foreground))?;
        match self.click_mode {
            ClickMode::WindowMessage => post_drag(self.handle, from, to, duration_ms),
            ClickMode::Foreground => foreground_drag(self.handle, from, to, duration_ms),
        }
    }

    /// 把 `dispatch_click` 的结果按错误语义映射成 `ActionOutcome`。
    ///
    /// 窗口身份 / 客户区已变化的校验失败要单列为 `WindowChanged`——它意味着
    /// 「这个窗口已经不是启动时那个了」，等一个不会出现的弹窗没有意义；
    /// 其余投递 / 越界失败归为 `Rejected`。dry-run 下动作不会真正发出，
    /// 记 `Unknown` 而不是谎报 `Succeeded`。
    fn click_outcome(&mut self, point: Point) -> ActionOutcome {
        if self.dry_run {
            let point = self.jittered(point);
            log::info!("[空跑] 本应点击 {point:?}（按住 {}ms）", self.tap_hold_ms);
            return ActionOutcome::Unknown;
        }
        // 先校验原始目标点在客户区内，再叠加抖动，防止抖动把越界坐标夹回边缘。
        if let Err(error) = self.validate_target(
            Some(point),
            matches!(self.click_mode, ClickMode::Foreground),
        ) {
            if matches!(self.click_mode, ClickMode::Foreground)
                || error.contains("窗口身份")
                || error.contains("已变化")
            {
                return ActionOutcome::WindowChanged;
            }
            return ActionOutcome::Rejected;
        }
        let point = self.jittered(point);
        match self.click_mode {
            ClickMode::WindowMessage => {
                match post_click_checked(self.handle, point, self.tap_hold_ms) {
                    Ok(()) => ActionOutcome::Succeeded,
                    Err(GestureError::BeforePress(_)) => ActionOutcome::Rejected,
                    // 已按下但未确认松开，重试可能导致重复购买。
                    Err(GestureError::AfterPress(_)) => ActionOutcome::Unknown,
                }
            }
            ClickMode::Foreground => {
                match foreground_click(self.handle, point.0, point.1, self.tap_hold_ms) {
                    Ok(()) => ActionOutcome::Succeeded,
                    Err(_) => ActionOutcome::WindowChanged,
                }
            }
        }
    }
}

impl Actions for WindowActions {
    fn activate_window(&mut self) -> Result<(), String> {
        if self.dry_run {
            log::info!("[空跑] 本应激活窗口 handle={}", self.handle);
            return Ok(());
        }
        activate(self.handle)
    }

    fn window_size(&self) -> Option<(u32, u32)> {
        Some(self.client_size)
    }

    /// 每帧先把内容区/几何刷新一遍：之后所有兜底坐标都与这一帧同源。
    fn observe_frame(&mut self, image: &RgbImage) {
        self.refresh_frame(image);
    }

    fn click(&mut self, x: i32, y: i32) -> Result<(), String> {
        let result = self.dispatch_click((x, y));
        self.wait_after_action();
        result
    }

    fn drag(&mut self, from: Point, to: Point, duration_ms: u32) -> Result<(), String> {
        let result = self.dispatch_drag(from, to, duration_ms);
        self.wait_after_action();
        result
    }

    fn sleep_ms(&mut self, ms: u64) {
        if ms > 0 {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }

    fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    fn refresh_point(&self) -> Option<Point> {
        self.resolve(Anchor::Refresh, None, self.calibrated.refresh)
            .map(|resolved| resolved.point)
    }

    fn refresh_confirm_point(&self) -> Option<Point> {
        self.resolve(
            Anchor::RefreshConfirm,
            None,
            self.calibrated.refresh_confirm,
        )
        .map(|resolved| resolved.point)
    }

    fn purchase_confirm_point(&self) -> Option<Point> {
        self.resolve(
            Anchor::PurchaseConfirm,
            None,
            self.calibrated.purchase_confirm,
        )
        .map(|resolved| resolved.point)
    }

    fn scroll_start(&self) -> Option<Point> {
        self.policy
            .resolve_plain(
                self.calibrated.scroll_start,
                layout::SCROLL_FROM,
                &self.content,
            )
            .map(|resolved| resolved.point)
    }

    fn scroll_end(&self) -> Option<Point> {
        self.policy
            .resolve_plain(self.calibrated.scroll_end, layout::SCROLL_TO, &self.content)
            .map(|resolved| resolved.point)
    }

    // --- 弹窗判定：全部基于真实截图，不依赖校准点 ---

    fn purchase_dialog_open(&self, image: &RgbImage) -> bool {
        find_purchase_confirm_button(image).is_some()
    }

    fn refresh_dialog_open(&self, image: &RgbImage) -> bool {
        find_confirm_button(image).is_some()
    }

    /// 刷新弹窗就绪判定比「找到蓝色按钮」更严格：还要求刷新提示语模板命中。
    ///
    /// 只有蓝色按钮这一条判据容易把别的蓝色 UI 误判成刷新弹窗，
    /// 而误判会导致多点一次刷新、白白多花天空石。
    fn refresh_dialog_ready(&self, image: &RgbImage) -> bool {
        if find_confirm_button(image).is_none() {
            return false;
        }
        self.refresh.verify(image).status == MatchState::Match
    }

    /// 购买弹窗内容校验：**图标 → 价格** 短路。
    ///
    /// 价格由数字模板读出（不再依赖 OCR），用于「图标没判出来时」确认没买错物品。
    fn purchase_dialog_matches(&self, image: &RgbImage, expected: ItemKind) -> Option<bool> {
        let status = self
            .verify
            .verify_purchase_dialog(&self.dialog, image, expected, self.price_check_enabled)
            .status;
        match status {
            MatchState::Match => Some(true),
            MatchState::Mismatch => Some(false),
            MatchState::Unknown => None,
        }
    }

    fn purchase_completed(&self, image: &RgbImage) -> bool {
        // 弹窗消失即视为购买完成。
        find_purchase_confirm_button(image).is_none()
    }

    fn refresh_completed(&self, image: &RgbImage) -> bool {
        find_confirm_button(image).is_none()
    }

    /// 优先用截图里实际检测到的绿色确认按钮；检测不到时走「本轮学到 → 用户校准 → 比例兜底」。
    fn confirm_purchase(&mut self, image: &RgbImage) -> ActionOutcome {
        self.refresh_frame(image);
        let detected = to_point(find_purchase_confirm_button(image));
        let Some(ResolvedPoint { point, source }) = self.resolve(
            Anchor::PurchaseConfirm,
            detected,
            self.calibrated.purchase_confirm,
        ) else {
            log::warn!("[输入] 购买确认按钮无可用坐标（识别失败且已禁用比例兜底），放弃点击");
            return ActionOutcome::Rejected;
        };
        self.learn(Anchor::PurchaseConfirm, point, source);
        if source == PointSource::Ratio {
            log::warn!("[输入] 购买确认按钮未识别到，使用比例兜底 {point:?}");
        }
        let outcome = self.click_outcome(point);
        self.wait_after_action();
        outcome
    }

    /// 取消购买：按「确认按钮的横向比例」推算弹窗左侧的取消按钮位置。
    ///
    /// 先用当前帧实测的确认按钮，取不到才用解析链给出的确认点——
    /// 这样取消按钮也跟着实测位置走，不再依赖预先校准。
    fn cancel_purchase(&mut self, image: &RgbImage) -> ActionOutcome {
        self.refresh_frame(image);
        let detected = to_point(find_purchase_confirm_button(image));
        let Some(ResolvedPoint {
            point: confirm,
            source,
        }) = self.resolve(
            Anchor::PurchaseConfirm,
            detected,
            self.calibrated.purchase_confirm,
        )
        else {
            log::warn!("[输入] 无法定位购买确认按钮，取消购买无从推算");
            return ActionOutcome::Rejected;
        };
        self.learn(Anchor::PurchaseConfirm, confirm, source);
        let point = self
            .geometry()
            .map(|g| e7_core::layout::cancel_point_in_content(confirm, &g.content))
            .unwrap_or_else(|| cancel_point(confirm));
        let outcome = self.click_outcome(point);
        self.wait_after_action();
        outcome
    }

    /// 优先用截图里实际检测到的蓝色确认按钮；检测不到时走「本轮学到 → 用户校准 → 比例兜底」。
    fn confirm_refresh(&mut self, image: &RgbImage) -> ActionOutcome {
        self.refresh_frame(image);
        let detected = to_point(find_confirm_button(image));
        let Some(ResolvedPoint { point, source }) = self.resolve(
            Anchor::RefreshConfirm,
            detected,
            self.calibrated.refresh_confirm,
        ) else {
            log::warn!("[输入] 刷新确认按钮无可用坐标（识别失败且已禁用比例兜底），放弃点击");
            return ActionOutcome::Rejected;
        };
        self.learn(Anchor::RefreshConfirm, point, source);
        if source == PointSource::Ratio {
            log::warn!("[输入] 刷新确认按钮未识别到，使用比例兜底 {point:?}");
        }
        let outcome = self.click_outcome(point);
        self.wait_after_action();
        outcome
    }

    /// 点击检测目标的购买按钮。覆写默认实现是为了把「窗口已变化」从
    /// 「点击被拒绝」里区分出来——前者要立即放弃等待弹窗。
    fn purchase(&mut self, point: Point) -> ActionOutcome {
        let outcome = self.click_outcome(point);
        self.wait_after_action();
        outcome
    }

    /// 点击商店左下角的「立即更新」按钮。
    ///
    /// 这是本次改动的主要收益点：按钮位置**每轮在画面上实时定位**，
    /// 因此完全不需要用户预先设置刷新按钮坐标。四级链的最后两级
    /// （用户校准 → 比例兜底）只在识别失败时接手。
    fn refresh_shop(&mut self, image: Option<&RgbImage>) -> ActionOutcome {
        if let Some(image) = image {
            self.refresh_frame(image);
        }
        let detected = to_point(image.and_then(find_shop_refresh_button));
        let Some(ResolvedPoint { point, source }) =
            self.resolve(Anchor::Refresh, detected, self.calibrated.refresh)
        else {
            log::warn!("[输入] 刷新按钮无可用坐标（识别失败且已禁用比例兜底），放弃点击");
            return ActionOutcome::Rejected;
        };
        self.learn(Anchor::Refresh, point, source);
        match source {
            PointSource::Detected => log::debug!("[输入] 刷新按钮实时识别到 {point:?}"),
            PointSource::Ratio => {
                log::warn!(
                    "[输入] 刷新按钮未识别到，使用比例兜底 {point:?}（若反复出现请检查游戏窗口尺寸）"
                );
            }
            other => log::info!("[输入] 刷新按钮使用{}坐标 {point:?}", other.label()),
        }
        // 窗口已变化时返回 `WindowChanged`，让状态机放弃等待一个不会出现的刷新弹窗；
        // dry-run 返回 `Unknown`（不谎报成功）。
        let outcome = self.click_outcome(point);
        if !outcome.succeeded() && outcome != ActionOutcome::Unknown {
            log::warn!("[输入] 点击刷新按钮失败({})", outcome.as_str());
        }
        if outcome != ActionOutcome::Rejected {
            self.wait_after_action();
        }
        outcome
    }

    // --- 失效回调：停滞保护用 ---
    //
    // 状态机在某个动作状态卡死时会调这些方法，意图是「丢掉可能已失效的坐标，
    // 下一轮重新定位」。对本实现来说**关键的是清掉本轮学到的比例**：
    // 第 2 级（本轮学到）优先于第 3 级（用户校准），一次误检学到错误位置后
    // 会在本轮内一直压住正确的校准值——不在这里清掉，停滞保护就形同虚设。

    fn invalidate_purchase_point(&mut self) {
        // 购买按钮位置由识别层每轮给出，没有可作废的缓存。
        self.learned.clear(Anchor::PurchaseConfirm);
    }

    fn invalidate_purchase_confirm_point(&mut self) {
        self.learned.clear(Anchor::PurchaseConfirm);
        log::info!("[输入] 已作废本轮学到的购买确认坐标，下一轮重新定位");
    }

    fn invalidate_refresh_point(&mut self) {
        self.learned.clear(Anchor::Refresh);
        log::info!("[输入] 已作废本轮学到的刷新按钮坐标，下一轮重新定位");
    }

    fn invalidate_refresh_confirm_point(&mut self) {
        self.learned.clear(Anchor::RefreshConfirm);
        log::info!("[输入] 已作废本轮学到的刷新确认坐标，下一轮重新定位");
    }
}

// ---------------------------------------------------------------------------
// Win32 原语
// ---------------------------------------------------------------------------

/// 客户区尺寸。
#[cfg(windows)]
pub fn client_size(handle: u64) -> Option<(u32, u32)> {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

    let hwnd = handle as HWND;
    let mut rect: RECT = unsafe { std::mem::zeroed() };
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return None;
    }
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    if width <= 0 || height <= 0 {
        return None;
    }
    Some((width as u32, height as u32))
}

#[cfg(not(windows))]
pub fn client_size(_handle: u64) -> Option<(u32, u32)> {
    None
}

/// 还原并激活窗口（最小化状态下先 `SW_RESTORE`）。
#[cfg(windows)]
pub fn activate(handle: u64) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    let hwnd = handle as HWND;
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        if SetForegroundWindow(hwnd) == 0 {
            return Err("SetForegroundWindow 失败（可能被前台锁定策略拒绝）".into());
        }
        if windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() != hwnd {
            return Err("窗口未能成为前台窗口，已拒绝继续输入".into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn activate(_handle: u64) -> Result<(), String> {
    Err("窗口操作仅在 Windows 上可用".into())
}

#[cfg(windows)]
fn post_mouse(handle: u64, message: u32, buttons: usize, point: Point) -> Result<(), String> {
    if unsafe {
        PostMessageW(
            handle as HWND,
            message,
            buttons,
            make_long(point.0, point.1),
        )
    } != 0
    {
        return Ok(());
    }
    // 后续消息会覆盖线程的最后错误，必须在这里读取。
    let error = std::io::Error::last_os_error();
    let step = match message {
        WM_LBUTTONDOWN => "按下",
        WM_LBUTTONUP => "松开",
        _ => "移动",
    };
    let hint = if error.kind() == std::io::ErrorKind::PermissionDenied {
        "，请检查助手和游戏的运行权限"
    } else {
        ""
    };
    Err(format!("鼠标{step}消息投递失败（{error}）{hint}"))
}

#[derive(Debug, PartialEq)]
enum GestureError {
    BeforePress(String),
    AfterPress(String),
}

impl GestureError {
    fn detail(self) -> String {
        match self {
            Self::BeforePress(error) | Self::AfterPress(error) => error,
        }
    }
}

/// 只有按下成功才继续。中途失败仍尝试松开，并保留最先出现的错误。
#[cfg(windows)]
fn post_gesture(
    from: Point,
    mut post: impl FnMut(u32, usize, Point) -> Result<(), String>,
    hold: impl FnOnce(&mut dyn FnMut(Point) -> Result<(), String>) -> Result<(), String>,
) -> Result<(), GestureError> {
    post(WM_MOUSEMOVE, 0, from).map_err(GestureError::BeforePress)?;
    post(WM_LBUTTONDOWN, MK_LBUTTON as usize, from).map_err(GestureError::BeforePress)?;
    let mut last = from;
    let result = hold(&mut |point| {
        post(WM_MOUSEMOVE, MK_LBUTTON as usize, point)?;
        last = point;
        Ok(())
    });
    let released = post(WM_LBUTTONUP, 0, last);
    match (result, released) {
        (Err(first), Err(release)) => Err(format!("{first}，同时{release}")),
        (movement, release) => movement.and(release),
    }
    .map_err(GestureError::AfterPress)
}

/// 以客户区坐标向窗口投递一次左键点击。
pub fn post_click(handle: u64, x: i32, y: i32, hold_ms: u32) -> Result<(), String> {
    post_click_checked(handle, (x, y), hold_ms).map_err(GestureError::detail)
}

#[cfg(windows)]
fn post_click_checked(handle: u64, point: Point, hold_ms: u32) -> Result<(), GestureError> {
    post_gesture(
        point,
        |msg, buttons, p| post_mouse(handle, msg, buttons, p),
        |_| {
            if hold_ms > 0 {
                std::thread::sleep(Duration::from_millis(hold_ms as u64));
            }
            Ok(())
        },
    )
}

#[cfg(not(windows))]
fn post_click_checked(_handle: u64, _point: Point, _hold_ms: u32) -> Result<(), GestureError> {
    Err(GestureError::BeforePress(
        "窗口消息点击仅在 Windows 上可用".into(),
    ))
}

/// 以客户区坐标向窗口投递一次拖拽（按步长插值移动）。
#[cfg(windows)]
pub fn post_drag(handle: u64, from: Point, to: Point, duration_ms: u32) -> Result<(), String> {
    // 步数与 Python 版一致：至少 4 步，最多 16 步，约每 30ms 一步。
    let steps = (duration_ms / 30).clamp(4, 16);
    post_gesture(
        from,
        |msg, buttons, p| post_mouse(handle, msg, buttons, p),
        |move_to| {
            for index in 1..=steps {
                let ratio = index as f32 / steps as f32;
                let x = (from.0 as f32 + (to.0 - from.0) as f32 * ratio).round() as i32;
                let y = (from.1 as f32 + (to.1 - from.1) as f32 * ratio).round() as i32;
                move_to((x, y))?;
                std::thread::sleep(Duration::from_millis(30));
            }
            Ok(())
        },
    )
    .map_err(GestureError::detail)
}

#[cfg(not(windows))]
pub fn post_drag(_handle: u64, _from: Point, _to: Point, _duration_ms: u32) -> Result<(), String> {
    Err("窗口消息拖拽仅在 Windows 上可用".into())
}

#[cfg(windows)]
fn check_pointer(handle: u64, left: i32, top: i32) -> Result<(), String> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, IsChild, WindowFromPoint};
    let mut pointer = POINT { x: 0, y: 0 };
    unsafe {
        if !is_foreground(handle)
            || GetCursorPos(&mut pointer) == 0
            || (pointer.x, pointer.y) != (left, top)
        {
            return Err("游戏已失焦或鼠标已移动".into());
        }
        let hit = WindowFromPoint(pointer);
        if hit != handle as HWND && IsChild(handle as HWND, hit) == 0 {
            return Err("游戏窗口被遮挡".into());
        }
    }
    Ok(())
}

/// 前台合成点击：把客户区坐标换算成屏幕坐标后移动并点击。
#[cfg(windows)]
pub fn foreground_click(handle: u64, x: i32, y: i32, hold_ms: u32) -> Result<(), String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, mouse_event,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;

    let (screen_x, screen_y) = client_to_screen(handle, x, y)
        .ok_or_else(|| "ClientToScreen 失败，无法换算屏幕坐标".to_string())?;
    unsafe {
        SetCursorPos(screen_x, screen_y);
        std::thread::sleep(Duration::from_millis(20));
        check_pointer(handle, screen_x, screen_y)?;
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
        // 与窗口消息路径保持同一档按住时长（下限 20ms，避免零长度按压）。
        std::thread::sleep(Duration::from_millis(hold_ms.max(20) as u64));
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn foreground_click(_handle: u64, _x: i32, _y: i32, _hold_ms: u32) -> Result<(), String> {
    Err("前台点击仅在 Windows 上可用".into())
}

#[cfg(windows)]
pub fn foreground_drag(
    handle: u64,
    from: Point,
    to: Point,
    duration_ms: u32,
) -> Result<(), String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, mouse_event,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;

    let (start_x, start_y) = client_to_screen(handle, from.0, from.1)
        .ok_or_else(|| "ClientToScreen 失败，无法换算屏幕坐标".to_string())?;
    let (end_x, end_y) = client_to_screen(handle, to.0, to.1)
        .ok_or_else(|| "ClientToScreen 失败，无法换算屏幕坐标".to_string())?;

    let steps = if duration_ms == 0 {
        4
    } else {
        (duration_ms / 30).clamp(4, 16)
    };
    unsafe {
        SetCursorPos(start_x, start_y);
        std::thread::sleep(Duration::from_millis(20));
        check_pointer(handle, start_x, start_y)?;
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
        for index in 1..=steps {
            let ratio = index as f32 / steps as f32;
            let x = (start_x as f32 + (end_x - start_x) as f32 * ratio).round() as i32;
            let y = (start_y as f32 + (end_y - start_y) as f32 * ratio).round() as i32;
            SetCursorPos(x, y);
            std::thread::sleep(Duration::from_millis(30));
            if let Err(error) = check_pointer(handle, x, y) {
                mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                return Err(error);
            }
        }
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn foreground_drag(
    _handle: u64,
    _from: Point,
    _to: Point,
    _duration_ms: u32,
) -> Result<(), String> {
    Err("前台拖拽仅在 Windows 上可用".into())
}

/// 客户区坐标 → 屏幕坐标。
#[cfg(windows)]
fn client_to_screen(handle: u64, x: i32, y: i32) -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::{HWND, POINT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;

    let hwnd = handle as HWND;
    let mut point = POINT { x, y };
    if unsafe { ClientToScreen(hwnd, &mut point) } == 0 {
        return None;
    }
    Some((point.x, point.y))
}

/// 抖动偏移：半径是**内容像素**，结果保证不越出客户区。
///
/// `radius = (0,0)` 时原样返回——默认配置就走这条路径，
/// 桌面 UI 的按钮比移动端小，抖动只会降低命中率。
fn jitter_offset(seq: u64, point: Point, radius: (i32, i32), client: (u32, u32)) -> Point {
    let dx = radius.0.max(0);
    let dy = radius.1.max(0);
    if dx == 0 && dy == 0 {
        return point;
    }
    let seed = seq
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((point.0 as u64) << 32)
        .wrapping_add(point.1 as u64);
    let r1 = xorshift64(seed);
    let r2 = xorshift64(r1);
    let offset = |value: i32, radius: i32, rand: u64, bound: u32| {
        let delta = (rand % (2 * radius as u64 + 1)) as i64 - i64::from(radius);
        let max = bound.saturating_sub(1).min(i32::MAX as u32);
        (i64::from(value) + delta).clamp(0, i64::from(max)) as i32
    };
    (
        offset(point.0, dx, r1, client.0),
        offset(point.1, dy, r2, client.1),
    )
}

/// xorshift64：抖动用的确定性伪随机。
///
/// 不引入 `rand`：点数只用来在两个像素之间选一个方向，
/// 但**必须可复现**——同一序列号 + 同一目标点必须得到同一个抖动，
/// 否则回放日志对不上。
fn xorshift64(seed: u64) -> u64 {
    let mut value = seed | 1;
    value ^= value << 13;
    value ^= value >> 7;
    value ^= value << 17;
    value
}

/// 把两个 16 位坐标打包进 LPARAM（等价于 Win32 的 `MAKELONG`）。
fn make_long(x: i32, y: i32) -> isize {
    ((y as u32 & 0xFFFF) << 16 | (x as u32 & 0xFFFF)) as isize
}

#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::System::SystemServices::MK_LBUTTON;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn background_drag_reaches_only_our_hidden_window_and_dry_run_sends_nothing() {
        use std::ptr::null_mut;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW, WS_POPUP,
        };
        // 无 WS_VISIBLE，不激活窗口。只读取本线程自建窗口的消息，不分派给桌面。
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                960,
                540,
                null_mut(),
                null_mut(),
                null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        let messages = || {
            let mut result = Vec::new();
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, hwnd, WM_MOUSEMOVE, WM_LBUTTONUP, PM_REMOVE) }
                != 0
            {
                result.push((msg.message, msg.wParam, msg.lParam));
            }
            result
        };
        let mut actions = WindowActions::new(&BotConfig::default(), hwnd as u64)
            .unwrap()
            .with_dry_run(true);
        let from = (630, 450);
        let to = (630, 150);
        actions.prepare_input().unwrap();
        actions.drag(from, to, 120).unwrap();
        assert!(messages().is_empty());
        let mut actions = actions.with_dry_run(false);
        actions.prepare_input().unwrap();
        actions.drag(from, to, 120).unwrap();
        let sent = messages();
        unsafe { DestroyWindow(hwnd) };
        assert_eq!(sent.len(), 7);
        assert_eq!(sent[0], (WM_MOUSEMOVE, 0, make_long(630, 450)));
        assert_eq!(
            sent[1],
            (WM_LBUTTONDOWN, MK_LBUTTON as usize, make_long(630, 450))
        );
        assert_eq!(
            sent[5],
            (WM_MOUSEMOVE, MK_LBUTTON as usize, make_long(630, 150))
        );
        assert_eq!(sent[6], (WM_LBUTTONUP, 0, make_long(630, 150)));
    }

    #[cfg(windows)]
    #[test]
    fn failed_mouse_down_does_not_drag_or_release() {
        let mut sent = Vec::new();
        let result = post_gesture(
            (10, 30),
            |msg, _, _| {
                sent.push(msg);
                if msg == WM_LBUTTONDOWN {
                    Err("拒绝按下".into())
                } else {
                    Ok(())
                }
            },
            |_| panic!("按下失败后不应继续"),
        );
        assert_eq!(
            result.unwrap_err(),
            GestureError::BeforePress("拒绝按下".into())
        );
        assert_eq!(sent, [WM_MOUSEMOVE, WM_LBUTTONDOWN]);
    }

    #[cfg(windows)]
    #[test]
    fn interrupted_drag_releases_at_last_sent_point_and_preserves_first_error() {
        let mut sent = Vec::new();
        let result = post_gesture(
            (10, 30),
            |msg, _, point| {
                sent.push((msg, point));
                if msg == WM_LBUTTONUP {
                    Err("松开失败".into())
                } else if point == (10, 10) {
                    Err("移动失败".into())
                } else {
                    Ok(())
                }
            },
            |move_to| {
                move_to((10, 20))?;
                move_to((10, 10))?;
                panic!("投递失败后不应继续拖动")
            },
        );
        assert_eq!(
            result.unwrap_err(),
            GestureError::AfterPress("移动失败，同时松开失败".into())
        );
        assert_eq!(sent.last(), Some(&(WM_LBUTTONUP, (10, 20))));
    }

    #[test]
    fn make_long_packs_client_coordinates() {
        // 低 16 位是 x，高 16 位是 y。
        let packed = make_long(0x1234, 0x5678);
        assert_eq!(packed as u32 & 0xFFFF, 0x1234);
        assert_eq!((packed as u32 >> 16) & 0xFFFF, 0x5678);
    }

    #[test]
    fn make_long_handles_negative_coordinates() {
        // 负坐标按 16 位补码截断，与 MAKELONG 行为一致。
        let packed = make_long(-1, -1);
        assert_eq!(packed as u32 & 0xFFFF, 0xFFFF);
        assert_eq!((packed as u32 >> 16) & 0xFFFF, 0xFFFF);
    }

    #[test]
    fn zero_jitter_is_exactly_off() {
        let client = (2880, 1704);
        assert_eq!(jitter_offset(1, (500, 400), (0, 0), client), (500, 400));
        assert_eq!(jitter_offset(7, (500, 400), (0, 5), client).0, 500);
    }

    #[test]
    fn jitter_stays_within_radius_and_client_bounds() {
        let client = (2880, 1704);
        let radius = (11, 11);
        for seq in 0..200u64 {
            let point = jitter_offset(seq, (1440, 852), radius, client);
            assert!((point.0 - 1440).abs() <= radius.0, "{point:?}");
            assert!((point.1 - 852).abs() <= radius.1, "{point:?}");

            // 贴边时不许抖出客户区。
            let corner = jitter_offset(seq, (0, 0), radius, client);
            assert!(corner.0 >= 0 && corner.1 >= 0, "{corner:?}");
            let far = jitter_offset(seq, (2879, 1703), radius, client);
            assert!(far.0 <= 2879 && far.1 <= 1703, "{far:?}");
        }
    }

    #[test]
    fn jitter_never_wraps_even_at_integer_limits() {
        let radius = (i32::MAX, i32::MAX);
        for seq in 0..20_000 {
            let result = jitter_offset(seq, (i32::MAX, i32::MIN), radius, (u32::MAX, 1));
            assert!(result.0 >= 0 && result.1 == 0, "seq={seq}");
            assert_eq!(jitter_offset(seq, (0, 0), radius, (1, 0)), (0, 0));
        }
    }

    #[test]
    fn jitter_is_deterministic_for_the_same_sequence() {
        let client = (2880, 1704);
        let radius = (11, 11);
        assert_eq!(
            jitter_offset(42, (1000, 700), radius, client),
            jitter_offset(42, (1000, 700), radius, client)
        );
        assert_ne!(
            jitter_offset(42, (1000, 700), radius, client),
            jitter_offset(43, (1000, 700), radius, client)
        );
    }
}
