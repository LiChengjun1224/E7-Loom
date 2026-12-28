use super::*;
use iced::widget::column;

impl ShopBotApp {
    pub(in super::super) fn artifact_picker(&self) -> Element<'_, Message> {
        let Some(hero) = self.fitting.current() else {
            return Space::new().into();
        };
        let query = self.filter.trim().to_lowercase();
        let mut actions = row![].spacing(6).align_y(Center);
        if self.fitting.inventory.is_some()
            && (!self.fitting.accessories.imported || self.fitting.accessories.artifact.is_some())
        {
            actions = actions.push(action_button(
                "恢复导入记录",
                action(Event::Preview(None)),
                ButtonKind::Ghost,
            ));
        }
        actions = actions.push(action_button(
            "卸下神器",
            action(Event::UnequipArtifact),
            ButtonKind::Danger,
        ));
        let mut content = column![].spacing(3);
        let mut count = 0;
        let selection = self
            .fitting
            .accessories
            .resolve(hero, self.fitting.inventory.as_deref())
            .unwrap_or_default();
        for item in self
            .fitting
            .inventory
            .iter()
            .flat_map(|data| data.imported_artifacts())
            .filter(|item| item.fits(hero))
        {
            if ![&item.code, &item.name, &item.alias]
                .into_iter()
                .any(|value| value.to_lowercase().contains(&query))
            {
                continue;
            }
            let selected = selection.artifact.as_ref() == Some(&item.code);
            let line = row![]
                .extend(artwork(&item.icon, 42).map(Into::into))
                .push(text(&item.name).size(15).width(Length::Fill))
                .push(
                    row![]
                        .extend(library::artifact_class_icon(item, 17))
                        .push(
                            text(library::artifact_role(item))
                                .size(12)
                                .color(epic::MUTED),
                        )
                        .spacing(4)
                        .align_y(Center),
                )
                .push(stars(item.grade, false))
                .align_y(Center)
                .spacing(12);
            content = content.push(
                button(line)
                    .padding([6, 10])
                    .width(Length::Fill)
                    .on_press(action(Event::Preview(Some(item))))
                    .style(move |_, status| epic::list_item_style(selected, status)),
            );
            count += 1;
        }
        if count == 0 {
            content = content.push(
                container(
                    text(if self.fitting.inventory.is_none() {
                        "尚未导入装备数据，导入后可选择已有神器"
                    } else {
                        "未找到适用神器"
                    })
                    .size(13)
                    .color(epic::MUTED),
                )
                .padding([16, 4]),
            );
        }
        panel_body(
            "选择神器",
            format!("{} · {count} 件", hero.name),
            "搜索神器名称或别名",
            &self.filter,
            column![
                actions,
                scrollable(content.padding([0, 10]))
                    .direction(slim_scroll())
                    .height(Length::Fill)
                    .style(epic::scrollable_style),
            ]
            .spacing(8)
            .height(Length::Fill)
            .into(),
        )
    }

    pub(in super::super) fn gear_set_picker(&self, mode: SetPicker) -> Element<'_, Message> {
        let state = &self.fitting;
        let pieces = selected_pieces(&state.sets);
        let (title, clear) = match mode {
            SetPicker::Required => (format!("指定套装 · {pieces}/6 件"), Event::ClearSets),
            SetPicker::Excluded => (
                format!(
                    "排除套装 · 已选 {}",
                    state.excluded.iter().filter(|&&on| on).count()
                ),
                Event::ClearExcluded,
            ),
        };
        let mut list = column![
            row![
                text(title).size(16).font(title_font()),
                Space::new().width(Length::Fill),
                action_button("清空", action(clear), ButtonKind::Ghost),
                close_button(ButtonKind::Ghost)
            ]
            .align_y(Center)
            .spacing(8)
        ]
        .spacing(10);
        if mode == SetPicker::Required {
            let mut bar = row![].spacing(6).align_y(Center).width(Length::Fill);
            if pieces == 0 {
                bar = bar.push(text("未指定").size(12).color(epic::SUBTLE));
            } else {
                for index in ordered_sets(&state.sets) {
                    let chip = button(
                        row![
                            icon(20 + index, 18),
                            text(SETS[index].1).size(12).color(epic::TEXT),
                            text("×").size(12).color(epic::MUTED),
                        ]
                        .spacing(4)
                        .align_y(Center),
                    )
                    .padding([3, 7])
                    .style(|_, status| {
                        let hover =
                            matches!(status, button::Status::Hovered | button::Status::Pressed);
                        button::Style {
                            background: Some(
                                if hover {
                                    epic::GOLD.scale_alpha(0.22)
                                } else {
                                    epic::GOLD.scale_alpha(0.12)
                                }
                                .into(),
                            ),
                            text_color: epic::TEXT,
                            border: iced::Border {
                                color: epic::GOLD.scale_alpha(if hover { 0.75 } else { 0.45 }),
                                width: 1.,
                                radius: 999.into(),
                            },
                            ..Default::default()
                        }
                    })
                    .on_press(action(Event::RemoveSet(index)));
                    bar = bar.push(chip);
                }
                bar = bar.push(Space::new().width(Length::Fill)).push(
                    text(if pieces >= 6 {
                        "已满".to_owned()
                    } else {
                        format!("剩 {} 件", 6 - pieces)
                    })
                    .size(11)
                    .color(if pieces >= 6 {
                        epic::GOLD
                    } else {
                        epic::SUBTLE
                    }),
                );
            }
            list = list.push(
                container(bar)
                    .height(38)
                    .padding([0, 10])
                    .align_y(Center)
                    .width(Length::Fill)
                    .style(epic::well_style),
            );
        }
        let mut grid = column![].spacing(10);
        for size in [4, 2] {
            grid = grid.push(
                text(if size == 4 { "四件套" } else { "两件套" })
                    .size(12)
                    .color(epic::MUTED),
            );
            let mut line = row![].spacing(6);
            let mut filled = 0;
            for (index, set) in SETS.iter().enumerate().filter(|(_, set)| set.2 == size) {
                let count = state.sets.iter().filter(|&&set| set == Some(index)).count();
                let fits = pieces + size <= 6;
                let (active, choose) = match mode {
                    SetPicker::Excluded => (state.excluded[index], Some(Event::Exclude(index))),
                    SetPicker::Required => (
                        count > 0,
                        (count > 0 || fits).then_some(Event::CycleSet(index)),
                    ),
                };
                let excluded = mode == SetPicker::Excluded && active;
                let mut label = row![
                    motion::mark(
                        index,
                        (active, count),
                        icon(20 + index, 22).opacity(if choose.is_none() {
                            0.4_f32
                        } else {
                            1.0_f32
                        })
                    ),
                    text(set.1)
                        .size(13)
                        .color_maybe(choose.is_none().then_some(epic::SUBTLE)),
                    Space::new().width(Length::Fill)
                ]
                .height(Length::Fill)
                .align_y(Center)
                .spacing(5);
                if excluded {
                    label = label.push(text("×").size(16).color(iced::Color::WHITE));
                } else if active && size == 2 && !gear::single_effect_set(index) {
                    let badge = container(text(format!("×{count}")).size(11).color(epic::GOLD))
                        .padding([1, 5])
                        .style(move |_| container::Style {
                            background: Some(
                                epic::GOLD
                                    .scale_alpha(match count {
                                        3 => 0.28,
                                        2 => 0.20,
                                        _ => 0.13,
                                    })
                                    .into(),
                            ),
                            border: iced::Border {
                                radius: 999.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        });
                    label = label.push(badge);
                } else if active {
                    label = label.push(text("✓").size(13).color(epic::GOLD));
                }
                let card = button(label)
                    .width(114)
                    .height(36)
                    .padding([0, 8])
                    .on_press_maybe(choose.map(action))
                    .style(move |_, status| {
                        if excluded {
                            exclusion_style(status)
                        } else if status == button::Status::Disabled && !active {
                            button::Style {
                                background: Some(epic::SURFACE.scale_alpha(0.4).into()),
                                text_color: epic::SUBTLE,
                                border: iced::Border {
                                    color: iced::Color::TRANSPARENT,
                                    width: 1.,
                                    radius: 8.into(),
                                },
                                ..Default::default()
                            }
                        } else {
                            epic::list_item_style(active, status)
                        }
                    });
                let area = mouse_area(card);
                let cell: Element<'_, Message> = if mode == SetPicker::Required && count > 0 {
                    area.on_right_press(action(Event::RemoveSet(index))).into()
                } else {
                    area.into()
                };
                let cell = if mode == SetPicker::Required && gear::single_effect_set(index) {
                    tip(
                        cell,
                        "此套装不可叠加，再次点击取消指定",
                        tooltip::Position::Top,
                    )
                } else {
                    cell
                };
                line = line.push(cell);
                filled += 1;
                if filled == 4 {
                    grid = grid.push(line);
                    line = row![].spacing(6);
                    filled = 0;
                }
            }
            if filled != 0 {
                grid = grid.push(line);
            }
        }
        list = list.push(
            scrollable(grid)
                .direction(slim_scroll())
                .height(Length::Fill)
                .style(epic::scrollable_style),
        );
        container(list)
            .padding(20)
            .width(Length::Fill)
            .style(epic::group_style)
            .into()
    }

    pub(super) fn gear_conditions(&self, compact: bool) -> Element<'_, Message> {
        self.gear_conditions_inner(compact, true)
    }

    pub(super) fn gear_conditions_for_refine(&self) -> Element<'_, Message> {
        self.gear_conditions_inner(false, false)
    }

    fn gear_conditions_inner(&self, compact: bool, allow_damage: bool) -> Element<'_, Message> {
        let state = &self.fitting;
        let in_refine = !allow_damage;
        let refine_hero = in_refine.then_some(state.hero.as_str());
        // 直接读取求解使用的值。只显示共同条件，不把其他继承字段写入个人偏好。
        let effective = refine_hero.map(|id| state.batch_effective_goal(id));
        let strict = effective.as_ref().map_or(state.strict, |g| g.strict);
        let style = state.tag_trigger();
        let choose_set = |mode: SetPicker| {
            let excluded = mode == SetPicker::Excluded && state.excluded.contains(&true);
            let shared_hint = refine_hero.and_then(|id| {
                let field = match mode {
                    SetPicker::Required => batch::OverrideField::ReqSet,
                    SetPicker::Excluded => batch::OverrideField::ExclSet,
                };
                state.batch.shared_override_hint(id, field)
            });
            let mut content = row![].spacing(4).align_y(Center).height(20);
            if mode == SetPicker::Required {
                if state.sets.iter().all(Option::is_none) {
                    content = content.push(text("无").size(13).width(Length::Fill));
                } else {
                    for index in ordered_sets(&state.sets) {
                        content = content.push(icon(20 + index, 20));
                    }
                    content = content.push(Space::new().width(Length::Fill));
                }
            } else if excluded {
                content = content.push(excluded_icons(state.excluded));
            } else {
                content = content.push(text("无").size(13).width(Length::Fill));
            }
            let has_shared = shared_hint.is_some();
            let btn = button(content.push(glyph('\u{e071}', 14.).width(14)))
                .padding([3, 6])
                .width(Length::Fill)
                .style(move |_, status| {
                    if excluded {
                        exclusion_style(status)
                    } else {
                        let mut style = epic::button_style(ButtonKind::Secondary, status);
                        if has_shared {
                            style.border.color = epic::BLUE.scale_alpha(0.75);
                        }
                        style
                    }
                })
                .on_press(action(Event::OpenSets(mode)));
            if let Some(hint) = shared_hint {
                tip(
                    btn,
                    format!("{hint}\n直接修改将改为个人覆写并永久保存"),
                    tooltip::Position::Top,
                )
            } else {
                btn.into()
            }
        };
        let name_width = if compact { 73 } else { 79 };
        let useful = state
            .current()
            .map(|hero| state.goal().effective_attributes(hero))
            .unwrap_or_default();
        let field = |index: usize| {
            let name = row![
                stat_icon(index, 15),
                text(format!(
                    "{}{}",
                    LABELS[index],
                    if index >= 4 { " %" } else { "" }
                ))
                .size(12)
                .color(if !strict {
                    epic::MUTED
                } else if useful[index] {
                    epic::GOLD
                } else {
                    epic::SUBTLE
                })
            ]
            .spacing(5)
            .align_y(Center);
            let hero = state.current();
            let blocked = state.tags.iter().find(|tag| tag.excludes(index));
            let allowed = blocked.is_none()
                && match index {
                    4 => hero.is_none_or(|hero| hero.crit_rate_score_cap() > 0.),
                    5 => hero.is_none_or(|hero| hero.crit),
                    _ => true,
                };
            let note = hero.and_then(Hero::scoring_note);
            let label: Element<'_, Message> = if strict {
                let hint = if blocked.is_some() {
                    "当前配装目标已排除此项"
                } else if !allowed {
                    note.unwrap_or("不计分")
                } else if useful[index] {
                    "点击排除"
                } else {
                    "点击纳入"
                };
                tooltip(
                    button(name)
                        .padding([3, 1])
                        .width(name_width)
                        .on_press_maybe(allowed.then_some(action(Event::Useful(index))))
                        .style(|_, status| epic::button_style(ButtonKind::Ghost, status)),
                    text(hint).size(12),
                    tooltip::Position::Top,
                )
                .delay(epic::TIP_HELP)
                .padding(5)
                .style(epic::well_style)
                .into()
            } else {
                name.width(name_width).into()
            };
            let submit_event = if in_refine {
                Event::Batch(batch::Command::SolveOne)
            } else {
                Event::Solve
            };
            let bound_input = |upper: bool| -> Element<'_, Message> {
                let (field, value, shared_val) = if upper {
                    (
                        batch::OverrideField::Max(index),
                        &state.limits[index],
                        state.batch.shared.stat_max[index],
                    )
                } else {
                    (
                        batch::OverrideField::Min(index),
                        &state.inputs[index],
                        state.batch.shared.stat_min[index],
                    )
                };
                let shared_hint =
                    refine_hero.and_then(|id| state.batch.shared_override_hint(id, field));
                let placeholder = match (&shared_hint, shared_val) {
                    (Some(_), Some(v)) => format!("共同 {}", stat_amount(index, v)),
                    _ => "不限".to_owned(),
                };
                let shared_active = shared_hint.is_some();
                let mut input = text_input(&placeholder, value)
                    .on_input(move |v| {
                        action(if upper {
                            Event::Maximum(index, v)
                        } else {
                            Event::Minimum(index, v)
                        })
                    })
                    .on_submit(action(submit_event.clone()))
                    .style(move |theme, status| {
                        let mut style = epic::input_style(theme, status);
                        if shared_active {
                            style.border.color = epic::BLUE.scale_alpha(0.75);
                        }
                        style
                    })
                    .size(12)
                    .width(Length::FillPortion(2))
                    .padding([3, 6]);
                if in_refine && !upper {
                    input = input.id(batch::refine_min_input_id(index));
                }
                if let Some(hint) = shared_hint {
                    tip(
                        motion::input(input),
                        format!("{hint}\n直接输入将改为个人覆写并永久保存"),
                        tooltip::Position::Top,
                    )
                } else {
                    motion::input(input)
                }
            };
            let min_widget = bound_input(false);
            let max_widget = bound_input(true);
            let focused_target = in_refine && state.batch.refine_focus_stat == Some(index);
            // 仅在开启纯净时随有效属性隐藏权重滑块；被配装目标或机制禁用时始终显示已排除。
            // 原权重保留不变，上下限仍是独立的硬约束。
            let weight: Element<'_, Message> =
                if !allowed || (strict && hero.is_some() && !useful[index]) {
                    container(text("已排除").size(12).color(epic::SUBTLE))
                        .width(Length::FillPortion(3))
                        .height(21)
                        .align_y(Center)
                        .into()
                } else {
                    row![
                        motion::slider(
                            iced::widget::slider(0..=10, state.weights[index], move |weight| {
                                action(Event::Weight(index, weight))
                            })
                            .height(17)
                            .default(0)
                        ),
                        motion::change(
                            state.weights[index],
                            0,
                            text(state.weights[index])
                                .size(12)
                                .width(18)
                                .align_x(iced::alignment::Horizontal::Right)
                                .color(if state.weights[index] == 0 {
                                    epic::SUBTLE
                                } else {
                                    epic::GOLD
                                })
                        ),
                    ]
                    .align_y(Center)
                    .spacing(4)
                    .width(Length::FillPortion(3))
                    .height(21)
                    .into()
                };
            let line = row![label, min_widget, max_widget, weight]
                .spacing(7)
                .align_y(Center)
                .height(Length::Fill);
            if in_refine {
                container(line)
                    .padding([1, 4])
                    .height(Length::Fill)
                    .style(move |_| {
                        if focused_target {
                            container::Style {
                                background: Some(
                                    iced::Color::from_rgb8(0x1E, 0x37, 0x33)
                                        .scale_alpha(0.55)
                                        .into(),
                                ),
                                border: iced::Border {
                                    color: epic::GOLD.scale_alpha(0.85),
                                    width: 1.0,
                                    radius: 6.0.into(),
                                },
                                ..Default::default()
                            }
                        } else {
                            container::Style::default()
                        }
                    })
                    .into()
            } else {
                Element::from(line)
            }
        };
        let caption = |name: &'static str| text(name).size(12).color(epic::MUTED);
        let labels = row![
            caption(if strict {
                "有效属性"
            } else {
                "属性"
            })
            .width(name_width),
            caption("下限").width(Length::FillPortion(2)),
            caption("上限").width(Length::FillPortion(2)),
            container(tip(
                caption("权重"),
                "先比较配装目标，再按每项有效属性的强化次数乘权重比较。全为 0 时使用综合分，同分优先成套。".to_owned(),
                tooltip::Position::Top,
            )).width(Length::FillPortion(3)),
        ]
        .spacing(7)
        .padding(if in_refine { [0, 4] } else { [0, 0] });
        let fields = STAT_ORDER.into_iter().fold(
            column![labels].spacing(2).height(Length::Fill),
            |fields, index| fields.push(field(index)),
        );
        let main_stat = |slot: usize| {
            let shared_hint = refine_hero.and_then(|id| {
                state
                    .batch
                    .shared_override_hint(id, batch::OverrideField::MainStat(slot))
            });
            let popup = main_stat_popup_accent(slot, state.main_stats[slot], shared_hint.is_some());
            let control: Element<'_, Message> = if let Some(hint) = shared_hint {
                tip(
                    popup,
                    format!("{hint}\n直接选择将改为个人覆写并永久保存"),
                    tooltip::Position::Top,
                )
            } else {
                popup
            };
            row![slot_icon(slot + 3, 17), control]
                .align_y(Center)
                .spacing(5)
                .width(Length::Fill)
        };
        let restrictions = row![main_stat(0), main_stat(1), main_stat(2),]
            .spacing(6)
            .align_y(Center);
        let dirty = state.changed();
        let refine_locked = in_refine && state.batch.locked.contains(&state.hero);
        let run = button(
            container(
                text(if state.opening {
                    "读取中…"
                } else if state.running {
                    if in_refine {
                        "配装中…"
                    } else {
                        "计算中…"
                    }
                } else if refine_locked {
                    "已锁定"
                } else if in_refine {
                    "单独配装"
                } else if state.analysis.is_some() {
                    if dirty {
                        "重新分析"
                    } else {
                        "开始分析"
                    }
                } else if dirty {
                    "重新生成"
                } else {
                    "生成配装"
                })
                .font(title_font())
                .size(14),
            )
            .center_x(Length::Fill),
        )
        .width(if compact { 68 } else { 86 })
        .padding([6, 4])
        .style(|_, status| epic::button_style(ButtonKind::Primary, status))
        .on_press_maybe(
            (!state.running && !state.opening && !refine_locked).then(|| {
                action(if in_refine {
                    Event::Batch(batch::Command::SolveOne)
                } else {
                    Event::Solve
                })
            }),
        );
        let settings = row![
            text("配装目标")
                .size(13)
                .font(title_font())
                .color(epic::TEXT)
                .width(54),
            style,
        ]
        .spacing(7)
        .align_y(Center);
        let required = row![
            caption("指定套装")
                .width(54)
                .wrapping(iced::widget::text::Wrapping::None),
            choose_set(SetPicker::Required),
            caption("排除套装")
                .width(54)
                .wrapping(iced::widget::text::Wrapping::None),
            choose_set(SetPicker::Excluded),
        ]
        .align_y(Center)
        .spacing(7);
        let (reset_label, reset_event, reset_kind) = if state.reset_confirm {
            ("确认重置", Event::Reset, ButtonKind::Danger)
        } else {
            ("重置", Event::AskReset, ButtonKind::Ghost)
        };
        let reset_btn = button(
            container(text(reset_label).size(12).align_x(Center))
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(if compact { 54 } else { 60 })
        .height(30)
        .padding([0, 2])
        .on_press(action(reset_event))
        .style(move |_, status| epic::button_style(reset_kind, status));
        let option_toggle = |label: &'static str,
                             checked: bool,
                             field: batch::OverrideField,
                             default_tip: &'static str,
                             pad: u32,
                             on_toggle: fn(bool) -> Event| {
            let tip_text = refine_hero
                .and_then(|id| state.batch.shared_override_hint(id, field))
                .map_or_else(
                    || default_tip.to_owned(),
                    |h| format!("{h}\n直接切换将改为个人覆写并永久保存"),
                );
            container(
                tooltip(
                    motion::toggle(
                        checked,
                        toggler(checked)
                            .label(label)
                            .size(if compact { 13 } else { 15 })
                            .spacing(if compact { 2 } else { 3 })
                            .text_size(if compact { 11 } else { 12 })
                            .on_toggle(move |enabled| action(on_toggle(enabled))),
                    ),
                    text(tip_text).size(12),
                    tooltip::Position::Top,
                )
                .delay(epic::TIP_HELP)
                .padding(pad)
                .style(epic::well_style),
            )
            .center_x(Length::Fill)
        };
        let controls = row![
            option_toggle(
                "借装",
                effective
                    .as_ref()
                    .map_or(state.include_equipped, |g| g.include_equipped),
                batch::OverrideField::Borrow,
                batch::TIP_BORROW,
                6,
                Event::Equipped,
            ),
            option_toggle(
                "重铸",
                effective
                    .as_ref()
                    .map_or(state.assume_reforge.0, |g| g.assume_reforge),
                batch::OverrideField::Reforge,
                batch::TIP_REFORGE,
                6,
                Event::AssumeReforge,
            ),
            option_toggle(
                "套装",
                effective.as_ref().map_or(state.full_sets, |g| g.full_sets),
                batch::OverrideField::FullSets,
                batch::TIP_FULL_SETS,
                5,
                Event::FullSets,
            ),
            option_toggle(
                "纯净",
                strict,
                batch::OverrideField::Strict,
                batch::TIP_STRICT,
                5,
                Event::Strict,
            ),
            reset_btn,
            run
        ]
        .spacing(if compact { 2 } else { 3 })
        .align_y(Center);
        let middle: Element<'_, Message> = if allow_damage {
            state.range_controls(fields.into())
        } else {
            fields.into()
        };
        column![settings, required, restrictions, middle, controls]
            .spacing(5)
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    }

    pub(in super::super) fn gear_roster(&self) -> Element<'_, Message> {
        comparison::roster(&self.fitting)
    }

    pub(in super::super) fn gear_mcp(&self) -> Element<'_, Message> {
        let state = &self.fitting;
        let share = motion::toggle(
            state.shared,
            toggler(state.shared)
                .label("Magpie MCP")
                .size(17)
                .text_size(13)
                .on_toggle_maybe(
                    state
                        .inventory
                        .as_ref()
                        .map(|_| |enabled| action(Event::Share(enabled))),
                ),
        );
        let share = tip(
            share,
            if state.inventory.is_none() {
                "请先导入装备数据"
            } else {
                "共享当前装备档给已接入的 AI 助手，接收配装推荐"
            },
            tooltip::Position::Bottom,
        );
        row![share]
            .extend(state.shared.then(|| {
                action_button(
                    "查看推荐",
                    action(Event::Recommendation),
                    ButtonKind::Secondary,
                )
                .into()
            }))
            .align_y(Center)
            .spacing(10)
            .into()
    }

    pub(in super::super) fn gear_import(&self) -> Element<'_, Message> {
        let state = &self.fitting;
        let automatic = state.source.as_ref().is_none_or(|source| !source.paused);
        let library = state.using_library_source();
        let file = state.inventory.as_ref().map_or_else(
            || {
                if automatic {
                    "等待导入".into()
                } else {
                    "已暂停".into()
                }
            },
            |inventory| {
                let mut info = format!(
                    "装备 {} · 英雄 {}",
                    inventory.items.len(),
                    state.owned_ids().len()
                );
                if inventory.skipped > 0 {
                    info.push_str(&format!(" · 跳过 {}", inventory.skipped));
                }
                info
            },
        );
        let source_busy = state.opening || state.library.busy;
        let load_label = if source_busy {
            "读取中…"
        } else {
            "数据源管理"
        };
        let load = button(
            container(
                row![
                    glyph('\u{e116}', 15.0),
                    text(load_label).size(12).font(title_font())
                ]
                .spacing(6)
                .align_y(Center),
            )
            .center_x(Length::Fill),
        )
        .width(98)
        .style(|_, status| epic::button_style(ButtonKind::Secondary, status))
        .on_press_maybe((!source_busy).then(|| action(Event::Library(library::Command::Manage))))
        .padding([4, 6]);
        let mut tools = row![Element::from(load)].align_y(Center).spacing(6);
        let capture_label = if state.capture_busy {
            "解析中…".to_owned()
        } else if let Some(sniffer) = &state.sniff {
            let bytes = sniffer.payload_bytes();
            if bytes >= 1024 * 1024 {
                format!("停止 · {:.1} MB", bytes as f64 / (1024.0 * 1024.0))
            } else if bytes >= 1024 {
                format!("停止 · {} KB", bytes / 1024)
            } else {
                format!("停止 · {} 包", sniffer.packets())
            }
        } else {
            "开始采集".to_owned()
        };
        let capture_kind = if state.sniff.is_some() {
            ButtonKind::Danger
        } else {
            ButtonKind::Info
        };
        let capture_btn =
            button(container(text(capture_label).size(12).align_x(Center)).center_x(Length::Fill))
                .width(108)
                .style(move |_, status| epic::button_style(capture_kind, status))
                .on_press_maybe((!state.capture_busy).then(|| action(Event::SniffToggle)))
                .padding([4, 6]);
        let capture_widget: Element<'_, Message> = if state.sniff.is_none() && !state.capture_busy {
            hint_content(
                capture_btn,
                container(
                    text("需安装 Npcap，兼容 Clash/TUN 及常见本机代理；先点采集再登录进大厅")
                        .size(12)
                        .color(epic::MUTED)
                        .wrapping(text::Wrapping::WordOrGlyph),
                )
                .max_width(260),
            )
        } else {
            capture_btn.into()
        };
        tools = tools.push(capture_widget);
        tools = tools.push(state.hotspot.button());
        tools = tools.push(tip(
            action_button("云同步", action(Event::CloudOpen), ButtonKind::Info).padding([4, 6]),
            "登录百里账号拉取云端装备与英雄快照",
            tooltip::Position::Bottom,
        ));
        let (marker, detail_title, detail) = if let Some(inventory) = &state.inventory {
            let age = state.stamp.as_ref().map_or_else(
                || state.library_name().unwrap_or("上次导入").to_owned(),
                |stamp| format!("文件保存于 {}", stamp.age()),
            );
            (
                if automatic || library {
                    epic::GREEN
                } else {
                    AMBER
                },
                if library {
                    "资源库 · 当前数据源"
                } else if let Some(label) = state.snapshot_label() {
                    label
                } else if automatic {
                    "外部文件 · 自动同步中"
                } else {
                    "外部文件 · 已暂停"
                },
                {
                    let name = if library {
                        state.library_name().unwrap_or("库内数据源").to_owned()
                    } else {
                        inventory.path.file_name().map_or_else(
                            || inventory.path.display().to_string(),
                            |name| name.to_string_lossy().into_owned(),
                        )
                    };
                    let mut detail = if state.stamp.is_some() {
                        format!("{file}\n{name} · {age}")
                    } else {
                        format!("{file}\n{age}")
                    };
                    let issues: Vec<String> = [
                        ("主属性异常", inventory.audit.invalid_main),
                        ("其他跳过", inventory.audit.invalid_other),
                        ("归属冲突", inventory.audit.conflicts),
                    ]
                    .into_iter()
                    .filter(|(_, count)| *count > 0)
                    .map(|(label, count)| format!("{label} {count}"))
                    .collect();
                    if !issues.is_empty() {
                        detail.push('\n');
                        detail.push_str(&issues.join(" · "));
                    }
                    detail
                },
            )
        } else {
            (
                if automatic { epic::SUBTLE } else { AMBER },
                if library {
                    "暂无库内装备"
                } else if automatic {
                    "等待导入"
                } else {
                    "外部文件 · 已暂停"
                },
                if automatic {
                    "支持 Fribbels 存档、TXT / JSON 和 pcap".to_owned()
                } else {
                    "可在「数据源管理」中导入或切换数据源".to_owned()
                },
            )
        };
        tools = tools.push(toolbar_hint(
            container(dot(marker, 8.0))
                .padding(6)
                .style(epic::ring_style),
            detail_title,
            &detail,
        ));
        tools.into()
    }

    pub(in super::super) fn gear_page(&self) -> Element<'_, Message> {
        motion::change(
            (&self.fitting.hero, self.fitting.initial_load_pending()),
            0,
            responsive(move |size| self.gear_layout(size)),
        )
    }

    pub(super) fn gear_layout(&self, size: Size) -> Element<'_, Message> {
        let state = &self.fitting;
        if state.initial_load_pending() {
            return container(text("读取配装数据…")).center(Length::Fill).into();
        }
        if state.catalog.is_some() && state.current().is_none() {
            return button(
                container(
                    text(if !state.owned_ids().is_empty() {
                        "点击选择英雄"
                    } else {
                        "选择英雄模拟配装"
                    })
                    .size(16)
                    .color(epic::MUTED),
                )
                .center(Length::Fill),
            )
            .style(|_, status| epic::list_item_style(false, status))
            .on_press(action(Event::Heroes))
            .into();
        }
        let (Some(hero), Some(db)) = (state.current(), &state.catalog) else {
            return container(text(if state.status.is_empty() {
                "读取英雄库…"
            } else {
                &state.status
            }))
            .center(Length::Fill)
            .into();
        };
        let compact = size.width < 1090.;
        let (update_label, update_icon, update_kind, update_msg) =
            if let Some(progress) = &state.update_progress {
                let can_cancel = progress.phase() != crate::app_update::Phase::Verifying;
                (
                    progress.label(),
                    '\u{e148}',
                    if can_cancel {
                        ButtonKind::Danger
                    } else {
                        ButtonKind::Secondary
                    },
                    can_cancel.then(|| action(Event::ApplyUpdate)),
                )
            } else if let Some(release) = &state.available_update {
                let (verb, icon) = if release.can_self_update() {
                    ("更新", '\u{e0b6}')
                } else {
                    ("下载", '\u{e0bd}')
                };
                (
                    format!("{verb} {}", release.tag),
                    icon,
                    ButtonKind::Info,
                    Some(action(Event::ApplyUpdate)),
                )
            } else if state.checking || state.app_checking {
                ("检查中…".to_owned(), '\u{e148}', ButtonKind::Ghost, None)
            } else {
                (
                    "检查更新".to_owned(),
                    '\u{e148}',
                    ButtonKind::Info,
                    Some(action(Event::Check(true))),
                )
            };
        let update_glyph = glyph(update_icon, 14.0);
        let update_text = text(update_label)
            .size(12)
            .font(title_font())
            .wrapping(iced::widget::text::Wrapping::None);
        let update_hint = if state.update_progress.is_some() {
            Some("点击取消下载并保留进度")
        } else if let Some(release) = &state.available_update {
            Some(if release.can_self_update() {
                "下载校验安装包后自动静默更新"
            } else {
                "打开 GitHub 发布页手动下载"
            })
        } else if state.checking || state.app_checking {
            None
        } else {
            Some("同时检查英雄库与软件新版本")
        };
        let update_btn = button(row![update_glyph, update_text].spacing(5).align_y(Center))
            .width(Length::Shrink)
            .style(move |_, status| epic::button_style(update_kind, status))
            .on_press_maybe(update_msg)
            .padding([3, 8]);
        let update: Element<'_, Message> = if let Some(hint) = update_hint {
            tip(update_btn, hint, tooltip::Position::Top)
        } else {
            update_btn.into()
        };
        let complete = db.complete();
        let info = if complete == db.heroes.len() {
            format!("英雄库 {}  ·  {} 位", db.date, db.heroes.len())
        } else {
            format!(
                "英雄库 {}  ·  {} 位  ·  {} 位含技能",
                db.date,
                db.heroes.len(),
                complete
            )
        };
        let batch_view = state
            .batch
            .active
            .then(|| self.batch_page_with_summary(size));
        let mut totals = row![].spacing(10).align_y(Center);
        let (single_view, note, color) = if let Some((_, summary)) = &batch_view {
            let (note, color) = if state.running && !state.status.is_empty() {
                (state.status.clone(), epic::MUTED)
            } else if state.batch.needs_solve() {
                ("条件已修改，请重新生成".to_owned(), AMBER)
            } else {
                let total = state.batch.order.len();
                let label = |content: String, color| {
                    text(content)
                        .size(12)
                        .color(color)
                        .wrapping(text::Wrapping::None)
                };
                if summary.unmet > 0 {
                    totals = totals.push(label(format!("{} 人未达标", summary.unmet), epic::RED));
                } else if !state.batch.results.is_empty() {
                    totals = totals.push(label("已满足设置条件".into(), epic::GOLD));
                }
                totals = totals.push(label(
                    format!("已锁 {} 人", state.batch.locked.len()),
                    epic::BLUE,
                ));
                if !state.batch.results.is_empty() {
                    totals = totals
                        .push(label(format!("变动 {} 件", summary.changed), epic::GOLD))
                        .push(label(format!("借装 {} 件", summary.borrowed), epic::BLUE));
                }
                (format!("整批 {total} 人"), epic::MUTED)
            };
            (None, note, color)
        } else {
            let result = state.plans.get(state.selected);
            let counts = state.available;
            let current = &state.equipped;
            let shown = result.or(current.as_ref());
            let preview_shown = shown.map(|build| state.preview_build(build, hero));
            let worn = &state.partial_worn;
            let preview_worn = worn.as_ref().map(|pieces| {
                std::array::from_fn(|slot| {
                    pieces[slot]
                        .as_ref()
                        .map(|piece| state.preview_piece(piece))
                })
            });
            let conversion_ctx = state
                .goal()
                .conversion_context(hero, state.inventory.as_deref());
            let conversions = preview_shown
                .as_ref()
                .map(|build| build.conversion_hints(&conversion_ctx))
                .unwrap_or_else(|| std::array::from_fn(|_| None));
            let panel = panel_preview(hero, state, preview_shown.as_ref(), preview_worn.as_ref());
            let available = counts.iter().sum();
            let mut equipment = column![
                container(accessories(hero, state, compact)).center_y(57),
                separator(),
                set_line(state, preview_shown.as_ref(), available)
            ]
            .spacing(2)
            .height(Length::Fill)
            .width(Length::FillPortion(39));
            for [left, right] in [[0, 3], [1, 4], [2, 5]] {
                let cell = |slot: usize| {
                    let piece = shown
                        .and_then(|build| build.pieces.get(slot))
                        .or_else(|| worn.as_ref()?.get(slot)?.as_ref());
                    let card = equipment_cell(
                        slot,
                        shown,
                        conversions[slot].as_ref(),
                        hero,
                        state,
                        db,
                        compact,
                    );
                    let order = (slot % 3) * 2 + slot / 3;
                    motion::change(piece.map(|item| &item.id), order, card)
                };
                equipment = equipment.push(
                    row![cell(left), cell(right)]
                        .spacing(if compact { 4 } else { 10 })
                        .height(Length::Fill),
                );
            }
            let divider = || {
                container(Space::new())
                    .width(1)
                    .height(Length::Fill)
                    .style(epic::divider_style)
            };
            let upper = row![
                container(hero_stats(hero, state, current.as_ref(), panel, compact))
                    .width(Length::FillPortion(24)),
                divider(),
                equipment,
                divider(),
                container(self.gear_conditions(compact)).width(Length::FillPortion(37))
            ]
            .spacing(if compact { 6 } else { 12 })
            .height((size.height * 0.59).clamp(392., 478.));
            let explanation = state
                .tradeoff(hero)
                .or_else(|| {
                    result.and_then(|plan| {
                        let data = state.inventory.as_ref()?;
                        let goal = state.applied.as_ref()?;
                        let k = goal.damage_skill?;
                        let m = goal.formula(data, hero, k)?;
                        let value = m.estimate(plan);
                        let old = m.estimate(current.as_ref()?);
                        Some(format!("S{k}{} {value} ({:+})", m.hit_label(), value - old))
                    })
                })
                .unwrap_or_default();
            let (note, color) = if state.changed() {
                ("条件已修改，请重新生成".to_owned(), AMBER)
            } else if !state.status.is_empty() {
                (state.status.clone(), epic::MUTED)
            } else if result.is_some() && !explanation.is_empty() {
                (explanation, epic::MUTED)
            } else {
                (String::new(), epic::SUBTLE)
            };
            (Some((upper, current.as_ref())), note, color)
        };
        let mut footer = row![
            text(info).size(12).color(epic::MUTED),
            motion::change(
                note.clone(),
                0,
                text(note)
                    .color(color)
                    .size(12)
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Right)
                    .wrapping(iced::widget::text::Wrapping::None)
            ),
        ];
        if batch_view.is_some() {
            footer = footer.push(totals);
        }
        let footer = footer.push(update).spacing(12).align_y(Center);
        let page = if let Some((page, _)) = batch_view {
            column![page, separator(), footer]
                .spacing(5)
                .height(Length::Fill)
        } else {
            let (upper, current) = single_view.expect("单人视图已构建");
            column![
                upper,
                separator(),
                motion::change(
                    (state.plans.len(), state.running),
                    0,
                    comparison::table(state, hero, current),
                ),
                footer
            ]
            .spacing(5)
            .height(Length::Fill)
        };
        if state.batch.active {
            return stack![page].into();
        }
        let Some(menu) = state.menu else {
            return stack![page].into();
        };
        let backdrop = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(action(Event::Menu(None)));
        let overlay = row![
            Space::new().width(Length::FillPortion(24)),
            Space::new().width(1),
            container(bonus_menu(menu, hero, state, compact)).width(Length::FillPortion(39)),
            Space::new().width(1),
            Space::new().width(Length::FillPortion(37))
        ]
        .spacing(if compact { 6 } else { 12 });
        stack![page, iced::widget::opaque(backdrop), overlay].into()
    }
}
