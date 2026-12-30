use super::*;
use iced::widget::column;

mod details;
pub(super) mod specialty;

pub(super) const PENALTY: iced::Color = iced::Color::from_rgb8(211, 151, 151);

pub(super) const BODY_WIDTH: u32 = 348;
pub(super) const CONV_BODY_WIDTH: u32 = 292;
pub(super) const BODY_SIZE: u32 = 12;
pub(super) const TITLE_SIZE: u32 = 14;
pub(super) const VALUE_SIZE: u32 = 13;
pub(super) const SCORE_SIZE: u32 = 18;
pub(super) const DELTA_SIZE: u32 = 17;
pub(super) const CAPTION_SIZE: u32 = 11;
pub(super) const ICON_SIZE: u32 = 15;
pub(super) const AVATAR_SIZE: u32 = 28;
pub(super) const PAD: u16 = 12;
pub(super) const ITEM_GAP: u32 = 6;
pub(super) const LINE_GAP: u32 = 8;
pub(super) const ROW_GAP: u32 = 7;
const LABEL_WIDTH: u32 = 50;
const PAIR_WIDTH: u32 = 90;
const REF_COL_WIDTH: u32 = 104;
const GOAL_COL_WIDTH: u32 = 84;
const GRID_GAP: u32 = 18;
const CONV_SIDE_WIDTH: u32 = 48;
const CONV_ARROW_WIDTH: u32 = 14;

pub(super) type Item = Element<'static, Message>;

fn bold_font() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Bold,
        ..iced::Font::with_name("Loom Hint")
    }
}

pub(super) fn bold_label(value: impl Into<String>, color: iced::Color) -> Item {
    text(value.into())
        .size(BODY_SIZE)
        .font(bold_font())
        .shaping(text::Shaping::Advanced)
        .color(color)
        .wrapping(text::Wrapping::None)
        .into()
}

pub(super) fn label(value: impl Into<String>, color: iced::Color) -> Item {
    text(value.into())
        .size(BODY_SIZE)
        .color(color)
        .wrapping(text::Wrapping::None)
        .into()
}

pub(super) fn stat(index: usize, value: impl Into<String>) -> Item {
    row![stat_icon(index, ICON_SIZE), label(value, epic::TEXT)]
        .spacing(3)
        .align_y(Center)
        .into()
}

// 先给两侧留出标签和完整分值的空间，中间只允许在完整图文组之间换行。
pub(super) fn line(
    name: &str,
    items: impl IntoIterator<Item = Item>,
    value: Option<String>,
) -> Item {
    let items = row![]
        .extend(items)
        .align_y(Center)
        .spacing(ITEM_GAP)
        .width(Length::Fill);
    row![
        container(label(name, epic::MUTED)).width(LABEL_WIDTH),
        items.wrap().vertical_spacing(3)
    ]
    .extend(value.map(|v| {
        let color = if v.starts_with('-') {
            PENALTY
        } else {
            epic::GOLD
        };
        text(v)
            .font(title_font())
            .size(VALUE_SIZE)
            .color(color)
            .wrapping(text::Wrapping::None)
            .into()
    }))
    .spacing(LINE_GAP)
    .align_y(Center)
    .into()
}

pub(super) fn pair(name: &str, rate: String, damage: String) -> Item {
    line(
        name,
        [
            container(stat(4, rate)).width(PAIR_WIDTH).into(),
            stat(5, damage),
        ],
        None,
    )
}

pub(super) fn mechanism_rows(hero: &Hero) -> Vec<Item> {
    details::detail_rows(hero, 5)
}

pub(super) fn title(value: &str) -> Item {
    text(value.to_owned())
        .size(TITLE_SIZE)
        .font(bold_font())
        .shaping(text::Shaping::Advanced)
        .color(epic::TEXT)
        .wrapping(text::Wrapping::None)
        .into()
}

fn avatar(hero: &Hero, name: &str) -> Item {
    row![]
        .extend(artwork(&format!("hero/{}", hero.id), AVATAR_SIZE).map(Into::into))
        .push(title(name))
        .spacing(6)
        .align_y(Center)
        .into()
}

fn heading(left: Item, right: Item) -> Item {
    row![
        left,
        container(right).width(Length::Fill).align_x(iced::Right)
    ]
    .align_y(Center)
    .spacing(6)
    .into()
}

fn vertical_divider() -> Item {
    container(Space::new().width(1).height(12))
        .style(|_| container::Style {
            background: Some(iced::Color::from_rgb8(0x48, 0x4d, 0x52).into()),
            ..Default::default()
        })
        .into()
}

fn divided_label(value: &str, color: iced::Color) -> Item {
    row![vertical_divider(), label(value, color)]
        .spacing(5)
        .align_y(Center)
        .into()
}

fn set_chip(index: usize, name: String, color: iced::Color) -> Item {
    row![icon(20 + index, ICON_SIZE), label(name, color)]
        .spacing(3)
        .align_y(Center)
        .into()
}

fn hero_heading(hero: &Hero) -> Item {
    let (job, _) = role(hero);
    let identity = row![]
        .extend(
            portrait_element(&hero.element)
                .map(|image| image.width(ICON_SIZE).height(ICON_SIZE).into()),
        )
        .push(icon(job, ICON_SIZE))
        .push(divided_label(hero.position_name(), epic::GOLD))
        .spacing(5)
        .align_y(Center)
        .wrap();
    heading(avatar(hero, &hero.name), identity.into())
}

fn recommendation_body(hero: &Hero) -> iced::widget::Column<'static, Message> {
    let mut body = column![hero_heading(hero), separator()];
    let [core, other] = recommendation_groups(hero);
    let mut primary = core;
    primary.extend(other.iter().copied().filter(|&i| hero.growth[i] > 0.));
    primary.sort_unstable();
    let (name, indices) = if primary.is_empty() {
        ("计分属性", other)
    } else {
        ("核心属性", primary)
    };
    if !indices.is_empty() {
        body = body.push(line(
            name,
            indices.into_iter().map(|i| stat(i, LABELS[i])),
            None,
        ));
    }
    let sets = hero
        .gear_sets
        .iter()
        .filter_map(|key| SETS.iter().position(|s| s.0 == key))
        .map(|i| set_chip(i, SETS[i].1.to_owned(), epic::TEXT))
        .collect::<Vec<_>>();
    if !sets.is_empty() {
        body = body.push(line("推荐套装", sets, None));
    }
    body
}

fn recommendation_notes(hero: &Hero, max_rows: usize) -> Vec<Item> {
    let mut notes = Vec::new();
    if let Some((index, target, name)) = hero.stat_threshold() {
        notes.push(line(
            &format!("{name}门槛"),
            [
                stat(index, format!("≥ {}", grouped(target as u64))),
                label("+3.0", epic::GOLD),
                label("未达标时扣5%", PENALTY),
            ],
            None,
        ));
    }
    let cap = hero.crit_rate_score_cap();
    let damage = hero.crit_damage_score_cap(Default::default());
    if cap > 0. && (cap < 100. || damage < 350.) {
        notes.push(pair(
            "面板上限",
            format!("暴击 {cap}%"),
            format!("暴伤 {damage}%"),
        ));
    }
    if hero.id == "c5019" {
        notes.push(torrent_warning());
    } else if notes.len() < max_rows {
        notes.extend(details::detail_rows(hero, max_rows - notes.len()));
    }
    notes
}

fn with_notes(body: iced::widget::Column<'static, Message>, hero: &Hero) -> Item {
    let notes = recommendation_notes(hero, 5);
    let body = if notes.is_empty() {
        body
    } else {
        body.push(separator()).extend(notes)
    };
    container(body.width(BODY_WIDTH).spacing(ROW_GAP))
        .padding(PAD)
        .into()
}

pub(super) fn recommendation_hint_view(hero: &Hero) -> Item {
    with_notes(recommendation_body(hero), hero)
}

pub(super) fn recommendation_summary(hero: &Hero, goal: &Goal) -> Item {
    let mut body = recommendation_body(hero).width(Length::Fill).spacing(6);
    let active = goal.effective_attributes(hero);
    if active.contains(&true) {
        let stats = (0..LABELS.len())
            .filter(|&i| active[i])
            .map(|i| stat(i, LABELS[i]));
        body = body.push(separator()).push(line("当前计分", stats, None));
    }
    // 技能与参考页高度固定，说明区最多 3 行以确保全部 396 位英雄一页展示无滚动条。
    let notes = recommendation_notes(hero, 3);
    if !notes.is_empty() {
        body = body.push(separator()).extend(notes);
    }
    container(body)
        .padding([8, 12])
        .width(Length::Fill)
        .style(epic::well_style)
        .into()
}

pub(super) fn affinity(piece: &gear::Piece, fit: &gear::Affinity<'_>) -> Item {
    let hero = fit.hero;
    let color = match fit.set_fit {
        "常用" => epic::GOLD,
        "可用" => AMBER,
        _ => epic::MUTED,
    };
    let mut body = column![
        hero_heading(hero),
        separator(),
        line(
            "装备契合",
            [
                set_chip(piece.set, SETS[piece.set].1.to_owned(), epic::TEXT),
                label(fit.set_fit, color),
                label(
                    format!("有效副属性分 {:.1}", fit.effective_points),
                    epic::MUTED
                )
            ],
            Some(format!("{}%", fit.percent))
        )
    ];
    if let Some(build) = fit.build {
        let mut items = Vec::new();
        if !build.name.is_empty() && !build.sets.split('＋').any(|s| s == build.name) {
            items.push(bold_label(&build.name, epic::TEXT));
        }
        items.extend(set_combination(build));
        if !items.is_empty() {
            body = body.push(line("参考配装", items, None));
        }
    }
    let mut groups: [Vec<usize>; 3] = Default::default();
    for attr in piece
        .subs
        .iter()
        .chain((piece.slot >= 3).then_some(&piece.main))
    {
        let i = attr.index;
        let group = if !fit.useful[i] {
            2
        } else if fit.core[i] {
            0
        } else {
            1
        };
        if !groups[group].contains(&i) {
            groups[group].push(i);
        }
    }
    if groups.iter().any(|items| !items.is_empty()) {
        body = body.push(separator());
    }
    for ((name, color), indices) in [
        ("核心属性", epic::TEXT),
        ("次要属性", epic::MUTED),
        ("无效属性", PENALTY),
    ]
    .into_iter()
    .zip(groups)
    {
        if !indices.is_empty() {
            body = body.push(line(
                name,
                indices.into_iter().map(|i| {
                    row![stat_icon(i, ICON_SIZE), label(LABELS[i], color)]
                        .spacing(3)
                        .align_y(Center)
                        .into()
                }),
                None,
            ));
        }
    }
    with_notes(body, hero)
}

fn torrent_warning() -> Item {
    let torrent = row![]
        .extend(set_icon_elements("激流", ICON_SIZE))
        .push(label("激流套", AMBER))
        .align_y(Center)
        .spacing(3);
    line(
        "套装提醒",
        [
            torrent.into(),
            label("降低最大生命值，收益为负", epic::TEXT),
        ],
        None,
    )
}

// 值紧贴自己的属性名，固定列宽的余量只留在组尾。
fn key_value(i: usize, value: String, color: iced::Color, width: u32) -> Item {
    container(
        row![
            stat(i, LABELS[i]),
            text(value)
                .size(VALUE_SIZE)
                .font(title_font())
                .color(color)
                .wrapping(text::Wrapping::None)
        ]
        .align_y(Center)
        .spacing(4),
    )
    .width(width)
    .into()
}

pub(super) fn reference_tip(
    content: impl Into<Item>,
    hero: &Hero,
    build: &gear::RankedBuild,
) -> Item {
    hint_content(content, reference(hero, build))
}

fn set_combination(build: &gear::RankedBuild) -> impl Iterator<Item = Item> + '_ {
    build.sets.split('＋').enumerate().map(|(idx, part)| {
        let (name, times) = part.split_once('×').unwrap_or((part, "1"));
        let item = if let Some(i) = SETS.iter().position(|s| s.1 == name) {
            let text = if times == "1" {
                name.to_owned()
            } else {
                part.to_owned()
            };
            set_chip(i, text, epic::TEXT)
        } else {
            label(part, epic::MUTED)
        };
        if idx > 0 && part == "散件" {
            row![label("＋", epic::MUTED), item]
                .spacing(ITEM_GAP)
                .align_y(Center)
                .into()
        } else {
            item
        }
    })
}

fn reference(hero: &Hero, build: &gear::RankedBuild) -> Item {
    let source = if build.rank == 0 {
        build.source.clone()
    } else {
        format!("{} #{}", build.source, build.rank)
    };
    let right = row![
        label(source, epic::MUTED),
        divided_label(&hero.name, epic::MUTED)
    ]
    .align_y(Center)
    .spacing(5)
    .wrap()
    .align_x(iced::Right)
    .vertical_spacing(2);
    let mut body = column![heading(avatar(hero, &build.name), right.into())]
        .width(BODY_WIDTH)
        .spacing(8);
    if !build.sets.is_empty() {
        let sets = set_combination(build);
        body = body.push(separator()).push(line("套装组合", sets, None));
    }
    let threshold = hero.stat_threshold();
    let core = Goal::default().core_attributes(hero);
    let values = (0..8).filter_map(|i| {
        let value = build.target(i)?;
        let color = match threshold {
            Some((index, target, _)) if index == i => {
                if value >= target {
                    epic::GOLD
                } else {
                    PENALTY
                }
            }
            _ if i == 3 && core[i] => epic::GOLD,
            _ => epic::TEXT,
        };
        Some(key_value(i, stat_amount(i, value), color, REF_COL_WIDTH))
    });
    body = body.push(separator()).push(
        row![]
            .extend(values)
            .spacing(GRID_GAP)
            .wrap()
            .vertical_spacing(7),
    );
    container(body).padding(3).into()
}

pub(super) fn goals(state: &Fitting, goal: &Goal) -> Item {
    let hero = state.current();
    let useful = hero.map_or([true; 9], |h| goal.effective_attributes(h));
    let manual = goal
        .weights
        .iter()
        .zip(useful)
        .any(|(&w, active)| active && w > 0);
    let mode = if manual {
        "手动权重"
    } else {
        "自动权重"
    };
    let mut body = column![
        heading(title("配装目标与权重"), label(mode, epic::MUTED)),
        separator()
    ]
    .width(BODY_WIDTH)
    .spacing(ROW_GAP);
    let mut targets = vec![];
    if let Some(a) = state.analysis {
        targets.push(stat(a.axis, LABELS[a.axis]));
        targets.push(label(format!("× {}", analysis::name(a.target)), epic::GOLD));
    } else if let (Some(h), Some(n)) = (hero, goal.damage_skill) {
        let name = gear::skills::get(h, n)
            .map_or_else(|| format!("S{n}"), |skill| format!("S{n} · {}", skill.name));
        targets.push(
            row![skills::icon(h, n, ICON_SIZE), label(name, epic::TEXT)]
                .align_y(Center)
                .spacing(4)
                .into(),
        );
        targets.push(label("伤害最高", epic::GOLD));
    }
    for &tag in &goal.tags {
        if matches!(tag,Tag::Skill(slot) if goal.damage_skill==Some(slot) && state.analysis.is_none())
        {
            continue;
        }
        let name = match tag {
            Tag::Link(link) => link.short(),
            Tag::Skill(n) | Tag::Shield(n) | Tag::Heal(n) => format!("S{n} {}", tag.label()),
            Tag::Prefer(_) => format!("{}套", tag.label()),
            Tag::Reference(i) => hero
                .and_then(|h| h.reference(goal.reference_build, i as usize))
                .map_or_else(
                    || tag.label().to_owned(),
                    |v| format!("{} {}", tag.label(), stat_amount(i as usize, v)),
                ),
            _ => tag.label().to_owned(),
        };
        targets.push(label(name, epic::TEXT));
    }
    if targets.is_empty() {
        targets.push(label(
            goal.style.map_or("智能推荐", Style::name),
            epic::GOLD,
        ));
    }
    body = body.push(line(
        if state.analysis.is_some() {
            "当前对比"
        } else {
            "优先目标"
        },
        targets,
        None,
    ));
    if state.analysis.is_some() {
        body = body.push(line(
            "前沿取舍",
            [
                label("勾选有效分", epic::TEXT),
                label("可纳入其他偏好", epic::TEXT),
            ],
            None,
        ));
    } else {
        let first = if goal.damage_skill.is_some() {
            "技能伤害"
        } else if goal.tags.contains(&Tag::Opener) {
            "速度"
        } else {
            "配装目标"
        };
        let mut order = vec![label(first, epic::TEXT)];
        for next in ["属性权重", "成套", "套装偏好"] {
            order.push(
                row![label("→", epic::MUTED), label(next, epic::TEXT)]
                    .spacing(5)
                    .align_y(Center)
                    .into(),
            );
        }
        body = body.push(line("比较顺序", order, None));
    }
    let mut indices: Vec<_> = (0..9)
        .filter(|&i| useful[i] || goal.weights[i] > 0)
        .collect();
    if manual {
        indices.sort_by_key(|&i| std::cmp::Reverse(if useful[i] { goal.weights[i] } else { 0 }));
    }
    let items = indices.into_iter().map(|i| {
        if !useful[i] {
            return key_value(i, "停用".into(), PENALTY, GOAL_COL_WIDTH);
        }
        if !manual {
            return container(stat(i, LABELS[i])).width(GOAL_COL_WIDTH).into();
        }
        let weight = goal.weights[i];
        key_value(
            i,
            weight.to_string(),
            if weight > 0 { epic::GOLD } else { epic::MUTED },
            GOAL_COL_WIDTH,
        )
    });
    body = body.push(separator()).push(
        row![
            container(label(
                if manual {
                    "属性权重"
                } else {
                    "计分属性"
                },
                epic::MUTED
            ))
            .width(LABEL_WIDTH),
            row![]
                .extend(items)
                .width(Length::Fill)
                .spacing(GRID_GAP)
                .wrap()
                .vertical_spacing(6)
        ]
        .spacing(LINE_GAP),
    );
    container(body).padding(PAD).into()
}

// 两端等宽，左右属性分别靠向箭头两侧并留出相同间距；表头按同列对齐。
fn conversion_line(
    slot: Item,
    old: Item,
    old_align: iced::alignment::Horizontal,
    arrow: &str,
    new: Item,
    new_align: iced::alignment::Horizontal,
    score: Item,
) -> Item {
    row![
        container(slot).center_x(CONV_SIDE_WIDTH),
        container(old).width(Length::Fill).align_x(old_align),
        container(label(arrow, epic::MUTED)).center_x(CONV_ARROW_WIDTH),
        container(new).width(Length::Fill).align_x(new_align),
        container(score).width(CONV_SIDE_WIDTH).align_x(iced::Right)
    ]
    .spacing(4)
    .align_y(Center)
    .into()
}

fn conversion_stat(index: usize, amount: String, min_width: u32) -> Item {
    // 同列数值等宽，单行展示避免换行导致左右间距失衡。
    let value = container(label(amount, epic::TEXT)).width(min_width);
    row![stat(index, LABELS[index]), value]
        .spacing(3)
        .align_y(Center)
        .into()
}

fn change(delta: f64, size: u32) -> Item {
    let (value, color) = if delta.abs() < 0.05 {
        ("0.0".to_owned(), epic::MUTED)
    } else {
        (
            format!("{delta:+.1}"),
            if delta < 0. { PENALTY } else { epic::GOLD },
        )
    };
    text(value)
        .size(size)
        .font(title_font())
        .color(color)
        .wrapping(text::Wrapping::None)
        .into()
}

pub(super) fn target_amount(t: &gear::ConversionTarget) -> String {
    let (low, high) = t.range;
    let unit = if t.key >= 4 { "%" } else { "" };
    if low == high {
        format!("{low}{unit}")
    } else {
        format!("{low}~{high}{unit}")
    }
}

pub(super) fn conversions(changes: &[(&gear::Piece, &gear::ConversionHint)]) -> Item {
    conversion_table(changes, None)
}

pub(super) fn single_conversion(
    piece: &gear::Piece,
    hint: &gear::ConversionHint,
    modded: bool,
) -> Item {
    conversion_table(&[(piece, hint)], Some(modded))
}

fn conversion_table(
    changes: &[(&gear::Piece, &gear::ConversionHint)],
    modded: Option<bool>,
) -> Item {
    let estimated = changes
        .iter()
        .filter(|(_, hint)| !hint.targets.is_empty())
        .count();
    let total = if estimated == 0 {
        label("—", epic::MUTED)
    } else {
        change(
            changes
                .iter()
                .filter(|(_, hint)| !hint.targets.is_empty())
                .map(|(_, hint)| hint.score_delta)
                .sum(),
            DELTA_SIZE,
        )
    };
    let left = row![
        title("副属性转换"),
        label(format!("{} 件", changes.len()), epic::MUTED)
    ]
    .spacing(6)
    .align_y(Center);
    let right = row![
        text("预计副属性分变化")
            .size(CAPTION_SIZE)
            .color(epic::MUTED)
            .wrapping(text::Wrapping::None),
        total
    ]
    .spacing(4)
    .align_y(Center)
    .wrap()
    .align_x(iced::Right)
    .vertical_spacing(2);
    let caption = |s: &str| {
        text(s.to_owned())
            .size(CAPTION_SIZE)
            .color(epic::MUTED)
            .wrapping(text::Wrapping::None)
            .into()
    };
    // 按同列最长数值留位，百分号和波浪号较宽，千位分隔符和小数点较窄。
    let amount_width = |s: String| {
        s.chars()
            .map(|c| match c {
                '%' => 11,
                '~' => 9,
                ',' | '.' => 3,
                _ => 7,
            })
            .sum::<u32>()
    };
    let old_width = changes
        .iter()
        .filter_map(|(piece, hint)| piece.subs.get(hint.sub))
        .map(|s| amount_width(gear_amount(s)))
        .max()
        .unwrap_or_default();
    let new_width = changes
        .iter()
        .filter_map(|(_, hint)| hint.targets.first())
        .map(|t| amount_width(target_amount(t)))
        .max()
        .unwrap_or_default();
    let old_col = (45 + old_width).max(36);
    let new_col = (45 + new_width).max(48);
    let stat_side = old_col.max(new_col);
    let table_width =
        (CONV_SIDE_WIDTH * 2 + CONV_ARROW_WIDTH + 16 + stat_side * 2).max(CONV_BODY_WIDTH);
    let mut body = column![
        heading(left.into(), right.into()),
        separator(),
        conversion_line(
            caption("装备"),
            container(caption("原属性")).center_x(old_col).into(),
            iced::Right,
            "",
            container(caption("建议转换")).center_x(new_col).into(),
            iced::Left,
            caption("收益")
        )
    ]
    .width(table_width)
    .spacing(ROW_GAP);
    for &(piece, hint) in changes {
        let slot = row![
            slot_icon(piece.slot, ICON_SIZE),
            label(SLOTS[piece.slot], epic::TEXT)
        ]
        .align_y(Center)
        .spacing(3);
        let old = piece.subs.get(hint.sub).map_or_else(
            || caption("副属性"),
            |s| conversion_stat(s.index, gear_amount(s), old_width),
        );
        let (new, value) = if let Some(t) = hint.targets.first() {
            let amount = target_amount(t);
            (
                conversion_stat(MAIN_ICONS[t.key], amount, new_width),
                change(hint.score_delta, VALUE_SIZE),
            )
        } else {
            let note = match hint.kind {
                gear::ConversionKind::Purify => "净化",
                gear::ConversionKind::Repair { .. } => "补缺",
                gear::ConversionKind::Overflow { .. } => "消溢出",
            };
            let item = hint
                .suggest
                .map_or_else(|| label(note, epic::MUTED), |(i, _)| stat(i, LABELS[i]));
            (item, caption("—"))
        };
        body = body.push(conversion_line(
            slot.into(),
            old,
            iced::Right,
            "→",
            new,
            iced::Left,
            value,
        ));
    }
    if let (Some(modded), [(_, hint)]) = (modded, changes) {
        body = body.push(separator());
        let mut context = Vec::new();
        match hint.kind {
            gear::ConversionKind::Purify => {
                context.push(label("净化转换", epic::TEXT));
                if let Some((attr, gap)) = hint.suggest {
                    context.push(stat(
                        attr,
                        format!("{}缺 {}", LABELS[attr], stat_amount(attr, gap)),
                    ));
                }
            }
            gear::ConversionKind::Overflow { attr } => {
                context.push(stat(
                    attr,
                    format!("{}溢出 {}", LABELS[attr], stat_amount(attr, hint.delta)),
                ));
                context.push(if hint.remaining <= 1e-4 {
                    label("可消除", epic::GOLD)
                } else {
                    label(format!("剩余 {}", stat_amount(attr, hint.remaining)), AMBER)
                });
            }
            gear::ConversionKind::Repair { attr } => {
                context.push(stat(
                    attr,
                    format!("{}缺 {}", LABELS[attr], stat_amount(attr, hint.delta)),
                ));
                context.push(label("可达标", epic::GOLD));
            }
        }
        body = body.push(line("转换目的", context, None));
        if hint.targets.len() > 1 {
            let mut others = Vec::new();
            for (idx, t) in hint.targets.iter().skip(1).enumerate() {
                if idx > 0 {
                    others.push(vertical_divider());
                }
                let i = MAIN_ICONS[t.key];
                others.push(stat(i, format!("{} {}", LABELS[i], target_amount(t))));
            }
            body = body.push(line("其他备选", others, None));
        }
        let mut meta = Vec::new();
        if !hint.targets.is_empty() {
            meta.push(label(
                conversion_loss_label(hint.loss, hint.score_delta),
                conversion_loss_color(hint.loss),
            ));
        }
        if modded {
            meta.push(label("已转换，可再次转换", epic::MUTED));
        }
        if let Some(n) = hint.enhances {
            meta.push(label(format!("{n} 次强化"), epic::MUTED));
        }
        if !meta.is_empty() {
            body = body.push(line("词条情况", meta, None));
        }
    }
    container(body).padding(PAD).into()
}

#[cfg(test)]
mod tests;
