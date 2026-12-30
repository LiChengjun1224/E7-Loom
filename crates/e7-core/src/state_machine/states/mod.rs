//! 秘密商店状态机（从 Android 版 `assets/lua-shop` 工作流移植）。
//!
//! 业务顺序与 Lua 工作流一致：
//! 1. 每轮先**整页观测**（screen / obtained / anchor / rows_ready / bottom /
//!    diamonds_insufficient），再决定买、滚动、刷新还是等自然刷新；
//! 2. 一次只派发一个危险动作，未验证完成的购买/刷新优先处理；
//! 3. 购买以「同一行的同一类商品从画面上消失」为记账依据，点击成功不算成功；
//! 4. 刷新确认后再观测到健康的新页面才记账，每次 3 颗天空石；
//! 5. 钻石不足时只等 3 秒自然刷新，不消耗刷新预算；
//! 6. 真实输入结果未知时保守停止，不盲目重试。
//!
//! 状态名沿用旧版（`detecting` / `purchasing` / `refreshing` …），
//! UI、CLI 和诊断输出的稳定契约保持不变。

use crate::ScanOutcome;
use image::RgbImage;
use std::sync::Arc;

use super::{State, StateId, context::RunnerContext};
use crate::detection::Detection;
use crate::item::ItemKind;
use crate::ports::{ActionOutcome, Detector};
use crate::shop_flow::{
    PURCHASE_SETTLE_MS, PURCHASE_VERIFY_MS, PendingPurchase, PendingRefresh, REFRESH_RETRY_MS,
    REFRESH_VERIFY_MS, same_row,
};

// ---------------------------------------------------------------------------
// 共享辅助
// ---------------------------------------------------------------------------

fn item_priority(kind: ItemKind) -> u8 {
    // 与 Android 版行内顺序一致：先圣约书签（holy），再神秘奖牌（mystery）。
    match kind {
        ItemKind::CovenantBookmark => 0,
        ItemKind::MysticMedal => 1,
        _ => 2,
    }
}

/// 下标只由同一份不可变扫描结果生成，切换帧时证据仍然有效。
#[derive(Clone)]
pub(super) struct Selection {
    scan: Arc<ScanOutcome>,
    index: usize,
}

impl Selection {
    pub(super) fn detection(&self) -> &Detection {
        &self.scan.detections[self.index]
    }
}

/// 同分取首个候选，与原来的稳定排序一致。
pub(super) fn choose_item(ctx: &RunnerContext, scan: &Arc<ScanOutcome>) -> Option<Selection> {
    let (index, _) = scan
        .detections
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            d.decision.is_confirmed()
                && ctx.flow.can_buy(d.item_kind, &ctx.stats)
                && !ctx.is_purchase_attempt_failed(d)
                && !already_purchased(ctx, d)
        })
        .min_by_key(|(_, d)| (d.y, item_priority(d.item_kind)))?;
    Some(Selection {
        scan: Arc::clone(scan),
        index,
    })
}

/// 页面不健康时的轮询。返回 `Detecting` 自身作为心跳，避免被停滞保护误判。
fn poll_page(ctx: &mut RunnerContext) -> Option<StateId> {
    ctx.reliable_empty_scan_count = 0;
    if ctx.flow.poll_page(ctx.now_ms()) {
        ctx.stop_with("page_observation_timeout");
        Some(StateId::Idle)
    } else {
        Some(StateId::Detecting)
    }
}

fn detection_from_pending(pending: PendingPurchase) -> Detection {
    let mut detection = Detection::new(
        pending.item_kind,
        pending.entry_x,
        pending.entry_y,
        pending.entry_width.max(1),
        pending.entry_height.max(1),
        1.0,
    );
    if let (Some(bx), Some(by)) = (pending.buy_x, pending.buy_y) {
        detection = detection.with_buy_position(bx, by);
    }
    detection
}

fn same_pending_item(detection: &Detection, pending: PendingPurchase) -> bool {
    detection.item_kind == pending.item_kind && same_row(detection.y, pending.entry_y)
}

// 售罄后图标可能保留，低分但仍带按钮的候选不能作为售罄证据。
fn already_purchased(ctx: &RunnerContext, hit: &Detection) -> bool {
    ctx.purchased_rows
        .iter()
        .any(|&(kind, y)| kind == hit.item_kind && same_row(y, hit.y))
}

fn icon_only(hit: &Detection) -> bool {
    hit.decision == crate::detection::Decision::Probable && hit.buy_point().is_none()
}

// 颜色快扫命中另一行时会跳过模板搜索。点击前和购买后都不能据此判定目标消失。
fn scan_for_row(
    detector: &mut dyn Detector,
    image: &RgbImage,
    kind: ItemKind,
    y: u32,
) -> Arc<ScanOutcome> {
    let mut scan = detector.scan_shared(image);
    if !scan.is_invalid_frame()
        && !scan.detections.is_empty()
        && !scan
            .confirmed()
            .any(|d| d.item_kind == kind && same_row(d.y, y))
    {
        detector.complete_scan(image, Arc::make_mut(&mut scan));
    }
    scan
}

// None 表示没有可靠证据，既不能计作成交，也不能回到入口重试。
fn pending_item_visible(ctx: &mut RunnerContext, pending: PendingPurchase) -> Option<bool> {
    let consecutive = std::mem::take(&mut ctx.verifying_icon_only);
    let image = ctx.last_image.as_ref()?;
    let scan = scan_for_row(
        ctx.detector.as_mut(),
        image,
        pending.item_kind,
        pending.entry_y,
    );
    let signals = ctx.detector.page_signals(image);
    if scan.is_invalid_frame()
        || (!scan.reliable_empty && scan.detections.is_empty())
        || signals.screen == Some(false)
        || signals.obtained == Some(true)
        || signals.rows_ready == Some(false)
        || signals.anchor == Some(false)
    {
        return None;
    }
    let mut residual = false;
    for hit in scan
        .detections
        .iter()
        .filter(|hit| same_pending_item(hit, pending))
    {
        if !icon_only(hit) {
            return Some(true);
        }
        residual = true;
    }
    if !residual {
        return Some(false);
    }
    // 只有确认过购买、货架就绪且原按钮连续两帧显示售罄，才接受残留图标。
    if !pending.confirmed
        || signals.rows_ready != Some(true)
        || !pending
            .buy_y
            .is_some_and(|y| ctx.detector.sold_at(image, y))
    {
        return None;
    }
    ctx.verifying_icon_only = !consecutive;
    consecutive.then_some(false)
}

fn shelf_changed(ctx: &RunnerContext, image: &RgbImage) -> bool {
    let Some(before) = &ctx.shelf_before else {
        return true;
    };
    let Some(after) = ctx.detector.shelf(image) else {
        return false;
    };
    shelf_differs(before, &after)
}

fn shelf_differs(before: &crate::ports::ShelfSamples, after: &crate::ports::ShelfSamples) -> bool {
    before
        .iter()
        .zip(after)
        .filter(|(old, new)| old.abs_diff(**new) > 24)
        .nth(before.len() / 10)
        .is_some()
}

fn stable_shelf(ctx: &RunnerContext) -> bool {
    let Some(before) = &ctx.shelf_before else {
        return true;
    };
    ctx.last_image
        .as_ref()
        .and_then(|image| ctx.detector.shelf(image))
        .is_some_and(|after| !shelf_differs(before, &after))
}

fn shop_still_visible(ctx: &RunnerContext) -> bool {
    ctx.config.fake_mode
        || ctx.last_image.as_ref().is_some_and(|image| {
            let signals = ctx.detector.page_signals(image);
            signals.screen != Some(false)
                && signals.obtained != Some(true)
                && signals.anchor != Some(false)
                && signals.rows_ready != Some(false)
        })
}

/// 进入「钻石不足/刷新入口失败，等自然刷新」分支。
fn begin_natural_wait(ctx: &mut RunnerContext) {
    log::info!("[状态机] 进入自然刷新等待（不消耗刷新预算）");
    ctx.flow.begin_natural_wait(ctx.now_ms());
    ctx.has_scrolled = false;
}

/// 空闲状态：状态机起点，准备好后进入检测。
#[derive(Default)]
pub struct IdleState;

impl State for IdleState {
    fn enter(&mut self, ctx: &mut RunnerContext) {
        log::debug!("[状态机] 进入空闲状态");
        ctx.reset_idle_state();
    }

    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId> {
        if ctx.should_stop || ctx.is_paused() {
            return None;
        }
        Some(StateId::Detecting)
    }

    fn id(&self) -> StateId {
        StateId::Idle
    }
}

// ---------------------------------------------------------------------------
// detecting：整页观测 + 决策
// ---------------------------------------------------------------------------

/// 检测状态：整页观测，处理 pending 操作，再决定购买/滚动/刷新/自然等待。
#[derive(Default)]
pub struct DetectingState;

impl State for DetectingState {
    fn enter(&mut self, ctx: &mut RunnerContext) {
        log::debug!("[状态机] 开始观测商店页面");
        ctx.end_operation();
    }

    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId> {
        Self::decide(ctx, false)
    }

    fn id(&self) -> StateId {
        StateId::Detecting
    }
}

impl DetectingState {
    fn decide(ctx: &mut RunnerContext, recheck: bool) -> Option<StateId> {
        let started = ctx.elapsed_ms();
        // 本帧识别 + 页面信号。所有借用都在这个块里结束，后面才能安全修改 ctx。
        let (scan, signals, purchase_dialog, refresh_dialog) = {
            let Some(image) = ctx.last_image.as_ref() else {
                return Some(StateId::Detecting);
            };
            let mut scan = ctx.detector.scan_shared(image);
            if (recheck || ctx.reliable_empty_scan_count > 0)
                && !scan.detections.is_empty()
                && choose_item(ctx, &scan).is_none()
            {
                ctx.detector.complete_scan(image, Arc::make_mut(&mut scan));
            }
            let signals = ctx.detector.page_signals(image);
            // FakeActions 的 dialog_open 是全局开关，假流程里不能据此判定
            // 「非本流程触发的确认框」。
            let purchase_dialog = !ctx.config.fake_mode && ctx.actions.purchase_dialog_ready(image);
            let refresh_dialog = !ctx.config.fake_mode && ctx.actions.refresh_dialog_ready(image);
            (scan, signals, purchase_dialog, refresh_dialog)
        };
        ctx.last_page_signals = signals;
        let phase = if recheck {
            "上滑前复核"
        } else if ctx.has_scrolled {
            "下屏扫描"
        } else {
            "首屏扫描"
        };
        let elapsed = ctx.elapsed_ms().saturating_sub(started);
        ctx.scan_message = Some(format!("{phase} {elapsed}ms，等待页面就绪"));

        if ctx.flow.cycle_cap_reached() {
            ctx.stop_with("caller_cycle_budget");
            return Some(StateId::Idle);
        }
        if scan.is_invalid_frame() {
            return poll_page(ctx);
        }

        // 1. 未完成的购买/刷新优先处理，避免在同一页上派发第二个危险动作。
        if let Some(pending) = ctx.flow.pending_purchase {
            return Some(if pending.confirmed {
                StateId::VerifyingPurchase
            } else {
                StateId::ConfirmingPurchase
            });
        }
        if let Some(pending) = ctx.flow.pending_refresh {
            return Some(if pending.confirmed {
                StateId::WaitingRefreshComplete
            } else {
                StateId::ConfirmingRefresh
            });
        }

        // 2. 非本流程触发的确认框：不点确认，直接停止，避免误消耗。
        if purchase_dialog || refresh_dialog {
            ctx.stop_with("unowned_confirmation_denied");
            return Some(StateId::Idle);
        }

        let in_shop = signals.screen.unwrap_or(true);
        let obtained = signals.obtained.unwrap_or(false);
        let anchor = signals.anchor.unwrap_or(true);
        let rows_ready = signals.rows_ready.unwrap_or(true);
        if !in_shop || obtained || !anchor || !rows_ready {
            return poll_page(ctx);
        }
        // 自然刷新之后页面可能已经不在底部，恢复扫描。
        if ctx.flow.waiting_natural && signals.bottom != Some(true) {
            ctx.flow.waiting_natural = false;
            ctx.has_scrolled = false;
        }

        // 3. 先买：整页里最靠上的可执行目标。
        if let Some(selection) = choose_item(ctx, &scan) {
            let detection = selection.detection();
            ctx.flow.observe_ok();
            ctx.reliable_empty_scan_count = 0;
            ctx.scan_message = Some(format!(
                "{phase} {elapsed}ms，发现{}",
                detection.item_kind.display_name()
            ));
            log::info!(
                "[状态机] 选择目标: {} @ ({}, {})",
                detection.item_kind.display_name(),
                detection.x,
                detection.y
            );
            ctx.selection = Some(selection);
            return Some(StateId::Purchasing);
        }

        // 可疑目标不能当空页。已禁用、已购买或画面上已明确售罄的灰色行不阻碍翻页。
        if !ctx.config.fake_mode
            && !scan.reliable_empty
            && (scan.detections.is_empty()
                || scan.detections.iter().any(|hit| {
                    !hit.decision.is_confirmed()
                        && ctx.flow.can_buy(hit.item_kind, &ctx.stats)
                        && !(icon_only(hit)
                            && (already_purchased(ctx, hit)
                                || ctx.last_image.as_ref().is_some_and(|image| {
                                    ctx.detector.sold_icon(image, hit.y, hit.height)
                                })))
                }))
        {
            ctx.scan_message = Some(format!("{phase} {elapsed}ms，候选未确认，重扫"));
            return poll_page(ctx);
        }
        let bottom = signals.bottom.unwrap_or(ctx.has_scrolled);
        if (recheck || ctx.reliable_empty_scan_count > 0) && !stable_shelf(ctx) {
            ctx.scan_message = Some(format!("{phase} {elapsed}ms，货架仍在变化，重扫"));
            return poll_page(ctx);
        }
        if !bottom && !ctx.has_scrolled {
            ctx.reliable_empty_scan_count = 0;
            if !recheck {
                ctx.remember_shelf();
                ctx.scan_message = Some(format!("{phase} {elapsed}ms，无可购买目标，等待复核"));
                return Some(StateId::Scrolling);
            }
            ctx.flow.observe_ok();
            ctx.scan_message = Some(format!(
                "{phase} {elapsed}ms，连续两帧无可购买目标，准备上滑"
            ));
            return Some(StateId::Scrolling);
        }
        if !bottom {
            return Some(StateId::Scrolling);
        }
        // 明确到底也复核，避免最后一行尚未出现就付费刷新。
        if !ctx.config.fake_mode || signals.bottom.is_none() {
            ctx.reliable_empty_scan_count = ctx.reliable_empty_scan_count.saturating_add(1);
            if ctx.reliable_empty_scan_count < 2 {
                ctx.remember_shelf();
                ctx.scan_message = Some(format!("{phase} {elapsed}ms，已到底，等待复核"));
                return Some(StateId::Detecting);
            }
        }
        ctx.flow.observe_ok();
        ctx.reliable_empty_scan_count = 0;
        ctx.scan_message = Some(format!("{phase} {elapsed}ms，底部复核完成，无可购买目标"));

        // 5. 到底后的预算分支。
        if let Some(reason) = ctx.config.stop_conditions.should_stop(&ctx.stats) {
            ctx.stop_with(reason);
            return Some(StateId::Idle);
        }
        if ctx.flow.item_caps_reached(&ctx.stats) {
            ctx.stop_with("completed");
            return Some(StateId::Idle);
        }
        // 刷新是固定扣费：等扣完再判会超支（预算 4、单价 3 会实耗 6）。
        // 派发前先确认这次扣费不会越过硬预算；同时优先于通用刷新上限回报精确原因。
        if let Some(limit) = ctx.config.stop_conditions.max_skystones {
            let cost = ctx.config.profile.refresh_cost_skystones;
            if cost > limit.saturating_sub(ctx.stats.skystones_used) {
                ctx.stop_with("max_skystones");
                return Some(StateId::Idle);
            }
        }
        if ctx.flow.refresh_cap_reached(&ctx.stats) {
            ctx.stop_with("caller_refresh_budget");
            return Some(StateId::Idle);
        }
        if signals.diamonds_insufficient.unwrap_or(false) {
            begin_natural_wait(ctx);
            return Some(StateId::WaitingRefreshComplete);
        }
        // Android 版：意图预算在「准备派发刷新」前检查；钻石不足时优先等自然刷新，
        // 不因为意图次数用完而提前结束。
        if ctx.flow.refresh_intents >= ctx.flow.max_refreshes {
            ctx.stop_with("caller_refresh_budget");
            return Some(StateId::Idle);
        }
        Some(StateId::Refreshing)
    }
}

// ---------------------------------------------------------------------------
// scrolling / waiting_scroll_stable
// ---------------------------------------------------------------------------

/// 滚动状态：向下滚动查看商店下半区。
#[derive(Default)]
pub struct ScrollingState;

impl State for ScrollingState {
    fn enter(&mut self, _ctx: &mut RunnerContext) {
        log::debug!("[状态机] 开始滚动");
    }

    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId> {
        if !ctx.has_scrolled && !ctx.config.fake_mode {
            let next = DetectingState::decide(ctx, true);
            if next != Some(StateId::Scrolling) {
                return next;
            }
        }
        if ctx.has_scrolled {
            ctx.stop_with("scroll_verification_timeout");
            return Some(StateId::Idle);
        }
        let before_hash = ctx.frame_hash_now();
        ctx.remember_shelf();
        if let Err(error) = ctx.actions.scroll_down() {
            ctx.record_action("scroll_down", "failed", &error, before_hash, None);
            ctx.stop_with("scroll_failed");
            return Some(StateId::Idle);
        }
        if ctx.actions.is_dry_run() {
            ctx.record_action(
                "scroll_down",
                "dry_run",
                "空跑，未向游戏发送滚动输入",
                before_hash,
                None,
            );
            // 空跑不会移动货架，等待画面变化只会产生误导性的滚动超时。
            ctx.stop_with("dry_run_scroll");
            return Some(StateId::Idle);
        }
        ctx.record_action("scroll_down", "sent", "滚动商店列表", before_hash, None);
        ctx.has_scrolled = true;
        ctx.purchased_rows.clear();
        Some(StateId::WaitingScrollStable)
    }

    fn id(&self) -> StateId {
        StateId::Scrolling
    }
}

/// 等待滚动稳定状态。
#[derive(Default)]
pub struct WaitingScrollStableState {
    wait_start_ms: u64,
}

impl State for WaitingScrollStableState {
    fn waiting_for_timer(&self, ctx: &RunnerContext) -> bool {
        self.wait_start_ms != 0
            && ctx.now_ms().saturating_sub(self.wait_start_ms)
                < ctx.config.advanced_timing.effective_scroll_min_wait_ms()
    }

    fn enter(&mut self, _ctx: &mut RunnerContext) {
        log::debug!("[状态机] 等待滚动稳定");
        self.wait_start_ms = 0;
    }

    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId> {
        if self.wait_start_ms == 0 {
            self.wait_start_ms = ctx.now_ms().max(1);
        }
        let elapsed = ctx.now_ms().saturating_sub(self.wait_start_ms);
        if elapsed < ctx.config.advanced_timing.effective_scroll_min_wait_ms() {
            return None;
        }
        if let Some(image) = ctx.last_image.as_ref() {
            let signals = ctx.detector.page_signals(image);
            if signals.screen == Some(false)
                || signals.bottom == Some(false)
                || signals.obtained == Some(true)
                || !ctx.actions.list_stable(image)
                || !shelf_changed(ctx, image)
            {
                if elapsed >= ctx.config.advanced_timing.effective_scroll_max_wait_ms() {
                    ctx.stop_with("scroll_verification_timeout");
                    return Some(StateId::Idle);
                }
                return None;
            }
        }
        log::debug!("[状态机] 滚动等待完成");
        Some(StateId::Detecting)
    }

    fn id(&self) -> StateId {
        StateId::WaitingScrollStable
    }
}

// ---------------------------------------------------------------------------
// purchasing：点击购买入口
// ---------------------------------------------------------------------------

/// 购买状态：点击目标行的购买按钮，然后等待确认弹窗。
#[derive(Default)]
pub struct PurchasingState;

impl State for PurchasingState {
    fn enter(&mut self, ctx: &mut RunnerContext) {
        if let Some(selection) = &ctx.selection {
            let detection = selection.detection();
            log::info!(
                "[状态机] 准备购买: {} @ ({}, {})",
                detection.item_kind.display_name(),
                detection.x,
                detection.y
            );
        }
        ctx.begin_operation();
    }

    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId> {
        let Some(selection) = ctx.selection.clone() else {
            log::warn!("[状态机] 没有检测结果，返回检测");
            return Some(StateId::Detecting);
        };

        if ctx.flow.purchase_retry_exhausted() {
            ctx.stop_with("purchase_failed");
            return Some(StateId::Idle);
        }

        // 点击前在新一帧上重新定位同一件商品（Android 版的 fresh validation）。
        // 模拟模式的 FakeDetector 是 tick 驱动的，重扫没有意义，直接复用。
        let stored = selection.detection();
        let scan;
        let detection = if ctx.config.fake_mode {
            stored
        } else {
            let fresh = {
                let Some(image) = ctx.last_image.as_ref() else {
                    return Some(StateId::Detecting);
                };
                if !shop_still_visible(ctx) {
                    return poll_page(ctx);
                }
                scan = scan_for_row(ctx.detector.as_mut(), image, stored.item_kind, stored.y);
                if scan.is_invalid_frame() {
                    return poll_page(ctx);
                }
                scan.confirmed()
                    .filter(|detection| {
                        detection.item_kind == stored.item_kind && same_row(detection.y, stored.y)
                    })
                    .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
            };
            let Some(fresh) = fresh else {
                ctx.selection = None;
                log::debug!("[状态机] 新一帧里目标已消失，取消本次购买");
                return Some(StateId::Detecting);
            };
            fresh
        };

        let Some(point) = detection
            .buy_point()
            .filter(|&(x, y)| i32::try_from(x).is_ok() && i32::try_from(y).is_ok())
        else {
            log::warn!("[状态机] 检测结果缺少购买按钮位置，返回检测");
            ctx.mark_purchase_attempt_failed(detection, "missing_buy_point");
            ctx.selection = None;
            return Some(StateId::Detecting);
        };

        let before_hash = ctx.frame_hash_now();
        let outcome = ctx.actions.purchase((point.0 as i32, point.1 as i32));
        ctx.record_action(
            "purchase_click",
            outcome.as_str(),
            format!(
                "item={}, point={point:?}",
                detection.item_kind.display_name()
            ),
            before_hash,
            None,
        );

        match outcome {
            ActionOutcome::Succeeded => {
                ctx.flow.pending_purchase = Some(PendingPurchase {
                    item_kind: detection.item_kind,
                    entry_x: detection.x,
                    entry_y: detection.y,
                    entry_width: detection.width,
                    entry_height: detection.height,
                    buy_x: detection.buy_x,
                    buy_y: detection.buy_y,
                    confirmed: false,
                    failure_recorded: false,
                });
                ctx.flow.purchase_entry_attempts =
                    ctx.flow.purchase_entry_attempts.saturating_add(1);
                ctx.flow.purchase_settle_until_ms = ctx.now_ms().saturating_add(PURCHASE_SETTLE_MS);
                log::debug!("[状态机] 已点击购买入口: {point:?} ({})", outcome.as_str());
                Some(StateId::ConfirmingPurchase)
            }
            ActionOutcome::Unknown if ctx.actions.is_dry_run() => {
                ctx.selection = None;
                log::info!("[空跑] 购买入口未真实派发，继续观测");
                Some(StateId::Detecting)
            }
            ActionOutcome::Unknown => {
                // Android 版：未知物理结果不重试，直接停止。
                ctx.stop_with("effect_outcome_unknown");
                Some(StateId::Idle)
            }
            ActionOutcome::Rejected => {
                // 「未派发」是安全失败：不把目标记成永久失败，留在 8 次入口上限内重试。
                log::warn!(
                    "[状态机] 购买入口未派发({})，稍后重试: {}",
                    outcome.as_str(),
                    detection.item_kind.display_name()
                );
                ctx.flow.purchase_entry_attempts =
                    ctx.flow.purchase_entry_attempts.saturating_add(1);
                ctx.selection = None;
                Some(StateId::Detecting)
            }
            ActionOutcome::WindowChanged => {
                log::warn!(
                    "[状态机] 目标窗口已变化，放弃本次购买: {}",
                    detection.item_kind.display_name()
                );
                ctx.mark_purchase_attempt_failed(detection, "purchase_window_changed");
                ctx.selection = None;
                Some(StateId::Detecting)
            }
        }
    }

    fn id(&self) -> StateId {
        StateId::Purchasing
    }
}

// ---------------------------------------------------------------------------
// confirming_purchase：等待弹窗并确认
// ---------------------------------------------------------------------------

/// 确认购买弹窗状态。
#[derive(Default)]
pub struct ConfirmingPurchaseState;

impl State for ConfirmingPurchaseState {
    fn enter(&mut self, ctx: &mut RunnerContext) {
        log::debug!("[状态机] 等待购买弹窗");
        ctx.purchase_dialog_detector.reset();
    }

    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId> {
        let Some(pending) = ctx.flow.pending_purchase else {
            return Some(StateId::Detecting);
        };
        if pending.confirmed {
            return Some(StateId::VerifyingPurchase);
        }
        if ctx.now_ms() < ctx.flow.purchase_settle_until_ms {
            return Some(StateId::ConfirmingPurchase);
        }

        let found = {
            let Some(image) = ctx.last_image.as_ref() else {
                return Some(StateId::CancelingPurchase);
            };
            ctx.actions.purchase_dialog_ready(image)
        };
        let ready = ctx.purchase_dialog_detector.check_ready(found);

        let dialog_deadline = ctx.flow.purchase_settle_until_ms.saturating_add(2_000);
        if !found {
            // 入口点击后 1 秒仍没有弹窗：可能直接购买成功，也可能没点中。
            // 两种情况都交给「消失验证」判断。
            let no_dialog_since = ctx.flow.purchase_settle_until_ms.saturating_add(1_000);
            if ctx.now_ms() >= no_dialog_since {
                ctx.flow.purchase_verify_deadline_ms =
                    ctx.now_ms().saturating_add(PURCHASE_VERIFY_MS);
                return Some(StateId::VerifyingPurchase);
            }
            return Some(StateId::ConfirmingPurchase);
        }

        if !ready {
            if ctx.now_ms() >= dialog_deadline {
                log::warn!("[状态机] 购买弹窗长时间未就绪，取消");
                return Some(StateId::CancelingPurchase);
            }
            return Some(StateId::ConfirmingPurchase);
        }

        let matches = {
            let Some(image) = ctx.last_image.as_ref() else {
                return Some(StateId::CancelingPurchase);
            };
            ctx.actions
                .purchase_dialog_matches(image, pending.item_kind)
        };
        match matches {
            Some(false) => {
                log::warn!(
                    "[状态机] 购买弹窗商品不匹配: 期望 {}",
                    pending.item_kind.display_name()
                );
                ctx.mark_purchase_attempt_failed(
                    &detection_from_pending(pending),
                    "dialog_mismatch",
                );
                if let Some(current) = ctx.flow.pending_purchase.as_mut() {
                    current.failure_recorded = true;
                }
                return Some(StateId::CancelingPurchase);
            }
            None => {
                // 弹窗内容无法判定：继续等，超时后取消，绝不盲点确认。
                if ctx.now_ms() >= dialog_deadline {
                    log::warn!("[状态机] 购买弹窗内容无法确认，取消");
                    return Some(StateId::CancelingPurchase);
                }
                return Some(StateId::ConfirmingPurchase);
            }
            Some(true) => {}
        }

        let before_hash = ctx.frame_hash_now();
        // 弹窗稳定、商品校验和帧哈希都可能跨过截止时间。
        if ctx.now_ms() >= dialog_deadline {
            log::warn!("[状态机] 购买弹窗校验已超时，取消");
            return Some(StateId::CancelingPurchase);
        }
        let outcome = {
            let Some(image) = ctx.last_image.as_ref() else {
                return Some(StateId::CancelingPurchase);
            };
            ctx.actions.confirm_purchase(image)
        };
        ctx.record_action(
            "purchase_confirm_click",
            outcome.as_str(),
            format!("item={}", pending.item_kind.display_name()),
            before_hash,
            None,
        );

        match outcome {
            ActionOutcome::Succeeded => {
                if let Some(current) = ctx.flow.pending_purchase.as_mut() {
                    current.confirmed = true;
                }
                ctx.flow.purchase_settle_until_ms = ctx.now_ms().saturating_add(2_500);
                ctx.flow.purchase_verify_deadline_ms = ctx
                    .now_ms()
                    .saturating_add(2_500)
                    .saturating_add(PURCHASE_VERIFY_MS);
                log::debug!("[状态机] 购买确认按钮点击成功");
                Some(StateId::VerifyingPurchase)
            }
            ActionOutcome::Unknown if ctx.actions.is_dry_run() => {
                log::info!("[空跑] 购买确认未真实派发，继续观测");
                ctx.flow.pending_purchase = None;
                ctx.selection = None;
                Some(StateId::Detecting)
            }
            ActionOutcome::Unknown => {
                ctx.stop_with("effect_outcome_unknown");
                Some(StateId::Idle)
            }
            _ => {
                log::warn!("[状态机] 点击确认购买按钮失败({})", outcome.as_str());
                ctx.mark_purchase_attempt_failed(
                    &detection_from_pending(pending),
                    "confirm_purchase_failed",
                );
                if let Some(current) = ctx.flow.pending_purchase.as_mut() {
                    current.failure_recorded = true;
                }
                Some(StateId::CancelingPurchase)
            }
        }
    }

    fn id(&self) -> StateId {
        StateId::ConfirmingPurchase
    }
}

// ---------------------------------------------------------------------------
// verifying_purchase：验证商品消失或原行连续售罄
// ---------------------------------------------------------------------------

/// 购买结果验证状态。
#[derive(Default)]
pub struct VerifyingPurchaseState;

impl State for VerifyingPurchaseState {
    fn waiting_for_timer(&self, ctx: &RunnerContext) -> bool {
        ctx.flow.pending_purchase.is_some() && ctx.now_ms() < ctx.flow.purchase_settle_until_ms
    }

    fn enter(&mut self, ctx: &mut RunnerContext) {
        ctx.verifying_icon_only = false;
        log::debug!("[状态机] 等待购买结果并验证商品消失或售罄");
    }

    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId> {
        let Some(pending) = ctx.flow.pending_purchase else {
            return Some(StateId::Detecting);
        };
        if ctx.now_ms() < ctx.flow.purchase_settle_until_ms {
            return Some(StateId::VerifyingPurchase);
        }

        let completed = ctx
            .last_image
            .as_ref()
            .is_some_and(|image| ctx.actions.purchase_completed(image));
        if !completed {
            ctx.verifying_icon_only = false;
            if ctx.now_ms() >= ctx.flow.purchase_verify_deadline_ms {
                ctx.stop_with("purchase_verification_timeout");
                return Some(StateId::Idle);
            }
            return Some(StateId::VerifyingPurchase);
        }

        // 模拟模式的检测器是 tick 驱动的，无法用「同一行物品消失」做稳定验证；
        // 假流程只有在「已确认弹窗且弹窗已消失」时才信任购买完成。
        if ctx.config.fake_mode {
            if !pending.confirmed {
                log::debug!("[状态机] 模拟模式未确认弹窗，放弃本次待验证意图并重新检测");
                ctx.flow.pending_purchase = None;
                ctx.flow.purchase_verify_deadline_ms = 0;
                ctx.selection = None;
                ctx.end_operation();
                return Some(StateId::Detecting);
            }
            ctx.complete_purchase(pending.item_kind);
            log::info!(
                "[状态机] 购买完成: {}（模拟模式，弹窗已消失）",
                pending.item_kind.display_name()
            );
            return Some(StateId::Detecting);
        }

        let visible = pending_item_visible(ctx, pending);
        // 慢抓帧或补扫可能跨过硬截止时间，过期结果不能记账或触发重试。
        if ctx.now_ms() >= ctx.flow.purchase_verify_deadline_ms {
            ctx.stop_with("purchase_unverified_disappearance");
            return Some(StateId::Idle);
        }
        if visible == Some(false) {
            ctx.complete_purchase(pending.item_kind);
            log::info!(
                "[状态机] 购买验证成功: {} 已从原行消失",
                pending.item_kind.display_name()
            );
            return Some(StateId::Detecting);
        }

        if !pending.confirmed && visible == Some(true) {
            // 没点过确认、但物品仍在：本次入口点击没有形成购买，回到检测重试。
            log::debug!("[状态机] 购买入口未形成购买，重新选择目标");
            ctx.flow.pending_purchase = None;
            ctx.flow.purchase_verify_deadline_ms = 0;
            ctx.selection = None;
            ctx.end_operation();
            return Some(StateId::Detecting);
        }

        Some(StateId::VerifyingPurchase)
    }

    fn id(&self) -> StateId {
        StateId::VerifyingPurchase
    }
}

// ---------------------------------------------------------------------------
// canceling_purchase
// ---------------------------------------------------------------------------

/// 取消购买状态。
#[derive(Default)]
pub struct CancelingPurchaseState;

impl State for CancelingPurchaseState {
    fn enter(&mut self, _ctx: &mut RunnerContext) {
        log::debug!("[状态机] 取消购买");
    }

    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId> {
        let before_hash = ctx.frame_hash_now();
        if let Some(image) = ctx.last_image.as_ref() {
            let outcome = ctx.actions.cancel_purchase(image);
            ctx.record_action(
                "purchase_cancel",
                outcome.as_str(),
                "取消购买弹窗",
                before_hash,
                None,
            );
        }
        if let Some(pending) = ctx.flow.pending_purchase.take()
            && !pending.failure_recorded
        {
            ctx.mark_purchase_attempt_failed(
                &detection_from_pending(pending),
                "purchase_cancelled",
            );
        }
        ctx.selection = None;
        ctx.flow.purchase_verify_deadline_ms = 0;
        ctx.end_operation();
        Some(StateId::Detecting)
    }

    fn exit(&mut self, ctx: &mut RunnerContext) {
        ctx.reset_purchase_state();
    }

    fn id(&self) -> StateId {
        StateId::CancelingPurchase
    }
}

// ---------------------------------------------------------------------------
// refreshing / confirming_refresh / waiting_refresh_complete
// ---------------------------------------------------------------------------

/// 刷新状态：点击刷新按钮。
#[derive(Default)]
pub struct RefreshingState;

impl State for RefreshingState {
    fn enter(&mut self, ctx: &mut RunnerContext) {
        // 只有「新刷新意图」才重置入口次数与截止时间。
        // 从 `confirming_refresh` 退回本状态是**重试**，不能把 2 次上限清零，
        // 否则会无限点击刷新入口。
        if ctx.flow.pending_refresh.is_none() {
            log::info!("[状态机] 准备刷新商店 (已验证 {} 次)", ctx.stats.refreshes);
            ctx.remember_shelf();
            ctx.begin_operation();
            // 准备刷新不代表点击已送达。只有入口派发成功后才能认领随后的确认弹窗。
            ctx.flow.refresh_entry_attempts = 0;
            ctx.flow.refresh_intents = ctx.flow.refresh_intents.saturating_add(1);
            ctx.flow.refresh_deadline_ms = ctx.now_ms().saturating_add(REFRESH_VERIFY_MS);
            // 新意图第一次点击不需要等待；400ms 只用于「第一次点击后
            // 弹窗没出现」的第二次入口重试。
            ctx.flow.refresh_retry_at_ms = 0;
        }
    }

    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId> {
        let dialog = !ctx.config.fake_mode
            && ctx.last_image.as_ref().is_some_and(|image| {
                ctx.actions.refresh_dialog_open(image) || ctx.actions.purchase_dialog_open(image)
            });
        if dialog || !shop_still_visible(ctx) {
            if ctx.flow.pending_refresh.is_some() && ctx.now_ms() < ctx.flow.refresh_deadline_ms {
                return Some(StateId::ConfirmingRefresh);
            }
            ctx.stop_with(if dialog {
                "unowned_confirmation_denied"
            } else {
                "page_observation_timeout"
            });
            return Some(StateId::Idle);
        }
        if ctx.now_ms() >= ctx.flow.refresh_deadline_ms {
            ctx.stop_with("refresh_dialog_unverified");
            return Some(StateId::Idle);
        }
        if ctx.flow.refresh_cap_reached(&ctx.stats) {
            ctx.stop_with("caller_refresh_budget");
            return Some(StateId::Idle);
        }
        if ctx.flow.refresh_retry_exhausted() {
            // 两次入口都没有形成刷新：按钻石不足处理，等自然刷新，不扣预算。
            begin_natural_wait(ctx);
            return Some(StateId::WaitingRefreshComplete);
        }
        if ctx.now_ms() < ctx.flow.refresh_retry_at_ms {
            return Some(StateId::Refreshing);
        }

        ctx.flow.refresh_entry_attempts = ctx.flow.refresh_entry_attempts.saturating_add(1);
        let before_hash = ctx.frame_hash_now();
        let outcome = {
            let image = ctx.last_image.as_ref();
            ctx.actions.refresh_shop(image)
        };
        ctx.record_action(
            "refresh_click",
            outcome.as_str(),
            "点击刷新按钮",
            before_hash,
            None,
        );

        match outcome {
            ActionOutcome::Succeeded => {
                ctx.flow.pending_refresh = Some(PendingRefresh { confirmed: false });
                // 第一次入口点击成功后，给弹窗 400ms 出现时间；
                // 超时才允许第二次入口点击（Android 版的重试间隔）。
                ctx.flow.refresh_retry_at_ms = ctx.now_ms().saturating_add(REFRESH_RETRY_MS);
                Some(StateId::ConfirmingRefresh)
            }
            ActionOutcome::Unknown if ctx.actions.is_dry_run() => {
                log::info!("[空跑] 刷新入口未真实派发，继续观测");
                ctx.flow.pending_refresh = None;
                Some(StateId::Detecting)
            }
            ActionOutcome::Unknown => {
                ctx.stop_with("effect_outcome_unknown");
                Some(StateId::Idle)
            }
            ActionOutcome::Rejected if !ctx.flow.refresh_retry_exhausted() => {
                ctx.flow.refresh_retry_at_ms = ctx.now_ms().saturating_add(REFRESH_RETRY_MS);
                Some(StateId::Refreshing)
            }
            // 首次点击成功，重试被拒绝：只等第一次派发的弹窗，不能再点入口。
            ActionOutcome::Rejected if ctx.flow.pending_refresh.is_some() => {
                Some(StateId::ConfirmingRefresh)
            }
            ActionOutcome::Rejected | ActionOutcome::WindowChanged => {
                ctx.record_refresh_failure("refresh_click_failed");
                ctx.stop_with("refresh_click_failed");
                Some(StateId::Idle)
            }
        }
    }

    fn id(&self) -> StateId {
        StateId::Refreshing
    }
}

/// 确认刷新弹窗状态。
#[derive(Default)]
pub struct ConfirmingRefreshState;

impl State for ConfirmingRefreshState {
    fn enter(&mut self, ctx: &mut RunnerContext) {
        log::debug!("[状态机] 等待刷新弹窗");
        ctx.refresh_dialog_wait_ticks = 0;
        ctx.refresh_dialog_detector.reset();
    }

    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId> {
        let Some(pending) = ctx.flow.pending_refresh else {
            return Some(StateId::Detecting);
        };
        if pending.confirmed {
            return Some(StateId::WaitingRefreshComplete);
        }

        let found = {
            let Some(image) = ctx.last_image.as_ref() else {
                begin_natural_wait(ctx);
                return Some(StateId::WaitingRefreshComplete);
            };
            ctx.actions.refresh_dialog_ready(image)
        };
        let ready = ctx.refresh_dialog_detector.check_ready(found);

        if !ready || ctx.now_ms() >= ctx.flow.refresh_deadline_ms {
            // 文字尚未稳定或弹窗正在淡入时，不能把遮挡的货架当作入口点击失败。
            let dialog = found
                || ctx
                    .last_image
                    .as_ref()
                    .is_some_and(|frame| ctx.actions.refresh_dialog_open(frame));
            if ctx.now_ms() >= ctx.flow.refresh_deadline_ms {
                if dialog || !shop_still_visible(ctx) {
                    ctx.stop_with("refresh_dialog_unverified");
                    return Some(StateId::Idle);
                }
                begin_natural_wait(ctx);
                return Some(StateId::WaitingRefreshComplete);
            }
            if !dialog
                && ctx.now_ms() >= ctx.flow.refresh_retry_at_ms
                && !ctx.flow.refresh_retry_exhausted()
                && shop_still_visible(ctx)
            {
                return Some(StateId::Refreshing);
            }
            return Some(StateId::ConfirmingRefresh);
        }

        let before_hash = ctx.frame_hash_now();
        if ctx.now_ms() >= ctx.flow.refresh_deadline_ms {
            ctx.stop_with("refresh_dialog_unverified");
            return Some(StateId::Idle);
        }
        let outcome = {
            let Some(image) = ctx.last_image.as_ref() else {
                begin_natural_wait(ctx);
                return Some(StateId::WaitingRefreshComplete);
            };
            ctx.actions.confirm_refresh(image)
        };
        ctx.record_action(
            "refresh_confirm_click",
            outcome.as_str(),
            "确认刷新弹窗",
            before_hash,
            None,
        );
        match outcome {
            ActionOutcome::Succeeded => {
                if let Some(current) = ctx.flow.pending_refresh.as_mut() {
                    current.confirmed = true;
                }
                ctx.flow.refresh_deadline_ms = ctx.now_ms().saturating_add(REFRESH_VERIFY_MS);
                log::info!("[状态机] 刷新确认已点击，等待新页面");
                Some(StateId::WaitingRefreshComplete)
            }
            ActionOutcome::Unknown if ctx.actions.is_dry_run() => {
                log::info!("[空跑] 刷新确认未真实派发，继续观测");
                ctx.flow.pending_refresh = None;
                Some(StateId::Detecting)
            }
            ActionOutcome::Unknown => {
                ctx.stop_with("effect_outcome_unknown");
                Some(StateId::Idle)
            }
            _ => {
                // 输入被拒绝时不能退回入口，也不能让未确认的弹窗进入自然刷新。
                ctx.record_refresh_failure("confirm_refresh_failed");
                ctx.stop_with("confirm_refresh_failed");
                Some(StateId::Idle)
            }
        }
    }

    fn exit(&mut self, ctx: &mut RunnerContext) {
        ctx.refresh_dialog_wait_ticks = 0;
    }

    fn id(&self) -> StateId {
        StateId::ConfirmingRefresh
    }
}

/// 等待刷新完成状态。
///
/// 同时承担「钻石不足，等自然刷新」：两种情况下都只是等时间，
/// 区别是前者在页面健康后记账，后者不消耗刷新预算。
#[derive(Default)]
pub struct WaitingRefreshCompleteState {
    wait_start_ms: u64,
}

impl State for WaitingRefreshCompleteState {
    fn waiting_for_timer(&self, ctx: &RunnerContext) -> bool {
        let now = ctx.now_ms();
        if ctx.flow.waiting_natural {
            return now < ctx.flow.natural_wait_until_ms;
        }
        ctx.flow.pending_refresh.is_some()
            && now < ctx.flow.refresh_deadline_ms
            && now.saturating_sub(self.wait_start_ms)
                < ctx.config.advanced_timing.post_refresh_confirm_wait_ms
    }

    fn enter(&mut self, ctx: &mut RunnerContext) {
        log::debug!("[状态机] 等待刷新完成");
        self.wait_start_ms = ctx.now_ms().max(1);
    }

    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId> {
        // --- 自然刷新等待：不记账、不扣预算 ---
        if ctx.flow.waiting_natural {
            if ctx.now_ms() < ctx.flow.natural_wait_until_ms {
                return None;
            }
            log::info!("[状态机] 自然刷新等待结束，重新扫描");
            ctx.flow.on_refresh_verified();
            ctx.has_scrolled = false;
            // 自然刷新后列表已换页，旧的失败/已处理集合不能继续压制新商品。
            ctx.attempted_purchase_keys.clear();
            ctx.round_purchased_kinds.clear();
            ctx.purchased_rows.clear();
            ctx.reliable_empty_scan_count = 0;
            return Some(StateId::Detecting);
        }

        if ctx.flow.pending_refresh.is_none() {
            return Some(StateId::Detecting);
        }

        if ctx.now_ms() >= ctx.flow.refresh_deadline_ms {
            ctx.flow.pending_refresh = None;
            ctx.flow.refresh_deadline_ms = 0;
            ctx.stop_with("refresh_verification_timeout");
            return Some(StateId::Idle);
        }

        let elapsed = ctx.now_ms().saturating_sub(self.wait_start_ms);
        let min_wait = ctx.config.advanced_timing.post_refresh_confirm_wait_ms;

        // 模拟模式没有真实页面变化；等过最小稳定时间就按成功记账。
        if ctx.config.fake_mode && elapsed >= min_wait {
            ctx.complete_refresh(ctx.config.profile.refresh_cost_skystones);
            return Some(StateId::Detecting);
        }

        let image = ctx.last_image.as_ref()?;
        let (completed, signals) = (
            ctx.actions.refresh_completed(image),
            ctx.detector.page_signals(image),
        );

        let page_ready = signals.screen != Some(false)
            && signals.obtained != Some(true)
            && signals.anchor != Some(false)
            && signals.bottom != Some(true)
            && signals.rows_ready != Some(false);

        if completed && page_ready && elapsed >= min_wait && shelf_changed(ctx, image) {
            log::info!("[状态机] 新页面已就绪，刷新完成");
            ctx.complete_refresh(ctx.config.profile.refresh_cost_skystones);
            return Some(StateId::Detecting);
        }
        None
    }

    fn id(&self) -> StateId {
        StateId::WaitingRefreshComplete
    }
}
