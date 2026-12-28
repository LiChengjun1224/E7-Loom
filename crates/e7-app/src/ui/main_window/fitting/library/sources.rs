use super::*;
use iced::widget::column;

const SVG_FILE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M4 1.8h5.2L12.5 5v9.2H4z"/><path d="M9 1.8V5h3.5"/><path d="M6 8.3h4.5M6 10.9h3.2"/></svg>"#;
const SVG_CHECK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.2 8.4l3.1 3.1 6.5-6.8"/></svg>"#;

fn checkbox_mark(checked: bool, enabled: bool) -> Element<'static, Message> {
    let content: Element<'static, Message> = if checked {
        inline_svg(SVG_CHECK, 12, iced::Color::from_rgb8(0x10, 0x16, 0x15)).into()
    } else {
        Space::new().into()
    };
    container(content)
        .center(18)
        .style(move |_| container::Style {
            background: Some(
                if checked {
                    epic::GOLD
                } else if enabled {
                    epic::SURFACE
                } else {
                    epic::WELL
                }
                .into(),
            ),
            border: iced::Border {
                color: if checked {
                    epic::GOLD
                } else if enabled {
                    epic::BORDER_HI
                } else {
                    epic::BORDER.scale_alpha(0.6)
                },
                width: 1.,
                radius: 4.into(),
            },
            ..Default::default()
        })
        .into()
}

fn mini_hero_avatar(id: Option<&str>, name: &str, size: u32) -> Element<'static, Message> {
    if let Some(id) = id
        && let Some(img) = artwork(&format!("hero/{id}"), size)
    {
        return img.into();
    }
    container(text(name.chars().next().unwrap_or('？').to_string()).size((size / 2).max(11)))
        .center(size)
        .style(epic::ring_style)
        .into()
}

fn status_badge_color(code: &str) -> iced::Color {
    match code {
        "ready" => epic::GOLD,
        "conflict" | "partial" | "多实例" | "重复" => AMBER,
        _ => epic::SUBTLE,
    }
}

fn source_label(app: &ShopBotApp) -> String {
    let library_file = app.fitting.using_library_source();
    let file = app
        .fitting
        .inventory
        .as_deref()
        .and_then(|data| data.path.file_name())
        .and_then(|name| name.to_str());
    if library_file && app.fitting.library.active.is_some() {
        format!(
            "当前资源库 · {}",
            app.fitting.library_name().unwrap_or("库内数据源")
        )
    } else if let Some(label) = app.fitting.snapshot_label() {
        label.to_owned()
    } else {
        file.unwrap_or("尚未选择").to_owned()
    }
}

impl ShopBotApp {
    pub(super) fn source_manager(&self) -> Element<'_, Message> {
        let state = &self.fitting.library;
        let inventory = self.fitting.inventory.as_deref();
        if let Some(preview) = &state.prefs_preview {
            return self.pref_import_preview(preview);
        }
        let external =
            inventory.filter(|data| !state.entries.iter().any(|entry| entry.key == data.key()));
        // 顶部单栏收敛全部导入入口：偏好补录、云同步、当前文件入库与导入文件。
        let mut tools = row![
            text("数据源管理")
                .size(18)
                .font(title_font())
                .color(epic::TEXT),
            pill(&format!("{} 份", state.entries.len()), epic::MUTED),
            Space::new().width(Length::Fill)
        ]
        .align_y(Center)
        .spacing(8);
        if inventory.is_some() {
            tools = tools.push(hint_content(
                action_button(
                    "导入 Fribbels 偏好",
                    message(Command::ImportPrefs),
                    ButtonKind::Info,
                ),
                text("读取本机自动存档或选择 JSON，仅补录个人偏好")
                    .size(12)
                    .color(epic::MUTED),
            ));
        }
        if let Some(data) = external {
            tools = tools.push(action_button(
                "当前文件入库",
                message(Command::Preview(data.path.clone())),
                ButtonKind::Info,
            ));
        }
        tools = tools
            .push(action_button(
                "云同步",
                action(Event::CloudOpen),
                ButtonKind::Info,
            ))
            .push(action_button(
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
                    container(
                        text(entry.to_string())
                            .size(13)
                            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                    )
                    .max_width(380),
                    tooltip::Position::Bottom,
                )
                .delay(epic::TIP_DETAIL)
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
                        ButtonKind::Secondary,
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
                            button(text(label).size(12))
                                .padding([7, 10])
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
        let library_file = self.fitting.using_library_source();
        let automatic = self
            .fitting
            .source
            .as_ref()
            .is_none_or(|source| !source.paused);
        let cloud_path = gear::cloud::output_path();
        // 底部单栏：当前来源与外部/快照切换。
        let mut bottom = row![
            text("当前来源")
                .size(13)
                .font(title_font())
                .color(epic::MUTED),
            container(
                text(source_label(self))
                    .size(13)
                    .color(epic::TEXT)
                    .wrapping(iced::widget::text::Wrapping::None)
            )
            .width(Length::Fill)
            .clip(true),
        ]
        .spacing(10)
        .align_y(Center);
        if !library_file && self.fitting.snapshot_label().is_none() {
            bottom = bottom.push(motion::toggle(
                automatic,
                toggler(automatic)
                    .label("跟踪文件变化")
                    .size(16)
                    .text_size(13)
                    .on_toggle(|enabled| action(Event::Automatic(enabled))),
            ));
        }
        if cloud_path.is_file() && inventory.is_none_or(|data| data.path != cloud_path) {
            bottom = bottom.push(action_button(
                "使用上次快照",
                action(Event::File(Some(cloud_path))),
                ButtonKind::Info,
            ));
        }
        bottom = bottom
            .push(action_button(
                "恢复默认来源",
                action(Event::DefaultSource),
                ButtonKind::Secondary,
            ))
            .push(hint_content(
                action_button("选择外部文件", action(Event::Browse), ButtonKind::Info),
                text("直接读取外部文件，不入库").size(12).color(epic::MUTED),
            ));
        body.push(
            scrollable(list.padding(iced::Padding::new(0.).right(12)))
                .direction(slim_scroll())
                .style(epic::scrollable_style)
                .height(Length::Fill),
        )
        .push(separator())
        .push(bottom)
        .height(Length::Fill)
        .into()
    }

    fn pref_import_preview<'a>(&'a self, preview: &'a PrefPreview) -> Element<'a, Message> {
        let busy = self.fitting.library.busy;
        let (heroes, fields) = preview.counts();
        let counts = preview.filter_counts();
        let visible = preview.visible_indices();
        let active_idx = if visible.contains(&preview.active) {
            preview.active
        } else {
            visible.first().copied().unwrap_or(0)
        };

        // 1. 标题栏：保持简洁，换文件收拢至底部操作栏。
        let header = row![
            text("导入 Fribbels 配装偏好")
                .font(title_font())
                .size(18)
                .color(epic::TEXT),
        ]
        .spacing(10)
        .align_y(Center);

        // 2. 来源与目标单行横幅。
        let mut banner = row![
            inline_svg(SVG_FILE, 15, epic::GOLD),
            container(
                text(preview.source_name.clone())
                    .size(13)
                    .color(epic::MUTED)
                    .wrapping(iced::widget::text::Wrapping::None),
            )
            .max_width(320)
            .clip(true),
            text("→").size(12).color(epic::SUBTLE),
            container(
                text(source_label(self))
                    .size(13)
                    .font(title_font())
                    .wrapping(iced::widget::text::Wrapping::None),
            )
            .width(Length::Fill)
            .clip(true),
        ]
        .spacing(8)
        .align_y(Center);
        if preview.empty > 0 {
            banner = banner.push(pill(
                &format!("跳过 {} 位无条件", preview.empty),
                epic::MUTED,
            ));
        }
        let banner = container(banner)
            .padding([8, 12])
            .width(Length::Fill)
            .style(epic::well_style);

        // 3. 合并筛选页签与策略下拉为一行，压缩顶部碎片行。
        let tab_item =
            |filter: PrefFilter, label: &'static str, count: usize, accent: iced::Color| {
                let active = preview.filter == filter;
                button(
                    row![
                        text(label)
                            .size(13)
                            .color(if active { epic::TEXT } else { epic::MUTED }),
                        text(count.to_string()).size(13).color(if count > 0 {
                            accent
                        } else {
                            epic::SUBTLE
                        }),
                    ]
                    .spacing(5)
                    .align_y(Center),
                )
                .padding([5, 10])
                .on_press_maybe((!busy).then(|| message(Command::SetPrefFilter(filter))))
                .style(|_, status| button::Style {
                    background: None,
                    text_color: if status == button::Status::Hovered {
                        epic::TEXT
                    } else {
                        epic::MUTED
                    },
                    ..Default::default()
                })
            };
        let tabs = motion::tabs(
            preview.filter.tab_index(),
            row![
                tab_item(PrefFilter::All, "全部", counts[0], epic::GOLD),
                tab_item(PrefFilter::Importable, "可导入", counts[1], epic::GOLD),
                tab_item(PrefFilter::NeedsReview, "需确认", counts[2], AMBER),
                tab_item(PrefFilter::Skipped, "已跳过", counts[3], epic::MUTED),
            ]
            .spacing(4)
            .align_y(Center),
        );
        let current_policy = preview.policy;
        let policy_trigger = container(
            row![
                text(current_policy.label()).size(12).color(epic::TEXT),
                text("▾").size(11).color(epic::MUTED),
            ]
            .spacing(8)
            .align_y(Center),
        )
        .padding([6, 10])
        .style(|_| container::Style {
            background: Some(epic::SURFACE_HI.into()),
            border: iced::Border {
                color: epic::BORDER_HI,
                width: 1.,
                radius: 7.into(),
            },
            ..Default::default()
        });
        let policy_picker: Element<'_, Message> = if busy {
            policy_trigger.into()
        } else {
            Element::new(
                Popup::new(policy_trigger, move || {
                    let item = |policy: PrefPolicy| {
                        let selected = policy == current_policy;
                        button(text(policy.label()).size(12).color(if selected {
                            epic::GOLD
                        } else {
                            epic::TEXT
                        }))
                        .width(Length::Fill)
                        .padding([6, 10])
                        .on_press(message(Command::SetPrefPolicy(policy)))
                        .style(popup_row_style(selected))
                    };
                    popup_panel(
                        column![
                            item(PrefPolicy::KeepLocal),
                            item(PrefPolicy::OverwriteConflicts)
                        ]
                        .spacing(2),
                    )
                })
                .menu_width(210.0),
            )
        };
        let filter_bar = row![tabs, Space::new().width(Length::Fill), policy_picker]
            .align_y(Center)
            .spacing(12);

        // 4. 左栏：头部的全选框与下方卡片复选框垂直对齐，分隔线与右栏等高。
        let (has_actionable, all_selected) = preview.all_visible_selected();
        let left_header = container(
            button(
                row![
                    checkbox_mark(all_selected, has_actionable && !busy),
                    text("全选可导入").size(13).color(if has_actionable {
                        epic::TEXT
                    } else {
                        epic::SUBTLE
                    }),
                ]
                .spacing(8)
                .align_y(Center),
            )
            .padding(iced::Padding::new(0.).left(11).right(6))
            .on_press_maybe((has_actionable && !busy).then(|| message(Command::ToggleAllPrefs)))
            .style(|_, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: hovered.then(|| epic::SURFACE_HI.into()),
                    border: iced::Border {
                        radius: 6.into(),
                        ..Default::default()
                    },
                    text_color: if hovered { epic::TEXT } else { epic::MUTED },
                    ..Default::default()
                }
            }),
        )
        .align_y(Center)
        .height(34);

        let mut hero_list = column![].spacing(6);
        for &idx in &visible {
            let row_data = &preview.rows[idx];
            let is_active = idx == active_idx;
            let selected = row_data.selected;
            let actionable = row_data.has_actionable();
            let (code, badge) = row_data.status_badge();
            let badge_color = status_badge_color(code);
            let check_btn = button(checkbox_mark(selected, actionable && !busy))
                .padding([8, 4])
                .on_press_maybe((actionable && !busy).then(|| message(Command::TogglePref(idx))))
                .style(|_, status| {
                    let hovered =
                        matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: hovered.then(|| epic::SURFACE_HI.scale_alpha(0.6).into()),
                        border: iced::Border {
                            radius: 5.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                });
            let select_btn = button(
                row![
                    mini_hero_avatar(row_data.hero_id.as_deref(), &row_data.name, 26),
                    text(row_data.name.clone())
                        .size(13)
                        .font(if is_active {
                            title_font()
                        } else {
                            iced::Font::DEFAULT
                        })
                        .color(if actionable { epic::TEXT } else { epic::MUTED })
                        .wrapping(iced::widget::text::Wrapping::None)
                        .width(Length::Fill),
                    text(badge)
                        .size(12)
                        .color(badge_color)
                        .wrapping(iced::widget::text::Wrapping::None),
                ]
                .spacing(8)
                .align_y(Center),
            )
            .padding([7, 8])
            .width(Length::Fill)
            .on_press(message(Command::SelectPrefRow(idx)))
            .style(|_, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: hovered.then(|| epic::SURFACE_HI.scale_alpha(0.5).into()),
                    border: iced::Border {
                        radius: 6.into(),
                        ..Default::default()
                    },
                    text_color: epic::TEXT,
                    ..Default::default()
                }
            });
            let row_card = container(
                row![check_btn, select_btn]
                    .spacing(2)
                    .align_y(Center)
                    .padding(iced::Padding::new(0.).left(6).right(4)),
            )
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(
                    if is_active && selected {
                        iced::Color::from_rgb8(0x1E, 0x35, 0x30)
                    } else if is_active {
                        epic::SURFACE_HI
                    } else {
                        epic::SURFACE
                    }
                    .into(),
                ),
                border: iced::Border {
                    color: if is_active {
                        epic::GOLD.scale_alpha(0.65)
                    } else {
                        epic::BORDER.scale_alpha(0.6)
                    },
                    width: 1.,
                    radius: 7.into(),
                },
                ..Default::default()
            });
            hero_list = hero_list.push(row_card);
        }
        let left_list: Element<'_, Message> = if visible.is_empty() {
            container(text("当前筛选下无英雄").size(13).color(epic::SUBTLE))
                .center(Length::Fill)
                .into()
        } else {
            scrollable(hero_list.padding(iced::Padding::new(0.).right(8)))
                .direction(slim_scroll())
                .style(epic::scrollable_style)
                .height(Length::Fill)
                .into()
        };
        let left_pane = container(column![left_header, separator(), left_list].spacing(8))
            .padding([10, 10])
            .width(Length::FillPortion(34))
            .height(Length::Fill)
            .style(epic::well_style);

        // 5. 右栏：标题栏与左栏等高；表头与数据行共享列宽和右留白，确保严格垂直对齐。
        let right_pane_body: Element<'_, Message> = if let Some(row_data) =
            preview.rows.get(active_idx)
            && !visible.is_empty()
        {
            let write_count = row_data.write_count();
            let (code, badge) = row_data.status_badge();
            let right_meta: Element<'_, Message> = if row_data.has_actionable() {
                text(format!("写入 {write_count} 项"))
                    .size(13)
                    .font(title_font())
                    .color(if write_count > 0 {
                        epic::GOLD
                    } else {
                        epic::MUTED
                    })
                    .into()
            } else {
                pill(&badge, status_badge_color(code))
            };
            let mut title_row = row![
                mini_hero_avatar(row_data.hero_id.as_deref(), &row_data.name, 28),
                text(row_data.name.clone()).size(15).font(title_font()),
            ]
            .spacing(8)
            .align_y(Center);
            if !row_data.english.is_empty() {
                title_row =
                    title_row.push(text(row_data.english.clone()).size(12).color(epic::SUBTLE));
            }
            let detail_header = container(
                row![title_row, Space::new().width(Length::Fill), right_meta]
                    .align_y(Center)
                    .spacing(10),
            )
            .align_y(Center)
            .height(34);

            let mut detail = column![detail_header, separator()]
                .spacing(8)
                .height(Length::Fill);
            if !row_data.fields.is_empty() {
                const COL_LABEL: u16 = 24;
                const COL_LOCAL: u16 = 20;
                const COL_ARROW: u32 = 34;
                const COL_INCOMING: u16 = 28;
                const COL_ACTION: u32 = 76;
                const SCROLL_GUTTER: f32 = 8.0;

                let table_header = row![
                    text("调节项")
                        .size(12)
                        .color(epic::SUBTLE)
                        .width(Length::FillPortion(COL_LABEL)),
                    text("本地")
                        .size(12)
                        .color(epic::SUBTLE)
                        .align_x(iced::alignment::Horizontal::Right)
                        .width(Length::FillPortion(COL_LOCAL)),
                    Space::new().width(COL_ARROW),
                    text("Fribbels")
                        .size(12)
                        .color(epic::SUBTLE)
                        .width(Length::FillPortion(COL_INCOMING)),
                    text("处理")
                        .size(12)
                        .color(epic::SUBTLE)
                        .align_x(iced::alignment::Horizontal::Right)
                        .width(COL_ACTION),
                ]
                .padding(
                    iced::Padding::new(0.)
                        .top(2)
                        .bottom(2)
                        .left(6)
                        .right(6. + SCROLL_GUTTER),
                )
                .align_y(Center);
                let mut rows_col = column![].spacing(0);
                for (f_idx, field) in row_data.fields.iter().enumerate() {
                    let action_cell: Element<'_, Message> = match field.status {
                        PrefFieldStatus::Fill => text("补入")
                            .size(12)
                            .color(epic::GOLD)
                            .align_x(iced::alignment::Horizontal::Right)
                            .width(COL_ACTION)
                            .into(),
                        PrefFieldStatus::Same => text("相同")
                            .size(12)
                            .color(epic::SUBTLE)
                            .align_x(iced::alignment::Horizontal::Right)
                            .width(COL_ACTION)
                            .into(),
                        PrefFieldStatus::Conflict => {
                            let overwrite = field.overwrite;
                            let accent = if overwrite { epic::GOLD } else { AMBER };
                            let label = if overwrite {
                                "覆盖 ⇄"
                            } else {
                                "保留 ⇄"
                            };
                            container(
                                button(text(label).size(12).color(accent))
                                    .padding([2, 8])
                                    .on_press_maybe((!busy).then(|| {
                                        message(Command::TogglePrefField(active_idx, f_idx))
                                    }))
                                    .style(move |_, status| {
                                        let hovered = matches!(
                                            status,
                                            button::Status::Hovered | button::Status::Pressed
                                        );
                                        button::Style {
                                            background: Some(
                                                accent
                                                    .scale_alpha(if hovered { 0.22 } else { 0.12 })
                                                    .into(),
                                            ),
                                            border: iced::Border {
                                                color: accent.scale_alpha(0.55),
                                                width: 1.,
                                                radius: epic::RADIUS_CARD.into(),
                                            },
                                            text_color: accent,
                                            ..Default::default()
                                        }
                                    }),
                            )
                            .align_x(iced::alignment::Horizontal::Right)
                            .width(COL_ACTION)
                            .into()
                        }
                    };
                    let incoming_color = match field.status {
                        PrefFieldStatus::Fill => epic::GOLD,
                        PrefFieldStatus::Conflict if field.overwrite => epic::GOLD,
                        PrefFieldStatus::Conflict => epic::TEXT,
                        PrefFieldStatus::Same => epic::MUTED,
                    };
                    let local_color = if field.status == PrefFieldStatus::Fill {
                        epic::SUBTLE
                    } else {
                        epic::TEXT
                    };
                    let diff_row = row![
                        text(field.label.clone())
                            .size(13)
                            .color(epic::MUTED)
                            .width(Length::FillPortion(COL_LABEL)),
                        text(field.local.clone())
                            .size(13)
                            .color(local_color)
                            .align_x(iced::alignment::Horizontal::Right)
                            .width(Length::FillPortion(COL_LOCAL)),
                        text("→")
                            .size(12)
                            .color(epic::SUBTLE)
                            .align_x(Center)
                            .width(COL_ARROW),
                        text(field.incoming.clone())
                            .size(13)
                            .color(incoming_color)
                            .width(Length::FillPortion(COL_INCOMING)),
                        action_cell,
                    ]
                    .padding([8, 6])
                    .align_y(Center);
                    rows_col = rows_col.push(diff_row);
                    if f_idx + 1 < row_data.fields.len() {
                        rows_col = rows_col.push(separator());
                    }
                }
                detail = detail
                    .push(column![table_header, separator()].spacing(4))
                    .push(
                        scrollable(rows_col.padding(iced::Padding::new(0.).right(SCROLL_GUTTER)))
                            .direction(slim_scroll())
                            .style(epic::scrollable_style)
                            .height(Length::Fill),
                    );
            } else {
                detail = detail.push(
                    container(
                        text(if row_data.notes.is_empty() {
                            "该英雄暂无可导入的兼容项".to_owned()
                        } else {
                            row_data.notes.join(" · ")
                        })
                        .size(13)
                        .color(epic::MUTED),
                    )
                    .padding([12, 4])
                    .height(Length::Fill),
                );
            }
            let has_notes = !row_data.fields.is_empty() && !row_data.notes.is_empty();
            let has_conflicts = row_data.conflict_count() > 0;
            if has_notes || has_conflicts {
                let mut foot_note = column![].spacing(3);
                if has_notes {
                    foot_note = foot_note.push(
                        text(format!("未兼容：{}", row_data.notes.join(" · ")))
                            .size(12)
                            .color(AMBER),
                    );
                }
                if has_conflicts {
                    foot_note = foot_note.push(
                        text("点击「保留 ⇄」可逐项切换")
                            .size(12)
                            .color(epic::SUBTLE),
                    );
                }
                detail = detail.push(separator()).push(foot_note);
            }
            detail.into()
        } else {
            container(
                text("请选择左侧英雄查看详细差异")
                    .size(13)
                    .color(epic::SUBTLE),
            )
            .center(Length::Fill)
            .into()
        };
        let right_pane = container(right_pane_body)
            .padding([10, 14])
            .width(Length::FillPortion(66))
            .height(Length::Fill)
            .style(epic::well_style);

        // 6. 底部操作栏：重置(Ghost) · 换文件(蓝色 Info) · 取消(红色 Danger) · 确认补录(薄荷绿 Primary)
        let footer = row![
            text(format!("已选 {heroes} 位英雄"))
                .size(13)
                .color(epic::TEXT),
            text("·").size(13).color(epic::SUBTLE),
            text(format!("将写入 {fields} 项"))
                .size(13)
                .font(title_font())
                .color(if fields > 0 { epic::GOLD } else { epic::MUTED }),
            Space::new().width(Length::Fill),
            button(text("重置选择").size(13))
                .padding([6, 14])
                .on_press_maybe((!busy).then(|| message(Command::ResetPrefsSelection)))
                .style(|_, s| epic::button_style(ButtonKind::Ghost, s)),
            button(text("换文件").size(13))
                .padding([6, 14])
                .on_press_maybe((!busy).then(|| message(Command::ChoosePrefsFile)))
                .style(|_, s| epic::button_style(ButtonKind::Info, s)),
            button(text("取消").size(13))
                .padding([6, 14])
                .on_press_maybe((!busy).then(|| message(Command::CancelPrefs)))
                .style(|_, s| epic::button_style(ButtonKind::Danger, s)),
            button(text("确认补录").size(13).font(title_font()))
                .padding([6, 14])
                .on_press_maybe((!busy && fields > 0).then(|| message(Command::ApplyPrefs)))
                .style(|_, s| epic::button_style(ButtonKind::Primary, s)),
        ]
        .spacing(10)
        .align_y(Center);

        column![
            header,
            banner,
            filter_bar,
            row![left_pane, right_pane].spacing(12).height(Length::Fill),
            separator(),
            footer,
        ]
        .spacing(10)
        .height(Length::Fill)
        .into()
    }
}
