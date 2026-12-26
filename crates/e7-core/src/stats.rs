use serde::{Deserialize, Serialize};

use crate::item::ItemKind;

/// Accumulated statistics for a single automation run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunStats {
    /// Number of shop refreshes performed.
    pub refreshes: u32,
    /// Total skystones spent on refreshes.
    pub skystones_used: u32,
    /// Mystic medal purchases.
    pub mystic_purchases: u32,
    /// Covenant bookmark purchases.
    pub covenant_purchases: u32,
    #[serde(default)]
    pub friendship_purchases: u32,
    /// Epic gear purchases.
    pub epic_gear_purchases: u32,
    /// Heroic gear purchases.
    pub heroic_gear_purchases: u32,
    /// Artifact purchases.
    pub artifact_purchases: u32,
    /// Mola seed purchases.
    pub mola_seed_purchases: u32,
    /// Timestamp (seconds since epoch) when the session started.
    pub session_start_time: f64,
    /// Total number of OCR / detection calls made.
    pub total_ocr_calls: u32,
    /// Total time spent in OCR / detection (milliseconds).
    pub total_ocr_ms: f64,
    /// Total ticks processed.
    pub total_ticks: u64,
}

impl RunStats {
    /// Create a new `RunStats` with the given start time.
    pub fn new(session_start_time: f64) -> Self {
        Self {
            session_start_time,
            ..Default::default()
        }
    }

    /// Record a shop refresh, adding the skystone cost.
    pub fn record_refresh(&mut self, cost: u32) {
        self.refreshes = self.refreshes.saturating_add(1);
        self.skystones_used = self.skystones_used.saturating_add(cost);
    }

    /// Record a purchase of the given item kind.
    pub fn record_purchase(&mut self, item_kind: ItemKind) {
        let counter = match item_kind {
            ItemKind::MysticMedal => &mut self.mystic_purchases,
            ItemKind::CovenantBookmark => &mut self.covenant_purchases,
            ItemKind::FriendshipBookmark => &mut self.friendship_purchases,
            ItemKind::EpicGear => &mut self.epic_gear_purchases,
            ItemKind::HeroicGear => &mut self.heroic_gear_purchases,
            ItemKind::Artifact => &mut self.artifact_purchases,
            ItemKind::MolaSeed => &mut self.mola_seed_purchases,
        };
        *counter = counter.saturating_add(1);
    }

    // -----------------------------------------------------------------------
    // Computed properties
    // -----------------------------------------------------------------------

    /// Total number of items purchased across all categories.
    pub fn total_purchases(&self) -> u32 {
        [
            self.mystic_purchases,
            self.covenant_purchases,
            self.friendship_purchases,
            self.epic_gear_purchases,
            self.heroic_gear_purchases,
            self.artifact_purchases,
            self.mola_seed_purchases,
        ]
        .into_iter()
        .fold(0, u32::saturating_add)
    }

    /// Estimated gold spent based on known item prices.
    pub fn gold_spent(&self) -> u64 {
        let mystic_gold =
            self.mystic_purchases as u64 * ItemKind::MysticMedal.gold_cost().unwrap_or(0) as u64;
        let covenant_gold = self.covenant_purchases as u64
            * ItemKind::CovenantBookmark.gold_cost().unwrap_or(0) as u64;
        let mola_gold =
            self.mola_seed_purchases as u64 * ItemKind::MolaSeed.gold_cost().unwrap_or(0) as u64;
        mystic_gold + covenant_gold + mola_gold
    }

    /// Ratio of refreshes that resulted in at least one purchase.
    /// Returns 0.0 when no refreshes have been performed.
    pub fn purchase_hit_rate(&self) -> f64 {
        if self.refreshes == 0 {
            return 0.0;
        }
        self.total_purchases() as f64 / self.refreshes as f64
    }

    /// Mystic medal appearance rate per refresh.
    pub fn mystic_hit_rate(&self) -> f64 {
        if self.refreshes == 0 {
            return 0.0;
        }
        self.mystic_purchases as f64 / self.refreshes as f64
    }

    /// Covenant bookmark appearance rate per refresh.
    pub fn covenant_hit_rate(&self) -> f64 {
        if self.refreshes == 0 {
            return 0.0;
        }
        self.covenant_purchases as f64 / self.refreshes as f64
    }

    /// Generate a human-readable Chinese-language summary report.
    pub fn generate_report(&self) -> String {
        let mut lines: Vec<String> = Vec::new();

        lines.push("═══════════════════════════════════════".to_string());
        lines.push("         📊 自动化运行报告".to_string());
        lines.push("═══════════════════════════════════════".to_string());
        lines.push(String::new());

        // -- Refresh stats --
        lines.push("【刷新统计】".to_string());
        lines.push(format!("  刷新次数:       {}", self.refreshes));
        lines.push(format!("  天空石消耗:     {}", self.skystones_used));
        lines.push(String::new());

        // -- Purchase stats --
        lines.push("【购买统计】".to_string());
        lines.push(format!("  神秘奖牌:       {}", self.mystic_purchases));
        lines.push(format!("  圣约书签:       {}", self.covenant_purchases));
        if self.friendship_purchases > 0 {
            lines.push(format!(
                "  友情书签:       {}（不计入金币估算）",
                self.friendship_purchases
            ));
        }
        lines.push(format!("  史诗装备:       {}", self.epic_gear_purchases));
        lines.push(format!("  英雄装备:       {}", self.heroic_gear_purchases));
        lines.push(format!("  工艺品:         {}", self.artifact_purchases));
        lines.push(format!("  摩拉种子:       {}", self.mola_seed_purchases));
        lines.push(format!("  总购买数:       {}", self.total_purchases()));
        lines.push(String::new());

        // -- Economy --
        lines.push("【经济统计】".to_string());
        lines.push(format!("  预计金币消耗:   {}", self.gold_spent()));
        lines.push(String::new());

        // -- Hit rates --
        lines.push("【命中率】".to_string());
        lines.push(format!(
            "  购买命中率:     {:.1}%",
            self.purchase_hit_rate() * 100.0
        ));
        lines.push(format!(
            "  神秘命中率:     {:.1}%",
            self.mystic_hit_rate() * 100.0
        ));
        lines.push(format!(
            "  圣约命中率:     {:.1}%",
            self.covenant_hit_rate() * 100.0
        ));
        lines.push(String::new());

        // -- Performance --
        lines.push("【性能统计】".to_string());
        lines.push(format!("  总tick数:       {}", self.total_ticks));
        lines.push(format!("  OCR调用次数:    {}", self.total_ocr_calls));
        if self.total_ocr_calls > 0 {
            let avg = self.total_ocr_ms / self.total_ocr_calls as f64;
            lines.push(format!("  平均OCR耗时:    {:.1} ms", avg));
        }

        lines.push("═══════════════════════════════════════".to_string());

        lines.join("\n")
    }
}
