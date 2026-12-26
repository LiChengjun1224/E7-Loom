//! 自动化运行器：每个 tick 抓帧 → 驱动状态机 → 收敛停止条件。

use serde::Serialize;

use crate::config::BotConfig;
use crate::item::ItemKind;
use crate::ports::{Actions, Capture, Detector};
use crate::state_machine::context::RunnerContext;
use crate::state_machine::StateMachine;
use crate::stats::RunStats;

/// 一次 tick 的结果，供 UI / CLI 消费。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RunnerEvent {
    /// 正常推进了一个 tick（具体语义由调用方 diff 统计得到）。
    Tick,
    /// 达到停止条件。
    Stopped { reason: String },
    /// 不可恢复的错误，运行已终止。
    Error { reason: String },
    /// 游戏窗口暂时不可用（如最小化），运行未终止，等待窗口恢复。
    WindowUnavailable { message: String },
}

impl RunnerEvent {
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Stopped { .. } | Self::Error { .. })
    }
}

/// 状态机驱动的自动化运行器。
pub struct AutomationRunner {
    pub ctx: RunnerContext,
    machine: StateMachine,
    stopped: bool,
}

impl AutomationRunner {
    pub fn new(
        config: BotConfig,
        capture: Box<dyn Capture>,
        detector: Box<dyn Detector>,
        actions: Box<dyn Actions>,
    ) -> Self {
        let mut machine = StateMachine::with_default_states();
        let mut ctx = RunnerContext::new(config, capture, detector, actions);
        machine.transition_to_reason(
            crate::state_machine::StateId::Idle,
            crate::state_machine::TransitionReason::Bootstrap,
            &mut ctx,
        );
        Self {
            ctx,
            machine,
            stopped: false,
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    pub fn stats(&self) -> &RunStats {
        &self.ctx.stats
    }

    pub fn current_state(&self) -> Option<&'static str> {
        self.machine.get_current_state_name()
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.ctx.set_paused(paused);
    }

    /// 生成运行报告（与 Python 版 `RunStats.generate_report` 对应）。
    pub fn report(&self) -> String {
        self.ctx.stats.generate_report()
    }

    /// 给界面和命令行展示本次滚动的具体失败原因，保留事件里的稳定原因码。
    pub fn stop_description(&self, reason: &str) -> String {
        let label = crate::config::reason_label(reason);
        match self.ctx.action_audit.back() {
            Some(entry)
                if reason == "scroll_failed"
                    && entry.tick == self.ctx.tick_count
                    && entry.operation == "scroll_down"
                    && entry.result == "failed" =>
            {
                format!("{label}，{}", entry.detail)
            }
            _ => label.to_owned(),
        }
    }

    /// 导出最近动作审计，供 CLI/GUI 诊断包保存。
    pub fn action_audit_json(&self) -> String {
        serde_json::to_string_pretty(&self.ctx.action_audit).unwrap_or_else(|_| "[]".to_string())
    }

    /// 执行一个 tick。
    ///
    /// 与 Python 版 `AutomationRunner.tick` 保持一致：
    /// 1. tick 前先判停止条件；
    /// 2. 抓帧并驱动状态机；
    /// 3. 购买目标即时生效；刷新和天空石预算由状态机在扫完末页后检查。
    pub fn tick(&mut self) -> RunnerEvent {
        // 暂停/已停止：不抓帧、不驱动状态机、也不让真实时间吃掉 max_duration。
        if self.stopped || self.ctx.is_paused() {
            return RunnerEvent::Tick;
        }
        // 工作流主动停止优先于普通的停止请求：前者带语义（预算/验证失败），
        // 后者只是 UI 的“停止”按钮。
        if let Some(reason) = self.ctx.stop_reason.take() {
            self.stopped = true;
            return RunnerEvent::Stopped { reason };
        }
        if self.ctx.should_stop {
            self.stopped = true;
            return RunnerEvent::Stopped {
                reason: "stop_requested".into(),
            };
        }
        // Android 版工作流的 maxDurationMs：默认 30 分钟，0 表示不限制。
        let max_duration = self.ctx.config.advanced_timing.max_duration_ms;
        if max_duration > 0 && self.ctx.elapsed_ms() >= max_duration {
            self.stopped = true;
            return RunnerEvent::Stopped {
                reason: "caller_time_budget".into(),
            };
        }
        if let Some(reason) = self
            .ctx
            .config
            .stop_conditions
            .purchase_target_reached(&self.ctx.stats)
        {
            log::info!("[Runner] 达到停止条件: {reason}");
            self.stopped = true;
            return RunnerEvent::Stopped {
                reason: reason.to_string(),
            };
        }

        self.ctx.capture_error = None;
        self.ctx.fatal_error = None;

        if !self.ctx.config.fake_mode && self.machine.waiting_for_timer(&self.ctx) {
            return RunnerEvent::Tick;
        }
        match self.ctx.capture.grab_reusing(&mut self.ctx.last_image) {
            Ok(image) => {
                // 先让输入层看见这一帧：它据此刷新内容区/几何，
                // 之后所有兜底坐标才和这一帧的颜色规则用的是同一套换算。
                self.ctx.actions.observe_frame(&image);
                self.ctx.last_image = Some(image);
            }
            Err(error) => return self.report_capture_error(error),
        }

        self.machine.tick(&mut self.ctx);
        self.ctx.stats.total_ticks = self.ctx.tick_count;

        // 状态机主动停止（预算、验证超时、未知结果…）优先于普通错误通道。
        if let Some(reason) = self.ctx.stop_reason.take() {
            log::info!("[Runner] 工作流停止: {reason}");
            self.stopped = true;
            return RunnerEvent::Stopped { reason };
        }
        if let Some(reason) = self.ctx.fatal_error.take() {
            log::error!("[Runner] 致命错误: {reason}");
            self.stopped = true;
            return RunnerEvent::Error { reason };
        }
        if let Some(error) = self.ctx.capture_error.take() {
            return self.report_capture_error(error);
        }

        if let Some(reason) = self
            .ctx
            .config
            .stop_conditions
            .purchase_target_reached(&self.ctx.stats)
        {
            log::info!("[Runner] 达到停止条件: {reason}");
            self.stopped = true;
            return RunnerEvent::Stopped {
                reason: reason.to_string(),
            };
        }

        RunnerEvent::Tick
    }

    /// 安全急停入口：设置不可逆的本轮停止标志，后续 tick 不再截图或发送输入。
    pub fn emergency_stop(&mut self) -> RunnerEvent {
        self.stop("emergency_stop")
    }

    pub fn stop(&mut self, reason: &str) -> RunnerEvent {
        if !self.stopped {
            log::info!("[Runner] 停止: {reason}");
        }
        self.stopped = true;
        self.ctx.stop();
        RunnerEvent::Stopped {
            reason: reason.to_string(),
        }
    }

    fn report_capture_error(&mut self, error: crate::ports::CaptureError) -> RunnerEvent {
        if error.is_recoverable() {
            // 窗口最小化等属于可恢复状态：不终止运行，交由上层等待窗口恢复。
            RunnerEvent::WindowUnavailable {
                message: error.message().to_string(),
            }
        } else {
            self.stopped = true;
            RunnerEvent::Error {
                reason: error.message().to_string(),
            }
        }
    }
}

/// 统计差量 —— 用于把「这个 tick 发生了什么」翻译成人可读的进度。
///
/// 与 Python worker 的做法一致：v2 状态机只返回 `Tick`，语义进度由统计 diff 还原。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatsDelta {
    pub mystic: u32,
    pub covenant: u32,
    pub friendship: u32,
    pub epic_gear: u32,
    pub heroic_gear: u32,
    pub artifact: u32,
    pub mola_seed: u32,
    pub refreshes: u32,
}

impl StatsDelta {
    pub fn between(before: &RunStats, after: &RunStats) -> Self {
        Self {
            mystic: after
                .mystic_purchases
                .saturating_sub(before.mystic_purchases),
            covenant: after
                .covenant_purchases
                .saturating_sub(before.covenant_purchases),
            friendship: after
                .friendship_purchases
                .saturating_sub(before.friendship_purchases),
            epic_gear: after
                .epic_gear_purchases
                .saturating_sub(before.epic_gear_purchases),
            heroic_gear: after
                .heroic_gear_purchases
                .saturating_sub(before.heroic_gear_purchases),
            artifact: after
                .artifact_purchases
                .saturating_sub(before.artifact_purchases),
            mola_seed: after
                .mola_seed_purchases
                .saturating_sub(before.mola_seed_purchases),
            refreshes: after.refreshes.saturating_sub(before.refreshes),
        }
    }

    pub fn total_purchases(&self) -> u32 {
        self.mystic
            + self.covenant
            + self.friendship
            + self.epic_gear
            + self.heroic_gear
            + self.artifact
            + self.mola_seed
    }

    pub fn is_empty(&self) -> bool {
        self.total_purchases() == 0 && self.refreshes == 0
    }

    /// 逐条生成中文进度描述。
    pub fn messages(&self) -> Vec<String> {
        let mut out = Vec::new();
        for _ in 0..self.mystic {
            out.push(format!(
                "已购买：{}。",
                ItemKind::MysticMedal.display_name()
            ));
        }
        for _ in 0..self.covenant {
            out.push(format!(
                "已购买：{}。",
                ItemKind::CovenantBookmark.display_name()
            ));
        }
        for _ in 0..self.friendship {
            out.push(format!(
                "已购买：{}。",
                ItemKind::FriendshipBookmark.display_name()
            ));
        }
        for _ in 0..self.epic_gear {
            out.push(format!("已购买：{}。", ItemKind::EpicGear.display_name()));
        }
        for _ in 0..self.heroic_gear {
            out.push(format!("已购买：{}。", ItemKind::HeroicGear.display_name()));
        }
        for _ in 0..self.artifact {
            out.push(format!("已购买：{}。", ItemKind::Artifact.display_name()));
        }
        for _ in 0..self.mola_seed {
            out.push(format!("已购买：{}。", ItemKind::MolaSeed.display_name()));
        }
        for _ in 0..self.refreshes {
            out.push("已刷新商店。".to_string());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BotConfig;
    use crate::testing::{StubActions, StubCapture, StubDetector};

    #[test]
    fn paused_ticks_are_no_ops_and_recovery_realigns_the_stall_clock() {
        let mut runner = AutomationRunner::new(
            BotConfig::default(),
            Box::new(StubCapture::new(8, 8)),
            Box::new(StubDetector::empty()),
            Box::new(StubActions::default()),
        );
        let before = runner.ctx.tick_count;
        runner.set_paused(true);
        assert_eq!(runner.tick(), RunnerEvent::Tick);
        assert_eq!(runner.ctx.tick_count, before, "暂停帧不能计入 tick");
        runner.set_paused(false);
        assert_eq!(
            runner.ctx.state_entered_ms,
            runner.ctx.now_ms().max(1),
            "恢复后必须重新对齐停滞计时"
        );
    }
}
