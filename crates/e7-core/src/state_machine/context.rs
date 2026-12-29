//! 状态机共享上下文。
//!
//! 视觉、窗口捕获和输入动作通过 `ports` 中的 trait 注入；核心层不依赖
//! Windows API，因此可以在离线回放和单元测试中复用状态机。

use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

use image::RgbImage;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::config::BotConfig;
use crate::detection::Detection;
use crate::failure_recorder::FailureRecorder;
use crate::item::ItemKind;
use crate::ports::{Actions, Capture, CaptureError, Detector, PageSignals};
use crate::shop_flow::ShopFlow;
use crate::stats::RunStats;

/// 本轮内「已尝试但失败」的购买目标 key。
///
/// 由物品类型 + 三个分桶后的坐标组成：坐标分桶而非精确匹配，
/// 因为滚动后同一商品的像素位置会有轻微偏移。
pub type PurchaseAttemptKey = (ItemKind, i32, i32, i32);

fn frame_hash(image: &RgbImage) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    image.width().hash(&mut hasher);
    image.height().hash(&mut hasher);
    image.as_raw().hash(&mut hasher);
    hasher.finish()
}

/// 坐标分桶，容忍模板匹配的 1–2 像素抖动。
///
/// Why: 直接用精确坐标做 key 会让同一商品生成不同 key，无法去重；
///      bucket_size=16 是经验值——大于抖动范围，又小于相邻商品间距。
pub fn bucket_coordinate(value: i32, bucket_size: i32) -> i32 {
    if value < 0 || bucket_size <= 0 {
        return -1;
    }
    ((i64::from(value) + i64::from(bucket_size / 2)) / i64::from(bucket_size)) as i32
}

/// 判定连续两帧命中只需保存前一帧的证据。
#[derive(Debug, Clone, Default)]
pub struct AdaptiveDialogDetector {
    previous: bool,
}

impl AdaptiveDialogDetector {
    pub fn check_ready(&mut self, found: bool) -> bool {
        let previous = std::mem::replace(&mut self.previous, found);
        previous && found
    }

    pub fn reset(&mut self) {
        self.previous = false;
    }
}

/// 运行时按单调时钟累计，回放只消耗显式推进的时间。
#[derive(Clone, Copy)]
enum Clock {
    Running(Instant),
    Paused,
    Replay { paused: bool },
}

/// 已检测位置跟踪器（IOU 去重）。
///
/// Why: 滚动过程中上一半区底部的商品会在下一半区顶部再次出现；
///      用 IOU 而非精确匹配，因为滚动距离不固定。
#[derive(Debug, Clone)]
pub struct PositionTracker {
    boxes: Vec<(i32, i32, i32, i32)>,
    overlap_threshold: f32,
}

impl Default for PositionTracker {
    fn default() -> Self {
        Self {
            boxes: Vec::new(),
            overlap_threshold: 0.3,
        }
    }
}

impl PositionTracker {
    pub fn add_detected(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.boxes
            .push((x, y, x.saturating_add(w), y.saturating_add(h)));
    }

    pub fn is_already_detected(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        let candidate = (x, y, x.saturating_add(w), y.saturating_add(h));
        self.boxes
            .iter()
            .any(|known| iou(candidate, *known) > self.overlap_threshold)
    }

    pub fn reset(&mut self) {
        self.boxes.clear();
    }
}

fn iou(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> f32 {
    let (ax1, ay1, ax2, ay2) = a;
    let (bx1, by1, bx2, by2) = b;
    let ix1 = ax1.max(bx1);
    let iy1 = ay1.max(by1);
    let ix2 = ax2.min(bx2);
    let iy2 = ay2.min(by2);
    if ix2 <= ix1 || iy2 <= iy1 {
        return 0.0;
    }
    let inter = ((ix2 - ix1) as f32) * ((iy2 - iy1) as f32);
    let area_a = ((ax2 - ax1) as f32) * ((ay2 - ay1) as f32);
    let area_b = ((bx2 - bx1) as f32) * ((by2 - by1) as f32);
    let union = area_a + area_b - inter;
    if union <= 0.0 {
        return 0.0;
    }
    inter / union
}

/// 一次危险动作的有限长度审计记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionAuditEntry {
    pub tick: u64,
    /// 本次动作所属的操作链 id——把「进入购买→点击→确认弹窗→完成/失败」
    /// 这一串条目串到同一个号上，回放时可按 id 还原一次完整操作。
    /// 进入一次购买/刷新流程时由 `RunnerContext::begin_operation` 分配。
    pub operation_id: u64,
    pub state: String,
    pub operation: String,
    pub result: String,
    pub detail: String,
    pub before_frame_hash: Option<u64>,
    pub after_frame_hash: Option<u64>,
}

/// 状态机共享上下文。
pub struct RunnerContext {
    // --- 注入的服务 ---
    pub capture: Box<dyn Capture>,
    pub detector: Box<dyn Detector>,
    pub actions: Box<dyn Actions>,

    // --- 配置与统计 ---
    pub config: BotConfig,
    pub stats: RunStats,

    // --- 运行态 ---
    pub should_stop: bool,
    /// 状态机主动请求的停止原因；runner 在 tick 末尾取走并转成 `Stopped`。
    /// `None` 表示不是工作流主动停止。
    pub stop_reason: Option<String>,
    pub tick_count: u64,
    pub last_state_name: String,
    pub state_entered_ms: u64,
    /// Android 版工作流的运行态（pending 购买/刷新、预算、轮询截止时间）。
    pub flow: ShopFlow,
    /// 最近一次货架扫描，供界面按需取走。
    pub scan_message: Option<String>,
    /// 最近一帧的页面级信号，只用于诊断和失败工件。
    pub last_page_signals: PageSignals,
    pub shelf_before: Option<crate::ports::ShelfSamples>,
    clock: Clock,
    elapsed: Duration,

    // 同时只能有一个被选中的商品，保留它所属帧的完整证据。
    pub(super) selection: Option<super::states::Selection>,
    pub reliable_empty_scan_count: u32,
    pub last_image: Option<RgbImage>,

    // --- 购买 ---
    pub(super) verifying_icon_only: bool,
    pub(super) purchased_rows: Vec<(ItemKind, u32)>,
    pub round_purchased_kinds: HashSet<ItemKind>,
    pub attempted_purchase_keys: HashSet<PurchaseAttemptKey>,

    // --- 刷新 ---
    pub refresh_attempt_count: u32,
    pub refresh_dialog_wait_ticks: u32,

    // --- 滚动 ---
    pub has_scrolled: bool,

    // --- 错误通道 ---
    //
    // `State::execute` 只返回下一个状态名，没有错误通道；截图失败/致命错误
    // 这类需要中断或等待的情况写在这里，由 runner 在 tick 结束后统一取走。
    /// 本轮 tick 内发生的截图错误（可恢复的窗口不可用 / 不可恢复错误）。
    pub capture_error: Option<CaptureError>,
    /// 需要终止整个运行的致命错误（如刷新后未确认新列表）。
    pub fatal_error: Option<String>,

    // --- 内部检测器 ---
    pub purchase_dialog_detector: AdaptiveDialogDetector,
    pub refresh_dialog_detector: AdaptiveDialogDetector,

    /// 下一个待分配的操作链 id（单调递增）。
    operation_id_seq: u64,
    /// 当前进行中的操作链 id；`None` 表示不在任何操作内（纯检测/滚动）。
    current_operation_id: Option<u64>,

    /// 失败工件记录器；`config.enable_failure_recorder` 为假时是 `None`。
    pub failure_recorder: Option<FailureRecorder>,
    /// 最近动作审计，限制长度避免长期运行无限增长。
    pub action_audit: VecDeque<ActionAuditEntry>,
}

impl RunnerContext {
    pub fn new(
        config: BotConfig,
        capture: Box<dyn Capture>,
        detector: Box<dyn Detector>,
        actions: Box<dyn Actions>,
    ) -> Self {
        // 必须在 `config` 被移动进结构体之前读取开关与配额。
        let failure_recorder = config
            .enable_failure_recorder
            .then(|| FailureRecorder::with_quota(FAILURE_OUTPUT_DIR, config.failure_max_artifacts));
        let flow = ShopFlow::new(&config);
        let clock = if config.fake_mode {
            Clock::Replay { paused: false }
        } else {
            Clock::Running(Instant::now())
        };
        Self {
            capture,
            detector,
            actions,
            config,
            stats: RunStats::default(),
            should_stop: false,
            stop_reason: None,
            tick_count: 0,
            last_state_name: "idle".into(),
            state_entered_ms: 0,
            flow,
            scan_message: None,
            last_page_signals: PageSignals::default(),
            shelf_before: None,
            clock,
            elapsed: Duration::ZERO,
            selection: None,
            reliable_empty_scan_count: 0,
            last_image: None,
            verifying_icon_only: false,
            purchased_rows: Vec::new(),
            round_purchased_kinds: HashSet::new(),
            attempted_purchase_keys: HashSet::new(),
            refresh_attempt_count: 0,
            refresh_dialog_wait_ticks: 0,
            has_scrolled: false,
            capture_error: None,
            fatal_error: None,
            purchase_dialog_detector: AdaptiveDialogDetector::default(),
            refresh_dialog_detector: AdaptiveDialogDetector::default(),
            operation_id_seq: 0,
            current_operation_id: None,
            failure_recorder,
            action_audit: VecDeque::with_capacity(256),
        }
    }

    /// 单调时钟（毫秒），不含暂停期间消耗的墙钟时间。
    ///
    /// 恒 ≥ 1：与 Python 的 `int(time.monotonic() * 1000)` 一样不会取到 0，
    /// 因为 `state_entered_ms == 0` 被用作「尚未进入任何状态」的哨兵值。
    pub fn now_ms(&self) -> u64 {
        self.elapsed_ms().saturating_add(1)
    }

    pub fn is_paused(&self) -> bool {
        matches!(self.clock, Clock::Paused | Clock::Replay { paused: true })
    }

    pub fn set_paused(&mut self, paused: bool) {
        if paused == self.is_paused() {
            return;
        }
        self.clock = match self.clock {
            Clock::Running(since) => {
                self.elapsed = self.elapsed.saturating_add(since.elapsed());
                Clock::Paused
            }
            Clock::Paused => Clock::Running(Instant::now()),
            Clock::Replay { .. } => Clock::Replay { paused },
        };
        if !paused {
            self.state_entered_ms = self.now_ms();
        }
    }

    /// 回放暂停时丢弃经过的时间，恢复后也不补记。
    pub fn advance_clock_ms(&mut self, ms: u64) {
        if !self.is_paused() {
            self.elapsed = self.elapsed.saturating_add(Duration::from_millis(ms));
        }
    }

    pub fn stop(&mut self) {
        self.should_stop = true;
    }

    /// 工作流主动停止，并带上语义原因（由 runner 转成 `RunnerEvent::Stopped`）。
    pub fn stop_with(&mut self, reason: impl Into<String>) {
        self.stop_reason = Some(reason.into());
        self.should_stop = true;
    }

    /// 有效运行时间，不含暂停区间。为 now_ms 的未初始化哨兵保留一个值。
    pub fn elapsed_ms(&self) -> u64 {
        let duration = match self.clock {
            Clock::Running(since) => self.elapsed.saturating_add(since.elapsed()),
            _ => self.elapsed,
        };
        duration.as_millis().min(u128::from(u64::MAX - 1)) as u64
    }

    // ------------------------------------------------------------------
    // 操作链 id
    // ------------------------------------------------------------------

    /// 开启一个新操作链（一次购买尝试 / 一次刷新尝试），返回分配到的 id。
    /// 之后到 `end_operation` 之前的审计条目与失败工件都带这个号。
    pub fn begin_operation(&mut self) -> u64 {
        self.operation_id_seq = self.operation_id_seq.saturating_add(1);
        self.current_operation_id = Some(self.operation_id_seq);
        self.operation_id_seq
    }

    /// 关闭当前操作链（操作完成或被放弃）。
    pub fn end_operation(&mut self) {
        self.current_operation_id = None;
    }

    /// 当前操作链 id；`0` 表示不在任何操作内。
    pub fn current_operation_id(&self) -> u64 {
        self.current_operation_id.unwrap_or(0)
    }

    /// 当前帧哈希，供动作审计使用：调用方只需一个 u64，不必克隆整帧
    /// （1920x1080 约 6 MB，滚动/刷新密集时每 tick 都会分配一次）。
    pub fn frame_hash_now(&self) -> Option<u64> {
        self.last_image.as_ref().map(frame_hash)
    }

    pub fn record_action(
        &mut self,
        operation: impl Into<String>,
        result: impl Into<String>,
        detail: impl Into<String>,
        before_frame_hash: Option<u64>,
        after_frame_hash: Option<u64>,
    ) {
        let entry = ActionAuditEntry {
            tick: self.tick_count,
            operation_id: self.current_operation_id(),
            state: self.last_state_name.clone(),
            operation: operation.into(),
            result: result.into(),
            detail: detail.into(),
            before_frame_hash,
            after_frame_hash,
        };
        if self.action_audit.len() >= 256 {
            self.action_audit.pop_front();
        }
        self.action_audit.push_back(entry);
    }

    // ------------------------------------------------------------------
    // 重置
    // ------------------------------------------------------------------

    pub(super) fn remember_shelf(&mut self) {
        self.shelf_before = self
            .last_image
            .as_ref()
            .and_then(|image| self.detector.shelf(image));
    }

    pub fn reset_purchase_state(&mut self) {
        self.flow.pending_purchase = None;
        self.flow.purchase_settle_until_ms = 0;
        self.flow.purchase_verify_deadline_ms = 0;
    }

    pub fn reset_idle_state(&mut self) {
        self.restart_detection_flow();
        self.round_purchased_kinds.clear();
        self.purchased_rows.clear();
        self.attempted_purchase_keys.clear();
        self.last_page_signals = PageSignals::default();
    }

    /// 停滞重启保留当前页的购买记录，避免再次派发已经失败的动作。
    pub fn restart_detection_flow(&mut self) {
        self.selection = None;
        self.shelf_before = None;
        self.refresh_attempt_count = 0;
        self.refresh_dialog_wait_ticks = 0;
        self.has_scrolled = false;
        self.reliable_empty_scan_count = 0;
        self.flow.reset_runtime();
    }

    /// 一次刷新验证成功后的收尾：记录消耗、重置扫描/购买轮次。
    pub fn complete_refresh(&mut self, cost: u32) {
        self.stats.record_refresh(cost);
        self.flow.on_refresh_verified();
        self.flow.purchase_entry_attempts = 0;
        self.has_scrolled = false;
        self.reset_purchase_state();
        self.attempted_purchase_keys.clear();
        self.round_purchased_kinds.clear();
        self.purchased_rows.clear();
        self.end_operation();
    }

    /// 一次购买验证成功后的收尾。
    pub fn complete_purchase(&mut self, kind: crate::item::ItemKind) {
        self.stats.record_purchase(kind);
        self.round_purchased_kinds.insert(kind);
        if !self.config.fake_mode
            && let Some(pending) = self.flow.pending_purchase
        {
            self.purchased_rows.push((kind, pending.entry_y));
        }
        self.flow.on_purchase_verified();
        self.end_operation();
        self.selection = None;
    }

    // ------------------------------------------------------------------
    // 购买目标去重
    // ------------------------------------------------------------------

    pub fn purchase_attempt_key(&self, detection: &Detection) -> PurchaseAttemptKey {
        let (buy_x, buy_y) = detection
            .buy_point()
            .and_then(|(x, y)| Some((i32::try_from(x).ok()?, i32::try_from(y).ok()?)))
            .unwrap_or((-1, -1));
        let center_y = detection
            .y
            .saturating_add(detection.height / 2)
            .min(i32::MAX as u32) as i32;
        (
            detection.item_kind,
            bucket_coordinate(buy_x, 16),
            bucket_coordinate(buy_y, 16),
            bucket_coordinate(center_y, 16),
        )
    }

    pub fn mark_purchase_attempt_failed(&mut self, detection: &Detection, reason: &str) {
        let key = self.purchase_attempt_key(detection);
        self.attempted_purchase_keys.insert(key);
        if !reason.is_empty() {
            log::debug!(
                "[状态机] 记录失败购买目标: {} reason={reason}",
                detection.item_kind.display_name()
            );
        }
        self.record_purchase_failure_artifact(detection, reason, key);
    }

    pub fn is_purchase_attempt_failed(&self, detection: &Detection) -> bool {
        self.attempted_purchase_keys
            .contains(&self.purchase_attempt_key(detection))
    }

    /// 记录一次刷新失败工件。
    ///
    /// 与购买侧一样，记录失败绝不外抛：`FailureRecorder::record` 内部已把
    /// 所有 IO 错误降级成日志。没有画面（`last_image` 为空）时只留日志。
    pub fn record_refresh_failure(&mut self, reason: &str) {
        if !reason.is_empty() {
            log::debug!("[状态机] 记录刷新失败: reason={reason}");
        }
        if self.failure_recorder.is_none() || self.last_image.is_none() {
            return;
        }
        let metadata = self.refresh_failure_metadata(reason);
        // 下面两行分别借用 `failure_recorder` 与 `last_image` 两个互不相交的字段，
        // 因此不必克隆整帧画面。
        let Some(recorder) = self.failure_recorder.as_mut() else {
            return;
        };
        let Some(image) = self.last_image.as_ref() else {
            return;
        };
        recorder.record(image, "refresh_failed", metadata);
    }

    /// 构造购买失败工件的元数据。字段名与 Python 版逐一对齐，便于两版工件互相比较。
    fn purchase_failure_metadata(
        &self,
        detection: &Detection,
        reason: &str,
        attempt_key: PurchaseAttemptKey,
    ) -> Map<String, Value> {
        let (buy_x, buy_y) = detection
            .buy_point()
            .map(|(x, y)| (x as i64, y as i64))
            .unwrap_or((-1, -1));
        let bbox = detection.bbox();
        let bbox_json = json_array([bbox.0 as i64, bbox.1 as i64, bbox.2 as i64, bbox.3 as i64]);
        let (kind, bucket_x, bucket_y, bucket_center_y) = attempt_key;

        let mut metadata = self.common_failure_metadata("purchase_attempt_failed", reason);
        metadata.insert(
            "item_kind".into(),
            Value::String(item_kind_value(detection.item_kind).to_string()),
        );
        metadata.insert("buy_point".into(), json_array([buy_x, buy_y]));
        metadata.insert("bbox".into(), bbox_json.clone());
        metadata.insert("detection_box".into(), bbox_json);
        metadata.insert(
            "attempt_key".into(),
            json_array([
                Value::String(item_kind_value(kind).to_string()),
                Value::from(bucket_x),
                Value::from(bucket_y),
                Value::from(bucket_center_y),
            ]),
        );
        // Python 版把这几项固定写成 "unknown"——Rust 侧同样还没有这些诊断数据源，
        // 保留字段是为了让两版产出的 JSON 结构一致。
        metadata.insert("template_match_status".into(), "unknown".into());
        metadata.insert("price_match_status".into(), "unknown".into());
        metadata.insert("last_action".into(), "unknown".into());
        metadata
    }

    /// 构造刷新失败工件的元数据。
    fn refresh_failure_metadata(&self, reason: &str) -> Map<String, Value> {
        let mut metadata = self.common_failure_metadata("refresh_failed", reason);
        metadata.insert(
            "refresh_attempt_count".into(),
            Value::from(self.refresh_attempt_count),
        );
        metadata.insert(
            "refresh_dialog_wait_ticks".into(),
            Value::from(self.refresh_dialog_wait_ticks),
        );
        metadata
    }

    /// 两类工件共有的字段。
    fn common_failure_metadata(&self, reason: &str, failure_reason: &str) -> Map<String, Value> {
        let mut metadata = Map::new();
        metadata.insert("state".into(), Value::String(self.last_state_name.clone()));
        metadata.insert(
            "operation_id".into(),
            Value::from(self.current_operation_id()),
        );
        metadata.insert("reason".into(), Value::String(reason.to_string()));
        metadata.insert(
            "failure_reason".into(),
            Value::String(failure_reason.to_string()),
        );
        metadata.insert(
            "round_purchased_kinds".into(),
            json_array(
                sorted_item_kind_values(&self.round_purchased_kinds)
                    .into_iter()
                    .map(|kind| Value::String(kind.to_string())),
            ),
        );
        metadata.insert(
            "attempted_purchase_count".into(),
            Value::from(self.attempted_purchase_keys.len()),
        );
        metadata.insert("refreshes".into(), Value::from(self.stats.refreshes));
        metadata.insert(
            "skystones_used".into(),
            Value::from(self.stats.skystones_used),
        );
        metadata
    }

    /// 落盘购买失败工件。
    fn record_purchase_failure_artifact(
        &mut self,
        detection: &Detection,
        reason: &str,
        attempt_key: PurchaseAttemptKey,
    ) {
        if self.failure_recorder.is_none() || self.last_image.is_none() {
            return;
        }
        let metadata = self.purchase_failure_metadata(detection, reason, attempt_key);
        // 同 `record_refresh_failure`：分两次取字段，避免克隆整帧画面。
        let Some(recorder) = self.failure_recorder.as_mut() else {
            return;
        };
        let Some(image) = self.last_image.as_ref() else {
            return;
        };
        recorder.record(image, "purchase_attempt_failed", metadata);
    }
}

/// 工件输出目录，与 Python 版默认值一致（相对当前工作目录）。
const FAILURE_OUTPUT_DIR: &str = "failures";

fn json_array<T: Into<Value>>(items: impl IntoIterator<Item = T>) -> Value {
    Value::Array(items.into_iter().map(Into::into).collect())
}

/// `ItemKind` 的 serde 名称，与 Python 枚举的 `.value` 一致。
fn item_kind_value(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::MysticMedal => "mystic_medal",
        ItemKind::CovenantBookmark => "covenant_bookmark",
        ItemKind::FriendshipBookmark => "friendship_bookmark",
        ItemKind::EpicGear => "epic_gear",
        ItemKind::HeroicGear => "heroic_gear",
        ItemKind::Artifact => "artifact",
        ItemKind::MolaSeed => "mola_seed",
    }
}

/// Python 版用 `sorted(...)` 输出物品类型集合；这里排序后语义等价。
fn sorted_item_kind_values(kinds: &HashSet<ItemKind>) -> Vec<&'static str> {
    let mut values: Vec<&'static str> = kinds.iter().map(|kind| item_kind_value(*kind)).collect();
    values.sort_unstable();
    values
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use image::Rgb;

    use super::*;
    use crate::testing::{StubActions, StubCapture, StubDetector, detection_with_buy};

    #[test]
    fn bucket_tolerates_small_jitter() {
        // 同一个桶覆盖 [16k-8, 16k+7]，桶内抖动不应产生新 key。
        assert_eq!(bucket_coordinate(100, 16), bucket_coordinate(103, 16));
        assert_ne!(bucket_coordinate(100, 16), bucket_coordinate(140, 16));
        assert_eq!(bucket_coordinate(-1, 16), -1);
    }

    #[test]
    fn position_tracker_dedupes_overlapping_boxes() {
        let mut tracker = PositionTracker::default();
        tracker.add_detected(100, 100, 50, 50);
        assert!(tracker.is_already_detected(102, 101, 50, 50));
        assert!(!tracker.is_already_detected(400, 400, 50, 50));
        tracker.reset();
        assert!(!tracker.is_already_detected(100, 100, 50, 50));
    }

    #[test]
    fn adaptive_detector_requires_two_consecutive_frames() {
        let mut detector = AdaptiveDialogDetector::default();
        assert!(!detector.check_ready(true));
        assert!(detector.check_ready(true));
        detector.reset();
        assert!(!detector.check_ready(true));
    }

    // ------------------------------------------------------------------
    // 失败工件记录
    // ------------------------------------------------------------------

    fn test_context(output_dir: &Path, enabled: bool) -> RunnerContext {
        let config = BotConfig {
            enable_failure_recorder: enabled,
            ..Default::default()
        };
        let mut ctx = RunnerContext::new(
            config,
            Box::new(StubCapture::new(8, 8)),
            Box::new(StubDetector::empty()),
            Box::new(StubActions::default()),
        );
        ctx.last_image = Some(RgbImage::from_pixel(8, 6, Rgb([9, 9, 9])));
        ctx.last_state_name = "purchasing".into();
        // 真实运行时目录来自配置；测试改写为临时目录，避免污染工作区。
        ctx.failure_recorder = enabled.then(|| FailureRecorder::new(output_dir));
        ctx
    }

    /// 每个测试用独立目录，避免并行执行时互相踩到。
    fn unique_dir(tag: &str) -> PathBuf {
        crate::testing::temp_root().join(format!("e7-ctx-failure-{tag}-{}", std::process::id()))
    }

    fn read_metadata_for(image_path: &Path) -> Value {
        let text = fs::read_to_string(image_path.with_extension("json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// 目录里唯一那张截图。目录不存在或没有 png 时返回 `None`。
    fn sole_screenshot(dir: &Path) -> Option<PathBuf> {
        fs::read_dir(dir).ok()?.find_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()? == "png").then_some(path)
        })
    }

    #[test]
    fn purchase_failure_writes_artifact_with_expected_fields() {
        let dir = unique_dir("purchase");
        let _ = fs::remove_dir_all(&dir);
        let mut ctx = test_context(&dir, true);
        ctx.round_purchased_kinds.insert(ItemKind::MysticMedal);
        ctx.stats.record_refresh(3);

        let detection = detection_with_buy(ItemKind::CovenantBookmark, 100, 200);
        ctx.mark_purchase_attempt_failed(&detection, "dialog_mismatch");

        let path = sole_screenshot(&dir).expect("应当写出截图");
        let value = read_metadata_for(&path);
        assert_eq!(value["state"], "purchasing");
        assert_eq!(value["reason"], "purchase_attempt_failed");
        assert_eq!(value["failure_reason"], "dialog_mismatch");
        assert_eq!(value["item_kind"], "covenant_bookmark");
        assert_eq!(value["buy_point"], serde_json::json!([300, 200]));
        assert_eq!(value["bbox"], serde_json::json!([100, 200, 40, 40]));
        assert_eq!(
            value["round_purchased_kinds"],
            serde_json::json!(["mystic_medal"])
        );
        assert_eq!(value["attempted_purchase_count"], 1);
        assert_eq!(value["refreshes"], 1);
        assert_eq!(value["skystones_used"], 3);
        // attempt_key 首项是物品类型的 serde 名称，后三项是分桶坐标。
        assert_eq!(value["attempt_key"][0], "covenant_bookmark");
        assert_eq!(value["attempt_key"].as_array().unwrap().len(), 4);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_failure_records_attempt_counters() {
        let dir = unique_dir("refresh");
        let _ = fs::remove_dir_all(&dir);
        let mut ctx = test_context(&dir, true);
        ctx.refresh_attempt_count = 7;
        ctx.refresh_dialog_wait_ticks = 5;

        ctx.record_refresh_failure("refresh_dialog_timeout");

        let path = sole_screenshot(&dir).expect("应当写出截图");
        let value = read_metadata_for(&path);
        assert_eq!(value["reason"], "refresh_failed");
        assert_eq!(value["failure_reason"], "refresh_dialog_timeout");
        assert_eq!(value["refresh_attempt_count"], 7);
        assert_eq!(value["refresh_dialog_wait_ticks"], 5);
        assert_eq!(value["state"], "purchasing");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disabled_recorder_skips_disk_writes() {
        let dir = unique_dir("disabled");
        let _ = fs::remove_dir_all(&dir);
        let mut ctx = test_context(&dir, false);
        let detection = detection_with_buy(ItemKind::MysticMedal, 10, 10);

        ctx.mark_purchase_attempt_failed(&detection, "missing_buy_point");
        ctx.record_refresh_failure("refresh_click_failed");

        assert!(!dir.exists(), "关闭记录器后不应创建目录");
        // 去重集合仍要生效：记录工件是附带行为，不影响主流程。
        assert!(ctx.is_purchase_attempt_failed(&detection));
    }

    #[test]
    fn missing_image_does_not_block_failure_bookkeeping() {
        let dir = unique_dir("no-image");
        let _ = fs::remove_dir_all(&dir);
        let mut ctx = test_context(&dir, true);
        ctx.last_image = None;
        let detection = detection_with_buy(ItemKind::Artifact, 50, 60);

        ctx.mark_purchase_attempt_failed(&detection, "purchase_click_failed");
        ctx.record_refresh_failure("refresh_list_not_confirmed");

        assert!(ctx.is_purchase_attempt_failed(&detection));
        assert!(!dir.exists(), "没有画面时不应写出工件");
    }
}
