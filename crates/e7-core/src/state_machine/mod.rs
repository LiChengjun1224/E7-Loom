pub mod context;
pub mod states;
#[cfg(test)]
mod tests;

use context::RunnerContext;
use states::{
    CancelingPurchaseState, ConfirmingPurchaseState, ConfirmingRefreshState, DetectingState,
    IdleState, PurchasingState, RefreshingState, ScrollingState, VerifyingPurchaseState,
    WaitingRefreshCompleteState, WaitingScrollStableState,
};

// ---------------------------------------------------------------------------
// StateId
// ---------------------------------------------------------------------------

/// 状态机的强类型状态标识。
///
/// Why: 原先状态用 `&'static str` + `HashMap` 注册，`execute` 返回字符串目标，
///      「转换到一个没注册的名字」只能在运行期 warn。改成 enum 后转换目标
///      在**编译期**就合法——不存在「无声未知状态」这条失败路径。
///
/// 变体顺序固定，`ALL` 数组与之一一对应，用作定长状态表的下标。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StateId {
    Idle,
    Detecting,
    Scrolling,
    WaitingScrollStable,
    Purchasing,
    ConfirmingPurchase,
    VerifyingPurchase,
    CancelingPurchase,
    Refreshing,
    ConfirmingRefresh,
    WaitingRefreshComplete,
}

impl StateId {
    /// 全部状态，顺序与变体一致，用作定长状态表索引。
    pub(crate) const ALL: [StateId; 11] = [
        StateId::Idle,
        StateId::Detecting,
        StateId::Scrolling,
        StateId::WaitingScrollStable,
        StateId::Purchasing,
        StateId::ConfirmingPurchase,
        StateId::VerifyingPurchase,
        StateId::CancelingPurchase,
        StateId::Refreshing,
        StateId::ConfirmingRefresh,
        StateId::WaitingRefreshComplete,
    ];

    /// 定长状态表下标。
    pub(crate) fn index(self) -> usize {
        self as usize
    }

    /// 稳定的全小写名字——与旧的 `&'static str` 状态名一致，供日志、
    /// 审计、工件元数据和 `current_state()` 外部接口复用。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Detecting => "detecting",
            Self::Scrolling => "scrolling",
            Self::WaitingScrollStable => "waiting_scroll_stable",
            Self::Purchasing => "purchasing",
            Self::ConfirmingPurchase => "confirming_purchase",
            Self::VerifyingPurchase => "verifying_purchase",
            Self::CancelingPurchase => "canceling_purchase",
            Self::Refreshing => "refreshing",
            Self::ConfirmingRefresh => "confirming_refresh",
            Self::WaitingRefreshComplete => "waiting_refresh_complete",
        }
    }

    /// 界面上显示的中文状态名。
    ///
    /// 与 [`Self::as_str`] 分开各表一枚：那个是给日志、审计、工件用的**稳定契约**
    /// （Python 版也按同一套 key 互操作），不能动；这里只负责「给人看」。
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Idle => "空闲",
            Self::Detecting => "识别中",
            Self::Scrolling => "滚动中",
            Self::WaitingScrollStable => "等待列表稳定",
            Self::Purchasing => "购买中",
            Self::ConfirmingPurchase => "确认购买",
            Self::VerifyingPurchase => "验证购买",
            Self::CancelingPurchase => "取消购买",
            Self::Refreshing => "刷新中",
            Self::ConfirmingRefresh => "确认刷新",
            Self::WaitingRefreshComplete => "等待刷新完成",
        }
    }
}

/// 把英文状态名转成中文；认不出就原样返回。
///
/// UI 拿到的是 `current_state()` 给出的字符串，这里做一次反查。不要求调用方持有
/// `StateId`，因为那一层（渲染）只拿到字符串；日志里也可能混入 `"-"` 这类哨兵值，
/// 此时原样透出比 panic 合适。
pub fn state_label(name: &str) -> &str {
    StateId::ALL
        .into_iter()
        .find(|state| state.as_str() == name)
        .map_or(name, |state| state.display_name())
}

impl std::fmt::Display for StateId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 一次状态转换的起因。
///
/// Why: 状态机只暴露「当前在哪个状态」，看不出这一步是正常推进、
///      停滞保护强制重启、还是安全闸门拦下。拆开记录后，审计与回放能
///      区分「流程自己走到了这里」和「被保护机制拽回检测」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionReason {
    /// 状态 `execute` 主动返回的目标。
    Normal,
    /// 停滞保护触发，强制回到检测流程。
    StallRestart,
    /// 程序启动 / runner 初始化时进入初始状态。
    Bootstrap,
}

impl TransitionReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::StallRestart => "stall_restart",
            Self::Bootstrap => "bootstrap",
        }
    }
}

// ---------------------------------------------------------------------------
// State trait
// ---------------------------------------------------------------------------

/// Trait that every state in the automation state machine must implement.
pub trait State {
    /// 仅纯计时阶段可跳过取图，任何视觉判断和输入都必须用新帧。
    fn waiting_for_timer(&self, _ctx: &RunnerContext) -> bool {
        false
    }

    /// Called once when the state machine transitions *into* this state.
    fn enter(&mut self, ctx: &mut RunnerContext);

    /// Called every tick while this state is active.
    /// Returns `Some(StateId)` to request a transition, or `None` to remain.
    ///
    /// 返回 `StateId`（而不是字符串）后，转换目标在编译期就合法。
    fn execute(&mut self, ctx: &mut RunnerContext) -> Option<StateId>;

    /// Called once when the state machine transitions *out of* this state.
    fn exit(&mut self, _ctx: &mut RunnerContext) {}

    /// 该状态对应的强类型标识。
    fn id(&self) -> StateId;
}

// ---------------------------------------------------------------------------
// Stall-detection helpers
// ---------------------------------------------------------------------------

/// 停滞时需要记录「购买尝试失败」的状态。
const PURCHASE_STALL_STATES: &[StateId] = &[
    StateId::Purchasing,
    StateId::ConfirmingPurchase,
    StateId::VerifyingPurchase,
    StateId::CancelingPurchase,
];
/// 停滞时需要记录「刷新失败」的状态。
const REFRESH_STALL_STATES: &[StateId] = &[StateId::Refreshing, StateId::ConfirmingRefresh];
/// 不参与停滞检测的状态：
/// - `idle` 本来就不推进；
/// - `waiting_refresh_complete` 是纯计时；
/// - `waiting_scroll_stable` 是**等滑入动画**，它的最小等待（默认 1000ms）
///   可能比 `state_stall_timeout_ms` 还长，算停滞就会每轮误触发一次重启。
pub(crate) const STALL_EXEMPT_STATES: &[StateId] = &[
    StateId::Idle,
    StateId::WaitingRefreshComplete,
    StateId::WaitingScrollStable,
    // 购买结果的「消失验证」最长要等 5 秒，不能被 1.2 秒的停滞阈值误判。
    StateId::VerifyingPurchase,
];

pub(crate) fn is_stall_exempt(id: StateId) -> bool {
    STALL_EXEMPT_STATES.contains(&id)
}

// ---------------------------------------------------------------------------
// StateMachine
// ---------------------------------------------------------------------------

/// A generic state-machine engine. 状态存放在按 `StateId` 定长索引的表里，
/// 当前态始终是合法的 `StateId`——不存在「指向未注册名字」的中间态。
pub struct StateMachine {
    states: [Option<Box<dyn State>>; StateId::ALL.len()],
    current_state: Option<StateId>,
    /// 最近一次转换的起因（供审计/诊断）。
    last_transition_reason: TransitionReason,
}

impl Default for StateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl StateMachine {
    /// Create a new, empty state machine.
    pub fn new() -> Self {
        Self {
            states: std::array::from_fn(|_| None),
            current_state: None,
            last_transition_reason: TransitionReason::Bootstrap,
        }
    }

    /// 注册自动化流程需要的全部状态。
    pub fn with_default_states() -> Self {
        let mut machine = Self::new();
        machine.add_state(Box::new(IdleState));
        machine.add_state(Box::new(DetectingState));
        machine.add_state(Box::new(ScrollingState));
        machine.add_state(Box::new(WaitingScrollStableState::default()));
        machine.add_state(Box::new(PurchasingState));
        machine.add_state(Box::new(ConfirmingPurchaseState));
        machine.add_state(Box::new(VerifyingPurchaseState));
        machine.add_state(Box::new(CancelingPurchaseState));
        machine.add_state(Box::new(RefreshingState));
        machine.add_state(Box::new(ConfirmingRefreshState));
        machine.add_state(Box::new(WaitingRefreshCompleteState::default()));
        machine
    }

    /// Register a state, keyed by its `StateId`.
    ///
    /// 测试仍可通过 `add_state` 注册自定义状态；同一 `StateId` 重复注册会覆盖。
    pub fn add_state(&mut self, state: Box<dyn State>) {
        let index = state.id().index();
        self.states[index] = Some(state);
    }

    /// 列出已注册的状态（供诊断/测试使用）。
    pub fn list_states(&self) -> Vec<&'static str> {
        self.states
            .iter()
            .flatten()
            .map(|state| state.id().as_str())
            .collect()
    }

    /// Forcibly transition to a state, calling `exit`/`enter`.
    ///
    /// 若目标状态未注册（`add_state` 漏调），记录 warning 并保持当前态；
    /// 正常流程（`with_default_states`）全部变体均已注册，不会走到这里。
    pub fn transition_to(&mut self, id: StateId, ctx: &mut RunnerContext) {
        self.transition_to_reason(id, TransitionReason::Normal, ctx);
    }

    /// 带起因的转换。
    pub fn transition_to_reason(
        &mut self,
        id: StateId,
        reason: TransitionReason,
        ctx: &mut RunnerContext,
    ) {
        if self.states[id.index()].is_none() {
            log::warn!("[状态机] 尝试转换到未注册状态: {id}");
            return;
        }

        if let Some(current_id) = self.current_state
            && let Some(state) = self.states[current_id.index()].as_mut()
        {
            state.exit(ctx);
        }

        let old = self.current_state;
        log::info!(
            "[状态机] 状态转换: {} -> {id} ({})",
            old.map(StateId::as_str).unwrap_or("<init>"),
            reason.as_str()
        );
        if let Some(state) = self.states[id.index()].as_mut() {
            state.enter(ctx);
        }
        self.current_state = Some(id);
        ctx.state_entered_ms = ctx.now_ms();
        self.last_transition_reason = reason;
        ctx.last_state_name.clear();
        ctx.last_state_name.push_str(id.as_str());
    }

    pub(crate) fn waiting_for_timer(&self, ctx: &RunnerContext) -> bool {
        self.current_state
            .and_then(|id| self.states[id.index()].as_ref())
            .is_some_and(|state| state.waiting_for_timer(ctx))
    }

    /// Run one tick of the current state. Returns `true` while running.
    pub fn tick(&mut self, ctx: &mut RunnerContext) -> bool {
        let Some(current_id) = self.current_state else {
            log::error!("[状态机] 状态机未初始化，缺少初始状态");
            return false;
        };
        // SafetyGate：停止/暂停请求在状态机层再次阻断，避免请求恰好
        // 到达 capture 与危险输入之间时仍执行购买、刷新或滚动。
        // 暂停帧不计数：否则报告里的 total_ticks 会把空转帧也算进去。
        if ctx.should_stop || ctx.is_paused() {
            return true;
        }
        ctx.tick_count = ctx.tick_count.saturating_add(1);

        // --- Stall detection ---
        if self.is_stalled(current_id, ctx) {
            let elapsed = ctx.now_ms().saturating_sub(ctx.state_entered_ms);
            log::warn!("[状态机] 状态 {current_id} 停滞 {elapsed}ms，强制重启检测流程");
            self.handle_stalled_state(current_id, ctx);
            ctx.restart_detection_flow();
            self.transition_to_reason(StateId::Detecting, TransitionReason::StallRestart, ctx);
            return true;
        }

        // --- Normal execution ---
        let next = match self.states[current_id.index()].as_mut() {
            Some(state) => state.execute(ctx),
            None => None,
        };

        if let Some(next_id) = next {
            if Some(next_id) != self.current_state {
                self.transition_to_reason(next_id, TransitionReason::Normal, ctx);
            } else {
                // 状态返回自身 = 「本 tick 有意停在原状态等待」。
                // 把它当作心跳，重置停滞计时；否则轮询类状态会在等待期间
                // 被 1.2 秒的停滞阈值反复误判。
                ctx.state_entered_ms = ctx.now_ms().max(1);
            }
        }

        true
    }

    /// Get the `StateId` of the current state, if any.
    pub fn current_state_id(&self) -> Option<StateId> {
        self.current_state
    }

    /// Get the name of the current state（外部接口仍用字符串，向后兼容）。
    pub fn get_current_state_name(&self) -> Option<&'static str> {
        self.current_state.map(StateId::as_str)
    }

    /// 最近一次转换的起因。
    pub fn last_transition_reason(&self) -> TransitionReason {
        self.last_transition_reason
    }

    fn is_stalled(&self, current_id: StateId, ctx: &RunnerContext) -> bool {
        // 已派发的购买不能因慢抓帧被普通停滞重启抹掉；验证阶段有独立硬截止时间。
        if current_id == StateId::VerifyingPurchase && ctx.flow.pending_purchase.is_some() {
            return false;
        }
        if ctx.state_entered_ms == 0 || is_stall_exempt(current_id) {
            return false;
        }
        let timeout = ctx.config.advanced_timing.effective_stall_timeout_ms();
        ctx.now_ms().saturating_sub(ctx.state_entered_ms) >= timeout
    }

    /// 停滞善后：记录失败目标、作废可能已失效的校准点、关掉卡住的弹窗。
    fn handle_stalled_state(&mut self, current_id: StateId, ctx: &mut RunnerContext) {
        if PURCHASE_STALL_STATES.contains(&current_id)
            && let Some(selection) = ctx.selection.take()
        {
            ctx.mark_purchase_attempt_failed(
                selection.detection(),
                &format!("{current_id}_stalled"),
            );
        }
        if REFRESH_STALL_STATES.contains(&current_id) {
            let reason = format!("{current_id}_stalled");
            ctx.record_refresh_failure(&reason);
        }

        match current_id {
            StateId::Purchasing => ctx.actions.invalidate_purchase_point(),
            StateId::ConfirmingPurchase | StateId::CancelingPurchase => {
                ctx.actions.invalidate_purchase_confirm_point();
                if current_id == StateId::ConfirmingPurchase
                    && let Some(image) = &ctx.last_image
                {
                    ctx.actions.cancel_purchase(image);
                }
            }
            StateId::Refreshing => ctx.actions.invalidate_refresh_point(),
            StateId::ConfirmingRefresh => ctx.actions.invalidate_refresh_confirm_point(),
            StateId::Idle
            | StateId::Detecting
            | StateId::Scrolling
            | StateId::WaitingScrollStable
            | StateId::VerifyingPurchase
            | StateId::WaitingRefreshComplete => {}
        }
    }
}
