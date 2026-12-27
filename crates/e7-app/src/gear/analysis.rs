//! 以导出文件的面板与结果交叉验证。缺失的技能、主属性和重铸值不能补零参与排名。
use super::*;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Audit {
    #[serde(skip)]
    pub(super) quarantined: std::collections::HashSet<String>,
    #[serde(skip)]
    pub(super) recovered: std::collections::HashSet<String>,
    #[serde(skip)]
    pub(super) imported_artifacts: std::collections::HashSet<String>,
    #[serde(skip)]
    pub(super) imported_owners: Option<std::collections::HashSet<String>>,
    pub invalid_main: usize,
    pub invalid_other: usize,
    pub stored: usize,
    pub conflicts: usize,
    pub reforges: usize,
    pub modified: usize,
    pub panel_rows: usize,
    pub verified_skills: usize,
    pub skill_rows: usize,
}

#[derive(Clone, Debug)]
pub struct Skill {
    rate: f64,
    power: f64,
    hp: f64,
    def: f64,
    speed: f64,
    bonus: f64,
    pen: f64,
    cd: f64,
    extra: [f64; 3],
    single: bool,
    pub crit: bool,
}

fn bounded(v: &Value, max: f64) -> Option<f64> {
    v.as_f64().filter(|n| (0.0..=max).contains(n))
}
fn read_stats(v: &Value) -> Option<Stats> {
    let mut stats = [0.; 9];
    for (i, k) in ["atk", "hp", "def", "spd", "cr", "cd", "eff", "res"]
        .iter()
        .enumerate()
    {
        stats[i] = bounded(&v[*k], 1e6)?;
    }
    (stats[0] > 0. && stats[1] > 0.).then_some(stats)
}
// 仅用于复核导出的面板，不替换配装基准，也不据此启用技能伤害。
#[derive(Clone, Debug, Default)]
pub(super) struct ExportBase {
    five_star: bool,
    aei: Option<[f64; 12]>,
}

impl ExportBase {
    pub(super) fn read(row: &Value) -> Self {
        // Fribbels 旧档仅存 stars，使用对应星级的满级满觉醒模板。
        let stars = row["stars"].as_u64();
        if !matches!(stars, Some(5 | 6))
            || row.get("awakening").is_some_and(|v| v.as_u64() != stars)
            || row
                .get("level")
                .is_some_and(|v| v.as_u64() != stars.map(|s| s * 10))
        {
            return Self::default();
        }
        Self {
            five_star: stars == Some(5),
            aei: Self::read_aei(row),
        }
    }

    fn read_aei(row: &Value) -> Option<[f64; 12]> {
        let mut values = [0.; 12];
        for (key, dest) in [
            "aeiAtk",
            "aeiHp",
            "aeiDef",
            "aeiSpeed",
            "aeiCr",
            "aeiCd",
            "aeiEff",
            "aeiRes",
            "aeiAtkPercent",
            "aeiHpPercent",
            "aeiDefPercent",
        ]
        .into_iter()
        .zip(&mut values)
        {
            *dest = bounded(&row[key], 1e6)?;
        }
        values.iter().any(|n| *n > 0.).then_some(values)
    }

    fn five_star_hero(&self, hero: &Hero) -> Option<Hero> {
        if !self.five_star {
            return None;
        }
        static BASES: std::sync::OnceLock<HashMap<String, (Stats, Stats)>> =
            std::sync::OnceLock::new();
        let bases = BASES.get_or_init(|| {
            let Ok(data) =
                catalog::inflate(include_bytes!("../../../../assets/hero-supplement.json.gz"))
            else {
                return HashMap::new();
            };
            data.as_object()
                .into_iter()
                .flat_map(|rows| rows.values())
                .filter_map(|row| {
                    let status = &row["calculatedStatus"]["lv50FiveStarFullyAwakened"];
                    let base = catalog::numbers(
                        status,
                        ["atk", "hp", "def", "spd", "chc", "chd", "eff", "efr", "dac"],
                        false,
                    )
                    .ok()?;
                    let mut passive = [0.; 9];
                    for (i, key) in [
                        "bonusMaxAtkPercent",
                        "bonusMaxHpPercent",
                        "bonusMaxDefPercent",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        passive[i] = status[key].as_f64().unwrap_or_default();
                    }
                    Some((row["code"].as_str()?.to_owned(), (base, passive)))
                })
                .collect()
        });
        let &(base, passive) = bases.get(&hero.id)?;
        Some(Hero {
            base,
            passive,
            ..hero.clone()
        })
    }
}

impl Skill {
    pub fn damage(&self, s: Stats, defense: u32, penetration: bool, torrents: u8) -> f64 {
        let rate = self.rate * s[0] + self.hp * s[1] + self.def * s[2];
        let hit = if self.crit {
            s[5].min(350.) / 100. + self.cd
        } else {
            1.
        };
        let armor =
            defense as f64 * (1. - self.pen) * if penetration && self.single { 0.85 } else { 1. };
        let extra = (self.extra[0] * s[0] + self.extra[1] * s[1] + self.extra[2] * s[2]) * 1.871
            / (1. + defense as f64 / 1000.);
        (rate
            * 1.871
            * self.power
            * (1. + self.bonus + self.speed * s[3])
            * hit
            * (1. + 0.1 * torrents as f64)
            / (1. + armor / 300.)
            + extra)
            .floor()
    }
    fn verified(row: &Value, i: usize) -> Option<Self> {
        let stats = read_stats(row)?;
        let reference = bounded(&row[format!("s{}", i + 1)], 1e9).filter(|n| *n > 0.)?;
        let label = format!("S{}", i + 1);
        let skill = row["skills"][&label].as_array()?.first()?;
        let mode = skill["name"].as_str()?.strip_prefix(&label)?;
        if !matches!(mode, " crit" | " normal") {
            return None;
        }
        let targets = skill["targets"].as_u64().filter(|n| *n > 0)?;
        let number = |k: &str| bounded(&skill[k], 100.);
        let formula = Self {
            rate: number("rate")? + number("selfAtkScaling")?,
            power: number("pow")?,
            hp: number("selfHpScaling")?,
            def: number("selfDefScaling")?,
            speed: number("selfSpdScaling")?,
            bonus: number("increasedValue")?,
            pen: bounded(&skill["penetration"], 1.)?,
            cd: number("cdmgIncrease")?,
            extra: [
                number("extraSelfAtkScaling")?,
                number("extraSelfHpScaling")?,
                number("extraSelfDefScaling")?,
            ],
            single: targets == 1,
            crit: mode == " crit",
        };
        let eq = row["equipment"].as_object()?;
        if eq.len() != 6
            || !SLOT_KEYS
                .iter()
                .all(|slot| eq.get(*slot).is_some_and(|e| e["set"].is_string()))
        {
            return None;
        }
        let count = |name: &str| eq.values().filter(|e| e["set"] == name).count();
        let value = formula.damage(
            stats,
            1500,
            count("PenetrationSet") >= 2,
            (count("TorrentSet") / 2) as u8,
        );
        ((value - reference).abs() <= 2. && value > 0.).then_some(formula)
    }
}
impl Worn {
    pub(super) fn read_skills(hero: &Value) -> [Option<Skill>; 3] {
        std::array::from_fn(|i| Skill::verified(hero, i))
    }
    pub fn skill(&self, index: u8) -> Option<&Skill> {
        self.skills.get(index.checked_sub(1)? as usize)?.as_ref()
    }
}
impl Piece {
    pub(super) fn reforge_values(
        value: &Value,
        main: &GearStat,
        subs: &[GearStat],
    ) -> Option<Vec<f64>> {
        if value["level"] != 85
            || value["enhance"] != 15
            || !(value["reforgeable"] == 1 || value["reforgeable"] == true)
            || subs.len() != 4
        {
            return None;
        }
        let data = &value["reforgedStats"];
        if data["mainType"] != ATTRS[main.key()] {
            return None;
        }
        let result = std::iter::once(main)
            .chain(subs)
            .enumerate()
            .map(|(i, stat)| {
                let key = if i == 0 {
                    "mainValue"
                } else {
                    ATTRS[stat.key()]
                };
                bounded(&data[key], 10000.).filter(|n| *n >= stat.amount)
            })
            .collect::<Option<Vec<_>>>()?;
        (result[0] > main.amount).then_some(result)
    }
    pub fn potential(&self) -> String {
        let mut lines = vec![format!(
            "{} · 当前 {} 分",
            SLOTS[self.slot],
            self.equipment_score()
        )];
        if let Some(values) = &self.reforge {
            let mut projected = self.clone();
            for (stat, value) in std::iter::once(&mut projected.main)
                .chain(&mut projected.subs)
                .zip(values)
            {
                if *value > stat.amount {
                    let old = stat.to_string();
                    stat.amount = *value;
                    lines.push(format!(
                        "{old} → {value}{}",
                        if stat.percent { "%" } else { "" }
                    ));
                }
            }
            lines.push(format!(
                "重铸预测 {} 分 · 未计入当前面板",
                projected.equipment_score()
            ));
        }
        for (i, stat) in self.subs.iter().enumerate() {
            if self.mods & (1 << i) != 0 {
                lines.push(format!("已改造 · {stat}"));
            }
        }
        lines.join("\n")
    }

    pub fn reforge_preview(&self) -> Option<String> {
        let values = self.reforge.as_ref()?;
        let mut projected = self.clone();
        let mut lines = Vec::new();
        for (stat, value) in std::iter::once(&mut projected.main)
            .chain(&mut projected.subs)
            .zip(values)
        {
            if *value > stat.amount {
                let old = stat.to_string();
                stat.amount = *value;
                lines.push(format!(
                    "{old} → {value}{}",
                    if stat.percent { "%" } else { "" }
                ));
            }
        }
        lines.push(format!(
            "重铸预测 {} 分 · 未计入当前面板",
            projected.equipment_score()
        ));
        Some(lines.join("\n"))
    }
}
impl Inventory {
    pub fn changes(&self, old: &Self) -> Option<String> {
        if self.path != old.path
            || self.audit.invalid_other > 0
            || old.audit.invalid_other > 0
            || self.audit.invalid_main != old.audit.invalid_main
        {
            return None;
        }
        let before: HashMap<_, _> = old
            .items
            .iter()
            .filter(|p| p.stable)
            .map(|p| (&p.id, p))
            .collect();
        if before.len() != old.items.len() || !self.items.iter().all(|p| p.stable) {
            return None;
        }
        let (mut matched, mut up, mut change) = (0, 0, 0);
        for item in &self.items {
            let Some(other) = before.get(&item.id) else {
                continue;
            };
            if item.slot != other.slot || item.set != other.set {
                return None;
            }
            matched += 1;
            if item.enhance > other.enhance || item.level > other.level {
                up += 1;
            } else if item.values != other.values || item.mods != other.mods {
                change += 1;
            }
        }
        if matched == 0 {
            return None;
        }
        Some(format!(
            "新增 {} · 强化/重铸 {up} · 词条变化 {change} · 未再出现 {}",
            self.items.len() - matched,
            before.len() - matched
        ))
    }
    pub fn audit_report(&self, catalog: &Catalog) -> Value {
        let mut checked = 0;
        let mut consistent = 0;
        let mut differences = [0; 8];
        let mut projected = 0;
        let mut affected = Vec::new();
        let mut verified = Vec::new();
        let mut eligible_skills = 0;
        for hero in catalog.heroes.values() {
            let Some(record) = Worn::for_hero(&self.worn, hero) else {
                continue;
            };
            let Some(reference) = record.panel else {
                continue;
            };
            let Some(plan) = self.current_build(hero) else {
                continue;
            };
            checked += 1;
            let mut good = true;
            for i in 0..8 {
                let actual = plan.stats[i] + plan.overflow.amount(i);
                if (actual - reference[i]).abs() > 1.01 {
                    differences[i] += 1;
                    good = false;
                }
            }
            if !good {
                let status = self.panel_status(hero, Some(&plan));
                projected += usize::from(status.ends_with("重铸预测一致"));
                affected.push(json!({"code":hero.id,"status":status,"difference":(0..8).map(|i| (plan.stats[i]+plan.overflow.amount(i)-reference[i]).round() as i32).collect::<Vec<_>>() }));
            } else {
                let numbers: Vec<_> = record
                    .skills
                    .iter()
                    .enumerate()
                    .filter_map(|(i, skill)| {
                        skill.as_ref().and_then(|_| {
                            self.verified(hero, Some(&plan), i as u8 + 1).map(|_| i + 1)
                        })
                    })
                    .collect();
                eligible_skills += numbers.len();
                if !numbers.is_empty() {
                    verified.push(json!({"code":hero.id,"skills":numbers}));
                }
            }
            consistent += usize::from(good);
        }
        json!({"verified":verified,"projected_matches":projected,"differences":affected,"eligible_skills":eligible_skills,"heroes":self.worn.len(),"items":self.items.len(),"skipped":self.skipped,"audit":self.audit,"panels_checked":checked,"panels_within_one":consistent,"attributes":&LABELS[..8],"different_by_more_than_one":differences,"local_override":self.last_saved().is_some()})
    }
}
pub(super) fn panel(hero: &Value) -> Option<Stats> {
    read_stats(hero)
}

impl Inventory {
    pub fn panel_status(&self, hero: &Hero, plan: Option<&Build>) -> &'static str {
        let Some((record, reference)) =
            Worn::for_hero(&self.worn, hero).and_then(|r| Some((r, r.panel?)))
        else {
            return "缺导出面板";
        };
        let Some(plan) = plan else {
            return "穿戴不完整";
        };
        let close = |stats: Stats, overflow: Overflow| {
            (0..8).all(|i| (stats[i] + overflow.amount(i) - reference[i]).abs() <= 1.01)
        };
        if self.last_saved().is_some() {
            return "本地配装已覆盖";
        }
        if close(plan.stats, plan.overflow) {
            return "面板一致";
        }
        let mut pieces = plan.pieces.clone();
        for p in &mut pieces {
            if let Some(values) = &p.reforge {
                for (stat, n) in std::iter::once(&p.main).chain(&p.subs).zip(values) {
                    p.values[stat.key()] = *n;
                }
            }
        }
        if Goal::default()
            .preview_panel(hero, Some(self), &pieces)
            .is_ok_and(|(s, o)| close(s, o))
        {
            return "重铸预测一致";
        }
        let export = &record.export_base;
        let five = export.five_star_hero(hero);
        let base = match five.as_ref() {
            Some(base) => base,
            None if !export.five_star && export.aei.is_some() => hero,
            _ => return "面板有差异",
        };
        let matches_export = |gear: &[Piece]| {
            if let Some(values) = export.aei {
                let (stats, overflow) = solver::export_panel(base, gear, values);
                close(stats, overflow)
            } else {
                Goal::default()
                    .preview_panel(base, Some(self), gear)
                    .is_ok_and(|(s, o)| close(s, o))
            }
        };
        if matches_export(&plan.pieces) {
            return if five.is_some() {
                "五星满觉醒模板一致"
            } else {
                "导出附件合计一致"
            };
        }
        if pieces.iter().any(|p| p.reforge.is_some()) && matches_export(&pieces) {
            return if five.is_some() {
                "五星满觉醒模板与重铸预测一致"
            } else {
                "导出附件合计与重铸预测一致"
            };
        }
        "面板有差异"
    }
    pub fn verified<'a>(
        &'a self,
        hero: &Hero,
        plan: Option<&Build>,
        number: u8,
    ) -> Option<&'a Skill> {
        let record = Worn::for_hero(&self.worn, hero)?;
        let skill = record.skill(number)?;
        let worn = plan?;
        if worn.pieces.len() != 6
            || worn
                .pieces
                .iter()
                .any(|piece| record.equipment[piece.slot].as_ref() != Some(&piece.id))
        {
            return None;
        }
        (self.panel_status(hero, plan) == "面板一致").then_some(skill)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_uncorroborated_damage_and_non_attack_skills() {
        let mut row = json!({"atk":1000,"hp":10000,"def":800,"spd":150,"cr":100,"cd":200,"eff":0,"res":0,"s1":623,
            "skills":{"S1":[{"name":"S1 crit","pow":1,"rate":1,"targets":1,"selfAtkScaling":0,"selfDefScaling":0,"selfHpScaling":0,"selfSpdScaling":0,"increasedValue":0,"penetration":0,"cdmgIncrease":0,"extraSelfAtkScaling":0,"extraSelfHpScaling":0,"extraSelfDefScaling":0}]}});
        for slot in SLOT_KEYS {
            row["equipment"][slot] = json!({"set":"HealthSet"});
        }
        let formula = Skill::verified(&row, 0).unwrap();
        let stats = read_stats(&row).unwrap();
        assert_eq!(formula.damage(stats, 1500, false, 0), 623.);
        assert_eq!(formula.damage(stats, 0, false, 0), 3742.);
        assert!(formula.damage(stats, 1500, true, 0) > 623.);
        row["s1"] = json!(632);
        assert!(Skill::verified(&row, 0).is_none());
        row["s1"] = json!(623);
        row["skills"]["S1"][0]["name"] = json!("S1 heal");
        assert!(Skill::verified(&row, 0).is_none());
    }
    #[test]
    fn export_base_keeps_five_star_template_separate_from_six_star_catalog() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1022"];
        let export = ExportBase::read(&json!({"stars":5}));
        let five = export.five_star_hero(hero).unwrap();
        assert_eq!(five.base, [498., 4359., 610., 102., 15., 150., 0., 12., 3.]);
        assert_eq!(hero.base[0], 621.);
        for row in [
            json!({"rarity":5}),
            json!({"stars":5,"level":49}),
            json!({"stars":5,"awakening":4}),
            json!({"stars":6}),
        ] {
            assert!(ExportBase::read(&row).five_star_hero(hero).is_none());
        }
    }

    #[test]
    fn export_base_requires_complete_aei_and_applies_percent_before_flat() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1022"];
        let mut row = json!({"stars":6,"level":60,"awakening":6,
            "aeiAtk":12,"aeiHp":120,"aeiDef":15,"aeiSpeed":4,"aeiCr":12.8,
            "aeiCd":0,"aeiEff":18,"aeiRes":0,"aeiAtkPercent":0,"aeiHpPercent":10,"aeiDefPercent":0});
        let values = ExportBase::read(&row).aei.unwrap();
        let (stats, _) = solver::export_panel(hero, &[], values);
        assert_eq!(stats, [633., 6141., 817., 106., 27.8, 150., 18., 12., 3.]);
        for invalid in [json!(-1), json!(null), json!("12")] {
            row["aeiAtk"] = invalid;
            assert!(ExportBase::read(&row).aei.is_none());
        }
    }

    #[test]
    fn quarantine_bad_rows_and_keep_forecast_separate() {
        let mut piece = json!({"gear":"Weapon","ingameId":1,"set":"HealthSet","enhance":15,"level":85,"reforgeable":1,"main":{"type":"Attack","value":500},"substats":[{"type":"Speed","value":8,"modified":true},{"type":"HealthPercent","value":8},{"type":"AttackPercent","value":8},{"type":"Health","value":170}],"reforgedStats":{"mainType":"Attack","mainValue":525,"Speed":10,"HealthPercent":9,"AttackPercent":9,"Health":210}});
        let mut bad = piece.clone();
        bad["ingameId"] = json!(2);
        bad["main"]["value"] = json!(0);
        let doc = json!([piece, bad]);
        let inventory = Inventory::from_export(
            Path::new("test.json"),
            &serde_json::to_vec(&doc).unwrap(),
            &doc,
        )
        .unwrap()
        .unwrap();
        assert_eq!(inventory.audit.invalid_main, 1);
        assert_eq!(inventory.audit.reforges, 1);
        assert_eq!(inventory.items[0].values[3], 8.);
        assert!(inventory.items[0].potential().contains("已改造"));
        assert_eq!(inventory.items[0].values[3], 8.);
        let mut other = inventory.clone();
        other.items[0].level = 90;
        assert!(other.changes(&inventory).unwrap().contains("重铸 1"));
        other.items[0].stable = false;
        assert!(other.changes(&inventory).is_none());
        piece["reforgedStats"]["Speed"] = json!(1);
        assert!(Piece::parse(&piece, 0).unwrap().reforge.is_none());
    }
}
