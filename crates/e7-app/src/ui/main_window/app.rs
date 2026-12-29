use super::*;

impl ShopBotApp {
    pub(super) fn new(config: BotConfig) -> Self {
        let numeric = |value: Option<u32>| value.map(|v| v.to_string()).unwrap_or_default();
        let theme = epic::app_theme();
        let mut app = Self {
            fitting: Default::default(),
            forge_mode: false,
            forge: Options::default(),
            sell_threshold: "10".into(),
            metrics: Metrics::default(),
            preview: None,
            preview_busy: false,
            main_hwnd: 0,
            mirror_failed: false,
            preview_seq: 0,
            close_wait_started: None,
            profile_path: None,
            main_bounds: config.main_window,
            mystic_target: numeric(config.stop_conditions.mystic_target_purchases),
            covenant_target: numeric(config.stop_conditions.covenant_target_purchases),
            max_refreshes: numeric(config.stop_conditions.max_refreshes),
            max_skystones: numeric(config.stop_conditions.max_skystones),
            fake_mode: config.fake_mode,
            theme,
            assets: UiAssets::embedded(),
            status: "就绪".into(),
            paused: false,
            started_at: None,
            elapsed: Duration::ZERO,
            page: Page::Stats,
            main_window: None,
            overlay_window: None,
            overlay_ball: false,
            panel: None,
            filter: String::new(),
            shared: Arc::new(Mutex::new(RunnerShared::default())),
            selected_window: None,
            input_access: e7_vision::windows::InputAccess::Unknown,
            require_selection: false,
            config,
            windows: Vec::new(),
            stats: RunStats::default(),
            logs: Vec::new(),
            last_state: "-".into(),
            finish_detail: None,
            main_revealed: false,
            is_running: false,
            mode: "未运行".into(),
            window_size: None,
            last_error: None,
            doctor_report: None,
            export_busy: false,
            export_report: None,
            diagnostics_message: String::new(),
            synced_revision: 0,
        };
        app.config.window.handle = None;
        app.refresh_windows();
        app
    }

    pub(super) fn title(&self, _window: window::Id) -> String {
        let window_id = _window;
        if Some(window_id) == self.overlay_window {
            OVERLAY_TITLE.into()
        } else {
            MAIN_TITLE.into()
        }
    }

    pub(super) fn subscription(&self) -> Subscription<Message> {
        let clock = if self.started_at.is_some() {
            iced::time::every(Duration::from_secs(1)).map(|_| Message::ClockTick)
        } else {
            Subscription::none()
        };
        // 圆球单击是事件流，不再按 60ms 轮询：球态下也能保持零唤醒。
        let ball = if self.overlay_window.is_some() {
            Subscription::run(overlay_clicks)
        } else {
            Subscription::none()
        };
        // 主窗口还藏着时，订阅「第一帧」——画完就显示它；另配一个 90 ms 兜底定时器，
        // 万一隐藏窗口拿不到重绘请求（某些驱动会这样），也不会永远不显示。
        let reveal = if self.main_revealed {
            Subscription::none()
        } else {
            Subscription::batch([
                window::frames().map(|_| Message::RevealMain),
                iced::time::every(Duration::from_millis(90)).map(|_| Message::RevealMain),
            ])
        };
        let dismiss_prefs = self.panel.is_none()
            && self.page == Page::Library
            && self.fitting.can_dismiss_prefs_preview();
        let dismiss = if self.panel.is_some() || dismiss_prefs {
            iced::event::listen_with(|event, status, _| {
                if status != iced::event::Status::Ignored {
                    return None;
                }
                match event {
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                        ..
                    }) => Some(Message::Dismiss),
                    _ => None,
                }
            })
        } else {
            Subscription::none()
        };
        let window_events =
            window::events()
                .with(self.main_window)
                .filter_map(|(main_id, (id, event))| {
                    if Some(id) != main_id {
                        return None;
                    }
                    match event {
                        window::Event::Moved(point) => Some(Message::MainWindowMoved(point)),
                        window::Event::Resized(size) => Some(Message::MainWindowResized(size)),
                        window::Event::Unfocused => Some(Message::MainWindowUnfocused),
                        _ => None,
                    }
                });
        Subscription::batch([
            self.gear_events(),
            dismiss,
            ball,
            reveal,
            Subscription::run(runner_updates),
            window::close_requests().map(Message::WindowCloseRequested),
            window_events,
            clock,
        ])
    }

    pub(super) fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::MainWindowOpened(id) => {
                self.main_window = Some(id);
                let check_app = self.gear_event(fitting::Event::CheckApp(false));
                if let Some(path) = crate::app::gear_file() {
                    self.page = Page::Gear;
                    let load = self.gear_event(fitting::Event::Load);
                    return Task::batch([
                        check_app,
                        load,
                        self.gear_event(fitting::Event::File(Some(path))),
                    ]);
                }
                check_app
            }
            Message::Gear(event) => self.gear_event(event),
            Message::OverlayWindowOpened(id) => {
                self.overlay_window = Some(id);
                Task::none()
            }
            Message::ShowOverlay => self.open_overlay(),
            Message::HideOverlay => self.close_overlay(),
            Message::SetOverlayBall(ball) => self.set_overlay_ball(ball),
            Message::DragOverlay => {
                // 只授权，不自己拖：实际移动由 overlay_dock 的辅助线程按 8ms 的 tick
                // 做（见 overlay_dock::card_pointer）。`window::drag` 走 Win32 模态
                // 移动循环，拖动期间程序停止重绘——那就是「拖起来卡卡的」的来源。
                overlay_dock::arm_drag();
                Task::none()
            }
            Message::OverlayBallClicked => {
                if overlay_dock::trace_enabled() {
                    eprintln!("[overlay_dock] ball click -> expand");
                }
                self.set_overlay_ball(false)
            }
            Message::ShowLogDetails => self.show_panel(Panel::Logs),
            Message::ShowDiagnostics => self.show_panel(Panel::Diagnostics),
            Message::ShowWindowPicker => {
                if self.is_running || self.preview_busy {
                    return Task::none();
                }
                self.refresh_windows();
                let open = self.show_panel(Panel::Windows);
                if let Some(main_id) = self.main_window {
                    Task::batch([
                        window::minimize(main_id, false),
                        window::gain_focus(main_id),
                        open,
                    ])
                } else {
                    open
                }
            }
            Message::Dismiss => {
                // 逐层退出：先关确认框或内层下拉/菜单，再关弹窗或偏好预览。
                if self.fitting.cloud_confirm {
                    self.fitting.cloud_confirm = false;
                    return Task::none();
                }
                if self.fitting.menu.is_some() {
                    self.fitting.menu = None;
                    return Task::none();
                }
                if self.fitting.reference_menu {
                    self.fitting.reference_menu = false;
                    return Task::none();
                }
                if self.panel.is_none()
                    && self.page == Page::Library
                    && self.fitting.can_dismiss_prefs_preview()
                {
                    self.fitting.cancel_prefs_preview();
                    return Task::none();
                }
                self.fitting.reset_confirm = false;
                let return_refine = self.fitting.batch.return_to_refine
                    && matches!(
                        self.panel,
                        Some(Panel::GearTags | Panel::GearSets(_) | Panel::Artifacts)
                    );
                if return_refine {
                    self.fitting.batch.return_to_refine = false;
                    self.panel = Some(Panel::BatchRefine);
                } else {
                    if self.panel == Some(Panel::BatchRefine) {
                        self.fitting.batch.refine_hero = None;
                        self.fitting.batch.refine_focus_stat = None;
                        self.fitting.batch.return_to_refine = false;
                    }
                    self.panel = (self.panel == Some(Panel::DiagnosticWindows))
                        .then_some(Panel::Diagnostics);
                }
                self.filter.clear();
                self.close_library_facets();
                Task::none()
            }
            Message::FilterPanel(query) => {
                self.filter = query;
                Task::none()
            }
            Message::WindowCloseRequested(id) => {
                if Some(id) == self.overlay_window {
                    self.overlay_window = None;
                    self.reset_overlay_shape();
                    return window::close(id);
                }
                self.fitting.stop_hotspot();
                self.fitting.cancel_update();
                self.persist_shop_preferences();
                self.persist_main_window_geometry();
                // 主窗口关闭：停掉运行并退出。
                //
                // 看门狗：实测 `iced::exit` 之后进程会卡在事件循环的收尾里——
                // 窗口没了、进程还在（任务管理器里留下无窗口的残留实例，
                // 还锁着 exe 导致无法覆盖更新）。给正常退出 1.5 秒，超时就强制结束。
                // 此时 runner 已收到停止请求，没有需要落盘的状态。
                self.request_stop();
                // 还原由工作线程完成。在守卫释放前退出进程会把游戏留在屏幕边缘；
                // 但设 3 秒上限避免后台线程异常时永远无法关闭窗口。
                let waiting = {
                    let state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                    state.running && (state.parking || state.parked)
                };
                if waiting {
                    let started = *self.close_wait_started.get_or_insert_with(Instant::now);
                    if started.elapsed() < Duration::from_secs(3) {
                        return Task::perform(
                            async {
                                tokio::time::sleep(Duration::from_millis(80)).await;
                            },
                            move |_| Message::WindowCloseRequested(id),
                        );
                    }
                }
                self.close_wait_started = None;
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_millis(1500));
                    std::process::exit(0);
                });
                iced::exit::<Message>()
            }
            Message::MainWindowMoved(point) => {
                if self.main_revealed && platform::is_main_window_normal(self.main_hwnd) {
                    let x = point.x.round() as i32;
                    let y = point.y.round() as i32;
                    if x > -10_000 && y > -10_000 {
                        let current = self.main_bounds.unwrap_or(MainWindowGeometry {
                            x,
                            y,
                            width: MAIN_WINDOW_SIZE.0 as u32,
                            height: MAIN_WINDOW_SIZE.1 as u32,
                        });
                        self.main_bounds = Some(MainWindowGeometry { x, y, ..current });
                    }
                }
                Task::none()
            }
            Message::MainWindowResized(size) => {
                if self.main_revealed && platform::is_main_window_normal(self.main_hwnd) {
                    let width = size.width.round() as u32;
                    let height = size.height.round() as u32;
                    if (400..=10_000).contains(&width) && (300..=10_000).contains(&height) {
                        if let Some(current) = self.main_bounds.as_mut() {
                            current.width = width;
                            current.height = height;
                        } else {
                            self.main_bounds = Some(MainWindowGeometry {
                                x: 0,
                                y: 0,
                                width,
                                height,
                            });
                        }
                    }
                }
                Task::none()
            }
            Message::MainWindowUnfocused => {
                self.persist_main_window_geometry();
                Task::none()
            }
            Message::ForgeMode(active) => {
                if !self.is_running && !self.preview_busy && self.forge_mode != active {
                    self.forge_mode = active;
                    self.export_report = None;
                    self.last_error = None;
                    self.shared
                        .lock()
                        .expect("runner shared lock")
                        .action_audit
                        .clear();
                    self.doctor_report = None;
                    self.logs.clear();
                    self.diagnostics_message.clear();
                    self.forge.sell = None;
                    self.status = "就绪".into();
                    self.last_state.clear();
                    self.finish_detail = None;
                    self.elapsed = Duration::ZERO;
                    self.page = Page::Stats;
                    self.preview = None;
                }
                Task::none()
            }
            Message::ForgeOption(setting, enabled) => {
                if !self.is_running {
                    match setting {
                        ForgeSetting::Upgrade => self.forge.upgrade = enabled,
                        ForgeSetting::Claim => self.forge.claim = enabled,
                        ForgeSetting::Fever => self.forge.fever = enabled,
                        ForgeSetting::Challenge => self.forge.challenge = enabled,
                        ForgeSetting::Sell => self.forge.sell = enabled.then_some(0),
                    }
                }
                Task::none()
            }
            Message::SellThreshold(value) => {
                if !self.is_running {
                    self.sell_threshold = value;
                }
                Task::none()
            }
            #[cfg(windows)]
            Message::MirrorFailed(source, hr) => {
                if self.selected_window == Some(source) && !self.mirror_failed {
                    self.mirror_failed = true;
                    self.push_log(format!("窗口映射不可用（0x{hr:08X}），请重新选择游戏窗口"));
                }
                Task::none()
            }
            Message::Preview => {
                if self.is_running || self.preview_busy {
                    return Task::none();
                }
                self.refresh_windows();
                let Some(handle) = self.selected_window else {
                    return self.show_panel(Panel::Windows);
                };
                self.preview_busy = true;
                self.preview_seq = self.preview_seq.wrapping_add(1);
                let seq = self.preview_seq;
                let config = self.config.clone();
                let forge = self.forge_mode;
                Task::perform(
                    async move {
                        match tokio::task::spawn_blocking(move || {
                            let (report, frame) =
                                diagnostics::inspect(&config, Some(handle), forge);
                            (report, frame.as_ref().and_then(runner::thumbnail))
                        })
                        .await
                        {
                            Ok(result) => Ok(result),
                            Err(_) => Err("只读预览线程异常中止".to_string()),
                        }
                    },
                    move |result| Message::PreviewReady(seq, handle, result),
                )
            }
            Message::PreviewReady(seq, handle, result) => {
                if seq != self.preview_seq {
                    return Task::none();
                }
                self.preview_busy = false;
                if self.selected_window == Some(handle) && !self.is_running {
                    match result {
                        Ok((report, frame)) => {
                            self.preview = frame;
                            self.last_state = report
                                .checks
                                .last()
                                .map(|check| check.detail.clone())
                                .unwrap_or_default();
                            self.push_log(format!("只读预览 · {}", self.last_state));
                            for check in
                                report.checks.iter().filter(|item| item.status == "warning")
                            {
                                self.push_log(format!("{} · {}", check.name, check.detail));
                            }
                            self.doctor_report = Some(report);
                        }
                        Err(error) => {
                            self.last_error = Some(error.clone());
                            self.push_log(format!("只读预览失败：{error}"));
                        }
                    }
                }
                Task::none()
            }
            Message::Start => {
                self.start();
                Task::none()
            }
            Message::RestartElevated => self.restart_elevated(),
            Message::Stop => {
                self.request_stop();
                Task::none()
            }
            Message::TogglePark => {
                if self.is_running && !self.fake_mode && !self.forge_mode {
                    let mut shared = self.shared.lock().expect("runner shared lock");
                    if shared.running
                        && !shared.stop_requested
                        && shared.park_requested == shared.parked
                    {
                        shared.park_requested = !shared.park_requested;
                        shared.bump();
                    }
                }
                Task::none()
            }
            Message::TogglePause => {
                let mut shared = self.shared.lock().expect("runner shared lock");
                if shared.running {
                    shared.paused = !shared.paused;
                    shared.bump();
                    self.paused = shared.paused;
                    self.status = if shared.paused {
                        "已暂停"
                    } else {
                        "运行中"
                    }
                    .into();
                }
                Task::none()
            }
            Message::ToggleForeground(enabled) => {
                if !self.is_running {
                    self.config.window.foreground_input = enabled;
                    self.persist_shop_preferences();
                }
                Task::none()
            }
            Message::ToggleFriendship(enabled) => {
                if !self.is_running {
                    self.config.profile.buy_friendship = enabled;
                    self.persist_shop_preferences();
                }
                Task::none()
            }
            Message::ToggleFakeMode(enabled) => {
                if self.is_running || self.fake_mode == enabled {
                    return Task::none();
                }
                self.forge.sell = None;
                self.preview = None;
                self.doctor_report = None;
                self.stats = RunStats::default();
                self.metrics = Metrics::default();
                self.last_state.clear();
                self.status = "就绪".into();
                self.elapsed = Duration::ZERO;
                self.finish_detail = None;
                self.fake_mode = enabled;
                self.config.fake_mode = enabled;
                Task::none()
            }
            Message::RevealMain => {
                if self.main_revealed {
                    return Task::none();
                }
                self.main_revealed = true;
                self.main_hwnd = show_main_window();
                Task::none()
            }
            Message::SelectPage(page) => {
                self.fitting.menu = None;
                self.fitting.reset_confirm = false;
                self.close_library_facets();
                self.fitting.close_source_manager();
                self.page = page;
                if page == Page::Library {
                    return Task::batch([
                        self.gear_event(fitting::Event::Load),
                        self.open_library(),
                    ]);
                }
                if page == Page::Gear {
                    return Task::batch([
                        self.gear_event(fitting::Event::Load),
                        self.gear_event(fitting::Event::Poll),
                    ]);
                }
                Task::none()
            }

            Message::ApplyRefreshPreset(preset) => {
                if self.is_running {
                    return Task::none();
                }
                match preset {
                    RefreshPreset::Refreshes(amount) => {
                        self.max_refreshes = amount.to_string();
                        self.max_skystones.clear();
                    }
                    RefreshPreset::Skystones(stones) => {
                        self.max_refreshes.clear();
                        self.max_skystones = stones.to_string();
                    }
                }
                self.persist_shop_preferences();
                Task::none()
            }
            Message::MysticTargetChanged(value) => {
                if !self.is_running {
                    self.mystic_target = value;
                    self.persist_shop_preferences();
                }
                Task::none()
            }
            Message::CovenantTargetChanged(value) => {
                if !self.is_running {
                    self.covenant_target = value;
                    self.persist_shop_preferences();
                }
                Task::none()
            }
            Message::MaxRefreshesChanged(value) => {
                if !self.is_running {
                    self.max_refreshes = value;
                    self.persist_shop_preferences();
                }
                Task::none()
            }
            Message::MaxSkystonesChanged(value) => {
                if !self.is_running {
                    self.max_skystones = value;
                    self.persist_shop_preferences();
                }
                Task::none()
            }

            Message::SelectWindow(handle) => {
                if self.is_running {
                    return Task::none();
                }
                self.bind_window(Some(handle));
                self.update(Message::Dismiss)
            }

            Message::RunnerUpdated => {
                self.poll_runner();
                Task::none()
            }
            Message::ExportDiagnostics => self.start_export_diagnostics(),
            Message::ExportFinished(result) => {
                self.export_busy = false;
                match result {
                    Ok(report) => {
                        self.diagnostics_message = format!(
                            "诊断包已导出：{}（{} 个文件）",
                            report.output_dir, report.files_copied
                        );
                        self.export_report = Some(report);
                    }
                    Err(error) => self.diagnostics_message = format!("导出失败：{error}"),
                }
                Task::none()
            }
            Message::OpenExport => {
                if let Some(report) = &self.export_report {
                    self.open_path(&report.output_dir);
                }
                Task::none()
            }
            Message::ClockTick => {
                if let Some(started) = self.started_at {
                    self.elapsed = started.elapsed();
                }
                Task::none()
            }
        }
    }

    pub(super) fn start_export_diagnostics(&mut self) -> Task<Message> {
        if self.export_busy {
            return Task::none();
        }
        self.export_busy = true;
        self.diagnostics_message = "正在导出诊断包…".into();
        let source = PathBuf::from("failures");
        let destination = diagnostics::default_diagnostics_dir();
        let doctor_json =
            serde_json::to_string_pretty(&self.doctor_report).unwrap_or_else(|_| "null".into());
        let report_text = if self.forge_mode {
            format!("阿蒂娜的铁匠之路\n{:#?}", self.metrics)
        } else {
            self.stats.generate_report()
        };
        let audit = self
            .shared
            .lock()
            .expect("runner shared lock")
            .action_audit
            .clone();
        let action_audit_json =
            serde_json::to_string_pretty(&audit).unwrap_or_else(|_| "[]".to_string());
        let run_snapshot_json = serde_json::json!({
            "mode": self.mode,
            "status": self.status,
            "state": self.last_state,
            "task": if self.forge_mode {"artena_forge"} else {"secret_shop"},
            "stats": if self.forge_mode {serde_json::json!(self.metrics)} else {serde_json::json!(self.stats)},
            "window_size": self.window_size,
            "last_error": self.last_error,
            "cloud_requests": crate::gear::cloud::recent_requests(),
        })
        .to_string();
        Task::perform(
            async move {
                std::thread::spawn(move || {
                    diagnostics::export_diagnostics(
                        source,
                        destination,
                        &doctor_json,
                        &report_text,
                        &action_audit_json,
                        &run_snapshot_json,
                    )
                })
                .join()
                .map_err(|_| "诊断包导出线程异常退出".to_string())
                .and_then(|result| result)
            },
            Message::ExportFinished,
        )
    }

    pub(super) fn open_path(&self, path: &str) {
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("explorer").arg(path).spawn();
        }
        #[cfg(not(windows))]
        let _ = path;
    }

    // -----------------------------------------------------------------
    // 窗口
    // -----------------------------------------------------------------

    pub(super) fn open_overlay(&mut self) -> Task<Message> {
        if self.overlay_window.is_some() {
            return Task::none();
        }
        let (id, task) = window::open(window::Settings {
            size: Size::new(OVERLAY_WINDOW_SIZE.0, OVERLAY_WINDOW_SIZE.1),
            // 离屏幕边缘要远于 overlay_dock::EDGE_THRESHOLD，否则一打开就被当成要贴边。
            position: Position::Specific(IcedPoint::new(80.0, 80.0)),
            resizable: false,
            // 必须无边框：带 decorations 的窗口有原生标题栏/边框（非客户区），
            // GetWindowRect 量的是含非客户区的外框，但 SetWindowRgn 裁的是客户区，
            // 裁剪区域会比窗口小——结果顶部被原生标题栏切开、左右各有几像素露边，
            // 看起来就是「带标题栏的歪卡片」。卡片自身没有拖动需求（标题行
            // mouse_area 走 window::drag），无边框完全够用。
            decorations: false,
            // 不开透明：软渲染（softbuffer）不支持逐像素 alpha，开了只会出现黑边；
            // 圆角/圆球形状由 overlay_dock 用窗口区域裁剪实现。
            transparent: false,
            level: Level::AlwaysOnTop,
            exit_on_close_request: false,
            // 悬浮窗不该占任务栏图标/Alt-Tab 位置。用 iced 自带的选项，
            // 不要自己改窗口样式：winit 会在改尺寸等时机把样式重写回去。
            #[cfg(windows)]
            platform_specific: window::settings::PlatformSpecific {
                skip_taskbar: true,
                ..Default::default()
            },
            ..window::Settings::default()
        });
        self.overlay_window = Some(id);
        self.reset_overlay_shape();
        overlay_dock::spawn(OVERLAY_TITLE);
        task.map(Message::OverlayWindowOpened)
    }

    pub(super) fn close_overlay(&mut self) -> Task<Message> {
        self.reset_overlay_shape();
        match self.overlay_window.take() {
            Some(id) => window::close(id),
            None => Task::none(),
        }
    }

    /// 悬浮窗每次打开/关闭都回到「卡片」形态，不记忆上次是不是圆球。
    pub(super) fn reset_overlay_shape(&mut self) {
        self.overlay_ball = false;
        overlay_dock::set_ball_mode(false);
    }

    /// 收起成圆球 / 展开成卡片。
    ///
    /// 内容立刻切换，**尺寸补间由辅助线程逐帧驱动**（150ms，圆角半径一起插值）：
    /// 窗口很小，一帧只有 312x154 个像素，整段补间几十毫秒 CPU。
    /// 旧实现是一次性 `window::resize`，圆球和卡片之间是硬切。
    pub(super) fn set_overlay_ball(&mut self, ball: bool) -> Task<Message> {
        let Some(id) = self.overlay_window else {
            return Task::none();
        };
        self.overlay_ball = ball;
        overlay_dock::set_ball_mode(ball);
        // 补间开始前先把区域放大到「当前 ∪ 目标」，保证任何一帧都不会出现
        // 「区域比窗口小」——那是旧版「展开后卡片停在旧背景上」的成因。
        // 之后的每一帧由辅助线程按当前尺寸重建区域。
        overlay_dock::pre_resize(overlay_dock::shape_size(ball));
        // 叫醒辅助线程立刻起步，否则要等 150ms 心跳才看见动画。
        overlay_dock::nudge();
        // 非 Windows 没有辅助线程：退回一次性 resize。
        #[cfg(not(windows))]
        {
            let size = if ball {
                Size::new(overlay_dock::BALL_SIZE.0, overlay_dock::BALL_SIZE.1)
            } else {
                Size::new(OVERLAY_WINDOW_SIZE.0, OVERLAY_WINDOW_SIZE.1)
            };
            return window::resize(id, size);
        }
        #[cfg(windows)]
        {
            let _ = id;
            Task::none()
        }
    }

    pub(super) fn show_panel(&mut self, panel: Panel) -> Task<Message> {
        self.filter.clear();
        if panel != Panel::GearTags {
            self.fitting.reference_menu = false;
        }
        self.panel = Some(match (panel, self.panel) {
            (Panel::Windows, Some(Panel::Diagnostics | Panel::DiagnosticWindows)) => {
                Panel::DiagnosticWindows
            }
            _ => panel,
        });
        if panel == Panel::Diagnostics {
            return Task::none();
        }
        iced::widget::operation::focus("panel-search")
    }

    // -----------------------------------------------------------------
    // 运行控制
    // -----------------------------------------------------------------

    // 每轮持有独立共享对象，静默期内结束的旧急停线程只能看到旧状态。
    pub(super) fn begin_run(&mut self, mode: &str) {
        self.shared = Arc::new(Mutex::new(RunnerShared {
            running: true,
            mode: mode.into(),
            logs: vec![LogLine::now(format!("开始运行（{mode}）。"))],
            revision: self.synced_revision.wrapping_add(1),
            ..Default::default()
        }));
    }

    pub(super) fn start(&mut self) {
        if self.is_running {
            return;
        }
        if !self.fake_mode {
            let previous = self.selected_window;
            self.refresh_windows();
            if previous.is_some() && previous != self.selected_window {
                self.push_log("原窗口已失效，请重新确认游戏窗口".into());
                return;
            }
        }
        if self.needs_elevation() {
            self.push_log(e7_vision::windows::ELEVATION_HINT.into());
            return;
        }
        if !self.fake_mode && self.selected_window.is_none() {
            // 「游戏窗口」选择在左侧控制面板里，任何页面都看得到，不需要切页。
            self.push_log("真实模式请先选择游戏窗口。".into());
            self.status = "未选择窗口".into();
            return;
        }

        if self.preview_busy {
            return;
        }
        if let Some(error) = self.validation_error() {
            self.push_log(error.into());
            return;
        }
        self.persist_shop_preferences();
        let mut config = self.config.clone();
        config.fake_mode = self.fake_mode;
        config.stop_conditions = self.build_stop_conditions();
        if self.forge_mode && self.forge.sell.is_some() {
            self.forge.sell = self.sell_threshold.trim().parse().ok();
        }
        if let Some(handle) = self.selected_window {
            config.window.handle = Some(handle);
        }

        let mode = if self.fake_mode {
            "模拟模式"
        } else if config.window.foreground_input {
            "前台鼠标"
        } else {
            "真实模式"
        };
        self.begin_run(mode);
        self.is_running = true;
        self.mode = mode.into();
        self.status = "运行中".into();
        self.finish_detail = None;
        self.paused = false;
        self.started_at = Some(Instant::now());
        self.elapsed = Duration::ZERO;
        self.logs.clear();
        self.last_error = None;

        self.preview = None;
        if self.forge_mode {
            self.metrics = Metrics::default();
            runner::spawn_forge(
                config,
                self.selected_window,
                self.forge,
                Arc::clone(&self.shared),
            );
        } else {
            self.stats = RunStats::default();
            spawn_runner(config, self.selected_window, Arc::clone(&self.shared));
        }
    }

    pub(super) fn request_stop(&mut self) {
        let mut shared = self.shared.lock().expect("runner shared lock");
        if shared.running {
            shared.stop_requested = true;
            shared.paused = false;
            shared.bump();
            self.status = "正在停止".into();
        }
    }

    pub(super) fn enable_profile_persistence(&mut self, path: PathBuf) {
        self.profile_path = Some(path);
    }

    /// 持久化商店预算与偏好（仅在输入合法时写盘，不落盘临时模拟开关）。
    pub(super) fn persist_shop_preferences(&mut self) {
        if self.forge_mode || self.validation_error().is_some() {
            return;
        }
        let stop = self.build_stop_conditions();
        self.config.stop_conditions = stop;
        if let Some(bounds) = self.main_bounds {
            self.config.main_window = Some(bounds);
        }
        let Some(path) = self.profile_path.as_ref() else {
            return;
        };
        let mut persisted = self.config.clone();
        persisted.fake_mode = false;
        if let Err(error) = e7_core::config::save_profile(path, &persisted) {
            log::warn!("[配置] 保存商店预算失败: {error}");
        }
    }

    /// 持久化主窗口位置与大小（仅在有变化时写盘，避免拖动过程中频繁 IO）。
    pub(super) fn persist_main_window_geometry(&mut self) {
        let Some(bounds) = self.main_bounds else {
            return;
        };
        if self.config.main_window == Some(bounds) {
            return;
        }
        self.config.main_window = Some(bounds);
        let Some(path) = self.profile_path.as_ref() else {
            return;
        };
        let mut persisted = self.config.clone();
        persisted.fake_mode = false;
        if let Err(error) = e7_core::config::save_profile(path, &persisted) {
            log::warn!("[配置] 保存窗口位置失败: {error}");
        }
    }

    pub(super) fn validation_error(&self) -> Option<&'static str> {
        if self.forge_mode {
            if self.forge.sell.is_some()
                && !matches!(self.sell_threshold.trim().parse::<u32>(), Ok(0..=9999))
            {
                return Some("出售阈值应为 0 至 9999");
            }
            return None;
        }
        let invalid = |value: &str, min| {
            !value.trim().is_empty()
                && !value
                    .trim()
                    .parse::<u32>()
                    .is_ok_and(|number| number >= min)
        };
        let zero_refreshes = self.max_refreshes.trim().parse::<u32>().ok() == Some(0);
        if invalid(&self.max_refreshes, 0) || (!zero_refreshes && invalid(&self.max_skystones, 3)) {
            return Some("刷新次数须 ≥ 0，天空石须 ≥ 3");
        }
        if invalid(&self.mystic_target, 1) || invalid(&self.covenant_target, 1) {
            return Some("购买目标须为正整数");
        }
        None
    }

    pub(super) fn build_stop_conditions(&self) -> StopConditions {
        let parse = |value: &str, min: u32| -> Option<u32> {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                None
            } else {
                trimmed.parse::<u32>().ok().filter(|v| *v >= min)
            }
        };
        let zero_refreshes = self.max_refreshes.trim().parse::<u32>().ok() == Some(0);
        StopConditions {
            mystic_target_purchases: parse(&self.mystic_target, 1),
            covenant_target_purchases: parse(&self.covenant_target, 1),
            max_refreshes: parse(&self.max_refreshes, 0),
            max_skystones: if zero_refreshes {
                None
            } else {
                parse(&self.max_skystones, 3)
            },
        }
    }

    /// 把后台快照同步到 UI 状态。
    ///
    /// 先比版本号：后台没动过就立刻返回，省掉整份快照克隆（满日志时上千次
    /// 字符串克隆）并把 `self` 原样留给 iced —— 状态没变，页面就不会重建。
    pub(super) fn poll_runner(&mut self) {
        // 先清标记再读：读的过程中若又有写入，会重新发信号，不会漏。
        PENDING.store(false, Ordering::Release);
        let (snapshot, running) = {
            let mut shared = self.shared.lock().expect("runner shared lock");
            if shared.revision == self.synced_revision {
                return;
            }
            self.synced_revision = shared.revision;
            (shared.take_snapshot(), shared.running)
        };
        self.paused = snapshot.paused;
        if self.forge_mode {
            self.metrics = snapshot.metrics;
        } else {
            self.stats = snapshot.stats;
        }
        self.last_state = snapshot.last_state;
        self.logs.extend(snapshot.logs);
        trim_logs(&mut self.logs);
        if !snapshot.mode.is_empty() {
            self.mode = snapshot.mode;
        }
        self.window_size = snapshot.window_size;
        self.last_error = snapshot.last_error;

        if let Some(reason) = snapshot.finished {
            if self.is_running {
                self.push_log(format!("运行结束：{reason}"));
                // 状态行只留短词，整句原因放到 `finish_detail` 单独一行显示。
                //
                // 直接 `self.status = reason` 会把「已停止：已达到神秘奖牌目标」这种
                // 十几字的整句塞进状态行，和右侧模式徽标抢宽度——中文比英文 key 还长，
                // 必然换行。拆开后状态行恒为短词，结构上就不可能再挤压徽标。
                self.status = if reason.starts_with("错误") {
                    "运行出错".into()
                } else if reason.starts_with("启动失败") {
                    "启动失败".into()
                } else {
                    "已停止".into()
                };
                self.finish_detail = Some(reason);
            }
            if let Some(started) = self.started_at.take() {
                self.elapsed = started.elapsed();
            }
            self.is_running = false;
            self.paused = false;
            self.forge.sell = None;
        } else {
            self.is_running = running;
            if running && self.status != "正在停止" {
                self.status = if self.paused {
                    "已暂停".into()
                } else {
                    "运行中".into()
                };
            }
        }
    }

    pub(super) fn push_log(&mut self, message: String) {
        self.logs.push(LogLine::now(message));
        trim_logs(&mut self.logs);
    }

    pub(super) fn bind_window(&mut self, handle: Option<u64>) {
        use e7_vision::windows::InputAccess;
        if self.selected_window != handle {
            self.require_selection = handle.is_none();
            self.last_state.clear();
            self.preview = None;
            self.doctor_report = None;
            self.forge.sell = None;
        }
        self.mirror_failed = false;
        self.selected_window = handle;
        self.config.window.handle = handle;
        self.input_access = self
            .windows
            .iter()
            .find(|window| Some(window.handle) == handle)
            .map_or(InputAccess::Unknown, |window| {
                InputAccess::for_process(window.pid)
            });
    }

    pub(super) fn needs_elevation(&self) -> bool {
        !self.fake_mode
            && self.selected_window.is_some()
            && self.input_access == e7_vision::windows::InputAccess::ElevationRequired
    }

    pub(super) fn refresh_windows(&mut self) {
        #[cfg(windows)]
        {
            match e7_vision::windows::list_windows() {
                Ok(mut wins) => {
                    wins.retain(|window| window.pid != std::process::id());
                    let selected = match self.selected_window {
                        Some(handle) => self
                            .windows
                            .iter()
                            .find(|old| old.handle == handle)
                            .filter(|old| {
                                wins.iter().any(|current| {
                                    current.handle == handle
                                        && current.pid == old.pid
                                        && current.class_name == old.class_name
                                        && current.client == old.client
                                })
                            })
                            .map(|old| old.handle),
                        None if self.require_selection => None,
                        None => e7_vision::windows::unique_stove(&wins).map(|game| game.handle),
                    };
                    self.windows = wins;
                    self.bind_window(selected);
                    self.push_log(format!("发现 {} 个窗口", self.windows.len()));
                }
                Err(error) => {
                    self.bind_window(None);
                    self.windows.clear();
                    self.push_log(format!("枚举窗口失败：{error}"));
                }
            }
        }
        #[cfg(not(windows))]
        {
            self.push_log("窗口枚举仅在 Windows 上可用".into());
        }
    }
}

impl ShopBotApp {
    pub(super) fn theme(&self, _window: window::Id) -> Theme {
        self.theme.clone()
    }
}
