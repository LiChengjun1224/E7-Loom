use super::*;
use iced::widget::column;

/// 神器等级下拉：3 列网格、每格文字居中，菜单以触发器中线居中展开。
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn artifact_level_popup(level: Option<u8>) -> Element<'static, Message> {
    artifact_level_popup_accent(level, false)
}

pub(super) fn artifact_level_popup_accent(
    level: Option<u8>,
    shared_override: bool,
) -> Element<'static, Message> {
    let menu = move || {
        let cell = |value: u8| -> Element<'static, Message> {
            button(
                text(format!("+{value}"))
                    .size(12)
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Center),
            )
            .width(Length::Fill)
            .padding([3, 4])
            .style(popup_item_style(level == Some(value)))
            .on_press(action(Event::ArtifactLevel(value)))
            .into()
        };
        // 3 列；最后一行不满时补占位，保证三列等宽。
        let mut cells = (0..=30u8).map(cell);
        let mut grid = column![].spacing(2).width(Length::Fill);
        while let Some(first) = cells.next() {
            let second = cells.next();
            let third = cells.next();
            let missing = 3 - 1 - usize::from(second.is_some()) - usize::from(third.is_some());
            let mut cells_row = row![first]
                .extend(second)
                .extend(third)
                .spacing(2)
                .width(Length::Fill);
            for _ in 0..missing {
                cells_row = cells_row.push(Space::new().width(Length::Fill));
            }
            grid = grid.push(cells_row);
        }
        popup_panel(scrollable(grid).direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::hidden(),
        )))
    };
    Element::new(
        Popup::new(
            popup_trigger(
                None,
                level.map_or_else(|| "待设".to_owned(), |value| format!("+{value}")),
                11,
                54.0,
                shared_override,
            ),
            menu,
        )
        .menu_width(180.0),
    )
}

/// 主属性下拉：触发器与选项都是「图标 + 文字」；「不限」统一用无穷环。
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn main_stat_popup(slot: usize, current: Option<usize>) -> Element<'static, Message> {
    main_stat_popup_accent(slot, current, false)
}

pub(super) fn main_stat_popup_accent(
    slot: usize,
    current: Option<usize>,
    shared_override: bool,
) -> Element<'static, Message> {
    let icon_of = move |choice: Option<usize>| -> Element<'static, Message> {
        choice.map_or_else(
            || any_icon(16).into(),
            |index| main_stat_icon(index, 16).into(),
        )
    };
    let menu = move || {
        let item = move |choice: Option<usize>| -> Element<'static, Message> {
            let selected = current == choice;
            let icon = container(icon_of(choice)).center(18);
            button(
                row![]
                    .push(icon)
                    .push(
                        text(choice.map_or("不限", |index| MAIN_NAMES[index]))
                            .size(12)
                            .wrapping(iced::widget::text::Wrapping::None),
                    )
                    .spacing(6)
                    .align_y(Center),
            )
            .width(Length::Fill)
            .padding([3, 6])
            .style(popup_item_style(selected))
            .on_press(action(Event::MainStat(slot, choice)))
            .into()
        };
        let options = column![]
            .extend(
                std::iter::once(None)
                    .chain(gear::MAIN_OPTIONS[slot].iter().copied().map(Some))
                    .map(item),
            )
            .spacing(1)
            .width(Length::Fill);
        popup_panel(options)
    };
    Element::new(Popup::new(
        popup_trigger(
            Some(icon_of(current)),
            current.map_or("不限", |index| MAIN_NAMES[index]).to_owned(),
            12,
            Length::Fill,
            shared_override,
        ),
        menu,
    ))
}

pub(super) const EXCLUDED_ICON: u32 = 20;
pub(super) const EXCLUDED_GAP: u32 = 3;

pub(super) fn visible_exclusions(width: f32, count: usize) -> usize {
    let stride = (EXCLUDED_ICON + EXCLUDED_GAP) as usize;
    let width = width.floor() as usize;
    if count * stride <= width + EXCLUDED_GAP as usize {
        return count;
    }
    // 宽度已扣掉按钮内边距和箭头。只在溢出时给 +9 或 +10 预留空间。
    let visible = width.saturating_sub(17) / stride;
    if count - visible >= 10 {
        width.saturating_sub(25) / stride
    } else {
        visible
    }
}

pub(super) fn excluded_icons(excluded: [bool; SETS.len()]) -> Element<'static, Message> {
    let count = excluded.iter().filter(|&&on| on).count();
    responsive(move |size| {
        let visible = visible_exclusions(size.width, count);
        let icons = excluded
            .iter()
            .enumerate()
            .filter(|(_, on)| **on)
            .take(visible)
            .map(|(index, _)| icon(20 + index, EXCLUDED_ICON).into());
        row![]
            .extend(icons)
            .extend((visible < count).then(|| {
                text(format!("+{}", count - visible))
                    .size(12)
                    .wrapping(iced::widget::text::Wrapping::None)
                    .color(iced::Color::WHITE)
                    .into()
            }))
            .spacing(EXCLUDED_GAP)
            .align_y(Center)
            .height(EXCLUDED_ICON)
            .into()
    })
    .into()
}

pub(super) fn exclusion_style(status: button::Status) -> button::Style {
    let mut style = epic::list_item_style(true, status);
    style.background = Some(iced::Color::from_rgb8(144, 40, 49).into());
    if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        style.background = Some(iced::Color::from_rgb8(176, 50, 57).into());
    }
    style.border.color = epic::RED;
    style.text_color = iced::Color::WHITE;
    style
}

// 每个徽记按需初始化一次。保留矢量源，让 Iced 按窗口 DPI 缓存实际绘制尺寸。
macro_rules! fitting_svg {
    ($name:literal) => {{
        static HANDLE: OnceLock<iced::widget::svg::Handle> = OnceLock::new();
        let handle = HANDLE.get_or_init(|| {
            iced::widget::svg::Handle::from_memory(
                &include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../assets/ui/gear/fit_",
                    $name,
                    ".svg"
                ))[..],
            )
        });
        iced::widget::svg(handle.clone())
    }};
}

pub(super) fn any_icon(size: u32) -> iced::widget::Svg<'static> {
    fitting_svg!("any").width(size).height(size)
}

pub(super) fn auto_icon() -> Element<'static, Message> {
    fitting_svg!("auto").width(19).height(19).into()
}

pub(super) fn stars(grade: u8, awakened: bool) -> Element<'static, Message> {
    let (key, size) = if awakened {
        ("symbol/star_j", 16)
    } else {
        ("symbol/star", 15)
    };
    star_row(grade, key, size)
}

pub(super) fn star_row(grade: u8, key: &str, size: u32) -> Element<'static, Message> {
    let Some(handle) = artwork_handle(key) else {
        return Space::new().into();
    };
    row![]
        .spacing(1)
        .extend((0..grade).map(|_| image(handle.clone()).width(size).height(size).into()))
        .into()
}

/// 六件未齐时也只按装备区实际展示的槽位预览；不伪造完整的换装基准。
pub(super) fn panel_preview(
    hero: &Hero,
    state: &Fitting,
    base: Option<&Build>,
    worn: Option<&[Option<gear::Piece>; 6]>,
) -> (gear::Stats, gear::Overflow) {
    let goal = Goal {
        imprint: state.imprint,
        accessories: state.accessories.clone(),
        ..Default::default()
    };
    let inventory = state.inventory.as_deref();
    let result = match base {
        Some(build) => goal.preview_panel(hero, inventory, &build.pieces),
        None => goal.preview_panel(hero, inventory, worn.into_iter().flatten().flatten()),
    };
    result.unwrap_or_else(|_| {
        base.map_or((hero.base, gear::Overflow::default()), |b| {
            (b.stats, b.overflow)
        })
    })
}

pub(super) fn short_percent(value: f64) -> String {
    let rounded = (value * 100.).round() / 100.;
    format!("{rounded}%")
}

pub(super) fn stat_amount(index: usize, value: f64) -> String {
    match index {
        // 百分比属性在游戏里都是整数；旧存档或极少数被动带小数时照实显示。
        4..=8 => short_percent(value),
        _ => grouped(value.round() as u64),
    }
}

pub(super) fn overflow_text(excess: f64, paired: bool) -> String {
    let amount = short_percent(excess);
    if paired {
        format!("(+{amount})")
    } else {
        format!("+{amount}")
    }
}

pub(super) fn overflow_label(
    _index: usize,
    excess: f64,
    paired: bool,
) -> Option<Element<'static, Message>> {
    if excess <= 0. {
        return None;
    }
    Some(
        text(overflow_text(excess, paired))
            .size(12)
            .color(AMBER)
            .wrapping(iced::widget::text::Wrapping::None)
            .into(),
    )
}

pub(super) fn panel_hint(index: usize, effective: f64, excess: f64) -> String {
    format!(
        "{}合计 {} · 溢出 {}",
        STAT_NAMES[index],
        short_percent(effective + excess),
        short_percent(excess)
    )
}

// 先按面板显示精度取整，再相减。暴击率从 96% 到 112% 时，生效变化只有 +4%。
pub(super) fn panel_delta(index: usize, before: f64, effective: f64) -> f64 {
    let factor = if index >= 4 { 100. } else { 1. };
    ((effective * factor).round() - (before * factor).round()) / factor
}

pub(super) fn change_text(index: usize, delta: f64) -> String {
    let sign = if delta < 0. { "-" } else { "+" };
    format!("{sign}{}", stat_amount(index, delta.abs()))
}

pub(super) fn hero_stats<'a>(
    hero: &'a Hero,
    state: &'a Fitting,
    current: Option<&Build>,
    (panel, overflow): (gear::Stats, gear::Overflow),
    compact: bool,
) -> Element<'a, Message> {
    let instances = picker::instance_buttons(state, hero);
    let traits = if instances.is_some() {
        let (element, label) = element_info(&hero.element);
        let (job, name) = role(hero);
        row![]
            .extend(local_facet_icon(&format!("element_{element}_icon"), 17).map(Into::into))
            .push(text(label).size(12))
            .push(icon(job, 17))
            .push(text(name).size(12))
            .extend(artwork(&format!("zodiac/{}", hero.zodiac), 17).map(Into::into))
            .extend(specialty_badge(hero, 17))
            .spacing(3)
            .align_y(Center)
    } else {
        hero_traits(hero, 17, if compact { 2 } else { 4 })
    };
    let stored = state
        .inventory
        .as_deref()
        .and_then(|inv| Worn::for_hero(&inv.worn, hero))
        .is_some_and(|w| w.stored);
    let unowned = instances.is_none() && state.inventory.is_some() && !state.owns_hero(hero);
    let identity = row![]
        .extend(
            artwork(&format!("hero/{}", hero.id), if compact { 36 } else { 44 }).map(Into::into),
        )
        .push(
            column![
                row![
                    container(
                        text(&hero.name)
                            .font(title_font())
                            .size(match hero.name.chars().count() {
                                0..=6 => 18,
                                7..=8 => 15,
                                _ => 13,
                            })
                            .wrapping(iced::widget::text::Wrapping::None)
                    )
                    .clip(true)
                ]
                .extend(if hero.beta {
                    Some(pill("Beta", library::BETA_COLOR))
                } else if unowned {
                    Some(pill("未拥有", epic::MUTED))
                } else if stored {
                    Some(pill("库存", epic::BLUE))
                } else {
                    None
                })
                .align_y(Center)
                .spacing(4),
                traits
            ]
            .spacing(4)
            .width(Length::Fill),
        )
        .spacing(6)
        .align_y(Center);
    let mut identity = row![identity.width(Length::Fill)]
        .align_y(Center)
        .spacing(4)
        .width(Length::Fill);
    if let Some(buttons) = instances {
        identity = identity.push(buttons);
    }
    let choose = button(identity)
        .padding([5, 6])
        .width(Length::Fill)
        .style(|_, status| epic::list_item_style(false, status))
        .on_press(action(Event::Heroes));
    let plan = state.plans.get(state.selected);
    let comparison = current
        .filter(|build| {
            plan.is_some()
                || [4, 5, 8].into_iter().any(|i| {
                    overflow.amount(i) > 0. && panel_delta(i, build.stats[i], panel[i]) > 0.
                })
        })
        .map(|build| build.stats);
    let deltas: gear::Stats = std::array::from_fn(|index| {
        comparison.map_or(0., |before| panel_delta(index, before[index], panel[index]))
    });
    // 所有行共用变化栏，单行有溢出也不移动主数值的右边界。
    let has_pair = [4, 5, 8]
        .into_iter()
        .any(|i| overflow.amount(i) > 0. && deltas[i] > 0.);
    let show_change = comparison.is_some() || overflow != gear::Overflow::default();
    let change_width = match (has_pair, compact) {
        (false, true) => 54,
        (false, false) => 62,
        (true, true) => 94,
        (true, false) => 104,
    };
    let mut stats = column![
        choose,
        separator(),
        row![
            text("Lv. 60")
                .font(title_font())
                .color(AMBER)
                .size(13)
                .wrapping(iced::widget::text::Wrapping::None),
            star_row(6, "symbol/star_j", if compact { 12 } else { 14 }),
            Space::new().width(Length::Fill),
            tooltip(
                text(if !state.tags.is_empty() {
                    format!("自选 · {} 项", state.tags.len())
                } else if let Some(style) = state.style {
                    format!("自选·{}", style.name())
                } else {
                    hero.position_name().to_owned()
                })
                .color(epic::GOLD)
                .size(12)
                .wrapping(iced::widget::text::Wrapping::None),
                if state.tags.is_empty() {
                    recommendation_hint_view(hero)
                } else {
                    hints::goals(state, &state.goal())
                },
                tooltip::Position::Bottom
            )
            .delay(epic::TIP_DETAIL)
            .snap_within_viewport(true)
            .padding(0)
            .style(epic::well_style)
        ]
        .align_y(Center)
        .spacing(4)
        .height(27),
        row![
            text(if plan.is_some() && !state.changed() {
                "配装属性"
            } else {
                "预览属性"
            })
            .font(title_font())
            .size(14),
            Space::new().width(Length::Fill),
            text(if comparison.is_some() {
                "换装变化"
            } else {
                ""
            })
            .size(12)
            .color(epic::SUBTLE)
        ]
        .align_y(Center)
        .height(23),
    ]
    .spacing(3)
    .width(Length::Fill)
    .height(Length::Fill);
    for index in STAT_ORDER {
        let value = panel[index];
        let excess = overflow.amount(index);
        let delta = deltas[index];
        let paired = excess > 0. && delta > 0.;
        let line = row![
            stat_icon(index, 18),
            text(
                if compact && has_pair && STAT_NAMES[index].chars().count() > 3 {
                    LABELS[index]
                } else {
                    STAT_NAMES[index]
                }
            )
            .size(13)
            .color(epic::MUTED),
            text(stat_amount(index, value))
                .font(title_font())
                .size(15)
                .color(epic::TEXT)
                .width(Length::Fill)
                .align_x(iced::alignment::Horizontal::Right)
                .wrapping(iced::widget::text::Wrapping::None)
        ]
        .extend(show_change.then(|| {
            let change = row![]
                .extend((delta != 0.).then(|| {
                    text(change_text(index, delta))
                        .font(title_font())
                        .size(if compact && paired {
                            12
                        } else if compact {
                            13
                        } else {
                            14
                        })
                        .wrapping(iced::widget::text::Wrapping::None)
                        .color(if delta < 0. {
                            iced::Color::from_rgb8(255, 112, 114)
                        } else {
                            iced::Color::from_rgb8(89, 241, 140)
                        })
                        .into()
                }))
                .extend(overflow_label(index, excess, paired))
                .align_y(Center)
                .spacing(2);
            container(change).align_right(change_width).into()
        }))
        .align_y(Center)
        .spacing(if compact { 3 } else { 5 })
        .height(Length::Fill);
        let line = motion::change((value.to_bits(), excess.to_bits()), index / 3, line);
        stats = if matches!(index, 4 | 5 | 8) && excess > 0. {
            let hint = panel_hint(index, value, excess);
            stats.push(
                tooltip(line, text(hint).size(12), tooltip::Position::Top)
                    .delay(epic::TIP_DETAIL)
                    .padding(6)
                    .style(epic::well_style),
            )
        } else {
            stats.push(line)
        };
    }
    stats.into()
}

pub(super) const IMPRINT_COLORS: [[u8; 3]; 6] = [
    [148, 158, 168],
    [195, 198, 205],
    [140, 220, 59],
    [75, 153, 255],
    [193, 102, 255],
    [246, 51, 48],
];

pub(super) fn imprint_mark(symbol: usize, tier: usize) -> image::Handle {
    static CACHE: [[OnceLock<image::Handle>; 6]; 9] = [const { [const { OnceLock::new() }; 6] }; 9];
    macro_rules! mark {
        ($name:literal) => {
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/ui/gear/hero_dedi_",
                $name,
                ".png"
            ))
            .as_slice()
        };
    }
    let marks = [
        mark!("p_0"),
        mark!("type2"),
        mark!("p_1234"),
        mark!("p_12"),
        mark!("p_13"),
        mark!("p_14"),
        mark!("p_23"),
        mark!("p_24"),
        mark!("p_34"),
    ];
    CACHE[symbol][tier]
        .get_or_init(|| {
            let mut mask = ::image::load_from_memory(marks[symbol])
                .expect("刻印图标")
                .into_rgba8();
            for pixel in mask.pixels_mut() {
                for (channel, tint) in pixel.0.iter_mut().zip(IMPRINT_COLORS[tier]) {
                    *channel = (u16::from(*channel) * u16::from(tint) / 255) as u8;
                }
            }
            image::Handle::from_rgba(mask.width(), mask.height(), mask.into_raw())
        })
        .clone()
}

pub(super) fn grade_icon_sized(grade: usize, height: u32) -> iced::widget::Image {
    let grades = art!(
        "hero_dedi_a_none",
        "hero_dedi_a_d",
        "hero_dedi_a_c",
        "hero_dedi_a_b",
        "hero_dedi_a_a",
        "hero_dedi_a_s",
        "hero_dedi_a_ss",
        "hero_dedi_a_sss"
    );
    image(grades[grade]().clone()).height(height)
}

pub(super) fn grade_icon(grade: usize) -> iced::widget::Image {
    grade_icon_sized(grade, 17)
}

pub(super) fn imprint_symbol(bonus: Option<Imprint>) -> usize {
    match bonus {
        None => 0,
        Some(bonus) if !bonus.choice.team => 1,
        Some(bonus) => [1234, 12, 13, 14, 23, 24, 34]
            .iter()
            .position(|slots| *slots == bonus.slots)
            .map_or(0, |index| index + 2),
    }
}

pub(super) fn imprint_grade(bonus: Option<Imprint>) -> usize {
    bonus.map_or(0, |bonus| bonus.choice.grade as usize)
}

pub(super) fn imprint_picture(bonus: Option<Imprint>) -> Element<'static, Message> {
    let symbol = imprint_symbol(bonus);
    let grade = imprint_grade(bonus);
    stack![
        image(imprint_mark(symbol, grade.min(5)))
            .width(35)
            .height(35),
        container(grade_icon(grade))
            .align_right(Length::Fill)
            .align_bottom(Length::Fill)
    ]
    .width(46)
    .height(36)
    .into()
}

pub(super) fn accessories(
    hero: &Hero,
    state: &Fitting,
    compact: bool,
) -> Element<'static, Message> {
    let inventory = state.inventory.as_deref();
    let selection = state
        .accessories
        .resolve(hero, inventory)
        .unwrap_or_default();
    let exclusive = Accessories::exclusive(hero, inventory);
    let artifact = selection.item();
    let mut line = row![]
        .spacing(if compact { 3 } else { 6 })
        .align_y(Center)
        .width(Length::Fill);
    if let Some(item) = exclusive
        && let Some(range) = item.range
        && let Some(picture) = equipment_artwork(&item.icon, 31)
    {
        let face = stack![
            exclusive_background(34, 36),
            container(picture).center(Length::Fill)
        ]
        .width(34)
        .height(36);
        let stat = range.stat_index();
        let effect = gear::skills::exclusive(hero, inventory).map_or_else(
            || {
                if inventory
                    .and_then(|data| Worn::for_hero(&data.worn, hero))
                    .and_then(|w| w.exclusive)
                    .is_some()
                {
                    "词条未识别".to_string()
                } else {
                    "未佩戴".to_string()
                }
            },
            |(slot, index, note)| {
                let text = gear::skills::get(hero, slot)
                    .map_or(note, |s| skills::clean_exclusive_note(&s.name, note));
                format!("专属 {index} · S{slot} · {text}")
            },
        );
        let roll = bonus_button(
            row![
                stat_icon(stat, 13),
                text(
                    selection
                        .exclusive_value
                        .map_or_else(|| "待设".into(), |value| range.label(value))
                )
                .size(12)
            ]
            .spacing(3)
            .align_y(Center)
            .into(),
            BonusMenu::Exclusive,
            ROLL_WIDTH,
        );
        line = line.push(
            column![
                tooltip(
                    face,
                    container(
                        text(format!("{}\n{effect}", item.name))
                            .size(13)
                            .wrapping(text::Wrapping::WordOrGlyph),
                    )
                    .max_width(340),
                    tooltip::Position::Top,
                )
                .delay(epic::TIP_PREVIEW)
                .padding(7)
                .style(epic::well_style),
                roll
            ]
            .align_x(Center),
        );
    }
    line = line
        .push(imprint_controls(hero, state))
        .push(Space::new().width(Length::Fill));
    let picker: Element<'static, Message> =
        if let Some(item) = artifact {
            let shared_lv_hint = state
                .batch
                .refine_hero
                .as_deref()
                .filter(|id| *id == hero.id)
                .and_then(|id| {
                    state
                        .batch
                        .shared_override_hint(id, batch::OverrideField::ArtifactLevel)
                });
            let level_ctrl = motion::change(
                selection.level,
                0,
                artifact_level_popup_accent(selection.level, shared_lv_hint.is_some()),
            );
            let level: Element<'static, Message> = if let Some(hint) = shared_lv_hint {
                tip(
                    level_ctrl,
                    format!("{hint}\n直接选择将改为个人覆写并永久保存"),
                    tooltip::Position::Top,
                )
            } else {
                level_ctrl
            };
            let name_width = if compact { 118.0_f32 } else { 148.0 };
            let name_size = (name_width / item.name.chars().count().max(1) as f32)
                .min(if compact { 12. } else { 13. });
            let info = column![
                container(
                    button(
                        text(&item.name)
                            .size(name_size)
                            .font(title_font())
                            .wrapping(text::Wrapping::None)
                    )
                    .padding(0)
                    .on_press(action(Event::Artifacts))
                    .style(popup_item_style(false))
                )
                .width(Length::Fill)
                .clip(true),
                row![
                    star_row(item.grade, "symbol/star", if compact { 9 } else { 12 }),
                    Space::new().width(Length::Fill),
                    level
                ]
                .align_y(Center)
            ]
            .spacing(2)
            .width(Length::Fill);
            let bonuses = selection.level.map_or_else(
                || "等级待设".to_string(),
                |value| {
                    item.stats(value)
                        .iter()
                        .enumerate()
                        .filter(|(_, flat)| **flat > 0.)
                        .map(|(index, flat)| format!("{} +{flat:.1}", STAT_NAMES[index]))
                        .collect::<Vec<_>>()
                        .join(" · ")
                },
            );
            let face: Element<'static, Message> =
                equipment_artwork(&item.icon, if compact { 34 } else { 42 })
                    .map(Into::into)
                    .unwrap_or_else(|| text("神器").size(12).into());
            let change = button(face)
                .padding(1)
                .on_press(action(Event::Artifacts))
                .style(|_, status| epic::button_style(ButtonKind::Ghost, status));
            container(
                row![
                    tooltip(
                        change,
                        container(
                            text(format!("{} · {bonuses}", item.name))
                                .size(12)
                                .wrapping(text::Wrapping::WordOrGlyph),
                        )
                        .max_width(320),
                        tooltip::Position::Bottom
                    )
                    .delay(epic::TIP_DETAIL)
                    .style(epic::well_style)
                    .padding(7),
                    info
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding(3)
            .style(epic::well_style)
            .width(if compact { 166 } else { 204 })
            .into()
        } else {
            let info = row![]
                .extend(equipment_artwork("symbol/arti_public", 39).map(Into::into))
                .push(
                    column![
                        text("选择神器").size(14).font(title_font()),
                        text(if state.inventory.is_some() {
                            "未佩戴"
                        } else {
                            "未导入"
                        })
                        .size(12)
                        .color(epic::SUBTLE)
                    ]
                    .spacing(4),
                )
                .spacing(12)
                .align_y(Center);
            button(info)
                .padding([4, 5])
                .width(if compact { 157 } else { 197 })
                .on_press(action(Event::Artifacts))
                .style(|_, status| epic::button_style(ButtonKind::Secondary, status))
                .into()
        };
    line.push(picker).into()
}

pub(super) fn set_line(
    state: &Fitting,
    shown: Option<&Build>,
    count: usize,
) -> Element<'static, Message> {
    let build = state.plans.get(state.selected);
    let mut line = row![
        text(if build.is_some() {
            "生效套装"
        } else {
            "当前套装"
        })
        .size(13)
        .color(epic::MUTED)
    ]
    .spacing(5)
    .align_y(Center)
    .height(24);
    let sets: Vec<_> = if let Some(plan) = shown {
        plan.sets
            .iter()
            .filter_map(|name| SETS.iter().position(|set| set.1 == name))
            .collect()
    } else {
        Vec::new()
    };
    if sets.is_empty() {
        line = line.push(text(if shown.is_some() { "散件" } else { "暂无" }).size(13));
    }
    for index in sets {
        line = line
            .push(icon(20 + index, 22))
            .push(text(SETS[index].1).size(13));
    }
    line = line.push(Space::new().width(Length::Fill));
    line = match shown {
        Some(plan) => line.push(
            text(format!("均分 {:.1}", plan.mean_score()))
                .font(title_font())
                .size(13)
                .color(AMBER),
        ),
        None => line.push(text(format!("可用 {count} 件")).size(12).color(epic::MUTED)),
    };
    line.into()
}

#[cfg(test)]
fn conversion_target_label(key: usize) -> &'static str {
    match key {
        0 => "固定攻击",
        1 => "固定生命",
        2 => "固定防御",
        3..=7 => LABELS[key],
        8 => "攻击%",
        9 => "生命%",
        10 => "防御%",
        _ => "副属性",
    }
}

#[cfg(test)]
fn conversion_target_brief(target: &gear::ConversionTarget) -> String {
    let name = conversion_target_label(target.key);
    format!("{name} {}", hints::target_amount(target))
}

pub(super) fn conversion_loss_label(loss: gear::ConversionLoss, score_delta: f64) -> &'static str {
    match loss {
        gear::ConversionLoss::None if score_delta >= 0.5 => "无损",
        gear::ConversionLoss::None => "基本无损",
        gear::ConversionLoss::Low => "轻度亏损",
        gear::ConversionLoss::Medium => "中度亏损",
        gear::ConversionLoss::High => "较高亏损",
    }
}

pub(super) fn conversion_loss_color(loss: gear::ConversionLoss) -> iced::Color {
    match loss {
        gear::ConversionLoss::None => epic::GREEN,
        gear::ConversionLoss::Low => AMBER,
        gear::ConversionLoss::Medium | gear::ConversionLoss::High => epic::RED,
    }
}

#[cfg(test)]
pub(super) fn conversion_hint_text(hint: &gear::ConversionHint, already_modded: bool) -> String {
    let roll_suffix = hint
        .enhances
        .map_or(String::new(), |n| format!(" · {n}次强化"));
    let mut lines = Vec::with_capacity(3);
    match hint.kind {
        gear::ConversionKind::Purify => {
            let head = if already_modded {
                "已转换，可再次转换"
            } else {
                "净化转换"
            };
            if let Some((attr, gap)) = hint.suggest {
                lines.push(format!(
                    "{head} · 补{}（缺 {}）{roll_suffix}",
                    LABELS[attr],
                    stat_amount(attr, gap)
                ));
            } else {
                lines.push(format!("{head}{roll_suffix}"));
            }
        }
        gear::ConversionKind::Overflow { attr } => {
            let prefix = if already_modded {
                "可再次转换 · "
            } else {
                ""
            };
            if hint.remaining <= 1e-4 {
                lines.push(format!(
                    "{prefix}{}溢出 {} → 消除{roll_suffix}",
                    LABELS[attr],
                    stat_amount(attr, hint.delta)
                ));
            } else {
                lines.push(format!(
                    "{prefix}{}溢出 {} → 余 {}{roll_suffix}",
                    LABELS[attr],
                    stat_amount(attr, hint.delta),
                    stat_amount(attr, hint.remaining)
                ));
            }
        }
        gear::ConversionKind::Repair { attr } => {
            let prefix = if already_modded {
                "可再次转换 · "
            } else {
                ""
            };
            lines.push(format!(
                "{prefix}{}缺 {} · 转{}达标{roll_suffix}",
                LABELS[attr],
                stat_amount(attr, hint.delta),
                LABELS[attr]
            ));
        }
    }
    if !hint.targets.is_empty() {
        let recs: Vec<_> = hint
            .targets
            .iter()
            .take(2)
            .map(conversion_target_brief)
            .collect();
        lines.push(format!("推荐：{}", recs.join(" / ")));
        let rounded = if hint.score_delta.abs() < 0.05 {
            0.0
        } else {
            hint.score_delta
        };
        let sign = if rounded > 0. { "+" } else { "" };
        lines.push(format!(
            "预计：{} {sign}{rounded:.1} 分",
            conversion_loss_label(hint.loss, hint.score_delta)
        ));
    }
    lines.join("\n")
}

pub(super) const PIECE_FACE_WIDTH: u32 = 66;

pub(super) fn reforge_score(
    piece: &gear::Piece,
    previewing: bool,
    content: impl Into<Element<'static, Message>>,
) -> Element<'static, Message> {
    if previewing {
        return content.into();
    }
    let Some(projected) = piece.reforged_preview() else {
        return content.into();
    };
    let header = row![
        text("重铸预测").size(13).font(title_font()).color(AMBER),
        text("点击预览")
            .size(11)
            .font(iced::Font {
                style: iced::font::Style::Italic,
                ..iced::Font::DEFAULT
            })
            .color(epic::SUBTLE)
            .width(iced::Fill)
            .align_x(iced::Right),
    ]
    .width(Length::Fill)
    .align_y(Center);
    let mut body = column![header, separator()].spacing(5).width(174);
    let before = std::iter::once(&piece.main).chain(&piece.subs);
    let after = std::iter::once(&projected.main).chain(&projected.subs);
    for (old, new) in before.zip(after) {
        if new.amount <= old.amount {
            continue;
        }
        let unit = if old.percent { "%" } else { "" };
        body = body.push(
            row![
                row![
                    stat_icon(old.index, 14),
                    text(LABELS[old.index]).size(12).color(epic::MUTED),
                ]
                .spacing(5)
                .width(60)
                .align_y(Center),
                text(format!("{}{unit}", old.amount))
                    .size(12)
                    .width(42)
                    .align_x(iced::Right)
                    .color(epic::TEXT),
                container(glyph('\u{e04d}', 13.0).color(epic::SUBTLE))
                    .width(28)
                    .align_x(Center)
                    .align_y(Center),
                text(format!("{}{unit}", new.amount))
                    .size(12)
                    .font(title_font())
                    .width(44)
                    .align_x(iced::Left)
                    .color(epic::GREEN),
            ]
            .align_y(Center),
        );
    }
    tooltip(
        content,
        container(body).padding([9, 12]),
        tooltip::Position::Top,
    )
    .delay(epic::TIP_PREVIEW)
    .padding(0)
    .gap(4)
    .snap_within_viewport(true)
    .style(epic::well_style)
    .into()
}

pub(super) fn piece_details_width(compact: bool) -> u32 {
    if compact { 95 } else { 118 }
}

pub(super) fn piece_gap(compact: bool) -> f32 {
    if compact { 5. } else { 9. }
}

pub(super) fn equipment_cell(
    slot: usize,
    plan: Option<&Build>,
    convertible: Option<&gear::ConversionHint>,
    hero: &Hero,
    state: &Fitting,
    catalog: &Catalog,
    compact: bool,
) -> Element<'static, Message> {
    let inventory = state.inventory.as_deref();
    let worn = state
        .partial_worn
        .as_ref()
        .and_then(|pieces| pieces[slot].as_ref());
    let count = state.available[slot];
    // 预览方案优先，其次本身现况已配的单件；两者都没有才用扁平占位图标。
    let (piece, own, convertible) =
        if let Some(piece) = plan.and_then(|build| build.pieces.get(slot)) {
            (piece, false, convertible)
        } else if let Some(piece) = worn {
            (piece, true, None)
        } else {
            let content = column![text(SLOTS[slot]).size(16).font(title_font())]
                .spacing(5)
                .width(piece_details_width(compact))
                .extend(inventory.is_some().then(|| {
                    text(format!("可用 {count} 件"))
                        .size(13)
                        .color(epic::MUTED)
                        .into()
                }));
            let face = column![
                container(slot_icon(slot, 60))
                    .center(PIECE_FACE_WIDTH)
                    .style(epic::well_style),
                Space::new().height(15),
            ]
            .width(PIECE_FACE_WIDTH);
            return container(
                row![face, content]
                    .align_y(Center)
                    .spacing(piece_gap(compact)),
            )
            .center(Length::Fill)
            .into();
        };
    let known = own.then_some(hero);
    let reforge_active = state.reforge_active(piece);
    let toggle_reforge = piece
        .reforge
        .is_some()
        .then(|| action(Event::ToggleReforgePreview(piece.id.clone())));
    draw_piece_card_with_reforge(
        piece,
        inventory,
        catalog,
        known,
        compact,
        convertible,
        reforge_active,
        toggle_reforge,
        equipment_artwork,
    )
}

pub(super) fn gear_amount(stat: &gear::GearStat) -> String {
    if stat.percent {
        short_percent(stat.amount)
    } else {
        grouped(stat.amount.round() as u64)
    }
}

pub(super) fn piece_card(
    piece: &gear::Piece,
    inventory: Option<&Inventory>,
    catalog: &Catalog,
    compact: bool,
) -> Element<'static, Message> {
    piece_card_interactive(piece, inventory, catalog, compact, false, None)
}

pub(super) fn piece_card_interactive(
    piece: &gear::Piece,
    inventory: Option<&Inventory>,
    catalog: &Catalog,
    compact: bool,
    reforge_active: bool,
    toggle_reforge: Option<Message>,
) -> Element<'static, Message> {
    draw_piece_card_with_reforge(
        piece,
        inventory,
        catalog,
        None,
        compact,
        None,
        reforge_active,
        toggle_reforge,
        artwork,
    )
}

#[cfg(test)]
pub(super) fn draw_piece_card(
    piece: &gear::Piece,
    inventory: Option<&Inventory>,
    catalog: &Catalog,
    known: Option<&Hero>,
    compact: bool,
    convertible: Option<&gear::ConversionHint>,
    picture_for: fn(&str, u32) -> Option<iced::widget::Image>,
) -> Element<'static, Message> {
    draw_piece_card_with_reforge(
        piece,
        inventory,
        catalog,
        known,
        compact,
        convertible,
        false,
        None,
        picture_for,
    )
}

pub(super) fn piece_background(grade: u8, size: u32) -> Element<'static, Message> {
    let grades = art!(
        "_itembg_equip_1",
        "_itembg_equip_2",
        "_itembg_equip_3",
        "_itembg_equip_4",
        "_itembg_equip_5"
    );
    match grade {
        1..=5 => image(grades[usize::from(grade - 1)]().clone())
            .width(size)
            .height(size)
            .into(),
        _ => container(Space::new())
            .center(size)
            .style(epic::well_style)
            .into(),
    }
}

/// 装备底框 + 专属图 + 三角角标（左上等级、右上强化、右下套装）。
pub(super) fn piece_thumbnail(
    piece: &gear::Piece,
    shown_piece: &gear::Piece,
    previewing: bool,
    picture_for: fn(&str, u32) -> Option<iced::widget::Image>,
) -> iced::widget::Stack<'static, Message> {
    // 已配置的装备用该件专属图标区分；图集缺图时用同部位装备图标兜底，
    // 白色扁平图标只用于未配置的槽位。
    let picture = piece
        .model
        .as_ref()
        .and_then(|model| picture_for(&format!("item/{}", model.icon), 63))
        .unwrap_or_else(|| icon(14 + piece.slot, 59));
    let badges = row![
        container(
            text(shown_piece.level)
                .size(11)
                .font(title_font())
                .color(if previewing { epic::GOLD } else { AMBER })
        )
        .padding([2, 4])
        .style(epic::well_style),
        Space::new().width(Length::Fill),
        container(
            text(format!("+{}", piece.enhance))
                .size(11)
                .font(title_font())
                .color(iced::Color::WHITE)
        )
        .padding([2, 5])
        .style(|_| iced::widget::container::Style {
            background: Some(iced::Color::from_rgb8(166, 54, 58).into()),
            border: iced::Border::default().rounded(6),
            ..Default::default()
        })
    ];
    let background = piece_background(piece.grade, PIECE_FACE_WIDTH);
    stack![
        background,
        container(picture).center(PIECE_FACE_WIDTH),
        badges,
        container(icon(20 + piece.set, 22))
            .align_right(Length::Fill)
            .align_bottom(Length::Fill)
    ]
    .width(PIECE_FACE_WIDTH)
    .height(PIECE_FACE_WIDTH)
}

pub(super) fn piece_face(
    piece: &gear::Piece,
    inventory: Option<&Inventory>,
    catalog: &Catalog,
    known: Option<&Hero>,
    projected: Option<&gear::Piece>,
    toggle_reforge: Option<Message>,
    picture_for: fn(&str, u32) -> Option<iced::widget::Image>,
) -> Element<'static, Message> {
    let shown_piece = projected.unwrap_or(piece);
    let previewing = projected.is_some();
    let mut picture = piece_thumbnail(piece, shown_piece, previewing, picture_for);
    if !piece.owner.is_empty() {
        let owner = inventory
            .and_then(|data| Worn::wearer(&data.worn, catalog, piece))
            .or(known);
        let portrait: Element<'_, Message> =
            match owner.and_then(|hero| picture_for(&format!("hero/{}", hero.id), 24)) {
                Some(face) => face.into(),
                None => container(glyph('\u{e46d}', 16.)).center(24).into(),
            };
        let marker = container(portrait).padding(1).style(|_| container::Style {
            background: Some(epic::BG.into()),
            border: iced::Border::default().rounded(13),
            ..Default::default()
        });
        let label = owner.map_or_else(
            || "已佩戴 · 未识别英雄".to_owned(),
            |hero| format!("已佩戴 · {}", hero.name),
        );
        picture = picture.push(
            container(
                tooltip(marker, text(label).size(12), tooltip::Position::Top)
                    .delay(epic::TIP_ICON)
                    .padding(5)
                    .style(epic::well_style),
            )
            .align_bottom(Length::Fill),
        );
    }
    if piece.stored {
        let tag = container(
            text("库存")
                .size(10)
                .font(title_font())
                .color(iced::Color::from_rgb8(0xD7, 0xEC, 0xF5)),
        )
        .padding([1, 4])
        .style(|_| container::Style {
            background: Some(epic::SURFACE_HI.into()),
            border: iced::Border {
                width: 1.,
                color: epic::BLUE,
                radius: 4.into(),
            },
            ..Default::default()
        });
        let placed = if piece.owner.is_empty() {
            container(tag)
                .align_bottom(Length::Fill)
                .align_left(Length::Fill)
        } else {
            container(tag)
                .align_bottom(Length::Fill)
                .center_x(Length::Fill)
        };
        picture = picture.push(placed);
    }
    let score_text = format!(
        "{}{}",
        shown_piece.equipment_score(),
        if piece.can_reforge_preview() {
            " ↑"
        } else {
            ""
        }
    );
    let score_label = text(score_text)
        .font(title_font())
        .size(12)
        .color(if previewing { epic::GOLD } else { AMBER });
    let score: Element<'static, Message> = if piece.can_reforge_preview() {
        let content: Element<'static, Message> = if let Some(msg) = toggle_reforge {
            button(score_label)
                .padding([2, 6])
                .on_press(msg)
                .style(move |_, status| {
                    let hovered =
                        matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: if previewing {
                            Some(
                                epic::GOLD
                                    .scale_alpha(if hovered { 0.22 } else { 0.14 })
                                    .into(),
                            )
                        } else if hovered {
                            Some(epic::SURFACE_HI.into())
                        } else {
                            None
                        },
                        border: iced::Border {
                            width: if previewing || hovered { 1. } else { 0. },
                            color: if previewing {
                                epic::GOLD.scale_alpha(0.6)
                            } else {
                                AMBER.scale_alpha(0.45)
                            },
                            radius: 6.into(),
                        },
                        text_color: if previewing { epic::GOLD } else { AMBER },
                        ..Default::default()
                    }
                })
                .into()
        } else {
            score_label.into()
        };
        reforge_score(piece, previewing, content)
    } else {
        score_label.into()
    };
    let face = column![picture, score]
        .width(PIECE_FACE_WIDTH)
        .align_x(Center);
    face.into()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_piece_card_with_reforge(
    piece: &gear::Piece,
    inventory: Option<&Inventory>,
    catalog: &Catalog,
    known: Option<&Hero>,
    compact: bool,
    convertible: Option<&gear::ConversionHint>,
    reforge_active: bool,
    toggle_reforge: Option<Message>,
    picture_for: fn(&str, u32) -> Option<iced::widget::Image>,
) -> Element<'static, Message> {
    let projected = if reforge_active {
        piece.reforged_preview()
    } else {
        None
    };
    let shown_piece = projected.as_ref().unwrap_or(piece);
    let previewing = projected.is_some();
    let face = piece_face(
        piece,
        inventory,
        catalog,
        known,
        projected.as_ref(),
        toggle_reforge,
        picture_for,
    );
    let mut details = column![].width(piece_details_width(compact));
    for (index, (orig_stat, stat)) in std::iter::once(&piece.main)
        .chain(&piece.subs)
        .zip(std::iter::once(&shown_piece.main).chain(&shown_piece.subs))
        .enumerate()
    {
        let primary = index == 0;
        let boosted = previewing && stat.amount > orig_stat.amount + 1e-4;
        let tint = if primary { epic::TEXT } else { epic::MUTED };
        let value = text(gear_amount(stat))
            .size(if primary { 15 } else { 12 })
            .color(if boosted { epic::GOLD } else { tint });
        let active_hint = convertible.filter(|hint| index == hint.sub + 1);
        let already_modded = (1..=4).contains(&index) && piece.mods & (1 << (index - 1)) != 0;
        let badge: Option<Element<'static, Message>> = if let Some(hint) = active_hint {
            Some(
                tooltip(
                    tinted_conversion_icon(),
                    hints::single_conversion(shown_piece, hint, already_modded),
                    tooltip::Position::Top,
                )
                .delay(epic::TIP_ICON)
                .padding(0)
                .gap(4)
                .snap_within_viewport(true)
                .style(epic::well_style)
                .into(),
            )
        } else {
            conversion_icon(piece.mods, index).map(Into::into)
        };
        details = details.push(
            row![
                stat_icon(stat.index, if primary { 17 } else { 14 }),
                row![
                    text(if compact {
                        LABELS[stat.index]
                    } else {
                        STAT_NAMES[stat.index]
                    })
                    .size(if primary { 13 } else { 12 })
                    .color(tint)
                ]
                .extend(badge)
                .spacing(1)
                .align_y(Center),
                Space::new().width(Length::Fill),
                if primary {
                    value.font(title_font())
                } else {
                    value
                }
            ]
            .spacing(3)
            .align_y(Center)
            .height(if primary { 18 } else { 15 }),
        );
    }
    container(
        row![face, details]
            .spacing(piece_gap(compact))
            .align_y(Center),
    )
    .center(Length::Fill)
    .into()
}

pub(super) const ROLL_WIDTH: u32 = 72;

pub(super) fn bonus_button(
    content: Element<'static, Message>,
    menu: BonusMenu,
    width: u32,
) -> Element<'static, Message> {
    bonus_button_accent(content, menu, width, false)
}

fn bonus_button_accent(
    content: Element<'static, Message>,
    menu: BonusMenu,
    width: u32,
    shared_override: bool,
) -> Element<'static, Message> {
    button(
        row![
            container(content).center_x(Length::Fill),
            text("▾").size(11).color(epic::MUTED)
        ]
        .align_y(Center),
    )
    .on_press(action(Event::Menu(Some(menu))))
    .padding([2, 4])
    .height(21)
    .width(width)
    .style(move |_, status| {
        let mut style = epic::button_style(ButtonKind::Secondary, status);
        if shared_override {
            style.border.color = epic::BLUE.scale_alpha(0.75);
        }
        style
    })
    .into()
}

pub(super) fn selected_imprint(hero: &Hero, state: &Fitting) -> ImprintChoice {
    state
        .imprint
        .or_else(|| {
            state
                .inventory
                .as_ref()?
                .imprint(hero)
                .map(|bonus| bonus.choice)
        })
        .unwrap_or_default()
}

pub(super) fn imprint_color(grade: u8) -> iced::Color {
    match grade {
        0 => epic::MUTED,
        1..=4 => {
            let [red, green, blue] = IMPRINT_COLORS[grade as usize];
            iced::Color::from_rgb8(red, green, blue)
        }
        _ => iced::Color::from_rgb8(255, 104, 103),
    }
}

pub(super) fn alternate_imprint(hero: &Hero, selected: ImprintChoice) -> Option<ImprintChoice> {
    let next = ImprintChoice {
        team: !selected.team,
        ..selected
    };
    hero.imprints
        .options()
        .any(|choice| choice.team == next.team && (next.grade == 0 || next.grade == choice.grade))
        .then_some(next)
}

pub(super) fn imprint_controls(hero: &Hero, state: &Fitting) -> Element<'static, Message> {
    let selected = selected_imprint(hero, state);
    let bonus = hero.imprints.get(selected);
    let next = alternate_imprint(hero, selected);
    let toggle = button(imprint_picture(bonus))
        .padding(0)
        .on_press_maybe(next.map(|choice| action(Event::Imprint(Some(choice)))))
        .style(|_, status| epic::button_style(ButtonKind::Ghost, status));
    let mode = if selected.team { "群阵" } else { "自身" };
    let caption = bonus.map_or_else(|| format!("{mode} · 未刻印"), Imprint::description);
    let icon_control: Element<'static, Message> = if let Some(next) = next {
        tip(
            toggle,
            if next.team {
                "点击切换为群阵刻印"
            } else {
                "点击切换为自身刻印"
            },
            tooltip::Position::Top,
        )
    } else {
        toggle.into()
    };
    let shared_imprint_hint = state
        .batch
        .refine_hero
        .as_deref()
        .filter(|id| *id == hero.id)
        .and_then(|id| {
            state
                .batch
                .shared_override_hint(id, batch::OverrideField::ImprintGrade)
        });
    let grade_btn = bonus_button_accent(
        text(caption)
            .size(12)
            .font(title_font())
            .color(imprint_color(selected.grade))
            .into(),
        BonusMenu::Imprint,
        104,
        shared_imprint_hint.is_some(),
    );
    let grade_control: Element<'static, Message> = if let Some(hint) = shared_imprint_hint {
        tip(
            grade_btn,
            format!("{hint}\n直接选择将改为个人覆写并永久保存"),
            tooltip::Position::Top,
        )
    } else {
        grade_btn
    };
    column![icon_control, grade_control].align_x(Center).into()
}

pub(super) fn bonus_menu(
    menu: BonusMenu,
    hero: &Hero,
    state: &Fitting,
    compact: bool,
) -> Element<'static, Message> {
    let inventory = state.inventory.as_deref();
    let range = Accessories::exclusive(hero, inventory).and_then(|item| item.range);
    let mut entries = column![].spacing(1).padding(4);
    let option = |line: Element<'static, Message>, active, event| {
        button(line)
            .padding([5, 8])
            .width(Length::Fill)
            .on_press(action(event))
            .style(popup_row_style(active))
    };
    let (offset, width) = match menu {
        BonusMenu::Exclusive => {
            if let Some(range) = range {
                let selected = state
                    .accessories
                    .resolve(hero, inventory)
                    .ok()
                    .and_then(|item| item.exclusive_value);
                for value in range.min..=range.max {
                    let line = row![
                        stat_icon(range.stat_index(), 15),
                        text(range.label(value)).size(13)
                    ]
                    .spacing(7)
                    .align_y(Center);
                    entries = entries.push(option(
                        line.into(),
                        selected == Some(value),
                        Event::ExclusiveValue(value),
                    ));
                }
            }
            (0, 92)
        }
        BonusMenu::Imprint => {
            let selected = selected_imprint(hero, state);
            let original = inventory.and_then(|data| data.imported_imprint(hero));
            let empty = ImprintChoice {
                grade: 0,
                ..selected
            };
            for choice in std::iter::once(empty).chain(
                hero.imprints
                    .options()
                    .filter(|entry| entry.team == selected.team),
            ) {
                let detail = hero
                    .imprints
                    .get(choice)
                    .map_or_else(|| "未刻印".to_string(), Imprint::description);
                let mut line = row![
                    container(grade_icon(choice.grade as usize)).center_x(36),
                    text(detail).size(13).color(imprint_color(choice.grade))
                ]
                .align_y(Center)
                .spacing(6);
                if original.is_some_and(|entry| entry.choice == choice) {
                    line = line
                        .push(Space::new().width(Length::Fill))
                        .push(text("导入").size(11).color(epic::MUTED));
                }
                entries = entries.push(option(
                    line.into(),
                    choice == selected,
                    Event::Imprint(Some(choice)),
                ));
            }
            if let Some(original) = original.filter(|entry| entry.choice.team != selected.team) {
                let line = row![
                    container(grade_icon(original.choice.grade as usize)).center_x(36),
                    text(format!("导入 · {}", original.choice.label()))
                        .size(12)
                        .color(epic::MUTED)
                ]
                .align_y(Center)
                .spacing(6);
                entries = entries.push(separator()).push(option(
                    line.into(),
                    false,
                    Event::Imprint(Some(original.choice)),
                ));
            }
            (
                if range.is_some() {
                    ROLL_WIDTH + if compact { 3 } else { 6 }
                } else {
                    0
                },
                192,
            )
        }
    };
    let menu = motion::menu(
        menu as usize,
        iced::widget::opaque(container(entries).width(width).style(epic::well_style)),
    );
    row![
        Space::new().width(offset),
        column![Space::new().height(60), menu]
    ]
    .into()
}
