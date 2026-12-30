//! 数据采集：本机抓包 / 手机百里抓包文件 → 云端解析 → Fribbels 格式。
//!
//! 本机仅能捕获网卡上可见的游戏 TCP 包。代理或隧道可能改写端口或封装流量。
//! 上传直连百里云端解析，本机将 `account_data` 转成 Fribbels 导出供配装读取。

use super::*;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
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
            let instance = identifier(&hero["id"])
                .or(key)
                .unwrap_or_else(|| code.clone());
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
                    let instance = identifier(&equip["id"]).or(key);
                    let mut artifact = json!({"id":instance,"code":code,"level":level});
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
                    exclusives.push(json!({"id":identifier(&equip["id"]).or(key),"code":code,"equippedById":wearer,"attributes":equip["op"]}));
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

pub(super) fn is_reforgeable_code(code: &str) -> bool {
    statics().reforgeable.contains(code)
}

/// Lv85 +15 可重铸装备重铸为 Lv90 后的主属性目标值（对照游戏数据与 Fribbels `reforge.js`）。
pub(super) fn reforge_main_target(main_type: &str) -> Option<f64> {
    match main_type {
        "Attack" => Some(525.),
        "Health" => Some(2835.),
        "Defense" => Some(310.),
        "Speed" => Some(45.),
        "CriticalHitChancePercent" => Some(60.),
        "CriticalHitDamagePercent" => Some(70.),
        _ if main_type.ends_with("Percent") => Some(65.),
        _ => None,
    }
}

/// Lv85 +15 可重铸装备按副属性总出现次数（`1..=6`，初始 1 次 + 强化次数）对应的重铸增量。
/// 数值对照游戏机制与 Fribbels E7 Optimizer `reforge.js`。
pub(super) fn reforge_substat_bonus(stat_type: &str, total_rolls: u8) -> Option<f64> {
    if !(1..=6).contains(&total_rolls) {
        return None;
    }
    let n = usize::from(total_rolls);
    let bonus = match stat_type {
        "Attack" => 11 * n,
        "Health" => 56 * n,
        "Defense" => 9 * n,
        "Speed" => (n - 1).min(4),
        "CriticalHitChancePercent" => n,
        "CriticalHitDamagePercent" => [0, 1, 2, 3, 4, 6, 7][n],
        _ if stat_type.ends_with("Percent") => [0, 1, 3, 4, 5, 7, 8][n],
        _ => return None,
    };
    Some(bonus as f64)
}

// 从完整强化记录计算重铸预测；含唯一转换行时由 `op_substat_rolls` 按总次数反推原槽位次数。
fn forecast(item: &Value, equip: &Value) -> Option<Value> {
    let main = item["main"]["type"].as_str()?;
    let target = reforge_main_target(main)?;
    let grade = u8::try_from(item["grade"].as_u64()?).ok()?;
    let rolls = op_substat_rolls(&equip["op"], main, grade, 15);
    if rolls.len() != 4 || rolls.values().copied().sum::<u8>() != grade + 4 {
        return None;
    }
    let mut out = json!({"mainType": main, "mainValue": target});
    for stat in item["substats"].as_array()? {
        let name = stat["type"].as_str()?;
        let n = *rolls.get(name)?;
        let bonus = reforge_substat_bonus(name, n)?;
        out[name] = clean(stat["value"].as_f64()? + bonus);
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

/// 从装备原始 `op` 记录计算各副属性总出现次数（初始 1 次 + 强化次数，范围 `1..=6`）。
/// `u` 行仅为重铸增量不计入强化；若存在唯一 `c` 转换行且 `grade`/`enhance` 完整，
/// 则按总次数 `(grade - 1) + enhance / 3` 反推原槽位次数。
pub(super) fn op_substat_rolls(
    op: &Value,
    main_type: &str,
    grade: u8,
    enhance: u8,
) -> HashMap<&'static str, u8> {
    let mut rolls = HashMap::new();
    let Some(rows) = op.as_array() else {
        return rolls;
    };
    let mut normal: HashMap<&'static str, u8> = HashMap::new();
    let mut converted: HashMap<&'static str, u8> = HashMap::new();
    for row in rows.iter().skip(1) {
        let Some(key) = row.get(0).and_then(Value::as_str) else {
            return HashMap::new();
        };
        if key.starts_with("ek_") {
            continue;
        }
        let Some((fribbels, _)) = attr_of(key) else {
            return HashMap::new();
        };
        if fribbels == main_type {
            continue;
        }
        let count = match row.get(2) {
            None | Some(Value::Null) => normal.entry(fribbels).or_default(),
            Some(Value::String(tag)) if tag == "u" => continue,
            Some(Value::String(tag)) if tag == "c" => converted.entry(fribbels).or_default(),
            _ => return HashMap::new(),
        };
        if *count >= 6 {
            return HashMap::new();
        }
        *count += 1;
    }
    if (1..=5).contains(&grade) && enhance <= 15 {
        let expected = (grade - 1) + (enhance / 3);
        let normal_sum: u8 = normal.values().copied().sum();
        if normal_sum > expected {
            return HashMap::new();
        }
    }
    for (&name, &count) in &normal {
        if !converted.contains_key(name) && (1..=6).contains(&count) {
            rolls.insert(name, count);
        }
    }
    if converted.len() == 1
        && (1..=5).contains(&grade)
        && enhance <= 15
        && let Some((&mod_name, &c_count)) = converted.iter().next()
        && !normal.contains_key(mod_name)
    {
        let expected = (grade - 1) + (enhance / 3);
        let other_sum: u8 = normal.values().copied().sum();
        if let Some(inferred) = expected.checked_sub(other_sum)
            && (1..=6).contains(&inferred)
            && inferred >= c_count
        {
            rolls.insert(mod_name, inferred);
        }
    }
    rolls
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
    if let Some(instance) = identifier(&equip["id"]).or(key) {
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
    let rolls = op_substat_rolls(
        &equip["op"],
        main_type,
        u8::try_from(grade).unwrap_or(0),
        enhance,
    );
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
                    if let Some(&count) = rolls.get(name) {
                        stat["rolls"] = json!(count);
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

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SchannelRevoke {
    None,
    NoRevokeOnly,
    BestEffort,
}

#[cfg(any(windows, test))]
fn parse_schannel_revoke(version_stdout: &str) -> SchannelRevoke {
    let first_line = version_stdout.lines().next().unwrap_or_default();
    let lower = first_line.to_ascii_lowercase();
    if !lower.contains("schannel") && !lower.contains("winssl") {
        return SchannelRevoke::None;
    }
    let version = first_line.split_whitespace().nth(1).unwrap_or_default();
    let mut parts = version.split('.');
    let Some(major) = parts.next().and_then(|s| s.parse::<u32>().ok()) else {
        return SchannelRevoke::None;
    };
    let Some(minor) = parts.next().and_then(|s| s.parse::<u32>().ok()) else {
        return SchannelRevoke::None;
    };
    if (major, minor) >= (7, 70) {
        SchannelRevoke::BestEffort
    } else if (major, minor) >= (7, 44) {
        SchannelRevoke::NoRevokeOnly
    } else {
        SchannelRevoke::None
    }
}

#[cfg(windows)]
fn resolve_curl_path() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join("System32/curl.exe"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("curl.exe"))
}

#[cfg(windows)]
fn detect_schannel_revoke(exe: &Path) -> SchannelRevoke {
    static MODE: OnceLock<SchannelRevoke> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mut cmd = std::process::Command::new(exe);
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
        cmd.args(["-q", "--version"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| parse_schannel_revoke(&String::from_utf8_lossy(&out.stdout)))
            .unwrap_or(SchannelRevoke::None)
    })
}

fn curl_command_inner(skip_revoke: bool) -> Result<std::process::Command, String> {
    #[cfg(windows)]
    let command = {
        let exe = resolve_curl_path();
        let mut cmd = std::process::Command::new(&exe);
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
        // 避免外部环境变量强行切换 TLS 后端导致 Schannel 参数触发 curl 43。
        cmd.env_remove("CURL_SSL_BACKEND");
        // -q 必须作为首个参数，确保忽略用户环境中的 _curlrc。
        cmd.arg("-q");
        match (detect_schannel_revoke(&exe), skip_revoke) {
            (SchannelRevoke::BestEffort, false) => {
                cmd.arg("--ssl-revoke-best-effort");
            }
            (SchannelRevoke::BestEffort, true) | (SchannelRevoke::NoRevokeOnly, _) => {
                cmd.arg("--ssl-no-revoke");
            }
            (SchannelRevoke::None, _) => {}
        }
        cmd
    };
    #[cfg(not(windows))]
    let command = {
        let _ = skip_revoke;
        let mut cmd = std::process::Command::new("curl");
        cmd.arg("-q");
        cmd
    };
    Ok(command)
}

pub(crate) fn curl_command() -> Result<std::process::Command, String> {
    curl_command_inner(false)
}

pub(crate) fn curl_command_no_revoke() -> Result<std::process::Command, String> {
    curl_command_inner(true)
}

pub(crate) fn can_retry_without_revoke() -> bool {
    #[cfg(windows)]
    {
        detect_schannel_revoke(&resolve_curl_path()) == SchannelRevoke::BestEffort
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn local_capture_endpoint(endpoint: &str) -> bool {
    let Some(rest) = endpoint.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    ["localhost", "127.0.0.1", "[::1]"].iter().any(|host| {
        authority == *host
            || authority
                .strip_prefix(*host)
                .and_then(|tail| tail.strip_prefix(':'))
                .is_some_and(|port| {
                    port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
                })
    })
}

#[cfg(test)]
#[test]
fn plaintext_capture_requires_exact_loopback_host() {
    for host in ["127.0.0.1", "localhost:8080", "[::1]:9090"] {
        assert!(local_capture_endpoint(&format!("http://{host}/captures")));
    }
    for host in [
        "localhost.example.invalid",
        "127.0.0.1@remote",
        "[::1]@remote",
        "localhost:99999",
        "localhost:{80,81}",
    ] {
        assert!(!local_capture_endpoint(&format!("http://{host}/captures")));
    }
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
    } else if local_capture_endpoint(&endpoint) {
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
    let sha256_hex = format!("{:x}", hash.finalize());
    let os_value = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let form_fields: Vec<(&str, String)> = vec![
        ("client_version", env!("CARGO_PKG_VERSION").to_owned()),
        ("os", os_value),
        ("arch", std::env::consts::ARCH.to_owned()),
        ("interface", interface.to_owned()),
        ("filter", FILTER.to_owned()),
        (
            "capture_categories",
            "clan_war,heroes,equipment,lota".to_owned(),
        ),
        ("started_at", stamp.to_string()),
        ("stopped_at", stamp.to_string()),
        ("sha256", sha256_hex),
        ("file_size", size.to_string()),
    ];
    let mut args = vec![
        "-sS".to_string(),
        "--globoff".to_string(),
        "-w".to_string(),
        super::cloud::TRAILER.to_string(),
        "-f".to_string(),
        "--connect-timeout".to_string(),
        "10".to_string(),
        "--proto".to_string(),
        proto.to_string(),
        "--max-time".to_string(),
        "180".to_string(),
    ];
    for (name, value) in &form_fields {
        args.push("--form-string".to_string());
        args.push(format!("{name}={value}"));
    }
    args.extend([
        "-F".to_string(),
        format!(r#"file=@"{escaped_path}";type=application/vnd.tcpdump.pcap"#),
        "--".to_string(),
        endpoint.clone(),
    ]);
    const MAX_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;
    #[cfg(windows)]
    let upload_via_winhttp = || -> Result<Value, String> {
        let bytes = fs::read(path).map_err(|_| "无法读取抓包文件")?;
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("capture.pcap");
        let resp = super::cloud::winhttp::post_multipart(
            &endpoint,
            &form_fields,
            "file",
            file_name,
            "application/vnd.tcpdump.pcap",
            &bytes,
            MAX_RESPONSE_BYTES,
            180,
            "百里解析服务",
        )?;
        serde_json::from_slice(&resp)
            .map_err(|_| "云端返回无法识别，请检查网络或代理设置后重试".to_string())
    };
    use std::io::Read;
    let mut route = super::cloud::Route::Direct;
    let mut skip_revoke = false;
    let mut retried_transient = false;
    loop {
        let mut command = if skip_revoke {
            curl_command_no_revoke()?
        } else {
            curl_command()?
        };
        route.configure(&mut command);
        let mut child = match command
            .args(&args)
            .stdout(std::process::Stdio::piped())
            // curl 原始错误可能包含证书路径、代理地址等本机信息。
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => {
                #[cfg(windows)]
                return upload_via_winhttp();
                #[cfg(not(windows))]
                return Err("系统 curl 不可用".into());
            }
        };
        let mut stdout = Vec::new();
        if let Some(out) = child.stdout.take() {
            out.take(MAX_RESPONSE_BYTES + 257)
                .read_to_end(&mut stdout)
                .map_err(|_| "读取上传响应失败")?;
        }
        let status = child.wait().map_err(|_| "等待上传进程失败")?;
        if stdout.len() as u64 > MAX_RESPONSE_BYTES + 256 {
            return Err("云端返回内容过大，已中止解析".into());
        }
        let output = std::str::from_utf8(&stdout).map_err(|_| "上传响应编码无效")?;
        if status.success() {
            let body = super::cloud::upload_response(output)?;
            if body.len() as u64 > MAX_RESPONSE_BYTES {
                return Err("云端返回内容过大，已中止解析".into());
            }
            return serde_json::from_str(body).map_err(|_| "云端返回无法识别".to_string());
        }
        let code = status.code();
        // 包含验证码和解析请求在内，未能确认发包前失败时不得切换线路重放。
        if !super::cloud::upload_can_retry(output, code) {
            return Err(super::cloud::describe_curl_error(
                code,
                &route,
                false,
                "百里解析服务",
            ));
        }
        #[cfg(windows)]
        if matches!(code, Some(2 | 4 | 43 | 48)) {
            return upload_via_winhttp();
        }
        // 明确 TLS 失败（curl 35）或参数异常（curl 43）优先降级吊销参数重试；直连连通性/超时失败先切代理，无代理时再降级重试。
        if !skip_revoke
            && endpoint.starts_with("https://")
            && matches!(code, Some(35 | 43 | 48))
            && can_retry_without_revoke()
        {
            skip_revoke = true;
            continue;
        }
        if matches!(route, super::cloud::Route::Direct)
            && matches!(code, Some(6 | 7 | 28 | 35 | 56 | 60 | 77))
            && let Some(proxy) = super::cloud::proxy_for_url(&endpoint)
        {
            route = proxy;
            skip_revoke = false;
            continue;
        }
        #[cfg(windows)]
        if matches!(code, Some(35 | 60 | 77)) {
            return upload_via_winhttp();
        }
        if !skip_revoke
            && endpoint.starts_with("https://")
            && code == Some(28)
            && can_retry_without_revoke()
        {
            skip_revoke = true;
            continue;
        }
        if !retried_transient && matches!(code, Some(7 | 28 | 35 | 52 | 56)) {
            retried_transient = true;
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }
        return Err(super::cloud::describe_curl_error(
            code,
            &route,
            true,
            "百里解析服务",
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
    if report.artifacts == 0
        && sync::read_limited(&path, 32 * 1024 * 1024)
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .is_some_and(|old| {
                old["artifacts"]
                    .as_array()
                    .is_some_and(|rows| !rows.is_empty())
            })
    {
        return Err(
            "本次抓包未返回神器，已保留原快照。请从登录前开始采集，进入大厅并打开装备仓库后再结束"
                .into(),
        );
    }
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
    // 临时背包没有可穿戴实例，不能代替登录时的英雄清单。
    if !doc["heroes"]
        .as_array()
        .is_some_and(|rows| rows.iter().any(|h| h["temporary"] != true))
    {
        return Err("快照没有可用英雄实例，已保留原库存。请重新采集英雄清单".into());
    }
    if report.artifacts == 0 {
        report.notes.push(
            if doc["coverage"]["equipStorage"] == false {
                "未采集装备仓库，无法确认神器库存"
            } else {
                "装备列表及仓库均未解析出神器"
            }
            .into(),
        );
    }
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
    // 过期的仓库记录不参与穿戴，允许旧实例从装备解绑。
    if occupied.is_empty() && doc["coverage"]["heroStorage"] == true {
        let db = tables.as_ref().unwrap_or_else(|| statics());
        let lost = entries(source(account, "equips"))
            .into_iter()
            .any(|(_, row)| {
                identifier(&row["p"]).is_some()
                    && db
                        .equip
                        .get(&text_of(row.get("code")))
                        .is_some_and(|(kind, _, _)| gear_slot(kind).is_some())
            });
        if lost {
            return Err(
                "装备穿戴者均未匹配到英雄，已保留原库存及配装。请重新采集英雄和装备".into(),
            );
        }
    }
    Ok((doc, report))
}

mod adb;
mod sniff;
#[cfg(test)]
mod tests;

pub use adb::finish_pull;
#[cfg(test)]
use sniff::{
    Ipv4TcpHeader, PacketDeduper, ProxyUnwrapper, build_raw_ipv4_tcp, internet_checksum,
    parse_port_from_proxy_spec, strip_link, tcp_payload_len, write_pcap_header, write_pcap_record,
};
pub use sniff::{Sniffer, finish_sniff};
