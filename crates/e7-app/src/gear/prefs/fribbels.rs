//! 独立读取 Fribbels 优化条件，不经过装备入库、穿戴或云同步流程。
use super::{Entries, HeroPref, HeroPrefStore};
use crate::gear::{self, ATTRS, Catalog, Inventory, LABELS, MAIN_OPTIONS, SETS, SLOTS, Worn};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, path::Path, sync::Arc};

#[derive(Deserialize)]
struct Export {
    heroes: Vec<Record>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    name: Option<String>,
    code: Option<String>,
    optimization_request: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Importable,
    NeedsReview,
    Skipped,
}

impl Filter {
    pub fn tab_index(self) -> usize {
        match self {
            Self::All => 0,
            Self::Importable => 1,
            Self::NeedsReview => 2,
            Self::Skipped => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Policy {
    #[default]
    KeepLocal,
    OverwriteConflicts,
}

impl Policy {
    pub fn label(self) -> &'static str {
        match self {
            Self::KeepLocal => "仅补空缺，保留已有值",
            Self::OverwriteConflicts => "补入空缺，并覆盖冲突项",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldStatus {
    Fill,
    Conflict,
    Same,
}

#[derive(Clone, Debug, PartialEq)]
enum FieldEdit {
    MinStat { attr: usize, value: f64 },
    MaxStat { attr: usize, value: f64 },
    MainStat { slot: usize, attr: String },
    Sets { keys: Vec<String> },
    AddExcludeSet { key: String },
    IncludeEquipped { value: bool },
    AssumeReforge { value: bool },
}

#[derive(Clone, Debug)]
pub struct FieldDiff {
    pub label: String,
    pub local: String,
    pub incoming: String,
    pub status: FieldStatus,
    pub overwrite: bool,
    edit: Option<FieldEdit>,
}

impl FieldDiff {
    pub fn will_write(&self) -> bool {
        match self.status {
            FieldStatus::Fill => true,
            FieldStatus::Conflict => self.overwrite,
            FieldStatus::Same => false,
        }
    }

    fn apply_to(&self, pref: &mut HeroPref) {
        let Some(edit) = &self.edit else { return };
        match edit {
            FieldEdit::MinStat { attr, value } => pref.minimum[*attr] = *value,
            FieldEdit::MaxStat { attr, value } => pref.maximum[*attr] = Some(*value),
            FieldEdit::MainStat { slot, attr } => pref.main_stats[*slot] = Some(attr.clone()),
            FieldEdit::Sets { keys } => {
                let set_keys: Vec<usize> = keys
                    .iter()
                    .filter_map(|k| SETS.iter().position(|s| s.0 == k || s.1 == k))
                    .collect();
                pref.excluded_sets
                    .retain(|ex| !set_keys.iter().any(|&i| ex == SETS[i].0 || ex == SETS[i].1));
                pref.sets = keys.clone();
            }
            FieldEdit::AddExcludeSet { key } => {
                if let Some(i) = SETS.iter().position(|s| s.0 == key || s.1 == key)
                    && !pref
                        .excluded_sets
                        .iter()
                        .any(|s| s == SETS[i].0 || s == SETS[i].1)
                    && !pref.sets.iter().any(|s| s == SETS[i].0 || s == SETS[i].1)
                    && !pref.tags.contains(&gear::Tag::Prefer(i))
                {
                    pref.excluded_sets.push(key.clone());
                }
            }
            FieldEdit::IncludeEquipped { value } => pref.include_equipped = *value,
            FieldEdit::AssumeReforge { value } => pref.assume_reforge = *value,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub hero_id: Option<String>,
    pub name: String,
    pub english: String,
    pub fields: Vec<FieldDiff>,
    pub notes: Vec<String>,
    pub skip_tag: Option<&'static str>,
    pub selected: bool,
    pub(crate) key: String,
    base_pref: HeroPref,
}

impl Row {
    pub fn conflict_count(&self) -> usize {
        self.fields
            .iter()
            .filter(|f| f.status == FieldStatus::Conflict)
            .count()
    }

    pub fn fill_count(&self) -> usize {
        self.fields
            .iter()
            .filter(|f| f.status == FieldStatus::Fill)
            .count()
    }

    pub fn write_count(&self) -> usize {
        self.fields.iter().filter(|f| f.will_write()).count()
    }

    pub fn has_actionable(&self) -> bool {
        self.skip_tag.is_none()
            && self
                .fields
                .iter()
                .any(|f| matches!(f.status, FieldStatus::Fill | FieldStatus::Conflict))
    }

    pub fn needs_review(&self) -> bool {
        self.conflict_count() > 0 || matches!(self.skip_tag, Some("多实例" | "重复"))
    }

    pub fn status_badge(&self) -> (&'static str, String) {
        if let Some(tag) = self.skip_tag {
            return (tag, tag.to_owned());
        }
        let conflicts = self.conflict_count();
        if conflicts > 0 {
            return ("conflict", format!("{conflicts} 冲突"));
        }
        if self.fill_count() > 0 {
            return if self.notes.is_empty() {
                ("ready", "可导入".to_owned())
            } else {
                ("partial", "部分".to_owned())
            };
        }
        ("none", "无新增".to_owned())
    }

    pub fn matches_filter(&self, filter: Filter) -> bool {
        match filter {
            Filter::All => true,
            Filter::Importable => self.has_actionable(),
            Filter::NeedsReview => self.needs_review(),
            Filter::Skipped => !self.has_actionable(),
        }
    }

    fn build_pref(&self) -> Result<HeroPref, String> {
        let mut pref = self.base_pref.clone();
        for field in &self.fields {
            if field.will_write() {
                field.apply_to(&mut pref);
            }
        }
        for i in 0..9 {
            if pref.maximum[i].is_some_and(|hi| hi < pref.minimum[i]) {
                return Err(format!(
                    "{}的{}下限大于上限，请先核对",
                    self.name, LABELS[i]
                ));
            }
        }
        Ok(pref)
    }

    fn can_toggle_conflict(&self, idx: usize) -> Result<bool, String> {
        let Some(target) = self.fields.get(idx) else {
            return Ok(false);
        };
        if target.status != FieldStatus::Conflict {
            return Ok(false);
        }
        let next = !target.overwrite;
        if next {
            let mut trial = self.base_pref.clone();
            for (i, field) in self.fields.iter().enumerate() {
                let apply = match field.status {
                    FieldStatus::Fill => true,
                    FieldStatus::Conflict if i == idx => true,
                    FieldStatus::Conflict => field.overwrite,
                    FieldStatus::Same => false,
                };
                if apply {
                    field.apply_to(&mut trial);
                }
            }
            for i in 0..9 {
                if trial.maximum[i].is_some_and(|hi| hi < trial.minimum[i]) {
                    return Err(format!(
                        "{}的{}覆盖后下限大于上限，请同时调整另一端",
                        self.name, LABELS[i]
                    ));
                }
            }
        }
        Ok(next)
    }
}

#[derive(Clone, Debug)]
pub struct Preview {
    pub source_name: String,
    pub rows: Vec<Row>,
    pub empty: usize,
    pub scope: String,
    pub inventory_key: String,
    pub policy: Policy,
    pub filter: Filter,
    pub active: usize,
    base: Arc<Entries>,
}

impl Preview {
    pub fn read(
        path: &Path,
        catalog: &Catalog,
        inventory: &Inventory,
        scope: String,
        base: Arc<Entries>,
    ) -> Result<Self, String> {
        let bytes = gear::sync::read_limited(path, 64 * 1024 * 1024)
            .ok_or("无法读取偏好文件或文件超过 64 MiB")?;
        let doc: Export =
            serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes))
                .map_err(|_| "请选择 Fribbels 完整存档 autosave.json 或手动导出文件")?;
        let mut empty = 0;
        let mut rows: Vec<Row> = Vec::new();
        let mut seen = BTreeMap::<String, usize>::new();
        for record in doc.heroes {
            let Some(request) = record.optimization_request.filter(Value::is_object) else {
                empty += 1;
                continue;
            };
            let identity = record
                .code
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    record
                        .name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or("");
            let mut matches = catalog
                .heroes
                .values()
                .filter(|h| !identity.is_empty() && h.matches_identity(identity));
            let Some(hero) = matches.next().filter(|_| matches.next().is_none()) else {
                let label = if identity.is_empty() {
                    "未命名英雄"
                } else {
                    identity
                };
                rows.push(Row::skipped(label, "未匹配", "未唯一匹配英雄"));
                continue;
            };
            if Worn::instances(&inventory.worn, hero).nth(1).is_some() {
                let mut row = Row::skipped(&hero.name, "多实例", "当前档案有多台号机，不自动分配");
                row.hero_id = Some(hero.id.clone());
                row.english.clone_from(&hero.english);
                rows.push(row);
                continue;
            }
            let key = HeroPrefStore::key(&scope, &hero.id, None);
            if let Some(&i) = seen.get(&key) {
                let mut dup = Row::skipped(&hero.name, "重复", "来源有多份配置，不自动合并");
                dup.hero_id = Some(hero.id.clone());
                dup.english.clone_from(&hero.english);
                rows[i] = dup;
                continue;
            }
            seen.insert(key.clone(), rows.len());
            let mut row = Row::skipped(&hero.name, "", "");
            row.skip_tag = None;
            row.hero_id = Some(hero.id.clone());
            row.english.clone_from(&hero.english);
            row.key = key;
            row.merge(&request, base.get(&row.key));
            if !row.has_actionable() {
                row.skip_tag = Some("无新增");
            }
            rows.push(row);
        }
        if rows.is_empty() {
            return Err(format!(
                "{empty} 位英雄均无已保存的优化条件，请使用 Fribbels 完整存档"
            ));
        }
        // 将可导入项排在前面，方便打开即看到有实际变更的英雄。
        rows.sort_by_key(|row| match row.status_badge().0 {
            "conflict" => 0u8,
            "ready" => 1,
            "partial" => 2,
            "none" => 3,
            _ => 4,
        });
        let source_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("autosave.json")
            .to_owned();
        Ok(Self {
            source_name,
            rows,
            empty,
            scope,
            inventory_key: inventory.key().to_owned(),
            policy: Policy::KeepLocal,
            filter: Filter::All,
            active: 0,
            base,
        })
    }

    pub fn filter_counts(&self) -> [usize; 4] {
        [
            self.rows.len(),
            self.rows.iter().filter(|r| r.has_actionable()).count(),
            self.rows.iter().filter(|r| r.needs_review()).count(),
            self.rows.iter().filter(|r| !r.has_actionable()).count(),
        ]
    }

    pub fn visible_indices(&self) -> Vec<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| row.matches_filter(self.filter).then_some(i))
            .collect()
    }

    pub fn ensure_active_visible(&mut self) {
        let visible = self.visible_indices();
        if !visible.contains(&self.active)
            && let Some(&first) = visible.first()
        {
            self.active = first;
        }
    }

    pub fn set_policy(&mut self, policy: Policy) {
        self.policy = policy;
        let overwrite = policy == Policy::OverwriteConflicts;
        for row in &mut self.rows {
            if !row.has_actionable() {
                continue;
            }
            if overwrite {
                // 仅在不会造成同属性下限 > 上限时开启覆盖，避免产生非法偏好。
                for i in 0..row.fields.len() {
                    if row.fields[i].status == FieldStatus::Conflict {
                        row.fields[i].overwrite = false;
                    }
                }
                for i in 0..row.fields.len() {
                    if row.fields[i].status == FieldStatus::Conflict
                        && row.can_toggle_conflict(i).unwrap_or(false)
                    {
                        row.fields[i].overwrite = true;
                    }
                }
            } else {
                for field in &mut row.fields {
                    field.overwrite = false;
                }
            }
            row.selected = row.write_count() > 0;
        }
    }

    pub fn toggle_field(&mut self, row_idx: usize, field_idx: usize) -> Result<(), String> {
        let Some(row) = self.rows.get_mut(row_idx) else {
            return Ok(());
        };
        let next = row.can_toggle_conflict(field_idx)?;
        if let Some(field) = row.fields.get_mut(field_idx)
            && field.status == FieldStatus::Conflict
        {
            field.overwrite = next;
        }
        if next && row.has_actionable() {
            row.selected = true;
        } else if row.write_count() == 0 {
            row.selected = false;
        }
        Ok(())
    }

    pub fn all_visible_selected(&self) -> (bool, bool) {
        let actionable: Vec<_> = self
            .visible_indices()
            .into_iter()
            .filter(|&i| self.rows[i].has_actionable())
            .collect();
        if actionable.is_empty() {
            return (false, false);
        }
        let all = actionable.iter().all(|&i| self.rows[i].selected);
        (true, all)
    }

    pub fn toggle_all_visible(&mut self) {
        let (has_any, all_selected) = self.all_visible_selected();
        if !has_any {
            return;
        }
        let target = !all_selected;
        for i in self.visible_indices() {
            if self.rows[i].has_actionable() {
                self.rows[i].selected = target;
            }
        }
    }

    pub fn reset_selection(&mut self) {
        self.filter = Filter::All;
        self.set_policy(Policy::KeepLocal);
        self.ensure_active_visible();
    }

    pub fn affects(&self, key: &str) -> bool {
        self.rows
            .iter()
            .any(|row| row.selected && row.write_count() > 0 && row.key == key)
    }

    pub fn counts(&self) -> (usize, usize) {
        self.rows
            .iter()
            .filter(|r| r.selected && r.write_count() > 0)
            .fold((0, 0), |(heroes, fields), r| {
                (heroes + 1, fields + r.write_count())
            })
    }

    pub fn apply(
        &self,
        store: &mut HeroPrefStore,
        scope: &str,
        inventory_key: &str,
    ) -> Result<bool, String> {
        if self.scope != scope || inventory_key != self.inventory_key || store.entries != self.base
        {
            return Err("当前档案或个人设置已变化，请重新预览".into());
        }
        let mut next = self.base.clone();
        for row in self
            .rows
            .iter()
            .filter(|r| r.selected && r.write_count() > 0)
        {
            let pref = row.build_pref()?;
            Arc::make_mut(&mut next).insert(row.key.clone(), pref);
        }
        store.commit(next)
    }
}

const STAT_LIMIT_KEYS: [&str; 9] = ["Atk", "Hp", "Def", "Spd", "Cr", "Cd", "Eff", "Res", "Dac"];

enum LimitValue {
    Unset,
    Valid(f64),
    Invalid,
}

fn parse_limit(v: &Value) -> LimitValue {
    let raw = match v {
        Value::Null => return LimitValue::Unset,
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return LimitValue::Unset;
            }
            trimmed.parse::<f64>().ok()
        }
        _ => return LimitValue::Invalid,
    };
    let Some(n) = raw.filter(|n| n.is_finite()) else {
        return LimitValue::Invalid;
    };
    if n == 0. || (n - 2147483647.).abs() < 0.5 {
        return LimitValue::Unset;
    }
    if n < 0. {
        return LimitValue::Invalid;
    }
    LimitValue::Valid(n)
}

fn is_active_limit(v: &Value) -> bool {
    !matches!(parse_limit(v), LimitValue::Unset)
}

fn is_supported_stat_limit_key(key: &str) -> bool {
    let Some(rest) = key.strip_prefix("input") else {
        return false;
    };
    let Some(stat) = rest
        .strip_suffix("MinLimit")
        .or_else(|| rest.strip_suffix("MaxLimit"))
    else {
        return false;
    };
    STAT_LIMIT_KEYS.contains(&stat)
}

fn set_index(v: &Value) -> Option<usize> {
    let name = v.as_str()?;
    SETS.iter().position(|s| s.0 == name)
}

fn set_indices(list: &[String]) -> Option<Vec<usize>> {
    let mut indices = list
        .iter()
        .map(|s| SETS.iter().position(|set| set.0 == s || set.1 == s))
        .collect::<Option<Vec<_>>>()?;
    indices.sort_unstable();
    Some(indices)
}

fn fmt_stat_value(attr: usize, value: f64) -> String {
    if attr >= 4 {
        let rounded = (value * 100.).round() / 100.;
        format!("{rounded}%")
    } else {
        let rounded = value.round() as i64;
        let digits = rounded.abs().to_string();
        let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
        if rounded < 0 {
            out.push('-');
        }
        for (i, ch) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(ch);
        }
        out
    }
}

fn fmt_main_stat(attr: &str) -> String {
    let Some(idx) = ATTRS.iter().position(|&k| k == attr) else {
        return attr.to_owned();
    };
    format!(
        "{}{}",
        LABELS[if idx >= 8 { idx - 8 } else { idx }],
        if idx >= 8 { "%" } else { "" }
    )
}

fn fmt_set_list(list: &[String]) -> String {
    if list.is_empty() {
        return "—".to_owned();
    }
    list.iter()
        .map(|s| {
            SETS.iter()
                .find(|set| set.0 == s || set.1 == s)
                .map_or(s.as_str(), |set| set.1)
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

fn fmt_bool(value: bool) -> String {
    if value { "开启" } else { "关闭" }.to_owned()
}

impl Row {
    fn skipped(name: &str, tag: &'static str, note: &str) -> Self {
        Self {
            hero_id: None,
            name: name.to_owned(),
            english: String::new(),
            fields: Vec::new(),
            notes: if note.is_empty() {
                vec![]
            } else {
                vec![note.to_owned()]
            },
            skip_tag: (!tag.is_empty()).then_some(tag),
            selected: false,
            key: String::new(),
            base_pref: HeroPref::default(),
        }
    }

    fn merge(&mut self, r: &Value, current: Option<&HeroPref>) {
        let p = current.cloned().unwrap_or_default();
        self.base_pref = p.clone();
        for (i, stat) in STAT_LIMIT_KEYS.iter().enumerate() {
            let mut next_lo = p.minimum[i];
            let mut next_hi = p.maximum[i];
            let mut lo_val = None;
            let mut hi_val = None;
            for (suffix, label) in [("Min", "下限"), ("Max", "上限")] {
                let k = format!("input{stat}{suffix}Limit");
                let v = match parse_limit(&r[&k]) {
                    LimitValue::Unset => continue,
                    LimitValue::Invalid => {
                        self.notes.push(format!("{}{}无效", LABELS[i], label));
                        continue;
                    }
                    LimitValue::Valid(v) => v,
                };
                let cap = match i {
                    4 | 5 => gear::CRIT_CAPS[i - 4],
                    8 => gear::DUAL_CAP,
                    _ => 999999.,
                };
                if v > 999999. || (suffix == "Min" && v > cap) {
                    self.notes.push(format!("{}{}无效", LABELS[i], label));
                    continue;
                }
                if suffix == "Min" {
                    lo_val = Some(v);
                    if p.minimum[i] == 0. {
                        next_lo = v;
                    }
                } else {
                    hi_val = Some(v);
                    if p.maximum[i].is_none() {
                        next_hi = Some(v);
                    }
                }
            }
            if next_hi.is_some_and(|hi| hi < next_lo) {
                self.notes.push(format!("{}范围冲突，已跳过", LABELS[i]));
                continue;
            }
            if let Some(v) = lo_val {
                let (local, status, edit) = if p.minimum[i] == 0. {
                    (
                        "—".to_owned(),
                        FieldStatus::Fill,
                        Some(FieldEdit::MinStat { attr: i, value: v }),
                    )
                } else if (p.minimum[i] - v).abs() < 1e-6 {
                    (fmt_stat_value(i, p.minimum[i]), FieldStatus::Same, None)
                } else {
                    (
                        fmt_stat_value(i, p.minimum[i]),
                        FieldStatus::Conflict,
                        Some(FieldEdit::MinStat { attr: i, value: v }),
                    )
                };
                self.fields.push(FieldDiff {
                    label: format!("{}下限", LABELS[i]),
                    local,
                    incoming: fmt_stat_value(i, v),
                    status,
                    overwrite: false,
                    edit,
                });
            }
            if let Some(v) = hi_val {
                let (local, status, edit) = match p.maximum[i] {
                    None => (
                        "—".to_owned(),
                        FieldStatus::Fill,
                        Some(FieldEdit::MaxStat { attr: i, value: v }),
                    ),
                    Some(old) if (old - v).abs() < 1e-6 => {
                        (fmt_stat_value(i, old), FieldStatus::Same, None)
                    }
                    Some(old) => (
                        fmt_stat_value(i, old),
                        FieldStatus::Conflict,
                        Some(FieldEdit::MaxStat { attr: i, value: v }),
                    ),
                };
                self.fields.push(FieldDiff {
                    label: format!("{}上限", LABELS[i]),
                    local,
                    incoming: fmt_stat_value(i, v),
                    status,
                    overwrite: false,
                    edit,
                });
            }
        }
        for (slot, key) in ["inputNecklaceStat", "inputRingStat", "inputBootsStat"]
            .iter()
            .enumerate()
        {
            let Some(opts) = r[*key].as_array().filter(|a| !a.is_empty()) else {
                continue;
            };
            let label = SLOTS[slot + 3];
            let Some(&idx) = MAIN_OPTIONS[slot]
                .iter()
                .find(|&&i| opts.len() == 1 && opts[0] == ATTRS[i])
            else {
                self.notes.push(format!("{label}主属性多选或不支持"));
                continue;
            };
            let name = ATTRS[idx];
            let (local, status, edit) = match &p.main_stats[slot] {
                None => (
                    "—".to_owned(),
                    FieldStatus::Fill,
                    Some(FieldEdit::MainStat {
                        slot,
                        attr: name.to_owned(),
                    }),
                ),
                Some(old) if old == name => (fmt_main_stat(old), FieldStatus::Same, None),
                Some(old) => (
                    fmt_main_stat(old),
                    FieldStatus::Conflict,
                    Some(FieldEdit::MainStat {
                        slot,
                        attr: name.to_owned(),
                    }),
                ),
            };
            self.fields.push(FieldDiff {
                label: format!("{label}主属性"),
                local,
                incoming: fmt_main_stat(name),
                status,
                overwrite: false,
                edit,
            });
        }
        let groups: Vec<&Value> = match r["inputSets"].as_array().filter(|a| !a.is_empty()) {
            Some(groups) => groups.iter().collect(),
            None => ["inputSetsOne", "inputSetsTwo", "inputSetsThree"]
                .map(|k| &r[k])
                .to_vec(),
        };
        let mut sets = Vec::new();
        for group in groups {
            let Some(g) = group.as_array().filter(|g| !g.is_empty()) else {
                continue;
            };
            if g.len() == 1
                && let Some(i) = set_index(&g[0])
            {
                if gear::single_effect_set(i) && sets.contains(&i) {
                    self.notes
                        .push(format!("{}套不可叠加，已忽略重复项", SETS[i].1));
                } else {
                    sets.push(i);
                }
            } else {
                self.notes.push("跳过多选或未知套装组".into());
            }
        }
        let mut excludes = Vec::new();
        let mut unknown_exclude = false;
        for entry in r["inputExcludeSet"].as_array().into_iter().flatten() {
            if let Some(i) = set_index(entry) {
                excludes.push(i);
            } else {
                unknown_exclude = true;
            }
        }
        if unknown_exclude {
            self.notes.push("跳过未知排除套装".into());
        }
        let contains =
            |list: &[String], i: usize| list.iter().any(|s| s == SETS[i].0 || s == SETS[i].1);
        if !sets.is_empty() {
            let keys: Vec<_> = sets.iter().map(|&i| SETS[i].0.to_owned()).collect();
            let mut normalized = sets.clone();
            normalized.sort_unstable();
            if sets.iter().map(|&i| usize::from(SETS[i].2)).sum::<usize>() > 6
                || sets
                    .iter()
                    .any(|&i| contains(&p.excluded_sets, i) || excludes.contains(&i))
            {
                self.notes.push("指定套装冲突，已跳过".into());
            } else if p.sets.is_empty() {
                self.fields.push(FieldDiff {
                    label: "指定套装".into(),
                    local: "—".into(),
                    incoming: fmt_set_list(&keys),
                    status: FieldStatus::Fill,
                    overwrite: false,
                    edit: Some(FieldEdit::Sets { keys }),
                });
            } else if set_indices(&p.sets).as_deref() == Some(normalized.as_slice()) {
                self.fields.push(FieldDiff {
                    label: "指定套装".into(),
                    local: fmt_set_list(&p.sets),
                    incoming: fmt_set_list(&keys),
                    status: FieldStatus::Same,
                    overwrite: false,
                    edit: None,
                });
            } else {
                self.fields.push(FieldDiff {
                    label: "指定套装".into(),
                    local: fmt_set_list(&p.sets),
                    incoming: fmt_set_list(&keys),
                    status: FieldStatus::Conflict,
                    overwrite: false,
                    edit: Some(FieldEdit::Sets { keys }),
                });
            }
        }
        for i in excludes {
            if contains(&p.sets, i) || sets.contains(&i) || p.tags.contains(&gear::Tag::Prefer(i)) {
                self.notes
                    .push(format!("跳过冲突的排除套装：{}", SETS[i].1));
            } else if !contains(&p.excluded_sets, i) {
                self.fields.push(FieldDiff {
                    label: "排除套装".into(),
                    local: "—".into(),
                    incoming: SETS[i].1.to_owned(),
                    status: FieldStatus::Fill,
                    overwrite: false,
                    edit: Some(FieldEdit::AddExcludeSet {
                        key: SETS[i].0.to_owned(),
                    }),
                });
            }
        }
        let restricted = r["excludeFilter"].as_array().is_some_and(|a| !a.is_empty())
            || r["inputKeepCurrentItems"] == true
            || r["inputAllowLockedItems"] == false;
        for (key, label, old_val) in [
            ("inputAllowEquippedItems", "允许借装", p.include_equipped),
            ("inputPredictReforges", "模拟重铸", p.assume_reforge),
        ] {
            let Some(v) = r[key].as_bool() else {
                continue;
            };
            if key == "inputAllowEquippedItems" && v && old_val != v && restricted {
                self.notes.push("借装有限制，不自动放宽借装范围".into());
                continue;
            }
            let edit = if key == "inputAllowEquippedItems" {
                FieldEdit::IncludeEquipped { value: v }
            } else {
                FieldEdit::AssumeReforge { value: v }
            };
            if old_val == v {
                self.fields.push(FieldDiff {
                    label: label.into(),
                    local: fmt_bool(old_val),
                    incoming: fmt_bool(v),
                    status: FieldStatus::Same,
                    overwrite: false,
                    edit: None,
                });
            } else if current.is_some() {
                self.fields.push(FieldDiff {
                    label: label.into(),
                    local: fmt_bool(old_val),
                    incoming: fmt_bool(v),
                    status: FieldStatus::Conflict,
                    overwrite: false,
                    edit: Some(edit),
                });
            } else {
                self.fields.push(FieldDiff {
                    label: label.into(),
                    local: fmt_bool(old_val),
                    incoming: fmt_bool(v),
                    status: FieldStatus::Fill,
                    overwrite: false,
                    edit: Some(edit),
                });
            }
        }
        if r.as_object().is_some_and(|obj| {
            obj.iter().any(|(k, v)| {
                (k.ends_with("Priority") && v.as_i64().is_some_and(|n| n != 0))
                    || (k == "inputOrderedHeroPriority"
                        && (*v == true || v.as_i64().is_some_and(|n| n != 0)))
            })
        }) {
            self.notes.push("优先级不等于属性权重，未转换".into());
        }
        if r["inputKeepCurrentItems"] == true {
            self.notes
                .push("固定沿用当前装备不等同于借装筛选，未转换".into());
        }
        if r["inputAllowLockedItems"] == false {
            self.notes.push("锁定装备过滤不受支持".into());
        }
        if r["inputOnlyMaxedGear"] == true {
            self.notes.push("仅使用满强化装备的过滤不受支持".into());
        }
        if r.as_object().is_some_and(|obj| {
            obj.iter().any(|(k, v)| {
                (k.starts_with("inputMin")
                    || k.starts_with("inputMax")
                    || k.ends_with("MinLimit")
                    || k.ends_with("MaxLimit"))
                    && !is_supported_stat_limit_key(k)
                    && is_active_limit(v)
            })
        }) {
            self.notes
                .push("评分、战斗结果及装备数量限制不受支持".into());
        }
        if r["excludeFilter"].as_array().is_some_and(|a| !a.is_empty()) {
            self.notes.push("不导入借装排除名单".into());
        }
        self.selected = self.write_count() > 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fribbels_merge_never_forces_alternatives_or_overwrites_local_values() {
        let mut old = HeroPref::default();
        old.minimum[3] = 240.;
        old.weights[3] = 7;
        let r = json!({"inputSpdMinLimit":270,"inputSpdMaxLimit":210,"inputCrMaxLimit":2147483647,"inputSets":[["SpeedSet"],["HealthSet","HitSet"],[]],"inputNecklaceStat":["Defense","Health"],"inputRingStat":["HealthPercent"],"inputBootsStat":["Speed"],"inputSpdPriority":3,"inputAllowEquippedItems":true});
        let mut row = Row::skipped("测试", "", "");
        row.merge(&r, Some(&old));
        let pref = row.build_pref().unwrap();
        assert_eq!(pref.minimum[3], 240.);
        assert_eq!(pref.weights[3], 7);
        assert!(!pref.include_equipped);
        assert_eq!(pref.maximum, [None; 9]);
        assert_eq!(pref.sets, ["SpeedSet"]);
        assert_eq!(
            pref.main_stats,
            [None, Some("HealthPercent".into()), Some("Speed".into())]
        );
        // 速度下限/上限构成无效区间被跳过，仅「允许借装」列为冲突项。
        assert_eq!(row.conflict_count(), 1);
        let mut again = Row::skipped("测试", "", "");
        again.merge(&r, Some(&pref));
        assert_eq!(again.fill_count(), 0);
        assert_eq!(again.write_count(), 0);
    }

    #[test]
    fn fribbels_limit_parsing_and_unsupported_detection_avoid_false_positives() {
        // 默认占位 0 / 2147483647 不应触发「评分、战斗结果及装备数量限制不受支持」误报；
        // 字符串与浮点数值应正常解析，bool 优先级与未知排除套装应准确提示。
        let defaults = json!({
            "inputSpdMinLimit": "250",
            "inputAtkMinLimit": 3500.0,
            "inputMinCpLimit": 0,
            "inputMaxCpLimit": 2147483647,
            "inputMinEhpLimit": null,
            "inputCpMaxLimit": 2147483647,
            "inputOrderedHeroPriority": true,
            "inputExcludeSet": ["UnknownSet"],
            "inputSets": [["CriticalSet"], ["SpeedSet"]]
        });
        let local = HeroPref {
            sets: vec!["速度".into(), "暴击".into()],
            ..Default::default()
        };
        let mut row = Row::skipped("测试", "", "");
        row.merge(&defaults, Some(&local));
        let pref = row.build_pref().unwrap();
        assert_eq!(pref.minimum[3], 250.);
        assert_eq!(pref.minimum[0], 3500.);
        assert!(!row.notes.iter().any(|n| n.contains("评分、战斗结果")));
        assert!(
            !row.fields
                .iter()
                .any(|f| f.label == "指定套装" && f.status == FieldStatus::Conflict)
        );
        assert!(row.notes.iter().any(|n| n.contains("优先级不等于属性权重")));
        assert!(row.notes.iter().any(|n| n.contains("未知排除套装")));

        let active_unsupported = json!({
            "inputMinCpLimit": 120000,
            "inputDefMinLimit": -10
        });
        let mut row2 = Row::skipped("测试2", "", "");
        row2.merge(&active_unsupported, None);
        assert!(row2.notes.iter().any(|n| n.contains("评分、战斗结果")));
        assert!(row2.notes.iter().any(|n| n.contains("防御下限无效")));
    }

    #[test]
    #[ignore = "只读本机 Fribbels 和当前档案；仅在独立临时目录验证偏好写回"]
    fn fribbels_local_roundtrip() {
        let input = gear::sync::fribbels_autosave().expect("找不到本机自动存档");
        let root = crate::app::default_profile_path()
            .parent()
            .unwrap()
            .to_owned();
        let dir = std::env::temp_dir().join(format!(
            "e7-pref-import-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let vault = root.join("gear-vault");
        let key: String =
            serde_json::from_slice(&std::fs::read(vault.join("active.json")).unwrap()).unwrap();
        assert!(key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit()));
        let catalog = Catalog::embedded().unwrap();
        let snapshot = gear::vault::Snapshot::read_without_local(
            &vault.join(format!("{key}.json")),
            &dir,
            &catalog,
        )
        .unwrap();
        let inv = snapshot.inventory.as_ref().unwrap();
        let scope = snapshot.preference_scope();
        let temp = dir.join("hero-prefs.json");
        let orig = root.join("hero-prefs.json");
        if orig.exists() {
            std::fs::copy(orig, &temp).unwrap();
        }
        let mut store = HeroPrefStore::load_from(temp.clone());
        assert!(store.load_error.is_none());
        store.migrate_scope(&key, &scope).unwrap();
        let old = store.snapshot();
        let preview =
            Preview::read(Path::new(&input), &catalog, inv, scope.clone(), old.clone()).unwrap();
        eprintln!("无请求 {} · 兼容补录 {:?}", preview.empty, preview.counts());
        for row in &preview.rows {
            eprintln!(
                "{}: write={} conflict={} / {:?}",
                row.name,
                row.write_count(),
                row.conflict_count(),
                row.notes
            );
        }
        assert!(preview.apply(&mut store, "其他档案", inv.key()).is_err());
        assert!(preview.apply(&mut store, &scope, inv.key()).unwrap());
        let fresh = HeroPrefStore::load_from(temp);
        assert_eq!(fresh.snapshot(), store.snapshot());
        for (k, v) in old.iter() {
            if !preview.rows.iter().any(|r| r.key == *k && r.selected) {
                assert_eq!(fresh.get(k), Some(v));
            }
        }
        let again =
            Preview::read(Path::new(&input), &catalog, inv, scope, fresh.snapshot()).unwrap();
        assert_eq!(again.counts(), (0, 0));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
