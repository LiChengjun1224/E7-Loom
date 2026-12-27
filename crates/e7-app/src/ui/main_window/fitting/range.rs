//! 伤害计算与搜索前检查。候选资格交给 Goal::piece_filter。
use super::*;
use gear::Stats;
use gear::battle::{self, Battle, EFFECT_COUNT};
use iced::widget::column;

const EFFECTS: [(&str, &str); EFFECT_COUNT] = [
    ("攻击力提升", "effect/stic_att_up"),
    ("攻击力大幅提升", "effect/stic_att_up2"),
    ("攻击力降低", "effect/stic_att_dn"),
    ("魄力（无法解除）", "effect/stic_haki"),
    ("防御力提升", "effect/stic_def_up"),
    ("速度提升", "effect/stic_speed_up"),
    ("暴击伤害提升", "effect/stic_cridmg_up"),
    ("属性克制", ""),
    ("防御力降低", "effect/stic_def_dn"),
    ("防御力提升", "effect/stic_def_up"),
    ("标靶", "effect/stic_target"),
    ("魄力（无法解除）", "effect/stic_haki"),
];

pub(super) fn effect_info(index: usize) -> (&'static str, &'static str) {
    match index {
        3 => ("魄力", EFFECTS[3].1),
        12 => ("狂气", "effect/stic_madness"),
        13 => ("魔剑解放", "effect/stic_unleashed_aura"),
        14 => ("超载", "effect/stic_overload_aura"),
        _ => EFFECTS[index],
    }
}

pub(super) fn effect_allowed(hero: &Hero, alternate: bool, index: usize) -> bool {
    if hero.id == "c2128" {
        return index >= 7;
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
    Inspect(u8),
    SwitchForm { passive_s2: bool },
    PoisonMist(String),
    AllyAttack(String),
    LostHp(String),
    SelfLostHp(String),
    TargetDebuffs(String),
    TargetCount(u8),
    Focus(u8),
    Injury(String),
    Stacks(u8),
    TargetStat(String),
    TargetHp(String),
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
    poison_mist: String,
    ally_attack: String,
    ally_health: String,
    lost_hp: String,
    self_lost_hp: String,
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
                self.ally_health = value.chars().filter(char::is_ascii_digit).take(6).collect();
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
                self.fight = Battle::default();
                self.defense.clear();
                self.lost_hp.clear();
                self.self_lost_hp.clear();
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
                self.defense = v;
            }
            Edit::Objective(n) if n <= 3 => self.objective = n,
            _ => return false,
        }
        self.fight.template = true;
        true
    }

    pub(super) fn sanitize(&mut self, hero: &Hero) {
        if hero.id == "c2128" {
            self.fight.flags &= !0x7f;
        } else if hero.id == "c2181" && self.fight.alternate {
            self.fight.flags &= 1 << 7;
        }
    }

    pub(super) fn has_custom_fight(&self) -> bool {
        self.fight.hit != 0
            || self.fight.flags != 0
            || self.fight.soulburn
            || self.fight.alternate
            || self.fight.poison_mist != 0
            || self.fight.ally_attack != 0
            || self.fight.ally_health != 0
            || self.fight.lost_hp.is_some()
            || self.fight.self_lost_hp.is_some()
            || self.fight.target_debuffs.is_some()
            || self.fight.target_count.is_some()
            || self.fight.focus.is_some()
            || self.fight.injury.is_some()
            || self.fight.stacks.is_some()
            || self.fight.target_stat.is_some()
            || self.fight.target_hp.is_some()
            || self.fight.target_shield
            || self.fight.target_low_hp
            || self.fight.target_element
            || self.fight.taunted
            || self.fight.full_spirit
            || self.fight.self_state
            || self.fight.target_state
            || self.fight.stunned
            || self.fight.sleeping
            || self.fight.first_burn
            || self.fight.reduction != 0
            || self.fight.pen_resist != 0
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
fn stack_pills<'a>(
    label: &'static str,
    count: u8,
    max: u8,
    readout: String,
) -> Element<'a, Message> {
    if max <= 5 {
        let pills = (0u8..=max).fold(row![].spacing(2), |r, n| {
            r.push(choice(&format!("{n}"), count == n, Edit::Stacks(n)))
        });
        row![
            text(label).size(12).color(epic::MUTED),
            pills,
            Space::new().width(Length::Fill),
            motion::change(
                count,
                0,
                text(readout).size(12).color(AMBER).font(title_font())
            ),
        ]
        .spacing(4)
        .align_y(Center)
        .into()
    } else {
        let header = row![
            text(label).size(12).color(epic::MUTED),
            Space::new().width(Length::Fill),
            motion::change(
                count,
                0,
                text(readout).size(12).color(AMBER).font(title_font())
            ),
        ]
        .spacing(4)
        .align_y(Center);
        let first = (0u8..=5).fold(row![].spacing(2), |r, n| {
            r.push(choice(&format!("{n}"), count == n, Edit::Stacks(n)))
        });
        let second = (6u8..=max).fold(row![].spacing(2), |r, n| {
            r.push(choice(&format!("{n}"), count == n, Edit::Stacks(n)))
        });
        column![header, first, second].spacing(3).into()
    }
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
            row![soul_icon(), text("烧魂").size(12)]
                .spacing(4)
                .align_y(Center),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(60)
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
        .extend(r.open.then(|| {
            let mut reset = button(
                container(
                    text(if dirty {
                        "• 还原状态"
                    } else {
                        "还原状态"
                    })
                    .size(12)
                    .align_x(Center),
                )
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .width(84)
            .height(26)
            .padding([0, 6])
            .on_press_maybe(dirty.then(|| event(Edit::ResetFight)))
            .style(popup_item_style(false));
            if dirty {
                reset = reset.style(|theme, status| {
                    let mut style = popup_item_style(false)(theme, status);
                    style.text_color = AMBER;
                    style
                });
            }
            reset.into()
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
        let shown = self.plans.get(self.selected).or(self.equipped.as_ref());
        let worn = self.partial_worn.as_ref().filter(|_| shown.is_none());
        let stats = panel_preview(hero, self, shown, worn).0;
        let pieces = shown
            .into_iter()
            .flat_map(|plan| plan.pieces.iter())
            .chain(worn.into_iter().flatten().flatten());
        let focus = range.inspected.max(1);
        let hits = [
            ("期望", 0),
            ("暴击", 1),
            ("强击", 3),
            ("普通", 2),
            ("闪避", 4),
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
            let (_, reason) = battle::caption(hero, slot);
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
                    text(if formula.is_some_and(|value| value.burned()) {
                        format!("S{slot}⁺")
                    } else {
                        format!("S{slot}")
                    })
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
                equipped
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
        let element = format!("element/{}", element_info(&hero.element).0);
        let flag = |index: usize| -> Element<'_, Message> {
            let (label, key) = EFFECTS[index];
            let icon = artwork(if index == 7 { &element } else { key }, 17);
            let allowed = effect_allowed(hero, range.fight.alternate, index);
            let active = allowed && range.fight.has(index);
            let mut label = text(label).size(12);
            if !allowed {
                label = label.color(epic::SUBTLE);
            } else if !active {
                label = label.color(if matches!(index, 2 | 8 | 10) {
                    epic::RED
                } else {
                    epic::BLUE
                });
            }
            let btn = button(
                row![]
                    .extend(icon.map(Into::into))
                    .push(label)
                    .spacing(4)
                    .align_y(Center),
            )
            .padding([3, 4])
            .width(Length::Fill)
            .style(effect_style(active, !allowed))
            .on_press_maybe(allowed.then(|| event(Edit::Toggle(index))));
            if !allowed {
                tooltip(
                    btn,
                    text("当前英雄或形态机制下该效果不生效").size(12),
                    tooltip::Position::Top,
                )
                .padding(6)
                .gap(4)
                .snap_within_viewport(true)
                .style(epic::well_style)
                .into()
            } else {
                btn.into()
            }
        };
        const EFFECT_LABEL: f32 = 32.;
        let inset = iced::Padding::new(0.).left(EFFECT_LABEL);
        let group = |label: &'static str, start: usize, end: usize| {
            let pairs = (start..end)
                .step_by(2)
                .map(|i| row![flag(i), flag(i + 1)].spacing(4).into());
            row![
                text(label).color(epic::MUTED).size(12).width(EFFECT_LABEL),
                column![].extend(pairs).spacing(2).width(Length::Fill)
            ]
            .align_y(Center)
        };
        let mut body = column![title]
            .spacing(5)
            .padding(iced::Padding::new(0.).right(10));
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
            let mut inner = column![].spacing(4).width(Length::Fill);
            for item in special {
                inner = inner.push(item);
            }
            let block = row![
                text("机制")
                    .color(epic::GOLD)
                    .size(12)
                    .font(title_font())
                    .width(EFFECT_LABEL),
                container(inner)
                    .padding([5, 7])
                    .width(Length::Fill)
                    .style(|_| container::Style {
                        background: Some(epic::WELL.into()),
                        border: iced::Border::default()
                            .rounded(6)
                            .width(1)
                            .color(epic::GOLD.scale_alpha(0.26)),
                        ..Default::default()
                    }),
            ]
            .align_y(Center);
            body = body.push(block);
        }
        body = body
            .push(group("自身", 0, 8))
            .push(separator())
            .push(group("目标", 8, 12))
            .push(
                row![
                    field("防御", "1500", &range.defense, Edit::Defense),
                    field("减伤%", "0", &range.reduction, Edit::Reduction),
                    field("抗穿%", "0", &range.resist, Edit::Resist)
                ]
                .spacing(8)
                .padding(inset),
            );
        column![
            table,
            separator(),
            scrollable(body)
                .direction(slim_scroll())
                .style(epic::scrollable_style)
                .height(Length::Fill)
        ]
        .spacing(4)
        .height(Length::Fill)
        .into()
    }

    fn mechanic_controls(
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
                battle::Mechanic::SelfLostHpRate {
                    factor, default, ..
                } => {
                    let pct = b.self_lost_hp.unwrap_or(default).min(100);
                    let bonus = factor * f64::from(pct);
                    let ph = match default {
                        99 => "99",
                        88 => "88",
                        75 => "75",
                        70 => "70",
                        _ => "0",
                    };
                    let presets = [0u8, 50, 80, 99]
                        .into_iter()
                        .fold(row![].spacing(3), |r, v| {
                            r.push(choice(
                                &format!("{v}%"),
                                b.self_lost_hp == Some(v),
                                Edit::SelfLostHp(v.to_string()),
                            ))
                        });
                    rows.push(
                        row![
                            field("自身已损生命%", ph, &range.self_lost_hp, Edit::SelfLostHp),
                            text(format!("增伤 +{bonus:.1}%"))
                                .size(12)
                                .color(AMBER)
                                .font(title_font()),
                        ]
                        .spacing(6)
                        .align_y(Center)
                        .into(),
                    );
                    rows.push(presets.into());
                }
                battle::Mechanic::SelfCurrentHpRate { factor } => {
                    let lost = b.self_lost_hp.unwrap_or(0).min(100);
                    let current = 100u8.saturating_sub(lost);
                    let bonus = factor * f64::from(current);
                    let presets = [0u8, 30, 50, 80]
                        .into_iter()
                        .fold(row![].spacing(3), |r, v| {
                            r.push(choice(
                                &format!("损{v}%"),
                                b.self_lost_hp == Some(v),
                                Edit::SelfLostHp(v.to_string()),
                            ))
                        });
                    rows.push(
                        row![
                            field("自身已损生命%", "0", &range.self_lost_hp, Edit::SelfLostHp),
                            text(format!("余{current}% · +{bonus:.1}%"))
                                .size(12)
                                .color(AMBER)
                                .font(title_font()),
                        ]
                        .spacing(6)
                        .align_y(Center)
                        .into(),
                    );
                    rows.push(presets.into());
                }
                battle::Mechanic::SelfLostHpFlat { factor } => {
                    let pct = b.self_lost_hp.unwrap_or(0).min(100);
                    let bonus = eff_stats[1] * (f64::from(pct) / 100.) * factor;
                    let presets = [0u8, 50, 80, 99]
                        .into_iter()
                        .fold(row![].spacing(3), |r, v| {
                            r.push(choice(
                                &format!("{v}%"),
                                b.self_lost_hp == Some(v),
                                Edit::SelfLostHp(v.to_string()),
                            ))
                        });
                    rows.push(
                        row![
                            field("自身已损生命%", "0", &range.self_lost_hp, Edit::SelfLostHp),
                            text(format!("追加 +{bonus:.0}"))
                                .size(12)
                                .color(AMBER)
                                .font(title_font()),
                        ]
                        .spacing(6)
                        .align_y(Center)
                        .into(),
                    );
                    rows.push(presets.into());
                }
                battle::Mechanic::TargetLostHpRate {
                    factor, default, ..
                } => {
                    let pct = b.lost_hp.unwrap_or(default).min(100);
                    let bonus = factor * f64::from(pct);
                    let placeholder = if default == 70 { "70" } else { "0" };
                    let presets = [0u8, 50, 70, 95]
                        .into_iter()
                        .fold(row![].spacing(3), |r, v| {
                            r.push(choice(
                                &format!("{v}%"),
                                b.lost_hp == Some(v),
                                Edit::LostHp(v.to_string()),
                            ))
                        });
                    rows.push(
                        row![
                            field("目标已损生命%", placeholder, &range.lost_hp, Edit::LostHp),
                            text(format!("增伤 +{bonus:.1}%"))
                                .size(12)
                                .color(AMBER)
                                .font(title_font()),
                        ]
                        .spacing(6)
                        .align_y(Center)
                        .into(),
                    );
                    rows.push(presets.into());
                }
                battle::Mechanic::TargetDebuffs { per } => {
                    let auto = battle::default_debuff_count(b);
                    let count = b.target_debuffs.unwrap_or(auto).min(10);
                    let bonus = per * 100. * f64::from(count);
                    let presets = [0u8, 2, 4, 6].into_iter().fold(row![].spacing(3), |r, v| {
                        r.push(choice(
                            &format!("{v}层"),
                            b.target_debuffs == Some(v),
                            Edit::TargetDebuffs(v.to_string()),
                        ))
                    });
                    rows.push(
                        row![
                            field(
                                "目标弱化数",
                                "0–10",
                                &range.target_debuffs,
                                Edit::TargetDebuffs
                            ),
                            text(format!("增伤 +{bonus:.0}%"))
                                .size(12)
                                .color(AMBER)
                                .font(title_font()),
                        ]
                        .spacing(6)
                        .align_y(Center)
                        .into(),
                    );
                    rows.push(presets.into());
                }
                battle::Mechanic::TargetCount { per } => {
                    let count = b.target_count.unwrap_or(1).clamp(1, 4);
                    let bonus = per * 100. * f64::from(4 - count);
                    let pills = (1u8..=4).fold(row![].spacing(3), |r, n| {
                        r.push(choice(&format!("{n}人"), count == n, Edit::TargetCount(n)))
                    });
                    rows.push(
                        row![
                            text("敌方人数").size(12).color(epic::MUTED),
                            pills,
                            Space::new().width(Length::Fill),
                            text(format!("+{bonus:.0}%"))
                                .size(12)
                                .color(AMBER)
                                .font(title_font()),
                        ]
                        .spacing(5)
                        .align_y(Center)
                        .into(),
                    );
                }
                battle::Mechanic::Focus { per } => {
                    let pts = b.focus.unwrap_or(0).min(5);
                    let bonus = per * 100. * f64::from(pts);
                    let pills = (0u8..=5).fold(row![].spacing(2), |r, n| {
                        r.push(choice(&format!("{n}"), pts == n, Edit::Focus(n)))
                    });
                    rows.push(
                        row![
                            text("专注").size(12).color(epic::MUTED),
                            pills,
                            Space::new().width(Length::Fill),
                            text(format!("+{bonus:.0}%"))
                                .size(12)
                                .color(AMBER)
                                .font(title_font()),
                        ]
                        .spacing(4)
                        .align_y(Center)
                        .into(),
                    );
                }
                battle::Mechanic::Injury { factor, self_side } => {
                    let pct = b.injury.unwrap_or(0).min(50);
                    let bonus = factor * f64::from(pct);
                    let label = if self_side {
                        "自身伤口%"
                    } else {
                        "目标伤口%"
                    };
                    let presets = [0u8, 25, 50].into_iter().fold(row![].spacing(3), |r, v| {
                        r.push(choice(
                            &format!("{v}%"),
                            b.injury == Some(v),
                            Edit::Injury(v.to_string()),
                        ))
                    });
                    rows.push(
                        row![
                            field(label, "0–50", &range.injury, Edit::Injury),
                            text(format!("+{bonus:.1}%"))
                                .size(12)
                                .color(AMBER)
                                .font(title_font()),
                        ]
                        .spacing(6)
                        .align_y(Center)
                        .into(),
                    );
                    rows.push(presets.into());
                }
                battle::Mechanic::Stacks { per, max, label } => {
                    let count = b.stacks.unwrap_or(0).min(max);
                    let bonus = per * 100. * f64::from(count);
                    rows.push(stack_pills(label, count, max, format!("+{bonus:.0}%")));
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
                    let mut parts = Vec::new();
                    if atk != 0. {
                        let v = atk * 100. * f64::from(count);
                        parts.push(format!("攻{v:+.0}%"));
                    }
                    if hp != 0. {
                        let v = hp * 100. * f64::from(count);
                        parts.push(format!("血{v:+.0}%"));
                    }
                    if def != 0. {
                        let v = def * 100. * f64::from(count);
                        parts.push(format!("防{v:+.0}%"));
                    }
                    if spd != 0. {
                        let v = spd * 100. * f64::from(count);
                        parts.push(format!("速{v:+.0}%"));
                    }
                    let readout = if count == 0 {
                        "0层".to_owned()
                    } else {
                        parts.join(" ")
                    };
                    rows.push(stack_pills(label, count, max, readout));
                }
                battle::Mechanic::TargetCurrentHpRate { factor } => {
                    let lost = b.lost_hp.unwrap_or(0).min(100);
                    let current = 100u8.saturating_sub(lost);
                    let bonus = factor * f64::from(current);
                    let presets = [0u8, 30, 50, 80]
                        .into_iter()
                        .fold(row![].spacing(3), |r, v| {
                            r.push(choice(
                                &format!("损{v}%"),
                                b.lost_hp == Some(v),
                                Edit::LostHp(v.to_string()),
                            ))
                        });
                    rows.push(
                        row![
                            field("目标已损生命%", "0", &range.lost_hp, Edit::LostHp),
                            text(format!("余{current}% · +{bonus:.1}%"))
                                .size(12)
                                .color(AMBER)
                                .font(title_font()),
                        ]
                        .spacing(6)
                        .align_y(Center)
                        .into(),
                    );
                    rows.push(presets.into());
                }
                battle::Mechanic::SelfState { label, bonus, .. } => {
                    let tag = if bonus > 0. {
                        format!("{label} · +{:.0}%", bonus * 100.)
                    } else {
                        label.to_owned()
                    };
                    let active = b.self_state
                        || (matches!(hero.id.as_str(), "c1028" | "c3131") && b.has(12));
                    rows.push(choice(&tag, active, Edit::SelfState).into());
                }
                battle::Mechanic::TargetState { label, bonus } => {
                    let tag = format!("{label} · +{:.0}%", bonus * 100.);
                    rows.push(choice(&tag, b.target_state, Edit::TargetState).into());
                }
                battle::Mechanic::FullResource { label, inc, rate } => {
                    let tag = if inc > 0. {
                        format!("{label} · +{:.0}%", inc * 100.)
                    } else if rate > 0. {
                        format!("{label} · 倍率 +{rate:.2}")
                    } else {
                        label.to_owned()
                    };
                    rows.push(choice(&tag, b.full_spirit, Edit::FullSpirit).into());
                }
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
                    let presets =
                        [0u8, need_lost, 99]
                            .into_iter()
                            .fold(row![].spacing(3), |r, v| {
                                r.push(choice(
                                    &format!("{v}%"),
                                    b.self_lost_hp == Some(v),
                                    Edit::SelfLostHp(v.to_string()),
                                ))
                            });
                    rows.push(
                        row![
                            field("自身已损生命%", "0", &range.self_lost_hp, Edit::SelfLostHp),
                            motion::change(
                                active,
                                0,
                                text(readout).size(12).color(AMBER).font(title_font())
                            ),
                        ]
                        .spacing(6)
                        .align_y(Center)
                        .into(),
                    );
                    rows.push(presets.into());
                }
                battle::Mechanic::TargetShield { bonus, pen } => {
                    let tag = if pen > 0. {
                        format!("目标有护盾 · 穿透 {:.0}%", pen * 100.)
                    } else {
                        format!("目标有护盾 · +{:.0}%", bonus * 100.)
                    };
                    rows.push(choice(&tag, b.target_shield, Edit::TargetShield).into());
                }
                battle::Mechanic::TargetLowHp { bonus } => {
                    rows.push(
                        choice(
                            &format!("目标生命 <30% · +{:.0}%", bonus * 100.),
                            b.target_low_hp,
                            Edit::TargetLowHp,
                        )
                        .into(),
                    );
                }
                battle::Mechanic::TargetElement { bonus, label } => {
                    rows.push(
                        choice(
                            &format!("{label} · +{:.0}%", bonus * 100.),
                            b.target_element,
                            Edit::TargetElement,
                        )
                        .into(),
                    );
                }
                battle::Mechanic::TargetSleep { bonus } => {
                    rows.push(
                        choice(
                            &format!("目标处于睡眠 · +{:.0}%", bonus * 100.),
                            b.sleeping,
                            Edit::Sleeping,
                        )
                        .into(),
                    );
                }
                battle::Mechanic::TargetTaunt { bonus } => {
                    rows.push(
                        choice(
                            &format!("目标被挑衅 · +{:.0}%", bonus * 100.),
                            b.taunted,
                            Edit::Taunted,
                        )
                        .into(),
                    );
                }
                battle::Mechanic::StatDiff {
                    stat,
                    self_higher,
                    base_pen,
                    pen_per,
                    max_pen,
                    inc_per,
                    max_inc,
                    label,
                } => {
                    let readout = if let Some(target) = b.target_stat {
                        let diff = if self_higher {
                            eff_stats[stat] - f64::from(target)
                        } else {
                            f64::from(target) - eff_stats[stat]
                        };
                        if pen_per > 0. {
                            let pen = (base_pen + pen_per * diff.max(0.)).clamp(base_pen, max_pen);
                            format!("穿透 {:.1}%", pen * 100.)
                        } else {
                            let inc = (inc_per * diff.max(0.)).clamp(0., max_inc);
                            format!("增伤 +{:.1}%", inc * 100.)
                        }
                    } else {
                        "填入生效".to_owned()
                    };
                    rows.push(
                        row![
                            field(label, "数值", &range.target_stat, Edit::TargetStat),
                            motion::change(
                                b.target_stat,
                                0,
                                text(readout).size(12).color(AMBER).font(title_font())
                            ),
                        ]
                        .spacing(6)
                        .align_y(Center)
                        .into(),
                    );
                }
            }
        }
        if target_hp_ratio > 0. {
            let bonus = target_hp_ratio * f64::from(b.target_hp.unwrap_or(0));
            let presets = [10000u32, 20000, 30000]
                .into_iter()
                .fold(row![].spacing(3), |r, v| {
                    r.push(choice(
                        &format!("{}k", v / 1000),
                        b.target_hp == Some(v),
                        Edit::TargetHp(v.to_string()),
                    ))
                });
            rows.push(
                row![
                    field("目标最大生命", "0", &range.target_hp, Edit::TargetHp),
                    text(format!("+{bonus:.0}"))
                        .size(12)
                        .color(AMBER)
                        .font(title_font()),
                ]
                .spacing(6)
                .align_y(Center)
                .into(),
            );
            rows.push(presets.into());
        }
        if target_spd_inc > 0. {
            let readout = if let Some(spd) = b.target_stat {
                format!("增伤 +{:.1}%", target_spd_inc * 100. * f64::from(spd))
            } else {
                "填入生效".to_owned()
            };
            rows.push(
                row![
                    field("目标速度", "数值", &range.target_stat, Edit::TargetStat),
                    motion::change(
                        b.target_stat,
                        0,
                        text(readout).size(12).color(AMBER).font(title_font())
                    ),
                ]
                .spacing(6)
                .align_y(Center)
                .into(),
            );
        }
        match (hero.id.as_str(), focus) {
            ("c1109", 3) => {
                rows.push(choice("斗志已满（额外穿透）", b.full_spirit, Edit::FullSpirit).into());
            }
            ("c2038", 3) => rows.push(
                row![
                    choice("目标晕眩 · 100%穿透", b.stunned, Edit::Stunned),
                    choice("目标睡眠", b.sleeping, Edit::Sleeping)
                ]
                .spacing(4)
                .into(),
            ),
            ("c2103", 1) if b.soulburn && equipped.is_some_and(|(_, index, _)| index == 1) => {
                rows.push(choice("首次烧魂", b.first_burn, Edit::FirstBurn).into());
            }
            ("c1162", 2) => rows.push(field(
                "前排队友生命",
                "0",
                &range.ally_health,
                Edit::AllyHealth,
            )),
            _ => {}
        }
        if hero.id == "c1189" {
            let stacks = row![]
                .extend(form_effect_icon("毒雾").map(Into::into))
                .push(field(
                    "毒雾叠层",
                    "0–20",
                    &range.poison_mist,
                    Edit::PoisonMist,
                ))
                .align_y(Center)
                .spacing(4)
                .width(Length::Fill);
            let bonus = text(format!("攻击力 +{}", u32::from(b.poison_mist) * 350))
                .color(AMBER)
                .size(12)
                .font(title_font());
            rows.push(row![stacks, bonus].align_y(Center).spacing(6).into());
        }
        if hero.id == "c1089" && focus == 3 {
            rows.push(field(
                "我军最高攻击力",
                "必填",
                &range.ally_attack,
                Edit::AllyAttack,
            ));
            rows.push(choice("目标被挑衅 · +80%", b.taunted, Edit::Taunted).into());
        }
        rows
    }
}

fn field<'a>(
    label: &'static str,
    placeholder: &'static str,
    value: &'a str,
    edit: fn(String) -> Edit,
) -> Element<'a, Message> {
    row![
        text(label).size(12).color(epic::MUTED),
        motion::input(
            text_input(placeholder, value)
                .on_input(move |input| event(edit(input)))
                .size(12)
                .padding(4)
                .style(epic::input_style)
        )
    ]
    .align_y(Center)
    .spacing(3)
    .width(Length::Fill)
    .into()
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
