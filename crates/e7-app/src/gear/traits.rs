use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tag {
    Damage,
    Tank,
    Support,
    Control,
    Attack,
    Health,
    Defense,
    Speed,
    Crit,
    Guaranteed,
    NonCrit,
    BurnBomb,
    HealthCycle,
    BulkCycle,
    DamageCycle,
    Opener,
    Cycling,
    Slow,
    Accuracy,
    Resistance,
    Dual,
    Prefer(usize),
    Skill(u8),
    Heal(u8),
    Shield(u8),
    Reference(u8),
    Link(Link),
}

pub type Tags = BTreeSet<Tag>;

impl Tag {
    pub fn label(self) -> &'static str {
        match self {
            Self::Damage => "输出",
            Self::Tank => "承伤",
            Self::Support => "辅助",
            Self::Control => "控制",
            Self::Attack => "攻击",
            Self::Health => "生命",
            Self::Defense => "防御",
            Self::Speed => "速度",
            Self::BurnBomb => "出血烧伤炸弹",
            Self::HealthCycle => "生命×速度",
            Self::BulkCycle => "坦度×速度",
            Self::DamageCycle => "输出×速度",
            Self::Crit => "双暴",
            Self::Guaranteed => "只堆暴伤",
            Self::NonCrit => "不堆双暴",
            Self::Opener => "抢一速",
            Self::Cycling => "高速循环",
            Self::Slow => "不堆速度",
            Self::Accuracy => STAT_NAMES[6],
            Self::Resistance => STAT_NAMES[7],
            Self::Dual => STAT_NAMES[8],
            Self::Prefer(i) => SETS.get(i).map_or("未知套装", |s| s.1),
            Self::Skill(_) => "伤害",
            Self::Heal(_) => "治疗",
            Self::Shield(_) => "防护罩",
            Self::Reference(i) => LABELS.get(i as usize).copied().unwrap_or("参考"),
            Self::Link(link) => link.blend.name(),
        }
    }

    pub fn excludes(self, stat: usize) -> bool {
        matches!(
            (self, stat),
            (Self::Slow, 3) | (Self::NonCrit, 4 | 5) | (Self::Guaranteed, 4)
        )
    }
    pub fn uses_skill(self, n: u8) -> bool {
        match self {
            Self::Skill(slot) => slot == n,
            Self::Link(link) => link.uses_skill(n),
            _ => false,
        }
    }

    // 保持历史方案原评分，直到用户明确编辑或移除这组联动。
    pub fn as_link(self) -> Option<Link> {
        let factors = match self {
            Self::Link(link) => return Some(link),
            Self::HealthCycle => (1 << 1) | (1 << 3),
            Self::BulkCycle => (1 << 9) | (1 << 3),
            Self::DamageCycle => (1 << 11) | (1 << 3),
            Self::BurnBomb => 1 | (1 << 6),
            _ => return None,
        };
        Some(Link {
            factors,
            ..Default::default()
        })
    }

    fn requires(self, stat: usize) -> bool {
        match self {
            Self::Reference(i) => i as usize == stat,
            Self::Link(link) => {
                // 只堆暴伤时仍能按必暴计算期望；显式选择暴击率才冲突。
                if stat == 4 {
                    link.contains(4)
                } else {
                    link.attributes() & (1 << stat) != 0
                }
            }
            _ => false,
        }
    }

    pub fn conflicts(self, other: Self) -> bool {
        use Tag::*;
        if self == other {
            return false;
        }
        if let (Link(a), Link(b)) = (self, other) {
            return a.factors == b.factors && a.blend == b.blend;
        }
        (3..=5)
            .any(|i| self.excludes(i) && other.requires(i) || other.excludes(i) && self.requires(i))
            || matches!(
                (self, other),
                (Crit | Guaranteed | NonCrit, Crit | Guaranteed | NonCrit)
                    | (Opener | Cycling | Slow, Opener | Cycling | Slow)
                    | (Slow, Speed | HealthCycle | BulkCycle | DamageCycle)
                    | (Speed | HealthCycle | BulkCycle | DamageCycle, Slow)
                    | (Slow, Prefer(3))
                    | (Prefer(3), Slow)
                    | (NonCrit | Guaranteed, Prefer(4))
                    | (Prefer(4), NonCrit | Guaranteed)
                    | (NonCrit, Prefer(6))
                    | (Prefer(6), NonCrit)
            )
    }
}

// 一次搜索只编译一次组合，热路径不解析词条、也不分配内存。
pub(super) struct Profile {
    pub custom: bool,
    damage: [f64; 4],
    bulk: f64,
    linear: Stats,
    pub crit: bool,
    pub damage_only: bool,
    health_cycle: bool,
    bulk_cycle: bool,
    damage_cycle: bool,
    links: Vec<Link>,
    targets: Vec<(usize, f64)>,
}

impl Profile {
    pub fn new(goal: &Goal, hero: &Hero) -> Self {
        use Tag::*;
        let tags = &goal.tags;
        let has = |t| tags.contains(&t);
        let mut growth = [Attack, Health, Defense, Speed].map(|t| u8::from(has(t)) as f64);
        let explicit = growth.iter().sum::<f64>() > 0.;
        let mut output = has(Damage);
        let roles = [Damage, Tank, Support, Control]
            .into_iter()
            .filter(|t| has(*t))
            .count();
        // 单独选择成长即按该项输出；辅助/承伤的成长只增加对应面板，不乘暴伤。
        output |= roles == 0 && explicit;
        if (output || has(DamageCycle)) && !explicit {
            growth[match hero.scaling.as_str() {
                "生命" => 1,
                "防御" => 2,
                "速度" if !has(Slow) => 3,
                _ => 0,
            }] = 1.;
        }
        let share = 1. / roles.max(1) as f64;
        let mut linear = [0.; 9];
        let mut bulk = 0.;
        if has(Tank) {
            bulk += 110. * share;
        }
        if has(Support) {
            bulk += 50. * share;
            linear[3] += 0.4 * share;
            linear[7] += 0.2 * share;
        }
        if has(Control) {
            linear[3] += 0.48 * share;
            linear[6] += 0.36 * share;
        }
        let count = growth.iter().sum::<f64>().max(1.);
        let mut damage = [0.; 4];
        for (i, scale) in [4000., 22000., 2000., 250.].into_iter().enumerate() {
            if output || has(DamageCycle) {
                damage[i] = growth[i] * share * 50. / (count * scale);
            } else {
                linear[i] += growth[i] * 55. / (count * scale);
            }
        }
        // 状态伤害单独看攻击、命中，不吃直伤的双暴乘区。
        if has(BurnBomb) {
            linear[0] += 0.016;
            linear[6] += 0.18;
        }
        if has(Opener) {
            linear[3] += 2.;
        }
        if has(Cycling) {
            linear[3] += 0.55;
        }
        if has(Accuracy) {
            linear[6] += 0.35;
        }
        if has(Resistance) {
            linear[7] += 0.35;
        }
        if has(Dual) {
            linear[8] += 1.5;
        }
        let damage_only = has(Guaranteed)
            || (hero.crit_damage_only && (!has(Crit) || hero.crit_rate_score_cap() == 0.));
        let crit = hero.crit
            && !has(NonCrit)
            && (has(Crit)
                || has(Guaranteed)
                || ((output || has(DamageCycle))
                    && (goal.style.is_some() || hero.crit_needed() || hero.id == "c1133")));
        if crit && !output && !has(DamageCycle) {
            if !damage_only {
                linear[4] = 0.55;
            }
            linear[5] = 0.4;
        }
        let mut links = Vec::new();
        let mut targets = Vec::new();
        for &tag in tags {
            match tag {
                Link(link) if link.valid() && link.available(hero) => links.push(link),
                Reference(i) => {
                    if let Some(target) = hero.reference(goal.reference_build, i as usize) {
                        targets.push((i as usize, target));
                    }
                }
                Heal(_) | Shield(_) => {
                    if let Some(i) = hero.sustain_stat(tag) {
                        linear[i] += 60. / [4000., 22000., 2000.][i];
                    }
                }
                _ => (),
            }
        }
        Self {
            links,
            targets,
            custom: roles > 0 || explicit,
            damage,
            bulk,
            linear,
            crit,
            damage_only,
            health_cycle: has(HealthCycle),
            bulk_cycle: has(BulkCycle),
            damage_cycle: has(DamageCycle),
        }
    }

    pub fn apply(&self, mask: &mut [bool; 9]) {
        if self.custom {
            *mask = [false; 9];
        }
        for (i, flag) in mask.iter_mut().enumerate() {
            *flag |= self.linear[i] > 0. || (i < 4 && self.damage[i] > 0.);
        }
        if self.bulk > 0. || self.bulk_cycle {
            mask[1] = true;
            mask[2] = true;
        }
        mask[1] |= self.health_cycle;
        mask[3] |= self.health_cycle || self.bulk_cycle || self.damage_cycle;
        if self.crit {
            mask[4] = !self.damage_only;
            mask[5] = true;
        }
        for &(i, _) in &self.targets {
            mask[i] = true;
        }
        for link in &self.links {
            let attrs = link.attributes();
            for (i, on) in mask.iter_mut().enumerate() {
                *on |= attrs & (1 << i) != 0;
            }
        }
    }

    pub fn value(&self, s: Stats, cap: f64, skills: [Option<f64>; 3]) -> f64 {
        let crit = if !self.crit {
            1.
        } else if self.damage_only {
            s[5] / 100.
        } else {
            1. + (s[4] + 100. - cap).clamp(0., 100.) * (s[5] - 100.) / 10000.
        };
        let power = (0..4).map(|i| self.damage[i] * s[i]).sum::<f64>();
        // 联动是归一化的配装指标，并非游戏技能倍率。
        let speed = s[3] / 200.;
        let ehp = s[1] * (1. + s[2] / 300.) / 85000.;
        let mut value = power * crit + (0..9).map(|i| self.linear[i] * s[i]).sum::<f64>();
        if self.bulk > 0. {
            value += self.bulk * ehp.sqrt();
        }
        if self.health_cycle {
            value += 50. * s[1] / 22000. * speed;
        }
        if self.bulk_cycle {
            value += 50. * ehp * speed;
        }
        if self.damage_cycle {
            value += power * crit * speed;
        }
        for link in &self.links {
            value += link.score(s, cap, self.damage_only, skills);
        }
        for &(i, target) in &self.targets {
            value += 80. * (s[i] / target).clamp(0., 1.);
        }
        value
    }
}
