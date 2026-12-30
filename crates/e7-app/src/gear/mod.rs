mod accessories;
mod analysis;
pub mod baili;
pub mod battle;
mod branches;
pub use branches::{Blend, Link, RankedBuild};
pub mod capture;
mod catalog;
pub mod cloud;
mod equipment;
mod imprint;
mod loadout;
pub mod mcp;
mod mechanics;
pub mod prefs;
pub mod roster;
pub mod skills;
mod solver;
pub mod specialty;
mod traits;
pub use traits::{Tag, Tags};
pub mod sync;
pub mod vault;

#[cfg(test)]
pub use accessories::artifacts;
pub use accessories::{Accessories, Accessory, Worn};
pub use catalog::{Catalog, Hero};
pub use imprint::{GRADES as IMPRINT_GRADES, Imprint, ImprintChoice};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[cfg(test)]
pub use solver::analyze;
pub(crate) use solver::{
    Affinity, ConversionTarget, EquipmentIndex, analyze_available, set_shortage, solve_available,
};
pub use solver::{
    Analysis, Build, ConversionHint, ConversionKind, ConversionLoss, Goal, Objective, Overflow,
    PLAN_LIMIT, PLAN_LIMIT_MAX, PLAN_LIMIT_MIN, Style, effective_hp, solve,
};
use std::fs;
use std::path::{Path, PathBuf};

pub const BASE_DUAL: f64 = 3.;
pub const UNITY_BONUS: f64 = 8.;
pub const DUAL_CAP: f64 = 30.;
// 生效上限。超过后不再提高面板，并把溢出量计入有效分折减；当前穿戴只展示，不受筛选限制。
pub const CRIT_CAPS: [f64; 2] = [100., 350.];
pub const UNITY_SET: usize = 10;
pub type Stats = [f64; 9];

fn stat_array<T>(mut entries: Vec<T>, last: T) -> Result<[T; 9], &'static str> {
    if entries.len() == 8 {
        entries.push(last);
    }
    entries
        .try_into()
        .map_err(|_| "属性数组需要 9 项，兼容旧版 8 项")
}

fn read_stats<'de, D, T>(input: D) -> Result<[T; 9], D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    stat_array(Vec::deserialize(input)?, T::default()).map_err(serde::de::Error::custom)
}

fn read_useful<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<[bool; 9]>, D::Error> {
    Option::<Vec<bool>>::deserialize(input)?
        .map(|mask| stat_array(mask, false))
        .transpose()
        .map_err(serde::de::Error::custom)
}

fn hero_alias(name: &str) -> &str {
    if name.eq_ignore_ascii_case("Jack-O") {
        "Jack-O'"
    } else if name.eq_ignore_ascii_case("Mercedes") || name == "玫勒赛德丝" {
        // c0002 与 c1005 中英文同名。仅有名字时采用 Fribbels 参考表的编号。
        "c0002"
    } else {
        name
    }
}

impl Hero {
    fn matches_export(&self, key: &str) -> bool {
        // 已选实例的装备只能由穿戴记录认领，不能按英雄名同时认领。
        self.instance.is_none() && self.matches_identity(key)
    }

    fn matches_identity(&self, key: &str) -> bool {
        let key = hero_alias(key);
        self.id == key || self.name == key || self.english.eq_ignore_ascii_case(key)
    }
}

pub const LABELS: [&str; 9] = [
    "攻击",
    "生命",
    "防御",
    "速度",
    "暴击",
    "暴伤",
    "效命",
    "效抗",
    "夹攻率",
];
/// 完整属性名用于说明和详情；紧凑字段用 LABELS。套装名与攻击命中率不使用此表。
pub const STAT_NAMES: [&str; 9] = [
    "攻击力",
    "生命值",
    "防御力",
    "速度",
    "暴击率",
    "暴击伤害",
    "效果命中",
    "效果抗性",
    "夹攻率",
];
pub const ROLES: [&str; 6] = [
    "knight", "warrior", "assassin", "ranger", "mage", "manauser",
];
pub const SLOTS: [&str; 6] = ["武器", "头盔", "护甲", "项链", "戒指", "鞋子"];
pub const MAIN_OPTIONS: [&[usize]; 3] = [
    &[4, 5, 8, 9, 10, 0, 1, 2],
    &[6, 7, 8, 9, 10, 0, 1, 2],
    &[3, 8, 9, 10, 0, 1, 2],
];

#[cfg(windows)]
fn browse_with_filter(filter_spec: &str) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buffer = [0u16; 32768];
    let filter: Vec<_> = filter_spec.encode_utf16().collect();
    let mut request = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_EXPLORER,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut request) } == 0 {
        return None;
    }
    Some(
        std::ffi::OsString::from_wide(&buffer[..buffer.iter().position(|byte| *byte == 0)?]).into(),
    )
}

#[cfg(windows)]
pub fn browse(exports_only: bool) -> Option<PathBuf> {
    let filter = if exports_only {
        "百里 / Fribbels 装备导出\0*.txt;*.json\0抓包文件\0*.pcap;*.pcapng\0\0"
    } else {
        "百里 / Fribbels 装备导出\0*.txt;*.json\0抓包文件\0*.pcap;*.pcapng\0百里离线英雄库\0*.apk\0\0"
    };
    browse_with_filter(filter)
}

#[cfg(windows)]
pub fn browse_json() -> Option<PathBuf> {
    browse_with_filter("Fribbels 完整存档\0*.json\0\0")
}

#[cfg(not(windows))]
pub fn browse(_exports_only: bool) -> Option<PathBuf> {
    None
}

#[cfg(not(windows))]
pub fn browse_json() -> Option<PathBuf> {
    None
}
const SLOT_KEYS: [&str; 6] = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"];
pub const ATTRS: [&str; 11] = [
    "Attack",
    "Health",
    "Defense",
    "Speed",
    "CriticalHitChancePercent",
    "CriticalHitDamagePercent",
    "EffectivenessPercent",
    "EffectResistancePercent",
    "AttackPercent",
    "HealthPercent",
    "DefensePercent",
];
pub const SETS: [(&str, &str, u8); 24] = [
    ("HealthSet", "生命", 2),
    ("DefenseSet", "防御", 2),
    ("AttackSet", "攻击", 4),
    ("SpeedSet", "速度", 4),
    ("CriticalSet", "暴击", 2),
    ("HitSet", "命中", 2),
    ("DestructionSet", "破灭", 4),
    ("LifestealSet", "吸血", 4),
    ("CounterSet", "反击", 4),
    ("ResistSet", "抵抗", 2),
    ("UnitySet", "夹攻", 2),
    ("RageSet", "愤怒", 4),
    ("ImmunitySet", "免疫", 2),
    ("PenetrationSet", "穿透", 2),
    ("RevengeSet", "复仇", 4),
    ("InjurySet", "伤口", 4),
    ("ProtectionSet", "守护", 4),
    ("TorrentSet", "激流", 2),
    ("ReversalSet", "逆袭", 4),
    ("RiposteSet", "回击", 4),
    ("WarfareSet", "开战", 4),
    ("PursuitSet", "追击", 2),
    ("WeakeningSet", "弱化", 4),
    ("FervorSet", "全力", 2),
];

/// 同名效果不叠加。第三件仍可作为散件，第四件会凑出无效的第二套。
pub(crate) const fn single_effect_set(index: usize) -> bool {
    matches!(index, 12 | 13 | 21 | 23)
}

fn imported_set(item: &Value) -> Option<usize> {
    let index = |key: &str| SETS.iter().position(|entry| entry.0 == key);
    let key = item["set"].as_str().unwrap_or_default();
    // 旧版导出器遇到新套装时会省略 set，但仍保留游戏原始字段 f。
    index(key).or_else(|| {
        let id = item["f"].as_str().unwrap_or(key);
        index(capture::set_key(id)?)
    })
}

pub fn save_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    e7_core::storage::replace(path, &bytes).map_err(|e| format!("无法保存：{e}"))
}

#[derive(Clone, Debug)]
pub struct GearStat {
    pub index: usize,
    pub amount: f64,
    pub percent: bool,
}

impl GearStat {
    fn key(&self) -> usize {
        if self.percent && self.index < 3 {
            self.index + 8
        } else {
            self.index
        }
    }
}

impl Serialize for GearStat {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl std::fmt::Display for GearStat {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} {}{}",
            LABELS[self.index],
            self.amount,
            if self.percent { "%" } else { "" }
        )
    }
}

fn serialize_substats<S: serde::Serializer>(
    stats: &[GearStat],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(
        &stats
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" · "),
    )
}

#[derive(Clone, Debug, Serialize)]
pub struct Piece {
    #[serde(skip)]
    pub reforge: Option<Vec<f64>>,
    #[serde(skip)]
    pub mods: u8,
    /// 各副属性的强化次数（0 = 初始未强化，1 = 强化 1 次……）；缺失时为 `None`。
    #[serde(skip)]
    pub sub_enhances: [Option<u8>; 4],
    #[serde(skip)]
    pub stored: bool,
    #[serde(skip)]
    stable: bool,
    pub id: String,
    pub model: Option<equipment::Model>,
    pub slot: usize,
    pub set: usize,
    pub level: u16,
    pub grade: u8,
    pub enhance: u8,
    pub main: GearStat,
    #[serde(serialize_with = "serialize_substats")]
    pub subs: Vec<GearStat>,
    pub owner: String,
    pub locked: bool,
    #[serde(skip)]
    values: [f64; 11],
}

fn identifier(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.trim().is_empty() && text != "0" => Some(text.clone()),
        Value::Number(number) if number.as_u64() != Some(0) => Some(number.to_string()),
        _ => None,
    }
}

impl Piece {
    fn grade(value: &Value) -> u8 {
        ["rank", "grade", "quality", "rarity"]
            .iter()
            .filter_map(|key| identifier(&value[key]))
            .find_map(|name| match name.trim().to_ascii_lowercase().as_str() {
                "1" | "normal" | "common" | "普通" => Some(1),
                "2" | "good" | "uncommon" | "优秀" | "高级" => Some(2),
                "3" | "rare" | "稀有" => Some(3),
                "4" | "heroic" | "英雄" => Some(4),
                "5" | "epic" | "史诗" | "传说" => Some(5),
                _ => None,
            })
            .unwrap_or_default()
    }

    pub fn equipment_score(&self) -> u32 {
        let contribution = |stat: &GearStat, main: bool| {
            let rates = if main {
                [
                    0.0498, 0.0093, 0.0844, 0.588, 0.435, 0.375, 0.4, 0.4, 0.4, 0.4, 0.4,
                ]
            } else {
                [0.0972, 0.02, 0.135, 2., 1.6, 1.14, 1., 1., 1., 1., 1.]
            };
            stat.amount * rates[stat.key()]
        };
        (contribution(&self.main, true)
            + self
                .subs
                .iter()
                .map(|stat| contribution(stat, false))
                .sum::<f64>())
        .round() as u32
    }

    fn parse(value: &Value, index: usize) -> Option<Self> {
        let slot = SLOT_KEYS.iter().position(|key| value["gear"] == *key)?;
        let set = imported_set(value)?;
        let mut values = [0.; 11];
        let mut stat = |entry: &Value| -> Option<GearStat> {
            let attr = ATTRS.iter().position(|key| entry["type"] == *key)?;
            let amount = entry["value"].as_f64()?;
            if !(0.0..=10000.).contains(&amount) || values[attr] != 0. {
                return None;
            }
            values[attr] = amount;
            Some(GearStat {
                index: attr % 8,
                amount,
                percent: attr >= 4,
            })
        };
        let main = stat(&value["main"])?;
        let substats = value["substats"].as_array()?;
        if substats.len() > 4 {
            return None;
        }
        let subs = substats.iter().map(&mut stat).collect::<Option<Vec<_>>>()?;
        let id = identifier(&value["ingameId"])
            .or_else(|| identifier(&value["id"]))
            .unwrap_or_else(|| format!("#{}", index + 1));
        let owner = [
            "equippedByName",
            "equippedById",
            "equippedBy",
            "equippedId",
            "unitId",
            "unit",
        ]
        .iter()
        .find_map(|field| identifier(&value[field]))
        .unwrap_or_default();
        let locked = ["locked", "ingameLocked", "isLocked"].iter().any(|field| {
            !matches!(&value[field], Value::Null | Value::Bool(false))
                && value[field] != 0
                && value[field] != "false"
        });
        let mods = substats.iter().enumerate().fold(0u8, |m, (i, stat)| {
            if stat["modified"] == true || stat["modified"] == 1 {
                m | (1 << i)
            } else {
                m
            }
        });
        let grade = Self::grade(value);
        let enhance: u8 = value["enhance"].as_u64()?.try_into().ok()?;
        let mut sub_enhances = Self::substat_enhances(value, &main, &subs, grade, enhance);
        let (reforge, explicit_reforge) =
            Self::reforge_values(value, &main, &subs, &sub_enhances, grade);
        if explicit_reforge && let Some(reforged) = reforge.as_deref() {
            for (i, stat) in subs.iter().enumerate().take(4) {
                if sub_enhances[i].is_none()
                    && mods & (1 << i) == 0
                    && let Some(&next) = reforged.get(i + 1)
                {
                    sub_enhances[i] = Self::enhances_from_reforge(stat, next);
                }
            }
        }
        Some(Self {
            id,
            reforge,
            mods,
            sub_enhances,
            stable: identifier(&value["ingameId"]).is_some(),
            stored: value["storage"] == true || value["storage"] == 1,
            model: equipment::resolve(value, slot),
            slot,
            set,
            level: value["level"].as_u64()?.try_into().ok()?,
            grade,
            enhance,
            main,
            subs,
            values,
            owner,
            locked,
        })
    }

    fn substat_enhances(
        value: &Value,
        main: &GearStat,
        subs: &[GearStat],
        grade: u8,
        enhance: u8,
    ) -> [Option<u8>; 4] {
        let mut out = [None; 4];
        let substats = value["substats"].as_array();
        for (i, entry) in substats.into_iter().flatten().enumerate().take(4) {
            if let Some(count) = entry["enhances"].as_u64().filter(|n| *n <= 5) {
                out[i] = Some(count as u8);
            } else if let Some(rolls) = entry["rolls"].as_u64().filter(|n| (1..=6).contains(n)) {
                out[i] = Some((rolls - 1) as u8);
            }
        }
        if out.iter().take(subs.len()).any(Option::is_none)
            && let Some(op) = value.get("op")
        {
            let rolls = capture::op_substat_rolls(op, ATTRS[main.key()], grade, enhance);
            for (i, stat) in subs.iter().enumerate().take(4) {
                if out[i].is_none()
                    && let Some(&count) = rolls.get(ATTRS[stat.key()])
                {
                    out[i] = Some(count.saturating_sub(1));
                }
            }
        }
        out
    }

    fn enhances_from_reforge(stat: &GearStat, reforged: f64) -> Option<u8> {
        let delta = (reforged - stat.amount).round();
        // 速度 +4 对应 5 或 6 次，沿用最低可解释次数。
        (1..=6)
            .find(|&rolls| capture::reforge_substat_bonus(ATTRS[stat.key()], rolls) == Some(delta))
            .map(|rolls| rolls - 1)
    }
}

#[derive(Clone, Debug)]
pub struct Inventory {
    pub audit: analysis::Audit,
    local: loadout::Local,
    pub items: Vec<Piece>,
    pub worn: Vec<Worn>,
    pub skipped: usize,
    pub path: PathBuf,
}

enum LoadError {
    Content(String),
    Retry(String),
}

impl Inventory {
    pub fn load(path: &Path) -> Result<Self, String> {
        Self::load_checked(path).map_err(|error| match error {
            LoadError::Content(message) | LoadError::Retry(message) => message,
        })
    }

    fn load_checked(path: &Path) -> Result<Self, LoadError> {
        use std::io::Read;
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| file.take(32 * 1024 * 1024 + 1).read_to_end(&mut bytes))
            .map_err(|_| LoadError::Retry("无法读取装备文件".into()))?;
        if bytes.len() > 32 * 1024 * 1024 {
            return Err(LoadError::Content("装备文件超过 32 MiB".into()));
        }
        let doc: Value =
            serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes))
                .map_err(|_| {
                    LoadError::Content("请使用 Fribbels 导出的 JSON 或 gear.txt".into())
                })?;
        Self::from_export(path, &bytes, &doc)
            .map_err(LoadError::Retry)?
            .ok_or_else(|| LoadError::Content("没有可识别的装备或英雄穿戴记录".into()))
    }

    pub(crate) fn from_export(
        path: &Path,
        bytes: &[u8],
        doc: &Value,
    ) -> Result<Option<Self>, String> {
        let mut inventory = Self::parse_export(path, bytes, doc)?;
        if let Some(data) = &mut inventory {
            data.restore_owners()?;
        }
        Ok(inventory)
    }

    fn parse_export(path: &Path, bytes: &[u8], doc: &Value) -> Result<Option<Self>, String> {
        Self::parse_export_with_local(path, bytes, doc, None)
    }

    fn parse_export_with_local(
        path: &Path,
        bytes: &[u8],
        doc: &Value,
        local: Option<loadout::Local>,
    ) -> Result<Option<Self>, String> {
        let list = doc["items"]
            .as_array()
            .or_else(|| doc.as_array())
            .map(Vec::as_slice)
            .unwrap_or_default();
        let worn = Worn::read(doc, list);
        let instances = worn
            .iter()
            .filter_map(|record| record.instance.as_deref())
            .collect();
        let (imported_artifacts, mut imported_owners) =
            Self::imported_accessories(doc, list, &worn);
        let mut audit = analysis::Audit {
            imported_artifacts,
            panel_rows: worn.iter().filter(|r| r.panel.is_some()).count(),
            skill_rows: worn.iter().map(|r| r.skill_rows).sum(),
            verified_skills: worn.iter().flat_map(|r| &r.skills).flatten().count(),
            ..Default::default()
        };
        let mut ids = std::collections::HashSet::new();
        let owners = Worn::equipment_owners(&worn);
        let items: Vec<_> = list
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let recovered = capture::recover_unknown_piece(entry);
                let entry = recovered.as_ref().unwrap_or(entry);
                if entry["main"]["value"].as_f64().is_some_and(|v| v <= 0.) {
                    if let Some(p) = Piece::parse(entry, index) {
                        audit.quarantined.insert(p.id);
                    }
                    audit.invalid_main += 1;
                    return None;
                }
                let mut piece = Piece::parse(entry, index)?;
                if piece.enhance > 15 || piece.subs.iter().any(|s| s.amount <= 0.) {
                    audit.quarantined.insert(piece.id);
                    return None;
                }
                audit.stored += usize::from(piece.stored);
                audit.reforges += usize::from(piece.reforge.is_some());
                audit.modified += usize::from(piece.mods != 0);
                Worn::resolve_owner_code(&worn, &instances, entry, &mut piece);
                if let Some(owner) = owners.get(&(piece.slot, piece.id.as_str()))
                    && (piece.owner.is_empty() || *owner == "归属冲突")
                {
                    piece.owner = (*owner).to_owned();
                }
                // 原始游戏归属只补空缺，优先采用导出器中编辑过的穿戴关系。
                if piece.owner.is_empty() {
                    piece.owner = ["ingameEquippedId", "p"]
                        .iter()
                        .filter_map(|key| identifier(&entry[*key]))
                        .find(|id| instances.contains(id.as_str()))
                        .unwrap_or_default();
                }
                if recovered.is_some() || entry["set"] != SETS[piece.set].0 {
                    audit.recovered.insert(piece.id.clone());
                }
                Some(piece)
            })
            .filter(|piece| ids.insert(piece.id.clone()))
            .collect();
        for piece in &items {
            if !piece.owner.is_empty()
                && !instances.contains(piece.owner.as_str())
                && !imported_owners.contains(&piece.owner)
            {
                imported_owners.insert(piece.owner.clone());
            }
        }
        if items.is_empty()
            && audit.imported_artifacts.is_empty()
            && !worn.iter().any(Worn::has_accessory)
        {
            return Ok(None);
        }
        audit.invalid_other = list.len() - items.len() - audit.invalid_main;
        audit.conflicts = items.iter().filter(|p| p.owner == "归属冲突").count();
        imported_owners.retain(|owner| !instances.contains(owner.as_str()));
        audit.imported_owners = Some(imported_owners);
        let local = match local {
            Some(local) => local,
            None => loadout::Local::load(bytes)?,
        };
        Ok(Some(Self {
            audit,
            local,
            skipped: list.len() - items.len(),
            worn,
            items,
            path: path.to_owned(),
        }))
    }
}

// CLI 和 MCP 没有常驻的库快照。每次求解和复核推荐时读取同一库存的最新闭锁。
fn solve_single(inventory: &Inventory, hero: &Hero, goal: &Goal) -> Result<Vec<Build>, String> {
    let (plans, _) = vault::saved(&vault::folder(), inventory.key())?;
    if plans.is_empty() {
        return solve(inventory, hero, goal);
    }
    let reserved = vault::borrow_reserved(&plans, inventory, hero);
    solve_available(inventory, hero, goal, &reserved)
}

pub fn cli(args: &[String]) -> Result<(), String> {
    if matches!(args, [command] if command == "mcp") {
        return mcp::serve();
    }
    let catalog = Catalog::load()?;
    let output = match args {
        [cmd, path, dest] if cmd == "snapshot" => {
            let bytes = sync::read_limited(Path::new(path), 64 * 1024 * 1024)
                .ok_or_else(|| "无法读取源文件或文件超过 64 MiB".to_string())?;
            let doc: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let (mut converted, skipped) =
                capture::convert_account_data(&doc["rawSnapshot"]["accountData"])?;
            let input = doc["equipment"].as_array().ok_or("缺少百里装备清单")?;
            let expected = input
                .iter()
                .filter_map(|row| row["equipUid"].as_str())
                .collect::<std::collections::HashSet<_>>();
            let ids_out = ["items", "artifacts", "exclusives"]
                .into_iter()
                .flat_map(|k| converted[k].as_array().into_iter().flatten())
                .filter_map(|row| row["ingameId"].as_str().or_else(|| row["id"].as_str()))
                .collect::<std::collections::HashSet<_>>();
            if expected.len() != input.len() || expected != ids_out || skipped > 0 {
                return Err("装备、神器或专属清单与快照不一致，未写入".into());
            }
            let ids = doc["heroes"]
                .as_array()
                .ok_or("缺少百里英雄清单")?
                .iter()
                .filter_map(|h| h["unitUid"].as_str())
                .collect::<std::collections::HashSet<_>>();
            let listed_temp = ids
                .iter()
                .filter(|id| id.starts_with("temp:"))
                .copied()
                .collect::<std::collections::HashSet<_>>();
            let listed_normal = ids
                .iter()
                .filter(|id| !id.starts_with("temp:"))
                .copied()
                .collect::<std::collections::HashSet<_>>();
            converted["heroes"].as_array_mut().unwrap().retain(|h| {
                h["temporary"] == true
                    || h["id"]
                        .as_str()
                        .is_some_and(|id| listed_normal.contains(id))
            });
            let heroes = converted["heroes"].as_array().unwrap();
            let normal = heroes.iter().filter(|h| h["temporary"] != true).count();
            let temps = heroes
                .iter()
                .filter(|h| h["temporary"] == true)
                .filter_map(|h| h["id"].as_str())
                .collect::<std::collections::HashSet<_>>();
            if listed_normal.is_empty()
                || normal != listed_normal.len()
                || (!listed_temp.is_empty() && temps != listed_temp)
            {
                return Err("英雄清单与原始快照不一致".into());
            }
            let raw = serde_json::to_vec(&converted).map_err(|e| e.to_string())?;
            let data =
                Inventory::from_export(Path::new(dest), &raw, &converted)?.ok_or("快照没有装备")?;
            let dest_path = Path::new(dest);
            e7_core::storage::create_new(dest_path, &raw).map_err(|err| {
                if err.kind() == std::io::ErrorKind::AlreadyExists {
                    format!("目标文件已存在：{}", dest_path.display())
                } else {
                    err.to_string()
                }
            })?;
            json!({"converted":data.items.len(),"skipped":skipped,"audit":data.audit,"heroes":data.worn.len()})
        }
        [cmd, path] if cmd == "use-snapshot" || cmd == "check-snapshot" => {
            let data = if cmd == "use-snapshot" {
                vault::Snapshot::read_without_local(
                    Path::new(path),
                    &vault::loadouts_folder(),
                    &catalog,
                )?
            } else {
                vault::Snapshot::read(Path::new(path), &catalog)?
            };
            let inv = data.inventory.as_ref().ok_or("未包含库存")?;
            if inv.items.is_empty() || data.heroes.is_empty() {
                return Err("空库存".into());
            }
            let mut restored = 0;
            let mut matching = 0;
            let mut skills = [0usize; 3];
            let mut attached = [0usize; 3];
            let full = data.plans.iter().filter(|p| p.complete()).count();
            for plan in data.plans.iter().filter(|p| p.complete()) {
                let Some(mut hero) = catalog.heroes.get(&plan.hero).cloned() else {
                    continue;
                };
                hero.instance.clone_from(&plan.instance);
                let mut goal = vault::Plan::imported_goal(&hero, inv);
                let Some(build) = inv.restore_build(&hero, &goal, &plan.pieces, &data.indices)
                else {
                    continue;
                };
                restored += 1;
                if build.accessories.artifact.is_some() {
                    attached[0] += 1;
                }
                if build.accessories.exclusive_value.is_some() {
                    attached[1] += 1;
                }
                if build.imprint.is_some() {
                    attached[2] += 1;
                }
                if inv.current_build(&hero).is_some_and(|b| {
                    b.stats == build.stats
                        && b.pieces.iter().zip(&plan.pieces).all(|(p, id)| p.id == *id)
                }) {
                    matching += 1;
                }
                goal.battle.template = true;
                for n in 1..=3 {
                    if goal
                        .formula(inv, &hero, n)
                        .is_some_and(|f| f.estimate(&build) > 0.)
                    {
                        skills[n as usize - 1] += 1;
                    }
                }
            }
            if cmd == "use-snapshot" {
                if restored != full
                    || matching != restored
                    || inv.skipped > 0
                    || inv.audit.conflicts > 0
                {
                    return Err("配装、穿戴或库存校验未通过，未切换".into());
                }
                let dir = vault::folder();
                data.clone().confirm_latest(&dir, &catalog)?;
                let active = vault::Snapshot::open(&dir, data.entry.clone(), &catalog)?;
                let inventory = active.inventory.as_deref().ok_or("未包含库存")?;
                mcp::switch_inventory(inventory)?;
                sync::Source::library().remember()?;
            }
            json!({"items":inv.items.len(),"heroes":data.heroes.len(),"artifacts":data.artifacts.len(),"plans":data.plans.len(),"full":full,"restored":restored,"matching":matching,"attached":attached,"skill_counts":skills,"audit":inv.audit})
        }
        [cmd, path] if cmd == "audit" => Inventory::load(Path::new(path))?.audit_report(&catalog),
        [cmd] if cmd == "heroes" => {
            json!({"date":catalog.date,"complete":catalog.complete(),"heroes":catalog.heroes,"stat_order":LABELS,"sets":SETS})
        }
        [cmd, rest @ ..] if cmd == "update" && rest.len() <= 1 => {
            let (updated, status) = catalog.update(rest.first().map(Path::new))?;
            json!({"status":status,"date":updated.date,"total":updated.heroes.len(),"complete":updated.complete()})
        }
        [cmd, path, id, rest @ ..] if cmd == "solve" && rest.len() <= 1 => {
            let hero = catalog.heroes.get(id).ok_or("未知英雄 ID")?;
            let goal = rest
                .first()
                .map(|input| serde_json::from_str::<Goal>(input))
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_default();
            let inventory = Inventory::load(Path::new(path))?;
            let results = solve_single(&inventory, hero, &goal)?;
            let damage = goal
                .damage_skill
                .and_then(|n| goal.formula(&inventory, hero, n))
                .map(|formula| {
                    results
                        .iter()
                        .map(|plan| formula.estimate(plan))
                        .collect::<Vec<_>>()
                });
            json!({"damage_estimates":damage,"hero":hero,"goal":goal,"style":goal.style.unwrap_or_else(||hero.recommended()),"skipped":inventory.skipped,"stat_order":LABELS,"slots":SLOTS,"results":results})
        }
        [cmd, path] if cmd == "capture" && path == "pull" => report_json(&capture::finish_pull()?),
        [cmd, path] if cmd == "capture" => {
            report_json(&capture::finish_capture(Path::new(path), "pcap-file")?)
        }
        [cmd, path] if cmd == "cloud" && path == "sync" => {
            report_json(&cloud::sync_inventory(None, &catalog)?.0)
        }
        _ => {
            return Err(
                "gear heroes | gear update [百里助手.apk] | gear capture <抓包.pcap> | gear capture pull | gear cloud sync | gear solve <gear.txt> <英雄ID> [目标JSON]"
                    .into(),
            );
        }
    };
    println!("{output}");
    Ok(())
}

fn report_json(report: &capture::Report) -> Value {
    json!({
        "heroes": report.heroes,
        "items": report.items,
        "artifacts": report.artifacts,
        "exclusives": report.exclusives,
        "skipped": report.skipped,
        "notes": report.notes,
        "output": report.path,
    })
}
