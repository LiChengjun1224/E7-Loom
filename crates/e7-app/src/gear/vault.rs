use super::accessories::{artifact_from_record, first, unit_identity, wearer_id};
use super::*;
use e7_core::storage;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub key: String,
    pub name: String,
}

impl std::fmt::Display for Entry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} · {:.8}", self.name, self.key)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanRole {
    #[default]
    Primary,
    Copy,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Plan {
    pub hero: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    pub pieces: [String; 6],
    #[serde(default, deserialize_with = "read_plan_stats")]
    pub stats: Option<Stats>,
    #[serde(default)]
    pub overflow: Overflow,
    pub goal: Option<Goal>,
    #[serde(default)]
    pub role: PlanRole,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub borrow_locked: bool,
}

impl Plan {
    pub(crate) fn same_unit(&self, other: &Self) -> bool {
        self.hero == other.hero && self.instance == other.instance
    }

    pub(crate) fn missing_label(&self) -> &'static str {
        if self.role == PlanRole::Copy && self.stats.is_none() {
            "装备失效"
        } else {
            "部分穿戴"
        }
    }

    pub fn complete(&self) -> bool {
        self.pieces.iter().all(|p| !p.is_empty())
    }

    pub(crate) fn is_worn(
        &self,
        inventory: &Inventory,
        catalog: &Catalog,
        indices: &HashMap<String, usize>,
    ) -> bool {
        self.complete()
            && self.pieces.iter().enumerate().all(|(slot, id)| {
                indices.get(id).is_some_and(|&position| {
                    let piece = &inventory.items[position];
                    piece.slot == slot
                        && !piece.owner.is_empty()
                        && self.instance.as_ref().map_or_else(
                            || {
                                catalog
                                    .heroes
                                    .get(&self.hero)
                                    .is_some_and(|hero| hero.matches_export(&piece.owner))
                            },
                            |instance| instance == &piece.owner,
                        )
                })
            })
    }
    pub(crate) fn saved_goal(&self, hero: &Hero, data: &Inventory) -> Goal {
        let Some(mut goal) = self.goal.clone() else {
            return Self::imported_goal(hero, data);
        };
        let accessories = &mut goal.accessories;
        accessories.without_exclusive = !accessories.imported
            && accessories.artifact.is_some()
            && accessories.exclusive_value.is_none();
        goal
    }

    pub(crate) fn imported_goal(hero: &Hero, data: &Inventory) -> Goal {
        Goal {
            accessories: Accessories {
                imported: true,
                ..Default::default()
            },
            imprint: Some(
                data.imported_imprint(hero)
                    .map(|bonus| bonus.choice)
                    .unwrap_or_default(),
            ),
            ..Default::default()
        }
    }
}

fn read_plan_stats<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Stats>, D::Error> {
    Option::<Vec<f64>>::deserialize(input)?
        .map(|values| stat_array(values, 0.))
        .transpose()
        .map_err(serde::de::Error::custom)
}

#[derive(Clone, Debug)]
pub struct Artifact {
    pub name: String,
    pub item: Option<&'static Accessory>,
    pub owner: String,
    pub level: Option<u8>,
    pub limit_break: Option<u8>,
}

fn artifact_number(value: &Value, max: u8) -> Option<u8> {
    value
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n| *n <= max)
}

fn limit_break(value: &Value) -> Option<u8> {
    artifact_number(value.get("limitBreak").unwrap_or(&value["sk"]), 5)
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub entry: Entry,
    pub heroes: Vec<String>,
    pub atlas: Vec<String>,
    pub inventory: Option<Arc<Inventory>>,
    pub artifacts: Vec<Artifact>,
    pub plans: Vec<Plan>,
    pub skipped: usize,
    pub import_notes: Vec<String>,
    pub indices: HashMap<String, usize>,
    cloud_account: Option<String>,
    imported_plans: usize,
    pub plans_digest: Option<String>,
    bytes: Vec<u8>,
}

pub fn folder() -> PathBuf {
    crate::app::default_profile_path().with_file_name("gear-vault")
}

fn lock_vault(dir: &Path) -> Result<fs::File, String> {
    storage::lock_writer(&dir.join("vault.lock")).map_err(|e| format!("无法锁定配装库：{e}"))
}

pub fn entries(dir: &Path) -> Result<Vec<Entry>, String> {
    let mut entries: Vec<Entry> = match fs::read(dir.join("index.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "入库索引损坏")?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.to_string()),
    };
    let mut seen = HashSet::new();
    entries.retain(|entry| valid_key(&entry.key) && seen.insert(entry.key.clone()));
    Ok(entries)
}

fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn last_source(dir: &Path, list: &[Entry]) -> Option<Entry> {
    let key = sync::read_limited(&dir.join("active.json"), 1024)
        .and_then(|bytes| serde_json::from_slice::<String>(&bytes).ok());
    list.iter()
        .find(|entry| Some(&entry.key) == key.as_ref())
        .or_else(|| list.first())
        .cloned()
}

pub fn remember_source(dir: &Path, entry: &Entry) -> Result<(), String> {
    let _guard = lock_vault(dir)?;
    set_active(dir, entry)
}

fn set_active(dir: &Path, entry: &Entry) -> Result<(), String> {
    save_json(&dir.join("active.json"), &entry.key)
}

pub fn move_source(dir: &Path, key: &str, up: bool) -> Result<Vec<Entry>, String> {
    let _guard = lock_vault(dir)?;
    let mut list = entries(dir)?;
    let position = list
        .iter()
        .position(|entry| entry.key == key)
        .ok_or("数据源已移除")?;
    if let Some(other) = position
        .checked_add_signed(if up { -1 } else { 1 })
        .filter(|index| *index < list.len())
    {
        if !dir.join("active.json").is_file() {
            set_active(dir, &list[0])?;
        }
        list.swap(position, other);
        save_json(&dir.join("index.json"), &list)?;
    }
    Ok(list)
}

pub fn remove_source(dir: &Path, key: &str) -> Result<Vec<Entry>, String> {
    if !valid_key(key) {
        return Err("无效的数据源编号".into());
    }
    let _guard = lock_vault(dir)?;
    let original = entries(dir)?;
    let index = dir.join("index.json");
    let remaining: Vec<_> = original
        .iter()
        .filter(|entry| entry.key != key)
        .cloned()
        .collect();
    if remaining.len() == original.len() {
        return Err("数据源已移除".into());
    }
    let active = last_source(dir, &original).filter(|entry| entry.key == key);
    // 更新现有索引，只删库内按摘要命名的副本，保留收藏方案。
    save_json(&index, &remaining)?;
    let remove = |path| match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    };
    if active.is_some() {
        let change = match remaining.first() {
            Some(next) => set_active(dir, next),
            None => remove(dir.join("active.json")),
        };
        if let Err(reason) = change {
            save_json(&index, &original)?;
            return Err(reason);
        }
    }
    if let Err(reason) = remove(dir.join(format!("{key}.json"))) {
        save_json(&index, &original)?;
        if let Some(active) = active {
            set_active(dir, &active)?;
        }
        return Err(reason);
    }
    Ok(remaining)
}

fn records(value: &Value) -> Vec<(Option<&String>, &Value)> {
    match value {
        Value::Array(rows) => rows.iter().map(|row| (None, row)).collect(),
        Value::Object(rows) => rows.iter().map(|(key, row)| (Some(key), row)).collect(),
        _ => Vec::new(),
    }
}

impl Snapshot {
    /// 偏好随账号而非每次同步的文件哈希隔离。只读取已有元数据。
    pub(crate) fn preference_scope(&self) -> String {
        match self.cloud_account.as_deref().filter(|id| valid_key(id)) {
            Some(id) => format!("cloud-{id}"),
            None => self.entry.key.clone(),
        }
    }

    pub fn catalog_only(catalog: &Catalog) -> Self {
        Self {
            atlas: catalog.heroes.keys().cloned().collect(),
            ..Default::default()
        }
    }

    pub fn counts(&self) -> [usize; 4] {
        [
            self.atlas.len(),
            self.indices.len(),
            self.artifacts.len(),
            self.plans.len(),
        ]
    }

    pub fn is_stored(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn pending_plans(&self) -> &[Plan] {
        if self.bytes.is_empty() {
            &[]
        } else {
            &self.plans[self.imported_plans..]
        }
    }

    pub fn merged_plans(&self, dir: &Path) -> Result<Vec<Plan>, String> {
        let (mut plans, complete) = saved(dir, &self.entry.key)?;
        if complete {
            return Ok(plans);
        }
        // 旧档只存本地方案。首次修改后保存完整列表，避免重开时复活已删除的配装。
        for plan in &self.plans[..self.imported_plans] {
            if !plans
                .iter()
                .any(|p| p.same_unit(plan) && p.pieces == plan.pieces)
            {
                plans.push(plan.clone());
            }
        }
        assign_roles(&mut plans);
        Ok(plans)
    }

    pub(crate) fn align_worn_roles(&mut self, catalog: &Catalog) {
        let Some(inventory) = self.inventory.as_deref() else {
            return;
        };
        let mut worn = HashMap::new();
        for (index, plan) in self.plans.iter().enumerate() {
            if !plan.is_worn(inventory, catalog, &self.indices) {
                continue;
            }
            let key = (&plan.hero, &plan.instance);
            if plan.role == PlanRole::Primary {
                worn.insert(key, index);
            } else {
                worn.entry(key).or_insert(index);
            }
        }
        let roles: Vec<_> = self
            .plans
            .iter()
            .enumerate()
            .map(
                |(index, plan)| match worn.get(&(&plan.hero, &plan.instance)) {
                    Some(&primary) if primary == index => PlanRole::Primary,
                    Some(_) => PlanRole::Copy,
                    None => plan.role,
                },
            )
            .collect();
        for (plan, role) in self.plans.iter_mut().zip(roles) {
            plan.role = role;
            if role == PlanRole::Copy {
                plan.borrow_locked = false;
            }
        }
    }

    fn fill_dual(&mut self, catalog: &Catalog, from: usize) {
        let Some(inventory) = self.inventory.as_deref() else {
            return;
        };
        for plan in &mut self.plans[from..] {
            let Some(stats) = &mut plan.stats else {
                continue;
            };
            if stats[8] > 0. {
                continue;
            }
            let Some(hero) = catalog.heroes.get(&plan.hero) else {
                continue;
            };
            let count = plan
                .pieces
                .iter()
                .filter_map(|key| self.indices.get(key))
                .filter(|&&index| inventory.items[index].set == UNITY_SET)
                .count();
            let base = plan
                .goal
                .as_ref()
                .unwrap_or(&Goal::default())
                .preview_stats(hero, Some(inventory), None)
                .map_or(hero.base[8] + hero.passive[8], |preview| preview[8]);
            let dual = base + (count / 2) as f64 * UNITY_BONUS;
            stats[8] = dual.min(DUAL_CAP);
            plan.overflow.dual_attack = (dual - DUAL_CAP).max(0.);
        }
    }

    pub fn read(path: &Path, catalog: &Catalog) -> Result<Self, String> {
        Self::read_impl(path, catalog, None)
    }

    pub(crate) fn read_without_local(
        path: &Path,
        loadouts_dir: &Path,
        catalog: &Catalog,
    ) -> Result<Self, String> {
        Self::read_impl(path, catalog, Some(loadouts_dir))
    }

    fn read_impl(
        path: &Path,
        catalog: &Catalog,
        pure_loadouts_dir: Option<&Path>,
    ) -> Result<Self, String> {
        let mut bytes = Vec::new();
        const LIMIT: u64 = 32 * 1024 * 1024;
        fs::File::open(path)
            .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|_| "无法读取入库文件")?;
        Self::from_bytes(path, bytes, catalog, pure_loadouts_dir)
    }

    fn from_bytes(
        path: &Path,
        mut bytes: Vec<u8>,
        catalog: &Catalog,
        pure_loadouts_dir: Option<&Path>,
    ) -> Result<Self, String> {
        if bytes.len() > 32 * 1024 * 1024 {
            return Err("文件超过 32 MiB".into());
        }
        let mut doc: Value =
            serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes))
                .map_err(|_| "请选择百里导出的 Fribbels 格式 TXT 或 JSON")?;
        let mut import_notes = Vec::new();
        if pure_loadouts_dir.is_some() {
            if doc.get("items").is_some_and(|items| !items.is_array())
                || doc
                    .get("heroes")
                    .is_some_and(|heroes| !heroes.is_array() && !heroes.is_object())
            {
                return Err("装备或英雄清单格式异常，请重新导出".into());
            }
            if capture::normalize_import(&mut doc, &mut import_notes) {
                bytes = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
                if bytes.len() > 32 * 1024 * 1024 {
                    return Err("转换后的装备文件超过 32 MiB".into());
                }
            }
        }
        let mut inventory = match pure_loadouts_dir {
            Some(dir) => Inventory::parse_export_with_local(
                path,
                &bytes,
                &doc,
                Some(loadout::Local::empty_for_dir(dir, &bytes)),
            )?,
            None => Inventory::parse_export(path, &bytes, &doc)?,
        };
        let key = inventory.as_ref().map_or_else(
            || format!("{:x}", Sha256::digest(&bytes)),
            |inventory| inventory.key().to_owned(),
        );
        let entry = Entry {
            key,
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        };
        let items = doc
            .get("items")
            .unwrap_or(&doc)
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if pure_loadouts_dir.is_some() {
            let mut ids = HashSet::new();
            if items
                .iter()
                .filter_map(|item| first(item, &["ingameId", "id"]))
                .any(|id| !ids.insert(id))
            {
                return Err("装备实例编号重复，请重新导出".into());
            }
            if items
                .iter()
                .any(|row| SLOT_KEYS.iter().any(|key| row["gear"] == *key))
                && inventory.as_ref().is_none_or(|inv| inv.items.is_empty())
            {
                return Err("文件没有可用装备，请检查导出数据".into());
            }
        }
        let units = records(doc.get("heroes").unwrap_or(&doc["units"]));
        let names = roster::HeroNames::new(catalog);
        let mut heroes = Vec::with_capacity(units.len());
        let mut copies = HashMap::with_capacity(units.len());
        let mut owners = HashMap::new();
        let mut skipped = 0;
        let mut resolved = Vec::with_capacity(units.len());
        for (fallback, unit) in units {
            if let Some((key, instance)) = unit_identity(unit, fallback)
                && let Some(hero) = names.resolve(&key)
            {
                // 临时背包只计入图鉴，不创建可穿戴实例。
                let count = copies.entry(hero).or_insert_with(|| {
                    heroes.push(hero.to_owned());
                    0usize
                });
                if unit["temporary"] == true {
                    continue;
                }
                if let Some(id) = &instance
                    && owners.insert(id.clone(), hero).is_some()
                    && pure_loadouts_dir.is_some()
                {
                    return Err("英雄实例编号重复，请重新导出".into());
                }
                *count += 1;
                resolved.push((hero, instance, unit));
            } else {
                skipped += 1;
            }
        }
        let mut indices = HashMap::new();
        let mut aliases = HashMap::new();
        if let Some(data) = &inventory {
            indices.extend(
                data.items
                    .iter()
                    .enumerate()
                    .map(|(index, piece)| (piece.id.clone(), index)),
            );
            for item in items {
                if let (Some(alias), Some(id)) =
                    (identifier(&item["id"]), identifier(&item["ingameId"]))
                {
                    aliases.insert(alias, id);
                }
            }
        }
        let mut artifacts = Vec::new();
        let mut seen = HashSet::new();
        let mut assigned = HashSet::new();
        let mut loose = records(&doc["artifacts"]);
        let mut in_items = 0;
        for item in items {
            if item["gear"] == "Artifact"
                || item["type"] == "artifact"
                || (item.get("gear").is_none() && artifact_from_record(item).is_some())
            {
                loose.push((None, item));
                in_items += 1;
            }
        }
        for (fallback, value) in loose {
            let Some(item) = artifact_from_record(value) else {
                skipped += 1;
                continue;
            };
            let instance = first(value, &["ingameId", "id"]).or_else(|| fallback.cloned());
            if instance.is_some_and(|id| !seen.insert(id)) {
                continue;
            }
            let owner = wearer_id(value).unwrap_or_default();
            let wearer = owners.contains_key(&owner).then(|| owner.clone());
            let owner = owners
                .get(&owner)
                .copied()
                .or_else(|| names.resolve(&owner))
                .map(str::to_owned)
                .unwrap_or(owner);
            let level = artifact_number(value.get("enhance").unwrap_or(&value["level"]), 30);
            if !owner.is_empty() {
                assigned.insert((wearer.unwrap_or_else(|| owner.clone()), item.code.clone()));
            }
            artifacts.push(Artifact {
                name: item.name.clone(),
                item: Some(item),
                owner,
                level,
                limit_break: limit_break(value),
            });
        }
        // 从原始导出提取穿戴，不把旧版本地穿戴覆盖当作导入方案。
        let mut worn = HashMap::<&str, Vec<&str>>::new();
        if let Some(db) = &inventory {
            for piece in &db.items {
                if piece.owner.is_empty() {
                    continue;
                }
                let owner = if owners.contains_key(&piece.owner) {
                    piece.owner.as_str()
                } else {
                    names.resolve(&piece.owner).unwrap_or(&piece.owner)
                };
                worn.entry(owner).or_default().push(&piece.id);
            }
        }
        let outfit = |hero: &str, instance: Option<&str>| {
            instance.and_then(|key| worn.get(key)).or_else(|| {
                (copies.get(hero) == Some(&1))
                    .then(|| worn.get(hero))
                    .flatten()
            })
        };
        let mut plans = Vec::new();
        let mut seen_plans = HashSet::new();
        let mut add_plan = |hero: &str, instance: Option<String>, source: &Value| {
            let values = source["items"].as_array()?;
            if values.len() != 6 {
                return None;
            }
            let mut pieces: [String; 6] = Default::default();
            for value in values {
                let key = identifier(value).or_else(|| first(value, &["ingameId", "id"]))?;
                let id = if indices.contains_key(&key) {
                    &key
                } else {
                    aliases.get(&key)?
                };
                let piece = &inventory.as_ref()?.items[*indices.get(id)?];
                if !pieces[piece.slot].is_empty() {
                    return None;
                }
                pieces[piece.slot].clone_from(id);
            }
            if !seen_plans.insert((hero.to_owned(), instance.clone(), pieces.clone())) {
                return Some(());
            }
            let mut values = ["atk", "hp", "def", "spd", "cr", "cd", "eff", "res", "dac"]
                .map(|field| source[field].as_f64());
            values[8] =
                Some(values[8].map_or(0., |rate| if rate < 1. { rate * 100. } else { rate }));
            let (stats, overflow) = if values.iter().all(Option::is_some) {
                let (panel, overflow) = solver::split_stats(values.map(Option::unwrap));
                (Some(panel), overflow)
            } else {
                let mut unit = catalog.heroes.get(hero)?.clone();
                unit.instance.clone_from(&instance);
                let data = inventory.as_ref()?;
                Plan::imported_goal(&unit, data)
                    .preview_panel(
                        &unit,
                        Some(data),
                        pieces.iter().map(|id| &data.items[indices[id]]),
                    )
                    .map(|(stats, overflow)| (Some(stats), overflow))
                    .unwrap_or_default()
            };
            plans.push(Plan {
                hero: hero.into(),
                instance,
                pieces,
                stats,
                overflow,
                goal: None,
                role: PlanRole::Primary,
                borrow_locked: false,
            });
            Some(())
        };
        for (hero, instance, unit) in resolved {
            for (_, build) in records(&unit["builds"]) {
                if add_plan(hero, instance.clone(), build).is_none() {
                    skipped += 1;
                }
            }
            let refs = SLOT_KEYS.map(|slot| &unit["equipment"][slot]);
            if refs.iter().all(|value| !value.is_null()) {
                add_plan(hero, instance.clone(), &json!({"items":refs}));
            } else if let Some(ids) = outfit(hero, instance.as_deref()).filter(|ids| ids.len() == 6)
            {
                add_plan(hero, instance.clone(), &json!({"items":ids}));
            }
            let value = unit
                .get("artifact")
                .or_else(|| unit.get("artifactName"))
                .unwrap_or(&unit["equipment"]["Artifact"]);
            let item = artifact_from_record(value);
            let raw = identifier(value).or_else(|| first(value, &["name", "code"]));
            if let Some(name) = item.map(|item| item.name.clone()).or(raw)
                && !matches!(name.as_str(), "None" | "null" | "无" | "0")
                && !seen.contains(&name)
            {
                // 实例编号优先；只给英雄名的背包记录只能抵扣一次穿戴。
                let code = item.map_or(&name, |item| &item.code);
                let matched = instance.is_some_and(|id| assigned.remove(&(id, code.clone())))
                    || assigned.remove(&(hero.to_owned(), code.clone()));
                let duplicate = first(value, &["ingameId", "id"])
                    .filter(|id| id != code)
                    .is_some_and(|id| !seen.insert(id));
                if matched || duplicate {
                    continue;
                }
                let level = unit
                    .get("artifactLevel")
                    .or_else(|| value.get("enhance"))
                    .or_else(|| value.get("level"))
                    .and_then(|n| artifact_number(n, 30));
                artifacts.push(Artifact {
                    name,
                    item,
                    owner: hero.to_owned(),
                    level,
                    limit_break: limit_break(value),
                });
            }
        }
        for (_, plan) in records(&doc["builds"]) {
            let instance =
                first(plan, &["unitId", "heroId", "ingameId"]).filter(|id| owners.contains_key(id));
            if instance
                .as_ref()
                .and_then(|id| owners.get(id).copied())
                .or_else(|| names.resolve(&unit_identity(plan, None)?.0))
                .and_then(|hero| add_plan(hero, instance, plan))
                .is_none()
            {
                skipped += 1;
            }
        }
        skipped += items.len().saturating_sub(in_items + indices.len());
        // 图鉴按模板去重，只有穿戴记录区分实例。空白部位不伪造装备 ID。
        let equipped = inventory
            .as_ref()
            .map(|db| names.imported(db))
            .unwrap_or_default();
        for hero in equipped {
            if copies.contains_key(hero.as_str()) {
                continue;
            }
            if let Some(ids) = worn.get(hero.as_str()).filter(|ids| ids.len() == 6) {
                add_plan(&hero, None, &json!({"items":ids}));
            }
            heroes.push(hero);
        }
        if heroes.is_empty() && indices.is_empty() && artifacts.is_empty() && plans.is_empty() {
            return Err("没有可入库的个人记录".into());
        }
        if let Some(db) = &inventory {
            for record in &db.worn {
                let Some(id) = names.resolve(&record.hero) else {
                    continue;
                };
                let mut hero = catalog.heroes[id].clone();
                hero.instance.clone_from(&record.instance);
                let mut pieces: [String; 6] = Default::default();
                let mut conflict = false;
                for key in outfit(id, record.instance.as_deref()).into_iter().flatten() {
                    let piece = &db.items[indices[*key]];
                    if !pieces[piece.slot].is_empty() {
                        conflict = true;
                        break;
                    }
                    pieces[piece.slot] = piece.id.clone();
                }
                if conflict
                    || pieces.iter().all(|s| !s.is_empty())
                    || (pieces.iter().all(String::is_empty)
                        && record.artifact.is_none()
                        && record.exclusive.is_none())
                {
                    continue;
                }
                if !seen_plans.insert((id.to_owned(), record.instance.clone(), pieces.clone())) {
                    continue;
                }
                let panel = Plan::imported_goal(&hero, db)
                    .preview_panel(
                        &hero,
                        Some(db),
                        pieces
                            .iter()
                            .filter_map(|key| indices.get(key).map(|&i| &db.items[i])),
                    )
                    .ok();
                plans.push(Plan {
                    hero: id.to_owned(),
                    instance: record.instance.clone(),
                    pieces,
                    stats: panel.map(|p| p.0),
                    overflow: panel.map(|p| p.1).unwrap_or_default(),
                    goal: None,
                    role: PlanRole::Primary,
                    borrow_locked: false,
                });
            }
        }
        // 所属关系只来自导入文件，不让后续收藏的模拟方案反向点亮英雄。
        if pure_loadouts_dir.is_none()
            && let Some(data) = &mut inventory
        {
            data.restore_owners()?;
        }
        let mut snapshot = Self {
            atlas: Vec::new(),
            entry,
            heroes,
            inventory: inventory.map(Arc::new),
            artifacts,
            cloud_account: doc["cloudAccount"].as_str().map(str::to_owned),
            imported_plans: plans.len(),
            plans_digest: None,
            plans,
            skipped,
            import_notes,
            indices,
            bytes,
        };
        snapshot.refresh_atlas(catalog);
        snapshot.align_worn_roles(catalog);
        snapshot.fill_dual(catalog, 0);
        Ok(snapshot)
    }

    pub fn refresh_atlas(&mut self, catalog: &Catalog) {
        self.heroes.retain(|id| catalog.heroes.contains_key(id));
        let owned: HashSet<_> = self.heroes.iter().collect();
        self.atlas.clone_from(&self.heroes);
        self.atlas.extend(
            catalog
                .heroes
                .keys()
                .filter(|id| !owned.contains(id))
                .cloned(),
        );
    }

    #[cfg(test)]
    pub fn store(&self, dir: &Path) -> Result<Vec<Entry>, String> {
        let _guard = lock_vault(dir)?;
        let mut index = entries(dir)?;
        if self.store_copy(dir, &mut index)? {
            save_json(&dir.join("index.json"), &index)?;
        }
        Ok(index)
    }

    fn store_copy(&self, dir: &Path, index: &mut Vec<Entry>) -> Result<bool, String> {
        if self.bytes.is_empty() || !valid_key(&self.entry.key) {
            return Err("请重新选择入库文件".into());
        }

        let file = dir.join(format!("{}.json", self.entry.key));
        if file.try_exists().map_err(|e| e.to_string())? {
            let mut stored = fs::File::open(&file).map_err(|error| error.to_string())?;
            let mut buffer = [0; 16 * 1024];
            if stored.metadata().map_err(|error| error.to_string())?.len()
                != self.bytes.len() as u64
                || !self.bytes.chunks(buffer.len()).all(|part| {
                    let chunk = &mut buffer[..part.len()];
                    stored.read_exact(chunk).is_ok() && chunk == part
                })
            {
                return Err("库内副本与原文件不一致，请先删除损坏的副本再重新导入".into());
            }
        } else {
            storage::replace(&file, &self.bytes).map_err(|e| e.to_string())?;
        }
        if let Some(old) = index.iter_mut().find(|entry| entry.key == self.entry.key) {
            if *old == self.entry {
                return Ok(false);
            }
            *old = self.entry.clone();
        } else {
            index.insert(0, self.entry.clone());
        }
        Ok(true)
    }

    pub fn activate(&mut self, dir: &Path, catalog: &Catalog, saved: Vec<Plan>) {
        // 写入后绑定刚提交的内容，避免另一个窗口恰好覆盖后读到新指纹、旧方案。
        let bytes = serde_json::to_vec(&PlanList { plans: &saved[..] }).expect("配装已成功序列化");
        let digest = format!("{:x}", Sha256::digest(bytes));
        self.activate_revision(
            dir,
            catalog,
            PlanRevision {
                plans: saved,
                digest: Some(digest),
            },
        );
    }

    pub(crate) fn activate_revision(
        &mut self,
        dir: &Path,
        catalog: &Catalog,
        revision: PlanRevision,
    ) {
        if !self.bytes.is_empty() {
            self.bytes = Vec::new();
            let path = dir.join(format!("{}.json", self.entry.key));
            if let Some(inventory) = self.inventory.as_mut()
                && inventory.path != path
            {
                Arc::make_mut(inventory).path = path;
            }
        }
        self.imported_plans = 0;
        self.plans = revision.plans;
        self.plans_digest = revision.digest;
        self.align_worn_roles(catalog);
        self.fill_dual(catalog, 0);
    }

    pub fn open(dir: &Path, entry: Entry, catalog: &Catalog) -> Result<Self, String> {
        let _guard = lock_vault(dir)?;
        Self::open_locked(dir, entry, catalog)
    }

    fn open_locked(dir: &Path, entry: Entry, catalog: &Catalog) -> Result<Self, String> {
        if !valid_key(&entry.key) {
            return Err("无效的数据源编号".into());
        }
        let path = dir.join(format!("{}.json", entry.key));
        let mut data = Self::read(&path, catalog)?;
        if data.entry.key != entry.key {
            return Err("入库文件校验失败".into());
        }
        data.entry = entry;
        let digest = plans_fingerprint(dir, &data.entry.key)?;
        data.activate_revision(
            dir,
            catalog,
            PlanRevision {
                plans: data.merged_plans(dir)?,
                digest,
            },
        );
        Ok(data)
    }
}

fn assign_roles(plans: &mut [Plan]) {
    let mut primaries = HashSet::new();
    for plan in plans {
        if plan.role == PlanRole::Primary && !primaries.insert((&plan.hero, &plan.instance)) {
            plan.role = PlanRole::Copy;
            plan.borrow_locked = false;
        }
    }
}

#[derive(Serialize, Deserialize)]
struct PlanList<T = Vec<Plan>> {
    plans: T,
}

pub fn saved(dir: &Path, key: &str) -> Result<(Vec<Plan>, bool), String> {
    if !valid_key(key) {
        return Err("无效的数据源编号".into());
    }
    match fs::read(dir.join(format!("{key}.plans"))) {
        Ok(bytes) => {
            if let Ok(list) = serde_json::from_slice::<PlanList>(&bytes) {
                return Ok((list.plans, true));
            }
            let mut plans: Vec<Plan> = serde_json::from_slice(&bytes)
                .or_else(|error| {
                    if !bytes.windows(10).any(|token| token == br#""low_cost""#) {
                        return Err(error);
                    }
                    let mut legacy: Vec<Value> = serde_json::from_slice(&bytes)?;
                    for plan in &mut legacy {
                        if let Some(goal) = plan.get_mut("goal").and_then(Value::as_object_mut) {
                            goal.remove("low_cost");
                        }
                    }
                    serde_json::from_value(Value::Array(legacy))
                })
                .map_err(|_| "配装库损坏")?;
            // 旧方案若保存的是未封顶的原值，可直接拆分。已封顶的数据保留原溢出记录。
            for plan in &mut plans {
                if let Some(stats) = &mut plan.stats {
                    let (panel, excess) = solver::split_stats(*stats);
                    if panel != *stats {
                        *stats = panel;
                        plan.overflow.crit_rate = plan.overflow.crit_rate.max(excess.crit_rate);
                        plan.overflow.crit_damage =
                            plan.overflow.crit_damage.max(excess.crit_damage);
                        plan.overflow.dual_attack =
                            plan.overflow.dual_attack.max(excess.dual_attack);
                    }
                }
            }
            Ok((plans, false))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok((Vec::new(), false)),
        Err(error) => Err(error.to_string()),
    }
}

/// 与落盘内容绑定，不能在后台任务返回后再读取可能已被其他进程更新的指纹。
#[derive(Clone, Debug)]
pub struct PlanRevision {
    plans: Vec<Plan>,
    digest: Option<String>,
}

impl Snapshot {
    pub(crate) fn confirm_latest(
        self,
        dir: &Path,
        catalog: &Catalog,
    ) -> Result<(Vec<Entry>, PlanRevision), String> {
        let saved = replace_inventory(dir, &loadouts_folder(), self, None, catalog, None)?;
        Ok((
            saved.entries,
            PlanRevision {
                plans: saved.snapshot.plans,
                digest: saved.snapshot.plans_digest,
            },
        ))
    }

    pub fn collect_plans(
        &mut self,
        dir: &Path,
        additions: &[Plan],
    ) -> Result<PlanRevision, String> {
        let _guard = lock_vault(dir)?;
        let key = &self.entry.key;
        if plans_fingerprint(dir, key)? != self.plans_digest {
            return Err("配装库已在其他窗口或进程中变更，请刷新后再保存".into());
        }
        let plans = collect(dir, key, std::mem::take(&mut self.plans), additions)?;
        Ok(PlanRevision {
            plans,
            digest: plans_fingerprint(dir, key)?,
        })
    }
}

fn collect(
    dir: &Path,
    key: &str,
    mut plans: Vec<Plan>,
    additions: &[Plan],
) -> Result<Vec<Plan>, String> {
    plans_path(dir, key)?;
    let previous = plans.len();
    for plan in additions {
        if !plans.contains(plan) {
            plans.push(plan.clone());
        }
    }
    if plans.len() > previous {
        assign_roles(&mut plans);
        write_saved(dir, key, &plans)?;
    }
    Ok(plans)
}

/// 返回单人借装时需排除的装备索引掩码（来自其他英雄已闭锁的主配装）。
/// 批量配装的批内互借不读取此掩码，保持批内自由分配。
pub(crate) fn borrow_reserved(plans: &[Plan], inventory: &Inventory, hero: &Hero) -> Vec<bool> {
    let mut reserved = vec![false; inventory.items.len()];
    let mut indices: Option<HashMap<&str, usize>> = None;
    // 单实例英雄在界面和 MCP 中通常只提供英雄 ID，存档则使用穿戴记录的实例 ID。
    let instance = hero.instance.as_ref().or_else(|| {
        Worn::for_hero(&inventory.worn, hero).and_then(|record| record.instance.as_ref())
    });
    for plan in plans {
        if plan.role != PlanRole::Primary || !plan.borrow_locked {
            continue;
        }
        if plan.hero == hero.id
            && (plan.instance == hero.instance || plan.instance.as_ref() == instance)
        {
            continue;
        }
        let map = indices.get_or_insert_with(|| {
            inventory
                .items
                .iter()
                .enumerate()
                .map(|(i, p)| (p.id.as_str(), i))
                .collect()
        });
        for (slot, id) in plan.pieces.iter().enumerate() {
            if let Some(&idx) = map.get(id.as_str())
                && inventory.items[idx].slot == slot
            {
                reserved[idx] = true;
            }
        }
    }
    reserved
}

fn plans_path(dir: &Path, key: &str) -> Result<PathBuf, String> {
    if !valid_key(key) || !dir.join(format!("{key}.json")).is_file() {
        return Err("库内副本已移除，请重新导入".into());
    }
    Ok(dir.join(format!("{key}.plans")))
}

fn apply_primary(mut plans: Vec<Plan>, mut plan: Plan) -> Vec<Plan> {
    plan.role = PlanRole::Primary;
    let mut primary = None;
    let mut kept = 0;
    plans.retain(|item| {
        if item.role == PlanRole::Primary && item.same_unit(&plan) {
            if primary.is_some() {
                return false;
            }
            primary = Some(kept);
        }
        kept += 1;
        true
    });
    if let Some(i) = primary {
        plans[i] = plan;
    } else {
        plans.push(plan);
    }
    plans
}

#[cfg(test)]
pub(crate) fn save_primary(
    dir: &Path,
    key: &str,
    plans: Vec<Plan>,
    plan: Plan,
) -> Result<Vec<Plan>, String> {
    let plans = apply_primary(plans, plan);
    write_saved(dir, key, &plans)?;
    Ok(plans)
}

pub fn save_primary_checked(
    dir: &Path,
    key: &str,
    expected: Option<&str>,
    plans: Vec<Plan>,
    plan: Plan,
) -> Result<Vec<Plan>, String> {
    let plans = apply_primary(plans, plan);
    write_saved_checked(dir, key, expected, &plans)?;
    Ok(plans)
}

pub fn save_primaries_checked(
    dir: &Path,
    key: &str,
    expected: Option<&str>,
    mut plans: Vec<Plan>,
    additions: Vec<Plan>,
) -> Result<Vec<Plan>, String> {
    for plan in additions {
        plans = apply_primary(plans, plan);
    }
    write_saved_checked(dir, key, expected, &plans)?;
    Ok(plans)
}

#[cfg(test)]
pub(crate) fn save_copy(
    dir: &Path,
    key: &str,
    mut plans: Vec<Plan>,
    mut plan: Plan,
) -> Result<Vec<Plan>, String> {
    plan.role = PlanRole::Copy;
    plan.borrow_locked = false;
    plans.push(plan);
    write_saved(dir, key, &plans)?;
    Ok(plans)
}

pub fn save_copy_checked(
    dir: &Path,
    key: &str,
    expected: Option<&str>,
    mut plans: Vec<Plan>,
    mut plan: Plan,
) -> Result<Vec<Plan>, String> {
    plan.role = PlanRole::Copy;
    plan.borrow_locked = false;
    plans.push(plan);
    write_saved_checked(dir, key, expected, &plans)?;
    Ok(plans)
}

pub fn plans_fingerprint(dir: &Path, key: &str) -> Result<Option<String>, String> {
    if !valid_key(key) {
        return Err("无效的数据源编号".into());
    }
    match fs::read(dir.join(format!("{key}.plans"))) {
        Ok(bytes) => Ok(Some(format!("{:x}", Sha256::digest(&bytes)))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

pub fn write_saved_checked(
    dir: &Path,
    key: &str,
    expected: Option<&str>,
    plans: &[Plan],
) -> Result<(), String> {
    let _guard = lock_vault(dir)?;
    let current = plans_fingerprint(dir, key)?;
    if current.as_deref() != expected {
        return Err("配装库已在其他窗口或进程中变更，请刷新后再保存".into());
    }
    write_saved(dir, key, plans)
}

pub fn write_saved(dir: &Path, key: &str, plans: &[Plan]) -> Result<(), String> {
    let path = plans_path(dir, key)?;
    save_json(&path, &PlanList { plans })
}

#[derive(Serialize, Deserialize)]
struct PlanUndo<R = String, P = Vec<Plan>> {
    revision: R,
    plans: P,
}

fn plan_undo_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.plans.prev"))
}

#[derive(Debug)]
pub struct CloudSyncResult {
    pub entries: Vec<Entry>,
    pub snapshot: Snapshot,
    pub kept_copies: usize,
    pub removed_units: usize,
    pub unequipped_pieces: usize,
    pub stored_units: usize,
    pub stored_items: usize,
}

pub fn loadouts_folder() -> PathBuf {
    crate::app::default_profile_path().with_file_name("gear-loadouts")
}

#[cfg(test)]
fn sync_from_cloud(
    vault_dir: &Path,
    loadouts_dir: &Path,
    cloud_path: &Path,
    previous: Option<&Snapshot>,
    catalog: &Catalog,
) -> Result<CloudSyncResult, String> {
    let snapshot = Snapshot::read_without_local(cloud_path, loadouts_dir, catalog)?;
    replace_inventory(
        vault_dir,
        loadouts_dir,
        snapshot,
        previous,
        catalog,
        Some(cloud_path),
    )
}

pub(super) fn commit_cloud(
    doc: &Value,
    path: &Path,
    previous: Option<&Snapshot>,
    catalog: &Catalog,
) -> Result<CloudSyncResult, String> {
    let loadouts = loadouts_folder();
    let bytes = serde_json::to_vec(doc).map_err(|e| e.to_string())?;
    let snapshot = Snapshot::from_bytes(path, bytes, catalog, Some(&loadouts))?;
    replace_inventory(
        &folder(),
        &loadouts,
        snapshot,
        previous,
        catalog,
        Some(path),
    )
}

fn resolved_plan_config(
    plan: &Plan,
    inventory: &Inventory,
    catalog: &Catalog,
) -> Option<(Accessories, Option<ImprintChoice>)> {
    let mut hero = catalog.heroes.get(&plan.hero)?.clone();
    hero.instance.clone_from(&plan.instance);
    let goal = plan.saved_goal(&hero, inventory);
    let accessories = goal.accessories.resolve(&hero, Some(inventory)).ok()?;
    let imprint = goal
        .selected_imprint(&hero, Some(inventory))
        .map(|bonus| bonus.choice);
    Some((accessories, imprint))
}

fn matches_cloud_plan(
    plan: &Plan,
    cloud_plan: &Plan,
    inventory: Option<&Inventory>,
    catalog: &Catalog,
) -> bool {
    if plan.goal.is_none() && cloud_plan.goal.is_none() {
        return true;
    }
    let Some(inv) = inventory else {
        return false;
    };
    let Some(plan_config) = resolved_plan_config(plan, inv, catalog) else {
        return false;
    };
    let Some(cloud_config) = resolved_plan_config(cloud_plan, inv, catalog) else {
        return false;
    };
    plan_config == cloud_config
}

fn replace_inventory(
    vault_dir: &Path,
    loadouts_dir: &Path,
    mut cloud: Snapshot,
    previous: Option<&Snapshot>,
    catalog: &Catalog,
    cloud_path: Option<&Path>,
) -> Result<CloudSyncResult, String> {
    let new_key = cloud.entry.key.clone();
    let names = roster::HeroNames::new(catalog);
    // 指纹检查与写入共享同一把跨进程锁，网络拉取与解析在锁外完成。
    let _guard = lock_vault(vault_dir)?;
    let mut index = entries(vault_dir)?;
    let active_path = vault_dir.join("active.json");
    let active = storage::read_optional(&active_path)
        .map_err(|e| e.to_string())?
        .map(|bytes| serde_json::from_slice::<String>(&bytes).map_err(|_| "当前数据源记录损坏"))
        .transpose()?;
    let active_entry = match active.as_deref() {
        Some(key) => Some(
            index
                .iter()
                .find(|e| e.key == key)
                .ok_or("当前数据源不在索引中")?,
        ),
        None => index.first(),
    };
    // 未入库的外部文件快照（`bytes` 非空）不属于配装库版本，不参与库内并发校验；
    // 置空后在锁内读取真实的库内当前快照，避免从外部文件直接切云同步时反复误报冲突。
    let previous = previous.filter(|prev| prev.bytes.is_empty());
    if let Some(prev) = previous
        && valid_key(&prev.entry.key)
        && (active_entry.is_none_or(|entry| entry.key != prev.entry.key)
            || plans_fingerprint(vault_dir, &prev.entry.key)? != prev.plans_digest)
    {
        return Err("配装库已在其他窗口或进程中变更，请刷新后再同步".into());
    }
    let loaded_previous = if previous.is_none() {
        active_entry
            .cloned()
            .map(|entry| Snapshot::open_locked(vault_dir, entry, catalog))
            .transpose()?
    } else {
        None
    };
    let previous = previous.or(loaded_previous.as_ref());
    let cloud_units: HashSet<(String, Option<String>)> = cloud
        .inventory
        .iter()
        .flat_map(|inv| &inv.worn)
        .map(|r| {
            (
                names.resolve(&r.hero).unwrap_or(&r.hero).to_owned(),
                r.instance.clone(),
            )
        })
        .collect();
    let same_account = |prev: &Snapshot| {
        // 老数据源没有云端账号标识，仅在实例相交时迁移手动方案。
        if prev.entry.key == new_key {
            return true;
        }
        if let (Some(old), Some(new)) = (&prev.cloud_account, &cloud.cloud_account) {
            return old == new;
        }
        prev.indices
            .keys()
            .any(|id| !id.starts_with('#') && cloud.indices.contains_key(id))
            || prev.inventory.iter().flat_map(|inv| &inv.worn).any(|old| {
                old.instance
                    .as_ref()
                    .is_some_and(|id| !id.starts_with('@') && !id.starts_with("temp:"))
                    && cloud_units.contains(&(
                        names.resolve(&old.hero).unwrap_or(&old.hero).to_owned(),
                        old.instance.clone(),
                    ))
            })
    };
    let checked_key = previous.map(|prev| prev.entry.key.clone());
    let previous = previous.filter(|prev| same_account(prev));
    // 同步前若用户临时切到其他离线导出或另一账号，仍需找回本账号原有 `cloud.json` 以迁移方案并淘汰旧副本。
    let fallback_cloud =
        if cloud_path.is_some() && previous.is_none_or(|prev| prev.entry.name != "cloud.json") {
            let mut found = None;
            for entry in &index {
                if entry.name != "cloud.json"
                    || checked_key.as_deref() == Some(entry.key.as_str())
                    || entry.key == new_key
                {
                    continue;
                }
                if let Ok(candidate) = Snapshot::open_locked(vault_dir, entry.clone(), catalog)
                    && same_account(&candidate)
                {
                    found = Some(candidate);
                    break;
                }
            }
            found
        } else {
            None
        };
    let (previous, extra_cloud) = match (previous, fallback_cloud.as_ref()) {
        (Some(prev), extra) => (Some(prev), extra),
        (None, Some(prior)) => (Some(prior), None),
        (None, None) => (None, None),
    };

    // 仅对同一来源的云同步做归零检查。手动导入允许只包含部分库。
    for old in previous
        .into_iter()
        .chain(extra_cloud)
        .filter(|_| cloud_path.is_some())
    {
        let missing = [
            ("英雄", !old.heroes.is_empty() && cloud.heroes.is_empty()),
            ("装备", !old.indices.is_empty() && cloud.indices.is_empty()),
            (
                "神器",
                !old.artifacts.is_empty() && cloud.artifacts.is_empty(),
            ),
            (
                "配装",
                old.plans.iter().any(|plan| plan.role == PlanRole::Primary)
                    && cloud.imported_plans == 0
                    && cloud
                        .inventory
                        .as_ref()
                        .is_some_and(|inv| inv.items.iter().any(|piece| !piece.owner.is_empty())),
            ),
        ]
        .into_iter()
        .filter_map(|(label, lost)| lost.then_some(label))
        .collect::<Vec<_>>();
        if !missing.is_empty() {
            return Err(format!(
                "云同步未能恢复{}，已保留原库存和配装。请重新采集并同步",
                missing.join("、")
            ));
        }
    }

    let stored_units = cloud
        .inventory
        .as_deref()
        .map_or(0, |inv| inv.worn.iter().filter(|r| r.stored).count());
    let stored_items = cloud
        .inventory
        .as_deref()
        .map_or(0, |inv| inv.items.iter().filter(|p| p.stored).count());

    let mut removed_units = 0usize;
    let mut unequipped_pieces = 0usize;
    let mut merged = std::mem::take(&mut cloud.plans);
    let pending = merged.split_off(cloud.imported_plans);
    assign_roles(&mut merged);
    let mut copies = Vec::new();
    // 同一文件重新入库时，数据源可能已从索引移除，但手动保存的方案仍属于该文件。
    let (mut prev_plans, _) = saved(vault_dir, &new_key)?;
    let same_file_count = prev_plans.len();
    if let Some(prev) = previous {
        if prev.entry.key != new_key {
            prev_plans.extend(saved(vault_dir, &prev.entry.key)?.0);
        }
        if let Some(prior) = extra_cloud
            && prior.entry.key != new_key
            && prior.entry.key != prev.entry.key
        {
            prev_plans.extend(saved(vault_dir, &prior.entry.key)?.0);
        }
        if let Some(prev_inv) = prev.inventory.as_deref() {
            let mut removed_records = Vec::new();
            for record in &prev_inv.worn {
                let hero_id = names
                    .resolve(&record.hero)
                    .map(str::to_owned)
                    .unwrap_or_else(|| record.hero.clone());
                if !cloud_units.contains(&(hero_id, record.instance.clone())) {
                    removed_records.push(record);
                }
            }
            removed_units = removed_records.len();
            if !removed_records.is_empty() {
                unequipped_pieces = prev_inv
                    .items
                    .iter()
                    .filter(|piece| {
                        !piece.owner.is_empty()
                            && removed_records.iter().any(|record| {
                                record.owns(piece)
                                    || (record.instance.is_none()
                                        && catalog
                                            .heroes
                                            .get(&record.hero)
                                            .is_some_and(|hero| hero.matches_export(&piece.owner)))
                            })
                    })
                    .count();
            }
        }
    }
    // 仅保留同一实例、同一组装备的主配装闭锁。跨文件的临时编号不能用来认领装备。
    let locked: HashSet<_> = prev_plans
        .iter()
        .enumerate()
        .filter(|(index, plan)| {
            plan.role == PlanRole::Primary
                && plan.borrow_locked
                && (*index < same_file_count || !plan.pieces.iter().any(|id| id.starts_with('#')))
        })
        .map(|(_, plan)| (&plan.hero, &plan.instance, &plan.pieces))
        .collect();
    for plan in &mut merged {
        plan.borrow_locked = plan.role == PlanRole::Primary
            && locked.contains(&(&plan.hero, &plan.instance, &plan.pieces));
    }
    let cloud_signatures: HashMap<_, _> = merged
        .iter()
        .map(|p| ((&p.hero, &p.instance, &p.pieces), p))
        .collect();
    // 只继承用户方案。穿戴、持有、装备及其属性都来自本次快照。
    for (index, mut plan) in prev_plans.into_iter().enumerate() {
        if plan.role != PlanRole::Copy && plan.goal.is_none() {
            continue;
        }
        plan.role = PlanRole::Copy;
        plan.borrow_locked = false;
        if plan.instance.is_some()
            && !cloud_units.contains(&(plan.hero.clone(), plan.instance.clone()))
        {
            plan.instance = None;
        }
        for (slot, id) in plan.pieces.iter_mut().enumerate() {
            let current = cloud
                .indices
                .get(id)
                .and_then(|&i| cloud.inventory.as_ref()?.items.get(i));
            if current.is_none_or(|piece| {
                piece.slot != slot || (index >= same_file_count && id.starts_with('#'))
            }) {
                id.clear();
            }
        }
        if plan.complete()
            && let Some(cloud_plan) =
                cloud_signatures.get(&(&plan.hero, &plan.instance, &plan.pieces))
            && matches_cloud_plan(&plan, cloud_plan, cloud.inventory.as_deref(), catalog)
        {
            continue;
        }
        plan.stats = None;
        plan.overflow = Overflow::default();
        if plan.complete()
            && let Some(inv) = cloud.inventory.as_deref()
            && let Some(mut hero) = catalog.heroes.get(&plan.hero).cloned()
        {
            hero.instance.clone_from(&plan.instance);
            let goal = plan.saved_goal(&hero, inv);
            if let Ok((stats, overflow)) = goal.preview_panel(
                &hero,
                Some(inv),
                plan.pieces.iter().map(|id| &inv.items[cloud.indices[id]]),
            ) {
                plan.stats = Some(stats);
                plan.overflow = overflow;
            }
        }
        if !copies.contains(&plan) {
            copies.push(plan);
        }
    }
    let mut pending: Vec<_> = pending
        .into_iter()
        .filter(|plan| {
            !(plan.complete()
                && cloud_signatures
                    .get(&(&plan.hero, &plan.instance, &plan.pieces))
                    .is_some_and(|cloud_plan| {
                        matches_cloud_plan(plan, cloud_plan, cloud.inventory.as_deref(), catalog)
                    }))
        })
        .collect();
    drop(cloud_signatures);
    for plan in pending.drain(..) {
        if !merged.contains(&plan) && !copies.contains(&plan) {
            merged.push(plan);
        }
    }
    assign_roles(&mut merged);
    let kept_copies = copies.len();
    merged.append(&mut copies);

    // 旧快照在新索引、方案和当前来源均提交前保持可读。任意一步出错都报告回滚状态。
    let index_path = vault_dir.join("index.json");
    let plans_file = vault_dir.join(format!("{new_key}.plans"));
    let snapshot_file = vault_dir.join(format!("{new_key}.json"));
    let local = loadouts_dir.join(format!("{new_key}.json"));
    let _local_guard =
        storage::lock_writer(&local.with_added_extension("lock")).map_err(|e| e.to_string())?;
    let old_index = storage::read_optional(&index_path).map_err(|e| e.to_string())?;
    let old_plans = storage::read_optional(&plans_file).map_err(|e| e.to_string())?;
    let old_local = storage::read_optional(&local).map_err(|e| e.to_string())?;
    let existed = snapshot_file.try_exists().map_err(|e| e.to_string())?;
    let old_export = cloud_path
        .map(storage::read_optional)
        .transpose()
        .map_err(|e| e.to_string())?
        .flatten();
    let retired = extra_cloud.or(previous).filter(|prev| {
        cloud_path.is_some()
            && prev.entry.key != new_key
            && prev.entry.name == "cloud.json"
            && valid_key(&prev.entry.key)
    });
    // 保持锁顺序为库、当前穿戴、被替换的穿戴。最后一个只在淘汰旧云端文件时需要。
    let _retired_guard = retired
        .map(|prev| {
            storage::lock_writer(&loadouts_dir.join(format!("{}.json.lock", prev.entry.key)))
        })
        .transpose()
        .map_err(|e| e.to_string())?;
    cloud.store_copy(vault_dir, &mut index)?;
    if let Some(prev) = retired {
        index.retain(|entry| entry.key != prev.entry.key);
    }
    let mut changed: Vec<(&Path, Option<&[u8]>)> = Vec::with_capacity(5);
    if !existed {
        changed.push((&snapshot_file, None));
    }
    let commit = (|| -> Result<(), String> {
        write_saved(vault_dir, &new_key, &merged)?;
        changed.push((&plans_file, old_plans.as_deref()));
        save_json(&index_path, &index)?;
        changed.push((&index_path, old_index.as_deref()));
        if let Some(bytes) = &old_local {
            fs::remove_file(&local).map_err(|err| format!("清理本地覆盖失败：{err}"))?;
            changed.push((&local, Some(bytes.as_slice())));
        }
        if let Some(path) = cloud_path {
            storage::replace(path, &cloud.bytes)
                .map_err(|err| format!("保存云端快照失败：{err}"))?;
            changed.push((path, old_export.as_deref()));
        }
        set_active(vault_dir, &cloud.entry)
    })();
    if let Err(mut reason) = commit {
        for (path, old) in changed.into_iter().rev() {
            let restored = match old {
                Some(bytes) => storage::replace(path, bytes),
                None => fs::remove_file(path),
            };
            if let Err(err) = restored {
                reason.push_str(&format!("，回滚 {} 失败：{err}", path.display()));
            }
        }
        return Err(reason);
    }
    if let Some(prev) = retired {
        let key = &prev.entry.key;
        for path in [
            vault_dir.join(format!("{key}.json")),
            vault_dir.join(format!("{key}.plans")),
            plan_undo_path(vault_dir, key),
            loadouts_dir.join(format!("{key}.json")),
        ] {
            if let Err(err) = fs::remove_file(&path)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                log::warn!("云端同步已完成，未能清理 {}：{err}", path.display());
            }
        }
    }
    clear_plan_undo(vault_dir, &new_key);
    cloud.activate(vault_dir, catalog, merged);

    Ok(CloudSyncResult {
        entries: index,
        snapshot: cloud,
        kept_copies,
        removed_units,
        unequipped_pieces,
        stored_units,
        stored_items,
    })
}

pub fn save_plan_undo(dir: &Path, key: &str, revision: &str, plans: &[Plan]) {
    if !valid_key(key) {
        return;
    }
    if let Err(error) = save_json(&plan_undo_path(dir, key), &PlanUndo { revision, plans }) {
        log::warn!("保存配装撤销记录失败：{error}");
        clear_plan_undo(dir, key);
    }
}

pub fn clear_plan_undo(dir: &Path, key: &str) {
    if valid_key(key)
        && let Err(error) = fs::remove_file(plan_undo_path(dir, key))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("清理撤销记录失败：{error}");
    }
}

pub fn undo_plans(
    dir: &Path,
    key: &str,
    revision: &str,
    expected: Option<&str>,
) -> Result<Option<Vec<Plan>>, String> {
    if !valid_key(key) {
        return Ok(None);
    }
    let _guard = lock_vault(dir)?;
    if plans_fingerprint(dir, key)?.as_deref() != expected {
        return Err("配装已被其他窗口修改，未覆盖新版本".into());
    }
    let path = plan_undo_path(dir, key);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let backup =
        serde_json::from_slice::<PlanUndo>(&bytes).map_err(|_| "配装备份损坏，已保留原件")?;
    if backup.revision != revision {
        return Ok(None);
    }
    write_saved(dir, key, &backup.plans)?;
    clear_plan_undo(dir, key);
    Ok(Some(backup.plans))
}

pub fn remove_plan(
    mut plans: Vec<Plan>,
    saved_index: usize,
) -> Result<(Vec<Plan>, Option<Plan>), String> {
    if saved_index >= plans.len() {
        return Err("配装方案不存在".into());
    }
    let removed = plans.remove(saved_index);
    let promoted = if removed.role == PlanRole::Primary {
        plans
            .iter_mut()
            .find(|plan| plan.same_unit(&removed) && plan.role == PlanRole::Copy)
            .map(|plan| {
                plan.role = PlanRole::Primary;
                plan.clone()
            })
    } else {
        None
    };
    Ok((plans, promoted))
}

pub fn promote_plan(mut plans: Vec<Plan>, mut chosen: Plan) -> Result<(Vec<Plan>, Plan), String> {
    let old_primary = plans
        .iter()
        .position(|plan| plan.same_unit(&chosen) && plan.role == PlanRole::Primary);
    let anchor = old_primary
        .or_else(|| plans.iter().position(|plan| plan.same_unit(&chosen)))
        .unwrap_or(plans.len())
        .min(plans.len());
    let previous = old_primary.map(|index| plans.remove(index));
    chosen.role = PlanRole::Primary;
    plans.insert(anchor.min(plans.len()), chosen.clone());
    if let Some(mut old) = previous {
        old.role = PlanRole::Copy;
        old.borrow_locked = false;
        let last = plans
            .iter()
            .rposition(|plan| plan.same_unit(&chosen))
            .map_or(plans.len(), |index| index + 1);
        plans.insert(last, old);
    }
    Ok((plans, chosen))
}

pub fn promote_copy(mut plans: Vec<Plan>, saved_index: usize) -> Result<(Vec<Plan>, Plan), String> {
    if plans.get(saved_index).ok_or("配装方案不存在")?.role != PlanRole::Copy {
        return Err("只有副本可以切换为主配装".into());
    }
    let chosen = plans.remove(saved_index);
    promote_plan(plans, chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_roles_replace_primary_and_promote_first_copy_in_order() {
        let root = std::env::temp_dir().join(format!("e7-plan-roles-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let key = "a".repeat(64);
        save_json(&root.join(format!("{key}.json")), &json!({})).unwrap();
        let plan = |tag: &str, hero: &str| Plan {
            hero: hero.into(),
            instance: None,
            pieces: std::array::from_fn(|index| format!("{tag}-{index}")),
            stats: None,
            overflow: Overflow::default(),
            goal: None,
            role: PlanRole::Primary,
            borrow_locked: false,
        };
        let first = save_primary(&root, &key, Vec::new(), plan("a", "c1001")).unwrap();
        assert_eq!(first[0].role, PlanRole::Primary);
        let with_copy_b = save_copy(&root, &key, first, plan("b", "c1001")).unwrap();
        let with_copy_c = save_copy(&root, &key, with_copy_b, plan("c", "c1001")).unwrap();
        let with_other = save_copy(&root, &key, with_copy_c, plan("x", "c1002")).unwrap();
        assert_eq!(with_other.len(), 4);
        assert_eq!(with_other[1].role, PlanRole::Copy);
        assert_eq!(with_other[2].role, PlanRole::Copy);
        let (switched, chosen) = promote_copy(with_other.clone(), 2).unwrap();
        assert_eq!(chosen.pieces[0], "c-0");
        assert_eq!(switched[0].pieces[0], "c-0");
        assert_eq!(switched[0].role, PlanRole::Primary);
        assert_eq!(switched[1].pieces[0], "b-0");
        assert_eq!(switched[1].role, PlanRole::Copy);
        assert_eq!(switched[2].pieces[0], "a-0");
        assert_eq!(switched[2].role, PlanRole::Copy);
        assert_eq!(switched[3].pieces[0], "x-0");
        assert_eq!(switched[3].role, PlanRole::Copy);
        let (remaining, promoted) = remove_plan(switched, 0).unwrap();
        assert_eq!(promoted.unwrap().pieces[0], "b-0");
        assert_eq!(remaining[0].pieces[0], "b-0");
        assert_eq!(remaining[0].role, PlanRole::Primary);
        assert_eq!(remaining[1].role, PlanRole::Copy);
        let replaced = save_primary(&root, &key, with_other, plan("d", "c1001")).unwrap();
        assert_eq!(replaced.len(), 4);
        assert_eq!(replaced[0].pieces[0], "d-0");
        assert_eq!(replaced[1].pieces[0], "b-0");
        // Duplicate legacy primaries for the same unit are collapsed cleanly.
        let mut dup = replaced.clone();
        dup.push(plan("e", "c1001"));
        let deduped = save_primary(&root, &key, dup, plan("f", "c1001")).unwrap();
        assert_eq!(deduped.len(), 4);
        assert_eq!(deduped[0].pieces[0], "f-0");
        let (remaining, promoted) = remove_plan(replaced, 0).unwrap();
        let promoted = promoted.unwrap();
        assert_eq!(promoted.pieces[0], "b-0");
        assert_eq!(promoted.role, PlanRole::Primary);
        assert_eq!(remaining[0].pieces[0], "b-0");
        assert_eq!(remaining[0].role, PlanRole::Primary);
        assert_eq!(remaining[1].role, PlanRole::Copy);
        assert_eq!(remaining[2].role, PlanRole::Copy);
        let (remaining, removed_copy) = remove_plan(remaining, 1).unwrap();
        assert!(removed_copy.is_none());
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].role, PlanRole::Primary);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn atlas_combines_explicit_and_equipped_heroes_but_excludes_build_targets() {
        let catalog = Catalog::embedded().unwrap();
        let path = std::env::temp_dir().join(format!("e7-atlas-{}.json", std::process::id()));
        let doc = json!({
            "heroes":[{"code":"c1001","id":"first"},{"code":"c1001","id":"second"}],
            "artifacts":[{"code":"efk01","equippedById":"c1002"}],
            "items": SLOT_KEYS.map(|slot| json!({
                "id":slot, "gear":slot, "level":90, "enhance":15, "set":"SpeedSet",
                "main":{"type":"Attack","value":525}, "substats":[], "equippedByName":"Jack-O"
            })),
            "builds":[{"code":"c2188","items":SLOT_KEYS}]
        });
        save_json(&path, &doc).unwrap();
        let result = Snapshot::read(&path, &catalog);
        fs::remove_file(path).unwrap();
        let data = result.unwrap();
        assert_eq!(data.heroes, ["c1001", "c1002", "c1130"]);
        assert_eq!(
            data.heroes,
            roster::imported(&catalog, data.inventory.as_deref().unwrap())
        );
        assert_eq!(data.atlas.len(), catalog.heroes.len());
        assert_eq!(data.atlas[..data.heroes.len()], data.heroes);
        assert!(data.plans.iter().any(|plan| plan.hero == "c2188"));
        assert!(data.plans.iter().any(|plan| plan.hero == "c1130"));
    }

    #[test]
    fn atlas_and_outfits_prefer_hero_ids_and_share_unique_wearers() {
        let catalog = Catalog::embedded().unwrap();
        let path = std::env::temp_dir().join(format!("e7-wearers-{}.json", std::process::id()));
        let doc = json!({
            "heroes":[{"id":"c1005","name":"Mercedes"},{"code":"c1130","id":"jack"}],
            "items": [
                {"id":"weapon", "gear":"Weapon", "level":90, "enhance":15, "set":"SpeedSet",
                    "main":{"type":"Attack","value":525}, "substats":[], "equippedByName":"Jack-O"},
                {"id":"hat", "gear":"Helmet", "level":90, "enhance":15, "set":"SpeedSet",
                    "main":{"type":"Health","value":100}, "substats":[], "equippedById":"c1005",
                    "equippedByName":"Mercedes"}
            ]
        });
        save_json(&path, &doc).unwrap();
        let result = Snapshot::read(&path, &catalog);
        fs::remove_file(path).unwrap();
        let data = result.unwrap();
        assert_eq!(data.heroes, ["c1005", "c1130"]);
        assert_eq!(
            data.heroes,
            roster::imported(&catalog, data.inventory.as_deref().unwrap())
        );
        assert_eq!(data.plans.len(), 2);
        assert!(
            data.plans
                .iter()
                .any(|plan| plan.hero == "c1005" && plan.pieces[1] == "hat")
        );
        assert!(
            data.plans
                .iter()
                .any(|plan| plan.instance.as_deref() == Some("jack") && plan.pieces[0] == "weapon")
        );
    }

    #[test]
    fn imported_outfits_are_complete_instance_scoped_and_idempotent() {
        let catalog = Catalog::embedded().unwrap();
        let root = std::env::temp_dir().join(format!("e7-worn-vault-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let file = root.join("source.txt");
        let mut items = Vec::new();
        for owner in ["a", "b", "partial", "ambiguous"] {
            for slot in SLOT_KEYS
                .into_iter()
                .take(if owner == "partial" { 5 } else { 6 })
            {
                items.push(
                    json!({"id":format!("{owner}-{slot}"),"gear":slot,"set":"SpeedSet",
                    "level":90,"enhance":15,"main":{"type":"Attack","value":525},
                    "substats":[],"equippedById":owner}),
                );
            }
        }
        let mut duplicate = items.last().unwrap().clone();
        duplicate["id"] = json!("extra");
        items.push(duplicate);
        let ids = SLOT_KEYS.map(|slot| format!("a-{slot}"));
        let equipment = SLOT_KEYS
            .map(|slot| (slot, format!("b-{slot}")))
            .into_iter()
            .collect::<HashMap<_, _>>();
        let doc = json!({"items":items,"heroes":[
            {"code":"c1002","id":"a","artifact":"efk01","artifactLevel":0,"builds":[{"items":ids}]},
            {"code":"c1002","id":"b","artifact":"efk01","artifactLevel":30},
            {"code":"c1001","id":"partial"},{"code":"c1001","id":"ambiguous"},
            {"code":"c1001","id":"explicit","equipment":equipment}
        ]});
        fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
        let snapshot = Snapshot::read(&file, &catalog).unwrap();
        snapshot.store(&root).unwrap();
        snapshot.store(&root).unwrap();
        let reopened = Snapshot::open(&root, snapshot.entry.clone(), &catalog).unwrap();
        fs::remove_dir_all(root).unwrap();
        assert_eq!(snapshot.plans, reopened.plans);
        assert_eq!(snapshot.heroes.len(), 2);
        assert_eq!(snapshot.plans.iter().filter(|p| p.complete()).count(), 3);
        assert!(
            snapshot
                .plans
                .iter()
                .any(|p| p.instance.as_deref() == Some("partial") && !p.complete())
        );
    }

    #[test]
    fn previous_plans_load_without_synthesizing_overflow() {
        let plan: Plan = serde_json::from_value(json!({"hero":"c1001", "pieces":SLOT_KEYS,
            "stats":[100.,100.,100.,100.,100.,350.,0.,0.]}))
        .unwrap();
        assert_eq!(plan.overflow, Overflow::default());
        assert_eq!(plan.stats.unwrap()[4], 100.);
    }

    #[test]
    fn source_order_survives_missing_selection_and_failed_deletion() {
        let root = std::env::temp_dir().join(format!("e7-source-order-{}", std::process::id()));
        let current = Entry {
            key: "a".repeat(64),
            name: "a.json".into(),
        };
        let other = Entry {
            key: "b".repeat(64),
            name: "b.json".into(),
        };
        save_json(&root.join("index.json"), &[&current, &other, &current]).unwrap();
        let order = move_source(&root, &other.key, true).unwrap();
        assert_eq!(order.len(), 2);
        assert_eq!(last_source(&root, &order).as_ref(), Some(&current));
        let blocked = root.join(format!("{}.json", current.key));
        fs::create_dir(&blocked).unwrap();
        assert!(remove_source(&root, &current.key).is_err());
        assert_eq!(entries(&root).unwrap(), order);
        assert_eq!(last_source(&root, &order), Some(current.clone()));
        fs::remove_dir(blocked).unwrap();
        let left = remove_source(&root, &current.key).unwrap();
        assert_eq!(last_source(&root, &left).as_ref(), Some(&other));
        assert!(remove_source(&root, &other.key).unwrap().is_empty());
        assert!(!root.join("active.json").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_one_writer_can_commit_a_given_revision() {
        let root = std::env::temp_dir().join(format!("e7-cas-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let key = "b".repeat(64);
        fs::write(root.join(format!("{key}.json")), b"{}").unwrap();
        let start = std::sync::Barrier::new(12);
        std::thread::scope(|scope| {
            let writers: Vec<_> = (0..12)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        write_saved_checked(&root, &key, None, &[])
                    })
                })
                .collect();
            let successes = writers
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .filter(Result::is_ok)
                .count();
            assert_eq!(successes, 1);
        });
        assert_eq!(
            fs::read(root.join(format!("{key}.plans"))).unwrap(),
            br#"{"plans":[]}"#
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn retired_sort_is_ignored_only_in_saved_plans() {
        let root = std::env::temp_dir().join(format!("e7-legacy-plan-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let legacy = json!({"low_cost":true, "minimum":[0,0,0,180,0,0,0,0]});
        let plans = json!([{"hero":"c1001","pieces":SLOT_KEYS,"goal":legacy}]);
        let key = "a".repeat(64);
        save_json(&root.join(format!("{key}.plans")), &plans).unwrap();
        let result = saved(&root, &key);
        fs::remove_dir_all(root).unwrap();
        let (plans, _) = result.unwrap();
        assert_eq!(plans[0].goal.as_ref().unwrap().minimum[3], 180.);
        assert!(
            serde_json::to_value(&plans).unwrap()[0]["goal"]
                .get("low_cost")
                .is_none()
        );
        assert!(serde_json::from_value::<Goal>(legacy).is_err());
        assert!(serde_json::from_value::<Goal>(json!({"typo":true})).is_err());
    }

    #[test]
    fn vault_preserves_all_four_libraries_and_deduplicates_imports() {
        let catalog = Catalog::embedded().unwrap();
        let root = std::env::temp_dir().join(format!(
            "e7-vault-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("inventory.txt");
        let ids = SLOT_KEYS.map(|slot| format!("id-{slot}"));
        let items:Vec<_>=SLOT_KEYS.iter().enumerate().map(|(index,slot)|json!({"id":ids[index],"ingameId":index+101,"gear":slot,"set":"SpeedSet","level":90,"enhance":15,"main":{"type":"Attack","value":525},"substats":[]})).collect();
        let doc = json!({"heroes":[{"code":"c1001","id":"temp:c1001","temporary":true,"artifact":"efk01"},{"code":"c1001","artifact":"ef101","artifactLevel":0,"builds":[
            {"items":ids,"atk":2200,"hp":15000,"def":900,"spd":180,"cr":112.5,"cd":400,"eff":11,"res":0,"dac":0.33},
            {"items":["bad"]}]}],"items":items,"artifacts":[{"id":"loose","code":"ef101","level":"0","limitBreak":0}]});
        fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
        let data = Snapshot::read(&file, &catalog).unwrap();
        assert_eq!(data.heroes, ["c1001"]);
        assert_eq!(data.indices.len(), 6);
        assert_eq!(data.artifacts.len(), 2);
        assert_eq!(data.artifacts[0].level, Some(0));
        assert_eq!(data.artifacts[0].limit_break, Some(0));
        assert_eq!(data.artifacts[1].limit_break, None);
        assert_eq!(data.artifacts[1].level, Some(0));
        assert_eq!(data.plans.len(), 2);
        assert!(!data.plans[1].complete());
        assert!(data.plans[1].pieces.iter().all(String::is_empty));
        assert_eq!(&data.plans[0].stats.unwrap()[4..6], &[100., 350.]);
        assert_eq!(
            data.plans[0].overflow,
            Overflow {
                crit_rate: 12.5,
                crit_damage: 50.,
                dual_attack: 3.
            }
        );
        assert_eq!(data.skipped, 1);
        assert!(entries(&root).unwrap().is_empty());
        data.store(&root).unwrap();
        data.store(&root).unwrap();
        assert_eq!(entries(&root).unwrap().len(), 1);
        let mut saved = data.plans[0].clone();
        saved.stats = Some([100., 100., 100., 100., 100., 350., 0., 0., 0.]);
        saved.overflow.dual_attack = 0.;
        saved.goal = Some(Goal::default());
        let written = collect(
            &root,
            &data.entry.key,
            vec![data.plans[1].clone()],
            std::slice::from_ref(&saved),
        )
        .unwrap();
        collect(&root, &data.entry.key, written, &[saved]).unwrap();
        fs::remove_file(&file).unwrap();
        let reopened = Snapshot::open(&root, data.entry.clone(), &catalog).unwrap();
        assert_eq!(reopened.plans.len(), 2);
        assert_eq!(reopened.plans[1].stats.unwrap()[8], BASE_DUAL);
        assert_eq!(reopened.plans[1].overflow.crit_rate, 12.5);
        assert_eq!(reopened.plans[1].overflow.crit_damage, 50.);
        assert_eq!(reopened.artifacts.len(), 2);
        assert_eq!(reopened.inventory.unwrap().items.len(), 6);
        let legacy = json!([{"hero":"c1001", "pieces":ids,
            "stats":[100.,100.,100.,100.,109.,367.,0.,0.]}]);
        fs::write(
            root.join(format!("{}.plans", data.entry.key)),
            serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();
        let reopened = Snapshot::open(&root, data.entry.clone(), &catalog).unwrap();
        assert_eq!(&reopened.plans[0].stats.unwrap()[4..=5], &[100., 350.]);
        assert_eq!(reopened.plans[0].overflow.crit_rate, 9.);
        assert_eq!(reopened.plans[0].overflow.crit_damage, 17.);
        fs::write(&file, br#"{"heroes":[{"name":"Jack-O"}]}"#).unwrap();
        let heroes = Snapshot::read(&file, &catalog).unwrap();
        assert_eq!(heroes.heroes, ["c1130"]);
        assert!(
            heroes.inventory.is_none() && heroes.artifacts.is_empty() && heroes.plans.is_empty()
        );
        heroes.store(&root).unwrap();
        assert_eq!(entries(&root).unwrap().len(), 2);
        remember_source(&root, &heroes.entry).unwrap();
        let ordered = move_source(&root, &data.entry.key, true).unwrap();
        assert_eq!(last_source(&root, &ordered).unwrap(), heroes.entry);
        remember_source(&root, &data.entry).unwrap();
        assert_eq!(ordered[0].key, data.entry.key);
        assert_eq!(ordered, entries(&root).unwrap());
        assert!(remove_source(&root, "../inventory").is_err());
        remove_source(&root, &data.entry.key).unwrap();
        assert_eq!(entries(&root).unwrap(), std::slice::from_ref(&heroes.entry));
        assert_eq!(
            last_source(&root, &entries(&root).unwrap()).unwrap(),
            heroes.entry
        );
        assert!(file.exists() && !root.join(format!("{}.json", data.entry.key)).exists());
        data.store(&root).unwrap();
        let restored = Snapshot::open(&root, data.entry, &catalog).unwrap();
        assert_eq!(restored.plans.len(), 3);
        assert_eq!(restored.atlas.len(), catalog.heroes.len());
        assert_eq!(restored.heroes, ["c1001"]);
        fs::write(&file, b"{}").unwrap();
        assert!(Snapshot::read(&file, &catalog).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn new_import_rebuilds_inventory_and_rechecks_saved_equipment() {
        let root = std::env::temp_dir().join(format!("e7-latest-import-{}", std::process::id()));
        let vault = root.join("vault");
        let loadouts = root.join("local");
        let path = root.join("gear.txt");
        let catalog = Catalog::embedded().unwrap();
        let rows = SLOT_KEYS.map(|slot| json!({"gear":slot, "ingameId":slot,
            "main":{"type":"Attack","value":500}, "level":85,"enhance":15,"set":"SpeedSet","substats":[]}));
        let mut doc =
            json!({"heroes":[{"id":"a","code":"c1001"},{"id":"b","code":"c1002"}],"items":rows});
        let read = |data: &Value| {
            Snapshot::from_bytes(
                &path,
                serde_json::to_vec(data).unwrap(),
                &catalog,
                Some(&loadouts),
            )
        };
        let first = read(&doc).unwrap();
        let mut saved = Plan {
            hero: "c1001".into(),
            instance: Some("a".into()),
            pieces: SLOT_KEYS.map(String::from),
            stats: Some([999.; 9]),
            overflow: Default::default(),
            goal: Some(Goal::default()),
            role: PlanRole::Copy,
            borrow_locked: false,
        };
        let mut first = replace_inventory(&vault, &loadouts, first, None, &catalog, None)
            .unwrap()
            .snapshot;
        first.plans.push(saved.clone());
        write_saved(&vault, &first.entry.key, &first.plans).unwrap();
        doc["heroes"].as_array_mut().unwrap().pop();
        doc["items"][0]["main"]["value"] = json!(525);
        let latest =
            replace_inventory(&vault, &loadouts, read(&doc).unwrap(), None, &catalog, None)
                .unwrap()
                .snapshot;
        assert_eq!(latest.heroes, ["c1001"]);
        assert_eq!(
            latest.inventory.as_ref().unwrap().items[0].main.amount,
            525.
        );
        assert!(latest.plans[0].stats.is_some());
        assert_ne!(latest.plans[0].stats, saved.stats);
        doc["items"].as_array_mut().unwrap().remove(0);
        let latest =
            replace_inventory(&vault, &loadouts, read(&doc).unwrap(), None, &catalog, None)
                .unwrap()
                .snapshot;
        assert_eq!(latest.indices.len(), 5);
        saved.pieces[0].clear();
        saved.stats = None;
        assert_eq!(latest.plans, [saved]);
        let again = replace_inventory(&vault, &loadouts, read(&doc).unwrap(), None, &catalog, None)
            .unwrap()
            .snapshot;
        assert_eq!(again.plans, latest.plans);
        assert!(!again.plans[0].complete());
        assert_eq!(again.plans[0].missing_label(), "装备失效");
        doc["items"][1]["ingameId"] = doc["items"][0]["ingameId"].clone();
        assert!(read(&doc).is_err());
        assert_eq!(
            last_source(&vault, &entries(&vault).unwrap()),
            Some(again.entry)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cloud_sync_overwrites_primaries_keeps_copies_and_unequips_removed_units() {
        let catalog = Catalog::embedded().unwrap();
        let root = std::env::temp_dir().join(format!(
            "e7-cloud-sync-vault-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let vault_dir = root.join("vault");
        let loadouts_dir = root.join("loadouts");
        fs::create_dir_all(&vault_dir).unwrap();
        fs::create_dir_all(&loadouts_dir).unwrap();

        let make_set = |tag: &str, owner: Option<&str>| -> Vec<Value> {
            SLOT_KEYS
                .iter()
                .map(|slot| {
                    let mut item = json!({
                        "id": format!("{tag}-{slot}"),
                        "gear": slot,
                        "level": 90,
                        "enhance": 15,
                        "set": "SpeedSet",
                        "main": {"type": "Attack", "value": 525},
                        "substats": []
                    });
                    if let Some(o) = owner {
                        item["equippedById"] = json!(o);
                    }
                    item
                })
                .collect()
        };

        // Previous local vault snapshot ("cloud.json"):
        // - c1001 ("h1") wears set "a"
        // - c1123 ("m1") wears set "b", c1123 ("m2") wears set "c" (will be deleted in cloud!)
        // - c1002 ("s1") wears set "d" (will be deleted in cloud!)
        let mut prev_items = Vec::new();
        prev_items.extend(make_set("a", Some("h1")));
        prev_items.extend(make_set("b", Some("m1")));
        prev_items.extend(make_set("c", Some("m2")));
        prev_items.extend(make_set("d", Some("s1")));
        prev_items.extend(make_set("e", None));
        let prev_doc = json!({
            "heroes": [
                {"code": "c1001", "id": "h1"},
                {"code": "c1123", "id": "m1"},
                {"code": "c1123", "id": "m2"},
                {"code": "c1002", "id": "s1"}
            ],
            "items": prev_items
        });
        let prev_path = root.join("cloud.json");
        save_json(&prev_path, &prev_doc).unwrap();
        let mut prev_snap = Snapshot::read(&prev_path, &catalog).unwrap();
        prev_snap.entry.name = "cloud.json".into();
        prev_snap.store(&vault_dir).unwrap();
        let old_key = prev_snap.entry.key.clone();
        let mut prev_plans = prev_snap.plans.clone();
        // Add a local copy for c1001 (survives, with 1 sold piece cleared!),
        // a copy whose all 6 pieces were sold, a copy for deleted m2,
        // and a simulation copy for unowned c1130 (preserved).
        let mut partial_sold_pieces = SLOT_KEYS.map(|s| format!("b-{s}"));
        partial_sold_pieces[0] = "sold-weapon".into();
        prev_plans.push(Plan {
            hero: "c1001".into(),
            instance: Some("h1".into()),
            pieces: partial_sold_pieces,
            stats: None,
            overflow: Overflow::default(),
            goal: Some(Goal::default()),
            role: PlanRole::Copy,
            borrow_locked: false,
        });
        prev_plans.push(Plan {
            hero: "c1001".into(),
            instance: Some("h1".into()),
            pieces: SLOT_KEYS.map(|s| format!("sold-{s}")),
            stats: None,
            overflow: Overflow::default(),
            goal: Some(Goal::default()),
            role: PlanRole::Copy,
            borrow_locked: false,
        });
        prev_plans.push(Plan {
            hero: "c1123".into(),
            instance: Some("m2".into()),
            pieces: SLOT_KEYS.map(|s| format!("c-{s}")),
            stats: None,
            overflow: Overflow::default(),
            goal: Some(Goal::default()),
            role: PlanRole::Copy,
            borrow_locked: false,
        });
        prev_plans.push(Plan {
            hero: "c1130".into(),
            instance: None,
            pieces: SLOT_KEYS.map(|s| format!("e-{s}")),
            stats: None,
            overflow: Overflow::default(),
            goal: Some(Goal::default()),
            role: PlanRole::Copy,
            borrow_locked: false,
        });
        write_saved(&vault_dir, &old_key, &prev_plans).unwrap();
        remember_source(&vault_dir, &prev_snap.entry).unwrap();
        prev_snap.activate(&vault_dir, &catalog, prev_plans);

        // New cloud snapshot:
        // - c1001 ("h1") swapped to set "e"
        // - c1123 ("m1") still wears set "b"; m2 REMOVED!
        // - c1002 ("s1") REMOVED!
        // - c1118 ("w1") is in warehouse ("storage": true)!
        // - set "a" moved to equipment storage ("storage": true)!
        let mut cloud_items = Vec::new();
        for mut item in make_set("a", None) {
            item["storage"] = json!(true);
            cloud_items.push(item);
        }
        cloud_items.extend(make_set("b", Some("m1")));
        cloud_items.extend(make_set("c", None));
        cloud_items.extend(make_set("d", None));
        cloud_items.extend(make_set("e", Some("h1")));
        let cloud_doc = json!({
            "heroes": [
                {"code": "c1001", "id": "h1"},
                {"code": "c1123", "id": "m1"},
                {"code": "c1118", "id": "w1", "storage": true}
            ],
            "items": cloud_items
        });
        save_json(&prev_path, &cloud_doc).unwrap();

        let index_before = fs::read(vault_dir.join("index.json")).unwrap();
        let plans_file = vault_dir.join(format!("{old_key}.plans"));
        let good = fs::read(&plans_file).unwrap();
        fs::write(&plans_file, b"{").unwrap();
        assert!(sync_from_cloud(&vault_dir, &loadouts_dir, &prev_path, None, &catalog).is_err());
        assert_eq!(fs::read(&plans_file).unwrap(), b"{");
        assert_eq!(
            fs::read(vault_dir.join("index.json")).unwrap(),
            index_before
        );
        fs::write(&plans_file, &good).unwrap();
        // 当前来源文件被系统占用时，测试真正进入提交后失败的回滚路径。
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let active = vault_dir.join("active.json");
            let before = fs::read(&active).unwrap();
            let locked = fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&active)
                .unwrap();
            let candidate =
                Snapshot::read_without_local(&prev_path, &loadouts_dir, &catalog).unwrap();
            let previous_export = root.join("previous-export.json");
            save_json(&previous_export, &prev_doc).unwrap();
            let result = replace_inventory(
                &vault_dir,
                &loadouts_dir,
                candidate,
                None,
                &catalog,
                Some(&previous_export),
            );
            drop(locked);
            assert_eq!(
                serde_json::from_slice::<Value>(&fs::read(previous_export).unwrap()).unwrap(),
                prev_doc
            );
            assert!(result.is_err());
            assert_eq!(fs::read(&active).unwrap(), before);
            assert_eq!(fs::read(&plans_file).unwrap(), good);
            assert_eq!(
                fs::read(vault_dir.join("index.json")).unwrap(),
                index_before
            );
            let attempted = format!("{:x}", Sha256::digest(fs::read(&prev_path).unwrap()));
            assert!(!vault_dir.join(format!("{attempted}.json")).exists());
            assert!(!vault_dir.join(format!("{attempted}.plans")).exists());
        }
        // 未传上次快照时，仍从当前来源保留副本。
        let result =
            sync_from_cloud(&vault_dir, &loadouts_dir, &prev_path, None, &catalog).unwrap();

        assert_eq!(result.removed_units, 2); // m2 + s1
        assert_eq!(result.unequipped_pieces, 12); // set c + set d
        assert_eq!(result.kept_copies, 4);
        assert!(
            result
                .snapshot
                .plans
                .iter()
                .any(|p| p.role == PlanRole::Copy
                    && p.pieces.iter().all(String::is_empty)
                    && p.stats.is_none())
        );
        assert_eq!(result.stored_units, 1); // c1118 warehouse hero
        assert_eq!(result.stored_items, 6); // set a in equip_storage
        assert_eq!(result.entries.len(), 1); // replaced old cloud.json entry
        assert_ne!(result.snapshot.entry.key, old_key);

        let inv = result.snapshot.inventory.as_deref().unwrap();
        // Deleted m2 and s1's gear must be unequipped!
        assert!(
            inv.items
                .iter()
                .filter(|p| p.id.starts_with("c-") || p.id.starts_with("d-"))
                .all(|p| p.owner.is_empty())
        );
        // c1001 follows cloud (set e).
        assert!(
            inv.items
                .iter()
                .filter(|p| p.id.starts_with("e-"))
                .all(|p| p.owner == "h1")
        );
        // c1118 is marked stored!
        assert!(
            inv.worn
                .iter()
                .any(|w| w.hero == "c1118" && w.instance.as_deref() == Some("w1") && w.stored)
        );
        // c1001 primary is overwritten with cloud (set e), copy has sold slot 0 cleared and slots 1..6 preserved!
        assert!(result.snapshot.plans.iter().any(|p| {
            p.hero == "c1001" && p.role == PlanRole::Primary && p.pieces[0] == "e-Weapon"
        }));
        assert!(result.snapshot.plans.iter().any(|p| {
            p.hero == "c1001"
                && p.role == PlanRole::Copy
                && p.pieces[0].is_empty()
                && p.pieces[1] == "b-Helmet"
        }));
        // A saved plan for m2 may remain, but cannot claim the removed instance.
        assert!(
            !result
                .snapshot
                .plans
                .iter()
                .any(|p| p.hero == "c1123" && p.instance.as_deref() == Some("m2"))
        );
        // Unowned simulation copy (c1130) preserved!
        assert!(
            result
                .snapshot
                .plans
                .iter()
                .any(|p| p.hero == "c1130" && p.role == PlanRole::Copy)
        );

        // 相同实例编号也不能把上一账号的手动方案带到另一账号。
        let mut current = result.snapshot.clone();
        current.cloud_account = Some("first".into());
        let mut other = cloud_doc;
        other["cloudAccount"] = json!("another");
        let next = Snapshot::from_bytes(
            &prev_path,
            serde_json::to_vec(&other).unwrap(),
            &catalog,
            Some(&loadouts_dir),
        )
        .unwrap();
        let switched = replace_inventory(
            &vault_dir,
            &loadouts_dir,
            next,
            Some(&current),
            &catalog,
            Some(&prev_path),
        )
        .unwrap();
        assert_eq!(switched.kept_copies, 0);
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&prev_path).unwrap()).unwrap(),
            other
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cloud_sync_ignores_external_non_vault_snapshot_but_rejects_stale_vault_snapshot() {
        let catalog = Catalog::embedded().unwrap();
        let root = std::env::temp_dir().join(format!(
            "e7-vault-ext-cloud-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let vault_dir = root.join("vault");
        let loadouts_dir = root.join("loadouts");
        fs::create_dir_all(&root).unwrap();

        let make_doc = |id: &str, atk: u64| {
            json!({
                "cloudAccount": "test-account",
                "heroes": [{"name": "c1001", "id": "@inst:1"}],
                "items": [{
                    "ingameId": id,
                    "gear": "Weapon",
                    "rank": "Epic",
                    "set": "SpeedSet",
                    "enhance": 15,
                    "level": 90,
                    "main": {"type": "Attack", "value": atk},
                    "substats": [{"type": "Speed", "value": 10}],
                    "equippedById": "@inst:1",
                    "equippedByName": "c1001"
                }]
            })
        };
        let ext_path = root.join("baili-export.json");
        fs::write(
            &ext_path,
            serde_json::to_vec(&make_doc("ext-1", 500)).unwrap(),
        )
        .unwrap();
        let external = Snapshot::read(&ext_path, &catalog).unwrap();
        assert!(!external.bytes.is_empty());

        // 1. 外部文件尚未入库（空配装库）时，传入外部快照不应触发并发误报
        let cloud_path = root.join("cloud.json");
        let first_cloud = Snapshot::from_bytes(
            &cloud_path,
            serde_json::to_vec(&{
                let mut doc = make_doc("cld-1", 525);
                doc["artifacts"] = json!([{"code":"ef101", "id":"a1", "level":15}]);
                doc
            })
            .unwrap(),
            &catalog,
            Some(&loadouts_dir),
        )
        .unwrap();
        let synced = replace_inventory(
            &vault_dir,
            &loadouts_dir,
            first_cloud,
            Some(&external),
            &catalog,
            Some(&cloud_path),
        )
        .unwrap();
        assert!(synced.snapshot.bytes.is_empty());

        assert_eq!(synced.snapshot.artifacts.len(), 1);
        let saved = fs::read(&cloud_path).unwrap();
        for (field, label) in [
            ("heroes", "英雄"),
            ("items", "装备"),
            ("artifacts", "神器"),
            ("plans", "配装"),
        ] {
            let mut partial =
                Snapshot::from_bytes(&cloud_path, saved.clone(), &catalog, Some(&loadouts_dir))
                    .unwrap();
            match field {
                "heroes" => partial.heroes.clear(),
                "items" => partial.indices.clear(),
                "artifacts" => partial.artifacts.clear(),
                _ => {
                    partial.plans.clear();
                    partial.imported_plans = 0;
                }
            }
            let error = replace_inventory(
                &vault_dir,
                &loadouts_dir,
                partial,
                Some(&synced.snapshot),
                &catalog,
                Some(&cloud_path),
            )
            .err()
            .unwrap();
            assert!(error.contains(label), "{error}");
            assert_eq!(fs::read(&cloud_path).unwrap(), saved);
        }

        // 2. 真正的库内快照在外部被改过 .plans 后，并发校验仍必须生效
        let stale_vault = synced.snapshot;
        let mut modified = stale_vault.plans.clone();
        modified.push(Plan {
            hero: "c1001".into(),
            instance: Some("@inst:1".into()),
            pieces: std::array::from_fn(|i| format!("ext-{i}")),
            stats: None,
            overflow: Default::default(),
            goal: None,
            role: PlanRole::Copy,
            borrow_locked: false,
        });
        write_saved(&vault_dir, &stale_vault.entry.key, &modified).unwrap();
        let second_cloud = Snapshot::from_bytes(
            &cloud_path,
            serde_json::to_vec(&make_doc("cld-2", 525)).unwrap(),
            &catalog,
            Some(&loadouts_dir),
        )
        .unwrap();
        let err = replace_inventory(
            &vault_dir,
            &loadouts_dir,
            second_cloud,
            Some(&stale_vault),
            &catalog,
            Some(&cloud_path),
        )
        .unwrap_err();
        assert!(err.contains("已在其他窗口或进程中变更"), "{err}");

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cloud_sync_overwrites_identical_goal_plans_without_spawning_duplicate_copies() {
        let catalog = Catalog::embedded().unwrap();
        let root = std::env::temp_dir().join(format!(
            "e7-cloud-sync-dedup-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let vault_dir = root.join("vault");
        let loadouts_dir = root.join("loadouts");
        fs::create_dir_all(&vault_dir).unwrap();
        fs::create_dir_all(&loadouts_dir).unwrap();

        let pieces = SLOT_KEYS.map(|slot| format!("gear-{slot}"));
        let items: Vec<Value> = SLOT_KEYS
            .iter()
            .map(|slot| {
                json!({
                    "id": format!("gear-{slot}"),
                    "gear": slot,
                    "level": 90,
                    "enhance": 15,
                    "set": "HealthSet",
                    "main": {"type": "HealthPercent", "value": 65},
                    "substats": [{"type": "Speed", "value": 8}],
                    "equippedById": "unit-1"
                })
            })
            .collect();
        let doc = json!({
            "heroes": [{
                "code": "c1002",
                "id": "unit-1",
                "artifact": "ef101",
                "artifactLevel": 30,
                "exclusiveEquipment": "exc100201",
                "exclusiveValue": 14,
                "imprint": {"mode": "self", "grade": "SSS"}
            }],
            "items": items
        });
        let cloud_path = root.join("cloud.json");
        save_json(&cloud_path, &doc).unwrap();

        let first = sync_from_cloud(&vault_dir, &loadouts_dir, &cloud_path, None, &catalog)
            .unwrap()
            .snapshot;
        assert_eq!(first.plans.len(), 1);
        assert_eq!(first.plans[0].role, PlanRole::Primary);

        // 本地通过智能配装穿戴或存为备选后，方案带有完整 goal（含相同配饰与阵型）。
        let identical_goal = Goal {
            minimum: [0., 25000., 0., 180., 0., 0., 0., 0., 0.],
            accessories: Accessories {
                artifact: Some("ef101".into()),
                level: Some(30),
                exclusive_value: Some(14),
                ..Default::default()
            },
            imprint: Some(ImprintChoice {
                team: false,
                grade: 7,
            }),
            ..Default::default()
        };
        let different_artifact_goal = Goal {
            accessories: Accessories {
                artifact: Some(String::new()),
                level: None,
                exclusive_value: Some(14),
                ..Default::default()
            },
            imprint: Some(ImprintChoice {
                team: false,
                grade: 7,
            }),
            ..Default::default()
        };
        let different_imprint_goal = Goal {
            accessories: identical_goal.accessories.clone(),
            imprint: Some(ImprintChoice {
                team: true,
                grade: 7,
            }),
            ..Default::default()
        };
        let different_exclusive_goal = Goal {
            accessories: Accessories {
                exclusive_value: Some(12),
                ..identical_goal.accessories.clone()
            },
            imprint: identical_goal.imprint,
            ..Default::default()
        };

        let saved_plans = vec![
            Plan {
                hero: "c1002".into(),
                instance: Some("unit-1".into()),
                pieces: pieces.clone(),
                stats: first.plans[0].stats,
                overflow: first.plans[0].overflow,
                goal: Some(identical_goal.clone()),
                role: PlanRole::Primary,
                borrow_locked: true,
            },
            Plan {
                hero: "c1002".into(),
                instance: Some("unit-1".into()),
                pieces: pieces.clone(),
                stats: first.plans[0].stats,
                overflow: first.plans[0].overflow,
                goal: Some(identical_goal),
                role: PlanRole::Copy,
                borrow_locked: false,
            },
            Plan {
                hero: "c1002".into(),
                instance: Some("unit-1".into()),
                pieces: pieces.clone(),
                stats: None,
                overflow: Overflow::default(),
                goal: Some(different_artifact_goal),
                role: PlanRole::Copy,
                borrow_locked: false,
            },
            Plan {
                hero: "c1002".into(),
                instance: Some("unit-1".into()),
                pieces: pieces.clone(),
                stats: None,
                overflow: Overflow::default(),
                goal: Some(different_imprint_goal),
                role: PlanRole::Copy,
                borrow_locked: false,
            },
            Plan {
                hero: "c1002".into(),
                instance: Some("unit-1".into()),
                pieces: pieces.clone(),
                stats: None,
                overflow: Overflow::default(),
                goal: Some(different_exclusive_goal),
                role: PlanRole::Copy,
                borrow_locked: false,
            },
        ];
        write_saved(&vault_dir, &first.entry.key, &saved_plans).unwrap();
        let mut active = first;
        active.activate(&vault_dir, &catalog, saved_plans);

        // 1. 同一快照再次云同步：与云端配置完全一致的主配装与备选应直接覆盖去重，仅保留 3 套配置不同的备选。
        let resynced = sync_from_cloud(
            &vault_dir,
            &loadouts_dir,
            &cloud_path,
            Some(&active),
            &catalog,
        )
        .unwrap();
        assert_eq!(resynced.kept_copies, 3);
        assert_eq!(resynced.snapshot.plans.len(), 4);
        assert!(resynced.snapshot.plans[0].borrow_locked);
        assert!(
            resynced.snapshot.plans[1..]
                .iter()
                .all(|p| !p.borrow_locked)
        );
        assert_eq!(
            resynced
                .snapshot
                .plans
                .iter()
                .filter(|p| p.role == PlanRole::Primary)
                .count(),
            1
        );
        assert_eq!(
            resynced
                .snapshot
                .plans
                .iter()
                .filter(|p| p.role == PlanRole::Copy)
                .count(),
            3
        );

        // 2. 只有配置完全一致的主配装时，换新快照（例如新增一件闲置装备）后也直接覆盖，不生成备选。
        let only_identical = vec![Plan {
            hero: "c1002".into(),
            instance: Some("unit-1".into()),
            pieces,
            stats: resynced.snapshot.plans[0].stats,
            overflow: resynced.snapshot.plans[0].overflow,
            goal: Some(Goal {
                accessories: Accessories {
                    artifact: Some("ef101".into()),
                    level: Some(30),
                    exclusive_value: Some(14),
                    ..Default::default()
                },
                imprint: Some(ImprintChoice {
                    team: false,
                    grade: 7,
                }),
                ..Default::default()
            }),
            role: PlanRole::Primary,
            borrow_locked: true,
        }];
        write_saved(&vault_dir, &resynced.snapshot.entry.key, &only_identical).unwrap();
        let mut active2 = resynced.snapshot;
        active2.activate(&vault_dir, &catalog, only_identical);

        let mut next_doc = doc;
        next_doc["items"].as_array_mut().unwrap().push(json!({
            "id": "extra-weapon",
            "gear": "Weapon",
            "level": 90,
            "enhance": 15,
            "set": "SpeedSet",
            "main": {"type": "Attack", "value": 525},
            "substats": []
        }));
        save_json(&cloud_path, &next_doc).unwrap();
        let updated = sync_from_cloud(
            &vault_dir,
            &loadouts_dir,
            &cloud_path,
            Some(&active2),
            &catalog,
        )
        .unwrap();
        assert_eq!(updated.kept_copies, 0);
        assert_eq!(updated.snapshot.plans.len(), 1);
        assert_eq!(updated.snapshot.plans[0].role, PlanRole::Primary);
        assert!(updated.snapshot.plans[0].borrow_locked);
        // 导入的主配装没有手动目标，再同步也须保留闭锁。
        assert!(updated.snapshot.plans[0].goal.is_none());
        let repeated = sync_from_cloud(
            &vault_dir,
            &loadouts_dir,
            &cloud_path,
            Some(&updated.snapshot),
            &catalog,
        )
        .unwrap();
        assert!(repeated.snapshot.plans[0].borrow_locked);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cloud_sync_demotes_different_local_primary_keeps_no_exclusive_plan_and_recovers_after_source_switch()
     {
        let catalog = Catalog::embedded().unwrap();
        let root = std::env::temp_dir().join(format!(
            "e7-cloud-sync-edge-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let vault_dir = root.join("vault");
        let loadouts_dir = root.join("loadouts");
        fs::create_dir_all(&vault_dir).unwrap();
        fs::create_dir_all(&loadouts_dir).unwrap();

        let make_set = |tag: &str, owner: Option<&str>| -> Vec<Value> {
            SLOT_KEYS
                .iter()
                .map(|slot| {
                    let mut item = json!({
                        "id": format!("{tag}-{slot}"),
                        "gear": slot,
                        "level": 90,
                        "enhance": 15,
                        "set": "HealthSet",
                        "main": {"type": "HealthPercent", "value": 65},
                        "substats": [{"type": "Speed", "value": 8}]
                    });
                    if let Some(o) = owner {
                        item["equippedById"] = json!(o);
                    }
                    item
                })
                .collect()
        };

        let mut items = make_set("cloud", Some("unit-1"));
        items.extend(make_set("local", None));
        let base_doc = |exclusive: Option<u8>, extra_item: bool| {
            let mut all = items.clone();
            if extra_item {
                all.push(json!({
                    "id": "extra-ring",
                    "gear": "Ring",
                    "level": 90,
                    "enhance": 15,
                    "set": "HealthSet",
                    "main": {"type": "HealthPercent", "value": 65},
                    "substats": []
                }));
            }
            let mut hero = json!({
                "code": "c1002",
                "id": "unit-1",
                "artifact": "ef101",
                "artifactLevel": 30,
                "imprint": {"mode": "self", "grade": "SSS"}
            });
            if let Some(val) = exclusive {
                hero["exclusiveEquipment"] = json!("exc100201");
                hero["exclusiveValue"] = json!(val);
            }
            json!({
                "cloudAccount": "acct-main",
                "heroes": [hero],
                "items": all
            })
        };

        let cloud_path = root.join("cloud.json");
        save_json(&cloud_path, &base_doc(None, false)).unwrap();
        let first = sync_from_cloud(&vault_dir, &loadouts_dir, &cloud_path, None, &catalog)
            .unwrap()
            .snapshot;
        let first_cloud_key = first.entry.key.clone();

        // 本地穿戴了一套不同装备作为主配装，并存了一套“同 6 件但无专属”的备选方案。
        let local_primary = Plan {
            hero: "c1002".into(),
            instance: Some("unit-1".into()),
            pieces: SLOT_KEYS.map(|s| format!("local-{s}")),
            stats: None,
            overflow: Overflow::default(),
            goal: Some(Goal {
                accessories: Accessories {
                    artifact: Some("ef101".into()),
                    level: Some(30),
                    exclusive_value: None,
                    ..Default::default()
                },
                imprint: Some(ImprintChoice {
                    team: false,
                    grade: 7,
                }),
                ..Default::default()
            }),
            role: PlanRole::Primary,
            borrow_locked: true,
        };
        let no_exclusive_copy = Plan {
            hero: "c1002".into(),
            instance: Some("unit-1".into()),
            pieces: SLOT_KEYS.map(|s| format!("cloud-{s}")),
            stats: None,
            overflow: Overflow::default(),
            goal: local_primary.goal.clone(),
            role: PlanRole::Copy,
            borrow_locked: false,
        };
        let saved_plans = vec![local_primary, no_exclusive_copy];
        write_saved(&vault_dir, &first_cloud_key, &saved_plans).unwrap();

        // 同步前临时切到另一个无关的离线数据源，模拟用户在数据源管理切走后再点云同步。
        let other_path = root.join("offline-other.json");
        let other_doc = json!({
            "cloudAccount": "acct-other",
            "heroes": [{"code": "c1001", "id": "other-u1"}],
            "items": [{
                "id": "other-w",
                "gear": "Weapon",
                "level": 90,
                "enhance": 15,
                "set": "SpeedSet",
                "main": {"type": "Attack", "value": 525},
                "substats": [],
                "equippedById": "other-u1"
            }]
        });
        save_json(&other_path, &other_doc).unwrap();
        let other_snap = Snapshot::read(&other_path, &catalog).unwrap();
        let other_key = other_snap.entry.key.clone();
        other_snap.store(&vault_dir).unwrap();
        remember_source(&vault_dir, &other_snap.entry).unwrap();
        let active_other = Snapshot::open(&vault_dir, other_snap.entry.clone(), &catalog).unwrap();

        // 同账号的离线库只有装备时，旧云库仍须参与英雄归零检查。
        let mut partial = active_other.clone();
        partial.cloud_account = Some("acct-main".into());
        partial.heroes.clear();
        let mut incomplete = base_doc(None, true);
        incomplete["heroes"] = json!([]);
        for item in incomplete["items"].as_array_mut().unwrap() {
            item.as_object_mut().unwrap().remove("equippedById");
        }
        save_json(&cloud_path, &incomplete).unwrap();
        let error = sync_from_cloud(
            &vault_dir,
            &loadouts_dir,
            &cloud_path,
            Some(&partial),
            &catalog,
        )
        .err()
        .expect("不应覆盖旧云库");
        assert!(error.contains("英雄"), "{error}");
        assert!(
            entries(&vault_dir)
                .unwrap()
                .iter()
                .any(|e| e.key == first_cloud_key)
        );

        // 云端此时给 c1002 装上了专属（+14）并新增一件闲置戒指，再执行云同步。
        save_json(&cloud_path, &base_doc(Some(14), true)).unwrap();
        let synced = sync_from_cloud(
            &vault_dir,
            &loadouts_dir,
            &cloud_path,
            Some(&active_other),
            &catalog,
        )
        .unwrap();

        // 1. 切走数据源后仍能找回原 cloud.json：本地不同主配装降级为备选，无专属备选未被误去重。
        assert_eq!(synced.kept_copies, 2);
        assert!(synced.snapshot.plans.iter().all(|p| !p.borrow_locked));
        assert_eq!(
            synced
                .snapshot
                .plans
                .iter()
                .filter(|p| p.role == PlanRole::Primary)
                .count(),
            1
        );
        assert!(
            synced
                .snapshot
                .plans
                .iter()
                .any(|p| { p.role == PlanRole::Copy && p.pieces[0] == "local-Weapon" })
        );
        let copy = synced
            .snapshot
            .plans
            .iter()
            .find(|p| p.role == PlanRole::Copy && p.pieces[0] == "cloud-Weapon")
            .unwrap();
        assert!(
            copy.goal
                .as_ref()
                .unwrap()
                .accessories
                .exclusive_value
                .is_none()
        );
        let primary = &synced.snapshot.plans[0];
        assert_eq!(primary.pieces, copy.pieces);
        assert_ne!(primary.stats.unwrap(), copy.stats.unwrap());
        let mut hero = catalog.heroes["c1002"].clone();
        hero.instance.clone_from(&copy.instance);
        let mut inventory = synced.snapshot.inventory.as_deref().unwrap().clone();
        inventory.install_plan(&hero, copy).unwrap();
        assert_eq!(
            inventory.local_accessories(&hero).unwrap().exclusive_value,
            None
        );
        // 2. 旧 cloud.json 已被正常淘汰，而离线数据源保留在索引中未被破坏。
        assert!(!synced.entries.iter().any(|e| e.key == first_cloud_key));
        assert!(synced.entries.iter().any(|e| e.key == other_key));
        assert!(
            synced
                .entries
                .iter()
                .any(|e| e.key == synced.snapshot.entry.key)
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn borrow_reserved_excludes_only_other_heroes_locked_primary() {
        let doc = serde_json::json!([
            {"gear":"Weapon","id":"p1","set":"SpeedSet","level":85,"enhance":15,"main":{"type":"Attack","value":500},"substats":[]},
            {"gear":"Helmet","id":"p2","set":"SpeedSet","level":85,"enhance":15,"main":{"type":"Health","value":2700},"substats":[]},
            {"gear":"Armor","id":"p3","set":"SpeedSet","level":85,"enhance":15,"main":{"type":"Defense","value":300},"substats":[]}
        ]);
        let inv = Inventory::from_export(
            Path::new("lock.json"),
            &serde_json::to_vec(&doc).unwrap(),
            &doc,
        )
        .unwrap()
        .unwrap();
        let catalog = Catalog::embedded().unwrap();
        let h_a = &catalog.heroes["c1001"];
        let h_b = &catalog.heroes["c1002"];
        let empty = [""; 6].map(String::from);
        let mut locked = empty.clone();
        locked[0] = "p1".into();
        let mut unlocked = empty.clone();
        unlocked[1] = "p2".into();
        let mut copy = empty;
        copy[2] = "p3".into();
        let plans = vec![
            Plan {
                hero: h_a.id.clone(),
                instance: None,
                pieces: locked,
                stats: None,
                overflow: Overflow::default(),
                goal: None,
                role: PlanRole::Primary,
                borrow_locked: true,
            },
            Plan {
                hero: h_a.id.clone(),
                instance: None,
                pieces: unlocked,
                stats: None,
                overflow: Overflow::default(),
                goal: None,
                role: PlanRole::Primary,
                borrow_locked: false,
            },
            Plan {
                hero: h_a.id.clone(),
                instance: None,
                pieces: copy,
                stats: None,
                overflow: Overflow::default(),
                goal: None,
                role: PlanRole::Copy,
                borrow_locked: true,
            },
        ];
        // 其他英雄排除 p1（已闭锁主配装），不排除 p2（未闭锁）和 p3（备选）
        let for_b = borrow_reserved(&plans, &inv, h_b);
        assert_eq!(for_b, vec![true, false, false]);
        // 本人不排除自己的主配装
        let for_a = borrow_reserved(&plans, &inv, h_a);
        assert_eq!(for_a, vec![false, false, false]);
        // 旧 JSON 缺少 borrow_locked 字段默认反序列化为 false
        let legacy: Plan =
            serde_json::from_str(r#"{"hero":"c1001","pieces":["","","","","",""],"goal":null}"#)
                .unwrap();
        assert!(!legacy.borrow_locked);
    }

    #[test]
    fn borrow_locked_edge_cases_and_role_transitions() {
        let doc = serde_json::json!([
            {"gear":"Weapon","id":"w1","set":"SpeedSet","level":85,"enhance":15,"main":{"type":"Attack","value":500},"substats":[{"type":"Speed","value":10}]},
            {"gear":"Helmet","id":"h1","set":"SpeedSet","level":85,"enhance":15,"main":{"type":"Health","value":2700},"substats":[{"type":"Speed","value":10}]},
            {"gear":"Armor","id":"a1","set":"SpeedSet","level":85,"enhance":15,"main":{"type":"Defense","value":300},"substats":[{"type":"Speed","value":10}]},
            {"gear":"Necklace","id":"n1","set":"SpeedSet","level":85,"enhance":15,"main":{"type":"CriticalHitDamagePercent","value":65},"substats":[{"type":"Speed","value":10}]},
            {"gear":"Ring","id":"r1","set":"HealthSet","level":85,"enhance":15,"main":{"type":"AttackPercent","value":60},"substats":[{"type":"Speed","value":10}]},
            {"gear":"Boots","id":"b1","set":"HealthSet","level":85,"enhance":15,"main":{"type":"Speed","value":40},"substats":[]}
        ]);
        let inv = Inventory::from_export(
            Path::new("edge.json"),
            &serde_json::to_vec(&doc).unwrap(),
            &doc,
        )
        .unwrap()
        .unwrap();
        let catalog = Catalog::embedded().unwrap();
        let mut unit1 = catalog.heroes["c1001"].clone();
        unit1.instance = Some("unit-1".into());
        let mut unit2 = catalog.heroes["c1001"].clone();
        unit2.instance = Some("unit-2".into());

        // 同英雄不同实例：unit-1 闭锁排除 unit-2，不排除 unit-1；槽位不符或不存在的 ID 安全跳过
        let mut pieces = ["w1", "h1", "a1", "n1", "r1", "b1"].map(String::from);
        pieces[1] = "w1".into(); // 槽位不符（Weapon 放 Helmet 槽）
        pieces[2] = "missing".into(); // 已不存在的 ID
        let mut locked_unit1 = Plan {
            hero: "c1001".into(),
            instance: Some("unit-1".into()),
            pieces: ["w1", "h1", "a1", "n1", "r1", "b1"].map(String::from),
            stats: None,
            overflow: Overflow::default(),
            goal: None,
            role: PlanRole::Primary,
            borrow_locked: true,
        };
        assert_eq!(
            borrow_reserved(std::slice::from_ref(&locked_unit1), &inv, &unit2),
            vec![true; 6]
        );
        assert_eq!(
            borrow_reserved(std::slice::from_ref(&locked_unit1), &inv, &unit1),
            vec![false; 6]
        );
        let stale = Plan {
            pieces,
            ..locked_unit1.clone()
        };
        assert_eq!(
            borrow_reserved(&[stale], &inv, &unit2),
            vec![true, false, false, true, true, true]
        );

        // assign_roles：重复主配装降级为副本时清除 borrow_locked
        let mut dup = vec![locked_unit1.clone(), locked_unit1.clone()];
        assign_roles(&mut dup);
        assert!(dup[0].borrow_locked);
        assert_eq!(dup[1].role, PlanRole::Copy);
        assert!(!dup[1].borrow_locked);

        // promote_plan / promote_copy：旧主配装降级为副本时清除 borrow_locked
        let copy = Plan {
            pieces: [""; 6].map(String::from),
            role: PlanRole::Copy,
            borrow_locked: false,
            ..locked_unit1.clone()
        };
        let (promoted, _) = promote_copy(vec![locked_unit1.clone(), copy], 1).unwrap();
        let demoted = promoted.iter().find(|p| p.role == PlanRole::Copy).unwrap();
        assert!(!demoted.borrow_locked);

        // 序列化往返：true 写入，false 省略；save_copy_checked 强制清除 borrow_locked
        let true_json = serde_json::to_string(&locked_unit1).unwrap();
        assert!(true_json.contains("\"borrow_locked\":true"));
        locked_unit1.borrow_locked = false;
        let false_json = serde_json::to_string(&locked_unit1).unwrap();
        assert!(!false_json.contains("borrow_locked"));

        let root = std::env::temp_dir().join(format!(
            "e7-borrow-lock-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let key = "0".repeat(64);
        let key = key.as_str();
        fs::write(root.join(format!("{key}.json")), b"[]").unwrap();
        let saved = save_copy_checked(
            &root,
            key,
            None,
            Vec::new(),
            Plan {
                borrow_locked: true,
                role: PlanRole::Primary,
                ..locked_unit1
            },
        )
        .unwrap();
        assert_eq!(saved[0].role, PlanRole::Copy);
        assert!(!saved[0].borrow_locked);
        let _ = fs::remove_dir_all(root);
    }
}
