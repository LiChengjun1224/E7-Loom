use std::cell::Cell;

use image::RgbImage;

use super::context::RunnerContext;
use super::states::{IdleState, PurchasingState};
use super::{State, StateId, StateMachine, TransitionReason, state_label};
use crate::config::{BotConfig, StopConditions};

use crate::item::ItemKind;
use crate::ports::{ActionOutcome, Detector, PageSignals, ScanOutcome};
use crate::runner::{AutomationRunner, RunnerEvent};
use crate::testing::{
    StubActions, StubCapture, StubDetector, detection_with_buy, empty_outcome, outcome_with,
};

fn context() -> RunnerContext {
    RunnerContext::new(
        BotConfig::default(),
        Box::new(StubCapture::new(64, 48)),
        Box::new(StubDetector::empty()),
        Box::new(StubActions::default()),
    )
}

/// 一个永远不请求转换的占位状态。
struct NoopState(StateId);

impl State for NoopState {
    fn enter(&mut self, _ctx: &mut RunnerContext) {}
    fn execute(&mut self, _ctx: &mut RunnerContext) -> Option<StateId> {
        None
    }
    fn exit(&mut self, _ctx: &mut RunnerContext) {}
    fn id(&self) -> StateId {
        self.0
    }
}

#[test]
fn idle_transitions_to_detecting_when_running() {
    let mut ctx = context();
    let mut machine = StateMachine::new();
    machine.add_state(Box::new(IdleState));
    machine.add_state(Box::new(NoopState(StateId::Detecting)));
    machine.transition_to(StateId::Idle, &mut ctx);

    assert!(machine.tick(&mut ctx));
    assert_eq!(machine.current_state_id(), Some(StateId::Detecting));
    assert_eq!(machine.get_current_state_name(), Some("detecting"));
    assert_eq!(ctx.tick_count, 1);
}

#[test]
fn idle_stays_put_when_paused() {
    let mut ctx = context();
    ctx.set_paused(true);
    let mut machine = StateMachine::new();
    machine.add_state(Box::new(IdleState));
    machine.transition_to(StateId::Idle, &mut ctx);

    machine.tick(&mut ctx);
    assert_eq!(machine.current_state_id(), Some(StateId::Idle));
}

#[test]
fn safety_gate_blocks_state_execution_when_stop_requested() {
    let mut ctx = context();
    ctx.should_stop = true;
    let mut machine = StateMachine::new();
    machine.add_state(Box::new(IdleState));
    machine.add_state(Box::new(NoopState(StateId::Detecting)));
    machine.transition_to(StateId::Idle, &mut ctx);

    assert!(machine.tick(&mut ctx));
    assert_eq!(machine.current_state_id(), Some(StateId::Idle));
    assert_eq!(ctx.tick_count, 0, "停止/暂停帧不能计入 total_ticks");
    // 阻断解除后正常帧才计数。
    ctx.should_stop = false;
    assert!(machine.tick(&mut ctx));
    assert_eq!(ctx.tick_count, 1);
}

#[test]
fn transition_to_unregistered_state_keeps_current() {
    // StateId 在编译期合法，但 `add_state` 没注册的目标仍被拒绝并保持当前态。
    let mut ctx = context();
    let mut machine = StateMachine::new();
    machine.add_state(Box::new(NoopState(StateId::Idle)));
    machine.transition_to(StateId::Idle, &mut ctx);
    // Detecting 变体合法但没 add_state，转换被忽略。
    machine.transition_to(StateId::Detecting, &mut ctx);
    assert_eq!(machine.current_state_id(), Some(StateId::Idle));
}

#[test]
fn default_states_cover_the_whole_flow() {
    let machine = StateMachine::with_default_states();
    let names = machine.list_states();
    for expected in StateId::ALL {
        assert!(names.contains(&expected.as_str()), "缺少状态 {expected}");
    }
    assert_eq!(names.len(), StateId::ALL.len());
}

#[test]
fn stalled_purchase_state_restarts_detection_and_invalidates_point() {
    let mut ctx = context();
    let scan = std::sync::Arc::new(crate::testing::outcome_with(vec![detection_with_buy(
        ItemKind::MysticMedal,
        100,
        200,
    )]));
    ctx.selection = super::states::choose_item(&ctx, &scan);
    assert!(ctx.selection.is_some());

    let mut machine = StateMachine::new();
    machine.add_state(Box::new(NoopState(StateId::Detecting)));
    machine.add_state(Box::new(PurchasingState));
    machine.transition_to(StateId::Purchasing, &mut ctx);

    // 把时钟推到停滞阈值之后。
    ctx.advance_clock_ms(10_000);

    machine.tick(&mut ctx);

    assert_eq!(machine.current_state_id(), Some(StateId::Detecting));
    // 停滞重启被记录为 StallRestart，与正常推进区分开。
    assert_eq!(
        machine.last_transition_reason(),
        TransitionReason::StallRestart
    );
    // 停滞善后：该目标被记为「尝试失败」。
    assert_eq!(ctx.attempted_purchase_keys.len(), 1);
}

#[test]
fn waiting_refresh_complete_is_exempt_from_stall_detection() {
    let mut ctx = context();
    let mut machine = StateMachine::new();
    machine.add_state(Box::new(NoopState(StateId::WaitingRefreshComplete)));
    machine.transition_to(StateId::WaitingRefreshComplete, &mut ctx);

    ctx.advance_clock_ms(10_000);
    machine.tick(&mut ctx);

    assert_eq!(
        machine.current_state_id(),
        Some(StateId::WaitingRefreshComplete)
    );
}

/// 每个状态都必须有中文显示名，且与英文契约名一一对应、互不重复。
///
/// 这条测试防的是「加了新状态忘了加中文」：漏掉时界面会直接显示英文 key
/// （曾经出现「已停止：mystic_target」那类半截英文）。
#[test]
fn every_state_has_a_distinct_chinese_label() {
    let mut labels = std::collections::HashSet::new();

    for state in StateId::ALL {
        let en = state.as_str();
        let zh = state.display_name();

        assert!(!zh.is_empty(), "{en} 缺中文显示名");
        // 不能把英文原样返回——那等于没翻译。
        assert_ne!(zh, en, "{en} 的中文显示名与英文名相同");
        // 不能含 ASCII 字母/下划线，否则是忘了翻译的英文。
        assert!(
            !zh.chars().any(|c| c.is_ascii_alphanumeric() || c == '_'),
            "{en} 的中文显示名含有英文：{zh}"
        );
        assert!(labels.insert(zh), "中文显示名重复：{zh}");
    }
}

/// `state_label` 反查要能把英文名换回中文，并原样透出认不出的值。
#[test]
fn state_label_translates_known_names_and_passes_through_unknown() {
    assert_eq!(state_label("idle"), "空闲");
    assert_eq!(state_label("detecting"), "识别中");
    assert_eq!(state_label("waiting_refresh_complete"), "等待刷新完成");
    // 哨兵值与未知状态原样返回，不 panic。
    assert_eq!(state_label("-"), "-");
    assert_eq!(state_label("some_future_state"), "some_future_state");
}

// ---------------------------------------------------------------------------
// Android 版工作流语义：页面信号 / 自然刷新 / 消失验证
// ---------------------------------------------------------------------------

struct ScriptedDetector {
    scan_index: Cell<u32>,
    item_scans: u32,
    item_kind: ItemKind,
    signals: PageSignals,
}

impl ScriptedDetector {
    fn new(item_scans: u32, item_kind: ItemKind, signals: PageSignals) -> Self {
        Self {
            scan_index: Cell::new(0),
            item_scans,
            item_kind,
            signals,
        }
    }
}

impl Detector for ScriptedDetector {
    fn scan(&self, _image: &RgbImage) -> ScanOutcome {
        let index = self.scan_index.get() + 1;
        self.scan_index.set(index);
        if index <= self.item_scans {
            outcome_with(vec![detection_with_buy(self.item_kind, 100, 200)])
        } else {
            empty_outcome()
        }
    }

    fn page_signals(&self, _image: &RgbImage) -> PageSignals {
        self.signals
    }

    fn icon_confidence(&self) -> f32 {
        0.9
    }
}

fn natural_wait_signals() -> PageSignals {
    PageSignals {
        screen: Some(true),
        obtained: None,
        anchor: Some(true),
        bottom: Some(true),
        rows_ready: Some(true),
        diamonds_insufficient: Some(true),
    }
}

#[test]
fn final_paid_page_can_still_buy_optional_friendship() {
    for enabled in [false, true] {
        let mut config = BotConfig {
            fake_mode: false,
            enable_failure_recorder: false,
            ..Default::default()
        };
        config.profile.buy_friendship = enabled;
        config.stop_conditions.max_refreshes = Some(1);
        let mut runner = AutomationRunner::new(
            config,
            Box::new(StubCapture::new(64, 48)),
            Box::new(ScriptedDetector::new(
                2,
                ItemKind::FriendshipBookmark,
                natural_wait_signals(),
            )),
            Box::new(StubActions {
                purchase_result: ActionOutcome::Succeeded,
                purchase_completed_result: true,
                ..Default::default()
            }),
        );
        runner.ctx.complete_refresh(3);
        let mut stop = None;
        for _ in 0..30 {
            runner.ctx.advance_clock_ms(500);
            if let RunnerEvent::Stopped { reason } = runner.tick() {
                stop = Some(reason);
                break;
            }
        }
        assert_eq!(stop.as_deref(), Some("max_refreshes"));
        assert_eq!(runner.stats().friendship_purchases, u32::from(enabled));
        assert_eq!(runner.stats().skystones_used, 3);
        assert!(!runner.action_audit_json().contains("refresh_click"));
    }
}

#[test]
fn failed_scroll_reports_the_input_error_without_retry_or_charge() {
    let mut runner = scrolling_runner(StubActions {
        drag_error: Some("鼠标按下消息投递失败（os error 5）".into()),
        ..Default::default()
    });
    for _ in 0..30 {
        runner.ctx.advance_clock_ms(500);
        if let RunnerEvent::Stopped { reason } = runner.tick() {
            assert_eq!(reason, "scroll_failed");
            assert!(runner.stop_description(&reason).contains("os error 5"));
            let _ = runner.tick();
            assert_eq!(runner.action_audit_json().matches("scroll_down").count(), 1);
            assert_eq!(runner.stats().skystones_used, 0);
            return;
        }
    }
    panic!("滚动输入失败后应停止");
}

fn scrolling_runner(actions: StubActions) -> AutomationRunner {
    AutomationRunner::new(
        BotConfig {
            fake_mode: false,
            enable_failure_recorder: false,
            ..Default::default()
        },
        Box::new(StubCapture::new(64, 48)),
        Box::new(ScriptedDetector::new(
            0,
            ItemKind::MysticMedal,
            PageSignals {
                bottom: Some(false),
                ..Default::default()
            },
        )),
        Box::new(actions),
    )
}

#[test]
fn dry_run_scroll_does_not_report_sent_or_wait_for_a_physical_change() {
    let mut runner = scrolling_runner(StubActions {
        dry_run: true,
        ..Default::default()
    });
    for _ in 0..5 {
        runner.ctx.advance_clock_ms(500);
        if let RunnerEvent::Stopped { reason } = runner.tick() {
            assert_eq!(reason, "dry_run_scroll");
            let entry = runner.ctx.action_audit.back().unwrap();
            assert_eq!(entry.operation, "scroll_down");
            assert_eq!(entry.result, "dry_run");
            assert_eq!(runner.stats().skystones_used, 0);
            return;
        }
    }
    panic!("空跑不应等待真实滚动");
}

#[test]
fn unverified_scroll_is_not_repeated_or_charged() {
    let mut runner = scrolling_runner(StubActions::default());
    for _ in 0..30 {
        runner.ctx.advance_clock_ms(500);
        if let RunnerEvent::Stopped { reason } = runner.tick() {
            assert_eq!(reason, "scroll_verification_timeout");
            assert_eq!(runner.action_audit_json().matches("scroll_down").count(), 1);
            assert_eq!(runner.stats().skystones_used, 0);
            return;
        }
    }
    panic!("未确认到底时应停止");
}

/// 钻石不足时只等自然刷新：不点击刷新入口、不消耗天空石。
#[test]
fn diamonds_insufficient_waits_naturally_and_never_spends() {
    let config = BotConfig {
        fake_mode: false,
        enable_failure_recorder: false,
        stop_conditions: StopConditions {
            max_refreshes: Some(5),
            ..Default::default()
        },
        ..BotConfig::default()
    };
    let detector = ScriptedDetector::new(0, ItemKind::MysticMedal, natural_wait_signals());
    let mut runner = AutomationRunner::new(
        config,
        Box::new(StubCapture::new(64, 48)),
        Box::new(detector),
        Box::new(StubActions::default()),
    );

    let mut saw_natural_wait = false;
    for _ in 0..80 {
        runner.ctx.advance_clock_ms(200);
        let event = runner.tick();
        if runner.current_state() == Some("waiting_refresh_complete") {
            saw_natural_wait = true;
        }
        if event.is_terminal() {
            break;
        }
    }

    assert!(saw_natural_wait, "应进入等待刷新完成（自然刷新）状态");
    assert_eq!(runner.stats().refreshes, 0, "自然刷新不应记账");
    assert_eq!(runner.stats().skystones_used, 0, "自然刷新不应花钻");
    assert!(
        !runner.action_audit_json().contains("refresh_click"),
        "钻石不足时不应点击刷新入口"
    );
}

/// 真实模式下，购买只有在「同一行的物品消失」后才记账。
#[test]
fn purchase_is_recorded_only_after_item_disappears() {
    let config = BotConfig {
        fake_mode: false,
        enable_failure_recorder: false,
        stop_conditions: StopConditions {
            mystic_target_purchases: Some(1),
            ..Default::default()
        },
        ..BotConfig::default()
    };
    // 前两次扫描仍能看到目标：Detecting 一次，Purchasing 的 fresh validation 一次。
    let detector = ScriptedDetector::new(2, ItemKind::MysticMedal, PageSignals::default());
    let actions = StubActions {
        // 模拟「点击后没有确认弹窗、直接完成」的购买。
        dialog_open: false,
        purchase_completed_result: true,
        ..StubActions::default()
    };
    let mut runner = AutomationRunner::new(
        config,
        Box::new(StubCapture::new(64, 48)),
        Box::new(detector),
        Box::new(actions),
    );

    let mut saw_verification = false;
    let mut final_reason = None;
    for _ in 0..120 {
        runner.ctx.advance_clock_ms(200);
        let event = runner.tick();
        if runner.current_state() == Some("verifying_purchase") {
            saw_verification = true;
        }
        if let RunnerEvent::Stopped { reason } = &event {
            final_reason = Some(reason.clone());
            break;
        }
        if event.is_terminal() {
            break;
        }
    }

    assert!(saw_verification, "购买后应进入 disappear 验证状态");
    assert_eq!(
        runner.stats().mystic_purchases,
        1,
        "物品消失后应记为一次购买"
    );
    assert_eq!(final_reason.as_deref(), Some("mystic_target"));
}

/// 真实输入返回 Unknown 时必须停止，而不是当成成功继续点。
#[test]
fn unknown_input_outcome_stops_the_workflow() {
    let config = BotConfig {
        fake_mode: false,
        enable_failure_recorder: false,
        ..BotConfig::default()
    };
    let detector = ScriptedDetector::new(20, ItemKind::MysticMedal, PageSignals::default());
    let actions = StubActions {
        dialog_open: false,
        purchase_result: ActionOutcome::Unknown,
        ..StubActions::default()
    };
    let mut runner = AutomationRunner::new(
        config,
        Box::new(StubCapture::new(64, 48)),
        Box::new(detector),
        Box::new(actions),
    );

    let mut final_reason = None;
    for _ in 0..60 {
        runner.ctx.advance_clock_ms(200);
        let event = runner.tick();
        if let RunnerEvent::Stopped { reason } = event {
            final_reason = Some(reason);
            break;
        }
    }

    assert_eq!(final_reason.as_deref(), Some("effect_outcome_unknown"));
}

// 首次颜色命中只能看见另一行，补扫才有待购买的圣约书签。
struct SplitScan;

impl Detector for SplitScan {
    fn scan(&self, _: &RgbImage) -> ScanOutcome {
        outcome_with(vec![detection_with_buy(ItemKind::MysticMedal, 100, 100)])
    }

    fn complete_scan(&self, _: &RgbImage, scan: &mut ScanOutcome) {
        scan.detections.extend(
            outcome_with(vec![detection_with_buy(
                ItemKind::CovenantBookmark,
                100,
                240,
            )])
            .detections,
        );
    }

    fn icon_confidence(&self) -> f32 {
        0.9
    }
}

fn split_scan_context() -> RunnerContext {
    let mut ctx = context();
    ctx.config.fake_mode = false;
    ctx.last_image = Some(RgbImage::new(64, 48));
    ctx.detector = Box::new(SplitScan);
    ctx.flow.max_mystery = 0;
    ctx.reliable_empty_scan_count = 1;
    assert_eq!(
        super::states::DetectingState.execute(&mut ctx),
        Some(StateId::Purchasing)
    );
    ctx
}

#[test]
fn shop_recheck_finds_target_visible_only_in_full_scan() {
    let mut ctx = split_scan_context();
    assert_eq!(
        PurchasingState.execute(&mut ctx),
        Some(StateId::ConfirmingPurchase)
    );
    let pending = ctx.flow.pending_purchase.unwrap();
    assert_eq!(pending.item_kind, ItemKind::CovenantBookmark);
    assert_eq!(pending.buy_y, Some(240));
}

#[test]
fn shop_recheck_never_credits_target_hidden_by_fast_scan() {
    let mut ctx = split_scan_context();
    ctx.detector = Box::new(StubDetector::new(vec![outcome_with(vec![
        detection_with_buy(ItemKind::CovenantBookmark, 100, 240),
    ])]));
    assert_eq!(
        PurchasingState.execute(&mut ctx),
        Some(StateId::ConfirmingPurchase)
    );
    ctx.flow.pending_purchase.as_mut().unwrap().confirmed = true;
    ctx.flow.purchase_settle_until_ms = 0;
    ctx.flow.purchase_verify_deadline_ms = ctx.now_ms() + 5000;
    ctx.actions = Box::new(StubActions {
        purchase_completed_result: true,
        ..Default::default()
    });
    ctx.detector = Box::new(SplitScan);
    assert_eq!(
        super::states::VerifyingPurchaseState.execute(&mut ctx),
        Some(StateId::VerifyingPurchase)
    );
    assert_eq!(ctx.stats.covenant_purchases, 0);
}

#[test]
fn shop_recheck_unreliable_empty_after_slow_capture_preserves_confirmation() {
    let mut ctx = split_scan_context();
    assert_eq!(
        PurchasingState.execute(&mut ctx),
        Some(StateId::ConfirmingPurchase)
    );
    ctx.flow.pending_purchase.as_mut().unwrap().confirmed = true;
    ctx.flow.purchase_verify_deadline_ms = ctx.now_ms() + 5000;
    ctx.actions = Box::new(StubActions {
        purchase_completed_result: true,
        ..Default::default()
    });
    ctx.detector = Box::new(StubDetector::new(vec![ScanOutcome {
        reliable_empty: false,
        ..empty_outcome()
    }]));
    let mut machine = StateMachine::with_default_states();
    machine.transition_to(StateId::VerifyingPurchase, &mut ctx);
    ctx.advance_clock_ms(2500);
    machine.tick(&mut ctx);
    assert_eq!(machine.current_state_id(), Some(StateId::VerifyingPurchase));
    assert_eq!(ctx.stats.covenant_purchases, 0);
    assert!(ctx.flow.pending_purchase.unwrap().confirmed);
    machine.tick(&mut ctx);
    assert_eq!(ctx.stats.covenant_purchases, 1);
    assert!(ctx.flow.pending_purchase.is_none());
}

#[test]
fn shop_recheck_expired_purchase_cannot_credit_or_retry() {
    for confirmed in [true, false] {
        let mut ctx = split_scan_context();
        assert_eq!(
            PurchasingState.execute(&mut ctx),
            Some(StateId::ConfirmingPurchase)
        );
        ctx.flow.pending_purchase.as_mut().unwrap().confirmed = confirmed;
        ctx.flow.purchase_verify_deadline_ms = ctx.now_ms() + 5000;
        ctx.actions = Box::new(StubActions {
            purchase_completed_result: true,
            ..Default::default()
        });
        if confirmed {
            ctx.detector = Box::new(StubDetector::new(vec![empty_outcome()]));
        }
        ctx.advance_clock_ms(5001);
        assert_eq!(
            super::states::VerifyingPurchaseState.execute(&mut ctx),
            Some(StateId::Idle)
        );
        assert_eq!(
            ctx.stop_reason.as_deref(),
            Some("purchase_unverified_disappearance")
        );
        assert_eq!(ctx.stats.covenant_purchases, 0);
        assert_eq!(ctx.action_audit.len(), 1);
    }
}

#[test]
fn shop_recheck_expired_purchase_dialog_cannot_be_confirmed() {
    let mut ctx = split_scan_context();
    assert_eq!(
        PurchasingState.execute(&mut ctx),
        Some(StateId::ConfirmingPurchase)
    );
    ctx.actions = Box::new(StubActions {
        dialog_open: true,
        dialog_matches: Some(true),
        ..Default::default()
    });
    let mut confirm = super::states::ConfirmingPurchaseState;
    confirm.enter(&mut ctx);
    ctx.advance_clock_ms(crate::shop_flow::PURCHASE_SETTLE_MS);
    assert_eq!(confirm.execute(&mut ctx), Some(StateId::ConfirmingPurchase));
    ctx.advance_clock_ms(2_000);
    assert_eq!(confirm.execute(&mut ctx), Some(StateId::CancelingPurchase));
    assert!(!ctx.flow.pending_purchase.unwrap().confirmed);
    assert_eq!(ctx.action_audit.len(), 1);
}

#[test]
fn shop_recheck_expired_refresh_is_not_confirmed_even_when_dialog_stabilizes() {
    let mut ctx = context();
    ctx.config.fake_mode = false;
    ctx.last_image = Some(RgbImage::new(64, 48));
    let mut refresh = super::states::RefreshingState;
    refresh.enter(&mut ctx);
    assert_eq!(refresh.execute(&mut ctx), Some(StateId::ConfirmingRefresh));
    let mut confirm = super::states::ConfirmingRefreshState;
    confirm.enter(&mut ctx);
    ctx.actions = Box::new(StubActions {
        dialog_open: true,
        ..Default::default()
    });
    assert_eq!(confirm.execute(&mut ctx), Some(StateId::ConfirmingRefresh));
    ctx.advance_clock_ms(crate::shop_flow::REFRESH_VERIFY_MS);
    assert_eq!(confirm.execute(&mut ctx), Some(StateId::Idle));
    assert_eq!(
        ctx.stop_reason.as_deref(),
        Some("refresh_dialog_unverified")
    );
    assert_eq!(ctx.action_audit.len(), 1);
}

#[test]
fn shop_recheck_zero_price_cannot_bypass_skystone_budget() {
    let mut ctx = context();
    ctx.config.profile.refresh_cost_skystones = 0;
    ctx.config.stop_conditions.max_skystones = Some(3);
    assert_eq!(ctx.config.stop_conditions.refresh_budget(0), 0);
    ctx.flow = crate::ShopFlow::new(&ctx.config);
    assert!(ctx.flow.refresh_cap_reached(&ctx.stats));
}

#[test]
fn shop_recheck_rejected_refresh_cannot_claim_a_late_dialog() {
    let mut ctx = context();
    ctx.config.fake_mode = false;
    ctx.last_image = Some(RgbImage::new(64, 48));
    ctx.actions = Box::new(StubActions {
        refresh_shop_result: ActionOutcome::Rejected,
        ..Default::default()
    });
    let mut refresh = super::states::RefreshingState;
    refresh.enter(&mut ctx);
    assert_eq!(refresh.execute(&mut ctx), Some(StateId::Refreshing));
    ctx.actions = Box::new(StubActions {
        dialog_open: true,
        ..Default::default()
    });
    ctx.detector = Box::new(ScriptedDetector::new(
        0,
        ItemKind::MysticMedal,
        PageSignals {
            rows_ready: Some(false),
            ..Default::default()
        },
    ));
    assert_eq!(refresh.execute(&mut ctx), Some(StateId::Idle));
    assert_eq!(
        ctx.stop_reason.as_deref(),
        Some("unowned_confirmation_denied")
    );
    assert_eq!(ctx.action_audit.len(), 1);
    assert_eq!(ctx.stats.skystones_used, 0);
}

#[test]
fn shop_recheck_window_change_and_repeated_rejection_do_not_wait_for_natural_refresh() {
    for (outcome, count) in [
        (ActionOutcome::WindowChanged, 1),
        (ActionOutcome::Rejected, 2),
    ] {
        let mut ctx = context();
        ctx.config.fake_mode = false;
        ctx.last_image = Some(RgbImage::new(64, 48));
        ctx.actions = Box::new(StubActions {
            refresh_shop_result: outcome,
            ..Default::default()
        });
        let mut refresh = super::states::RefreshingState;
        refresh.enter(&mut ctx);
        for _ in 1..count {
            assert_eq!(refresh.execute(&mut ctx), Some(StateId::Refreshing));
            ctx.advance_clock_ms(450);
        }
        assert_eq!(refresh.execute(&mut ctx), Some(StateId::Idle));
        assert_eq!(ctx.action_audit.len(), count);
        assert!(!ctx.flow.waiting_natural);
        assert_eq!(ctx.stats.skystones_used, 0);
    }
}

#[test]
fn late_target_preempts_scroll_and_paid_refresh() {
    for bottom in [false, true] {
        let mut runner = scrolling_runner(StubActions::default());
        let signals = PageSignals {
            bottom: Some(bottom),
            rows_ready: Some(true),
            ..Default::default()
        };
        runner.ctx.detector = Box::new(ScriptedDetector::new(0, ItemKind::MysticMedal, signals));
        runner.ctx.has_scrolled = bottom;
        for _ in 0..5 {
            runner.tick();
            if runner.ctx.scan_message.is_some() {
                break;
            }
        }
        assert_eq!(
            runner.current_state(),
            Some(
                if bottom {
                    StateId::Detecting
                } else {
                    StateId::Scrolling
                }
                .as_str()
            )
        );
        runner.ctx.detector = Box::new(ScriptedDetector::new(1, ItemKind::MysticMedal, signals));
        runner.tick();
        assert_eq!(runner.current_state(), Some(StateId::Purchasing.as_str()));
        assert!(runner.ctx.action_audit.is_empty());
    }
}

#[test]
fn incomplete_recheck_never_scrolls() {
    let mut runner = scrolling_runner(StubActions::default());
    for _ in 0..5 {
        runner.tick();
        if runner.current_state() == Some(StateId::Scrolling.as_str()) {
            break;
        }
    }
    assert_eq!(runner.current_state(), Some(StateId::Scrolling.as_str()));
    runner.ctx.detector = Box::new(ScriptedDetector::new(
        0,
        ItemKind::MysticMedal,
        PageSignals {
            rows_ready: Some(false),
            ..Default::default()
        },
    ));
    runner.tick();
    assert_eq!(runner.current_state(), Some(StateId::Detecting.as_str()));
    assert!(runner.ctx.action_audit.is_empty());
}

#[test]
fn scroll_timer_skips_capture_and_resumes_on_deadline() {
    let mut runner = scrolling_runner(StubActions::default());
    for _ in 0..6 {
        runner.tick();
        if runner.current_state() == Some(StateId::WaitingScrollStable.as_str()) {
            break;
        }
    }
    assert_eq!(
        runner.current_state(),
        Some(StateId::WaitingScrollStable.as_str())
    );
    runner.tick();
    let ticks = runner.ctx.tick_count;
    runner.ctx.last_image = None;
    runner.ctx.advance_clock_ms(140);
    runner.tick();
    assert_eq!(runner.ctx.tick_count, ticks);
    assert!(runner.ctx.last_image.is_none());
    runner.ctx.advance_clock_ms(1000);
    runner.tick();
    assert!(runner.ctx.last_image.is_some());
}

#[test]
fn pause_freezes_elapsed_clock() {
    let mut runner = scrolling_runner(StubActions::default());
    runner.set_paused(true);
    let frozen = runner.ctx.elapsed_ms();
    runner.ctx.advance_clock_ms(35);
    assert_eq!(runner.ctx.elapsed_ms(), frozen);
    runner.set_paused(false);
    // 解除暂停后刚刚暂停的那段时间不应计入已运行毫秒数。
    assert!(runner.ctx.elapsed_ms() >= frozen);
}

#[test]
fn replay_ticks_have_no_wall_time_and_freeze_during_pause() {
    let mut ctx = RunnerContext::new(
        BotConfig {
            fake_mode: true,
            enable_failure_recorder: false,
            ..BotConfig::default()
        },
        Box::new(StubCapture::new(1, 1)),
        Box::new(StubDetector::empty()),
        Box::new(StubActions::default()),
    );
    let mut expected = 0u64;
    let mut seed = 0x4968_92bbu32;
    for step in 0..20_000 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let paused = seed % 3 == 0;
        ctx.set_paused(paused);
        ctx.set_paused(paused);
        let ms = u64::from(seed >> 5);
        ctx.advance_clock_ms(ms);
        if !paused {
            expected += ms;
        }
        assert_eq!(ctx.now_ms(), expected + 1, "seed=0x496892bb step={step}");
    }
    ctx.set_paused(false);
    ctx.advance_clock_ms(u64::MAX);
    assert_eq!(ctx.now_ms(), u64::MAX);
}

#[test]
fn selection_matches_stable_order_with_ties_failed_and_unconfirmed_rows() {
    use crate::{Decision, Detection, ScanOutcome};
    let mut ctx = context();
    let mut seed = 0xf15a_1781u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for case in 0..20_000 {
        ctx.attempted_purchase_keys.clear();
        let mut rows = Vec::new();
        for x in 0..next() % 11 {
            let kind = [
                ItemKind::CovenantBookmark,
                ItemKind::MysticMedal,
                ItemKind::FriendshipBookmark,
                ItemKind::MolaSeed,
            ][(next() % 4) as usize];
            let mut row = Detection::new(kind, x, next() % 3, 8, 8, 0.9).with_buy_position(x, 5);
            row.decision = if next() % 3 == 0 {
                Decision::Probable
            } else {
                Decision::Confirmed
            };
            if next() % 5 == 0 {
                ctx.attempted_purchase_keys
                    .insert(ctx.purchase_attempt_key(&row));
            }
            rows.push(row);
        }
        let scan = std::sync::Arc::new(ScanOutcome {
            detections: rows,
            ..Default::default()
        });
        let mut original: Vec<_> = scan
            .confirmed()
            .filter(|d| {
                ctx.flow.can_buy(d.item_kind, &ctx.stats) && !ctx.is_purchase_attempt_failed(d)
            })
            .collect();
        original.sort_by_key(|d| {
            (
                d.y,
                match d.item_kind {
                    ItemKind::CovenantBookmark => 0,
                    ItemKind::MysticMedal => 1,
                    _ => 2,
                },
            )
        });
        let actual = super::states::choose_item(&ctx, &scan);
        assert_eq!(
            actual.as_ref().map(|s| s.detection()),
            original.first().copied(),
            "seed=0xf15a1781 case={case}"
        );
    }
}
