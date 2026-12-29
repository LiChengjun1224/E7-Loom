use std::path::PathBuf;

use e7_core::config::BotConfig;

pub fn gear_file() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(args.next()?);
    let extension = path.extension()?;
    (args.next().is_none()
        && ["txt", "json"]
            .iter()
            .any(|ext| extension.eq_ignore_ascii_case(ext))
        && path.is_file())
    .then_some(path)
}

/// 默认配置文件路径（优先读取 `E7_LOOM_PROFILE`，兼容旧环境变量 `E7_SHOP_BOT_PROFILE` 与 `.e7-shop-bot` 目录）
pub fn default_profile_path() -> PathBuf {
    for key in ["E7_LOOM_PROFILE", "E7_SHOP_BOT_PROFILE"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
    }
    dirs_or_home().join(".e7-shop-bot").join("profile.json")
}

fn dirs_or_home() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(profile) = std::env::var("USERPROFILE") {
            return PathBuf::from(profile);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home);
    }
    PathBuf::from(".")
}

/// 界面首次启动（无历史配置）时使用的默认配置：购买目标默认神秘 10、圣约 10。
pub fn default_shop_config() -> BotConfig {
    BotConfig {
        stop_conditions: e7_core::config::StopConditions::recommended_defaults(),
        ..BotConfig::default()
    }
}

/// 加载配置
pub fn load_config() -> BotConfig {
    let path = default_profile_path();
    if path.exists() || path.with_extension("json.bak").exists() {
        match e7_core::config::load_profile(&path) {
            Ok(config) => return config,
            Err(e) => {
                log::warn!("配置文件加载失败，使用默认配置: {e}");
            }
        }
    }
    default_shop_config()
}

pub const REOPEN_GUI: &str = "--reopen-gui";

/// 重启只恢复界面参数，不进入命令行自动化入口。
pub fn launch_gui(open_overlay: bool, restart: Option<&str>) -> Result<(), String> {
    crate::ui::run(load_config(), open_overlay, restart)
}
