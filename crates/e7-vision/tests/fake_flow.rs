//! 端到端假流程测试：无游戏窗口也能验证状态机 + runner 的完整闭环。
//!
//! 对应 Python 版的 fake 模式用例（`tests/test_runner_state_machine.py`、
//! `tests/test_main_runner_factory.py` 的模拟运行部分）。

use e7_core::config::{BotConfig, StopConditions};
use e7_core::item::ItemKind;
use e7_core::ports::CaptureError;
use e7_core::runner::{AutomationRunner, RunnerEvent};
use e7_vision::fake::{FailingCapture, FakeActions, FakeDetector, ImageCapture};

/// 每次 tick 推进的虚拟毫秒数：让最小等待/停滞计时类分支可以确定性地推进。
const TICK_ADVANCE_MS: u64 = 200;

struct RunOutcome {
    runner: AutomationRunner,
    events: Vec<RunnerEvent>,
    states: Vec<String>,
}

fn build_runner(stop: StopConditions) -> AutomationRunner {
    // 用结构体更新语法一次构造，避免 clippy::field_reassign_with_default。
    let config = BotConfig {
        fake_mode: true,
        stop_conditions: stop,
        // `BotConfig::default()` 把失败工件记录器开在相对路径 `failures`，
        // 假流程一旦走到失败分支就会往工作区写截图；测试里必须关掉。
        enable_failure_recorder: false,
        ..BotConfig::default()
    };
    AutomationRunner::new(
        config,
        Box::new(ImageCapture::solid_frames(4, 40)),
        Box::new(FakeDetector::new()),
        Box::new(FakeActions::default()),
    )
}

fn run_until_terminal(stop: StopConditions, max_ticks: usize) -> RunOutcome {
    let mut runner = build_runner(stop);
    let mut events = Vec::new();
    let mut states = Vec::new();

    for _ in 0..max_ticks {
        runner.ctx.advance_clock_ms(TICK_ADVANCE_MS);
        let event = runner.tick();
        states.push(runner.current_state().unwrap_or("<none>").to_string());
        let terminal = event.is_terminal();
        events.push(event);
        if terminal {
            break;
        }
    }

    RunOutcome {
        runner,
        events,
        states,
    }
}

#[test]
fn replay_moves_each_source_frame_and_only_repeats_the_last_one() {
    use e7_core::Capture;
    let frames: Vec<_> = (1..=3)
        .map(|v| image::RgbImage::from_pixel(3, 2, image::Rgb([v; 3])))
        .collect();
    let original = frames[0].as_ptr();
    let mut capture = ImageCapture::new(frames);
    let first = capture.grab().unwrap();
    assert_eq!(first.as_ptr(), original);
    let mut last = Some(first);
    for expected in [2, 3, 3, 3] {
        let mut frame = capture.grab_reusing(&mut last).unwrap();
        assert_eq!(frame.get_pixel(0, 0).0, [expected; 3]);
        frame.as_mut()[0] = 255;
        last = Some(frame);
        assert_eq!(capture.frame_count(), 3);
    }
}

#[test]
fn fake_run_stops_after_reaching_mystic_target() {
    let stop = StopConditions {
        mystic_target_purchases: Some(1),
        ..Default::default()
    };
    let outcome = run_until_terminal(stop, 200);

    assert_eq!(outcome.runner.stats().mystic_purchases, 1);
    assert!(outcome.runner.is_stopped());
    match outcome.events.last() {
        Some(RunnerEvent::Stopped { reason }) => assert_eq!(reason, "mystic_target"),
        other => panic!("期望以 mystic_target 停止，实际: {other:?}"),
    }
}

#[test]
fn current_shelf_buys_both_targets_without_refreshing() {
    let mut config = BotConfig {
        fake_mode: true,
        enable_failure_recorder: false,
        ..Default::default()
    };
    config.stop_conditions.max_refreshes = Some(0);
    config.stop_conditions.validate().unwrap();
    let mut runner = AutomationRunner::new(
        config,
        Box::new(ImageCapture::solid_frames(4, 40)),
        Box::new(FakeDetector::new()),
        Box::new(FakeActions::default()),
    );
    for _ in 0..100 {
        runner.ctx.advance_clock_ms(500);
        if runner.tick().is_terminal() {
            break;
        }
    }
    assert!(runner.is_stopped());
    assert_eq!(runner.stats().mystic_purchases, 1);
    assert_eq!(runner.stats().covenant_purchases, 1);
    assert_eq!(runner.stats().total_purchases(), 2);
    assert_eq!(runner.stats().skystones_used, 0);
    assert!(!runner.action_audit_json().contains("refresh_click"));
}

#[test]
fn fake_run_stops_after_max_refreshes() {
    let stop = StopConditions {
        max_refreshes: Some(1),
        ..Default::default()
    };
    let outcome = run_until_terminal(stop, 400);

    assert_eq!(outcome.runner.stats().refreshes, 1);
    let last_refresh = outcome
        .states
        .iter()
        .rposition(|state| state == "waiting_refresh_complete")
        .unwrap();
    assert!(
        outcome.states[last_refresh..]
            .iter()
            .any(|state| state == "scrolling")
    );
    assert_eq!(outcome.runner.stats().skystones_used, 3);
    match outcome.events.last() {
        Some(RunnerEvent::Stopped { reason }) => assert_eq!(reason, "max_refreshes"),
        other => panic!("期望以 max_refreshes 停止，实际: {other:?}"),
    }
}

#[test]
fn refresh_never_exceeds_the_skystone_budget() {
    // 预算 3 天空石 = 一次刷新；状态机不允许在确认刷新后重复消耗。
    let stop = StopConditions {
        max_skystones: Some(3),
        ..Default::default()
    };
    let outcome = run_until_terminal(stop, 400);

    assert!(
        outcome.runner.stats().skystones_used <= 3,
        "天空石超支: {}",
        outcome.runner.stats().skystones_used
    );
    assert_eq!(outcome.runner.stats().refreshes, 1);
}

#[test]
fn fake_run_walks_the_expected_state_sequence() {
    let stop = StopConditions {
        max_refreshes: Some(1),
        ..Default::default()
    };
    let outcome = run_until_terminal(stop, 400);

    for expected in [
        "detecting",
        "scrolling",
        "waiting_scroll_stable",
        "refreshing",
        "confirming_refresh",
        "waiting_refresh_complete",
    ] {
        assert!(
            outcome.states.iter().any(|s| s == expected),
            "状态序列中缺少 {expected}；实际序列: {:?}",
            outcome.states
        );
    }
}

#[test]
fn fake_run_records_both_target_kinds() {
    // 注意：停止条件是「或」语义——任一条件满足即停止。
    // 因此这里只设刷新上限，让运行持续到两种目标都出现为止。
    let stop = StopConditions {
        max_refreshes: Some(20),
        ..Default::default()
    };
    let outcome = run_until_terminal(stop, 600);

    let stats = outcome.runner.stats();
    let last = outcome.events.last();
    assert!(
        stats.mystic_purchases >= 1,
        "未购买神秘奖牌: {stats:?} last_event={last:?}"
    );
    assert!(
        stats.covenant_purchases >= 1,
        "未购买圣约书签: {stats:?} last_event={last:?}"
    );
    assert_eq!(
        stats.total_purchases(),
        stats.mystic_purchases + stats.covenant_purchases
    );
}

#[test]
fn any_single_satisfied_stop_condition_ends_the_run() {
    // 神秘目标先满足时，不应继续跑到刷新上限。
    let stop = StopConditions {
        mystic_target_purchases: Some(1),
        covenant_target_purchases: Some(1),
        max_refreshes: Some(50),
        ..Default::default()
    };
    let outcome = run_until_terminal(stop, 600);

    match outcome.events.last() {
        Some(RunnerEvent::Stopped { reason }) => assert_eq!(reason, "mystic_target"),
        other => panic!("期望以先满足的 mystic_target 停止，实际: {other:?}"),
    }
    assert!(outcome.runner.stats().refreshes < 50);
}

#[test]
fn purchase_hit_rates_are_zero_before_any_refresh() {
    let runner = build_runner(StopConditions::default());
    let stats = runner.stats();
    assert_eq!(stats.refreshes, 0);
    assert_eq!(stats.purchase_hit_rate(), 0.0);
    assert_eq!(stats.mystic_hit_rate(), 0.0);
    assert_eq!(stats.covenant_hit_rate(), 0.0);
}

#[test]
fn minimized_window_is_recoverable_and_does_not_stop_the_run() {
    let config = BotConfig {
        fake_mode: true,
        enable_failure_recorder: false,
        ..BotConfig::default()
    };
    let mut runner = AutomationRunner::new(
        config,
        Box::new(FailingCapture {
            error: CaptureError::WindowUnavailable("游戏窗口已最小化，等待恢复后继续运行。".into()),
        }),
        Box::new(FakeDetector::new()),
        Box::new(FakeActions::default()),
    );

    let event = runner.tick();
    assert!(
        matches!(event, RunnerEvent::WindowUnavailable { .. }),
        "期望可恢复事件，实际: {event:?}"
    );
    assert!(!runner.is_stopped(), "窗口最小化不应终止运行");

    // 窗口恢复后仍可继续推进。
    let event = runner.tick();
    assert!(!event.is_terminal());
}

#[test]
fn hard_capture_failure_stops_the_run() {
    let config = BotConfig {
        fake_mode: true,
        enable_failure_recorder: false,
        ..BotConfig::default()
    };
    let mut runner = AutomationRunner::new(
        config,
        Box::new(FailingCapture {
            error: CaptureError::Other("PrintWindow failed".into()),
        }),
        Box::new(FakeDetector::new()),
        Box::new(FakeActions::default()),
    );

    let event = runner.tick();
    assert!(matches!(event, RunnerEvent::Error { .. }));
    assert!(runner.is_stopped());
}

#[test]
fn stop_request_is_reported_with_its_reason() {
    let mut runner = build_runner(StopConditions::default());
    let event = runner.stop("user_requested");
    assert!(matches!(event, RunnerEvent::Stopped { ref reason } if reason == "user_requested"));
    assert!(runner.is_stopped());
}

#[test]
fn paused_runner_does_not_leave_idle() {
    let mut runner = build_runner(StopConditions::default());
    runner.set_paused(true);
    runner.ctx.advance_clock_ms(TICK_ADVANCE_MS);
    let event = runner.tick();
    assert_eq!(event, RunnerEvent::Tick);
    assert_eq!(runner.current_state(), Some("idle"));
}

#[test]
fn report_mentions_recorded_purchases() {
    let stop = StopConditions {
        mystic_target_purchases: Some(1),
        ..Default::default()
    };
    let outcome = run_until_terminal(stop, 200);
    let report = outcome.runner.report();
    assert!(report.contains("神秘奖牌"), "报告缺少神秘奖牌行:\n{report}");
    assert!(report.contains("刷新次数"), "报告缺少刷新行:\n{report}");
}

#[test]
fn stats_delta_translates_to_readable_progress() {
    use e7_core::runner::StatsDelta;
    use e7_core::stats::RunStats;

    let before = RunStats::default();
    let mut after = RunStats::default();
    after.record_purchase(ItemKind::MysticMedal);
    after.record_refresh(3);

    let delta = StatsDelta::between(&before, &after);
    assert_eq!(delta.total_purchases(), 1);
    assert_eq!(delta.refreshes, 1);
    let messages = delta.messages();
    assert!(messages.iter().any(|m| m.contains("神秘奖牌")));
    assert!(messages.iter().any(|m| m.contains("已刷新商店")));
}

// ---------------------------------------------------------------------------
// ActionOutcome 细分结果（重构后动作不再是裸 bool）
// ---------------------------------------------------------------------------

#[test]
fn purchase_click_audit_records_action_outcome() {
    // 以「买到一个神秘奖牌」为停止条件，确保流程走过 purchasing。
    // 正常假流程里 purchase 返回 Succeeded，审计应记为 "succeeded"。
    let stop = StopConditions {
        mystic_target_purchases: Some(1),
        ..Default::default()
    };
    let outcome = run_until_terminal(stop, 400);
    let audit = outcome.runner.action_audit_json();
    assert!(
        audit.contains("\"operation\": \"purchase_click\""),
        "审计缺少 purchase_click 记录:\n{audit}"
    );
    assert!(
        audit.contains("\"result\": \"succeeded\""),
        "purchase_click 应记为 succeeded:\n{audit}"
    );
    // 购买属于一条操作链：purchase_click 审计必须带非零 operation_id，
    // 使这次「点击→确认→完成」能被串到同一个号上。
    assert!(
        audit.contains("\"operation_id\": 1"),
        "purchase_click 应带 operation_id(首个购买操作):\n{audit}"
    );
}

#[test]
fn rejected_purchase_click_skips_dialog_and_marks_failure() {
    // 让 purchase 返回 WindowChanged：状态机应放弃等待购买弹窗、
    // 记录失败目标并回到检测，而不是停在 confirming_purchase。
    use e7_core::ports::ActionOutcome;

    let config = BotConfig {
        fake_mode: true,
        enable_failure_recorder: false,
        ..BotConfig::default()
    };
    let actions = FakeActions {
        purchase_result: ActionOutcome::WindowChanged,
        ..FakeActions::default()
    };
    let mut runner = AutomationRunner::new(
        config,
        Box::new(ImageCapture::solid_frames(4, 40)),
        Box::new(FakeDetector::new().with_buy_point((640, 420))),
        Box::new(actions),
    );

    // 推进若干 tick 让 FakeDetector 产出目标并走到 purchasing。
    for _ in 0..40 {
        runner.ctx.advance_clock_ms(TICK_ADVANCE_MS);
        let event = runner.tick();
        if event.is_terminal() {
            break;
        }
    }
    // 窗口已变化时不应停在 confirming_purchase 死等弹窗。
    assert_ne!(
        runner.current_state(),
        Some("confirming_purchase"),
        "窗口变化后不应等待购买弹窗"
    );
    let audit = runner.action_audit_json();
    assert!(
        audit.contains("\"result\": \"window_changed\""),
        "purchase_click 应记为 window_changed:\n{audit}"
    );
}

// ---------------------------------------------------------------------------
// Decision 分层：低置信度候选不得进入购买路径
// ---------------------------------------------------------------------------

use e7_core::detection::{Decision, Detection, Evidence, EvidenceKind};
use e7_core::ports::{Detector, ScanOutcome};

/// 只产出「可疑（Probable)」候选的检测器：图标分数没达阈值。
/// 对应真实路径里 `target_suspect` 的那批——可记录，不可执行。
struct ProbableDetector;

impl Detector for ProbableDetector {
    fn scan(&self, _image: &image::RgbImage) -> ScanOutcome {
        let detection = Detection::new(ItemKind::MysticMedal, 100, 200, 40, 40, 0.70)
            .with_buy_position(300, 200)
            .with_decision(
                Decision::Probable,
                vec![
                    Evidence {
                        kind: EvidenceKind::IconTemplate,
                        score: 0.70,
                        reason: "图标分数低于命中阈值".into(),
                    },
                    Evidence {
                        kind: EvidenceKind::Suspect,
                        score: 0.70,
                        reason: "分数不足，仅作可疑标记".into(),
                    },
                ],
            );
        ScanOutcome {
            detections: vec![detection],
            reliable_empty: false,
            best_score: 0.70,
            frame_decision: Decision::Probable,
        }
    }

    fn icon_confidence(&self) -> f32 {
        0.78
    }
}

#[test]
fn probable_candidate_is_never_clicked() {
    // 低置信度目标存在时，状态机不得对它发起购买点击——
    // 这是「识别不确定即停」门控的直接验收。
    let config = BotConfig {
        fake_mode: true,
        enable_failure_recorder: false,
        ..BotConfig::default()
    };
    let mut runner = AutomationRunner::new(
        config,
        Box::new(ImageCapture::solid_frames(4, 40)),
        Box::new(ProbableDetector),
        Box::new(FakeActions::default()),
    );

    for _ in 0..30 {
        runner.ctx.advance_clock_ms(TICK_ADVANCE_MS);
        let event = runner.tick();
        if event.is_terminal() {
            break;
        }
    }

    // 不得进入 purchasing，也不得记录任何 purchase_click。
    assert_ne!(
        runner.current_state(),
        Some("purchasing"),
        "Probable 候选不应触发购买"
    );
    assert_eq!(
        runner.stats().total_purchases(),
        0,
        "Probable 候选不应被购买"
    );
    let audit = runner.action_audit_json();
    assert!(
        !audit.contains("purchase_click"),
        "Probable 候选不应产生 purchase_click 审计:\n{audit}"
    );
}

// ---------------------------------------------------------------------------
// Android 版业务语义：页面信号 / 自然刷新 / 消失验证
// ---------------------------------------------------------------------------

use std::cell::Cell;

use e7_core::ports::PageSignals;

/// 按扫描次数返回固定目标，并可注入页面信号的检测器。
struct ScriptedPageDetector {
    scans: Cell<usize>,
    item_scans: usize,
    signals: PageSignals,
}

impl ScriptedPageDetector {
    fn new(item_scans: usize, signals: PageSignals) -> Self {
        Self {
            scans: Cell::new(0),
            item_scans,
            signals,
        }
    }
}

impl Detector for ScriptedPageDetector {
    fn scan(&self, _image: &image::RgbImage) -> ScanOutcome {
        let seen = self.scans.get() + 1;
        self.scans.set(seen);
        if seen <= self.item_scans {
            let detection = Detection::new(ItemKind::MysticMedal, 100, 200, 40, 40, 0.99)
                .with_buy_position(300, 200)
                .with_decision(Decision::Confirmed, vec![]);
            ScanOutcome {
                detections: vec![detection],
                reliable_empty: false,
                best_score: 0.99,
                frame_decision: Decision::Confirmed,
            }
        } else {
            ScanOutcome {
                detections: Vec::new(),
                reliable_empty: true,
                best_score: 0.0,
                frame_decision: Decision::Unknown,
            }
        }
    }

    fn page_signals(&self, _image: &image::RgbImage) -> PageSignals {
        self.signals
    }

    fn icon_confidence(&self) -> f32 {
        0.9
    }
}

/// 钻石不足时只等自然刷新，不点击刷新、不扣刷新预算。
#[test]
fn diamonds_insufficient_waits_naturally_and_never_spends() {
    let config = BotConfig {
        fake_mode: true,
        enable_failure_recorder: false,
        stop_conditions: StopConditions {
            max_refreshes: Some(5),
            ..Default::default()
        },
        ..BotConfig::default()
    };
    let signals = PageSignals {
        screen: Some(true),
        anchor: Some(true),
        rows_ready: Some(true),
        bottom: Some(true),
        diamonds_insufficient: Some(true),
        obtained: None,
    };
    let detector = ScriptedPageDetector::new(0, signals);
    let actions = FakeActions {
        dialog_open: false,
        ..FakeActions::default()
    };
    let mut runner = AutomationRunner::new(
        config,
        Box::new(ImageCapture::solid_frames(4, 40)),
        Box::new(detector),
        Box::new(actions),
    );

    let mut saw_natural_wait = false;
    for _ in 0..80 {
        runner.ctx.advance_clock_ms(TICK_ADVANCE_MS);
        let event = runner.tick();
        if runner.current_state() == Some("waiting_refresh_complete") {
            saw_natural_wait = true;
        }
        if event.is_terminal() {
            break;
        }
    }

    assert!(saw_natural_wait, "应进入自然刷新等待");
    assert_eq!(runner.stats().refreshes, 0, "自然刷新不应记账");
    assert_eq!(runner.stats().skystones_used, 0, "自然刷新不应消耗天空石");
    assert!(
        !runner.action_audit_json().contains("refresh_click"),
        "钻石不足时不应点击刷新入口"
    );
}

/// 真实模式下，购买必须在「同一行的商品消失」后才记账。
#[test]
fn purchase_is_recorded_only_after_the_item_disappears() {
    let config = BotConfig {
        fake_mode: false,
        enable_failure_recorder: false,
        stop_conditions: StopConditions {
            mystic_target_purchases: Some(1),
            ..Default::default()
        },
        ..BotConfig::default()
    };
    // 前两次扫描仍能看到目标：Detecting 一次、Purchasing 的 fresh validation 一次。
    let detector = ScriptedPageDetector::new(2, PageSignals::default());
    let actions = FakeActions {
        // 模拟「点击后没有确认弹窗、直接完成」的购买。
        dialog_open: false,
        purchase_completed_result: true,
        ..FakeActions::default()
    };
    let mut runner = AutomationRunner::new(
        config,
        Box::new(ImageCapture::solid_frames(4, 40)),
        Box::new(detector),
        Box::new(actions),
    );

    let mut saw_verification = false;
    let mut final_reason = None;
    for _ in 0..120 {
        runner.ctx.advance_clock_ms(TICK_ADVANCE_MS);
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

    assert!(saw_verification, "购买后应进入消失验证状态");
    assert_eq!(runner.stats().mystic_purchases, 1, "消失后才应记账");
    assert_eq!(final_reason.as_deref(), Some("mystic_target"));
}

#[test]
fn skystone_budget_never_overshoots_with_a_non_multiple_limit() {
    // 预算 4、单价 3：只允许一次刷新（3），不能先花到 6 才停。
    let stop = StopConditions {
        max_skystones: Some(4),
        ..Default::default()
    };
    let outcome = run_until_terminal(stop, 400);
    assert!(
        outcome.runner.stats().skystones_used <= 4,
        "天空石超支: {}",
        outcome.runner.stats().skystones_used
    );
    assert_eq!(outcome.runner.stats().refreshes, 1);
}
