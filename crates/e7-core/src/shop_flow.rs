//! 秘密商店工作流的运行态（从 Android 版 `secret_shop` Lua 工作流移植）。
//!
//! 这里只放**业务运行态**，不做识别、不碰设备：
//! - 一次购买/刷新的 pending 意图与确认/验证阶段；
//! - 入口点击、验证轮询的硬上限；
//! - 自然刷新等待与页面轮询的截止时间；
//! - 商品数量与刷新次数预算。
//!
//! 状态机在 `state_machine::states` 里消费这些字段。把运行态单独拆出来，
//! 是为了让「意图」「已验证结果」「输入额度」三者不会混在同一个计数器里——
//! 这正是 Android 版 Lua 工作流最核心的约束。

use crate::config::BotConfig;
use crate::item::ItemKind;
use crate::stats::RunStats;

/// 单类商品默认上限。对应 Lua `ui/tasks/secret_shop.lua` 里的 `maxHoly/maxMystery = 1000`。
pub const DEFAULT_ITEM_CAP: u32 = 1000;
/// 默认刷新上限。Lua 配置范围是 1..1000；未配置时沿用同一上限。
pub const DEFAULT_REFRESH_CAP: u32 = 1000;
/// 连续购买入口失败上限（Lua `skills/purchase.lua`：`attempts>=8` 后退出）。
pub const PURCHASE_ENTRY_LIMIT: u32 = 8;
/// 单次刷新允许的入口点击次数（Lua `input_contract.lua`：`refreshes.entryLimit=2`）。
pub const REFRESH_ENTRY_LIMIT: u32 = 2;
/// 页面观测轮询超时（Lua `scan.poll`：16 × 300ms ≈ 4.8s）。
pub const PAGE_POLL_TIMEOUT_MS: u64 = 5_000;
/// 购买入口点击后等待弹窗的稳定时间。
pub const PURCHASE_SETTLE_MS: u64 = 500;
/// 购买确认后等待结果、并验证物品消失的截止时间。
pub const PURCHASE_VERIFY_MS: u64 = 5_000;
/// 刷新确认后验证新页面的截止时间（Lua `refreshDeadlineMs = now + 12000`）。
pub const REFRESH_VERIFY_MS: u64 = 12_000;
/// 刷新入口第二次点击的最早时间（Lua `refreshEntryRetryAtMs = now + 400`）。
pub const REFRESH_RETRY_MS: u64 = 400;
/// 钻石不足时等待自然刷新的间隔（Lua `natural_waited`：3000ms）。
pub const NATURAL_REFRESH_WAIT_MS: u64 = 3_000;
/// 同一行判定的纵向容差。桌面版没有「行号」概念，用检测框中心 y 近似。
pub const ROW_TOLERANCE_PX: u32 = 48;
/// 扫描轮数上限（Lua `cycles = 1000`）。
pub const MAX_CYCLES: u32 = 1000;

/// 一次已派发、尚未验证完成的购买。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingPurchase {
    pub item_kind: ItemKind,
    /// 入口检测框位置与尺寸；验证与失败去重时用于还原原目标。
    pub entry_x: u32,
    pub entry_y: u32,
    pub entry_width: u32,
    pub entry_height: u32,
    /// 入口购买按钮坐标，用于和 `purchase_attempt_key` 对齐。
    pub buy_x: Option<u32>,
    pub buy_y: Option<u32>,
    /// 是否已经点过确认按钮。确认前消失与确认后消失的含义不同：
    /// 前者可能是弹窗没出现，后者才是「购买成功」的证据。
    pub confirmed: bool,
    /// 是否已记录过本次购买尝试失败，避免 Confirming -> Canceling 重复写工件。
    pub failure_recorded: bool,
}

/// 一次已派发、尚未验证完成的刷新。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PendingRefresh {
    /// 是否已经确认过刷新弹窗。确认后不再允许第二次确认。
    pub confirmed: bool,
}

/// 秘密商店工作流的全部运行态。
#[derive(Debug, Clone)]
pub struct ShopFlow {
    pub pending_purchase: Option<PendingPurchase>,
    pub pending_refresh: Option<PendingRefresh>,

    /// 本轮购买入口连续失败次数。成功购买或刷新完成后清零。
    pub purchase_entry_attempts: u32,
    /// 当前刷新操作的入口点击次数（最多 [`REFRESH_ENTRY_LIMIT`]）。
    pub refresh_entry_attempts: u32,
    /// 本轮已发起的刷新意图总数（Lua `refreshIntents`，按已验证/未验证都计）。
    pub refresh_intents: u32,

    pub purchase_settle_until_ms: u64,
    pub purchase_verify_deadline_ms: u64,
    pub refresh_deadline_ms: u64,
    pub refresh_retry_at_ms: u64,

    pub natural_wait_until_ms: u64,
    pub waiting_natural: bool,

    pub page_poll_deadline_ms: u64,

    /// 商品数量预算（按已验证购买计数）。
    pub max_holy: u32,
    pub max_mystery: u32,
    pub max_friendship: u32,
    /// 刷新次数预算（按已验证刷新计数）。
    pub max_refreshes: u32,
    /// 单轮允许的最大扫描周期数（按刷新预算自动留出购买余量，避免 3000 天空石被 1000 周期提前截断）。
    pub max_cycles: u32,

    /// 已完成的扫描轮数（用于诊断；不直接参与停止判定）。
    pub cycles: u32,
}

impl ShopFlow {
    pub fn new(config: &BotConfig) -> Self {
        let stop = &config.stop_conditions;
        let cost = config.profile.refresh_cost_skystones.max(1);
        let max_refreshes = stop.max_refreshes.unwrap_or_else(|| {
            stop.max_skystones
                .and_then(|stones| stones.checked_div(cost))
                .map_or(DEFAULT_REFRESH_CAP, |allowed| {
                    allowed.max(DEFAULT_REFRESH_CAP)
                })
        });
        let max_cycles = max_refreshes.saturating_mul(2).max(MAX_CYCLES);
        Self {
            pending_purchase: None,
            pending_refresh: None,
            purchase_entry_attempts: 0,
            refresh_entry_attempts: 0,
            refresh_intents: 0,
            purchase_settle_until_ms: 0,
            purchase_verify_deadline_ms: 0,
            refresh_deadline_ms: 0,
            refresh_retry_at_ms: 0,
            natural_wait_until_ms: 0,
            waiting_natural: false,
            page_poll_deadline_ms: 0,
            // Android 版 UI 只暴露刷新次数；圣约/神秘的 1000 上限是内置常量。
            // 这里把「用户显式设置的目标」当作上限，否则沿用 Android 的 1000。
            max_holy: stop
                .covenant_target_purchases
                .unwrap_or(DEFAULT_ITEM_CAP)
                .max(1),
            max_mystery: stop
                .mystic_target_purchases
                .unwrap_or(DEFAULT_ITEM_CAP)
                .max(1),
            max_refreshes,
            max_cycles,
            max_friendship: if config.profile.buy_friendship {
                DEFAULT_ITEM_CAP
            } else {
                0
            },
            cycles: 0,
        }
    }

    /// 清空一次运行的全部运行态；保留预算（预算在构造时由配置决定）。
    pub fn reset_runtime(&mut self) {
        self.pending_purchase = None;
        self.pending_refresh = None;
        self.purchase_entry_attempts = 0;
        self.refresh_entry_attempts = 0;
        self.refresh_intents = 0;
        self.purchase_settle_until_ms = 0;
        self.purchase_verify_deadline_ms = 0;
        self.refresh_deadline_ms = 0;
        self.refresh_retry_at_ms = 0;
        self.natural_wait_until_ms = 0;
        self.waiting_natural = false;
        self.page_poll_deadline_ms = 0;
        self.cycles = 0;
    }

    /// 一次购买验证成功后的收尾。
    pub fn on_purchase_verified(&mut self) {
        self.pending_purchase = None;
        self.purchase_entry_attempts = 0;
        self.purchase_settle_until_ms = 0;
        self.purchase_verify_deadline_ms = 0;
        self.cycles = self.cycles.saturating_add(1);
    }

    /// 是否达到扫描轮数上限。
    pub fn cycle_cap_reached(&self) -> bool {
        self.cycles >= self.max_cycles
    }

    /// 一次刷新验证成功后的收尾。
    pub fn on_refresh_verified(&mut self) {
        self.pending_refresh = None;
        self.refresh_entry_attempts = 0;
        self.refresh_deadline_ms = 0;
        self.refresh_retry_at_ms = 0;
        self.waiting_natural = false;
        self.natural_wait_until_ms = 0;
        self.cycles = self.cycles.saturating_add(1);
    }

    /// 进入「钻石不足，等自然刷新」阶段。
    pub fn begin_natural_wait(&mut self, now_ms: u64) {
        self.pending_refresh = None;
        self.refresh_entry_attempts = 0;
        self.refresh_deadline_ms = 0;
        self.waiting_natural = true;
        self.natural_wait_until_ms = now_ms.saturating_add(NATURAL_REFRESH_WAIT_MS);
    }

    /// 是否还能购买某一类商品。
    pub fn can_buy(&self, kind: ItemKind, stats: &RunStats) -> bool {
        match kind {
            ItemKind::CovenantBookmark => stats.covenant_purchases < self.max_holy,
            ItemKind::MysticMedal => stats.mystic_purchases < self.max_mystery,
            ItemKind::FriendshipBookmark => stats.friendship_purchases < self.max_friendship,
            _ => false,
        }
    }

    pub fn item_caps_reached(&self, stats: &RunStats) -> bool {
        stats.covenant_purchases >= self.max_holy
            && stats.mystic_purchases >= self.max_mystery
            && stats.friendship_purchases >= self.max_friendship
    }

    /// 已验证刷新次数是否已达上限。
    pub fn refresh_cap_reached(&self, stats: &RunStats) -> bool {
        stats.refreshes >= self.max_refreshes
    }

    pub fn purchase_retry_exhausted(&self) -> bool {
        self.purchase_entry_attempts >= PURCHASE_ENTRY_LIMIT
    }

    pub fn refresh_retry_exhausted(&self) -> bool {
        self.refresh_entry_attempts >= REFRESH_ENTRY_LIMIT
    }

    /// 记录一次「画面不健康」的轮询。返回 `true` 表示已超时。
    pub fn poll_page(&mut self, now_ms: u64) -> bool {
        if self.page_poll_deadline_ms == 0 {
            self.page_poll_deadline_ms = now_ms.saturating_add(PAGE_POLL_TIMEOUT_MS);
        }
        now_ms >= self.page_poll_deadline_ms
    }

    /// 画面恢复健康，清掉轮询截止时间。
    pub fn observe_ok(&mut self) {
        self.page_poll_deadline_ms = 0;
    }
}

/// 判断两次检测是否落在同一行（桌面版用 y 近似行号）。
pub fn same_row(a_y: u32, b_y: u32) -> bool {
    a_y.abs_diff(b_y) <= ROW_TOLERANCE_PX
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow() -> ShopFlow {
        ShopFlow::new(&BotConfig::default())
    }

    #[test]
    fn defaults_match_the_android_workflow_caps() {
        let flow = flow();
        assert_eq!(flow.max_holy, DEFAULT_ITEM_CAP);
        assert_eq!(flow.max_mystery, DEFAULT_ITEM_CAP);
        assert_eq!(flow.max_refreshes, DEFAULT_REFRESH_CAP);
    }

    #[test]
    fn explicit_targets_become_caps() {
        let mut config = BotConfig::default();
        config.stop_conditions.covenant_target_purchases = Some(3);
        config.stop_conditions.mystic_target_purchases = Some(4);
        config.stop_conditions.max_refreshes = Some(5);
        let flow = ShopFlow::new(&config);
        assert_eq!(
            (flow.max_holy, flow.max_mystery, flow.max_refreshes),
            (3, 4, 5)
        );
    }

    #[test]
    fn item_caps_are_per_kind() {
        let mut stats = RunStats::default();
        let flow = flow();
        assert!(flow.can_buy(ItemKind::CovenantBookmark, &stats));
        stats.covenant_purchases = flow.max_holy;
        assert!(!flow.can_buy(ItemKind::CovenantBookmark, &stats));
        assert!(flow.can_buy(ItemKind::MysticMedal, &stats));
        assert!(!flow.item_caps_reached(&stats));
        stats.mystic_purchases = flow.max_mystery;
        assert!(flow.item_caps_reached(&stats));
    }

    #[test]
    fn natural_wait_is_three_seconds() {
        let mut flow = flow();
        flow.begin_natural_wait(1_000);
        assert!(flow.waiting_natural);
        assert_eq!(flow.natural_wait_until_ms, 4_000);
    }

    #[test]
    fn page_poll_times_out_after_five_seconds() {
        let mut flow = flow();
        assert!(!flow.poll_page(100));
        assert!(!flow.poll_page(5_000));
        assert!(flow.poll_page(5_100));
        flow.observe_ok();
        assert!(!flow.poll_page(20_000));
    }

    #[test]
    fn row_tolerance_accepts_small_jitter() {
        assert!(same_row(100, 140));
        assert!(!same_row(100, 160));
    }

    #[test]
    fn skystone_budget_is_not_truncated_by_default_caps_or_cycles() {
        let mut config = BotConfig::default();
        config.stop_conditions.max_skystones = Some(3000);
        assert_eq!(config.stop_conditions.refresh_budget(3), 1000);
        let mut flow = ShopFlow::new(&config);
        flow.cycles = 1050;
        assert!(
            !flow.cycle_cap_reached(),
            "3000 天空石（1000 次刷新 + 购买）不能在 1000 周期被提前截断"
        );

        config.stop_conditions.max_skystones = Some(6000);
        assert_eq!(config.stop_conditions.refresh_budget(3), 2000);
        let flow = ShopFlow::new(&config);
        assert_eq!(flow.max_refreshes, 2000);
        assert!(flow.max_cycles >= 4000);
    }
}
