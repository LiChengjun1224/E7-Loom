//! 伤害计算与搜索前检查。候选资格交给 Goal::piece_filter。
use super::*;
use gear::Stats;
use gear::battle::{self, Battle, EFFECT_COUNT};
use iced::widget::column;

// 索引与 Battle 位图保持一致。名称直接来自技能图鉴，属性克制不属于状态词条。
const EFFECT_ICONS: [&str; EFFECT_COUNT] = [
    "effect/stic_att_up",
    "effect/stic_att_up2",
    "effect/stic_att_dn",
    "effect/stic_haki",
    "effect/stic_def_up",
    "effect/stic_speed_up",
    "effect/stic_cridmg_up",
    "",
    "effect/stic_def_dn",
    "effect/stic_def_up",
    "effect/stic_target",
    "effect/stic_haki",
    "effect/stic_madness",
    "effect/stic_unleashed_aura",
    "effect/stic_overload_aura",
    "effect/stic_cri_up",
    "effect/stic_pen_up",
    "effect/stic_increase_hit",
    "effect/stic_blind",
    "effect/stic_protect",
    "effect/stic_crires_up",
    "effect/stic_penres_up",
    "effect/stic_dodge_up",
    "effect/stic_provoke",
    "effect/stic_stun",
    "effect/stic_sleep",
    "effect/stic_hide",
    "effect/stic_att_inc",
    "effect/stic_pen_up2",
];

fn battle_effect(index: usize) -> Option<&'static gear::skills::Effect> {
    gear::skills::effect_by_icon(EFFECT_ICONS[index].strip_prefix("effect/")?)
}

pub(super) fn effect_full_name(index: usize) -> &'static str {
    battle_effect(index).map_or_else(|| effect_info(index).0, |e| e.name.as_str())
}

pub(super) fn effect_info(index: usize) -> (&'static str, &'static str) {
    let name = if index == 7 {
        "属性克制"
    } else {
        battle_effect(index).map_or("未知效果", |effect| effect.short_name())
    };
    (name, EFFECT_ICONS[index])
}

pub(super) fn effect_allowed(hero: &Hero, alternate: bool, index: usize) -> bool {
    if hero.id == "c2128" {
        return index == 7 || battle::TARGET_EFFECTS.contains(&index);
    }
    if hero.id == "c2181" && alternate {
        // 决斗圣域不应用强化与弱化，只保留属性克制。
        return index == 7;
    }
    true
}

pub(super) fn effect_style(
    selected: bool,
    disabled: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style + Copy {
    move |theme, status| {
        let mut style = popup_item_style(false)(theme, status);
        if disabled {
            style.border.color = epic::RED;
            style.border.width = 1.;
            style.text_color = epic::SUBTLE;
        } else if selected {
            style.border.color = epic::GOLD;
            style.border.width = 1.;
            style.text_color = epic::GOLD;
        }
        style
    }
}

#[derive(Debug, Clone)]
pub enum Edit {
    Show(bool),
    ExpandEffects(bool),
    ClearEffects(bool),
    SelectValue(usize),
    ResetValues,
    Inspect(u8),
    SwitchForm { passive_s2: bool },
    PoisonMist(String),
    AllyAttack(String),
    LostHp(String),
    SelfLostHp(String),
    SelfCurrentHp(String),
    TargetDebuffs(String),
    TargetCount(u8),
    Focus(u8),
    Injury(String),
    Stacks(u8),
    TargetStat(String),
    TargetHp(String),
    AlternateAttack,
    SecondaryTarget,
    TargetShield,
    TargetLowHp,
    TargetElement,
    Taunted,
    FullSpirit,
    SelfState,
    TargetState,
    Stunned,
    Sleeping,
    FirstBurn,
    AllyHealth(String),
    Defense(String),
    Objective(u8),
    Toggle(usize),
    Hit(u8),
    Reduction(String),
    Resist(String),
    Burn,
    ResetFight,
}
#[derive(Default)]
pub(super) struct Range {
    pub(super) open: bool,
    inspected: u8,
    expanded: [bool; 2],
    selected_value: usize,
    poison_mist: String,
    ally_attack: String,
    ally_health: String,
    lost_hp: String,
    self_lost_hp: String,
    self_current_hp: String,
    target_debuffs: String,
    injury: String,
    target_stat: String,
    target_hp: String,
    defense: String,
    objective: u8,
    fight: Battle,
    reduction: String,
    resist: String,
}
impl Range {
    pub(super) fn alternate(&self) -> bool {
        self.fight.alternate
    }

    pub(super) fn load(&mut self, goal: &Goal) {
        let percent = |n: u8| if n == 0 { String::new() } else { n.to_string() };
        self.fight = goal.battle;
        self.fight.flags &= 4095;
        self.fight.base = false;
        self.fight.poison_mist = self.fight.poison_mist.min(20);
        self.poison_mist = percent(self.fight.poison_mist);
        self.ally_health = if self.fight.ally_health > 0 {
            self.fight.ally_health.to_string()
        } else {
            String::new()
        };
        self.ally_attack = if self.fight.ally_attack > 0 {
            self.fight.ally_attack.to_string()
        } else {
            String::new()
        };
        self.lost_hp = self
            .fight
            .lost_hp
            .map(|n| n.to_string())
            .unwrap_or_default();
        self.self_lost_hp = self
            .fight
            .self_lost_hp
            .map(|n| n.to_string())
            .unwrap_or_default();
        self.self_current_hp = self
            .fight
            .self_lost_hp
            .map(|lost| 100u8.saturating_sub(lost.min(100)).to_string())
            .unwrap_or_default();
        self.target_debuffs = self
            .fight
            .target_debuffs
            .map(|n| n.to_string())
            .unwrap_or_default();
        self.injury = self.fight.injury.map(|n| n.to_string()).unwrap_or_default();
        self.target_stat = self
            .fight
            .target_stat
            .map(|n| n.to_string())
            .unwrap_or_default();
        self.target_hp = self
            .fight
            .target_hp
            .map(|n| n.to_string())
            .unwrap_or_default();
        self.reduction = percent(self.fight.reduction);
        self.resist = percent(self.fight.pen_resist);
        self.defense = goal
            .target_defense
            .map(|d| d.to_string())
            .unwrap_or_default();
        self.objective = goal.damage_skill.unwrap_or_default();
        self.inspected = goal.damage_skill.unwrap_or(1);
    }
    pub(super) fn objective(&self) -> Option<u8> {
        (1..=3).contains(&self.objective).then_some(self.objective)
    }

    pub(super) fn clear_objective(&mut self) {
        self.objective = 0;
    }

    pub(super) fn apply(&self, goal: &mut Goal) {
        goal.damage_skill = self.objective();
        goal.target_defense = self.defense.parse().ok();
        goal.battle = self.fight;
        if self.fight.template || goal.damage_skill.is_some() {
            goal.battle.template = true;
        }
    }
    pub(super) fn inspect_action(&self, hero: &Hero, slot: u8) -> Edit {
        if self.inspected.max(1) == slot && battle::form(hero, slot).is_some() {
            Edit::SwitchForm {
                passive_s2: matches!(hero.id.as_str(), "c2181" | "c2188"),
            }
        } else {
            Edit::Inspect(slot)
        }
    }
    pub(super) fn edit(&mut self, edit: Edit) -> bool {
        let valid = |v: &str, max: u16| {
            v.is_empty()
                || v.len() <= 3
                    && v.bytes().all(|b| b.is_ascii_digit())
                    && v.parse::<u16>().is_ok_and(|n| n <= max)
        };
        match edit {
            Edit::ExpandEffects(target) => {
                self.expanded[target as usize] ^= true;
                return false;
            }
            Edit::SelectValue(i) if i < 3 => {
                self.selected_value = i;
                return false;
            }
            Edit::ClearEffects(target) => {
                let ids: &[usize] = if target {
                    &battle::TARGET_EFFECTS
                } else {
                    &battle::SELF_EFFECTS
                };
                if !ids.iter().any(|&i| self.fight.has(i)) {
                    return false;
                }
                self.fight.clear_effects(ids);
            }
            Edit::ResetValues => {
                if self.defense.is_empty()
                    && self.reduction.is_empty()
                    && self.resist.is_empty()
                    && self.fight.reduction == 0
                    && self.fight.pen_resist == 0
                {
                    return false;
                }
                self.defense.clear();
                self.reduction.clear();
                self.resist.clear();
                self.fight.reduction = 0;
                self.fight.pen_resist = 0;
            }
            Edit::Show(open) => {
                self.open = open;
                return false;
            }
            Edit::Inspect(slot) if (1..=3).contains(&slot) => {
                self.inspected = slot;
                return false;
            }
            Edit::SwitchForm { passive_s2 } => {
                self.fight.alternate = !self.fight.alternate;
                self.fight.soulburn = false;
                // 切回常态后斗神、赛姬的 S2 为被动，不能继续作为排序目标。
                if !self.fight.alternate && self.objective == 2 && passive_s2 {
                    self.objective = 0;
                }
            }
            Edit::AllyAttack(v) if v.len() <= 5 && v.bytes().all(|v| v.is_ascii_digit()) => {
                self.fight.ally_attack = v.parse().unwrap_or_default();
                self.ally_attack = v;
            }
            Edit::PoisonMist(v) if valid(&v, 20) => {
                self.fight.poison_mist = v.parse().unwrap_or_default();
                self.poison_mist = v;
            }
            Edit::LostHp(v) if valid(&v, 100) => {
                self.fight.lost_hp = v.parse().ok();
                self.lost_hp = v;
            }
            Edit::SelfLostHp(v) if valid(&v, 100) => {
                self.fight.self_lost_hp = v.parse().ok();
                self.self_lost_hp = v;
                self.self_current_hp = self
                    .fight
                    .self_lost_hp
                    .map(|lost| 100u8.saturating_sub(lost.min(100)).to_string())
                    .unwrap_or_default();
            }
            Edit::SelfCurrentHp(v) if valid(&v, 100) => {
                let current = v.parse::<u8>().ok();
                self.fight.self_lost_hp = current.map(|pct| 100u8.saturating_sub(pct));
                self.self_lost_hp = self
                    .fight
                    .self_lost_hp
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                self.self_current_hp = v;
            }
            Edit::TargetDebuffs(v) if valid(&v, 10) => {
                self.fight.target_debuffs = v.parse().ok();
                self.target_debuffs = v;
            }
            Edit::TargetCount(n) if (1..=4).contains(&n) => {
                self.fight.target_count = Some(n);
            }
            Edit::Focus(n) if n <= 5 => {
                self.fight.focus = Some(n);
            }
            Edit::Injury(v) if valid(&v, 50) => {
                self.fight.injury = v.parse().ok();
                self.injury = v;
            }
            Edit::Stacks(n) if n <= 10 => {
                self.fight.stacks = Some(n);
            }
            Edit::TargetStat(v) if v.len() <= 5 && v.bytes().all(|b| b.is_ascii_digit()) => {
                self.fight.target_stat = v.parse().ok();
                self.target_stat = v;
            }
            Edit::TargetHp(v) if v.len() <= 6 && v.bytes().all(|b| b.is_ascii_digit()) => {
                self.fight.target_hp = v.parse().ok();
                self.target_hp = v;
            }
            Edit::AlternateAttack => self.fight.alternate_attack = !self.fight.alternate_attack,
            Edit::SecondaryTarget => self.fight.secondary_target = !self.fight.secondary_target,
            Edit::TargetShield => self.fight.target_shield = !self.fight.target_shield,
            Edit::TargetLowHp => self.fight.target_low_hp = !self.fight.target_low_hp,
            Edit::TargetElement => self.fight.target_element = !self.fight.target_element,
            Edit::FullSpirit => self.fight.full_spirit = !self.fight.full_spirit,
            Edit::SelfState => self.fight.self_state = !self.fight.self_state,
            Edit::TargetState => self.fight.target_state = !self.fight.target_state,
            Edit::Stunned => self.fight.stunned = !self.fight.stunned,
            Edit::Sleeping => self.fight.sleeping = !self.fight.sleeping,
            Edit::FirstBurn => self.fight.first_burn = !self.fight.first_burn,
            Edit::AllyHealth(value) => {
                let next: String = value.chars().filter(char::is_ascii_digit).take(6).collect();
                if next == self.ally_health {
                    return false;
                }
                self.ally_health = next;
                self.fight.ally_health = self.ally_health.parse().unwrap_or(0);
            }
            Edit::Taunted => self.fight.taunted = !self.fight.taunted,
            Edit::Toggle(i) => self.fight.toggle(i),
            Edit::Hit(i) if i <= 4 => self.fight.hit = i,
            Edit::Burn => self.fight.soulburn = !self.fight.soulburn,
            Edit::Reduction(v) if valid(&v, 100) => {
                self.fight.reduction = v.parse().unwrap_or_default();
                self.reduction = v;
            }
            Edit::Resist(v) if valid(&v, 100) => {
                self.fight.pen_resist = v.parse().unwrap_or_default();
                self.resist = v;
            }
            Edit::ResetFight => {
                if !self.has_custom_fight()
                    && self.lost_hp.is_empty()
                    && self.self_lost_hp.is_empty()
                    && self.self_current_hp.is_empty()
                    && self.target_debuffs.is_empty()
                    && self.injury.is_empty()
                    && self.target_stat.is_empty()
                    && self.target_hp.is_empty()
                    && self.poison_mist.is_empty()
                    && self.ally_attack.is_empty()
                    && self.ally_health.is_empty()
                    && self.reduction.is_empty()
                    && self.resist.is_empty()
                {
                    return false;
                }
                self.fight = Battle::default();
                self.defense.clear();
                self.lost_hp.clear();
                self.self_lost_hp.clear();
                self.self_current_hp.clear();
                self.target_debuffs.clear();
                self.injury.clear();
                self.target_stat.clear();
                self.target_hp.clear();
                self.poison_mist.clear();
                self.ally_attack.clear();
                self.ally_health.clear();
                self.reduction.clear();
                self.resist.clear();
                return true;
            }
            Edit::Defense(v) if v.len() <= 4 && v.bytes().all(|b| b.is_ascii_digit()) => {
                let normalized = if v == "1500" { String::new() } else { v };
                if normalized == self.defense {
                    return false;
                }
                self.defense = normalized;
            }
            Edit::Objective(n) if n <= 3 => self.objective = n,
            _ => return false,
        }
        self.fight.template = true;
        true
    }

    pub(super) fn sanitize(&mut self, hero: &Hero) {
        self.fight.sanitize_effects(&hero.id);
    }

    pub(super) fn has_custom_fight(&self) -> bool {
        Battle {
            template: false,
            ..self.fight
        } != Battle::default()
            || !self.defense.is_empty()
    }
}
fn event(edit: Edit) -> Message {
    action(Event::Range(edit))
}
fn choice(label: &str, active: bool, edit: Edit) -> motion::Action<'static> {
    button(motion::mark(
        label,
        active,
        text(label.to_owned()).size(12).align_x(Center),
    ))
    .on_press(event(edit))
    .padding([3, 5])
    .style(popup_item_style(active))
}
pub(super) mod controls;
mod effects;
use controls::*;

pub(super) fn mechanism_panel(items: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    let header = row![
        text("机制")
            .size(13)
            .font(title_font())
            .color(epic::GOLD)
            .width(Length::Fill),
        text("生效结果")
            .size(11)
            .color(iced::Color::from_rgb8(0x99, 0xab, 0xb4)),
    ]
    .align_y(Center);
    let mut rows = column![header].spacing(6);
    for item in items {
        rows = rows.push(effects::divider()).push(item);
    }
    container(rows)
        .width(Length::Fill)
        .padding([8, 12])
        .style(|theme| {
            let mut style = effects::panel_style(theme);
            style.border = iced::Border {
                color: epic::GOLD.scale_alpha(0.55),
                width: 1.0,
                radius: 8.0.into(),
            };
            style
        })
        .into()
}

fn choice_fixed(
    label: &str,
    active: bool,
    edit: Edit,
    width: f32,
    height: f32,
) -> motion::Action<'static> {
    button(
        container(motion::mark(
            label,
            active,
            text(label.to_owned()).size(12).align_x(Center),
        ))
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(width)
    .height(height)
    .on_press(event(edit))
    .padding([0, 4])
    .style(popup_item_style(active))
}
pub(super) fn burn_control(
    skill: &'static gear::skills::Skill,
    enabled: bool,
) -> Option<Element<'static, Message>> {
    if skill.burn.is_empty() {
        return None;
    }
    let trigger = button(
        container(
            row![soul_icon(), text("灵魂燃烧").size(12)]
                .spacing(4)
                .align_y(Center),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(82)
    .height(26)
    .padding([0, 4])
    .style(effect_style(enabled, false))
    .on_press(event(Edit::Burn));
    Some(delayed_hint_with(
        trigger,
        container(skills::burn_text(skill, 12)).max_width(300),
        HINT_DELAY,
        true,
    ))
}

impl Fitting {
    pub(super) fn damage_problem(&self) -> Option<String> {
        let goal = self.goal();
        if let Some(number) = goal.damage_skill {
            if self
                .current()
                .is_some_and(|hero| battle::non_attack_burn(hero, number, goal.battle))
            {
                return Some(format!(
                    "S{number} 灵魂燃烧后不造成伤害，请关闭灵魂燃烧或更换排序目标"
                ));
            }
            let Some(formula) = self
                .current()
                .and_then(|hero| goal.equipped_formula(hero, number, self.inventory.as_deref()))
            else {
                return Some("技能无可用倍率".into());
            };
            if let Some(reason) = formula.unsupported_hit() {
                return Some(reason);
            }
        }
        None
    }

    pub(super) fn range_problem(&self) -> Option<String> {
        if self.inventory.is_none() || self.current().is_none() {
            return None;
        }
        if let Some(slot) = self.available.iter().position(|&n| n == 0) {
            let count = self.available.iter().filter(|&&n| n == 0).count();
            let name = SLOTS[slot];
            let prefix = if count > 1 {
                format!("{count} 个部位缺件，先看{name}")
            } else {
                format!("{name}没有可用装备")
            };
            let reasons = self.exclusions[slot]
                .iter()
                .map(|(reason, n)| format!("{reason} {n} 件"))
                .collect::<Vec<_>>();
            let detail = if reasons.is_empty() {
                format!("当前装备库里没有{name}")
            } else {
                reasons.join("、")
            };
            return Some(format!("{prefix}\n{detail}"));
        }
        self.set_problem.clone()
    }
}

impl Fitting {
    pub(super) fn range_controls<'a>(
        &'a self,
        fields: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let r = &self.range;
        let dirty = r.has_custom_fight();
        let damage_tab = if !r.open && (dirty || r.objective().is_some()) {
            "伤害计算 •"
        } else {
            "伤害计算"
        };
        let tabs = row![
            choice_fixed("属性目标", !r.open, Edit::Show(false), 64., 26.),
            choice_fixed(damage_tab, r.open, Edit::Show(true), 78., 26.),
            Space::new().width(Length::Fill)
        ]
        .extend(r.open.then(|| -> Element<'_, Message> {
            const SVG_DASHED_RESET: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 84 26" fill="none"><rect x="0.5" y="0.5" width="83" height="25" rx="6" stroke="currentColor" stroke-width="1" stroke-dasharray="4 3"/></svg>"#;
            let color = if dirty { AMBER } else { epic::SUBTLE };
            let label = row![inline_svg(SVG_UNDO, 14, color), text("还原状态").size(12)]
                .spacing(5)
                .align_y(Center);
            let reset = button(container(label).center(Length::Fill))
                .width(84)
                .height(26)
                .padding(0)
                .on_press_maybe(dirty.then(|| event(Edit::ResetFight)))
                .style(move |_, status| {
                    let (fill, edge) = match status {
                        button::Status::Disabled => (0.04, 0.0),
                        button::Status::Hovered => (0.17, 0.80),
                        button::Status::Pressed => (0.28, 1.00),
                        button::Status::Active => (0.08, 0.46),
                    };
                    button::Style {
                        background: Some(color.scale_alpha(fill).into()),
                        text_color: color,
                        border: iced::Border {
                            color: if dirty {
                                color.scale_alpha(edge)
                            } else {
                                iced::Color::TRANSPARENT
                            },
                            width: if dirty { 1. } else { 0. },
                            radius: 6.0.into(),
                        },
                        ..Default::default()
                    }
                });
            let dashed = iced::widget::svg(cached_svg_handle(SVG_DASHED_RESET))
                .width(84)
                .height(26)
                .style(move |_, _| iced::widget::svg::Style {
                    color: Some(if dirty {
                        iced::Color::TRANSPARENT
                    } else {
                        epic::SUBTLE.scale_alpha(0.45)
                    }),
                });
            stack![reset, dashed].width(84).height(26).into()
        }))
        .height(26)
        .align_y(Center)
        .spacing(4);
        let body = if r.open { self.damage_panel() } else { fields };
        column![tabs, motion::slide(usize::from(r.open), body)]
            .spacing(5)
            .height(Length::Fill)
            .into()
    }

    fn damage_panel(&self) -> Element<'_, Message> {
        let Some(hero) = self.current() else {
            return container(
                text("选择英雄后查看伤害和技能倍率")
                    .size(13)
                    .color(epic::MUTED),
            )
            .center(Length::Fill)
            .into();
        };
        let range = &self.range;
        let goal = self.goal();
        let shown = self
            .plans
            .get(self.selected)
            .or(self.equipped.as_ref())
            .map(|build| self.preview_build(build, hero));
        let worn = self
            .partial_worn
            .as_ref()
            .filter(|_| shown.is_none())
            .map(|pieces| {
                std::array::from_fn(|slot| {
                    pieces[slot].as_ref().map(|piece| self.preview_piece(piece))
                })
            });
        let stats = panel_preview(hero, self, shown.as_ref(), worn.as_ref()).0;
        let pieces = shown
            .iter()
            .flat_map(|plan| plan.pieces.iter())
            .chain(worn.iter().flatten().flatten());
        let focus = range.inspected.max(1);
        let hits = [
            ("期望", 0),
            ("暴击", 1),
            ("强击", 3),
            ("普通", 2),
            ("回避", 4),
        ];
        let equipped = gear::skills::exclusive(hero, self.inventory.as_deref());
        let mut header = row![Space::new().width(54)].spacing(2).align_y(Center);
        for (label, hit) in hits {
            let tab = choice(label, range.fight.hit == hit, Edit::Hit(hit)).width(Length::Fill);
            header = header.push(tab);
        }
        let mut table = column![header].spacing(2);
        for slot in 1..=3 {
            let formula = goal.equipped_formula(hero, slot, self.inventory.as_deref());
            let non_attack = battle::non_attack_burn(hero, slot, goal.battle);
            let reason = if non_attack {
                "灵魂燃烧后无直接伤害"
            } else {
                battle::caption(hero, slot).1
            };
            let alternate = range.fight.alternate && battle::form(hero, slot).is_some();
            let picture = if alternate {
                alternate_picture(&hero.id, slot)
            } else {
                None
            };
            let inspect = button(
                row![
                    if let Some(handle) = picture {
                        image(handle.clone()).width(22).height(22).into()
                    } else {
                        skills::icon(hero, slot, 22)
                    },
                    text(
                        if non_attack || formula.is_some_and(|value| value.burned()) {
                            format!("S{slot}⁺")
                        } else {
                            format!("S{slot}")
                        }
                    )
                    .size(12)
                ]
                .spacing(3)
                .align_y(Center),
            )
            .style(popup_item_style(focus == slot))
            .width(54)
            .padding([2, 3])
            .on_press(event(range.inspect_action(hero, slot)));
            let (values, applied) = formula
                .map(|f| f.preview_with_sets(stats, pieces.clone()))
                .unwrap_or_default();
            let mut line = row![skills::hint(
                inspect,
                hero,
                slot,
                formula,
                Some(alternate),
                applied,
                equipped,
                Some(stats),
            )]
            .align_y(Center)
            .spacing(2);
            if formula.is_some() {
                for (_, hit) in hits {
                    let value = values[hit as usize];
                    let color = if value.is_none() {
                        epic::SUBTLE
                    } else if range.fight.hit == hit {
                        AMBER
                    } else {
                        epic::TEXT
                    };
                    line = line.push(
                        text(value.map_or_else(|| "—".into(), |n| format!("{n:.0}")))
                            .align_x(Center)
                            .width(Length::Fill)
                            .size(12)
                            .font(title_font())
                            .color(color),
                    );
                }
            } else {
                line = line.push(
                    text(reason)
                        .size(12)
                        .color(epic::SUBTLE)
                        .align_x(Center)
                        .width(Length::Fill),
                );
            }
            let selected_row = focus == slot;
            table = table.push(container(line).style(move |_| container::Style {
                background: selected_row.then(|| epic::WELL.into()),
                border: iced::Border::default().rounded(5),
                ..Default::default()
            }));
        }
        let skill = gear::skills::preview(hero, focus, range.fight.alternate);
        let name = skill.map_or_else(|| battle::caption(hero, focus).0, |s| s.name.as_str());
        let sorting = goal.damage_skill == Some(focus);
        let formula = goal.equipped_formula(hero, focus, self.inventory.as_deref());
        let focus_alt = range.fight.alternate && battle::form(hero, focus).is_some();
        let focus_icon: Element<'_, Message> =
            if focus_alt && let Some(handle) = alternate_picture(&hero.id, focus) {
                image(handle.clone()).width(18).height(18).into()
            } else {
                skills::icon(hero, focus, 18)
            };
        let mut title = row![
            motion::mark(&hero.id, (focus, focus_alt), focus_icon),
            container(
                text(name)
                    .font(title_font())
                    .size(13)
                    .color(iced::Color::WHITE)
                    .wrapping(text::Wrapping::None)
            )
            .width(Length::Fill)
            .clip(true),
        ]
        .height(26)
        .align_y(Center)
        .spacing(6);
        if battle::form(hero, focus).is_some() {
            title = title.push(choice_fixed(
                if focus_alt {
                    "切回常态"
                } else {
                    "切换形态"
                },
                focus_alt,
                Edit::SwitchForm {
                    passive_s2: matches!(hero.id.as_str(), "c2181" | "c2188"),
                },
                64.,
                26.,
            ));
        }
        if let Some(burn) = skill.and_then(|skill| burn_control(skill, range.fight.soulburn)) {
            title = title.push(burn);
        }
        let unsupported = formula.and_then(|value| value.unsupported_hit());
        if sorting || (formula.is_some() && unsupported.is_none()) {
            title = title.push(choice_fixed(
                if sorting {
                    "取消此技能排序"
                } else {
                    "按此技能排序"
                },
                sorting,
                Edit::Objective(if sorting { 0 } else { focus }),
                102.,
                26.,
            ));
        }
        let mut body = column![title, effects::divider()].spacing(4);
        if let Some(reason) = unsupported {
            body = body.push(text(reason).size(12).color(AMBER));
        }
        // 专属机制优先放在最上方，普通玩家无需翻滚即可直接调节英雄核心增伤条件。
        let special = self.mechanic_controls(
            hero,
            focus,
            stats,
            equipped,
            formula.map_or(0., |f| f.target_max_hp_ratio()),
            formula.map_or(0., |f| f.target_speed_inc()),
        );
        if !special.is_empty() {
            body = body.push(mechanism_panel(special));
        }
        body = body.push(range.effect_panel(hero));
        column![
            table,
            separator(),
            scrollable(body)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::hidden(),
                ))
                .height(Length::Fill)
        ]
        .spacing(4)
        .height(Length::Fill)
        .into()
    }

    pub(super) fn mechanic_controls(
        &self,
        hero: &Hero,
        focus: u8,
        stats: Stats,
        equipped: Option<gear::skills::Exclusive>,
        target_hp_ratio: f64,
        target_spd_inc: f64,
    ) -> Vec<Element<'_, Message>> {
        let range = &self.range;
        let b = range.fight;
        let mut rows: Vec<Element<'_, Message>> = Vec::new();
        let eff_stats = battle::effective_stats(hero, focus, stats, b);
        for m in battle::mechanics(&hero.id, focus, b) {
            match m {
                battle::Mechanic::AlternateAttack { label, effect } => rows.push(condition(
                    label,
                    b.alternate_attack,
                    Edit::AlternateAttack,
                    effect.into(),
                )),
                battle::Mechanic::LowHpAttack => rows.push(percent(
                    "自身损血%",
                    &range.self_lost_hp,
                    Edit::SelfLostHp,
                    0,
                    100,
                    &[0, 25, 26, 50, 99],
                    if b.self_lost_hp.unwrap_or(0) > 25 {
                        "强化攻击"
                    } else {
                        "生命 <75% 触发"
                    }
                    .into(),
                )),
                battle::Mechanic::FocusHp => rows.push(condition(
                    "专注力已满",
                    b.full_spirit,
                    Edit::FullSpirit,
                    "生命倍率 15%".into(),
                )),
                battle::Mechanic::HighestStatPen { label, pen } => rows.push(condition(
                    label,
                    !b.secondary_target,
                    Edit::SecondaryTarget,
                    format!("穿透 {:.0}%", pen * 100.),
                )),
                battle::Mechanic::FocusAttack => {
                    let n = b.focus.unwrap_or(0).min(5);
                    rows.push(digits(
                        "专注",
                        n,
                        0,
                        5,
                        Edit::Focus,
                        if n >= 2 {
                            "连发 · 穿透20%"
                        } else {
                            "单发"
                        }
                        .into(),
                    ));
                }
                battle::Mechanic::SelfLostHpRate {
                    factor, default, ..
                } => {
                    let pct = b.self_lost_hp.unwrap_or(default).min(100);
                    rows.push(percent(
                        "自身损血%",
                        &range.self_lost_hp,
                        Edit::SelfLostHp,
                        default,
                        100,
                        &[0, 50, 80, 99],
                        format!("增伤 +{:.1}%", factor * f64::from(pct)),
                    ));
                }
                battle::Mechanic::SelfLostHpFlat { factor } => {
                    let pct = b.self_lost_hp.unwrap_or(0).min(100);
                    rows.push(percent(
                        "自身损血%",
                        &range.self_lost_hp,
                        Edit::SelfLostHp,
                        0,
                        100,
                        &[0, 50, 80, 99],
                        format!("追加 +{:.0}", eff_stats[1] * factor * f64::from(pct) / 100.),
                    ));
                }
                battle::Mechanic::TargetLostHpRate {
                    factor, default, ..
                } => {
                    let pct = b.lost_hp.unwrap_or(default).min(100);
                    rows.push(percent(
                        "目标损血%",
                        &range.lost_hp,
                        Edit::LostHp,
                        default,
                        100,
                        &[0, 50, 70, 95],
                        format!("增伤 +{:.1}%", factor * f64::from(pct)),
                    ));
                }
                battle::Mechanic::SelfCurrentHpRate { factor }
                | battle::Mechanic::TargetCurrentHpRate { factor } => {
                    let (label, value, edit, lost): (_, _, fn(String) -> Edit, _) =
                        if matches!(m, battle::Mechanic::SelfCurrentHpRate { .. }) {
                            (
                                "自身损血%",
                                &range.self_lost_hp,
                                Edit::SelfLostHp,
                                b.self_lost_hp,
                            )
                        } else {
                            ("目标损血%", &range.lost_hp, Edit::LostHp, b.lost_hp)
                        };
                    let current = 100u8.saturating_sub(lost.unwrap_or(0));
                    rows.push(percent(
                        label,
                        value,
                        edit,
                        0,
                        100,
                        &[0, 30, 50, 80],
                        format!("余{current}% · +{:.1}%", factor * f64::from(current)),
                    ));
                }
                battle::Mechanic::TargetDebuffs { .. } | battle::Mechanic::DebuffPen => {
                    let auto = battle::default_debuff_count(b);
                    let count = b.target_debuffs.unwrap_or(auto).min(10);
                    let output = if let battle::Mechanic::TargetDebuffs { per } = m {
                        format!("增伤 +{:.0}%", per * 100. * f64::from(count))
                    } else {
                        format!("穿透 {:.0}%", battle::debuff_pen(b) * 100.)
                    };
                    let header = row![
                        caption("目标弱化数"),
                        choice_fixed(
                            "自动",
                            b.target_debuffs.is_none(),
                            Edit::TargetDebuffs(String::new()),
                            44.,
                            26.
                        )
                        .style(effects::tile(b.target_debuffs.is_none(), false)),
                        square(
                            0,
                            b.target_debuffs == Some(0),
                            Edit::TargetDebuffs("0".into()),
                            26.
                        ),
                        result(output)
                    ]
                    .spacing(4)
                    .align_y(Center);
                    rows.push(
                        column![
                            header,
                            number_strip(1, 10, b.target_debuffs, |n| Edit::TargetDebuffs(
                                n.to_string()
                            ))
                        ]
                        .spacing(4)
                        .into(),
                    );
                }
                battle::Mechanic::TargetCount { per } => {
                    let n = b.target_count.unwrap_or(1).clamp(1, 4);
                    rows.push(digits(
                        "敌方人数",
                        n,
                        1,
                        4,
                        Edit::TargetCount,
                        format!("增伤 +{:.1}%", per * 100. * f64::from(4 - n)),
                    ));
                }
                battle::Mechanic::Focus { per } => {
                    let n = b.focus.unwrap_or(0).min(5);
                    rows.push(digits(
                        "专注",
                        n,
                        0,
                        5,
                        Edit::Focus,
                        format!("增伤 +{:.0}%", per * 100. * f64::from(n)),
                    ));
                }
                battle::Mechanic::Injury { factor, self_side } => {
                    let label = if self_side {
                        "自身伤口%"
                    } else {
                        "目标伤口%"
                    };
                    rows.push(percent(
                        label,
                        &range.injury,
                        Edit::Injury,
                        0,
                        50,
                        &[0, 25, 50],
                        format!(
                            "增伤 +{:.1}%",
                            factor * f64::from(b.injury.unwrap_or(0).min(50))
                        ),
                    ));
                }
                battle::Mechanic::Stacks { per, max, label } => {
                    let count = b.stacks.unwrap_or(0).min(max);
                    let bonus = per * 100. * f64::from(count);
                    rows.push(stack_pills(label, count, max, format!("增伤 +{bonus:.0}%")));
                }
                battle::Mechanic::StacksPen { per, max, label } => {
                    let count = b.stacks.unwrap_or(0).min(max);
                    let pen = (per * 100. * f64::from(count)).min(100.);
                    rows.push(stack_pills(label, count, max, format!("穿透 +{pen:.0}%")));
                }
                battle::Mechanic::StackStats {
                    atk,
                    hp,
                    def,
                    spd,
                    max,
                    label,
                } => {
                    let count = b.stacks.unwrap_or(0).min(max);
                    let mut gains: Vec<(String, f64)> = Vec::new();
                    for (name, rate) in [("攻", atk), ("血", hp), ("防", def), ("速", spd)] {
                        if rate == 0. {
                            continue;
                        }
                        if let Some((names, _)) = gains.iter_mut().find(|(_, v)| *v == rate) {
                            names.push_str(name);
                        } else {
                            gains.push((name.to_owned(), rate));
                        }
                    }
                    let readout = if count == 0 {
                        "0层".to_owned()
                    } else {
                        gains
                            .iter()
                            .map(|(names, rate)| {
                                format!("{names}{:+.0}%", rate * 100. * f64::from(count))
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                    };
                    rows.push(stack_pills(label, count, max, readout));
                }
                battle::Mechanic::SelfState {
                    label,
                    bonus,
                    pen,
                    atk,
                } => {
                    let active = b.self_state
                        || (matches!(hero.id.as_str(), "c1028" | "c3131") && b.has(12));
                    let effect = if atk > 0. {
                        format!("攻击 +{:.0}%", atk * 100.)
                    } else if pen > 0. {
                        format!("穿透 {:.0}%", pen * 100.)
                    } else if bonus > 0. {
                        format!("增伤 +{:.0}%", bonus * 100.)
                    } else {
                        "生效".into()
                    };
                    rows.push(condition(label, active, Edit::SelfState, effect));
                }
                battle::Mechanic::TargetState { label, bonus } => rows.push(condition(
                    label,
                    b.target_state,
                    Edit::TargetState,
                    format!("增伤 +{:.0}%", bonus * 100.),
                )),
                battle::Mechanic::FullResource { label, inc, rate } => rows.push(condition(
                    label,
                    b.full_spirit,
                    Edit::FullSpirit,
                    if inc > 0. {
                        format!("增伤 +{:.0}%", inc * 100.)
                    } else {
                        format!("倍率 +{rate:.2}")
                    },
                )),
                battle::Mechanic::Passion { max } => {
                    let count = b.stacks.unwrap_or(0).min(max);
                    let rate = match count {
                        1 => 1.7,
                        2 => 2.4,
                        _ => 1.0,
                    };
                    rows.push(stack_pills(
                        "热情叠层",
                        count,
                        max,
                        format!("倍率 {rate:.1}"),
                    ));
                }
                battle::Mechanic::RequiemBullets { max } => {
                    let count = b.stacks.unwrap_or(0).min(max);
                    let mult = if count <= 5 {
                        f64::from(1 + count)
                    } else {
                        f64::from(count + 2)
                    };
                    rows.push(stack_pills(
                        "镇魂子弹",
                        count,
                        max,
                        format!("总倍率 ×{mult:.0}"),
                    ));
                }
                battle::Mechanic::SelfLowHpPen { threshold, pen } => {
                    let need_lost = 100u8.saturating_sub(threshold);
                    let active = b.self_lost_hp.is_some_and(|lost| lost >= need_lost);
                    let readout = if active {
                        format!("穿透 {:.0}%", pen * 100.)
                    } else {
                        format!("损血≥{need_lost}%触发")
                    };
                    rows.push(percent(
                        "自身损血%",
                        &range.self_lost_hp,
                        Edit::SelfLostHp,
                        0,
                        100,
                        &[0, need_lost.into(), 99],
                        readout,
                    ));
                }
                battle::Mechanic::TargetShield { bonus, pen } => rows.push(condition(
                    "目标防护罩",
                    b.target_shield,
                    Edit::TargetShield,
                    if pen > 0. {
                        format!("穿透 {:.0}%", pen * 100.)
                    } else {
                        format!("增伤 +{:.0}%", bonus * 100.)
                    },
                )),
                battle::Mechanic::BlueBloodConsume => {
                    let state = battle::blue_blood_state(eff_stats[1], b);
                    let tiers = [
                        (1, "2k", 15, "+50%"),
                        (2, "4k", 6, "+70%"),
                        (3, "6k", 27, "伤害 +20%"),
                        (4, "8k", 1, "+75%"),
                        (5, "10k", 28, "单一攻击穿透 70%"),
                    ];
                    let badges = tiers.into_iter().fold(
                        row![].spacing(4),
                        |r, (tier, label, index, detail)| {
                            let (name, key) = effect_info(index);
                            let hint_text = format!(
                                "耗血 ≥{}：{name}（{detail}）",
                                grouped(u64::from(tier) * 2000)
                            );
                            let active = state.tiers >= tier;
                            let badge = container(
                                row![]
                                    .extend(artwork(key, 15).map(Into::into))
                                    .push(text(label).size(11).color(if active {
                                        iced::Color::from_rgb8(0x91, 0xf5, 0xde)
                                    } else {
                                        epic::SUBTLE
                                    }))
                                    .spacing(3)
                                    .align_y(Center),
                            )
                            .center_x(Length::Fill)
                            .center_y(24)
                            .padding([0, 3])
                            .style(move |_| container::Style {
                                background: Some(
                                    if active {
                                        iced::Color::from_rgb8(0x17, 0x3b, 0x36)
                                    } else {
                                        iced::Color::from_rgb8(0x1a, 0x20, 0x23)
                                    }
                                    .into(),
                                ),
                                border: iced::Border::default().rounded(5).width(1).color(
                                    if active {
                                        iced::Color::from_rgb8(0x50, 0xbe, 0xa8)
                                    } else {
                                        iced::Color::from_rgb8(0x2a, 0x32, 0x36)
                                    },
                                ),
                                ..Default::default()
                            });
                            r.push(tip(badge, &hint_text, tooltip::Position::Top))
                        },
                    );
                    let mut block = column![
                        percent(
                            "当前血量%",
                            &range.self_current_hp,
                            Edit::SelfCurrentHp,
                            100,
                            100,
                            &[100, 80, 60, 40, 20],
                            format!("耗血 {:.0} · {}/5 强化", state.consumed_hp, state.tiers),
                        ),
                        badges,
                    ]
                    .spacing(5);
                    if focus == 1 {
                        block = block.push(
                            row![
                                caption("S1 强化数"),
                                result(format!(
                                    "{} 项强化 · 增伤 +{:.0}%",
                                    state.self_buffs,
                                    7. * f64::from(state.self_buffs)
                                ))
                            ]
                            .align_y(Center),
                        );
                    } else if focus == 3 {
                        block = block.push(
                            row![
                                caption("S3 对英雄"),
                                result("无视伤害降低与伤害分配".into())
                            ]
                            .align_y(Center),
                        );
                    }
                    rows.push(block.into());
                }
                battle::Mechanic::TargetLowHp { bonus } => rows.push(condition(
                    "目标生命 <30%",
                    b.target_low_hp,
                    Edit::TargetLowHp,
                    format!("增伤 +{:.0}%", bonus * 100.),
                )),
                battle::Mechanic::TargetElement { label, bonus } => rows.push(condition(
                    label,
                    b.target_element,
                    Edit::TargetElement,
                    format!("增伤 +{:.0}%", bonus * 100.),
                )),
                battle::Mechanic::TargetSleep { bonus } => rows.push(condition(
                    "目标睡眠",
                    b.sleeping,
                    Edit::Sleeping,
                    format!("增伤 +{:.0}%", bonus * 100.),
                )),
                battle::Mechanic::TargetTaunt { bonus } => rows.push(condition(
                    "目标被挑衅",
                    b.taunted,
                    Edit::Taunted,
                    format!("增伤 +{:.0}%", bonus * 100.),
                )),
                battle::Mechanic::StatDiff {
                    label,
                    stat,
                    self_higher,
                    ..
                } => {
                    let effect = m.stat_effect(eff_stats, b.target_stat).unwrap();
                    let direction = if self_higher {
                        "自身 − 目标"
                    } else {
                        "目标 − 自身"
                    };
                    let diff = effect
                        .difference
                        .map_or_else(|| "—".into(), |x| format!("{x:+.0}"));
                    let color = match effect.difference {
                        Some(d) if d > 0. => epic::GREEN,
                        Some(d) if d < 0. => iced::Color::from_rgb8(245, 112, 100),
                        _ => epic::MUTED,
                    };
                    let cap = if effect.value >= effect.cap {
                        "已达上限"
                    } else {
                        "上限"
                    };
                    let output = if effect.difference.is_none() && effect.value == 0. {
                        "待输入".into()
                    } else if effect.penetration {
                        format!("穿透 {:.1}%", effect.value * 100.)
                    } else {
                        format!("增伤 +{:.1}%", effect.value * 100.)
                    };
                    let input = stepper(
                        label,
                        &range.target_stat,
                        Edit::TargetStat,
                        0,
                        [100, 1000, 50, 10][stat],
                        99999,
                        output,
                    );
                    let info = row![
                        text(format!("自身 {:.0}", effect.own)).size(11).width(72),
                        text(direction).size(11),
                        text(diff).size(11).color(color),
                        text(format!("{cap} {:.0}%", effect.cap * 100.))
                            .size(11)
                            .width(Length::Fill)
                            .align_x(iced::Right)
                    ]
                    .spacing(4)
                    .align_y(Center);
                    let hint = if effect.difference.is_none() {
                        format!("填入{label}后按差值计算")
                    } else if effect.remaining == 0. {
                        "已达到收益上限".into()
                    } else {
                        format!("{direction} 还需提高 {:.0} 才能达到上限", effect.remaining)
                    };
                    rows.push(
                        column![input, tip(info, hint, tooltip::Position::Top)]
                            .spacing(4)
                            .into(),
                    );
                }
            }
        }
        if target_hp_ratio > 0. {
            let label = if battle::uses_current_hp(&hero.id, focus) {
                "目标当前生命"
            } else {
                "目标最大生命值"
            };
            let input = stepper(
                label,
                &range.target_hp,
                Edit::TargetHp,
                0,
                1000,
                999999,
                format!(
                    "+{:.0}",
                    target_hp_ratio * f64::from(b.target_hp.unwrap_or(0))
                ),
            );
            rows.push(
                column![
                    input,
                    presets(&[10000, 20000, 30000], b.target_hp, Edit::TargetHp, "")
                ]
                .spacing(4)
                .into(),
            );
        }
        if target_spd_inc > 0. {
            rows.push(stepper(
                "目标速度",
                &range.target_stat,
                Edit::TargetStat,
                0,
                10,
                99999,
                b.target_stat.map_or_else(
                    || "待输入".into(),
                    |spd| format!("增伤 +{:.1}%", target_spd_inc * 100. * f64::from(spd)),
                ),
            ));
        }
        match (hero.id.as_str(), focus) {
            ("c1109", 3) => rows.push(condition(
                "斗志已满",
                b.full_spirit,
                Edit::FullSpirit,
                if equipped.is_some_and(|(_, i, _)| i == 2) {
                    "穿透 60%"
                } else {
                    "穿透 50%"
                }
                .into(),
            )),
            ("c2038", 3) => {
                rows.push(condition(
                    "目标晕眩",
                    b.stunned,
                    Edit::Stunned,
                    "穿透 100%".into(),
                ));
                rows.push(condition(
                    "目标睡眠",
                    b.sleeping,
                    Edit::Sleeping,
                    if equipped.is_some_and(|(_, i, _)| i == 1) {
                        "穿透 100%"
                    } else {
                        "需专属"
                    }
                    .into(),
                ));
            }
            ("c2103", 1) if b.soulburn && equipped.is_some_and(|(_, i, _)| i == 1) => {
                rows.push(condition(
                    "首次灵魂燃烧",
                    b.first_burn,
                    Edit::FirstBurn,
                    "倍率 ×1.5".into(),
                ));
            }
            ("c1162", 2) => rows.push(stepper(
                "前排队友生命",
                &range.ally_health,
                Edit::AllyHealth,
                0,
                1000,
                999999,
                String::new(),
            )),
            ("c1189", _) => {
                let input = stepper(
                    "毒雾叠层",
                    &range.poison_mist,
                    Edit::PoisonMist,
                    0,
                    1,
                    20,
                    format!(
                        "攻击 +{}",
                        u32::from(b.poison_mist) * if b.base { 250 } else { 350 }
                    ),
                );
                rows.push(
                    column![
                        input,
                        presets(
                            &[0, 5, 10, 15, 20],
                            Some(b.poison_mist.into()),
                            Edit::PoisonMist,
                            ""
                        )
                    ]
                    .spacing(4)
                    .into(),
                );
            }
            ("c1089", 3) => {
                rows.push(stepper(
                    "我军最高攻击力",
                    &range.ally_attack,
                    Edit::AllyAttack,
                    0,
                    100,
                    99999,
                    if b.ally_attack == 0 { "必填" } else { "" }.into(),
                ));
                rows.push(condition(
                    "目标被挑衅",
                    b.taunted,
                    Edit::Taunted,
                    "增伤 +80%".into(),
                ));
            }
            _ => {}
        }
        rows
    }
}

// 每个部位最多穿一件。同套装的 20 双鞋也只能填一个位置。
// 至多三套，检查所有非空子集所需的件数是否超过它们能覆盖的部位。
pub(super) fn set_conflict(sets: [Option<usize>; 3], slots: [u8; SETS.len()]) -> Option<String> {
    let selected = sets.into_iter().flatten().collect::<Vec<_>>();
    let required: Vec<_> = selected.iter().map(|&set| (set, SETS[set].2)).collect();
    let (mask, covered, needed) = gear::set_shortage(&required, &slots, &[0; SETS.len()], u8::MAX)?;
    let names = selected
        .iter()
        .enumerate()
        .filter(|(i, _)| mask & (1 << i) != 0)
        .map(|(_, &set)| SETS[set].1)
        .collect::<Vec<_>>()
        .join(" + ");
    let candidates = SLOTS
        .iter()
        .enumerate()
        .filter_map(|(i, &name)| (covered & (1 << i) != 0).then_some(name))
        .collect::<Vec<_>>();
    let detail = if candidates.is_empty() {
        "当前筛选下没有这类装备".to_owned()
    } else {
        format!("只有{}可选", candidates.join("、"))
    };
    Some(format!(
        "{names}需要 {needed} 个部位，还缺 {} 个\n{detail}",
        needed - covered.count_ones()
    ))
}
