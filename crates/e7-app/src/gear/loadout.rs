use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
struct Snapshot {
    owners: BTreeMap<String, String>,
    imprints: BTreeMap<String, ImprintChoice>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    accessories: BTreeMap<String, Accessories>,
    hero: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub(super) struct Local {
    #[serde(skip)]
    path: PathBuf,
    current: Snapshot,
    previous: Option<Snapshot>,
}

impl Local {
    fn check_for_write(&self) -> Result<fs::File, String> {
        let lock = e7_core::storage::lock_writer(&self.path.with_added_extension("lock"))
            .map_err(|e| e.to_string())?;
        if Self::read(self.path.clone())? != *self {
            return Err("本地配装已变更，请重新导入后再保存".into());
        }
        Ok(lock)
    }

    pub(super) fn load(bytes: &[u8]) -> Result<Self, String> {
        let path = crate::app::default_profile_path()
            .with_file_name("gear-loadouts")
            .join(format!("{:x}.json", Sha256::digest(bytes)));
        Self::read(path)
    }

    pub(super) fn empty_for_dir(dir: &Path, bytes: &[u8]) -> Self {
        Self {
            path: dir.join(format!("{:x}.json", Sha256::digest(bytes))),
            ..Self::default()
        }
    }

    fn read(path: PathBuf) -> Result<Self, String> {
        use std::io::Read;
        const MAX_LOADOUT_BYTES: u64 = 16 * 1024 * 1024;
        let mut local: Self = match fs::File::open(&path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(MAX_LOADOUT_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|error| format!("无法读取本地配装档：{error}"))?;
                if bytes.len() as u64 > MAX_LOADOUT_BYTES {
                    return Err("本地配装档超过 16 MiB 上限".into());
                }
                serde_json::from_slice(&bytes).map_err(|_| "本地配装档格式异常，未覆盖原档")?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(format!("无法读取本地配装档：{error}")),
        };
        local.path = path;
        Ok(local)
    }

    fn unit_key(hero: &Hero) -> String {
        match hero.instance.as_deref().filter(|id| !id.is_empty()) {
            Some(instance) => format!("{}#{instance}", hero.id),
            None => hero.id.clone(),
        }
    }

    fn record_key(record: &Worn) -> String {
        match record.instance.as_deref().filter(|id| !id.is_empty()) {
            Some(instance) => format!("{}#{instance}", record.hero),
            None => record.hero.clone(),
        }
    }

    fn has_scoped_entry(&self, hero_id: &str) -> bool {
        let prefix = format!("{hero_id}#");
        self.current.imprints.keys().any(|k| k.starts_with(&prefix))
            || self
                .current
                .accessories
                .keys()
                .any(|k| k.starts_with(&prefix))
    }

    fn legacy_key_applies(&self, worn: &[Worn], hero: &Hero) -> bool {
        if self.has_scoped_entry(&hero.id) {
            return false;
        }
        match hero.instance.as_deref().filter(|id| !id.is_empty()) {
            None => true,
            Some(instance) => Worn::instances(worn, hero)
                .next()
                .is_some_and(|first| first.instance.as_deref() == Some(instance)),
        }
    }

    pub(super) fn imprint(&self, worn: &[Worn], hero: &Hero) -> Option<ImprintChoice> {
        let key = Self::unit_key(hero);
        if let Some(choice) = self.current.imprints.get(&key).copied() {
            return Some(choice);
        }
        if hero.instance.is_none()
            && let Some(record) = Worn::for_hero(worn, hero)
            && let Some(choice) = self
                .current
                .imprints
                .get(&Self::record_key(record))
                .copied()
        {
            return Some(choice);
        }
        self.legacy_key_applies(worn, hero)
            .then(|| self.current.imprints.get(&hero.id).copied())
            .flatten()
    }

    pub(super) fn accessories<'a>(&'a self, worn: &[Worn], hero: &Hero) -> Option<&'a Accessories> {
        let key = Self::unit_key(hero);
        if let Some(value) = self.current.accessories.get(&key) {
            return Some(value);
        }
        if hero.instance.is_none()
            && let Some(record) = Worn::for_hero(worn, hero)
            && let Some(value) = self.current.accessories.get(&Self::record_key(record))
        {
            return Some(value);
        }
        self.legacy_key_applies(worn, hero)
            .then(|| self.current.accessories.get(&hero.id))
            .flatten()
    }
}

impl Inventory {
    pub(crate) fn key(&self) -> &str {
        self.local
            .path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
    }

    pub(crate) fn same_loadout(&self, other: &Self) -> bool {
        self.local == other.local
    }

    pub(crate) fn revision(&self) -> String {
        format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&self.local.current).expect("本地配装记录"))
        )
    }

    pub fn last_saved(&self) -> Option<&str> {
        (!self.local.current.hero.is_empty()).then_some(self.local.current.hero.as_str())
    }

    pub fn can_undo(&self) -> bool {
        self.local.previous.is_some()
    }

    fn check_snapshot(&self, snapshot: &Snapshot) -> Result<(), String> {
        let ids: std::collections::HashSet<_> = self.items.iter().map(|piece| &piece.id).collect();
        if ids
            .iter()
            .any(|id| !snapshot.owners.contains_key(*id) && !self.audit.recovered.contains(*id))
            || snapshot
                .owners
                .keys()
                .any(|id| !ids.contains(id) && !self.audit.quarantined.contains(id))
        {
            return Err("本地配装与装备清单不匹配，请重新导入".into());
        }
        Ok(())
    }

    pub(super) fn restore_owners(&mut self) -> Result<(), String> {
        if self.local.current.owners.is_empty() {
            return Ok(());
        }
        self.check_snapshot(&self.local.current)?;
        for piece in &mut self.items {
            // 旧配装没有新识别的装备，作为闲置件加入，避免覆盖已保存的槽位。
            piece.owner = self
                .local
                .current
                .owners
                .get(&piece.id)
                .cloned()
                .unwrap_or_default();
        }
        Ok(())
    }

    fn commit(&mut self, current: Snapshot, previous: Option<Snapshot>) -> Result<(), String> {
        self.check_snapshot(&current)?;
        let _lock = self.local.check_for_write()?;
        let next = Local {
            path: self.local.path.clone(),
            current,
            previous,
        };
        save_json(&next.path, &next)?;
        self.local = next;
        self.restore_owners()
    }

    pub(crate) fn library_plan(
        &self,
        hero: &Hero,
        plan: &Build,
        mut goal: Goal,
    ) -> Result<vault::Plan, String> {
        let mut records = self.worn.iter().filter(|entry| entry.matches(hero));
        let instance = records.next().and_then(|entry| entry.instance.clone());
        if records.next().is_some() || hero.instance.is_some() && hero.instance != instance {
            return Err("无法确定配装对应的英雄实例".into());
        }
        let mut pieces: [String; 6] = Default::default();
        for piece in &plan.pieces {
            let Some(slot) = pieces.get_mut(piece.slot).filter(|id| id.is_empty()) else {
                return Err("方案装备槽位重复或无效".into());
            };
            slot.clone_from(&piece.id);
        }
        if pieces.iter().any(String::is_empty) {
            return Err("方案装备不完整，请重新生成".into());
        }
        // 固化实际计算值；None 表示继承，空字符串才是明确卸下神器。
        // 重铸开关仅作配装页预览用，入库方案始终按未重铸原件计算面板。
        goal.assume_reforge = false;
        goal.accessories = plan.accessories.clone();
        goal.accessories.artifact.get_or_insert_with(String::new);
        goal.imprint = Some(plan.imprint.map(|bonus| bonus.choice).unwrap_or_default());
        goal.accessories.without_exclusive = goal.accessories.exclusive_value.is_none();
        let (stats, overflow) = goal
            .preview_panel(hero, Some(self), &plan.pieces)
            .unwrap_or((plan.stats, plan.overflow));
        goal.accessories.without_exclusive = false;
        Ok(vault::Plan {
            hero: hero.id.clone(),
            instance,
            pieces,
            stats: Some(stats),
            overflow,
            goal: Some(goal),
            role: vault::PlanRole::Primary,
            borrow_locked: false,
        })
    }

    pub(crate) fn roster_plans_with_heroes(
        &self,
        catalog: &Catalog,
        report: &roster::Report,
    ) -> Result<Vec<(Hero, vault::Plan)>, String> {
        if report.simulation || report.assigned.is_empty() {
            return Err("全图鉴模拟或空方案不可保存".into());
        }
        report
            .assigned
            .iter()
            .map(|entry| {
                let mut hero = catalog
                    .heroes
                    .get(&entry.hero)
                    .ok_or("英雄库已改变")?
                    .clone();
                hero.instance.clone_from(&entry.instance);
                let plan = self.library_plan(&hero, &entry.plan, entry.goal.clone())?;
                Ok((hero, plan))
            })
            .collect()
    }

    pub(crate) fn roster_plans(
        &self,
        catalog: &Catalog,
        report: &roster::Report,
    ) -> Result<Vec<vault::Plan>, String> {
        self.roster_plans_with_heroes(catalog, report)
            .map(|entries| entries.into_iter().map(|(_, plan)| plan).collect())
    }

    #[cfg(test)]
    pub(crate) fn set_local_path(&mut self, path: PathBuf) {
        self.local.path = path;
    }

    pub(super) fn local_imprint(&self, hero: &Hero) -> Option<ImprintChoice> {
        self.local.imprint(&self.worn, hero)
    }

    pub(super) fn local_accessories(&self, hero: &Hero) -> Option<&Accessories> {
        self.local.accessories(&self.worn, hero)
    }

    pub(crate) fn restore_to(&mut self, original: &Self) -> Result<(), String> {
        if self.local.path != original.local.path {
            return Err("配装来源已变更，无法回滚".into());
        }
        let _lock = self.local.check_for_write()?;
        save_json(&original.local.path, &original.local)?;
        self.local.clone_from(&original.local);
        self.restore_owners()
    }

    pub fn install_plans(&mut self, entries: &[(Hero, vault::Plan)]) -> Result<(), String> {
        if entries.is_empty() {
            return Err("没有可佩戴的配装方案".into());
        }
        let mut prepared = Vec::with_capacity(entries.len());
        let mut used_items = std::collections::HashSet::with_capacity(entries.len() * 6);
        let mut seen_units = std::collections::HashSet::with_capacity(entries.len());
        for (hero, plan) in entries {
            if !plan.complete() {
                return Err("方案装备不完整，无法佩戴".into());
            }
            if plan.hero != hero.id {
                return Err("方案与目标英雄不匹配".into());
            }
            if hero.instance.is_some() && plan.instance != hero.instance {
                return Err("方案与目标英雄实例不匹配".into());
            }
            let Some(record) = Worn::for_hero(&self.worn, hero) else {
                return Err("当前数据源未拥有该英雄，无法佩戴此方案".into());
            };
            if plan.instance.is_some() && plan.instance != record.instance {
                return Err("方案与目标英雄实例不匹配".into());
            }
            let owner = record
                .instance
                .as_deref()
                .unwrap_or(record.hero.as_str())
                .to_owned();
            if !seen_units.insert((hero.id.clone(), owner.clone())) {
                return Err("批量穿戴包含重复的英雄实例".into());
            }
            let mut indices = [0usize; 6];
            for (slot, id) in plan.pieces.iter().enumerate() {
                let Some(index) = self
                    .items
                    .iter()
                    .position(|piece| piece.id == *id && piece.slot == slot)
                else {
                    return Err("方案包含当前数据源中不存在的装备，未更换".into());
                };
                if !used_items.insert(index) {
                    return Err("批量穿戴方案之间存在装备冲突，未更换".into());
                }
                indices[slot] = index;
            }
            let goal = plan.saved_goal(hero, self);
            let accessories = goal.accessories.resolve(hero, Some(self))?;
            let imprint = goal.imprint.unwrap_or_else(|| {
                goal.selected_imprint(hero, Some(self))
                    .map(|bonus| bonus.choice)
                    .unwrap_or_default()
            });
            let scoped_key = Local::record_key(record);
            let first_key = Worn::instances(&self.worn, hero)
                .next()
                .map(Local::record_key);
            prepared.push((
                hero,
                record,
                owner,
                indices,
                scoped_key,
                first_key,
                imprint,
                accessories,
            ));
        }
        let mut before = self.local.current.clone();
        before.owners = self
            .items
            .iter()
            .map(|piece| (piece.id.clone(), piece.owner.clone()))
            .collect();
        let mut next = before.clone();
        // 先卸下本次批量穿戴涉及的全部英雄的原有装备，再统一分配新装备。
        for (hero, record, owner, _, _, _, _, _) in &prepared {
            for piece in &self.items {
                let belongs = piece.owner == *owner
                    || hero.matches_export(&piece.owner)
                    || record.owns(piece);
                if belongs {
                    next.owners.insert(piece.id.clone(), String::new());
                }
            }
        }
        for (hero, _, owner, indices, scoped_key, first_key, imprint, accessories) in prepared {
            for index in indices {
                next.owners
                    .insert(self.items[index].id.clone(), owner.clone());
            }
            let legacy_key = hero.id.clone();
            if scoped_key != legacy_key
                && let Some(first_key) = first_key
            {
                if let Some(saved_imprint) = next.imprints.remove(&legacy_key) {
                    next.imprints
                        .entry(first_key.clone())
                        .or_insert(saved_imprint);
                }
                if let Some(saved_accessories) = next.accessories.remove(&legacy_key) {
                    next.accessories
                        .entry(first_key)
                        .or_insert(saved_accessories);
                }
            }
            next.imprints.insert(scoped_key.clone(), imprint);
            next.accessories.insert(scoped_key, accessories);
            next.hero = hero.id.clone();
        }
        self.commit(next, Some(before))
    }

    pub fn install_plan(&mut self, hero: &Hero, plan: &vault::Plan) -> Result<(), String> {
        self.install_plans(&[(hero.clone(), plan.clone())])
    }

    pub fn undo_build(&mut self) -> Result<(), String> {
        let previous = self.local.previous.clone().ok_or("没有可撤销的配装")?;
        self.commit(previous, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inventory(copies: usize) -> Inventory {
        let items = (0..copies).flat_map(|copy| SLOT_KEYS.iter().enumerate().map(move |(index, slot)| {
            Piece::parse(&json!({"gear":slot,"rank":"Epic","set":"HealthSet","level":85,"enhance":15,
                "main":{"type":"HealthPercent","value":10},"substats":[{"type":"Speed","value":if copy == 0 {16} else {4}}]}),index + copy*6).unwrap()
        })).collect();
        Inventory {
            items,
            path: PathBuf::new(),
            skipped: 0,
            audit: Default::default(),
            local: Local::default(),
            worn: Worn::read(
                &json!({"heroes":[{"code":"c1001","id":"first"},{"code":"c1002","id":"second"}]}),
                &[],
            ),
        }
    }

    #[test]
    fn raw_equipment_owners_and_old_snapshots_respect_instance_assignments() {
        let mut doc = json!({
            "heroes":[{"code":"c1002","id":11},{"code":"c1002","id":12}],
            "items":[
                {"id":"a","ingameEquippedId":"11"},
                {"id":"b","ingameEquippedId":"undefined","p":12},
                {"id":"c","ingameEquippedId":"undefined"},
                {"id":"d","equippedById":"12","ingameEquippedId":"11"}
            ]
        });
        for item in doc["items"].as_array_mut().unwrap() {
            item["gear"] = json!("Weapon");
            item["level"] = json!(90);
            item["enhance"] = json!(15);
            item["set"] = json!("SpeedSet");
            item["main"] = json!({"type":"Attack","value":525});
            item["substats"] = json!([]);
        }
        doc["items"][1]["set"] = Value::Null;
        doc["items"][1]["f"] = json!("set_chase");
        let mut data = Inventory::parse_export_with_local(
            Path::new("test"),
            &[],
            &doc,
            Some(Local::default()),
        )
        .unwrap()
        .unwrap();
        let owners = |db: &Inventory| db.items.iter().map(|p| p.owner.clone()).collect::<Vec<_>>();
        assert_eq!(owners(&data), ["11", "12", "", "12"]);
        data.local.current.owners = BTreeMap::from([
            ("a".into(), "12".into()),
            ("c".into(), String::new()),
            ("d".into(), String::new()),
        ]);
        data.restore_owners().unwrap();
        assert_eq!(owners(&data), ["12", "", "", ""]);
        data.local.current.owners.remove("a");
        assert!(data.restore_owners().is_err());
    }

    #[test]
    fn borrowing_expands_candidates_without_overriding_panel_requirements() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let mut data = inventory(2);
        for p in &mut data.items[..6] {
            p.owner = "c1002".to_string();
        }
        for p in &mut data.items[6..] {
            p.owner = "c1001".to_string();
        }
        let mut goal = Goal {
            only_current: true,
            ..Default::default()
        };
        let top = solve(&data, hero, &goal).unwrap().remove(0);
        assert!(top.pieces.iter().all(|p| p.owner == "c1001"));
        goal.minimum[3] = top.stats[3] + 10.;
        assert!(solve(&data, hero, &goal).is_err());
        goal.include_equipped = true;
        goal.only_current = false;
        let plans = solve(&data, hero, &goal).unwrap();
        assert_eq!(plans[0].borrowed(hero, None), 6);
        assert!(plans.iter().all(|plan| plan.stats[3] >= goal.minimum[3]));
        goal.damage_skill = Some(1);
        assert!(solve(&data, hero, &goal).unwrap_err().contains("复核"));
    }

    #[test]
    fn priority_and_clean_constraints_never_reuse_items() {
        let catalog = Catalog::embedded().unwrap();
        let mut data = inventory(1);
        let request = roster::Request {
            priority: vec!["c1002".into()],
            ..Default::default()
        };
        let report = request.run(&catalog, &data).unwrap();
        assert_eq!(report.assigned.len(), 1);
        assert_eq!(report.assigned[0].hero, "c1002");
        assert_eq!(report.skipped[0].0, "c1001");
        let hero = &catalog.heroes["c1002"];
        let goal = Goal {
            strict: true,
            ..Default::default()
        };
        data.items[0] = Piece::parse(&json!({"gear":"Weapon","set":"HealthSet","level":85,"enhance":15,"main":{"type":"Attack","value":500},"substats":[{"type":"CriticalHitChancePercent","value":99}]}),0).unwrap();
        assert!(!goal.accepts(&data.items[0], hero, None));
        let mut goal = Goal {
            useful: Some([true; 9]),
            ..goal
        };
        assert!(goal.accepts(&data.items[0], hero, None));
        let plan = solve(&data, hero, &goal).unwrap().remove(0);
        assert_eq!(plan.stats[4], 100.);
        assert_eq!(plan.overflow.crit_rate, 14.);
        goal.maximum[4] = Some(100.);
        assert!(solve(&data, hero, &goal).is_err());
        assert_eq!(
            solve(&data, hero, &Goal::default()).unwrap()[0].overflow,
            plan.overflow
        );
    }

    #[test]
    fn accessory_preview_and_solver_share_the_same_panel() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1002"];
        let mut data = inventory(1);
        data.worn = Worn::read(
            &json!({"heroes":[{"code":"c1002","artifact":"efk01","artifactLevel":"0","exclusiveEquipment":{"equipCode":"exc100201","main":{"value":0.08}}}]}),
            &[],
        );
        let original = Goal::default();
        let before = solve(&data, hero, &original).unwrap().remove(0);
        assert_eq!(before.accessories.exclusive_value, Some(8));
        assert_eq!(
            before.accessories.item().unwrap().stats(1),
            [12.6, 106.4, 0.]
        );
        let mut goal = Goal::default();
        goal.accessories.level = Some(30);
        goal.accessories.exclusive_value = Some(16);
        let preview = goal
            .preview_stats(hero, Some(&data), Some(&before))
            .unwrap();
        assert_eq!(preview[0] - before.stats[0], 108.);
        assert_eq!(preview[1] - before.stats[1], 912.);
        assert_eq!(preview[6] - before.stats[6], 8.);
        goal.minimum[6] = preview[6];
        let after = solve(&data, hero, &goal).unwrap().remove(0);
        assert_eq!(after.stats, preview);
        assert_ne!(before.score, after.score);
        goal.accessories.exclusive_value = Some(17);
        assert!(solve(&data, hero, &goal).is_err());
        goal.accessories.exclusive_value = Some(8);
        assert!(solve(&data, hero, &goal).is_err());
        goal.accessories.level = Some(31);
        assert!(goal.preview_stats(hero, Some(&data), None).is_err());
        assert_eq!(
            solve(&data, hero, &original).unwrap()[0].stats,
            before.stats
        );
    }

    #[test]
    fn saves_reloads_and_undoes_whole_roster() {
        let catalog = Catalog::embedded().unwrap();
        let mut data = inventory(2);
        data.items[0].owner = "first".into();
        assert_eq!(
            Worn::wearer(&data.worn, &catalog, &data.items[0])
                .unwrap()
                .id,
            "c1001"
        );
        let path = std::env::temp_dir().join(format!(
            "e7-roster-test-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        data.local.path = path.clone();
        let mut goal = Goal::default();
        goal.accessories.artifact = Some("efk01".into());
        goal.accessories.level = Some(29);
        let request = roster::Request {
            goals: BTreeMap::from([("c1002".into(), goal)]),
            priority: vec!["c1002".into()],
            include_equipped: true,
            ..Default::default()
        };
        let hero = &catalog.heroes["c1002"];
        assert_eq!(
            solve(&data, hero, &Goal::default()).unwrap().len(),
            PLAN_LIMIT
        );
        let all_combinations = Goal {
            plan_limit: 50,
            ..Default::default()
        };
        assert_eq!(
            solve(&data, hero, &all_combinations).unwrap().len(),
            1 << 5 // 武器仅剩 1 件，其余 5 个部位各 2 件。
        );
        let report = request.run(&catalog, &data).unwrap();
        assert_eq!(report.assigned[0].plan.accessories.level, Some(29));
        assert_eq!(report.assigned.len(), 2);
        assert_eq!(report.assigned[0].plan.borrowed(hero, None), 1);
        let plans = data.roster_plans(&catalog, &report).unwrap();
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].goal.as_ref().unwrap().accessories.level, Some(29));
        assert_eq!(data.items[0].owner, "first");
        assert!(!path.exists());
        // 模拟旧版穿戴文件，保留其读取与撤销回归覆盖。
        let previous = Snapshot {
            owners: data
                .items
                .iter()
                .map(|p| (p.id.clone(), p.owner.clone()))
                .collect(),
            ..Default::default()
        };
        let mut current = Snapshot::default();
        for saved in plans {
            let goal = saved.goal.unwrap();
            current
                .imprints
                .insert(saved.hero.clone(), goal.imprint.unwrap());
            current
                .accessories
                .insert(saved.hero.clone(), goal.accessories);
            for piece in saved.pieces {
                current.owners.insert(piece, saved.hero.clone());
            }
        }
        data.commit(current, Some(previous)).unwrap();
        let mut reloaded = inventory(2);
        reloaded.local = Local::read(path.clone()).unwrap();
        reloaded.restore_owners().unwrap();
        for entry in report.assigned {
            let current = reloaded
                .current_build(&catalog.heroes[&entry.hero])
                .unwrap();
            assert_eq!(current.stats, entry.plan.stats);
            assert_eq!(
                current
                    .pieces
                    .iter()
                    .map(|piece| &piece.id)
                    .collect::<Vec<_>>(),
                entry
                    .plan
                    .pieces
                    .iter()
                    .map(|piece| &piece.id)
                    .collect::<Vec<_>>()
            );
        }
        reloaded.undo_build().unwrap();
        assert_eq!(
            Accessories::default()
                .resolve(hero, Some(&reloaded))
                .unwrap()
                .item()
                .map(|item| &item.code),
            None
        );
        assert_eq!(reloaded.items[0].owner, "first");
        assert!(
            reloaded.items[1..]
                .iter()
                .all(|piece| piece.owner.is_empty())
        );
        assert!(data.undo_build().is_err());
        fs::remove_file(path.with_added_extension("lock")).unwrap();
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn install_plan_equips_selected_gear_and_unassigns_old_gear() {
        let catalog = Catalog::embedded().unwrap();
        let mut data = inventory(2);
        let path =
            std::env::temp_dir().join(format!("e7-install-plan-{}.json", std::process::id()));
        data.local.path = path.clone();
        for (index, piece) in data.items.iter_mut().enumerate() {
            piece.owner = if index < 6 { "first" } else { "second" }.into();
        }
        let mut hero = catalog.heroes["c1001"].clone();
        hero.instance = Some("first".into());
        let target: [String; 6] = data.items[6..12]
            .iter()
            .map(|piece| piece.id.clone())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let plan = vault::Plan {
            hero: "c1001".into(),
            instance: Some("first".into()),
            pieces: target.clone(),
            stats: None,
            overflow: Default::default(),
            goal: Some(Goal::default()),
            role: vault::PlanRole::Primary,
            borrow_locked: false,
        };
        data.install_plan(&hero, &plan).unwrap();
        assert!(data.items[..6].iter().all(|piece| piece.owner.is_empty()));
        assert!(data.items[6..12].iter().all(|piece| piece.owner == "first"));
        assert_eq!(
            data.current_build(&hero)
                .unwrap()
                .pieces
                .iter()
                .map(|piece| piece.id.clone())
                .collect::<Vec<_>>(),
            target
        );
        data.undo_build().unwrap();
        assert!(data.items[..6].iter().all(|piece| piece.owner == "first"));
        assert!(
            data.items[6..12]
                .iter()
                .all(|piece| piece.owner == "second")
        );
        fs::remove_file(path.with_added_extension("lock")).unwrap();
        if path.exists() {
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn multi_copy_imprints_accessories_are_isolated_and_instance_checked() {
        let catalog = Catalog::embedded().unwrap();
        let path = std::env::temp_dir().join(format!(
            "e7-multi-copy-iso-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut data = inventory(2);
        data.local.path = path.clone();
        data.worn = Worn::read(
            &json!({"heroes":[
                {"code":"c1123","id":"unit-1","artifact":"efh15","artifactLevel":15,"exclusiveEquipment":"exc112303","exclusiveValue":14},
                {"code":"c1123","id":"unit-2"}
            ]}),
            &[],
        );
        let mut unit1 = catalog.heroes["c1123"].clone();
        unit1.instance = Some("unit-1".into());
        let mut unit2 = catalog.heroes["c1123"].clone();
        unit2.instance = Some("unit-2".into());
        let p1: [String; 6] = data.items[0..6]
            .iter()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let p2: [String; 6] = data.items[6..12]
            .iter()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let plan1 = vault::Plan {
            hero: "c1123".into(),
            instance: Some("unit-1".into()),
            pieces: p1,
            stats: None,
            overflow: Default::default(),
            goal: Some(Goal {
                imprint: Some(ImprintChoice {
                    team: true,
                    grade: 7,
                }),
                accessories: Accessories {
                    artifact: Some("efh15".into()),
                    level: Some(15),
                    exclusive_value: Some(14),
                    ..Default::default()
                },
                ..Default::default()
            }),
            role: vault::PlanRole::Primary,
            borrow_locked: false,
        };
        let plan2 = vault::Plan {
            hero: "c1123".into(),
            instance: Some("unit-2".into()),
            pieces: p2,
            stats: None,
            overflow: Default::default(),
            goal: Some(Goal {
                imprint: Some(ImprintChoice::default()),
                accessories: Accessories {
                    artifact: Some(String::new()),
                    level: None,
                    exclusive_value: None,
                    ..Default::default()
                },
                ..Default::default()
            }),
            role: vault::PlanRole::Primary,
            borrow_locked: false,
        };
        // Mismatched instance must fail.
        assert!(data.install_plan(&unit2, &plan1).is_err());
        // Legacy key belongs to unit-1, NOT unit-2.
        data.local.current.imprints.insert(
            "c1123".into(),
            ImprintChoice {
                team: true,
                grade: 7,
            },
        );
        data.local.current.accessories.insert(
            "c1123".into(),
            Accessories {
                artifact: Some("efh15".into()),
                level: Some(15),
                exclusive_value: Some(14),
                ..Default::default()
            },
        );
        save_json(&path, &data.local).unwrap();
        assert!(Accessories::default().resolve(&unit2, Some(&data)).is_ok());
        assert_eq!(
            Accessories::default()
                .resolve(&unit2, Some(&data))
                .unwrap()
                .artifact,
            None
        );
        // Installing unit-2 migrates legacy key to unit-1 and keeps unit-1's settings intact.
        data.install_plan(&unit2, &plan2).unwrap();
        assert_eq!(
            Accessories::default()
                .resolve(&unit1, Some(&data))
                .unwrap()
                .exclusive_value,
            Some(14)
        );
        assert_eq!(
            Accessories::default()
                .resolve(&unit2, Some(&data))
                .unwrap()
                .artifact,
            None
        );
        // restore_to preserves original previous snapshot.
        let before = data.clone();
        data.install_plan(&unit1, &plan1).unwrap();
        data.restore_to(&before).unwrap();
        assert_eq!(data.local.previous, before.local.previous);
        assert_eq!(data.local.current, before.local.current);
        let mut concurrent = data.clone();
        concurrent.install_plan(&unit1, &plan1).unwrap();
        let committed = fs::read(&path).unwrap();
        assert!(data.restore_to(&before).is_err());
        assert_eq!(fs::read(&path).unwrap(), committed);
        let _ = fs::remove_file(path.with_added_extension("lock"));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn roster_supports_explicit_multi_copy_instance() {
        let catalog = Catalog::embedded().unwrap();
        let mut data = inventory(1);
        data.worn = Worn::read(
            &json!({"heroes":[
                {"code":"c1123","id":"unit-1"},
                {"code":"c1123","id":"unit-2"}
            ]}),
            &[],
        );
        // Without instance, multi-copy hero is skipped.
        let skipped_report = roster::Request {
            priority: vec!["c1123".into()],
            ..Default::default()
        }
        .run(&catalog, &data)
        .unwrap();
        assert!(skipped_report.assigned.is_empty());
        assert_eq!(skipped_report.skipped[0].0, "c1123");
        // With explicit instance, multi-copy hero is solved and saved with that instance.
        let report = roster::Request {
            priority: vec!["c1123".into()],
            instances: BTreeMap::from([("c1123".into(), "unit-1".into())]),
            ..Default::default()
        }
        .run(&catalog, &data)
        .unwrap();
        assert_eq!(report.assigned.len(), 1);
        assert_eq!(report.assigned[0].instance.as_deref(), Some("unit-1"));
        let plans = data.roster_plans(&catalog, &report).unwrap();
        assert_eq!(plans[0].instance.as_deref(), Some("unit-1"));
    }

    #[test]
    fn repeated_roster_search_keeps_the_same_disjoint_assignments() {
        let catalog = Catalog::embedded().unwrap();
        let mut data = inventory(8);
        // 同一批装备中既有大量同分件，也有只够一人穿的高速件。
        for piece in &mut data.items[42..] {
            piece.owner = "c1123".into();
        }
        let request = roster::Request {
            priority: vec!["c1001".into(), "c1002".into(), "c1003".into()],
            scope: roster::Scope::Listed,
            pool_selected: true,
            strict: false,
            ..Default::default()
        };
        let report = request.run(&catalog, &data).unwrap();
        assert_eq!(report.assigned.len(), 3);
        let mut used = std::collections::HashSet::new();
        for entry in &report.assigned {
            for (slot, piece) in entry.plan.pieces.iter().enumerate() {
                assert_eq!(piece.slot, slot);
                assert_ne!(piece.owner, "c1123");
                assert!(used.insert(&piece.id));
            }
        }
        assert_eq!(used.len(), 18);
        let again = request.run(&catalog, &data).unwrap();
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            serde_json::to_value(again).unwrap()
        );
    }

    #[test]
    fn pooled_roster_mixes_only_selected_heroes_and_optimizes_globally() {
        let catalog = Catalog::embedded().unwrap();
        // Build 3 sets of 6 pieces:
        // - Set 0 (owned by c1001, selected): fast high-crit DPS pieces
        // - Set 1 (unowned in warehouse): high-HP tank pieces
        // - Set 2 (owned by c1123, NOT selected): ultra-high-speed pieces that must NOT be touched!
        let mut items = Vec::new();
        for (copy, (owner, spd, hp, cd)) in [("u1", 10, 8, 22), ("", 6, 30, 0), ("u3", 25, 30, 35)]
            .into_iter()
            .enumerate()
        {
            for (slot_idx, slot) in SLOT_KEYS.iter().enumerate() {
                let mut subs = vec![json!({"type":"Speed","value":spd})];
                if hp > 0 {
                    subs.push(json!({"type":"HealthPercent","value":hp}));
                }
                if cd > 0 {
                    subs.push(json!({"type":"CriticalHitDamagePercent","value":cd}));
                }
                let mut piece = Piece::parse(
                    &json!({
                        "id": format!("set{copy}-{slot}"),
                        "gear": slot,
                        "rank": "Epic",
                        "set": "SpeedSet",
                        "level": 90,
                        "enhance": 15,
                        "main": {"type": "Attack", "value": 500},
                        "substats": subs
                    }),
                    copy * 6 + slot_idx,
                )
                .unwrap();
                piece.owner = owner.to_owned();
                items.push(piece);
            }
        }
        let data = Inventory {
            items,
            path: PathBuf::new(),
            skipped: 0,
            audit: Default::default(),
            local: Local::default(),
            worn: Worn::read(
                &json!({"heroes":[
                    {"code":"c1001","id":"u1"},
                    {"code":"c1002","id":"u2"},
                    {"code":"c1123","id":"u3"}
                ]}),
                &[],
            ),
        };
        let goal_tank = Goal {
            weights: [0, 10, 0, 0, 0, 0, 0, 0, 0],
            ..Default::default()
        };
        let goal_dps = Goal {
            weights: [0, 0, 0, 0, 0, 10, 0, 0, 0],
            ..Default::default()
        };

        // Select c1001 (wants HP tank) and c1002 (wants CD DPS).
        // c1001 originally wears the CD DPS set (set0); warehouse has HP tank set (set1).
        // Unselected c1123 wears ultra set (set2) which MUST NOT be touched!
        let report = roster::Request {
            scope: roster::Scope::Listed,
            priority: vec!["c1001".into(), "c1002".into()],
            goals: BTreeMap::from([("c1001".into(), goal_tank), ("c1002".into(), goal_dps)]),
            strict: false,
            include_equipped: false,
            pool_selected: true,
            ..Default::default()
        }
        .run(&catalog, &data)
        .unwrap();

        assert_eq!(report.assigned.len(), 2);
        // None of unselected c1123's set2 pieces may be used.
        for entry in &report.assigned {
            assert!(
                entry
                    .plan
                    .pieces
                    .iter()
                    .all(|piece| !piece.id.starts_with("set2-")),
                "unselected hero's gear was stolen!"
            );
        }
        // Global redistribution: c1001 swaps into warehouse HP pieces (set1),
        // and c1002 receives c1001's old CD pieces (set0)!
        let c1001 = report.assigned.iter().find(|e| e.hero == "c1001").unwrap();
        let c1002 = report.assigned.iter().find(|e| e.hero == "c1002").unwrap();
        assert!(c1001.plan.pieces.iter().all(|p| p.id.starts_with("set1-")));
        assert!(c1002.plan.pieces.iter().all(|p| p.id.starts_with("set0-")));
        // Original owners are preserved on the returned build pieces for preview.
        assert!(c1002.plan.pieces.iter().all(|p| p.owner == "u1"));
    }
}
