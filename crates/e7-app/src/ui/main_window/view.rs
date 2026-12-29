use super::*;
// 显式导入消歧：prelude 的 `column!` 与 glob 导入的同名宏会打架。
use iced::widget::column;

impl ShopBotApp {
    // -----------------------------------------------------------------
    // 视图
    // -----------------------------------------------------------------

    pub(super) fn view(&self, window_id: window::Id) -> Element<'_, Message> {
        if Some(window_id) == self.overlay_window {
            return self.view_overlay();
        }

        // 主页面始终是栈底的第一个子树，让输入焦点、滚动位置和正在运行的动画延续。
        let mut layers = stack![
            self.view_main(),
            motion::backdrop(self.panel.map(|_| Message::Dismiss))
        ];
        if let Some(panel) = self.panel {
            let (body, width, height) = match panel {
                Panel::Vault => self.library_detail(),
                Panel::Windows | Panel::DiagnosticWindows => (self.view_window_picker(), 660, 490),
                Panel::Diagnostics => (self.view_diagnostics(), 670, 424),
                Panel::Logs => (self.view_log_details(), 800, 610),
                Panel::Heroes => (self.hero_picker(), 960, 690),
                Panel::Artifacts => (self.artifact_picker(), 560, 610),
                Panel::GearTags => (self.gear_tags(), 640, fitting::TAG_PANEL_HEIGHT),
                Panel::GearSets(mode) => (self.gear_set_picker(mode), 516, 516),
                Panel::GearRoster => (self.gear_roster(), 925, 580),
                Panel::BatchRefine => (self.gear_batch_refine(), 540, 648),
                Panel::Hotspot => (self.gear_hotspot(), 500, 430),
                Panel::CloudSync => (self.gear_cloud(), 920, 680),
            };
            let dialog = iced::widget::opaque(container(body).max_width(width).max_height(height));
            layers = layers.push(
                container(motion::dialog(panel, dialog))
                    .padding(32)
                    .center(Length::Fill),
            );
        }
        if let Some(notices) = self.gear_notices() {
            layers = layers.push(notices);
        }
        layers.into()
    }

    /// 当前运行状态的强调色：运行绿、暂停金、出错红、空闲灰。
    pub(super) fn status_color(&self) -> iced::Color {
        if self.is_running {
            if self.paused { epic::GOLD } else { epic::GREEN }
        } else if self.status.contains("错误")
            || self.status.contains("出错")
            || self.status.contains("失败")
            || self.status.contains("未选择")
        {
            epic::RED
        } else {
            epic::MUTED
        }
    }

    pub(super) fn view_log_details(&self) -> Element<'_, Message> {
        let query = self.filter.trim().to_lowercase();
        let entries: Vec<Element<'_, Message>> = self
            .logs
            .iter()
            .filter(|line| {
                query.is_empty()
                    || line.message.to_lowercase().contains(&query)
                    || line.stamp.contains(&query)
            })
            .map(log_entry)
            .collect();
        let count = entries.len();
        let body: Element<'_, Message> = if entries.is_empty() {
            let mut empty = column![
                text(if query.is_empty() {
                    "暂无运行记录"
                } else {
                    "没有匹配的日志"
                })
                .font(title_font())
                .size(16)
                .color(epic::TEXT),
            ]
            .spacing(10)
            .align_x(iced::Alignment::Center);
            if !query.is_empty() {
                empty = empty.push(action_button(
                    "清空搜索",
                    Message::FilterPanel(String::new()),
                    ButtonKind::Secondary,
                ));
            }
            container(empty).center(Length::Fill).into()
        } else {
            scrollable(
                Column::with_children(entries)
                    .spacing(2)
                    .padding([0, 6])
                    .width(Length::Fill),
            )
            .anchor_bottom()
            .direction(epic::slim_scroll())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(epic::scrollable_style)
            .into()
        };
        panel_body(
            "运行日志",
            format!("{count} / {} 条", self.logs.len()),
            "搜索日志内容或时间",
            &self.filter,
            container(body)
                .padding([8, 0])
                .width(Length::Fill)
                .height(Length::Fill)
                .style(epic::well_style)
                .into(),
        )
    }

    pub(super) fn view_window_picker(&self) -> Element<'_, Message> {
        let query = self.filter.trim().to_lowercase();
        let choices: Vec<Element<'_, Message>> = self
            .windows
            .iter()
            .filter(|candidate| {
                query.is_empty() || candidate.display_title().to_lowercase().contains(&query)
            })
            .map(|candidate| {
                let selected = self.selected_window == Some(candidate.handle);
                button(
                    row![
                        dot(if selected { epic::GOLD } else { epic::SUBTLE }, 7.0),
                        text(candidate.display_title()).size(13).width(Length::Fill),
                        text(if selected { "已绑定" } else { "" })
                            .size(11)
                            .color(epic::GOLD),
                    ]
                    .spacing(10)
                    .align_y(iced::Alignment::Center),
                )
                .on_press(Message::SelectWindow(candidate.handle))
                .width(Length::Fill)
                .padding([11, 14])
                .style(move |_, status| epic::list_item_style(selected, status))
                .into()
            })
            .collect();
        let body: Element<'_, Message> = if choices.is_empty() {
            let mut empty = column![
                text(if query.is_empty() {
                    "没有找到可用窗口"
                } else {
                    "没有匹配的窗口"
                })
                .font(title_font())
                .size(16)
                .color(epic::TEXT),
                text(if query.is_empty() {
                    "请启动游戏或模拟器后点击「刷新」"
                } else {
                    "调整关键词或清空搜索"
                })
                .size(12)
                .color(epic::MUTED),
            ]
            .spacing(8)
            .align_x(iced::Alignment::Center);
            if !query.is_empty() {
                empty = empty.push(action_button(
                    "清空搜索",
                    Message::FilterPanel(String::new()),
                    ButtonKind::Secondary,
                ));
            }
            container(empty).center(Length::Fill).into()
        } else {
            scrollable(Column::with_children(choices).spacing(6).padding([0, 8]))
                .direction(epic::slim_scroll())
                .height(Length::Fill)
                .style(epic::scrollable_style)
                .into()
        };
        panel_body(
            "选择游戏窗口",
            format!("{} 个窗口", self.windows.len()),
            "搜索窗口标题",
            &self.filter,
            column![
                row![
                    motion::toggle(
                        self.config.window.foreground_input,
                        toggler(self.config.window.foreground_input)
                            .label("前台兼容模式（占用鼠标）")
                            .text_size(13)
                            .size(18)
                            .on_toggle(Message::ToggleForeground),
                    ),
                    Space::new().width(Length::Fill),
                    icon_action(
                        '\u{e148}',
                        "刷新",
                        Message::ShowWindowPicker,
                        ButtonKind::Info
                    ),
                ]
                .align_y(iced::Alignment::Center),
                body,
            ]
            .spacing(12)
            .into(),
        )
    }
}
