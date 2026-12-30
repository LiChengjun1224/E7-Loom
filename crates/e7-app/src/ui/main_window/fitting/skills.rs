use super::*;
use gear::skills::{Effect, Skill};
use iced::widget::column;

pub(super) fn icon(hero: &Hero, slot: u8, size: u32) -> Element<'static, Message> {
    artwork(&format!("skill/{}/{slot}", hero.id), size)
        .map(Into::into)
        .unwrap_or_else(|| {
            container(text(format!("S{slot}")).size(13))
                .center(size)
                .into()
        })
}

fn format_multiplier_row(hero_id: &str, slot: u8, line: &str) -> (Option<String>, String) {
    match (hero_id, slot) {
        ("c2129" | "c2069", 3) if line.starts_with("防御穿透：") => {
            (Some("防御穿透".into()), "每层 35%，最多 2 层（70%）".into())
        }
        ("c5002", 3) if line.starts_with("额外伤害：") => (
            Some("额外伤害".into()),
            "20% 自身最大生命值（每点斗志 +0.5%，最高 70%）".into(),
        ),
        ("c5069", 1) if line.starts_with("固定额外伤害：") => (
            Some("固定伤害".into()),
            "1000（每点灵魂 +300，最高 25000）".into(),
        ),
        _ => {
            if let Some((label, value)) = line.split_once('：') {
                let value = if label == "额外伤害" || label == "固定额外伤害" {
                    value
                        .replace("\n(70%穿透)", "")
                        .replace("(70%穿透)", "")
                        .replace("\n(70% 穿透)", "")
                        .replace("(70% 穿透)", "")
                        .replace("\n(", "，")
                        .replace(')', "")
                        .replace("穿透", " 穿透")
                        .replace("  穿透", " 穿透")
                } else {
                    value.to_owned()
                };
                let label = if label == "固定额外伤害" {
                    "固定伤害"
                } else {
                    label
                };
                (Some(label.into()), value)
            } else {
                (None, line.to_owned())
            }
        }
    }
}

fn extra_damage_rows(
    hero_id: &str,
    slot: u8,
    option: u8,
    index: usize,
    title: &str,
) -> &'static [(&'static str, &'static str)] {
    if (hero_id, slot) == ("c5050", 2) {
        return if title == "洗牌倍率" {
            &[("额外伤害", "目标挑衅/指定挑衅时按目标最大生命值")]
        } else {
            &[]
        };
    }
    if (hero_id, slot) == ("c4158", 3) {
        return match index {
            0 => &[("额外伤害", "60% 自身攻击（全体）")],
            1 => &[("额外伤害", "80% 自身攻击（全体）")],
            _ => &[],
        };
    }
    if index != 0 {
        return &[];
    }
    match (hero_id, slot) {
        ("c1060", 3) => &[("固定伤害", "5000（不屈时 15000）")],
        ("c1113", 2) => &[("额外伤害", "目标伤口 50%")],
        ("c1121", 3) => &[("固定伤害", "5000（按全队强化数提升，最高 10000）")],
        ("c1137", 3) => &[("额外伤害", "140% 自身防御")],
        ("c1139", 3) => &[("固定伤害", "暴击时 5000（每次使用 +5000，最高 20000）")],
        ("c1147", 3) => &[("固定伤害", "每点专注 2000")],
        ("c1162", 2) => {
            if option == 2 {
                &[("额外伤害", "20% 自身与前排最大生命值")]
            } else {
                &[("额外伤害", "15% 自身与前排最大生命值")]
            }
        }
        ("c1168", 3) => &[("固定伤害", "7000")],
        ("c1180", 1) => &[("额外伤害", "目标伤口 50%")],
        ("c2023", 3) => &[("固定伤害", "5000（按消耗斗志提升，最高 15000）")],
        ("c2024", 1 | 3) => &[("额外伤害", "30% 自身攻击")],
        ("c2090", 1) => &[("额外伤害", "目标伤口 40%")],
        ("c2101", 3) => &[("额外伤害", "满专注时目标伤口 60%")],
        ("c2165", 1) => &[("额外伤害", "魄力时目标伤口 50%")],
        ("c2165", 3) => &[("额外伤害", "魄力时目标伤口 100%")],
        ("c3073", 3) => &[("额外伤害", "目标睡眠时 20% 目标最大生命值")],
        ("c3135", 1 | 3) => &[("固定伤害", "500（S2 每次反击 +1500，最多 5 层）")],
        ("c3157", 1) => &[("固定伤害", "目标每带 1 弱化 1000")],
        ("c3157", 3) => &[("固定伤害", "目标每带 1 弱化 1500")],
        ("c4073", 3) => &[("额外伤害", "目标睡眠时 30% 目标最大生命值")],
        ("c5070", 1) => &[("额外伤害", "90% 自身防御")],
        ("c5112", 1) => &[("固定伤害", "1000")],
        ("c5112", 3) => &[("固定伤害", "3000")],
        _ => &[],
    }
}

fn push_multiplier_line<'a>(
    lines: iced::widget::Column<'a, Message>,
    label: &str,
    value: &str,
) -> iced::widget::Column<'a, Message> {
    lines.push(
        row![
            text(format!("{label}："))
                .size(13)
                .color(epic::MUTED)
                .width(Length::Shrink),
            text(value.to_owned()).size(13).width(Length::Fill)
        ]
        .spacing(4),
    )
}

fn multipliers(
    hero: &Hero,
    slot: u8,
    skill: &'static Skill,
    equipped: Option<gear::skills::Exclusive>,
) -> Element<'static, Message> {
    let option = equipped.map_or(0, |(_, n, _)| n);
    let mut groups = column![].spacing(7).width(Length::Fill);
    for (index, group) in skill.multipliers.iter().enumerate() {
        // 百里部分倍率表同时列出原版和专属版，只显示当前生效的一组。
        let visible = match (hero.id.as_str(), slot) {
            ("c2073", 2) => index == usize::from(option == 1),
            ("c1103", 2) => index == usize::from(option == 2),
            ("c1142", 2) => index == usize::from(option == 3),
            ("c5149", 1 | 2) if group.title.starts_with("深渊呼唤") => {
                group.title.contains("专属装备") == (option == 1)
            }
            ("c2038", 3) | ("c1162", 2) => index == 0,
            _ => true,
        };
        if !visible {
            continue;
        }
        let mut lines = column![].spacing(3);
        let title = if group.title.is_empty() {
            "技能倍率"
        } else {
            &group.title
        };
        if index == 0 || !group.title.is_empty() {
            let heading = text(title).size(13).color(AMBER).font(title_font());
            lines = lines.push(heading);
        }
        for line in &group.rows {
            match (hero.id.as_str(), slot) {
                ("c2128", 3) if option != 1 && line.starts_with("防御穿透：") => continue,
                ("c1179", 1)
                    if line.starts_with("激爆：") && line.contains("50.0%") != (option == 1) =>
                {
                    continue;
                }
                ("c1009", 1) if option != 2 && line.starts_with("生命恢复：") => continue,
                _ => {}
            }
            let (label, value) = format_multiplier_row(&hero.id, slot, line);
            if let Some(label) = label {
                lines = push_multiplier_line(lines, &label, &value);
            } else {
                lines = lines.push(text(value).size(13));
            }
        }
        for &(label, value) in extra_damage_rows(&hero.id, slot, option, index, title) {
            lines = push_multiplier_line(lines, label, value);
        }
        let condition = match (hero.id.as_str(), slot, option) {
            ("c2038", 3, 1) => Some(("防御穿透", "30%，晕眩或睡眠时 100%")),
            ("c2038", 3, _) => Some(("防御穿透", "30%，晕眩时 100%")),
            ("c1109", 3, 2) => Some(("斗志已满", "防御穿透 60%")),
            ("c1109", 3, _) => Some(("斗志已满", "防御穿透 50%")),
            _ => None,
        };
        if let Some((label, value)) = condition {
            lines = push_multiplier_line(lines, label, value);
        }
        groups = groups.push(lines);
    }
    groups.into()
}

fn resource_color(skill: &Skill) -> iced::Color {
    match skill.point_type.as_str() {
        "bp" => epic::RED,
        "cp" => INNATE,
        _ => epic::BLUE,
    }
}

// 括号里的资源增减文字按资源颜色渲染，例如（消耗专注力5点）、（获得灵魂1点）。
fn resource_note_color(body: &str) -> Option<iced::Color> {
    // 必须以动词开头：倍率公式里的「(20%+0.5%×消耗斗志)」不是资源注释，保持原色。
    if !["消耗", "获得", "回复", "恢复"]
        .iter()
        .any(|verb| body.starts_with(verb))
    {
        return None;
    }
    [
        ("专注", INNATE),
        ("斗志", epic::RED),
        ("灵魂", epic::BLUE),
        ("魔力", epic::BLUE),
    ]
    .into_iter()
    .find(|(name, _)| body.contains(name))
    .map(|(_, color)| color)
}

// 返回（左括号、括号内文字、右括号）的字节长度，括号本身保持正文颜色。
fn resource_note(source: &str) -> Option<(usize, usize, usize, iced::Color)> {
    let (open, close) = if source.starts_with('（') {
        ('（', '）')
    } else if source.starts_with('(') {
        ('(', ')')
    } else {
        return None;
    };
    let inner = &source[open.len_utf8()..];
    let end = inner.find(close)?;
    let color = resource_note_color(&inner[..end])?;
    Some((open.len_utf8(), end, close.len_utf8(), color))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn hint<'a>(
    content: impl Into<Element<'a, Message>>,
    hero: &Hero,
    slot: u8,
    formula: Option<gear::battle::Formula<'_>>,
    alternate: Option<bool>,
    applied: [u8; 3],
    equipped: Option<gear::skills::Exclusive>,
    preview_stats: Option<gear::Stats>,
) -> Element<'a, Message> {
    let delay = HINT_DELAY * 3 / 2;
    let selected = match alternate {
        Some(alt) => gear::skills::preview(hero, slot, alt),
        None => gear::skills::get(hero, slot),
    };
    let Some(skill) = selected else {
        return delayed_hint_with(
            content,
            hint_body(
                gear::battle::caption(hero, slot).0,
                &gear::battle::tooltip(hero, slot),
            ),
            delay,
            alternate.is_some(),
        );
    };
    let body = if skill.multipliers.is_empty() {
        colored_text(&skill.description, &terms(hero, skill), epic::TEXT, 13)
    } else {
        multipliers(hero, slot, skill, equipped)
    };
    let form = gear::battle::form(hero, slot);
    let mut heading = text(&skill.name).size(13).font(title_font());
    if alternate == Some(true) && form.is_some() {
        heading = heading.color(iced::Color::WHITE);
    }
    let mut tip = column![heading].spacing(5).width(310);
    if let Some(alt) = alternate
        && let Some((form, _)) = form
    {
        let next = match (hero.id.as_str(), alt) {
            ("c2185", true) => "里安娜",
            (_, true) => "常态",
            _ => form,
        };
        tip = tip.push(
            row![text("选中后再点一次切换至").size(12).color(epic::MUTED)]
                .extend(form_effect_icon(next).map(Into::into))
                .push(
                    text(next)
                        .size(12)
                        .font(title_font())
                        .color(iced::Color::WHITE),
                )
                .spacing(4)
                .align_y(Center),
        );
        let effect = match (hero.id.as_str(), alt) {
            ("c2181", true) => {
                Some("斗神使自身所有能力值翻倍，决斗圣域内所有英雄不应用强化效果和弱化效果")
            }
            ("c2188", true) => Some("暴击率 100% · 暴击伤害 350%"),
            ("c2185", true) => Some("暴击伤害提高自身速度的 30%"),
            ("c1067", _) => Some(skill.description.as_str()),
            _ => None,
        };
        if let Some(effect) = effect {
            tip = tip.push(text(effect).size(12).color(epic::BLUE));
        }
    }
    if hero.id == "c1189" && slot == 3 {
        tip = tip.push(
            row![]
                .extend(artwork("effect/stic_acc_up", 17).map(Into::into))
                .push(text("攻击前获得效果命中提升").size(12).color(epic::BLUE))
                .align_y(Center)
                .spacing(4),
        );
    }
    if hero.id == "c2188" && slot == 2 && alternate.is_none() && !skill.burn.is_empty() {
        tip = tip.push(burn_text(skill, 12));
    }
    let note = match (hero.id.as_str(), slot) {
        ("c1179", 1) => Some("仅计算直接伤害，不含烧伤激爆"),
        ("c1189", 1) => Some("灵魂燃烧改为全体攻击 · 仅显示单个目标的直接伤害"),
        ("c1189", 3) => Some("全体攻击 · 不触发暴击或强击"),
        ("c1066", 1) if !formula.is_some_and(|f| f.burned()) => Some("按 20% / 60% / 20% 加权"),
        ("c1113" | "c3093", 1) | ("c3093", 2) => Some("两种攻击各占 50%"),
        ("c2111", 1) => Some("按自身回合妄想概率计入追加攻击"),
        ("c2148", 1) if !formula.is_some_and(|f| f.burned()) => Some("自身回合计入 40% 追加攻击"),
        ("c1004", 2) => Some("专注达到 2 点 · 连发射击（替换 S1）"),
        ("c1106", 2) => Some("受到非暴击攻击时反伤"),
        ("c1038", 2) => Some("目标生命低于 30% 时触发蚕食"),
        ("c2148", 1) => Some("灵魂燃烧必定追加扭曲一击"),
        ("c5149", 2) => Some("征兆达到 3 层后触发深渊呼唤"),
        ("c1094", 3) => Some("必定被回避，仅计算回避伤害"),
        (id, slot) if gear::battle::ignores_damage_reduction(id, slot) => {
            Some("对英雄无视伤害降低与伤害分配")
        }
        _ => None,
    };
    if let Some(note) = note {
        tip = tip.push(text(note).size(12).color(epic::MUTED));
    }
    if let Some(f) = formula {
        if f.triggered() {
            tip = tip.push(text("单次触发伤害").size(12).color(epic::MUTED));
        }
        if applied != [0; 3] {
            let orange = iced::Color::from_rgb8(255, 126, 78);
            let mut sets = row![text("套装已计入").size(12).color(orange)]
                .spacing(4)
                .align_y(Center);
            for (index, count) in [17usize, 13, 11].into_iter().zip(applied) {
                if count == 0 {
                    continue;
                }
                let name = SETS[index].1;
                let label = if count > 1 {
                    format!("{name}×{count}")
                } else {
                    name.to_owned()
                };
                sets = sets
                    .push(super::icon(20 + index, 17))
                    .push(text(label).size(12).color(orange));
            }
            tip = tip.push(sets);
        }
        let before_hit: Vec<usize> = match preview_stats {
            Some(stats) => f.before_hit_effects_for(stats),
            None => f.before_hit_effects().collect(),
        };
        if !before_hit.is_empty() {
            let mut buffs = row![text("出手前已计入").size(12).color(epic::BLUE)].spacing(6);
            for index in before_hit {
                let (_, key) = range::effect_info(index);
                let name = range::effect_full_name(index);
                buffs = buffs.push(
                    row![]
                        .extend(artwork(key, 16).map(Into::into))
                        .push(text(name).size(12).color(epic::BLUE))
                        .spacing(3)
                        .align_y(Center),
                );
            }
            tip = tip.push(buffs.wrap().vertical_spacing(3));
        }
    }
    if let Some((_, index, note)) = gear::skills::active_note(hero, slot, equipped) {
        let extra = gear::skills::exclusive_effects(note);
        let display = clean_exclusive_note(&skill.name, note);
        tip = tip
            .push(text(format!("专属 {index}")).size(13).color(epic::GOLD))
            .push(colored_text(
                display,
                &note_terms(hero, skill, &extra),
                epic::GOLD,
                13,
            ));
    }
    delayed_hint_with(content, tip.push(body), delay, alternate.is_some())
}

pub(super) fn burn_text(skill: &'static Skill, size: u32) -> iced::widget::Text<'static> {
    text(&skill.burn).size(size).color(epic::BLUE)
}

pub(super) fn effect_icon(effect: &Effect) -> Option<Element<'static, Message>> {
    if effect.icon.is_empty() {
        return form_effect_icon(effect.short_name()).map(Into::into);
    }
    artwork(&format!("effect/{}", effect.icon), 18).map(Into::into)
}

fn effect_card(effect: &'static Effect) -> Element<'static, Message> {
    let neutral = !matches!(effect.kind.as_str(), "buff" | "debuff");
    let tint = match effect.kind.as_str() {
        "buff" => epic::BLUE,
        "debuff" => epic::RED,
        _ => iced::Color::from_rgb8(0xe3, 0xca, 0xb5),
    };
    let heading = row![]
        .extend(effect_icon(effect))
        .push(text(&effect.name).font(title_font()).size(13).color(tint))
        .spacing(5)
        .align_y(Center);
    container(
        column![
            heading,
            text(&effect.description).size(12).color(epic::MUTED)
        ]
        .spacing(3),
    )
    .padding([6, 8])
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(
            if neutral {
                iced::Color::from_rgb8(0x49, 0x39, 0x28)
            } else {
                tint.scale_alpha(0.095)
            }
            .into(),
        ),
        border: iced::border::rounded(6),
        ..Default::default()
    })
    .into()
}

const MECHANIC: iced::Color = iced::Color::from_rgb8(255, 136, 77);
const INNATE: iced::Color = iced::Color::from_rgb8(255, 197, 57);
const UPGRADED: iced::Color = epic::GOLD;

// 固有效果可能只在另一个技能的词条中解释，例如诺托斯 S3 定义的斗神。
fn terms(hero: &Hero, skill: &'static Skill) -> Vec<(&'static str, iced::Color)> {
    note_terms(hero, skill, &[])
}

fn note_terms(
    hero: &Hero,
    skill: &'static Skill,
    extra: &[&'static Effect],
) -> Vec<(&'static str, iced::Color)> {
    let mut terms = vec![
        ("防御力穿透", MECHANIC),
        ("穿透", MECHANIC),
        ("强化效果", epic::BLUE),
        ("弱化效果", epic::RED),
    ];
    if gear::battle::form(hero, 1).is_some()
        && let Some((name, _)) = skill
            .description
            .strip_prefix('（')
            .and_then(|s| s.split_once('）'))
        && !name.is_empty()
    {
        terms.push((name, iced::Color::WHITE));
    }
    for effect in (1..=3)
        .filter_map(|n| gear::skills::get(hero, n))
        .flat_map(|s| &s.effects)
        .chain(extra.iter().copied())
    {
        let innate = effect.name.contains("（固有效果）");
        let name = effect.short_name();
        if name.is_empty()
            || (!innate
                && !extra.iter().any(|e| e.name == effect.name)
                && !skill.effects.iter().any(|e| e.name == effect.name))
        {
            continue;
        }
        let color = match effect.kind.as_str() {
            _ if innate => INNATE,
            "buff" => epic::BLUE,
            "debuff" => epic::RED,
            _ => MECHANIC,
        };
        if effect.name != name {
            terms.push((effect.name.as_str(), color));
        }
        terms.push((name, color));
    }
    terms.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    terms
}

// 仅匹配图鉴的强化前(强化后)写法，保留固定倍率、回合数和一般括号的原色。
fn upgraded_len(s: &str) -> Option<usize> {
    let digits = |c: char| c.is_ascii_digit() || c == '.';
    let rest = s.trim_start_matches(digits);
    if rest.len() == s.len() {
        return None;
    }
    let value = rest.strip_prefix('(')?;
    let rest = value.trim_start_matches(digits);
    if rest.len() == value.len() {
        return None;
    }
    let rest = rest.strip_prefix(')')?;
    Some(s.len() - rest.len() + usize::from(rest.starts_with('%')))
}

fn fragments<'a>(
    mut source: &'a str,
    terms: &[(&str, iced::Color)],
    base: iced::Color,
) -> Vec<(&'a str, iced::Color)> {
    let mut parts = Vec::new();
    let mut offset = 0;
    while offset < source.len() {
        let tail = &source[offset..];
        if let Some((open, inner, close, color)) = resource_note(tail) {
            if offset > 0 {
                parts.push((&source[..offset], base));
            }
            parts.push((&tail[..open], base));
            parts.push((&tail[open..open + inner], color));
            parts.push((&tail[open + inner..open + inner + close], base));
            source = &tail[open + inner + close..];
            offset = 0;
            continue;
        }
        let token = upgraded_len(tail).map(|n| (n, UPGRADED)).or_else(|| {
            terms
                .iter()
                .find(|(term, _)| tail.starts_with(term))
                .map(|(term, color)| {
                    // 有些词条只给出简称，正文额外带有状态限定。
                    let suffix = "（无法解除）";
                    let extra = if tail[term.len()..].starts_with(suffix) {
                        suffix.len()
                    } else {
                        0
                    };
                    (term.len() + extra, *color)
                })
        });
        if let Some((len, color)) = token {
            if offset > 0 {
                parts.push((&source[..offset], base));
            }
            parts.push((&tail[..len], color));
            source = &tail[len..];
            offset = 0;
        } else {
            offset += tail.chars().next().unwrap().len_utf8();
        }
    }
    if !source.is_empty() {
        parts.push((source, base));
    }
    parts
}

fn colored_text(
    source: &'static str,
    terms: &[(&str, iced::Color)],
    base: iced::Color,
    size: u32,
) -> Element<'static, Message> {
    use iced::widget::{rich_text, span};
    // 全角括号字形自带左右留白，界面里看起来像多了空格，显示时改用半角。
    let compact = |text: &str| text.replace('（', "(").replace('）', ")");
    let spans = fragments(source, terms, base)
        .into_iter()
        .map(|(s, color)| span::<(), _>(compact(s)).color(color))
        .collect::<Vec<_>>();
    rich_text(spans).size(size).into()
}

pub(super) fn clean_exclusive_note<'a>(skill_name: &str, note: &'a str) -> &'a str {
    let trimmed = note.trim();
    if skill_name.is_empty() {
        return trimmed;
    }
    for prefix in [
        format!("使用{skill_name}时，"),
        format!("使用{skill_name}后，"),
        format!("{skill_name}的"),
    ] {
        if let Some(rest) = trimmed.strip_prefix(&prefix) {
            return rest.trim_start();
        }
    }
    for (prefix, keep) in [
        (format!("使用{skill_name}消灭敌人时，"), "消灭敌人时，"),
        (format!("用{skill_name}消灭敌人时，"), "消灭敌人时，"),
        (format!("使用{skill_name}消灭敌人时"), "消灭敌人时"),
        (format!("用{skill_name}消灭敌人时"), "消灭敌人时"),
    ] {
        if trimmed.starts_with(&prefix) {
            return &trimmed[prefix.len() - keep.len()..];
        }
    }
    if let Some(rest) = trimmed.strip_prefix(skill_name)
        && [
            "冷却", "伤害", "恢复", "效果", "速攻", "防护", "防御", "攻击", "速度", "命中", "暴击",
            "所有",
        ]
        .iter()
        .any(|word| rest.starts_with(word))
    {
        return rest.trim_start();
    }
    trimmed
}

fn detail_note_block<'a>(
    title: impl Into<String>,
    note: &'static str,
    hero: &Hero,
    skill: &'static Skill,
    extra: &[&'static Effect],
) -> Vec<Element<'a, Message>> {
    vec![
        text(title.into())
            .size(13)
            .color(epic::GOLD)
            .font(title_font())
            .into(),
        colored_text(note, &note_terms(hero, skill, extra), epic::TEXT, 13),
    ]
}

pub(super) fn detail(
    hero: &Hero,
    slot: u8,
    equipped: Option<gear::skills::Exclusive>,
) -> Element<'static, Message> {
    let Some(skill) = gear::skills::get(hero, slot) else {
        return column![
            icon(hero, slot, 44),
            text(gear::battle::caption(hero, slot).0)
                .font(title_font())
                .size(15),
            text(gear::battle::tooltip(hero, slot)).size(13)
        ]
        .spacing(8)
        .width(Length::Fill)
        .into();
    };
    let mut meta = row![].spacing(8);
    let bonus = skill
        .enhancements
        .iter()
        .filter_map(|line| Skill::soul_bonus(line))
        .sum::<u8>();
    if bonus > 0 {
        meta = meta.push(
            text(format!("灵魂 +{}({})", skill.souls, skill.souls + bonus))
                .size(12)
                .color(epic::BLUE),
        );
    } else if skill.souls != 0 {
        meta = meta.push(
            text(format!("灵魂 +{}", skill.souls))
                .size(12)
                .color(epic::BLUE),
        );
    }
    if let Some(resource) = skill.resources() {
        meta = meta.push(text(resource).size(12).color(resource_color(skill)));
    }
    let mut heading = column![text(&skill.name).size(15).font(title_font())].spacing(4);
    if skill.souls > 0 || bonus > 0 || skill.point_cost > 0 || skill.point_gain > 0 {
        heading = heading.push(meta);
    }
    if !skill.cooldown.is_empty() {
        heading = heading.push(colored_text(&skill.cooldown, &[], epic::MUTED, 12));
    }
    let mut body = column![
        row![icon(hero, slot, 44), heading]
            .align_y(Center)
            .spacing(9),
        colored_text(&skill.description, &terms(hero, skill), epic::TEXT, 13)
    ]
    .spacing(8)
    .width(Length::Fill);
    let mut effects: Vec<_> = skill.effects.iter().collect();
    if let Some((_, index, note)) = gear::skills::active_note(hero, slot, equipped) {
        let extra = gear::skills::exclusive_effects(note);
        let display = clean_exclusive_note(&skill.name, note);
        body = body.extend(detail_note_block(
            format!("已佩戴 · 专属 {index}"),
            display,
            hero,
            skill,
            &extra,
        ));
        for effect in extra {
            if !effects.iter().any(|e| e.name == effect.name) {
                effects.push(effect);
            }
        }
    }
    if let Some(note) = gear::specialty::skill_note(&hero.id, slot) {
        let extra = gear::specialty::skill_effects(&hero.id, slot);
        body = body.extend(detail_note_block("转职树", note, hero, skill, &extra));
        for effect in extra {
            if !effects.iter().any(|e| e.name == effect.name) {
                effects.push(effect);
            }
        }
    }
    if !skill.burn.is_empty() {
        body = body.push(
            row![soul_icon(), burn_text(skill, 13).width(Length::Fill)]
                .spacing(4)
                .align_y(Center),
        );
    }
    for effect in effects {
        body = body.push(effect_card(effect));
    }
    if !skill.enhancements.is_empty() {
        body = body.push(
            column![text("技能强化").size(13).color(AMBER).font(title_font())]
                .extend(
                    skill
                        .enhancements
                        .iter()
                        .map(|line| text(line).size(13).color(epic::MUTED).into()),
                )
                .spacing(3),
        );
    }
    body.push(multipliers(hero, slot, skill, equipped)).into()
}

#[test]
fn description_colors_preserve_text_and_longest_terms() {
    let db = Catalog::embedded().unwrap();
    for (id, name) in [
        ("c2181", "诺托斯"),
        ("c2188", "赛姬"),
        ("c1067", "塔玛林尔"),
        ("c2185", "里安娜"),
    ] {
        let hero = &db.heroes[id];
        for slot in [1, 2] {
            let skill = gear::skills::get(hero, slot).unwrap();
            let parts = fragments(&skill.description, &terms(hero, skill), epic::TEXT);
            assert_eq!(parts[0], ("（", epic::TEXT));
            assert_eq!(parts[1], (name, iced::Color::WHITE));
            assert_eq!(parts[2].1, epic::TEXT);
        }
    }
    let silk = &db.heroes["c1004"];
    let arrow = gear::skills::get(silk, 3).unwrap();
    let parts = fragments(&arrow.description, &terms(silk, arrow), epic::TEXT);
    assert!(parts.contains(&("速度降低", epic::RED)));
    assert!(parts.contains(&("速度提升", epic::BLUE)));
    let notos = &db.heroes["c2181"];
    let skill = gear::skills::get(notos, 2).unwrap();
    let pieces = fragments(
        "（斗神）造成50%的防御力穿透，有50(65)%的几率",
        &terms(notos, skill),
        epic::TEXT,
    );
    assert!(pieces.contains(&("斗神", INNATE)));
    assert!(pieces.contains(&("防御力穿透", MECHANIC)));
    assert!(pieces.contains(&("50(65)%", UPGRADED)));
    assert!(!pieces.contains(&("50%", UPGRADED)));
    assert_eq!(upgraded_len("250(350)。"), Some(8));
    assert_eq!(upgraded_len("4(3)回合"), Some(4));
    // 括号内的资源增减按资源着色，括号本身保持正文颜色。
    assert_eq!(
        fragments(
            "龙星扩散爆（消耗专注力5点）：用压倒性的魔力",
            &[],
            epic::TEXT
        ),
        [
            ("龙星扩散爆", epic::TEXT),
            ("（", epic::TEXT),
            ("消耗专注力5点", INNATE),
            ("）", epic::TEXT),
            ("：用压倒性的魔力", epic::TEXT),
        ]
    );
    assert_eq!(
        fragments("断罪之光（获得灵魂5点）：攻击", &[], epic::TEXT),
        [
            ("断罪之光", epic::TEXT),
            ("（", epic::TEXT),
            ("获得灵魂5点", epic::BLUE),
            ("）", epic::TEXT),
            ("：攻击", epic::TEXT),
        ]
    );
    assert_eq!(
        fragments("万能感知（消耗斗志100点）", &[], epic::TEXT),
        [
            ("万能感知", epic::TEXT),
            ("（", epic::TEXT),
            ("消耗斗志100点", epic::RED),
            ("）", epic::TEXT),
        ]
    );
    // 公式括号、回合数括号和状态括号都不是资源注释，保持原色。
    assert_eq!(
        fragments("额外伤害：(20%+0.5%×消耗斗志)", &[], epic::TEXT),
        [("额外伤害：(20%+0.5%×消耗斗志)", epic::TEXT)]
    );
    assert_eq!(
        fragments("（斗神）造成50(65)%几率", &[("斗神", INNATE)], epic::TEXT),
        [
            ("（", epic::TEXT),
            ("斗神", INNATE),
            ("）造成", epic::TEXT),
            ("50(65)%", UPGRADED),
            ("几率", epic::TEXT),
        ]
    );
    for hero in db.heroes.values() {
        for skill in (1..=3).filter_map(|n| gear::skills::get(hero, n)) {
            assert!(
                !skill.description.contains("追加回合") && !skill.cooldown.contains("追加回合"),
                "{} {} 残留追加回合",
                hero.id,
                skill.name
            );
            let parts = fragments(&skill.description, &terms(hero, skill), epic::TEXT);
            assert_eq!(
                parts.iter().map(|p| p.0).collect::<String>(),
                skill.description
            );
        }
    }
    let ravi = &db.heroes["c5019"];
    for slot in [2, 3] {
        let skill = gear::skills::get(ravi, slot).unwrap();
        assert!(
            skill.effects.iter().any(|e| {
                e.name == "额外回合"
                    && e.kind == "common"
                    && e.description == "令目标可以再行动一次。"
            }),
            "c5019 S{slot} 缺少额外回合词条卡"
        );
        assert!(
            fragments(&skill.description, &terms(ravi, skill), epic::TEXT)
                .contains(&("额外回合", MECHANIC)),
            "c5019 S{slot} 额外回合未高亮"
        );
    }
}

#[test]
fn equipped_notes_resources_and_enhanced_souls() {
    let db = Catalog::embedded().unwrap();
    let hero = &db.heroes["c5089"];
    let skill = gear::skills::get(hero, 2).unwrap();
    let note = &skill.exclusive[&3];
    let extra = gear::skills::exclusive_effects(note);
    assert_eq!(extra.len(), 1);
    assert_eq!(extra[0].name, "反击");
    assert!(effect_icon(extra[0]).is_some());
    assert!(
        fragments(note, &note_terms(hero, skill, &extra), epic::TEXT)
            .contains(&("反击", epic::BLUE))
    );
    assert!(gear::skills::exclusive_effects("不会触发敌人的反击").is_empty());
    for (id, name) in [("c1191", "热情"), ("c7016", "决意")] {
        let skill = gear::skills::get(&db.heroes[id], 2).unwrap();
        let effect = skill
            .effects
            .iter()
            .find(|e| e.name.starts_with(name))
            .unwrap();
        assert!(effect_icon(effect).is_some());
    }
    for (id, cost, color) in [
        ("c2188", "魔力 -60", epic::BLUE),
        ("c1030", "专注 -5", INNATE),
        ("c1009", "斗志 -100", epic::RED),
    ] {
        assert!((1..=3).any(|slot| {
            let s = gear::skills::get(&db.heroes[id], slot).unwrap();
            s.resources().as_deref() == Some(cost) && resource_color(s) == color
        }));
    }
    let power = gear::skills::exclusive_effects("获得魔神之力（无法解除）效果");
    assert!(effect_icon(power[0]).is_some());
    let label = "魔神之力（无法解除）";
    assert_eq!(
        fragments(label, &note_terms(hero, skill, &power), epic::TEXT),
        [(label, epic::BLUE)]
    );
    assert_eq!(
        fragments("反击（无法解除）效果", &[("反击", epic::BLUE)], epic::TEXT),
        [("反击（无法解除）", epic::BLUE), ("效果", epic::TEXT)]
    );
    let light = gear::skills::get(&db.heroes["c2188"], 1).unwrap();
    assert_eq!(light.souls, 1);
    assert_eq!(Skill::soul_bonus(&light.enhancements[3]), Some(1));

    // 专属描述前缀去重：移除本技能重复主语，保留衍生技能与条件语义。
    assert_eq!(
        clean_exclusive_note(
            "钢铁烙印",
            "使用钢铁烙印时，在2回合内对全体敌人造成速度降低。"
        ),
        "在2回合内对全体敌人造成速度降低。"
    );
    assert_eq!(
        clean_exclusive_note("审判", "审判的防御力降低发生率提升10%。"),
        "防御力降低发生率提升10%。"
    );
    assert_eq!(
        clean_exclusive_note("胜利女神", "胜利女神冷却时间减少1回合。"),
        "冷却时间减少1回合。"
    );
    assert_eq!(
        clean_exclusive_note("满月镰刀", "使用满月镰刀后，自身速攻值提升15%。"),
        "自身速攻值提升15%。"
    );
    assert_eq!(
        clean_exclusive_note("拉格纳之矛", "用拉格纳之矛消灭敌人时获得额外回合。"),
        "消灭敌人时获得额外回合。"
    );
    assert_eq!(
        clean_exclusive_note(
            "连击",
            "使用回转乱舞时，有35%的几率在2回合内对目标造成速度降低。"
        ),
        "使用回转乱舞时，有35%的几率在2回合内对目标造成速度降低。"
    );

    // 额外/固定伤害悬停倍率文本统一格式且含提升条件（默认 70% 穿透不再赘述）。
    assert_eq!(
        format_multiplier_row(
            "c5002",
            3,
            "额外伤害：(20%+0.5%×消耗斗志) 自身 最大生命值，最高70%\n(70%穿透)"
        ),
        (
            Some("额外伤害".into()),
            "20% 自身最大生命值（每点斗志 +0.5%，最高 70%）".into()
        )
    );
    assert_eq!(
        format_multiplier_row("c5069", 1, "固定额外伤害：1000+300x80，最高25000"),
        (
            Some("固定伤害".into()),
            "1000（每点灵魂 +300，最高 25000）".into()
        )
    );
    assert_eq!(
        format_multiplier_row("c1156", 1, "额外伤害：7.0% 自身 最大生命值\n(70%穿透)"),
        (Some("额外伤害".into()), "7.0% 自身 最大生命值".into())
    );
    assert_eq!(
        extra_damage_rows("c1060", 3, 0, 0, "技能倍率"),
        &[("固定伤害", "5000（不屈时 15000）")]
    );
    assert_eq!(
        extra_damage_rows("c1139", 3, 0, 0, "技能倍率"),
        &[("固定伤害", "暴击时 5000（每次使用 +5000，最高 20000）")]
    );
    assert_eq!(
        extra_damage_rows("c1162", 2, 2, 0, "技能倍率"),
        &[("额外伤害", "20% 自身与前排最大生命值")]
    );
    assert!(extra_damage_rows("c5050", 2, 0, 0, "技能倍率").is_empty());
    assert_eq!(
        extra_damage_rows("c5050", 2, 0, 1, "洗牌倍率"),
        &[("额外伤害", "目标挑衅/指定挑衅时按目标最大生命值")]
    );

    // 全图鉴校验：比例类统一为「额外伤害」，固定数值类统一为「固定伤害」，且不残留「固定额外伤害」或默认「70% 穿透」。
    let catalog = gear::Catalog::embedded().unwrap();
    let psyche_s1 = gear::skills::preview(&catalog.heroes["c2188"], 1, false).unwrap();
    assert!(
        psyche_s1.multipliers[0]
            .rows
            .iter()
            .any(|r| r == "额外伤害：150% 自身防御力"),
        "c2188 S1 should use 额外伤害: {:?}",
        psyche_s1.multipliers[0].rows
    );
    for hero in catalog.heroes.values() {
        for slot in 1..=3u8 {
            let tip = gear::battle::tooltip(hero, slot);
            assert!(
                !tip.contains("，追加 ") && !tip.contains("固定额外伤害"),
                "{} S{slot} tooltip 残留旧文案: {tip}",
                hero.id
            );
            for part in tip.split(['\n', '，']) {
                if part.contains("额外伤害 ") {
                    assert!(
                        !part.contains("穿透 70%"),
                        "{} S{slot} tooltip 残留默认 70% 穿透: {part}",
                        hero.id
                    );
                }
            }
            for alt in [false, true] {
                let Some(skill) = gear::skills::preview(hero, slot, alt) else {
                    continue;
                };
                assert!(
                    !skill.burn.contains("持续回合数\n增加"),
                    "{} S{slot} burn 存在断句换行: {:?}",
                    hero.id,
                    skill.burn
                );
                for (index, group) in skill.multipliers.iter().enumerate() {
                    for line in &group.rows {
                        let (label, value) = format_multiplier_row(&hero.id, slot, line);
                        if let Some(label) = label.as_deref() {
                            assert_ne!(label, "固定额外伤害", "{} S{slot} alt={alt}", hero.id);
                            if label == "固定伤害" {
                                assert!(
                                    !value.contains('%')
                                        && !value.contains("攻击")
                                        && !value.contains("防御")
                                        && !value.contains("生命"),
                                    "{} S{slot} alt={alt} 误标为固定伤害: {value}",
                                    hero.id
                                );
                            }
                            if label == "额外伤害" {
                                assert!(
                                    !value.contains("70% 穿透") && !value.contains("70%穿透"),
                                    "{} S{slot} alt={alt} 残留默认 70% 穿透: {value}",
                                    hero.id
                                );
                                assert!(
                                    value.contains('%')
                                        || value.contains("攻击")
                                        || value.contains("防御")
                                        || value.contains("生命")
                                        || value.contains("伤口"),
                                    "{} S{slot} alt={alt} 误标为额外伤害: {value}",
                                    hero.id
                                );
                            }
                        }
                    }
                    for &(label, value) in extra_damage_rows(&hero.id, slot, 0, index, &group.title)
                    {
                        assert!(
                            matches!(label, "额外伤害" | "固定伤害"),
                            "{} S{slot} alt={alt} 非法标签: {label}",
                            hero.id
                        );
                        if label == "固定伤害" {
                            assert!(
                                !value.contains('%')
                                    && !value.contains("攻击")
                                    && !value.contains("防御")
                                    && !value.contains("生命"),
                                "{} S{slot} alt={alt} extra_damage_rows 误标为固定伤害: {value}",
                                hero.id
                            );
                        } else {
                            assert!(
                                !value.contains("70% 穿透") && !value.contains("70%穿透"),
                                "{} S{slot} alt={alt} extra_damage_rows 残留默认 70% 穿透: {value}",
                                hero.id
                            );
                            assert!(
                                value.contains('%')
                                    || value.contains("攻击")
                                    || value.contains("防御")
                                    || value.contains("生命")
                                    || value.contains("伤口"),
                                "{} S{slot} alt={alt} extra_damage_rows 误标为额外伤害: {value}",
                                hero.id
                            );
                        }
                    }
                }
            }
        }
    }
}
