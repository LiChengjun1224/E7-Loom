use super::*;
use iced::Alignment::Center;
use iced::widget::column;

/// 同一缩放系数约束两条边，避免竖屏或方形窗口被压成横屏。
pub(super) fn preview_dimensions(width: u32, height: u32) -> (u32, u32) {
    let scale = (640.0 / f64::from(width.max(1)))
        .min(480.0 / f64::from(height.max(1)))
        .min(1.0);
    let scaled = |side: u32| (f64::from(side) * scale).round().max(1.0) as u32;
    (scaled(width), scaled(height))
}

fn tool(code: char, label: &'static str, message: Message) -> Element<'static, Message> {
    tooltip(
        button(glyph(code, 16.0))
            .on_press(message)
            .padding(7)
            .style(|_, status| epic::button_style(ButtonKind::Ghost, status)),
        text(label).size(12),
        tooltip::Position::Bottom,
    )
    .delay(epic::TIP_ICON)
    .style(epic::well_style)
    .padding(7)
    .into()
}

fn switch(
    label: &str,
    value: bool,
    enabled: bool,
    change: impl Fn(bool) -> Message + 'static,
) -> Element<'static, Message> {
    row![
        text(label.to_owned())
            .size(13)
            .color(if enabled { epic::TEXT } else { epic::SUBTLE })
            .width(Length::Fill),
        motion::toggle(
            value,
            toggler(value)
                .size(19)
                .on_toggle_maybe(enabled.then_some(change))
        )
    ]
    .align_y(Center)
    .padding([3, 0])
    .into()
}

impl ShopBotApp {
    pub(super) fn view_diagnostics(&self) -> Element<'_, Message> {
        let report = self.doctor_report.as_ref();
        let connected = self.selected_window.is_some();
        let conclusion = if self.is_running {
            "任务运行中，请先停止后再检查"
        } else if self.preview_busy {
            "检查中…"
        } else if !connected {
            "尚未绑定游戏窗口"
        } else {
            report
                .map(|item| item.conclusion.as_str())
                .unwrap_or("等待检查")
        };
        let action = if connected {
            "只读检查"
        } else {
            "选择窗口"
        };
        let mut rows = column![
            row![
                text(conclusion)
                    .color(if connected && report.is_some_and(|item| item.failed > 0) {
                        epic::RED
                    } else {
                        epic::TEXT
                    })
                    .size(16)
                    .width(Length::Fill),
                icon_action('\u{e257}', action, Message::Preview, ButtonKind::Primary)
                    .on_press_maybe(
                        (!self.preview_busy && !self.is_running).then_some(Message::Preview)
                    )
            ]
            .align_y(Center)
            .spacing(10),
            separator()
        ]
        .spacing(17);
        for (index, label) in ["游戏窗口", "输入权限", "画面采集", "任务识别"]
            .into_iter()
            .enumerate()
        {
            let check =
                report.and_then(|report| report.checks.iter().find(|item| item.name == label));
            let color = match check.map(|item| item.status.as_str()) {
                Some("pass") => epic::GREEN,
                Some("warning") => epic::GOLD,
                Some("fail") => epic::RED,
                _ => epic::SUBTLE,
            };
            let detail = check.map(|item| item.detail.as_str()).unwrap_or("未检查");
            rows = rows.push(motion::change(
                (detail, check.map(|item| item.status.as_str())),
                index,
                row![
                    dot(color, 7.0),
                    text(label).size(14).width(116),
                    text(detail).size(13).color(epic::MUTED).width(Length::Fill)
                ]
                .align_y(Center)
                .spacing(14),
            ));
        }
        let mut actions = row![
            icon_action(
                '\u{e464}',
                "导出诊断包",
                Message::ExportDiagnostics,
                ButtonKind::Secondary
            )
            .padding([7, 14])
            .on_press_maybe((!self.export_busy).then_some(Message::ExportDiagnostics))
        ]
        .spacing(10)
        .align_y(Center);
        if self.export_report.is_some() {
            actions = actions.push(action_button_sized(
                "打开目录",
                Message::OpenExport,
                ButtonKind::Info,
                13.,
                [7, 14],
            ));
        }
        let mut content = rows.push(separator()).push(actions);
        if !self.diagnostics_message.is_empty() {
            content = content.push(text(&self.diagnostics_message).size(12).color(epic::MUTED));
        }
        let body = scrollable(content.padding([8, 4]))
            .direction(epic::slim_scroll())
            .height(Length::Fill)
            .style(epic::scrollable_style);
        panel_frame("运行诊断", self.task_name().to_owned(), body.into())
    }
    pub(super) fn view_stats(&self) -> Element<'_, Message> {
        let live = self.is_running && !self.fake_mode;
        let mapping = self.selected_window.filter(|_| {
            !self.fake_mode && self.main_hwnd != 0 && self.panel.is_none() && !self.mirror_failed
        });
        let preview: Element<'_, Message> = match (mapping, &self.preview) {
            #[cfg(windows)]
            (Some(source), _) => Element::new(mirror::Mirror {
                destination: self.main_hwnd,
                source,
            }),
            (_, Some(frame)) => image(frame.clone())
                .content_fit(iced::ContentFit::Contain)
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            (_, None) if self.mirror_failed => {
                text("窗口映射不可用").size(14).color(epic::MUTED).into()
            }
            (_, None) if live => text("等待游戏画面").size(14).color(epic::MUTED).into(),
            (_, None) => image(self.assets.lobby.clone())
                .content_fit(iced::ContentFit::Cover)
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
        };
        let control = if live && !self.forge_mode {
            let shared = self.shared.lock().expect("runner shared lock");
            let label = match (shared.parked, shared.park_requested) {
                (false, false) => "收起游戏",
                (false, true) => "正在收起",
                (true, true) => "还原游戏",
                (true, false) => "正在还原",
            };
            let enabled =
                shared.running && !shared.stop_requested && shared.park_requested == shared.parked;
            let btn = action_button(label, Message::TogglePark, ButtonKind::Secondary)
                .on_press_maybe(enabled.then_some(Message::TogglePark));
            if !shared.parked && !shared.park_requested {
                tip(
                    btn,
                    "移至屏幕边缘留 1 像素后台刷店（勿点最小化）",
                    tooltip::Position::Bottom,
                )
            } else {
                btn.into()
            }
        } else {
            tip(
                icon_action(
                    '\u{e53b}',
                    "只读预览",
                    Message::Preview,
                    ButtonKind::Secondary,
                )
                .on_press_maybe(
                    (!self.preview_busy && !self.is_running).then_some(Message::Preview),
                ),
                "仅截取识别当前画面，不发送点击操作",
                tooltip::Position::Bottom,
            )
        };
        let source = if mapping.is_some() {
            "实时映射"
        } else if self.preview_busy {
            "截图中"
        } else if self.preview.is_none() {
            if live {
                "暂无画面"
            } else if self.fake_mode {
                "模拟数据"
            } else if self.selected_window.is_none() {
                "未连接"
            } else {
                "未预览"
            }
        } else {
            "画面快照"
        };
        let snapshot = column![
            row![
                glyph(self.task_icon(), 21.0).color(epic::GOLD),
                text(self.task_name()).size(19).font(title_font()),
                Space::new().width(Length::Fill),
                glyph('\u{e24f}', 15.0).color(epic::SUBTLE),
                text(format_duration(self.elapsed))
                    .size(13)
                    .color(epic::MUTED)
            ]
            .align_y(Center)
            .spacing(9),
            container(preview)
                .center(Length::Fill)
                .clip(true)
                .style(epic::well_style),
            row![
                dot(
                    if mapping.is_some() || self.preview.is_some() {
                        epic::GREEN
                    } else {
                        epic::SUBTLE
                    },
                    6.0
                ),
                text(source).size(12).color(epic::MUTED),
                text(self.last_state.trim_matches('-'))
                    .size(12)
                    .color(epic::MUTED)
                    .width(Length::Fill),
                control
            ]
            .align_y(Center)
            .spacing(8)
        ]
        .spacing(8)
        .width(Length::FillPortion(3));
        let stats = &self.stats;
        let unit = if self.forge_mode {
            if self.fake_mode {
                "模拟 · 次"
            } else {
                "次"
            }
        } else if self.fake_mode {
            "模拟 · 个"
        } else {
            "个"
        };
        let mut values = column![section_label("本次统计", Some(unit))].spacing(12);
        let metric = |icon: Element<'static, Message>, label: &'static str, value: String| {
            row![
                container(icon).center_x(36).center_y(36),
                text(label).size(13).color(epic::MUTED).width(Length::Fill),
                motion::change(&value, 0, text(value.clone()).font(title_font()).size(16))
            ]
            .align_y(Center)
            .spacing(9)
        };
        let asset = |handle: &image::Handle| image(handle.clone()).width(34).height(34).into();
        let symbol = |code| {
            container(glyph(code, 18.0).color(epic::GOLD))
                .center(32)
                .style(|_| epic::tile_style(epic::GOLD))
                .into()
        };
        if self.forge_mode {
            let metrics = self.metrics;
            values = values
                .push(metric(
                    symbol('\u{e0f0}'),
                    "升级点击",
                    metrics.upgrades.to_string(),
                ))
                .push(metric(
                    symbol('\u{e1b4}'),
                    "FEVER 点击",
                    metrics.fevers.to_string(),
                ))
                .push(metric(
                    symbol('\u{e1d0}'),
                    "任务点击",
                    metrics.claims.to_string(),
                ))
                .push(separator())
                .push(metric(
                    symbol('\u{e266}'),
                    "活动仓库",
                    metrics
                        .bag
                        .map(|(count, max)| format!("{count}/{max}"))
                        .unwrap_or_else(|| "未读取".into()),
                ))
                .push(metric(
                    symbol('\u{e09b}'),
                    "已售批次",
                    metrics.sales.to_string(),
                ))
                .push(metric(
                    symbol('\u{e1ff}'),
                    "突破胜 / 负",
                    format!("{} / {}", metrics.wins, metrics.losses),
                ));
        } else {
            values = values
                .push(metric(
                    asset(&self.assets.mystic),
                    "神秘奖牌",
                    grouped(u64::from(stats.mystic_purchases) * 50),
                ))
                .push(metric(
                    asset(&self.assets.covenant),
                    "圣约书签",
                    grouped(u64::from(stats.covenant_purchases) * 5),
                ))
                .push(metric(
                    asset(&self.assets.friendship),
                    "友情书签",
                    stats.friendship_purchases.to_string(),
                ))
                .push(separator())
                .push(metric(
                    symbol('\u{e148}'),
                    "商店刷新",
                    stats.refreshes.to_string(),
                ))
                .push(metric(
                    asset(&self.assets.skystone),
                    "天空石消耗",
                    grouped(stats.skystones_used.into()),
                ))
                .push(metric(
                    asset(&self.assets.gold),
                    if stats.friendship_purchases > 0 {
                        "金币 · 不含友情"
                    } else {
                        "预计金币"
                    },
                    grouped(stats.gold_spent()),
                ));
        }
        let summary = row![
            motion::change(self.forge_mode, 1, snapshot),
            container(Space::new().height(Length::Fill).width(1)).style(epic::divider_style),
            motion::change(self.forge_mode, 3, values.width(Length::FillPortion(2)))
        ]
        .spacing(12)
        .height(Length::FillPortion(3));
        let recent = self
            .logs
            .iter()
            .rev()
            .take(COMPACT_LOG_LINES)
            .enumerate()
            .map(|(i, line)| {
                if i == 0 {
                    motion::change((&line.stamp, &line.message), 0, log_entry(line))
                } else {
                    log_entry(line)
                }
            });
        let logs: Element<'_, Message> = if self.logs.is_empty() {
            container(text("暂无运行记录").size(13).color(epic::SUBTLE))
                .center(Length::Fill)
                .into()
        } else {
            scrollable(
                Column::with_children(recent)
                    .spacing(9)
                    .padding(iced::Padding::ZERO.left(4).right(12))
                    .width(Length::Fill),
            )
            .direction(epic::slim_scroll())
            .style(epic::scrollable_style)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        };
        let footer = column![
            row![
                glyph('\u{e185}', 17.0).color(epic::MUTED),
                text("运行记录").size(14).font(title_font()),
                text(self.finish_detail.as_deref().unwrap_or_default())
                    .size(12)
                    .color(epic::MUTED)
                    .width(Length::Fill),
                icon_action(
                    '\u{e038}',
                    "运行诊断",
                    Message::ShowDiagnostics,
                    ButtonKind::Ghost
                )
                .padding([5, 8]),
                tool('\u{e116}', "全部日志", Message::ShowLogDetails)
            ]
            .align_y(Center)
            .spacing(10),
            logs
        ]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::FillPortion(2));
        column![summary, separator(), footer]
            .spacing(10)
            .height(Length::Fill)
            .into()
    }

    pub(super) fn view_overlay(&self) -> Element<'_, Message> {
        let accent = self.status_color();
        if self.overlay_ball {
            return container(
                column![
                    glyph(self.task_icon(), 23.0).color(accent),
                    text(if self.paused {
                        "暂停"
                    } else if self.is_running {
                        if self.fake_mode {
                            "模拟"
                        } else {
                            "运行中"
                        }
                    } else {
                        "就绪"
                    })
                    .size(11)
                ]
                .align_x(Center)
                .spacing(4),
            )
            .center(Length::Fill)
            .style(move |_| epic::ball_style(accent))
            .into();
        }
        let title = row![
            glyph(self.task_icon(), 17.0).color(epic::GOLD),
            text(if self.forge_mode { "打铁" } else { "商店" })
                .font(title_font())
                .size(14),
            dot(accent, 6.0),
            motion::change(
                &self.status,
                0,
                text(if self.fake_mode && self.is_running && !self.paused {
                    "模拟中"
                } else {
                    &self.status
                })
                .size(11)
                .color(accent)
            ),
            Space::new().width(Length::Fill),
            text(format_duration(self.elapsed))
                .size(12)
                .color(epic::MUTED),
            tool('\u{e071}', "收起", Message::SetOverlayBall(true)),
            tool('\u{e3b2}', "隐藏悬浮窗", Message::HideOverlay)
        ]
        .align_y(Center)
        .spacing(6);
        let summary = if self.forge_mode {
            row![
                overlay_metric("升级点击", self.metrics.upgrades.to_string(), epic::TEXT),
                overlay_metric("已售批次", self.metrics.sales.to_string(), epic::GOLD),
                overlay_metric("突破成功", self.metrics.wins.to_string(), epic::BLUE)
            ]
        } else {
            let count = |icon: &image::Handle, quantity: u64| {
                container(
                    row![
                        image(icon.clone()).width(26).height(26),
                        motion::change(
                            quantity,
                            0,
                            text(grouped(quantity)).font(title_font()).size(15)
                        )
                    ]
                    .align_y(Center)
                    .spacing(5),
                )
                .center_x(Length::Fill)
                .height(42)
                .align_y(Center)
                .style(epic::group_style)
            };
            row![
                count(
                    &self.assets.mystic,
                    u64::from(self.stats.mystic_purchases) * 50
                ),
                count(
                    &self.assets.covenant,
                    u64::from(self.stats.covenant_purchases) * 5
                ),
                count(&self.assets.skystone, u64::from(self.stats.skystones_used))
            ]
        };
        let (label, ratio) = if self.forge_mode {
            self.metrics
                .bag
                .map(|(used, max)| {
                    (
                        format!("仓库 {used}/{max}"),
                        used as f32 / max.max(1) as f32,
                    )
                })
                .unwrap_or(("仓库未读取".into(), 0.0))
        } else {
            let budget = self.refresh_budget();
            if budget == 0 {
                ("仅当前货架".into(), 0.0)
            } else {
                (
                    format!("刷新 {}/{budget}", self.stats.refreshes),
                    self.stats.refreshes as f32 / budget as f32,
                )
            }
        };
        let bar = row![
            text(label).color(epic::MUTED).size(11),
            motion::progress(ratio, 4.)
        ]
        .align_y(Center)
        .spacing(10);
        mouse_area(
            container(
                column![
                    title,
                    summary.spacing(8),
                    bar,
                    Space::new().height(Length::Fill),
                    self.controls()
                ]
                .padding([9, 14])
                .spacing(5),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| epic::overlay_card_style()),
        )
        .on_press(Message::DragOverlay)
        .into()
    }

    fn refresh_budget(&self) -> u32 {
        self.build_stop_conditions()
            .refresh_budget(self.config.profile.refresh_cost_skystones)
    }
    fn task_name(&self) -> &'static str {
        if self.forge_mode {
            "阿蒂娜的铁匠之路"
        } else {
            "秘密商店"
        }
    }
    fn task_icon(&self) -> char {
        if self.forge_mode {
            '\u{e585}'
        } else {
            '\u{e3e8}'
        }
    }

    fn controls(&self) -> Element<'_, Message> {
        let command = |icon, label: &'static str, kind, message| -> Element<'static, Message> {
            button(
                container(
                    row![
                        motion::mark((), icon, glyph(icon, 16.0)),
                        text(label).font(title_font()).size(14)
                    ]
                    .spacing(8)
                    .align_y(Center),
                )
                .center_x(Length::Fill),
            )
            .on_press_maybe(message)
            .padding([10, 8])
            .width(Length::Fill)
            .style(move |_, status| epic::button_style(kind, status))
            .into()
        };
        if self.is_running {
            row![
                command(
                    if self.paused { '\u{e140}' } else { '\u{e132}' },
                    if self.paused { "继续" } else { "暂停" },
                    ButtonKind::Secondary,
                    Some(Message::TogglePause)
                ),
                command('\u{e16b}', "停止", ButtonKind::Danger, Some(Message::Stop))
            ]
            .spacing(9)
            .into()
        } else if !self.fake_mode && self.selected_window.is_none() {
            command(
                '\u{e121}',
                "连接游戏",
                ButtonKind::Primary,
                Some(Message::ShowWindowPicker),
            )
        } else if self.needs_elevation() {
            command(
                '\u{e121}',
                "以管理员身份重启助手",
                ButtonKind::Primary,
                self.can_restart_elevated()
                    .then_some(Message::RestartElevated),
            )
        } else {
            let label = if self.fake_mode {
                "开始模拟"
            } else if self.forge_mode {
                "开始打铁"
            } else if self.build_stop_conditions().max_refreshes == Some(0) {
                "扫描当前货架"
            } else {
                "开始刷店"
            };
            command(
                '\u{e140}',
                label,
                ButtonKind::Primary,
                (!self.preview_busy && self.validation_error().is_none()).then_some(Message::Start),
            )
        }
    }

    pub(super) fn view_sidebar(&self) -> Element<'_, Message> {
        let idle = !self.is_running && !self.preview_busy;
        let task = |forge, code, label: &'static str| {
            let active = self.forge_mode == forge;
            button(
                container(
                    row![glyph(code, 17.0), text(label).size(14).font(title_font())]
                        .align_y(Center)
                        .spacing(7),
                )
                .center_x(Length::Fill),
            )
            .width(Length::Fill)
            .padding([12, 0])
            .on_press_maybe(idle.then_some(Message::ForgeMode(forge)))
            .style(move |_, status| epic::list_item_style(active, status))
        };
        let window = self
            .windows
            .iter()
            .find(|item| Some(item.handle) == self.selected_window);
        let title = window
            .map(|item| match item.client {
                e7_vision::windows::ClientKind::Stove => "STOVE · 第七史诗".to_owned(),
                _ => item.title.chars().take(13).collect(),
            })
            .unwrap_or_else(|| "选择游戏窗口".into());
        let details = window
            .map(|item| {
                format!(
                    "{} × {}  ·  {}",
                    item.client_width,
                    item.client_height,
                    if self.config.window.foreground_input {
                        "前台鼠标"
                    } else {
                        "后台消息"
                    }
                )
            })
            .unwrap_or_else(|| "STOVE  /  模拟器".to_owned());
        let device = button(
            row![
                glyph('\u{e121}', 19.0).color(epic::MUTED),
                column![
                    motion::change(&title, 0, text(title.clone()).size(13)),
                    motion::change(
                        &details,
                        1,
                        text(details.clone()).size(11).color(epic::SUBTLE)
                    )
                ]
                .spacing(3)
                .width(Length::Fill),
                glyph('\u{e071}', 15.0)
            ]
            .spacing(12)
            .align_y(Center),
        )
        .padding([11, 13])
        .width(Length::Fill)
        .on_press_maybe(idle.then_some(Message::ShowWindowPicker))
        .style(|_, status| epic::button_style(ButtonKind::Secondary, status));
        let settings = if self.forge_mode {
            self.forge_settings(idle)
        } else {
            self.shop_settings(idle)
        };
        let note = if let Some(error) = self.validation_error() {
            text(error).color(epic::RED)
        } else if self.fake_mode {
            text("模拟数据 · 不操作游戏").color(epic::BLUE)
        } else if self.needs_elevation() {
            text(if self.export_busy || self.fitting.busy_for_restart() {
                "请先结束抓包或等待后台任务完成"
            } else {
                "游戏权限更高 · 重启后需手动开始"
            })
            .color(epic::GOLD)
        } else if self.forge_mode {
            text(if self.forge.sell.is_some() {
                "允许一键出售活动装备"
            } else {
                "活动装备不出售"
            })
            .color(if self.forge.sell.is_some() {
                epic::RED
            } else {
                epic::MUTED
            })
        } else {
            let budget = self.refresh_budget();
            text(if budget == 0 {
                "仅当前货架 · 不消耗天空石".into()
            } else {
                format!(
                    "最多刷新 {budget} 次 · {} 天空石",
                    u64::from(budget) * u64::from(self.config.profile.refresh_cost_skystones)
                )
            })
            .color(epic::GOLD)
        };
        column![
            motion::tabs(
                usize::from(self.forge_mode),
                row![
                    task(false, '\u{e3e8}', "秘密商店"),
                    task(true, '\u{e585}', "打铁活动")
                ]
                .spacing(8)
            ),
            device,
            separator(),
            scrollable(motion::slide(usize::from(self.forge_mode), settings))
                .direction(epic::slim_scroll())
                .style(epic::scrollable_style)
                .height(Length::Fill),
            separator(),
            switch("模拟运行", self.fake_mode, idle, Message::ToggleFakeMode),
            motion::change((self.forge_mode, self.fake_mode), 1, note.size(12)),
            self.controls(),
        ]
        .spacing(14)
        .padding([16, 20])
        .height(Length::Fill)
        .into()
    }

    fn shop_settings(&self, idle: bool) -> Element<'_, Message> {
        let mut choices = row![].spacing(6);
        let refreshes_trimmed = self.max_refreshes.trim();
        let skystones_trimmed = self.max_skystones.trim();
        for preset in [
            RefreshPreset::Refreshes(100),
            RefreshPreset::Refreshes(300),
            RefreshPreset::Skystones(1000),
            RefreshPreset::Skystones(3000),
        ] {
            let (selected, label): (bool, Element<'_, Message>) = match preset {
                RefreshPreset::Refreshes(amount) => (
                    refreshes_trimmed == amount.to_string() && skystones_trimmed.is_empty(),
                    text(format!("{amount}次"))
                        .size(12)
                        .center()
                        .width(Length::Fill)
                        .into(),
                ),
                RefreshPreset::Skystones(stones) => (
                    skystones_trimmed == stones.to_string() && refreshes_trimmed.is_empty(),
                    container(
                        row![
                            text(stones.to_string()).size(12),
                            image(self.assets.skystone.clone()).width(14).height(14),
                        ]
                        .spacing(2)
                        .align_y(Center),
                    )
                    .center_x(Length::Fill)
                    .into(),
                ),
            };
            choices = choices.push(
                button(label)
                    .width(Length::Fill)
                    .padding([7, 2])
                    .on_press_maybe(idle.then_some(Message::ApplyRefreshPreset(preset)))
                    .style(move |_, status| epic::list_item_style(selected, status)),
            );
        }
        column![
            section_label("刷新预算", None),
            choices,
            labeled_input(
                "最多刷新",
                &self.max_refreshes,
                Message::MaxRefreshesChanged,
                idle
            ),
            labeled_input(
                "天空石上限",
                &self.max_skystones,
                Message::MaxSkystonesChanged,
                idle && self.max_refreshes.trim().parse::<u32>().ok() != Some(0)
            ),
            separator(),
            section_label("购买目标", Some("任一达标即停")),
            labeled_input(
                "神秘奖牌 · 组",
                &self.mystic_target,
                Message::MysticTargetChanged,
                idle
            ),
            labeled_input(
                "圣约书签 · 组",
                &self.covenant_target,
                Message::CovenantTargetChanged,
                idle
            ),
            switch(
                "额外购买友情书签",
                self.config.profile.buy_friendship,
                idle,
                Message::ToggleFriendship
            ),
        ]
        .spacing(10)
        .padding([0, 3])
        .into()
    }

    fn forge_settings(&self, idle: bool) -> Element<'_, Message> {
        let mut settings = column![section_label("自动锻造", None)]
            .spacing(16)
            .padding([0, 3]);
        for (label, value, setting) in [
            ("能力升级", self.forge.upgrade, ForgeSetting::Upgrade),
            ("开启 FEVER", self.forge.fever, ForgeSetting::Fever),
            ("领取任务银币", self.forge.claim, ForgeSetting::Claim),
            ("级别突破", self.forge.challenge, ForgeSetting::Challenge),
        ] {
            settings = settings.push(switch(label, value, idle, move |value| {
                Message::ForgeOption(setting, value)
            }));
        }
        settings
            .push(separator())
            .push(section_label("活动仓库", None))
            .push(switch(
                "一键出售活动装备",
                self.forge.sell.is_some(),
                idle,
                |value| Message::ForgeOption(ForgeSetting::Sell, value),
            ))
            .push(labeled_input(
                "件数阈值 · 0 为满仓",
                &self.sell_threshold,
                Message::SellThreshold,
                idle && self.forge.sell.is_some(),
            ))
            .into()
    }
}
