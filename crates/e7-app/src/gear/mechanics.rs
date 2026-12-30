use super::{Goal, Hero, Stats, battle::Battle};

// 仅含面板之外的机制。常驻被动（例如莉莉亚斯）已在面板计算，不能重复加成。
// 核对 https://epic7tools.dev/heroes/{zahhak,zio,disciplinary-prefect-aria}/ 技能描述。
const ZAHHAK: &str = "c1119";
const ZIO: &str = "c1133";
const PREFECT_ARIA: &str = "c2129";
const ABYSSAL_YUFINE: &str = "c2016";
const NOTOS: &str = "c2181";
pub(super) const BLUE_BLOOD_RAVI: &str = "c5019";

impl Hero {
    /// 有效分认可的面板暴击率上限。智武按获得神威后的主力输出计算；
    /// 青血的演舞萝菲按 S2 冰封之血回合开始自带 +50% 暴击率提升计算。
    pub fn crit_rate_score_cap(&self) -> f64 {
        if !self.crit || (self.crit_damage_only && self.id != PREFECT_ARIA) {
            return 0.;
        }
        match self.id.as_str() {
            ZAHHAK | ZIO | NOTOS | BLUE_BLOOD_RAVI => 50.,
            _ => 100.,
        }
    }

    /// 有效分认可的面板暴击伤害上限（游戏上限 350%）。
    /// 青血的演舞萝菲 S2 冰封之血自带 +70% 暴伤提升，面板 280% 即满，不与战斗开关重复扣减。
    pub(crate) fn crit_damage_score_cap(&self, battle: Battle) -> f64 {
        match self.id.as_str() {
            NOTOS => 175.,
            BLUE_BLOOD_RAVI => 280.,
            _ if battle.has(6) && self.id != "c2128" => 280.,
            _ => 350.,
        }
    }

    /// 需要达标的面板属性门槛：(属性索引, 目标数值, 中文属性名)。
    pub(crate) fn stat_threshold(&self) -> Option<(usize, f64, &'static str)> {
        match self.id.as_str() {
            ABYSSAL_YUFINE => Some((2, 2000., "防御")),
            BLUE_BLOOD_RAVI => Some((1, 25000., "生命")),
            _ => None,
        }
    }

    /// 技能编号从 1 开始；只对伤害公式可暴击的命中使用。额外暴击由技能提供。
    pub fn skill_crit_chance(&self, slot: u8, panel_rate: f64) -> f64 {
        if !self.crit {
            return 0.;
        }
        match (self.id.as_str(), slot) {
            (ZIO, 3) => 0.,
            (PREFECT_ARIA | "c3121", 3) | ("c2009", 1 | 3) => 100.,
            (PREFECT_ARIA, _) => panel_rate,
            (ZAHHAK, 1 | 3) | (ZIO, 1) => panel_rate + 50.,
            _ if self.crit_damage_only => 100.,
            _ => panel_rate,
        }
    }

    pub fn scoring_note(&self) -> Option<&'static str> {
        if !self.crit {
            return Some("无法暴击，增加暴击率或暴击伤害按溢出扣分");
        }
        Some(match self.id.as_str() {
            ZAHHAK => "S1、S3 自带 50% 暴击率，面板暴击率 50% 即满暴",
            ZIO => {
                "先手按速度和效果命中评分，S3 无法暴击；神威 S1 自带 50% 暴击率，输出向面板暴击率 50% 即满暴"
            }
            PREFECT_ARIA => {
                "S3 与体罚命中必暴，普通 S1 按面板暴击率计算。每 10,000 点最大生命值提供 65% 效果抗性"
            }
            ABYSSAL_YUFINE => {
                "心理阴影生效前防御力达到 2000 时，攻击力和速度提升效果翻倍。未达标时扣5%，达标奖励 3 分"
            }
            "c1179" => "无法恢复生命值，吸血套无收益。烧伤与激爆重视攻击力和效果命中",
            "c3032" => "发动夹攻时全队速攻值提升 25%，额外奖励夹攻率",
            "c1019" => "命中必暴，暴击伤害有效。最大生命值的 8% 转为攻击力",
            "c2131" => "最大生命值的 8% 转为攻击力，也影响治疗",
            "c2048" => "每 1 点效果命中转为 9 点攻击力",
            "c2128" => {
                "首次战斗开始时，额外获得相当于攻击力 40% 的防御力，攻击力不减少。自身不受强化效果和弱化效果影响"
            }
            "c3123" | "c4123" => {
                "首次战斗开始时，后排队友获得自身效果抗性的 100%，自身效果抗性不变"
            }
            "c2185" => "速度的 30% 转为里安娜效果命中或路西艾拉暴击伤害，暴击伤害最高 350%",
            NOTOS => {
                "斗神使自身所有能力值翻倍，面板暴击率 50%、暴击伤害 175% 即满。决斗圣域中所有英雄不应用强化效果和弱化效果"
            }
            BLUE_BLOOD_RAVI => {
                "回合开始时消耗当前生命值的 40%，满血且最大生命值达到 25,000 时可获得全部 5 项强化效果（含暴击率 +50%、暴击伤害 +70%）。面板暴击率 50%、暴击伤害 280% 即满。最大生命值达到 25,000 奖励 3 分，未达标时扣5%。激流套降低最大生命值，收益为负"
            }
            _ if self.crit_damage_only => "命中必暴，增加暴击率按溢出扣分，暴击伤害仍有效",
            "c3121" => "S3 命中必暴，S1 仍使用面板暴击率",
            "c2188" => {
                "超越者形态的暴击率、暴击伤害提升至最高，默认优先防御，无需双暴；常态 S1 主段仍按实际面板计算"
            }
            _ => return None,
        })
    }

    // https://epic7x.com/character/abyssal-yufine/ ：创伤生效前检查防御。
    // 青血的演舞萝菲回合开始消耗当前生命 40%，满血 25000 生命可吃满 10000 耗血档位。
    // 5% 仅是配装偏好，不是战斗倍率，也不从候选中排除未达标方案。
    pub(super) fn score_multiplier(&self, stats: Stats) -> f64 {
        if self
            .stat_threshold()
            .is_some_and(|(idx, target, _)| stats[idx] < target)
        {
            0.95
        } else {
            1.
        }
    }
}

impl Goal {
    pub(super) fn score_cap(&self, hero: &Hero) -> f64 {
        let cap = hero.crit_rate_score_cap();
        if cap == 0. {
            return 0.;
        }
        if hero.id == NOTOS {
            return if self.battle.has(7) { 42.5 } else { 50. };
        }
        (cap - 15. * f64::from(self.battle.has(7))).max(0.)
    }

    pub(super) fn skill_attributes(&self, hero: &Hero) -> Option<[bool; 9]> {
        if self.tags.is_empty() && self.damage_skill.is_none() {
            return None;
        }
        let mut mask = [false; 9];
        let mut selected = false;
        for n in 1..=3 {
            if (self.tags.iter().any(|tag| tag.uses_skill(n)) || self.damage_skill == Some(n))
                && let Some(formula) = self.equipped_formula(hero, n, None)
            {
                formula.include_attributes(&mut mask);
                selected = true;
            }
        }
        selected.then_some(mask)
    }
}

impl Hero {
    // 面板使用百分点，开战转化不回写装备面板。元组为来源、受益属性和比例。
    pub(super) fn conversion(&self, alternate: bool) -> Option<(usize, usize, f64)> {
        Some(match self.id.as_str() {
            "c1019" | "c2131" => (1, 0, 0.08),
            "c2048" => (6, 0, 9.),
            "c2128" => (0, 2, 0.4),
            PREFECT_ARIA => (1, 7, 0.0065),
            "c2185" if alternate => (3, 5, 0.3),
            "c2185" => (3, 6, 0.3),
            "c3123" | "c4123" => (7, 7, 1.),
            _ => return None,
        })
    }
}
