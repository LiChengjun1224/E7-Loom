use super::{Goal, Hero};

// 仅含面板之外的机制。常驻被动（例如莉莉亚斯）已在面板计算，不能重复加成。
// 核对 https://epic7tools.dev/heroes/{zahhak,zio,disciplinary-prefect-aria}/ 技能描述。
const ZAHHAK: &str = "c1119";
const ZIO: &str = "c1133";
const PREFECT_ARIA: &str = "c2129";
const ABYSSAL_YUFINE: &str = "c2016";
const NOTOS: &str = "c2181";

impl Hero {
    /// 有效分认可的面板暴击率上限。智武按获得神威后的主力输出计算。
    pub fn crit_rate_score_cap(&self) -> f64 {
        if !self.crit || (self.crit_damage_only && self.id != PREFECT_ARIA) {
            return 0.;
        }
        match self.id.as_str() {
            ZAHHAK | ZIO | NOTOS => 50.,
            _ => 100.,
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
            return Some("无法暴击，增加暴击率或暴伤按溢出扣分");
        }
        Some(match self.id.as_str() {
            ZAHHAK => "S1、S3 自带 50% 暴击率，面板暴击率 50% 即满暴",
            ZIO => {
                "先手按速度和命中评分，S3 无法暴击；神威 S1 自带 50% 暴击率，输出向面板 50% 即满暴"
            }
            PREFECT_ARIA => "S3 与追击命中必暴，普通 S1 仍受暴击率影响。每万生命转化 65% 抵抗",
            ABYSSAL_YUFINE => "心理阴影前防御达到 2000 时增益翻倍。未达标扣 5%，达标奖励 3 分",
            "c1179" => "无法获得生命恢复，吸血套无收益。烧伤与激爆重视攻击和效果命中",
            "c3032" => "发动夹攻时全队拉条，额外奖励夹攻率",
            "c1019" => "命中必暴，暴伤有效。最大生命的 8% 转为攻击",
            "c2131" => "最大生命的 8% 转为攻击，也影响治疗",
            "c2048" => "每 1 点效果命中转为 9 点攻击",
            "c2128" => "开战时额外获得攻击力 40% 的防御，攻击不减少。自身不受强化和弱化影响",
            "c3123" | "c4123" => "开战时后排队友获得自身抵抗的 100%，不增加自己的抵抗",
            "c2185" => "速度的 30% 转为里安娜效果命中或路西艾拉暴伤，暴伤最高 350%",
            NOTOS => "决斗圣域全属性翻倍，面板暴击率 50%、暴伤 175% 即满",
            _ if self.crit_damage_only => "命中必暴，增加暴击率按溢出扣分，暴伤仍有效",
            _ if !self.crit => "攻击无法暴击，无需堆暴击率与暴伤",
            "c3121" => "S3 命中必暴，S1 仍使用面板暴击率",
            "c2188" => {
                "超越者形态自带满暴击率和满暴伤，默认优先防御，无需双暴；常态 S1 主段仍按实际面板计算"
            }
            _ => return None,
        })
    }

    // https://epic7x.com/character/abyssal-yufine/ ：创伤生效前检查防御。
    // 5% 仅是配装偏好，不是战斗倍率，也不从候选中排除未达标方案。
    pub(super) fn score_multiplier(&self, defense: f64) -> f64 {
        if self.id == ABYSSAL_YUFINE && defense < 2000. {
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
