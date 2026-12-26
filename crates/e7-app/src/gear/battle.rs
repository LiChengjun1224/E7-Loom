//! 离线伤害试算。通用效果参考 tyopoyt/epic7-damage-calc 的 BattleConstants、DamageService。
//! 技能来自内置 heroSkills；不把满强化模板冒充实测，也不猜测条件分支。
use super::*;
mod forms;
pub use forms::form;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Battle {
    pub template: bool,
    pub alternate: bool,
    pub poison_mist: u8,
    pub ally_attack: u32,
    pub lost_hp: Option<u8>,
    pub self_lost_hp: Option<u8>,
    pub target_debuffs: Option<u8>,
    pub target_count: Option<u8>,
    pub focus: Option<u8>,
    pub injury: Option<u8>,
    pub stacks: Option<u8>,
    pub target_stat: Option<u32>,
    pub target_hp: Option<u32>,
    pub target_shield: bool,
    pub target_low_hp: bool,
    pub target_element: bool,
    pub taunted: bool,
    pub full_spirit: bool,
    pub self_state: bool,
    pub target_state: bool,
    pub stunned: bool,
    pub sleeping: bool,
    pub first_burn: bool,
    pub ally_health: u32,
    pub base: bool,
    #[serde(deserialize_with = "read_flags")]
    pub flags: u16,
    pub reduction: u8,
    pub pen_resist: u8,
    pub hit: u8,
    pub soulburn: bool,
}

/// 技能专属可调机制：同时驱动伤害公式与界面控件，确保显示与结算完全一致。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mechanic {
    /// 自身已损生命% → 伤害加成（例如凯隆 S3: 0.40）。
    SelfLostHpRate {
        factor: f64,
        default: u8,
        replace: bool,
    },
    /// 自身当前生命%（100 - 自身已损生命%）→ 伤害加成（绮世 S3: 0.35）。
    SelfCurrentHpRate { factor: f64 },
    /// 自身已损生命值（max_hp × 已损%）→ bonusAtt.flat（克劳乌 / 律荷 S3）。
    SelfLostHpFlat { factor: f64 },
    /// 目标已损生命% → 伤害加成（赛兹 S1/S2/S3、璐璐卡 S1 等）。
    TargetLostHpRate {
        factor: f64,
        default: u8,
        already_applied: bool,
    },
    /// 目标弱化效果数量 → 每层增伤（巴尔 S2、暗法 S3 等）。
    TargetDebuffs { per: f64 },
    /// 敌方存活人数（1–4）→ `per × (4 - count)`（查尔斯 S3、尤娜 S3、起源拉斯 S3 等）。
    TargetCount { per: f64 },
    /// 专注点数（0–5）→ 每点增伤（菲奥雷托 S3）。
    Focus { per: f64 },
    /// 伤口比例%（0–50）→ 伤害加成（斐妮 S3 自身伤口、一轮孤月维尔萝娜 S3 目标伤口）。
    Injury { factor: f64, self_side: bool },
    /// 技能叠层（0–max）→ 每层增伤（小春/爱德华/休塔尔克/暗法骑 S3、苏琳 S3 出血）。
    Stacks {
        per: f64,
        max: u8,
        label: &'static str,
    },
    /// 技能叠层（0–max）→ 每层穿透（永劫漂流者鲁特比 / 风纪委员艾莉雅 S3）。
    StacksPen {
        per: f64,
        max: u8,
        label: &'static str,
    },
    /// 被动/固有叠层属性加成（宝剑君主伊赛丽亚龟裂、兰蒂/璐璐卡/悟空/利纳柯/黎洁特/暗法/萝里娜等）。
    StackStats {
        atk: f64,
        hp: f64,
        def: f64,
        spd: f64,
        max: u8,
        label: &'static str,
    },
    /// 目标当前生命%（100 - 目标已损生命%）→ 替换伤害加成（ae-GISELLE S1）。
    TargetCurrentHpRate { factor: f64 },
    /// 自身固有/专属状态开关（心理阴影、多重结界、血气、战神、庞大之力、狂气等）。
    SelfState {
        label: &'static str,
        bonus: f64,
        pen: f64,
        atk: f64,
    },
    /// 目标特定状态开关（克萝爱魔法钉等）。
    TargetState { label: &'static str, bonus: f64 },
    /// 专注/斗志已满（赫尔赛蒂 S3、执行官维德瑞 S3）。
    FullResource {
        label: &'static str,
        inc: f64,
        rate: f64,
    },
    /// 梅铃 S2 热情叠层（0–2）。
    Passion { max: u8 },
    /// 蕾诺娅 S2 镇魂子弹（0–10）。
    RequiemBullets { max: u8 },
    /// 自身生命值低于阈值% → 穿透提升（雅蜜琪 / 传承雅蜜琪 S3）。
    SelfLowHpPen { threshold: u8, pen: f64 },
    /// 目标拥有护盾 → 增伤（亚露嘉 S3 / 操作员赛珂兰特 S2）或穿透（小春 S3）。
    TargetShield { bonus: f64, pen: f64 },
    /// 目标生命低于 30% → 增伤（战斗型玛雅 S3）。
    TargetLowHp { bonus: f64 },
    /// 目标为特定属性 → 增伤（年轻的女王夏绿蒂 S3 暗 / 旁观者和英 S3 光）。
    TargetElement { bonus: f64, label: &'static str },
    /// 目标处于睡眠 → 增伤（贤者巴尔 S3）。
    TargetSleep { bonus: f64 },
    /// 目标处于挑衅 → 增伤（达拉士 S3）。
    TargetTaunt { bonus: f64 },
    /// 自身与目标属性差 → 穿透或增伤（和英、司令官帕贝尔、悟空、艾尔巴伦、佩里斯、夜宴莉莉亚斯、最强模特璐璐卡、奥乐缇、花园丽迪卡）。
    StatDiff {
        stat: usize,
        self_higher: bool,
        base_pen: f64,
        pen_per: f64,
        max_pen: f64,
        inc_per: f64,
        max_inc: f64,
        label: &'static str,
    },
}

pub fn mechanics(hero_id: &str, slot: u8, b: Battle) -> Vec<Mechanic> {
    let mut out = Vec::new();
    // 1. 英雄全局被动/固有属性叠层（独立匹配，避免遮蔽具体技能机制）。
    if (1..=3).contains(&slot) {
        match hero_id {
            "c6024" => out.push(Mechanic::StackStats {
                atk: 0.20,
                hp: 0.,
                def: -0.05,
                spd: 0.,
                max: 10,
                label: "龟裂",
            }),
            "c1082" => out.push(Mechanic::StackStats {
                atk: 0.20,
                hp: 0.,
                def: 0.,
                spd: 0.,
                max: 3,
                label: "S3 攻击叠加",
            }),
            "c1109" => out.push(Mechanic::StackStats {
                atk: 0.20,
                hp: 0.,
                def: 0.,
                spd: 0.,
                max: 3,
                label: "S2 攻击叠加",
            }),
            "c1161" => out.push(Mechanic::StackStats {
                atk: 0.20,
                hp: 0.,
                def: 0.,
                spd: 0.20,
                max: 3,
                label: "S2 攻速叠加",
            }),
            "c1168" => out.push(Mechanic::StackStats {
                atk: 0.20,
                hp: 0.20,
                def: 0.20,
                spd: 0.,
                max: 4,
                label: "贵重物品",
            }),
            "c2050" => out.push(Mechanic::StackStats {
                atk: 0.10,
                hp: 0.,
                def: 0.10,
                spd: 0.,
                max: 5,
                label: "S2 攻防叠加",
            }),
            "c2086" => out.push(Mechanic::StackStats {
                atk: 0.25,
                hp: 0.,
                def: 0.,
                spd: 0.,
                max: 3,
                label: "S2 攻击叠加",
            }),
            "c2088" => out.push(Mechanic::StackStats {
                atk: 0.20,
                hp: 0.,
                def: 0.,
                spd: 0.,
                max: 3,
                label: "S1 攻击叠加",
            }),
            "c2109" => out.push(Mechanic::StackStats {
                atk: 0.10,
                hp: 0.,
                def: 0.,
                spd: 0.,
                max: 5,
                label: "S2 攻击叠加",
            }),
            "c2125" => out.push(Mechanic::StackStats {
                atk: 0.20,
                hp: 0.,
                def: 0.,
                spd: 0.,
                max: 5,
                label: "S2 攻击叠加",
            }),
            "c2186" => out.push(Mechanic::StackStats {
                atk: 0.,
                hp: 0.20,
                def: 0.20,
                spd: 0.,
                max: 4,
                label: "神圣",
            }),
            "c3005" | "c4005" => out.push(Mechanic::StackStats {
                atk: 0.,
                hp: 0.,
                def: 0.10,
                spd: 0.,
                max: 3,
                label: "S2 防御叠加",
            }),
            "c3033" => out.push(Mechanic::StackStats {
                atk: 0.,
                hp: 0.,
                def: 0.,
                spd: 0.02,
                max: 5,
                label: "S2 速度叠加",
            }),
            "c3035" | "c4035" => out.push(Mechanic::StackStats {
                atk: 0.15,
                hp: 0.,
                def: 0.,
                spd: 0.,
                max: 5,
                label: "S2 攻击叠加",
            }),
            "c3084" => out.push(Mechanic::StackStats {
                atk: 0.,
                hp: 0.,
                def: 0.10,
                spd: 0.,
                max: 5,
                label: "S2 防御叠加",
            }),
            "c3125" => out.push(Mechanic::StackStats {
                atk: 0.15,
                hp: 0.,
                def: 0.,
                spd: 0.,
                max: 3,
                label: "S1 攻击叠加",
            }),
            "c3155" => out.push(Mechanic::StackStats {
                atk: 0.05,
                hp: 0.,
                def: 0.05,
                spd: 0.,
                max: 10,
                label: "S2 攻防叠加",
            }),
            "c0002" => out.push(Mechanic::SelfState {
                label: "庞大之力（攻击+15%）",
                bonus: 0.,
                pen: 0.,
                atk: 0.15,
            }),
            _ => {}
        }
    }
    // 2. 技能级机制。
    match (hero_id, slot) {
        ("c1023", 1) => out.push(Mechanic::SelfLostHpRate {
            factor: 0.20,
            default: 0,
            replace: false,
        }),
        ("c1023", 3) => out.push(Mechanic::SelfLostHpRate {
            factor: 0.40,
            default: 0,
            replace: false,
        }),
        ("c1006", 3) => out.push(Mechanic::SelfCurrentHpRate { factor: 0.35 }),
        ("c1070", 3) => out.push(Mechanic::SelfLostHpFlat {
            factor: if b.soulburn { 0.26785 } else { 0.53571 },
        }),
        ("c1131", 3) => out.push(Mechanic::SelfLostHpFlat {
            factor: if b.soulburn { 0.42 } else { 0.31 },
        }),
        ("c1096", 1) => out.push(Mechanic::SelfLostHpRate {
            factor: 0.35,
            default: 0,
            replace: false,
        }),
        ("c1176", 2) => out.push(Mechanic::SelfLostHpRate {
            factor: 0.40,
            default: 99,
            replace: false,
        }),
        ("c2047", 2) => out.push(Mechanic::SelfLostHpRate {
            factor: 0.40,
            default: 0,
            replace: false,
        }),
        ("c2069", 3) => out.push(Mechanic::StacksPen {
            per: 0.35,
            max: 2,
            label: "烧魂叠层",
        }),
        ("c2129", 3) => out.push(Mechanic::StacksPen {
            per: 0.35,
            max: 2,
            label: "穿透叠层",
        }),
        ("c1134" | "c2070", 3) => out.push(Mechanic::Stacks {
            per: 0.20,
            max: 3,
            label: "使用叠层",
        }),
        ("c1174", 3) => out.push(Mechanic::Stacks {
            per: 0.30,
            max: 3,
            label: "使用叠层",
        }),
        ("c1065", 3) => out.push(Mechanic::Stacks {
            per: 0.25,
            max: 10,
            label: "目标出血层数",
        }),
        ("c1138", 1) => out.push(Mechanic::TargetCurrentHpRate { factor: 0.20 }),
        ("c2016", 1) => out.push(Mechanic::SelfState {
            label: "心理阴影（变身暴走）",
            bonus: 0.,
            pen: 0.,
            atk: 0.,
        }),
        ("c1146", 1) => out.push(Mechanic::SelfState {
            label: "自身处于多重结界",
            bonus: 0.30,
            pen: 0.,
            atk: 0.,
        }),
        ("c1146", 2) => out.push(Mechanic::SelfState {
            label: "自身处于多重结界 · 穿透60%",
            bonus: 0.,
            pen: 0.60,
            atk: 0.,
        }),
        ("c2039", 3) => out.push(Mechanic::SelfState {
            label: "自身处于血气",
            bonus: 1.00,
            pen: 0.,
            atk: 0.,
        }),
        ("c2019", 3) => out.push(Mechanic::SelfState {
            label: "自身处于战神 · 穿透100%",
            bonus: 0.,
            pen: 1.00,
            atk: 0.,
        }),
        ("c1028", 3) => out.push(Mechanic::SelfState {
            label: "自身处于狂气",
            bonus: 0.20,
            pen: 0.,
            atk: 0.,
        }),
        ("c3131", 1) => out.push(Mechanic::SelfState {
            label: "自身处于狂气",
            bonus: 0.30,
            pen: 0.,
            atk: 0.,
        }),
        ("c1049", 1) => out.push(Mechanic::TargetState {
            label: "目标处于魔法钉",
            bonus: 0.30,
        }),
        ("c1153", 3) => out.push(Mechanic::FullResource {
            label: "专注力已满",
            inc: 1.00,
            rate: 0.,
        }),
        ("c2007", 3) => {
            out.push(Mechanic::FullResource {
                label: "专注力已满",
                inc: 0.,
                rate: 0.25,
            });
            out.push(Mechanic::TargetElement {
                bonus: 0.60,
                label: "目标是光属性",
            });
        }
        ("c1191", 2) => out.push(Mechanic::Passion { max: 2 }),
        ("c1193", 2) => out.push(Mechanic::RequiemBullets { max: 10 }),
        ("c3158" | "c4158", 3) => out.push(Mechanic::SelfLowHpPen {
            threshold: 30,
            pen: 0.70,
        }),
        ("c2065", 1) => out.push(Mechanic::SelfLostHpRate {
            factor: 0.15,
            default: 0,
            replace: false,
        }),
        ("c2065", 3) => out.push(Mechanic::SelfLostHpRate {
            factor: 0.50,
            default: 0,
            replace: false,
        }),
        ("c3001" | "c4001" | "c3015", 3) => out.push(Mechanic::SelfLostHpRate {
            factor: 0.50,
            default: 0,
            replace: false,
        }),
        ("c1038", 1) | ("c1082", 1) | ("c3092", 3) => out.push(Mechanic::TargetLostHpRate {
            factor: 0.20,
            default: 0,
            already_applied: false,
        }),
        ("c1038", 2) => out.push(Mechanic::TargetLostHpRate {
            factor: 0.30,
            default: 70,
            already_applied: true,
        }),
        ("c1038", 3) => out.push(Mechanic::TargetLostHpRate {
            factor: if b.soulburn { 0.70 } else { 0.30 },
            default: 0,
            already_applied: false,
        }),
        ("c3022", 1) => out.push(Mechanic::TargetLostHpRate {
            factor: 0.50,
            default: 0,
            already_applied: false,
        }),
        ("c3124", 3) => out.push(Mechanic::TargetLostHpRate {
            factor: 1.00,
            default: 0,
            already_applied: false,
        }),
        ("c1015", 2) | ("c3012" | "c4012", 3) => out.push(Mechanic::TargetDebuffs { per: 0.15 }),
        ("c1105", 2) | ("c1152" | "c2050", 3) => out.push(Mechanic::TargetDebuffs { per: 0.20 }),
        ("c1027", 3) => out.push(Mechanic::TargetCount { per: 0.267 }),
        ("c1030" | "c1135", 3) | ("c1034" | "c3143" | "c4143", 2) => {
            out.push(Mechanic::TargetCount { per: 0.20 })
        }
        ("c1039" | "c2003", 3) => out.push(Mechanic::TargetCount { per: 0.50 }),
        ("c2001", 3) => out.push(Mechanic::TargetCount { per: 0.70 }),
        ("c1074", 3) => out.push(Mechanic::Focus { per: 0.15 }),
        ("c1170", 3) => out.push(Mechanic::Injury {
            factor: 1.50,
            self_side: true,
        }),
        ("c2071", 3) => out.push(Mechanic::Injury {
            factor: 0.70,
            self_side: false,
        }),
        ("c4025", 1..=3) => out.push(Mechanic::Injury {
            factor: 0.40,
            self_side: false,
        }),
        ("c1192", 3) => {
            out.push(Mechanic::Stacks {
                per: 0.45,
                max: 5,
                label: "叠层",
            });
            out.push(Mechanic::TargetShield {
                bonus: 0.,
                pen: 0.70,
            });
        }
        ("c1124", 3) => out.push(Mechanic::TargetShield {
            bonus: 2.40,
            pen: 0.,
        }),
        ("c2072", 2) => out.push(Mechanic::TargetShield {
            bonus: 2.00,
            pen: 0.,
        }),
        ("c2032", 3) => out.push(Mechanic::TargetLowHp { bonus: 3.00 }),
        ("c2009", 3) => out.push(Mechanic::TargetElement {
            bonus: 0.35,
            label: "目标是暗属性",
        }),
        ("c2007", 1) => out.push(Mechanic::TargetElement {
            bonus: 0.60,
            label: "目标是光属性",
        }),
        ("c4144", 3) => out.push(Mechanic::TargetElement {
            bonus: 0.20,
            label: "目标是暗属性",
        }),
        ("c2128", 3) => out.push(Mechanic::TargetElement {
            bonus: if b.soulburn { 1.20 } else { 1.00 },
            label: "目标是光属性",
        }),
        ("c2015", 3) => out.push(Mechanic::TargetSleep { bonus: 0.50 }),
        ("c3152", 3) => out.push(Mechanic::TargetTaunt { bonus: 0.50 }),
        ("c1128", 3) => out.push(Mechanic::StatDiff {
            stat: 0,
            self_higher: true,
            base_pen: 0.,
            pen_per: 0.000213,
            max_pen: 1.0,
            inc_per: 0.,
            max_inc: 0.,
            label: "目标攻击力",
        }),
        ("c2080", 3) => out.push(Mechanic::StatDiff {
            stat: 0,
            self_higher: true,
            base_pen: 0.,
            pen_per: 0.000117,
            max_pen: 0.70,
            inc_per: 0.,
            max_inc: 0.,
            label: "目标攻击力",
        }),
        ("c1161", 3) => out.push(Mechanic::StatDiff {
            stat: 0,
            self_higher: true,
            base_pen: 0.,
            pen_per: 0.,
            max_pen: 0.,
            inc_per: 0.000175,
            max_inc: 0.70,
            label: "目标攻击力",
        }),
        ("c1108", 3) => out.push(Mechanic::StatDiff {
            stat: 1,
            self_higher: false,
            base_pen: 0.,
            pen_per: 0.,
            max_pen: 0.,
            inc_per: 0.0001,
            max_inc: 0.70,
            label: "目标最大生命",
        }),
        ("c1158", 3) => out.push(Mechanic::StatDiff {
            stat: 1,
            self_higher: false,
            base_pen: 0.,
            pen_per: 0.,
            max_pen: 0.,
            inc_per: 0.00005,
            max_inc: 0.70,
            label: "目标最大生命",
        }),
        ("c5089", 3) => out.push(Mechanic::StatDiff {
            stat: 1,
            self_higher: false,
            base_pen: 0.,
            pen_per: 0.000063,
            max_pen: 1.0,
            inc_per: 0.,
            max_inc: 0.,
            label: "目标最大生命",
        }),
        ("c2082", 3) => out.push(Mechanic::StatDiff {
            stat: 3,
            self_higher: true,
            base_pen: 0.50,
            pen_per: 0.0025,
            max_pen: 1.0,
            inc_per: 0.,
            max_inc: 0.,
            label: "目标速度",
        }),
        ("c3133", 3) => out.push(Mechanic::StatDiff {
            stat: 3,
            self_higher: true,
            base_pen: 0.30,
            pen_per: 0.003,
            max_pen: 0.70,
            inc_per: 0.,
            max_inc: 0.,
            label: "目标速度",
        }),
        ("c5046", 3) => out.push(Mechanic::StatDiff {
            stat: 3,
            self_higher: true,
            base_pen: 0.50,
            pen_per: 0.00296,
            max_pen: 1.0,
            inc_per: 0.,
            max_inc: 0.,
            label: "目标速度",
        }),
        _ => {}
    }
    out
}

pub fn default_debuff_count(b: Battle) -> u8 {
    u8::from(b.has(8)) + u8::from(b.has(10))
}

/// 供界面实时预览与公式共享：应用所有攻/血/防/速增益、固有叠层与毒雾固定攻击。
fn apply_stat_buffs(hero_id: &str, slot: u8, b: Battle, s: &mut Stats) {
    let on = |i| f64::from(b.has(i));
    // 位 13 = 魔剑解放（攻击 +200%）；位 14 = 超载（攻击、速度 +50%）。
    let mut atk_mul = 1. + 0.5 * on(0) + 0.75 * on(1) - 0.5 * on(2)
        + 0.3 * on(3)
        + 0.2 * on(12)
        + 2.0 * on(13)
        + 0.5 * on(14);
    let mut hp_mul = 1.;
    let mut def_mul = 1. + 0.6 * on(4) + 0.3 * on(3);
    let mut spd_mul = 1. + 0.3 * on(5) + 0.2 * on(12) + 0.5 * on(14);
    if hero_id == "c2016" && (slot == 3 || b.self_state) {
        let pre_def = s[2] * def_mul;
        let boost = if pre_def >= 2000. { 2.0 } else { 1.0 };
        atk_mul += boost;
        spd_mul += boost;
        def_mul -= 0.7;
    }
    if matches!(hero_id, "c1028" | "c3131") && b.self_state && !b.has(12) {
        atk_mul += 0.2;
        spd_mul += 0.2;
    }
    for m in mechanics(hero_id, slot, b) {
        match m {
            Mechanic::StackStats {
                atk,
                hp,
                def,
                spd,
                max,
                ..
            } => {
                let n = f64::from(b.stacks.unwrap_or(0).min(max));
                atk_mul += atk * n;
                hp_mul += hp * n;
                def_mul += def * n;
                spd_mul += spd * n;
            }
            Mechanic::SelfState { atk, .. } if b.self_state => {
                atk_mul += atk;
            }
            _ => {}
        }
    }
    s[0] *= atk_mul.max(0.);
    if hero_id == "c1189" {
        // E7Calc Hero.flatAttackIncrease：毒雾固定攻击在百分比加成之后结算。
        s[0] += f64::from(b.poison_mist.min(20)) * if b.base { 250. } else { 350. };
    }
    s[1] *= hp_mul.max(0.);
    s[2] *= def_mul.max(0.);
    s[3] *= spd_mul.max(0.);
}

/// 供界面实时预览与公式共享：返回计入出手前增益、开战转化、变身形态、固有叠层及毒雾固定攻击后的战斗面板。
pub fn effective_stats(hero: &Hero, slot: u8, mut s: Stats, mut b: Battle) -> Stats {
    if hero.id == "c2181" && b.alternate {
        b.flags &= 1 << 7;
    }
    if hero.id == "c2128" {
        b.flags &= !0x7f;
    }
    let effects: &[BeforeHit] = if hero.id == "c2185" && b.alternate && slot <= 2 {
        &[BeforeHit::Attack]
    } else {
        BeforeHit::for_skill(&hero.id, slot, b.soulburn, false)
    };
    for buff in effects {
        buff.apply(&mut b);
    }
    if let Some((source, 0, ratio)) = hero.conversion(false) {
        s[0] += s[source] * ratio;
    }
    if b.alternate && slot <= 2 {
        match hero.id.as_str() {
            "c2181" => {
                for stat in &mut s {
                    *stat *= 2.;
                }
            }
            "c2188" => {
                s[4] = 100.;
                s[5] = 350.;
            }
            _ => (),
        }
    }
    if (b.alternate || slot == 3)
        && let Some((source, 5, ratio)) = hero.conversion(true)
    {
        s[5] += s[source] * ratio;
    }
    apply_stat_buffs(&hero.id, slot, b, &mut s);
    s
}

fn apply_mechanics(hero_id: &str, slot: u8, b: Battle, s: Stats, h: &mut Hit) {
    if hero_id == "c1023" && slot == 1 && [0, 1, 3, 4, 5, 6].iter().any(|&i| b.has(i)) {
        // 凯隆自身带强化时 S1 变为全体攻击，烧魂倍率按条件分支取 1.1。
        h.single = false;
        if b.soulburn {
            h.rate = 1.1;
        }
    }
    if hero_id == "c1009" && [0, 1, 3, 4, 5, 6].iter().any(|&i| b.has(i)) {
        h.increase.0[4] += 0.50;
    }
    if hero_id == "c1092" && slot == 1 && (b.has(9) || b.has(11)) {
        // heroes.json.gz 的索尔 S1 默认已含目标无强化 +20%。
        h.increase.0[4] = (h.increase.0[4] - 0.20).max(0.);
    }
    if matches!(hero_id, "c3065" | "c4065") && slot == 1 && b.has(10) {
        h.increase.0[4] += 0.35;
    }
    if hero_id == "c1070" && slot == 3 && b.soulburn {
        h.single = false;
    }
    if hero_id == "c2099" && slot == 3 && b.has(10) {
        h.pen = h.pen.max(0.8);
    }
    specialty::apply_damage_runes(
        hero_id,
        slot,
        s[7],
        b.self_lost_hp,
        &mut h.increase.0[4],
        &mut h.target_bonus.0[1],
        &mut h.pen,
    );
    if h.target_bonus.0[1] > 0. {
        h.bonus.0[4] += h.target_bonus.0[1] * f64::from(b.target_hp.unwrap_or(0));
    }
    if h.target_spd_inc > 0.
        && let Some(spd) = b.target_stat
    {
        h.increase.0[4] += h.target_spd_inc * f64::from(spd);
    }
    for m in mechanics(hero_id, slot, b) {
        match m {
            Mechanic::SelfLostHpRate {
                factor,
                default,
                replace,
            } => {
                if replace {
                    if let Some(pct) = b.self_lost_hp {
                        h.increase.0[4] = factor * f64::from(pct.min(100)) / 100.;
                    }
                } else {
                    let pct = b.self_lost_hp.unwrap_or(default).min(100);
                    h.increase.0[4] += factor * f64::from(pct) / 100.;
                }
            }
            Mechanic::SelfCurrentHpRate { factor } => {
                let current = 100u8.saturating_sub(b.self_lost_hp.unwrap_or(0).min(100));
                h.increase.0[4] = factor * f64::from(current) / 100.;
            }
            Mechanic::SelfLostHpFlat { factor } => {
                let pct = b.self_lost_hp.unwrap_or(0).min(100);
                let missing = s[1] * (f64::from(pct) / 100.);
                h.bonus.0[4] += factor * missing;
            }
            Mechanic::TargetLostHpRate {
                factor,
                already_applied,
                ..
            } => {
                if !already_applied {
                    let pct = b.lost_hp.unwrap_or(0).min(100);
                    h.increase.0[4] += factor * f64::from(pct) / 100.;
                }
            }
            Mechanic::TargetDebuffs { per } => {
                let count = b
                    .target_debuffs
                    .unwrap_or_else(|| default_debuff_count(b))
                    .min(10);
                h.increase.0[4] += per * f64::from(count);
            }
            Mechanic::TargetCount { per } => {
                let count = b.target_count.unwrap_or(1).clamp(1, 4);
                h.increase.0[4] = per * f64::from(4 - count);
            }
            Mechanic::Focus { per } => {
                let pts = b.focus.unwrap_or(0).min(5);
                h.increase.0[4] += per * f64::from(pts);
            }
            Mechanic::Injury { factor, .. } => {
                let pct = b.injury.unwrap_or(0).min(50);
                h.increase.0[4] += factor * f64::from(pct) / 100.;
            }
            Mechanic::Stacks { per, max, .. } => {
                let count = b.stacks.unwrap_or(0).min(max);
                h.increase.0[4] += per * f64::from(count);
            }
            Mechanic::StacksPen { per, max, .. } => {
                let count = b.stacks.unwrap_or(0).min(max);
                h.pen = (h.pen + per * f64::from(count)).clamp(0., 1.);
            }
            Mechanic::StackStats { .. } | Mechanic::Passion { .. } => {}
            Mechanic::TargetCurrentHpRate { factor } => {
                let current = 100u8.saturating_sub(b.lost_hp.unwrap_or(0).min(100));
                h.increase.0[4] = factor * f64::from(current) / 100.;
            }
            Mechanic::SelfState { bonus, pen, .. } => {
                let active = b.self_state || (matches!(hero_id, "c1028" | "c3131") && b.has(12));
                if active {
                    h.increase.0[4] += bonus;
                    h.pen = h.pen.max(pen);
                }
            }
            Mechanic::TargetState { bonus, .. } => {
                if b.target_state {
                    h.increase.0[4] += bonus;
                }
            }
            Mechanic::FullResource { inc, rate, .. } => {
                if b.full_spirit {
                    h.increase.0[4] += inc;
                    h.rate += rate;
                }
            }
            Mechanic::RequiemBullets { max } => {
                let n = b.stacks.unwrap_or(0).min(max);
                // n≤5：攻击1次，增伤 n×100%；n>5：攻击2次，合计增伤等价于 (n+1)×100%。
                h.increase.0[4] += f64::from(if n <= 5 { n } else { n + 1 });
            }
            Mechanic::SelfLowHpPen { threshold, pen } => {
                if b.self_lost_hp
                    .is_some_and(|lost| lost >= 100u8.saturating_sub(threshold))
                {
                    h.pen = h.pen.max(pen);
                }
            }
            Mechanic::TargetShield { bonus, pen } => {
                if b.target_shield {
                    h.increase.0[4] += bonus;
                    h.pen = h.pen.max(pen);
                }
            }
            Mechanic::TargetLowHp { bonus } => {
                if b.target_low_hp {
                    h.increase.0[4] += bonus;
                }
            }
            Mechanic::TargetElement { bonus, .. } => {
                if b.target_element {
                    h.increase.0[4] += bonus;
                }
            }
            Mechanic::TargetSleep { bonus } => {
                if b.sleeping {
                    h.increase.0[4] += bonus;
                }
            }
            Mechanic::TargetTaunt { bonus } => {
                if b.taunted {
                    h.increase.0[4] += bonus;
                }
            }
            Mechanic::StatDiff {
                stat,
                self_higher,
                base_pen,
                pen_per,
                max_pen,
                inc_per,
                max_inc,
                ..
            } => {
                if let Some(target) = b.target_stat {
                    let diff = if self_higher {
                        s[stat] - f64::from(target)
                    } else {
                        f64::from(target) - s[stat]
                    };
                    if pen_per > 0. {
                        h.pen = (base_pen + pen_per * diff.max(0.)).clamp(base_pen, max_pen);
                    }
                    if inc_per > 0. {
                        h.increase.0[4] += (inc_per * diff.max(0.)).clamp(0., max_inc);
                    }
                }
            }
        }
    }
}
pub const EFFECT_COUNT: usize = 12;
fn read_flags<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    // 旧版保存过临时暴击与抗暴开关，位 12 仅供技能前置效果使用。
    Ok(u16::deserialize(d)? & !0x7000)
}
impl Battle {
    // 参照 E7Calc target.ts，抗穿分别作用于各来源，不能直接加到防御率上。
    fn armor_factor(self, skill: f64, set: bool) -> f64 {
        let retained = 1. - f64::from(self.pen_resist.min(100)) / 100.;
        (1. - skill.clamp(0., 1.) * retained) * (1. - if set { 0.15 * retained } else { 0. })
    }
    pub fn toggle(&mut self, i: usize) {
        if i >= EFFECT_COUNT {
            return;
        }
        self.flags ^= 1 << i;
        if i < 2 && self.has(i) {
            self.flags &= !(1 << (1 - i));
        }
    }
    pub fn has(self, i: usize) -> bool {
        self.flags & (1 << i) != 0
    }
}
#[derive(Clone, Copy, Debug)]
struct Scale([f64; 5]);
impl Scale {
    fn read(v: &Value) -> Option<Self> {
        Some(Self([
            v["att"].as_f64()?,
            v["max_hp"].as_f64()?,
            v["def"].as_f64()?,
            v["speed"].as_f64()?,
            v["flat"].as_f64()?,
        ]))
    }
    fn label(self) -> String {
        ["攻击", "生命", "防御", "速度", "固定"]
            .into_iter()
            .zip(self.0)
            .filter(|(_, n)| *n != 0.)
            .map(|(label, n)| format!("{label}×{n}"))
            .collect::<Vec<_>>()
            .join(" + ")
    }
    fn apply(self, s: Stats) -> f64 {
        self.0[0] * s[0] + self.0[1] * s[1] + self.0[2] * s[2] + self.0[3] * s[3] + self.0[4]
    }
}
#[derive(Clone, Copy, Debug)]
struct Hit {
    rate: f64,
    extra: Option<(Scale, f64)>,
    target_bonus: Scale,
    target_spd_inc: f64,
    bonus: Scale,
    increase: Scale,
    power: f64,
    cd: f64,
    pen: f64,
    single: bool,
    crit: bool,
    crush: bool,
}
impl Hit {
    fn read(_id: &str, v: &Value) -> Option<Self> {
        let base_rate = v["attRate"].as_f64()?;
        let rate = base_rate + v["attackIncrease"].as_f64().unwrap_or(0.);
        let bonus = Scale::read(&v["bonusAtt"])?;
        let target_bonus = Scale::read(&v["targetBonusAtt"]).unwrap_or(Scale([0.; 5]));
        let target_spd_inc = v["targetDamageIncrease"]["speed"].as_f64().unwrap_or(0.);
        if rate <= 0. && bonus.0.iter().all(|x| *x == 0.) && target_bonus.0.iter().all(|x| *x == 0.)
        {
            return None;
        }
        let rows = v["extraDamage"].as_array();
        let extra = rows.and_then(|rows| {
            if rows.len() != 1 || rows[0]["kind"] != "scaled" {
                return None;
            }
            Some((
                Scale::read(&rows[0]["scaling"])?,
                rows[0]["defPen"].as_f64()?,
            ))
        });
        let mut pen = v["defPen"].as_f64()?;
        if pen == 0.
            && let Some(comps) = v["statComparisons"].as_array()
        {
            for comp in comps {
                if comp["kind"] == "defPen"
                    && let (Some(base), Some(max)) = (comp["base"].as_f64(), comp["max"].as_f64())
                    && (base - max).abs() < 1e-9
                    && base > 0.
                {
                    pen = pen.max(base);
                }
            }
        }
        Some(Self {
            extra,
            target_bonus,
            target_spd_inc,
            rate,
            bonus,
            increase: Scale::read(&v["damageIncrease"])?,
            power: v["power"].as_f64()?,
            cd: v["critDamageBonus"].as_f64()?,
            pen,
            single: !v["isAoe"].as_bool()?,
            crit: v["canCrit"].as_bool()?,
            crush: true,
        })
    }

    /// 归一化上游把技能强化误放进 `damageIncrease.flat`（含双倍计入如 c2071 S2）的条目。
    pub(super) fn read_pair(id: &str, v: &Value, field: &str) -> Option<Self> {
        let mut hit = Self::read(id, &v[field])?;
        if field == "damage"
            && let Some(base) = Self::read(id, &v["baseDamage"])
        {
            let inc_delta = hit.increase.0[4] - base.increase.0[4];
            if inc_delta > 1e-6 {
                if (hit.power - base.power).abs() < 1e-6 {
                    // 被动触发技（sk_*_4）：把误放在 damageIncrease.flat 的强化移回独立乘区 power。
                    hit.power *= 1. + inc_delta;
                    hit.increase.0[4] = base.increase.0[4];
                } else if base.power > 0.
                    && ((hit.power / base.power - 1.) - inc_delta).abs() < 0.02
                {
                    // 同时加在 power 与 damageIncrease.flat 的重复强化（c2071 S2）：去掉重复项。
                    hit.increase.0[4] = base.increase.0[4];
                }
            }
        }
        Some(hit)
    }
}
// 只为没有常规攻击的技能选取触发段。优先无额外限制的分支，排除随机选择和特定目标条件。
fn triggered_attack(variants: &[Value]) -> Option<&Value> {
    let ready = || variants.iter().filter(|v| v["status"] == "ready");
    if ready().any(|v| v["tags"][0] == "normal") {
        return None;
    }
    for tag in ["conditional", "counter", "extra_attack"] {
        let mut candidates = ready().filter(|v| {
            v["tags"]
                .as_array()
                .is_some_and(|tags| tags.len() == 1 && tags[0] == tag)
                && v["conditions"].as_array().is_some_and(|conditions| {
                    conditions
                        .iter()
                        .all(|c| matches!(c["code"].as_str(), Some("TURN_OTHER" | "TURN_SELF")))
                })
        });
        if let Some(first) = candidates.next() {
            return candidates.next().is_none().then_some(first);
        }
    }
    None
}

// 只记录当前攻击段自带的增益。不能从描述中效果词的先后推断结算顺序。
#[derive(Clone, Copy, Debug)]
#[repr(usize)]
enum BeforeHit {
    Attack = 0,
    GreaterAttack = 1,
    Vigor = 3,
    CritDamage = 6,
    Madness = 12,
    UnleashedAura = 13,
    OverloadAura = 14,
}
impl BeforeHit {
    fn for_skill(id: &str, slot: u8, burn: bool, quick_sword: bool) -> &'static [Self] {
        use BeforeHit::*;
        match (id, slot) {
            ("c1178", 3) if burn => &[GreaterAttack],
            ("c2103", 1) if quick_sword => &[Attack],
            ("c1055" | "c1173", 1)
            | ("c1007" | "c1049" | "c1080" | "c1191" | "c2072" | "c2080" | "c5004" | "c5128", 2)
            | (
                "c1016" | "c1114" | "c1130" | "c1135" | "c1161" | "c1172" | "c1173" | "c1178"
                | "c2003" | "c2007" | "c2074" | "c2082" | "c2109" | "c2165" | "c5089" | "c6065",
                3,
            ) => &[Attack],
            ("c1158", 3) | ("c1142", 2) => &[GreaterAttack],
            ("c2071" | "c5070" | "c5128", 3) => &[Vigor],
            ("c1028", 2) => &[Madness],
            ("c1176", 2) => &[UnleashedAura],
            ("c5033", 3) => &[OverloadAura],
            _ => &[],
        }
    }
    fn apply(self, battle: &mut Battle) {
        match self {
            Self::Attack if battle.has(1) => return,
            Self::GreaterAttack => battle.flags &= !1,
            _ => (),
        }
        battle.flags |= 1 << self as usize;
    }
}

struct Entry {
    triggered: bool,
    name: String,
    normal: [Option<Hit>; 2],
    quick_sword: [Option<Hit>; 2],
    branches: [Vec<(f64, Hit)>; 2],
    burned: [Option<Hit>; 2],
    vs_debuff: [[Option<Hit>; 2]; 2],
    vs_buff: [[Option<Hit>; 2]; 2],
    passive: bool,
    details: String,
    stars: u8,
}
fn entry(hero: &Hero, n: u8) -> Option<&'static Entry> {
    static DATA: OnceLock<HashMap<String, Vec<Entry>>> = OnceLock::new();
    DATA.get_or_init(|| {
        let db = catalog::inflate(include_bytes!("../../../../assets/heroes.json.gz"))
            .expect("英雄技能库");
        db["heroSkills"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(id, row)| {
                let entries = (1..=3)
                    .map(|i| {
                        let skill = row["skills"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .find(|s| s["slot"] == i)
                            .unwrap_or(&Value::Null);
                        let name = db["skillNames"][skill["nameKey"].as_str().unwrap_or("")]
                            .as_str()
                            .unwrap_or("")
                            .to_owned();
                        let variants = skill["variants"].as_array().map_or(&[][..], Vec::as_slice);
                        let variant = |tag: &str, status: &str| {
                            let mut matching = variants.iter().filter(|v| {
                                let Some(tags) = v["tags"].as_array() else {
                                    return false;
                                };
                                let Some(c) = v["conditions"].as_array() else {
                                    return false;
                                };
                                if v["status"] != "ready" || tags.first().is_none_or(|t| t != tag) {
                                    return false;
                                }
                                if status.is_empty() {
                                    // 没有输入目标伤口时，只取零伤口的基础公式。
                                    return tags.len() == 1
                                        && match c.as_slice() {
                                            [turn, injury] => {
                                                turn["code"] == "TURN_SELF"
                                                    && injury["code"] == "TARGET_INJURY"
                                                    && injury["params"]["value"] == 0
                                            }
                                            [] => true,
                                            [one] => {
                                                one["code"] == "TURN_SELF"
                                                    || (one["code"] == "TARGET_INJURY"
                                                        && one["params"]["value"] == 0)
                                            }
                                            _ => false,
                                        };
                                }
                                if tags.len() != 2
                                    || tags[1] != "conditional"
                                    || c.len() != 1
                                    || c[0]["code"] != "TARGET_CSTYPE_TARGET"
                                {
                                    return false;
                                }
                                let p = &c[0]["params"];
                                p["cnt"] == "1" && p["opt"] == "greater" && p["cstype"] == status
                            });
                            let only = matching.next().filter(|_| matching.next().is_none());
                            ["damage", "baseDamage"]
                                .map(|field| only.and_then(|v| Hit::read_pair(id, v, field)))
                        };
                        let mut notes = Vec::new();
                        for v in variants.iter().filter(|v| v["status"] == "ready") {
                            let x = &v["damage"];
                            let tag = v["tags"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|t| match t.as_str()? {
                                    "normal" => Some("常规"),
                                    "soulburn" => Some("烧魂"),
                                    "counter" => Some("反击"),
                                    "conditional" => Some("条件"),
                                    "random_result" => Some("随机"),
                                    "dual_attack" => Some("夹攻"),
                                    "extra_attack" => Some("追加"),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join("·");
                            let mut terms = Vec::new();
                            if let Some(hit) = Hit::read_pair(id, v, "damage") {
                                let mut scale = hit.bonus;
                                scale.0[0] += hit.rate;
                                terms.push(format!("{}，威力 ×{}", scale.label(), hit.power));
                                if hit.pen > 0. {
                                    terms.push(format!("穿透 {:.0}%", hit.pen * 100.));
                                }
                                if hit.increase.0.iter().any(|v| *v != 0.) {
                                    terms.push(format!("增伤 {}", hit.increase.label()));
                                }
                                if !hit.crit {
                                    terms.push("不可暴击".to_owned());
                                }
                            }
                            for extra in x["extraDamage"].as_array().into_iter().flatten() {
                                if let Some(scale) = Scale::read(&extra["scaling"]) {
                                    let kind = if extra["kind"] == "fixed" {
                                        "固定伤害"
                                    } else {
                                        "额外伤害"
                                    };
                                    let pen = extra["defPen"].as_f64().unwrap_or_default();
                                    if extra["kind"] != "fixed"
                                        && pen > 0.
                                        && (pen - 0.7).abs() > 1e-6
                                    {
                                        terms.push(format!(
                                            "{kind} {} · 穿透 {:.0}%",
                                            scale.label(),
                                            pen * 100.
                                        ));
                                    } else {
                                        terms.push(format!("{kind} {}", scale.label()));
                                    }
                                }
                            }
                            let note = format!("{tag}  {}", terms.join("，"));
                            if !terms.is_empty() && !notes.contains(&note) {
                                notes.push(note);
                            }
                        }
                        let trigger = if id == "c3091" && i == 3 {
                            None
                        } else {
                            triggered_attack(variants)
                        };
                        // 艾利戈斯「定时炸弹」主表标记 out_of_scope。图鉴与补充库 Eligos.S2
                        // 一致，基础 Pow 为 1.3，技能强化只减冷却，不套用专属装备的 1.43。
                        let bomb = id == "c1142" && i == 2 && trigger.is_none();
                        let quick_sword = variants.iter().find(|v| {
                            id == "c2103"
                                && i == 1
                                && v["status"] == "ready"
                                && v["conditions"][0]["params"]["kind"] == "self_buff"
                        });
                        Entry {
                            branches: ["damage", "baseDamage"]
                                .map(|field| forms::branches(id, i, variants, field)),
                            quick_sword: ["damage", "baseDamage"].map(|field| {
                                quick_sword.and_then(|v| Hit::read_pair(id, v, field))
                            }),
                            triggered: trigger.is_some() || bomb,
                            stars: db["characters"][id]["grade"].as_u64().unwrap_or_default() as u8,
                            details: notes.join("\n"),
                            name,
                            normal: if bomb {
                                [Some(Hit {
                                    rate: 1.4,
                                    power: 1.3,
                                    bonus: Scale([0.; 5]),
                                    increase: Scale([0., 0., 0., 0.0015, 0.]),
                                    extra: None,
                                    target_bonus: Scale([0.; 5]),
                                    target_spd_inc: 0.,
                                    cd: 0.,
                                    pen: 0.,
                                    single: true,
                                    crit: true,
                                    crush: true,
                                }); 2]
                            } else {
                                trigger.map_or_else(
                                    || variant("normal", ""),
                                    |v| {
                                        ["damage", "baseDamage"]
                                            .map(|field| Hit::read_pair(id, v, field))
                                    },
                                )
                            },
                            vs_buff: ["normal", "soulburn"].map(|tag| variant(tag, "buff")),
                            vs_debuff: ["normal", "soulburn"].map(|tag| variant(tag, "debuff")),
                            burned: variant("soulburn", ""),
                            passive: !variants.is_empty()
                                && variants.iter().all(|v| v["status"] == "not_damage"),
                        }
                    })
                    .collect();
                (id.clone(), entries)
            })
            .collect()
    })
    .get(&hero.id)?
    .get(n.checked_sub(1)? as usize)
}
pub fn stars(hero: &Hero) -> u8 {
    entry(hero, 1).map_or(0, |e| e.stars)
}
pub fn tooltip(hero: &Hero, n: u8) -> String {
    let Some(e) = entry(hero, n) else {
        return "暂无技能资料".into();
    };
    if e.details.is_empty() {
        return if e.passive {
            "无直接伤害"
        } else {
            "条件倍率尚未核实"
        }
        .into();
    }
    e.details.clone()
}
pub fn caption(hero: &Hero, n: u8) -> (&'static str, &'static str) {
    entry(hero, n).map_or(("", "无资料"), |e| {
        (
            &e.name,
            if hero.id == "c1089" && n == 3 {
                "需填写我军攻击力"
            } else if hero.id == "c1067" && n == 2 {
                "治疗"
            } else if matches!(hero.id.as_str(), "c2188" | "c2181") && n == 2 {
                "被动"
            } else if form(hero, 1).is_some() && n == 3 && hero.id != "c2185" {
                "变身"
            } else if e.passive {
                "非伤害"
            } else {
                "条件技"
            },
        )
    })
}
#[derive(Clone, Copy)]
pub struct Formula<'a> {
    hero: &'a Hero,
    n: u8,
    hit: Option<Hit>,
    reference: Option<&'a analysis::Skill>,
    effects: &'static [BeforeHit],
    b: Battle,
    defense: u32,
}
// 只列直接伤害增幅，激爆、恢复量和概率词条不可套用。深渊呼唤单列在 S2。
fn exclusive_damage(hero: &str, slot: u8, index: u8) -> f64 {
    match (hero, slot, index) {
        ("c1009" | "c1015" | "c1019" | "c1023" | "c1119" | "c1129" | "c2033" | "c2086", 1, 1) => {
            0.1
        }
        ("c1038" | "c1072" | "c1095" | "c1128" | "c1144", 1, 1) => 0.2,
        ("c5089", 1, 2) => 0.1,
        ("c1016", 1, 2) => 0.3,
        ("c5149", 2, 1) => 0.1,
        ("c1006" | "c1027" | "c1096" | "c1103" | "c1122" | "c1129" | "c5071", 2, 2) => 0.1,
        ("c1100" | "c1101" | "c1177", 2, 2) => 0.2,
        ("c1142", 2, 3) => 0.1,
        ("c1038", 2, 3) => 0.2,
        ("c2019" | "c2129", 3, 1) => 0.1,
        ("c1019" | "c1023" | "c1124" | "c2065", 3, 2) => 0.1,
        ("c1049", 3, 2) => 0.2,
        (
            "c1028" | "c1069" | "c1095" | "c1103" | "c1104" | "c1128" | "c2011" | "c2165" | "c5046"
            | "c5128",
            3,
            3,
        ) => 0.1,
        ("c1073" | "c1161" | "c5070", 3, 3) => 0.2,
        ("c1030", 3, 3) => 0.3,
        _ => 0.,
    }
}

impl Goal {
    pub fn formula<'a>(&self, data: &'a Inventory, hero: &'a Hero, n: u8) -> Option<Formula<'a>> {
        if self.battle.template {
            return self.equipped_formula(hero, n, Some(data));
        }
        Some(Formula {
            hero,
            n,
            hit: None,
            effects: &[],
            reference: Some(data.verified(hero, data.current_build(hero).as_ref(), n)?),
            b: self.battle,
            defense: self.target_defense.unwrap_or(1500),
        })
    }

    #[cfg(test)]
    pub fn template_formula<'a>(&self, hero: &'a Hero, n: u8) -> Option<Formula<'a>> {
        self.equipped_formula(hero, n, None)
    }

    pub fn equipped_formula<'a>(
        &self,
        hero: &'a Hero,
        n: u8,
        inventory: Option<&Inventory>,
    ) -> Option<Formula<'a>> {
        let exclusive = skills::exclusive(hero, inventory);
        let index = exclusive.map_or(0, |(_, index, _)| index);
        let mut b = Battle {
            template: true,
            ..self.battle
        };
        if hero.id == "c2181" && b.alternate {
            b.flags &= 1 << 7;
        }
        if hero.id == "c2128" {
            b.flags &= !0x7f;
        }
        let source = entry(hero, n)?;
        let slot = b.base as usize;
        let burn = usize::from(b.soulburn && source.burned[slot].is_some());
        let normal = if burn == 1 {
            source.burned[slot]
        } else {
            source.normal[slot]
        };
        let buff = (b.has(9) || b.has(11))
            .then_some(source.vs_buff[burn][slot])
            .flatten();
        let debuff = (b.has(8) || b.has(10))
            .then_some(source.vs_debuff[burn][slot])
            .flatten();
        // 快剑只在自身已有增益时替换普攻，不能用它自己施加的攻击提升触发。
        let quick_sword =
            source.quick_sword[slot].filter(|_| [0, 1, 3, 4, 5, 6].iter().any(|&i| b.has(i)));
        let mut hit = forms::resolve(
            hero,
            n,
            b,
            source,
            quick_sword.or(debuff).or(buff).or(normal),
        )?;
        if let Some(skill) = skills::get(hero, n) {
            if hero.id != "c1067" {
                hit.single &= !skill.multi_target;
            }
            if skill.no_crush {
                hit.crit = false;
                hit.crush = false;
            }
        }
        // 命中必暴技能没有非暴击命中分支。
        if hit.crit && hero.skill_crit_chance(n, 0.) >= 100. {
            hit.crush = false;
        }
        // 使用实际佩戴的词条，不能用技能槽位或主属性推断。仅修改本次攻击。
        match (hero.id.as_str(), n) {
            ("c2073", 2) if index == 1 => {
                hit.rate = 0.75;
                hit.pen = 1.;
                hit.crit = false;
                hit.crush = false;
            }
            // 内置倍率库把带专属的穿透记录成了默认值。
            ("c2128", 3) => hit.pen = if index == 1 { 0.4 } else { 0. },
            ("c1109", 3) if b.full_spirit => hit.pen = if index == 2 { 0.6 } else { 0.5 },
            ("c2038", 3) if b.stunned || (index == 1 && b.sleeping) => hit.pen = 1.,
            ("c1179", 1) if index == 2 && b.soulburn => hit.single = false,
            ("c2103", 1) if index == 1 && b.soulburn && b.first_burn => hit.power *= 1.5,
            ("c1162", 2) => {
                let ratio = if index == 2 { 0.20 } else { 0.15 };
                hit.extra = Some((
                    Scale([0., ratio, 0., 0., ratio * f64::from(b.ally_health)]),
                    0.7,
                ));
            }
            _ => {}
        }
        hit.power *= 1. + exclusive_damage(&hero.id, n, index);
        let effects: &[BeforeHit] = if (hero.id.as_str(), n, index) == ("c1007", 3, 3) {
            &[BeforeHit::CritDamage]
        } else if hero.id == "c2185" && b.alternate && n <= 2 {
            &[BeforeHit::Attack]
        } else {
            BeforeHit::for_skill(&hero.id, n, b.soulburn, quick_sword.is_some())
        };
        for buff in effects {
            buff.apply(&mut b);
        }
        Some(Formula {
            hero,
            n,
            hit: Some(hit),
            effects,
            reference: None,
            b,
            defense: self.target_defense.unwrap_or(1500),
        })
    }
}
impl Formula<'_> {
    /// 多技能偏好始终比较期望值，保留形态与战场设置，不强制每个技能都暴击。
    pub(super) fn expected(mut self) -> Self {
        self.b.hit = 0;
        self
    }

    pub(super) fn include_attributes(self, mask: &mut [bool; 9]) {
        let Some(hit) = self.hit else {
            return;
        };
        mask[0] |= hit.rate > 0.;
        if hit.rate > 0.
            && let Some((source, 0, _)) = self.hero.conversion(false)
        {
            mask[source] = true;
        }
        for i in 0..4 {
            mask[i] |= hit.bonus.0[i] != 0.
                || hit.increase.0[i] != 0.
                || hit.extra.is_some_and(|(scale, _)| scale.0[i] != 0.);
        }
        for mechanic in mechanics(&self.hero.id, self.n, self.b) {
            match mechanic {
                Mechanic::SelfLostHpFlat { .. } => mask[1] = true,
                Mechanic::StatDiff { stat, .. } if stat < mask.len() => mask[stat] = true,
                _ => {}
            }
        }
        if self.hero.id == "c4035" && self.n == 3 {
            mask[7] = true;
        }
        if self.hero.id == "c2016" && (self.n == 3 || self.b.self_state) {
            mask[2] = true;
        }
        if (self.b.alternate || self.n == 3)
            && let Some((source, 5, _)) = self.hero.conversion(true)
        {
            mask[source] = true;
        }
        if self.crit() && !(self.hero.id == "c2188" && self.b.alternate && self.n <= 2) {
            mask[4] |= self.hero.skill_crit_chance(self.n, 0.) < 100.;
            mask[5] = true;
        }
    }

    pub fn before_hit_effects(self) -> impl Iterator<Item = usize> {
        self.effects.iter().map(|&effect| effect as usize)
    }
    pub fn target_max_hp_ratio(&self) -> f64 {
        self.hit.map_or(0., |h| h.target_bonus.0[1])
            + specialty::target_hp_bonus(&self.hero.id, self.n)
    }
    pub fn target_speed_inc(&self) -> f64 {
        self.hit.map_or(0., |h| h.target_spd_inc)
    }
    pub fn triggered(&self) -> bool {
        self.b.template
            && !self.burned()
            && (entry(self.hero, self.n).is_some_and(|e| e.triggered)
                || (self.n == 2
                    && matches!(
                        self.hero.id.as_str(),
                        "c1038" | "c1103" | "c1106" | "c1162" | "c3093" | "c5149"
                    )))
    }
    pub fn burned(&self) -> bool {
        if self.hero.id == "c2148" && self.n == 1 {
            return self.b.template && self.b.soulburn;
        }
        if form(self.hero, self.n).is_some() {
            return self.b.template
                && self.b.soulburn
                && forms::can_burn(self.hero, self.n, self.b.alternate);
        }
        self.b.soulburn
            && self.b.template
            && ((self.hero.id == "c1178" && self.n == 3)
                || entry(self.hero, self.n)
                    .is_some_and(|e| e.burned[self.b.base as usize].is_some()))
    }
    pub fn hit_label(&self) -> &'static str {
        match self.b.hit {
            4 => "闪避",
            3 if self.supports(3) => "强击",
            3 => "普通",
            0 if self.b.template => "期望",
            _ if !self.crit() || self.b.hit == 2 => "普通",
            _ => "暴击",
        }
    }
    pub fn crit(&self) -> bool {
        self.hero.skill_crit_chance(self.n, 100.) > 0.
            && self
                .hit
                .map_or_else(|| self.reference.is_some_and(|r| r.crit), |h| h.crit)
    }
    fn supports(&self, hit: u8) -> bool {
        if let Some(h) = self.hit
            && h.rate == 0.
            && h.bonus.0.iter().all(|&x| x == 0.)
            && h.target_bonus.0.iter().all(|&x| x == 0.)
        {
            return false;
        }
        match hit {
            1 => self.crit(),
            3 => self.hit.is_some_and(|h| h.crush),
            _ => true,
        }
    }
    pub fn unsupported_hit(&self) -> Option<String> {
        (self.b.template && !self.supports(self.b.hit)).then(|| {
            let kind = if self.b.hit == 1 { "暴击" } else { "强击" };
            format!("S{} 无法{kind}，请选择其他伤害类型", self.n)
        })
    }
    pub fn estimate(self, plan: &Build) -> f64 {
        self.with_stats(plan, plan.stats)
    }
    pub fn with_stats(self, plan: &Build, stats: Stats) -> f64 {
        let has = |i: usize| plan.sets.iter().filter(|s| s.as_str() == SETS[i].1).count() as u8;
        self.score(stats, has(13) > 0, has(17), has(11) > 0)
    }
    #[cfg(test)]
    pub fn preview<'a>(
        self,
        stats: Stats,
        pieces: impl Iterator<Item = &'a Piece>,
    ) -> [Option<f64>; 5] {
        self.preview_with_sets(stats, pieces).0
    }

    pub fn preview_with_sets<'a>(
        mut self,
        stats: Stats,
        pieces: impl Iterator<Item = &'a Piece>,
    ) -> ([Option<f64>; 5], [u8; 3]) {
        let mut counts = [0u8; SETS.len()];
        for piece in pieces {
            counts[piece.set] += 1;
        }
        let sets = [17, 13, 11].map(|i| counts[i] / SETS[i].2);
        let mut applied = [0; 3];
        let values = std::array::from_fn(|hit| {
            self.b.hit = hit as u8;
            if !self.supports(self.b.hit) {
                return None;
            }
            let damage = self.set_damage(stats, sets);
            // 与表格共用命中分支；仅标记移除后确实改变伤害的成套效果。
            for i in 0..3 {
                if sets[i] != 0 && applied[i] == 0 {
                    let mut without = sets;
                    without[i] = 0;
                    if self.set_damage(stats, without) != damage {
                        applied[i] = sets[i];
                    }
                }
            }
            Some(damage)
        });
        (values, applied)
    }

    fn set_damage(self, stats: Stats, [torrent, pen, rage]: [u8; 3]) -> f64 {
        self.score(stats, pen > 0, torrent, rage > 0)
    }
    pub fn score(self, s: Stats, penetrate: bool, torrents: u8, rage: bool) -> f64 {
        if self.b.template
            && matches!(
                self.hero.id.as_str(),
                "c1066" | "c1113" | "c3093" | "c2111" | "c2148"
            )
            && (self.hero.id == "c2148" || !self.burned())
        {
            let branches = &entry(self.hero, self.n).unwrap().branches[self.b.base as usize];
            if !branches.is_empty() {
                return branches
                    .iter()
                    .map(|&(weight, hit)| {
                        let mut branch = self;
                        // 变体只替换倍率，不应丢失被动或技能的命中限制。
                        let mut hit = hit;
                        if let Some(parent) = self.hit {
                            hit.crush &= parent.crush;
                        }
                        branch.hit = Some(hit);
                        if self.hero.id == "c3093" && hit.rate == 1. && self.b.hit != 4 {
                            branch.b.hit = 1;
                        }
                        let weight = if self.hero.id == "c2148" && self.b.soulburn {
                            1.
                        } else {
                            weight
                        };
                        weight * branch.single_score(s, penetrate, torrents, rage)
                    })
                    .sum::<f64>()
                    .round();
            }
        }
        self.single_score(s, penetrate, torrents, rage)
    }
    fn single_score(self, mut s: Stats, penetrate: bool, torrents: u8, rage: bool) -> f64 {
        let Some(h) = self.hit else {
            return self
                .reference
                .unwrap()
                .damage(s, self.defense, penetrate, torrents);
        };
        let b = self.b;
        if let Some((source, 0, ratio)) = self.hero.conversion(false) {
            s[0] += s[source] * ratio;
        }
        if b.alternate && self.n <= 2 {
            match self.hero.id.as_str() {
                "c2181" => {
                    for stat in &mut s {
                        *stat *= 2.;
                    }
                }
                "c2188" => {
                    s[4] = 100.;
                    s[5] = 350.;
                }
                _ => (),
            }
        }
        if (b.alternate || self.n == 3)
            && let Some((source, 5, ratio)) = self.hero.conversion(true)
        {
            s[5] += s[source] * ratio;
        }
        apply_stat_buffs(&self.hero.id, self.n, b, &mut s);
        let on = |i| f64::from(b.has(i));
        let mut h = h;
        if b.template {
            apply_mechanics(&self.hero.id, self.n, b, s, &mut h);
        }
        let defense = self.defense as f64 * (1. - 0.7 * on(8) + 0.6 * on(9) + 0.3 * on(11));
        let armor = defense * b.armor_factor(h.pen, penetrate && h.single);
        let debuff = b.has(8) || b.has(10);
        let amp = 1. + 0.1 * torrents as f64 + if rage && debuff { 0.3 } else { 0. };
        let raw = (s[0] * h.rate + h.bonus.apply(s))
            * 1.871
            * h.power
            * (1. + h.increase.apply(s))
            * amp
            * (1. + 0.1 * on(7))
            * (1. + 0.15 * on(10))
            * (1. - b.reduction.min(100) as f64 / 100.)
            / (1. + armor / 300.);
        // 伤害计算面板不计入额外伤害/固定伤害；公式与提升条件在悬停「技能倍率」中说明。
        if b.hit == 4 {
            return (raw * 0.75).round();
        }
        let normal = raw.round();
        let crushing = (raw * 1.3).round();
        if b.hit == 3 {
            return if h.crush { crushing } else { normal };
        }
        if b.hit == 2 {
            return normal;
        }
        // 已命中且未暴击后才判强击。
        let noncrit = if h.crush {
            normal + (crushing - normal) * (0.3 + 0.5 * on(7))
        } else {
            normal
        };
        if !self.crit() {
            return if b.hit == 0 { noncrit.round() } else { normal };
        }

        let crit = (raw * ((s[5] + 70. * on(6)).min(350.) / 100. + h.cd)).round();
        if b.hit == 1 {
            return crit;
        }
        let chance = self
            .hero
            .skill_crit_chance(self.n, s[4] + 15. * on(7))
            .min(100.);
        (noncrit + (crit - noncrit) * chance / 100.).round()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_effects_are_scoped_to_the_equipped_unit() {
        let db = Catalog::embedded().unwrap();
        let mut goal = Goal::default();
        goal.battle.template = true;
        for hero in db.heroes.values() {
            for slot in 1..=3 {
                for index in 1..=3 {
                    let rate = exclusive_damage(&hero.id, slot, index);
                    if rate > 0. {
                        let source = if hero.id == "c5149" { 1 } else { slot };
                        let effect = &skills::get(hero, source).unwrap().exclusive[&index];
                        assert!(
                            effect.contains(&format!("伤害量提升{}%", rate * 100.)),
                            "{} {effect}",
                            hero.id
                        );
                        assert!(
                            goal.template_formula(hero, slot).is_some(),
                            "{} S{slot}",
                            hero.id
                        );
                    }
                }
            }
        }
        let equipment = |code: &str, index: u8| {
            let doc = serde_json::json!({"items":[],"heroes":[{"code":code,"exclusiveEquipment":{
                "code": format!("ex{code}01"),"op":[["acc",0.12],[format!("ek_{code}01"),index]]}}]});
            Inventory::parse_export(Path::new("fixture"), &[], &doc)
                .unwrap()
                .unwrap()
        };
        let hero = &db.heroes["c1009"];
        let plain = goal.template_formula(hero, 1).unwrap();
        let boosted = equipment("c1009", 1);
        let other = equipment("c1009", 2);
        assert_eq!(
            goal.formula(&boosted, hero, 1).unwrap().hit.unwrap().power,
            plain.hit.unwrap().power * 1.1
        );
        assert_eq!(
            goal.formula(&other, hero, 1).unwrap().hit.unwrap().power,
            plain.hit.unwrap().power
        );
        let hero = &db.heroes["c2073"];
        let plain = goal.template_formula(hero, 2).unwrap();
        let data = equipment("c2073", 1);
        let active = goal.formula(&data, hero, 2).unwrap();
        assert!(plain.crit() && plain.supports(3));
        assert!(!active.crit() && !active.supports(3));
        assert_eq!(active.hit.unwrap().pen, 1.);
        assert_eq!(plain.hit.unwrap().rate, 1.5);
        assert_eq!(active.hit.unwrap().rate, 0.75);
        let hero = &db.heroes["c2128"];
        assert_eq!(goal.template_formula(hero, 3).unwrap().hit.unwrap().pen, 0.);
        assert_eq!(
            goal.formula(&equipment("c2128", 1), hero, 3)
                .unwrap()
                .hit
                .unwrap()
                .pen,
            0.4
        );
        let hero = &db.heroes["c1007"];
        assert!(
            !goal
                .formula(&equipment("c1007", 2), hero, 3)
                .unwrap()
                .b
                .has(6)
        );
        assert!(
            goal.formula(&equipment("c1007", 3), hero, 3)
                .unwrap()
                .b
                .has(6)
        );
        let hero = &db.heroes["c1109"];
        let data = equipment("c1109", 2);
        assert_eq!(goal.formula(&data, hero, 3).unwrap().hit.unwrap().pen, 0.);
        goal.battle.full_spirit = true;
        assert_eq!(goal.formula(&data, hero, 3).unwrap().hit.unwrap().pen, 0.6);
        assert_eq!(
            goal.template_formula(hero, 3).unwrap().hit.unwrap().pen,
            0.5
        );
        let hero = &db.heroes["c1179"];
        goal.battle.soulburn = true;
        assert!(goal.template_formula(hero, 1).unwrap().hit.unwrap().single);
        assert!(
            !goal
                .formula(&equipment("c1179", 2), hero, 1)
                .unwrap()
                .hit
                .unwrap()
                .single
        );
        let hero = &db.heroes["c2038"];
        goal.battle.sleeping = true;
        assert!((goal.template_formula(hero, 3).unwrap().hit.unwrap().pen - 0.3).abs() < 1e-8);
        assert_eq!(
            goal.formula(&equipment("c2038", 1), hero, 3)
                .unwrap()
                .hit
                .unwrap()
                .pen,
            1.
        );
        let hero = &db.heroes["c1162"];
        goal.battle.ally_health = 10000;
        let data = equipment("c1162", 2);
        let formula = goal.formula(&data, hero, 2).unwrap();
        assert_eq!(formula.hit.unwrap().extra.unwrap().0.0[4], 2000.);
        assert_eq!(
            goal.template_formula(hero, 2)
                .unwrap()
                .hit
                .unwrap()
                .extra
                .unwrap()
                .0
                .0[4],
            1500.
        );
    }

    #[test]
    fn hero_specific_mechanics_match_exact_formulas() {
        let db = Catalog::embedded().unwrap();
        let stats = [3500., 30000., 1200., 220., 100., 300., 0., 0., 3.];

        // 1. 凯隆 (c1023) S1 / S3 损血增伤 + 带强化 S1 转群体
        let kayron = &db.heroes["c1023"];
        let mut goal = Goal::default();
        goal.battle.template = true;
        let full = goal
            .template_formula(kayron, 3)
            .unwrap()
            .score(stats, false, 0, false);
        goal.battle.self_lost_hp = Some(50);
        let half = goal
            .template_formula(kayron, 3)
            .unwrap()
            .score(stats, false, 0, false);
        goal.battle.self_lost_hp = Some(100);
        let low = goal
            .template_formula(kayron, 3)
            .unwrap()
            .score(stats, false, 0, false);
        assert!(
            (half / full - 1.2).abs() < 0.01,
            "S3 half={half} full={full}"
        );
        assert!((low / full - 1.4).abs() < 0.01, "S3 low={low} full={full}");
        let mut s1_goal = Goal::default();
        s1_goal.battle.template = true;
        let s1_full = s1_goal
            .template_formula(kayron, 1)
            .unwrap()
            .score(stats, true, 0, false);
        s1_goal.battle.self_lost_hp = Some(100);
        let s1_low = s1_goal
            .template_formula(kayron, 1)
            .unwrap()
            .score(stats, true, 0, false);
        assert!(
            (s1_low / s1_full - 1.2).abs() < 0.01,
            "S1 low={s1_low} full={s1_full}"
        );
        // 带攻击提升时 S1 变全体，不吃穿透套。
        s1_goal.battle.flags |= 1 << 0;
        let aoe_no_pen = s1_goal
            .template_formula(kayron, 1)
            .unwrap()
            .score(stats, false, 0, false);
        let aoe_with_pen = s1_goal
            .template_formula(kayron, 1)
            .unwrap()
            .score(stats, true, 0, false);
        assert_eq!(aoe_no_pen, aoe_with_pen);

        // 2. 克劳乌 (c1070) S3 & 律荷 (c1131) S3 自身已损生命值固定追加伤害
        let krau = &db.heroes["c1070"];
        let mut kg = Goal::default();
        kg.battle.template = true;
        kg.battle.self_lost_hp = Some(100);
        let k_stats = [1000., 30000., 1600., 200., 15., 150., 0., 0., 3.];
        let k_dmg = kg
            .template_formula(krau, 3)
            .unwrap()
            .score(k_stats, false, 0, false);
        let k_expected = ((1000. * 0.3 + 30000. * 0.53571) * 1.871_f64).round();
        assert!(
            (k_dmg - k_expected).abs() <= 2.,
            "krau={k_dmg} exp={k_expected}"
        );
        kg.battle.soulburn = true;
        let k_burn = kg
            .template_formula(krau, 3)
            .unwrap()
            .score(k_stats, false, 0, false);
        let k_burn_exp = ((1000. * 0.3 + 30000. * 0.26785) * 1.871_f64).round();
        assert!(
            (k_burn - k_burn_exp).abs() <= 2.,
            "krau_burn={k_burn} exp={k_burn_exp}"
        );

        let yulha = &db.heroes["c1131"];
        let mut yg = Goal::default();
        yg.battle.template = true;
        yg.battle.self_lost_hp = Some(90);
        let y_dmg = yg
            .template_formula(yulha, 3)
            .unwrap()
            .score(k_stats, false, 0, false);
        let y_exp = ((1000. * 0.5 + 27000. * 0.31) * 1.871 * 1.3_f64).round();
        assert!((y_dmg - y_exp).abs() <= 2., "yulha={y_dmg} exp={y_exp}");
        yg.battle.soulburn = true;
        let y_burn = yg
            .template_formula(yulha, 3)
            .unwrap()
            .score(k_stats, false, 0, false);
        let y_burn_exp = ((1000. * 0.5 + 27000. * 0.42) * 1.871 * 1.3_f64).round();
        assert!(
            (y_burn - y_burn_exp).abs() <= 2.,
            "yulha_burn={y_burn} exp={y_burn_exp}"
        );

        // 3. 绮世 (c1006) S3 自身当前生命%（不重复叠加内置 0.35）
        let kise = &db.heroes["c1006"];
        let mut kig = Goal::default();
        kig.battle.template = true;
        let full_hp = kig
            .template_formula(kise, 3)
            .unwrap()
            .score(stats, false, 0, false);
        kig.battle.self_lost_hp = Some(100);
        let zero_hp = kig
            .template_formula(kise, 3)
            .unwrap()
            .score(stats, false, 0, false);
        assert!(
            (full_hp / zero_hp - 1.35).abs() < 0.01,
            "kise full={full_hp} zero={zero_hp}"
        );

        // 4. 赛兹 (c1038) S1 / S3 目标已损生命%
        let sez = &db.heroes["c1038"];
        let mut sg = Goal::default();
        sg.battle.template = true;
        let s3_full = sg
            .template_formula(sez, 3)
            .unwrap()
            .score(stats, false, 0, false);
        sg.battle.lost_hp = Some(100);
        let s3_low = sg
            .template_formula(sez, 3)
            .unwrap()
            .score(stats, false, 0, false);
        assert!((s3_low / s3_full - 1.3).abs() < 0.01);

        // 5. 查尔斯 (c1027) S3 敌方人数 1..=4
        let charles = &db.heroes["c1027"];
        let mut cg = Goal::default();
        cg.battle.template = true;
        let c1 = cg
            .template_formula(charles, 3)
            .unwrap()
            .score(stats, false, 0, false);
        cg.battle.target_count = Some(4);
        let c4 = cg
            .template_formula(charles, 3)
            .unwrap()
            .score(stats, false, 0, false);
        assert!((c1 / c4 - 1.801).abs() < 0.01, "c1={c1} c4={c4}");

        // 6. 幻影的泰妮布里雅 (c2050) S3 目标弱化数
        let stene = &db.heroes["c2050"];
        let mut tg = Goal::default();
        tg.battle.template = true;
        let t0 = tg
            .template_formula(stene, 3)
            .unwrap()
            .score(stats, false, 0, false);
        tg.battle.target_debuffs = Some(5);
        let t5 = tg
            .template_formula(stene, 3)
            .unwrap()
            .score(stats, false, 0, false);
        assert!((t5 / t0 - 2.0).abs() < 0.01, "t5={t5} t0={t0}");

        // 7. 菲奥雷托 (c1074) S3 专注点数
        let violet = &db.heroes["c1074"];
        let mut vg = Goal::default();
        vg.battle.template = true;
        let v0 = vg
            .template_formula(violet, 3)
            .unwrap()
            .score(stats, false, 0, false);
        vg.battle.focus = Some(5);
        let v5 = vg
            .template_formula(violet, 3)
            .unwrap()
            .score(stats, false, 0, false);
        assert!((v5 / v0 - 1.75).abs() < 0.01);

        // 8. 斐妮 (c1170) S3 伤口比例
        let fenne = &db.heroes["c1170"];
        let mut fg = Goal::default();
        fg.battle.template = true;
        let f0 = fg
            .template_formula(fenne, 3)
            .unwrap()
            .score(stats, false, 0, false);
        fg.battle.injury = Some(50);
        let f50 = fg
            .template_formula(fenne, 3)
            .unwrap()
            .score(stats, false, 0, false);
        assert!((f50 / f0 - 1.75).abs() < 0.01);

        // 9. 亚露嘉 (c1124) S3 目标护盾 + 战斗型玛雅 (c2032) S3 目标<30%
        let arunka = &db.heroes["c1124"];
        let mut ag = Goal::default();
        ag.battle.template = true;
        let a0 = ag
            .template_formula(arunka, 3)
            .unwrap()
            .score(stats, false, 0, false);
        ag.battle.target_shield = true;
        let a1 = ag
            .template_formula(arunka, 3)
            .unwrap()
            .score(stats, false, 0, false);
        assert!((a1 / a0 - 3.4).abs() < 0.01);

        let fmaya = &db.heroes["c2032"];
        let mut mg = Goal::default();
        mg.battle.template = true;
        let m0 = mg
            .template_formula(fmaya, 3)
            .unwrap()
            .score(stats, false, 0, false);
        mg.battle.target_low_hp = true;
        let m1 = mg
            .template_formula(fmaya, 3)
            .unwrap()
            .score(stats, false, 0, false);
        assert!((m1 / m0 - 4.0).abs() < 0.01);

        // 10. 最强模特璐璐卡 (c2082) S3 速度差穿透
        let tml = &db.heroes["c2082"];
        let mut llg = Goal::default();
        llg.battle.template = true;
        llg.battle.target_stat = Some(220); // diff=0 -> 50% pen
        let p50 = llg
            .template_formula(tml, 3)
            .unwrap()
            .score(stats, false, 0, false);
        llg.battle.target_stat = Some(20); // diff=200 -> 100% pen
        let p100 = llg
            .template_formula(tml, 3)
            .unwrap()
            .score(stats, false, 0, false);
        assert!(p100 > p50);
    }

    #[test]
    fn preview_uses_only_active_sets_and_possible_hits() {
        let catalog = Catalog::embedded().unwrap();
        let goal = Goal::default();
        let pair = [0, 1].map(|slot| {
            Piece::parse(
                &json!({
                    "gear":SLOT_KEYS[slot], "set":"PenetrationSet", "level":90, "enhance":15,
                    "main":{"type":"Attack","value":525}, "substats":[]
                }),
                slot,
            )
            .unwrap()
        });
        for (id, single) in [
            ("c1001", true),
            ("c1007", false),
            ("c1005", false),
            ("c1008", true),
        ] {
            let hero = &catalog.heroes[id];
            let formula = goal.template_formula(hero, 1).unwrap();
            let baseline = formula.preview(hero.base, std::iter::empty());
            let one = formula.preview(hero.base, pair[..1].iter());
            let two = formula.preview(hero.base, pair.iter());
            assert_eq!(baseline, one, "{id}");
            assert!(one.iter().all(Option::is_some), "{id}");
            assert_eq!(two[0] > one[0], single, "{id}");
            assert_eq!(
                two[0],
                Some(formula.score(hero.base, true, 0, false)),
                "{id}"
            );
        }
        for (id, slot) in [("c1128", 1), ("c1168", 3), ("c1133", 3)] {
            let hero = &catalog.heroes[id];
            let formula = goal.template_formula(hero, slot).unwrap();
            let values = formula.preview(hero.base, pair.iter());
            assert_eq!([values[1], values[3]], [None, None], "{id}");
            assert_eq!(values[0], values[2], "{id}");
            for kind in [1, 3] {
                let mut unsupported = formula;
                unsupported.b.hit = kind;
                assert!(unsupported.unsupported_hit().is_some(), "{id}");
            }
        }
        assert!(goal.template_formula(&catalog.heroes["c2188"], 2).is_none());
    }
    #[test]
    fn crushing_only_weights_noncritical_hits() {
        let db = Catalog::embedded().unwrap();
        let goal = Goal::default();
        let mut f = goal.template_formula(&db.heroes["c1007"], 2).unwrap();
        let stats = [3000., 14000., 1100., 200., 25., 250., 0., 0., 3.];
        for (advantage, critical, crushing) in [(false, 0.25, 0.3), (true, 0.4, 0.8)] {
            if advantage {
                f.b.flags |= 1 << 7;
            }
            let [expected, crit, normal, strong, _] = f.preview(stats, std::iter::empty());
            let noncrit = normal.unwrap() * (1. - crushing) + strong.unwrap() * crushing;
            assert_eq!(
                expected,
                Some((noncrit * (1. - critical) + crit.unwrap() * critical).round())
            );
        }
        for (id, slot) in [("c2129", 3), ("c2009", 1), ("c2009", 3), ("c3121", 3)] {
            let guaranteed = goal.template_formula(&db.heroes[id], slot).unwrap();
            assert!(!guaranteed.supports(3), "{id} S{slot}");
            let values = guaranteed.preview(stats, std::iter::empty());
            assert_eq!(values[0], values[1], "{id} S{slot}");
        }
        let no_crit = goal.template_formula(&db.heroes["c1159"], 3).unwrap();
        assert!(!no_crit.supports(1) && no_crit.supports(3));
    }
    #[test]
    fn triggered_damage_uses_the_embedded_attack_once() {
        let db = Catalog::embedded().unwrap();
        let mut goal = Goal::default();
        let vildred = &db.heroes["c1007"];
        let stats = [3000., 14000., 1100., 200., 100., 250., 0., 0., 3.];
        for base in [false, true] {
            goal.battle.base = base;
            let f = goal.template_formula(vildred, 2).unwrap();
            assert!(f.triggered());
            let values = f.preview(stats, std::iter::empty());
            let raw =
                4500_f64 * 0.5 * 1.871 * (if base { 1. } else { 1.3 }) * (1. + 200. * 0.001125)
                    / 6.;
            assert_eq!(values[2], Some(raw.round()));
            assert_eq!(values[0], Some((raw * 2.5).round()));
            assert_eq!(values[0], values[1]);
        }
        assert!(!goal.template_formula(vildred, 1).unwrap().triggered());
        for (id, slot) in [("c4141", 2), ("c2036", 2)] {
            assert!(
                goal.template_formula(&db.heroes[id], slot)
                    .unwrap()
                    .triggered()
            );
        }
        assert!(goal.template_formula(&db.heroes["c3093"], 2).is_some());
        assert!(goal.template_formula(&db.heroes["c1066"], 2).is_none());
    }

    #[test]
    fn before_hit_effects_are_local_and_never_double_counted() {
        let db = Catalog::embedded().unwrap();
        let hero = &db.heroes["c5128"];
        let mut goal = Goal::default();
        let stats = [3000., 14000., 1100., 200., 100., 250., 0., 0., 3.];
        let normal = |g: &Goal| {
            g.template_formula(hero, 2)
                .unwrap()
                .preview(stats, std::iter::empty())[2]
                .unwrap()
        };
        let raw = 3000_f64 * 1.25 * 1.871 * 1.3 / (1. + 750. / 300.);
        assert_eq!(normal(&goal), (raw * 1.5).round());
        assert_eq!(goal.battle.flags, 0);
        assert_eq!(goal.template_formula(hero, 1).unwrap().b.flags, 0);
        for (burn, rate) in [(false, 1.1), (true, 1.35)] {
            goal.battle.soulburn = burn;
            let s3 = goal.template_formula(hero, 3).unwrap();
            assert_eq!(s3.b.flags, 1 << 3);
            let expected = (3000_f64 * 1.3 * rate * 1.871 * 1.3 / 6.).round();
            assert_eq!(s3.preview(stats, std::iter::empty())[2], Some(expected));
            goal.battle.toggle(3);
            assert_eq!(
                goal.template_formula(hero, 3)
                    .unwrap()
                    .preview(stats, std::iter::empty())[2],
                Some(expected)
            );
            goal.battle.toggle(3);
        }
        goal.battle.soulburn = false;
        goal.battle.toggle(0);
        assert_eq!(normal(&goal), (raw * 1.5).round());
        goal.battle.toggle(1);
        assert_eq!(normal(&goal), (raw * 1.75).round());
        goal.battle.toggle(0);
        assert_eq!(
            goal.template_formula(&db.heroes["c1158"], 3)
                .unwrap()
                .b
                .flags,
            2
        );
        assert_eq!(goal.battle.flags, 1);
        goal.battle = Battle::default();
        goal.battle.soulburn = true;
        for (id, slot, flag) in [
            ("c1173", 1, 0),
            ("c2007", 3, 0),
            ("c2071", 3, 3),
            ("c1028", 2, 12),
        ] {
            assert!(
                goal.template_formula(&db.heroes[id], slot)
                    .unwrap()
                    .b
                    .has(flag),
                "{id}"
            );
        }
    }

    #[test]
    fn all_pre_attack_effects_have_a_formula_and_an_icon() {
        let db = Catalog::embedded().unwrap();
        let mut goal = Goal::default();
        let mut checked = 0;
        for hero in db.heroes.values() {
            for slot in 1..=3 {
                let Some(skill) = skills::get(hero, slot) else {
                    continue;
                };
                for burn in [false, true] {
                    if burn && skill.burn.is_empty() {
                        continue;
                    }
                    goal.battle.soulburn = burn;
                    let effects = BeforeHit::for_skill(&hero.id, slot, burn, false);
                    if effects.is_empty() {
                        continue;
                    }
                    checked += 1;
                    let f = goal
                        .template_formula(hero, slot)
                        .unwrap_or_else(|| panic!("{} S{}", hero.id, slot));
                    for effect in effects {
                        let icon = match effect {
                            BeforeHit::Attack => "stic_att_up",
                            BeforeHit::GreaterAttack => "stic_att_up2",
                            BeforeHit::Vigor => "stic_haki",
                            BeforeHit::CritDamage => "stic_cridmg_up",
                            BeforeHit::Madness => "stic_madness",
                            BeforeHit::UnleashedAura => "stic_unleashed_aura",
                            BeforeHit::OverloadAura => "stic_overload_aura",
                        };
                        assert!(f.b.has(*effect as usize));
                        assert!(
                            skill.effects.iter().any(|e| e.icon == icon)
                                || (burn && skill.burn.contains("攻击力大幅提升")),
                            "{} S{} {icon}",
                            hero.id,
                            slot
                        );
                    }
                }
            }
        }
        assert!(checked >= 33);
        goal.battle.soulburn = true;
        assert_eq!(
            goal.template_formula(&db.heroes["c1178"], 3)
                .unwrap()
                .b
                .flags,
            2
        );
        goal.battle = Battle::default();
        let hero = &db.heroes["c2103"];
        assert_eq!(goal.template_formula(hero, 1).unwrap().b.flags, 0);
        goal.battle.toggle(5);
        let quick = goal.template_formula(hero, 1).unwrap();
        assert_eq!(quick.hit.unwrap().pen, 0.5);
        assert!(quick.b.has(0));
        // 雪花 S2 前置计入魔剑解放（攻击 +200%），战术型可丽 S3 前置计入超载（攻击、速度 +50%）。
        goal.battle = Battle::default();
        let setsuka = goal.template_formula(&db.heroes["c1176"], 2).unwrap();
        assert!(setsuka.b.has(BeforeHit::UnleashedAura as usize));
        assert_eq!(goal.battle.flags, 0);
        let coli = goal.template_formula(&db.heroes["c5033"], 3).unwrap();
        assert!(coli.b.has(BeforeHit::OverloadAura as usize));
        assert_eq!(goal.battle.flags, 0);
        let s = [2000., 14000., 1100., 200., 100., 250., 0., 0., 3.];
        assert_eq!(
            effective_stats(&db.heroes["c1176"], 2, s, setsuka.b)[0],
            6000.
        );
        let coli_stats = effective_stats(&db.heroes["c5033"], 3, s, coli.b);
        assert_eq!(coli_stats[0], 3000.);
        assert_eq!(coli_stats[3], 300.);
    }

    #[test]
    fn every_direct_attack_has_a_preview() {
        let db = Catalog::embedded().unwrap();
        let mut goal = Goal::default();
        goal.battle.ally_attack = 4000;
        for hero in db.heroes.values() {
            for n in 1..=3 {
                let Some(skill) = skills::get(hero, n) else {
                    continue;
                };
                let positive_rate = skill.multipliers.iter().flat_map(|g| &g.rows).any(|r| {
                    r.strip_prefix("基础倍率(Attack Rate)：")
                        .and_then(|v| v.parse::<f64>().ok())
                        .is_some_and(|rate| rate > 0.)
                });
                // 暴击率/攻防被动与团队吸血的图鉴内也有倍率占位。
                if !positive_rate || (n == 2 && matches!(hero.id.as_str(), "c1066" | "c3075")) {
                    continue;
                }
                goal.battle.alternate = matches!(hero.id.as_str(), "c2181" | "c2188") && n == 2;
                let f = goal
                    .template_formula(hero, n)
                    .unwrap_or_else(|| panic!("{} S{}", hero.id, n));
                assert!(
                    f.preview(hero.base, std::iter::empty())[0].unwrap() > 0.,
                    "{} S{}",
                    hero.id,
                    n
                );
            }
        }
    }

    #[test]
    fn alternate_attacks_and_condition_inputs() {
        let db = Catalog::embedded().unwrap();
        let mut goal = Goal::default();
        let stats = [3000., 14000., 1100., 200., 50., 250., 0., 0., 3.];
        let damage = |g: &Goal, id: &str, n| {
            g.template_formula(&db.heroes[id], n)
                .unwrap()
                .preview(stats, std::iter::empty())
        };
        for id in ["c2181", "c2188"] {
            assert!(goal.template_formula(&db.heroes[id], 2).is_none());
        }
        goal.battle.alternate = true;
        let psyche = damage(&goal, "c2188", 2);
        assert_eq!(psyche[0], psyche[1]);
        assert_eq!(
            psyche[1],
            Some(((3000_f64 * 1.5 + 1100. * 1.85) * 1.871 * 3.5 / 2.5).round())
        );
        let notos = damage(&goal, "c2181", 2);
        assert_eq!(
            notos[2],
            Some(((6000_f64 * 0.6 + 28000. * 0.2) * 1.871 * 1.26 / 3.5).round())
        );
        goal.battle.soulburn = true;
        assert!(damage(&goal, "c2181", 2)[2] > notos[2]);
        assert!(
            goal.template_formula(&db.heroes["c2185"], 2)
                .unwrap()
                .b
                .has(0)
        );
        assert!(
            !goal
                .template_formula(&db.heroes["c1067"], 1)
                .unwrap()
                .hit
                .unwrap()
                .single
        );
        goal.battle = Battle::default();
        for id in ["c1066", "c1113", "c3093", "c2111", "c2148"] {
            assert!(
                entry(&db.heroes[id], 1)
                    .unwrap()
                    .branches
                    .iter()
                    .all(|v| v.len() >= 2),
                "{id}"
            );
        }
        let standard = damage(&goal, "c2148", 1);
        goal.battle.soulburn = true;
        assert!(damage(&goal, "c2148", 1)[0] > standard[0]);
        goal.battle.ally_attack = 5000;
        let ally = damage(&goal, "c1089", 3);
        goal.battle.taunted = true;
        assert!(damage(&goal, "c1089", 3)[2] > ally[2]);
        let threshold = damage(&goal, "c1038", 2);
        goal.battle.lost_hp = Some(95);
        assert!(damage(&goal, "c1038", 2)[2] > threshold[2]);
    }
    #[test]
    fn metadata_handles_own_turn_and_qualified_variants() {
        let db = Catalog::embedded().unwrap();
        let psyche = &db.heroes["c2188"];
        assert_eq!(stars(psyche), 5);
        assert_eq!(stars(&db.heroes["c5001"]), 3);
        let hit = entry(psyche, 1).unwrap().normal[0].unwrap();
        assert_eq!((hit.rate, hit.bonus.0[2], hit.power), (0.6, 0.8, 1.26));
        assert_eq!(form(psyche, 2).unwrap().1, "光明激流");
        assert!(entry(&db.heroes["c1008"], 1).unwrap().normal[0].is_some());
        assert!(
            entry(&db.heroes["c1055"], 3).unwrap().normal[0]
                .unwrap()
                .extra
                .is_some()
        );
        let debuff = entry(&db.heroes["c1016"], 3).unwrap().vs_debuff[0][0].unwrap();
        assert_eq!(debuff.increase.0[4], 0.5);
    }
    #[test]
    fn offline_damage_uses_buff_sets_and_target() {
        let db = Catalog::embedded().unwrap();
        let hero = &db.heroes["c1001"];
        let skill = entry(&db.heroes["c1119"], 1).unwrap();
        assert!(skill.burned[0].unwrap().rate > skill.normal[0].unwrap().rate);
        assert!(
            Goal::default()
                .template_formula(&db.heroes["c1089"], 3)
                .is_none()
        );
        let mut f = Formula {
            hero,
            n: 2,
            hit: entry(hero, 2).unwrap().normal[0],
            effects: &[],
            reference: None,
            b: Battle::default(),
            defense: 1500,
        };
        let s = [3000., 14000., 1100., 200., 50., 250., 0., 0., 3.];
        f.b.hit = 2;
        let dmg = |f: Formula<'_>| f.score(s, false, 0, false);
        assert_eq!(dmg(f), (3000_f64 * 1.5 * 1.871 * 1.3 / 6.).round());
        let mut check = f;
        check.hit.as_mut().unwrap().single = true;
        assert!(check.set_damage(s, [0, 1, 0]) > dmg(check));
        check.hit.as_mut().unwrap().single = false;
        assert_eq!(check.set_damage(s, [0, 1, 0]), dmg(check));
        assert_eq!(check.set_damage(s, [0, 0, 1]), dmg(check));
        check.b.flags |= 1 << 8;
        assert!(check.set_damage(s, [0, 0, 1]) > dmg(check));
        assert!((check.set_damage(s, [1, 0, 1]) - dmg(check) * 1.4).abs() <= 1.2);
        let plain = 3000_f64 * 1.5 * 1.871 * 1.3 / 6.;
        for pairs in 1..=3 {
            assert_eq!(
                f.score(s, false, pairs, false),
                (plain * (1. + 0.1 * f64::from(pairs))).round()
            );
        }
        f.b.hit = 3;
        assert_eq!(dmg(f), (plain * 1.3).round());
        f.b.hit = 4;
        assert_eq!(dmg(f), (plain * 0.75).round());
        f.b.pen_resist = 30;
        assert_eq!(f.b.armor_factor(0., false), 1.);
        assert!((f.b.armor_factor(0.5, true) - 0.65 * 0.895).abs() < 1e-9);
        f.b.pen_resist = 100;
        assert_eq!(f.b.armor_factor(1., true), 1.);
        f.b.pen_resist = 0;
        f.b.hit = 1;
        let crit = dmg(f);
        f.b.hit = 0;
        assert!(dmg(f) < crit);
        f.b.toggle(0);
        f.b.toggle(1);
        assert!(!f.b.has(0));
        f.b.toggle(8);
        assert!(dmg(f) > crit);
        assert!(f.score(s, true, 2, true) > dmg(f));
        f.b.reduction = 100;
        assert_eq!(dmg(f), 0.);
    }

    #[test]
    fn full_audit_fixes_match_exact_formulas() {
        let db = Catalog::embedded().unwrap();
        let mut goal = Goal::default();
        goal.battle.template = true;

        // 1. 雪花 (c1176) S2：魔剑解放 (+200% ATK) + 强化乘区 (0.95*1.35) + 默认消耗全部生命 (99% => +39.6%)。
        let setsuka = &db.heroes["c1176"];
        let s = [1829., 29542., 900., 180., 100., 239., 0., 0., 3.];
        let s2_def = goal
            .template_formula(setsuka, 2)
            .unwrap()
            .score(s, false, 0, false);
        let raw_s2 = (1829_f64 * 3.0 * 0.9) * 1.871 * (0.95 * 1.35) * (1. + 0.40 * 0.99) / 6.;
        assert_eq!(s2_def, (raw_s2 * 2.39).round());
        goal.battle.self_lost_hp = Some(0);
        let s2_full = goal
            .template_formula(setsuka, 2)
            .unwrap()
            .score(s, false, 0, false);
        let raw_full = (1829_f64 * 3.0 * 0.9) * 1.871 * (0.95 * 1.35) / 6.;
        assert_eq!(s2_full, (raw_full * 2.39).round());
        goal.battle.self_lost_hp = Some(100);
        let s2_empty = goal
            .template_formula(setsuka, 2)
            .unwrap()
            .score(s, false, 0, false);
        assert_eq!(s2_empty, (raw_full * 1.40 * 2.39).round());
        assert!(s2_def > s2_full && s2_empty > s2_def);

        // 2. 武斗家肯恩 (c2047) S2：默认不虚增损血，填写损血不覆盖 +30% 技能强化。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let mken = &db.heroes["c2047"];
        let base_mken = goal.template_formula(mken, 2).unwrap().score(
            [3000., 15000., 1000., 150., 100., 250., 0., 0., 3.],
            false,
            0,
            false,
        );
        goal.battle.self_lost_hp = Some(50);
        let half_mken = goal.template_formula(mken, 2).unwrap().score(
            [3000., 15000., 1000., 150., 100., 250., 0., 0., 3.],
            false,
            0,
            false,
        );
        assert!((half_mken / base_mken - 1.20).abs() < 0.005);

        // 3. 一轮孤月维尔萝娜 (c2071) S2：修复 pow 1.3 与 damageIncrease 0.3 双倍计入（应为 1.3 而非 1.69）。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let lermia_s2 = goal.template_formula(&db.heroes["c2071"], 2).unwrap();
        let hit = lermia_s2.hit.unwrap();
        assert!((hit.power - 1.3).abs() < 1e-6);
        assert!((hit.increase.0[4]).abs() < 1e-6);

        // 4. 固定额外伤害不再计入伤害面板（改为在悬停「技能倍率」中说明）。
        for (id, slot) in [
            ("c1060", 3),
            ("c1168", 3),
            ("c2023", 3),
            ("c5112", 1),
            ("c5112", 3),
        ] {
            let f = goal.template_formula(&db.heroes[id], slot).unwrap();
            let [_, _, normal, _, miss] = f.preview(hero_stats_fixture(), std::iter::empty());
            assert!(
                normal.unwrap() < 4000.
                    && (miss.unwrap() - (normal.unwrap() * 0.75).round()).abs() <= 1.,
                "{id} S{slot}: normal={normal:?} miss={miss:?}"
            );
        }
        let winter = goal.template_formula(&db.heroes["c1139"], 3).unwrap();
        let [_, w_crit, w_norm, _, w_miss] = winter.preview(
            [3000., 10000., 900., 260., 100., 250., 0., 0., 3.],
            std::iter::empty(),
        );
        assert!(
            (w_crit.unwrap() - (w_norm.unwrap() * 2.5)).abs() <= 2.
                && (w_miss.unwrap() - (w_norm.unwrap() * 0.75).round()).abs() <= 1.,
            "winter crit={w_crit:?} norm={w_norm:?} miss={w_miss:?}"
        );
        // 纯额外伤害技能（赛娜 S2）面板显示为非伤害。
        let senya_s2 = goal.template_formula(&db.heroes["c1106"], 2).unwrap();
        assert_eq!(
            senya_s2.preview(hero_stats_fixture(), std::iter::empty()),
            [None; 5]
        );

        // 5. targetBonusAtt（艾碧拉 c1148 S3 / 智武 c1133 S3 / 镇魂罗安纳 c2102 S3）。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let abigail = &db.heroes["c1148"];
        let no_hp =
            goal.template_formula(abigail, 3)
                .unwrap()
                .score(hero_stats_fixture(), false, 0, false);
        goal.battle.target_hp = Some(20000);
        let with_hp =
            goal.template_formula(abigail, 3)
                .unwrap()
                .score(hero_stats_fixture(), false, 0, false);
        assert!(with_hp - no_hp > 7000., "no_hp={no_hp} with_hp={with_hp}");
        assert!(
            goal.template_formula(&db.heroes["c1133"], 3)
                .unwrap()
                .target_max_hp_ratio()
                > 0.18
        );
        assert!(
            goal.template_formula(&db.heroes["c2102"], 3)
                .unwrap()
                .target_max_hp_ratio()
                > 0.08
        );

        // 6. targetDamageIncrease.speed（岚 c1118 S3 / 杀手席德 c2014 S3）。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let ran_base = goal
            .template_formula(&db.heroes["c1118"], 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
        goal.battle.target_stat = Some(300);
        let ran_fast = goal
            .template_formula(&db.heroes["c1118"], 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
        assert!(ran_fast > ran_base);

        // 7. 条件防御穿透：莱伊卡 (c2099) 标靶、雅蜜琪 (c3158) 低血量、暗鲁特比 (c2069) 烧魂叠层。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let laika_plain = goal
            .template_formula(&db.heroes["c2099"], 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
        goal.battle.toggle(10);
        let laika_target = goal
            .template_formula(&db.heroes["c2099"], 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
        assert!(laika_target / laika_plain > 2.0);

        goal.battle = Battle::default();
        goal.battle.template = true;
        let amiki_full = goal
            .template_formula(&db.heroes["c3158"], 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
        goal.battle.self_lost_hp = Some(75);
        let amiki_low = goal
            .template_formula(&db.heroes["c3158"], 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
        assert!(amiki_low > amiki_full * 1.5);

        goal.battle = Battle::default();
        goal.battle.template = true;
        let dlud_0 = goal
            .template_formula(&db.heroes["c2069"], 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
        goal.battle.stacks = Some(2);
        let dlud_2 = goal
            .template_formula(&db.heroes["c2069"], 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
        assert!(dlud_2 > dlud_0 * 2.0);

        // 8. attackIncrease（流浪勇士雷欧 c2029 S1 弱化条件 +0.1）。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let leo_plain = goal
            .template_formula(&db.heroes["c2029"], 1)
            .unwrap()
            .hit
            .unwrap()
            .rate;
        goal.battle.toggle(10);
        let leo_debuff = goal
            .template_formula(&db.heroes["c2029"], 1)
            .unwrap()
            .hit
            .unwrap()
            .rate;
        assert!((leo_debuff - (leo_plain + 0.1)).abs() < 1e-6);
    }

    #[test]
    fn specialty_change_damage_and_dual_attack_runes_apply() {
        let db = Catalog::embedded().unwrap();
        let mut goal = Goal::default();
        goal.battle.template = true;

        // c4035 指挥官萝里娜：夹攻 +27%（合计 30%）；抵抗 >= 200% 时 S3 穿透防御 50%；S1 +10%、S3 +20%。
        let lorina = &db.heroes["c4035"];
        assert!((lorina.base[8] - 30.).abs() < 1e-6);
        let low_res = [3500., 10000., 900., 180., 100., 280., 0., 150., 30.];
        let high_res = [3500., 10000., 900., 180., 100., 280., 0., 200., 30.];
        let s3_low = goal
            .template_formula(lorina, 3)
            .unwrap()
            .score(low_res, false, 0, false);
        let s3_high = goal
            .template_formula(lorina, 3)
            .unwrap()
            .score(high_res, false, 0, false);
        assert!(s3_high > s3_low * 1.4, "low={s3_low} high={s3_high}");

        // c4012 夏日学生雅莉莎：S3 目标最大生命 5% 附加伤害。
        let alexa = &db.heroes["c4012"];
        let f_alexa = goal.template_formula(alexa, 3).unwrap();
        assert!((f_alexa.target_max_hp_ratio() - 0.05).abs() < 1e-6);
        let a0 = f_alexa.score(hero_stats_fixture(), false, 0, false);
        goal.battle.target_hp = Some(20000);
        let a20 =
            goal.template_formula(alexa, 3)
                .unwrap()
                .score(hero_stats_fixture(), false, 0, false);
        assert!(
            (a20 / a0 - (1. + 1000. / 4500.)).abs() < 0.002,
            "a0={a0} a20={a20}"
        );

        // c4025 混沌教巨斧大将军：伤口增伤 +40%。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let axe = &db.heroes["c4025"];
        let axe_0 =
            goal.template_formula(axe, 2)
                .unwrap()
                .score(hero_stats_fixture(), false, 0, false);
        goal.battle.injury = Some(50);
        let axe_50 =
            goal.template_formula(axe, 2)
                .unwrap()
                .score(hero_stats_fixture(), false, 0, false);
        assert!(axe_50 > axe_0 * 1.15, "axe_0={axe_0} axe_50={axe_50}");

        // c4103 自卫队队长格伦：夹攻 +2%（合计 5%）；生命 >= 50% 时增伤 +20%。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let glenn = &db.heroes["c4103"];
        assert!((glenn.base[8] - 5.).abs() < 1e-6);
        let g_full =
            goal.template_formula(glenn, 2)
                .unwrap()
                .score(hero_stats_fixture(), false, 0, false);
        goal.battle.self_lost_hp = Some(60);
        let g_low =
            goal.template_formula(glenn, 2)
                .unwrap()
                .score(hero_stats_fixture(), false, 0, false);
        assert!(
            (g_full / g_low - 1.30 / 1.10).abs() < 0.01,
            "full={g_full} low={g_low}"
        );

        // c4144 救援者艾庭：S3 对暗属性 +20%。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let adin = &db.heroes["c4144"];
        let adin_plain =
            goal.template_formula(adin, 3)
                .unwrap()
                .score(hero_stats_fixture(), false, 0, false);
        goal.battle.target_element = true;
        let adin_dark =
            goal.template_formula(adin, 3)
                .unwrap()
                .score(hero_stats_fixture(), false, 0, false);
        assert!(
            (adin_dark / adin_plain - 1.2).abs() < 0.01,
            "plain={adin_plain} dark={adin_dark}"
        );

        // c4013 / c4071 已写入上游 heroSkills 的增伤不重复叠加。
        goal.battle = Battle::default();
        goal.battle.template = true;
        assert!(
            (goal
                .template_formula(&db.heroes["c4013"], 1)
                .unwrap()
                .hit
                .unwrap()
                .increase
                .0[4]
                - 0.05)
                .abs()
                < 1e-6
        );
        assert!(
            (goal
                .template_formula(&db.heroes["c4071"], 1)
                .unwrap()
                .hit
                .unwrap()
                .increase
                .0[4]
                - 0.10)
                .abs()
                < 1e-6
        );
    }

    fn hero_stats_fixture() -> Stats {
        [3000., 12000., 1000., 220., 100., 250., 0., 0., 3.]
    }

    #[test]
    fn extended_stacking_and_state_mechanics_match_formulas() {
        let db = Catalog::embedded().unwrap();
        let s = hero_stats_fixture();
        let mut goal = Goal::default();
        goal.battle.template = true;

        // 1. 宝剑君主伊赛丽亚 (c6024)：龟裂 0–10 层，每层攻击 +20%、防御 -5%。
        let iseria = &db.heroes["c6024"];
        let i0 = goal
            .template_formula(iseria, 3)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.stacks = Some(5);
        let i5 = goal
            .template_formula(iseria, 3)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.stacks = Some(10);
        let i10 = goal
            .template_formula(iseria, 3)
            .unwrap()
            .score(s, false, 0, false);
        assert!((i5 / i0 - 2.0).abs() < 0.01, "i0={i0} i5={i5}");
        assert!((i10 / i0 - 3.0).abs() < 0.01, "i0={i0} i10={i10}");
        let es10 = effective_stats(iseria, 3, s, goal.battle);
        assert!((es10[0] - s[0] * 3.0).abs() < 1e-6);
        assert!((es10[2] - s[2] * 0.5).abs() < 1e-6);

        // 2. 深渊优芬妮 (c2016)：心理阴影（DEF<2000 时 +100% 攻速，DEF>=2000 时 +200% 攻速；降防 70%）。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let ayuf = &db.heroes["c2016"];
        let low_def = [2000., 18000., 1500., 150., 100., 250., 0., 0., 3.];
        let high_def = [2000., 18000., 2000., 150., 100., 250., 0., 0., 3.];
        let es_low = effective_stats(ayuf, 3, low_def, goal.battle);
        let es_high = effective_stats(ayuf, 3, high_def, goal.battle);
        assert!((es_low[0] - 4000.).abs() < 1e-6 && (es_low[2] - 450.).abs() < 1e-6);
        assert!((es_high[0] - 6000.).abs() < 1e-6 && (es_high[2] - 600.).abs() < 1e-6);
        let s1_norm = goal
            .template_formula(ayuf, 1)
            .unwrap()
            .score(high_def, false, 0, false);
        goal.battle.self_state = true;
        let s1_trauma = goal
            .template_formula(ayuf, 1)
            .unwrap()
            .score(high_def, false, 0, false);
        assert!(
            s1_trauma > s1_norm * 1.4,
            "norm={s1_norm} trauma={s1_trauma}"
        );

        // 3. statComparisons 固定穿透（夏绿蒂 c1009 S3、史瑞杰思 c1034 S3、魔勒 c1104 S3）。
        goal.battle = Battle::default();
        goal.battle.template = true;
        assert!(
            (goal
                .template_formula(&db.heroes["c1009"], 3)
                .unwrap()
                .hit
                .unwrap()
                .pen
                - 1.0)
                .abs()
                < 1e-6
        );
        assert!(
            (goal
                .template_formula(&db.heroes["c1034"], 3)
                .unwrap()
                .hit
                .unwrap()
                .pen
                - 1.0)
                .abs()
                < 1e-6
        );
        assert!(
            (goal
                .template_formula(&db.heroes["c1104"], 3)
                .unwrap()
                .hit
                .unwrap()
                .pen
                - 0.7)
                .abs()
                < 1e-6
        );

        // 4. 夏绿蒂 (c1009) 自身有强化 +50% 增伤；索尔 (c1092) S1 目标有强化移除 +20%；汪达 (c3065/c4065) S1 标靶 +35%。
        let ch0 = goal
            .template_formula(&db.heroes["c1009"], 3)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.toggle(0);
        let ch1 = goal
            .template_formula(&db.heroes["c1009"], 3)
            .unwrap()
            .score(s, false, 0, false);
        assert!((ch1 / ch0 - 1.5 * 1.5).abs() < 0.02, "ch0={ch0} ch1={ch1}");

        goal.battle = Battle::default();
        goal.battle.template = true;
        let sol_no = goal
            .template_formula(&db.heroes["c1092"], 1)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.toggle(9); // 目标防御提升 = 有强化
        let sol_buf = goal
            .template_formula(&db.heroes["c1092"], 1)
            .unwrap()
            .score(s, false, 0, false);
        assert!(sol_buf < sol_no, "sol_no={sol_no} sol_buf={sol_buf}");

        for id in ["c3065", "c4065"] {
            goal.battle = Battle::default();
            goal.battle.template = true;
            let w0 = goal
                .template_formula(&db.heroes[id], 1)
                .unwrap()
                .score(s, false, 0, false);
            goal.battle.toggle(10); // 标靶（自身自带 15% 增伤 × 技能 +35%）
            let w1 = goal
                .template_formula(&db.heroes[id], 1)
                .unwrap()
                .score(s, false, 0, false);
            assert!((w1 / w0 - 1.15 * 1.35).abs() < 0.02, "{id} w0={w0} w1={w1}");
        }

        // 5. 叠层增伤（爱德华 c1134、休塔尔克 c1174、暗法骑 c2070）、叠层穿透（风纪艾莉雅 c2129）。
        for (id, per, max) in [("c1134", 0.20, 3u8), ("c1174", 0.30, 3), ("c2070", 0.20, 3)] {
            goal.battle = Battle::default();
            goal.battle.template = true;
            let b0 = goal
                .template_formula(&db.heroes[id], 3)
                .unwrap()
                .score(s, false, 0, false);
            goal.battle.stacks = Some(max);
            let bm = goal
                .template_formula(&db.heroes[id], 3)
                .unwrap()
                .score(s, false, 0, false);
            let base_inc = if id == "c2070" { 0.001125 * s[3] } else { 0. };
            let expected = (1. + base_inc + per * f64::from(max)) / (1. + base_inc);
            assert!(
                (bm / b0 - expected).abs() < 0.01,
                "{id} b0={b0} bm={bm} exp={expected}"
            );
        }
        goal.battle = Battle::default();
        goal.battle.template = true;
        let a0 = goal
            .template_formula(&db.heroes["c2129"], 3)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.stacks = Some(2);
        let a2 = goal
            .template_formula(&db.heroes["c2129"], 3)
            .unwrap()
            .score(s, false, 0, false);
        assert!(a2 > a0 * 2.0, "a0={a0} a2={a2}");

        // 6. 梅铃 (c1191) S2 热情叠层；蕾诺娅 (c1193) S2 镇魂子弹；红丸 (c1146) S1/S2 多重结界。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let m0 = goal
            .template_formula(&db.heroes["c1191"], 2)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.stacks = Some(2);
        let m2 = goal
            .template_formula(&db.heroes["c1191"], 2)
            .unwrap()
            .score(s, false, 0, false);
        assert!((m2 / m0 - 2.4).abs() < 0.01, "m0={m0} m2={m2}");

        goal.battle = Battle::default();
        goal.battle.template = true;
        let r0 = goal
            .template_formula(&db.heroes["c1193"], 2)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.stacks = Some(5);
        let r5 = goal
            .template_formula(&db.heroes["c1193"], 2)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.stacks = Some(10);
        let r10 = goal
            .template_formula(&db.heroes["c1193"], 2)
            .unwrap()
            .score(s, false, 0, false);
        assert!((r5 / r0 - 6.0).abs() < 0.01, "r0={r0} r5={r5}");
        assert!((r10 / r0 - 12.0).abs() < 0.01, "r0={r0} r10={r10}");

        goal.battle = Battle::default();
        goal.battle.template = true;
        let be0 = goal
            .template_formula(&db.heroes["c1146"], 1)
            .unwrap()
            .score(s, false, 0, false);
        let be2_0 = goal
            .template_formula(&db.heroes["c1146"], 2)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.self_state = true;
        let be1 = goal
            .template_formula(&db.heroes["c1146"], 1)
            .unwrap()
            .score(s, false, 0, false);
        let be2_1 = goal
            .template_formula(&db.heroes["c1146"], 2)
            .unwrap()
            .score(s, false, 0, false);
        assert!((be1 / be0 - 1.3).abs() < 0.01);
        assert!(be2_1 > be2_0 * 1.4);

        // 7. 专属状态：赤月海斯特 (c2039) 血气、末日萝菲 (c2019) 战神、克萝爱 (c1049) 魔法钉、
        //    赫尔赛蒂 (c1153) / 执行官维德瑞 (c2007) 满专注、ae-GISELLE (c1138) 目标当前生命。
        goal.battle = Battle::default();
        goal.battle.template = true;
        let h0 = goal
            .template_formula(&db.heroes["c2039"], 3)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.self_state = true;
        let h1 = goal
            .template_formula(&db.heroes["c2039"], 3)
            .unwrap()
            .score(s, false, 0, false);
        assert!((h1 / h0 - 2.0).abs() < 0.01);

        goal.battle = Battle::default();
        goal.battle.template = true;
        let ar0 = goal
            .template_formula(&db.heroes["c2019"], 3)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.self_state = true;
        let ar1 = goal
            .template_formula(&db.heroes["c2019"], 3)
            .unwrap()
            .score(s, false, 0, false);
        assert!(ar1 > ar0 * 1.8);

        goal.battle = Battle::default();
        goal.battle.template = true;
        let c0 = goal
            .template_formula(&db.heroes["c1049"], 1)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.target_state = true;
        let c1 = goal
            .template_formula(&db.heroes["c1049"], 1)
            .unwrap()
            .score(s, false, 0, false);
        assert!((c1 / c0 - 1.3).abs() < 0.01);

        goal.battle = Battle::default();
        goal.battle.template = true;
        let hs0 = goal
            .template_formula(&db.heroes["c1153"], 3)
            .unwrap()
            .score(s, false, 0, false);
        let av0 = goal
            .template_formula(&db.heroes["c2007"], 3)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.full_spirit = true;
        let hs1 = goal
            .template_formula(&db.heroes["c1153"], 3)
            .unwrap()
            .score(s, false, 0, false);
        let av1 = goal
            .template_formula(&db.heroes["c2007"], 3)
            .unwrap()
            .score(s, false, 0, false);
        assert!((hs1 / hs0 - 2.0).abs() < 0.01);
        assert!((av1 / av0 - 1.40 / 1.15).abs() < 0.01);

        goal.battle = Battle::default();
        goal.battle.template = true;
        let gi_full = goal
            .template_formula(&db.heroes["c1138"], 1)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.lost_hp = Some(100);
        let gi_low = goal
            .template_formula(&db.heroes["c1138"], 1)
            .unwrap()
            .score(s, false, 0, false);
        assert!((gi_full / gi_low - 1.2).abs() < 0.01);

        // 8. 其余属性叠层英雄（兰蒂/璐璐卡/悟空/利纳柯/黎洁特/暗法/卡瓦娜/薇薇安/海蒂/孤狼沛伊拉/费莉丝/穆卡察/萝里娜/奇奇拉特/潘尼罗佩/斯坦）。
        for id in [
            "c1082", "c1109", "c1161", "c1168", "c2050", "c2086", "c2088", "c2109", "c2125",
            "c2186", "c3005", "c4005", "c3033", "c3035", "c4035", "c3084", "c3125", "c3155",
        ] {
            goal.battle = Battle::default();
            goal.battle.template = true;
            assert!(
                mechanics(id, 1, goal.battle)
                    .iter()
                    .any(|m| matches!(m, Mechanic::StackStats { .. })),
                "{id} missing StackStats"
            );
        }
        // 确保全局叠层不遮蔽具体技能机制。
        assert!(
            mechanics("c1082", 1, goal.battle)
                .iter()
                .any(|m| matches!(m, Mechanic::TargetLostHpRate { .. }))
        );
        assert!(
            mechanics("c2050", 3, goal.battle)
                .iter()
                .any(|m| matches!(m, Mechanic::TargetDebuffs { .. }))
        );
        assert!(
            mechanics("c1161", 3, goal.battle)
                .iter()
                .any(|m| matches!(m, Mechanic::StatDiff { .. }))
        );
        assert!(
            mechanics("c2007", 3, goal.battle)
                .iter()
                .any(|m| matches!(m, Mechanic::TargetElement { .. }))
        );
        assert!(
            mechanics("c2007", 3, goal.battle)
                .iter()
                .any(|m| matches!(m, Mechanic::FullResource { .. }))
        );
    }
}
