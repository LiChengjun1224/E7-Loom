//! 数据采集：本机抓包 / 手机百里抓包文件 → 云端解析 → Fribbels 格式。
//!
//! 本机仅能捕获网卡上可见的游戏 TCP 包。代理或隧道可能改写端口或封装流量。
//! 上传直连百里云端解析，本机将 `account_data` 转成 Fribbels 导出供配装读取。

use super::*;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const CAPTURE_ENDPOINT: &str = "https://e7bot.top/captures";
const FILTER: &str = "tcp and (port 5222 or port 5333 or port 3333)";
const GAME_PORTS: [u16; 3] = [5222, 5333, 3333];
const SNAPLEN: u32 = 262144;
const KERNEL_BUFFER_BYTES: i32 = 16 * 1024 * 1024;
const MAX_PCAP_BYTES: u64 = 256 * 1024 * 1024;
const DEDUP_WINDOW: usize = 4096;
const COMMON_PROXY_PORTS: [u16; 8] = [7897, 7890, 7891, 7892, 10808, 10809, 1080, 2080];

#[derive(Clone, Debug)]
pub struct Report {
    pub heroes: usize,
    pub items: usize,
    pub artifacts: usize,
    pub exclusives: usize,
    pub skipped: usize,
    pub notes: Vec<String>,
    pub path: PathBuf,
}

// ---------------------------------------------------------------------------
// 静态表（与内置英雄库同源：assets/heroes.json.gz）
// ---------------------------------------------------------------------------

struct Static {
    date: String,
    digest: String,
    // code -> (type, level, xp)
    equip: HashMap<String, (String, u64, f64)>,
    // code -> 基础稀有度 grade（刻印档位推算用）
    hero_grade: HashMap<String, i64>,
    // itemSets id -> Fribbels 套装键（按中文名与 SETS.label 匹配，匹配不到不收录）
    sets: HashMap<String, &'static str>,
    reforgeable: std::collections::HashSet<String>,
    exp: [f64; 31],
    exp_artifact: [f64; 31],
    power: [f64; 31],
    grade_rate: HashMap<i64, f64>,
    devotion: [String; 8],
}

const EMBEDDED: &[u8] = include_bytes!("../../../../assets/heroes.json.gz");

fn statics() -> &'static Static {
    static BASE: OnceLock<Static> = OnceLock::new();
    BASE.get_or_init(|| Static::decode(catalog::UPDATED, EMBEDDED).expect("equipment catalog"))
}

fn equipment_cache() -> PathBuf {
    crate::app::default_profile_path().with_file_name("equipment-v1.bin")
}

impl Static {
    fn cached(&self) -> Option<Self> {
        let data = sync::read_limited(&equipment_cache(), 4_194_304 + 74)?;
        let date = std::str::from_utf8(data.get(..10)?).ok()?;
        let hash = std::str::from_utf8(data.get(10..74)?).ok()?;
        let bytes = &data[74..];
        if date < self.date.as_str() || hash != format!("{:x}", Sha256::digest(bytes)) {
            return None;
        }
        let next = Self::decode(date, bytes).ok()?;
        next.covers(self).then_some(next)
    }

    fn covers(&self, old: &Self) -> bool {
        old.equip
            .iter()
            .all(|(id, (kind, _, _))| self.equip.get(id).is_some_and(|v| v.0 == *kind))
            && old
                .sets
                .iter()
                .all(|(id, key)| self.sets.get(id) == Some(key))
            && self.equip.values().all(|(kind, level, xp)| {
                gear_slot(kind).is_none()
                    || ((1..=255).contains(level) && *xp > 0. && xp.is_finite())
            })
            && old.reforgeable.is_subset(&self.reforgeable)
            && old
                .grade_rate
                .keys()
                .all(|grade| self.grade_rate.get(grade).is_some_and(|v| *v > 0.))
            && self.power[..=15]
                .windows(2)
                .all(|pair| pair[0] > 0. && pair[1] > pair[0])
            && self.exp[..15]
                .iter()
                .chain(&self.exp_artifact[..30])
                .all(|v| *v > 0.)
    }

    fn decode(date: &str, bytes: &[u8]) -> Result<Self, String> {
        let source = catalog::inflate(bytes)?;
        let mut equip = HashMap::new();
        if let Some(map) = source["equipItems"].as_object() {
            for (code, entry) in map {
                equip.insert(
                    code.clone(),
                    (
                        text_of(entry.get("type")),
                        entry
                            .get("level")
                            .and_then(|v| number(Some(v)))
                            .unwrap_or_default() as u64,
                        number(entry.get("xp")).unwrap_or_default(),
                    ),
                );
            }
        }
        let mut hero_grade = HashMap::new();
        if let Some(map) = source["characters"].as_object() {
            for (code, entry) in map {
                if let Some(grade) = number(entry.get("grade")) {
                    hero_grade.insert(code.clone(), grade as i64);
                }
            }
        }
        let mut sets = HashMap::new();
        if let Some(map) = source["itemSets"].as_object() {
            for (id, entry) in map {
                let name = text_of(entry.get("name"));
                let label = name
                    .strip_suffix("套装")
                    .unwrap_or(&name)
                    .replace("生命值", "生命");
                if let Some(set) = SETS.iter().find(|set| set.1 == label) {
                    sets.insert(id.clone(), set.0);
                }
            }
        }
        let table = |key: &str, fallback: f64, out: &mut [f64; 31]| {
            if let Some(map) = source["itemEnhance"].as_object() {
                for (level, entry) in map {
                    if let Ok(level) = level.parse::<usize>()
                        && level < 31
                    {
                        out[level] = number(entry.get(key)).unwrap_or(fallback);
                    }
                }
            }
        };
        let (mut exp, mut exp_artifact, mut power) = ([0.0; 31], [0.0; 31], [1.0; 31]);
        table("exp", 0.0, &mut exp);
        table("exp_artifact", 0.0, &mut exp_artifact);
        table("power", 1.0, &mut power);
        let mut grade_rate = HashMap::new();
        if let Some(map) = source["itemGrade"].as_object() {
            for (grade, entry) in map {
                if let Ok(grade) = grade.parse::<i64>() {
                    grade_rate.insert(grade, number(entry.get("need_xp_rate")).unwrap_or(1.0));
                }
            }
        }
        let mut devotion: [String; 8] =
            ["Z", "D", "C", "B", "A", "S", "SS", "SSS"].map(str::to_string);
        if let Some(map) = source["devotionSkillGrade"].as_object() {
            for (index, entry) in map {
                if let Ok(index) = index.parse::<usize>()
                    && index < 8
                {
                    let grade = text_of(entry.get("grade"));
                    if !grade.is_empty() {
                        devotion[index] = grade;
                    }
                }
            }
        }
        Ok(Static {
            date: date.into(),
            digest: format!("{:x}", Sha256::digest(bytes)),
            equip,
            reforgeable: source["itemEquipUpgrade"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.keys().cloned())
                .collect(),
            hero_grade,
            sets,
            exp,
            exp_artifact,
            power,
            grade_rate,
            devotion,
        })
    }
}

// 只在新采集或显式导入遇到未知编号时检查公共表。打开已有库存仍使用原解析规则。
fn refresh_equipment(current: &Static) -> Result<Option<Static>, String> {
    let path = equipment_cache();
    let _guard = e7_core::storage::lock_writer(&path.with_added_extension("lock"))
        .map_err(|e| e.to_string())?;
    if let Some(newer) = current.cached().filter(|db| db.digest != current.digest) {
        return Ok(Some(newer));
    }
    let Some((date, bytes)) = catalog::metadata(&current.date, &current.digest, None)? else {
        return Ok(None);
    };
    let next = Static::decode(&date, &bytes)?;
    if !next.covers(current) {
        return Err("装备表校验失败，沿用现有数据".into());
    }
    let mut data = format!("{date}{}", next.digest).into_bytes();
    data.extend_from_slice(&bytes);
    e7_core::storage::replace(&path, &data).map_err(|e| e.to_string())?;
    Ok(Some(next))
}

pub(super) fn set_key(id: &str) -> Option<&'static str> {
    statics().sets.get(id).copied()
}

fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn number(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(number)) => number.as_f64().filter(|value| value.is_finite()),
        Some(Value::String(text)) => text.trim().parse().ok(),
        _ => None,
    }
}

/// 数值清理：去掉浮点噪声，整数以整数输出（与 Fribbels 导出的数值形态一致）。
fn clean(value: f64) -> Value {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded.fract() == 0.0 && rounded.abs() < 9.0e15 {
        json!(rounded as i64)
    } else {
        json!(rounded)
    }
}

// ---------------------------------------------------------------------------
// account_data → Fribbels {heroes, items}
// ---------------------------------------------------------------------------

/// wire 属性键 → (Fribbels 类型, 是否百分比)。百分比原始值为分数（0.08 = 8%）。
fn attr_of(key: &str) -> Option<(&'static str, bool)> {
    Some(match key {
        "att" => ("Attack", false),
        "att_rate" => ("AttackPercent", true),
        "def" => ("Defense", false),
        "def_rate" => ("DefensePercent", true),
        "max_hp" => ("Health", false),
        "max_hp_rate" => ("HealthPercent", true),
        "speed" => ("Speed", false),
        "cri" | "cri_rate" => ("CriticalHitChancePercent", true),
        "cri_dmg" | "cri_dmg_rate" => ("CriticalHitDamagePercent", true),
        "acc" | "acc_rate" => ("EffectivenessPercent", true),
        "res" | "res_rate" => ("EffectResistancePercent", true),
        _ => return None,
    })
}

fn entries(value: Option<&Value>) -> Vec<(Option<String>, &Value)> {
    match value {
        Some(Value::Array(list)) => list.iter().map(|item| (None, item)).collect(),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(key, item)| (Some(key.clone()), item))
            .collect(),
        _ => Vec::new(),
    }
}

/// 由累计经验推强化等级：逐级与静态表阈值比较（与百里客户端同一算法）。
fn enhance_of(
    db: &Static,
    total_exp: Option<f64>,
    grade: i64,
    template_xp: f64,
    artifact: bool,
    sk: i64,
) -> u8 {
    let cap: i64 = if artifact {
        (sk * 3 + 15).clamp(0, 30)
    } else {
        15
    };
    let Some(total) = total_exp else {
        // 突破决定强化上限，不代表实际已经强化。
        return 0;
    };
    let rate = db.grade_rate.get(&grade).copied().unwrap_or(1.0);
    let table = if artifact { &db.exp_artifact } else { &db.exp };
    let mut level = 0i64;
    while level < cap {
        let need = (rate * template_xp * table[level as usize] + 0.5).floor();
        if need <= 0.0 || total < need {
            break;
        }
        level += 1;
    }
    level as u8
}

fn source<'a>(account: &'a Value, name: &str) -> Option<&'a Value> {
    if account["sourceTimes"].get(name).is_some_and(Value::is_null) {
        return None;
    }
    account["sources"]
        .get(name)
        .filter(|v| v.is_array() || v.is_object())
}

fn needs_update(db: &Static, item: &Value) -> bool {
    let code = item["code"].as_str().unwrap_or_default();
    (!code.is_empty() && !db.equip.contains_key(code))
        || item["f"].as_str().is_some_and(|id| {
            id.starts_with("set_") && !db.sets.contains_key(id) && id != "set_armory"
        })
}

fn updated_templates<'a>(
    rows: impl Iterator<Item = &'a Value>,
) -> (Option<Static>, Option<String>) {
    let base = statics();
    let unknown: Vec<_> = rows.filter(|item| needs_update(base, item)).collect();
    if unknown.is_empty() {
        return (None, None);
    }
    let cached = base.cached();
    let db = cached.as_ref().unwrap_or(base);
    if unknown.iter().all(|item| !needs_update(db, item)) {
        return (cached, None);
    }
    match refresh_equipment(db) {
        Ok(next) => (next.or(cached), None),
        Err(err) => (cached, Some(format!("装备表更新失败：{err}"))),
    }
}

pub(super) fn normalize_import(doc: &mut Value, notes: &mut Vec<String>) -> bool {
    let mut changed = false;
    if doc["coverage"]["heroStorage"] == false {
        notes.push("英雄仓库未采集".into());
        if let Some(heroes) = doc.get_mut("heroes").and_then(Value::as_array_mut) {
            let count = heroes.len();
            heroes.retain(|hero| hero["storage"] != true && hero["storage"] != 1);
            changed |= heroes.len() != count;
        }
    }
    let missing_storage = doc["coverage"]["equipStorage"] == false;
    let rows = match doc {
        Value::Array(rows) => rows,
        _ => match doc.get_mut("items").and_then(Value::as_array_mut) {
            Some(rows) => rows,
            None => return changed,
        },
    };
    if missing_storage {
        notes.push("装备仓库未采集".into());
        let count = rows.len();
        rows.retain(|item| item["storage"] != true && item["storage"] != 1);
        changed |= rows.len() != count;
    }
    let (tables, warning) = updated_templates(
        rows.iter()
            .filter(|row| row["level"] == 0 || super::imported_set(row).is_none()),
    );
    if let Some(message) = warning {
        notes.push(message);
    }
    let db = tables.as_ref().unwrap_or_else(|| statics());
    let unresolved = rows
        .iter()
        .filter(|row| {
            row.get("main").is_some()
                && (super::imported_set(row).is_none()
                    && row["f"].as_str().is_none_or(|id| !db.sets.contains_key(id))
                    || (row["level"] == 0
                        && row["main"]["value"] == 0
                        && recover_piece(db, row).is_none()))
        })
        .count();
    if unresolved > 0 {
        notes.push(format!("未识别装备或套装 {unresolved} 件"));
    }
    if tables.is_none() {
        return changed;
    }
    for row in rows {
        if let Some(recovered) = recover_piece(db, row) {
            *row = recovered;
            changed = true;
        }
        if super::imported_set(row).is_none()
            && let Some(set) = row["f"].as_str().and_then(|id| db.sets.get(id))
        {
            row["set"] = json!(set);
            changed = true;
        }
    }
    changed
}

pub fn convert_account_data(doc: &Value) -> Result<(Value, usize), String> {
    convert_with_tables(doc, statics())
}

fn convert_with_tables(doc: &Value, db: &Static) -> Result<(Value, usize), String> {
    let account = doc;
    let captured = |name: &str| source(account, name).is_some();
    let mut heroes: Vec<Value> = Vec::new();
    let mut other_units: Vec<Value> = Vec::new();
    let mut by_instance: HashMap<String, usize> = HashMap::new();
    let mut skipped = 0usize;
    for (source_name, temp) in [
        ("units", false),
        ("stored_units", false),
        ("gacha_temp_inventory", true),
    ] {
        for (key, hero) in entries(source(account, source_name)) {
            let mut code = text_of(hero.get("code"));
            if temp && code.is_empty() {
                code = key.clone().unwrap_or_default();
            }
            if !code.starts_with('c') || code.len() < 2 {
                // 非英雄单位（怪物/灵魂等）不参与配装，但保留在导出文件里避免信息丢失。
                if !temp && !code.is_empty() && hero.is_object() {
                    other_units.push(hero.clone());
                }
                continue;
            }
            if temp {
                // 临时背包只有 code/count，没有实例 id，按英雄编码生成 temp: 实例；
                // 同名条目合并持有数量，不因主库已有同编码英雄而丢弃。
                let count = number(hero.get("count"))
                    .filter(|value| *value > 0.0)
                    .unwrap_or(1.0);
                let instance = format!("temp:{code}");
                if let Some(&at) = by_instance.get(&instance) {
                    let total = number(heroes[at].get("count")).unwrap_or(1.0) + count;
                    heroes[at]["count"] = clean(total);
                    continue;
                }
                let mut record = serde_json::Map::new();
                record.insert("code".into(), json!(code));
                record.insert("id".into(), json!(instance));
                record.insert("count".into(), clean(count));
                record.insert("temporary".into(), json!(true));
                by_instance.insert(instance, heroes.len());
                heroes.push(Value::Object(record));
                continue;
            }
            let raw_id = text_of(hero.get("id"));
            let instance = if !raw_id.is_empty() {
                raw_id
            } else if let Some(key) = &key {
                key.clone()
            } else {
                code.clone()
            };
            if by_instance.contains_key(&instance) {
                continue;
            }
            let mut record = serde_json::Map::new();
            record.insert("code".into(), json!(code));
            record.insert("id".into(), json!(instance));
            if source_name == "stored_units" {
                record.insert("storage".into(), json!(true));
            }
            for (key, field) in [
                ("g", "stars"),
                ("z", "awakening"),
                ("s", "skillEnhance"),
                ("stree", "skillTree"),
                ("exp", "exp"),
            ] {
                if let Some(value) = hero.get(key) {
                    record.insert(field.into(), value.clone());
                }
            }
            // 刻印：d 为档位偏移，结合英雄基础稀有度推 grade 字母；
            // opt 倒数第 3 位为 '2' 表示自身（专心），否则群阵。
            if let Some(d) = number(hero.get("d")).filter(|d| *d > 0.0) {
                let base = db
                    .hero_grade
                    .get(&code)
                    .copied()
                    .unwrap_or_else(|| number(hero.get("g")).unwrap_or_default() as i64);
                let index = ((base.max(3) + d as i64 - 3).clamp(0, 7)) as usize;
                let opt = text_of(hero.get("opt"));
                let formatted = format!("{:0>10}", opt.trim());
                let mode = if formatted.chars().nth(8) == Some('2') {
                    "self"
                } else {
                    "team"
                };
                record.insert(
                    "imprint".into(),
                    json!({"mode": mode, "grade": db.devotion[index]}),
                );
            }
            by_instance.insert(instance, heroes.len());
            heroes.push(Value::Object(record));
        }
    }

    let mut unknown = 0;
    let mut artifacts = Vec::new();
    let mut exclusives = Vec::new();
    let mut items: Vec<Value> = Vec::new();
    for source_name in ["equips", "equip_storage"] {
        for (key, equip) in entries(source(account, source_name)) {
            let code = text_of(equip.get("code"));
            let Some((kind, level, template_xp)) = db.equip.get(&code).cloned() else {
                if !code.is_empty() {
                    unknown += 1;
                }
                skipped += 1;
                continue;
            };
            let wearer = text_of(equip.get("p"));
            let grade = number(equip.get("g")).unwrap_or_default() as i64;
            // 原始库存省略零突破；旧版转换后的导出则不能据此推断。
            let breaks = equip
                .get("sk")
                .map_or(Some(0.), |v| number(Some(v)))
                .filter(|n| n.fract() == 0. && (0.0..=5.0).contains(n))
                .map(|n| n as u8);
            let sk = i64::from(breaks.unwrap_or_default());
            let total_exp = number(equip.get("e"));
            let ops: Vec<(String, f64)> = equip
                .get("op")
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter_map(|row| {
                            let row = row.as_array()?;
                            Some((text_of(row.first()), number(row.get(1))?))
                        })
                        .collect()
                })
                .unwrap_or_default();
            match kind.as_str() {
                "artifact" => {
                    let level = enhance_of(db, total_exp, grade, template_xp, true, sk);
                    let mut artifact =
                        json!({"id":text_of(equip.get("id")),"code":code,"level":level});
                    if let Some(n) = breaks {
                        artifact["limitBreak"] = json!(n);
                    }
                    if !wearer.is_empty() {
                        artifact["equippedById"] = json!(wearer);
                    }
                    artifacts.push(artifact);
                    if let Some(&at) = by_instance.get(&wearer) {
                        heroes[at]["artifact"] = json!(code);
                        heroes[at]["artifactLevel"] = json!(level);
                    }
                }
                "exclusive" => {
                    exclusives.push(json!({"id":text_of(equip.get("id")),"code":code,"equippedById":wearer,"attributes":equip["op"]}));
                    if let Some(&at) = by_instance.get(&wearer)
                        && let Some((attr, raw)) = ops.first()
                        && let Some((_, percent)) = attr_of(attr)
                    {
                        heroes[at]["exclusiveEquipment"] = json!(code);
                        heroes[at]["exclusiveValue"] =
                            clean(if percent { *raw * 100.0 } else { *raw });
                    }
                }
                "weapon" | "helm" | "armor" | "neck" | "ring" | "boot" => {
                    if equip["f"]
                        .as_str()
                        .is_some_and(|id| !id.is_empty() && !db.sets.contains_key(id))
                    {
                        unknown += 1;
                        skipped += 1;
                        continue;
                    }
                    if equip["op"]
                        .as_array()
                        .is_none_or(|rows| rows.len() != ops.len())
                        || ops.iter().any(|(key, n)| {
                            !n.is_finite() || (!key.starts_with("ek_") && attr_of(key).is_none())
                        })
                        || equip["op"][0]
                            .as_array()
                            .and_then(|op| number(op.get(1)))
                            .is_none_or(|n| !n.is_finite() || n <= 0.)
                    {
                        skipped += 1;
                        continue;
                    }
                    let Some(row) = convert_piece(
                        db,
                        equip,
                        key,
                        &kind,
                        level,
                        template_xp,
                        grade,
                        sk,
                        total_exp,
                        &ops,
                        if source_name == "equip_storage" || !by_instance.contains_key(&wearer) {
                            String::new()
                        } else {
                            wearer
                        },
                    ) else {
                        skipped += 1;
                        continue;
                    };
                    let mut row = row;
                    row["equipCode"] = json!(code);
                    if level == 85
                        && row["enhance"] == 15
                        && db.reforgeable.contains(&code)
                        && let Some(stats) = forecast(&row, equip)
                    {
                        row["reforgeable"] = json!(1);
                        row["reforgedStats"] = stats;
                    }
                    if source_name == "equip_storage" {
                        row["storage"] = json!(true);
                    }
                    items.push(row);
                }
                _ => skipped += 1,
            }
        }
    }

    if heroes.is_empty() && items.is_empty() {
        return Err("云端未返回可用英雄或装备数据".into());
    }
    let coverage = json!({
        "unknownEquipment": unknown,
        "heroStorage": captured("stored_units"),
        "equipStorage": captured("equip_storage"),
        "tempInventory": captured("gacha_temp_inventory"),
        "otherUnits": other_units.len(),
    });
    Ok((
        json!({
            "heroes": heroes,
            "items": items,
            "artifacts": artifacts,
            "exclusives": exclusives,
            "otherUnits": other_units,
            "coverage": coverage,
        }),
        skipped,
    ))
}

fn coverage_notes(doc: &Value) -> Vec<String> {
    let coverage = &doc["coverage"];
    let mut notes = Vec::new();
    for (key, note) in [
        ("heroStorage", "英雄仓库未采集"),
        ("equipStorage", "装备仓库未采集"),
        ("tempInventory", "临时背包未采集"),
    ] {
        if coverage[key].as_bool() == Some(false) {
            notes.push(note.to_owned());
        }
    }
    if let Some(count) = coverage["unknownEquipment"].as_u64().filter(|n| *n > 0) {
        notes.push(format!("未识别装备或套装 {count} 件"));
    }
    notes
}

// 只从完整强化记录计算；转换行是替换，不是新一次强化。增量对照 Fribbels reforge.js。
fn forecast(item: &Value, equip: &Value) -> Option<Value> {
    let main = item["main"]["type"].as_str()?;
    let target = match main {
        "Attack" => 525,
        "Health" => 2835,
        "Defense" => 310,
        "Speed" => 45,
        "CriticalHitChancePercent" => 60,
        "CriticalHitDamagePercent" => 70,
        _ if main.ends_with("Percent") => 65,
        _ => return None,
    };
    let mut out = json!({"mainType":main,"mainValue":target});
    let mut rolls = HashMap::<&str, usize>::new();
    for op in equip["op"].as_array()?.iter().skip(1) {
        if op[2] == "c" {
            continue;
        }
        if !op[2].is_null() {
            return None;
        }
        *rolls.entry(attr_of(op[0].as_str()?)?.0).or_default() += 1;
    }
    if rolls.len() != 4 || rolls.values().sum::<usize>() != item["grade"].as_u64()? as usize + 4 {
        return None;
    }
    for stat in item["substats"].as_array()? {
        let name = stat["type"].as_str()?;
        let n = *rolls.get(name)?;
        if !(1..=6).contains(&n) {
            return None;
        }
        let bonus = match name {
            "Attack" => 11 * n,
            "Health" => 56 * n,
            "Defense" => 9 * n,
            "Speed" => (n - 1).min(4),
            "CriticalHitChancePercent" => n,
            "CriticalHitDamagePercent" => [0, 1, 2, 3, 4, 6, 7][n],
            _ if name.ends_with("Percent") => [0, 1, 3, 4, 5, 7, 8][n],
            _ => return None,
        };
        out[name] = clean(stat["value"].as_f64()? + bonus as f64);
    }
    Some(out)
}

fn gear_slot(kind: &str) -> Option<usize> {
    ["weapon", "helm", "armor", "neck", "ring", "boot"]
        .iter()
        .position(|name| *name == kind)
}

fn main_stat(db: &Static, key: &str, raw: f64, enhance: u8) -> Option<(&'static str, Value)> {
    let (name, percent) = attr_of(key)?;
    let power = db.power[enhance as usize];
    let value = raw * power * if percent { 100.0 } else { 1.0 };
    if !(0.0..=10000.0).contains(&value) {
        return None;
    }
    Some((name, clean(value)))
}

// 导出器缺少装备模板时会写入零等级和零主属性，原始 op 仍保留强化前的数值。
pub(super) fn recover_unknown_piece(item: &Value) -> Option<Value> {
    recover_piece(statics(), item)
}

fn recover_piece(db: &Static, item: &Value) -> Option<Value> {
    if item["level"] != 0 || item["main"]["value"].as_f64()? != 0.0 {
        return None;
    }
    let (kind, level, _) = db.equip.get(item["code"].as_str()?)?;
    let slot = SLOT_KEYS[gear_slot(kind)?];
    if *level == 0 || (!item["gear"].is_null() && item["gear"] != slot) {
        return None;
    }
    let enhance = item["enhance"].as_u64().filter(|n| *n <= 15)?;
    let op = item["op"][0].as_array()?;
    let (name, value) = main_stat(db, op.first()?.as_str()?, number(op.get(1))?, enhance as u8)?;
    if item["main"]["type"] != name || value.as_f64()? <= 0.0 {
        return None;
    }
    let mut recovered = item.clone();
    recovered["level"] = json!(level);
    recovered["gear"] = json!(slot);
    recovered["main"]["value"] = value;
    Some(recovered)
}

#[allow(clippy::too_many_arguments)]
fn convert_piece(
    db: &Static,
    equip: &Value,
    key: Option<String>,
    kind: &str,
    level: u64,
    template_xp: f64,
    grade: i64,
    sk: i64,
    total_exp: Option<f64>,
    ops: &[(String, f64)],
    wearer: String,
) -> Option<Value> {
    let gear = gear_slot(kind)?;
    let set = db.sets.get(equip["f"].as_str()?)?;
    let (main_key, main_raw) = ops.first()?;
    let enhance = enhance_of(db, total_exp, grade, template_xp, false, sk);
    let (main_type, main_value) = main_stat(db, main_key, *main_raw, enhance)?;
    // 副属性按类型聚合（与 Fribbels 存档形态一致）；与主属性同类型的一行舍弃，
    // 避免整件被解析层因重复属性拒绝。ek_* 为套装效果标记行，不入词条。
    let mut aggregated: Vec<(&'static str, f64)> = Vec::new();
    for (attr, raw) in &ops[1..] {
        if attr.starts_with("ek_") {
            continue;
        }
        let Some((fribbels, percent)) = attr_of(attr) else {
            continue;
        };
        if fribbels == main_type {
            continue;
        }
        let value = raw * if percent { 100.0 } else { 1.0 };
        if let Some(existing) = aggregated.iter_mut().find(|(name, _)| *name == fribbels) {
            existing.1 += value;
        } else {
            aggregated.push((fribbels, value));
        }
    }
    if aggregated.len() > 4
        || aggregated
            .iter()
            .any(|(_, value)| !(0.0..=10000.0).contains(value))
    {
        return None;
    }
    let mut item = serde_json::Map::new();
    item.insert("gear".into(), json!(SLOT_KEYS[gear]));
    item.insert("set".into(), json!(set));
    item.insert("level".into(), json!(level));
    item.insert("enhance".into(), json!(enhance));
    if (1..=5).contains(&grade) {
        item.insert("grade".into(), json!(grade));
    }
    let instance = text_of(equip.get("id"));
    let instance = if !instance.is_empty() {
        instance
    } else {
        key.unwrap_or_default()
    };
    if !instance.is_empty() {
        item.insert("ingameId".into(), json!(instance));
    }
    if !wearer.is_empty() {
        item.insert("equippedById".into(), json!(wearer));
    }
    item.insert(
        "main".into(),
        json!({"type": main_type, "value": main_value}),
    );
    // 原始 op 的 c 行标记转换，u 行仅为重铸。按属性匹配，避免聚合后行号错位。
    let modified: Vec<_> = equip["op"]
        .as_array()?
        .iter()
        .skip(1)
        .filter(|row| row[2] == "c")
        .filter_map(|row| Some(attr_of(row[0].as_str()?)?.0))
        .collect();
    item.insert(
        "substats".into(),
        Value::Array(
            aggregated
                .iter()
                .map(|(name, value)| {
                    let mut stat = json!({"type": name, "value": clean(*value)});
                    if modified.contains(name) {
                        stat["modified"] = Value::Bool(true);
                    }
                    stat
                })
                .collect(),
        ),
    );
    Some(Value::Object(item))
}

/// 云端响应 → account_data → Fribbels 文档，并给出条数。
fn account_data(response: &Value) -> Result<&Value, String> {
    if let Some(error) = response.get("error").and_then(Value::as_str)
        && !error.is_empty()
    {
        return Err(format!("云端解析失败：{error}"));
    }
    let account = response
        .get("game_account")
        .and_then(|game| game.get("account_data"))
        .or_else(|| response.get("account_data"))
        .or_else(|| response.get("accountData"))
        .unwrap_or(response);
    Ok(account)
}

#[cfg(test)]
pub fn convert_response(response: &Value) -> Result<(Value, Report), String> {
    convert_report(account_data(response)?, statics())
}

fn convert_report(account: &Value, db: &Static) -> Result<(Value, Report), String> {
    let (doc, skipped) = convert_with_tables(account, db)?;
    let report = Report {
        heroes: doc["heroes"].as_array().map_or(0, Vec::len),
        items: doc["items"].as_array().map_or(0, Vec::len),
        artifacts: doc["artifacts"].as_array().map_or(0, Vec::len),
        exclusives: doc["exclusives"].as_array().map_or(0, Vec::len),
        skipped,
        notes: coverage_notes(&doc),
        path: PathBuf::new(),
    };
    Ok((doc, report))
}

// ---------------------------------------------------------------------------
// 上传解析（curl 子进程，与 catalog 下载同一路径；显式触发、绕过环境代理）
// ---------------------------------------------------------------------------

pub(super) fn curl_command() -> Result<std::process::Command, String> {
    #[cfg(windows)]
    let mut command = std::process::Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").ok_or("系统目录不可用")?)
            .join("System32/curl.exe"),
    );
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    #[cfg(not(windows))]
    let mut command = std::process::Command::new("curl");
    Ok(command)
}

pub fn upload_pcap(path: &Path, interface: &str) -> Result<Value, String> {
    let mut file = fs::File::open(path).map_err(|_| "无法读取抓包文件")?;
    let metadata = file.metadata().map_err(|_| "无法读取抓包文件")?;
    let size = metadata.len();
    if size == 0 {
        return Err("抓包文件为空：未捕获到游戏流量".into());
    }
    if size > MAX_PCAP_BYTES {
        return Err(format!(
            "抓包文件超过 {} MiB，请缩短采集时间",
            MAX_PCAP_BYTES / 1024 / 1024
        ));
    }
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).map_err(|_| "无法读取抓包文件")?;
    let endpoint = std::env::var("E7_CAPTURE_ENDPOINT")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| CAPTURE_ENDPOINT.to_string());
    let proto = if endpoint.starts_with("https://") {
        "=https"
    } else if endpoint.starts_with("http://127.0.0.1")
        || endpoint.starts_with("http://localhost")
        || endpoint.starts_with("http://[::1]")
    {
        "=http"
    } else {
        return Err("抓包上传地址仅允许 https://（或本机测试地址）".into());
    };
    let stamp = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |delta| delta.as_secs());
    let escaped_path = path
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let args = [
        "-q".to_string(),
        "-sS".to_string(),
        "-f".to_string(),
        // 不走环境/系统代理：上传通道直连，避免代理残留配置让请求失败或被转发。
        "--noproxy".to_string(),
        "*".to_string(),
        "--proto".to_string(),
        proto.to_string(),
        "--max-time".to_string(),
        "180".to_string(),
        "--form-string".to_string(),
        format!("client_version={}", env!("CARGO_PKG_VERSION")),
        "--form-string".to_string(),
        format!("os={}-{}", std::env::consts::OS, std::env::consts::ARCH),
        "--form-string".to_string(),
        format!("arch={}", std::env::consts::ARCH),
        "--form-string".to_string(),
        format!("interface={interface}"),
        "--form-string".to_string(),
        format!("filter={FILTER}"),
        "--form-string".to_string(),
        "capture_categories=clan_war,heroes,equipment,lota".to_string(),
        "--form-string".to_string(),
        format!("started_at={stamp}"),
        "--form-string".to_string(),
        format!("stopped_at={stamp}"),
        "--form-string".to_string(),
        format!("sha256={:x}", hash.finalize()),
        "--form-string".to_string(),
        format!("file_size={size}"),
        "-F".to_string(),
        format!(r#"file=@"{escaped_path}";type=application/vnd.tcpdump.pcap"#),
        "--".to_string(),
        endpoint,
    ];
    const MAX_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;
    use std::io::Read;
    let mut attempt = 0;
    loop {
        let mut child = curl_command()?
            .args(&args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|_| "系统 curl 不可用")?;
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        if let Some(out) = child.stdout.take() {
            out.take(MAX_RESPONSE_BYTES + 1)
                .read_to_end(&mut stdout)
                .map_err(|_| "读取上传响应失败")?;
        }
        if let Some(err) = child.stderr.take() {
            let _ = err.take(64 * 1024).read_to_end(&mut stderr);
        }
        let status = child.wait().map_err(|_| "等待上传进程失败")?;
        if stdout.len() as u64 > MAX_RESPONSE_BYTES {
            return Err("云端返回内容过大，已中止解析".into());
        }
        if status.success() {
            return serde_json::from_slice(&stdout).map_err(|_| "云端返回无法识别".to_string());
        }
        // 传输层抖动重试一次；HTTP 错误（curl 22）与参数错误不重试。
        if attempt == 0 && matches!(status.code(), Some(7 | 28 | 35 | 52 | 56)) {
            attempt += 1;
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }
        return Err(format!(
            "上传解析失败（curl {}）：{}",
            status,
            String::from_utf8_lossy(&stderr).trim()
        ));
    }
}

pub fn capture_dir() -> PathBuf {
    crate::app::default_profile_path()
        .parent()
        .map(|parent| parent.join("gear-captures"))
        .unwrap_or_else(|| PathBuf::from("gear-captures"))
}

pub fn output_path() -> PathBuf {
    capture_dir().join("latest.json")
}

/// 抓包文件 → 上传解析 → 写最新 Fribbels 导出文件（供既有同步链路读入）。
pub fn finish_capture(pcap: &Path, interface: &str) -> Result<Report, String> {
    let response = upload_pcap(pcap, interface)?;
    save_export(&response, output_path())
}

pub(super) fn save_export(response: &Value, path: PathBuf) -> Result<Report, String> {
    let (doc, mut report) = prepare_export(response)?;
    save_json(&path, &doc)?;
    report.path = path;
    Ok(report)
}

pub(super) fn prepare_export(response: &Value) -> Result<(Value, Report), String> {
    let account = account_data(response)?;
    if source(account, "equips").is_none() || source(account, "units").is_none() {
        return Err("快照缺少装备背包或英雄清单，已保留原库存".into());
    }
    for name in [
        "units",
        "stored_units",
        "equips",
        "equip_storage",
        "gacha_temp_inventory",
    ] {
        let rows = &account["sources"][name];
        if !rows.is_null() && !rows.is_array() && !rows.is_object() {
            return Err(format!("快照中 {name} 格式异常，已保留原库存"));
        }
    }
    let mut heroes = std::collections::HashSet::new();
    for name in ["units", "stored_units"] {
        for (key, row) in entries(source(account, name)) {
            if text_of(row.get("code")).is_empty() {
                return Err("英雄快照记录缺少编号，已保留原库存".into());
            }
            if let Some(id) = identifier(&row["id"]).or(key)
                && !heroes.insert(id)
            {
                return Err("英雄实例编号重复，已保留原库存".into());
            }
        }
    }
    let rows = ["equips", "equip_storage"]
        .into_iter()
        .flat_map(|key| entries(source(account, key)))
        .map(|(_, item)| item);
    let (tables, warning) = updated_templates(rows);
    let (doc, mut report) = convert_report(account, tables.as_ref().unwrap_or_else(|| statics()))?;
    if let Some(message) = warning {
        report.notes.push(message);
    }
    if report.skipped > doc["coverage"]["unknownEquipment"].as_u64().unwrap_or(0) as usize {
        return Err(format!(
            "快照含异常装备记录，已保留原库存（跳过 {} 条）",
            report.skipped
        ));
    }
    if report.items == 0 {
        return Err(format!(
            "快照没有可用装备，已保留原库存（跳过 {} 条）",
            report.skipped
        ));
    }
    let mut ids = std::collections::HashSet::new();
    let mut occupied = std::collections::HashSet::new();
    for (index, row) in doc["items"].as_array().unwrap().iter().enumerate() {
        let piece = Piece::parse(row, index).ok_or("装备数据不完整，已保留原库存")?;
        if !piece.stable || !ids.insert(piece.id) {
            return Err("装备实例编号缺失或重复，已保留原库存".into());
        }
        if !piece.owner.is_empty() && !occupied.insert((piece.owner, piece.slot)) {
            return Err("同一英雄的装备部位重复，已保留原库存".into());
        }
        if piece.main.amount <= 0. || piece.subs.iter().any(|s| s.amount <= 0.) {
            return Err("装备属性异常，已保留原库存".into());
        }
    }
    Ok((doc, report))
}

// ---------------------------------------------------------------------------
// 本机抓包（Npcap 动态加载，无编译期 SDK 依赖；写入 LINKTYPE_RAW pcap）
// ---------------------------------------------------------------------------

pub fn write_pcap_header(writer: &mut impl Write) -> std::io::Result<()> {
    writer.write_all(&0xa1b2c3d4u32.to_le_bytes())?;
    writer.write_all(&2u16.to_le_bytes())?;
    writer.write_all(&4u16.to_le_bytes())?;
    writer.write_all(&0i32.to_le_bytes())?;
    writer.write_all(&0u32.to_le_bytes())?;
    writer.write_all(&SNAPLEN.to_le_bytes())?;
    writer.write_all(&101u32.to_le_bytes()) // LINKTYPE_RAW：裸 IP 包
}

pub fn write_pcap_record(
    writer: &mut impl Write,
    sec: u32,
    usec: u32,
    packet: &[u8],
) -> std::io::Result<()> {
    writer.write_all(&sec.to_le_bytes())?;
    writer.write_all(&usec.to_le_bytes())?;
    writer.write_all(&(packet.len() as u32).to_le_bytes())?;
    writer.write_all(&(packet.len() as u32).to_le_bytes())?;
    writer.write_all(packet)
}

/// 去掉链路层头，校验为 IPv4/TCP；若 `ports` 命中源或目的端口则返回裸 IP 包。
fn strip_link_ports<'a>(datalink: i32, packet: &'a [u8], ports: &[u16]) -> Option<&'a [u8]> {
    let ip = match datalink {
        1 => {
            // Ethernet（支持单层/多层 VLAN）
            let mut offset = 14usize;
            let ether_type = |at: usize| -> Option<u16> {
                packet
                    .get(at..at + 2)
                    .map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]))
            };
            let mut kind = ether_type(12)?;
            while kind == 0x8100 || kind == 0x88a8 {
                offset += 4;
                kind = ether_type(offset - 2)?;
            }
            if kind != 0x0800 {
                return None;
            }
            packet.get(offset..)?
        }
        0 | 108 => packet.get(4..)?, // BSD loopback / LINKTYPE_LOOPBACK
        113 => {
            // Linux cooked capture v1
            if u16::from_be_bytes([*packet.get(14)?, *packet.get(15)?]) != 0x0800 {
                return None;
            }
            packet.get(16..)?
        }
        12 | 101 | 228 => packet, // raw IP（含 Clash/v2rayN/Wintun TUN 虚拟网卡）
        _ => return None,
    };
    let version = *ip.first()? >> 4;
    if version != 4 {
        return None;
    }
    let header_len = ((*ip.first()? & 0x0f) as usize) * 4;
    if header_len < 20 || ip.len() < header_len + 20 || ip[9] != 6 {
        return None;
    }
    let total = u16::from_be_bytes([ip[2], ip[3]]) as usize;
    let ip = if total >= header_len + 20 && total <= ip.len() {
        &ip[..total]
    } else if total > 0 && total < header_len + 20 {
        return None;
    } else {
        ip
    };
    let src = u16::from_be_bytes([ip[header_len], ip[header_len + 1]]);
    let dst = u16::from_be_bytes([ip[header_len + 2], ip[header_len + 3]]);
    (ports.contains(&src) || ports.contains(&dst)).then_some(ip)
}

/// 去掉链路层头，并校验为 IPv4/TCP 且端口命中游戏端口。返回裸 IP 包。
pub fn strip_link(datalink: i32, packet: &[u8]) -> Option<&[u8]> {
    strip_link_ports(datalink, packet, &GAME_PORTS)
}

fn parse_port_from_proxy_spec(spec: &str) -> Vec<u16> {
    let mut out = Vec::new();
    for part in spec.split([';', ',']) {
        let part = part.trim();
        let part = part.split_once('=').map_or(part, |(_, rhs)| rhs.trim());
        let part = part
            .split_once("://")
            .map_or(part, |(_, rhs)| rhs)
            .split('/')
            .next()
            .unwrap_or_default();
        let part = part.rsplit_once('@').map_or(part, |(_, rhs)| rhs);
        if let Some((host, port_str)) = part.rsplit_once(':')
            && matches!(host, "127.0.0.1" | "localhost" | "[::1]")
            && let Ok(port) = port_str.parse::<u16>()
            && port > 0
            && !GAME_PORTS.contains(&port)
            && !out.contains(&port)
        {
            out.push(port);
        }
    }
    out
}

fn detect_local_proxy_ports() -> Vec<u16> {
    let mut ports = Vec::new();
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(val) = std::env::var(key) {
            for port in parse_port_from_proxy_spec(&val) {
                if !ports.contains(&port) {
                    ports.push(port);
                }
            }
        }
    }
    #[cfg(windows)]
    {
        // 读取 Windows Internet Settings 里的本地代理端口（即便 ProxyEnable=0 也常被软件读取）。
        let mut reg = std::process::Command::new("reg");
        std::os::windows::process::CommandExt::creation_flags(&mut reg, 0x08000000);
        if let Ok(output) = reg
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
                "/v",
                "ProxyServer",
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .output()
            && output.status.success()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                if let Some(rest) = line.split("REG_SZ").nth(1) {
                    for port in parse_port_from_proxy_spec(rest) {
                        if !ports.contains(&port) {
                            ports.push(port);
                        }
                    }
                }
            }
        }
    }
    for port in COMMON_PROXY_PORTS {
        if !ports.contains(&port) {
            ports.push(port);
        }
    }
    ports
}

fn internet_checksum(mut sum: u32, data: &[u8]) -> u16 {
    let mut chunks = data.chunks_exact(2);
    for chunk in &mut chunks {
        sum += u32::from(u16::from_be_bytes([chunk[0], chunk[1]]));
    }
    if let Some(&last) = chunks.remainder().first() {
        sum += u32::from(last) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

fn build_raw_ipv4_tcp(
    src_ip: [u8; 4],
    dst_ip: [u8; 4],
    src_port: u16,
    dst_port: u16,
    seq: u32,
    ack: u32,
    flags: u8,
    window: u16,
    payload: &[u8],
) -> Vec<u8> {
    let total_len = (40 + payload.len()).min(u16::MAX as usize);
    let payload = &payload[..total_len - 40];
    let mut pkt = vec![0u8; total_len];
    // IPv4 header (20 bytes)
    pkt[0] = 0x45;
    pkt[2..4].copy_from_slice(&(total_len as u16).to_be_bytes());
    pkt[6] = 0x40; // DF
    pkt[8] = 64; // TTL
    pkt[9] = 6; // TCP
    pkt[12..16].copy_from_slice(&src_ip);
    pkt[16..20].copy_from_slice(&dst_ip);
    let ip_cksum = internet_checksum(0, &pkt[..20]);
    pkt[10..12].copy_from_slice(&ip_cksum.to_be_bytes());

    // TCP header (20 bytes)
    pkt[20..22].copy_from_slice(&src_port.to_be_bytes());
    pkt[22..24].copy_from_slice(&dst_port.to_be_bytes());
    pkt[24..28].copy_from_slice(&seq.to_be_bytes());
    pkt[28..32].copy_from_slice(&ack.to_be_bytes());
    pkt[32] = 0x50; // data offset = 20 bytes
    pkt[33] = flags;
    pkt[34..36].copy_from_slice(&window.to_be_bytes());
    pkt[40..].copy_from_slice(payload);

    let tcp_len = (20 + payload.len()) as u32;
    let mut pseudo = 0u32;
    pseudo += u32::from(u16::from_be_bytes([src_ip[0], src_ip[1]]));
    pseudo += u32::from(u16::from_be_bytes([src_ip[2], src_ip[3]]));
    pseudo += u32::from(u16::from_be_bytes([dst_ip[0], dst_ip[1]]));
    pseudo += u32::from(u16::from_be_bytes([dst_ip[2], dst_ip[3]]));
    pseudo += 6 + tcp_len;
    let tcp_cksum = internet_checksum(pseudo, &pkt[20..]);
    pkt[36..38].copy_from_slice(&tcp_cksum.to_be_bytes());
    pkt
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TunnelProto {
    HttpConnect,
    Socks5,
}

#[derive(Debug)]
enum TunnelState {
    Probing {
        c2s_buf: Vec<u8>,
        c2s_base_seq: Option<u32>,
    },
    Handshaking {
        proto: TunnelProto,
        target_port: u16,
        c2s_skip: u32,
        c2s_base_seq: u32,
        s2c_buf: Vec<u8>,
        s2c_base_seq: Option<u32>,
    },
    Active {
        target_port: u16,
        c2s_skip: u32,
        s2c_skip: u32,
        handshake_emitted: bool,
        c2s_init_seq: u32,
        s2c_init_seq: u32,
    },
    Ignored,
}

/// 本机回环代理隧道解包器（支持 HTTP CONNECT 与 SOCKS5）。
/// 仅提取目标端口命中游戏端口（5222/5333/3333）的隧道流量，其余代理流量全部丢弃。
struct ProxyUnwrapper {
    proxy_ports: Vec<u16>,
    streams: HashMap<(u16, u16), TunnelState>,
    order: VecDeque<(u16, u16)>,
}

impl ProxyUnwrapper {
    const MAX_STREAMS: usize = 512;
    const CLIENT_IP: [u8; 4] = [10, 200, 0, 2];
    const SERVER_IP: [u8; 4] = [10, 200, 0, 1];

    fn new(proxy_ports: Vec<u16>) -> Self {
        Self {
            proxy_ports,
            streams: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn parse_http_connect(buf: &[u8]) -> Option<Result<(u16, usize), ()>> {
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = std::str::from_utf8(&buf[..end]).ok()?;
        let line = head.lines().next()?;
        let mut parts = line.split_whitespace();
        if parts.next()? != "CONNECT" {
            return Some(Err(()));
        }
        let authority = parts.next()?;
        let port = authority.rsplit_once(':')?.1.parse::<u16>().ok()?;
        if GAME_PORTS.contains(&port) {
            Some(Ok((port, end + 4)))
        } else {
            Some(Err(()))
        }
    }

    fn parse_socks5_c2s(buf: &[u8]) -> Option<Result<(u16, usize), ()>> {
        if buf.len() < 2 {
            return None;
        }
        if buf[0] != 5 {
            return Some(Err(()));
        }
        let nmethods = buf[1] as usize;
        let req_off = 2 + nmethods;
        if buf.len() < req_off + 4 {
            return None;
        }
        let req = &buf[req_off..];
        if req[0] != 5 || req[1] != 1 || req[2] != 0 {
            return Some(Err(()));
        }
        let (port_off, req_len) = match req[3] {
            1 => (8, 10),
            3 => {
                if req.len() < 5 {
                    return None;
                }
                let dlen = req[4] as usize;
                (5 + dlen, 5 + dlen + 2)
            }
            4 => (20, 22),
            _ => return Some(Err(())),
        };
        if req.len() < req_len {
            return None;
        }
        let port = u16::from_be_bytes([req[port_off], req[port_off + 1]]);
        if GAME_PORTS.contains(&port) {
            Some(Ok((port, req_off + req_len)))
        } else {
            Some(Err(()))
        }
    }

    fn parse_http_resp(buf: &[u8]) -> Option<Result<usize, ()>> {
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = std::str::from_utf8(&buf[..end]).ok()?;
        let status = head.lines().next()?.split_whitespace().nth(1)?;
        if status == "200" {
            Some(Ok(end + 4))
        } else {
            Some(Err(()))
        }
    }

    fn parse_socks5_s2c(buf: &[u8]) -> Option<Result<usize, ()>> {
        if buf.len() < 6 {
            return None;
        }
        if buf[0] != 5 || buf[1] != 0 || buf[2] != 5 || buf[3] != 0 || buf[4] != 0 {
            return Some(Err(()));
        }
        let reply = &buf[2..];
        let reply_len = match reply[3] {
            1 => 10,
            3 => {
                if reply.len() < 5 {
                    return None;
                }
                5 + reply[4] as usize + 2
            }
            4 => 22,
            _ => return Some(Err(())),
        };
        if reply.len() < reply_len {
            return None;
        }
        Some(Ok(2 + reply_len))
    }

    fn ensure_stream(&mut self, key: (u16, u16)) -> &mut TunnelState {
        if !self.streams.contains_key(&key) {
            if self.order.len() >= Self::MAX_STREAMS
                && let Some(oldest) = self.order.pop_front()
            {
                self.streams.remove(&oldest);
            }
            self.order.push_back(key);
            self.streams.insert(
                key,
                TunnelState::Probing {
                    c2s_buf: Vec::new(),
                    c2s_base_seq: None,
                },
            );
        }
        self.streams.get_mut(&key).unwrap()
    }

    /// 输入一条回环 IPv4/TCP 包，若是已识别的游戏代理隧道则返回还原后的标准游戏裸 IP 包列表。
    fn process(&mut self, ip: &[u8]) -> Vec<Vec<u8>> {
        if ip.len() < 40 || (ip[0] >> 4) != 4 || ip[9] != 6 {
            return Vec::new();
        }
        let ihl = ((ip[0] & 0x0f) as usize) * 4;
        if ihl < 20 || ip.len() < ihl + 20 {
            return Vec::new();
        }
        let thl = ((ip[ihl + 12] >> 4) as usize) * 4;
        if thl < 20 || ip.len() < ihl + thl {
            return Vec::new();
        }
        let sport = u16::from_be_bytes([ip[ihl], ip[ihl + 1]]);
        let dport = u16::from_be_bytes([ip[ihl + 2], ip[ihl + 3]]);
        let (client_port, proxy_port, c2s) = if self.proxy_ports.contains(&dport) {
            (sport, dport, true)
        } else if self.proxy_ports.contains(&sport) {
            (dport, sport, false)
        } else {
            return Vec::new();
        };
        let seq = u32::from_be_bytes(ip[ihl + 4..ihl + 8].try_into().unwrap());
        let ack = u32::from_be_bytes(ip[ihl + 8..ihl + 12].try_into().unwrap());
        let flags = ip[ihl + 13];
        let window = u16::from_be_bytes([ip[ihl + 14], ip[ihl + 15]]);
        let payload = &ip[ihl + thl..];
        let key = (client_port, proxy_port);

        if flags & 0x04 != 0 {
            // RST 关闭流
            self.streams.remove(&key);
            return Vec::new();
        }
        if flags & 0x02 != 0 && c2s {
            // 新 SYN 重置可能复用的端口状态
            self.streams.remove(&key);
            return Vec::new();
        }

        let state = self.ensure_stream(key);
        match state {
            TunnelState::Ignored => Vec::new(),
            TunnelState::Probing {
                c2s_buf,
                c2s_base_seq,
            } => {
                if !c2s || payload.is_empty() {
                    return Vec::new();
                }
                if c2s_base_seq.is_none() {
                    *c2s_base_seq = Some(seq);
                }
                if c2s_buf.len() + payload.len() > 2048 {
                    *state = TunnelState::Ignored;
                    return Vec::new();
                }
                c2s_buf.extend_from_slice(payload);
                let parsed = if c2s_buf.starts_with(b"CONNECT ") {
                    Self::parse_http_connect(c2s_buf)
                        .map(|r| r.map(|(p, n)| (TunnelProto::HttpConnect, p, n)))
                } else if c2s_buf[0] == 5 {
                    Self::parse_socks5_c2s(c2s_buf)
                        .map(|r| r.map(|(p, n)| (TunnelProto::Socks5, p, n)))
                } else if c2s_buf.len() >= 8 {
                    Some(Err(()))
                } else {
                    None
                };
                match parsed {
                    Some(Ok((proto, target_port, skip))) => {
                        let base = c2s_base_seq.unwrap();
                        *state = TunnelState::Handshaking {
                            proto,
                            target_port,
                            c2s_skip: skip as u32,
                            c2s_base_seq: base,
                            s2c_buf: Vec::new(),
                            s2c_base_seq: None,
                        };
                    }
                    Some(Err(())) => {
                        *state = TunnelState::Ignored;
                    }
                    None => {}
                }
                Vec::new()
            }
            TunnelState::Handshaking {
                proto,
                target_port,
                c2s_skip,
                c2s_base_seq,
                s2c_buf,
                s2c_base_seq,
            } => {
                if c2s || payload.is_empty() {
                    return Vec::new();
                }
                if s2c_base_seq.is_none() {
                    *s2c_base_seq = Some(seq);
                }
                if s2c_buf.len() + payload.len() > 2048 {
                    *state = TunnelState::Ignored;
                    return Vec::new();
                }
                s2c_buf.extend_from_slice(payload);
                let parsed = match proto {
                    TunnelProto::HttpConnect => Self::parse_http_resp(s2c_buf),
                    TunnelProto::Socks5 => Self::parse_socks5_s2c(s2c_buf),
                };
                match parsed {
                    Some(Ok(s2c_skip)) => {
                        let tp = *target_port;
                        let c_skip = *c2s_skip;
                        let c_init = *c2s_base_seq;
                        let s_init = s2c_base_seq.unwrap();
                        let trailing = s2c_buf[s2c_skip..].to_vec();
                        *state = TunnelState::Active {
                            target_port: tp,
                            c2s_skip: c_skip,
                            s2c_skip: s2c_skip as u32,
                            handshake_emitted: true,
                            c2s_init_seq: c_init,
                            s2c_init_seq: s_init,
                        };
                        let mut out = Self::synthetic_handshake(client_port, tp, c_init, s_init);
                        if !trailing.is_empty() {
                            out.push(build_raw_ipv4_tcp(
                                Self::SERVER_IP,
                                Self::CLIENT_IP,
                                tp,
                                client_port,
                                s_init,
                                c_init,
                                0x18,
                                window,
                                &trailing,
                            ));
                        }
                        out
                    }
                    Some(Err(())) => {
                        *state = TunnelState::Ignored;
                        Vec::new()
                    }
                    None => Vec::new(),
                }
            }
            TunnelState::Active {
                target_port,
                c2s_skip,
                s2c_skip,
                handshake_emitted,
                c2s_init_seq,
                s2c_init_seq,
            } => {
                let mut out = Vec::new();
                if !*handshake_emitted {
                    out.extend(Self::synthetic_handshake(
                        client_port,
                        *target_port,
                        *c2s_init_seq,
                        *s2c_init_seq,
                    ));
                    *handshake_emitted = true;
                }
                let (src_ip, dst_ip, sp, dp, new_seq, new_ack) = if c2s {
                    (
                        Self::CLIENT_IP,
                        Self::SERVER_IP,
                        client_port,
                        *target_port,
                        seq.wrapping_sub(*c2s_skip),
                        ack.wrapping_sub(*s2c_skip),
                    )
                } else {
                    (
                        Self::SERVER_IP,
                        Self::CLIENT_IP,
                        *target_port,
                        client_port,
                        seq.wrapping_sub(*s2c_skip),
                        ack.wrapping_sub(*c2s_skip),
                    )
                };
                out.push(build_raw_ipv4_tcp(
                    src_ip, dst_ip, sp, dp, new_seq, new_ack, flags, window, payload,
                ));
                out
            }
        }
    }

    fn synthetic_handshake(
        client_port: u16,
        target_port: u16,
        c_init: u32,
        s_init: u32,
    ) -> Vec<Vec<u8>> {
        vec![
            build_raw_ipv4_tcp(
                Self::CLIENT_IP,
                Self::SERVER_IP,
                client_port,
                target_port,
                c_init.wrapping_sub(1),
                0,
                0x02,
                65535,
                &[],
            ),
            build_raw_ipv4_tcp(
                Self::SERVER_IP,
                Self::CLIENT_IP,
                target_port,
                client_port,
                s_init.wrapping_sub(1),
                c_init,
                0x12,
                65535,
                &[],
            ),
            build_raw_ipv4_tcp(
                Self::CLIENT_IP,
                Self::SERVER_IP,
                client_port,
                target_port,
                c_init,
                s_init,
                0x10,
                65535,
                &[],
            ),
        ]
    }
}

/// 解析裸 IPv4/TCP 包的有效载荷长度（不含 IP/TCP 头）。
pub fn tcp_payload_len(ip: &[u8]) -> usize {
    if ip.len() < 40 || (ip[0] >> 4) != 4 || ip[9] != 6 {
        return 0;
    }
    let ip_hdr = ((ip[0] & 0x0f) as usize) * 4;
    if ip_hdr < 20 || ip.len() < ip_hdr + 20 {
        return 0;
    }
    let tcp_hdr = ((ip[ip_hdr + 12] >> 4) as usize) * 4;
    if tcp_hdr < 20 || ip.len() < ip_hdr + tcp_hdr {
        return 0;
    }
    ip.len() - ip_hdr - tcp_hdr
}

/// 跨网卡/网桥滑窗包去重：避免同一 TCP 分段在物理网卡与虚拟网桥上重复落盘。
struct PacketDeduper {
    seen: HashSet<[u8; 31]>,
    order: VecDeque<[u8; 31]>,
}

impl PacketDeduper {
    fn new() -> Self {
        Self {
            seen: HashSet::with_capacity(DEDUP_WINDOW),
            order: VecDeque::with_capacity(DEDUP_WINDOW),
        }
    }

    fn fingerprint(ip: &[u8]) -> Option<[u8; 31]> {
        if ip.len() < 40 || (ip[0] >> 4) != 4 || ip[9] != 6 {
            return None;
        }
        let ip_hdr = ((ip[0] & 0x0f) as usize) * 4;
        if ip_hdr < 20 || ip.len() < ip_hdr + 20 {
            return None;
        }
        let tcp_hdr = ((ip[ip_hdr + 12] >> 4) as usize) * 4;
        if tcp_hdr < 20 || ip.len() < ip_hdr + tcp_hdr {
            return None;
        }
        let payload = &ip[ip_hdr + tcp_hdr..];
        // 64-bit FNV-1a 载荷摘要
        let mut hash: u64 = 0xcbf29ce484222325;
        for &b in payload {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        let mut key = [0u8; 31];
        key[0..8].copy_from_slice(&ip[12..20]); // src_ip + dst_ip
        key[8..12].copy_from_slice(&ip[ip_hdr..ip_hdr + 4]); // src_port + dst_port
        key[12..20].copy_from_slice(&ip[ip_hdr + 4..ip_hdr + 12]); // seq + ack
        key[20] = ip[ip_hdr + 13]; // tcp flags
        key[21..23].copy_from_slice(&(payload.len().min(u16::MAX as usize) as u16).to_be_bytes());
        key[23..31].copy_from_slice(&hash.to_le_bytes());
        Some(key)
    }

    /// 返回 `true` 表示首次见到（应保留），`false` 表示重复帧（跳过）。
    fn accept(&mut self, ip: &[u8]) -> bool {
        let Some(key) = Self::fingerprint(ip) else {
            return true;
        };
        if !self.seen.insert(key) {
            return false;
        }
        if self.order.len() >= DEDUP_WINDOW
            && let Some(oldest) = self.order.pop_front()
        {
            self.seen.remove(&oldest);
        }
        self.order.push_back(key);
        true
    }
}

#[cfg(windows)]
mod sniff {
    use super::*;
    use std::ffi::{CStr, c_char, c_void};
    use std::os::raw::c_int;
    use std::ptr;
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
        LoadLibraryExW,
    };

    #[repr(C)]
    struct PcapIf {
        next: *mut PcapIf,
        name: *mut c_char,
        description: *mut c_char,
        addresses: *mut c_void,
        flags: u32,
    }

    #[repr(C)]
    struct Pkthdr {
        sec: i32,
        usec: i32,
        caplen: u32,
        len: u32,
    }

    #[repr(C)]
    struct BpfProgram {
        len: u32,
        insns: *mut c_void,
    }

    #[repr(C)]
    #[derive(Default)]
    struct PcapStat {
        ps_recv: u32,
        ps_drop: u32,
        ps_ifdrop: u32,
        _pad: [u32; 5],
    }

    type FindAllDevs = unsafe extern "C" fn(*mut *mut PcapIf, *mut c_char) -> c_int;
    type FreeAllDevs = unsafe extern "C" fn(*mut PcapIf);
    type Create = unsafe extern "C" fn(*const c_char, *mut c_char) -> *mut c_void;
    type SetInt = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
    type Activate = unsafe extern "C" fn(*mut c_void) -> c_int;
    type OpenLive =
        unsafe extern "C" fn(*const c_char, c_int, c_int, c_int, *mut c_char) -> *mut c_void;
    type Compile =
        unsafe extern "C" fn(*mut c_void, *mut BpfProgram, *const c_char, c_int, u32) -> c_int;
    type SetFilter = unsafe extern "C" fn(*mut c_void, *mut BpfProgram) -> c_int;
    type FreeCode = unsafe extern "C" fn(*mut BpfProgram);
    type SetNonBlock = unsafe extern "C" fn(*mut c_void, c_int, *mut c_char) -> c_int;
    type NextEx = unsafe extern "C" fn(*mut c_void, *mut *const Pkthdr, *mut *const u8) -> c_int;
    type Datalink = unsafe extern "C" fn(*mut c_void) -> c_int;
    type Stats = unsafe extern "C" fn(*mut c_void, *mut PcapStat) -> c_int;
    type Close = unsafe extern "C" fn(*mut c_void);

    struct CreateApi {
        create: Create,
        set_snaplen: SetInt,
        set_promisc: SetInt,
        set_timeout: SetInt,
        set_buffer_size: SetInt,
        set_immediate_mode: Option<SetInt>,
        activate: Activate,
    }

    struct Lib {
        _module: *mut c_void,
        findalldevs: FindAllDevs,
        freealldevs: FreeAllDevs,
        create_api: Option<CreateApi>,
        open_live: OpenLive,
        compile: Compile,
        setfilter: SetFilter,
        freecode: FreeCode,
        setnonblock: Option<SetNonBlock>,
        next_ex: NextEx,
        datalink: Datalink,
        stats: Option<Stats>,
        close: Close,
    }

    fn load() -> Result<Lib, String> {
        let sys_root = PathBuf::from(std::env::var_os("SystemRoot").ok_or("系统目录不可用")?);
        let candidates = [
            sys_root.join("System32").join("Npcap").join("wpcap.dll"),
            sys_root.join("System32").join("wpcap.dll"),
        ];
        let mut module: *mut c_void = ptr::null_mut();
        for candidate in &candidates {
            if !candidate.is_file() {
                continue;
            }
            let wide: Vec<u16> = candidate
                .as_os_str()
                .to_string_lossy()
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let loaded = unsafe {
                LoadLibraryExW(
                    wide.as_ptr(),
                    ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            };
            if !loaded.is_null() {
                module = loaded;
                break;
            }
        }
        if module.is_null() {
            return Err("Npcap 未安装或不可用：请安装 Npcap（允许非管理员捕获）后重试".into());
        }
        let symbol = |name: &str| -> Result<usize, String> {
            let cname = std::ffi::CString::new(name).unwrap();
            let proc = unsafe { GetProcAddress(module, cname.as_ptr() as *const u8) };
            proc.map(|p| p as usize)
                .filter(|p| *p != 0)
                .ok_or_else(|| format!("Npcap 缺少符号 {name}"))
        };
        let setnonblock = symbol("pcap_setnonblock")
            .ok()
            .map(|p| unsafe { std::mem::transmute::<usize, SetNonBlock>(p) });
        let stats = symbol("pcap_stats")
            .ok()
            .map(|p| unsafe { std::mem::transmute::<usize, Stats>(p) });
        let create_api = (|| -> Result<CreateApi, String> {
            Ok(CreateApi {
                create: unsafe { std::mem::transmute::<usize, Create>(symbol("pcap_create")?) },
                set_snaplen: unsafe {
                    std::mem::transmute::<usize, SetInt>(symbol("pcap_set_snaplen")?)
                },
                set_promisc: unsafe {
                    std::mem::transmute::<usize, SetInt>(symbol("pcap_set_promisc")?)
                },
                set_timeout: unsafe {
                    std::mem::transmute::<usize, SetInt>(symbol("pcap_set_timeout")?)
                },
                set_buffer_size: unsafe {
                    std::mem::transmute::<usize, SetInt>(symbol("pcap_set_buffer_size")?)
                },
                set_immediate_mode: symbol("pcap_set_immediate_mode")
                    .ok()
                    .map(|p| unsafe { std::mem::transmute::<usize, SetInt>(p) }),
                activate: unsafe {
                    std::mem::transmute::<usize, Activate>(symbol("pcap_activate")?)
                },
            })
        })()
        .ok();
        Ok(Lib {
            _module: module,
            findalldevs: unsafe {
                std::mem::transmute::<usize, FindAllDevs>(symbol("pcap_findalldevs")?)
            },
            freealldevs: unsafe {
                std::mem::transmute::<usize, FreeAllDevs>(symbol("pcap_freealldevs")?)
            },
            create_api,
            open_live: unsafe { std::mem::transmute::<usize, OpenLive>(symbol("pcap_open_live")?) },
            compile: unsafe { std::mem::transmute::<usize, Compile>(symbol("pcap_compile")?) },
            setfilter: unsafe {
                std::mem::transmute::<usize, SetFilter>(symbol("pcap_setfilter")?)
            },
            freecode: unsafe { std::mem::transmute::<usize, FreeCode>(symbol("pcap_freecode")?) },
            setnonblock,
            next_ex: unsafe { std::mem::transmute::<usize, NextEx>(symbol("pcap_next_ex")?) },
            datalink: unsafe { std::mem::transmute::<usize, Datalink>(symbol("pcap_datalink")?) },
            stats,
            close: unsafe { std::mem::transmute::<usize, Close>(symbol("pcap_close")?) },
        })
    }

    fn open_adapter(
        lib: &Lib,
        cname: &std::ffi::CString,
        promisc: c_int,
        errbuf: &mut [i8; 256],
    ) -> *mut c_void {
        if let Some(api) = &lib.create_api {
            let handle = unsafe { (api.create)(cname.as_ptr(), errbuf.as_mut_ptr()) };
            if !handle.is_null() {
                unsafe {
                    let _ = (api.set_snaplen)(handle, SNAPLEN as c_int);
                    let _ = (api.set_promisc)(handle, promisc);
                    let _ = (api.set_timeout)(handle, 50);
                    let _ = (api.set_buffer_size)(handle, KERNEL_BUFFER_BYTES);
                    if let Some(immediate) = api.set_immediate_mode {
                        let _ = immediate(handle, 1);
                    }
                    if (api.activate)(handle) >= 0 {
                        return handle;
                    }
                    (lib.close)(handle);
                }
            }
        }
        unsafe {
            (lib.open_live)(
                cname.as_ptr(),
                SNAPLEN as c_int,
                promisc,
                50,
                errbuf.as_mut_ptr(),
            )
        }
    }

    struct AdapterHandle {
        handle: *mut c_void,
        link: c_int,
        is_loopback: bool,
    }

    pub struct Runner {
        lib: Lib,
        handles: Vec<AdapterHandle>,
        opened_names: HashSet<String>,
        proxy_ports: Vec<u16>,
        unwrapper: ProxyUnwrapper,
    }

    fn loopback_filter_expr(proxy_ports: &[u16]) -> String {
        let mut clauses: Vec<String> = GAME_PORTS.iter().map(|p| format!("port {p}")).collect();
        for port in proxy_ports {
            clauses.push(format!("port {port}"));
        }
        format!("tcp and ({})", clauses.join(" or "))
    }

    impl Runner {
        pub fn open() -> Result<Self, String> {
            let lib = load()?;
            let proxy_ports = detect_local_proxy_ports();
            let mut runner = Self {
                lib,
                handles: Vec::new(),
                opened_names: HashSet::new(),
                unwrapper: ProxyUnwrapper::new(proxy_ports.clone()),
                proxy_ports,
            };
            runner.refresh_adapters(true)?;
            if runner.handles.is_empty() {
                return Err("没有可用的抓包网卡：请确认已安装 Npcap 且当前用户允许捕获".into());
            }
            Ok(runner)
        }

        /// 热检测新上线网卡（如抓包中途新开启的 Clash/v2rayN TUN 虚拟网卡）并自动挂载。
        pub fn refresh_adapters(&mut self, strict: bool) -> Result<(), String> {
            let mut errbuf = [0i8; 256];
            let mut head: *mut PcapIf = ptr::null_mut();
            if unsafe { (self.lib.findalldevs)(&mut head, errbuf.as_mut_ptr()) } != 0 {
                return if strict {
                    Err("枚举网卡失败".into())
                } else {
                    Ok(())
                };
            }
            let mut names = Vec::new();
            let mut current = head;
            while !current.is_null() {
                let entry = unsafe { &*current };
                if !entry.name.is_null() {
                    names.push(
                        unsafe { CStr::from_ptr(entry.name) }
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
                current = entry.next;
            }
            unsafe { (self.lib.freealldevs)(head) };

            let game_filter = std::ffi::CString::new(FILTER).unwrap();
            let loop_filter =
                std::ffi::CString::new(loopback_filter_expr(&self.proxy_ports)).unwrap();

            for name in names {
                if !self.opened_names.insert(name.clone()) {
                    continue;
                }
                let cname = match std::ffi::CString::new(name.clone()) {
                    Ok(cname) => cname,
                    Err(_) => continue,
                };
                let is_loop_name = name.to_ascii_lowercase().contains("loopback");
                let mut handle = if is_loop_name {
                    open_adapter(&self.lib, &cname, 0, &mut errbuf)
                } else {
                    let h = open_adapter(&self.lib, &cname, 1, &mut errbuf);
                    if h.is_null() {
                        // 混杂模式被拒绝（多见于虚拟网卡）时回退普通模式。
                        open_adapter(&self.lib, &cname, 0, &mut errbuf)
                    } else {
                        h
                    }
                };
                if handle.is_null() {
                    self.opened_names.remove(&name);
                    continue;
                }
                let link = unsafe { (self.lib.datalink)(handle) };
                let is_loopback = is_loop_name || matches!(link, 0 | 108);
                let active_filter = if is_loopback && !self.proxy_ports.is_empty() {
                    &loop_filter
                } else {
                    &game_filter
                };
                let mut program = BpfProgram {
                    len: 0,
                    insns: ptr::null_mut(),
                };
                if unsafe { (self.lib.compile)(handle, &mut program, active_filter.as_ptr(), 1, 0) }
                    != 0
                {
                    unsafe { (self.lib.close)(handle) };
                    self.opened_names.remove(&name);
                    continue;
                }
                let applied = unsafe { (self.lib.setfilter)(handle, &mut program) } == 0;
                unsafe { (self.lib.freecode)(&mut program) };
                if applied {
                    if let Some(setnonblock) = self.lib.setnonblock {
                        let _ = unsafe { setnonblock(handle, 1, errbuf.as_mut_ptr()) };
                    }
                    self.handles.push(AdapterHandle {
                        handle,
                        link,
                        is_loopback,
                    });
                } else {
                    unsafe { (self.lib.close)(handle) };
                    self.opened_names.remove(&name);
                }
                let _ = &mut handle;
            }
            Ok(())
        }

        pub fn poll(&mut self) -> (Vec<(u32, u32, Vec<u8>)>, usize) {
            const MAX_PER_HANDLE: usize = 4096;
            let mut found = Vec::new();
            let mut truncated = 0usize;
            for adapter in &self.handles {
                for _ in 0..MAX_PER_HANDLE {
                    let mut header: *const Pkthdr = ptr::null();
                    let mut data: *const u8 = ptr::null();
                    if unsafe { (self.lib.next_ex)(adapter.handle, &mut header, &mut data) } != 1
                        || header.is_null()
                        || data.is_null()
                    {
                        break;
                    }
                    let (sec, usec, caplen, origlen) = unsafe {
                        let header = &*header;
                        (
                            header.sec.max(0) as u32,
                            header.usec.max(0) as u32,
                            header.caplen as usize,
                            header.len as usize,
                        )
                    };
                    let raw = unsafe { std::slice::from_raw_parts(data, caplen) };
                    if let Some(ip) = strip_link(adapter.link, raw) {
                        if caplen < origlen {
                            truncated += 1;
                        }
                        found.push((sec, usec, ip.to_vec()));
                    } else if adapter.is_loopback
                        && let Some(ip) = strip_link_ports(adapter.link, raw, &self.proxy_ports)
                    {
                        for unwrapped in self.unwrapper.process(ip) {
                            found.push((sec, usec, unwrapped));
                        }
                    }
                }
            }
            (found, truncated)
        }

        pub fn drops(&self) -> u64 {
            let Some(stats_fn) = self.lib.stats else {
                return 0;
            };
            let mut total = 0u64;
            for adapter in &self.handles {
                let mut stat = PcapStat::default();
                if unsafe { stats_fn(adapter.handle, &mut stat) } == 0 {
                    total = total
                        .saturating_add(u64::from(stat.ps_drop))
                        .saturating_add(u64::from(stat.ps_ifdrop));
                }
            }
            total
        }
    }

    impl Drop for Runner {
        fn drop(&mut self) {
            for adapter in &self.handles {
                unsafe { (self.lib.close)(adapter.handle) };
            }
            // wpcap.dll 句柄不卸载：进程内可能再次抓包，常驻加载更稳妥。
        }
    }
}

pub struct SniffOutcome {
    pub path: PathBuf,
    pub packets: usize,
    pub payload_bytes: u64,
    pub dropped: u64,
}

pub struct Sniffer {
    stop: Arc<AtomicBool>,
    packets: Arc<AtomicUsize>,
    payload_bytes: Arc<AtomicU64>,
    thread: std::thread::JoinHandle<Result<(PathBuf, u64), String>>,
}

impl Sniffer {
    pub fn packets(&self) -> usize {
        self.packets.load(Ordering::Relaxed)
    }

    pub fn payload_bytes(&self) -> u64 {
        self.payload_bytes.load(Ordering::Relaxed)
    }

    #[cfg(windows)]
    pub fn start() -> Result<Self, String> {
        fs::create_dir_all(capture_dir()).map_err(|_| "无法创建采集目录")?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |delta| delta.as_nanos());
        let path = capture_dir().join(format!("windows-{stamp}.pcap"));
        let stop = Arc::new(AtomicBool::new(false));
        let packets = Arc::new(AtomicUsize::new(0));
        let payload_bytes = Arc::new(AtomicU64::new(0));
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let thread_stop = stop.clone();
        let thread_packets = packets.clone();
        let thread_payload = payload_bytes.clone();
        let thread_path = path;
        let thread = std::thread::spawn(move || {
            let mut runner = sniff::Runner::open()?;
            let mut deduper = PacketDeduper::new();
            let file = fs::File::create_new(&thread_path).map_err(|_| "无法创建抓包文件")?;
            let mut writer = std::io::BufWriter::with_capacity(256 * 1024, file);
            if write_pcap_header(&mut writer)
                .and_then(|_| writer.flush())
                .is_err()
            {
                drop(writer);
                let _ = fs::remove_file(&thread_path);
                return Err("无法写入抓包文件头".into());
            }
            let mut written_bytes: u64 = 24;
            let mut truncated: u64 = 0;
            let mut last_refresh = std::time::Instant::now();
            let _ = ready_tx.send(());
            while !thread_stop.load(Ordering::Relaxed) {
                if last_refresh.elapsed() >= std::time::Duration::from_millis(1500) {
                    let _ = runner.refresh_adapters(false);
                    last_refresh = std::time::Instant::now();
                }
                let (batch, trunc) = runner.poll();
                truncated = truncated.saturating_add(trunc as u64);
                if batch.is_empty() {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                }
                for (sec, usec, packet) in &batch {
                    if !deduper.accept(packet) {
                        continue;
                    }
                    let record_size = 16u64.saturating_add(packet.len() as u64);
                    if written_bytes.saturating_add(record_size) > MAX_PCAP_BYTES {
                        drop(writer);
                        let _ = fs::remove_file(&thread_path);
                        return Err(format!(
                            "抓包文件超过 {} MiB，请缩短采集时间",
                            MAX_PCAP_BYTES / 1024 / 1024
                        ));
                    }
                    if write_pcap_record(&mut writer, *sec, *usec, packet).is_err() {
                        drop(writer);
                        let _ = fs::remove_file(&thread_path);
                        return Err("写入抓包文件失败".into());
                    }
                    written_bytes += record_size;
                    thread_packets.fetch_add(1, Ordering::Relaxed);
                    let payload = tcp_payload_len(packet) as u64;
                    if payload > 0 {
                        thread_payload.fetch_add(payload, Ordering::Relaxed);
                    }
                }
            }
            // 退出前再排空一次内核缓冲，减少刚点停止时遗漏尾包的概率。
            let (tail, trunc) = runner.poll();
            truncated = truncated.saturating_add(trunc as u64);
            for (sec, usec, packet) in &tail {
                if !deduper.accept(packet) {
                    continue;
                }
                let record_size = 16u64.saturating_add(packet.len() as u64);
                if written_bytes.saturating_add(record_size) <= MAX_PCAP_BYTES
                    && write_pcap_record(&mut writer, *sec, *usec, packet).is_ok()
                {
                    written_bytes += record_size;
                    thread_packets.fetch_add(1, Ordering::Relaxed);
                    let payload = tcp_payload_len(packet) as u64;
                    if payload > 0 {
                        thread_payload.fetch_add(payload, Ordering::Relaxed);
                    }
                }
            }
            if writer.flush().is_err() {
                drop(writer);
                let _ = fs::remove_file(&thread_path);
                return Err("写入抓包文件失败".into());
            }
            let dropped = runner.drops().saturating_add(truncated);
            Ok((thread_path, dropped))
        });
        match ready_rx.recv() {
            Ok(()) => Ok(Self {
                stop,
                packets,
                payload_bytes,
                thread,
            }),
            Err(_) => Err(thread
                .join()
                .ok()
                .and_then(Result::err)
                .unwrap_or_else(|| "抓包线程异常退出".into())),
        }
    }

    #[cfg(not(windows))]
    pub fn start() -> Result<Self, String> {
        Err("本机抓包仅支持 Windows；可改用手机百里抓包后拉取或导入 pcap 文件".into())
    }

    pub fn finish(self) -> Result<SniffOutcome, String> {
        self.stop.store(true, Ordering::Relaxed);
        let (path, dropped) = self.thread.join().map_err(|_| "抓包线程异常")??;
        Ok(SniffOutcome {
            path,
            packets: self.packets.load(Ordering::Relaxed),
            payload_bytes: self.payload_bytes.load(Ordering::Relaxed),
            dropped,
        })
    }
}

/// 停止抓包并解析：无有效载荷时直接报错，避免向云端发送空文件。
pub fn finish_sniff(sniffer: Sniffer) -> Result<Report, String> {
    let outcome = sniffer.finish()?;
    if outcome.packets == 0 {
        let _ = fs::remove_file(&outcome.path);
        return Err(
            "未捕获到游戏流量：请先开始采集再登录游戏进入大厅；若游戏走了加速器虚拟网卡，\
             可改用手机热点或云同步"
                .into(),
        );
    }
    if outcome.payload_bytes == 0 {
        let _ = fs::remove_file(&outcome.path);
        return Err(
            "仅捕获到握手空包（无游戏数据载荷）：请在进入游戏大厅后再点停止，或改用云同步".into(),
        );
    }
    let mut report = match finish_capture(&outcome.path, "windows-npcap") {
        Ok(report) => report,
        Err(err) if outcome.dropped > 0 => {
            return Err(format!(
                "{err}（抓包期间内核丢包 {} 个，建议重新采集）",
                outcome.dropped
            ));
        }
        Err(err) => return Err(err),
    };
    if outcome.dropped > 0 {
        report.notes.push(format!(
            "抓包期间内核丢包 {} 个，如数据不全请重新采集",
            outcome.dropped
        ));
    }
    // 原始包含账号数据，成功解析后删除；解析失败时保留文件以便重新导入。
    let _ = fs::remove_file(&outcome.path);
    Ok(report)
}

// ---------------------------------------------------------------------------
// 手机拉取（ADB）：百里在设备内写入的 pcap，不经过 PC 网络，
// 不受 PC 加速器 / 系统代理影响
// ---------------------------------------------------------------------------

fn adb_candidates() -> Vec<PathBuf> {
    #[cfg(windows)]
    const ADB_BIN: &str = "adb.exe";
    #[cfg(not(windows))]
    const ADB_BIN: &str = "adb";

    let mut list = Vec::new();
    if let Ok(value) = std::env::var("ANDROID_HOME") {
        list.push(PathBuf::from(value).join("platform-tools").join(ADB_BIN));
    }
    #[cfg(windows)]
    if let Ok(value) = std::env::var("LOCALAPPDATA") {
        list.push(PathBuf::from(value).join("Android/Sdk/platform-tools/adb.exe"));
    }
    #[cfg(windows)]
    for root in [
        r"C:\Program Files\Netease\MuMuPlayer-12.0\shell\adb.exe",
        r"C:\Program Files (x86)\Netease\MuMuPlayer-12.0\shell\adb.exe",
        r"D:\Program Files\Netease\MuMuPlayer-12.0\shell\adb.exe",
        r"C:\leidian\LDPlayer9\adb.exe",
        r"D:\leidian\LDPlayer9\adb.exe",
        r"C:\Program Files\BlueStacks_nxt\HD-Adb.exe",
    ] {
        list.push(PathBuf::from(root));
    }
    if let Some(paths) = std::env::var_os("PATH") {
        list.extend(std::env::split_paths(&paths).map(|dir| dir.join(ADB_BIN)));
    }
    list
}

fn run_adb(adb: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = std::process::Command::new(adb);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    let output = command.args(args).output().map_err(|_| "无法运行 adb")?;
    if !output.status.success() {
        return Err(format!(
            "adb 执行失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn pull_android_capture() -> Result<PathBuf, String> {
    let adb = adb_candidates()
        .into_iter()
        .find(|path| path.is_file())
        .ok_or("未找到 adb：请安装 Android platform-tools 或启动模拟器后重试")?;
    let devices = run_adb(&adb, &["devices"])?;
    let mut connected = devices.lines().filter_map(|line| {
        let mut parts = line.split_whitespace();
        let serial = parts.next()?;
        (parts.next() == Some("device")).then_some(serial)
    });
    let device = connected
        .next()
        .ok_or("没有已连接的安卓设备或模拟器（adb devices 为空）")?;
    if connected.next().is_some() {
        return Err("检测到多个安卓设备，请仅保留要拉取的设备连接".into());
    }
    let remote_dir = "/sdcard/Android/data/top.e7bot.scanner/files/Documents/captures";
    let listing = run_adb(&adb, &["-s", device, "shell", "ls", "-t", remote_dir])?;
    let name = listing
        .lines()
        .map(str::trim)
        .find(|line| line.ends_with(".pcap"))
        .ok_or("设备上没有百里抓包文件：请先在手机/模拟器上用百里助手开始采集并登录游戏")?;
    fs::create_dir_all(capture_dir()).map_err(|_| "无法创建采集目录")?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let local = capture_dir().join(format!("android-{stamp}.pcap"));
    run_adb(
        &adb,
        &[
            "-s",
            device,
            "pull",
            &format!("{remote_dir}/{name}"),
            &local.to_string_lossy(),
        ],
    )?;
    Ok(local)
}

pub fn finish_pull() -> Result<Report, String> {
    let pcap = pull_android_capture()?;
    let report = finish_capture(&pcap, "android-vpn")?;
    // 原始包含账号数据，成功解析后删除；解析失败时保留文件以便重新导入。
    let _ = fs::remove_file(&pcap);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_account() -> Value {
        json!({
            "sources": {
                "units": [{
                    "code": "c1002", "id": "hero-1", "g": 6, "z": 3,
                    "d": 4, "opt": "000000100"
                }],
                "stored_units": [],
                "gacha_temp_inventory": [],
                "equips": {
                    "inst-weapon": {
                        "code": "e1j6w", "p": "hero-1", "g": 5, "sk": 0, "f": "set_speed",
                        "e": 99999999,
                        "op": [["att", "103"], ["speed", "4"], ["cri", "0.08"], ["att_rate", "0.06"], ["att_rate", "0.04"]]
                    },
                    "inst-ring": {
                        "code": "ecw5r", "p": "", "g": 5, "sk": 0, "f": "set_max_hp",
                        "e": 99999999,
                        "op": [["acc", "0.13"], ["max_hp_rate", "0.06"]]
                    },
                    "inst-random": {
                        "code": "e1j6w", "p": "", "g": 5, "sk": 0, "f": "set_armory",
                        "e": 99999999, "op": [["att", "103"]]
                    }
                },
                "equip_storage": {
                    "inst-art": {
                        "code": "ef101", "p": "hero-1", "g": 1, "sk": 5, "f": "",
                        "e": 99999999, "op": [["att", "100"]]
                    },
                    "inst-exc": {
                        "code": "exc100201", "p": "hero-1", "g": 5, "sk": 0, "f": "",
                        "e": 0, "op": [["acc", "0.16"], ["ek_c100201", "3"]]
                    }
                }
            }
        })
    }

    #[test]
    fn missing_storage_timestamp_excludes_stale_rows_and_reports_coverage() {
        let mut account = sample_account();
        account["sources"]["stored_units"] = json!([{"code":"c1001","id":"gone"}]);
        account["sources"]["equip_storage"]["old"] =
            account["sources"]["equips"]["inst-ring"].clone();
        account["sourceTimes"] = json!({"equip_storage":null,"stored_units":null});
        let (doc, report) = prepare_export(&account).unwrap();
        assert_eq!(report.items, 2);
        assert_eq!(report.heroes, 1);
        assert_eq!(report.artifacts, 0);
        account["sources"]["equips"]["inst-weapon"]["p"] = json!("gone");
        let (fresh, _) = prepare_export(&account).unwrap();
        assert!(
            fresh["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["equippedById"].is_null())
        );
        assert_eq!(report.skipped, 1);
        assert_eq!(doc["coverage"]["equipStorage"], false);
        assert!(report.notes.iter().any(|n| n.contains("装备仓库未采集")));
        account["sources"]["equips"]["inst-ring"]["id"] = json!("inst-weapon");
        assert!(prepare_export(&account).is_err());
        account["sources"]["equips"] = Value::Null;
        assert!(prepare_export(&account).is_err());
    }

    #[test]
    fn explicit_import_excludes_uncaptured_storage_only() {
        let mut doc = json!({"coverage":{"heroStorage":false,"equipStorage":false},
            "heroes":[{"id":"one"},{"id":"two","storage":true}],
            "items":[{"id":"first"},{"id":"second","storage":1}]});
        let mut notes = Vec::new();
        assert!(normalize_import(&mut doc, &mut notes));
        assert_eq!(doc["heroes"], json!([{"id":"one"}]));
        assert_eq!(doc["items"], json!([{"id":"first"}]));
        assert_eq!(notes.len(), 2);
        assert!(!normalize_import(&mut doc, &mut Vec::new()));
    }

    #[test]
    fn damaged_snapshot_never_replaces_a_good_export() {
        let path =
            std::env::temp_dir().join(format!("e7-capture-test-{}.json", std::process::id()));
        let mut account = sample_account();
        save_export(&account, path.clone()).unwrap();
        let good = fs::read(&path).unwrap();
        account["sources"]["equips"]["inst-ring"]["op"][0][1] = json!(0);
        assert!(save_export(&account, path.clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), good);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn newer_equipment_tables_require_all_previous_templates_and_valid_power() {
        let base = statics();
        let mut next = Static::decode(catalog::UPDATED, EMBEDDED).unwrap();
        assert!(next.covers(base));
        let mut account = sample_account();
        account["sources"]["equips"]["inst-ring"]["code"] = json!("new_ring");
        let template = next.equip["ecw5r"].clone();
        next.equip.insert("new_ring".into(), template);
        assert!(next.covers(base));
        assert_eq!(convert_with_tables(&account, &next).unwrap().1, 1);
        assert_eq!(convert_account_data(&account).unwrap().1, 2);
        next.power[15] = 0.;
        assert!(!next.covers(base));
        next.power[15] = base.power[15];
        next.equip.remove("ecw5r");
        assert!(!next.covers(base));
    }

    #[test]
    fn export_recovers_unknown_template_only_with_consistent_raw_stats() {
        let mut item = json!({
            "code":"econs_2n", "level":0, "enhance":15, "set":"SpeedSet",
            "main":{"type":"AttackPercent","value":0}, "op":[["att_rate",0.13]],
            "substats":[{"type":"Speed","value":5}]
        });
        let doc = json!([item]);
        let data = crate::gear::Inventory::parse_export(std::path::Path::new("fixture"), &[], &doc)
            .unwrap()
            .unwrap();
        let piece = &data.items[0];
        assert_eq!(SLOT_KEYS[piece.slot], "Necklace");
        assert_eq!(piece.level, 88);
        assert_eq!(piece.main.amount, 65.);
        assert_eq!(piece.subs[0].amount, 5.);

        item["gear"] = json!("Weapon");
        assert!(recover_unknown_piece(&item).is_none());
        item["gear"] = json!("Necklace");
        item["op"] = json!([["def_rate", 0.13]]);
        assert!(recover_unknown_piece(&item).is_none());
        item["op"] = json!([]);
        assert!(recover_unknown_piece(&item).is_none());
    }

    #[test]
    fn export_recovers_sets_from_game_ids() {
        let mut doc = json!({"items": [
            {"f":"set_might"},
            {"f":"set_chase", "set":null},
            {"f":"set_opener", "set":""},
            {"f":"set_weak", "set":"WeakSet"},
            {"f":"set_armory"},
            {"f":"set_chase", "set":"SpeedSet"},
            {"set":"set_chase"}
        ]});
        for item in doc["items"].as_array_mut().unwrap() {
            item["gear"] = json!("Weapon");
            item["level"] = json!(90);
            item["enhance"] = json!(15);
            item["main"] = json!({"type":"Attack","value":525});
            item["substats"] = json!([]);
        }
        let data = crate::gear::Inventory::parse_export(std::path::Path::new("fixture"), &[], &doc)
            .unwrap()
            .unwrap();
        let sets: Vec<_> = data.items.iter().map(|item| SETS[item.set].0).collect();
        assert_eq!(
            sets,
            [
                "FervorSet",
                "PursuitSet",
                "WarfareSet",
                "WeakeningSet",
                "SpeedSet",
                "PursuitSet"
            ]
        );
    }

    #[test]
    fn account_data_converts_with_static_tables() {
        let response = json!({"game_account": {"account_data": sample_account()}});
        let (doc, report) = convert_response(&response).unwrap();
        assert_eq!(report.heroes, 1);
        assert_eq!(report.items, 2);
        let hero = &doc["heroes"][0];
        assert_eq!(hero["artifact"], "ef101");
        assert_eq!(doc["artifacts"][0]["limitBreak"], 5);
        assert_eq!(hero["exclusiveEquipment"], "exc100201");
        assert_eq!(hero["exclusiveValue"], 16);
        let data = crate::gear::Inventory::parse_export(std::path::Path::new("fixture"), &[], &doc)
            .unwrap()
            .unwrap();
        let db = crate::gear::Catalog::embedded().unwrap();
        let (slot, index, note) =
            crate::gear::skills::exclusive(&db.heroes["c1002"], Some(&data)).unwrap();
        assert_eq!((slot, index), (2, 3));
        assert!(note.contains("无法恢复"));
        let weapon = doc["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["gear"] == "Weapon")
            .unwrap();
        assert_eq!(weapon["set"], "SpeedSet");
        assert_eq!(weapon["enhance"], 15);
        assert_eq!(weapon["main"], json!({"type": "Attack", "value": 515}));
        assert_eq!(weapon["equippedById"], "hero-1");
        let subs: Vec<_> = weapon["substats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|stat| (stat["type"].as_str().unwrap(), stat["value"].clone()))
            .collect();
        assert!(subs.contains(&("AttackPercent", json!(10))), "{subs:?}");
        assert!(subs.contains(&("Speed", json!(4))), "{subs:?}");
        assert!(
            subs.contains(&("CriticalHitChancePercent", json!(8))),
            "{subs:?}"
        );
        let ring = doc["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["gear"] == "Ring")
            .unwrap();
        assert_eq!(ring["set"], "HealthSet");
        assert_eq!(
            ring["main"],
            json!({"type": "EffectivenessPercent", "value": 65})
        );
        assert_eq!(report.skipped, 1);
        // 转出文档可被现有解析层直接读入。
        let path = std::env::temp_dir().join(format!(
            "capture-convert-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        let inventory = Inventory::load(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(inventory.items.len(), 2);
        assert_eq!(inventory.worn.len(), 1);
    }

    #[test]
    fn temp_inventory_and_non_hero_units_are_preserved() {
        let mut account = sample_account();
        account["sources"]["gacha_temp_inventory"] = json!([
            {"code": "c1002", "count": 2},
            {"code": "c1002", "count": 1},
            {"code": "c2001", "count": 1}
        ]);
        account["sources"]["units"]
            .as_array_mut()
            .unwrap()
            .push(json!({"code": "m0063", "id": "m-1", "g": 6}));
        account["sources"]["units"]
            .as_array_mut()
            .unwrap()
            .push(json!({"code": "s0001", "id": "s-1", "g": 5}));
        account["sources"]["stored_units"] = Value::Null;
        account["sourceTimes"] = json!({
            "units": "2026-12-17T00:00:00Z",
            "stored_units": null,
            "gacha_temp_inventory": "2026-12-17T00:00:00Z",
            "equip_storage": "2026-12-17T00:00:00Z"
        });
        let response = json!({"game_account": {"account_data": account}});
        let (doc, report) = convert_response(&response).unwrap();
        assert_eq!(report.heroes, 3);
        assert_eq!(
            report.notes,
            vec!["英雄仓库未采集", "未识别装备或套装 1 件"]
        );
        let temp: Vec<_> = doc["heroes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|hero| hero["temporary"] == true)
            .collect();
        assert_eq!(temp.len(), 2);
        let c1002 = temp.iter().find(|hero| hero["code"] == "c1002").unwrap();
        assert_eq!(c1002["id"], "temp:c1002");
        assert_eq!(c1002["count"], 3);
        assert_eq!(doc["otherUnits"].as_array().unwrap().len(), 2);
        assert_eq!(doc["coverage"]["heroStorage"], false);
        assert_eq!(doc["coverage"]["tempInventory"], true);
        assert_eq!(doc["coverage"]["otherUnits"], 2);
        // 临时副本不生成独立 Worn 实例，不影响原英雄的装备、神器与刻印归属。
        let data = crate::gear::Inventory::parse_export(std::path::Path::new("fixture"), &[], &doc)
            .unwrap()
            .unwrap();
        assert_eq!(data.worn.len(), 1);
        assert!(!data.worn[0].stored);
    }

    #[test]
    fn stored_units_are_marked_with_storage_flag() {
        let mut account = sample_account();
        account["sources"]["stored_units"] = json!([
            {"code": "c1123", "id": "stored-1", "g": 5},
            {"code": "c1002", "id": "hero-1", "g": 6}
        ]);
        let (doc, _) = convert_account_data(&account).unwrap();
        assert_eq!(doc["coverage"]["heroStorage"], true);
        let stored = doc["heroes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["id"] == "stored-1")
            .unwrap();
        assert_eq!(stored["storage"], true);
        let active = doc["heroes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["id"] == "hero-1")
            .unwrap();
        assert!(active.get("storage").is_none());
        let inv = crate::gear::Inventory::parse_export(std::path::Path::new("fixture"), &[], &doc)
            .unwrap()
            .unwrap();
        assert!(
            inv.worn
                .iter()
                .any(|w| w.instance.as_deref() == Some("stored-1") && w.stored)
        );
        assert!(
            inv.worn
                .iter()
                .any(|w| w.instance.as_deref() == Some("hero-1") && !w.stored)
        );
    }

    #[test]
    fn strip_link_filters_game_ports() {
        let mut packet = vec![0u8; 14];
        packet[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
        let mut ip = vec![0u8; 40];
        ip[0] = 0x45;
        ip[2..4].copy_from_slice(&40u16.to_be_bytes());
        ip[9] = 6;
        ip[20..22].copy_from_slice(&50000u16.to_be_bytes());
        ip[22..24].copy_from_slice(&3333u16.to_be_bytes());
        packet.extend_from_slice(&ip);
        assert_eq!(strip_link(1, &packet).map(<[u8]>::len), Some(40));
        assert_eq!(strip_link(101, &ip).map(<[u8]>::len), Some(40));
        let mut other = ip.clone();
        other[22..24].copy_from_slice(&443u16.to_be_bytes());
        assert!(strip_link(101, &other).is_none());
        let mut v6 = vec![0u8; 40];
        v6[0] = 0x60;
        assert!(strip_link(101, &v6).is_none());

        // 畸形 IPv4 包：总长度字段小于首部+TCP 长度，不得越界 panic。
        let mut truncated = [0u8; 40];
        truncated[0] = 0x45;
        truncated[2..4].copy_from_slice(&21u16.to_be_bytes());
        truncated[9] = 6;
        truncated[20..22].copy_from_slice(&5222u16.to_be_bytes());
        assert!(strip_link(101, &truncated).is_none());
    }

    #[test]
    fn sniffer_starts_and_stops_on_windows() {
        #[cfg(windows)]
        {
            match Sniffer::start() {
                Ok(sniffer) => {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    let outcome = sniffer.finish().unwrap();
                    let path = outcome.path;
                    let mut header = [0u8; 24];
                    let mut file = fs::File::open(&path).unwrap();
                    use std::io::Read as _;
                    file.read_exact(&mut header).unwrap();
                    assert_eq!(header[..4], [0xd4, 0xc3, 0xb2, 0xa1]);
                    assert_eq!(u32::from_le_bytes(header[20..24].try_into().unwrap()), 101);
                    let _ = fs::remove_file(&path);
                }
                Err(error) if error.contains("Npcap") => {}
                Err(error) => panic!("{error}"),
            }
        }
    }

    #[test]
    fn stop_waits_for_final_packet_count() {
        let stop = Arc::new(AtomicBool::new(false));
        let packets = Arc::new(AtomicUsize::new(0));
        let payload_bytes = Arc::new(AtomicU64::new(0));
        let flag = stop.clone();
        let count = packets.clone();
        let bytes = payload_bytes.clone();
        let thread = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                std::thread::yield_now();
            }
            count.fetch_add(1, Ordering::Relaxed);
            bytes.fetch_add(128, Ordering::Relaxed);
            Ok((PathBuf::from("final.pcap"), 0))
        });
        let sniffer = Sniffer {
            stop,
            packets,
            payload_bytes,
            thread,
        };
        let outcome = sniffer.finish().unwrap();
        assert_eq!(outcome.packets, 1);
        assert_eq!(outcome.payload_bytes, 128);
        assert_eq!(outcome.dropped, 0);
    }

    #[test]
    fn deduper_drops_cross_interface_duplicates_and_counts_payload() {
        fn build_ipv4_tcp(src_port: u16, dst_port: u16, seq: u32, payload: &[u8]) -> Vec<u8> {
            let total = (40 + payload.len()) as u16;
            let mut pkt = vec![0u8; 40];
            pkt[0] = 0x45; // IPv4, IHL=20
            pkt[2..4].copy_from_slice(&total.to_be_bytes());
            pkt[9] = 6; // TCP
            pkt[12..16].copy_from_slice(&[10, 0, 0, 1]);
            pkt[16..20].copy_from_slice(&[1, 2, 3, 4]);
            pkt[20..22].copy_from_slice(&src_port.to_be_bytes());
            pkt[22..24].copy_from_slice(&dst_port.to_be_bytes());
            pkt[24..28].copy_from_slice(&seq.to_be_bytes());
            pkt[32] = 0x50; // TCP header len = 20
            pkt[33] = 0x18; // PSH+ACK
            pkt.extend_from_slice(payload);
            pkt
        }
        let mut a = build_ipv4_tcp(55000, 5222, 100, b"hello-e7");
        let mut b = a.clone();
        b[8] = 63; // 跨网桥 TTL 变化仍应判为同一帧
        let c = build_ipv4_tcp(55000, 5222, 108, b"next-chunk");

        assert_eq!(tcp_payload_len(&a), 8);
        assert_eq!(tcp_payload_len(&build_ipv4_tcp(55000, 5222, 100, b"")), 0);
        assert!(strip_link(101, &a).is_some());

        let mut deduper = PacketDeduper::new();
        assert!(deduper.accept(&a));
        assert!(!deduper.accept(&b));
        assert!(deduper.accept(&c));
        // 改变载荷字节即使同 seq 也不能误去重
        a[40] ^= 0xff;
        assert!(deduper.accept(&a));
    }

    #[test]
    fn proxy_unwrapper_extracts_http_connect_and_socks5_game_tunnels() {
        let mut unwrapper = ProxyUnwrapper::new(vec![7897]);

        // 1. 非游戏端口（443）应直接忽略，不产出任何包
        let p443 = build_raw_ipv4_tcp(
            [127, 0, 0, 1],
            [127, 0, 0, 1],
            40001,
            7897,
            1000,
            1,
            0x18,
            65535,
            b"CONNECT epic-down.game.playstove.com:443 HTTP/1.1\r\nHost: epic-down.game.playstove.com:443\r\n\r\n",
        );
        assert!(unwrapper.process(&p443).is_empty());
        let p443_resp = build_raw_ipv4_tcp(
            [127, 0, 0, 1],
            [127, 0, 0, 1],
            7897,
            40001,
            2000,
            1095,
            0x18,
            65535,
            b"HTTP/1.1 200 Connection Established\r\n\r\nignored-tls",
        );
        assert!(unwrapper.process(&p443_resp).is_empty());

        // 2. HTTP CONNECT 到 3333：解出标准 3 次握手 + 端口重写为 3333 的有效载荷包
        let req = b"CONNECT e7.game.server:3333 HTTP/1.1\r\nHost: e7.game.server:3333\r\n\r\n";
        let resp = b"HTTP/1.1 200 Connection Established\r\n\r\n";
        let c1 = build_raw_ipv4_tcp(
            [127, 0, 0, 1],
            [127, 0, 0, 1],
            40002,
            7897,
            1000,
            1,
            0x18,
            65535,
            req,
        );
        assert!(unwrapper.process(&c1).is_empty());
        let s1 = build_raw_ipv4_tcp(
            [127, 0, 0, 1],
            [127, 0, 0, 1],
            7897,
            40002,
            5000,
            1000 + req.len() as u32,
            0x18,
            65535,
            resp,
        );
        let handshake = unwrapper.process(&s1);
        assert_eq!(handshake.len(), 3);
        assert!(strip_link(101, &handshake[0]).is_some());

        let game_data = b"\x13\x42\xaf\xfdhello-game";
        let s2 = build_raw_ipv4_tcp(
            [127, 0, 0, 1],
            [127, 0, 0, 1],
            7897,
            40002,
            5000 + resp.len() as u32,
            1000 + req.len() as u32,
            0x18,
            65535,
            game_data,
        );
        let unwrapped = unwrapper.process(&s2);
        assert_eq!(unwrapped.len(), 1);
        let pkt = &unwrapped[0];
        assert!(strip_link(101, pkt).is_some());
        assert_eq!(u16::from_be_bytes([pkt[20], pkt[21]]), 3333);
        assert_eq!(u16::from_be_bytes([pkt[22], pkt[23]]), 40002);
        assert_eq!(u32::from_be_bytes(pkt[24..28].try_into().unwrap()), 5000);
        assert_eq!(tcp_payload_len(pkt), game_data.len());
        assert_eq!(&pkt[40..], game_data);
        assert_eq!(internet_checksum(0, &pkt[..20]), 0);

        // 3. SOCKS5 到 5222（IPv4 地址类型）
        let mut s5_c = vec![5, 1, 0, 5, 1, 0, 1, 1, 2, 3, 4];
        s5_c.extend_from_slice(&5222u16.to_be_bytes());
        let s5_s = vec![5, 0, 5, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        let p_c = build_raw_ipv4_tcp(
            [127, 0, 0, 1],
            [127, 0, 0, 1],
            40003,
            7897,
            300,
            1,
            0x18,
            65535,
            &s5_c,
        );
        assert!(unwrapper.process(&p_c).is_empty());
        let mut s5_s_with_data = s5_s.clone();
        s5_s_with_data.extend_from_slice(b"abc");
        let p_s = build_raw_ipv4_tcp(
            [127, 0, 0, 1],
            [127, 0, 0, 1],
            7897,
            40003,
            900,
            300 + s5_c.len() as u32,
            0x18,
            65535,
            &s5_s_with_data,
        );
        let out = unwrapper.process(&p_s);
        assert_eq!(out.len(), 4); // 3-way handshake + trailing "abc"
        assert_eq!(u16::from_be_bytes([out[3][20], out[3][21]]), 5222);
        assert_eq!(&out[3][40..], b"abc");

        // 4. 代理端口解析
        assert_eq!(
            parse_port_from_proxy_spec("http://127.0.0.1:7897"),
            vec![7897]
        );
        assert_eq!(
            parse_port_from_proxy_spec("http=127.0.0.1:10809;https=localhost:10809"),
            vec![10809]
        );
        assert!(parse_port_from_proxy_spec("http://192.168.1.2:7897").is_empty());
    }

    #[test]
    fn empty_pcap_is_rejected_before_upload() {
        let path = std::env::temp_dir().join(format!(
            "capture-empty-{}-{}.pcap",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::write(&path, []).unwrap();
        let error = upload_pcap(&path, "pcap-file").unwrap_err();
        let _ = fs::remove_file(&path);
        assert!(error.contains("抓包文件为空"), "{error}");
    }

    #[test]
    fn pcap_header_is_linktype_raw() {
        let mut bytes = Vec::new();
        write_pcap_header(&mut bytes).unwrap();
        write_pcap_record(&mut bytes, 1, 2, &[0x45, 0x00]).unwrap();
        assert_eq!(bytes[..4], [0xd4, 0xc3, 0xb2, 0xa1]);
        assert_eq!(u32::from_le_bytes(bytes[20..24].try_into().unwrap()), 101);
        assert_eq!(bytes.len(), 24 + 16 + 2);
    }
}
