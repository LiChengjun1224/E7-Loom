//! 资源库的英雄、装备、神器和配装详情。
use super::*;
use iced::widget::column;

impl ShopBotApp {
    pub(in crate::ui::main_window) fn library_detail(&self) -> (Element<'_, Message>, u32, u32) {
        let state = &self.fitting.library;
        let Some(catalog) = &self.fitting.catalog else {
            return (Space::new().into(), 0, 0);
        };
        let Some(data) = state.display_data(catalog) else {
            return (Space::new().into(), 0, 0);
        };
        let Some(index) = state
            .selected
            .filter(|index| *index < data.counts()[state.tab])
        else {
            return (Space::new().into(), 0, 0);
        };
        let item = data
            .inventory
            .as_ref()
            .filter(|_| state.tab == 1)
            .and_then(|inv| inv.items.get(index));
        let (title, width, height) = match state.tab {
            0 => ("英雄详情", 936, 616),
            1 if item.is_some_and(gear::Piece::can_recommend) => ("装备详情", 736, 442),
            1 => ("装备详情", 336, 390),
            2 => ("神器详情", 596, 464),
            _ => ("配装详情", 920, 600),
        };
        let body = self.entry_detail(data, catalog, index);
        let panel = if state.tab == 0 {
            container(body)
                .padding([16, 20])
                .style(epic::group_style)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            let gear = state.tab == 1;
            let heading = row![text(title).size(18).font(title_font())]
                .extend(item.map(|piece| {
                    let (label, color) = if !piece.owner.is_empty() {
                        ("已佩戴", epic::GREEN)
                    } else if piece.stored {
                        ("库存", epic::BLUE)
                    } else {
                        ("未佩戴", epic::MUTED)
                    };
                    container(text(label).size(11))
                        .center_x(54)
                        .center_y(20)
                        .style(move |_| epic::pill_style(color))
                        .into()
                }))
                .push(Space::new().width(Length::Fill))
                .spacing(8)
                .align_y(Center);
            container(
                column![heading.push(close_button(ButtonKind::Ghost)), body]
                    .spacing(if gear { 8 } else { 12 })
                    .padding(if gear { [12, 16] } else { [18, 22] }),
            )
            .style(epic::group_style)
            .width(Length::Fill)
            .height(if gear { Length::Shrink } else { Length::Fill })
            .into()
        };
        (panel, width, height)
    }

    fn entry_detail<'frame>(
        &'frame self,
        data: &'frame Snapshot,
        catalog: &'frame Catalog,
        index: usize,
    ) -> Element<'frame, Message> {
        let state = &self.fitting.library;
        let can_equip = state.preview.is_none()
            && !state.busy
            && !self.fitting.running
            && !self.fitting.opening
            && data
                .inventory
                .as_ref()
                .is_some_and(|inventory| !inventory.items.is_empty());
        let detail = match state.tab {
            0 => hero_detail(
                data,
                catalog,
                index,
                can_equip,
                state.hero_instance.as_deref(),
            ),
            1 => gear_detail(data, catalog, index, &state.reforge_preview),
            2 => artifact_detail(data, catalog, index),
            _ => plan_detail(data, catalog, index, &state.reforge_preview),
        };
        let detail = motion::change((index, &state.hero_instance), 0, detail);
        let mut right = column![detail].spacing(10).width(Length::Fill);
        if state.tab == 3 {
            let mut actions = row![].spacing(8).align_y(Center);
            let is_copy = data.plans[index].role == vault::PlanRole::Copy;
            let is_unworn_primary = !is_copy
                && data.plans[index].complete()
                && data.inventory.as_deref().is_some_and(|inventory| {
                    !data.plans[index].is_worn(inventory, catalog, &data.indices)
                });
            let can_delete = state.preview.is_none()
                && !state.busy
                && !self.fitting.running
                && !self.fitting.opening;
            if can_delete && state.confirm_delete_plan == Some(index) {
                let has_backup = !is_copy
                    && data.plans.iter().enumerate().any(|(i, other)| {
                        i != index
                            && other.hero == data.plans[index].hero
                            && other.instance == data.plans[index].instance
                            && other.role == vault::PlanRole::Copy
                    });
                let prompt = if has_backup {
                    "删除主配装后，首个备选将自动升为主配装并更新穿戴"
                } else {
                    "确认删除该配装方案？删除后不可恢复"
                };
                actions = actions
                    .push(text(prompt).size(12).color(AMBER))
                    .push(action_button(
                        "取消",
                        message(Command::AskDeletePlan(None)),
                        ButtonKind::Secondary,
                    ))
                    .push(action_button(
                        "确认删除",
                        message(Command::DeletePlan(index)),
                        ButtonKind::Danger,
                    ));
            } else {
                if !is_copy && can_delete {
                    let locked = data.plans[index].borrow_locked;
                    let kind = if locked {
                        ButtonKind::Info
                    } else {
                        ButtonKind::Secondary
                    };
                    actions = actions.push(tip(
                        button(
                            row![
                                batch_lock_icon(locked, 15),
                                text(if locked { "已锁定" } else { "未锁定" }).size(12),
                            ]
                            .spacing(5)
                            .align_y(Center),
                        )
                        .padding([7, 12])
                        .on_press(message(Command::TogglePlanBorrowLock(index)))
                        .style(move |_, status| epic::button_style(kind, status)),
                        if locked {
                            "已锁定：方案内的 6 件装备不会被借装（不影响批量配装组内互借）"
                        } else {
                            "未锁定：点击锁定，6 件装备不会被借装（不影响批量配装组内互借）"
                        },
                        tooltip::Position::Top,
                    ));
                }
                if can_equip {
                    actions = actions.push(tip(
                        action_button(
                            "载入方案",
                            message(Command::EquipAt(index)),
                            if !is_copy && !is_unworn_primary {
                                ButtonKind::Primary
                            } else {
                                ButtonKind::Secondary
                            },
                        ),
                        "前往智能配装页并载入此方案",
                        tooltip::Position::Top,
                    ));
                }
                if can_equip && is_copy && data.plans[index].complete() {
                    actions = actions.push(tip(
                        action_button(
                            "设为主配装",
                            message(Command::SwitchPrimary(index)),
                            ButtonKind::Primary,
                        ),
                        "升为该英雄主配装，原主配装退回备选并更新穿戴",
                        tooltip::Position::Top,
                    ));
                } else if can_equip && is_unworn_primary {
                    actions = actions.push(tip(
                        action_button(
                            "重新穿戴",
                            message(Command::ReapplyPrimary(index)),
                            ButtonKind::Primary,
                        ),
                        "将该主配装的装备重新标记为本英雄穿戴",
                        tooltip::Position::Top,
                    ));
                }
                if can_delete {
                    actions = actions.push(action_button(
                        "删除方案",
                        message(Command::AskDeletePlan(Some(index))),
                        ButtonKind::Danger,
                    ));
                }
            }
            if can_equip || can_delete {
                right = right.push(motion::change(
                    state.confirm_delete_plan,
                    0,
                    container(actions).align_right(Length::Fill),
                ));
            }
        } else if state.tab != 0 && can_equip {
            let already_active = (!data.is_stored() || self.fitting.using_library_source())
                && self.fitting.inventory.as_deref().is_some_and(|inv| {
                    inv.key() == data.entry.key
                        && data
                            .inventory
                            .as_deref()
                            .is_none_or(|current| inv.path == current.path)
                });
            let action = action_button(
                if already_active {
                    "前往智能配装"
                } else {
                    "切换此数据源去配装"
                },
                message(Command::UseCurrent),
                ButtonKind::Primary,
            );
            right = right.push(container(action).align_right(Length::Fill));
        }
        right.into()
    }
}

pub(super) fn detail_hero(
    base: &Hero,
    inventory: Option<&Inventory>,
    preferred: Option<&str>,
) -> (Hero, Option<String>) {
    let copies: Vec<_> = inventory
        .map(|inventory| Worn::instances(&inventory.worn, base).collect())
        .unwrap_or_default();
    let selected = if copies.len() > 1 {
        preferred
            .filter(|id| {
                copies
                    .iter()
                    .any(|record| record.instance.as_deref() == Some(*id))
            })
            .or_else(|| copies.first().and_then(|record| record.instance.as_deref()))
            .map(str::to_owned)
    } else {
        None
    };
    let mut hero = base.clone();
    hero.instance.clone_from(&selected);
    (hero, selected)
}

fn hero_detail(
    data: &Snapshot,
    catalog: &Catalog,
    index: usize,
    can_equip: bool,
    preferred_instance: Option<&str>,
) -> Element<'static, Message> {
    let record = description(data, catalog, 0, index);
    let portrait = record.image(80);
    let Some(base) = catalog.heroes.get(&data.atlas[index]) else {
        return row![
            portrait,
            column![text(record.name).size(20), text(record.value).size(14)].spacing(6),
            Space::new().width(Length::Fill),
            close_button(ButtonKind::Ghost)
        ]
        .spacing(12)
        .into();
    };
    let inventory = data.inventory.as_deref();
    // 多号机必须明确绑定到一台，否则 Worn::for_hero 无法选出专属装备。
    let (hero, selected) = detail_hero(base, inventory, preferred_instance);
    let instance_buttons = super::super::picker::instance_selector(
        inventory,
        base,
        selected.as_deref(),
        true,
        |id, instance| Event::Library(Command::Instance(id, instance)),
    );
    let status_pill = if hero.beta {
        Some(pill("Beta", BETA_COLOR))
    } else if inventory
        .and_then(|inv| Worn::for_hero(&inv.worn, &hero))
        .is_some_and(|w| w.stored)
    {
        Some(pill("库存", epic::BLUE))
    } else if index >= data.heroes.len() {
        Some(pill("未拥有", epic::MUTED))
    } else {
        // 已拥有状态默认隐藏，仅保留星级与非常态标识，避免挤压多号机按钮。
        None
    };
    let mut name_row = row![text(record.name).size(20).font(title_font())]
        .spacing(10)
        .align_y(Center);
    if let Some(buttons) = instance_buttons {
        name_row = name_row.push(buttons);
    }
    let identity = column![
        row![stars(gear::battle::stars(&hero), false)]
            .extend(status_pill)
            .spacing(7)
            .align_y(Center),
        name_row,
        hero_traits(&hero, 17, 4),
    ]
    .spacing(5)
    .width(Length::FillPortion(4));
    let heading = row![
        portrait,
        identity,
        container(stat_grid(hero.base, None)).width(Length::FillPortion(6)),
        column![close_button(ButtonKind::Ghost)]
            .extend(can_equip.then(|| {
                action_button(
                    if index < data.heroes.len() {
                        "去配装"
                    } else {
                        "模拟配装"
                    },
                    message(Command::EquipAt(index)),
                    ButtonKind::Primary,
                )
                .padding([6, 12])
                .into()
            }))
            .align_x(iced::Alignment::End)
            .spacing(14)
    ]
    .spacing(14)
    .align_y(Center);
    let equipped = gear::skills::exclusive(&hero, data.inventory.as_deref());
    let columns = row![]
        .extend((1..=3).map(|slot| skills::detail(&hero, slot, equipped)))
        .spacing(18);
    column![
        heading,
        separator(),
        scrollable(columns)
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::hidden(),
            ))
            .height(Length::Fill)
    ]
    .spacing(10)
    .height(Length::Fill)
    .into()
}

fn plan_detail(
    data: &Snapshot,
    catalog: &Catalog,
    index: usize,
    reforge_preview: &std::collections::HashSet<String>,
) -> Element<'static, Message> {
    let plan = &data.plans[index];
    let record = description(data, catalog, 3, index);
    let unit = catalog.heroes.get(&plan.hero).cloned().map(|mut hero| {
        hero.instance.clone_from(&plan.instance);
        hero
    });
    let hero = unit.as_ref();
    let inventory = data.inventory.as_deref();
    let has_exclusive = hero.is_some_and(gear::Accessories::has_exclusive);

    let mut left = column![].spacing(6).width(310).height(Length::Fill);
    let mut info = column![
        text(record.name.clone())
            .size(22)
            .font(title_font())
            .line_height(1.15)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
    ]
    .spacing(4);
    if let Some(hero) = hero {
        info = info.push(hero_traits_sized(hero, 17, 3, 14));
    }
    left = left.push(
        row![
            plan_portrait(
                if data.heroes.contains(&plan.hero) {
                    record.image(74)
                } else {
                    unowned_portrait(record.image(74), false)
                },
                instance_number(data, catalog, plan),
                if plan.role == vault::PlanRole::Copy {
                    Some(("备选", epic::SURFACE_HI, epic::TEXT, epic::BLUE))
                } else if inventory
                    .is_some_and(|inventory| plan.complete()
                        && !plan.is_worn(inventory, catalog, &data.indices))
                {
                    Some(("未穿戴", epic::SURFACE_HI, epic::TEXT, AMBER))
                } else {
                    None
                },
                plan_is_stored(data, catalog, plan),
            ),
            info.width(Length::Fill)
        ]
        .spacing(10)
        .align_y(Center),
    );
    left = left.push(separator());

    let mut accessories: Option<Element<'static, Message>> = None;
    let mut imprint: Option<Imprint> = None;
    let mut resolved_goal: Option<Goal> = None;
    if let (Some(hero), Some(inventory)) = (hero, inventory) {
        let goal = plan.saved_goal(hero, inventory);
        let resolved = goal.accessories.resolve(hero, Some(inventory)).ok();
        accessories = Some(accessory_pair(
            plan_artifact_card(resolved.as_ref()),
            has_exclusive.then(|| plan_exclusive_card(hero, inventory, resolved.as_ref())),
        ));
        imprint = goal.selected_imprint(hero, Some(inventory));
        resolved_goal = Some(goal);
    }
    if let Some(hero) = hero {
        left = left.push(plan_imprint_row(imprint));
        left = left.push(plan_skill_row(hero, inventory));
    }
    let pieces: [Option<&gear::Piece>; 6] = std::array::from_fn(|slot| {
        let position = data.indices.get(&plan.pieces[slot])?;
        data.inventory
            .as_ref()?
            .items
            .get(*position)
            .filter(|piece| piece.slot == slot)
    });
    let any_reforged = pieces
        .iter()
        .flatten()
        .any(|piece| piece.can_reforge_preview() && reforge_preview.contains(&piece.id));
    let preview_pieces: Vec<gear::Piece> = if any_reforged {
        pieces
            .iter()
            .flatten()
            .map(|piece| {
                if reforge_preview.contains(&piece.id)
                    && let Some(projected) = piece.reforged_preview()
                {
                    projected
                } else {
                    (*piece).clone()
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let (panel_stats, panel_overflow) = if any_reforged
        && plan.stats.is_some()
        && let (Some(hero), Some(goal)) = (hero, resolved_goal.as_ref())
        && let Ok((stats, overflow)) = goal.preview_panel(hero, inventory, &preview_pieces)
    {
        (Some(stats), overflow)
    } else {
        (plan.stats, plan.overflow)
    };
    if let Some(panel) = panel_stats {
        left = left.push(plan_stat_list(panel, panel_overflow));
    }
    let accessories = accessories.unwrap_or_else(|| {
        accessory_pair(
            accessory_card("神器", None, "未佩戴".into(), None, Vec::new()),
            has_exclusive.then(exclusive_placeholder),
        )
    });
    let mut sets = row![text("生效套装").size(13).color(epic::MUTED)]
        .spacing(6)
        .align_y(Center);
    let mut active = active_sets(data, plan).peekable();
    if active.peek().is_none() {
        sets = sets.push(text("散件").size(13));
    }
    for set in active {
        sets = sets
            .push(icon(20 + set, 19))
            .push(text(SETS[set].1).size(13));
    }
    if pieces.iter().all(Option::is_some) {
        let total: u32 = if any_reforged {
            preview_pieces
                .iter()
                .map(gear::Piece::equipment_score)
                .sum()
        } else {
            pieces
                .iter()
                .flatten()
                .map(|piece| piece.equipment_score())
                .sum()
        };
        sets = sets.push(Space::new().width(Length::Fill)).push(
            text(format!("均分 {:.1}", f64::from(total) / 6.))
                .size(14)
                .font(title_font())
                .color(if any_reforged { epic::GOLD } else { AMBER }),
        );
    }
    let mut equipment = column![accessories, separator(), sets]
        .spacing(10)
        .width(Length::Fill);
    let cell = |slot: usize| -> Element<'static, Message> {
        match pieces[slot] {
            Some(piece) => {
                let can_reforge = piece.can_reforge_preview();
                let active = can_reforge && reforge_preview.contains(&piece.id);
                let toggle =
                    can_reforge.then(|| message(Command::ToggleReforgePreview(piece.id.clone())));
                piece_card_interactive(
                    piece,
                    data.inventory.as_deref(),
                    catalog,
                    false,
                    active,
                    toggle,
                )
            }
            None => container(text(format!("{} · 未佩戴", SLOTS[slot])).color(epic::MUTED))
                .center(Length::Fill)
                .into(),
        }
    };
    for slot in 0..3 {
        equipment = equipment.push(
            row![cell(slot), cell(slot + 3)]
                .height(Length::Fill)
                .spacing(12),
        );
    }
    row![
        left,
        container(Space::new())
            .width(1)
            .height(Length::Fill)
            .style(epic::divider_style),
        equipment
    ]
    .spacing(18)
    .height(Length::Fill)
    .into()
}

fn accessory_pair(
    artifact: Element<'static, Message>,
    exclusive: Option<Element<'static, Message>>,
) -> Element<'static, Message> {
    let mut pair = row![container(artifact).width(Length::Fill)]
        .spacing(16)
        .align_y(iced::Alignment::Start);
    if let Some(exclusive) = exclusive {
        pair = pair.push(container(exclusive).width(Length::Fill));
    }
    pair.into()
}

fn accessory_card(
    label: &'static str,
    picture: Option<Element<'static, Message>>,
    title: String,
    level: Option<u8>,
    lines: Vec<Element<'static, Message>>,
) -> Element<'static, Message> {
    let missing = title == "未佩戴";
    let picture: Element<'static, Message> = match picture {
        Some(picture) => picture,
        None => container(Space::new())
            .center_x(54)
            .center_y(60)
            .style(epic::well_style)
            .into(),
    };
    let mut info = column![
        text(label).size(11).color(epic::MUTED),
        row![
            text(title)
                .size(14)
                .color(if missing { epic::MUTED } else { epic::TEXT })
        ]
        .extend(level.map(|n| text(format!("+{n}")).size(14).color(AMBER).into()))
        .spacing(4),
    ]
    .spacing(2);
    if !lines.is_empty() {
        info = info.push(column(lines).spacing(2));
    }
    row![picture, info.width(Length::Fill)]
        .spacing(10)
        .align_y(iced::Alignment::Start)
        .into()
}

fn plan_artifact_card(active: Option<&gear::Accessories>) -> Element<'static, Message> {
    let Some(item) = active.and_then(|active| active.item()) else {
        return accessory_card("神器", None, "未佩戴".into(), None, Vec::new());
    };
    let level = active.and_then(|active| active.level).unwrap_or(0);
    let mut lines = Vec::new();
    for (index, value) in item.stats(level).into_iter().enumerate() {
        if value > 0. {
            lines.push(
                row![
                    stat_icon(index, 14),
                    text(STAT_NAMES[index]).size(12).color(epic::MUTED),
                    text(stat_amount(index, value)).size(12).font(title_font()),
                ]
                .spacing(6)
                .align_y(Center)
                .into(),
            );
        }
    }
    accessory_card(
        "神器",
        artwork_sized(&item.icon, 54, 60).map(Into::into),
        item.name.clone(),
        Some(level),
        lines,
    )
}

const EXCLUSIVE_WIDTH: u32 = 56;
const EXCLUSIVE_HEIGHT: u32 = 65;
const EXCLUSIVE_INNER_WIDTH: u32 = 51;
const EXCLUSIVE_INNER_HEIGHT: u32 = 58;

fn exclusive_picture(
    item: Option<&gear::Accessory>,
    width: u32,
    height: u32,
) -> Element<'static, Message> {
    let Some(handle) = item.and_then(|item| artwork_handle(&item.icon)) else {
        return exclusive_placeholder_frame(width, height).into();
    };
    let inner_width = EXCLUSIVE_INNER_WIDTH * width / EXCLUSIVE_WIDTH;
    let inner_height = EXCLUSIVE_INNER_HEIGHT * height / EXCLUSIVE_HEIGHT;
    let inner = stack![
        exclusive_background(inner_width, inner_height),
        image(handle.clone())
            .width(inner_width)
            .height(inner_height),
    ]
    .width(inner_width)
    .height(inner_height);
    stack![
        exclusive_frame(width, height),
        container(inner).center_x(width).center_y(height),
    ]
    .width(width)
    .height(height)
    .into()
}

fn exclusive_placeholder() -> Element<'static, Message> {
    accessory_card(
        "专属装备",
        Some(exclusive_picture(None, EXCLUSIVE_WIDTH, EXCLUSIVE_HEIGHT)),
        "未佩戴".into(),
        None,
        Vec::new(),
    )
}

fn plan_exclusive_card(
    hero: &Hero,
    inventory: &Inventory,
    active: Option<&gear::Accessories>,
) -> Element<'static, Message> {
    let Some(item) = gear::Accessories::exclusive(hero, Some(inventory)) else {
        return exclusive_placeholder();
    };
    let value = active.and_then(|active| active.exclusive_value);
    let label = gear::skills::exclusive(hero, Some(inventory)).map_or_else(
        || {
            if active.is_some() {
                format!("{} · 词条未识别", item.name)
            } else {
                item.name.clone()
            }
        },
        |(slot, index, _)| format!("{} · {index} (S{slot})", item.name),
    );
    let mut lines = Vec::new();
    if let Some(range) = item.range {
        let index = range.stat_index();
        lines.push(
            row![
                stat_icon(index, 14),
                text(STAT_NAMES[index]).size(12).color(epic::MUTED),
                text(value.map_or_else(|| "待设".into(), |value| range.label(value)))
                    .size(12)
                    .font(title_font()),
            ]
            .spacing(6)
            .align_y(Center)
            .into(),
        );
    }
    accessory_card(
        "专属装备",
        Some(exclusive_picture(
            Some(item),
            EXCLUSIVE_WIDTH,
            EXCLUSIVE_HEIGHT,
        )),
        label,
        None,
        lines,
    )
}

const PLAN_EDGE: u32 = 220;
const PLAN_SKILL: u32 = 70;
const PLAN_IMPRINT: u32 = 106 - PLAN_SKILL;

fn plan_imprint_row(bonus: Option<Imprint>) -> Element<'static, Message> {
    let symbol = imprint_symbol(bonus);
    let grade = imprint_grade(bonus);
    let color = if bonus.is_some() {
        imprint_color(grade as u8)
    } else {
        epic::MUTED
    };
    row![
        image(imprint_mark(symbol, grade.min(5))).height(PLAN_IMPRINT),
        grade_icon_sized(grade, 24),
        text(bonus.map_or_else(|| "未激活".into(), Imprint::description))
            .size(14)
            .font(title_font())
            .color(color),
    ]
    .spacing(6)
    .align_y(Center)
    .width(PLAN_EDGE)
    .height(PLAN_IMPRINT)
    .into()
}

fn plan_skill_row(hero: &Hero, inventory: Option<&Inventory>) -> Element<'static, Message> {
    row![]
        .spacing((PLAN_EDGE - 3 * PLAN_SKILL) / 2)
        .extend((1..=3).map(|n| {
            skills::hint(
                skills::icon(hero, n, PLAN_SKILL),
                hero,
                n,
                gear::Goal::default().equipped_formula(hero, n, inventory),
                None,
                [0; 3],
                gear::skills::exclusive(hero, inventory),
                None,
            )
        }))
        .into()
}

pub(super) fn plan_stat_list(
    stats: gear::Stats,
    overflow: gear::Overflow,
) -> Element<'static, Message> {
    let mut list = column![].width(Length::Fill).height(Length::Fill);
    for (position, index) in STAT_ORDER.into_iter().enumerate() {
        if position > 0 {
            list = list.push(Space::new().height(Length::Fill));
        }
        let excess = overflow.amount(index);
        let primary = row![
            stat_icon(index, 17),
            text(STAT_NAMES[index]).size(13).color(epic::MUTED),
            Space::new().width(Length::Fill),
            text(stat_amount(index, stats[index]))
                .font(title_font())
                .size(15)
                .wrapping(iced::widget::text::Wrapping::None),
        ]
        .width(PLAN_EDGE)
        .spacing(10)
        .align_y(Center);
        let line = row![primary]
            .extend(overflow_label(index, excess, true))
            .spacing(4)
            .align_y(Center);
        let line: Element<'static, Message> = if matches!(index, 4 | 5 | 8) && excess > 0. {
            let hint = panel_hint(index, stats[index], excess);
            tooltip(line, text(hint).size(12), tooltip::Position::Top)
                .delay(epic::TIP_DETAIL)
                .padding(6)
                .style(epic::well_style)
                .into()
        } else {
            line.into()
        };
        list = list.push(line);
    }
    list.into()
}

fn gear_detail(
    data: &Snapshot,
    catalog: &Catalog,
    index: usize,
    reforge_preview: &std::collections::HashSet<String>,
) -> Element<'static, Message> {
    let inventory = data.inventory.as_ref().unwrap();
    let piece = &inventory.items[index];
    let record = description(data, catalog, 1, index);
    let projected = if piece.reforge.is_some() && reforge_preview.contains(&piece.id) {
        piece.reforged_preview()
    } else {
        None
    };
    let shown = projected.as_ref().unwrap_or(piece);
    let previewing = projected.is_some();
    let owner = Worn::wearer(&inventory.worn, catalog, piece);
    let score = column![
        text(shown.equipment_score().to_string())
            .size(34)
            .line_height(1.)
            .font(title_font())
            .color(epic::GREEN),
        text(if previewing {
            "重铸预览"
        } else {
            "装备分"
        })
        .size(12)
        .color(if previewing { epic::GOLD } else { epic::MUTED })
    ]
    .align_x(Center)
    .spacing(2);
    let score_display: Element<'static, Message> = if piece.can_reforge_preview() {
        reforge_score(
            piece,
            previewing,
            button(score)
                .padding(0)
                .on_press(message(Command::ToggleReforgePreview(piece.id.clone())))
                .style(|_, _| button::Style::default()),
        )
    } else {
        score.into()
    };
    let header = row![
        piece_thumbnail(piece, shown, previewing, artwork),
        container(
            text(record.name)
                .size(15)
                .font(title_font())
                .line_height(1.25)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        )
        .center_y(PIECE_FACE_WIDTH)
        .width(Length::Fill),
        container(score_display).center_x(64)
    ]
    .spacing(8)
    .align_y(Center);
    let recommend = piece.can_recommend();
    let mut info = column![
        header,
        separator(),
        container(gear_stat(
            &shown.main,
            piece.mods,
            0,
            previewing && shown.main.amount > piece.main.amount
        ))
        .center_y(if recommend { 30 } else { 35 }),
        separator()
    ]
    .spacing(if recommend { 13 } else { 8 });
    for (i, stat) in shown.subs.iter().enumerate() {
        let boosted = previewing && stat.amount > piece.subs[i].amount;
        info = info.push(
            container(gear_stat(stat, piece.mods, i + 1, boosted)).center_y(if recommend {
                28
            } else {
                20
            }),
        );
    }
    if recommend {
        return row![
            info.width(264),
            container(Space::new().width(1).height(310)).style(epic::divider_style),
            recommendations(shown, catalog)
        ]
        .spacing(17)
        .into();
    }
    if !piece.owner.is_empty() {
        let name = owner.map_or_else(
            || owner_name(catalog, &piece.owner),
            |hero| hero.name.clone(),
        );
        info = info.push(separator()).push(
            row![
                container(text("佩戴者").size(13).color(epic::MUTED))
                    .padding(iced::Padding::ZERO.right(6))
            ]
            .extend(
                owner
                    .and_then(|hero| artwork(&format!("hero/{}", hero.id), 26))
                    .map(Into::into),
            )
            .push(text(name).size(14))
            .spacing(6)
            .align_y(Center),
        );
    }
    info.width(Length::Fill).into()
}

fn recommendations(piece: &gear::Piece, catalog: &Catalog) -> Element<'static, Message> {
    let ranked = piece.recommended_heroes(catalog);
    let future = gear::Piece::is_future_potential(&ranked);
    let mut title_row = row![text("推荐英雄").size(15).font(title_font())]
        .spacing(8)
        .align_y(Center);
    if future {
        let note = if ranked.is_empty() {
            "当前版本暂无合适英雄，可留作后续新英雄备选"
        } else {
            "当前版本暂无高契合英雄（最高契合度低于 75%），可留作后续新英雄或冷门构筑备选"
        };
        title_row = title_row.push(
            tooltip(
                pill("未来可期", AMBER),
                container(
                    text(note)
                        .size(12)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                )
                .max_width(240),
                tooltip::Position::Bottom,
            )
            .delay(epic::TIP_DETAIL)
            .padding(7)
            .style(epic::well_style),
        );
    }
    let mut grid = column![
        title_row
            .push(Space::new().width(Length::Fill))
            .push(text("契合度 ↓").size(12).color(epic::MUTED))
    ]
    .spacing(10)
    .width(Length::Fill);
    if ranked.is_empty() {
        return grid
            .push(text("暂无适合这件装备的英雄").size(14).color(epic::MUTED))
            .into();
    }
    for group in ranked.chunks(5) {
        let mut line = row![].width(Length::Fill);
        for fit in group {
            let hero = fit.hero;
            let color = match fit.percent {
                90.0.. => iced::Color::from_rgb8(0x68, 0xde, 0x9f),
                60.0..90.0 => iced::Color::from_rgb8(0xef, 0xc6, 0x6c),
                _ => iced::Color::from_rgb8(0xed, 0x85, 0x85),
            };
            let face: Element<'static, Message> = artwork(&format!("hero/{}", hero.id), 54)
                .map(|image| image.border_radius(27).into())
                .unwrap_or_else(|| {
                    text(hero.name.chars().next().unwrap_or('？').to_string()).into()
                });
            let ring = container(face).center(59).style(move |_| container::Style {
                border: iced::Border {
                    color: color.scale_alpha(0.29),
                    width: 2.5,
                    radius: 30.into(),
                },
                ..Default::default()
            });
            let mut portrait = stack![container(ring).center_x(66).align_bottom(61)];
            if let Some(badge) = portrait_element(&hero.element) {
                portrait = portrait.push(badge);
            }
            if let Some(role) = ROLES.iter().position(|r| *r == hero.role) {
                portrait = portrait.push(container(icon(role, 21)).align_right(66));
            }
            let cell = column![
                portrait,
                row![
                    text(fit.percent.to_string())
                        .size(17)
                        .font(title_font())
                        .color(color),
                    text("%").size(13).font(title_font()).color(color)
                ]
                .align_y(iced::Alignment::End)
            ]
            .spacing(3)
            .align_x(Center);
            line = line.push(
                container(
                    tooltip(cell, hints::affinity(piece, fit), tooltip::Position::Top)
                        .delay(epic::TIP_PREVIEW)
                        .padding(0)
                        .snap_within_viewport(true)
                        .style(epic::well_style),
                )
                .center_x(Length::Fill),
            );
        }
        for _ in group.len()..5 {
            line = line.push(Space::new().width(Length::Fill));
        }
        grid = grid.push(line);
    }
    grid.into()
}

fn gear_stat(
    stat: &gear::GearStat,
    mods: u8,
    row: usize,
    boosted: bool,
) -> Element<'static, Message> {
    let main = row == 0;
    let normal = if main || boosted {
        epic::GOLD
    } else {
        epic::TEXT
    };

    row![
        stat_icon(stat.index, if main { 23 } else { 16 }),
        text(STAT_NAMES[stat.index])
            .size(if main { 17 } else { 13 })
            .color(if main { epic::GOLD } else { epic::MUTED }),
    ]
    .extend(conversion_icon(mods, row).map(Into::into))
    .push(Space::new().width(Length::Fill))
    .push(
        text(gear_amount(stat))
            .size(if main { 24 } else { 14 })
            .font(title_font())
            .color(normal),
    )
    .spacing(6)
    .align_y(Center)
    .into()
}

pub(super) fn artifact_copies(data: &Snapshot, index: usize) -> Vec<&vault::Artifact> {
    let name = &data.artifacts[index].name;
    let mut copies: Vec<_> = data.artifacts.iter().filter(|a| &a.name == name).collect();
    copies.sort_by_key(|a| std::cmp::Reverse(a.level));
    copies
}

fn artifact_detail(data: &Snapshot, catalog: &Catalog, index: usize) -> Element<'static, Message> {
    let copies = artifact_copies(data, index);
    let record = description(data, catalog, 2, index);
    let portrait = record.image(78);
    let mut info = column![text(record.name).size(19).font(title_font())]
        .spacing(7)
        .width(Length::Fill);
    if let Some(item) = copies.iter().find_map(|a| a.item) {
        info = info
            .push(
                row![stars(item.grade, false)]
                    .extend(artifact_class_icon(item, 17))
                    .push(text(artifact_role(item)).size(13).color(epic::MUTED))
                    .spacing(6)
                    .align_y(Center),
            )
            .push(text(item.code.clone()).size(12).color(epic::SUBTLE));
    }
    let header = row![
        portrait,
        info,
        text(format!("共 {} 件", copies.len()))
            .size(15)
            .color(AMBER)
            .font(title_font())
    ]
    .spacing(14)
    .align_y(Center);
    let mut labels =
        row![text("强化 / 突破").size(13).color(epic::MUTED).width(102)].align_y(Center);
    let show_def = copies
        .iter()
        .any(|a| a.item.is_some_and(|item| item.stats(0)[2] > 0.));
    let attrs = 0..if show_def { 3 } else { 2 };
    for attr in attrs.clone() {
        labels = labels.push(
            row![
                stat_icon(attr, 16),
                text(STAT_NAMES[attr]).size(13).color(epic::MUTED)
            ]
            .spacing(4)
            .align_y(Center)
            .width(94),
        );
    }
    labels = labels.push(text("佩戴者").size(13).color(epic::MUTED));
    let mut rows = column![].spacing(5).width(Length::Fill);
    for (i, copy) in copies.into_iter().enumerate() {
        if i > 0 {
            rows = rows.push(separator());
        }
        let level = copy
            .level
            .map_or_else(|| "未知".into(), |n| format!("+{n}"));
        let stats = copy.item.zip(copy.level).map(|(item, n)| item.stats(n));
        let mut line = row![
            text(format!("{} / {}", level, artifacts::break_label(copy)))
                .size(13)
                .color(if copy.level.is_some() {
                    AMBER
                } else {
                    epic::MUTED
                })
                .font(title_font())
                .width(102)
        ]
        .align_y(Center);
        for attr in attrs.clone() {
            let amount = stats.map_or_else(|| "—".into(), |s| stat_amount(attr, s[attr]));
            line = line.push(text(amount).size(14).width(94));
        }
        let owner =
            row![]
                .extend(artwork(&format!("hero/{}", copy.owner), 30).map(Into::into))
                .push(text(owner_name(catalog, &copy.owner)).size(14).color(
                    if copy.owner.is_empty() {
                        epic::MUTED
                    } else {
                        epic::TEXT
                    },
                ))
                .spacing(7)
                .align_y(Center)
                .width(Length::Fill);
        let selected = std::ptr::eq(copy, &data.artifacts[index]);
        rows = rows.push(
            container(line.push(owner))
                .padding([5, 6])
                .width(Length::Fill)
                .style(move |theme| {
                    if selected {
                        epic::well_style(theme)
                    } else {
                        container::Style::default()
                    }
                }),
        );
    }
    column![
        header,
        separator(),
        container(labels).padding(iced::Padding::new(0.).left(6.).right(6.)),
        scrollable(rows)
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::hidden(),
            ))
            .height(Length::Fill)
    ]
    .spacing(10)
    .height(Length::Fill)
    .into()
}

pub(super) fn stat_grid(
    base: gear::Stats,
    equipped: Option<(gear::Stats, gear::Overflow)>,
) -> Element<'static, Message> {
    let mut grid = column![].spacing(6).width(Length::Fill);
    for offset in 0..3 {
        let mut cells = row![].spacing(16);
        for &index in STAT_ORDER.iter().skip(offset).step_by(3) {
            let label = row![
                stat_icon(index, 18),
                text(STAT_NAMES[index]).size(13).color(epic::MUTED)
            ]
            .extend(
                equipped
                    .and_then(|(_, overflow)| overflow_label(index, overflow.amount(index), false)),
            )
            .spacing(6)
            .align_y(Center);
            let mut values = row![
                text(stat_amount(index, base[index]))
                    .size(15)
                    .font(title_font())
            ]
            .spacing(8)
            .align_y(Center);
            if let Some((stats, _)) = &equipped {
                values = values.push(text("→").color(epic::SUBTLE).size(13)).push(
                    text(stat_amount(index, stats[index]))
                        .color(epic::GOLD)
                        .size(15)
                        .font(title_font()),
                );
            }
            cells = cells.push(
                row![label, Space::new().width(Length::Fill), values]
                    .align_y(Center)
                    .width(Length::Fill),
            );
        }
        grid = grid.push(cells);
    }
    grid.into()
}
