//! 转职（专职）英雄的满强化技能树数据、属性补齐与机制变更。
//!
//! 面板基础属性说明：`panelPlanningHeroes[id].base` 已包含 28 位转职英雄的
//! 攻击/生命/防御/速度/暴击/暴伤/命中/抗性符文总加成（lv1+lv2+lv3），
//! 仅缺少夹攻率（`coop`）符文（`c4035` +27%、`c4062` +2%、`c4103` +2%），
//! 由 [`apply_base_bonuses`] 幂等补齐。
//! 技能树伤害/穿透/目标生命等机制变更由 [`apply_damage_runes`] 在试算中生效。

use super::{BASE_DUAL, DUAL_CAP, Hero, skills};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpecialtyChange {
    pub id: &'static str,
    pub from: &'static str,
    pub from_name: &'static str,
    /// 技能树自带夹攻率总加成（百分点，未写入上游 base）。
    pub coop_bonus: f64,
    /// 满强化常驻属性加成汇总（仅用于悬停提示，不重复叠加到 base）。
    pub stats: &'static [&'static str],
    /// 满强化技能与机制变动汇总（头部转职图标悬停精简展示）。
    pub changes: &'static [&'static str],
    /// 各技能槽位（S1–S3）去重后的转职树机制描述，空串表示该槽位无变更。
    pub skill_notes: [&'static str; 3],
    /// 各技能槽位新增的状态词条名（对应 `hero-skills.json.gz` 官方词条卡片）。
    pub new_effects: [&'static [&'static str]; 3],
}

pub const ALL: &[SpecialtyChange] = &[
    SpecialtyChange {
        id: "c4001",
        from: "c3001",
        from_name: "屠杀部队员",
        coop_bonus: 0.,
        stats: &["生命 +10%", "命中 +25%"],
        changes: &[
            "S1 伤害 +12%，解除强化概率 +10%（S3 触发时 +40%）",
            "S1 解除强化时自身速攻值 +25%",
            "S3 伤害 +12%，恢复量 +20%，追击 S1 概率 +50%",
        ],
        skill_notes: [
            "伤害量提升12%，解除强化效果几率提升10%（经说教发动时提升40%）。成功解除强化效果时，自身速攻值提升25%。",
            "",
            "伤害量提升12%，生命值恢复量提升20%，发动强击的几率提升50%。",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c4003",
        from: "c3003",
        from_name: "可露莉",
        coop_bonus: 0.,
        stats: &["防御 +5%", "速度 +9"],
        changes: &[
            "S1 额外拉条 +5%、随机队友拉条 +10%，削减目标资源 40%",
            "S2 触发时全队恢复 2% 生命；满血时自身获 5% 生命防护罩",
            "S3 解除强化概率 +25%；回合结束 10% 概率拉条 +50%",
        ],
        skill_notes: [
            "自身速攻值额外提升5%，并使随机我军人员速攻值提升10%。自身回合使用时，削减目标40%资源。",
            "触发时使全体我军人员恢复2%生命值；若自身生命值已满，则获得相当于自身最大生命值5%的防护罩（2回合）。",
            "解除强化效果几率提升25%。回合结束时有10%的几率使自身速攻值提升50%。",
        ],
        new_effects: [&[], &["防护罩"], &[]],
    },
    SpecialtyChange {
        id: "c4004",
        from: "c3004",
        from_name: "雅洛薇",
        coop_bonus: 0.,
        stats: &["生命 +20%", "抵抗 +15%"],
        changes: &[
            "S1 自身恢复 10% 生命，自身速攻值 +10%",
            "S3 伤害 +10%，目标晕眩时冷却 -1 回合",
            "开战全队获 15% 生命防护罩（2回合），按最大生命提升抵抗",
            "光属性队友攻击 +10%；自身回合无弱化时获效果命中提升",
        ],
        skill_notes: [
            "使自身恢复10%最大生命值，并使自身速攻值提升10%。",
            "首次战斗开始时，按自身最大生命值等比提升效果抗性，并使全体我军人员在2回合内获得相当于自身最大生命值15%的防护罩。光明属性队友攻击力提高10%。",
            "伤害量提升10%；目标处于晕眩状态时冷却时间减少1回合。回合开始时若自身无弱化效果，则在1回合内获得效果命中提升。",
        ],
        new_effects: [&[], &["防护罩"], &["效果命中提升"]],
    },
    SpecialtyChange {
        id: "c4005",
        from: "c3005",
        from_name: "费莉丝",
        coop_bonus: 0.,
        stats: &["速度 +6", "命中 +25%"],
        changes: &[
            "自身命中率 +30%；S3 命中率额外 +45%",
            "生命≥70% 时抵抗 +60%；回合开始恢复 5% 生命",
            "S1 60% 概率解除 1 个强化；S3 命中挑衅目标全队拉条 +15%",
            "受挑衅目标攻击拉条 +15%；队友受追加/反击/夹攻减伤 30%",
        ],
        skill_notes: [
            "有60%的几率解除目标1个强化效果。",
            "回合开始时恢复5%生命值；生命值在70%以上时效果抗性提高60%。自身命中率提升30%。受到挑衅或指定挑衅目标攻击时速攻值提升15%；队友受到额外攻击、反击或夹攻时伤害降低30%。",
            "命中率额外提升45%。攻击后若目标处于挑衅状态，则全体我军人员速攻值提升15%。",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c4012",
        from: "c3012",
        from_name: "雅莉莎",
        coop_bonus: 0.,
        stats: &["攻击 +10%", "生命 +15%", "暴伤 +5%"],
        changes: &[
            "全队攻击 +3%；S1 自身速攻值 +10%",
            "S2 伤害 +10%，额外拉条 +20%",
            "S3 附加目标最大生命 5% 伤害，暴击时冷却 -1 回合",
            "受带弱化目标攻击时减伤 20%",
        ],
        skill_notes: [
            "使自身速攻值提升10%。",
            "伤害量提升10%，自身速攻值额外提升20%。",
            "额外造成相当于目标最大生命值5%的伤害；暴击时冷却时间减少1回合。全体我军人员攻击力提高3%，受到带弱化效果敌人攻击时伤害降低20%。",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c4013",
        from: "c3013",
        from_name: "鲁兹德",
        coop_bonus: 0.,
        stats: &["生命 +20%", "速度 +9"],
        changes: &[
            "攻击伤害 +5%（已含于技能数据）；命中后拉条 +5%",
            "S2 降攻概率 +25%，降低目标速攻值 15%",
            "S3 附带自身攻击力提升（3回合）；受击 10% 概率回避提升",
        ],
        skill_notes: [
            "攻击伤害量提升5%（已计入技能数据）；成功命中时自身速攻值提升5%。",
            "攻击力降低发生率提升25%，使目标速攻值降低15%。伤害量提升5%（已计入技能数据）。",
            "使自身在3回合内获得攻击力提升。受击时有10%的几率在2回合内获得回避提升。",
        ],
        new_effects: [&[], &[], &["攻击力提升", "回避提升"]],
    },
    SpecialtyChange {
        id: "c4023",
        from: "c3023",
        from_name: "赫尔嘉",
        coop_bonus: 0.,
        stats: &["攻击 +15%", "生命 +20%", "命中 +25%"],
        changes: &[
            "全队命中 +5%；生命≥50% 回合开始获暴击率提升",
            "S1 伤害 +10%，防御力降低概率 +5%",
            "S2 全自然队时最高攻队友拉条 +30%、防御力降低概率 +25%",
            "S3 10% 概率将攻击力提升延长至 3 回合",
        ],
        skill_notes: [
            "伤害量提升10%，防御力降低发生率提升5%。",
            "若全体我军人员均为自然属性，则防御力降低发生率提升25%，并使攻击力最高的我军人员速攻值提升30%。",
            "有10%的几率将攻击力提升延长至3回合。全体我军人员效果命中提高5%；回合开始时若自身生命值在50%以上，则在1回合内获得暴击率提升。",
        ],
        new_effects: [&[], &[], &["暴击率提升"]],
    },
    SpecialtyChange {
        id: "c4025",
        from: "c3025",
        from_name: "伊利欧斯教斧兵",
        coop_bonus: 0.,
        stats: &["生命 +25%", "防御 +15%"],
        changes: &[
            "攻击按目标伤口比例最高增伤 +40%",
            "S2 伤害 +10%，自身回合目标技能冷却 +1 回合",
            "光敌回合结束拉条 +30%，受其攻击其他队友拉条 +10%",
            "队友受光敌攻击 30% 概率反击 S2；对光无视抗性",
        ],
        skill_notes: [
            "根据目标伤口比例最高提升40%伤害量。",
            "伤害量提升10%，按目标伤口比例最高提升40%伤害量。自身回合使用时使目标技能冷却时间增加1回合（对光明属性无视抗性）。队友受光明属性敌人攻击时有30%几率以连锁攻击反击。",
            "按目标伤口比例最高提升40%伤害量；对光明属性目标效果发生率提升25%并无视抗性。光明属性敌人回合结束时自身速攻值提升30%，受到其攻击时其他队友速攻值提升10%。",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c4034",
        from: "c3034",
        from_name: "里科黎司",
        coop_bonus: 0.,
        stats: &["攻击 +15%", "暴击 +10%", "命中 +10%"],
        changes: &[
            "全队攻击 +5%；无弱化回合开始获攻击力提升",
            "S1 伤害 +10%，并按伤害 5% 吸血恢复",
            "S2 10% 概率将速度提升延长至 3 回合",
            "S3 伤害 +10%，速度降低与束缚概率 +20%",
        ],
        skill_notes: [
            "伤害量提升10%，将伤害量的5%作为生命值恢复。",
            "有10%的几率将速度提升延长至3回合。全体我军人员攻击力提高5%；回合开始时若自身无弱化效果，则在1回合内获得攻击力提升。",
            "伤害量提升10%，速度降低与束缚发生率提升20%。",
        ],
        new_effects: [&[], &["攻击力提升"], &[]],
    },
    SpecialtyChange {
        id: "c4035",
        from: "c3035",
        from_name: "萝里娜",
        coop_bonus: 27.,
        stats: &["攻击 +20%", "夹攻 +27%"],
        changes: &[
            "S1 伤害 +10%，额外拉条 +5%，按攻击力恢复生命",
            "S3 伤害 +20%，额外退条 +15%",
            "抵抗≥200% 时：S3 穿透防御 50%，单次受击上限 35% 生命",
        ],
        skill_notes: [
            "伤害量提升10%，自身速攻值额外提升5%，并根据自身攻击力等比恢复生命值。",
            "效果抗性在200%以上时，单次受到的伤害不超过自身最大生命值的35%。",
            "伤害量提升20%，目标速攻值额外降低15%；效果抗性在200%以上时穿透目标50%防御力。",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c4041",
        from: "c3041",
        from_name: "海兹",
        coop_bonus: 0.,
        stats: &["生命 +20%", "速度 +10"],
        changes: &[
            "火属性队友攻击 +10%、命中 +10%",
            "S1 无法恢复概率 +25%，并恢复血量最低队友 5% 生命",
            "S2 目标为火属性解除 2 弱化；全火队全队恢复 10% 生命",
            "S3 目标为火属性 20% 概率附加持续恢复（2回合）",
        ],
        skill_notes: [
            "无法恢复发生率提升25%，并恢复生命值比例最低我军人员5%生命值。",
            "若目标为火焰属性，则解除2个弱化效果；若全体我军人员均为火焰属性，则恢复全体我军人员10%生命值。",
            "若目标为火焰属性，则有20%的几率在2回合内赋予持续恢复。火焰属性队友攻击 +10%、效果命中 +10%。",
        ],
        new_effects: [&[], &[], &["持续恢复"]],
    },
    SpecialtyChange {
        id: "c4042",
        from: "c3042",
        from_name: "蒙茉朗西",
        coop_bonus: 0.,
        stats: &["生命 +25%", "抵抗 +40%"],
        changes: &[
            "全队抵抗 +5%；非精英/首领攻击减伤 25%",
            "S2 额外解除 1 弱化、全队治疗 +20%、10% 概率持续恢复",
            "抵抗≥100% 时 S2 自身拉条 +10%；无弱化 50% 概率重置 S2",
        ],
        skill_notes: [
            "",
            "额外解除1个弱化效果；无论是否处于弱化状态，均额外恢复全体我军人员20%生命值，并有10%的几率在1回合内赋予持续恢复。效果抗性在100%以上时自身速攻值提升10%；回合开始无弱化时有50%几率重置本技能冷却。全体我军人员效果抗性提高5%，受非精英/首领攻击时伤害降低25%。",
            "",
        ],
        new_effects: [&[], &["持续恢复"], &[]],
    },
    SpecialtyChange {
        id: "c4044",
        from: "c3044",
        from_name: "朵莉思",
        coop_bonus: 0.,
        stats: &["生命 +10%", "速度 +5", "抵抗 +25%"],
        changes: &[
            "全队抵抗 +5%；S1 命中降低概率 +5%、自身拉条 +5%",
            "S3 额外解除目标 1 个弱化效果",
            "受暗敌攻击全队恢复 2%、10% 概率全队加防；受暴击减伤 30%",
        ],
        skill_notes: [
            "命中降低发生率提升5%，并使自身速攻值提升5%。",
            "受到黑暗属性敌人攻击后，全体我军人员恢复2%生命值，并有10%的几率在1回合内获得防御力提升；受到其暴击时伤害降低30%。",
            "额外解除目标1个弱化效果。全体我军人员效果抗性提高5%。",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c4051",
        from: "c3051",
        from_name: "卡萝",
        coop_bonus: 0.,
        stats: &["攻击 +15%", "生命 +25%", "防御 +10%"],
        changes: &[
            "全队命中 +5%；生命≤80% 时受击减伤 20%",
            "S1 烧伤概率 +5%、自身拉条 +10%",
            "S3 烧伤概率 +25%，并获持续恢复（1回合）",
            "受击若带弱化解除自身 1 个弱化（每回合 1 次）",
        ],
        skill_notes: [
            "烧伤发生率提升5%，并使自身速攻值提升10%。",
            "受击时若自身处于弱化状态，解除1个弱化效果（每回合1次）；生命值在80%以下时伤害降低20%。全体我军人员效果命中提高5%。",
            "烧伤发生率提升25%，并使自身在1回合内获得持续恢复。",
        ],
        new_effects: [&[], &[], &["持续恢复"]],
    },
    SpecialtyChange {
        id: "c4052",
        from: "c3052",
        from_name: "捷娜",
        coop_bonus: 0.,
        stats: &["生命 +20%", "速度 +10"],
        changes: &[
            "全队攻击 +5%；S2 使最高攻队友拉条 +15%",
            "S1 晕眩概率 +5%；目标带冻伤时退条 20%",
            "S3 伤害 +10%，防御力降低概率 +5%；目标带冻伤 30% 概率沉默",
        ],
        skill_notes: [
            "晕眩发生率提升5%；若目标处于冻伤状态，则使其速攻值降低20%。",
            "使除自身外攻击力最高的我军人员速攻值提升15%。全体我军人员攻击力提高5%。",
            "伤害量提升10%，防御力降低发生率提升5%；若目标处于冻伤状态，则有30%的几率在1回合内造成沉默。",
        ],
        new_effects: [&[], &[], &["沉默"]],
    },
    SpecialtyChange {
        id: "c4062",
        from: "c3062",
        from_name: "黎玛",
        coop_bonus: 2.,
        stats: &["生命 +10%", "命中 +25%", "夹攻 +2%"],
        changes: &[
            "全队命中 +5%；S1 伤害 +5%，75% 概率速度降低",
            "S2 暴击退条 10%；全寒气队 100% 防御力降低（2回合）",
            "全寒气队：S1 最高攻队友拉条 +5%，S3 目标速度提升（2回合）",
        ],
        skill_notes: [
            "伤害量提升5%，有75%的几率在1回合内造成速度降低；若全体我军人员均为寒气属性，则使攻击力最高的我军人员速攻值提升5%。",
            "暴击时使目标速攻值降低10%；若全体我军人员均为寒气属性，则在2回合内造成防御力降低。",
            "若全体我军人员均为寒气属性，则使目标在2回合内获得速度提升。全体我军人员效果命中提高5%。",
        ],
        new_effects: [&["速度降低"], &["防御力降低"], &["速度提升"]],
    },
    SpecialtyChange {
        id: "c4065",
        from: "c3065",
        from_name: "汪达",
        coop_bonus: 0.,
        stats: &["生命 +15%", "命中 +12%"],
        changes: &[
            "S1、S3 命中率 +70%；开战隐身 1 回合",
            "S1 自身拉条 +15%；命中标靶目标 25% 概率 S3 冷却 -1",
            "S3 结算前缩短目标强化 1 回合，并获隐身 2 回合",
        ],
        skill_notes: [
            "命中率提升70%，自身速攻值提升15%；若目标处于标靶状态，则有25%的几率使百发百中的射击冷却时间减少1回合。",
            "战斗开始时使自身在1回合内获得隐身。",
            "命中率提升70%；效果结算前使目标强化效果持续时间减少1回合，并使自身在2回合内获得隐身。",
        ],
        new_effects: [&[], &["隐身"], &["隐身"]],
    },
    SpecialtyChange {
        id: "c4071",
        from: "c3071",
        from_name: "卡麦萝兹",
        coop_bonus: 0.,
        stats: &["生命 +15%", "防御 +10%", "暴伤 +10%"],
        changes: &[
            "攻击无强化目标伤害 +10%（已含于技能数据）",
            "S1 自身拉条 +5%，60% 概率无法恢复（1回合）",
            "S2 额外退条 +5%",
            "S3 生命≥50% 先获效果命中提升，驱散成功自身与最高攻拉条 +20%",
        ],
        skill_notes: [
            "自身速攻值提升5%，有60%的几率在1回合内造成无法恢复。",
            "目标速攻值额外降低5%。",
            "生命值在50%以上时效果结算前在2回合内获得效果命中提升；有5%的几率获得攻击力大幅提升；成功解除强化时使自身与除自身外攻击力最高我军人员速攻值提升20%。攻击无强化目标伤害量提升10%（已计入技能数据）。",
        ],
        new_effects: [&["无法恢复"], &[], &["效果命中提升", "攻击力大幅提升"]],
    },
    SpecialtyChange {
        id: "c4073",
        from: "c3073",
        from_name: "波萝莱珍",
        coop_bonus: 0.,
        stats: &["生命 +20%", "命中 +15%"],
        changes: &[
            "全队命中 +5%；S1 命中降低概率 +5%",
            "S2 睡眠概率 +30%、20% 概率延长至 2 回合、拉条 +30%、速度降低",
            "S3 30% 概率 S2 冷却 -1；受击 20% 概率减伤 30%",
        ],
        skill_notes: [
            "命中降低发生率提升5%。",
            "睡眠发生率提升30%，有20%的几率延长至2回合；自身速攻值提升30%，并有80%的几率在2回合内造成速度降低。",
            "有30%的几率使催眠冷却时间减少1回合。全体我军人员效果命中提高5%；受击时有20%的几率伤害降低30%。",
        ],
        new_effects: [&[], &["速度降低"], &[]],
    },
    SpecialtyChange {
        id: "c4103",
        from: "c3103",
        from_name: "格伦",
        coop_bonus: 2.,
        stats: &["攻击 +15%", "生命 +10%", "夹攻 +2%"],
        changes: &[
            "全队攻击 +5%；生命≥50% 时攻击伤害 +20%",
            "S1 伤害 +10%，自身拉条 +15%",
            "S2 伤害 +10%，击杀目标冷却 -1 回合",
            "S3 解除自身 1 个弱化效果",
        ],
        skill_notes: [
            "伤害量提升10%，自身速攻值提升15%；自身生命值在50%以上时伤害量额外提升20%。",
            "伤害量提升10%；消灭目标时自身技能冷却时间减少1回合。自身生命值在50%以上时伤害量额外提升20%。",
            "解除自身1个弱化效果。全体我军人员攻击力提高5%。",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c4105",
        from: "c3105",
        from_name: "艾诺斯",
        coop_bonus: 0.,
        stats: &["生命 +25%", "防御 +15%", "速度 +5"],
        changes: &[
            "暗属性队友命中 +5%；开战每名暗队 +5 灵魂（上限 15）",
            "开战自身获效果抗性提升（2回合）",
            "S2 驱散前为最高攻队友恢复 5% 生命",
            "S3 先为暗队友解除 1 弱化，满血额外 +2 灵魂，20% 延长加攻",
        ],
        skill_notes: [
            "",
            "解除弱化前为除自身外攻击力最高我军人员恢复5%生命值。首次战斗开始时，自身获得2回合效果抗性提升；每名黑暗属性队友额外获得5点灵魂（上限15点）；黑暗属性队友效果命中提高5%。",
            "效果结算前为黑暗属性队友解除1个弱化效果；自身满血时额外获得2点灵魂；有20%的几率将黑暗属性队友的攻击力提升延长至3回合。",
        ],
        new_effects: [&[], &["效果抗性提升"], &[]],
    },
    SpecialtyChange {
        id: "c4123",
        from: "c3123",
        from_name: "克莉丝媞",
        coop_bonus: 0.,
        stats: &["速度 +5", "命中 +35%"],
        changes: &[
            "后排队友防御 +15%、分摊 30% 伤害、受拉条效果 +5%",
            "S1 伤害 +10%；自身无弱化时恢复 5% 生命、挑衅概率 +25%",
            "S3 恢复量 +20%",
        ],
        skill_notes: [
            "伤害量提升10%；自身无弱化效果时恢复5%生命值，挑衅发生率提升25%。",
            "后排我军人员防御力提高15%，分摊其受到的30%伤害，并使其受到的速攻值提升效果提升5%。",
            "生命值恢复量提升20%。",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c4141",
        from: "c3143",
        from_name: "艾庭",
        coop_bonus: 0.,
        stats: &["攻击 +15%", "生命 +15%", "命中 +25%"],
        changes: &[
            "全队暴伤 +5%；火属性队友夹攻率 +5%",
            "队友非自身回合攻击伤害 +5%",
            "S1 伤害 +10%",
        ],
        skill_notes: [
            "伤害量提升10%。",
            "全体我军人员暴击伤害提高5%，火焰属性队友夹攻率提升5%。队友在非自身回合攻击时伤害量提升5%。",
            "",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c4142",
        from: "c3143",
        from_name: "艾庭",
        coop_bonus: 0.,
        stats: &["生命 +15%", "速度 +5", "命中 +20%"],
        changes: &[
            "全队暴击率 +7%；受全体攻击减伤 20%",
            "S1 伤害 +10%，自身拉条 +10%，最高攻队友拉条 +5%",
            "S3 伤害 +10%，为自身与最高攻队友解除 1 个弱化",
        ],
        skill_notes: [
            "伤害量提升10%，自身速攻值提升10%，并使攻击力最高的我军人员速攻值提升5%。",
            "全体我军人员暴击率提高7%；受到全体攻击时伤害降低20%。",
            "伤害量提升10%，为自身及除自身外攻击力最高的我军人员各解除1个弱化效果。",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c4143",
        from: "c3143",
        from_name: "艾庭",
        coop_bonus: 0.,
        stats: &["速度 +5", "命中 +20%"],
        changes: &[
            "全队暴击率 +7%；S1 伤害 +10%，60% 概率速度降低（2回合）",
            "S2 对精英/首领无法强化概率 +20%",
            "S3 伤害 +10%",
        ],
        skill_notes: [
            "伤害量提升10%，有60%的几率在2回合内造成速度降低。",
            "对精英/首领目标的无法强化发生率提升20%。全体我军人员暴击率提高7%。",
            "伤害量提升10%。",
        ],
        new_effects: [&["速度降低"], &[], &[]],
    },
    SpecialtyChange {
        id: "c4144",
        from: "c3143",
        from_name: "艾庭",
        coop_bonus: 0.,
        stats: &["攻击 +15%", "暴击 +10%", "速度 +5"],
        changes: &[
            "全队攻击 +5%；S1 恢复伤害量 20% 生命",
            "S2 反击扣除敌方 5 点灵魂",
            "S3 对暗属性目标伤害 +20%",
        ],
        skill_notes: [
            "将伤害量的20%作为自身生命值恢复。",
            "发动反击时扣除敌方5点灵魂。全体我军人员攻击力提高5%。",
            "攻击黑暗属性目标时伤害量提升20%。",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c4158",
        from: "c3158",
        from_name: "雅蜜琪",
        coop_bonus: 0.,
        stats: &["攻击 +20%", "速度 +9"],
        changes: &[
            "S1 伤害 +10%，挑衅概率 +25%",
            "S2 解除自身全部弱化，并使自身拉条 +30%",
            "S3 伤害 +10%，不死状态使用可重置 S2 冷却",
            "其他队友受击 15% 概率反击",
        ],
        skill_notes: [
            "伤害量提升10%，挑衅发生率提升25%。",
            "效果结算前解除自身全部弱化效果，并使自身速攻值提升30%。除自身外的我军人员受击时有15%的几率反击。",
            "伤害量提升10%；处于不死状态使用时重置誓死决心冷却时间。",
        ],
        new_effects: [&[], &[], &[]],
    },
    SpecialtyChange {
        id: "c5001",
        from: "c1001",
        from_name: "拉斯",
        coop_bonus: 0.,
        stats: &["生命 +20%", "速度 +6", "命中 +25%"],
        changes: &[
            "全队抵抗 +5%；S1 伤害 +10%，自身拉条 +10%",
            "S2 付与自身与最高攻队友免疫（2回合），85% 概率防御力降低",
            "S3 自身拉条 +20%",
            "后排受击生命≤50% 时获 40% 最大生命防护罩（每战 1 次）",
        ],
        skill_notes: [
            "伤害量提升10%，并使自身速攻值提升10%。",
            "使自身与除自身外攻击力最高的我军人员在2回合内获得免疫，并有85%的几率在1回合内造成防御力降低。",
            "自身速攻值提升20%。后排队友受击且生命值在50%以下时，赋予相当于自身最大生命值40%的防护罩（3回合，每战1次）。全体我军人员效果抗性提高5%。",
        ],
        new_effects: [&[], &["免疫", "防御力降低"], &["防护罩"]],
    },
];

pub fn info(hero_id: &str) -> Option<&'static SpecialtyChange> {
    ALL.iter().find(|entry| entry.id == hero_id)
}

pub fn skill_note(hero_id: &str, slot: u8) -> Option<&'static str> {
    let sc = info(hero_id)?;
    let note = sc.skill_notes.get(usize::from(slot.checked_sub(1)?))?;
    (!note.is_empty()).then_some(*note)
}

pub fn skill_effects(hero_id: &str, slot: u8) -> Vec<&'static skills::Effect> {
    let Some(sc) = info(hero_id) else {
        return Vec::new();
    };
    let Some(names) = slot
        .checked_sub(1)
        .and_then(|i| sc.new_effects.get(usize::from(i)))
    else {
        return Vec::new();
    };
    names
        .iter()
        .filter_map(|name| skills::effect_by_name(name))
        .collect()
}

/// 幂等补齐上游 `panelPlanningHeroes` 缺失的夹攻率（`coop`）技能树符文加成。
pub fn apply_base_bonuses(hero: &mut Hero) {
    if let Some(sc) = info(&hero.id)
        && sc.coop_bonus > 0.
    {
        hero.base[8] = hero.base[8].max(BASE_DUAL + sc.coop_bonus).min(DUAL_CAP);
    }
}

/// `c4012` S3 满强化技能树额外提供 +5% 目标最大生命伤害加成。
pub(super) fn target_hp_bonus(hero_id: &str, slot: u8) -> f64 {
    if hero_id == "c4012" && slot == 3 {
        0.05
    } else {
        0.
    }
}

/// 满强化技能树对技能伤害乘区与条件穿透的补齐。
/// 已写入上游 `heroSkills` 的加成（`c4013` +5%、`c4071` +10%）不重复叠加。
pub(super) fn apply_damage_runes(
    hero_id: &str,
    slot: u8,
    self_res: f64,
    self_lost_hp: Option<u8>,
    inc: &mut f64,
    target_max_hp: &mut f64,
    pen: &mut f64,
) {
    match (hero_id, slot) {
        ("c4001", 1 | 3) => *inc += 0.12,
        ("c4004", 3) => *inc += 0.10,
        ("c4012", 2) => *inc += 0.10,
        ("c4012", 3) => *target_max_hp += 0.05,
        ("c4023", 1) => *inc += 0.10,
        ("c4025", 2) => *inc += 0.10,
        ("c4034", 1 | 3) => *inc += 0.10,
        ("c4035", 1) => *inc += 0.10,
        ("c4035", 3) => {
            *inc += 0.20;
            if self_res >= 200. {
                *pen = (*pen).max(0.50);
            }
        }
        ("c4052", 3) => *inc += 0.10,
        ("c4062", 1) => *inc += 0.05,
        ("c4103", 1 | 2) => {
            *inc += 0.10;
            if self_lost_hp.unwrap_or(0) <= 50 {
                *inc += 0.20;
            }
        }
        ("c4123", 1) => *inc += 0.10,
        ("c4141", 1) => *inc += 0.10,
        ("c4142", 1 | 3) => *inc += 0.10,
        ("c4143", 1) => *inc += 0.10,
        // 上游 heroSkills 仅在首领分支含 0.10，常规分支未计入时补足。
        ("c4143", 3) if *inc < 0.099 => *inc += 0.10,
        ("c4158", 1 | 3) => *inc += 0.10,
        ("c5001", 1) => *inc += 0.10,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gear::catalog::{Catalog, inflate};
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn specialty_table_covers_all_skill_trees_and_matches_coop_runes() {
        let data = inflate(include_bytes!("../../../../assets/heroes.json.gz")).unwrap();
        let trees = data["skillTrees"].as_object().unwrap();
        let runes = data["skillTreeRunes"].as_object().unwrap();
        let ids: BTreeSet<&str> = trees
            .keys()
            .filter_map(|key| key.split('_').nth(1))
            .collect();
        let table_ids: BTreeSet<&str> = ALL.iter().map(|entry| entry.id).collect();
        assert_eq!(ids, table_ids, "转职表必须覆盖全部 skillTrees 英雄");
        assert_eq!(ids.len(), 28);

        let catalog = Catalog::embedded().unwrap();
        for &id in &ids {
            let mut sums: BTreeMap<&str, f64> = BTreeMap::new();
            for i in 1..=10 {
                for lv in 1..=3 {
                    let key = format!("str_{id}_{i:02}_{lv}");
                    if let Some(rune) = runes.get(&key)
                        && rune["type"] == "stat"
                    {
                        let stat = rune["stat"].as_str().unwrap();
                        let value = rune["value"].as_f64().unwrap();
                        *sums.entry(stat).or_default() += value;
                    }
                }
            }
            let expected_coop = (sums.get("coop").copied().unwrap_or(0.) * 100.).round();
            let entry = info(id).unwrap();
            assert!(
                (entry.coop_bonus - expected_coop).abs() < 1e-6,
                "{id} coop_bonus 不一致: {} vs {}",
                entry.coop_bonus,
                expected_coop
            );
            let hero = &catalog.heroes[id];
            let expected_dual = (BASE_DUAL + expected_coop).min(DUAL_CAP);
            assert!(
                (hero.base[8] - expected_dual).abs() < 1e-6,
                "{id} base[8] 未补齐: {} vs {}",
                hero.base[8],
                expected_dual
            );
            assert!(!entry.stats.is_empty(), "{id} 缺少属性汇总");
            assert!(!entry.changes.is_empty(), "{id} 缺少机制汇总");
            for note in entry.skill_notes {
                for buff in [
                    "攻击力提升",
                    "防御力提升",
                    "速度提升",
                    "暴击率提升",
                    "暴击伤害提升",
                    "效果命中提升",
                    "效果抗性提升",
                ] {
                    for (pos, matched) in note.match_indices(buff) {
                        let rest = &note[pos + matched.len()..];
                        assert!(
                            !rest.starts_with(|c: char| c.is_ascii_digit()),
                            "{id} 技能树文案含易歧义的「{buff}+数值」: {note}"
                        );
                    }
                }
            }
            // 校验每个新增词条均可解析为官方词条且不与基础技能重复。
            for slot in 1..=3u8 {
                let skill = skills::get(hero, slot).unwrap();
                let raw_names = entry.new_effects[usize::from(slot - 1)];
                let resolved = skill_effects(id, slot);
                assert_eq!(
                    resolved.len(),
                    raw_names.len(),
                    "{id} S{slot} 存在未解析的词条: {raw_names:?}"
                );
                for effect in resolved {
                    assert!(
                        !skill.effects.iter().any(|e| e.name == effect.name),
                        "{id} S{slot} 词条与原技能重复: {}",
                        effect.name
                    );
                }
            }
        }
    }
}
