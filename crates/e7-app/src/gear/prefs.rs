//! 英雄个人配装偏好持久化存储（单人配装与批量精调共用唯一数据源）。
//!
//! 仅保存目标属性上下方的调节项及专属/刻印/神器配件，不包含伤害计算页状态。

use super::{Accessories, Goal, ImprintChoice, Stats, Style, Tags, read_stats, read_useful};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HeroPref {
    pub style: Option<Style>,
    #[serde(skip_serializing_if = "Tags::is_empty")]
    pub tags: Tags,
    pub reference_build: usize,
    #[serde(deserialize_with = "read_stats")]
    pub minimum: Stats,
    #[serde(deserialize_with = "read_stats")]
    pub maximum: [Option<f64>; 9],
    pub main_stats: [Option<String>; 3],
    #[serde(deserialize_with = "read_stats")]
    pub weights: [u8; 9],
    pub imprint: Option<ImprintChoice>,
    pub accessories: Accessories,
    pub sets: Vec<String>,
    pub excluded_sets: Vec<String>,
    pub include_equipped: bool,
    pub strict: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full_sets: bool,
    pub assume_reforge: bool,
    #[serde(deserialize_with = "read_useful")]
    pub useful: Option<[bool; 9]>,
}

impl Default for HeroPref {
    fn default() -> Self {
        Self {
            style: None,
            tags: Tags::default(),
            reference_build: 0,
            minimum: [0.; 9],
            maximum: [None; 9],
            main_stats: [None, None, None],
            weights: [0; 9],
            imprint: None,
            accessories: Accessories::default(),
            sets: Vec::new(),
            excluded_sets: Vec::new(),
            include_equipped: false,
            strict: false,
            full_sets: false,
            assume_reforge: true,
            useful: None,
        }
    }
}

impl HeroPref {
    pub fn from_goal(goal: &Goal) -> Self {
        Self {
            style: goal.style,
            tags: goal.tags.clone(),
            reference_build: goal.reference_build,
            minimum: goal.minimum,
            maximum: goal.maximum,
            main_stats: goal.main_stats.clone(),
            weights: goal.weights,
            imprint: goal.imprint,
            accessories: goal.accessories.clone(),
            sets: goal.sets.clone(),
            excluded_sets: goal.excluded_sets.clone(),
            include_equipped: goal.include_equipped,
            strict: goal.strict,
            full_sets: goal.full_sets,
            assume_reforge: goal.assume_reforge,
            useful: goal.useful,
        }
    }

    pub fn to_goal(&self, plan_limit: usize) -> Goal {
        // 旧版本的中英文混合重复偏好只在读取时归一化，不覆盖原始存档。
        let mut sets = self.sets.clone();
        let mut seen = [false; super::SETS.len()];
        sets.retain(|name| {
            let Some(i) = super::SETS
                .iter()
                .position(|set| name == set.0 || name == set.1)
            else {
                return true;
            };
            !super::single_effect_set(i) || !std::mem::replace(&mut seen[i], true)
        });
        Goal {
            style: self.style,
            tags: self.tags.clone(),
            reference_build: self.reference_build,
            minimum: self.minimum,
            maximum: self.maximum,
            main_stats: self.main_stats.clone(),
            weights: self.weights,
            imprint: self.imprint,
            accessories: self.accessories.clone(),
            sets,
            excluded_sets: self.excluded_sets.clone(),
            include_equipped: self.include_equipped,
            only_current: !self.include_equipped,
            strict: self.strict,
            full_sets: self.full_sets,
            assume_reforge: self.assume_reforge,
            useful: self.useful,
            plan_limit,
            ..Default::default()
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

pub mod fribbels;

const MAX_BYTES: usize = 8 * 1024 * 1024;
pub type Entries = BTreeMap<String, HeroPref>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoreFile {
    heroes: Entries,
}

#[derive(Serialize)]
struct StoreRef<'a> {
    heroes: &'a Entries,
}

#[derive(Clone, Debug, Default)]
pub struct HeroPrefStore {
    entries: Arc<Entries>,
    path: Option<PathBuf>,
    pub(crate) load_error: Option<String>,
}

impl HeroPrefStore {
    pub fn default_path() -> PathBuf {
        crate::app::default_profile_path().with_file_name("hero-prefs.json")
    }

    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        Self::load_from(Self::default_path())
    }

    fn read(path: &Path) -> Result<Entries, String> {
        use std::io::Read;
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Entries::new()),
            Err(e) => return Err(format!("无法读取配装偏好：{e}")),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("读取偏好失败：{e}"))?;
        if bytes.len() > MAX_BYTES {
            return Err("配装偏好超过 8 MiB，已禁止覆盖".into());
        }
        let doc: StoreFile = serde_json::from_slice(&bytes)
            .map_err(|e| format!("配装偏好格式异常，已禁止覆盖：{e}"))?;
        Ok(doc.heroes)
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut store = Self::default();
        match Self::read(&path) {
            Ok(entries) => store.entries = Arc::new(entries),
            Err(e) => store.load_error = Some(e),
        }
        store.path = Some(path);
        store
    }

    pub fn key(scope: &str, hero_id: &str, instance: Option<&str>) -> String {
        let scope = if scope.is_empty() { "default" } else { scope };
        match instance.filter(|id| !id.is_empty()) {
            Some(inst) => format!("{scope}::{hero_id}#{inst}"),
            None => format!("{scope}::{hero_id}"),
        }
    }

    pub fn get(&self, key: &str) -> Option<&HeroPref> {
        self.entries.get(key)
    }

    pub fn snapshot(&self) -> Arc<BTreeMap<String, HeroPref>> {
        self.entries.clone()
    }

    /// 校验磁盘基线，一次原子发布后才更新内存；导入和撤销也走此路径。
    pub fn commit(&mut self, next: Arc<Entries>) -> Result<bool, String> {
        if let Some(e) = &self.load_error {
            return Err(e.clone());
        }
        if self.entries == next {
            return Ok(false);
        }
        if let Some(path) = &self.path {
            let _guard = e7_core::storage::lock_writer(&path.with_added_extension("lock"))
                .map_err(|e| format!("无法锁定配装偏好：{e}"))?;
            if Self::read(path)? != *self.entries {
                return Err("配装偏好已被其他进程修改，未覆盖，请重新加载".into());
            }
            let bytes =
                serde_json::to_vec(&StoreRef { heroes: &next }).map_err(|e| e.to_string())?;
            if bytes.len() > MAX_BYTES {
                return Err("配装偏好超过 8 MiB，未保存".into());
            }
            e7_core::storage::replace(path, &bytes)
                .map_err(|e| format!("无法保存配装偏好：{e}"))?;
        }
        self.entries = next;
        Ok(true)
    }

    pub fn set(&mut self, key: String, pref: HeroPref) -> Result<bool, String> {
        if let Some(e) = &self.load_error {
            return Err(e.clone());
        }
        let remove = pref.is_default();
        if (remove && !self.entries.contains_key(&key))
            || (!remove && self.entries.get(&key) == Some(&pref))
        {
            return Ok(false);
        }
        let mut next = self.snapshot();
        if remove {
            Arc::make_mut(&mut next).remove(&key);
        } else {
            Arc::make_mut(&mut next).insert(key, pref);
        }
        self.commit(next)
    }

    /// 只迁移当前快照可证明归属的旧键，不猜测其他历史档案属于同一账号。
    pub fn migrate_scope(&mut self, old: &str, new: &str) -> Result<(), String> {
        if old.is_empty() || new.is_empty() || old == new {
            return Ok(());
        }
        let prefix = format!("{old}::");
        let mut next = self.snapshot();
        for (key, value) in self
            .entries
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
        {
            let dest = format!("{new}::{}", &key[prefix.len()..]);
            let entries = Arc::make_mut(&mut next);
            if let Some(existing) = entries.get(&dest)
                && existing != value
            {
                return Err("新旧档案存在不同的个人偏好，已保留原数据，未自动合并".into());
            }
            entries.insert(dest, value.clone());
            entries.remove(key);
        }
        if !Arc::ptr_eq(&self.entries, &next) {
            self.commit(next)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hero_prefs_guard_damage_stale_writes_and_scope_moves() {
        let dir = std::env::temp_dir().join(format!(
            "e7-pref-guard-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("hero-prefs.json");
        let pref = HeroPref {
            strict: true,
            ..Default::default()
        };
        for invalid in [b"{".to_vec(), b"{}".to_vec(), vec![b' '; MAX_BYTES + 1]] {
            std::fs::write(&path, &invalid).unwrap();
            let mut store = HeroPrefStore::load_from(path.clone());
            assert!(store.set("abc::c1001".into(), pref.clone()).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), invalid);
        }
        std::fs::remove_file(&path).unwrap();
        let mut first = HeroPrefStore::load_from(path.clone());
        let mut stale = first.clone();
        first.set("abc::c1001#1".into(), pref.clone()).unwrap();
        assert!(stale.set("xyz::c1002".into(), pref.clone()).is_err());
        assert!(stale.snapshot().is_empty());
        first.migrate_scope("abc", "cloud-a").unwrap();
        let fresh = HeroPrefStore::load_from(path);
        assert_eq!(fresh.get("cloud-a::c1001#1"), Some(&pref));
        assert!(fresh.get("abc::c1001#1").is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hero_prefs_persist_roundtrip_and_scope_isolation() {
        let dir = std::env::temp_dir().join(format!("e7-loom-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("hero-prefs.json");

        let mut store = HeroPrefStore::load_from(path.clone());
        let mut pref = HeroPref::default();
        pref.minimum[3] = 270.0;
        pref.weights[3] = 10;
        pref.sets = vec!["SpeedSet".into(), "PenetrationSet".into()];
        let k1 = HeroPrefStore::key("acc-a", "c5089", Some("unit-1"));
        let k2 = HeroPrefStore::key("acc-a", "c5089", Some("unit-2"));
        let k3 = HeroPrefStore::key("acc-b", "c5089", Some("unit-1"));
        assert!(store.set(k1.clone(), pref.clone()).unwrap());
        assert!(store.get(&k2).is_none());
        assert!(store.get(&k3).is_none());

        let reloaded = HeroPrefStore::load_from(path);
        assert_eq!(reloaded.get(&k1), Some(&pref));

        let mut reset_store = reloaded;
        assert!(reset_store.set(k1.clone(), HeroPref::default()).unwrap());
        assert!(reset_store.get(&k1).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
