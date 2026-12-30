mod cloud_events;
mod source;
mod updates;
use super::*;

impl ShopBotApp {
    pub(super) fn handle_gear_event(&mut self, event: Event) -> Task<Message> {
        let in_refine = self.panel == Some(Panel::BatchRefine)
            || (self.fitting.batch.return_to_refine
                && matches!(
                    self.panel,
                    Some(Panel::GearTags | Panel::GearSets(_) | Panel::Artifacts)
                ));
        let persist_pref = !matches!(event, Event::Range(_) | Event::Analysis(_));
        let refine_override = match &event {
            Event::Minimum(i, _) => Some(batch::OverrideField::Min(*i)),
            Event::Maximum(i, _) => Some(batch::OverrideField::Max(*i)),
            Event::Equipped(_) => Some(batch::OverrideField::Borrow),
            Event::AssumeReforge(_) => Some(batch::OverrideField::Reforge),
            Event::Strict(_) => Some(batch::OverrideField::Strict),
            Event::FullSets(_) => Some(batch::OverrideField::FullSets),
            Event::CycleSet(_) | Event::AddSet(_) | Event::RemoveSet(_) | Event::ClearSets => {
                Some(batch::OverrideField::ReqSet)
            }
            Event::Exclude(_) | Event::ClearExcluded => Some(batch::OverrideField::ExclSet),
            Event::MainStat(slot, _) => Some(batch::OverrideField::MainStat(*slot)),
            Event::ArtifactLevel(_) => Some(batch::OverrideField::ArtifactLevel),
            Event::Imprint(_) => Some(batch::OverrideField::ImprintGrade),
            _ => None,
        };
        let refine_undo_label: Option<String> = if in_refine {
            let hero_name = self.fitting.current().map_or("英雄", |h| h.name.as_str());
            match &event {
                Event::Minimum(i, _) => Some(format!("修改 {hero_name} {}下限", LABELS[*i])),
                Event::Maximum(i, _) => Some(format!("修改 {hero_name} {}上限", LABELS[*i])),
                Event::Weight(i, _) => Some(format!("调整 {hero_name} {}权重", LABELS[*i])),
                Event::MainStat(slot, _) => {
                    Some(format!("修改 {hero_name} {}主属性", SLOTS[slot + 3]))
                }
                Event::CycleSet(_) | Event::AddSet(_) | Event::RemoveSet(_) | Event::ClearSets => {
                    Some(format!("修改 {hero_name} 指定套装"))
                }
                Event::Exclude(_) | Event::ClearExcluded => {
                    Some(format!("修改 {hero_name} 排除套装"))
                }
                Event::ToggleTag(_)
                | Event::ClearTags(_)
                | Event::ResetTags
                | Event::ReferenceBuild(_) => Some(format!("修改 {hero_name} 配装目标")),
                Event::Equipped(_)
                | Event::AssumeReforge(_)
                | Event::Strict(_)
                | Event::FullSets(_)
                | Event::Useful(_) => Some(format!("修改 {hero_name} 配装选项")),
                Event::Imprint(_)
                | Event::Preview(_)
                | Event::UnequipArtifact
                | Event::ArtifactLevel(_)
                | Event::ExclusiveValue(_) => Some(format!("修改 {hero_name} 配件配置")),
                _ => None,
            }
        } else {
            None
        };
        let pre_refine_undo = refine_undo_label.and_then(|label| {
            let same_top = self
                .fitting
                .batch
                .undo_stack
                .last()
                .is_some_and(|last| last.label == label);
            (!same_top).then(|| {
                let snap = self.fitting.prefs.snapshot();
                self.fitting.batch.capture_undo_snapshot(label, snap)
            })
        });
        let state = &mut self.fitting;
        let affects_candidates = match &event {
            Event::Imprint(_)
            | Event::Preview(_)
            | Event::UnequipArtifact
            | Event::ArtifactLevel(_)
            | Event::ExclusiveValue(_)
            | Event::Analysis(_)
            | Event::Range(_)
            | Event::Maximum(..)
            | Event::ToggleReforgePreview(_)
            | Event::TogglePlanLock => false,
            Event::Weight(..) | Event::Minimum(..) => state.strict && state.useful.is_none(),
            Event::ToggleTag(_) | Event::ClearTags(_) | Event::ResetTags | Event::Useful(_) => {
                state.strict
            }
            _ => true,
        };
        if !matches!(
            event,
            Event::AskReset
                | Event::Reset
                | Event::Poll
                | Event::Failed(_)
                | Event::UpdateTick
                | Event::AppChecked(..)
                | Event::UpdateReady(_)
                | Event::BatchSingleReady(..)
                | Event::Check(false)
                | Event::CheckApp(false)
                | Event::HotspotPoll
                | Event::AnimationCleanup
                | Event::NoticeHover(..)
                | Event::NoticeDismiss(_)
                | Event::Loaded(_)
                | Event::Updated(_)
                | Event::Imported(..)
                | Event::CaptureDone(_)
                | Event::CloudSummary(_)
                | Event::CloudCodeSent(_)
                | Event::CloudLoggedIn(_)
                | Event::CloudSynced(_)
                | Event::CloudLoggedOut(_)
                | Event::Solved(..)
                | Event::RosterReady(..)
                | Event::ToggleReforgePreview(_)
                | Event::TogglePlanLock
        ) {
            state.reset_confirm = false;
            if !matches!(
                event,
                Event::PlanLimit(_) | Event::PlanLimitCommit | Event::PlanLimitStep(_)
            ) {
                let active = state.effective_plan_limit().to_string();
                if state.plan_limit_input != active {
                    state.plan_limit_input = active;
                }
            }
        }
        match event {
            Event::Library(command) => {
                let request = state.request;
                let was_library = state.using_library_source();
                let task = self.library_event(command);
                if !self.fitting.batch.active && self.panel == Some(Panel::BatchRefine) {
                    self.panel = None;
                }
                let state = &mut self.fitting;
                if state.request != request && state.using_library_source() {
                    if !was_library && let Err(error) = Source::library().remember() {
                        state.source_error = error;
                    }
                    state.sync_mcp_inventory();
                }
                return task;
            }
            Event::Failed(job) => return self.on_failed(job),
            Event::Load => return self.on_load(),
            Event::Loaded(result) => return self.on_loaded(result),
            Event::Check(force) => return self.on_check(force),
            Event::CheckApp(manual) => return self.on_check_app(manual),
            Event::AppChecked(manual, result) => return self.on_app_checked(manual, result),
            Event::ApplyUpdate => return self.on_apply_update(),
            Event::UpdateTick => return Task::none(),
            Event::UpdateReady(result) => return self.on_update_ready(result),
            Event::Updated(result) => return self.on_updated(result),
            Event::AnimationCleanup => {
                let now = Instant::now();
                state.notices.retain_mut(|entry| entry.tick(now));
                state.library.prune_motion(now);
                return Task::none();
            }
            Event::NoticeHover(id, hovered) => {
                let now = Instant::now();
                if let Some(entry) = state.notices.iter_mut().find(|entry| entry.id == id) {
                    entry.set_hovered(hovered, now);
                }
                return Task::none();
            }
            Event::NoticeDismiss(id) => {
                if let Some(entry) = state.notices.iter_mut().find(|entry| entry.id == id) {
                    entry.dismiss(Instant::now());
                }
                return Task::none();
            }
            Event::Poll => return self.on_poll(),
            Event::Automatic(enabled) => return self.on_automatic(enabled),
            Event::DefaultSource | Event::Browse | Event::File(Some(_))
                if state.importing_capture() =>
            {
                state.opening = false;
                state.notify(Notice::Warning, "正在处理当前数据，请稍后再切换");
                return Task::none();
            }
            Event::DefaultSource => return self.on_default_source(),
            Event::Browse => return self.on_browse(),
            Event::Picked(request, path) => return self.on_picked(request, path),
            Event::File(path) => return self.on_file(path),
            Event::Imported(request, failed, source, result) => {
                return self.on_imported(request, failed, source, result);
            }
            Event::SniffToggle => return self.on_sniff_toggle(),
            Event::HotspotToggle => {
                state.toggle_hotspot();
                return self.show_panel(Panel::Hotspot);
            }
            Event::HotspotOpen => {
                return self.show_panel(Panel::Hotspot);
            }
            Event::HotspotPoll => {
                if state.poll_hotspot() && self.panel == Some(Panel::Hotspot) {
                    self.panel = None;
                }
                return Task::none();
            }
            Event::CaptureDone(result) => return self.on_capture_done(result),
            Event::CloudOpen => return self.on_cloud_open(),
            Event::CloudSummary(result) => return self.on_cloud_summary(result),
            Event::CloudQuality(quality) => {
                state.cloud_quality = quality;
                return Task::none();
            }
            Event::CloudEmail(_) | Event::CloudCode(_)
                if state.cloud_stage != cloud::Stage::Idle =>
            {
                return Task::none();
            }
            Event::CloudEmail(value) => {
                state.cloud_code.clear();
                state.cloud_email = value;
                state.cloud_note.clear();
                return Task::none();
            }
            Event::CloudCode(value) => {
                state.cloud_code = value;
                state.cloud_note.clear();
                return Task::none();
            }
            Event::CloudSendCode => return self.on_cloud_send_code(),
            Event::CloudCodeSent(result) => return self.on_cloud_code_sent(result),
            Event::CloudLogin | Event::CloudAskSync | Event::CloudSync
                if state.capture_busy
                    || state.sniff.is_some()
                    || state.opening
                    || state.running
                    || state.library.busy =>
            {
                state.cloud_confirm = false;
                state.cloud_note = "请等待当前数据操作完成后再同步".into();
                return Task::none();
            }
            Event::CloudLogin => return self.on_cloud_login(),
            Event::CloudLoggedIn(result) => match result {
                Ok(email) => {
                    state.cloud = Some(email);
                    state.cloud_summary = None;
                    state.cloud_code.clear();
                    state.cloud_stage = cloud::Stage::Idle;
                    let has_vault_entries = !state.library.entries.is_empty()
                        || (!state.library.initialized
                            && gear::vault::entries(&gear::vault::folder())
                                .is_ok_and(|entries| !entries.is_empty()));
                    if state.inventory.is_some() || has_vault_entries {
                        state.cloud_confirm = true;
                        return Task::none();
                    }
                    return self.gear_event(Event::CloudSync);
                }
                Err(error) => {
                    state.cloud_stage = cloud::Stage::Idle;
                    state.cloud_note.clone_from(&error);
                    state.notify(Notice::Failure, error);
                    return Task::none();
                }
            },
            Event::CloudAskSync => return self.on_cloud_ask_sync(),
            Event::CloudCancelSync => {
                state.cloud_confirm = false;
                return Task::none();
            }
            Event::CloudSync => return self.on_cloud_sync(),
            Event::CloudSynced(result) => return self.on_cloud_synced(result),
            Event::CloudLogout => return self.on_cloud_logout(),
            Event::CloudLoggedOut(result) => return self.on_cloud_logged_out(result),
            Event::Heroes => {
                state.picker = picker::State::default();
                return self.show_panel(Panel::Heroes);
            }
            Event::Picker(command) => return self.picker_event(command),
            Event::Artifacts => {
                if self.panel == Some(Panel::BatchRefine) {
                    state.batch.return_to_refine = true;
                }
                return self.show_panel(Panel::Artifacts);
            }
            Event::Menu(menu) => {
                state.menu = menu;
                return Task::none();
            }
            Event::Imprint(_)
            | Event::Preview(_)
            | Event::UnequipArtifact
            | Event::ArtifactLevel(_)
            | Event::ExclusiveValue(_) => {
                state.menu = None;
                match event {
                    Event::Imprint(choice) => state.imprint = choice,
                    Event::Preview(item) => {
                        if state.batch.return_to_refine {
                            state.batch.return_to_refine = false;
                            self.panel = Some(Panel::BatchRefine);
                        } else {
                            self.panel = None;
                        }
                        self.filter.clear();
                        let current_level = state.current().and_then(|hero| {
                            state
                                .accessories
                                .resolve(hero, state.inventory.as_deref())
                                .ok()
                                .and_then(|sel| sel.level)
                        });
                        state.accessories.artifact = item.map(|entry| entry.code.clone());
                        state.accessories.level = item.map(|_| current_level.unwrap_or(30));
                        state.accessories.imported = item.is_none();
                        if item.is_none() {
                            state.accessories.without_exclusive = false;
                        }
                    }
                    Event::UnequipArtifact => {
                        if state.batch.return_to_refine {
                            state.batch.return_to_refine = false;
                            self.panel = Some(Panel::BatchRefine);
                        } else {
                            self.panel = None;
                        }
                        self.filter.clear();
                        state.accessories.artifact = Some(String::new());
                        state.accessories.level = None;
                        state.accessories.imported = false;
                    }
                    Event::ArtifactLevel(level) => state.accessories.level = Some(level),
                    Event::ExclusiveValue(value) => state.accessories.exclusive_value = Some(value),
                    _ => unreachable!(),
                }
            }
            Event::Instance(id, instance) => {
                if let (Some(hero), Some(data)) = (&mut state.instance, &state.inventory)
                    && hero.id == id
                    && state.hero == id
                    && hero.instance.as_ref() != Some(&instance)
                    && Worn::instances(&data.worn, hero)
                        .any(|r| r.instance.as_ref() == Some(&instance))
                {
                    hero.instance = Some(instance);
                    state.adjusted = true;
                    state.reset_confirm = false;
                    state.load_pref_for_current();
                    state.invalidate();
                }
                return Task::none();
            }
            Event::Hero(id) => {
                if !state
                    .catalog
                    .as_ref()
                    .is_some_and(|c| c.heroes.contains_key(&id))
                {
                    return Task::none();
                }
                state.exit_batch_for_single_hero();
                state.adjusted = true;
                if state.hero != id {
                    state.hero = id;
                    state.sync_instance(None);
                    state.reset_confirm = false;
                    state.load_pref_for_current();
                    state.invalidate();
                }
                return self.update(Message::Dismiss);
            }
            Event::EditLink(previous) => {
                state.tag_page = traits::Page::Links;
                state.editing_link =
                    previous.filter(|t| state.tags.contains(t) && t.as_link().is_some());
                state.tag_draft = state
                    .editing_link
                    .and_then(Tag::as_link)
                    .unwrap_or_default();
                return Task::none();
            }
            Event::TagPage(page) => {
                state.reference_menu = false;
                state.tag_page = page;
                return Task::none();
            }
            Event::ReferenceMenu(open) => {
                state.reference_menu = open;
                return Task::none();
            }
            Event::ReferenceBuild(index) => {
                state.reference_menu = false;
                state.reference_build = index;
                if !state
                    .tags
                    .iter()
                    .any(|tag| matches!(tag, Tag::Reference(_)))
                {
                    return Task::none();
                }
                let targets = state.current().map(|hero| {
                    std::array::from_fn::<_, 8, _>(|i| hero.reference(index, i).is_some())
                });
                state.tags.retain(|tag| match *tag {
                    Tag::Reference(i) => targets.is_some_and(|valid| valid[i as usize]),
                    _ => true,
                });
                state.useful = None;
            }
            Event::Draft(draft) => {
                state.tag_draft = draft;
                return Task::none();
            }
            Event::ClearTags(group) => {
                state.tags.retain(|t| !group.contains(t));
                state.useful = None;
            }
            Event::OpenTags => {
                if state.analysis.is_some() {
                    state.choosing_axis = false;
                    state.tag_page = traits::Page::Links;
                }
                if self.panel == Some(Panel::BatchRefine) {
                    state.batch.return_to_refine = true;
                }
                state.reference_menu = false;
                self.panel = Some(Panel::GearTags);
                return Task::none();
            }
            Event::ResetTags => {
                state.analysis = None;
                state.choosing_axis = false;
                state.range.clear_objective();
                state.tag_page = traits::Page::Basics;
                state.reference_menu = false;
                state.style = None;
                state.tags.clear();
                state.reference_build = 0;
                state.editing_link = None;
                state.tag_draft = Default::default();
                state.useful = None;
            }
            Event::ToggleTag(tag) => {
                if !state.tags.remove(&tag) {
                    if let Tag::Prefer(i) = tag
                        && state.excluded.get(i) != Some(&false)
                    {
                        return Task::none();
                    }
                    if let Tag::Link(link) = tag {
                        if !link.valid() || !state.link_available(link, &state.goal()) {
                            return Task::none();
                        }
                        if let Some(old) = state.editing_link.take() {
                            state.tags.remove(&old);
                        }
                        state.tag_draft = Default::default();
                        state.tag_page = traits::Page::Basics;
                    }
                    state.tags.retain(|&other| !tag.conflicts(other));
                    state.tags.insert(tag);
                }
                if state.editing_link.is_some_and(|t| !state.tags.contains(&t)) {
                    state.editing_link = None;
                    state.tag_draft = Default::default();
                }
                state.style = None;
                state.useful = None;
            }
            Event::Range(edit) => {
                if let range::Edit::Toggle(index) = edit
                    && let Some(hero) = state.current()
                    && !range::effect_allowed(hero, state.range.alternate(), index)
                {
                    return Task::none();
                }
                let objective = match &edit {
                    range::Edit::Objective(n) => Some(*n),
                    _ => None,
                };
                if !state.range.edit(edit) {
                    return Task::none();
                }
                if let Some(hero) = state.current().cloned() {
                    state.range.sanitize(&hero);
                }
                if let Some(a) = &mut state.analysis {
                    if let Some(n) = objective {
                        a.target = if n == 0 {
                            Objective::Score
                        } else {
                            Objective::Skill(n)
                        };
                    } else if matches!(a.target, Objective::Skill(_))
                        && state.range.objective().is_none()
                    {
                        a.target = Objective::Score;
                    }
                }
            }
            Event::Equipped(enabled) => state.include_equipped = enabled,
            Event::AssumeReforge(enabled) => {
                state.assume_reforge.0 = enabled;
                state.reforge_overrides.clear();
            }
            Event::ToggleReforgePreview(id) => {
                if !state.reforge_overrides.remove(&id) {
                    state.reforge_overrides.insert(id);
                }
                return Task::none();
            }
            Event::Strict(enabled) => state.strict = enabled,
            Event::FullSets(enabled) => state.full_sets = enabled,
            Event::Useful(index) => {
                if let Some(hero) = state.current() {
                    let mut useful = state.goal().effective_attributes(hero);
                    useful[index] = !useful[index];
                    state.useful = Some(useful);
                }
            }
            Event::Weight(index, weight) => {
                state.weights[index] = weight;
                if weight > 0
                    && let Some(useful) = &mut state.useful
                {
                    useful[index] = true;
                }
            }
            Event::ChooseAxis(axis) => {
                state.choosing_axis = axis;
                return Task::none();
            }
            Event::Analysis(options) => {
                if in_refine {
                    return Task::none();
                }
                let prev_page = state.tag_page;
                state.reference_menu = false;
                state.choosing_axis = false;
                if options.is_some() {
                    state.editing_link = None;
                }
                if prev_page != traits::Page::Links {
                    state.tag_page = traits::Page::Links;
                }
                if state.analysis == options {
                    return Task::none();
                }
                state.analysis = options;
            }
            Event::OpenSets(mode) => {
                if self.panel == Some(Panel::BatchRefine) {
                    state.batch.return_to_refine = true;
                }
                state.reference_menu = false;
                self.panel = Some(Panel::GearSets(mode));
                return Task::none();
            }
            Event::ClearExcluded => state.excluded.fill(false),
            Event::Exclude(index) => {
                state.excluded[index] = !state.excluded[index];
                if state.excluded[index] {
                    state.tags.remove(&Tag::Prefer(index));
                    for selected in &mut state.sets {
                        if *selected == Some(index) {
                            *selected = None;
                        }
                    }
                }
            }
            Event::Minimum(index, value) => {
                if value.len() > 6 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Task::none();
                }
                state.inputs[index] = value;
            }
            Event::Maximum(index, value) => {
                if value.len() > 6 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Task::none();
                }
                state.limits[index] = value;
            }
            Event::MainStat(index, stat) => state.main_stats[index] = stat,
            Event::ClearSets => state.sets.fill(None),
            Event::AddSet(index) | Event::CycleSet(index) => {
                let selected = state.sets.contains(&Some(index));
                let fits = selected_pieces(&state.sets) + SETS[index].2 <= 6
                    && !(selected && gear::single_effect_set(index));
                if fits && let Some(slot) = state.sets.iter_mut().find(|slot| slot.is_none()) {
                    *slot = Some(index);
                    state.excluded[index] = false;
                } else if selected && matches!(event, Event::CycleSet(_)) {
                    for slot in &mut state.sets {
                        if *slot == Some(index) {
                            *slot = None;
                        }
                    }
                } else {
                    return Task::none();
                }
            }
            Event::RemoveSet(index) => {
                if let Some(slot) = state.sets.iter_mut().rfind(|slot| **slot == Some(index)) {
                    *slot = None;
                }
            }
            Event::AskReset => {
                state.reset_confirm = true;
                return Task::none();
            }
            Event::Reset => {
                let snap = state.prefs.snapshot();
                let pref_changed = match state.write_current_pref(Default::default(), in_refine) {
                    Ok(changed) => changed,
                    Err(e) => {
                        state.notify(Notice::Failure, e);
                        return Task::none();
                    }
                };
                if in_refine {
                    let hero_id = state.hero.clone();
                    let had_override = state.batch.personal_overrides.contains_key(&hero_id);
                    if pref_changed || had_override {
                        let name = state
                            .current()
                            .map_or("当前英雄", |h| h.name.as_str())
                            .to_owned();
                        state.batch.push_undo(format!("重置 {name}"), snap);
                        state.batch.personal_overrides.remove(&hero_id);
                        state.batch.pending_heroes.insert(hero_id);
                        state.revision += 1;
                    }
                }
                state.adjusted = true;
                state.reset_confirm = false;
                state.reset_conditions();
                if in_refine {
                    state.refresh_counts();
                } else {
                    state.invalidate();
                }
                return Task::none();
            }
            Event::TogglePlanLock => {
                state.borrow_lock_on_install = !state.borrow_lock_on_install;
                #[cfg(not(test))]
                if let Err(error) =
                    Source::save_borrow_lock_on_install(state.borrow_lock_on_install)
                {
                    state.notify(Notice::Failure, error);
                }
                return Task::none();
            }
            Event::Solve => return state.generate(),
            Event::Solved(revision, result) => {
                state.running = false;
                if revision == state.revision {
                    match result {
                        Ok(plans) => {
                            state.applied = Some(state.goal());
                            state.refresh_equipped();
                            state.applied_analysis = state.analysis;
                            if state.analysis.is_some() {
                                // 当前穿戴也可能是前沿端点，保留它作为损失基准。
                                state.plans = plans;
                                state.selected = 0;
                            } else {
                                state.set_recommendations(plans, 0);
                            }
                            if state.plans.is_empty() {
                                state.notify(Notice::Success, "当前穿戴已是最优，暂无其他候选");
                            } else {
                                state.notify(
                                    Notice::Success,
                                    format!("已生成 {} 套配装方案", state.plans.len()),
                                );
                            }
                            state.sort = None;
                            state.secondary.clear();
                            state.roster = None;
                            return iced::widget::operation::snap_to(
                                "gear-results",
                                iced::widget::operation::RelativeOffset::START,
                            );
                        }
                        Err(error) => state.notify(Notice::Warning, error),
                    }
                }
                return Task::none();
            }
            Event::Select(index) => {
                state.selected = index;
                return Task::none();
            }
            Event::ResetSort => {
                state.sort = None;
                state.secondary.clear();
                state.multi_sort = false;
                return iced::widget::operation::snap_to(
                    "gear-results",
                    iced::widget::operation::RelativeOffset::START,
                );
            }
            Event::MultiSort => {
                if state.multi_sort {
                    state.multi_sort = false;
                    state.sort = None;
                    state.secondary.clear();
                    return iced::widget::operation::snap_to(
                        "gear-results",
                        iced::widget::operation::RelativeOffset::START,
                    );
                }
                // 开启多列排序时保留当前主排序作为第 1 优先级，便于直接追加第 2、3 列。
                state.multi_sort = true;
                return Task::none();
            }
            Event::RemoveSort(metric) => {
                if state.sort.is_some_and(|(m, _)| m == metric) {
                    state.sort = if state.secondary.is_empty() {
                        None
                    } else {
                        Some(state.secondary.remove(0))
                    };
                } else {
                    state.secondary.retain(|(m, _)| *m != metric);
                }
                return iced::widget::operation::snap_to(
                    "gear-results",
                    iced::widget::operation::RelativeOffset::START,
                );
            }
            Event::PlanLimit(value) => {
                if value.len() <= 3 && value.bytes().all(|b| b.is_ascii_digit()) {
                    state.plan_limit_input = value.clone();
                    if let Ok(n) = value.parse::<usize>()
                        && (gear::PLAN_LIMIT_MIN..=gear::PLAN_LIMIT_MAX).contains(&n)
                    {
                        state.plan_limit = n;
                        let _ = Source::save_plan_limit(n);
                    }
                }
                return Task::none();
            }
            Event::PlanLimitCommit => {
                let active = state.effective_plan_limit();
                if let Ok(n) = state.plan_limit_input.parse::<usize>()
                    && (gear::PLAN_LIMIT_MIN..=gear::PLAN_LIMIT_MAX).contains(&n)
                {
                    state.plan_limit = n;
                    state.plan_limit_input = n.to_string();
                    let _ = Source::save_plan_limit(n);
                } else {
                    state.plan_limit_input = active.to_string();
                }
                return Task::none();
            }
            Event::PlanLimitStep(delta) => {
                let next = (state.effective_plan_limit() as isize + delta as isize)
                    .clamp(gear::PLAN_LIMIT_MIN as isize, gear::PLAN_LIMIT_MAX as isize)
                    as usize;
                state.plan_limit = next;
                state.plan_limit_input = next.to_string();
                let _ = Source::save_plan_limit(next);
                return Task::none();
            }
            Event::Sort(metric) if state.multi_sort => {
                if let Some((key, desc)) = state.sort {
                    if key == metric {
                        state.sort = Some((metric, !desc));
                    } else if let Some((_, desc)) =
                        state.secondary.iter_mut().find(|(m, _)| *m == metric)
                    {
                        *desc = !*desc;
                    } else {
                        state.secondary.truncate(1);
                        state.secondary.push((metric, metric != Metric::Borrowed));
                    }
                } else {
                    state.sort = Some((metric, metric != Metric::Borrowed));
                }
                return iced::widget::operation::snap_to(
                    "gear-results",
                    iced::widget::operation::RelativeOffset::START,
                );
            }
            Event::Sort(metric) => {
                let descending = match state.sort {
                    Some((previous, desc)) if previous == metric => !desc,
                    _ => metric != Metric::Borrowed,
                };
                state.secondary.clear();
                state.sort = Some((metric, descending));
                return iced::widget::operation::snap_to(
                    "gear-results",
                    iced::widget::operation::RelativeOffset::START,
                );
            }
            Event::RosterTeam(ids) => {
                return self.enter_batch_with_ids(ids);
            }
            Event::Batch(command) => return self.batch_event(command),
            Event::BatchSingleReady(revision, hero_id, result) => {
                state.running = false;
                let pending_undo = state
                    .batch
                    .pending_single_undo
                    .take()
                    .filter(|(rev, _)| *rev == revision)
                    .map(|(_, snap)| snap);
                if state.revision == revision {
                    if let Some(snap) = pending_undo {
                        state.batch.push_undo_snapshot(snap);
                    }
                    let name = state
                        .catalog
                        .as_ref()
                        .and_then(|db| db.heroes.get(&hero_id))
                        .map_or(hero_id.as_str(), |h| h.name.as_str())
                        .to_owned();
                    match result {
                        Ok(plan) => {
                            state.batch.results.insert(hero_id.clone(), Arc::new(plan));
                            state.batch.skipped.remove(&hero_id);
                            state.batch.pending_heroes.remove(&hero_id);
                            state.sync_batch_to_roster();
                            state.notify(
                                Notice::Success,
                                format!("已为 {name} 单独重新配装并更新本批方案"),
                            );
                        }
                        Err(error) => {
                            state.batch.results.remove(&hero_id);
                            state.batch.pending_heroes.remove(&hero_id);
                            state.batch.skipped.insert(hero_id, error.clone());
                            state.sync_batch_to_roster();
                            state.notify(Notice::Warning, format!("{name} 单独配装失败：{error}"));
                        }
                    }
                }
                return Task::none();
            }
            Event::Roster(agent) => {
                if state.running || state.opening {
                    return Task::none();
                }
                let (Some(inventory), Some(catalog)) =
                    (state.inventory.clone(), state.catalog.clone())
                else {
                    return Task::none();
                };
                let mut request = gear::roster::Request {
                    include_equipped: state.include_equipped,
                    ..Default::default()
                };
                if let Some(hero) = state.current()
                    && state.owns_hero(hero)
                {
                    request.priority.push(hero.id.clone());
                    request.goals.insert(hero.id.clone(), state.goal());
                    if let Some(instance) = &hero.instance {
                        request.instances.insert(hero.id.clone(), instance.clone());
                    }
                }
                state.invalidate();
                state.running = true;
                let revision = state.revision;
                return background(Job::Solve(revision), move || {
                    let report = if agent {
                        gear::mcp::roster_preview(&inventory, &catalog)
                    } else {
                        request.run(&catalog, &inventory)
                    };
                    Event::RosterReady(revision, report.map(Arc::new))
                });
            }
            Event::RosterReady(revision, result) => {
                state.running = false;
                state.status.clear();
                if state.revision == revision {
                    match result {
                        Ok(report) => {
                            if state.batch.active {
                                state.batch.results.clear();
                                state.batch.skipped.clear();
                                for entry in &report.assigned {
                                    state
                                        .batch
                                        .results
                                        .insert(entry.hero.clone(), Arc::new(entry.plan.clone()));
                                }
                                for (id, reason) in &report.skipped {
                                    state.batch.skipped.insert(id.clone(), reason.clone());
                                }
                                state.batch.dirty = false;
                                state.batch.pending_heroes.clear();
                                let assigned_n = report.assigned.len();
                                let skipped_n = report.skipped.len();
                                state.roster = Some(report);
                                let msg = if skipped_n == 0 {
                                    format!("批量配装完成：{assigned_n} 位英雄已分配方案")
                                } else {
                                    format!(
                                        "批量配装完成：{assigned_n} 位已分配，{skipped_n} 位无可用方案"
                                    )
                                };
                                state.notify(
                                    if skipped_n == 0 {
                                        Notice::Success
                                    } else {
                                        Notice::Warning
                                    },
                                    msg,
                                );
                            } else {
                                state.roster = Some(report);
                                self.panel = Some(Panel::GearRoster);
                            }
                        }
                        Err(error) => state.notify(Notice::Failure, error),
                    }
                }
                return Task::none();
            }
            Event::ShowRoster => {
                self.panel = Some(Panel::GearRoster);
                return Task::none();
            }
            Event::InspectRoster(index) => {
                if state.running {
                    return Task::none();
                }
                let Some(entry) = state
                    .roster
                    .as_ref()
                    .and_then(|report| report.assigned.get(index))
                else {
                    return Task::none();
                };
                let hero = entry.hero.clone();
                let instance = entry.instance.clone();
                let goal = entry.goal.clone();
                let plan = entry.plan.clone();
                state.hero = hero;
                state.sync_instance(instance.as_deref());
                state.apply_goal(goal);
                state.set_recommendations(Arc::new(vec![plan]), 0);
                state.sort = None;
                state.secondary.clear();
                state.status = "全队方案预览".into();
                return self.update(Message::Dismiss);
            }
            Event::Undo => {
                return self.undo_last_build(gear::vault::folder());
            }
            Event::Share(enabled) => {
                if let Some(inventory) = &state.inventory {
                    match gear::mcp::share(inventory, enabled) {
                        Ok(()) => {
                            state.shared = enabled;
                            state.notify(
                                Notice::Success,
                                if enabled {
                                    "已开启 AI 助手读取权限"
                                } else {
                                    "已关闭 AI 助手读取"
                                },
                            );
                        }
                        Err(error) => state.notify(Notice::Failure, error),
                    }
                }
                return Task::none();
            }
            Event::Recommendation => {
                if let Some(inventory) = &state.inventory
                    && let Some(catalog) = &state.catalog
                {
                    match gear::mcp::recommendation(inventory, catalog) {
                        Ok((recommendation, plans)) => {
                            let gear::mcp::Recommendation {
                                hero,
                                goal,
                                selected,
                                note,
                                ..
                            } = recommendation;
                            state.exit_batch_for_single_hero();
                            state.reset();
                            state.invalidate();
                            state.hero = hero;
                            state.sync_instance(None);
                            state.apply_goal(goal);
                            state.set_recommendations(Arc::new(plans), selected);
                            state.notify(Notice::Success, note);
                        }
                        Err(error) => state.notify(Notice::Failure, error),
                    }
                }
                return Task::none();
            }
        }
        let pref_changed = if persist_pref {
            let pref = gear::prefs::HeroPref::from_goal(&state.goal());
            match state.write_current_pref(pref, in_refine) {
                Ok(changed) => changed,
                Err(e) => {
                    // 磁盘冲突或写入失败时，撤回本次尚未确认的界面编辑。
                    state.load_pref_for_current();
                    state.refresh_counts();
                    state.notify(Notice::Failure, e);
                    return Task::none();
                }
            }
        } else {
            false
        };
        if in_refine {
            let hero_id = state.hero.clone();
            let active_shared_override = refine_override
                .filter(|&field| state.batch.shared_override_hint(&hero_id, field).is_some());
            if !pref_changed && active_shared_override.is_none() {
                return Task::none();
            }
            if let Some(undo_snap) = pre_refine_undo {
                state.batch.push_undo_snapshot(undo_snap);
            }
            if let Some(field) = refine_override {
                state.batch.mark_override(&hero_id, field);
            }
            state.batch.pending_heroes.insert(hero_id);
        }
        if state.applied.is_none() {
            state.refresh_equipped();
        }
        if affects_candidates {
            state.refresh_candidates();
        }
        state.adjusted = true;
        state.reset_confirm = false;
        state.revision += 1;
        state.clear_notices();
        Task::none()
    }
}
