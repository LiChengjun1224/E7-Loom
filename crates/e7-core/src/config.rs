//! 配置模型，与 Python 版 `profile.json` 字段完全兼容。

use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::stats::RunStats;

pub const DEFAULT_STALL_TIMEOUT_MS: u64 = 1200;
pub const MAX_STALL_TIMEOUT_MS: u64 = 2000;
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// 滚动等待的硬下限。低于它的值不可能被遵守（会被 `effective_scroll_min_wait_ms`
/// 抬到这一档），因此它在配置里没有意义。
pub const SCROLL_WAIT_FLOOR_MS: u64 = 500;

/// 旧版本的滚动等待默认值。老配置里存的就是这一对，加载时会被迁移掉。
pub const LEGACY_SCROLL_MIN_WAIT_MS: u64 = 140;
pub const LEGACY_SCROLL_MAX_WAIT_MS: u64 = 900;

pub type Point = (i32, i32);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StopConditions {
    pub mystic_target_purchases: Option<u32>,
    pub covenant_target_purchases: Option<u32>,
    pub max_refreshes: Option<u32>,
    pub max_skystones: Option<u32>,
}

impl StopConditions {
    /// 界面首次启动（无历史配置）时的默认购买目标：神秘 10、圣约 10。
    pub fn recommended_defaults() -> Self {
        Self {
            mystic_target_purchases: Some(10),
            covenant_target_purchases: Some(10),
            max_refreshes: None,
            max_skystones: None,
        }
    }

    pub fn refresh_budget(&self, cost: u32) -> u32 {
        // 异常配置不能把付费刷新视为免费，仍允许购买当前货架的商品。
        if cost == 0 {
            return 0;
        }
        let skystone_cap = self
            .max_skystones
            .and_then(|stones| stones.checked_div(cost));
        match (self.max_refreshes, skystone_cap) {
            (Some(cap), Some(allowed)) => cap.min(allowed),
            (Some(cap), None) => cap,
            (None, Some(allowed)) => allowed,
            (None, None) => crate::shop_flow::DEFAULT_REFRESH_CAP,
        }
    }

    /// 返回停止原因（与 Python 版相同的英文 key）。
    pub fn should_stop(&self, stats: &RunStats) -> Option<&'static str> {
        if self
            .max_refreshes
            .is_some_and(|limit| stats.refreshes >= limit)
        {
            return Some("max_refreshes");
        }
        if self
            .max_skystones
            .is_some_and(|limit| stats.skystones_used >= limit)
        {
            return Some("max_skystones");
        }
        self.purchase_target_reached(stats)
    }

    pub fn purchase_target_reached(&self, stats: &RunStats) -> Option<&'static str> {
        let rules = [
            (
                self.mystic_target_purchases,
                stats.mystic_purchases,
                "mystic_target",
            ),
            (
                self.covenant_target_purchases,
                stats.covenant_purchases,
                "covenant_target",
            ),
        ];
        rules
            .into_iter()
            .find(|(limit, value, _)| limit.is_some_and(|l| *value >= l))
            .map(|(_, _, reason)| reason)
    }

    /// 校验最小值（与 pydantic `ge` 约束一致）。
    pub fn validate(&self) -> Result<(), String> {
        let checks = [
            (self.mystic_target_purchases, 1, "神秘奖牌目标"),
            (self.covenant_target_purchases, 1, "圣约书签目标"),
            (self.max_skystones, 3, "最多消耗天空石"),
        ];
        for (value, min, label) in checks {
            if let Some(v) = value
                && v < min
            {
                return Err(format!("{label} 不能小于 {min}"));
            }
        }
        Ok(())
    }
}

pub fn reason_label(reason: &str) -> &str {
    match reason {
        "max_refreshes" => "已达到最多刷新次数",
        "max_skystones" => "已达到天空石消耗上限",
        "mystic_target" => "已达到神秘奖牌目标",
        "covenant_target" => "已达到圣约书签目标",
        // Android 版工作流移植后新增的停止原因。
        "completed" => "任务完成",
        "caller_refresh_budget" => "已达到刷新预算",
        "caller_time_budget" => "已达到运行时限",
        "caller_cycle_budget" => "已达到扫描轮数上限",
        "purchase_failed" => "购买连续失败，已停止",
        "purchase_verification_timeout" => "购买结果验证超时",
        "purchase_unverified_disappearance" => "购买后无法确认物品消失",
        "refresh_verification_timeout" => "刷新结果验证超时",
        "scroll_verification_timeout" => "滚动后未确认到底",
        "scroll_failed" => "滚动输入失败",
        "dry_run_scroll" => "空跑到达滚动步骤，未发送输入",
        "refresh_click_failed" => "未能点击刷新入口，请检查游戏窗口及按钮位置",
        "confirm_refresh_failed" => "刷新确认输入被拒绝，未重新点击入口",
        "refresh_dialog_unverified" => "刷新弹窗未通过提示语和按钮校验，未点击确认",
        "page_observation_timeout" => "长时间无法识别商店页面",
        "effect_outcome_unknown" => "输入结果未知，已保守停止",
        "unowned_confirmation_denied" => "检测到非本流程触发的确认框",
        "shop_screen_not_found" => "未识别到秘密商店画面",
        other => other,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedTiming {
    pub purchase_retry_limit: u32,
    pub refresh_retry_limit: u32,
    pub dialog_wait_ticks: u32,
    pub refresh_list_min_wait_ms: u64,
    pub refresh_list_poll_ms: u64,
    pub refresh_list_max_wait_ms: u64,
    pub scroll_stable_min_wait_ms: u64,
    pub scroll_stable_max_wait_ms: u64,
    pub state_stall_timeout_ms: u64,
    pub post_refresh_confirm_wait_ms: u64,
    /// 单次运行的总时限（毫秒）。0 表示不限制。
    ///
    /// Android 版 Lua 工作流的 `maxDurationMs` 默认是 1800000（30 分钟）。
    /// 这里沿用同一默认值，防止无人值守时无限刷下去。
    pub max_duration_ms: u64,
    pub purchase_price_check_enabled: bool,
    pub low_power_mode: bool,
    /// 点击按住时长（毫秒）。
    ///
    /// Android 版 `runtime/input.lua` 是 `random(100,155)`：
    /// `touchDown → sleep(hold) → touchUp`。PC 上 `PostMessage` 的
    /// down/up 是连续投递的，按住时长对部分游戏有影响（太短会被当成抖动）。
    /// 0 表示不等待（等价于旧行为）。
    pub tap_hold_ms: u32,
    /// 点击抖动半径（**设计像素**，1280x720 坐标系；0 = 关闭）。
    ///
    /// Android 版是 `random(-5,5)` 再乘缩放。桌面 UI 的按钮通常比移动端小，
    /// 抖动会降低命中率，因此默认关闭；需要时再自己开。
    pub tap_jitter_px: u32,
}

impl Default for AdvancedTiming {
    fn default() -> Self {
        Self {
            purchase_retry_limit: 3,
            refresh_retry_limit: 3,
            dialog_wait_ticks: 2,
            refresh_list_min_wait_ms: 500,
            refresh_list_poll_ms: 80,
            refresh_list_max_wait_ms: 1500,
            // 商品列表滚动后要等**滑入动画**走完再截图。
            //
            // 原实现（Solunium）用 `sliding_time = max(0.7 + screenshot_sleep, 1)`，
            // 即至少 1 秒；我们原来只有 140ms，比动画短一个数量级——
            // 那会在列表还在滑动时截图，把「滑到一半」的画面当成新列表，
            // 于是同一件商品被判成新目标、重复点击。
            scroll_stable_min_wait_ms: 1000,
            scroll_stable_max_wait_ms: 1400,
            state_stall_timeout_ms: DEFAULT_STALL_TIMEOUT_MS,
            post_refresh_confirm_wait_ms: 1000,
            max_duration_ms: 1_800_000,
            purchase_price_check_enabled: true,
            low_power_mode: false,
            // Android 版实测是 100..155ms；120 落在区间内，也够 PC 端 UI 反应。
            tap_hold_ms: 120,
            // 桌面按钮比移动端小，抖动默认关闭。
            tap_jitter_px: 0,
        }
    }
}

impl AdvancedTiming {
    /// 实际使用的按住时长。上限 300ms——再长会拖慢整轮节奏。
    pub fn effective_tap_hold_ms(&self) -> u32 {
        self.tap_hold_ms.min(300)
    }

    /// 实际使用的抖动半径（设计像素）。上限 20——超过就变成"乱点"。
    pub fn effective_tap_jitter_px(&self) -> u32 {
        self.tap_jitter_px.min(20)
    }
    pub fn effective_stall_timeout_ms(&self) -> u64 {
        self.state_stall_timeout_ms.clamp(500, MAX_STALL_TIMEOUT_MS)
    }

    /// 滚动等待的下限。至少 `SCROLL_WAIT_FLOOR_MS`——低于这个值必然抢在动画前面。
    pub fn effective_scroll_min_wait_ms(&self) -> u64 {
        self.scroll_stable_min_wait_ms.max(SCROLL_WAIT_FLOOR_MS)
    }

    /// 滚动等待的上限，且不得小于下限。
    pub fn effective_scroll_max_wait_ms(&self) -> u64 {
        self.scroll_stable_max_wait_ms
            .max(self.effective_scroll_min_wait_ms())
    }

    /// 把「旧默认值」升级成新默认值。
    ///
    /// 老配置（含 Python 版写出的 `profile.json`）里存的是 `140/900`，
    /// 那是**旧默认**而不是用户的选择——它比滑入动画短一个数量级。
    /// 只有精确等于旧默认对时才改写，用户手工调过的值一律保留。
    pub fn migrate_legacy_scroll_wait(&mut self) -> bool {
        if self.scroll_stable_min_wait_ms == LEGACY_SCROLL_MIN_WAIT_MS
            && self.scroll_stable_max_wait_ms == LEGACY_SCROLL_MAX_WAIT_MS
        {
            let defaults = Self::default();
            self.scroll_stable_min_wait_ms = defaults.scroll_stable_min_wait_ms;
            self.scroll_stable_max_wait_ms = defaults.scroll_stable_max_wait_ms;
            return true;
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShopProfile {
    pub buy_friendship: bool,
    pub confidence_threshold: f64,
    pub refresh_cost_skystones: u32,
    pub optimization_strategy: String,
    pub detection_strategy: String,
}

impl Default for ShopProfile {
    fn default() -> Self {
        Self {
            confidence_threshold: 0.80,
            buy_friendship: false,
            refresh_cost_skystones: 3,
            optimization_strategy: "hybrid".into(),
            detection_strategy: "multi".into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSelection {
    #[serde(default)]
    pub foreground_input: bool,
    pub handle: Option<u64>,
    pub title: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalibrationConfig {
    pub version: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub buy_point: Option<Point>,
    pub refresh_point: Option<Point>,
    pub refresh_confirm_point: Option<Point>,
    pub purchase_confirm_point: Option<Point>,
    pub scroll_start: Option<Point>,
    pub scroll_end: Option<Point>,
    pub refresh_point_trusted: bool,
    pub refresh_confirm_point_trusted: bool,
    pub purchase_confirm_point_trusted: bool,
    pub confirm_point_trusted: bool,
}

impl CalibrationConfig {
    /// 将校准坐标按当前窗口尺寸等比缩放。
    pub fn scale_point(&self, point: Option<Point>, width: u32, height: u32) -> Option<Point> {
        let (x, y) = point?;
        if self.source_width == 0 || self.source_height == 0 {
            return Some((x, y));
        }
        let sx = width as f64 / self.source_width as f64;
        let sy = height as f64 / self.source_height as f64;
        Some((
            (x as f64 * sx).round() as i32,
            (y as f64 * sy).round() as i32,
        ))
    }

    /// 是否填写过任何坐标。全空表示用户没做过校准——**这是合法状态**，
    /// 此时动作坐标全部由「实时识别 → 比例兜底」决定。
    pub fn is_empty(&self) -> bool {
        [
            self.refresh_point,
            self.refresh_confirm_point,
            self.purchase_confirm_point,
            self.scroll_start,
            self.scroll_end,
        ]
        .iter()
        .all(|point| crate::layout::normalize(*point).is_none())
    }

    /// 已填写的坐标项数，用于自检输出。
    pub fn filled_count(&self) -> usize {
        [
            self.refresh_point,
            self.refresh_confirm_point,
            self.purchase_confirm_point,
            self.scroll_start,
            self.scroll_end,
        ]
        .iter()
        .filter(|point| crate::layout::normalize(**point).is_some())
        .count()
    }
}

/// 动作坐标的定位策略。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutConfig {
    /// 客户区与游戏画面的映射方式：`auto`（默认，按截图推断黑边）、
    /// `stretch`（铺满）或 `letterbox`（16:9 内接）。
    pub aspect_mode: String,
    /// 是否允许在识别不到时用出厂比例锚点兜底。
    ///
    /// 关掉它就回到旧行为：坐标只认用户校准值，缺一项就拒绝启动。
    pub allow_ratio_fallback: bool,
    /// 是否允许把运行期实测到的按钮位置缓存成本轮的比例锚点。
    pub learn_from_detection: bool,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            aspect_mode: "auto".into(),
            allow_ratio_fallback: true,
            learn_from_detection: true,
        }
    }
}

impl LayoutConfig {
    pub fn aspect(&self) -> crate::layout::AspectMode {
        crate::layout::AspectMode::parse(&self.aspect_mode)
    }
}

/// 画面采集方式。两种方式**共存**，由 `backend` 字段选择：
///
/// - `screen_share`（默认）：Windows 图形捕获（Graphics Capture）屏幕共享会话。
///   由 DWM 持续推送窗口帧，用户在其他窗口操作（本窗口被遮挡/非前台）时照常拿到
///   本窗口画面，且不抢前台、不动鼠标。
/// - `print_window`：原有截图方式（`PrintWindow`，失败时在前台窗口上回退屏幕
///   `BitBlt`）。老 Windows / 屏幕共享不支持的目标窗口上仍可继续用。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureConfig {
    pub backend: String,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            backend: "screen_share".into(),
        }
    }
}

impl CaptureConfig {
    /// 是否使用原截图方式（`print_window`）。任何非该值都按新默认（屏幕共享）处理，
    /// 与加载时的归一化一致：拼写错误不会把采集方式静默改回旧路径。
    pub fn is_print_window(&self) -> bool {
        self.backend == "print_window"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MainWindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BotConfig {
    pub schema_version: u32,
    pub stop_conditions: StopConditions,
    pub profile: ShopProfile,
    pub window: WindowSelection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_window: Option<MainWindowGeometry>,
    pub calibration: CalibrationConfig,
    pub layout: LayoutConfig,
    pub capture: CaptureConfig,
    pub advanced_timing: AdvancedTiming,
    pub fake_mode: bool,
    pub ui_theme: String,
    pub enable_performance_monitor: bool,
    pub enable_failure_recorder: bool,
    /// 失败工件磁盘配额：保留最近 N 张截图（及其同名 .json），超限时删除最旧。
    /// 0 表示不限制。防止长期挂机把磁盘写满。
    pub failure_max_artifacts: usize,
    pub enable_adaptive_detection: bool,
}

impl Default for BotConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            stop_conditions: StopConditions::default(),
            profile: ShopProfile::default(),
            window: WindowSelection::default(),
            main_window: None,
            calibration: CalibrationConfig::default(),
            layout: LayoutConfig::default(),
            capture: CaptureConfig::default(),
            advanced_timing: AdvancedTiming::default(),
            fake_mode: false,
            ui_theme: "light".into(),
            enable_performance_monitor: false,
            enable_failure_recorder: true,
            // 默认保留最近 200 张失败截图——足够排障又不会无限增长。
            failure_max_artifacts: 200,
            enable_adaptive_detection: true,
        }
    }
}

pub fn load_profile(path: impl AsRef<Path>) -> Result<BotConfig, String> {
    let path = path.as_ref();
    match try_load(path) {
        Ok(config) => Ok(config),
        Err(primary) => {
            let backup = path.with_extension("json.bak");
            match try_load(&backup) {
                Ok(config) => {
                    log::warn!(
                        "[配置] 主配置不可用（{primary}），已回退到备份 {}",
                        backup.display()
                    );
                    Ok(config)
                }
                Err(backup_error) => Err(format!(
                    "配置文件加载失败: {primary}；备份同样失败: {backup_error}"
                )),
            }
        }
    }
}

/// 读取 + 解析 + 校验整套流程。主文件与备份共用同一条路径：
/// 只在 read_to_string 失败时回退的话，「能读到但内容损坏」时备份永远用不上，
/// 用户的停止条件/校准值会被默认值静默覆盖。
fn try_load(path: &Path) -> Result<BotConfig, String> {
    let data =
        std::fs::read_to_string(path).map_err(|e| format!("无法读取 {}: {e}", path.display()))?;
    parse_profile(&data)
}

fn parse_profile(data: &str) -> Result<BotConfig, String> {
    let mut value: serde_json::Value =
        serde_json::from_str(data).map_err(|e| format!("配置文件解析失败: {e}"))?;
    let Some(obj) = value.as_object_mut() else {
        return Err("配置文件解析失败: 根节点必须是 JSON 对象".into());
    };
    let version = match obj.get("schema_version") {
        None => 0u64,
        Some(v) => v
            .as_u64()
            .ok_or_else(|| "配置文件解析失败: schema_version 必须是非负整数".to_string())?,
    };
    if version > u64::from(CURRENT_SCHEMA_VERSION) {
        return Err(format!(
            "配置 schema 版本 {version} 高于程序支持的版本 {CURRENT_SCHEMA_VERSION}，请升级程序"
        ));
    }
    obj.insert(
        "schema_version".into(),
        serde_json::json!(CURRENT_SCHEMA_VERSION),
    );
    let mut config: BotConfig =
        serde_json::from_value(value).map_err(|e| format!("配置字段解析失败: {e}"))?;
    config.advanced_timing.state_stall_timeout_ms = config
        .advanced_timing
        .state_stall_timeout_ms
        .min(MAX_STALL_TIMEOUT_MS);
    if config.ui_theme != "dark" {
        config.ui_theme = "light".into();
    }
    // 未知的映射方式一律回落到默认（按截图推断），不因为一个拼写错误就改变坐标含义。
    config.layout.aspect_mode = config.layout.aspect().as_str().to_string();
    // 采集方式只有两个合法值；拼错/旧配置缺段都回落到新默认（屏幕共享），
    // 只有显式写 `print_window` 才保留原截图方式。
    if config.capture.backend != "print_window" {
        config.capture.backend = "screen_share".into();
    }
    // 老配置里存的 `140/900` 是旧默认值，不是用户的选择，迁移到新默认。
    if config.advanced_timing.migrate_legacy_scroll_wait() {
        log::info!(
            "[配置] 滚动等待 {LEGACY_SCROLL_MIN_WAIT_MS}/{LEGACY_SCROLL_MAX_WAIT_MS}ms 是旧默认值，\
             已升级为 {}/{}ms（等待滑入动画）",
            config.advanced_timing.scroll_stable_min_wait_ms,
            config.advanced_timing.scroll_stable_max_wait_ms
        );
    }
    config
        .stop_conditions
        .validate()
        .map_err(|e| format!("配置校验失败: {e}"))?;
    if !(0.0..=1.0).contains(&config.profile.confidence_threshold) {
        return Err("配置校验失败: 置信度阈值必须在 0 到 1 之间".into());
    }
    Ok(config)
}

pub fn save_profile(path: impl AsRef<Path>, config: &BotConfig) -> Result<(), String> {
    use crate::storage::{lock_writer, read_optional, replace};
    let path = path.as_ref();
    let mut json =
        serde_json::to_string_pretty(config).map_err(|e| format!("序列化配置失败: {e}"))?;
    json.push('\n');
    // 先确保写出的文件仍可由本版本读取，不让 NaN 等值在序列化后静默变成 null。
    parse_profile(&json)?;
    let _guard = lock_writer(&path.with_added_extension("lock"))
        .map_err(|e| format!("无法锁定配置: {e}"))?;
    let backup = path.with_extension("json.bak");
    if let Some(old) = read_optional(path).map_err(|e| format!("读取旧配置失败: {e}"))? {
        let primary = std::str::from_utf8(&old)
            .map_err(|e| e.to_string())
            .and_then(parse_profile);
        if primary.is_ok() {
            replace(&backup, &old).map_err(|e| format!("备份旧配置失败: {e}"))?;
        } else {
            // 不把高版本配置或唯一可恢复的损坏原件覆盖掉。
            if serde_json::from_slice::<serde_json::Value>(&old)
                .ok()
                .and_then(|value| value["schema_version"].as_u64())
                .is_some_and(|v| v > u64::from(CURRENT_SCHEMA_VERSION))
                || try_load(&backup).is_err()
            {
                primary?;
            }
        }
    }
    replace(path, json.as_bytes()).map_err(|e| format!("替换配置文件失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_never_promotes_corruption_or_downgrades_future_versions() {
        let dir = crate::testing::temp_root().join(format!("cfg-recovery-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("profile.json");
        let backup = path.with_extension("json.bak");
        let mut config = BotConfig::default();
        save_profile(&path, &config).unwrap();
        let original = std::fs::read(&path).unwrap();
        assert_eq!(
            original,
            format!("{}\n", serde_json::to_string_pretty(&config).unwrap()).as_bytes()
        );
        config.ui_theme = "dark".into();
        save_profile(&path, &config).unwrap();
        assert_eq!(std::fs::read(&backup).unwrap(), original);
        std::fs::write(&path, b"{").unwrap();
        save_profile(&path, &config).unwrap();
        assert_eq!(std::fs::read(&backup).unwrap(), original);
        assert_eq!(try_load(&path).unwrap().ui_theme, "dark");
        let future = br#"{"schema_version":4294967296}"#;
        std::fs::write(&path, future).unwrap();
        assert!(save_profile(&path, &config).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), future);
        assert_eq!(std::fs::read(&backup).unwrap(), original);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn corrupted_profile_falls_back_to_backup() {
        let path = crate::testing::temp_root().join("e7_core_backup_test.json");
        let backup = path.with_extension("json.bak");
        std::fs::write(&path, "{ this is not json").unwrap();
        std::fs::write(
            &backup,
            r#"{"stop_conditions": {"max_refreshes": 7}, "ui_theme": "dark"}"#,
        )
        .unwrap();
        let cfg = load_profile(&path).expect("损坏的主配置应回退到备份");
        assert_eq!(cfg.stop_conditions.max_refreshes, Some(7));
        assert_eq!(cfg.ui_theme, "dark");
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&backup).ok();
    }

    #[test]
    fn non_object_json_falls_back_to_backup_instead_of_resetting() {
        let path = crate::testing::temp_root().join("e7_core_non_object_test.json");
        let backup = path.with_extension("json.bak");
        std::fs::write(&path, "null").unwrap();
        std::fs::write(
            &backup,
            r#"{"stop_conditions": {"max_refreshes": 11}, "ui_theme": "dark"}"#,
        )
        .unwrap();
        let cfg = load_profile(&path).expect("根节点非对象时应回退到备份");
        assert_eq!(cfg.stop_conditions.max_refreshes, Some(11));
        assert_eq!(cfg.ui_theme, "dark");
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&backup).ok();
    }

    #[test]
    fn schema_version_does_not_truncate_large_u64() {
        let path = crate::testing::temp_root().join("e7_core_schema_u64_test.json");
        let _ = std::fs::remove_file(path.with_extension("json.bak"));
        std::fs::write(&path, r#"{"schema_version": 4294967296}"#).unwrap();
        assert!(load_profile(&path).is_err());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn reads_python_profile_format() {
        let json = r#"{
            "stop_conditions": {"max_refreshes": 5, "mystic_target_purchases": null},
            "profile": {"confidence_threshold": 0.85},
            "calibration": {"version": 3, "refresh_point": [100, 200]},
            "advanced_timing": {"state_stall_timeout_ms": 9000},
            "ui_theme": "dark"
        }"#;
        let path = crate::testing::temp_root().join("e7_core_cfg_test.json");
        std::fs::write(&path, json).unwrap();
        let cfg = load_profile(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(cfg.stop_conditions.max_refreshes, Some(5));
        assert_eq!(cfg.calibration.refresh_point, Some((100, 200)));
        assert_eq!(
            cfg.advanced_timing.state_stall_timeout_ms,
            MAX_STALL_TIMEOUT_MS
        );
        assert_eq!(cfg.profile.refresh_cost_skystones, 3);
        assert_eq!(cfg.ui_theme, "dark");
    }

    #[test]
    fn stop_condition_order_matches_python() {
        let stop = StopConditions {
            max_refreshes: Some(1),
            max_skystones: Some(3),
            ..Default::default()
        };
        let stats = RunStats {
            refreshes: 1,
            skystones_used: 3,
            ..Default::default()
        };
        assert_eq!(stop.should_stop(&stats), Some("max_refreshes"));
    }

    /// 老配置（Python 版或本工具的旧版本）里没有 `layout` 段，
    /// 加载后必须拿到「铺满 + 允许比例兜底」的默认行为。
    #[test]
    fn legacy_profile_without_layout_section_gets_ratio_fallback() {
        let json = r#"{
            "calibration": {"version": 3, "refresh_point": [489, 1557],
                            "source_width": 2880, "source_height": 1704}
        }"#;
        let path = crate::testing::temp_root().join("e7_core_legacy_layout_test.json");
        std::fs::write(&path, json).unwrap();
        let cfg = load_profile(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(cfg.layout.aspect(), crate::layout::AspectMode::Auto);
        assert!(cfg.layout.allow_ratio_fallback);
        assert!(cfg.layout.learn_from_detection);
        // 有校准值也不影响兜底链路的可用性。
        assert_eq!(cfg.calibration.filled_count(), 1);
        assert!(!cfg.calibration.is_empty());
    }

    /// 全空的校准是**合法状态**：这正是不需要预设坐标的场景。
    #[test]
    fn empty_calibration_is_legal_and_reports_zero_filled() {
        let calibration = CalibrationConfig::default();
        assert!(calibration.is_empty());
        assert_eq!(calibration.filled_count(), 0);
        // (0,0) 是配置缺省的序列化形式，等同于「没填」。
        let placeholder = CalibrationConfig {
            refresh_point: Some((0, 0)),
            scroll_start: Some((0, 0)),
            ..Default::default()
        };
        assert!(placeholder.is_empty());
        assert_eq!(placeholder.filled_count(), 0);
    }

    #[test]
    fn unknown_aspect_mode_falls_back_to_auto_on_load() {
        let json = r#"{"layout": {"aspect_mode": "AUTO"}}"#;
        let path = crate::testing::temp_root().join("e7_core_aspect_fallback_test.json");
        std::fs::write(&path, json).unwrap();
        let cfg = load_profile(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(cfg.layout.aspect_mode, "auto");
        assert_eq!(cfg.layout.aspect(), crate::layout::AspectMode::Auto);
    }

    /// 采集方式共存：旧配置无 `capture` 段时默认屏幕共享，显式 `print_window` 保留，
    /// 拼错的值回落到屏幕共享（不能静默改回旧路径）。
    #[test]
    fn capture_backend_defaults_to_screen_share_and_keeps_print_window() {
        let legacy: BotConfig = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(legacy.capture.backend, "screen_share");

        let path = crate::testing::temp_root().join("e7_core_capture_test.json");
        std::fs::write(&path, r#"{"capture": {"backend": "print_window"}}"#).unwrap();
        let cfg = load_profile(&path).unwrap();
        assert!(cfg.capture.is_print_window());
        std::fs::remove_file(&path).ok();

        std::fs::write(&path, r#"{"capture": {"backend": "scren_share"}}"#).unwrap();
        let cfg = load_profile(&path).unwrap();
        assert_eq!(cfg.capture.backend, "screen_share");
        assert!(!cfg.capture.is_print_window());
        std::fs::remove_file(&path).ok();
    }

    /// 点击手感：按住时长有上下限，抖动默认关闭。
    #[test]
    fn tap_hold_and_jitter_have_sane_limits() {
        let timing = AdvancedTiming::default();
        assert_eq!(timing.effective_tap_hold_ms(), 120);
        assert_eq!(timing.effective_tap_jitter_px(), 0, "抖动默认必须关闭");

        let extreme = AdvancedTiming {
            tap_hold_ms: 5_000,
            tap_jitter_px: 500,
            ..Default::default()
        };
        assert_eq!(extreme.effective_tap_hold_ms(), 300);
        assert_eq!(extreme.effective_tap_jitter_px(), 20);
    }

    /// 滚动最小等待必须够长（等滑入动画），且不能被配成比动画还短。
    #[test]
    fn scroll_wait_defaults_cover_the_slide_animation() {
        let timing = AdvancedTiming::default();
        assert_eq!(timing.scroll_stable_min_wait_ms, 1000);
        assert!(timing.effective_scroll_min_wait_ms() >= SCROLL_WAIT_FLOOR_MS);
        assert!(timing.effective_scroll_max_wait_ms() >= timing.effective_scroll_min_wait_ms());

        // 就算有人把它改小，生效值仍被下限托住。
        let too_fast = AdvancedTiming {
            scroll_stable_min_wait_ms: 10,
            scroll_stable_max_wait_ms: 20,
            ..Default::default()
        };
        assert_eq!(
            too_fast.effective_scroll_min_wait_ms(),
            SCROLL_WAIT_FLOOR_MS
        );
        assert_eq!(
            too_fast.effective_scroll_max_wait_ms(),
            SCROLL_WAIT_FLOOR_MS
        );
    }

    /// 老配置里的 `140/900` 是**旧默认值**，必须迁移成新默认——
    /// 否则现有用户的 profile.json 会静默压掉「等滑入动画」这个修复。
    #[test]
    fn legacy_scroll_wait_default_is_migrated_on_load() {
        let json = r#"{"advanced_timing": {"scroll_stable_min_wait_ms": 140,
                                          "scroll_stable_max_wait_ms": 900}}"#;
        let path = crate::testing::temp_root().join("e7_core_scroll_migrate_test.json");
        std::fs::write(&path, json).unwrap();
        let cfg = load_profile(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(cfg.advanced_timing.scroll_stable_min_wait_ms, 1000);
        assert_eq!(cfg.advanced_timing.scroll_stable_max_wait_ms, 1400);
    }

    /// 但**用户手工调过**的值不能被迁移覆盖。
    #[test]
    fn user_tuned_scroll_wait_is_preserved() {
        let json = r#"{"advanced_timing": {"scroll_stable_min_wait_ms": 800,
                                          "scroll_stable_max_wait_ms": 1200}}"#;
        let path = crate::testing::temp_root().join("e7_core_scroll_preserve_test.json");
        std::fs::write(&path, json).unwrap();
        let cfg = load_profile(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(cfg.advanced_timing.scroll_stable_min_wait_ms, 800);
        assert_eq!(cfg.advanced_timing.scroll_stable_max_wait_ms, 1200);
    }

    /// 只改了一个值的配置也不迁移（那说明用户确实动过）。
    #[test]
    fn partially_tuned_scroll_wait_is_not_migrated() {
        let mut timing = AdvancedTiming {
            scroll_stable_min_wait_ms: LEGACY_SCROLL_MIN_WAIT_MS,
            scroll_stable_max_wait_ms: 1200,
            ..Default::default()
        };
        assert!(!timing.migrate_legacy_scroll_wait());
        assert_eq!(timing.scroll_stable_min_wait_ms, LEGACY_SCROLL_MIN_WAIT_MS);
    }

    /// 新的默认滚动等待会逼近甚至超过停滞超时，因此 `waiting_scroll_stable`
    /// 必须豁免停滞检测——否则用户把 `state_stall_timeout_ms` 调低（合法下限 500ms）
    /// 之后，每轮滚动都会被当成卡死并触发一次重启。
    #[test]
    fn scroll_wait_state_is_exempt_from_stall_detection() {
        let timing = AdvancedTiming::default();
        let floor_stall = AdvancedTiming {
            state_stall_timeout_ms: 500,
            ..Default::default()
        };
        assert!(
            timing.effective_scroll_min_wait_ms() > floor_stall.effective_stall_timeout_ms(),
            "最小等待与停滞超时的下限已出现重叠，这条豁免必须保留"
        );
        assert!(
            crate::state_machine::STALL_EXEMPT_STATES
                .contains(&crate::state_machine::StateId::WaitingScrollStable),
            "waiting_scroll_stable 必须在停滞豁免名单里，否则等待动画会被误判成卡死"
        );
    }
}
