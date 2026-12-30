use super::*;
use flate2::read::GzDecoder;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Deserialize)]
pub struct Effect {
    pub name: String,
    pub kind: String,
    pub icon: String,
    pub description: String,
}

#[derive(Clone, Deserialize)]
pub struct Multipliers {
    pub title: String,
    pub rows: Vec<String>,
}

#[derive(Clone, Deserialize)]
pub struct Skill {
    pub name: String,
    // 键是专属装备的效果序号，不是技能槽位。
    #[serde(default)]
    pub exclusive: std::collections::BTreeMap<u8, String>,
    pub multi_target: bool,
    pub no_crush: bool,
    pub description: String,
    pub cooldown: String,
    pub souls: u8,
    pub point_type: String,
    pub point_cost: u8,
    pub point_gain: u8,
    pub burn: String,
    pub effects: Vec<Effect>,
    pub enhancements: Vec<String>,
    pub multipliers: Vec<Multipliers>,
}

#[derive(Clone, Deserialize)]
struct Guide {
    heroes: HashMap<String, [Skill; 3]>,
}

fn guide() -> &'static Guide {
    static GUIDE: OnceLock<Guide> = OnceLock::new();
    GUIDE.get_or_init(|| {
        let bytes = include_bytes!("../../../../assets/hero-skills.json.gz");
        let mut data: Guide = serde_json::from_reader(GzDecoder::new(bytes.as_slice()))
            .expect("内置技能图鉴格式异常");
        for entry in catalog::beta_entries() {
            data.heroes
                .entry(entry.id.clone())
                .or_insert_with(|| entry.skills.clone());
        }
        for (id, skills) in &mut data.heroes {
            normalize(id, skills);
        }
        data
    })
}

impl Skill {
    pub fn soul_bonus(line: &str) -> Option<u8> {
        line.split_whitespace()
            .last()?
            .strip_prefix('+')?
            .strip_suffix("点灵魂")?
            .parse()
            .ok()
    }

    pub fn resources(&self) -> Option<String> {
        let name = match self.point_type.as_str() {
            "mp" => "魔力",
            "cp" => "专注",
            "bp" => "斗志",
            _ => return None,
        };
        match (self.point_cost, self.point_gain) {
            (0, 0) => None,
            (0, n) => Some(format!("{name} +{n}")),
            (n, 0) => Some(format!("{name} -{n}")),
            (n, m) => Some(format!("{name} -{n} · {name} +{m}")),
        }
    }
}

impl Effect {
    // 只收起状态标记，不截断名称中的其他括号。
    pub fn short_name(&self) -> &str {
        self.name
            .strip_suffix("（无法解除）")
            .or_else(|| self.name.strip_suffix("（固有效果）"))
            .unwrap_or(&self.name)
    }
}

struct EffectIndex {
    full: HashMap<&'static str, &'static Effect>,
    short: HashMap<&'static str, &'static Effect>,
    icons: HashMap<&'static str, &'static Effect>,
}

fn effect_index() -> &'static EffectIndex {
    static INDEX: OnceLock<EffectIndex> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut full = HashMap::new();
        let mut short = HashMap::new();
        let mut icons = HashMap::new();
        // 同名的随机效果可能有不同候选池，按英雄 ID 固定无上下文查询的顺序。
        let mut heroes: Vec<_> = guide().heroes.iter().collect();
        heroes.sort_unstable_by_key(|(id, _)| *id);
        for effect in heroes
            .into_iter()
            .flat_map(|(_, skills)| skills)
            .flat_map(|s| &s.effects)
        {
            full.entry(effect.name.as_str()).or_insert(effect);
            // 「生命碎片」与「生命碎片（固有效果）」有不同定义，精确匹配优先于简称。
            if effect.short_name() == effect.name {
                short.insert(effect.short_name(), effect);
            } else {
                short.entry(effect.short_name()).or_insert(effect);
            }
            if !effect.icon.is_empty() {
                icons.entry(effect.icon.as_str()).or_insert(effect);
            }
        }
        EffectIndex { full, short, icons }
    })
}

pub fn effect_by_name(name: &str) -> Option<&'static Effect> {
    let index = effect_index();
    index
        .full
        .get(name)
        .or_else(|| index.short.get(name))
        .copied()
}

pub fn effect_by_icon(icon: &str) -> Option<&'static Effect> {
    effect_index().icons.get(icon).copied()
}

// 专属文本无词条 ID。只识别明确的效果，避开技能名、属性加成和触发条件。
pub fn exclusive_effects(note: &str) -> Vec<&'static Effect> {
    let EffectIndex {
        short: index,
        full: index_full,
        ..
    } = effect_index();
    static POWER: OnceLock<Effect> = OnceLock::new();
    if note.contains("魔神之力（无法解除）") {
        return vec![POWER.get_or_init(|| Effect {
            name: "魔神之力（无法解除）".into(),
            kind: "buff".into(),
            icon: "stic_demonpower_keep".into(),
            description: "回避提升70%，攻击光明属性时伤害量提升。".into(),
        })];
    }
    let mut result = Vec::new();
    for (&name, &effect) in index {
        if name.is_empty() || !note.contains(name) {
            continue;
        }
        let applies = match name {
            "反击" => note.contains("反击效果"),
            "炸弹" => note.contains("炸弹效果"),
            "命中提升" => note.contains("获得命中提升"),
            "夹攻" => note.contains("发动夹攻"),
            "穿透" => !note.contains("穿透抗性"),
            "效果命中提升" | "防御力提升" => note.contains("回合内"),
            "不死" => !note.contains("不死之身"),
            "挑衅" => !note.contains("指定挑衅"),
            "反射" => note.contains("反射伤害"),
            "速攻" | "回避提升" | "穿透抗性提升" | "吸血" => false,
            // 以下名称也出现在技能名中，需有状态语境。
            "幻影" | "烙印" | "蚕食" | "斗神" | "神圣" | "升级" | "迷惑" | "扩散" | "封印"
            | "诅咒" => note.contains(&format!("{name}效果")),
            _ => true,
        };
        if applies {
            // 同名普通效果和固有效果同时存在时，优先原文明确指向的全名。
            let qualified = ["（固有效果）", "（无法解除）"]
                .into_iter()
                .find_map(|suffix| {
                    let full = format!("{name}{suffix}");
                    if note.contains(&full) {
                        index_full.get(full.as_str()).copied()
                    } else {
                        None
                    }
                });
            result.push(qualified.unwrap_or(effect));
        }
    }
    result.sort_by_key(|e| note.find(e.short_name()));
    result
}

// 合并图鉴和各形态预览共用校正结果，避免上游的分组错误传到不同页面。
fn normalize(id: &str, [s1, s2, s3]: &mut [Skill; 3]) {
    const BASE: &str = "技能倍率";
    const BURN: &str = "灵魂燃烧倍率";
    for skill in [&mut *s1, &mut *s2, &mut *s3] {
        if skill.description.contains("闪避") {
            skill.description = skill.description.replace("闪避", "回避");
        }
        for row in skill.multipliers.iter_mut().flat_map(|g| &mut g.rows) {
            if row.contains("(击杀)") {
                *row = row.replace("(击杀)", "（消灭目标时）");
            }
        }
        for effect in &mut skill.effects {
            if matches!(effect.icon.as_str(), "stic_pen_up" | "stic_pen_up2")
                && effect.description.contains("穿透。发动单一攻击时")
            {
                effect.description = effect
                    .description
                    .replace("穿透。发动单一攻击时", "穿透。\n发动单一攻击时");
            }
        }
        let mut seen = std::collections::HashSet::new();
        skill.multipliers.retain_mut(|g| {
            if matches!(g.rows.as_slice(), [a,b,..] if a=="基础倍率(Attack Rate)：0" && b=="修正倍率(Pow)：1")
                && !g.rows.iter().any(|r| r.starts_with("伤害加成：")) {
                g.rows.drain(..2);
            }
            let mut unique = std::collections::HashSet::new();
            g.rows.retain(|r| unique.insert(r.clone()) && (!g.title.is_empty() || !seen.contains(r)));
            seen.extend(unique);
            !g.rows.is_empty()
        });
        if let Some(base) = skill.multipliers.iter().find(|g| g.title == BASE) {
            let rows = base.rows.clone();
            // 额外回合、冷却缩短等不应生成一个缺少加成的烧魂倍率。
            skill
                .multipliers
                .retain(|g| g.title != BURN || g.rows.iter().any(|r| !rows.contains(r)));
        }
    }
    let rename = |skill: &mut Skill, old: &str, new: &str| {
        if let Some(g) = skill.multipliers.iter_mut().find(|g| g.title == old) {
            g.title = new.into();
        }
    };
    let move_group = |from: &mut Skill, to: &mut Skill, name: &str| {
        if let Some(i) = from.multipliers.iter().position(|g| g.title == name) {
            to.multipliers.push(from.multipliers.remove(i));
        }
    };
    match id {
        "c2188" => {
            s2.multipliers.retain(|g| g.title != "破灭之光倍率");
            rename(s2, BURN, "光明激流倍率");
            if let Some(g) = s1.multipliers.iter_mut().find(|g| g.title == BASE) {
                g.title = "破灭之光倍率".into();
                g.rows.push("额外伤害：150% 自身防御力".into());
            }
        }
        "c2181" => {
            s2.multipliers.retain(|g| g.title != BASE);
            s2.multipliers.sort_by_key(|g| g.title == BURN);
        }
        "c2185" => {
            s2.multipliers.retain(|g| g.title != "死亡追击倍率");
            for g in &mut s2.multipliers {
                g.rows.retain(|r| !r.starts_with("属性提升："));
            }
            s2.multipliers.push(Multipliers {
                title: "追击刀刃灵魂燃烧倍率".into(),
                rows: vec!["基础倍率(Attack Rate)：3".into(), "修正倍率(Pow)：1".into()],
            });
        }
        "c1004" => move_group(s1, s2, "连发射击倍率"),
        "c1055" => move_group(s3, s1, "狠咬不放倍率"),
        "c3095" => move_group(s3, s1, "击破岩石倍率"),
        "c3091" => s3.multipliers.retain(|g| g.title != "风压飞扬倍率"),
        "c2101" => rename(s3, "奶油面包大作战倍率", "满专注倍率"),
        "c1101" => {
            s2.multipliers.retain(|g| g.title != "向下重击倍率");
            rename(s2, "咻哩哩哩！倍率", "满专注倍率");
        }
        "c3093" => {
            rename(s1, "羚羊拳倍率", "会心一击倍率");
            s2.multipliers.clone_from(&s1.multipliers);
            rename(s2, BASE, "反击 · 羚羊拳倍率");
            rename(s2, "会心一击倍率", "反击 · 会心一击倍率");
        }
        "c1104" | "c2010" | "c2036" => {
            for g in &mut s2.multipliers {
                if g.title.strip_suffix("倍率") == Some(&s1.name) {
                    g.title.insert_str(0, "反击 · ");
                }
            }
        }
        "c5019" => {
            const BUFF_SCALE: &str = "伤害加成：每 1 个自身强化 +7%";
            for g in &mut s1.multipliers {
                if matches!(g.title.as_str(), BASE | BURN)
                    && !g.rows.iter().any(|r| r == BUFF_SCALE)
                {
                    g.rows.push(BUFF_SCALE.into());
                }
            }
            for (name, icon, description) in [
                ("暴击率提升", "stic_cri_up", "暴击率提升50%。"),
                ("暴击伤害提升", "stic_cridmg_up", "暴击伤害提升70%。"),
                (
                    "突破弱点",
                    "stic_att_inc",
                    "攻击时，伤害量提升20%。攻击后解除。",
                ),
                ("攻击力大幅提升", "stic_att_up2", "攻击力提升75%。"),
                (
                    "穿透大幅提升",
                    "stic_pen_up2",
                    "攻击时，对目标造成35%的防御力穿透。\n发动单一攻击时，效果提升为2倍。攻击后解除。",
                ),
            ] {
                if !s2.effects.iter().any(|e| e.name == name) {
                    s2.effects.push(Effect {
                        name: name.into(),
                        kind: "buff".into(),
                        icon: icon.into(),
                        description: description.into(),
                    });
                }
            }
        }
        "c5050" | "c5071" => {
            if matches!(s2.multipliers.as_slice(), [a,b] if a.rows == b.rows) {
                s2.multipliers.remove(0);
            }
        }
        "c1038" => s2.multipliers.retain(|g| {
            g.title != "蚕食倍率" || g.rows.iter().any(|r| r.contains("目标 损失生命"))
        }),
        "c1088" => {
            rename(s2, "雷神咆哮倍率", "雷神咆哮 · 首次追加倍率");
            rename(s2, "雷神咆哮倍率", "雷神咆哮 · 后续追加倍率");
        }
        "c1191" => {
            rename(s2, "升龙脚倍率", "升龙脚 · 1层热情倍率");
            rename(s2, "升龙脚倍率", "升龙脚 · 2层热情倍率");
        }
        "c1103" | "c1142" | "c5149" => {
            if let [base, extra] = s2.multipliers.as_mut_slice()
                && base.title == extra.title
            {
                extra.title.push_str("（专属装备伤害提升10%）");
            }
            if id == "c5149" {
                s1.multipliers.append(&mut s2.multipliers);
            }
        }
        _ => (),
    }
}

pub fn get(hero: &Hero, slot: u8) -> Option<&'static Skill> {
    guide()
        .heroes
        .get(&hero.id)?
        .get(usize::from(slot.checked_sub(1)?))
}

pub type Exclusive = (u8, u8, &'static str);

pub fn active_note(hero: &Hero, slot: u8, equipped: Option<Exclusive>) -> Option<Exclusive> {
    equipped.filter(|&(source, index, _)| {
        source == slot
            || matches!(
                (hero.id.as_str(), slot, index),
                ("c2103", 1, 1) | ("c5149", 2, 1 | 2)
            )
    })
}

pub fn exclusive(hero: &Hero, inventory: Option<&Inventory>) -> Option<Exclusive> {
    let record = Worn::for_hero(&inventory?.worn, hero)?;
    record.exclusive.filter(|item| item.fits(hero))?;
    let mut choices = (1..=3).flat_map(|slot| {
        get(hero, slot).into_iter().flat_map(move |skill| {
            skill
                .exclusive
                .iter()
                .map(move |(&index, text)| (slot, index, text.as_str()))
        })
    });
    match record.exclusive_index {
        Some(index) => choices.find(|entry| entry.1 == index),
        None => {
            let only = choices.next()?;
            choices.next().is_none().then_some(only)
        }
    }
}

pub fn preview(hero: &Hero, slot: u8, alternate: bool) -> Option<&'static Skill> {
    let original = get(hero, slot)?;
    // 伤害页保留独立的三层征兆估算行，使用触发技本名；图鉴按实际触发源归入 S1。
    if hero.id == "c5149" && slot == 2 {
        static OMEN: OnceLock<Skill> = OnceLock::new();
        let attack = get(hero, 1)?;
        return Some(OMEN.get_or_init(|| {
            let mut triggered = original.clone();
            triggered.name = "深渊呼唤 · 三层征兆".into();
            triggered.multipliers = attack
                .multipliers
                .iter()
                .filter(|g| g.title.starts_with("深渊呼唤"))
                .cloned()
                .collect();
            triggered
        }));
    }
    let Some((form, name)) = battle::form(hero, slot) else {
        return Some(original);
    };
    static FORMS: [OnceLock<Skill>; 16] = [const { OnceLock::new() }; 16];
    let index = ["c1067", "c2181", "c2185", "c2188"]
        .iter()
        .position(|&id| id == hero.id)?
        * 4
        + (slot as usize - 1) * 2
        + alternate as usize;
    Some(FORMS[index].get_or_init(|| {
        let mut skill = original.clone();
        let select = |s: &str| {
            let marker = format!("（{form}）");
            if let Some((base, alt)) = s.split_once(&marker) {
                if alternate {
                    alt.trim().to_owned()
                } else {
                    base.trim().to_owned()
                }
            } else {
                s.to_owned()
            }
        };
        skill.description = select(&skill.description);
        if let Some((cost, description)) = skill.burn.split_once(" · ") {
            skill.burn = format!("{cost} · {}", select(description));
        }
        if alternate && hero.id == "c1067" {
            skill.burn.clear();
        }
        if alternate {
            skill.name = format!("{form} · {name}");
        }
        if !alternate && slot == 2 && matches!(hero.id.as_str(), "c2181" | "c2188") {
            skill.burn.clear();
            skill.multipliers.clear();
        } else {
            skill.multipliers.retain_mut(|group| {
                if group.title == "追击刀刃灵魂燃烧倍率" && alternate {
                    group.title = "灵魂燃烧倍率".into();
                }
                if group.title == "灵魂燃烧倍率" {
                    return !skill.burn.is_empty();
                }
                if alternate {
                    group.title.strip_suffix("倍率") == Some(name)
                } else {
                    group.title == "技能倍率"
                        || group.title.strip_suffix("倍率") == Some(original.name.as_str())
                }
            });
        }
        skill
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualified_effects_do_not_shadow_plain_names() {
        let normal = effect_by_name("生命碎片").unwrap();
        let innate = effect_by_name("生命碎片（固有效果）").unwrap();
        assert_eq!(normal.kind, "common");
        assert_eq!(innate.kind, "buff");
        assert_eq!(normal.name, innate.short_name());
        assert_eq!(exclusive_effects(&innate.name)[0].name, innate.name);
        assert_eq!(effect_by_name("魄力").unwrap().name, "魄力（无法解除）");
        assert_ne!(
            effect_by_name("命中提升").unwrap().icon,
            effect_by_name("效果命中提升").unwrap().icon
        );
    }

    #[test]
    fn psyche_has_one_s2_rate_and_hit_only_soulburn() {
        let db = Catalog::embedded().unwrap();
        let hero = &db.heroes["c2188"];
        let base = preview(hero, 2, false).unwrap();
        assert!(base.multipliers.is_empty() && base.burn.is_empty());
        for s2 in [get(hero, 2).unwrap(), preview(hero, 2, true).unwrap()] {
            assert!(s2.burn.contains("命中提升50%"));
            assert_eq!(s2.multipliers.len(), 1);
            let group = &s2.multipliers[0];
            assert_eq!(group.title, "光明激流倍率");
            assert_eq!(
                group.rows,
                [
                    "基础倍率(Attack Rate)：1.5",
                    "修正倍率(Pow)：1",
                    "防御穿透：70.0%",
                    "伤害加成：185.0% 自身 防御力",
                    "生命恢复：30.0% 伤害量"
                ]
            );
        }
        let mut goal = Goal::default();
        goal.battle.alternate = true;
        let values = |g: &Goal| {
            g.template_formula(hero, 2)
                .unwrap()
                .preview(hero.base, std::iter::empty())
        };
        let normal = values(&goal);
        goal.battle.soulburn = true;
        assert_eq!(normal, values(&goal));
        for alt in [false, true] {
            let s1 = preview(hero, 1, alt).unwrap();
            assert_eq!(s1.multipliers.len(), 1);
            assert_eq!(
                s1.multipliers[0].title,
                if alt {
                    "终焉之光倍率"
                } else {
                    "破灭之光倍率"
                }
            );
        }
    }

    #[test]
    fn check_multiplier_groups_across_catalog() {
        let db = Catalog::embedded().unwrap();
        for (id, skills) in &guide().heroes {
            for (i, s) in skills.iter().enumerate() {
                let mut headings = std::collections::HashSet::new();
                for g in &s.multipliers {
                    assert!(!g.rows.is_empty());
                    assert!(
                        g.title.is_empty() || headings.insert(&g.title),
                        "{id} {} {}",
                        i + 1,
                        g.title
                    );
                    if g.title.contains("灵魂燃烧") {
                        assert!(!s.burn.is_empty(), "{id}");
                    }
                    for (j, other) in skills.iter().enumerate() {
                        if i != j && g.title.strip_suffix("倍率") == Some(other.name.as_str()) {
                            assert!(
                                s.description.contains(&other.name),
                                "{id} {} {}",
                                i + 1,
                                g.title
                            );
                        }
                    }
                }
            }
        }
        for (id, slot) in [("c1004", 1), ("c1047", 2), ("c3133", 3)] {
            assert!(
                get(&db.heroes[id], slot)
                    .unwrap()
                    .multipliers
                    .iter()
                    .all(|g| !g.title.contains("灵魂燃烧"))
            );
        }
        for id in ["c2181", "c2185"] {
            let s = preview(&db.heroes[id], 2, true).unwrap();
            assert_eq!(s.multipliers.len(), 2);
            assert_eq!(s.multipliers[1].title, "灵魂燃烧倍率");
        }
    }

    #[test]
    fn guide_covers_embedded_heroes_and_keeps_non_damage_multipliers() {
        let catalog = Catalog::embedded().unwrap();
        for hero in catalog.heroes.values() {
            for slot in 1..=3 {
                let skill = get(hero, slot).unwrap_or_else(|| panic!("{} S{slot}", hero.name));
                assert!(!skill.name.is_empty(), "{} S{slot}", hero.name);
            }
        }
        let fenne = &catalog.heroes["c1170"];
        let first = get(fenne, 1).unwrap();
        assert_eq!(first.multipliers.len(), 3);
        assert!(
            first.multipliers[1]
                .rows
                .iter()
                .any(|row| row.contains("75.0%"))
        );
        assert_eq!(first.multipliers[2].title, "拥绞倍率");
        assert!(get(fenne, 2).unwrap().multipliers[0].rows[0].contains("防护罩"));
        let ravi = &catalog.heroes["c5019"];
        let ravi_s1 = get(ravi, 1).unwrap();
        assert_eq!(ravi_s1.multipliers.len(), 2);
        for g in &ravi_s1.multipliers {
            assert!(
                g.rows.iter().any(|r| r == "伤害加成：每 1 个自身强化 +7%"),
                "c5019 S1 {} 缺少强化增伤倍率",
                g.title
            );
        }
        let ravi_s2 = get(ravi, 2).unwrap();
        for name in [
            "额外回合",
            "基于生命值消耗量的强化效果",
            "暴击率提升",
            "暴击伤害提升",
            "突破弱点",
            "攻击力大幅提升",
            "穿透大幅提升",
        ] {
            assert!(
                ravi_s2.effects.iter().any(|e| e.name == name),
                "c5019 S2 缺少词条 {name}"
            );
        }
        assert!(get(fenne, 0).is_none());
    }
}
