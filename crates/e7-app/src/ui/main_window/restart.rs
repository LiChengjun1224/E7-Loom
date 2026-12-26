//! 仅由用户明确点击后请求 Windows 授权。只传回界面选项，不传运行命令、路径或出售授权。
use super::*;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    handle: u64,
    pid: u32,
    class_name: String,
    client: e7_vision::windows::ClientKind,
    mystic_target: String,
    covenant_target: String,
    max_refreshes: String,
    max_skystones: String,
    refresh_cost: u32,
    max_duration_ms: u64,
    friendship: bool,
    foreground: bool,
    forge_mode: bool,
    forge: [bool; 4],
    sell_threshold: String,
    pub(super) overlay: bool,
}

impl Settings {
    fn from_app(app: &ShopBotApp) -> Option<Self> {
        let window = app
            .windows
            .iter()
            .find(|w| Some(w.handle) == app.selected_window)?;
        Some(Self {
            handle: window.handle,
            pid: window.pid,
            class_name: window.class_name.clone(),
            client: window.client,
            // 保留界面原值，例如选「仅本页」时暂时停用的天空石上限。
            mystic_target: app.mystic_target.clone(),
            covenant_target: app.covenant_target.clone(),
            max_refreshes: app.max_refreshes.clone(),
            max_skystones: app.max_skystones.clone(),
            refresh_cost: app.config.profile.refresh_cost_skystones,
            max_duration_ms: app.config.advanced_timing.max_duration_ms,
            friendship: app.config.profile.buy_friendship,
            foreground: app.config.window.foreground_input,
            forge_mode: app.forge_mode,
            forge: [
                app.forge.upgrade,
                app.forge.fever,
                app.forge.challenge,
                app.forge.claim,
            ],
            sell_threshold: app.sell_threshold.clone(),
            overlay: app.overlay_window.is_some(),
        })
    }

    pub(super) fn parse(value: &str) -> Result<Self, String> {
        let bytes: Vec<u8> = serde_json::from_str(value).map_err(|_| "重启参数无效")?;
        let settings: Self = serde_json::from_slice(&bytes).map_err(|_| "重启设置无效")?;
        if settings.refresh_cost == 0 {
            return Err("刷新单价无效".into());
        }
        Ok(settings)
    }

    pub(super) fn restore(&self, app: &mut ShopBotApp) {
        app.config.fake_mode = false;
        app.fake_mode = false;
        app.config.profile.buy_friendship = self.friendship;
        app.config.window.foreground_input = self.foreground;
        app.config.profile.refresh_cost_skystones = self.refresh_cost;
        app.config.advanced_timing.max_duration_ms = self.max_duration_ms;
        app.mystic_target.clone_from(&self.mystic_target);
        app.covenant_target.clone_from(&self.covenant_target);
        app.max_refreshes.clone_from(&self.max_refreshes);
        app.max_skystones.clone_from(&self.max_skystones);
        app.sell_threshold.clone_from(&self.sell_threshold);
        app.forge_mode = self.forge_mode;
        let [upgrade, fever, challenge, claim] = self.forge;
        app.forge = Options {
            upgrade,
            fever,
            challenge,
            claim,
            sell: None,
        };
        let matched = app.windows.iter().any(|w| {
            w.handle == self.handle
                && w.pid == self.pid
                && w.class_name == self.class_name
                && w.client == self.client
        });
        app.bind_window(matched.then_some(self.handle));
        app.require_selection = !matched;
        app.push_log(if matched {
            "已恢复任务设置，请核对后手动开始".into()
        } else {
            "原窗口已失效，请重新选择游戏窗口".into()
        });
    }
}

impl ShopBotApp {
    pub(super) fn can_restart_elevated(&self) -> bool {
        self.needs_elevation()
            && !self.is_running
            && !self.preview_busy
            && !self.export_busy
            && !self.fitting.busy_for_restart()
            && self.validation_error().is_none()
    }

    pub(super) fn restart_elevated(&mut self) -> Task<Message> {
        if !self.can_restart_elevated() {
            return Task::none();
        }
        let Some(id) = self.main_window else {
            return Task::none();
        };
        self.refresh_windows();
        if !self.needs_elevation() {
            self.push_log("游戏窗口或权限已变化，请重新确认".into());
            return Task::none();
        }
        let Some(settings) = Settings::from_app(self) else {
            return Task::none();
        };
        match launch(&settings) {
            Ok(()) => self.update(Message::WindowCloseRequested(id)),
            Err(message) => {
                self.push_log(message);
                Task::none()
            }
        }
    }
}

#[cfg(any(windows, test))]
fn launch_parameters(settings: &Settings) -> Result<String, String> {
    // 用无空格的字节数组传递界面值，避免输入框中的引号或反斜杠变成命令行参数。
    let bytes = serde_json::to_vec(settings).map_err(|err| err.to_string())?;
    let value = serde_json::to_string(&bytes).map_err(|err| err.to_string())?;
    Settings::parse(&value)?;
    if value.len() > 16_384 {
        return Err("重启参数过长，请检查输入框".into());
    }
    Ok(format!("{} {value}", crate::app::REOPEN_GUI))
}

#[cfg(windows)]
fn launch(settings: &Settings) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let path = std::env::current_exe().map_err(|err| format!("读取助手路径失败（{err}）"))?;
    let exe: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let params: Vec<_> = launch_parameters(settings)?
        .encode_utf16()
        .chain([0])
        .collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            windows_sys::w!("runas"),
            exe.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    match result {
        33.. => Ok(()),
        5 => Err("未获得管理员授权，已保留当前窗口".into()),
        code => Err(format!(
            "管理员重启失败（Windows 错误 {code}），已保留当前窗口"
        )),
    }
}

#[cfg(not(windows))]
fn launch(_: &Settings) -> Result<(), String> {
    Err("管理员重启仅在 Windows 上可用".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use e7_vision::windows::{ClientKind, InputAccess, WindowInfo};

    fn game() -> WindowInfo {
        WindowInfo {
            client: ClientKind::Stove,
            handle: 42,
            pid: std::process::id(),
            class_name: "GLFW30".into(),
            title: "测试".into(),
            client_width: 1961,
            client_height: 1103,
            dpi: 192,
        }
    }

    fn test_app() -> ShopBotApp {
        let mut app = ShopBotApp {
            windows: vec![game()],
            ..Default::default()
        };
        app.bind_window(Some(42));
        app
    }

    #[test]
    fn elevation_only_applies_to_bound_live_mode() {
        let mut app = test_app();
        app.input_access = InputAccess::ElevationRequired;
        let _ = app.update(Message::ToggleFakeMode(true));
        assert!(!app.needs_elevation());
        let _ = app.update(Message::ToggleFakeMode(false));
        assert!(app.needs_elevation());
        let _ = app.update(Message::ToggleForeground(true));
        assert!(app.needs_elevation());
        app.bind_window(None);
        assert!(!app.needs_elevation());
    }

    #[test]
    fn sidebar_offers_restart_instead_of_start_when_input_is_blocked() {
        use iced::advanced::{Layout, Shell, clipboard, layout::Limits, widget::Tree};
        use iced::mouse::{Button, Cursor, Event as Mouse};
        let renderer = super::super::tests::test_renderer();
        let mut app = test_app();
        let _ = app.update(Message::ToggleFakeMode(false));
        let click = |app: &ShopBotApp| {
            let mut sidebar = app.view_sidebar();
            let mut tree = Tree::new(sidebar.as_widget());
            let size = Size::new(SIDEBAR_WIDTH as f32, 620.);
            let node =
                sidebar
                    .as_widget_mut()
                    .layout(&mut tree, &renderer, &Limits::new(size, size));
            let layout = Layout::new(&node);
            let button = layout.children().last().unwrap().bounds();
            assert!(button.y + button.height <= size.height && button.height >= 32.);
            let mut messages = Vec::new();
            for event in [
                Mouse::ButtonPressed(Button::Left),
                Mouse::ButtonReleased(Button::Left),
            ] {
                sidebar.as_widget_mut().update(
                    &mut tree,
                    &iced::Event::Mouse(event),
                    layout,
                    Cursor::Available(button.center()),
                    &renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut messages),
                    &iced::Rectangle::with_size(size),
                );
            }
            // 仅检查离屏控件产生的消息，不执行授权或启动任务。
            messages
        };
        app.input_access = InputAccess::ElevationRequired;
        assert!(matches!(click(&app).as_slice(), [Message::RestartElevated]));
        app.preview_busy = true;
        assert!(click(&app).is_empty());
        app.preview_busy = false;
        app.input_access = InputAccess::Compatible;
        assert!(matches!(click(&app).as_slice(), [Message::Start]));
    }

    #[test]
    fn restart_preserves_budget_and_does_not_resume_actions_or_authorize_sale() {
        let mut app = test_app();
        let _ = app.update(Message::MaxRefreshesChanged("0".into()));
        let _ = app.update(Message::CovenantTargetChanged("4".into()));
        let _ = app.update(Message::ToggleFriendship(true));
        let _ = app.update(Message::ForgeMode(true));
        let _ = app.update(Message::ForgeOption(ForgeSetting::Sell, true));
        app.max_skystones = "30".into();
        app.sell_threshold = "0".into();
        app.config.profile.refresh_cost_skystones = 5;
        app.config.advanced_timing.max_duration_ms = 300_000;
        let settings = Settings::from_app(&app).unwrap();
        let params = launch_parameters(&settings).unwrap();
        let restored = Settings::parse(params.split_once(' ').unwrap().1).unwrap();
        let mut next = test_app();
        restored.restore(&mut next);
        assert!(next.forge_mode && next.forge.sell.is_none());
        assert!(next.config.profile.buy_friendship);
        assert_eq!(next.selected_window, Some(42));
        assert_eq!(next.build_stop_conditions(), app.build_stop_conditions());
        assert_eq!(next.build_stop_conditions().refresh_budget(3), 0);
        assert!(!next.fake_mode && !next.is_running && !next.shared.lock().unwrap().running);
        assert_eq!(next.sell_threshold, "0");
        assert_eq!(next.max_skystones, "30");
        assert_eq!(next.config.advanced_timing.max_duration_ms, 300_000);
        next.max_refreshes.clear();
        assert_eq!(
            next.build_stop_conditions()
                .refresh_budget(next.config.profile.refresh_cost_skystones),
            6
        );
        next.windows[0].pid += 1;
        restored.restore(&mut next);
        assert!(next.selected_window.is_none() && next.require_selection);
        next.windows[0] = game();
        next.windows[0].class_name = "其他窗口".into();
        restored.restore(&mut next);
        assert!(next.selected_window.is_none() && next.require_selection);
        assert!(Settings::parse("--live").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_parses_only_gui_arguments_without_launching_any_process() {
        use windows_sys::Win32::{Foundation::LocalFree, UI::Shell::CommandLineToArgvW};
        let mut app = test_app();
        app.sell_threshold = "\" --live \\".into();
        let params = launch_parameters(&Settings::from_app(&app).unwrap()).unwrap();
        let line: Vec<_> = format!("\"C:\\Program Files\\助手.exe\" {params}\0")
            .encode_utf16()
            .collect();
        let mut argc = 0;
        let argv = unsafe { CommandLineToArgvW(line.as_ptr(), &mut argc) };
        assert!(!argv.is_null());
        let args: Vec<_> = (0..argc as usize)
            .map(|i| {
                let ptr = unsafe { *argv.add(i) };
                let mut len = 0;
                while unsafe { *ptr.add(len) } != 0 {
                    len += 1;
                }
                String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) })
            })
            .collect();
        unsafe { LocalFree(argv.cast()) };
        assert_eq!(args.len(), 3);
        assert_eq!(args[1], crate::app::REOPEN_GUI);
        assert_eq!(Settings::parse(&args[2]).unwrap().handle, 42);
    }
}
