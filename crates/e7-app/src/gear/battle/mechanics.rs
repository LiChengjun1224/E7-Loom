use super::*;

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
            super::super::mechanics::BLUE_BLOOD_RAVI => out.push(Mechanic::BlueBloodConsume),
            _ => {}
        }
    }
    // 2. 技能级机制。
    match (hero_id, slot) {
        ("c1009", 3) => out.push(Mechanic::HighestStatPen {
            label: "最高防御目标",
            pen: 1.,
        }),
        ("c1006", 2) | ("c1069", 3) => out.push(Mechanic::SelfState {
            label: if hero_id == "c1006" {
                "自身隐身"
            } else {
                "自身无敌"
            },
            atk: 0.,
            bonus: 0.,
            pen: 0.6,
        }),
        ("c1072", 3) => out.push(Mechanic::DebuffPen),
        ("c1013", 3) => out.push(Mechanic::LowHpAttack),
        ("c1101", 2) => out.push(Mechanic::FocusHp),
        ("c1020", 3) => out.push(Mechanic::FullResource {
            label: "专注力已满",
            inc: 0.,
            rate: 0.25,
        }),
        ("c1008" | "c1135" | "c1141" | "c1161" | "c1183" | "c5016" | "c5110" | "c6008", 1) => {
            let (label, effect) = match hero_id {
                "c1008" => ("非自身回合", "全体攻击"),
                "c1135" => ("未发动暴焰", "无穿透"),
                "c1141" => ("非自身回合", "倍率 1.0"),
                "c1183" => ("非自身回合", "伤害 ×2"),
                "c5110" => ("非自身回合", "单体 ×1.1"),
                _ => ("非自身回合", "单一攻击"),
            };
            out.push(Mechanic::AlternateAttack { label, effect });
        }
        ("c1034", 3) => out.push(Mechanic::HighestStatPen {
            label: "最高生命目标",
            pen: 1.,
        }),
        ("c1104", 3) => out.push(Mechanic::HighestStatPen {
            label: "最高生命目标",
            pen: 0.7,
        }),
        ("c1004", 1) => out.push(Mechanic::FocusAttack),
        ("c3143" | "c4143", 3) => out.push(Mechanic::TargetState {
            label: "精英或首领",
            bonus: 0.10,
        }),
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
            label: "灵魂燃烧叠层",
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
            out.push(Mechanic::TargetCount { per: 0.20 });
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
            label: "目标最大生命值",
        }),
        ("c1158", 3) => out.push(Mechanic::StatDiff {
            stat: 1,
            self_higher: false,
            base_pen: 0.,
            pen_per: 0.,
            max_pen: 0.,
            inc_per: 0.00005,
            max_inc: 0.70,
            label: "目标最大生命值",
        }),
        ("c5089", 3) => out.push(Mechanic::StatDiff {
            stat: 1,
            self_higher: false,
            base_pen: 0.,
            pen_per: 0.0000625,
            max_pen: 1.0,
            inc_per: 0.,
            max_inc: 0.,
            label: "目标最大生命值",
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
    [b.has(8), b.has(10), b.taunted, b.stunned, b.sleeping]
        .into_iter()
        .map(u8::from)
        .sum()
}

/// 供界面实时预览与公式共享：应用所有攻/血/防/速增益、固有叠层与毒雾固定攻击。
pub(super) fn apply_stat_buffs(hero_id: &str, slot: u8, b: Battle, s: &mut Stats) {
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

/// 青血的演舞萝菲 S2 冰封之血回合开始耗血状态：
/// 消耗当前生命力的 40%，按 2000 / 4000 / 6000 / 8000 / 10000 阶梯触发 5 项强化。
#[derive(Clone, Copy, Debug)]
pub struct BlueBloodState {
    #[cfg(test)]
    pub current_hp_pct: u8,
    pub consumed_hp: f64,
    pub tiers: u8,
    pub self_buffs: u8,
}

const BLUE_BLOOD_BEFORE_HIT: [usize; 5] = [15, 6, 27, 1, 28];

pub fn blue_blood_before_hit(tiers: u8) -> &'static [usize] {
    &BLUE_BLOOD_BEFORE_HIT[..usize::from(tiers.min(5))]
}

pub(super) fn apply_blue_blood_flags(tiers: u8, b: &mut Battle) {
    if tiers >= 1 {
        b.crit_up = true;
    }
    if tiers >= 2 {
        b.flags |= 1 << 6;
    }
    if tiers >= 4 {
        b.flags &= !1;
        b.flags |= 1 << 1;
    }
}

pub fn blue_blood_state(max_hp: f64, b: Battle) -> BlueBloodState {
    let current_hp_pct = 100u8.saturating_sub(b.self_lost_hp.unwrap_or(0).min(100));
    let consumed_hp = max_hp * f64::from(current_hp_pct) / 100. * 0.40;
    let tiers = if consumed_hp + 1e-6 >= 10000. {
        5
    } else if consumed_hp + 1e-6 >= 8000. {
        4
    } else if consumed_hp + 1e-6 >= 6000. {
        3
    } else if consumed_hp + 1e-6 >= 4000. {
        2
    } else if consumed_hp + 1e-6 >= 2000. {
        1
    } else {
        0
    };
    let mut effective = b;
    apply_blue_blood_flags(tiers, &mut effective);
    let self_buffs = u8::from(effective.has(0) || effective.has(1))
        + u8::from(effective.has(3))
        + u8::from(effective.has(4))
        + u8::from(effective.has(5))
        + u8::from(effective.has(6))
        + u8::from(effective.crit_up)
        + u8::from(effective.penetration_up || tiers >= 5)
        + u8::from(effective.hit_up)
        + u8::from(tiers >= 3);
    BlueBloodState {
        #[cfg(test)]
        current_hp_pct,
        consumed_hp,
        tiers,
        self_buffs,
    }
}

/// 供界面实时预览与公式共享：返回计入出手前增益、开战转化、变身形态、固有叠层及毒雾固定攻击后的战斗面板。
pub fn effective_stats(hero: &Hero, slot: u8, mut s: Stats, mut b: Battle) -> Stats {
    b.sanitize_effects(&hero.id);
    if hero.id == super::super::mechanics::BLUE_BLOOD_RAVI {
        let state = blue_blood_state(s[1], b);
        apply_blue_blood_flags(state.tiers, &mut b);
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

pub(super) fn apply_mechanics(hero_id: &str, slot: u8, b: Battle, s: Stats, h: &mut Hit) {
    if hero_id == "c1023" && slot == 1 && b.has_self_buff() {
        // 凯隆自身带强化时 S1 变为全体攻击，烧魂倍率按条件分支取 1.1。
        h.single = false;
        if b.soulburn {
            h.rate = 1.1;
        }
    }
    if hero_id == "c1009" && b.has_self_buff() {
        h.increase.0[4] += 0.50;
        // 夏绿蒂自身回合的双刀在强化时改为全体攻击。
        if slot == 1 {
            h.single = false;
        }
    }
    if hero_id == "c1092" && slot == 1 && b.has_target_buff() {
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
                // 层数是这次攻击已生效的总层数。图鉴的 35% 是每层值，不是独立基础穿透。
                h.pen = (per * f64::from(count)).clamp(0., 1.);
            }
            Mechanic::StackStats { .. } | Mechanic::Passion { .. } => {}
            Mechanic::BlueBloodConsume => {
                if slot == 1 {
                    let state = blue_blood_state(s[1], b);
                    h.increase.0[4] += 0.07 * f64::from(state.self_buffs);
                }
            }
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
            Mechanic::AlternateAttack { .. } => {
                let other = b.alternate_attack;
                match hero_id {
                    "c1008" => h.single = !other,
                    "c1135" => h.pen = if other { 0. } else { 0.5 },
                    "c1141" => h.rate = if other { 1. } else { 1.2 },
                    "c1183" => {
                        if other {
                            h.rate *= 2.;
                            h.bonus.0[1] *= 2.;
                        }
                    }
                    _ => {
                        h.single = other;
                        if other {
                            match hero_id {
                                "c1161" => h.rate = 0.85,
                                "c5110" => h.rate = 1.1,
                                _ => (),
                            }
                        }
                    }
                }
            }
            Mechanic::DebuffPen => h.pen = debuff_pen(b),
            Mechanic::FocusHp => {
                if b.full_spirit {
                    h.bonus.0[1] = 0.15;
                }
            }
            Mechanic::LowHpAttack => {
                if b.self_lost_hp.unwrap_or(0) > 25 {
                    (h.rate, h.bonus.0[1]) = if b.soulburn { (1.25, 0.10) } else { (1., 0.08) };
                }
            }
            Mechanic::HighestStatPen { pen, .. } => {
                h.pen = if b.secondary_target { 0. } else { pen }
            }
            Mechanic::FocusAttack => {
                if b.focus.unwrap_or(0) >= 2 {
                    h.rate = 1.2;
                    h.pen = 0.2;
                }
            }
            m @ Mechanic::StatDiff { .. } => {
                let effect = m.stat_effect(s, b.target_stat).unwrap();
                if effect.penetration {
                    h.pen = effect.value;
                } else {
                    h.increase.0[4] += effect.value;
                }
            }
        }
    }
}

pub struct StatEffect {
    pub own: f64,
    pub difference: Option<f64>,
    pub penetration: bool,
    pub value: f64,
    pub cap: f64,
    pub remaining: f64,
}

impl Mechanic {
    /// 保留有方向的差值供界面解释；差值不足或目标未填时仍有基础穿透。
    pub fn stat_effect(self, stats: Stats, target: Option<u32>) -> Option<StatEffect> {
        let Self::StatDiff {
            stat,
            self_higher,
            base_pen,
            pen_per,
            max_pen,
            inc_per,
            max_inc,
            ..
        } = self
        else {
            return None;
        };
        let own = stats[stat];
        let difference = target.map(|v| {
            if self_higher {
                own - f64::from(v)
            } else {
                f64::from(v) - own
            }
        });
        let penetration = pen_per > 0.;
        let (base, rate, cap) = if penetration {
            (base_pen, pen_per, max_pen)
        } else {
            (0., inc_per, max_inc)
        };
        let delta = difference.unwrap_or_default();
        let value = (base + rate * delta.max(0.)).min(cap);
        Some(StatEffect {
            own,
            difference,
            penetration,
            value,
            cap,
            remaining: ((cap - base) / rate - delta - 1e-9).ceil().max(0.),
        })
    }
}

pub fn uses_current_hp(hero_id: &str, slot: u8) -> bool {
    slot == 3 && matches!(hero_id, "c1133" | "c1148" | "c2102")
}

pub fn debuff_pen(b: Battle) -> f64 {
    let count = b.target_debuffs.unwrap_or_else(|| default_debuff_count(b));
    (0.3 + 0.1 * f64::from(count)).min(1.)
}
