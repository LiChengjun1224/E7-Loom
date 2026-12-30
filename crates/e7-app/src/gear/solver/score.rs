use super::*;

/// 界面复用求解时的分项；CLI 和 MCP 仍输出原来的明细字符串。
#[derive(Debug, Clone, Default, Serialize)]
#[serde(transparent)]
pub struct ScoreDetail {
    text: String,
    #[serde(skip)]
    pub(crate) parts: Score,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Score {
    pub(crate) total: f64,
    pub(crate) target: f64,
    pub(crate) weighted: f64,
    pub(crate) manual_weights: bool,
    pub(crate) growth: f64,
    pub(crate) growth_mask: [bool; 9],
    pub(crate) useful: [bool; 9],
    pub(crate) damage_cap: f64,
    pub(crate) conversion: Option<(usize, usize, f64, f64)>,
    pub(crate) threshold: f64,
    pub(crate) turn: f64,
    pub(crate) crit_shortfall: f64,
    pub(crate) excess_crit: [f64; 2],
    pub(crate) dual_overflow: f64,
    pub(crate) cap: f64,
}

impl Score {
    pub(super) fn into_detail(self, hero: &Hero) -> ScoreDetail {
        ScoreDetail {
            text: self.detail(hero),
            parts: self,
        }
    }

    pub(crate) fn shortfall_penalty(&self) -> f64 {
        100. * (1. - crit_deviation_factor(self.crit_shortfall, 0., 0.))
    }

    pub(crate) fn overflow_penalty(&self) -> f64 {
        let [rate, damage] = self.excess_crit;
        100. * (1. - crit_deviation_factor(0., rate, damage))
    }

    pub(super) fn detail(&self, hero: &Hero) -> String {
        let mut lines = vec![format!(
            "总计 {:.1} 分（按装备带来的属性提升评分）",
            self.total
        )];
        if self.target != 0. {
            lines.push(format!("配装目标收益 {:.2}，优先于属性权重", self.target));
        }
        if self.manual_weights {
            lines.push(format!("权重收益 {:.2}，同分时优先成套", self.weighted));
        }
        if self.growth > 0. {
            let attrs = (0..9)
                .filter(|&i| self.growth_mask[i])
                .map(|i| LABELS[i])
                .collect::<Vec<_>>()
                .join("、");
            lines.push(format!("核心属性加分 +{:.1}（{attrs}）", self.growth));
        }
        if let Some((source, dest, delta, points)) = self.conversion {
            let recipient = if source == dest { "后排队友" } else { "" };
            let unit = if dest >= 4 { "%" } else { "" };
            lines.push(format!(
                "被动转化：装备{}转为{recipient}{}{delta:+.1}{unit}，加分 {points:+.1}",
                LABELS[source], LABELS[dest]
            ));
        }
        if self.turn > 0. {
            lines.push("暴击率达标（触发额外回合）+3".into());
        }
        if self.threshold != 0. {
            if let Some((_, target, label)) = hero.stat_threshold() {
                lines.push(format!(
                    "{label}达到 {target:.0}，加分 +{:.1}",
                    self.threshold
                ));
            }
        } else if let Some((_, target, label)) = hero.stat_threshold() {
            lines.push(format!("{label}不足 {target:.0}，扣 5%"));
        }
        if self.cap < 100. && self.cap > 0. && self.crit_shortfall == 0. {
            lines.push(format!("本英雄暴击率计分上限为 {}%", self.cap));
        }
        if self.crit_shortfall > 0. {
            lines.push(format!(
                "暴击率不满 {}%（差 {:.1}%），扣 {:.2}%",
                self.cap,
                self.crit_shortfall,
                self.shortfall_penalty()
            ));
        }
        let [rate, damage] = self.excess_crit;
        if rate + damage > 0. {
            let mut parts = Vec::new();
            if rate > 0. {
                parts.push(format!("暴击率溢出 {rate:.1}%"));
            }
            if damage > 0. {
                parts.push(format!("暴击伤害溢出 {damage:.1}%"));
            }
            lines.push(format!(
                "{}，扣 {:.2}%",
                parts.join("、"),
                self.overflow_penalty()
            ));
        }
        if self.dual_overflow < 1. {
            lines.push(format!(
                "夹攻率溢出，扣 {:.2}%",
                (1. - self.dual_overflow) * 100.
            ));
        }
        if let Some(note) = hero.scoring_note() {
            lines.push(format!("机制提示：{note}"));
        }
        lines.join("\n")
    }
}

const CRIT_DEVIATION_STEP: f64 = 2.5;
const CRIT_DEVIATION_BASE: f64 = 0.01;
pub(super) const CRIT_DEVIATION_RATIO: f64 = 1.22;

/// 双暴偏离标准点的指数惩罚负担：基础扣分极少，每超 2.5% 惩罚增量按指数级放大。
pub(super) fn crit_deviation_burden(delta: f64) -> f64 {
    if delta <= 0. {
        return 0.;
    }
    let steps = (delta / CRIT_DEVIATION_STEP).min(120.);
    CRIT_DEVIATION_BASE * (CRIT_DEVIATION_RATIO.powf(steps) - 1.)
}

pub(super) fn crit_deviation_factor(shortfall: f64, excess_rate: f64, excess_damage: f64) -> f64 {
    1. / (1.
        + crit_deviation_burden(shortfall)
        + crit_deviation_burden(excess_rate)
        + crit_deviation_burden(excess_damage))
}

#[cfg(test)]
pub(super) fn effective_scorer<'a>(
    goal: &Goal,
    hero: &'a Hero,
    base: Stats,
    inventory: Option<&'a Inventory>,
) -> impl Fn(Stats, &[u8; 24], bool) -> f64 + use<'a> {
    let score = score_parts(goal, hero, base, inventory);
    move |stats, counts, complete| score(stats, counts, complete).total
}

pub(super) fn score_parts<'a>(
    goal: &Goal,
    hero: &'a Hero,
    mut base: Stats,
    inventory: Option<&'a Inventory>,
) -> impl Fn(Stats, &[u8; 24], bool) -> Score + use<'a> {
    let style = goal.style.unwrap_or_else(|| hero.recommended());
    let cap = goal.score_cap(hero);
    let starting = base;
    base[4] = base[4].min(cap);
    let units = [
        hero.base[0] * 0.08,
        hero.base[1] * 0.08,
        hero.base[2] * 0.08,
        4.,
        5.,
        7.,
        8.,
        8.,
        UNITY_BONUS,
    ];
    let core = goal.core_attributes(hero);
    let weights: Stats = std::array::from_fn(|i| f64::from(goal.weights[i]) / units[i].max(1.));
    let factors: Stats =
        // 每次等价强化保留少量基础收益，手动纳入的非主攻属性也有价值。
        std::array::from_fn(|index| {
            let weight = f64::from(goal.weights[index]);
            let tier = if core[index] && weight == 0. { 0.5 } else { 0.25 };
            (tier + weight) / units[index].max(1.)
        });
    let useful = goal.effective_attributes(hero);
    let automatic = goal.style.is_none();
    let manual_weights = goal.has_active_weights(&useful);
    let profile = (!goal.tags.is_empty()).then(|| traits::Profile::new(goal, hero));
    let style_crit = if automatic {
        hero.crit_needed() && !hero.crit_damage_only
    } else {
        matches!(
            style,
            Style::Damage
                | Style::Fast
                | Style::Bruiser
                | Style::Defense
                | Style::Counter
                | Style::Drain
        )
    };
    let mut needs_crit = profile.as_ref().map_or(style_crit, |p| {
        (p.crit && !p.damage_only) || (!p.custom && style_crit)
    }) || goal.tags.contains(&Tag::Reference(4));
    let custom = profile.as_ref().is_some_and(|p| p.custom);
    let value = move |profile: &Option<traits::Profile>, stats: Stats, skills: [Option<f64>; 3]| {
        match profile {
            None => style.score(stats, hero, automatic, cap),
            Some(p) if p.custom => p.value(stats, cap, skills),
            Some(p) => style.score(stats, hero, automatic, cap) + p.value(stats, cap, skills),
        }
    };
    // 每个槽位只算一次，单项偏好与任意数量的联动共享同一份期望伤害。
    let mut starts = [None; 3];
    let skills: Vec<_> = (1..=3)
        .filter_map(|n| {
            if !goal.tags.iter().any(|t| t.uses_skill(n)) {
                return None;
            }
            let formula = goal.equipped_formula(hero, n, inventory)?.expected();
            needs_crit |= formula.crit() && hero.skill_crit_chance(n, 0.) < 100.;
            let initial = formula.score(starting, false, 0, false);
            let idx = usize::from(n - 1);
            let unit = initial.max(1000.);
            starts[idx] = Some(initial / unit);
            Some((
                idx,
                formula,
                initial,
                unit,
                goal.tags.contains(&Tag::Skill(n)),
            ))
        })
        .collect();
    let needs_crit = (needs_crit || goal.damage_skill.is_some() || hero.id == "c2181")
        && useful[4]
        && useful[5]
        && !(hero.id == "c2188" && goal.battle.alternate);
    let baseline = value(&profile, base, starts);
    let explicit = goal.has_build_target();
    // 仅指定辅助标签时让标签自身决定目标收益，避免角色自动流派淹没手动选择。
    // 高速循环保留角色本职与速度的平衡，抢一速则由搜索器直接比较实战面板速度。
    let tags_only = automatic && !custom && !goal.tags.contains(&Tag::Cycling);
    let target_base = if tags_only {
        profile.as_ref().map_or(0., |p| p.value(base, cap, starts))
    } else {
        0.
    };
    let alternate = goal.battle.alternate;
    let selected_skill = !skills.is_empty() || goal.damage_skill.is_some();
    let auto_fit = automatic && !custom && !selected_skill;
    let growth: Stats = std::array::from_fn(|i| {
        if auto_fit
            && useful[i]
            && goal.weights[i] == 0
            && !goal.tags.iter().any(|t| {
                matches!(t, Tag::Heal(_) | Tag::Shield(_)) && hero.sustain_stat(*t) == Some(i)
            })
        {
            hero.growth[i] / units[i].max(1.)
        } else {
            0.
        }
    });
    let non_crit = !hero.crit;
    let guaranteed_crit = hero.crit_damage_only && cap == 0.;
    let rate_target = if non_crit || guaranteed_crit {
        Some(0.)
    } else if useful[4] && cap > 0. {
        Some(cap)
    } else {
        // 不需要暴击的角色/方案同样要惩罚超出 100% 硬上限的无效暴击溢出。
        Some(CRIT_CAPS[0])
    };
    let cd_limit: f64 = if useful[5] {
        hero.crit_damage_score_cap(goal.battle)
    } else if hero.id == "c2181" {
        175.
    } else if hero.id == mechanics::BLUE_BLOOD_RAVI {
        280.
    } else {
        350.
    };
    let cd_target_base = if non_crit { Some(0.) } else { Some(cd_limit) };
    let twins = hero.id == "c2185"
        && (alternate || skills.iter().any(|s| s.0 == 2) || goal.damage_skill == Some(3));
    let rule = hero.conversion(twins).filter(|&(source, dest, _)| {
        useful[source] && (auto_fit || useful[dest]) && !(selected_skill && matches!(dest, 0 | 5))
    });
    // 青血萝菲的暴击成长只表示配装偏好，S3 额外回合由消灭目标触发。
    let trigger =
        hero.id != mechanics::BLUE_BLOOD_RAVI && hero.growth[4] > 0. && auto_fit && useful[4];
    let growth_mask = growth.map(|weight| weight != 0.);
    // 只比装备给本英雄带来的增益。裸面板、刻印和神器不抬高分母。
    // 传入未封顶合计值：先拆出生效面板和溢出，双暴偏离标准点按指数级扣分；
    // 排除项既不进乘区也不加权。
    move |raw: Stats, counts: &[u8; 24], complete| {
        let (panel, overflow) = split_stats(raw);
        let mut stats = panel;
        let dual_overflow = 1. / (1. + overflow.dual_attack.max(0.) * 0.01);
        let threshold = if hero
            .stat_threshold()
            .is_some_and(|(idx, target, _)| stats[idx] >= target)
        {
            3.
        } else {
            0.
        };
        let cd_target =
            cd_target_base.map(|limit| if twins { limit - stats[3] * 0.3 } else { limit });
        let excess_crit = [
            rate_target.map_or(0., |target| (raw[4] - starting[4].max(target)).max(0.)),
            cd_target.map_or(0., |target| (raw[5] - starting[5].max(target)).max(0.)),
        ];
        stats[4] = stats[4].min(cap);
        if let Some(target) = cd_target {
            stats[5] = stats[5].min(target.max(base[5]));
        }
        // 单件预排和未穿齐的中间组合仍可能补满暴击，不能提前压掉暴击件。
        let crit_shortfall = rate_target
            .filter(|&target| complete && needs_crit && raw[4] < target && raw[4] > starting[4])
            .map_or(0., |target| target - raw[4]);
        let multiplier = hero.score_multiplier(stats)
            * dual_overflow
            * crit_deviation_factor(crit_shortfall, excess_crit[0], excess_crit[1]);
        // 套装面板已计入 raw，战斗效果由技能公式处理。偏好只参与同分排序。
        let turn = if trigger && stats[4] >= cap && starting[4] < cap {
            3.
        } else {
            0.
        };
        let mut extra = threshold + turn;
        let mut weighted = 0.;
        for i in 0..stats.len() {
            if useful[i] {
                // 期望伤害已经包含暴击概率，只校正独立的暴伤词条分。
                let mut gain = stats[i] - base[i];
                if i == 5 && needs_crit && gain > 0. {
                    gain *= (stats[4] + 100. - cap).clamp(0., 100.) / 100.;
                }
                extra += gain * factors[i];
                // 同一强化档为一个单位，保留小数。0 权重只在综合分中保留基础价值。
                weighted += gain * weights[i];
            } else {
                stats[i] = base[i];
            }
        }
        let mut skill_gain = 0.;
        let mut values = [None; 3];
        let mut skill_stats = stats;
        // 计分上限不等于战斗上限。形态、血量、暴击抗性和技能各自的增益由公式处理。
        // 排除的属性仍取起始面板，不能因偏好封顶而降低裸装技能伤害。
        if !skills.is_empty() {
            for i in [4, 5] {
                skill_stats[i] = if useful[i] { panel[i] } else { starting[i] };
            }
        }
        for &(idx, formula, start, unit, standalone) in &skills {
            let damage = formula.score(
                skill_stats,
                counts[13] >= 2,
                counts[17] / 2,
                counts[11] >= 4,
            );
            values[idx] = Some(damage / unit);
            if standalone {
                skill_gain += 40. * (damage - start) / unit;
            }
        }
        let growth = (0..9)
            .map(|i| (stats[i] - base[i]) * growth[i])
            .sum::<f64>();
        let conversion = rule.and_then(|(source, dest, ratio)| {
            let mut delta = (stats[source] - base[source]) * ratio;
            if dest == 5 {
                delta = delta.min((cd_limit - stats[5] - base[source] * ratio).max(0.));
            }
            (delta != 0.).then(|| (source, dest, delta, 0.5 * delta / units[dest]))
        });
        let points = conversion.map_or(0., |(_, _, _, points)| points);
        let gain = value(&profile, stats, values) - baseline;
        let target = if !explicit {
            0.
        } else if tags_only {
            profile
                .as_ref()
                .map_or(0., |p| p.value(stats, cap, values) - target_base)
        } else {
            gain
        };
        let total = (gain + skill_gain + extra + growth + points).max(0.) * multiplier;
        Score {
            target: target + skill_gain,
            weighted: if manual_weights { weighted } else { total },
            manual_weights,
            total,
            growth,
            growth_mask,
            useful,
            damage_cap: if useful[5] {
                cd_target.unwrap_or_default()
            } else {
                0.
            },
            conversion,
            threshold,
            turn,
            crit_shortfall,
            excess_crit,
            dual_overflow,
            cap: if useful[4] { cap } else { 0. },
        }
    }
}
