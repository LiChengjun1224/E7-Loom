use super::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

#[derive(Debug)]
pub struct Accessory {
    pub code: String,
    pub name: String,
    pub alias: String,
    pub icon: String,
    pub grade: u8,
    pub range: Option<Roll>,
    base: [f64; 3],
    role: Option<String>,
    unit: String,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Roll {
    pub attr: usize,
    pub min: u8,
    pub max: u8,
}

impl Roll {
    pub fn stat_index(self) -> usize {
        if self.attr == 11 { 8 } else { self.attr % 8 }
    }

    pub fn label(self, value: u8) -> String {
        format!("+{value}{}", if self.attr >= 4 { "%" } else { "" })
    }

    fn parse(self, value: &Value) -> Option<u8> {
        let number = value
            .as_f64()
            .or_else(|| value.as_str()?.trim().trim_end_matches('%').parse().ok())?;
        let amount = if self.attr >= 4 && number < 1. {
            number * 100.
        } else {
            number
        };
        let roll = amount.round() as u8;
        ((amount - f64::from(roll)).abs() < 1e-6 && (self.min..=self.max).contains(&roll))
            .then_some(roll)
    }
}

impl Accessory {
    pub fn role(&self) -> &str {
        self.role.as_deref().unwrap_or("unknown")
    }

    pub fn stats(&self, level: u8) -> [f64; 3] {
        self.base
            .map(|base| base * (10. + 4. * f64::from(level)) / 10.)
    }

    pub fn fits(&self, hero: &Hero) -> bool {
        (self.unit.is_empty() || self.unit == hero.id)
            && match self.role.as_deref() {
                None => !self.unit.is_empty(),
                Some("") => true,
                Some(role) => ROLES.contains(&role) && role == hero.role,
            }
    }
}

fn library() -> &'static [Accessory] {
    static LIBRARY: OnceLock<Vec<Accessory>> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        let data = catalog::inflate(include_bytes!("../../../../assets/heroes.json.gz"))
            .expect("accessories");
        let aliases: BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../../../assets/artifact-aliases.json"))
                .expect("artifact names");
        let ids = data["artifactCatalogIds"].as_array().expect("artifact ids");
        let mut entries = Vec::new();
        for (code, item) in data["equipItems"].as_object().expect("equipment") {
            let exclusive = item["type"] == "exclusive";
            if !exclusive && (item["type"] != "artifact" || !ids.iter().any(|id| id == code)) {
                continue;
            }
            let field = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
            let grade = item["artifactGrade"].as_f64().unwrap_or_default() as u8;
            let mut range = None;
            let mut base = [0.; 3];
            for group in ["mainStatGroup", "mainStatGroup2"] {
                let Some(key) = item[group].as_str() else {
                    continue;
                };
                let stat = data["equipStats"][key]
                    .as_object()
                    .and_then(|stats| stats.values().next())
                    .expect("accessory stat");
                let attr = [
                    "att",
                    "max_hp",
                    "def",
                    "speed",
                    "cri",
                    "cri_dmg",
                    "acc",
                    "res",
                    "att_rate",
                    "max_hp_rate",
                    "def_rate",
                    "coop",
                ]
                .iter()
                .position(|name| stat["stat"] == *name)
                .expect("accessory attribute");
                if exclusive {
                    let value = |name: &str| {
                        (stat[name].as_f64().expect("exclusive stat")
                            * if attr >= 4 { 100. } else { 1. })
                        .round() as u8
                    };
                    range = Some(Roll {
                        attr,
                        min: value("valMin"),
                        max: value("valMax"),
                    });
                } else {
                    // 神器先按品质折算并截断为 +0 白值，再按强化等级成长。专属不套此系数。
                    let power = data["itemGrade"][grade.to_string()]["power"]
                        .as_f64()
                        .expect("artifact grade");
                    base[attr] =
                        (stat["valMin"].as_f64().expect("artifact stat") * power + 1e-7).floor();
                }
            }
            entries.push(Accessory {
                base,
                range,
                code: code.clone(),
                name: field("name"),
                alias: aliases.get(code).cloned().unwrap_or_default(),
                icon: format!(
                    "{}/{}",
                    if exclusive { "exclusive" } else { "artifact" },
                    field("icon")
                ),
                role: item["role"].as_str().map(str::to_owned),
                unit: field("exclusive_unit"),
                grade,
            });
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.grade));
        entries
    })
}

pub fn artifacts() -> impl Iterator<Item = &'static Accessory> {
    library().iter().filter(|item| item.unit.is_empty())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Accessories {
    pub artifact: Option<String>,
    pub level: Option<u8>,
    pub exclusive_value: Option<u8>,
    pub imported: bool,
    /// 从已保存的完整方案载入时，空专属表示当时未穿戴。普通草稿留空则继承当前穿戴。
    #[serde(skip)]
    pub(crate) without_exclusive: bool,
}

impl Accessories {
    pub fn item(&self) -> Option<&'static Accessory> {
        let code = self.artifact.as_deref()?;
        artifacts().find(|item| item.code == code)
    }

    pub fn exclusive(hero: &Hero, inventory: Option<&Inventory>) -> Option<&'static Accessory> {
        Worn::for_hero(&inventory?.worn, hero)?
            .exclusive
            .filter(|item| item.fits(hero))
    }

    pub fn has_exclusive(hero: &Hero) -> bool {
        library()
            .iter()
            .any(|item| !item.unit.is_empty() && item.fits(hero))
    }

    pub fn resolve(&self, hero: &Hero, inventory: Option<&Inventory>) -> Result<Self, String> {
        let worn = inventory.and_then(|data| Worn::for_hero(&data.worn, hero));
        let saved = inventory
            .and_then(|data| data.local_accessories(hero))
            .filter(|_| !self.imported);
        let original = worn
            .and_then(|record| record.artifact)
            .filter(|item| item.fits(hero));
        let mut result = saved.cloned().unwrap_or_else(|| Self {
            artifact: original.map(|item| item.code.clone()),
            level: original.and_then(|_| worn?.level),
            exclusive_value: worn
                .filter(|record| record.exclusive.is_some_and(|item| item.fits(hero)))
                .and_then(|record| record.exclusive_value),
            imported: false,
            without_exclusive: false,
        });
        // 方案用空字符串表达明确卸下，旧穿戴档中的同一值也应还原为无神器。
        if result.artifact.as_deref() == Some("") {
            result.artifact = None;
            result.level = None;
        }
        if let Some(code) = &self.artifact {
            result.artifact = (!code.is_empty()).then(|| code.clone());
            result.level = self.level.or_else(|| result.artifact.as_ref().map(|_| 0));
        } else if self.level.is_some() {
            result.level = self.level;
        }
        if result.artifact.is_some() && result.level.is_none() {
            result.level = Some(0);
        }
        if result.artifact.is_some() && !result.item().is_some_and(|item| item.fits(hero)) {
            return Err("神器不存在或职业不符".into());
        }
        if result
            .level
            .is_some_and(|level| level > 30 || result.artifact.is_none())
        {
            return Err("请先选择神器，强化等级为 0 至 30".into());
        }
        if self.without_exclusive || self.exclusive_value.is_some() {
            result.exclusive_value = self.exclusive_value;
        }
        if let Some(value) = result.exclusive_value {
            let range = Self::exclusive(hero, inventory)
                .and_then(|item| item.range)
                .ok_or("没有匹配的专属装备")?;
            if !(range.min..=range.max).contains(&value) {
                return Err(format!("专属装备数值应为 {} 至 {}", range.min, range.max));
            }
        }
        Ok(result)
    }

    pub(super) fn apply(&self, hero: &Hero, inventory: Option<&Inventory>, values: &mut [f64; 12]) {
        if let (Some(item), Some(level)) = (self.item(), self.level) {
            for (total, flat) in values.iter_mut().zip(item.stats(level)) {
                *total += flat;
            }
        }
        if let Some(value) = self.exclusive_value
            && let Some(range) = Self::exclusive(hero, inventory).and_then(|item| item.range)
        {
            values[range.attr] += f64::from(value);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Worn {
    pub(super) skills: [Option<analysis::Skill>; 3],
    pub(super) panel: Option<Stats>,
    pub(super) export_base: analysis::ExportBase,
    pub(super) skill_rows: usize,
    pub(super) hero: String,
    pub(crate) instance: Option<String>,
    pub stored: bool,
    pub(super) equipment: [Option<String>; 6],
    pub exclusive: Option<&'static Accessory>,
    pub exclusive_index: Option<u8>,
    pub exclusive_value: Option<u8>,
    pub artifact: Option<&'static Accessory>,
    pub level: Option<u8>,
    pub(super) imprint: Option<ImprintChoice>,
    pub(super) imprint_number: Option<f64>,
}

pub(super) fn first(record: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| identifier(&record[*key]))
}

fn accessory_names() -> &'static HashMap<String, &'static Accessory> {
    static NAMES: std::sync::OnceLock<HashMap<String, &'static Accessory>> =
        std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = HashMap::new();
        for item in library() {
            for key in [&item.code, &item.name, &item.alias] {
                if !key.is_empty() {
                    names.insert(key.to_ascii_lowercase(), item);
                }
            }
        }
        names
    })
}

pub(super) fn artifact_from_record(value: &Value) -> Option<&'static Accessory> {
    let name = identifier(value)
        .or_else(|| first(value, &["equipCode", "code", "itemId", "name", "id"]))?;
    let names = accessory_names();
    names
        .get(&name)
        .or_else(|| names.get(&name.to_ascii_lowercase()))
        .copied()
        .filter(|item| item.unit.is_empty())
}

pub(super) fn wearer_id(value: &Value) -> Option<String> {
    first(
        value,
        &[
            "equippedById",
            "equippedBy",
            "equippedId",
            "unitId",
            "unit",
            "equippedByName",
        ],
    )
}

pub(super) fn unit_identity(
    hero: &Value,
    record_id: Option<&String>,
) -> Option<(String, Option<String>)> {
    let instance = first(hero, &["ingameId", "unitId", "id"]).or_else(|| record_id.cloned());
    let key = first(hero, &["code", "heroId", "characterId", "unitCode"])
        .or_else(|| identifier(&hero["data"]["code"]))
        .or_else(|| {
            instance
                .as_ref()
                .filter(|id| id.starts_with('c') && id[1..].parse::<u32>().is_ok())
                .cloned()
        })
        .or_else(|| identifier(&hero["name"]))
        .or_else(|| record_id.cloned())?;
    Some((key, instance))
}

fn artifact_records(doc: &Value) -> impl Iterator<Item = &Value> {
    let values = &doc["artifacts"];
    values
        .as_array()
        .into_iter()
        .flatten()
        .chain(values.as_object().into_iter().flat_map(|map| map.values()))
}

impl Inventory {
    pub(super) fn imported_accessories(
        doc: &Value,
        items: &[Value],
        worn: &[Worn],
    ) -> (HashSet<String>, HashSet<String>) {
        let mut codes: HashSet<_> = worn
            .iter()
            .filter_map(|record| Some(record.artifact?.code.clone()))
            .collect();
        let mut owners = HashSet::new();
        for item in artifact_records(doc).chain(items) {
            if let Some(artifact) = artifact_from_record(item) {
                codes.insert(artifact.code.clone());
                if let Some(owner) = wearer_id(item) {
                    owners.insert(owner);
                }
            }
        }
        (codes, owners)
    }

    pub(crate) fn imported_artifacts(&self) -> impl Iterator<Item = &'static Accessory> + '_ {
        artifacts().filter(|item| self.audit.imported_artifacts.contains(&item.code))
    }
}

fn item_key(value: &Value) -> Option<String> {
    identifier(value).or_else(|| first(value, &["equipCode", "code", "itemId", "id", "name"]))
}

// 游戏原始 op 与旧版导出 attributes 都把主属性和 ek_ 词条分开保存。
fn exclusive_ops(source: &Value) -> &[Value] {
    source
        .get("attributes")
        .or_else(|| source.get("op"))
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn exclusive_index(source: &Value, item: &Accessory) -> Option<u8> {
    let code = format!("ek_{}", item.code.strip_prefix("ex")?);
    let mut values = exclusive_ops(source)
        .iter()
        .filter(|op| op.get(0).and_then(Value::as_str) == Some(&code))
        .filter_map(|op| op.get(1))
        .chain(
            ["exclusiveSkillIndex", "eeSkillIndex"]
                .iter()
                .filter_map(|key| source.get(*key)),
        );
    let first = identifier(values.next()?)?.parse::<u8>().ok()?;
    ((1..=3).contains(&first)
        && values.all(|v| identifier(v).and_then(|i| i.parse().ok()) == Some(first)))
    .then_some(first)
}

impl Worn {
    pub(super) fn matches(&self, hero: &Hero) -> bool {
        hero.matches_identity(&self.hero)
            && (hero.instance.is_none() || hero.instance == self.instance)
    }

    pub(crate) fn instances<'a>(
        records: &'a [Self],
        hero: &'a Hero,
    ) -> impl Iterator<Item = &'a Self> {
        records
            .iter()
            .filter(|record| hero.matches_identity(&record.hero))
    }

    pub(super) fn owns(&self, piece: &Piece) -> bool {
        self.instance.as_deref() == Some(piece.owner.as_str())
    }

    pub fn wearer<'a>(records: &[Self], catalog: &'a Catalog, piece: &Piece) -> Option<&'a Hero> {
        if piece.owner.is_empty() || piece.owner == "归属冲突" {
            return None;
        }
        let resolve = |key: &str| {
            let key = hero_alias(key);
            if let Some(hero) = catalog.heroes.get(key) {
                return Some(hero);
            }
            // 存档里可能带着 _lm、_s01 之类的变体后缀，退回本体再找一次。
            if let Some((base, _)) = key.split_once('_')
                && let Some(hero) = catalog.heroes.get(base)
            {
                return Some(hero);
            }
            let mut found = catalog
                .heroes
                .values()
                .filter(|hero| hero.matches_export(key));
            let hero = found.next()?;
            found.next().is_none().then_some(hero)
        };
        // 同一件装备被多个记录引用时，仍按能识别的英雄显示，不再一律算作未知。
        let mut owners = records
            .iter()
            .filter(|record| record.owns(piece))
            .peekable();
        if owners.peek().is_none() {
            resolve(&piece.owner)
        } else {
            owners.find_map(|record| resolve(&record.hero))
        }
    }

    pub(super) fn resolve_owner_code(
        records: &[Self],
        instances: &HashSet<&str>,
        item: &Value,
        piece: &mut Piece,
    ) {
        // 有确切的实例标识时，不让同名英雄同时认领这件装备。
        let instance = first(
            item,
            &["equippedById", "equippedBy", "equippedId", "unitId", "unit"],
        );
        if let Some(id) = &instance
            && instances.contains(id.as_str())
        {
            piece.owner.clone_from(id);
            return;
        }
        // 同名佩戴者优先看导出的实例关联；只有名字才采用 Fribbels 默认编号。
        if piece.owner == "c0002" || hero_alias(&piece.owner) != "c0002" {
            return;
        }
        let mut candidates = records.iter().filter(|record| {
            matches!(record.hero.as_str(), "c0002" | "c1005")
                && (instance
                    .as_ref()
                    .is_some_and(|id| record.instance.as_ref() == Some(id))
                    || record.equipment[piece.slot].as_ref() == Some(&piece.id))
        });
        match (candidates.next(), candidates.next()) {
            (Some(record), None) => piece.owner.clone_from(&record.hero),
            (None, _) if instance.as_deref() == Some("c1005") => piece.owner = "c1005".into(),
            _ => {}
        }
    }

    pub(super) fn equipment_owners(records: &[Self]) -> HashMap<(usize, &str), &str> {
        let mut owners = HashMap::new();
        for record in records {
            for (slot, reference) in record.equipment.iter().enumerate() {
                if let Some(id) = reference {
                    owners
                        .entry((slot, id.as_str()))
                        .and_modify(|owner| *owner = "归属冲突")
                        .or_insert(record.instance.as_deref().unwrap_or(&record.hero));
                }
            }
        }
        owners
    }

    pub fn for_hero<'a>(records: &'a [Self], hero: &Hero) -> Option<&'a Self> {
        let mut matches = records.iter().filter(|entry| entry.matches(hero));
        let record = matches.next()?;
        matches.next().is_none().then_some(record)
    }

    pub fn has_accessory(&self) -> bool {
        self.exclusive.is_some()
            || self.artifact.is_some()
            || self.imprint.is_some()
            || self.imprint_number.is_some()
    }

    pub(super) fn read(doc: &Value, items: &[Value]) -> Vec<Self> {
        let records = doc.get("heroes").or_else(|| doc.get("units"));
        let heroes: Vec<_> = match records {
            Some(Value::Array(list)) => list.iter().map(|hero| (None, hero)).collect(),
            Some(Value::Object(map)) => map.iter().map(|(key, hero)| (Some(key), hero)).collect(),
            _ => return Vec::new(),
        };
        let mut by_id = HashMap::new();
        let mut by_owner: HashMap<String, Vec<&Value>> = HashMap::new();
        let exclusives = &doc["exclusives"];
        let extra = exclusives.as_array().into_iter().flatten().chain(
            exclusives
                .as_object()
                .into_iter()
                .flat_map(|map| map.values()),
        );
        for item in items.iter().chain(artifact_records(doc)).chain(extra) {
            if let Some(id) = first(item, &["ingameId", "id"]) {
                by_id
                    .entry(id)
                    .and_modify(|prior| *prior = None)
                    .or_insert(Some(item));
            }
            if let Some(owner) = first(
                item,
                &["equippedById", "equippedBy", "equippedId", "unitId", "unit"],
            ) {
                by_owner.entry(owner).or_default().push(item);
            }
        }
        let names = accessory_names();
        let mut records: Vec<_> = heroes
            .into_iter()
            .filter_map(|(record_id, hero)| {
                // 临时背包里的同名英雄只是待领取副本，不携带装备/神器/刻印，不生成独立实例。
                if hero.get("temporary").and_then(Value::as_bool) == Some(true) {
                    return None;
                }
                let (key, instance) = unit_identity(hero, record_id)?;
                let resolve = |value: &Value| {
                    let reference = item_key(value)?;
                    let source = if let Some(item) = by_id.get(&reference) {
                        (*item)?
                    } else {
                        value
                    };
                    if source.get("min").is_some() && source.get("max").is_some() {
                        return None;
                    }
                    if let Some(owner) = first(
                        source,
                        &["equippedById", "equippedBy", "equippedId", "unitId", "unit"],
                    ) && owner != key
                        && Some(&owner) != instance.as_ref()
                    {
                        return None;
                    }
                    let code = item_key(source)?;
                    let item = *names.get(&code.to_ascii_lowercase())?;
                    if let Some(range) = item.range {
                        if key.starts_with('c')
                            && key[1..].parse::<u32>().is_ok()
                            && item.unit != key
                        {
                            return None;
                        }
                        // 老存档的英雄行只有模板号；按实例和完整模板号找实际佩戴的那一件。
                        let mut matching = by_owner
                            .get(instance.as_ref().unwrap_or(&key))
                            .into_iter()
                            .flatten()
                            .copied()
                            .filter(|row| item_key(row).as_deref() == Some(&item.code));
                        let detail = match (matching.next(), matching.next()) {
                            (Some(row), None) if exclusive_ops(source).is_empty() => row,
                            _ => source,
                        };
                        let main = exclusive_ops(detail).first().and_then(|op| op.get(1));
                        let roll = [
                            &source["main"]["value"],
                            &source["mainStat"]["value"],
                            &source["value"],
                            &source["statValue"],
                            main.unwrap_or(&Value::Null),
                            &hero["eeNumber"],
                            &hero["eeStat"],
                            &hero["exclusiveValue"],
                        ]
                        .into_iter()
                        .find_map(|value| range.parse(value))
                        .or_else(|| (range.min == range.max).then_some(range.min));
                        let index = exclusive_index(detail, item)
                            .or_else(|| exclusive_index(source, item))
                            .or_else(|| exclusive_index(hero, item));
                        return Some((item, roll, index));
                    }
                    let level = source.get("enhance").or_else(|| source.get("level"));
                    Some((
                        item,
                        level.and_then(|value| {
                            value
                                .as_u64()
                                .and_then(|number| u8::try_from(number).ok())
                                .or_else(|| value.as_str()?.parse().ok())
                        }),
                        None,
                    ))
                };
                let slot = |exclusive: bool, fields: &[&str], name: &str| {
                    let explicit = fields
                        .iter()
                        .find_map(|field| hero.get(*field))
                        .or_else(|| hero["equipment"].get(name))
                        .or_else(|| hero["equipment"].get(name.to_lowercase()));
                    if let Some(value) = explicit {
                        return resolve(value)
                            .filter(|(item, _, _)| item.unit.is_empty() != exclusive);
                    }
                    let mut matches = [instance.as_ref(), Some(&key)]
                        .into_iter()
                        .flatten()
                        .filter_map(|owner| by_owner.get(owner))
                        .flatten()
                        .copied()
                        .chain(hero["equips"].as_array().into_iter().flatten())
                        .filter_map(resolve)
                        .filter(|(item, _, _)| item.unit.is_empty() != exclusive);
                    let first = matches.next()?;
                    matches
                        .all(|other| {
                            other.0.code == first.0.code && other.1 == first.1 && other.2 == first.2
                        })
                        .then_some(first)
                };
                let exclusive = slot(
                    true,
                    &[
                        "exclusiveEquipment",
                        "exclusiveEquipmentId",
                        "exclusive",
                        "ee",
                    ],
                    "Exclusive",
                );
                let exclusive = exclusive.or_else(|| {
                    if hero.get("exclusiveEquipment").is_some()
                        || hero.get("exclusiveEquipmentId").is_some()
                        || hero.get("exclusive").is_some()
                        || hero.get("ee").is_some()
                    {
                        return None;
                    }
                    let mut matches = library()
                        .iter()
                        .filter(|item| !item.unit.is_empty() && item.unit == key);
                    let item = matches.next()?;
                    if matches.next().is_some() {
                        return None;
                    }
                    let range = item.range?;
                    let value = range
                        .parse(&hero["eeNumber"])
                        .or_else(|| range.parse(&hero["eeStat"]))?;
                    Some((item, Some(value), exclusive_index(hero, item)))
                });
                let artifact = slot(
                    false,
                    &["artifact", "artifactId", "artifactName"],
                    "Artifact",
                );
                let level = hero["artifactLevel"]
                    .as_u64()
                    .and_then(|level| u8::try_from(level).ok())
                    .or_else(|| hero["artifactLevel"].as_str()?.parse().ok())
                    .or_else(|| artifact.as_ref()?.1)
                    .filter(|level| *level <= 30);
                Some(Self {
                    skills: Self::read_skills(hero),
                    panel: analysis::panel(hero),
                    export_base: analysis::ExportBase::read(hero),
                    skill_rows: ["s1", "s2", "s3"]
                        .into_iter()
                        .filter(|k| hero[*k].as_f64().is_some_and(|n| n > 0.))
                        .count(),
                    hero: key,
                    instance,
                    stored: hero["storage"] == true || hero["storage"] == 1,
                    equipment: SLOT_KEYS.map(|slot| {
                        let value = &hero["equipment"][slot];
                        first(value, &["ingameId", "id"]).or_else(|| identifier(value))
                    }),
                    exclusive: exclusive.map(|pair| pair.0),
                    exclusive_index: exclusive.and_then(|pair| pair.2),
                    exclusive_value: exclusive.and_then(|pair| pair.1),
                    artifact: artifact.map(|pair| pair.0),
                    imprint: ImprintChoice::read(hero),
                    imprint_number: identifier(&hero["imprintNumber"])
                        .and_then(|number| number.parse().ok()),
                    level,
                })
            })
            .collect();
        // 缺少唯一实例号的旧导出只能按记录顺序切换，不猜测重复 ID 的装备归属。
        let mut counts = HashMap::new();
        for id in records.iter().filter_map(|r| r.instance.clone()) {
            *counts.entry(id).or_insert(0usize) += 1;
        }
        for (index, record) in records.iter_mut().enumerate() {
            if record.instance.as_ref().is_none_or(|id| counts[id] > 1) {
                record.instance = Some(format!("@import:{index}"));
            }
        }
        records
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_grade_is_applied_before_enhancement() {
        for (code, atk, hp) in [
            ("ef101", 9., 15.),
            ("ef201", 12., 19.),
            ("ef317", 16., 14.),
            ("efk03", 7., 63.),
            ("ef427", 7., 63.),
            ("efw04", 18., 27.),
            ("efk01", 9., 76.),
        ] {
            let item = artifacts().find(|item| item.code == code).unwrap();
            assert_eq!(item.stats(0), [atk, hp, 0.], "{code}");
            assert_eq!(item.stats(30), [atk * 13., hp * 13., 0.], "{code}");
        }
    }

    #[test]
    fn artifact_roles_filter_previews_and_imports() {
        let catalog = Catalog::embedded().unwrap();
        for role in ROLES {
            let hero = catalog
                .heroes
                .values()
                .find(|hero| hero.role == role)
                .unwrap();
            let other = catalog
                .heroes
                .values()
                .find(|hero| hero.role != role)
                .unwrap();
            let item = artifacts().find(|item| item.role() == role).unwrap();
            assert!(item.fits(hero), "{} {}", item.code, hero.id);
            assert!(!item.fits(other), "{} {}", item.code, other.id);
            let selection = Accessories {
                artifact: Some(item.code.clone()),
                level: Some(15),
                ..Default::default()
            };
            assert!(selection.resolve(hero, None).is_ok());
            assert!(selection.resolve(other, None).is_err());
        }

        let hero = &catalog.heroes["c1002"];
        let universal = artifacts().find(|item| item.code == "ef101").unwrap();
        assert_eq!(universal.role(), "");
        assert!(catalog.heroes.values().all(|hero| universal.fits(hero)));

        let mut unknown = Accessory {
            code: String::new(),
            name: String::new(),
            alias: String::new(),
            icon: String::new(),
            grade: 0,
            range: None,
            base: [0.; 3],
            role: None,
            unit: String::new(),
        };
        assert_eq!(unknown.role(), "unknown");
        assert!(!unknown.fits(hero));
        unknown.role = Some("future-role".into());
        let mut future_hero = hero.clone();
        future_hero.role = "future-role".into();
        assert!(!unknown.fits(&future_hero));

        let inventory = |code: &str| Inventory {
            audit: Default::default(),
            local: loadout::Local::default(),
            items: Vec::new(),
            worn: Worn::read(
                &json!({"heroes":[{"code":"c1002","artifact":code,"artifactLevel":15}]}),
                &[],
            ),
            skipped: 0,
            path: PathBuf::new(),
        };
        let valid = Accessories::default()
            .resolve(hero, Some(&inventory("efk01")))
            .unwrap();
        assert_eq!(valid.artifact.as_deref(), Some("efk01"));
        assert_eq!(valid.level, Some(15));
        let invalid = Accessories::default()
            .resolve(hero, Some(&inventory("efa01")))
            .unwrap();
        assert_eq!(invalid.artifact, None);
        assert_eq!(invalid.level, None);
    }

    #[test]
    fn mercedes_name_uses_fribbels_record_without_overriding_explicit_code() {
        let catalog = Catalog::embedded().unwrap();
        for (name, code, expected) in [
            ("Mercedes", None, "c0002"),
            ("玫勒赛德丝", None, "c0002"),
            ("Mercedes", Some("c1005"), "c1005"),
        ] {
            let doc = json!({
                "heroes":[{"id":"unit-1", "name":name, "code":code}],
                "items":[{"gear":"Ring", "set":"DestructionSet", "level":90, "enhance":15,
                    "main":{"type":"AttackPercent","value":65}, "substats":[],
                    "equippedById":"unit-1", "equippedByName":name}]
            });
            let inventory = Inventory::from_export(
                Path::new("sample.json"),
                &serde_json::to_vec(&doc).unwrap(),
                &doc,
            )
            .unwrap()
            .unwrap();
            let piece = &inventory.items[0];
            assert_eq!(
                Worn::wearer(&inventory.worn, &catalog, piece).map(|h| h.id.as_str()),
                Some(expected)
            );
            assert_eq!(roster::imported(&catalog, &inventory), [expected]);
            assert!(
                inventory
                    .current_equipment(&catalog.heroes[expected], &crate::gear::Goal::default())
                    .1[4]
                    .is_some()
            );
        }
    }

    #[test]
    fn duplicate_import_keeps_the_instance_owner() {
        let doc = json!({"heroes":[{"id":"u1","code":"c1002"},{"id":"u2","code":"c1002"}],
            "items":[{"gear":"Ring","set":"DestructionSet","level":90,"enhance":15,
                "main":{"type":"AttackPercent","value":65},"substats":[],
                "equippedById":"u2","equippedByName":"c1002"}]});
        let data = Inventory::from_export(
            Path::new("sample.json"),
            &serde_json::to_vec(&doc).unwrap(),
            &doc,
        )
        .unwrap()
        .unwrap();
        assert_eq!(data.items[0].owner, "u2");
        let catalog = Catalog::embedded().unwrap();
        let mut hero = catalog.heroes["c1002"].clone();
        assert!(Worn::for_hero(&data.worn, &hero).is_none());
        for (instance, equipped) in [("u1", false), ("u2", true)] {
            hero.instance = Some(instance.to_owned());
            assert_eq!(
                data.current_equipment(&hero, &crate::gear::Goal::default())
                    .1[4]
                    .is_some(),
                equipped
            );
        }
    }

    #[test]
    fn exclusive_options_match_the_wearer_and_not_the_stat_or_slot() {
        let db = Catalog::embedded().unwrap();
        let mut hero = db.heroes["c1002"].clone();
        let doc = json!({"items":[],"heroes":[
            {"code":"c1002","id":"a","exclusiveEquipment":"exc100201","exclusiveValue":12},
            {"code":"c1002","id":"b","exclusiveEquipment":"exc100201"},
            {"code":"c1002","id":"c","exclusiveEquipment":"exc100201","exclusiveValue":12},
            {"code":"c1002","id":"d","exclusiveEquipment":"exc100701"}],
            "exclusives":[
                {"code":"exc100201","equippedById":"b","attributes":[["acc",0.1],["ek_c100201",3]]},
                {"code":"exc100201","equippedById":"a","attributes":[["acc",0.12],["ek_c100201",2]]},
                {"code":"exc100201","equippedById":"c","attributes":[["acc",0.12],["ek_c100701",1]]}]});
        let data = Inventory::parse_export(Path::new("fixture"), &[], &doc)
            .unwrap()
            .unwrap();
        assert!(skills::exclusive(&hero, Some(&data)).is_none());
        for (id, index, value, label) in [("a", 2, 12, "速度降低"), ("b", 3, 10, "无法恢复")]
        {
            hero.instance = Some(id.into());
            let (slot, n, description) = skills::exclusive(&hero, Some(&data)).unwrap();
            assert_eq!((slot, n), (2, index));
            assert!(description.contains(label));
            assert_eq!(
                Worn::for_hero(&data.worn, &hero).unwrap().exclusive_value,
                Some(value)
            );
        }
        for id in ["c", "d"] {
            hero.instance = Some(id.into());
            assert!(skills::exclusive(&hero, Some(&data)).is_none());
        }
    }

    #[test]
    fn only_explicit_or_owned_equipment_matches() {
        let db = Catalog::embedded().unwrap();
        let hero = &db.heroes["c1002"];
        let doc = json!({"heroes":[{"code":"c1002","id":"u1","exclusiveEquipment":123,"artifact":{"code":"ef101","enhance":15}}]});
        let items = [json!({"id":123,"code":"exc100201","equippedById":"u1"})];
        let records = Worn::read(&doc, &items);
        let worn = Worn::for_hero(&records, hero).unwrap();
        assert!(worn.exclusive.unwrap().fits(hero));
        assert!(!worn.exclusive.unwrap().fits(&db.heroes["c1001"]));
        assert_eq!(worn.artifact.unwrap().code, "ef101");
        assert_eq!(worn.level, Some(15));
        let records = Worn::read(&json!({"heroes":[{"id":"u1","code":"c1002"}]}), &items);
        assert!(records[0].exclusive.is_some());
        let records = Worn::read(
            &json!({"heroes":[{"code":"c1002","exclusiveEquipment":123}]}),
            &items,
        );
        assert!(!records[0].has_accessory());
        let records = Worn::read(
            &json!({"heroes":[{"code":"c1002"},{"code":"c1002","exclusive":"exc100201"}]}),
            &[],
        );
        assert!(Worn::for_hero(&records, hero).is_none());
        assert!(Worn::read(&json!({"items":[]}), &items).is_empty());
        let records = Worn::read(
            &json!({"heroes":{"c1002":{"artifactName":"Sword of the Sun","artifactLevel":"24","exclusiveEquipment":{"equipCode":"exc100201","min":0.08,"max":0.16}}}}),
            &[],
        );
        let record = Worn::for_hero(&records, hero).unwrap();
        assert_eq!(record.artifact.unwrap().code, "ef101");
        assert_eq!(record.level, Some(24));
        assert!(record.exclusive.is_none());
    }

    #[test]
    fn art_covers_every_accessory_and_sign() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/ui/gear-art.zip");
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let art = zip::ZipArchive::new(std::io::Cursor::new(bytes.as_slice())).unwrap();
        assert_eq!(artifacts().count(), 286);
        assert_eq!(library().len(), 286 + 153);
        let catalog = Catalog::embedded().unwrap();
        for item in library() {
            assert!(art.index_for_name(&item.icon).is_some(), "{}", item.icon);
            assert!(item.unit.is_empty() || catalog.heroes.contains_key(&item.unit));
        }
        for hero in catalog.heroes.values() {
            assert!(!hero.sign().is_empty(), "{}", hero.id);
            assert!(
                art.index_for_name(&format!("zodiac/{}", hero.zodiac))
                    .is_some()
            );
        }
    }
}
