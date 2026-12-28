use super::*;
use iced::widget::column;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Stat(usize),
    Mean,
    Borrowed,
    Score,
}

impl Metric {
    fn columns() -> impl Iterator<Item = Self> {
        STAT_ORDER
            .into_iter()
            .map(Self::Stat)
            .chain([Self::Mean, Self::Borrowed, Self::Score])
    }

    fn name(self) -> &'static str {
        match self {
            Self::Stat(index) => LABELS[index],
            Self::Mean => "均分",
            Self::Borrowed => "借用",
            Self::Score => "有效分",
        }
    }

    fn display_name(self, state: &Fitting) -> &'static str {
        if self == Self::Score {
            if let Some(a) = state.applied_analysis {
                return analysis::name(a.target);
            }
            if state
                .applied
                .as_ref()
                .is_some_and(|g| g.damage_skill.is_some())
            {
                return "预估伤害";
            }
        }
        self.name()
    }

    fn arrow(self, sort: Option<(Self, bool)>) -> Option<&'static str> {
        sort.filter(|(metric, _)| *metric == self)
            .map(|(_, descending)| if descending { "↓" } else { "↑" })
    }

    fn width(self) -> Length {
        Length::FillPortion(match self {
            Self::Stat(1) | Self::Mean => 11,
            Self::Stat(4 | 8) => 12,
            Self::Stat(5) => 13,
            Self::Stat(3) | Self::Borrowed => 9,
            _ => 10,
        })
    }

    fn value(self, plan: &Build, hero: &Hero, record: Option<&Worn>) -> f64 {
        match self {
            // 列表显示含溢出的实际数值，拆分只在面板里展示。
            Self::Stat(index) => plan.stats[index] + plan.overflow.amount(index),
            Self::Mean => plan.mean_score(),
            Self::Borrowed => plan.borrowed(hero, record) as f64,
            Self::Score => plan.score,
        }
    }

    fn display(self, value: f64) -> String {
        match self {
            Self::Stat(index) => stat_amount(index, value),
            Self::Mean | Self::Score => format!("{value:.1}"),
            Self::Borrowed => grouped(value.round() as u64),
        }
    }
}

// 滚动条使用表格已有的右边距，显隐时不再单独缩窄数据行。
fn table_scroll() -> iced::widget::scrollable::Direction {
    iced::widget::scrollable::Direction::Vertical(slim_scrollbar())
}

// 中间的控件对齐列中心，排序箭头只占右侧空白。
fn centered_label(
    label: impl Into<Element<'static, Message>>,
    suffix: Option<Element<'static, Message>>,
    width: Length,
) -> Element<'static, Message> {
    let label = label.into();
    row![
        Space::new().width(Length::Fill),
        label,
        row![].extend(suffix).width(Length::Fill),
    ]
    .width(width)
    .align_y(Center)
    .spacing(2)
    .into()
}

fn header(state: &Fitting) -> Element<'static, Message> {
    let arrow = |symbol: &'static str| {
        text(symbol)
            .size(15)
            .font(title_font())
            .color(epic::GREEN)
            .into()
    };
    let plan_head: Element<'static, Message> = if state.sort.is_some() {
        tooltip(
            button(text("方案").size(12).color(epic::TEXT))
                .padding(0)
                .height(22)
                .width(48)
                .on_press(action(Event::ResetSort))
                .style(|_, status| iced::widget::button::Style {
                    text_color: if matches!(
                        status,
                        iced::widget::button::Status::Hovered
                            | iced::widget::button::Status::Pressed
                    ) {
                        epic::GOLD
                    } else {
                        epic::MUTED
                    },
                    ..Default::default()
                }),
            text("点击恢复默认排序").size(12),
            tooltip::Position::Top,
        )
        .delay(epic::TIP_HELP)
        .padding(6)
        .gap(4)
        .snap_within_viewport(true)
        .style(epic::well_style)
        .into()
    } else {
        row![text("方案").size(12).color(epic::MUTED)]
            .extend((!state.plans.is_empty()).then(|| arrow("↑")))
            .align_y(Center)
            .spacing(2)
            .width(48)
            .into()
    };
    let mut line = row![
        plan_head,
        text("套装").size(12).color(epic::MUTED).width(70),
    ]
    .align_y(Center);
    for metric in Metric::columns() {
        let symbol = metric
            .arrow(state.sort)
            .or_else(|| metric.arrow(state.secondary.iter().copied().find(|(m, _)| *m == metric)));
        let label = centered_label(
            text(metric.display_name(state)).size(12),
            symbol.map(arrow),
            Length::Fill,
        );
        let sort = button(container(motion::change(symbol, 0, label)).center_y(Length::Fill))
            .padding(0)
            .height(22)
            .width(metric.width())
            .on_press_maybe((state.plans.len() > 1).then(|| action(Event::Sort(metric))))
            .style(move |_, status| iced::widget::button::Style {
                text_color: if symbol.is_some() {
                    epic::GREEN
                } else if matches!(
                    status,
                    iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
                ) {
                    epic::TEXT
                } else {
                    epic::MUTED
                },
                ..Default::default()
            });
        line = line.push(sort);
    }
    if state.applied_analysis.is_some() {
        line = line.push(
            text("较最高")
                .size(12)
                .color(epic::MUTED)
                .width(64)
                .center(),
        );
    }
    container(line)
        .padding(iced::Padding::ZERO.left(9).right(21))
        .into()
}

fn effective_for<'a>(state: &Fitting, hero: &Hero, plan: &'a Build) -> std::borrow::Cow<'a, Build> {
    if plan.pieces.iter().any(gear::Piece::can_reforge_preview) {
        std::borrow::Cow::Owned(state.preview_build(plan, hero))
    } else {
        std::borrow::Cow::Borrowed(plan)
    }
}

#[cfg(test)]
fn plan_order(state: &Fitting, hero: &Hero, record: Option<&Worn>) -> Vec<usize> {
    let plans: Vec<_> = state
        .plans
        .iter()
        .map(|plan| effective_for(state, hero, plan))
        .collect();
    plan_order_for(state, &plans, hero, record)
}

fn plan_order_for(
    state: &Fitting,
    plans: &[std::borrow::Cow<'_, Build>],
    hero: &Hero,
    record: Option<&Worn>,
) -> Vec<usize> {
    let mut order: Vec<_> = (0..plans.len()).collect();
    let formula = state
        .applied
        .as_ref()
        .and_then(|goal| goal.formula(state.inventory.as_ref()?, hero, goal.damage_skill?));
    if let Some((metric, descending)) = state.sort {
        // 每个方案只计算一次排序键。按屏幕显示的精度判平，再应用次排序。
        let keys = std::iter::once((metric, descending))
            .chain(state.secondary.iter().copied())
            .map(|(key, desc)| {
                let values = plans
                    .iter()
                    .map(|plan| {
                        let plan = plan.as_ref();
                        let value = match (key, formula) {
                            (Metric::Score, _) if let Some(a) = state.applied_analysis => a
                                .target
                                .value(plan.stats, plan.score, formula.map(|f| f.estimate(plan))),
                            (Metric::Stat(i), _) if state.applied_analysis.is_some() => {
                                plan.stats[i]
                            }
                            (Metric::Score, Some(skill)) => skill.estimate(plan),
                            _ => key.value(plan, hero, record),
                        };
                        let scale = match key {
                            Metric::Stat(0..=3) | Metric::Borrowed => 1.,
                            Metric::Stat(_) => 100.,
                            Metric::Score if state.applied_analysis.is_some() => 100.,
                            _ => 10.,
                        };
                        (value * scale).round() as i64
                    })
                    .collect::<Vec<_>>();
                (values, desc)
            })
            .collect::<Vec<_>>();
        // 完全同分时保留求解器的套装优先级与原始名次。
        order.sort_by(|&left, &right| {
            keys.iter()
                .map(|(values, desc)| {
                    let cmp = values[left].cmp(&values[right]);
                    if *desc { cmp.reverse() } else { cmp }
                })
                .find(|cmp| !cmp.is_eq())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    order
}

fn metric_cell(metric: Metric, formatted: String, color: iced::Color) -> Element<'static, Message> {
    text(formatted)
        .size(13)
        .color(color)
        .width(metric.width())
        .align_x(Center)
        .into()
}

pub(super) fn table(
    state: &Fitting,
    hero: &Hero,
    current: Option<&Build>,
) -> Element<'static, Message> {
    let inventory = state.inventory.as_deref();
    let record = inventory.and_then(|data| Worn::for_hero(&data.worn, hero));
    let damage = state.applied.as_ref().and_then(|goal| {
        let number = goal.damage_skill?;
        goal.formula(inventory?, hero, number)
    });
    let analysis = state.applied_analysis;
    let effective_plans: Vec<_> = state
        .plans
        .iter()
        .map(|plan| effective_for(state, hero, plan))
        .collect();
    let effective_current = current.map(|plan| effective_for(state, hero, plan));
    let objective = |p: &Build| {
        analysis.map_or(p.score, |a| {
            a.target
                .value(p.stats, p.score, damage.map(|f| f.estimate(p)))
        })
    };
    let peak = effective_plans
        .first()
        .map(|p| objective(p.as_ref()))
        .unwrap_or_default();
    let active_limit = state.effective_plan_limit();
    let limit_invalid = !state.plan_limit_input.is_empty()
        && !state
            .plan_limit_input
            .parse::<usize>()
            .is_ok_and(|n| (gear::PLAN_LIMIT_MIN..=gear::PLAN_LIMIT_MAX).contains(&n));
    let step_msg = |delta: i32| {
        let next = (active_limit as isize + delta as isize)
            .clamp(gear::PLAN_LIMIT_MIN as isize, gear::PLAN_LIMIT_MAX as isize)
            as usize;
        (next != active_limit).then(|| action(Event::PlanLimitStep(delta)))
    };
    let current_index = if state.plans.is_empty() {
        0
    } else {
        state.selected + 1
    };
    let denom_input = motion::input(
        text_input(&active_limit.to_string(), state.plan_limit_display())
            .font(title_font())
            .on_input(|v| action(Event::PlanLimit(v)))
            .on_submit(action(Event::PlanLimitCommit))
            .size(13)
            .width(30)
            .align_x(iced::alignment::Horizontal::Left)
            .padding([3, 0])
            .style(move |theme, status| {
                let mut style = epic::input_style(theme, status);
                let ink = if limit_invalid { epic::RED } else { epic::GOLD };
                style.background = iced::Color::TRANSPARENT.into();
                style.border = iced::Border::default()
                    .width(0)
                    .color(iced::Color::TRANSPARENT);
                style.value = ink;
                style.placeholder = ink;
                style
            }),
    );
    // 分子与分母输入框合并在同一个固定宽度的圆角框内，粗体 Y/X，分母绿色且可编辑并由 − / + 步进。
    let fraction_box: Element<'static, Message> = container(
        row![
            text(format!("{current_index}/"))
                .font(title_font())
                .size(13)
                .color(epic::TEXT)
                .width(34)
                .align_x(iced::alignment::Horizontal::Right),
            denom_input,
        ]
        .spacing(1)
        .align_y(Center),
    )
    .width(80)
    .height(26)
    .align_x(Center)
    .align_y(Center)
    .style(move |_| container::Style {
        background: Some(iced::Color::from_rgb8(0x10, 0x17, 0x19).into()),
        border: iced::Border::default()
            .rounded(5)
            .width(1)
            .color(if limit_invalid {
                epic::RED
            } else {
                iced::Color::from_rgb8(0x40, 0x54, 0x5a)
            }),
        ..Default::default()
    })
    .into();
    let stepper =
        range::controls::stepper_wrap("方案保留数", fraction_box, 26., step_msg(-5), step_msg(5));
    let limit_control: Element<'static, Message> = if limit_invalid {
        tooltip(
            stepper,
            text(format!(
                "范围 {}–{}，当前沿用 {active_limit}",
                gear::PLAN_LIMIT_MIN,
                gear::PLAN_LIMIT_MAX
            ))
            .size(12),
            tooltip::Position::Top,
        )
        .delay(epic::TIP_DETAIL)
        .padding(6)
        .gap(4)
        .snap_within_viewport(true)
        .style(epic::well_style)
        .into()
    } else {
        let hint = if state.plans.is_empty() {
            format!(
                "保留方案上限（{}–{}），点击分母输入或长按 −/+ 每次 ±5",
                gear::PLAN_LIMIT_MIN,
                gear::PLAN_LIMIT_MAX
            )
        } else {
            format!(
                "当前共 {} 个方案 · 保留上限 {active_limit}（{}–{}），点击分母输入或长按 −/+ 每次 ±5",
                state.plans.len(),
                gear::PLAN_LIMIT_MIN,
                gear::PLAN_LIMIT_MAX
            )
        };
        tip(stepper, hint, tooltip::Position::Top)
    };
    let can_undo = inventory.is_some_and(Inventory::can_undo);
    let bar_action = |label: &'static str, hint: Option<&'static str>, message: Option<Message>| {
        let control = button(text(label).size(12).font(title_font()))
            .padding([4, 9])
            .on_press_maybe(message)
            .style(|_, status| epic::button_style(ButtonKind::Secondary, status));
        if let Some(hint) = hint {
            tooltip(control, text(hint).size(12), tooltip::Position::Top)
                .delay(epic::TIP_HELP)
                .padding(6)
                .gap(4)
                .snap_within_viewport(true)
                .style(epic::well_style)
                .into()
        } else {
            control.into()
        }
    };
    let title_widget: Element<'static, Message> = if let Some(a) = analysis {
        let scope = if state.plans.first().is_some_and(|p| p.approximate) {
            "近似"
        } else {
            "完整枚举"
        };
        text(format!(
            "{}前沿 · {scope} · {} / {}",
            LABELS[a.axis],
            state.selected + 1,
            state.plans.len()
        ))
        .font(title_font())
        .size(14)
        .color(epic::TEXT)
        .into()
    } else {
        row![
            text("方案对比")
                .font(title_font())
                .size(14)
                .color(epic::TEXT),
            limit_control,
        ]
        .spacing(10)
        .align_y(Center)
        .into()
    };
    let controls = row![title_widget]
        .extend((state.plans.len() > 1).then(|| {
            let keys = state
                .sort
                .into_iter()
                .chain(state.secondary.iter().copied())
                .map(|(k, d)| format!("{}{}", k.display_name(state), if d { "↓" } else { "↑" }))
                .collect::<Vec<_>>();
            let (label, hint) = if state.multi_sort {
                if keys.is_empty() {
                    (
                        "多列排序 · 选列中".to_owned(),
                        "依次点击最多 3 个表头组合排序，再点同列反向".to_owned(),
                    )
                } else {
                    (format!("多列 ({})", keys.len()), keys.join(" → "))
                }
            } else {
                (
                    "多列排序".to_owned(),
                    "依次点击最多 3 个表头组合排序，再点同列反向".to_owned(),
                )
            };
            let kind = if state.multi_sort {
                ButtonKind::Secondary
            } else {
                ButtonKind::Ghost
            };
            let btn =
                button(container(text(label).size(12).align_x(Center)).center_x(Length::Fill))
                    .width(108)
                    .padding([2, 6])
                    .on_press(action(Event::MultiSort))
                    .style(move |_, status| epic::button_style(kind, status));
            tip(btn, hint, tooltip::Position::Top)
        }))
        .push(Space::new().width(Length::Fill))
        .extend((!state.plans.is_empty() && !state.running).then(|| {
            let dirty = state.changed();
            row![
                bar_action(
                    "穿戴为主配装",
                    Some(if dirty {
                        "请先重新生成配装"
                    } else {
                        "设为当前英雄主配装，替换原穿戴并更新装备归属"
                    }),
                    (!dirty).then(|| action(Event::Library(library::Command::Install))),
                ),
                bar_action(
                    "存为备选方案",
                    Some(if dirty {
                        "请先重新生成配装"
                    } else {
                        "仅存到配装库备选，不改变当前穿戴与装备归属"
                    }),
                    (!dirty).then(|| action(Event::Library(library::Command::SaveCopy))),
                ),
            ]
            .spacing(6)
            .into()
        }))
        .extend((state.shared && !state.running).then(|| {
            bar_action(
                "AI 全队配装",
                Some("按当前装备档为多英雄统一全局配装"),
                Some(action(Event::Roster(true))),
            )
        }))
        .extend(
            state
                .roster
                .as_ref()
                .map(|_| bar_action("查看全队方案", None, Some(action(Event::ShowRoster)))),
        )
        .extend(can_undo.then(|| {
            tip(
                icon_action(
                    '\u{e2a0}',
                    "撤销上次穿戴",
                    action(Event::Undo),
                    ButtonKind::Ghost,
                )
                .padding([3, 8]),
                "回退上次穿戴的装备、神器与刻印，并同步恢复配装库方案",
                tooltip::Position::Top,
            )
        }))
        .spacing(10)
        .align_y(Center)
        .height(26);
    let conversion_ctx = state.goal().conversion_context(hero, inventory);
    let line = |effective: &Build, index: Option<usize>| -> Element<'static, Message> {
        let selected = index == Some(state.selected);
        let hints = effective.conversion_hints(&conversion_ctx);
        let conversions: Vec<_> = effective
            .pieces
            .iter()
            .filter_map(|piece| {
                let hint = hints[piece.slot].as_ref()?;
                Some(conversion_short_text(piece, hint))
            })
            .collect();
        let number =
            text(index.map_or_else(|| "当前".into(), |number| format!("{:02}", number + 1)))
                .size(13)
                .font(title_font())
                .color(if selected {
                    epic::GOLD
                } else if index.is_none() {
                    AMBER
                } else {
                    epic::MUTED
                });
        let slot_cell: Element<'static, Message> = if conversions.is_empty() {
            container(number).width(48).into()
        } else {
            let hint = format!(
                "建议转换 {} 处副属性\n{}",
                conversions.len(),
                conversions.join("\n")
            );
            container(
                tooltip(
                    row![number, tinted_conversion_icon()]
                        .spacing(4)
                        .align_y(Center),
                    container(text(hint).size(12).wrapping(text::Wrapping::WordOrGlyph))
                        .max_width(300),
                    tooltip::Position::Top,
                )
                .delay(epic::TIP_ICON)
                .padding(6)
                .gap(4)
                .snap_within_viewport(true)
                .style(epic::well_style),
            )
            .width(48)
            .into()
        };
        let sets = effective
            .sets
            .iter()
            .filter_map(|name| SETS.iter().position(|set| set.1 == name))
            .fold(row![].width(70).spacing(2), |line, set| {
                line.push(icon(20 + set, 20))
            });
        let mut cells = row![motion::mark(index, selected, slot_cell), sets]
            .align_y(Center)
            .height(23);
        for metric in Metric::columns() {
            let value = metric.value(effective, hero, record);
            let value = match (analysis, metric) {
                (Some(_), Metric::Stat(i)) => effective.stats[i],
                _ => value,
            };
            let formatted = if metric == Metric::Score
                && let Some(a) = analysis
            {
                let v = objective(effective);
                match a.target {
                    Objective::Stat(i) => stat_amount(i, v),
                    Objective::Score => format!("{v:.1}"),
                    _ => grouped(v.round() as u64),
                }
            } else if metric == Metric::Score
                && let Some(formula) = damage
            {
                formula.estimate(effective).to_string()
            } else {
                metric.display(value)
            };
            let mut color = epic::TEXT;
            if index.is_some()
                && let Some(base) = effective_current.as_deref()
                && !matches!(metric, Metric::Borrowed | Metric::Score)
            {
                let prior = match (analysis, metric) {
                    (Some(_), Metric::Stat(i)) => base.stats[i],
                    _ => metric.value(base, hero, record),
                };
                if metric.display(prior) != formatted {
                    color = if value > prior {
                        iced::Color::from_rgb8(89, 241, 140)
                    } else {
                        iced::Color::from_rgb8(255, 112, 114)
                    };
                }
            }
            if let Some(a) = analysis
                && metric == Metric::Stat(a.axis)
            {
                color = epic::GOLD;
            }
            let cell = metric_cell(metric, formatted, color);
            cells = cells.push(
                if metric == Metric::Score
                    && damage.is_none()
                    && analysis.is_none_or(|a| a.target == Objective::Score)
                {
                    toolbar_hint(cell, "有效分明细", &effective.score_detail)
                } else {
                    cell
                },
            );
        }
        if analysis.is_some() {
            let loss = if index.is_none() || peak <= 0. {
                "—".to_string()
            } else if index == Some(0) {
                "最高".to_string()
            } else {
                format!("-{:.1}%", 100. * (peak - objective(effective)) / peak)
            };
            cells = cells.push(text(loss).size(12).color(epic::MUTED).width(64).center());
        }
        let content = button(cells)
            .width(Length::Fill)
            .padding([3, 9])
            .on_press_maybe(index.map(|number| action(Event::Select(number))))
            .style(move |_, status| {
                if selected || index.is_none() {
                    epic::list_item_style(selected, status)
                } else {
                    epic::button_style(ButtonKind::Ghost, status)
                }
            });
        container(content)
            .padding(iced::Padding::ZERO.right(12))
            .into()
    };
    let order = plan_order_for(state, &effective_plans, hero, record);
    let body: Element<'static, Message> = if order.is_empty() {
        let hint = if state.opening {
            "正在读取装备…"
        } else if state.running {
            "正在计算候选方案…"
        } else if inventory.is_none() {
            "暂无装备数据，请先导入或云同步"
        } else if state.applied.is_some() && current.is_some() {
            "当前穿戴已是最优"
        } else {
            "点击「生成配装」查看候选方案"
        };
        container(text(hint.to_owned()).size(13).color(epic::SUBTLE))
            .center(Length::Fill)
            .into()
    } else {
        let rows = order.into_iter().fold(column![].spacing(2), |rows, index| {
            rows.push(line(effective_plans[index].as_ref(), Some(index)))
        });
        scrollable(rows)
            .direction(table_scroll())
            .id("gear-results")
            .height(Length::Fill)
            .width(Length::Fill)
            .style(epic::scrollable_style)
            .into()
    };
    column![controls, header(state)]
        .extend(effective_current.as_deref().map(|plan| line(plan, None)))
        .push(body)
        .spacing(2)
        .height(Length::Fill)
        .into()
}

pub(super) fn roster(state: &Fitting) -> Element<'static, Message> {
    let (Some(report), Some(db), Some(inventory)) =
        (&state.roster, &state.catalog, &state.inventory)
    else {
        return close_button(ButtonKind::Ghost).into();
    };
    let title = if report.simulation {
        "全图鉴模拟"
    } else {
        "全队配装"
    };
    let controls = row![
        text(title).font(title_font()).size(17),
        text(format!(
            "{} 位已分配 · {} 位未分配",
            report.assigned.len(),
            report.skipped.len()
        ))
        .color(epic::MUTED)
        .size(13),
        Space::new().width(Length::Fill)
    ]
    .extend(
        (!report.assigned.is_empty() && !report.simulation && state.using_library_source()).then(
            || {
                tip(
                    action_button(
                        "一键全队穿戴",
                        action(Event::Library(library::Command::InstallRoster)),
                        ButtonKind::Primary,
                    ),
                    "为所有已分配英雄应用主配装，并更新本地装备归属",
                    tooltip::Position::Bottom,
                )
            },
        ),
    )
    .extend(
        (!report.assigned.is_empty() && !report.simulation).then(|| {
            tip(
                action_button(
                    "仅保存到配装库",
                    action(Event::Library(library::Command::CollectRoster)),
                    if state.using_library_source() {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Primary
                    },
                ),
                "仅将全部方案存入配装库，不改变当前穿戴",
                tooltip::Position::Bottom,
            )
        }),
    )
    .push(close_button(ButtonKind::Ghost))
    .spacing(8)
    .align_y(Center);
    let mut header = row![text("英雄").size(12).width(190)];
    for index in STAT_ORDER {
        header = header.push(
            text(LABELS[index])
                .width(Metric::Stat(index).width())
                .align_x(Center)
                .size(12)
                .color(epic::MUTED),
        );
    }
    header = header.push(text("借用").width(45).align_x(Center).size(12));
    let mut rows = column![].spacing(3);
    for (index, entry) in report.assigned.iter().enumerate() {
        let Some(base_hero) = db.heroes.get(&entry.hero) else {
            continue;
        };
        let mut scoped_hero = base_hero.clone();
        scoped_hero.instance.clone_from(&entry.instance);
        let hero = &scoped_hero;
        let machine_label = entry.instance.as_deref().and_then(|inst| {
            let mut records = Worn::instances(&inventory.worn, base_hero);
            let first = records.next()?;
            records.next()?;
            std::iter::once(first)
                .chain(Worn::instances(&inventory.worn, base_hero).skip(1))
                .position(|r| r.instance.as_deref() == Some(inst))
                .map(|idx| format!("{}号机", idx + 1))
        });
        let identity = row![text(index + 1).size(12).width(24).color(epic::MUTED)]
            .extend(artwork(&format!("hero/{}", hero.id), 29).map(Into::into))
            .push(text(hero.name.clone()).size(13))
            .extend(machine_label.map(|label| text(label).size(11).color(AMBER).into()))
            .align_y(Center)
            .spacing(6)
            .width(190);
        let mut cells = row![identity].align_y(Center);
        for attr in STAT_ORDER {
            let metric = Metric::Stat(attr);
            let value = metric.value(&entry.plan, hero, None);
            cells = cells.push(metric_cell(metric, metric.display(value), epic::TEXT));
        }
        let borrowed = entry
            .plan
            .borrowed(hero, Worn::for_hero(&inventory.worn, hero));
        cells = cells.push(
            text(borrowed)
                .width(45)
                .align_x(Center)
                .size(13)
                .color(if borrowed > 0 { AMBER } else { epic::MUTED }),
        );
        rows = rows.push(
            button(cells)
                .width(Length::Fill)
                .padding([4, 8])
                .on_press(action(Event::InspectRoster(index)))
                .style(|_, status| epic::button_style(ButtonKind::Ghost, status)),
        );
    }
    if !report.skipped.is_empty() {
        rows = rows.push(separator()).push(
            container(
                text(format!("未分配英雄（{} 位）", report.skipped.len()))
                    .size(12)
                    .font(title_font())
                    .color(epic::MUTED),
            )
            .padding([4, 8]),
        );
    }
    for (id, reason) in &report.skipped {
        let name = db
            .heroes
            .get(id)
            .map_or(id.as_str(), |hero| hero.name.as_str());
        rows = rows.push(
            container(row![
                text(name.to_owned()).size(13).width(190),
                text(reason.clone()).size(12).color(AMBER)
            ])
            .padding([6, 8]),
        );
    }
    container(
        column![
            controls,
            separator(),
            container(header).padding(iced::Padding::new(2.).left(8.).right(20.)),
            scrollable(rows.padding(iced::Padding::ZERO.right(12)))
                .direction(table_scroll())
                .height(Length::Fill)
                .style(epic::scrollable_style)
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(18)
    .style(epic::group_style)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_clicks_match_display_order_and_keep_selected_plan() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let mut app = ShopBotApp::default();
        app.fitting.plans = Arc::new(
            [(180., 11.), (205., 3.), (180., 11.), (165., 3.)]
                .map(|(speed, dual)| Build {
                    stats: [0., 0., 0., speed, 0., 0., 0., 0., dual],
                    overflow: Default::default(),
                    accessories: Accessories::default(),
                    imprint: None,
                    score: 0.,
                    score_detail: String::new(),
                    sets: vec![],
                    pieces: vec![],
                    approximate: false,
                })
                .into(),
        );
        let speed = Metric::Stat(3);
        let dual = Metric::Stat(8);
        assert_eq!(dual.display(11.), "11%");
        assert_eq!(Metric::Stat(4).display(100.), "100%");
        assert_eq!(Metric::Stat(4).display(99.9), "99.9%");
        assert_eq!(Metric::Stat(5).display(350.), "350%");
        assert_eq!(Metric::Stat(6).display(165.), "165%");
        assert_eq!(Metric::Stat(7).display(117.), "117%");
        assert_eq!(
            Metric::columns().map(Metric::name).collect::<Vec<_>>(),
            [
                "攻击",
                "防御",
                "生命",
                "速度",
                "暴击",
                "暴伤",
                "命中",
                "抗性",
                "夹攻率",
                "均分",
                "借用",
                "有效分"
            ]
        );
        let _ = app.gear_event(Event::MultiSort);
        let _ = app.gear_event(Event::Sort(dual));
        let _ = app.gear_event(Event::Sort(speed));
        assert_eq!(plan_order(&app.fitting, hero, None), [0, 2, 1, 3]);
        let _ = app.gear_event(Event::Sort(speed));
        assert_eq!(plan_order(&app.fitting, hero, None), [0, 2, 3, 1]);
        let _ = app.gear_event(Event::MultiSort);
        let _ = app.gear_event(Event::Select(1));
        assert_eq!(speed.arrow(app.fitting.sort), None);
        assert_eq!(plan_order(&app.fitting, hero, None), [0, 1, 2, 3]);
        for (metric, symbol, order) in [
            (speed, "↓", [1, 0, 2, 3]),
            (speed, "↑", [3, 0, 2, 1]),
            (speed, "↓", [1, 0, 2, 3]),
            (Metric::Borrowed, "↑", [0, 1, 2, 3]),
            (dual, "↓", [0, 2, 1, 3]),
            (dual, "↑", [1, 3, 0, 2]),
            (speed, "↓", [1, 0, 2, 3]),
        ] {
            let _ = app.gear_event(Event::Sort(metric));
            assert_eq!(metric.arrow(app.fitting.sort), Some(symbol));
            assert_eq!(plan_order(&app.fitting, hero, None), order);
            assert_eq!(app.fitting.selected, 1);
        }
        assert_eq!(Metric::Score.display_name(&app.fitting), "有效分");
        app.fitting.applied = Some(Goal {
            damage_skill: Some(3),
            ..Default::default()
        });
        assert_eq!(Metric::Score.display_name(&app.fitting), "预估伤害");
        app.fitting.applied_analysis = Some(Analysis {
            axis: 3,
            target: Objective::Bulk,
        });
        assert_eq!(Metric::Score.display_name(&app.fitting), "有效生命");
    }
}
