use super::*;
use iced::widget::column;

impl ShopBotApp {
    pub(super) fn source_manager(&self) -> Element<'_, Message> {
        let state = &self.fitting.library;
        let inventory = self.fitting.inventory.as_deref();
        let external =
            inventory.filter(|data| !state.entries.iter().any(|entry| entry.key == data.key()));
        let mut tools = row![
            text("数据源管理").size(18).font(title_font()),
            pill(&format!("{} 份", state.entries.len()), epic::MUTED),
            Space::new().width(Length::Fill)
        ]
        .align_y(Center)
        .spacing(10);
        if let Some(data) = external {
            tools = tools.push(action_button(
                "当前文件入库",
                message(Command::Preview(data.path.clone())),
                ButtonKind::Secondary,
            ));
        }
        tools = tools.push(action_button(
            "导入文件",
            message(Command::Browse),
            ButtonKind::Primary,
        ));
        let mut body = column![tools, separator()].spacing(12);
        if state.entries.is_empty() && !state.busy {
            body = body.push(
                text("暂无数据源，可导入百里或 Fribbels 导出的 JSON / TXT / pcap 文件。")
                    .size(14)
                    .color(epic::MUTED),
            );
        }
        let mut list = column![].spacing(8);
        for (position, entry) in state.entries.iter().enumerate() {
            let active = state
                .active
                .as_ref()
                .filter(|data| self.fitting.using_library_source() && data.entry.key == entry.key);
            let in_use = self.fitting.using_library_source()
                && inventory.is_some_and(|data| data.key() == entry.key);
            let name = text(entry.name.clone())
                .font(title_font())
                .size(15)
                .wrapping(iced::widget::text::Wrapping::None);
            let mut info = row![
                text(format!("编号 {:.8}", entry.key))
                    .color(epic::SUBTLE)
                    .size(12)
            ]
            .spacing(10)
            .align_y(Center);
            if let Some(data) = active {
                info = info.push(
                    text(format!(
                        "英雄 {} · 装备 {} · 神器 {} · 配装 {}",
                        data.heroes.len(),
                        data.indices.len(),
                        data.artifacts.len(),
                        data.plans.len()
                    ))
                    .color(epic::MUTED)
                    .size(12),
                );
            }
            let mut line = row![
                text(format!("{:02}", position + 1))
                    .size(13)
                    .color(epic::MUTED)
                    .width(28),
                tooltip(
                    container(column![name, info].spacing(4))
                        .width(Length::Fill)
                        .clip(true),
                    text(entry.to_string()).size(13),
                    tooltip::Position::Bottom,
                )
                .padding(6)
                .style(epic::well_style)
            ]
            .spacing(10)
            .align_y(Center);
            if state.remove.as_ref() == Some(&entry.key) {
                line = line
                    .push(
                        text("只移除库内副本，不影响原文件和已存方案")
                            .size(13)
                            .color(AMBER),
                    )
                    .push(action_button(
                        "取消",
                        message(Command::AskRemove(None)),
                        ButtonKind::Ghost,
                    ))
                    .push(action_button(
                        "确认删除",
                        message(Command::Remove(entry.key.clone())),
                        ButtonKind::Danger,
                    ));
            } else {
                if active.is_some() {
                    line = line.push(pill(
                        if in_use {
                            "当前 · 配装中"
                        } else {
                            "当前"
                        },
                        epic::GREEN,
                    ));
                    if active.is_some_and(|data| data.inventory.is_some()) && !in_use {
                        line = line.push(action_button(
                            "用于配装",
                            message(Command::UseCurrent),
                            ButtonKind::Secondary,
                        ));
                    }
                } else {
                    if in_use {
                        line = line.push(pill("配装中", epic::GOLD));
                    }
                    line = line.push(action_button(
                        "切换",
                        message(Command::Switch(entry.clone())),
                        ButtonKind::Secondary,
                    ));
                }
                if state.entries.len() > 1 {
                    for (up, label, enabled) in [
                        (true, "上移", position > 0),
                        (false, "下移", position + 1 < state.entries.len()),
                    ] {
                        line = line.push(
                            button(text(label).size(13))
                                .padding([6, 9])
                                .on_press_maybe(
                                    enabled.then(|| message(Command::Move(entry.key.clone(), up))),
                                )
                                .style(|_, status| epic::button_style(ButtonKind::Ghost, status)),
                        );
                    }
                }
                line = line.push(action_button(
                    "删除",
                    message(Command::AskRemove(Some(entry.key.clone()))),
                    ButtonKind::Danger,
                ));
            }
            list = list.push(motion::change(
                (&entry.key, state.remove.as_ref() == Some(&entry.key)),
                0,
                container(line).padding(12).style(epic::well_style),
            ));
        }
        let file = inventory
            .and_then(|data| data.path.file_name())
            .and_then(|name| name.to_str());
        let library_file = self.fitting.using_library_source();
        let automatic = self
            .fitting
            .source
            .as_ref()
            .is_none_or(|source| !source.paused);
        let mut sync = row![
            text("当前来源").size(14).font(title_font()).width(72),
            container(
                text(
                    if library_file && state.active.is_some() {
                        self.fitting.library_name().unwrap_or("库内数据源")
                    } else if let Some(label) = self.fitting.snapshot_label() {
                        label
                    } else {
                        file.unwrap_or("尚未选择")
                    }
                    .to_owned()
                )
                .size(13)
                .color(epic::MUTED)
                .wrapping(iced::widget::text::Wrapping::None)
            )
            .width(Length::Fill)
            .clip(true),
        ]
        .spacing(12)
        .align_y(Center);
        if !library_file && self.fitting.snapshot_label().is_none() {
            sync = sync.push(motion::toggle(
                automatic,
                toggler(automatic)
                    .label("跟踪文件变化")
                    .size(16)
                    .text_size(13)
                    .on_toggle(|enabled| action(Event::Automatic(enabled))),
            ));
        }
        sync = sync
            .push(action_button(
                "恢复默认来源",
                action(Event::DefaultSource),
                ButtonKind::Ghost,
            ))
            .push(hint_content(
                action_button("选择外部文件", action(Event::Browse), ButtonKind::Secondary),
                text("直接读取外部文件，不入库").size(12).color(epic::MUTED),
            ));
        let cloud_path = gear::cloud::output_path();
        let mut cloud = row![
            text("百里云端").size(14).font(title_font()).width(72),
            text("同步百里云端快照")
                .size(13)
                .color(epic::MUTED)
                .width(Length::Fill),
        ]
        .spacing(12)
        .align_y(Center);
        if cloud_path.is_file() && inventory.is_none_or(|data| data.path != cloud_path) {
            cloud = cloud.push(action_button(
                "使用上次快照",
                action(Event::File(Some(cloud_path))),
                ButtonKind::Ghost,
            ));
        }
        body.push(
            scrollable(list.padding(iced::Padding::new(0.).right(12)))
                .direction(slim_scroll())
                .style(epic::scrollable_style)
                .height(Length::Fill),
        )
        .push(separator())
        .push(sync)
        .push(cloud.push(action_button(
            "云同步",
            action(Event::CloudOpen),
            ButtonKind::Secondary,
        )))
        .height(Length::Fill)
        .into()
    }
}
