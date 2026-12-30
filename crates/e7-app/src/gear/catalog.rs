use super::*;
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

const SOURCE: &str = "https://e7bot.top/api/client/account-heroes";
const SECONDARY: &str = "https://raw.githubusercontent.com/fribbels/Fribbels-Epic-7-Optimizer/main/data/cache/herodata.json";
pub(super) const UPDATED: &str = "2026-12-30";
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const WEEK: u64 = 7 * 24 * 60 * 60;
const EXCLUDED_IDS: [&str; 2] = ["m0063", "m0171"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Hero {
    pub id: String,
    /// 仅配装页的同英雄实例选择使用，底库和持久化数据不携带此字段。
    #[serde(skip)]
    pub(crate) instance: Option<String>,
    pub name: String,
    pub english: String,
    pub role: String,
    pub element: String,
    #[serde(default)]
    pub zodiac: String,
    #[serde(default)]
    pub imprints: imprint::Imprints,
    #[serde(deserialize_with = "read_base")]
    pub base: Stats,
    #[serde(deserialize_with = "read_stats")]
    pub passive: Stats,
    pub scaling: String,
    pub skills: usize,
    #[serde(default)]
    pub mechanics: Vec<Value>,
    pub crit: bool,
    /// 推荐表定位（assets/hero-recommendations.json.gz 生成，见
    /// scripts/summarize_hero_recommendations.py）；缺失时按默认规则推导。
    #[serde(default)]
    pub positioning: Option<Style>,
    #[serde(default)]
    pub crit_need: bool,
    /// 主力技能成功命中时必暴。只影响智能配装偏好，不改变实际面板。
    #[serde(default)]
    pub crit_damage_only: bool,
    #[serde(default)]
    pub gear_sets: Vec<String>,
    #[serde(skip)]
    pub avoid_sets: Vec<String>,
    #[serde(skip)]
    pub(crate) growth: Stats,
    /// 官方字段仅为职业、属性。这里单独记录配装建议所用的公开样本。
    #[serde(default)]
    pub evidence: String,
    /// 未正式上线的前瞻角色标记（来自 `assets/hero-beta.json`），正式库包含同名或同 ID 角色时自动退位。
    #[serde(default)]
    pub beta: bool,
}

#[derive(Deserialize)]
pub(crate) struct BetaHero {
    pub id: String,
    #[serde(default)]
    pub family: String,
    pub name: String,
    pub english: String,
    pub stars: u8,
    pub role: String,
    pub element: String,
    pub zodiac: String,
    #[serde(default)]
    pub imprints: Value,
    pub base: Stats,
    #[serde(default)]
    pub passive: Stats,
    pub scaling: String,
    pub crit: bool,
    pub positioning: Option<Style>,
    #[serde(default)]
    pub crit_need: bool,
    #[serde(default)]
    pub crit_damage_only: bool,
    #[serde(default)]
    pub gear_sets: Vec<String>,
    #[serde(default)]
    pub avoid_sets: Vec<String>,
    #[serde(default)]
    pub growth: Stats,
    #[serde(default)]
    pub evidence: String,
    #[serde(default)]
    pub builds: Vec<RankedBuild>,
    pub skills: [skills::Skill; 3],
}

pub(crate) fn beta_entries() -> &'static [BetaHero] {
    static ENTRIES: OnceLock<Vec<BetaHero>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../assets/hero-beta.json"))
            .expect("embedded beta heroes")
    })
}

pub(crate) fn beta_stars(id: &str) -> Option<u8> {
    beta_entries()
        .iter()
        .find(|entry| entry.id == id)
        .map(|entry| entry.stars)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Catalog {
    pub date: String,
    pub heroes: BTreeMap<String, Hero>,
    pub checked: u64,
    pub digest: String,
}

pub(super) fn inflate(data: &[u8]) -> Result<Value, String> {
    let mut bytes = Vec::new();
    GzDecoder::new(data)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "英雄库压缩格式异常")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("英雄库超出大小限制".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "英雄数据格式异常".into())
}

fn read_base<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Stats, D::Error> {
    stat_array(Vec::deserialize(input)?, BASE_DUAL).map_err(serde::de::Error::custom)
}

pub(super) fn numbers(data: &Value, names: [&str; 9], optional: bool) -> Result<Stats, String> {
    let mut values = [0.0; 9];
    for (index, name) in names.iter().enumerate() {
        if index == 8 && !optional && data.get(name).is_none() {
            values[index] = BASE_DUAL;
            continue;
        }
        if optional && data.get(name).is_none() {
            continue;
        }
        let value = data[name]
            .as_f64()
            .ok_or_else(|| format!("缺少属性 {name}"))?;
        values[index] = if index >= 4 || optional {
            (value * 10000.).round() / 100.
        } else {
            value
        };
    }
    Ok(values)
}

fn passive_stats(data: &Value) -> Result<Stats, String> {
    numbers(
        data,
        [
            "att_rate",
            "max_hp_rate",
            "def_rate",
            "speed_rate",
            "cri",
            "cri_dmg",
            "acc",
            "res",
            "coop",
        ],
        true,
    )
}

impl Hero {
    pub fn sign(&self) -> &'static str {
        match self.zodiac.as_str() {
            "ram" => "白羊座",
            "bull" => "金牛座",
            "twins" => "双子座",
            "crab" => "巨蟹座",
            "lion" => "狮子座",
            "maiden" => "处女座",
            "scales" => "天秤座",
            "scorpion" => "天蝎座",
            "archer" => "射手座",
            "goat" => "摩羯座",
            "waterbearer" => "水瓶座",
            "fish" => "双鱼座",
            _ => "",
        }
    }

    fn valid(&self) -> bool {
        !self.name.is_empty()
            && self.name.len() < 160
            && self.english.len() < 160
            && !self.id.is_empty()
            && self.id.len() < 32
            && self.id.chars().all(|ch| ch.is_ascii_alphanumeric())
            && ROLES.contains(&self.role.as_str())
            && !self.element.is_empty()
            && self
                .base
                .iter()
                .zip([5000., 30000., 3000., 300., 100., 400., 300., 300., DUAL_CAP])
                .enumerate()
                .all(|(index, (value, cap))| {
                    *value <= cap && *value >= if index < 4 || index == 5 { 1. } else { 0. }
                })
            && self.passive.iter().all(|value| value.abs() <= 300.)
    }

    /// 是否需要暴击装备：推荐表有定位时以表为准，否则按默认方向推导。
    pub fn crit_needed(&self) -> bool {
        if self.positioning.is_some() {
            return self.crit_need;
        }
        self.crit
            && matches!(
                self.recommended(),
                Style::Damage | Style::Fast | Style::Bruiser | Style::Defense
            )
    }

    pub fn recommended(&self) -> Style {
        if let Some(style) = self.positioning {
            return style;
        }
        // 尚无穿戴统计的新英雄按职业和技能保守推断。
        match self.role.as_str() {
            "manauser" => return Style::Support,
            "knight" => return Style::Tank,
            _ => {}
        }
        // 机制：技能不能暴击的英雄绝不给暴击方向（法师/射手走控制，
        // 生命成长走承伤，其余走攻击/命中/速度）。
        if !self.crit {
            return match (self.role.as_str(), self.scaling.as_str()) {
                ("mage" | "ranger", _) => Style::Control,
                (_, "生命") => Style::Tank,
                _ => Style::Attack,
            };
        }
        // 能暴击：按主要成长属性选输出方向；法师/射手基础命中达标者走控制。
        match self.scaling.as_str() {
            "防御" => Style::Defense,
            "生命" => Style::Bruiser,
            "速度" => Style::Fast,
            _ if matches!(self.role.as_str(), "mage" | "ranger") && self.base[6] >= 18. => {
                Style::Control
            }
            _ if self.role == "assassin" => Style::Fast,
            _ => Style::Damage,
        }
    }
}

fn primary(bytes: &[u8], date: &str) -> Result<Catalog, String> {
    let data = inflate(bytes)?;
    let mut heroes = BTreeMap::new();
    for (id, info) in data["characters"].as_object().ok_or("英雄清单为空")? {
        if EXCLUDED_IDS.contains(&id.as_str()) {
            continue;
        }
        let panel = &data["panelPlanningHeroes"][id];
        let skills = data["heroSkills"][id]["skills"]
            .as_array()
            .filter(|entries| !entries.is_empty())
            .ok_or_else(|| format!("缺少技能 {id}"))?;
        let mut scale = [0.0_f64; 3];
        let mut crit = false;
        let mut damage = false;
        for variants in skills
            .iter()
            .filter_map(|entry| entry["variants"].as_array())
        {
            let mut present = [false; 3];
            for variant in variants {
                let hit = &variant["damage"];
                if !hit.is_object() {
                    continue;
                }
                damage = true;
                crit |= hit["canCrit"].as_bool().unwrap_or(true);
                for (index, key) in ["max_hp", "def", "speed"].iter().enumerate() {
                    if ["bonusAtt", "damageIncrease"]
                        .iter()
                        .any(|section| hit[section][key].as_f64().unwrap_or_default() > 0.)
                    {
                        present[index] = true;
                    }
                }
            }
            for (weight, active) in scale.iter_mut().zip(present) {
                if active {
                    *weight += 1.;
                }
            }
        }
        let scaling = scale
            .iter()
            .enumerate()
            .filter(|(_, value)| **value > 0.)
            .max_by(|left, right| left.1.total_cmp(right.1))
            .map(|(index, _)| ["生命", "防御", "速度"][index])
            .unwrap_or("职业");
        let passive = passive_stats(&panel["permanentPassive"])?;
        let hero = Hero {
            id: id.clone(),
            instance: None,
            name: info["name"].as_str().unwrap_or_default().into(),
            english: info["names"]["eng"].as_str().unwrap_or_default().into(),
            role: info["role"].as_str().unwrap_or_default().into(),
            element: info["attribute"].as_str().unwrap_or_default().into(),
            imprints: imprint::Imprints::read(info),
            zodiac: data["characterStats"][id]["zodiac"]
                .as_str()
                .unwrap_or_default()
                .into(),
            base: numbers(
                &panel["base"],
                [
                    "att", "max_hp", "def", "speed", "cri", "cri_dmg", "acc", "res", "coop",
                ],
                false,
            )?,
            passive,
            skills: skills.len(),
            mechanics: skills.iter().map(|skill| {
                let variants: Vec<_> = skill["variants"].as_array().into_iter().flatten().map(|variant|
                    json!({"damage":variant["damage"],"conditions":variant["conditions"],"tags":variant["tags"],"status":variant["status"]})
                ).collect();
                json!({"slot":skill["slot"],"id":skill["id"],"variants":variants})
            }).collect(),
            scaling: scaling.into(),
            crit: crit || !damage,
            positioning: None,
            crit_need: false,
            crit_damage_only: false,
            gear_sets: Vec::new(),
            avoid_sets: Vec::new(),
            growth: [0.; 9],
            evidence: String::new(),
            beta: false,
        };
        if !hero.valid() || info["code"] != *id || !panel["permanentPassive"].is_object() {
            return Err(format!("英雄记录异常 {id}"));
        }
        heroes.insert(id.clone(), hero);
    }
    Ok(Catalog {
        date: date.into(),
        heroes,
        checked: 0,
        digest: format!("{:x}", Sha256::digest(bytes)),
    })
}

impl Catalog {
    fn localize(&mut self) {
        for (id, chinese) in [
            ("c1137", "卡莉娜"),
            ("c1138", "吉赛尔"),
            ("c1139", "温特"),
            ("c1140", "宁宁"),
            ("c3084", "奇奇拉特二型"),
        ] {
            if let Some(hero) = self.heroes.get_mut(id) {
                hero.name = chinese.to_owned();
            }
        }
    }

    fn supplement(&mut self, data: &Value) -> Result<(), String> {
        let records = data
            .as_object()
            .filter(|entries| entries.len() >= 396)
            .ok_or("补充库不完整")?;
        for (english, info) in records {
            let id = info["code"].as_str().ok_or("补充库缺少 ID")?;
            if EXCLUDED_IDS.contains(&id) {
                continue;
            }
            if self.heroes.get(id).is_some_and(|hero| hero.skills > 0) {
                continue;
            }
            let status = &info["calculatedStatus"]["lv60SixStarFullyAwakened"];
            let mut passive = [0.; 9];
            for (index, field) in [
                "bonusMaxAtkPercent",
                "bonusMaxHpPercent",
                "bonusMaxDefPercent",
            ]
            .iter()
            .enumerate()
            {
                passive[index] = status[field].as_f64().unwrap_or_default();
            }
            let hero = Hero {
                id: id.into(),
                instance: None,
                name: english.clone(),
                english: english.clone(),
                role: info["role"].as_str().unwrap_or_default().into(),
                element: info["attribute"].as_str().unwrap_or_default().into(),
                zodiac: info["zodiac"].as_str().unwrap_or_default().into(),
                imprints: imprint::Imprints::read(info),
                base: numbers(
                    status,
                    ["atk", "hp", "def", "spd", "chc", "chd", "eff", "efr", "dac"],
                    false,
                )?,
                passive,
                scaling: "职业".into(),
                skills: 0,
                mechanics: Vec::new(),
                crit: true,
                positioning: None,
                crit_need: false,
                crit_damage_only: false,
                gear_sets: Vec::new(),
                avoid_sets: Vec::new(),
                growth: [0.; 9],
                evidence: String::new(),
                beta: false,
            };
            if !hero.valid() {
                return Err(format!("补录数据异常 {id}"));
            }
            self.heroes.insert(id.into(), hero);
        }
        Ok(())
    }

    fn covers(&self, old: &Self) -> bool {
        self.date >= old.date
            && EXCLUDED_IDS.iter().all(|id| !self.heroes.contains_key(*id))
            && self
                .heroes
                .iter()
                .all(|(id, hero)| id == &hero.id && hero.valid())
            && old.heroes.iter().all(|(id, prior)| {
                prior.beta
                    || self
                        .heroes
                        .get(id)
                        .is_some_and(|hero| prior.skills == 0 || hero.skills > 0)
            })
    }

    fn apply_beta(&mut self) {
        self.heroes.retain(|_, hero| !hero.beta);
        for entry in beta_entries() {
            if self.heroes.contains_key(&entry.id)
                || self
                    .heroes
                    .values()
                    .any(|hero| !hero.beta && hero.name == entry.name)
            {
                continue;
            }
            let hero = Hero {
                id: entry.id.clone(),
                instance: None,
                name: entry.name.clone(),
                english: entry.english.clone(),
                role: entry.role.clone(),
                element: entry.element.clone(),
                zodiac: entry.zodiac.clone(),
                imprints: imprint::Imprints::read(&entry.imprints),
                base: entry.base,
                passive: entry.passive,
                scaling: entry.scaling.clone(),
                skills: entry.skills.len(),
                mechanics: Vec::new(),
                crit: entry.crit,
                positioning: entry.positioning,
                crit_need: entry.crit && entry.crit_need,
                crit_damage_only: entry.crit && entry.crit_need && entry.crit_damage_only,
                gear_sets: entry.gear_sets.clone(),
                avoid_sets: entry.avoid_sets.clone(),
                growth: entry.growth,
                evidence: entry.evidence.clone(),
                beta: true,
            };
            if hero.valid() {
                self.heroes.insert(entry.id.clone(), hero);
            }
        }
    }

    /// STOVE 角色表和配装建议按 ID 关联；没有的新英雄仍用资料库与技能回退。
    fn apply_recommendations(&mut self) {
        #[derive(Deserialize)]
        struct Recommendation {
            role: String,
            element: String,
            style: Style,
            crit_need: bool,
            crit_damage_only: bool,
            sets: Vec<String>,
            avoid: Vec<String>,
            growth: Stats,
            evidence: String,
        }
        static TABLE: OnceLock<BTreeMap<String, Recommendation>> = OnceLock::new();
        let table = TABLE.get_or_init(|| {
            serde_json::from_reader(GzDecoder::new(
                &include_bytes!("../../../../assets/hero-recommendations.json.gz")[..],
            ))
            .expect("embedded hero recommendations")
        });
        for hero in self.heroes.values_mut() {
            if let Some(rec) = table.get(&hero.id) {
                if self.date.as_str() > UPDATED
                    && (hero.role != rec.role || hero.element != rec.element)
                {
                    // 新资料已变更职业或属性时，旧的定位与统计也不能继续套用。
                    hero.positioning = None;
                    hero.crit_need = false;
                    hero.crit_damage_only = false;
                    hero.gear_sets.clear();
                    hero.avoid_sets.clear();
                    hero.growth = [0.; 9];
                    hero.evidence.clear();
                    continue;
                }
                hero.role.clone_from(&rec.role);
                hero.element.clone_from(&rec.element);
                hero.positioning = Some(rec.style);
                hero.crit_need = hero.crit && rec.crit_need;
                hero.crit_damage_only = hero.crit_need && rec.crit_damage_only;
                hero.gear_sets.clone_from(&rec.sets);
                hero.avoid_sets.clone_from(&rec.avoid);
                hero.growth = rec.growth;
                hero.evidence.clone_from(&rec.evidence);
            }
        }
    }

    /// 英雄图鉴与配装库默认排序键：家族最高星级降序 → 同源家族并列 → 个体星级降序 → 英雄 ID。
    pub fn hero_sort_key<'a>(
        &self,
        hero_id: &'a str,
    ) -> (
        std::cmp::Reverse<u8>,
        &'a str,
        std::cmp::Reverse<u8>,
        &'a str,
    ) {
        static FAMILIES: OnceLock<(BTreeMap<String, String>, BTreeMap<String, u8>)> =
            OnceLock::new();
        let (groups, family_stars) = FAMILIES.get_or_init(|| {
            let mut groups = BTreeMap::new();
            let mut stars = BTreeMap::new();
            if let Ok(data) = inflate(include_bytes!("../../../../assets/heroes.json.gz"))
                && let Some(entries) = data["characters"].as_object()
            {
                for (id, info) in entries {
                    let group = match id.as_str() {
                        // 上游 variationGroup 未归组的同源角色（已核对立绘与编号）：
                        // 起源拉斯 → 拉斯；魔神的暗影 / 天秤之主 → 玫勒赛德丝；
                        // 小小赛娜 → 赛娜；转学生艾庭 → 艾庭。
                        "c2001" => "c1001",
                        "c5004" | "c6005" => "c1005",
                        "c1162" => "c1106",
                        "c2165" => "c3143",
                        _ => info["variationGroup"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(id),
                    }
                    .to_owned();
                    let grade = info["grade"].as_u64().unwrap_or(0) as u8;
                    stars
                        .entry(group.clone())
                        .and_modify(|cur: &mut u8| *cur = (*cur).max(grade))
                        .or_insert(grade);
                    groups.insert(id.clone(), group);
                }
            }
            for entry in beta_entries() {
                let group = if entry.family.is_empty() {
                    entry.id.clone()
                } else {
                    entry.family.clone()
                };
                stars
                    .entry(group.clone())
                    .and_modify(|cur: &mut u8| *cur = (*cur).max(entry.stars))
                    .or_insert(entry.stars);
                groups.insert(entry.id.clone(), group);
            }
            (groups, stars)
        });
        let group = groups.get(hero_id).map_or(hero_id, String::as_str);
        let hero_stars = self.heroes.get(hero_id).map_or(0, battle::stars);
        let max_stars = family_stars
            .get(group)
            .copied()
            .unwrap_or(hero_stars)
            .max(hero_stars);
        (
            std::cmp::Reverse(max_stars),
            group,
            std::cmp::Reverse(hero_stars),
            hero_id,
        )
    }

    pub fn embedded() -> Result<Self, String> {
        // 只复用随程序发布的图鉴，load 仍会核对本地更新。调用方可独立修改各自的副本。
        static EMBEDDED: OnceLock<Result<Catalog, String>> = OnceLock::new();
        EMBEDDED.get_or_init(Self::decode_embedded).clone()
    }

    fn decode_embedded() -> Result<Self, String> {
        let mut catalog = primary(include_bytes!("../../../../assets/heroes.json.gz"), UPDATED)?;
        catalog.supplement(&inflate(include_bytes!(
            "../../../../assets/hero-supplement.json.gz"
        ))?)?;
        catalog.apply_recommendations();
        catalog.localize();
        for hero in catalog.heroes.values_mut() {
            specialty::apply_base_bonuses(hero);
        }
        catalog.apply_beta();
        Ok(catalog)
    }

    pub fn load() -> Result<Self, String> {
        let embedded = Self::embedded()?;
        let cached = fs::read(cache())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok());
        let Some(mut active) = cached
            .map(|mut catalog| {
                catalog.remove_excluded();
                catalog
            })
            .filter(|catalog| catalog.covers(&embedded) && catalog.checked <= now())
        else {
            return Ok(embedded);
        };
        for (id, hero) in &mut active.heroes {
            if let Some(original) = embedded.heroes.get(id) {
                if hero.sign().is_empty() {
                    hero.zodiac.clone_from(&original.zodiac);
                }
                hero.imprints.fill_missing(&original.imprints);
                specialty::apply_base_bonuses(hero);
                if hero.mechanics.is_empty() && hero.skills == original.skills {
                    hero.mechanics.clone_from(&original.mechanics);
                }
            }
        }
        active.apply_recommendations();
        active.localize();
        active.apply_beta();
        Ok(active)
    }

    pub fn due(&self) -> bool {
        due_at(self.checked, now())
    }
    pub fn remaining(checked: u64) -> u64 {
        checked.saturating_add(WEEK).saturating_sub(now())
    }
    pub fn mark_attempt(&mut self) {
        self.checked = now();
    }
    pub fn complete(&self) -> usize {
        self.heroes.values().filter(|hero| hero.skills > 0).count()
    }

    fn remove_excluded(&mut self) {
        self.heroes
            .retain(|id, _| !EXCLUDED_IDS.contains(&id.as_str()));
    }

    pub fn update(&self, apk: Option<&Path>) -> Result<(Self, String), String> {
        let mut next = self.clone();
        next.remove_excluded();
        let attempted = if apk.is_none() { now() } else { self.checked };
        if apk.is_none() {
            next.checked = attempted;
            save_json(&cache(), &next)?;
        }
        let mut issues = Vec::new();
        match refresh_primary(self, apk) {
            Ok(Some(mut catalog)) => {
                for (id, hero) in &self.heroes {
                    if hero.skills == 0 && !EXCLUDED_IDS.contains(&id.as_str()) {
                        catalog
                            .heroes
                            .entry(id.clone())
                            .or_insert_with(|| hero.clone());
                    }
                }
                if !catalog.covers(self) {
                    return Err("主库缺少旧英雄或技能，已保留原库".into());
                }
                next = catalog;
            }
            Ok(None) => (),
            Err(error) if apk.is_some() => return Err(error),
            Err(error) => issues.push(format!("主库：{error}")),
        }
        if apk.is_none() {
            let mut merged = next.clone();
            match fetch(SECONDARY)
                .and_then(|bytes| {
                    serde_json::from_slice(&bytes).map_err(|_| "格式异常".to_string())
                })
                .and_then(|data| merged.supplement(&data))
            {
                Ok(()) => next = merged,
                Err(error) => issues.push(format!("补充库：{error}")),
            }
        }
        if issues.len() == 2 {
            return Err(issues.join(" · "));
        }
        next.apply_recommendations();
        next.localize();
        for hero in next.heroes.values_mut() {
            specialty::apply_base_bonuses(hero);
        }
        next.apply_beta();
        next.checked = attempted;
        let message = if !issues.is_empty() {
            issues.join(" · ")
        } else if apk.is_some() {
            "离线库已校验".into()
        } else {
            format!(
                "双源已检查 · 新增 {}",
                next.heroes.len().saturating_sub(self.heroes.len())
            )
        };
        save_json(&cache(), &next)?;
        Ok((next, message))
    }
}

fn cache() -> PathBuf {
    crate::app::default_profile_path().with_file_name("heroes-v1.json")
}
fn due_at(last: u64, current: u64) -> bool {
    last == 0 || current.saturating_sub(last) >= WEEK
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    const MAX_FETCH_BYTES: u64 = 4_194_304;
    let mut route = super::cloud::Route::Direct;
    let mut skip_revoke = false;
    loop {
        let mut command = if skip_revoke {
            super::capture::curl_command_no_revoke()?
        } else {
            super::capture::curl_command()?
        };
        route.configure(&mut command);
        let mut child = match command
            .args([
                "-fsS",
                "--proto",
                "=https",
                "--connect-timeout",
                "6",
                "--max-time",
                "18",
                "--max-filesize",
                "4194304",
                "--",
                url,
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => {
                #[cfg(windows)]
                {
                    return super::cloud::winhttp::fetch_get(
                        url,
                        MAX_FETCH_BYTES,
                        18,
                        "E7-Loom/0.2",
                        false,
                        "图鉴数据源",
                    );
                }
                #[cfg(not(windows))]
                return Err("系统 curl 不可用，请检查系统环境".into());
            }
        };
        let mut bytes = Vec::new();
        if let Some(out) = child.stdout.take() {
            out.take(MAX_FETCH_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| "读取图鉴网络响应失败，请稍后重试")?;
        }
        let status = child.wait().map_err(|_| "图鉴请求异常中断，请稍后重试")?;
        if !status.success() {
            let code = status.code();
            #[cfg(windows)]
            if matches!(code, Some(2 | 4 | 43 | 48)) {
                return super::cloud::winhttp::fetch_get(
                    url,
                    MAX_FETCH_BYTES,
                    18,
                    "E7-Loom/0.2",
                    false,
                    "图鉴数据源",
                );
            }
            if !skip_revoke
                && matches!(code, Some(35 | 43 | 48))
                && super::capture::can_retry_without_revoke()
            {
                skip_revoke = true;
                continue;
            }
            if matches!(route, super::cloud::Route::Direct)
                && matches!(code, Some(6 | 7 | 28 | 35 | 56 | 60 | 77))
                && let Some(proxy) = super::cloud::proxy_for_url(url)
            {
                route = proxy;
                skip_revoke = false;
                continue;
            }
            #[cfg(windows)]
            if matches!(code, Some(35 | 60 | 77)) {
                return super::cloud::winhttp::fetch_get(
                    url,
                    MAX_FETCH_BYTES,
                    18,
                    "E7-Loom/0.2",
                    false,
                    "图鉴数据源",
                );
            }
            if !skip_revoke && code == Some(28) && super::capture::can_retry_without_revoke() {
                skip_revoke = true;
                continue;
            }
            return Err(super::cloud::describe_curl_error(
                code,
                &route,
                bytes.is_empty(),
                "图鉴数据源",
            ));
        }
        if bytes.len() as u64 > MAX_FETCH_BYTES {
            return Err("数据体积超过 4 MiB 上限".into());
        }
        return Ok(bytes);
    }
}

fn refresh_primary(old: &Catalog, apk: Option<&Path>) -> Result<Option<Catalog>, String> {
    let Some((date, bytes)) = metadata(&old.date, &old.digest, apk)? else {
        return Ok(None);
    };
    primary(&bytes, &date).map(Some)
}

pub(super) fn metadata(
    current_date: &str,
    digest: &str,
    apk: Option<&Path>,
) -> Result<Option<(String, Vec<u8>)>, String> {
    let mut archive = apk
        .map(|path| {
            fs::File::open(path)
                .map_err(|_| "无法打开 APK")
                .and_then(|file| zip::ZipArchive::new(file).map_err(|_| "APK 格式异常"))
        })
        .transpose()?;
    let mut read = |name: &str, url: &str| -> Result<Vec<u8>, String> {
        let Some(archive) = archive.as_mut() else {
            return fetch(url);
        };
        let mut bytes = Vec::new();
        archive
            .by_name(&format!("assets/hero-library/{name}"))
            .map_err(|_| "APK 缺少英雄库")?
            .take(4_194_305)
            .read_to_end(&mut bytes)
            .map_err(|_| "APK 数据异常")?;
        if bytes.len() > 4_194_304 {
            return Err("APK 内英雄库体积超出上限".into());
        }
        Ok(bytes)
    };
    let manifest: Value =
        serde_json::from_slice(&read("manifest.json", &format!("{SOURCE}/manifest"))?)
            .map_err(|_| "清单异常")?;
    let date = manifest["generatedAt"]
        .as_str()
        .and_then(|value| value.get(..10))
        .ok_or("缺少数据日期")?;
    let hash = manifest["metadata"]["sha256"]
        .as_str()
        .ok_or("缺少校验值")?;
    if manifest["schemaVersion"] != 1
        || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        || hash.len() != 64
        || !date.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 4 | 7) {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
    {
        return Err("未知数据版本".into());
    }
    if date < current_date {
        return Err(format!("{date} 早于本地库，未降级"));
    }
    if hash == digest {
        return Ok(None);
    }
    let bytes = read(
        &format!("objects/{hash}.bin"),
        &format!("{SOURCE}/files/{hash}.json.gz"),
    )?;
    if format!("{:x}", Sha256::digest(&bytes)) != hash
        || manifest["metadata"]["size"] != bytes.len()
    {
        return Err("英雄库校验失败".into());
    }
    Ok(Some((date.to_owned(), bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommended_follows_role_and_crit_mechanics() {
        let catalog = Catalog::embedded().unwrap();
        let template = &catalog.heroes["c1001"];
        let hero = |role: &str, scaling: &str, crit: bool, acc: f64| {
            let mut hero = template.clone();
            // 只测默认推导规则，清掉推荐表定位。
            hero.positioning = None;
            hero.crit_need = false;
            hero.gear_sets.clear();
            hero.role = role.into();
            hero.scaling = scaling.into();
            hero.crit = crit;
            hero.base[6] = acc;
            hero
        };
        // 定位：骑士恒承伤（防御成长的骑士不进暴击向防御输出），精灵师恒辅助。
        assert_eq!(hero("knight", "防御", true, 0.).recommended(), Style::Tank);
        assert_eq!(hero("knight", "速度", true, 0.).recommended(), Style::Tank);
        assert_eq!(
            hero("manauser", "生命", true, 0.).recommended(),
            Style::Support
        );
        // 深渊玉藻前（c2016，骑士+防御成长）：推荐表按其防御斗士机制给出
        // 防御输出；清掉推荐表时默认规则回退承伤。
        let yufine = &catalog.heroes["c2016"];
        assert_eq!(yufine.role, "knight");
        assert_eq!(yufine.scaling, "防御");
        assert_eq!(yufine.recommended(), Style::Defense);
        assert!(yufine.crit_needed());
        let mut yufine_fallback = yufine.clone();
        yufine_fallback.positioning = None;
        assert_eq!(yufine_fallback.recommended(), Style::Tank);
        // 不能暴击：绝不给暴击向（暴击输出/高速输出/生命斗士/防御输出）。
        assert_eq!(
            hero("mage", "防御", false, 0.).recommended(),
            Style::Control
        );
        assert_eq!(
            hero("ranger", "生命", false, 0.).recommended(),
            Style::Control
        );
        assert_eq!(
            hero("warrior", "生命", false, 0.).recommended(),
            Style::Tank
        );
        assert_eq!(
            hero("warrior", "职业", false, 0.).recommended(),
            Style::Attack
        );
        assert_eq!(
            hero("assassin", "职业", false, 0.).recommended(),
            Style::Attack
        );
        // 能暴击：按成长选输出方向。
        assert_eq!(
            hero("warrior", "防御", true, 0.).recommended(),
            Style::Defense
        );
        assert_eq!(
            hero("warrior", "生命", true, 0.).recommended(),
            Style::Bruiser
        );
        assert_eq!(hero("ranger", "速度", true, 0.).recommended(), Style::Fast);
        assert_eq!(
            hero("assassin", "职业", true, 0.).recommended(),
            Style::Fast
        );
        assert_eq!(hero("mage", "职业", true, 0.).recommended(), Style::Damage);
        assert_eq!(
            hero("mage", "职业", true, 18.).recommended(),
            Style::Control
        );
    }

    #[test]
    fn official_labels_and_reference_panels_match_embedded_heroes() {
        let catalog = Catalog::embedded().unwrap();
        let source: Value =
            serde_json::from_str(include_str!("../../../../assets/hero-sources.json")).unwrap();
        let heroes = source["heroes"].as_object().unwrap();
        let official_count = catalog.heroes.values().filter(|hero| !hero.beta).count();
        assert_eq!(heroes.len(), official_count);
        for (id, row) in heroes {
            let hero = &catalog.heroes[id];
            assert_eq!(row["role"], hero.role, "{id}");
            assert_eq!(row["element"], hero.element, "{id}");
            assert!(
                hero.positioning.is_some() && !hero.evidence.is_empty(),
                "{id}"
            );
            assert_eq!(
                hero.evidence.contains("社区面板"),
                source["community"][id].is_object(),
                "{id}"
            );
            assert_eq!(
                hero.evidence.contains("穿戴"),
                !row["sets"].as_object().unwrap().is_empty(),
                "{id}"
            );
            assert!(
                hero.gear_sets
                    .iter()
                    .all(|key| SETS.iter().any(|set| set.0 == key)),
                "{id}"
            );
        }
        let reference =
            inflate(include_bytes!("../../../../assets/hero-supplement.json.gz")).unwrap();
        let mut matched = std::collections::BTreeSet::new();
        for item in reference.as_object().unwrap().values() {
            let id = item["code"].as_str().unwrap();
            let Some(hero) = catalog.heroes.get(id) else {
                continue;
            };
            let status = &item["calculatedStatus"]["lv60SixStarFullyAwakened"];
            let panel = Goal::default().preview_stats(hero, None, None).unwrap();
            // Fribbels 的攻血防保留白值，倍率单列，百分比属性已包含常驻加成。
            let bonuses = [
                "bonusMaxAtkPercent",
                "bonusMaxHpPercent",
                "bonusMaxDefPercent",
            ];
            for (i, field) in ["atk", "hp", "def", "spd", "chc", "chd", "eff", "efr", "dac"]
                .iter()
                .enumerate()
            {
                let mut expected = status[field].as_f64().unwrap();
                if i < 3 {
                    assert_eq!(hero.base[i], expected, "{id} {field}");
                    let extra = status[bonuses[i]].as_f64().unwrap_or_default();
                    assert_eq!(hero.passive[i], extra, "{id} {field}");
                    expected = (expected * (1. + extra / 100.) + 1e-7).floor();
                } else if i >= 4 {
                    expected *= 100.;
                    if i == 8 {
                        expected = (expected + specialty::info(id).map_or(0., |sc| sc.coop_bonus))
                            .min(DUAL_CAP);
                    }
                }
                assert!(
                    (panel[i] - expected).abs() < 1e-6,
                    "{id} {field}: {} / {expected}",
                    panel[i]
                );
            }
            assert!(matched.insert(id));
        }
        let missing: Vec<_> = catalog
            .heroes
            .values()
            .filter(|hero| !hero.beta && !matched.contains(hero.id.as_str()))
            .map(|hero| hero.id.as_str())
            .collect();
        // c1005 与刚实装的 c5019 尚未收录于上游 Fribbels hero-supplement.json.gz。
        assert_eq!(missing, ["c1005", "c5019"]);
    }

    #[test]
    fn recommendation_table_matches_hero_mechanics() {
        let catalog = Catalog::embedded().unwrap();
        // 拉斯（c1001，守护骑士）：承伤、不需要暴击，推荐速度/生命/免疫套，
        // 不含暴击套装。
        let ras = &catalog.heroes["c1001"];
        assert_eq!(ras.positioning, Some(Style::Tank));
        assert!(!ras.crit_needed());
        assert!(ras.gear_sets.iter().any(|set| set == "SpeedSet"));
        assert!(ras.gear_sets.iter().any(|set| set == "HealthSet"));
        assert!(!ras.gear_sets.iter().any(|set| set == "CriticalSet"));
        // 深渊优芬妮（c2016）：防御斗士输出，需要暴击，含吸血/暴击套。
        let yufine = &catalog.heroes["c2016"];
        assert_eq!(yufine.positioning, Some(Style::Defense));
        assert!(yufine.crit_needed());
        assert!(yufine.gear_sets.iter().any(|set| set == "LifestealSet"));
        assert!(yufine.gear_sets.iter().any(|set| set == "CriticalSet"));
        // 盗贼薇薇大人（c1007）：高速暴击；多米尼尔（c1037）：控制不暴击；
        // 泽拉托（c1010）：暴击输出。
        assert_eq!(catalog.heroes["c1007"].positioning, Some(Style::Fast));
        assert!(catalog.heroes["c1007"].crit_needed());
        assert_eq!(catalog.heroes["c1037"].positioning, Some(Style::Control));
        assert!(!catalog.heroes["c1037"].crit_needed());
        assert_eq!(catalog.heroes["c1010"].positioning, Some(Style::Damage));
        for (code, style) in [
            ("c1106", Style::BulkyAttack),
            ("c1117", Style::Counter),
            ("c1125", Style::Opener),
            ("c1118", Style::Fast),
            ("c2079", Style::Defense),
            ("c1129", Style::Drain),
            ("c1091", Style::Resist),
            ("c1132", Style::Disruptor),
        ] {
            assert_eq!(catalog.heroes[code].positioning, Some(style), "{code}");
        }
        assert!(
            !catalog.heroes["c1007"]
                .gear_sets
                .iter()
                .any(|set| set == "PenetrationSet")
        );
        assert!(catalog.heroes["c1010"].crit_needed());
        assert!(
            catalog
                .heroes
                .values()
                .all(|hero| hero.positioning.is_some() && !hero.gear_sets.is_empty())
        );
    }

    #[test]
    fn weekly_boundary_survives_restarts() {
        assert!(due_at(0, 1));
        assert!(!due_at(100, 100 + 604799));
        assert!(due_at(100, 100 + 604800));
        assert!(!due_at(100, 99));
    }

    #[test]
    fn embedded_roster_has_skills_and_rejects_regression() {
        let catalog = Catalog::embedded().unwrap();
        let beta_count = beta_entries().len();
        assert_eq!(catalog.complete(), 396 + beta_count);
        assert_eq!(catalog.heroes.len(), 396 + beta_count);
        assert!(
            EXCLUDED_IDS
                .iter()
                .all(|id| !catalog.heroes.contains_key(*id))
        );
        assert!(
            catalog
                .heroes
                .values()
                .all(|hero| !hero.name.chars().any(|ch| ch.is_ascii_alphabetic()))
        );
        assert_eq!(catalog.heroes["c1140"].english, "ae-NINGNING");
        assert!(!catalog.heroes.contains_key("beta1019"));
        let ravi = &catalog.heroes["c5019"];
        assert!(!ravi.beta);
        assert_eq!(ravi.name, "青血演舞萝菲");
        assert_eq!(ravi.english, "Azure Blood Ravi");
        assert_eq!(ravi.role, "assassin");
        assert_eq!(ravi.element, "ice");
        assert_eq!(ravi.zodiac, "scorpion");
        assert_eq!(ravi.base, [1228., 6266., 473., 113., 23., 150., 0., 0., 3.]);
        assert_eq!(battle::stars(ravi), 5);
        assert_eq!(catalog.hero_sort_key("c5019").1, "c1019");
        let team_sss = ravi
            .imprints
            .get(ImprintChoice {
                team: true,
                grade: 7,
            })
            .unwrap();
        assert_eq!(team_sss.description(), "攻击 +12%");
        assert_eq!(team_sss.slots, 1234);
        let self_sss = ravi
            .imprints
            .get(ImprintChoice {
                team: false,
                grade: 7,
            })
            .unwrap();
        assert_eq!(self_sss.description(), "生命 +21%");
        let mut legacy = catalog.clone();
        let mut removed = legacy.heroes["c5002"].clone();
        removed.id = "m0171".into();
        legacy.heroes.insert(removed.id.clone(), removed);
        legacy.remove_excluded();
        assert!(!legacy.heroes.contains_key("m0171"));
        assert!(catalog.covers(&legacy));
        let mut change = catalog.clone();
        change.heroes.remove("c5002");
        assert!(!change.covers(&catalog));
    }
}
