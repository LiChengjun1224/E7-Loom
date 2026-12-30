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
    pub crit_up: bool,
    pub penetration_up: bool,
    pub hit_up: bool,
    pub blind: bool,
    pub crit_resist_up: bool,
    pub penetration_resist_up: bool,
    pub evasion_up: bool,
    pub stealth: bool,
    pub target_shield: bool,
    pub target_low_hp: bool,
    pub secondary_target: bool,
    pub alternate_attack: bool,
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
    HighestStatPen {
        label: &'static str,
        pen: f64,
    },
    DebuffPen,
    LowHpAttack,
    FocusHp,
    AlternateAttack {
        label: &'static str,
        effect: &'static str,
    },
    FocusAttack,
    /// 自身已损生命% → 伤害加成（例如凯隆 S3: 0.40）。
    SelfLostHpRate {
        factor: f64,
        default: u8,
        replace: bool,
    },
    /// 自身当前生命%（100 - 自身已损生命%）→ 伤害加成（绮世 S3: 0.35）。
    SelfCurrentHpRate {
        factor: f64,
    },
    /// 自身已损生命值（max_hp × 已损%）→ bonusAtt.flat（克劳乌 / 律荷 S3）。
    SelfLostHpFlat {
        factor: f64,
    },
    /// 目标已损生命% → 伤害加成（赛兹 S1/S2/S3、璐璐卡 S1 等）。
    TargetLostHpRate {
        factor: f64,
        default: u8,
        already_applied: bool,
    },
    /// 目标弱化效果数量 → 每层增伤（巴尔 S2、暗法 S3 等）。
    TargetDebuffs {
        per: f64,
    },
    /// 敌方存活人数（1–4）→ `per × (4 - count)`（查尔斯 S3、尤娜 S3、起源拉斯 S3 等）。
    TargetCount {
        per: f64,
    },
    /// 专注点数（0–5）→ 每点增伤（菲奥雷托 S3）。
    Focus {
        per: f64,
    },
    /// 伤口比例%（0–50）→ 伤害加成（斐妮 S3 自身伤口、一轮孤月维尔萝娜 S3 目标伤口）。
    Injury {
        factor: f64,
        self_side: bool,
    },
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
    TargetCurrentHpRate {
        factor: f64,
    },
    /// 自身固有/专属状态开关（心理阴影、多重结界、血气、战神、庞大之力、狂气等）。
    SelfState {
        label: &'static str,
        bonus: f64,
        pen: f64,
        atk: f64,
    },
    /// 目标特定状态开关（克萝爱魔法钉等）。
    TargetState {
        label: &'static str,
        bonus: f64,
    },
    /// 专注/斗志已满（赫尔赛蒂 S3、执行官维德瑞 S3）。
    FullResource {
        label: &'static str,
        inc: f64,
        rate: f64,
    },
    /// 梅铃 S2 热情叠层（0–2）。
    Passion {
        max: u8,
    },
    /// 蕾诺娅 S2 镇魂子弹（0–10）。
    RequiemBullets {
        max: u8,
    },
    /// 自身生命值低于阈值% → 穿透提升（雅蜜琪 / 传承雅蜜琪 S3）。
    SelfLowHpPen {
        threshold: u8,
        pen: f64,
    },
    /// 目标拥有防护罩 → 增伤（亚露嘉 S3 / 操作员赛珂兰特 S2）或穿透（小春 S3）。
    TargetShield {
        bonus: f64,
        pen: f64,
    },
    /// 目标生命低于 30% → 增伤（战斗型玛雅 S3）。
    TargetLowHp {
        bonus: f64,
    },
    /// 目标为特定属性 → 增伤（年轻的女王夏绿蒂 S3 暗 / 旁观者和英 S3 光）。
    TargetElement {
        bonus: f64,
        label: &'static str,
    },
    /// 目标处于睡眠 → 增伤（贤者巴尔 S3）。
    TargetSleep {
        bonus: f64,
    },
    /// 目标处于挑衅 → 增伤（达拉士 S3）。
    TargetTaunt {
        bonus: f64,
    },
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
    /// 回合开始消耗当前生命 40%，按耗血量阶梯触发至多 5 项强化（青血的演舞萝菲 S2 冰封之血）。
    BlueBloodConsume,
}

mod mechanics;
#[cfg(test)]
mod tests;

use mechanics::{apply_blue_blood_flags, apply_mechanics, apply_stat_buffs};
pub use mechanics::{
    blue_blood_before_hit, blue_blood_state, debuff_pen, default_debuff_count, effective_stats,
    mechanics, uses_current_hp,
};

// 索引 12–14、27–28 留给技能/被动前置状态展示，不改变旧配置的 flags 位含义。
pub const EFFECT_COUNT: usize = 29;
pub const SELF_EFFECTS: [usize; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 15, 16, 17, 18];
pub const TARGET_EFFECTS: [usize; 12] = [8, 9, 10, 11, 19, 20, 21, 22, 23, 24, 25, 26];
fn read_flags<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    // 旧版保存过临时暴击与抗暴开关，位 12 仅供技能前置效果使用。
    Ok(u16::deserialize(d)? & !0x7000)
}
impl Battle {
    // 各穿透来源独立受抗穿影响，再相乘计算剩余防御。
    #[cfg(test)]
    fn armor_factor(self, skill: f64, set: bool, single: bool) -> f64 {
        self.armor_factor_with(skill, set, single, false)
    }
    fn armor_factor_with(self, skill: f64, set: bool, single: bool, greater_pen: bool) -> f64 {
        let resist =
            (f64::from(self.pen_resist) + 50. * f64::from(self.penetration_resist_up)).min(100.);
        let retained = 1. - resist / 100.;
        let buff = if greater_pen {
            if single { 0.7 } else { 0.35 }
        } else if !self.penetration_up {
            0.
        } else if single {
            0.5
        } else {
            0.25
        };
        (1. - skill.clamp(0., 1.) * retained)
            * (1. - if set && single { 0.15 * retained } else { 0. })
            * (1. - buff * retained)
    }
    fn miss_chance(self, hero_id: &str, hit_bonus: f64) -> f64 {
        // 标靶、睡眠和杰诺的被动降低目标回避，不解除攻击方的命中降低。
        let evasion = if !self.evasion_up || self.sleeping || self.has(10) {
            0.
        } else if hero_id == "c1083" {
            if self.base { 0.20 } else { 0. }
        } else {
            0.50
        };
        (evasion + 0.5 * f64::from(self.blind) - 0.5 * f64::from(self.hit_up) - hit_bonus)
            .clamp(0., 1.)
    }
    pub fn has_self_buff(self) -> bool {
        [0, 1, 3, 4, 5, 6].iter().any(|&i| self.has(i))
            || self.crit_up
            || self.penetration_up
            || self.hit_up
    }
    pub fn has_target_buff(self) -> bool {
        self.has(9)
            || self.has(11)
            || self.target_shield
            || self.crit_resist_up
            || self.penetration_resist_up
            || self.evasion_up
            || self.stealth
    }
    pub fn sanitize_effects(&mut self, id: &str) {
        if id == "c2181" && self.alternate {
            self.clear_effects(&TARGET_EFFECTS);
            self.clear_effects(&SELF_EFFECTS[8..]);
            self.flags &= 1 << 7;
        } else if id == "c2128" {
            self.flags &= !0x7f;
            self.clear_effects(&SELF_EFFECTS[8..]);
        }
    }
    pub fn clear_effects(&mut self, ids: &[usize]) {
        for &i in ids {
            if self.has(i) {
                self.toggle(i);
            }
        }
    }
    fn extra(&mut self, i: usize) -> Option<&mut bool> {
        Some(match i {
            15 => &mut self.crit_up,
            16 => &mut self.penetration_up,
            17 => &mut self.hit_up,
            18 => &mut self.blind,
            19 => &mut self.target_shield,
            20 => &mut self.crit_resist_up,
            21 => &mut self.penetration_resist_up,
            22 => &mut self.evasion_up,
            23 => &mut self.taunted,
            24 => &mut self.stunned,
            25 => &mut self.sleeping,
            26 => &mut self.stealth,
            _ => return None,
        })
    }
    pub fn toggle(&mut self, i: usize) {
        if let Some(value) = self.extra(i) {
            *value = !*value;
            return;
        }
        if i >= 12 {
            return;
        }
        self.flags ^= 1 << i;
        if i < 2 && self.has(i) {
            self.flags &= !(1 << (1 - i));
        }
    }
    pub fn has(mut self, i: usize) -> bool {
        if i < 15 {
            self.flags & (1 << i) != 0
        } else {
            self.extra(i).is_some_and(|on| *on)
        }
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
    HitUp = 17,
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
            Self::HitUp => {
                battle.hit_up = true;
                return;
            }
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
    burn_replaces_attack: bool,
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
        let map: HashMap<String, Vec<Entry>> = db["heroSkills"]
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
                                    "soulburn" => Some("灵魂燃烧"),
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
                                if matches!((id.as_str(), i), ("c2129" | "c2069", 3)) {
                                    terms.push("每层穿透 35%，最多 70%".to_owned());
                                } else if hit.pen > 0. {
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
                            // 只有明确的非伤害替代技才禁用普通攻击，不能把缺失倍率或条件分支当成治疗。
                            burn_replaces_attack: variants.iter().any(|v| {
                                v["status"] == "not_damage"
                                    && v["tags"].as_array().is_some_and(|tags| {
                                        tags.len() == 1 && tags[0] == "soulburn"
                                    })
                                    && v["conditions"].as_array().is_some_and(Vec::is_empty)
                            }),
                            passive: !variants.is_empty()
                                && variants.iter().all(|v| v["status"] == "not_damage"),
                        }
                    })
                    .collect();
                (id.clone(), entries)
            })
            .collect();
        map
    })
    .get(&hero.id)?
    .get(n.checked_sub(1)? as usize)
}
pub fn stars(hero: &Hero) -> u8 {
    entry(hero, 1).map_or_else(|| catalog::beta_stars(&hero.id).unwrap_or(0), |e| e.stars)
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
pub fn non_attack_burn(hero: &Hero, n: u8, b: Battle) -> bool {
    b.soulburn && entry(hero, n).is_some_and(|source| source.burn_replaces_attack)
}

pub fn caption(hero: &Hero, n: u8) -> (&'static str, &'static str) {
    entry(hero, n).map_or(("", "无资料"), |e| {
        (
            &e.name,
            if hero.id == "c1089" && n == 3 {
                "需填写我军攻击力"
            } else if hero.id == "c1067" && n == 2 {
                "治疗"
            } else if matches!(
                hero.id.as_str(),
                "c2188" | "c2181" | super::mechanics::BLUE_BLOOD_RAVI
            ) && n == 2
            {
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
    hit_bonus: f64,
}

// 技能与被动的固有命中，不是效果命中，也不占用「命中提升」状态。
fn innate_hit_bonus(id: &str, slot: u8, battle: Battle, exclusive: u8) -> f64 {
    let base = battle.base;
    match (id, slot) {
        ("c2188", 2) if battle.alternate && battle.soulburn => 0.50,
        ("c1095", 3) => 0.20,
        ("c1119", 1 | 3) | ("c1177" | "c3103" | "c4103" | "c6011", 2) => 0.50,
        ("c1157", 3) => 1.,
        ("c2020", 3) => {
            if exclusive == 3 {
                1.
            } else {
                0.50
            }
        }
        ("c4065", 1 | 3) => 0.70,
        ("c1142", _) => 0.50,
        ("c2024", _) => {
            if base {
                0.35
            } else {
                0.50
            }
        }
        ("c6024", _) => (if base { 0.50 } else { 0.70 }) + 0.30 * f64::from(exclusive == 1),
        _ => 0.,
    }
}

// 与青血萝菲相同，试算目标按英雄处理。「只无视伤害分配」不属于此处。
pub fn ignores_damage_reduction(id: &str, slot: u8) -> bool {
    slot == 3 && matches!(id, "c2128" | "c5089" | super::mechanics::BLUE_BLOOD_RAVI)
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
            hit_bonus: 0.,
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
        b.sanitize_effects(&hero.id);
        // 手动弱化数只在决斗圣域的本次结算中忽略，不改用户保存的试算条件。
        if hero.id == "c2181" && b.alternate {
            b.target_debuffs = None;
        }
        let source = entry(hero, n)?;
        if b.soulburn && source.burn_replaces_attack {
            return None;
        }
        let slot = b.base as usize;
        let burn = usize::from(b.soulburn && source.burned[slot].is_some());
        let normal = if burn == 1 {
            source.burned[slot]
        } else {
            source.normal[slot]
        };
        let buff = b
            .has_target_buff()
            .then_some(source.vs_buff[burn][slot])
            .flatten();
        let debuff = (b.target_debuffs.unwrap_or_else(|| default_debuff_count(b)) > 0)
            .then_some(source.vs_debuff[burn][slot])
            .flatten();
        // 快剑只在自身已有增益时替换普攻，不能用它自己施加的攻击提升触发。
        let quick_sword = source.quick_sword[slot].filter(|_| b.has_self_buff());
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
        } else if (hero.id.as_str(), n, index) == ("c5128", 2, 1) {
            &[BeforeHit::Attack, BeforeHit::HitUp]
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
            hit_bonus: innate_hit_bonus(&hero.id, n, b, index),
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
                Mechanic::SelfLostHpFlat { .. } | Mechanic::BlueBloodConsume => mask[1] = true,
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

    pub fn before_hit_effects_for(self, stats: Stats) -> Vec<usize> {
        let mut out: Vec<usize> = self.before_hit_effects().collect();
        if self.hero.id == super::mechanics::BLUE_BLOOD_RAVI && matches!(self.n, 1 | 3) {
            let state = blue_blood_state(stats[1], self.b);
            for &index in blue_blood_before_hit(state.tiers) {
                if !out.contains(&index) {
                    out.push(index);
                }
            }
        }
        out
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
    fn always_misses(&self) -> bool {
        self.b.template && self.hero.id == "c1094" && self.n == 3
    }
    pub fn hit_label(&self) -> &'static str {
        match self.b.hit {
            1..=4 if self.always_misses() => "回避",
            4 => "回避",
            3 if self.supports(3) => "强击",
            3 => "普通",
            0 if self.b.template => "期望",
            _ if !self.crit() || self.b.hit == 2 => "普通",
            _ => "暴击",
        }
    }
    pub fn crit(&self) -> bool {
        !self.always_misses()
            && self.hero.skill_crit_chance(self.n, 100.) > 0.
            && self
                .hit
                .map_or_else(|| self.reference.is_some_and(|r| r.crit), |h| h.crit)
    }
    fn supports(&self, hit: u8) -> bool {
        if self.always_misses() {
            return matches!(hit, 0 | 4);
        }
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
            if self.always_misses() {
                return "S3 必定被回避，请选择期望或回避".to_owned();
            }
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
                        // 会心一击是命中后必暴；期望模式仍须对这一段结算回避。
                        if self.hero.id == "c3093" && hit.rate == 1. && matches!(self.b.hit, 2 | 3)
                        {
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
        let mut b = self.b;
        let blue_blood =
            (self.hero.id == super::mechanics::BLUE_BLOOD_RAVI).then(|| blue_blood_state(s[1], b));
        if let Some(state) = blue_blood {
            apply_blue_blood_flags(state.tiers, &mut b);
        }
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
        let greater_pen = blue_blood.is_some_and(|st| st.tiers >= 5);
        let weakness = blue_blood.is_some_and(|st| st.tiers >= 3);
        let defense = self.defense as f64 * (1. - 0.7 * on(8) + 0.6 * on(9) + 0.3 * on(11));
        let armor = defense * b.armor_factor_with(h.pen, penetrate, h.single, greater_pen);
        let debuff = b.target_debuffs.unwrap_or_else(|| default_debuff_count(b)) > 0;
        let amp = 1.
            + 0.1 * torrents as f64
            + if rage && debuff { 0.3 } else { 0. }
            + if weakness { 0.2 } else { 0. };
        let reduction = if ignores_damage_reduction(&self.hero.id, self.n) {
            0
        } else {
            b.reduction
                .max(if b.stealth && !h.single { 50 } else { 0 })
                .min(100)
        };
        let raw = (s[0] * h.rate + h.bonus.apply(s))
            * 1.871
            * h.power
            * (1. + h.increase.apply(s))
            * amp
            * (1. + 0.1 * on(7))
            * (1. + 0.15 * on(10))
            * (1. - f64::from(reduction) / 100.)
            / (1. + armor / 300.);
        // 伤害计算面板不计入额外伤害/固定伤害；公式与提升条件在悬停「技能倍率」中说明。
        if b.hit == 4 || self.always_misses() {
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
        let critical = self.crit();
        let crit = (raw * ((s[5] + 70. * on(6)).min(350.) / 100. + h.cd)).round();
        if b.hit == 1 {
            return if critical { crit } else { normal };
        }
        // 显式命中结果不受概率折算；仅期望先判未命中，再判暴击和强击。
        let chance = if !critical {
            0.
        } else if self.hero.skill_crit_chance(self.n, 0.) >= 100.
            || (self.hero.id == "c3093" && matches!(self.n, 1 | 2) && h.rate == 1.)
        {
            1.
        } else {
            let resist = 50. * f64::from(b.crit_resist_up) - 100. * f64::from(b.sleeping);
            (self
                .hero
                .skill_crit_chance(self.n, s[4] + 15. * on(7) + 50. * f64::from(b.crit_up))
                - resist)
                .clamp(0., 100.)
                / 100.
        };
        let landed = noncrit + (crit - noncrit) * chance;
        (landed + ((raw * 0.75).round() - landed) * b.miss_chance(&self.hero.id, self.hit_bonus))
            .round()
    }
}
