use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct CardKey {
    hash: u64,
    occurrence: u32,
}

pub(super) fn card_keys(data: &Snapshot, tab: usize, indices: &[usize]) -> Vec<CardKey> {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut seen: HashMap<u64, u32> = HashMap::new();
    indices
        .iter()
        .map(|&index| {
            let mut hasher = DefaultHasher::new();
            tab.hash(&mut hasher);
            if tab == 3 {
                let plan = &data.plans[index];
                plan.hero.hash(&mut hasher);
                plan.instance.hash(&mut hasher);
                plan.pieces.hash(&mut hasher);
            } else {
                index.hash(&mut hasher);
            }
            let hash = hasher.finish();
            let occurrence = seen.entry(hash).or_insert(0);
            let key = CardKey {
                hash,
                occurrence: *occurrence,
            };
            *occurrence += 1;
            key
        })
        .collect()
}

pub(super) const DELETE_GHOST_DELAY: f32 = 0.025;
pub(super) const DELETE_GHOST_DURATION: f32 = 0.165;
pub(super) const REFLOW_DELAY: f32 = 0.055;
pub(super) const REFLOW_SLIDE_DURATION: f32 = 0.245;
pub(super) const REFLOW_STAGGER_STEP: f32 = 0.014;
pub(super) const REFLOW_MAX_STAGGER: f32 = 0.084;

#[derive(Clone)]
pub(super) struct DeletingCard {
    pub(super) data: Arc<Snapshot>,
    pub(super) index: usize,
    pub(super) old_grid_index: usize,
}

#[derive(Clone)]
pub(super) struct CardMotion {
    started: Instant,
    duration: f32,
    pub(super) deleted_pos: usize,
    /// `CardKey -> (old_grid_pos, new_grid_pos)`，避免连删叠加时重复计算位移。
    pub(super) from: HashMap<CardKey, (usize, usize)>,
    pub(super) ghost: Option<DeletingCard>,
}

impl CardMotion {
    pub(super) fn ghost_progress(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        ((elapsed - DELETE_GHOST_DELAY) / DELETE_GHOST_DURATION).clamp(0., 1.)
    }

    pub(super) fn card_delay(&self, from_pos: usize) -> f32 {
        let rank = from_pos.abs_diff(self.deleted_pos).saturating_sub(1);
        REFLOW_DELAY + (rank as f32 * REFLOW_STAGGER_STEP).min(REFLOW_MAX_STAGGER)
    }

    pub(super) fn card_progress(&self, now: Instant, from_pos: usize) -> f32 {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        ((elapsed - self.card_delay(from_pos)) / REFLOW_SLIDE_DURATION).clamp(0., 1.)
    }

    pub(super) fn deadline(&self) -> Instant {
        self.started + Duration::from_secs_f32(self.duration)
    }

    pub(super) fn ghost_tile<'a>(
        &'a self,
        catalog: &'a Catalog,
        ghost: &'a DeletingCard,
    ) -> Element<'a, Message> {
        let render = move |alpha| ghost_plan_tile(&ghost.data, catalog, ghost.index, alpha);
        let initial = render(1. - motion::ease_out(self.ghost_progress(Instant::now())));
        motion::animate(initial, move |now| {
            use window::RedrawRequest::{NextFrame, Wait};
            let progress = motion::ease_out(self.ghost_progress(now));
            motion::Frame {
                offset: iced::Vector::new(0., 10. * progress * progress),
                scale: 1. - 0.14 * progress,
                interactive: false,
                redraw: if progress < 1. { NextFrame } else { Wait },
                replacement: Some(render(1. - progress)),
            }
        })
    }
}

pub(super) fn displaced_notice(
    base: &str,
    plans: &[Plan],
    before: &Inventory,
    after: &Inventory,
    catalog: &Catalog,
    indices: &HashMap<String, usize>,
    exclude: (&str, Option<&str>),
) -> String {
    let mut names = Vec::new();
    for plan in plans {
        if plan.role != PlanRole::Primary
            || !plan.complete()
            || (plan.hero.as_str(), plan.instance.as_deref()) == exclude
        {
            continue;
        }
        if plan.is_worn(before, catalog, indices) && !plan.is_worn(after, catalog, indices) {
            let name = catalog
                .heroes
                .get(&plan.hero)
                .map_or(plan.hero.as_str(), |hero| hero.name.as_str());
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    if names.is_empty() {
        base.to_owned()
    } else {
        format!("{base}（已卸下：{}）", names.join("、"))
    }
}

impl ShopBotApp {
    pub(super) fn saved_plan_action(&mut self, command: Command, dir: PathBuf) -> Task<Message> {
        let state = &mut self.fitting;
        if matches!(command, Command::AskDeletePlan(None)) {
            state.library.confirm_delete_plan = None;
            return Task::none();
        }
        if state.running || state.opening || state.importing_capture() || state.library.busy {
            return Task::none();
        }
        if state.library.preview.is_some() {
            self.panel = None;
            self.page = Page::Library;
            state.notify(Notice::Warning, "请先点击右上角「确认入库」保存当前文件");
            return Task::none();
        }
        if !state.using_library_source() {
            state.notify(Notice::Warning, "请先在「数据源管理」中切换到库内档案");
            return Task::none();
        }
        let Some(catalog) = state.catalog.clone() else {
            return Task::none();
        };
        match command {
            Command::Install | Command::SaveCopy => {
                if state.changed() {
                    return Task::none();
                }
                let Some(inventory) = state.inventory.clone() else {
                    return Task::none();
                };
                let Some(hero) = state.current().cloned() else {
                    return Task::none();
                };
                let Some(build) = state.plans.get(state.selected).cloned() else {
                    return Task::none();
                };
                let Some(active) = state
                    .library
                    .active
                    .as_ref()
                    .filter(|data| data.entry.key == inventory.key())
                else {
                    state.notify(Notice::Warning, "请先点击「确认入库」保存当前文件");
                    return Task::none();
                };
                let mut plan = match inventory.library_plan(&hero, &build, state.goal()) {
                    Ok(plan) => plan,
                    Err(error) => {
                        state.notify(Notice::Failure, error);
                        return Task::none();
                    }
                };
                let key = active.entry.key.clone();
                let expected_digest = active.plans_digest.clone();
                let existing = active.plans.clone();
                let mut updated = None;
                let (saved, message) = if matches!(command, Command::Install) {
                    plan.role = PlanRole::Primary;
                    plan.borrow_locked = state.borrow_lock_on_install;
                    let mut next = (*inventory).clone();
                    if let Err(error) = next.install_plan(&hero, &plan) {
                        state.notify(Notice::Failure, error);
                        return Task::none();
                    }
                    match vault::save_primary_checked(
                        &dir,
                        &key,
                        expected_digest.as_deref(),
                        existing.clone(),
                        plan.clone(),
                    ) {
                        Ok(saved) => {
                            vault::save_plan_undo(&dir, &key, &next.revision(), &existing);
                            let note = displaced_notice(
                                "已设为主配装，相关装备已自动换装",
                                &existing,
                                &inventory,
                                &next,
                                catalog.as_ref(),
                                &active.indices,
                                (&plan.hero, plan.instance.as_deref()),
                            );
                            updated = Some(Arc::new(next));
                            (saved, note)
                        }
                        Err(error) => {
                            let message = match next.restore_to(&inventory) {
                                Ok(()) => error,
                                Err(rollback) => format!("{error}（本地归属回滚失败：{rollback}）"),
                            };
                            state.notify(Notice::Failure, message);
                            return Task::none();
                        }
                    }
                } else {
                    plan.role = PlanRole::Copy;
                    match vault::save_copy_checked(
                        &dir,
                        &key,
                        expected_digest.as_deref(),
                        existing,
                        plan,
                    ) {
                        Ok(saved) => {
                            vault::clear_plan_undo(&dir, &key);
                            (saved, "已存为备选方案".to_owned())
                        }
                        Err(error) => {
                            state.notify(Notice::Failure, error);
                            return Task::none();
                        }
                    }
                };
                if let Some(active) = state.library.active.as_mut() {
                    let data = Arc::make_mut(active);
                    if let Some(inventory) = &updated {
                        data.inventory = Some(inventory.clone());
                    }
                    data.activate(&dir, catalog.as_ref(), saved);
                }
                if let Some(inventory) = updated {
                    state.inventory = Some(inventory);
                    state.sync_mcp_inventory();
                    state.invalidate();
                }
                state.library.invalidate_matches();
                state.library.selected = None;
                state.notify(Notice::Success, message);
                Task::none()
            }
            Command::SwitchPrimary(index) => {
                let Some(inventory) = state.inventory.clone() else {
                    state.notify(Notice::Failure, "当前没有装备数据，无法切换配装");
                    return Task::none();
                };
                let Some(active) = state
                    .library
                    .active
                    .as_ref()
                    .filter(|data| data.entry.key == inventory.key())
                else {
                    state.notify(Notice::Warning, "当前数据源与配装库不一致，请刷新后再试");
                    return Task::none();
                };
                let key = active.entry.key.clone();
                let expected_digest = active.plans_digest.clone();
                let previous_plans = active.plans.clone();
                let active_indices = active.indices.clone();
                let (mut saved, mut promoted) =
                    match vault::promote_copy(active.plans.clone(), index) {
                        Ok(result) => result,
                        Err(error) => {
                            state.notify(Notice::Failure, error);
                            return Task::none();
                        }
                    };
                let new_index = saved
                    .iter()
                    .position(|p| p.same_unit(&promoted) && p.role == PlanRole::Primary)
                    .or_else(|| saved.iter().position(|p| p.same_unit(&promoted)));
                let had_primary = active
                    .plans
                    .iter()
                    .any(|p| p.same_unit(&promoted) && p.role == PlanRole::Primary);
                let Some(mut hero) = catalog.heroes.get(&promoted.hero).cloned() else {
                    state.notify(Notice::Failure, "找不到方案对应的英雄");
                    return Task::none();
                };
                hero.instance.clone_from(&promoted.instance);
                if promoted.goal.is_none() {
                    let mut goal = Plan::imported_goal(&hero, &inventory);
                    goal.accessories = match goal.accessories.resolve(&hero, Some(&inventory)) {
                        Ok(accessories) => accessories,
                        Err(error) => {
                            state.notify(Notice::Failure, error);
                            return Task::none();
                        }
                    };
                    goal.accessories.artifact.get_or_insert_with(String::new);
                    promoted.goal = Some(goal);
                    let primary = saved
                        .iter_mut()
                        .find(|p| p.same_unit(&promoted) && p.role == PlanRole::Primary)
                        .unwrap();
                    primary.goal.clone_from(&promoted.goal);
                }
                let mut next = (*inventory).clone();
                if let Err(error) = next.install_plan(&hero, &promoted) {
                    state.notify(Notice::Failure, error);
                    return Task::none();
                }
                if let Err(error) =
                    vault::write_saved_checked(&dir, &key, expected_digest.as_deref(), &saved)
                {
                    let message = match next.restore_to(&inventory) {
                        Ok(()) => error,
                        Err(rollback) => format!("{error}（本地归属回滚失败：{rollback}）"),
                    };
                    state.notify(Notice::Failure, message);
                    return Task::none();
                }
                vault::save_plan_undo(&dir, &key, &next.revision(), &previous_plans);
                let note = displaced_notice(
                    if had_primary {
                        "已设为主配装，原方案已转为备选"
                    } else {
                        "已设为主配装并更新装备"
                    },
                    &previous_plans,
                    &inventory,
                    &next,
                    catalog.as_ref(),
                    &active_indices,
                    (&promoted.hero, promoted.instance.as_deref()),
                );
                let updated = Arc::new(next);
                if let Some(active) = state.library.active.as_mut() {
                    let data = Arc::make_mut(active);
                    data.inventory = Some(updated.clone());
                    data.activate(&dir, catalog.as_ref(), saved);
                }
                state.inventory = Some(updated);
                state.sync_mcp_inventory();
                state.invalidate();
                state.library.selected = new_index;
                state.library.confirm_delete_plan = None;
                state.library.invalidate_matches();
                state.library.prune_motion(Instant::now());
                state.notify(Notice::Success, note);
                Task::none()
            }
            Command::TogglePlanBorrowLock(index) => {
                let Some(active) = state.library.active.as_ref() else {
                    state.notify(Notice::Warning, "当前数据源未入库，无法设置锁定");
                    return Task::none();
                };
                if active
                    .plans
                    .get(index)
                    .is_none_or(|p| p.role != PlanRole::Primary)
                {
                    return Task::none();
                }
                let key = active.entry.key.clone();
                let expected_digest = active.plans_digest.clone();
                let mut saved = active.plans.clone();
                let locked = !saved[index].borrow_locked;
                saved[index].borrow_locked = locked;
                if let Err(error) =
                    vault::write_saved_checked(&dir, &key, expected_digest.as_deref(), &saved)
                {
                    state.notify(Notice::Failure, error);
                    return Task::none();
                }
                if let Some(active) = state.library.active.as_mut() {
                    Arc::make_mut(active).activate(&dir, catalog.as_ref(), saved);
                }
                state.invalidate();
                state.notify(
                    Notice::Success,
                    if locked {
                        "已锁定：该主配装的 6 件装备不会被借装"
                    } else {
                        "已解除锁定：该主配装的装备可被借装"
                    },
                );
                Task::none()
            }
            Command::ReapplyPrimary(index) => {
                let Some(inventory) = state.inventory.clone() else {
                    state.notify(Notice::Failure, "当前没有装备数据，无法穿戴配装");
                    return Task::none();
                };
                let Some(active) = state
                    .library
                    .active
                    .as_ref()
                    .filter(|data| data.entry.key == inventory.key())
                else {
                    state.notify(Notice::Warning, "当前数据源与配装库不一致，请刷新后再试");
                    return Task::none();
                };
                let Some(plan) = active.plans.get(index).cloned() else {
                    state.notify(Notice::Failure, "配装方案不存在");
                    return Task::none();
                };
                if plan.role != PlanRole::Primary || !plan.complete() {
                    state.notify(Notice::Failure, "只有完整的主配装可以重新穿戴");
                    return Task::none();
                }
                let Some(mut hero) = catalog.heroes.get(&plan.hero).cloned() else {
                    state.notify(Notice::Failure, "找不到方案对应的英雄");
                    return Task::none();
                };
                hero.instance.clone_from(&plan.instance);
                let mut next = (*inventory).clone();
                if let Err(error) = next.install_plan(&hero, &plan) {
                    state.notify(Notice::Failure, error);
                    return Task::none();
                }
                vault::clear_plan_undo(&dir, &active.entry.key);
                let note = displaced_notice(
                    "已重新穿戴该主配装，相关装备已归属该英雄",
                    &active.plans,
                    &inventory,
                    &next,
                    catalog.as_ref(),
                    &active.indices,
                    (&plan.hero, plan.instance.as_deref()),
                );
                let updated = Arc::new(next);
                if let Some(active) = state.library.active.as_mut() {
                    let data = Arc::make_mut(active);
                    data.inventory = Some(updated.clone());
                    data.align_worn_roles(catalog.as_ref());
                }
                state.inventory = Some(updated);
                state.sync_mcp_inventory();
                state.invalidate();
                state.library.confirm_delete_plan = None;
                state.library.invalidate_matches();
                state.notify(Notice::Success, note);
                Task::none()
            }
            Command::InstallRoster => {
                let Some(inventory) = state.inventory.clone() else {
                    state.notify(Notice::Failure, "当前没有装备数据，无法批量穿戴");
                    return Task::none();
                };
                let Some(report) = state.roster.clone() else {
                    state.notify(Notice::Failure, "没有可穿戴的全队配装方案");
                    return Task::none();
                };
                let Some(active) = state
                    .library
                    .active
                    .as_ref()
                    .filter(|data| data.entry.key == inventory.key())
                else {
                    state.notify(Notice::Warning, "请先点击「确认入库」保存当前文件");
                    return Task::none();
                };
                let entries = match inventory.roster_plans_with_heroes(&catalog, &report) {
                    Ok(entries) => entries,
                    Err(error) => {
                        state.notify(Notice::Failure, error);
                        return Task::none();
                    }
                };
                let key = active.entry.key.clone();
                let expected_digest = active.plans_digest.clone();
                let existing = active.plans.clone();
                let count = entries.len();
                let plans: Vec<Plan> = entries.iter().map(|(_, plan)| plan.clone()).collect();
                let mut next = (*inventory).clone();
                if let Err(error) = next.install_plans(&entries) {
                    state.notify(Notice::Failure, error);
                    return Task::none();
                }
                let saved = match vault::save_primaries_checked(
                    &dir,
                    &key,
                    expected_digest.as_deref(),
                    existing.clone(),
                    plans,
                ) {
                    Ok(saved) => saved,
                    Err(error) => {
                        let message = match next.restore_to(&inventory) {
                            Ok(()) => error,
                            Err(rollback) => format!("{error}（本地归属回滚失败：{rollback}）"),
                        };
                        state.notify(Notice::Failure, message);
                        return Task::none();
                    }
                };
                vault::save_plan_undo(&dir, &key, &next.revision(), &existing);
                let updated = Arc::new(next);
                if let Some(active) = state.library.active.as_mut() {
                    let data = Arc::make_mut(active);
                    data.inventory = Some(updated.clone());
                    data.activate(&dir, catalog.as_ref(), saved);
                }
                state.inventory = Some(updated);
                state.sync_mcp_inventory();
                state.invalidate();
                state.library.invalidate_matches();
                state.library.selected = None;
                state.library.confirm_delete_plan = None;
                self.panel = None;
                state.notify(
                    Notice::Success,
                    format!("已为 {count} 位英雄一键穿戴为主配装"),
                );
                Task::none()
            }
            Command::AskDeletePlan(target) => {
                state.library.confirm_delete_plan = target;
                Task::none()
            }
            Command::DeletePlan(index) => {
                state.library.confirm_delete_plan = None;
                let Some(active) = state.library.active.as_ref() else {
                    return Task::none();
                };
                if state
                    .inventory
                    .as_ref()
                    .is_some_and(|inventory| active.entry.key != inventory.key())
                {
                    state.notify(Notice::Warning, "当前数据源与配装库不一致，请刷新后再试");
                    return Task::none();
                }
                let pre_delete = active.clone();
                let expected_digest = active.plans_digest.clone();
                let previous_plans = active.plans.clone();
                let active_indices = active.indices.clone();
                let (old_tiles, old_keys) = if state.library.tab == 3 {
                    let tiles = state
                        .library
                        .matching_indices(active, catalog.as_ref(), active.plans.len())
                        .to_vec();
                    let keys = state.library.plan_keys(active, &tiles).to_vec();
                    (tiles, Some(keys))
                } else {
                    (Vec::new(), None)
                };
                let key = active.entry.key.clone();
                let (mut saved, mut promoted) =
                    match vault::remove_plan(active.plans.clone(), index) {
                        Ok(result) => result,
                        Err(error) => {
                            state.notify(Notice::Failure, error);
                            return Task::none();
                        }
                    };
                let mut updated = None;
                let mut notice = (
                    Notice::Success,
                    if promoted.is_some() {
                        "已删除主配装，首个备选已自动升为主配装".to_owned()
                    } else {
                        "已删除配装方案".to_owned()
                    },
                );
                if let Some(copy) = promoted.as_mut() {
                    let install_error = match (
                        state.inventory.clone(),
                        catalog.heroes.get(&copy.hero).cloned(),
                    ) {
                        (Some(inventory), Some(mut hero)) => {
                            hero.instance.clone_from(&copy.instance);
                            if copy.goal.is_none() {
                                let mut goal = Plan::imported_goal(&hero, &inventory);
                                if let Ok(accessories) =
                                    goal.accessories.resolve(&hero, Some(&inventory))
                                {
                                    goal.accessories = accessories;
                                    goal.accessories.artifact.get_or_insert_with(String::new);
                                }
                                copy.goal = Some(goal);
                                if let Some(primary) = saved
                                    .iter_mut()
                                    .find(|p| p.same_unit(copy) && p.role == PlanRole::Primary)
                                {
                                    primary.goal.clone_from(&copy.goal);
                                }
                            }
                            let mut next = (*inventory).clone();
                            match next.install_plan(&hero, copy) {
                                Ok(()) => {
                                    if let Err(error) = vault::write_saved_checked(
                                        &dir,
                                        &key,
                                        expected_digest.as_deref(),
                                        &saved,
                                    ) {
                                        let message = match next.restore_to(&inventory) {
                                            Ok(()) => error,
                                            Err(rollback) => {
                                                format!("{error}（本地归属回滚失败：{rollback}）")
                                            }
                                        };
                                        state.notify(Notice::Failure, message);
                                        return Task::none();
                                    }
                                    vault::save_plan_undo(
                                        &dir,
                                        &key,
                                        &next.revision(),
                                        &previous_plans,
                                    );
                                    notice.1 = displaced_notice(
                                        &notice.1,
                                        &previous_plans,
                                        &inventory,
                                        &next,
                                        catalog.as_ref(),
                                        &active_indices,
                                        (&copy.hero, copy.instance.as_deref()),
                                    );
                                    updated = Some(Arc::new(next));
                                    None
                                }
                                Err(error) => Some(error),
                            }
                        }
                        (None, _) => Some("当前没有装备数据".into()),
                        (_, None) => Some("找不到该备选方案对应的英雄".into()),
                    };
                    if let Some(error) = install_error {
                        if let Err(save_error) = vault::write_saved_checked(
                            &dir,
                            &key,
                            expected_digest.as_deref(),
                            &saved,
                        ) {
                            state.notify(Notice::Failure, save_error);
                            return Task::none();
                        }
                        vault::clear_plan_undo(&dir, &key);
                        notice = (
                            Notice::Warning,
                            format!("已删除主配装并晋升备选，但自动穿戴失败：{error}"),
                        );
                    }
                } else if let Err(error) =
                    vault::write_saved_checked(&dir, &key, expected_digest.as_deref(), &saved)
                {
                    state.notify(Notice::Failure, error);
                    return Task::none();
                } else {
                    vault::clear_plan_undo(&dir, &key);
                }
                if let Some(active) = state.library.active.as_mut() {
                    let data = Arc::make_mut(active);
                    if let Some(inventory) = &updated {
                        data.inventory = Some(inventory.clone());
                    }
                    data.activate(&dir, catalog.as_ref(), saved);
                }
                if let Some(inventory) = updated {
                    state.inventory = Some(inventory);
                    state.sync_mcp_inventory();
                    state.invalidate();
                }
                let now = Instant::now();
                state.library.invalidate_matches();
                if state.library.tab == 3
                    && let Some(old_keys) = old_keys
                    && let Some(old_grid_index) = old_tiles.iter().position(|&i| i == index)
                    && let Some(active) = state.library.active.as_ref()
                {
                    let new_tiles = state.library.matching_indices(
                        active,
                        catalog.as_ref(),
                        active.plans.len(),
                    );
                    let new_positions: HashMap<CardKey, usize> = state
                        .library
                        .plan_keys(active, new_tiles)
                        .iter()
                        .copied()
                        .enumerate()
                        .map(|(pos, key)| (key, pos))
                        .collect();
                    let from: HashMap<CardKey, (usize, usize)> = old_keys
                        .iter()
                        .zip(old_tiles.iter())
                        .enumerate()
                        .filter(|(_, (_, raw))| **raw != index)
                        .filter_map(|(old_pos, (key, _))| {
                            let &new_pos = new_positions.get(key)?;
                            Some((*key, (old_pos, new_pos)))
                        })
                        .collect();
                    let max_card_end = from
                        .values()
                        .filter(|(old_pos, new_pos)| old_pos != new_pos)
                        .map(|(old_pos, _)| {
                            let rank = old_pos.abs_diff(old_grid_index).saturating_sub(1);
                            REFLOW_DELAY
                                + (rank as f32 * REFLOW_STAGGER_STEP).min(REFLOW_MAX_STAGGER)
                                + REFLOW_SLIDE_DURATION
                        })
                        .fold(0.0_f32, f32::max);
                    let duration = max_card_end.max(DELETE_GHOST_DELAY + DELETE_GHOST_DURATION);
                    state.library.motion.push(CardMotion {
                        started: now,
                        duration,
                        deleted_pos: old_grid_index,
                        from,
                        ghost: Some(DeletingCard {
                            data: pre_delete,
                            index,
                            old_grid_index,
                        }),
                    });
                    if state.library.motion.len() > 3 {
                        let overflow = state.library.motion.len() - 3;
                        state.library.motion.drain(..overflow);
                    }
                }
                self.panel = None;
                state.library.selected = None;
                state.notify(notice.0, notice.1);
                Task::none()
            }
            _ => Task::none(),
        }
    }

    pub(in super::super) fn undo_last_build(&mut self, dir: PathBuf) -> Task<Message> {
        let state = &mut self.fitting;
        if state.running || state.opening || state.importing_capture() || state.library.busy {
            return Task::none();
        }
        let Some((key, expected)) = state
            .inventory
            .as_ref()
            .map(|inventory| (inventory.key().to_owned(), inventory.revision()))
        else {
            return Task::none();
        };
        let sync_vault = state.using_library_source()
            && state
                .library
                .active
                .as_ref()
                .is_some_and(|data| data.entry.key == key);
        let Some(inventory) = state.inventory.as_mut().map(Arc::make_mut) else {
            return Task::none();
        };
        match inventory.undo_build() {
            Ok(()) => {
                let mut notice = (Notice::Success, "已撤销上次穿戴".to_owned());
                if sync_vault {
                    let digest = state
                        .library
                        .active
                        .as_ref()
                        .and_then(|data| data.plans_digest.as_deref());
                    match vault::undo_plans(&dir, &key, &expected, digest) {
                        Ok(Some(restored)) => {
                            if let (Some(data), Some(catalog)) =
                                (state.library.active.as_mut(), state.catalog.as_deref())
                            {
                                let data = Arc::make_mut(data);
                                data.inventory.clone_from(&state.inventory);
                                data.activate(&dir, catalog, restored);
                            }
                            notice.1 = "已撤销上次穿戴并恢复配装库方案".into();
                        }
                        Ok(None) => {
                            state.sync_library_inventory();
                            notice = (
                                Notice::Warning,
                                "已撤销上次穿戴（无匹配的方案备份，配装库方案未回退）".into(),
                            );
                        }
                        Err(error) => {
                            state.sync_library_inventory();
                            notice = (
                                Notice::Warning,
                                format!("已撤销本地穿戴，但配装库方案恢复失败：{error}"),
                            );
                        }
                    }
                } else {
                    state.sync_library_inventory();
                }
                state.sync_mcp_inventory();
                state.library.confirm_delete_plan = None;
                if state.library.selected.is_some_and(|index| {
                    state
                        .catalog
                        .as_deref()
                        .and_then(|catalog| state.library.display_data(catalog))
                        .is_none_or(|data| index >= data.counts()[state.library.tab])
                }) {
                    state.library.selected = None;
                    if self.panel == Some(Panel::Vault) {
                        self.panel = None;
                    }
                }
                state.library.invalidate_matches();
                state.accessories = Accessories::default();
                state.imprint = None;
                state.invalidate();
                state.notify(notice.0, notice.1);
            }
            Err(error) => state.notify(Notice::Failure, error),
        }
        Task::none()
    }
}
