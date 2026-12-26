mod epic_style;
mod main_window;
mod overlay_dock;

use e7_core::config::BotConfig;

// 主窗口与原生悬浮窗共享同一节奏，按经过时间采样。
const SLIDE_MS: u64 = 180;
const SWITCH_MS: f32 = 160.;

fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

pub fn run(config: BotConfig, open_overlay: bool, restart: Option<&str>) -> Result<(), String> {
    main_window::run(config, open_overlay, restart)
}
