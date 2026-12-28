use super::*;
use std::{
    io::{BufRead, BufReader},
    process::{ChildStdin, Command, Stdio},
    sync::mpsc,
};

fn journal() -> PathBuf {
    crate::app::default_profile_path().with_file_name("capture-hotspot.json")
}

// 只有当前实例持有输入管道。退出（包括异常结束）后，工作进程收到 EOF 并还原网络。
#[derive(Default)]
pub(super) struct Hotspot {
    input: Option<ChildStdin>,
    output: Option<mpsc::Receiver<String>>,
    clients: Option<u32>,
    detail: String,
    recover: bool,
    unavailable: bool,
    started: Option<Instant>,
    steps: Vec<(Duration, String)>,
}

impl Hotspot {
    pub(super) fn busy(&self) -> bool {
        self.output.is_some()
    }

    fn step(&mut self, label: &str) {
        let elapsed = self.started.get_or_insert_with(Instant::now).elapsed();
        self.steps.push((elapsed, label.to_owned()));
        self.detail = label.to_owned();
    }

    fn launch(&mut self) -> Result<(), String> {
        self.unavailable = false;
        self.steps.clear();
        self.started = None;
        self.step("检查本机代理通道");
        let path = journal();
        if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|_| "无法创建热点还原目录")?;
        }
        self.recover = path.exists();
        let root = std::env::var_os("SystemRoot").ok_or("手机热点需要 Windows")?;
        let mut command = Command::new(
            PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe"),
        );
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        if self.recover {
            command.env("E7_HOTSPOT_RECOVER", "1");
        } else {
            command.env_remove("E7_HOTSPOT_RECOVER");
        }
        let mut child = command
            .env("E7_HOTSPOT_STATE", path)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                include_str!("hotspot.ps1"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("无法启动系统热点服务：{e}"))?;
        let input = child.stdin.take();
        let stdout = child.stdout.take().expect("已配置输出管道");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                // 脚本发出最终状态后还需释放互斥锁，等进程退出再通知界面。
                if line.starts_with("off ")
                    || line.starts_with("error ")
                    || line.starts_with("unavailable ")
                {
                    let _ = child.wait();
                    let _ = tx.send(line);
                    return;
                }
                let _ = tx.send(line);
            }
            let _ = child.wait();
        });
        self.input = input;
        self.output = Some(rx);
        if self.recover {
            self.step("读取上次网络还原记录");
        }
        Ok(())
    }

    pub(super) fn stop(&mut self) {
        if self.input.take().is_none() {
            return;
        }
        self.clients = None;
        self.steps.clear();
        self.started = None;
        self.step("已请求停止，等待当前操作结束");
    }

    fn update_line(&mut self, line: &str) -> Option<(Notice, String)> {
        let (kind, body) = line.split_once(' ')?;
        match kind {
            "restore" => {
                if self.input.take().is_some() {
                    self.clients = None;
                }
                self.recover = true;
                self.step(body);
            }
            "progress" if self.input.is_some() || self.recover => self.step(body),
            "on" if self.input.is_some() => {
                let (count, info) = body.split_once(' ')?;
                let first = self.clients.is_none();
                self.clients = Some(count.parse().ok()?);
                if first {
                    self.step("热点已开启");
                }
                self.detail = format!(
                    "{info} · 已连接 {count} 台\n密码见 Windows 设置 → 网络和 Internet → 移动热点。手机关闭加速器，连接热点后用百里直连采集，使用完毕后点击「关闭热点」还原网络。"
                );
                if first {
                    return Some((Notice::Success, format!("热点已开启 · {info}")));
                }
            }
            "unavailable" => {
                let cancelled = self.input.is_none();
                *self = Self::default();
                if cancelled {
                    return Some((Notice::Success, "已取消开启".into()));
                }
                self.unavailable = true;
                self.detail = body.into();
            }
            "off" | "error" => {
                if kind == "error" {
                    self.input = None;
                    self.output = None;
                    self.clients = None;
                    self.recover = journal().exists();
                    self.detail = body.to_owned();
                    return Some((Notice::Failure, body.into()));
                }
                *self = Self::default();
                return Some((Notice::Success, body.into()));
            }
            _ => (),
        }
        None
    }

    fn poll(&mut self) -> Option<(Notice, String)> {
        loop {
            match self.output.as_ref()?.try_recv() {
                Ok(line) => {
                    if let Some(note) = self.update_line(&line) {
                        return Some(note);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    return self
                        .update_line("error 热点服务异常结束，请检查代理工具和系统移动热点");
                }
            }
        }
    }

    pub(super) fn button(&self) -> Element<'_, Message> {
        let label = match (
            self.busy(),
            self.input.is_some(),
            self.clients,
            self.recover,
        ) {
            (false, _, _, true) => "重试还原",
            (false, ..) => "手机热点",
            (true, false, ..) | (true, _, _, true) => "还原中…",
            (_, _, Some(_), _) => "热点已开启",
            _ => "开启热点中…",
        };
        let event = if self.busy() {
            Event::HotspotOpen
        } else {
            Event::HotspotToggle
        };
        let kind = if self.busy() || self.recover {
            ButtonKind::Info
        } else {
            ButtonKind::Secondary
        };
        let button = button(
            container(
                text(label)
                    .size(12)
                    .align_x(iced::alignment::Horizontal::Center),
            )
            .center_x(Length::Fill),
        )
        .width(86)
        .padding([4, 6])
        .on_press(action(event))
        .style(move |_, status| epic::button_style(kind, status));
        if self.detail.is_empty() {
            button.into()
        } else {
            tooltip(
                button,
                container(
                    text(self.detail.clone())
                        .size(12)
                        .wrapping(text::Wrapping::WordOrGlyph),
                )
                .max_width(280),
                tooltip::Position::Bottom,
            )
            .gap(8)
            .padding(8)
            .delay(HINT_DELAY)
            .snap_within_viewport(true)
            .style(epic::well_style)
            .into()
        }
    }
}

impl Fitting {
    pub(in crate::ui::main_window) fn recover_hotspot(&mut self) {
        if journal().exists() {
            self.toggle_hotspot();
        }
    }
    pub(in crate::ui::main_window) fn stop_hotspot(&mut self) {
        if self.hotspot.busy() {
            self.hotspot.stop();
        }
    }
    pub(super) fn toggle_hotspot(&mut self) {
        if self.hotspot.busy() {
            if !self.hotspot.recover {
                self.hotspot.stop();
            }
        } else if let Err(error) = self.hotspot.launch() {
            self.hotspot.detail = error.clone();
            self.notify(Notice::Failure, error);
        }
    }
    pub(super) fn poll_hotspot(&mut self) -> bool {
        let Some((kind, message)) = self.hotspot.poll() else {
            return false;
        };
        let closed = matches!(kind, Notice::Success) && !self.hotspot.busy();
        self.notify(kind, message);
        closed
    }
}

impl ShopBotApp {
    pub(in crate::ui::main_window) fn gear_hotspot(&self) -> Element<'_, Message> {
        use iced::widget::column;
        let h = &self.fitting.hotspot;
        if h.unavailable || (h.busy() && h.input.is_some() && !h.recover && h.steps.len() == 1) {
            let mut body = column![text(&h.detail).size(14).align_x(Center).width(Length::Fill),]
                .spacing(16)
                .align_x(Center);
            let actions = if h.unavailable {
                row![
                    action_button("关闭", Message::Dismiss, ButtonKind::Secondary),
                    action_button(
                        "重新检测",
                        action(Event::HotspotToggle),
                        ButtonKind::Primary,
                    ),
                ]
                .spacing(10)
                .align_y(Center)
            } else {
                row![
                    action_button("收起", Message::Dismiss, ButtonKind::Secondary),
                    action_button("取消开启", action(Event::HotspotToggle), ButtonKind::Danger,),
                ]
                .spacing(10)
                .align_y(Center)
            };
            body = body.push(actions);
            return container(body)
                .padding(24)
                .width(Length::Fill)
                .center_x(Length::Fill)
                .style(epic::group_style)
                .into();
        }
        let closing = h.recover || h.input.is_none();
        let pending = h.busy() && h.clients.is_none();
        let status = match (h.busy(), closing, h.clients) {
            (false, ..) => "操作失败",
            (_, true, _) => "正在还原网络",
            (_, _, Some(_)) => "已开启",
            _ => "正在开启",
        };
        let mut header = row![
            text("手机热点").size(17).font(title_font()),
            motion::change(
                status,
                0,
                text(status)
                    .size(14)
                    .color(if h.busy() { epic::BLUE } else { epic::RED })
            ),
            Space::new().width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Center);
        if pending && let Some(start) = h.started {
            header = header.push(
                text(format!("已用 {:.1} 秒", start.elapsed().as_secs_f32()))
                    .size(13)
                    .color(epic::MUTED),
            );
        }
        let mut timeline = column![].spacing(8);
        for (i, (at, label)) in h.steps.iter().enumerate() {
            let active = pending && i + 1 == h.steps.len();
            let color = if active { epic::BLUE } else { epic::MUTED };
            timeline = timeline.push(
                row![
                    text(format!("{:.1} 秒", at.as_secs_f32()))
                        .width(64)
                        .size(12)
                        .color(epic::MUTED),
                    motion::mark(
                        i,
                        active,
                        text(if active { "进行中" } else { "·" })
                            .width(44)
                            .size(12)
                            .color(color)
                    ),
                    text(label).size(13).width(Length::Fill),
                ]
                .align_y(Center),
            );
        }
        let mut body = column![header, separator(), timeline].spacing(12);
        if !pending {
            body = body.push(motion::change(
                &h.detail,
                1,
                text(&h.detail)
                    .size(13)
                    .color(if h.busy() { epic::MUTED } else { epic::RED }),
            ));
        }
        let mut footer = row![
            Space::new().width(Length::Fill),
            action_button(
                if h.busy() { "收起" } else { "关闭" },
                Message::Dismiss,
                ButtonKind::Secondary
            ),
        ]
        .spacing(8)
        .align_y(Center);
        if !h.busy() || !closing {
            let (label, kind) = match (h.busy(), h.clients, h.recover) {
                (false, _, true) => ("重试还原", ButtonKind::Primary),
                (false, ..) => ("重新开启", ButtonKind::Primary),
                (_, Some(_), _) => ("关闭热点", ButtonKind::Danger),
                _ => ("取消开启", ButtonKind::Danger),
            };
            footer = footer.push(action_button(label, action(Event::HotspotToggle), kind));
        }
        container(
            column![
                scrollable(body)
                    .direction(slim_scroll())
                    .style(epic::scrollable_style)
                    .height(Length::Fill),
                separator(),
                footer
            ]
            .spacing(12),
        )
        .padding(20)
        .width(Length::Fill)
        .style(epic::group_style)
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_ignores_late_ready_and_waits_for_cleanup() {
        let (tx, rx) = mpsc::channel();
        let mut state = Hotspot {
            output: Some(rx),
            ..Hotspot::default()
        };
        state.stop();
        tx.send("on 1 My Wi-Fi · 测试节点".into()).unwrap();
        assert!(state.poll().is_none());
        assert!(state.busy() && state.clients.is_none());
        tx.send("off 已还原".into()).unwrap();
        assert_eq!(state.poll().unwrap().1, "已还原");
        assert!(!state.busy());
    }

    #[test]
    fn worker_disconnect_is_not_success() {
        let mut state = Hotspot {
            output: Some(mpsc::channel().1),
            ..Hotspot::default()
        };
        assert!(matches!(state.poll(), Some((Notice::Failure, _))));
        assert!(!state.busy());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "需要 Clash Verge 和可用的 Windows 热点，会临时切换网络"]
    fn hotspot_windows_live() {
        assert!(!journal().exists());
        let mut state = Hotspot::default();
        state.launch().unwrap();
        let start = Instant::now();
        let mut connected = false;
        while state.busy() {
            if let Some((Notice::Failure, message)) = state.poll() {
                panic!("{message}")
            }
            if state.clients.is_some() {
                connected = true;
                state.stop();
            }
            assert!(start.elapsed() < Duration::from_secs(100));
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(connected && !journal().exists());
    }
}
