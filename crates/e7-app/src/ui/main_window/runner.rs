use super::*;
use e7_core::{Actions, Capture};
use e7_vision::forge::{ForgeVision, point};

pub(super) fn thumbnail(frame: &::image::RgbImage) -> Option<image::Handle> {
    if frame.width() == 0 || frame.height() == 0 {
        return None;
    }
    let (width, height) = workspace::preview_dimensions(frame.width(), frame.height());
    // 单次按比例抽样并直接生成 RGBA，预览不改变识别图。
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let source_y = y * frame.height() / height;
        for x in 0..width {
            let p = frame.get_pixel(x * frame.width() / width, source_y);
            rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
        }
    }
    Some(image::Handle::from_rgba(width, height, rgba))
}

struct ThreadExitGuard {
    shared: Shared,
    disarmed: bool,
}

impl ThreadExitGuard {
    fn new(shared: Shared) -> Self {
        Self {
            shared,
            disarmed: false,
        }
    }

    fn disarm(&mut self) {
        self.disarmed = true;
    }
}

impl Drop for ThreadExitGuard {
    fn drop(&mut self) {
        if self.disarmed {
            return;
        }
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        state.running = false;
        state.parked = false;
        state.park_requested = false;
        state.parking = false;
        state.paused = false;
        let msg = "错误：后台任务异常中止".to_string();
        state.last_error = Some("后台任务异常中止".to_string());
        state.logs.push(LogLine::now(msg.clone()));
        state.finished = Some(msg);
        state.bump();
    }
}

pub(super) fn spawn_forge(
    config: BotConfig,
    handle: Option<u64>,
    options: Options,
    shared: Shared,
) {
    spawn_emergency_stop_monitor(shared.clone());
    std::thread::spawn(move || {
        let mut exit_guard = ThreadExitGuard::new(shared.clone());
        let result = run_forge(config, handle, options, &shared);
        let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
        state.running = false;
        let message = match result {
            Ok(()) => "已停止打铁".to_string(),
            Err(error) => {
                state.last_error = Some(error.clone());
                format!("错误：{error}")
            }
        };
        state.logs.push(LogLine::now(message.clone()));
        state.finished = Some(message);
        state.bump();
        exit_guard.disarm();
    });
}

fn run_forge(
    config: BotConfig,
    handle: Option<u64>,
    options: Options,
    shared: &Shared,
) -> Result<(), String> {
    let mut game = if config.fake_mode {
        None
    } else {
        let handle = handle.ok_or("未绑定窗口")?;
        let actions = e7_vision::WindowActions::new(&config, handle)?;
        actions.prepare_input()?;
        Some((
            e7_vision::WindowCapture::from_config(&config, handle),
            actions,
            ForgeVision::embedded()?,
        ))
    };
    let mut flow = Forge::default();
    let mut clock = 0;
    let mut last = Instant::now();
    let mut demo = Observation {
        scene: Scene::Main,
        fever: true,
        claim: true,
        challenge: true,
        bag: Some((10, 20)),
        ..Default::default()
    };
    loop {
        std::thread::sleep(Duration::from_millis(220));
        let tick = Instant::now();
        {
            let state = shared.lock().expect("runner shared lock");
            if state.stop_requested {
                return Ok(());
            }
            if state.paused {
                last = tick;
                continue;
            }
        }
        clock += tick.duration_since(last).as_millis() as u64;
        last = tick;
        let (observation, geometry, preview, size) = if let Some((capture, _, vision)) = &mut game {
            let frame = capture.grab().map_err(|error| error.to_string())?;
            let (observation, geometry) = vision.observe(&frame)?;
            (
                observation,
                Some(geometry),
                thumbnail(&frame),
                Some(frame.dimensions()),
            )
        } else {
            (demo, None, None, None)
        };
        {
            let state = shared.lock().expect("runner shared lock");
            if state.stop_requested {
                return Ok(());
            }
            if state.paused {
                continue;
            }
        }
        let action = flow.step(clock, options, observation)?;
        if let Some(tap) = action {
            if let (Some((_, actions, _)), Some(geometry)) = (&mut game, geometry) {
                let (left, top) = point(&geometry, tap.position);
                actions.click(left, top)?;
            } else {
                match tap.position {
                    (1547, 980) => demo.fever = false,
                    (1685, 180) => demo.claim = false,
                    (1246, 933) => {
                        demo.scene = Scene::Storage;
                        demo.sell_ready = true;
                    }
                    (960, 930) => {
                        demo.scene = Scene::Main;
                        demo.bag = Some((0, 20));
                    }
                    (104, 678) => {
                        demo.scene = Scene::Upgrade;
                        demo.upgrade = Some(0);
                        demo.locked = true;
                    }
                    (_, 942) => demo.upgrade = None,
                    (960, 198) => demo.scene = Scene::Challenge,
                    (960, 950) => demo.scene = Scene::Win,
                    (960, 773) => {
                        demo.challenge = false;
                        demo.scene = Scene::Main;
                    }
                    _ => demo.scene = Scene::Main,
                }
            }
        }
        let mut state = shared.lock().expect("runner shared lock");
        state.last_state = observation.scene.label().into();
        state.window_size = size;
        state.preview = preview;
        state.metrics = flow.metrics;
        if let Some(tap) = action {
            state.logs.push(LogLine::now(format!(
                "{} · {}",
                observation.scene.label(),
                tap.label
            )));
        }
        state.bump();
    }
}

// ---------------------------------------------------------------------------
// 后台运行线程
// ---------------------------------------------------------------------------

/// 监视全局急停热键：**ESC** 或 Ctrl+Shift+F12。
///
/// 不使用 RegisterHotKey，避免抢占用户已有热键；轮询只在一次运行开始时创建，
/// 触发后设置共享停止标志。该安全通道只负责“停”，不会恢复或发送任何输入。
///
/// 为什么加上 ESC：运行中用户可能已经把鼠标移开、手放在键盘上，
/// 这时一个单键的急停比三键组合更可能被真的按到。代价是 ESC 太常用，
/// 在别的窗口按 ESC（关弹窗、退全屏）也会停——因此这是**有意的**设计：
/// 误停只浪费一轮，漏停可能让脚本在无人看管时继续花资源。
pub(super) fn spawn_emergency_stop_monitor(shared: Shared) {
    std::thread::spawn(move || {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_F12, VK_SHIFT,
            };
            // 起跑后的短暂静默期：用户点「开始」时手上可能正好按着 ESC
            // （或刚用它关掉一个弹窗），不该被算成急停。
            const ARM_DELAY: Duration = Duration::from_millis(800);
            std::thread::sleep(ARM_DELAY);

            let mut armed = true;
            loop {
                let (pressed, label) = unsafe {
                    let escape = GetAsyncKeyState(VK_ESCAPE as i32) < 0;
                    let combo = GetAsyncKeyState(VK_CONTROL as i32) < 0
                        && GetAsyncKeyState(VK_SHIFT as i32) < 0
                        && GetAsyncKeyState(VK_F12 as i32) < 0;
                    if combo {
                        (true, "Ctrl+Shift+F12")
                    } else if escape {
                        (true, "ESC")
                    } else {
                        (false, "")
                    }
                };
                // 运行结束就退出：旧版是死循环，每次「开始」都泄漏一个线程，
                // 而且空闲时按 ESC 也会写入一条假的「已触发急停」错误。
                let Ok(mut state) = shared.lock() else { return };
                if !state.running {
                    return;
                }
                if pressed && armed {
                    if !state.stop_requested {
                        state.stop_requested = true;
                        state.last_error = Some(format!("已触发全局急停（{label}）"));
                        state.bump();
                    }
                    armed = false;
                } else if !pressed {
                    armed = true;
                }
                // 睡眠前必须放锁，否则 UI 与 runner 每次取锁都要等最多 50ms。
                drop(state);
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        #[cfg(not(windows))]
        {
            let _ = shared;
        }
    });
}

// 收起期间强制使用独立 WGC 会话，禁止回退到桌面截图或复用移动前的帧。
struct ParkCapture(e7_vision::screen_share::ScreenShareCapture, (u32, u32));

// 采集持续推送纯色帧也视为不可用，防止渲染暂停时把黑屏当作空商店。
pub(super) fn check_park_frame(
    image: ::image::RgbImage,
) -> Result<::image::RgbImage, e7_core::ports::CaptureError> {
    let mut dark = [255; 3];
    let mut light = [0; 3];
    let (pixels, _) = image.as_raw().as_chunks::<3>();
    for pixel in pixels.iter().step_by(37) {
        for i in 0..3 {
            dark[i] = dark[i].min(pixel[i]);
            light[i] = light[i].max(pixel[i]);
            if light[i] - dark[i] > 16 {
                return Ok(image);
            }
        }
    }
    Err(e7_core::ports::CaptureError::WindowUnavailable(
        "游戏画面为空，已拦截操作".into(),
    ))
}
impl Capture for ParkCapture {
    fn grab(&mut self) -> Result<::image::RgbImage, e7_core::ports::CaptureError> {
        check_park_frame(self.0.grab()?)
    }
    fn grab_reusing(
        &mut self,
        previous: &mut Option<::image::RgbImage>,
    ) -> Result<::image::RgbImage, e7_core::ports::CaptureError> {
        check_park_frame(self.0.grab_reusing(previous)?)
    }
    fn grab_preview(&mut self) -> Result<::image::RgbImage, e7_core::ports::CaptureError> {
        check_park_frame(self.0.preview(self.1)?)
    }
}

fn park_game(
    runner: &mut AutomationRunner,
    handle: u64,
) -> Result<e7_vision::park::ParkedWindow, String> {
    if runner.ctx.config.window.foreground_input {
        return Err("请切换为后台消息输入后再收起游戏".into());
    }
    let before = e7_vision::windows::window_identity(handle)?;
    let guard = e7_vision::park::ParkedWindow::park(handle as isize)?;
    if e7_vision::windows::window_identity(handle)? != before {
        return Err("收起后窗口尺寸、DPI 或身份变化，已取消".into());
    }
    let mut capture = ParkCapture(
        e7_vision::screen_share::ScreenShareCapture::new(handle),
        workspace::preview_dimensions(before.client_width, before.client_height),
    );
    let first = capture.grab().map_err(|e| e.message().to_owned())?;
    if first.dimensions() != (before.client_width, before.client_height) {
        return Err("窗口映射尺寸不一致".into());
    }
    runner.ctx.capture = Box::new(capture);
    Ok(guard)
}

fn restore_game(
    guard: &mut Option<e7_vision::park::ParkedWindow>,
    runner: &mut AutomationRunner,
    handle: u64,
) -> Result<(), String> {
    if let Some(window) = guard.as_mut() {
        window.restore()?;
        *guard = None;
        runner.ctx.capture = Box::new(e7_vision::WindowCapture::from_config(
            &runner.ctx.config,
            handle,
        ));
    }
    Ok(())
}

#[derive(Default)]
struct WindowOutage {
    last: Option<String>,
    count: usize,
}

impl WindowOutage {
    fn record(&mut self, message: String, logs: &mut Vec<LogLine>) {
        if self.last.as_ref() != Some(&message) {
            logs.push(LogLine::now(message.clone()));
            self.last = Some(message);
        }
        self.count += 1;
    }

    fn recovered(&mut self, logs: &mut Vec<LogLine>) {
        if self.last.take().is_some() {
            logs.push(LogLine::now(format!(
                "窗口已恢复，连续 {} 次无法获取画面",
                self.count
            )));
            self.count = 0;
        }
    }
}

impl RunnerShared {
    fn sync_audit(&mut self, source: &std::collections::VecDeque<ActionAuditEntry>) {
        // 同一轮可产生多条动作。只追加本轮新增的尾段，并同步环形队列淘汰的条数。
        let old = &mut self.action_audit;
        if old.len() == source.len() && old.last().map(|e| e.tick) == source.back().map(|e| e.tick)
        {
            return;
        }
        let start = old.last().map_or(0, |last| {
            source.partition_point(|entry| entry.tick <= last.tick)
        });
        if start > old.len() {
            old.clear();
            old.extend(source.iter().cloned());
            return;
        }
        old.drain(..old.len() - start);
        old.extend(source.range(start..).cloned());
    }
}

/// 在后台线程里驱动 runner，并把进度写回共享快照。
pub(super) fn spawn_runner(config: BotConfig, handle: Option<u64>, shared: Shared) {
    spawn_emergency_stop_monitor(shared.clone());
    std::thread::spawn(move || {
        let mut exit_guard = ThreadExitGuard::new(shared.clone());
        let fake_mode = config.fake_mode;
        let (mut runner, report) = match build_runner(config, handle) {
            Ok(built) => built,
            Err(error) => {
                let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
                state.running = false;
                state.last_error = Some(error.clone());
                state.finished = Some(format!("启动失败：{error}"));
                state.bump();
                exit_guard.disarm();
                return;
            }
        };
        if !report.is_empty() {
            let mut state = shared.lock().expect("runner shared lock");
            for line in report {
                state.logs.push(LogLine::now(line));
            }
            state.bump();
        }

        let mut unavailable = WindowOutage::default();
        let mut preview_at = Instant::now();
        let interval = if fake_mode {
            Duration::from_millis(60)
        } else {
            Duration::from_millis(140)
        };

        let mut guard = None;
        let hwnd = handle.unwrap_or_default();
        let mut gap = None;
        loop {
            let (requested, stopping, paused) = {
                let mut state = shared.lock().expect("runner shared lock");
                let requested = !fake_mode && state.park_requested && !state.stop_requested;
                state.parking = requested != guard.is_some();
                (requested, state.stop_requested, state.paused)
            };
            if requested != guard.is_some() {
                let result = if requested {
                    park_game(&mut runner, hwnd).map(|window| guard = Some(window))
                } else {
                    restore_game(&mut guard, &mut runner, hwnd)
                };
                let mut state = shared.lock().expect("runner shared lock");
                state.parked = guard.is_some();
                state.park_requested = state.parked;
                state.parking = false;
                state.preview = None;
                gap = None;
                let message = match result {
                    Ok(()) if requested => "游戏已收起，正在映射后台画面".to_owned(),
                    Ok(()) => "已还原游戏窗口".to_owned(),
                    Err(e) => {
                        state.paused = true;
                        state.last_error = Some(e.clone());
                        format!("窗口切换失败，已暂停：{e}")
                    }
                };
                state.logs.push(LogLine::now(message));
                state.bump();
                if !stopping {
                    continue;
                }
            }
            if stopping {
                break;
            }
            runner.set_paused(paused);
            if paused && guard.is_none() {
                std::thread::sleep(interval);
                continue;
            }
            if fake_mode {
                // 模拟模式没有真实耗时，人为推进时钟让最小等待/停滞计时可推进。
                runner.ctx.advance_clock_ms(200);
            }

            let tick_started = Instant::now();
            let previous_tick = runner.ctx.tick_count;
            let mut event = runner.tick();
            let parked = guard.is_some();
            let updated = runner.ctx.tick_count != previous_tick;
            // 正常识别只复用这一帧。纯等待或暂停时只取预览，不驱动状态机。
            let preview = if parked && !updated && matches!(event, RunnerEvent::Tick) {
                match runner.ctx.capture.grab_preview() {
                    Ok(frame) => thumbnail(&frame),
                    Err(error) => {
                        event = RunnerEvent::WindowUnavailable {
                            message: error.message().to_owned(),
                        };
                        None
                    }
                }
            } else if !fake_mode
                && updated
                && (parked || preview_at.elapsed() >= Duration::from_millis(450))
            {
                preview_at = Instant::now();
                runner.ctx.last_image.as_ref().and_then(thumbnail)
            } else {
                None
            };
            if parked && matches!(event, RunnerEvent::WindowUnavailable { .. }) {
                if gap.get_or_insert_with(Instant::now).elapsed() >= Duration::from_millis(600) {
                    event = RunnerEvent::Error {
                        reason: "收起后持续无新画面，停止操作并还原游戏".into(),
                    };
                }
            } else {
                gap = None;
            }
            if event.is_terminal()
                && let Err(e) = restore_game(&mut guard, &mut runner, hwnd)
            {
                event = RunnerEvent::Error {
                    reason: format!("还原游戏失败：{e}"),
                };
            }

            {
                let mut state = shared.lock().expect("runner shared lock");
                let delta = StatsDelta::between(&state.stats, runner.stats());
                state.stats.clone_from(runner.stats());
                if matches!(
                    event,
                    RunnerEvent::WindowUnavailable { .. } | RunnerEvent::Error { .. }
                ) {
                    state.preview = None;
                }
                if event.is_terminal() {
                    state.parked = guard.is_some();
                    state.park_requested = false;
                }
                if preview.is_some() && !event.is_terminal() {
                    state.preview = preview;
                }
                // 注意：**不要**在这里序列化动作审计。
                //
                // 早先这里每个 tick 都调 `runner.action_audit_json()`，把最多 256 条
                // 审计记录 pretty-print 成字符串，而 GUI 从来不读这个字段
                // （只有 CLI 的 `run --json` 用它，那条路径直接问 runner 要）。
                // 真实模式一轮 140ms、审计攒满后每条几十字节，等于每秒白做几 MB
                // 的 JSON 序列化，纯属给渲染线程添堵。
                // 转成中文给界面用。状态机的英文名是给日志/审计/工件用的稳定契约
                // （`ctx.last_state_name` 保持原样），这里只是「给人看」的那一份，
                // 界面四处（状态块 / 悬浮窗 / 诊断页）都读这个字段，所以在此一次转换。
                state.last_state =
                    e7_core::state_machine::state_label(runner.current_state().unwrap_or("-"))
                        .to_string();
                state.window_size = runner.ctx.actions.window_size();
                state.sync_audit(&runner.ctx.action_audit);
                if let Some(message) = runner.ctx.scan_message.take() {
                    state.logs.push(LogLine::now(message));
                }
                for message in delta.messages() {
                    state.logs.push(LogLine::now(message));
                }

                match event {
                    RunnerEvent::Stopped { reason } => {
                        // 转成中文再显示：`reason` 是稳定英文 key（Python 版也用它做
                        // 互操作），直接摆到界面上就是「已停止：mystic_target」这种
                        // 半截英文，既看不懂也不必要。
                        state.finished =
                            Some(format!("已停止：{}", runner.stop_description(&reason)));
                        break;
                    }
                    RunnerEvent::Error { reason } => {
                        state.last_error = Some(reason.clone());
                        state.finished = Some(format!("错误：{reason}"));
                        break;
                    }
                    RunnerEvent::WindowUnavailable { message } => {
                        unavailable.record(message, &mut state.logs);
                    }
                    RunnerEvent::Tick => unavailable.recovered(&mut state.logs),
                }
                state.bump();
            }

            if let Some(remaining) = interval.checked_sub(tick_started.elapsed()) {
                std::thread::sleep(remaining);
            }
        }
        drop(guard);
        let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
        state.running = false;
        if state.finished.is_none() {
            state.finished = Some("已请求停止".into());
        }
        state.parked = false;
        state.park_requested = false;
        state.parking = false;
        state.bump();
        exit_guard.disarm();
    });
}

/// 按模式装配 runner：模拟用假数据，真实接 Win32 截图 + 模板识别 + 原生输入 + OCR。
///
/// 第二个返回值是**动作点解析报告**，由调用方写进日志。GUI 里没有装 `log`
/// 后端（`log::info!` 不会出现在界面上），所以只能这样带出来。
pub(super) fn build_runner(
    config: BotConfig,
    handle: Option<u64>,
) -> Result<(AutomationRunner, Vec<String>), String> {
    if config.fake_mode {
        return Ok((
            AutomationRunner::new(
                config,
                Box::new(e7_vision::fake::ImageCapture::solid_frames(4, 40)),
                // 周期性产出目标：模拟运行的数字要一直长，否则看起来像卡死。
                Box::new(e7_vision::fake::FakeDetector::repeating(9)),
                Box::new(e7_vision::fake::FakeActions::default()),
            ),
            Vec::new(),
        ));
    }

    let handle = handle.ok_or_else(|| "真实模式需要先选择一个游戏窗口".to_string())?;
    let detector = e7_vision::ScannerDetector::embedded().map_err(|e| e.to_string())?;
    let actions = e7_vision::WindowActions::new(&config, handle)?;
    actions.prepare_input()?;
    // 启动时把动作点解析结果带出来：用户据此判断坐标是量的还是猜的。
    // 「比例兜底」占多数说明识别没命中，应该去看截图而不是直接开跑。
    let report = actions
        .resolution_report()
        .into_iter()
        .map(|(name, point, source)| match point {
            Some(point) => format!("动作点 {name}：{point:?}（{source}）"),
            None => format!("动作点 {name}：不可用（{source}）"),
        })
        .collect();
    // 采集方式读配置（capture.backend）：默认屏幕共享，原截图方式保留可切换。
    let capture = e7_vision::WindowCapture::from_config(&config, handle);
    Ok((
        AutomationRunner::new(
            config,
            Box::new(capture),
            Box::new(detector),
            Box::new(actions),
        ),
        report,
    ))
}

#[cfg(test)]
mod regression {
    use super::*;

    #[test]
    fn audit_tracks_multiple_entries_per_tick_and_eviction() {
        let mut state = RunnerShared::default();
        let mut source = std::collections::VecDeque::new();
        for tick in 0..300 {
            for i in 0..2 {
                if source.len() == 255 {
                    source.pop_front();
                }
                source.push_back(ActionAuditEntry {
                    tick,
                    operation_id: tick * 2 + i,
                    state: String::new(),
                    operation: String::new(),
                    result: String::new(),
                    detail: String::new(),
                    before_frame_hash: None,
                    after_frame_hash: None,
                });
            }
            state.sync_audit(&source);
            state.sync_audit(&source);
            assert!(
                state
                    .action_audit
                    .iter()
                    .map(|e| e.operation_id)
                    .eq(source.iter().map(|e| e.operation_id))
            );
        }
    }

    #[test]
    fn log_limit_keeps_newest_messages_when_many_arrive_at_once() {
        let mut logs = (0..MAX_LOG_LINES + 8)
            .map(|n| LogLine::now(n.to_string()))
            .collect();
        trim_logs(&mut logs);
        assert_eq!(logs.len(), MAX_LOG_LINES);
        assert_eq!(logs[0].message.as_ref(), "8");
    }

    #[test]
    fn restarting_does_not_rearm_a_previous_monitor() {
        let mut app = ShopBotApp::default();
        app.begin_run("第一轮");
        let old = app.shared.clone();
        old.lock().unwrap().running = false;
        app.begin_run("第二轮");
        assert!(!old.lock().unwrap().running);
        assert!(app.shared.lock().unwrap().running);
    }

    #[test]
    fn repeated_window_errors_are_coalesced_until_recovery() {
        let mut outage = WindowOutage::default();
        let mut logs = Vec::new();
        for _ in 0..500 {
            outage.record("窗口不可用".into(), &mut logs);
        }
        outage.recovered(&mut logs);
        outage.recovered(&mut logs);
        outage.record("窗口不可用".into(), &mut logs);
        assert_eq!(logs.len(), 3);
        assert!(logs[1].message.contains("500"));
    }
}
