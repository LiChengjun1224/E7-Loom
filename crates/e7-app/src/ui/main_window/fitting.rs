use super::*;
use crate::gear::{
    self, Accessories, Accessory, Build, Catalog, Goal, Hero, Imprint, ImprintChoice, Inventory,
    LABELS, ROLES, SETS, SLOTS, Style, Tag, Tags, Worn,
};
use iced::Alignment::Center;
use iced::widget::column;

mod analysis;
mod cloud;
mod comparison;
mod hotspot;
mod library;
mod notice;
mod picker;
mod popup;
mod range;
mod skills;
mod traits;

use comparison::Metric;
use gear::sync::{Source, Stamp, Update};
use gear::{Analysis, Objective};
use popup::Popup;

// 三页共用常用目标的内容高度，末行下方保留与左右一致的 18 px。
pub(super) const TAG_PANEL_HEIGHT: u32 = 538;
const STAT_ORDER: [usize; LABELS.len()] = [0, 2, 1, 3, 4, 5, 6, 7, 8];
const MAIN_NAMES: [&str; 11] = [
    "攻击",
    "生命",
    "防御",
    "速度",
    "暴击率",
    "暴击伤害",
    "效果命中",
    "效果抗性",
    "攻击 %",
    "生命 %",
    "防御 %",
];
const STAT_NAMES: [&str; LABELS.len()] = [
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
const AMBER: iced::Color = iced::Color::from_rgb8(245, 195, 111);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BonusMenu {
    Exclusive,
    Imprint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetPicker {
    Required,
    Excluded,
}

#[derive(Debug, Clone)]
pub enum Event {
    Library(library::Command),
    Failed,
    Load,
    Loaded(Result<Arc<Catalog>, String>),
    Check(bool),
    Updated(Result<(Arc<Catalog>, String), String>),
    CheckApp(bool),
    AppChecked(bool, Result<Option<crate::app_update::ReleaseInfo>, String>),
    ApplyUpdate,
    UpdateTick,
    UpdateReady(Result<PathBuf, crate::app_update::DownloadError>),
    Browse,
    AnimationCleanup,
    NoticeHover(u64, bool),
    NoticeDismiss(u64),
    Poll,
    Automatic(bool),
    DefaultSource,
    File(Option<PathBuf>),
    Picked(u64, Option<PathBuf>),
    Imported(u64, Source, Result<Option<Update>, String>),
    SniffToggle,
    HotspotToggle,
    HotspotOpen,
    HotspotPoll,
    CaptureDone(Result<gear::capture::Report, String>),
    CloudOpen,
    CloudSummary(Result<(Stamp, Arc<gear::baili::Summary>), String>),
    CloudQuality(bool),
    CloudEmail(String),
    CloudCode(String),
    CloudSendCode,
    CloudCodeSent(Result<(), String>),
    CloudLogin,
    CloudLoggedIn(Result<String, String>),
    CloudAskSync,
    CloudCancelSync,
    CloudSync,
    CloudSynced(Result<(gear::capture::Report, Arc<gear::vault::CloudSyncResult>), String>),
    CloudLogout,
    CloudLoggedOut(Result<(), String>),
    Heroes,
    Picker(picker::Command),
    Hero(String),
    Instance(String, String),
    Artifacts,
    Imprint(Option<ImprintChoice>),
    Preview(Option<&'static Accessory>),
    UnequipArtifact,
    ArtifactLevel(u8),
    ExclusiveValue(u8),
    Menu(Option<BonusMenu>),
    OpenTags,
    TagPage(traits::Page),
    ReferenceMenu(bool),
    ReferenceBuild(usize),
    Draft(gear::Link),
    EditLink(Option<Tag>),
    ClearTags(&'static [Tag]),
    ResetTags,
    ToggleTag(Tag),
    Minimum(usize, String),
    Maximum(usize, String),
    MainStat(usize, Option<usize>),
    Range(range::Edit),
    Equipped(bool),
    Strict(bool),
    Useful(usize),
    Weight(usize, u8),
    Exclude(usize),
    ClearExcluded,
    Analysis(Option<Analysis>),
    ChooseAxis(bool),
    OpenSets(SetPicker),
    AddSet(usize),
    CycleSet(usize),
    RemoveSet(usize),
    ClearSets,
    AskReset,
    Reset,
    Solve,
    Solved(u64, Result<Arc<Vec<Build>>, String>),
    Select(usize),
    Sort(Metric),
    ResetSort,
    MultiSort,
    PlanLimit(String),
    Undo,
    Share(bool),
    Recommendation,
    Roster(bool),
    RosterTeam(Vec<String>),
    RosterReady(u64, Result<Arc<gear::roster::Report>, String>),
    InspectRoster(usize),
    ShowRoster,
}

#[derive(Default)]
pub(super) struct Fitting {
    library: library::State,
    picker: picker::State,
    catalog: Option<Arc<Catalog>>,
    loading: bool,
    equipped: Option<Build>,
    partial_worn: Option<[Option<gear::Piece>; 6]>,
    checking: bool,
    app_checking: bool,
    update_progress: Option<Arc<crate::app_update::DownloadProgress>>,
    pub(super) available_update: Option<crate::app_update::ReleaseInfo>,
    status: String,
    hero: String,
    instance: Option<Hero>,
    adjusted: bool,
    accessories: Accessories,
    pub(super) menu: Option<BonusMenu>,
    opening: bool,
    source: Option<Source>,
    stamp: Option<Stamp>,
    polling: bool,
    request: u64,
    source_error: String,
    inventory: Option<Arc<Inventory>>,
    external_heroes: std::cell::OnceCell<Vec<String>>,
    inputs: [String; LABELS.len()],
    limits: [String; LABELS.len()],
    analysis: Option<Analysis>,
    choosing_axis: bool,
    applied_analysis: Option<Analysis>,
    sets: [Option<usize>; 3],
    main_stats: [Option<usize>; 3],
    style: Option<Style>,
    tags: Tags,
    tag_page: traits::Page,
    pub(super) reference_menu: bool,
    reference_build: usize,
    tag_draft: gear::Link,
    editing_link: Option<Tag>,
    include_equipped: bool,
    strict: bool,
    useful: Option<[bool; LABELS.len()]>,
    imprint: Option<ImprintChoice>,
    weights: [u8; LABELS.len()],
    excluded: [bool; SETS.len()],
    running: bool,
    applied: Option<Goal>,
    available: [usize; 6],
    range: range::Range,
    set_problem: Option<String>,
    notices: Vec<NoticeEntry>,
    notice_seq: u64,
    exclusions: [std::collections::BTreeMap<&'static str, usize>; 6],
    revision: u64,
    plans: Arc<Vec<Build>>,
    selected: usize,
    sort: Option<(Metric, bool)>,
    multi_sort: bool,
    secondary: Vec<(Metric, bool)>,
    plan_limit: usize,
    plan_limit_input: String,
    changes: String,
    shared: bool,
    roster: Option<Arc<gear::roster::Report>>,
    sniff: Option<gear::capture::Sniffer>,
    capture_busy: bool,
    hotspot: hotspot::Hotspot,
    cloud: Option<String>,
    cloud_summary: Option<(Stamp, Arc<gear::baili::Summary>)>,
    cloud_quality: bool,
    cloud_email: String,
    cloud_code: String,
    cloud_stage: cloud::Stage,
    pub(super) cloud_confirm: bool,
    cloud_note: String,
    pub(super) reset_confirm: bool,
}

impl Fitting {
    pub(super) fn cancel_update(&mut self) {
        if let Some(progress) = self.update_progress.take() {
            progress.cancel();
        }
    }

    pub(super) fn busy_for_restart(&self) -> bool {
        self.hotspot.busy()
            || self.capture_busy
            || self.sniff.is_some()
            || self.running
            || self.library.busy
            || self.cloud_stage != cloud::Stage::Idle
            || self.update_progress.is_some()
    }

    fn importing_capture(&self) -> bool {
        self.capture_busy || matches!(self.cloud_stage, cloud::Stage::Login | cloud::Stage::Sync)
    }

    fn snapshot_label(&self) -> Option<&'static str> {
        let path = self.source.as_ref()?.file.as_ref()?;
        if *path == gear::cloud::output_path() {
            return Some("云同步");
        }
        (*path == gear::capture::output_path()).then_some("本地采集")
    }

    fn import_report(
        &mut self,
        label: &str,
        result: Result<gear::capture::Report, String>,
    ) -> Task<Message> {
        match result.and_then(|report| Ok((Source::selected(report.path.clone())?, report))) {
            Ok((source, report)) => {
                let mut message = format!(
                    "{label}完成 · 英雄 {} · 装备 {} · 神器 {} · 专属 {} · 跳过 {}",
                    report.heroes,
                    report.items,
                    report.artifacts,
                    report.exclusives,
                    report.skipped
                );
                if !report.notes.is_empty() {
                    message.push_str(" · ");
                    message.push_str(&report.notes.join("、"));
                }
                self.notify(
                    if report.skipped > 0 || !report.notes.is_empty() {
                        Notice::Warning
                    } else {
                        Notice::Success
                    },
                    message,
                );
                self.read_source(source, true)
            }
            Err(error) => {
                self.notify(Notice::Failure, error);
                Task::none()
            }
        }
    }

    fn initial_load_pending(&self) -> bool {
        self.loading
            || self.inventory.is_none()
                && (self.request == 1 && self.polling
                    || self.using_library_source() && self.library.busy)
    }

    fn focus_imported_hero(&mut self) {
        let Some(inventory) = &self.inventory else {
            return;
        };
        let imported = self.owned_ids();
        let id = inventory
            .last_saved()
            .filter(|id| imported.iter().any(|s| s == id))
            .or_else(|| imported.first().map(String::as_str))
            .unwrap_or_default();
        self.hero = id.to_owned();
        self.sync_instance(None);
    }

    fn sync_instance(&mut self, preferred: Option<&str>) {
        self.instance = None;
        let (Some(inventory), Some(hero)) = (
            &self.inventory,
            self.catalog
                .as_ref()
                .and_then(|db| db.heroes.get(&self.hero)),
        ) else {
            return;
        };
        let mut matches = Worn::instances(&inventory.worn, hero);
        let Some(first) = matches.next() else { return };
        if matches.next().is_none() {
            return;
        }
        let record = Worn::instances(&inventory.worn, hero)
            .find(|record| record.instance.as_deref() == preferred)
            .unwrap_or(first);
        let mut selected = hero.clone();
        selected.instance.clone_from(&record.instance);
        self.instance = Some(selected);
    }

    fn current(&self) -> Option<&Hero> {
        self.instance
            .as_ref()
            .filter(|hero| hero.id == self.hero)
            .or_else(|| self.catalog.as_ref()?.heroes.get(&self.hero))
    }
    pub(super) fn effective_plan_limit(&self) -> usize {
        if self.plan_limit == 0 {
            gear::PLAN_LIMIT
        } else {
            self.plan_limit
                .clamp(gear::PLAN_LIMIT_MIN, gear::PLAN_LIMIT_MAX)
        }
    }
    pub(super) fn plan_limit_display(&self) -> &str {
        if self.plan_limit_input.is_empty() && self.plan_limit == 0 {
            "30"
        } else {
            &self.plan_limit_input
        }
    }
    fn goal(&self) -> Goal {
        let mut goal = Goal {
            style: self.style,
            tags: self.tags.clone(),
            reference_build: if self.tags.iter().any(|t| matches!(t, Tag::Reference(_))) {
                self.reference_build
            } else {
                0
            },
            minimum: std::array::from_fn(|index| self.inputs[index].parse().unwrap_or_default()),
            maximum: std::array::from_fn(|index| self.limits[index].parse().ok()),
            main_stats: self
                .main_stats
                .map(|entry| entry.map(|index| gear::ATTRS[index].to_owned())),
            accessories: self.accessories.clone(),
            sets: self
                .sets
                .iter()
                .flatten()
                .map(|index| SETS[*index].0.to_owned())
                .collect(),
            include_equipped: self.include_equipped,
            only_current: !self.include_equipped,
            strict: self.strict,
            useful: self.useful,
            weights: self.weights,
            excluded_sets: SETS
                .iter()
                .zip(self.excluded)
                .filter(|(_, exclude)| *exclude)
                .map(|(set, _)| set.0.to_owned())
                .collect(),
            imprint: self.imprint,
            plan_limit: self.effective_plan_limit(),
            ..Default::default()
        };
        self.range.apply(&mut goal);
        if let Some(a) = self.analysis {
            goal.damage_skill = match a.target {
                Objective::Skill(n) => Some(n),
                _ => None,
            };
            if goal.damage_skill.is_some() {
                goal.battle.template = true;
            }
        }
        goal
    }
    fn read_source(&mut self, source: Source, manual: bool) -> Task<Message> {
        self.request += 1;
        let request = self.request;
        self.polling = true;
        self.opening = manual || self.inventory.is_none() && self.source_error.is_empty();
        let previous = if manual { None } else { self.stamp.clone() };
        background(move || {
            let result = source.poll(previous.as_ref());
            Event::Imported(request, source, result)
        })
    }

    fn invalidate(&mut self) {
        self.revision += 1;
        self.applied = None;
        self.applied_analysis = None;
        self.menu = None;
        self.plans = Arc::default();
        self.selected = 0;
        self.sort = None;
        self.secondary.clear();
        self.roster = None;
        self.refresh_counts();
    }
    fn refresh_candidates(&mut self) {
        let mut counts = [0; 6];
        let mut slots = [0u8; SETS.len()];
        let mut exclusions = std::array::from_fn(|_| std::collections::BTreeMap::new());
        if let (Some(inventory), Some(hero)) = (&self.inventory, self.current()) {
            let goal = self.goal();
            let record = Worn::for_hero(&inventory.worn, hero);
            let rejection = goal.piece_filter(hero, record);
            for piece in &inventory.items {
                if let Some(reason) = rejection(piece) {
                    *exclusions[piece.slot].entry(reason).or_insert(0usize) += 1;
                } else {
                    counts[piece.slot] += 1;
                    slots[piece.set] |= 1 << piece.slot;
                }
            }
        }
        self.available = counts;
        self.exclusions = exclusions;
        self.set_problem = range::set_conflict(self.sets, slots);
    }
    fn refresh_counts(&mut self) {
        self.refresh_candidates();
        self.refresh_equipped();
    }
    fn refresh_equipped(&mut self) {
        let Some((inventory, hero)) = self.inventory.as_ref().zip(self.current()) else {
            self.equipped = None;
            self.partial_worn = None;
            return;
        };
        let mut goal = self.applied.clone().unwrap_or_else(|| self.goal());
        goal.imprint = None;
        goal.accessories = Accessories::default();
        let (build, slots) = inventory.current_equipment(hero, &goal);
        self.partial_worn = build.is_none().then(|| slots.map(|piece| piece.cloned()));
        self.equipped = build;
    }
    fn set_recommendations(&mut self, mut plans: Arc<Vec<Build>>, mut selected: usize) {
        if let Some(current) = &self.equipped {
            let mut current_ids: Vec<&str> = current.pieces.iter().map(|p| p.id.as_str()).collect();
            current_ids.sort_unstable();
            let mut kept = 0;
            Arc::make_mut(&mut plans).retain(|plan| {
                let mut plan_ids: Vec<&str> = plan.pieces.iter().map(|p| p.id.as_str()).collect();
                plan_ids.sort_unstable();
                let same = plan_ids == current_ids;
                if same && kept < selected {
                    selected -= 1;
                }
                kept += usize::from(!same);
                !same
            });
        }
        self.selected = selected.min(plans.len().saturating_sub(1));
        self.plans = plans;
    }
    fn changed(&self) -> bool {
        self.applied
            .as_ref()
            .is_some_and(|goal| *goal != self.goal() || self.analysis != self.applied_analysis)
    }
    fn notice_deadline(&self) -> Option<Instant> {
        self.notices.iter().filter_map(NoticeEntry::deadline).min()
    }

    #[cfg(test)]
    fn latest_notice(&self) -> Option<&NoticeEntry> {
        self.notices.first()
    }
    fn clear_notices(&mut self) {
        self.notices.clear();
    }
    fn notify(&mut self, kind: Notice, message: impl Into<String>) {
        push_notice(&mut self.notices, &mut self.notice_seq, kind, message);
    }
    fn generate(&mut self) -> Task<Message> {
        if self.running || self.opening {
            return Task::none();
        }
        let Some(inventory) = self.inventory.clone() else {
            self.notify(Notice::Warning, "请先导入装备数据，再生成方案");
            return Task::none();
        };
        let Some(hero) = self.current().cloned() else {
            self.notify(Notice::Warning, "先选择要配装的英雄");
            return Task::none();
        };
        self.refresh_candidates();
        if let Some(message) = self.range_problem() {
            self.notify(Notice::Warning, message);
            return Task::none();
        }
        if let Some(message) = self.damage_problem() {
            self.range.edit(range::Edit::Show(true));
            self.notify(Notice::Warning, message);
            return Task::none();
        }
        self.menu = None;
        self.reset_confirm = false;
        self.clear_notices();
        self.revision += 1;
        self.running = true;
        let goal = self.goal();
        let analysis = self.analysis;
        let revision = self.revision;
        background(move || {
            Event::Solved(
                revision,
                match analysis {
                    Some(options) => gear::analyze(&inventory, &hero, &goal, options),
                    None => gear::solve(&inventory, &hero, &goal),
                }
                .map(Arc::new),
            )
        })
    }
    fn reset_conditions(&mut self) {
        self.analysis = None;
        self.choosing_axis = false;
        self.range = Default::default();
        self.inputs = Default::default();
        self.style = None;
        self.tags.clear();
        self.reference_menu = false;
        self.reference_build = 0;
        self.tag_page = Default::default();
        self.tag_draft = Default::default();
        self.editing_link = None;
        self.sets = [None; 3];
        self.limits = Default::default();
        self.main_stats = [None; 3];
        self.accessories = Accessories::default();
        self.include_equipped = false;
        self.strict = false;
        self.useful = None;
        self.weights = [0; LABELS.len()];
        self.excluded.fill(false);
        self.imprint = None;
    }
    fn reset(&mut self) {
        self.reset_confirm = false;
        self.reset_conditions();
        // 回到未生成配装时的状态：清空已应用条件与方案列表，
        // 可用件数按默认条件（仅自身装备）重新计数，正在进行的计算一并作废。
        self.invalidate();
    }
    fn sync(&mut self, path: Option<PathBuf>) -> Task<Message> {
        if self.checking {
            return Task::none();
        }
        let Some(catalog) = self.catalog.as_mut() else {
            return Task::none();
        };
        if path.is_none() {
            Arc::make_mut(catalog).mark_attempt();
        }
        let catalog = Arc::clone(catalog);
        self.checking = true;
        background(move || {
            Event::Updated(
                catalog
                    .update(path.as_deref())
                    .map(|(db, note)| (Arc::new(db), note)),
            )
        })
    }
}

fn selected_pieces(sets: &[Option<usize>; 3]) -> u8 {
    sets.iter().flatten().map(|&index| SETS[index].2).sum()
}

/// Group identical selected sets adjacent in first-seen order without mutating `sets`.
fn ordered_sets(sets: &[Option<usize>; 3]) -> Vec<usize> {
    let mut out = Vec::with_capacity(sets.len());
    for &index in sets.iter().flatten() {
        if out.contains(&index) {
            continue;
        }
        for &entry in sets.iter().flatten() {
            if entry == index {
                out.push(entry);
            }
        }
    }
    out
}

fn background(job: impl FnOnce() -> Event + Send + 'static) -> Task<Message> {
    Task::perform(
        async move { tokio::task::spawn_blocking(job).await },
        |result| Message::Gear(result.unwrap_or(Event::Failed)),
    )
}

impl ShopBotApp {
    pub(super) fn gear_events(&self) -> Subscription<Message> {
        let hotspot = if self.fitting.hotspot.busy() {
            iced::time::every(Duration::from_millis(300)).map(|_| Message::Gear(Event::HotspotPoll))
        } else {
            Subscription::none()
        };
        let update_poll = if self.fitting.update_progress.is_some() {
            iced::time::every(Duration::from_millis(200)).map(|_| action(Event::UpdateTick))
        } else if self.fitting.sniff.is_some() {
            iced::time::every(Duration::from_millis(400)).map(|_| action(Event::UpdateTick))
        } else {
            Subscription::none()
        };
        let files = if self.page == Page::Library && self.panel.is_none() {
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Window(window::Event::FileDropped(path)) => {
                    Some(action(Event::Library(library::Command::Preview(path))))
                }
                _ => None,
            })
        } else if self.page == Page::Gear && self.panel.is_none() {
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Window(window::Event::FileDropped(path)) => {
                    Some(Message::Gear(Event::File(Some(path))))
                }
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    ..
                })
                | iced::Event::Window(window::Event::Unfocused) => Some(action(Event::Menu(None))),
                _ => None,
            })
        } else {
            Subscription::none()
        };
        let weekly = match &self.fitting.catalog {
            Some(catalog) if !self.fitting.checking => {
                Subscription::run_with(catalog.checked, |checked| {
                    let delay = Duration::from_secs(Catalog::remaining(*checked));
                    iced::futures::stream::once(async move {
                        tokio::time::sleep(delay).await;
                        action(Event::Check(false))
                    })
                })
            }
            _ => Subscription::none(),
        };
        let sync = if self.page == Page::Gear
            && (self.fitting.inventory.is_none() || self.fitting.snapshot_label().is_none())
            && (!self.fitting.using_library_source() || !self.fitting.library.initialized)
            && self
                .fitting
                .source
                .as_ref()
                .is_none_or(|source| !source.paused)
        {
            iced::time::every(Duration::from_secs(2)).map(|_| action(Event::Poll))
        } else {
            Subscription::none()
        };
        // 动画由控件按需刷新。仅在通知过期或补位结束时释放关联数据。
        let deadline = self
            .fitting
            .notice_deadline()
            .into_iter()
            .chain(self.fitting.library.motion_deadline())
            .min();
        let cleanup = if let Some(deadline) = deadline {
            Subscription::run_with(deadline, |deadline| {
                let deadline = *deadline;
                iced::futures::stream::once(async move {
                    tokio::time::sleep_until(deadline.into()).await;
                    action(Event::AnimationCleanup)
                })
            })
        } else {
            Subscription::none()
        };
        Subscription::batch([hotspot, update_poll, files, weekly, sync, cleanup])
    }

    pub(super) fn gear_event(&mut self, event: Event) -> Task<Message> {
        let before = self.fitting.source_error.clone();
        let task = self.handle_gear_event(event);
        let state = &mut self.fitting;
        if !state.source_error.is_empty() && state.source_error != before {
            state.notify(Notice::Failure, state.source_error.clone());
        }
        task
    }

    fn handle_gear_event(&mut self, event: Event) -> Task<Message> {
        let state = &mut self.fitting;
        let affects_candidates = match &event {
            Event::Imprint(_)
            | Event::Preview(_)
            | Event::UnequipArtifact
            | Event::ArtifactLevel(_)
            | Event::ExclusiveValue(_)
            | Event::Analysis(_)
            | Event::Range(_)
            | Event::Maximum(..) => false,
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
        ) {
            state.reset_confirm = false;
        }
        match event {
            Event::Library(command) => {
                let request = state.request;
                let was_library = state.using_library_source();
                let task = self.library_event(command);
                let state = &mut self.fitting;
                if state.request != request && state.using_library_source() {
                    if !was_library && let Err(error) = Source::library().remember() {
                        state.source_error = error;
                    }
                    let sharing = match &state.inventory {
                        Some(inventory) => gear::mcp::switch_inventory(inventory),
                        None => gear::mcp::stop_sharing().map(|_| false),
                    };
                    match sharing {
                        Ok(enabled) => state.shared = enabled,
                        Err(error) => state.source_error = error,
                    }
                }
                return task;
            }
            Event::Failed => {
                state.loading = false;
                state.opening = false;
                state.polling = false;
                state.running = false;
                state.checking = false;
                state.app_checking = false;
                if let Some(progress) = state.update_progress.take() {
                    progress.cancel();
                }
                state.capture_busy = false;
                state.cloud_stage = cloud::Stage::Idle;
                state.cloud_confirm = false;
                state.status.clear();
                state.notify(Notice::Failure, "操作未完成，请重试");
                return Task::none();
            }
            Event::Load => {
                if state.loading || state.catalog.is_some() {
                    return Task::none();
                }
                state.loading = true;
                return background(|| Event::Loaded(Catalog::load().map(Arc::new)));
            }
            Event::Loaded(result) => {
                state.loading = false;
                match result {
                    Ok(catalog) => {
                        state.catalog = Some(catalog);
                        let saved_limit = Source::load_plan_limit();
                        state.plan_limit = saved_limit;
                        state.plan_limit_input = saved_limit.to_string();
                        state.library.invalidate_matches();
                        state.focus_imported_hero();
                        state.invalidate();
                        let library = state.source.get_or_insert_with(Source::restore).library
                            && !state.opening;
                        let check = self.gear_event(Event::Check(false));
                        return if self.page == Page::Library || library {
                            Task::batch([self.open_library(), check])
                        } else {
                            check
                        };
                    }
                    Err(message) => {
                        state.status = message.clone();
                        state.notify(Notice::Failure, message)
                    }
                }
                return Task::none();
            }
            Event::Check(force) => {
                let catalog = if force || state.catalog.as_ref().is_some_and(|db| db.due()) {
                    state.sync(None)
                } else {
                    Task::none()
                };
                if force {
                    let app = self.gear_event(Event::CheckApp(true));
                    return Task::batch([catalog, app]);
                }
                return catalog;
            }
            Event::CheckApp(manual) => {
                if state.app_checking || state.update_progress.is_some() {
                    return Task::none();
                }
                state.app_checking = true;
                return background(move || {
                    Event::AppChecked(manual, crate::app_update::check_latest())
                });
            }
            Event::AppChecked(manual, result) => {
                state.app_checking = false;
                match result {
                    Ok(Some(release)) => {
                        let tag = release.tag.clone();
                        let message = if release.can_self_update() {
                            format!("发现新版本 {tag}，点击「更新 {tag}」即可应用内更新")
                        } else {
                            format!("发现新版本 {tag}，点击「下载 {tag}」前往 GitHub 下载")
                        };
                        state.available_update = Some(release);
                        state.notify(Notice::Warning, message);
                    }
                    Ok(None) => {
                        state.available_update = None;
                        if manual {
                            state.notify(
                                Notice::Success,
                                format!("当前已是最新版本 v{}", crate::app_update::CURRENT_VERSION),
                            );
                        }
                    }
                    Err(error) => {
                        if manual {
                            state.notify(Notice::Failure, format!("检查软件更新失败：{error}"));
                        }
                    }
                }
                return Task::none();
            }
            Event::ApplyUpdate => {
                if let Some(progress) = &state.update_progress {
                    if progress.phase() != crate::app_update::Phase::Verifying {
                        progress.cancel();
                    }
                    return Task::none();
                }
                let Some(release) = state.available_update.clone() else {
                    return Task::none();
                };
                if !release.can_self_update() {
                    match crate::app_update::open_releases_page(&release.html_url) {
                        Ok(()) => state.notify(
                            Notice::Success,
                            "已打开 GitHub 下载页面（便携版请手动下载替换）",
                        ),
                        Err(error) => state.notify(Notice::Failure, error),
                    }
                    return Task::none();
                }
                if self.is_running
                    || self.preview_busy
                    || self.export_busy
                    || self.fitting.busy_for_restart()
                {
                    self.fitting
                        .notify(Notice::Warning, "请先停止当前任务或操作，再安装更新");
                    return Task::none();
                }
                let progress = Arc::new(crate::app_update::DownloadProgress::new());
                let worker_progress = Arc::clone(&progress);
                self.fitting.update_progress = Some(progress);
                self.fitting.notify(
                    Notice::Warning,
                    format!("正在下载 {}（再次点击按钮可取消并保留进度）", release.tag),
                );
                return background(move || {
                    Event::UpdateReady(crate::app_update::download_and_verify(
                        &release,
                        worker_progress,
                    ))
                });
            }
            Event::UpdateTick => return Task::none(),
            Event::UpdateReady(result) => {
                state.update_progress = None;
                let path = match result {
                    Ok(path) => path,
                    Err(crate::app_update::DownloadError::Cancelled) => {
                        state.notify(Notice::Warning, "已取消下载，下次点击可断点续传");
                        return Task::none();
                    }
                    Err(crate::app_update::DownloadError::Failed(error)) => {
                        state.notify(Notice::Failure, error);
                        return Task::none();
                    }
                };
                if self.is_running
                    || self.preview_busy
                    || self.export_busy
                    || self.fitting.busy_for_restart()
                {
                    self.fitting.notify(
                        Notice::Warning,
                        "安装包已校验就绪，请先停止当前任务后再点击更新",
                    );
                    return Task::none();
                }
                if let Err(error) = crate::app_update::launch_installer(&path) {
                    self.fitting.notify(Notice::Failure, error);
                    return Task::none();
                }
                self.fitting.stop_hotspot();
                self.request_stop();
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_millis(1500));
                    std::process::exit(0);
                });
                return iced::exit::<Message>();
            }
            Event::Updated(result) => {
                state.checking = false;
                state.app_checking = false;
                if let Some(progress) = state.update_progress.take() {
                    progress.cancel();
                }
                match result {
                    Ok((catalog, note)) => {
                        let previous = state.current().cloned();
                        state.notify(Notice::Success, note);
                        state.library.refresh_catalog(&catalog);
                        state.external_heroes.take();
                        state.catalog = Some(catalog);
                        state.picker.invalidate();
                        state.sync_instance(
                            previous.as_ref().and_then(|hero| hero.instance.as_deref()),
                        );
                        if previous.as_ref() != state.current() {
                            state.invalidate();
                        }
                    }
                    Err(error) => state.notify(Notice::Failure, error),
                }
                return Task::none();
            }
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
            Event::Poll => {
                if state.opening
                    || state.polling
                    || state.library.busy
                    || state.importing_capture()
                    || self.panel.is_some()
                {
                    return Task::none();
                }
                let source = state.source.get_or_insert_with(Source::restore).clone();
                if source.library {
                    if state.library.initialized {
                        return Task::none();
                    }
                    return self.open_library();
                }
                if source.paused || state.inventory.is_some() && state.snapshot_label().is_some() {
                    return Task::none();
                }
                return state.read_source(source, false);
            }
            Event::Automatic(enabled) => {
                if state.using_library_source()
                    || state.snapshot_label().is_some()
                    || state.opening
                    || state.library.busy
                {
                    return Task::none();
                }
                state.request += 1;
                state.polling = false;
                state.opening = false;
                let source = state.source.get_or_insert_with(Source::restore);
                source.paused = !enabled;
                state.source_error = source.remember().err().unwrap_or_default();
                return self.gear_event(Event::Poll);
            }
            Event::DefaultSource | Event::Browse | Event::File(Some(_))
                if state.importing_capture() =>
            {
                state.opening = false;
                state.notify(Notice::Warning, "正在处理当前数据，请稍后再切换");
                return Task::none();
            }
            Event::DefaultSource => {
                if state.opening || state.library.busy {
                    return Task::none();
                }
                return state.read_source(Source::default(), true);
            }
            Event::Browse => {
                if state.opening || state.library.busy {
                    return Task::none();
                }
                state.request += 1;
                state.polling = false;
                state.opening = true;
                let request = state.request;
                return background(move || Event::Picked(request, gear::browse(false)));
            }
            Event::Picked(request, path) => {
                if request != state.request {
                    return Task::none();
                }
                return self.gear_event(Event::File(path));
            }
            Event::File(path) => {
                state.opening = false;
                let Some(path) = path else {
                    return Task::none();
                };
                if path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("apk"))
                {
                    return state.sync(Some(path));
                }
                if path.extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("pcap") || ext.eq_ignore_ascii_case("pcapng")
                }) {
                    if state.sniff.is_some() || state.library.busy {
                        return Task::none();
                    }
                    state.capture_busy = true;
                    return background(move || {
                        Event::CaptureDone(gear::capture::finish_capture(&path, "pcap-file"))
                    });
                }
                return match Source::selected(path) {
                    Ok(source) => state.read_source(source, true),
                    Err(error) => {
                        if self.page == Page::Library {
                            state.source_error = error;
                        } else {
                            state.notify(Notice::Failure, error);
                        }
                        Task::none()
                    }
                };
            }
            Event::Imported(request, source, result) => {
                if request != state.request {
                    return Task::none();
                }
                state.polling = false;
                let manual = state.opening;
                state.opening = false;
                match result {
                    Ok(None) => state.source_error.clear(),
                    Ok(Some(Update { stamp, inventory })) => {
                        if self.panel == Some(Panel::CloudSync)
                            && stamp.path == gear::cloud::output_path()
                        {
                            state.cloud_summary = Some((
                                stamp.clone(),
                                Arc::new(gear::baili::Summary::from_items(&inventory.items)),
                            ));
                        }
                        let same = state.inventory.as_ref().is_some_and(|old| {
                            old.path == inventory.path && old.same_loadout(&inventory)
                        });
                        state.source_error.clear();
                        match gear::mcp::switch_inventory(&inventory) {
                            Ok(shared) => state.shared = shared,
                            Err(error) => {
                                state.source_error = error;
                                return Task::none();
                            }
                        }
                        if manual && self.page == Page::Library && state.managing_sources() {
                            self.close_library_facets();
                            self.page = Page::Gear;
                        }
                        let state = &mut self.fitting;
                        if state.source.as_ref() != Some(&source) {
                            if let Err(error) = source.remember() {
                                state.source_error = error;
                            }
                            state.source = Some(source);
                        }
                        if same {
                            if manual {
                                state.notify(Notice::Success, "装备已是最新，无需重新载入");
                            }
                            state.stamp = Some(stamp);
                            if !state.using_library_source() {
                                return self.library_event(library::Command::Refresh);
                            }
                            return Task::none();
                        }
                        let first = state.inventory.is_none();
                        state.changes = state
                            .inventory
                            .as_ref()
                            .and_then(|old| inventory.changes(old))
                            .unwrap_or_default();
                        state.status = if state.changes.is_empty() {
                            format!(
                                "{} · 已载入{}",
                                local_hhmmss(),
                                state.snapshot_label().unwrap_or("外部文件")
                            )
                        } else {
                            state.changes.clone()
                        };
                        state.stamp = Some(stamp);
                        let preferred = state.current().and_then(|hero| hero.instance.clone());
                        state.picker.invalidate();
                        state.external_heroes.take();
                        if manual && state.notice_deadline().is_none() {
                            state.notify(
                                Notice::Success,
                                format!("已载入 {} 件装备", inventory.items.len()),
                            );
                        }
                        state.inventory = Some(inventory);
                        if first && !state.adjusted || state.current().is_none() {
                            state.focus_imported_hero();
                            state.reset();
                        } else {
                            state.sync_instance(preferred.as_deref());
                            state.invalidate();
                        }
                        if !state.using_library_source() {
                            return self.library_event(library::Command::Refresh);
                        }
                        return Task::none();
                    }
                    Err(message)
                        if state.source.as_ref() != Some(&source) && self.page != Page::Library =>
                    {
                        state.notify(Notice::Failure, message)
                    }
                    Err(message) => state.source_error = message,
                }
                return Task::none();
            }
            Event::SniffToggle => {
                if state.importing_capture() || state.opening || state.library.busy {
                    return Task::none();
                }
                if let Some(sniffer) = state.sniff.take() {
                    state.capture_busy = true;
                    return background(move || {
                        Event::CaptureDone(gear::capture::finish_sniff(sniffer))
                    });
                }
                match gear::capture::Sniffer::start() {
                    Ok(sniffer) => {
                        state.status = "正在采集游戏流量，请登录游戏进入大厅".into();
                        state.sniff = Some(sniffer);
                    }
                    Err(error) => state.notify(Notice::Failure, error),
                }
                return Task::none();
            }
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
            Event::CaptureDone(result) => {
                state.capture_busy = false;
                state.status.clear();
                return state.import_report("采集", result);
            }
            Event::CloudOpen => {
                let open = self.show_panel(Panel::CloudSync);
                let state = &mut self.fitting;
                if state.cloud_stage != cloud::Stage::Idle {
                    return open;
                }
                let (email, stamp) = gear::cloud::account().unzip();
                state.cloud = email;
                state.cloud_note.clear();
                let Some(stamp) = stamp.flatten() else {
                    state.cloud_summary = None;
                    return open;
                };
                if state
                    .cloud_summary
                    .as_ref()
                    .is_some_and(|(cached, _)| cached == &stamp)
                {
                    return open;
                }
                state.cloud_summary = None;
                state.cloud_stage = cloud::Stage::Reading;
                let current = state
                    .inventory
                    .clone()
                    .filter(|_| state.stamp.as_ref() == Some(&stamp));
                return Task::batch([
                    open,
                    background(move || {
                        let data =
                            current.map_or_else(|| Inventory::load(&stamp.path).map(Arc::new), Ok);
                        Event::CloudSummary(data.map(|inv| {
                            (
                                stamp,
                                Arc::new(gear::baili::Summary::from_items(&inv.items)),
                            )
                        }))
                    }),
                ]);
            }
            Event::CloudSummary(result) => {
                state.cloud_stage = cloud::Stage::Idle;
                match result {
                    Ok(data) => state.cloud_summary = Some(data),
                    Err(error) => state.cloud_note = error,
                }
                return Task::none();
            }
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
            Event::CloudSendCode => {
                if state.cloud_stage != cloud::Stage::Idle {
                    return Task::none();
                }
                let email = state.cloud_email.clone();
                state.cloud_stage = cloud::Stage::Code;
                state.cloud_note.clear();
                return background(move || Event::CloudCodeSent(gear::cloud::send_code(&email)));
            }
            Event::CloudCodeSent(result) => {
                state.cloud_stage = cloud::Stage::Idle;
                match result {
                    Ok(()) => {
                        state.cloud_note = "验证码已发送，请查收邮箱（含垃圾邮件）".into();
                    }
                    Err(error) => {
                        state.cloud_note.clone_from(&error);
                        state.notify(Notice::Failure, error);
                    }
                }
                return Task::none();
            }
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
            Event::CloudLogin => {
                if state.cloud_stage != cloud::Stage::Idle {
                    return Task::none();
                }
                let email = state.cloud_email.clone();
                let code = state.cloud_code.clone();
                state.cloud_stage = cloud::Stage::Login;
                state.cloud_confirm = false;
                state.cloud_note.clear();
                return background(move || Event::CloudLoggedIn(gear::cloud::login(&email, &code)));
            }
            Event::CloudLoggedIn(result) => match result {
                Ok(email) => {
                    state.cloud = Some(email);
                    state.cloud_summary = None;
                    state.cloud_code.clear();
                    state.cloud_stage = cloud::Stage::Idle;
                    if state.inventory.is_some() || !state.library.entries.is_empty() {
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
            Event::CloudAskSync => {
                if state.cloud_stage != cloud::Stage::Idle {
                    return Task::none();
                }
                if state.cloud.is_none() {
                    state.notify(Notice::Warning, "请先登录百里账号");
                    return Task::none();
                }
                if state.catalog.is_none() {
                    state.notify(Notice::Warning, "英雄图鉴尚未加载完成，请稍后再同步");
                    return Task::none();
                }
                state.cloud_confirm = true;
                return Task::none();
            }
            Event::CloudCancelSync => {
                state.cloud_confirm = false;
                return Task::none();
            }
            Event::CloudSync => {
                if state.cloud_stage != cloud::Stage::Idle {
                    return Task::none();
                }
                if state.cloud.is_none() {
                    state.notify(Notice::Warning, "请先登录百里账号");
                    return Task::none();
                }
                let Some(catalog) = state.catalog.clone() else {
                    state.cloud_confirm = false;
                    state.notify(Notice::Warning, "英雄图鉴尚未加载完成，请稍后再同步");
                    return Task::none();
                };
                state.cloud_confirm = false;
                state.cloud_stage = cloud::Stage::Sync;
                state.cloud_note.clear();
                let previous = state
                    .using_library_source()
                    .then(|| state.library.active.clone())
                    .flatten();
                return background(move || {
                    let result = (|| {
                        let (report, synced) =
                            gear::cloud::sync_inventory(previous.as_deref(), catalog.as_ref())?;
                        Ok((report, Arc::new(synced)))
                    })();
                    Event::CloudSynced(result)
                });
            }
            Event::CloudSynced(result) => {
                state.cloud_stage = cloud::Stage::Idle;
                match result {
                    Ok((report, synced)) => {
                        let kept_copies = synced.kept_copies;
                        let removed_units = synced.removed_units;
                        let unequipped = synced.unequipped_pieces;
                        let stored = synced.stored_units;
                        let stored_items = synced.stored_items;
                        let entries = synced.entries.clone();
                        let snapshot = Arc::new(synced.snapshot.clone());
                        state.request += 1;
                        state.polling = false;
                        state.opening = false;
                        state.changes.clear();
                        state.source_error.clear();
                        if let Err(error) = gear::sync::Source::library().remember() {
                            state.source_error = error;
                        }
                        state.library.entries = entries;
                        state.library.active = Some(snapshot.clone());
                        state.library.preview = None;
                        state.library.initialized = true;
                        state.library.invalidate_matches();
                        state.library.selected = None;
                        if self.panel == Some(Panel::Vault) {
                            self.panel = None;
                        }
                        state.source = Some(Source::library());
                        state.inventory = snapshot.inventory.clone();
                        let sharing = match &state.inventory {
                            Some(inventory) => gear::mcp::switch_inventory(inventory),
                            None => gear::mcp::stop_sharing().map(|_| false),
                        };
                        match sharing {
                            Ok(enabled) => state.shared = enabled,
                            Err(error) => state.source_error = error,
                        }
                        state.external_heroes.take();
                        state.picker.invalidate();
                        state.stamp = Stamp::read(&report.path);
                        state.cloud_summary = state.stamp.clone().zip(
                            snapshot
                                .inventory
                                .as_deref()
                                .map(|inv| Arc::new(gear::baili::Summary::from_items(&inv.items))),
                        );
                        state.hero.clear();
                        state.instance = None;
                        state.focus_imported_hero();
                        state.reset();
                        state.status = format!("资源库 · {}", snapshot.entry.name);
                        let mut message = format!(
                            "云同步完成 · 英雄 {} · 装备 {} · 保留副本 {} 套",
                            report.heroes, report.items, kept_copies
                        );
                        if removed_units > 0 {
                            message.push_str(&format!(" · 删除本地 {removed_units} 个"));
                        }
                        if unequipped > 0 {
                            message.push_str(&format!("（卸下装备 {unequipped} 件）"));
                        }
                        if stored > 0 {
                            message.push_str(&format!(" · 库存英雄 {stored} 个"));
                        }
                        if stored_items > 0 {
                            message.push_str(&format!(" · 库存装备 {stored_items} 件"));
                        }
                        if !report.notes.is_empty() {
                            message.push_str(" · ");
                            message.push_str(&report.notes.join("、"));
                        }
                        state.cloud_note.clone_from(&message);
                        state.notify(
                            if report.skipped > 0 || !report.notes.is_empty() {
                                Notice::Warning
                            } else {
                                Notice::Success
                            },
                            message,
                        );
                    }
                    Err(error) => {
                        state.cloud = gear::cloud::account().map(|(email, _)| email);
                        state.cloud_note.clone_from(&error);
                        state.notify(Notice::Failure, error);
                    }
                }
                return Task::none();
            }
            Event::CloudLogout => {
                if state.cloud_stage != cloud::Stage::Idle {
                    return Task::none();
                }
                state.cloud_confirm = false;
                state.cloud_stage = cloud::Stage::Logout;
                state.cloud_note.clear();
                return background(|| Event::CloudLoggedOut(gear::cloud::logout()));
            }
            Event::CloudLoggedOut(result) => {
                state.cloud_stage = cloud::Stage::Idle;
                match result {
                    Ok(()) => {
                        state.cloud = None;
                        state.cloud_summary = None;
                        state.cloud_code.clear();
                    }
                    Err(error) => state.cloud_note = error,
                }
                return Task::none();
            }
            Event::Heroes => {
                state.picker = picker::State::default();
                return self.show_panel(Panel::Heroes);
            }
            Event::Picker(command) => return self.picker_event(command),
            Event::Artifacts => return self.show_panel(Panel::Artifacts),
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
                        self.panel = None;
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
                    }
                    Event::UnequipArtifact => {
                        self.panel = None;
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
                    state.reset();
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
                state.adjusted = true;
                if state.hero != id {
                    state.hero = id;
                    state.sync_instance(None);
                    state.reset();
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
                if let Some(a) = &mut state.analysis
                    && let Some(n) = objective
                {
                    a.target = if n == 0 {
                        Objective::Score
                    } else {
                        Objective::Skill(n)
                    };
                }
            }
            Event::Equipped(enabled) => state.include_equipped = enabled,
            Event::Strict(enabled) => state.strict = enabled,
            Event::Useful(index) => {
                if let Some(hero) = state.current() {
                    let mut useful = state.goal().effective_attributes(hero);
                    useful[index] = !useful[index];
                    state.useful = Some(useful);
                }
            }
            Event::Weight(index, weight) => state.weights[index] = weight,
            Event::ChooseAxis(axis) => {
                state.choosing_axis = axis;
                return Task::none();
            }
            Event::Analysis(options) => {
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
            Event::AddSet(index) => {
                if selected_pieces(&state.sets) + SETS[index].2 > 6 {
                    return Task::none();
                }
                if let Some(slot) = state.sets.iter_mut().find(|slot| slot.is_none()) {
                    *slot = Some(index);
                    state.excluded[index] = false;
                }
            }
            Event::CycleSet(index) => {
                let size = SETS[index].2;
                let count = state.sets.iter().filter(|&&s| s == Some(index)).count();
                let fits = selected_pieces(&state.sets) + size <= 6;
                if size == 2 && fits {
                    if let Some(slot) = state.sets.iter_mut().find(|slot| slot.is_none()) {
                        *slot = Some(index);
                        state.excluded[index] = false;
                    }
                } else if count > 0 {
                    for slot in &mut state.sets {
                        if *slot == Some(index) {
                            *slot = None;
                        }
                    }
                } else if fits && let Some(slot) = state.sets.iter_mut().find(|slot| slot.is_none())
                {
                    *slot = Some(index);
                    state.excluded[index] = false;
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
                state.adjusted = true;
                state.reset();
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
                state.multi_sort = !state.multi_sort;
                state.sort = None;
                state.secondary.clear();
                return Task::none();
            }
            Event::PlanLimit(value) => {
                if value.len() <= 3 && value.bytes().all(|b| b.is_ascii_digit()) {
                    state.plan_limit_input = value.clone();
                    if value.is_empty() {
                        state.plan_limit = gear::PLAN_LIMIT;
                        let _ = Source::save_plan_limit(gear::PLAN_LIMIT);
                    } else if let Ok(n) = value.parse::<usize>()
                        && (gear::PLAN_LIMIT_MIN..=gear::PLAN_LIMIT_MAX).contains(&n)
                    {
                        state.plan_limit = n;
                        let _ = Source::save_plan_limit(n);
                    }
                }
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
                if state.running || state.opening {
                    return Task::none();
                }
                let (Some(inventory), Some(catalog)) =
                    (state.inventory.clone(), state.catalog.clone())
                else {
                    return Task::none();
                };
                let owned: std::collections::HashSet<String> =
                    state.owned_ids().iter().cloned().collect();
                let mut priority = Vec::new();
                for id in ids {
                    if owned.contains(&id)
                        && catalog.heroes.contains_key(&id)
                        && !priority.contains(&id)
                    {
                        priority.push(id);
                    }
                }
                if priority.is_empty() {
                    state.notify(Notice::Warning, "请先选择至少一位已拥有英雄");
                    return Task::none();
                }
                let current_id = state.current().map(|h| h.id.clone());
                let current_instance = state.current().and_then(|h| h.instance.clone());
                let mut instances = std::collections::BTreeMap::new();
                for id in &priority {
                    let hero = &catalog.heroes[id];
                    let mut copies = Worn::instances(&inventory.worn, hero);
                    let Some(first) = copies.next() else {
                        continue;
                    };
                    if copies.next().is_some() {
                        let chosen = if current_id.as_deref() == Some(id.as_str())
                            && current_instance.is_some()
                        {
                            current_instance.clone()
                        } else {
                            first.instance.clone()
                        };
                        if let Some(inst) = chosen {
                            instances.insert(id.clone(), inst);
                        }
                    }
                }
                let count = priority.len();
                let request = gear::roster::Request {
                    scope: gear::roster::Scope::Listed,
                    priority,
                    instances,
                    strict: true,
                    include_equipped: false,
                    pool_selected: true,
                    ..Default::default()
                };
                self.panel = None;
                state.invalidate();
                state.running = true;
                state.status = format!("正在为 {count} 位英雄规划全队配装…");
                let revision = state.revision;
                return background(move || {
                    let report = request.run(&catalog, &inventory);
                    Event::RosterReady(revision, report.map(Arc::new))
                });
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
                return background(move || {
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
                            state.roster = Some(report);
                            self.panel = Some(Panel::GearRoster);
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

impl Fitting {
    fn apply_goal(&mut self, goal: Goal) {
        self.load_goal(goal);
        self.applied = Some(self.goal());
        self.refresh_counts();
    }

    fn load_goal(&mut self, goal: Goal) {
        self.analysis = None;
        self.choosing_axis = false;
        self.reference_menu = false;
        self.applied_analysis = None;
        self.range.load(&goal);
        self.style = goal.style;
        self.tags = goal.tags;
        self.reference_build = goal.reference_build;
        self.tag_draft = Default::default();
        self.editing_link = None;
        self.sets = std::array::from_fn(|index| {
            goal.sets
                .get(index)
                .and_then(|name| SETS.iter().position(|set| set.0 == name || set.1 == name))
        });
        self.excluded = SETS.map(|set| {
            goal.excluded_sets
                .iter()
                .any(|name| set.0 == name || set.1 == name)
        });
        self.main_stats = goal
            .main_stats
            .map(|attr| attr.and_then(|key| gear::ATTRS.iter().position(|name| *name == key)));
        self.inputs = goal.minimum.map(|value| {
            if value > 0. {
                value.to_string()
            } else {
                String::new()
            }
        });
        self.limits = goal
            .maximum
            .map(|value| value.map_or_else(String::new, |amount| amount.to_string()));
        self.weights = goal.weights;
        self.accessories = goal.accessories;
        self.imprint = goal.imprint;
        self.include_equipped = goal.include_equipped;
        self.strict = goal.strict;
        self.useful = goal.useful;
        if (gear::PLAN_LIMIT_MIN..=gear::PLAN_LIMIT_MAX).contains(&goal.plan_limit) {
            self.plan_limit = goal.plan_limit;
            self.plan_limit_input = goal.plan_limit.to_string();
        }
    }
}

macro_rules! art {
    ($name:literal) => {{
        static HANDLE: OnceLock<image::Handle> = OnceLock::new();
        HANDLE.get_or_init(|| embedded_image(
            include_bytes!(concat!("../../../../../assets/ui/gear/", $name, ".png")),
            $name, 40,
        ))
    }};
    ($($name:literal),+ $(,)?) => {{
        static ICONS: &[fn() -> &'static image::Handle] = &[$(|| art!($name)),+];
        ICONS
    }};
}

/// 主属性占第 0 行，改造位从第 1 条副属性开始。
fn conversion_icon(mods: u8, row: usize) -> Option<iced::widget::Image> {
    ((1..=4).contains(&row) && mods & (1 << (row - 1)) != 0)
        .then(|| image(art!("icon_menu_rotate").clone()).width(11).height(11))
}

fn tinted_icon_handle(bytes: &[u8], target: u32) -> image::Handle {
    let mut mask = ::image::load_from_memory(bytes)
        .expect("着色图标")
        .into_rgba8();
    let (width, height) = mask.dimensions();
    let long = width.max(height);
    if long > target {
        let scale = target as f32 / long as f32;
        mask = ::image::imageops::resize(
            &mask,
            ((width as f32 * scale).round() as u32).max(1),
            ((height as f32 * scale).round() as u32).max(1),
            ::image::imageops::FilterType::Lanczos3,
        );
    }
    let tint = [
        (epic::GOLD.r * 255.).round() as u8,
        (epic::GOLD.g * 255.).round() as u8,
        (epic::GOLD.b * 255.).round() as u8,
    ];
    for pixel in mask.pixels_mut() {
        for (channel, value) in pixel.0.iter_mut().zip(tint) {
            *channel = (u16::from(*channel) * u16::from(value) / 255) as u8;
        }
    }
    image::Handle::from_rgba(mask.width(), mask.height(), mask.into_raw())
}

fn tinted_conversion_icon() -> iced::widget::Image {
    static HANDLE: OnceLock<image::Handle> = OnceLock::new();
    let handle = HANDLE.get_or_init(|| {
        tinted_icon_handle(
            include_bytes!("../../../../../assets/ui/gear/icon_menu_rotate.png"),
            24,
        )
    });
    image(handle.clone()).width(11).height(11)
}

fn tinted_classchange_icon(size: u32) -> iced::widget::Image {
    static HANDLE: OnceLock<image::Handle> = OnceLock::new();
    let handle = HANDLE.get_or_init(|| {
        tinted_icon_handle(
            include_bytes!("../../../../../assets/ui/gear/icon_menu_classchange.png"),
            36,
        )
    });
    image(handle.clone()).width(size).height(size)
}

fn specialty_badge(hero: &Hero, size: u32) -> Option<Element<'static, Message>> {
    let sc = gear::specialty::info(&hero.id)?;
    let mut body = column![
        row![
            text("转职树").size(12).font(title_font()).color(epic::GOLD),
            text(format!("由 {} 转职", sc.from_name))
                .size(11)
                .color(epic::MUTED),
        ]
        .spacing(8)
        .align_y(Center),
        row![
            text("属性").size(11).color(epic::MUTED),
            text(sc.stats.join(" · ")).size(12),
        ]
        .spacing(6)
        .align_y(Center),
    ]
    .spacing(5)
    .max_width(330);
    let mut changes = column![].spacing(3);
    for line in sc.changes {
        changes = changes.push(text(format!("· {line}")).size(11).color(epic::MUTED));
    }
    body = body.push(separator()).push(changes);
    Some(
        tooltip(
            container(tinted_classchange_icon(size + 1))
                .padding(iced::Padding::default().left(5).right(1)),
            body,
            tooltip::Position::Bottom,
        )
        .gap(6)
        .padding(10)
        .delay(std::time::Duration::from_millis(120))
        .snap_within_viewport(true)
        .style(epic::well_style)
        .into(),
    )
}

#[test]
fn conversion_icon_follows_substat_bits() {
    for row in 0..=4 {
        assert_eq!(conversion_icon(0b0101, row).is_some(), matches!(row, 1 | 3));
    }
}

fn alternate_picture(id: &str, slot: u8) -> Option<&'static image::Handle> {
    Some(match (id, slot) {
        ("c1067", 1) => art!("sk_c1067_4"),
        ("c1067", 2) => art!("sk_c1067_5"),
        ("c2181", 1) => art!("sk_c2181_1t"),
        // 诺托斯 S2 的资源命名与其他变身技能相反：2t 为常态，2 为斗神。
        ("c2181", 2) => art!("sk_c2181_2"),
        ("c2185", 1) => art!("sk_c2185_1t"),
        ("c2185", 2) => art!("sk_c2185_2t"),
        ("c2188", 1) => art!("sk_c2188_1t"),
        ("c2188", 2) => art!("sk_c2188_2t"), // 光明激流
        _ => return None,
    })
}

fn form_effect_icon(form: &str) -> Option<iced::widget::Image> {
    match form {
        "毒雾" => Some(
            image(art!("stic_poisonmist_aura").clone())
                .width(18)
                .height(18),
        ),
        "超越者" => Some(
            image(art!("stic_transcendent_aura").clone())
                .width(18)
                .height(18),
        ),
        "斗神" => artwork("effect/stic_battlegod_aura", 18),
        "歌姬" => artwork("effect/stic_showtime_aura", 18),
        _ => None,
    }
}

fn soul_icon() -> iced::widget::Image {
    image(art!("soul_star").clone()).width(15).height(20)
}

fn stat_icon(index: usize, size: u32) -> iced::widget::Image {
    if index == 8 {
        image(art!("cm_icon_stat_coop").clone())
            .width(size)
            .height(size)
    } else {
        icon(6 + index, size)
    }
}

fn icon(index: usize, size: u32) -> iced::widget::Image {
    let icons = art!(
        "cm_icon_role_knight",
        "cm_icon_role_warrior",
        "cm_icon_role_assassin",
        "cm_icon_role_ranger",
        "cm_icon_role_mage",
        "cm_icon_role_manauser",
        "cm_icon_stat_att",
        "cm_icon_stat_max_hp",
        "cm_icon_stat_def",
        "cm_icon_stat_speed",
        "cm_icon_stat_cri",
        "cm_icon_stat_cri_dmg",
        "cm_icon_stat_acc",
        "cm_icon_stat_res",
        "eq_weapon_constelf001",
        "eq_helm_constelf001",
        "eq_armor_constelf001",
        "eq_neck_constelf001",
        "eq_ring_constelf001",
        "eq_boot_constelf001",
        "icon_set_max_hp",
        "icon_set_def",
        "icon_set_att",
        "icon_set_speed",
        "icon_set_cri",
        "icon_set_acc",
        "icon_set_cri_dmg",
        "icon_set_vampire",
        "icon_set_counter",
        "icon_set_res",
        "icon_set_coop",
        "icon_set_rage",
        "icon_set_immune",
        "icon_set_penetrate",
        "icon_set_revenge",
        "icon_set_scar",
        "icon_set_shield",
        "icon_set_torrent",
        "icon_set_revenant",
        "icon_set_riposte",
        "icon_set_opener",
        "icon_set_chase",
        "icon_set_weak",
        "icon_set_might"
    );
    image(icons[index]().clone()).width(size).height(size)
}

/// 未配置装备槽位的白色扁平图标（本地素材库 `cm_icon_par*`，按 [`SLOTS`] 顺序）；
/// 已配置的单件（预览方案或本身现况）一律用该件专属图标，不用此占位。
fn slot_icon(slot: usize, size: u32) -> iced::widget::Image {
    let icons = art!(
        "cm_icon_parweapon",
        "cm_icon_parhelm",
        "cm_icon_pararmor",
        "cm_icon_parneck",
        "cm_icon_parring",
        "cm_icon_parboots"
    );
    image(icons[slot]().clone()).width(size).height(size)
}

pub(super) fn local_facet_icon(name: &str, size: u32) -> Option<iced::widget::Image> {
    macro_rules! facet_icons {
        ($($key:literal),+ $(,)?) => {
            match name {
                $($key => art!($key),)+
                _ => return None,
            }
        };
    }
    let handle = facet_icons!(
        "element_fire_icon",
        "element_water_icon",
        "element_earth_icon",
        "element_light_icon",
        "element_dark_icon",
        "element_aether_icon",
        "cm_icon_zodiac_ram",
        "cm_icon_zodiac_bull",
        "cm_icon_zodiac_twins",
        "cm_icon_zodiac_crab",
        "cm_icon_zodiac_lion",
        "cm_icon_zodiac_maiden",
        "cm_icon_zodiac_scales",
        "cm_icon_zodiac_scorpion",
        "cm_icon_zodiac_archer",
        "cm_icon_zodiac_goat",
        "cm_icon_zodiac_waterbearer",
        "cm_icon_zodiac_fish",
        "icon_filter_equip",
        "icon_filter_equip_not",
        "icon_filter_lock",
        "icon_filter_unlock",
        "cm_icon_pararti"
    );
    Some(image(handle.clone()).width(size).height(size))
}

/// 导入工具栏统一悬停提示：标题 + 说明、限宽换行，短延时避免扫过相邻按钮时闪烁。
fn toolbar_hint<'a>(
    content: impl Into<Element<'a, Message>>,
    title: &str,
    body: &str,
) -> Element<'a, Message> {
    hint_content(content, hint_body(title, body))
}

fn hint_body(title: &str, body: &str) -> Element<'static, Message> {
    column![
        text(title.to_owned()).size(12).font(title_font()),
        container(text(body.to_owned()).size(12).color(epic::MUTED)).max_width(280),
    ]
    .spacing(4)
    .into()
}

const HINT_DELAY: Duration = Duration::from_millis(350);

fn hint_content<'a>(
    content: impl Into<Element<'a, Message>>,
    body: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    delayed_hint(content, body, HINT_DELAY)
}

fn delayed_hint<'a>(
    content: impl Into<Element<'a, Message>>,
    body: impl Into<Element<'a, Message>>,
    delay: Duration,
) -> Element<'a, Message> {
    delayed_hint_with(content, body, delay, false)
}

fn delayed_hint_with<'a>(
    content: impl Into<Element<'a, Message>>,
    body: impl Into<Element<'a, Message>>,
    delay: Duration,
    keep_on_press: bool,
) -> Element<'a, Message> {
    tooltip(content, body, tooltip::Position::Bottom)
        .gap(8)
        .padding(9)
        .delay(delay)
        .snap_within_viewport(true)
        .keep_on_press(keep_on_press)
        .style(epic::well_style)
        .into()
}

fn role(hero: &Hero) -> (usize, &'static str) {
    let index = ROLES
        .iter()
        .position(|role| *role == hero.role)
        .unwrap_or_default();
    (
        index,
        ["骑士", "战士", "盗贼", "射手", "魔导士", "精灵师"][index],
    )
}

fn action(event: Event) -> Message {
    Message::Gear(event)
}

include!(concat!(env!("OUT_DIR"), "/art_packs.rs"));

fn artwork_handle(key: &str) -> Option<&'static image::Handle> {
    use std::io::Cursor;
    struct Images {
        archive: zip::ZipArchive<Cursor<&'static [u8]>>,
        handles: Box<[OnceLock<image::Handle>]>,
    }
    static GEAR: OnceLock<Images> = OnceLock::new();
    static SKILLS: OnceLock<Images> = OnceLock::new();
    static EFFECTS: OnceLock<Images> = OnceLock::new();
    let (images, bytes): (_, &'static [u8]) = match key.split_once('/')?.0 {
        "skill" => (&SKILLS, SKILL_ART),
        "effect" => (&EFFECTS, EFFECT_ART),
        _ => (&GEAR, GEAR_ART),
    };
    if bytes.is_empty() {
        return None;
    }
    let images = images.get_or_init(|| {
        let archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("内置图片包");
        let handles = (0..archive.len()).map(|_| OnceLock::new()).collect();
        Images { archive, handles }
    });
    let index = images.archive.index_for_name(key)?;
    Some(images.handles[index].get_or_init(|| {
        let mut archive = images.archive.clone();
        let file = archive.by_index_raw(index).expect("内置图标");
        let start = file.data_start() as usize;
        let end = start + file.size() as usize;
        image::Handle::from_bytes(&bytes[start..end])
    }))
}

fn artwork(key: &str, size: u32) -> Option<iced::widget::Image> {
    Some(image(artwork_handle(key)?.clone()).width(size).height(size))
}

fn artwork_sized(key: &str, width: u32, height: u32) -> Option<iced::widget::Image> {
    Some(
        image(artwork_handle(key)?.clone())
            .width(width)
            .height(height),
    )
}

fn exclusive_background(width: u32, height: u32) -> iced::widget::Image {
    image(art!("_itembg_private").clone())
        .width(width)
        .height(height)
}

fn exclusive_frame(width: u32, height: u32) -> iced::widget::Image {
    image(art!("cm_item_slot_private").clone())
        .width(width)
        .height(height)
}

fn exclusive_placeholder_frame(width: u32, height: u32) -> iced::widget::Image {
    image(art!("cm_item_slot_private_none").clone())
        .width(width)
        .height(height)
}

fn equipment_artwork(key: &str, size: u32) -> Option<iced::widget::Image> {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    thread_local! {
        static ICONS: RefCell<VecDeque<(String, image::Handle)>> = const { RefCell::new(VecDeque::new()) };
    }
    ICONS.with_borrow_mut(|icons| {
        if let Some((_, handle)) = icons.iter().find(|(name, _)| name == key) {
            return Some(image(handle.clone()).width(size).height(size));
        }
        let image::Handle::Bytes(_, bytes) = artwork_handle(key)? else {
            return artwork(key, size);
        };
        let handle = embedded_image(bytes, key, 64);
        if icons.len() == 32 {
            icons.pop_front();
        }
        icons.push_back((key.to_owned(), handle.clone()));
        Some(image(handle).width(size).height(size))
    })
}

fn element_info(element: &str) -> (&'static str, &'static str) {
    match element {
        "fire" => ("fire", "火焰"),
        "water" | "ice" => ("water", "寒气"),
        "earth" | "wind" => ("earth", "自然"),
        "light" => ("light", "光明"),
        "dark" => ("dark", "黑暗"),
        _ => ("aether", "以太"),
    }
}

fn hero_traits(hero: &Hero, size: u32, spacing: u32) -> iced::widget::Row<'static, Message> {
    hero_traits_sized(hero, size, spacing, 12)
}

fn hero_traits_sized(
    hero: &Hero,
    size: u32,
    spacing: u32,
    text_size: u32,
) -> iced::widget::Row<'static, Message> {
    let (index, job) = role(hero);
    let (element, label) = element_info(&hero.element);
    row![]
        .spacing(spacing)
        .align_y(Center)
        .extend(local_facet_icon(&format!("element_{element}_icon"), size).map(Into::into))
        .push(text(label).size(text_size).color(epic::MUTED))
        .push(icon(index, size))
        .push(text(job).size(text_size).color(epic::MUTED))
        .extend(artwork(&format!("zodiac/{}", hero.zodiac), size).map(Into::into))
        .push(text(hero.sign()).size(text_size).color(epic::MUTED))
        .extend(specialty_badge(hero, size))
}

fn recommendation_hint(hero: &Hero) -> String {
    let sets = hero
        .gear_sets
        .iter()
        .filter_map(|key| SETS.iter().find(|set| set.0 == key).map(|set| set.1))
        .collect::<Vec<_>>()
        .join("、");
    let mut lines = vec![format!("推荐定位：{}", hero.recommended().name())];
    if !sets.is_empty() {
        lines.push(format!("常用套装：{sets}"));
    }
    let goal = gear::Goal::default();
    let useful = goal.effective_attributes(hero);
    let core = goal.core_attributes(hero);
    for (label, primary) in [("核心属性", true), ("次要属性", false)] {
        let names = gear::LABELS
            .iter()
            .enumerate()
            .filter_map(|(i, name)| (useful[i] && core[i] == primary).then_some(*name))
            .collect::<Vec<_>>();
        if !names.is_empty() {
            lines.push(format!("{label}：{}", names.join("、")));
        }
    }
    if let Some(note) = hero.scoring_note() {
        lines.push(format!("机制提示：{note}"));
    }
    lines.join("\n")
}

fn slim_scrollbar() -> scrollable::Scrollbar {
    scrollable::Scrollbar::new()
        .width(4)
        .scroller_width(4)
        .margin(1)
}

fn slim_scroll() -> iced::widget::scrollable::Direction {
    scrollable::Direction::Vertical(slim_scrollbar().spacing(9))
}

/// 主属性选项的图标：百分比与固定值共用同一属性图标。
const MAIN_ICONS: [usize; MAIN_NAMES.len()] = [0, 1, 2, 3, 4, 5, 6, 7, 0, 1, 2];

fn main_stat_icon(index: usize, size: u32) -> iced::widget::Image {
    stat_icon(MAIN_ICONS[index], size)
}

/// 图文下拉的触发器：图标 + 文字 + 下拉箭头。
fn popup_trigger(
    icon: Option<Element<'static, Message>>,
    label: String,
    size: u32,
    width: impl Into<Length>,
) -> Element<'static, Message> {
    button(
        row![]
            .extend(icon)
            .push(
                text(label)
                    .size(size)
                    .wrapping(iced::widget::text::Wrapping::None),
            )
            .push(Space::new().width(Length::Fill))
            .push(glyph('\u{e071}', 12.0).color(epic::MUTED))
            .spacing(5)
            .align_y(Center)
            .width(Length::Fill),
    )
    .padding(4)
    .width(width)
    .style(|_, status| epic::button_style(ButtonKind::Secondary, status))
    .into()
}

/// 浮层菜单底板：内容超过浮层高度时在内部滚动。
fn popup_panel<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding(4)
        .style(|_| epic::overlay_style())
        .into()
}

/// 菜单选项：选中项用强调色实底，其余悬停才显形。
fn popup_item_style(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style + Copy {
    move |_, status| {
        if !selected {
            return epic::button_style(ButtonKind::Ghost, status);
        }
        button::Style {
            background: Some(iced::Background::Color(epic::GOLD)),
            text_color: iced::Color::from_rgb8(0x1B, 0x15, 0x08),
            border: iced::Border {
                color: iced::Color::TRANSPARENT,
                width: 0.0,
                radius: 6.0.into(),
            },
            ..epic::button_style(ButtonKind::Ghost, status)
        }
    }
}

/// 下拉菜单内行样式：去掉内嵌圆角边框，仅用轻底色区分选中与悬停。
fn popup_row_style(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style + Copy {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if selected {
                Some(iced::Background::Color(epic::GOLD.scale_alpha(0.16)))
            } else if hovered {
                Some(iced::Background::Color(epic::SURFACE_HI))
            } else {
                None
            },
            text_color: if selected {
                epic::GOLD
            } else if hovered {
                epic::TEXT
            } else {
                epic::MUTED
            },
            border: iced::Border::default().rounded(6),
            ..Default::default()
        }
    }
}

const MAX_NOTICES: usize = 3;
const NOTICE_SLIDE: f32 = 0.28;
const NOTICE_INSET: f32 = 16.;
const NOTICE_WIDTH: f32 = 336.;
const NOTICE_PAD_LEFT: f32 = 13.;
const NOTICE_PAD_RIGHT: f32 = 14.;
const NOTICE_BAR_WIDTH: f32 = NOTICE_WIDTH - NOTICE_PAD_LEFT - NOTICE_PAD_RIGHT;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Notice {
    Success,
    Warning,
    Failure,
}

impl Notice {
    fn duration(self) -> f32 {
        match self {
            Notice::Success => 2.8,
            Notice::Warning => 3.8,
            Notice::Failure => 5.0,
        }
    }

    fn meta(self) -> (iced::Color, &'static str, &'static str) {
        match self {
            Notice::Success => (
                epic::GREEN,
                "已完成",
                r#"<circle cx="12" cy="12" r="9.2"/><path d="M8.3 12.2l2.5 2.5 4.9-5.2"/>"#,
            ),
            Notice::Warning => (
                iced::Color::from_rgb8(0xF5, 0xC4, 0x51),
                "提示",
                r#"<path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/><path d="M12 9v4.2"/><path d="M12 17h.01"/>"#,
            ),
            Notice::Failure => (
                epic::RED,
                "操作失败",
                r#"<circle cx="12" cy="12" r="9.2"/><path d="M9.3 9.3l5.4 5.4M14.7 9.3l-5.4 5.4"/>"#,
            ),
        }
    }
}

#[derive(Clone, Debug)]
struct NoticeEntry {
    id: u64,
    kind: Notice,
    message: String,
    duration: f32,
    count: u32,
    elapsed: f32,
    last_tick: Instant,
    hovered: bool,
    dismissed_at: Option<f32>,
}

impl NoticeEntry {
    fn new(id: u64, kind: Notice, message: String, now: Instant) -> Self {
        Self {
            id,
            kind,
            duration: kind.duration()
                + if message.chars().nth(36).is_some() {
                    1.8
                } else {
                    0.
                },
            message,
            count: 1,
            elapsed: 0.,
            last_tick: now,
            hovered: false,
            dismissed_at: None,
        }
    }

    fn dismiss(&mut self, now: Instant) {
        self.advance(now);
        if self.elapsed >= self.exit_start() {
            return;
        }
        // 冻结入场姿态和进度条，退出期间不再响应悬停暂停。
        self.dismissed_at = Some(self.elapsed);
        self.elapsed = self.exit_start();
    }

    fn exit_start(&self) -> f32 {
        (self.duration - NOTICE_SLIDE).max(NOTICE_SLIDE)
    }

    fn deadline(&self) -> Option<Instant> {
        if self.hovered && self.elapsed < self.exit_start() {
            None
        } else {
            Some(self.last_tick + Duration::from_secs_f32((self.duration - self.elapsed).max(0.)))
        }
    }

    #[cfg(test)]
    fn is_paused_settled(&self) -> bool {
        self.hovered && self.elapsed >= NOTICE_SLIDE && self.elapsed < self.exit_start()
    }

    #[cfg(test)]
    fn remaining(&self) -> f32 {
        self.remaining_at(self.current_elapsed())
    }

    fn remaining_at(&self, elapsed: f32) -> f32 {
        let hold = (self.exit_start() - NOTICE_SLIDE).max(0.01);
        (1. - (elapsed - NOTICE_SLIDE) / hold).clamp(0., 1.)
    }

    fn refresh(&mut self, now: Instant) {
        self.count = self.count.saturating_add(1);
        self.elapsed = self.elapsed_at(now).min(NOTICE_SLIDE);
        self.last_tick = now;
    }

    fn set_hovered(&mut self, hovered: bool, now: Instant) {
        self.advance(now);
        if self.dismissed_at.is_none() {
            self.hovered = hovered;
        }
    }

    fn advance(&mut self, now: Instant) {
        self.elapsed = self.elapsed_at(now);
        self.last_tick = now;
    }

    fn tick(&mut self, now: Instant) -> bool {
        self.advance(now);
        self.elapsed < self.duration
    }

    #[cfg(test)]
    fn current_elapsed(&self) -> f32 {
        self.elapsed_at(Instant::now())
    }

    fn elapsed_at(&self, now: Instant) -> f32 {
        let dt = now.saturating_duration_since(self.last_tick).as_secs_f32();
        if self.hovered && self.elapsed < self.exit_start() {
            if self.elapsed < NOTICE_SLIDE {
                (self.elapsed + dt).min(NOTICE_SLIDE)
            } else {
                self.elapsed
            }
        } else {
            self.elapsed + dt
        }
    }
}

fn push_notice(
    notices: &mut Vec<NoticeEntry>,
    seq: &mut u64,
    kind: Notice,
    message: impl Into<String>,
) {
    let message = message.into();
    let now = Instant::now();
    if let Some(existing) = notices.first_mut().filter(|entry| {
        entry.dismissed_at.is_none() && entry.kind == kind && entry.message == message
    }) {
        existing.refresh(now);
        return;
    }
    *seq = seq.wrapping_add(1);
    notices.insert(0, NoticeEntry::new(*seq, kind, message, now));
    notices.truncate(MAX_NOTICES);
}

impl ShopBotApp {
    pub(super) fn app_update_button(&self) -> Option<Element<'_, Message>> {
        let release = self.fitting.available_update.as_ref()?;
        let (icon, label, on_press) = if let Some(progress) = &self.fitting.update_progress {
            let can_cancel = progress.phase() != crate::app_update::Phase::Verifying;
            (
                '\u{e148}',
                progress.label(),
                can_cancel.then(|| action(Event::ApplyUpdate)),
            )
        } else if release.can_self_update() {
            (
                '\u{e0b6}',
                format!("更新 {}", release.tag),
                Some(action(Event::ApplyUpdate)),
            )
        } else {
            (
                '\u{e0bd}',
                format!("下载 {}", release.tag),
                Some(action(Event::ApplyUpdate)),
            )
        };
        Some(
            button(
                row![
                    glyph(icon, 14.0).color(epic::GOLD),
                    text(label)
                        .size(12)
                        .font(title_font())
                        .color(epic::GOLD)
                        .wrapping(iced::widget::text::Wrapping::None)
                ]
                .spacing(6)
                .align_y(Center),
            )
            .width(Length::Shrink)
            .style(|_, status| epic::button_style(ButtonKind::Secondary, status))
            .on_press_maybe(on_press)
            .padding([5, 10])
            .into(),
        )
    }

    pub(super) fn gear_notices(&self) -> Option<Element<'_, Message>> {
        if self.fitting.notices.is_empty() {
            return None;
        }
        let mut cards = iced::widget::keyed::Column::new()
            .spacing(10)
            .align_items(iced::Alignment::End);
        for entry in &self.fitting.notices {
            cards = cards.push(entry.id, motion::notice_slot(gear_notice(entry)));
        }
        Some(
            container(cards)
                .padding(NOTICE_INSET)
                .align_right(Length::Fill)
                .into(),
        )
    }
}

fn gear_notice(entry: &NoticeEntry) -> Element<'_, Message> {
    notice::card(entry)
}

fn notice_offset(entry: &NoticeEntry, elapsed: f32) -> f32 {
    let exit_start = entry.exit_start();
    let source = entry.dismissed_at.unwrap_or(elapsed);
    // 右边缘外起步，沿同一条水平轨迹返回；中途关闭只滑完剩余距离。
    let smooth = |t: f32| {
        let t = t.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let visible =
        smooth(source / NOTICE_SLIDE) * (1. - smooth((elapsed - exit_start) / NOTICE_SLIDE));
    (NOTICE_WIDTH + NOTICE_INSET) * (1. - visible)
}

fn notice_body(entry: &NoticeEntry) -> Element<'_, Message> {
    let paused = entry.hovered;
    let (accent, label, _) = entry.kind.meta();
    let base_bg = if paused {
        iced::Color::from_rgb8(0x21, 0x25, 0x2B)
    } else {
        iced::Color::from_rgb8(0x1C, 0x20, 0x25)
    };
    let card_bg = epic::over(
        accent.scale_alpha(if paused { 0.06 } else { 0.03 }),
        base_bg,
    );
    let icon_bg = epic::over(
        accent.scale_alpha(if paused { 0.17 } else { 0.13 }),
        card_bg,
    );
    let track_bg = epic::over(iced::Color::BLACK.scale_alpha(0.32), card_bg);
    let badge = iced::widget::svg(notice::icon(entry.kind))
        .width(22)
        .height(22);

    let mut header = row![
        text(label).size(11).font(title_font()).color(accent),
        Space::new().width(Length::Fill),
    ]
    .height(18)
    .spacing(6)
    .align_y(Center);

    if paused {
        let pause_pill = container(
            row![
                iced::widget::svg(notice::pause_icon()).width(9).height(9),
                text("已暂停").size(10).color(epic::MUTED),
            ]
            .spacing(3)
            .align_y(Center),
        )
        .padding([1, 6])
        .style(move |_| container::Style {
            background: Some(epic::SURFACE_HI.into()),
            border: iced::Border::default()
                .rounded(999)
                .width(1)
                .color(epic::BORDER_HI),
            ..Default::default()
        });
        header = header.push(pause_pill);
    }

    if entry.count > 1 {
        let count_pill = container(
            text(format!("×{}", entry.count))
                .size(10)
                .font(title_font())
                .color(accent),
        )
        .padding([1, 6])
        .style(move |_| container::Style {
            background: Some(icon_bg.into()),
            border: iced::Border::default()
                .rounded(999)
                .width(1)
                .color(accent.scale_alpha(0.32)),
            ..Default::default()
        });
        header = header.push(motion::change(entry.count, 0, count_pill));
    }

    let id = entry.id;
    header = header.push(container(text("×").size(13).color(epic::MUTED)).padding([0, 4]));

    let copy = column![
        header,
        text(&entry.message)
            .size(13)
            .line_height(1.32)
            .width(Length::Fill)
            .color(epic::TEXT),
    ]
    .spacing(3)
    .width(Length::Fill);

    let main_row = row![badge, copy].spacing(11).align_y(Center);

    // 固定布局，只改变填充比例。重绘时不用重新测量整张卡片。
    let progress_track = motion::countdown(
        container(Space::new())
            .width(NOTICE_BAR_WIDTH)
            .height(3)
            .style(move |_| container::Style {
                background: Some(track_bg.into()),
                border: iced::Border::default().rounded(999),
                snap: false,
                ..Default::default()
            }),
        accent.scale_alpha(if paused { 0.56 } else { 0.92 }),
        move |now| entry.remaining_at(entry.dismissed_at.unwrap_or_else(|| entry.elapsed_at(now))),
    );

    let card = container(column![main_row, progress_track].spacing(9))
        .width(NOTICE_WIDTH)
        .padding(iced::Padding {
            top: 11.,
            right: NOTICE_PAD_RIGHT,
            bottom: 9.,
            left: NOTICE_PAD_LEFT,
        })
        .style(move |_| container::Style {
            background: Some(card_bg.into()),
            border: iced::Border::default()
                .rounded(10)
                .width(1)
                .color(accent.scale_alpha(if paused { 0.58 } else { 0.30 })),
            shadow: iced::Shadow::default(),
            snap: false,
            ..Default::default()
        });
    let interactive = mouse_area(card)
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(action(Event::NoticeDismiss(id)))
        .on_enter(action(Event::NoticeHover(id, true)))
        .on_exit(action(Event::NoticeHover(id, false)));
    interactive.into()
}

/// 神器等级下拉：3 列网格、每格文字居中，菜单以触发器中线居中展开。
fn artifact_level_popup(level: Option<u8>) -> Element<'static, Message> {
    let menu = move || {
        let cell = |value: u8| -> Element<'static, Message> {
            button(
                text(format!("+{value}"))
                    .size(12)
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Center),
            )
            .width(Length::Fill)
            .padding([3, 4])
            .style(popup_item_style(level == Some(value)))
            .on_press(action(Event::ArtifactLevel(value)))
            .into()
        };
        // 3 列；最后一行不满时补占位，保证三列等宽。
        let mut cells = (0..=30u8).map(cell);
        let mut grid = column![].spacing(2).width(Length::Fill);
        while let Some(first) = cells.next() {
            let second = cells.next();
            let third = cells.next();
            let missing = 3 - 1 - usize::from(second.is_some()) - usize::from(third.is_some());
            let mut cells_row = row![first]
                .extend(second)
                .extend(third)
                .spacing(2)
                .width(Length::Fill);
            for _ in 0..missing {
                cells_row = cells_row.push(Space::new().width(Length::Fill));
            }
            grid = grid.push(cells_row);
        }
        popup_panel(scrollable(grid).direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::hidden(),
        )))
    };
    Element::new(
        Popup::new(
            popup_trigger(
                None,
                level.map_or_else(|| "待设".to_owned(), |value| format!("+{value}")),
                11,
                54.0,
            ),
            menu,
        )
        .menu_width(180.0),
    )
}

/// 主属性下拉：触发器与选项都是「图标 + 文字」；「不限」统一用无穷环。
fn main_stat_popup(slot: usize, current: Option<usize>) -> Element<'static, Message> {
    let icon_of = move |choice: Option<usize>| -> Element<'static, Message> {
        choice.map_or_else(
            || any_icon(16).into(),
            |index| main_stat_icon(index, 16).into(),
        )
    };
    let menu = move || {
        let item = move |choice: Option<usize>| -> Element<'static, Message> {
            let selected = current == choice;
            let icon = container(icon_of(choice)).center(18);
            button(
                row![]
                    .push(icon)
                    .push(
                        text(choice.map_or("不限", |index| MAIN_NAMES[index]))
                            .size(12)
                            .wrapping(iced::widget::text::Wrapping::None),
                    )
                    .spacing(6)
                    .align_y(Center),
            )
            .width(Length::Fill)
            .padding([3, 6])
            .style(popup_item_style(selected))
            .on_press(action(Event::MainStat(slot, choice)))
            .into()
        };
        let options = column![]
            .extend(
                std::iter::once(None)
                    .chain(gear::MAIN_OPTIONS[slot].iter().copied().map(Some))
                    .map(item),
            )
            .spacing(1)
            .width(Length::Fill);
        popup_panel(options)
    };
    Element::new(Popup::new(
        popup_trigger(
            Some(icon_of(current)),
            current.map_or("不限", |index| MAIN_NAMES[index]).to_owned(),
            12,
            Length::Fill,
        ),
        menu,
    ))
}

const EXCLUDED_ICON: u32 = 20;
const EXCLUDED_GAP: u32 = 3;

fn visible_exclusions(width: f32, count: usize) -> usize {
    let stride = (EXCLUDED_ICON + EXCLUDED_GAP) as usize;
    let width = width.floor() as usize;
    if count * stride <= width + EXCLUDED_GAP as usize {
        return count;
    }
    // 宽度已扣掉按钮内边距和箭头。只在溢出时给 +9 或 +10 预留空间。
    let visible = width.saturating_sub(17) / stride;
    if count - visible >= 10 {
        width.saturating_sub(25) / stride
    } else {
        visible
    }
}

fn excluded_icons(excluded: [bool; SETS.len()]) -> Element<'static, Message> {
    let count = excluded.iter().filter(|&&on| on).count();
    iced::widget::responsive(move |size| {
        let visible = visible_exclusions(size.width, count);
        let icons = excluded
            .iter()
            .enumerate()
            .filter(|(_, on)| **on)
            .take(visible)
            .map(|(index, _)| icon(20 + index, EXCLUDED_ICON).into());
        row![]
            .extend(icons)
            .extend((visible < count).then(|| {
                text(format!("+{}", count - visible))
                    .size(12)
                    .wrapping(iced::widget::text::Wrapping::None)
                    .color(iced::Color::WHITE)
                    .into()
            }))
            .spacing(EXCLUDED_GAP)
            .align_y(Center)
            .height(EXCLUDED_ICON)
            .into()
    })
    .into()
}

fn exclusion_style(status: button::Status) -> button::Style {
    let mut style = epic::list_item_style(true, status);
    style.background = Some(iced::Color::from_rgb8(144, 40, 49).into());
    if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        style.background = Some(iced::Color::from_rgb8(176, 50, 57).into());
    }
    style.border.color = epic::RED;
    style.text_color = iced::Color::WHITE;
    style
}

// 每个徽记按需初始化一次。保留矢量源，让 Iced 按窗口 DPI 缓存实际绘制尺寸。
macro_rules! fitting_svg {
    ($name:literal) => {{
        static HANDLE: OnceLock<iced::widget::svg::Handle> = OnceLock::new();
        let handle = HANDLE.get_or_init(|| {
            iced::widget::svg::Handle::from_memory(
                &include_bytes!(concat!("../../../../../assets/ui/gear/fit_", $name, ".svg"))[..],
            )
        });
        iced::widget::svg(handle.clone())
    }};
}

fn any_icon(size: u32) -> iced::widget::Svg<'static> {
    fitting_svg!("any").width(size).height(size)
}

fn auto_icon() -> Element<'static, Message> {
    fitting_svg!("auto").width(19).height(19).into()
}

fn stars(grade: u8, awakened: bool) -> Element<'static, Message> {
    let (key, size) = if awakened {
        ("symbol/star_j", 16)
    } else {
        ("symbol/star", 15)
    };
    star_row(grade, key, size)
}

fn star_row(grade: u8, key: &str, size: u32) -> Element<'static, Message> {
    let Some(handle) = artwork_handle(key) else {
        return Space::new().into();
    };
    row![]
        .spacing(1)
        .extend((0..grade).map(|_| image(handle.clone()).width(size).height(size).into()))
        .into()
}

/// 六件未齐时也只按装备区实际展示的槽位预览；不伪造完整的换装基准。
fn panel_preview(
    hero: &Hero,
    state: &Fitting,
    base: Option<&Build>,
    worn: Option<&[Option<gear::Piece>; 6]>,
) -> (gear::Stats, gear::Overflow) {
    let goal = Goal {
        imprint: state.imprint,
        accessories: state.accessories.clone(),
        ..Default::default()
    };
    let inventory = state.inventory.as_deref();
    let result = match base {
        Some(build) => goal.preview_panel(hero, inventory, &build.pieces),
        None => goal.preview_panel(hero, inventory, worn.into_iter().flatten().flatten()),
    };
    result.unwrap_or_else(|_| {
        base.map_or((hero.base, gear::Overflow::default()), |b| {
            (b.stats, b.overflow)
        })
    })
}

fn short_percent(value: f64) -> String {
    let rounded = (value * 100.).round() / 100.;
    format!("{rounded}%")
}

fn stat_amount(index: usize, value: f64) -> String {
    match index {
        // 百分比属性在游戏里都是整数；旧存档或极少数被动带小数时照实显示。
        4..=8 => short_percent(value),
        _ => grouped(value.round() as u64),
    }
}

fn overflow_text(excess: f64, paired: bool) -> String {
    let amount = short_percent(excess);
    if paired {
        format!("(+{amount})")
    } else {
        format!("+{amount}")
    }
}

fn overflow_label(_index: usize, excess: f64, paired: bool) -> Option<Element<'static, Message>> {
    if excess <= 0. {
        return None;
    }
    Some(
        text(overflow_text(excess, paired))
            .size(12)
            .color(AMBER)
            .wrapping(iced::widget::text::Wrapping::None)
            .into(),
    )
}

fn panel_hint(index: usize, effective: f64, excess: f64) -> String {
    format!(
        "{}合计 {} · 溢出 {}",
        STAT_NAMES[index],
        short_percent(effective + excess),
        short_percent(excess)
    )
}

// 先按面板显示精度取整，再相减。暴击率从 96% 到 112% 时，生效变化只有 +4%。
fn panel_delta(index: usize, before: f64, effective: f64) -> f64 {
    let factor = if index >= 4 { 100. } else { 1. };
    ((effective * factor).round() - (before * factor).round()) / factor
}

fn change_text(index: usize, delta: f64) -> String {
    let sign = if delta < 0. { "-" } else { "+" };
    format!("{sign}{}", stat_amount(index, delta.abs()))
}

fn hero_stats<'a>(
    hero: &'a Hero,
    state: &'a Fitting,
    current: Option<&Build>,
    (panel, overflow): (gear::Stats, gear::Overflow),
    compact: bool,
) -> Element<'a, Message> {
    let style = state.style.unwrap_or_else(|| hero.recommended());
    let instances = picker::instance_buttons(state, hero);
    let traits = if instances.is_some() {
        let (element, label) = element_info(&hero.element);
        let (job, name) = role(hero);
        row![]
            .extend(local_facet_icon(&format!("element_{element}_icon"), 17).map(Into::into))
            .push(text(label).size(12))
            .push(icon(job, 17))
            .push(text(name).size(12))
            .extend(artwork(&format!("zodiac/{}", hero.zodiac), 17).map(Into::into))
            .extend(specialty_badge(hero, 17))
            .spacing(3)
            .align_y(Center)
    } else {
        hero_traits(hero, 17, if compact { 2 } else { 4 })
    };
    let stored = state
        .inventory
        .as_deref()
        .and_then(|inv| Worn::for_hero(&inv.worn, hero))
        .is_some_and(|w| w.stored);
    let unowned = instances.is_none() && state.inventory.is_some() && !state.owns_hero(hero);
    let identity = row![]
        .extend(
            artwork(&format!("hero/{}", hero.id), if compact { 36 } else { 44 }).map(Into::into),
        )
        .push(
            column![
                row![
                    container(
                        text(&hero.name)
                            .font(title_font())
                            .size(match hero.name.chars().count() {
                                0..=6 => 18,
                                7..=8 => 15,
                                _ => 13,
                            })
                            .wrapping(iced::widget::text::Wrapping::None)
                    )
                    .clip(true)
                ]
                .extend(if unowned {
                    Some(pill("未拥有", epic::MUTED))
                } else if stored {
                    Some(pill("库存", epic::BLUE))
                } else {
                    None
                })
                .align_y(Center)
                .spacing(4),
                traits
            ]
            .spacing(4)
            .width(Length::Fill),
        )
        .spacing(6)
        .align_y(Center);
    let mut identity = row![identity.width(Length::Fill)]
        .align_y(Center)
        .spacing(4)
        .width(Length::Fill);
    if let Some(buttons) = instances {
        identity = identity.push(buttons);
    }
    let choose = button(identity)
        .padding([5, 6])
        .width(Length::Fill)
        .style(|_, status| epic::list_item_style(false, status))
        .on_press(action(Event::Heroes));
    let plan = state.plans.get(state.selected);
    let comparison = current
        .filter(|build| {
            plan.is_some()
                || [4, 5, 8].into_iter().any(|i| {
                    overflow.amount(i) > 0. && panel_delta(i, build.stats[i], panel[i]) > 0.
                })
        })
        .map(|build| build.stats);
    let deltas: gear::Stats = std::array::from_fn(|index| {
        comparison.map_or(0., |before| panel_delta(index, before[index], panel[index]))
    });
    // 所有行共用变化栏，单行有溢出也不移动主数值的右边界。
    let has_pair = [4, 5, 8]
        .into_iter()
        .any(|i| overflow.amount(i) > 0. && deltas[i] > 0.);
    let show_change = comparison.is_some() || overflow != gear::Overflow::default();
    let change_width = match (has_pair, compact) {
        (false, true) => 54,
        (false, false) => 62,
        (true, true) => 94,
        (true, false) => 104,
    };
    let mut stats = column![
        choose,
        separator(),
        row![
            text(if compact { "Lv. 60" } else { "Lv. Max / 60" })
                .font(title_font())
                .color(AMBER)
                .size(14),
            stars(6, true),
            Space::new().width(Length::Fill),
            tooltip(
                text(if !state.tags.is_empty() {
                    format!("自选 · {} 项", state.tags.len())
                } else if state.style.is_some() {
                    format!("自选·{}", style.name())
                } else {
                    style.name().to_owned()
                })
                .color(epic::GOLD)
                .size(12)
                .wrapping(iced::widget::text::Wrapping::None),
                text(if state.tags.is_empty() {
                    recommendation_hint(hero)
                } else {
                    state.tag_summary()
                })
                .size(12),
                tooltip::Position::Bottom
            )
            .padding(6)
            .style(epic::well_style)
        ]
        .align_y(Center)
        .spacing(6)
        .height(27),
        row![
            text(if plan.is_some() && !state.changed() {
                "配装属性"
            } else {
                "预览属性"
            })
            .font(title_font())
            .size(14),
            Space::new().width(Length::Fill),
            text(if comparison.is_some() {
                "换装变化"
            } else {
                ""
            })
            .size(12)
            .color(epic::SUBTLE)
        ]
        .align_y(Center)
        .height(23),
    ]
    .spacing(3)
    .width(Length::Fill)
    .height(Length::Fill);
    for index in STAT_ORDER {
        let value = panel[index];
        let excess = overflow.amount(index);
        let delta = deltas[index];
        let paired = excess > 0. && delta > 0.;
        let line = row![
            stat_icon(index, 18),
            text(
                if compact && has_pair && STAT_NAMES[index].chars().count() > 3 {
                    LABELS[index]
                } else {
                    STAT_NAMES[index]
                }
            )
            .size(13)
            .color(epic::MUTED),
            text(stat_amount(index, value))
                .font(title_font())
                .size(15)
                .color(epic::TEXT)
                .width(Length::Fill)
                .align_x(iced::alignment::Horizontal::Right)
                .wrapping(iced::widget::text::Wrapping::None)
        ]
        .extend(show_change.then(|| {
            let change = row![]
                .extend((delta != 0.).then(|| {
                    text(change_text(index, delta))
                        .font(title_font())
                        .size(if compact && paired {
                            12
                        } else if compact {
                            13
                        } else {
                            14
                        })
                        .wrapping(iced::widget::text::Wrapping::None)
                        .color(if delta < 0. {
                            iced::Color::from_rgb8(255, 112, 114)
                        } else {
                            iced::Color::from_rgb8(89, 241, 140)
                        })
                        .into()
                }))
                .extend(overflow_label(index, excess, paired))
                .align_y(Center)
                .spacing(2);
            container(change).align_right(change_width).into()
        }))
        .align_y(Center)
        .spacing(if compact { 3 } else { 5 })
        .height(Length::Fill);
        let line = motion::change((value.to_bits(), excess.to_bits()), index / 3, line);
        stats = if matches!(index, 4 | 5 | 8) && excess > 0. {
            let hint = panel_hint(index, value, excess);
            stats.push(
                tooltip(line, text(hint).size(12), tooltip::Position::Top)
                    .padding(6)
                    .style(epic::well_style),
            )
        } else {
            stats.push(line)
        };
    }
    stats.into()
}

const IMPRINT_COLORS: [[u8; 3]; 6] = [
    [148, 158, 168],
    [195, 198, 205],
    [140, 220, 59],
    [75, 153, 255],
    [193, 102, 255],
    [246, 51, 48],
];

fn imprint_mark(symbol: usize, tier: usize) -> image::Handle {
    static CACHE: [[OnceLock<image::Handle>; 6]; 9] = [const { [const { OnceLock::new() }; 6] }; 9];
    macro_rules! mark {
        ($name:literal) => {
            include_bytes!(concat!(
                "../../../../../assets/ui/gear/hero_dedi_",
                $name,
                ".png"
            ))
            .as_slice()
        };
    }
    let marks = [
        mark!("p_0"),
        mark!("type2"),
        mark!("p_1234"),
        mark!("p_12"),
        mark!("p_13"),
        mark!("p_14"),
        mark!("p_23"),
        mark!("p_24"),
        mark!("p_34"),
    ];
    CACHE[symbol][tier]
        .get_or_init(|| {
            let mut mask = ::image::load_from_memory(marks[symbol])
                .expect("刻印图标")
                .into_rgba8();
            for pixel in mask.pixels_mut() {
                for (channel, tint) in pixel.0.iter_mut().zip(IMPRINT_COLORS[tier]) {
                    *channel = (u16::from(*channel) * u16::from(tint) / 255) as u8;
                }
            }
            image::Handle::from_rgba(mask.width(), mask.height(), mask.into_raw())
        })
        .clone()
}

fn grade_icon_sized(grade: usize, height: u32) -> iced::widget::Image {
    let grades = art!(
        "hero_dedi_a_none",
        "hero_dedi_a_d",
        "hero_dedi_a_c",
        "hero_dedi_a_b",
        "hero_dedi_a_a",
        "hero_dedi_a_s",
        "hero_dedi_a_ss",
        "hero_dedi_a_sss"
    );
    image(grades[grade]().clone()).height(height)
}

fn grade_icon(grade: usize) -> iced::widget::Image {
    grade_icon_sized(grade, 17)
}

fn imprint_symbol(bonus: Option<Imprint>) -> usize {
    match bonus {
        None => 0,
        Some(bonus) if !bonus.choice.team => 1,
        Some(bonus) => [1234, 12, 13, 14, 23, 24, 34]
            .iter()
            .position(|slots| *slots == bonus.slots)
            .map_or(0, |index| index + 2),
    }
}

fn imprint_grade(bonus: Option<Imprint>) -> usize {
    bonus.map_or(0, |bonus| bonus.choice.grade as usize)
}

fn imprint_picture(bonus: Option<Imprint>) -> Element<'static, Message> {
    let symbol = imprint_symbol(bonus);
    let grade = imprint_grade(bonus);
    stack![
        image(imprint_mark(symbol, grade.min(5)))
            .width(35)
            .height(35),
        container(grade_icon(grade))
            .align_right(Length::Fill)
            .align_bottom(Length::Fill)
    ]
    .width(46)
    .height(36)
    .into()
}

fn accessories(hero: &Hero, state: &Fitting, compact: bool) -> Element<'static, Message> {
    let inventory = state.inventory.as_deref();
    let selection = state
        .accessories
        .resolve(hero, inventory)
        .unwrap_or_default();
    let exclusive = Accessories::exclusive(hero, inventory);
    let artifact = selection.item();
    let mut line = row![]
        .spacing(if compact { 3 } else { 6 })
        .align_y(Center)
        .width(Length::Fill);
    if let Some(item) = exclusive
        && let Some(range) = item.range
        && let Some(picture) = equipment_artwork(&item.icon, 31)
    {
        let face = stack![
            exclusive_background(34, 36),
            container(picture).center(Length::Fill)
        ]
        .width(34)
        .height(36);
        let stat = range.stat_index();
        let effect = gear::skills::exclusive(hero, inventory).map_or_else(
            || {
                if inventory
                    .and_then(|data| Worn::for_hero(&data.worn, hero))
                    .and_then(|w| w.exclusive)
                    .is_some()
                {
                    "词条未识别".to_string()
                } else {
                    "未佩戴".to_string()
                }
            },
            |(slot, index, note)| {
                let text = gear::skills::get(hero, slot)
                    .map_or(note, |s| skills::clean_exclusive_note(&s.name, note));
                format!("专属 {index} · S{slot} · {text}")
            },
        );
        let roll = bonus_button(
            row![
                stat_icon(stat, 13),
                text(
                    selection
                        .exclusive_value
                        .map_or_else(|| "待设".into(), |value| range.label(value))
                )
                .size(12)
            ]
            .spacing(3)
            .align_y(Center)
            .into(),
            BonusMenu::Exclusive,
            ROLL_WIDTH,
        );
        line = line.push(
            column![
                tooltip(
                    face,
                    text(format!("{}\n{effect}", item.name)).size(13),
                    tooltip::Position::Top,
                )
                .padding(7)
                .style(epic::well_style),
                roll
            ]
            .align_x(Center),
        );
    }
    line = line
        .push(imprint_controls(hero, state))
        .push(Space::new().width(Length::Fill));
    let picker: Element<'static, Message> =
        if let Some(item) = artifact {
            let level = motion::change(selection.level, 0, artifact_level_popup(selection.level));
            let name_width = if compact { 118.0_f32 } else { 148.0 };
            let name_size = (name_width / item.name.chars().count().max(1) as f32)
                .min(if compact { 12. } else { 13. });
            let info = column![
                container(
                    button(
                        text(&item.name)
                            .size(name_size)
                            .font(title_font())
                            .wrapping(text::Wrapping::None)
                    )
                    .padding(0)
                    .on_press(action(Event::Artifacts))
                    .style(popup_item_style(false))
                )
                .width(Length::Fill)
                .clip(true),
                row![
                    star_row(item.grade, "symbol/star", if compact { 9 } else { 12 }),
                    Space::new().width(Length::Fill),
                    level
                ]
                .align_y(Center)
            ]
            .spacing(2)
            .width(Length::Fill);
            let bonuses = selection.level.map_or_else(
                || "等级待设".to_string(),
                |value| {
                    item.stats(value)
                        .iter()
                        .enumerate()
                        .filter(|(_, flat)| **flat > 0.)
                        .map(|(index, flat)| format!("{} +{flat:.1}", STAT_NAMES[index]))
                        .collect::<Vec<_>>()
                        .join(" · ")
                },
            );
            let face: Element<'static, Message> =
                equipment_artwork(&item.icon, if compact { 34 } else { 42 })
                    .map(Into::into)
                    .unwrap_or_else(|| text("神器").size(12).into());
            let change = button(face)
                .padding(1)
                .on_press(action(Event::Artifacts))
                .style(|_, status| epic::button_style(ButtonKind::Ghost, status));
            container(
                row![
                    tooltip(
                        change,
                        text(format!("{} · {bonuses}", item.name)).size(12),
                        tooltip::Position::Bottom
                    )
                    .style(epic::well_style)
                    .padding(7),
                    info
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding(3)
            .style(epic::well_style)
            .width(if compact { 166 } else { 204 })
            .into()
        } else {
            let info = row![]
                .extend(equipment_artwork("symbol/arti_public", 39).map(Into::into))
                .push(
                    column![
                        text("选择神器").size(14).font(title_font()),
                        text(if state.inventory.is_some() {
                            "未佩戴"
                        } else {
                            "未导入"
                        })
                        .size(12)
                        .color(epic::SUBTLE)
                    ]
                    .spacing(4),
                )
                .spacing(12)
                .align_y(Center);
            button(info)
                .padding([4, 5])
                .width(if compact { 157 } else { 197 })
                .on_press(action(Event::Artifacts))
                .style(|_, status| epic::button_style(ButtonKind::Secondary, status))
                .into()
        };
    line.push(picker).into()
}

fn set_line(state: &Fitting, shown: Option<&Build>, count: usize) -> Element<'static, Message> {
    let build = state.plans.get(state.selected);
    let mut line = row![
        text(if build.is_some() {
            "生效套装"
        } else {
            "当前套装"
        })
        .size(13)
        .color(epic::MUTED)
    ]
    .spacing(5)
    .align_y(Center)
    .height(24);
    let sets: Vec<_> = if let Some(plan) = shown {
        plan.sets
            .iter()
            .filter_map(|name| SETS.iter().position(|set| set.1 == name))
            .collect()
    } else {
        Vec::new()
    };
    if sets.is_empty() {
        line = line.push(text(if shown.is_some() { "散件" } else { "暂无" }).size(13));
    }
    for index in sets {
        line = line
            .push(icon(20 + index, 22))
            .push(text(SETS[index].1).size(13));
    }
    line = line.push(Space::new().width(Length::Fill));
    line = match shown {
        Some(plan) => line.push(
            text(format!("均分 {:.1}", plan.mean_score()))
                .font(title_font())
                .size(13)
                .color(AMBER),
        ),
        None => line.push(text(format!("可用 {count} 件")).size(12).color(epic::MUTED)),
    };
    line.into()
}

fn conversion_hint_text(hint: &gear::ConversionHint, already_modded: bool) -> String {
    let prefix = if already_modded { "已转换 · " } else { "" };
    match hint.kind {
        gear::ConversionKind::Purify => {
            let mut text = format!(
                "{prefix}{}此属性以达到纯净面板",
                if already_modded {
                    "可再次转换"
                } else {
                    "可转换"
                }
            );
            if let Some((attr, gap)) = hint.suggest {
                text.push_str(&format!(
                    "\n建议转为{}（缺 {}）",
                    LABELS[attr],
                    stat_amount(attr, gap)
                ));
            }
            text
        }
        gear::ConversionKind::Overflow { attr } => {
            if hint.remaining <= 1e-4 {
                format!(
                    "{prefix}{}溢出 {}：转换后可消除溢出",
                    LABELS[attr],
                    stat_amount(attr, hint.delta)
                )
            } else {
                format!(
                    "{prefix}{}溢出 {}：转换后剩余溢出 {}",
                    LABELS[attr],
                    stat_amount(attr, hint.delta),
                    stat_amount(attr, hint.remaining)
                )
            }
        }
        gear::ConversionKind::Repair { attr } => format!(
            "{prefix}{}缺 {}：可转为{}以达标",
            LABELS[attr],
            stat_amount(attr, hint.delta),
            LABELS[attr]
        ),
    }
}

fn conversion_short_text(piece: &gear::Piece, hint: &gear::ConversionHint) -> String {
    let stat_name = piece
        .subs
        .get(hint.sub)
        .map_or("副属性", |stat| STAT_NAMES[stat.index]);
    let reason = match hint.kind {
        gear::ConversionKind::Purify => match hint.suggest {
            Some((attr, _)) => format!("净化，建议转{}", LABELS[attr]),
            None => "净化".to_owned(),
        },
        gear::ConversionKind::Overflow { attr } => {
            format!("{}溢出 {}", LABELS[attr], stat_amount(attr, hint.delta))
        }
        gear::ConversionKind::Repair { attr } => {
            format!("转{}补足 {}", LABELS[attr], stat_amount(attr, hint.delta))
        }
    };
    format!("{}：{stat_name}（{reason}）", SLOTS[piece.slot])
}

const PIECE_FACE_WIDTH: u32 = 66;

fn piece_details_width(compact: bool) -> u32 {
    if compact { 95 } else { 118 }
}

fn piece_gap(compact: bool) -> f32 {
    if compact { 5. } else { 9. }
}

fn equipment_cell(
    slot: usize,
    plan: Option<&Build>,
    convertible: Option<&gear::ConversionHint>,
    hero: &Hero,
    state: &Fitting,
    catalog: &Catalog,
    compact: bool,
) -> Element<'static, Message> {
    let inventory = state.inventory.as_deref();
    let worn = state
        .partial_worn
        .as_ref()
        .and_then(|pieces| pieces[slot].as_ref());
    let count = state.available[slot];
    // 预览方案优先，其次本身现况已配的单件；两者都没有才用扁平占位图标。
    let (piece, own, convertible) =
        if let Some(piece) = plan.and_then(|build| build.pieces.get(slot)) {
            (piece, false, convertible)
        } else if let Some(piece) = worn {
            (piece, true, None)
        } else {
            let content = column![text(SLOTS[slot]).size(16).font(title_font())]
                .spacing(5)
                .width(piece_details_width(compact))
                .extend(inventory.is_some().then(|| {
                    text(format!("可用 {count} 件"))
                        .size(13)
                        .color(epic::MUTED)
                        .into()
                }));
            let face = column![
                container(slot_icon(slot, 60))
                    .center(PIECE_FACE_WIDTH)
                    .style(epic::well_style),
                Space::new().height(15),
            ]
            .width(PIECE_FACE_WIDTH);
            return container(
                row![face, content]
                    .align_y(Center)
                    .spacing(piece_gap(compact)),
            )
            .center(Length::Fill)
            .into();
        };
    let known = own.then_some(hero);
    draw_piece_card(
        piece,
        inventory,
        catalog,
        known,
        compact,
        convertible,
        equipment_artwork,
    )
}

fn gear_amount(stat: &gear::GearStat) -> String {
    if stat.percent {
        short_percent(stat.amount)
    } else {
        grouped(stat.amount.round() as u64)
    }
}

fn piece_card(
    piece: &gear::Piece,
    inventory: Option<&Inventory>,
    catalog: &Catalog,
    compact: bool,
) -> Element<'static, Message> {
    draw_piece_card(piece, inventory, catalog, None, compact, None, artwork)
}

fn draw_piece_card(
    piece: &gear::Piece,
    inventory: Option<&Inventory>,
    catalog: &Catalog,
    known: Option<&Hero>,
    compact: bool,
    convertible: Option<&gear::ConversionHint>,
    picture_for: fn(&str, u32) -> Option<iced::widget::Image>,
) -> Element<'static, Message> {
    // 已配置的装备用该件专属图标区分；图集缺图时用同部位装备图标兜底，
    // 白色扁平图标只用于未配置的槽位。
    let picture = piece
        .model
        .as_ref()
        .and_then(|model| picture_for(&format!("item/{}", model.icon), 63))
        .unwrap_or_else(|| icon(14 + piece.slot, 59));
    let badges = row![
        container(text(piece.level).size(11).font(title_font()).color(AMBER))
            .padding([2, 4])
            .style(epic::well_style),
        Space::new().width(Length::Fill),
        container(
            text(format!("+{}", piece.enhance))
                .size(11)
                .font(title_font())
                .color(iced::Color::WHITE)
        )
        .padding([2, 5])
        .style(|_| iced::widget::container::Style {
            background: Some(iced::Color::from_rgb8(166, 54, 58).into()),
            border: iced::Border::default().rounded(6),
            ..Default::default()
        })
    ];
    let grades = art!(
        "_itembg_equip_1",
        "_itembg_equip_2",
        "_itembg_equip_3",
        "_itembg_equip_4",
        "_itembg_equip_5"
    );
    let background: Element<'_, Message> = match piece.grade {
        1..=5 => image(grades[usize::from(piece.grade - 1)]().clone())
            .width(PIECE_FACE_WIDTH)
            .height(PIECE_FACE_WIDTH)
            .into(),
        _ => container(Space::new())
            .center(PIECE_FACE_WIDTH)
            .style(epic::well_style)
            .into(),
    };
    let mut picture = stack![
        background,
        container(picture).center(PIECE_FACE_WIDTH),
        badges,
        container(icon(20 + piece.set, 22))
            .align_right(Length::Fill)
            .align_bottom(Length::Fill)
    ]
    .width(PIECE_FACE_WIDTH)
    .height(PIECE_FACE_WIDTH);
    if !piece.owner.is_empty() {
        let owner = inventory
            .and_then(|data| Worn::wearer(&data.worn, catalog, piece))
            .or(known);
        let portrait: Element<'_, Message> =
            match owner.and_then(|hero| picture_for(&format!("hero/{}", hero.id), 24)) {
                Some(face) => face.into(),
                None => container(glyph('\u{e46c}', 16.)).center(24).into(),
            };
        let marker = container(portrait).padding(1).style(|_| container::Style {
            background: Some(epic::BG.into()),
            border: iced::Border::default().rounded(13),
            ..Default::default()
        });
        let label = owner.map_or_else(
            || "已佩戴 · 未识别英雄".to_owned(),
            |hero| format!("已佩戴 · {}", hero.name),
        );
        picture = picture.push(
            container(
                tooltip(marker, text(label).size(12), tooltip::Position::Top)
                    .padding(5)
                    .style(epic::well_style),
            )
            .align_bottom(Length::Fill),
        );
    }
    if piece.stored {
        let tag = container(
            text("库存")
                .size(10)
                .font(title_font())
                .color(iced::Color::from_rgb8(0xD7, 0xEC, 0xF5)),
        )
        .padding([1, 4])
        .style(|_| container::Style {
            background: Some(epic::SURFACE_HI.into()),
            border: iced::Border {
                width: 1.,
                color: epic::BLUE,
                radius: 4.into(),
            },
            ..Default::default()
        });
        let placed = if piece.owner.is_empty() {
            container(tag)
                .align_bottom(Length::Fill)
                .align_left(Length::Fill)
        } else {
            container(tag)
                .align_bottom(Length::Fill)
                .center_x(Length::Fill)
        };
        picture = picture.push(placed);
    }
    let score_label = text(format!(
        "{}{}",
        piece.equipment_score(),
        if piece.reforge.is_some() { " ↑" } else { "" }
    ))
    .font(title_font())
    .size(12)
    .color(AMBER);
    let score: Element<'static, Message> = if let Some(preview) = piece.reforge_preview() {
        tip(score_label, preview, tooltip::Position::Top)
    } else {
        score_label.into()
    };
    let face = column![picture, score]
        .width(PIECE_FACE_WIDTH)
        .align_x(Center);
    let mut details = column![].width(piece_details_width(compact));
    for (index, stat) in std::iter::once(&piece.main).chain(&piece.subs).enumerate() {
        let primary = index == 0;
        let tint = if primary { epic::TEXT } else { epic::MUTED };
        let value = text(gear_amount(stat))
            .size(if primary { 15 } else { 12 })
            .color(tint);
        let active_hint = convertible.filter(|hint| index == hint.sub + 1);
        let already_modded = (1..=4).contains(&index) && piece.mods & (1 << (index - 1)) != 0;
        let badge: Option<Element<'static, Message>> = if let Some(hint) = active_hint {
            let note = conversion_hint_text(hint, already_modded);
            Some(
                tooltip(
                    tinted_conversion_icon(),
                    text(note).size(12),
                    tooltip::Position::Top,
                )
                .padding(5)
                .gap(4)
                .snap_within_viewport(true)
                .style(epic::well_style)
                .into(),
            )
        } else {
            conversion_icon(piece.mods, index).map(Into::into)
        };
        details = details.push(
            row![
                stat_icon(stat.index, if primary { 17 } else { 14 }),
                row![
                    text(if compact {
                        LABELS[stat.index]
                    } else {
                        STAT_NAMES[stat.index]
                    })
                    .size(if primary { 13 } else { 12 })
                    .color(tint)
                ]
                .extend(badge)
                .spacing(1)
                .align_y(Center),
                Space::new().width(Length::Fill),
                if primary {
                    value.font(title_font())
                } else {
                    value
                }
            ]
            .spacing(3)
            .align_y(Center)
            .height(if primary { 18 } else { 15 }),
        );
    }
    container(
        row![face, details]
            .spacing(piece_gap(compact))
            .align_y(Center),
    )
    .center(Length::Fill)
    .into()
}

const ROLL_WIDTH: u32 = 72;

fn bonus_button(
    content: Element<'static, Message>,
    menu: BonusMenu,
    width: u32,
) -> Element<'static, Message> {
    button(
        row![
            container(content).center_x(Length::Fill),
            text("▾").size(11).color(epic::MUTED)
        ]
        .align_y(Center),
    )
    .on_press(action(Event::Menu(Some(menu))))
    .padding([2, 4])
    .height(21)
    .width(width)
    .style(|_, status| epic::button_style(ButtonKind::Secondary, status))
    .into()
}

fn selected_imprint(hero: &Hero, state: &Fitting) -> ImprintChoice {
    state
        .imprint
        .or_else(|| {
            state
                .inventory
                .as_ref()?
                .imprint(hero)
                .map(|bonus| bonus.choice)
        })
        .unwrap_or_default()
}

fn imprint_color(grade: u8) -> iced::Color {
    match grade {
        0 => epic::MUTED,
        1..=4 => {
            let [red, green, blue] = IMPRINT_COLORS[grade as usize];
            iced::Color::from_rgb8(red, green, blue)
        }
        _ => iced::Color::from_rgb8(255, 104, 103),
    }
}

fn alternate_imprint(hero: &Hero, selected: ImprintChoice) -> Option<ImprintChoice> {
    let next = ImprintChoice {
        team: !selected.team,
        ..selected
    };
    hero.imprints
        .options()
        .any(|choice| choice.team == next.team && (next.grade == 0 || next.grade == choice.grade))
        .then_some(next)
}

fn imprint_controls(hero: &Hero, state: &Fitting) -> Element<'static, Message> {
    let selected = selected_imprint(hero, state);
    let bonus = hero.imprints.get(selected);
    let next = alternate_imprint(hero, selected);
    let toggle = button(imprint_picture(bonus))
        .padding(0)
        .on_press_maybe(next.map(|choice| action(Event::Imprint(Some(choice)))))
        .style(|_, status| epic::button_style(ButtonKind::Ghost, status));
    let mode = if selected.team { "群阵" } else { "自身" };
    let caption = bonus.map_or_else(|| format!("{mode} · 未刻印"), Imprint::description);
    let icon_control: Element<'static, Message> = if let Some(next) = next {
        tip(
            toggle,
            if next.team {
                "点击切换为群阵刻印"
            } else {
                "点击切换为自身刻印"
            },
            tooltip::Position::Top,
        )
    } else {
        toggle.into()
    };
    column![
        icon_control,
        bonus_button(
            text(caption)
                .size(12)
                .font(title_font())
                .color(imprint_color(selected.grade))
                .into(),
            BonusMenu::Imprint,
            104
        )
    ]
    .align_x(Center)
    .into()
}

fn bonus_menu(
    menu: BonusMenu,
    hero: &Hero,
    state: &Fitting,
    compact: bool,
) -> Element<'static, Message> {
    let inventory = state.inventory.as_deref();
    let range = Accessories::exclusive(hero, inventory).and_then(|item| item.range);
    let mut entries = column![].spacing(1).padding(4);
    let option = |line: Element<'static, Message>, active, event| {
        button(line)
            .padding([5, 8])
            .width(Length::Fill)
            .on_press(action(event))
            .style(popup_row_style(active))
    };
    let (offset, width) = match menu {
        BonusMenu::Exclusive => {
            if let Some(range) = range {
                let selected = state
                    .accessories
                    .resolve(hero, inventory)
                    .ok()
                    .and_then(|item| item.exclusive_value);
                for value in range.min..=range.max {
                    let line = row![
                        stat_icon(range.stat_index(), 15),
                        text(range.label(value)).size(13)
                    ]
                    .spacing(7)
                    .align_y(Center);
                    entries = entries.push(option(
                        line.into(),
                        selected == Some(value),
                        Event::ExclusiveValue(value),
                    ));
                }
            }
            (0, 92)
        }
        BonusMenu::Imprint => {
            let selected = selected_imprint(hero, state);
            let original = inventory.and_then(|data| data.imported_imprint(hero));
            let empty = ImprintChoice {
                grade: 0,
                ..selected
            };
            for choice in std::iter::once(empty).chain(
                hero.imprints
                    .options()
                    .filter(|entry| entry.team == selected.team),
            ) {
                let detail = hero
                    .imprints
                    .get(choice)
                    .map_or_else(|| "未刻印".to_string(), Imprint::description);
                let mut line = row![
                    container(grade_icon(choice.grade as usize)).center_x(36),
                    text(detail).size(13).color(imprint_color(choice.grade))
                ]
                .align_y(Center)
                .spacing(6);
                if original.is_some_and(|entry| entry.choice == choice) {
                    line = line
                        .push(Space::new().width(Length::Fill))
                        .push(text("导入").size(11).color(epic::MUTED));
                }
                entries = entries.push(option(
                    line.into(),
                    choice == selected,
                    Event::Imprint(Some(choice)),
                ));
            }
            if let Some(original) = original.filter(|entry| entry.choice.team != selected.team) {
                let line = row![
                    container(grade_icon(original.choice.grade as usize)).center_x(36),
                    text(format!("导入 · {}", original.choice.label()))
                        .size(12)
                        .color(epic::MUTED)
                ]
                .align_y(Center)
                .spacing(6);
                entries = entries.push(separator()).push(option(
                    line.into(),
                    false,
                    Event::Imprint(Some(original.choice)),
                ));
            }
            (
                if range.is_some() {
                    ROLL_WIDTH + if compact { 3 } else { 6 }
                } else {
                    0
                },
                192,
            )
        }
    };
    let menu = motion::menu(
        menu as usize,
        iced::widget::opaque(container(entries).width(width).style(epic::well_style)),
    );
    row![
        Space::new().width(offset),
        column![Space::new().height(60), menu]
    ]
    .into()
}

impl ShopBotApp {
    pub(super) fn artifact_picker(&self) -> Element<'_, Message> {
        let Some(hero) = self.fitting.current() else {
            return Space::new().into();
        };
        let query = self.filter.trim().to_lowercase();
        let mut actions = row![].spacing(6).align_y(Center);
        if self.fitting.inventory.is_some()
            && (!self.fitting.accessories.imported || self.fitting.accessories.artifact.is_some())
        {
            actions = actions.push(action_button(
                "恢复导入记录",
                action(Event::Preview(None)),
                ButtonKind::Ghost,
            ));
        }
        actions = actions.push(action_button(
            "卸下神器",
            action(Event::UnequipArtifact),
            ButtonKind::Ghost,
        ));
        let mut content = column![].spacing(3);
        let mut count = 0;
        let selection = self
            .fitting
            .accessories
            .resolve(hero, self.fitting.inventory.as_deref())
            .unwrap_or_default();
        for item in self
            .fitting
            .inventory
            .iter()
            .flat_map(|data| data.imported_artifacts())
            .filter(|item| item.fits(hero))
        {
            if ![&item.code, &item.name, &item.alias]
                .into_iter()
                .any(|value| value.to_lowercase().contains(&query))
            {
                continue;
            }
            let selected = selection.artifact.as_ref() == Some(&item.code);
            let line = row![]
                .extend(artwork(&item.icon, 42).map(Into::into))
                .push(text(&item.name).size(15).width(Length::Fill))
                .push(
                    row![]
                        .extend(library::artifact_class_icon(item, 17))
                        .push(
                            text(library::artifact_role(item))
                                .size(12)
                                .color(epic::MUTED),
                        )
                        .spacing(4)
                        .align_y(Center),
                )
                .push(stars(item.grade, false))
                .align_y(Center)
                .spacing(12);
            content = content.push(
                button(line)
                    .padding([6, 10])
                    .width(Length::Fill)
                    .on_press(action(Event::Preview(Some(item))))
                    .style(move |_, status| epic::list_item_style(selected, status)),
            );
            count += 1;
        }
        if count == 0 {
            content = content.push(
                container(
                    text(if self.fitting.inventory.is_none() {
                        "尚未导入装备数据，导入后可选择已有神器"
                    } else {
                        "未找到适用神器"
                    })
                    .size(13)
                    .color(epic::MUTED),
                )
                .padding([16, 4]),
            );
        }
        panel_body(
            "选择神器",
            format!("{} · {count} 件", hero.name),
            "搜索神器名称或别名",
            &self.filter,
            column![
                actions,
                scrollable(content.padding([0, 10]))
                    .direction(slim_scroll())
                    .height(Length::Fill)
                    .style(epic::scrollable_style),
            ]
            .spacing(8)
            .height(Length::Fill)
            .into(),
        )
    }

    pub(super) fn gear_set_picker(&self, mode: SetPicker) -> Element<'_, Message> {
        let state = &self.fitting;
        let pieces = selected_pieces(&state.sets);
        let (title, clear) = match mode {
            SetPicker::Required => (format!("指定套装 · {pieces}/6 件"), Event::ClearSets),
            SetPicker::Excluded => (
                format!(
                    "排除套装 · 已选 {}",
                    state.excluded.iter().filter(|&&on| on).count()
                ),
                Event::ClearExcluded,
            ),
        };
        let mut list = column![
            row![
                text(title).size(16).font(title_font()),
                Space::new().width(Length::Fill),
                action_button("清空", action(clear), ButtonKind::Ghost),
                close_button(ButtonKind::Secondary)
            ]
            .align_y(Center)
            .spacing(8)
        ]
        .spacing(10);
        if mode == SetPicker::Required {
            let mut bar = row![].spacing(6).align_y(Center).width(Length::Fill);
            if pieces == 0 {
                bar = bar.push(text("未指定").size(12).color(epic::SUBTLE));
            } else {
                for index in ordered_sets(&state.sets) {
                    let chip = button(
                        row![
                            icon(20 + index, 18),
                            text(SETS[index].1).size(12).color(epic::TEXT),
                            text("×").size(12).color(epic::MUTED),
                        ]
                        .spacing(4)
                        .align_y(Center),
                    )
                    .padding([3, 7])
                    .style(|_, status| {
                        let hover =
                            matches!(status, button::Status::Hovered | button::Status::Pressed);
                        button::Style {
                            background: Some(
                                if hover {
                                    epic::GOLD.scale_alpha(0.22)
                                } else {
                                    epic::GOLD.scale_alpha(0.12)
                                }
                                .into(),
                            ),
                            text_color: epic::TEXT,
                            border: iced::Border {
                                color: epic::GOLD.scale_alpha(if hover { 0.75 } else { 0.45 }),
                                width: 1.,
                                radius: 999.into(),
                            },
                            ..Default::default()
                        }
                    })
                    .on_press(action(Event::RemoveSet(index)));
                    bar = bar.push(chip);
                }
                bar = bar.push(Space::new().width(Length::Fill)).push(
                    text(if pieces >= 6 {
                        "已满".to_owned()
                    } else {
                        format!("剩 {} 件", 6 - pieces)
                    })
                    .size(11)
                    .color(if pieces >= 6 {
                        epic::GOLD
                    } else {
                        epic::SUBTLE
                    }),
                );
            }
            list = list.push(
                container(bar)
                    .height(38)
                    .padding([0, 10])
                    .align_y(Center)
                    .width(Length::Fill)
                    .style(epic::well_style),
            );
        }
        let mut grid = column![].spacing(10);
        for size in [4, 2] {
            grid = grid.push(
                text(if size == 4 { "四件套" } else { "两件套" })
                    .size(12)
                    .color(epic::MUTED),
            );
            let mut line = row![].spacing(6);
            let mut filled = 0;
            for (index, set) in SETS.iter().enumerate().filter(|(_, set)| set.2 == size) {
                let count = state.sets.iter().filter(|&&set| set == Some(index)).count();
                let fits = pieces + size <= 6;
                let (active, choose) = match mode {
                    SetPicker::Excluded => (state.excluded[index], Some(Event::Exclude(index))),
                    SetPicker::Required => (
                        count > 0,
                        (count > 0 || fits).then_some(Event::CycleSet(index)),
                    ),
                };
                let excluded = mode == SetPicker::Excluded && active;
                let mut label = row![
                    motion::mark(
                        index,
                        (active, count),
                        icon(20 + index, 22).opacity(if choose.is_none() {
                            0.4_f32
                        } else {
                            1.0_f32
                        })
                    ),
                    text(set.1)
                        .size(13)
                        .color_maybe(choose.is_none().then_some(epic::SUBTLE)),
                    Space::new().width(Length::Fill)
                ]
                .height(Length::Fill)
                .align_y(Center)
                .spacing(5);
                if excluded {
                    label = label.push(text("×").size(16).color(iced::Color::WHITE));
                } else if active && size == 2 {
                    let badge = container(text(format!("×{count}")).size(11).color(epic::GOLD))
                        .padding([1, 5])
                        .style(move |_| container::Style {
                            background: Some(
                                epic::GOLD
                                    .scale_alpha(match count {
                                        3 => 0.28,
                                        2 => 0.20,
                                        _ => 0.13,
                                    })
                                    .into(),
                            ),
                            border: iced::Border {
                                radius: 999.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        });
                    label = label.push(badge);
                } else if active {
                    label = label.push(text("✓").size(13).color(epic::GOLD));
                }
                let card = button(label)
                    .width(114)
                    .height(36)
                    .padding([0, 8])
                    .on_press_maybe(choose.map(action))
                    .style(move |_, status| {
                        if excluded {
                            exclusion_style(status)
                        } else if status == button::Status::Disabled && !active {
                            button::Style {
                                background: Some(epic::SURFACE.scale_alpha(0.4).into()),
                                text_color: epic::SUBTLE,
                                border: iced::Border {
                                    color: iced::Color::TRANSPARENT,
                                    width: 1.,
                                    radius: 8.into(),
                                },
                                ..Default::default()
                            }
                        } else {
                            epic::list_item_style(active, status)
                        }
                    });
                let area = mouse_area(card);
                let cell: Element<'_, Message> = if mode == SetPicker::Required && count > 0 {
                    area.on_right_press(action(Event::RemoveSet(index))).into()
                } else {
                    area.into()
                };
                line = line.push(cell);
                filled += 1;
                if filled == 4 {
                    grid = grid.push(line);
                    line = row![].spacing(6);
                    filled = 0;
                }
            }
            if filled != 0 {
                grid = grid.push(line);
            }
        }
        list = list.push(
            scrollable(grid)
                .direction(slim_scroll())
                .height(Length::Fill)
                .style(epic::scrollable_style),
        );
        container(list)
            .padding(20)
            .width(Length::Fill)
            .style(epic::group_style)
            .into()
    }

    fn gear_conditions(&self, compact: bool) -> Element<'_, Message> {
        let state = &self.fitting;
        let style = state.tag_trigger();
        let choose_set = |mode: SetPicker| {
            let excluded = mode == SetPicker::Excluded && state.excluded.contains(&true);
            let mut content = row![].spacing(4).align_y(Center).height(20);
            if mode == SetPicker::Required {
                if state.sets.iter().all(Option::is_none) {
                    content = content.push(text("无").size(13).width(Length::Fill));
                } else {
                    for index in ordered_sets(&state.sets) {
                        content = content.push(icon(20 + index, 20));
                    }
                    content = content.push(Space::new().width(Length::Fill));
                }
            } else if excluded {
                content = content.push(excluded_icons(state.excluded));
            } else {
                content = content.push(text("无").size(13).width(Length::Fill));
            }
            button(content.push(glyph('\u{e071}', 14.).width(14)))
                .padding([3, 6])
                .width(Length::Fill)
                .style(move |_, status| {
                    if excluded {
                        exclusion_style(status)
                    } else {
                        epic::button_style(ButtonKind::Secondary, status)
                    }
                })
                .on_press(action(Event::OpenSets(mode)))
        };
        let name_width = if compact { 73 } else { 79 };
        let useful = state
            .current()
            .filter(|_| state.strict)
            .map(|hero| state.goal().effective_attributes(hero))
            .unwrap_or_default();
        let field = |index: usize| {
            let name = row![
                stat_icon(index, 15),
                text(format!(
                    "{}{}",
                    LABELS[index],
                    if index >= 4 { " %" } else { "" }
                ))
                .size(12)
                .color(if !state.strict {
                    epic::MUTED
                } else if useful[index] {
                    epic::GOLD
                } else {
                    epic::SUBTLE
                })
            ]
            .spacing(5)
            .align_y(Center);
            let hero = state.current();
            let blocked = state.tags.iter().find(|tag| tag.excludes(index));
            let allowed = blocked.is_none()
                && match index {
                    4 => hero.is_none_or(|hero| hero.crit_rate_score_cap() > 0.),
                    5 => hero.is_none_or(|hero| hero.crit),
                    _ => true,
                };
            let note = hero.and_then(Hero::scoring_note);
            let label: Element<'_, Message> = if state.strict {
                let hint = if blocked.is_some() {
                    "当前配装目标已排除此项"
                } else if !allowed {
                    note.unwrap_or("不计分")
                } else if useful[index] {
                    "点击排除"
                } else {
                    "点击纳入"
                };
                tooltip(
                    button(name)
                        .padding([3, 1])
                        .width(name_width)
                        .on_press_maybe(allowed.then_some(action(Event::Useful(index))))
                        .style(|_, status| epic::button_style(ButtonKind::Ghost, status)),
                    text(hint).size(12),
                    tooltip::Position::Top,
                )
                .padding(5)
                .style(epic::well_style)
                .into()
            } else {
                name.width(name_width).into()
            };
            let maximum = motion::input(
                text_input("不限", &state.limits[index])
                    .on_input(move |value| action(Event::Maximum(index, value)))
                    .on_submit(action(Event::Solve))
                    .style(epic::input_style)
                    .size(12)
                    .width(Length::FillPortion(2))
                    .padding([3, 6]),
            );
            row![
                label,
                motion::input(
                    text_input("不限", &state.inputs[index])
                        .on_input(move |value| action(Event::Minimum(index, value)))
                        .on_submit(action(Event::Solve))
                        .style(epic::input_style)
                        .size(12)
                        .width(Length::FillPortion(2))
                        .padding([3, 6])
                ),
                maximum,
                row![
                    motion::slider(
                        iced::widget::slider(0..=10, state.weights[index], move |weight| action(
                            Event::Weight(index, weight)
                        ))
                        .height(17)
                        .default(0)
                    ),
                    motion::change(
                        state.weights[index],
                        0,
                        text(state.weights[index])
                            .size(12)
                            .width(18)
                            .align_x(iced::alignment::Horizontal::Right)
                            .color(if state.weights[index] == 0 {
                                epic::SUBTLE
                            } else {
                                epic::GOLD
                            })
                    ),
                ]
                .align_y(Center)
                .spacing(4)
                .width(Length::FillPortion(3))
                .height(21)
            ]
            .spacing(7)
            .align_y(Center)
            .height(Length::Fill)
        };
        let caption = |name: &'static str| text(name).size(12).color(epic::MUTED);
        let labels = row![
            caption(if state.strict {
                "有效属性"
            } else {
                "属性"
            })
            .width(name_width),
            caption("下限").width(Length::FillPortion(2)),
            caption("上限").width(Length::FillPortion(2)),
            caption("权重").width(Length::FillPortion(3)),
        ]
        .spacing(7);
        let fields = STAT_ORDER.into_iter().fold(
            column![labels].spacing(2).height(Length::Fill),
            |fields, index| fields.push(field(index)),
        );
        let main_stat = |slot: usize| {
            row![
                slot_icon(slot + 3, 17),
                main_stat_popup(slot, state.main_stats[slot])
            ]
            .align_y(Center)
            .spacing(5)
            .width(Length::Fill)
        };
        let restrictions = row![main_stat(0), main_stat(1), main_stat(2),]
            .spacing(6)
            .align_y(Center);
        let dirty = state.changed();
        let run = button(
            container(
                text(if state.opening {
                    "读取中…"
                } else if state.running {
                    "计算中…"
                } else if state.analysis.is_some() {
                    if dirty {
                        "重新分析"
                    } else {
                        "开始分析"
                    }
                } else if dirty {
                    "重新生成"
                } else {
                    "生成配装"
                })
                .font(title_font())
                .size(14),
            )
            .center_x(Length::Fill),
        )
        .width(100)
        .padding(6)
        .style(|_, status| epic::button_style(ButtonKind::Primary, status))
        .on_press_maybe((!state.running && !state.opening).then_some(action(Event::Solve)));
        let settings = row![
            text("配装目标")
                .size(13)
                .font(title_font())
                .color(epic::TEXT)
                .width(54),
            style,
        ]
        .spacing(7)
        .align_y(Center);
        let required = row![
            caption("指定套装")
                .width(54)
                .wrapping(iced::widget::text::Wrapping::None),
            choose_set(SetPicker::Required),
            caption("排除套装")
                .width(54)
                .wrapping(iced::widget::text::Wrapping::None),
            choose_set(SetPicker::Excluded),
        ]
        .align_y(Center)
        .spacing(7);
        let (reset_label, reset_event, reset_kind) = if state.reset_confirm {
            ("确认重置", Event::Reset, ButtonKind::Danger)
        } else {
            ("重置", Event::AskReset, ButtonKind::Ghost)
        };
        let reset_btn = button(
            container(text(reset_label).size(12).align_x(Center))
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(68)
        .height(26)
        .padding([0, 6])
        .on_press(action(reset_event))
        .style(move |_, status| epic::button_style(reset_kind, status));
        let controls = row![
            tooltip(
                motion::toggle(
                    state.include_equipped,
                    toggler(state.include_equipped)
                        .label("借装")
                        .size(16)
                        .text_size(12)
                        .on_toggle(|enabled| action(Event::Equipped(enabled)))
                ),
                text("含其他英雄未锁定装备").size(12),
                tooltip::Position::Top
            )
            .padding(6)
            .style(epic::well_style),
            Space::new().width(Length::Fill),
            tooltip(
                motion::toggle(
                    state.strict,
                    toggler(state.strict)
                        .label("纯净")
                        .size(16)
                        .text_size(12)
                        .on_toggle(|enabled| action(Event::Strict(enabled)))
                ),
                text("仅选有效词条装备，开启后可点击属性名调整").size(12),
                tooltip::Position::Top
            )
            .padding(5)
            .style(epic::well_style),
            reset_btn,
            run
        ]
        .spacing(6)
        .align_y(Center);
        column![
            settings,
            required,
            restrictions,
            state.range_controls(fields.into()),
            controls
        ]
        .spacing(5)
        .height(Length::Fill)
        .width(Length::Fill)
        .into()
    }

    pub(super) fn gear_roster(&self) -> Element<'_, Message> {
        comparison::roster(&self.fitting)
    }

    pub(super) fn gear_mcp(&self) -> Element<'_, Message> {
        let state = &self.fitting;
        let share = motion::toggle(
            state.shared,
            toggler(state.shared)
                .label("Magpie MCP")
                .size(17)
                .text_size(13)
                .on_toggle_maybe(
                    state
                        .inventory
                        .as_ref()
                        .map(|_| |enabled| action(Event::Share(enabled))),
                ),
        );
        let share = tip(
            share,
            if state.inventory.is_none() {
                "请先导入装备数据"
            } else {
                "共享当前装备档给已接入的 AI 助手，接收配装推荐"
            },
            tooltip::Position::Bottom,
        );
        row![share]
            .extend(state.shared.then(|| {
                action_button(
                    "查看推荐",
                    action(Event::Recommendation),
                    ButtonKind::Secondary,
                )
                .into()
            }))
            .align_y(Center)
            .spacing(10)
            .into()
    }

    pub(super) fn gear_import(&self) -> Element<'_, Message> {
        let state = &self.fitting;
        let automatic = state.source.as_ref().is_none_or(|source| !source.paused);
        let library = state.using_library_source();
        let file = state.inventory.as_ref().map_or_else(
            || {
                if automatic {
                    "等待导入".into()
                } else {
                    "已暂停".into()
                }
            },
            |inventory| {
                let mut info = format!(
                    "装备 {} · 英雄 {}",
                    inventory.items.len(),
                    state.owned_ids().len()
                );
                if inventory.skipped > 0 {
                    info.push_str(&format!(" · 跳过 {}", inventory.skipped));
                }
                info
            },
        );
        let source_busy = state.opening || state.library.busy;
        let load_label = if source_busy {
            "读取中…"
        } else {
            "数据源管理"
        };
        let load = button(
            container(
                row![
                    glyph('\u{e116}', 15.0),
                    text(load_label).size(12).font(title_font())
                ]
                .spacing(6)
                .align_y(Center),
            )
            .center_x(Length::Fill),
        )
        .width(98)
        .style(|_, status| epic::button_style(ButtonKind::Secondary, status))
        .on_press_maybe((!source_busy).then(|| action(Event::Library(library::Command::Manage))))
        .padding([4, 6]);
        let mut tools = row![Element::from(load)].align_y(Center).spacing(6);
        let capture_label = if state.capture_busy {
            "解析中…".to_owned()
        } else if let Some(sniffer) = &state.sniff {
            let bytes = sniffer.payload_bytes();
            if bytes >= 1024 * 1024 {
                format!("停止 · {:.1} MB", bytes as f64 / (1024.0 * 1024.0))
            } else if bytes >= 1024 {
                format!("停止 · {} KB", bytes / 1024)
            } else {
                format!("停止 · {} 包", sniffer.packets())
            }
        } else {
            "开始采集".to_owned()
        };
        let capture_kind = if state.sniff.is_some() {
            ButtonKind::Primary
        } else {
            ButtonKind::Secondary
        };
        let capture_btn =
            button(container(text(capture_label).size(12).align_x(Center)).center_x(Length::Fill))
                .width(108)
                .style(move |_, status| epic::button_style(capture_kind, status))
                .on_press_maybe((!state.capture_busy).then(|| action(Event::SniffToggle)))
                .padding([4, 6]);
        let capture_widget: Element<'_, Message> = if state.sniff.is_none() && !state.capture_busy {
            hint_content(
                capture_btn,
                container(
                    text("需安装 Npcap，兼容 Clash/TUN 及常见本机代理；先点采集再登录进大厅")
                        .size(12)
                        .color(epic::MUTED),
                )
                .max_width(260),
            )
        } else {
            capture_btn.into()
        };
        tools = tools.push(capture_widget);
        tools = tools.push(state.hotspot.button());
        tools = tools.push(tip(
            action_button("云同步", action(Event::CloudOpen), ButtonKind::Secondary)
                .padding([4, 6]),
            "登录百里账号拉取云端装备与英雄快照",
            tooltip::Position::Bottom,
        ));
        let (marker, detail_title, detail) = if let Some(inventory) = &state.inventory {
            let age = state.stamp.as_ref().map_or_else(
                || state.library_name().unwrap_or("上次导入").to_owned(),
                |stamp| format!("文件保存于 {}", stamp.age()),
            );
            (
                if automatic || library {
                    epic::GREEN
                } else {
                    AMBER
                },
                if library {
                    "资源库 · 当前数据源"
                } else if let Some(label) = state.snapshot_label() {
                    label
                } else if automatic {
                    "外部文件 · 自动同步中"
                } else {
                    "外部文件 · 已暂停"
                },
                {
                    let name = inventory.path.file_name().map_or_else(
                        || inventory.path.display().to_string(),
                        |name| name.to_string_lossy().into_owned(),
                    );
                    let mut detail = if state.stamp.is_some() {
                        format!("{file}\n{name} · {age}")
                    } else {
                        format!("{file}\n{age}")
                    };
                    let issues: Vec<String> = [
                        ("主属性异常", inventory.audit.invalid_main),
                        ("其他跳过", inventory.audit.invalid_other),
                        ("归属冲突", inventory.audit.conflicts),
                    ]
                    .into_iter()
                    .filter(|(_, count)| *count > 0)
                    .map(|(label, count)| format!("{label} {count}"))
                    .collect();
                    if !issues.is_empty() {
                        detail.push('\n');
                        detail.push_str(&issues.join(" · "));
                    }
                    detail
                },
            )
        } else {
            (
                if automatic { epic::SUBTLE } else { AMBER },
                if library {
                    "暂无库内装备"
                } else if automatic {
                    "等待导入"
                } else {
                    "外部文件 · 已暂停"
                },
                if automatic {
                    "支持 Fribbels 存档、TXT / JSON 和 pcap".to_owned()
                } else {
                    "可在「数据源管理」中导入或切换数据源".to_owned()
                },
            )
        };
        tools = tools.push(toolbar_hint(
            container(dot(marker, 8.0))
                .padding(6)
                .style(epic::ring_style),
            detail_title,
            &detail,
        ));
        tools.into()
    }

    pub(super) fn gear_page(&self) -> Element<'_, Message> {
        motion::change(
            (&self.fitting.hero, self.fitting.initial_load_pending()),
            0,
            iced::widget::responsive(move |size| self.gear_layout(size)),
        )
    }

    fn gear_layout(&self, size: Size) -> Element<'_, Message> {
        let state = &self.fitting;
        if state.initial_load_pending() {
            return container(text("读取配装数据…")).center(Length::Fill).into();
        }
        if state.catalog.is_some() && state.current().is_none() {
            return button(
                container(
                    text(if !state.owned_ids().is_empty() {
                        "点击选择英雄"
                    } else {
                        "选择英雄模拟配装"
                    })
                    .size(16)
                    .color(epic::MUTED),
                )
                .center(Length::Fill),
            )
            .style(|_, status| epic::list_item_style(false, status))
            .on_press(action(Event::Heroes))
            .into();
        }
        let (Some(hero), Some(db)) = (state.current(), &state.catalog) else {
            return container(text(if state.status.is_empty() {
                "读取英雄库…"
            } else {
                &state.status
            }))
            .center(Length::Fill)
            .into();
        };
        let result = state.plans.get(state.selected);
        let counts = state.available;
        let current = &state.equipped;
        let shown = result.or(current.as_ref());
        let worn = &state.partial_worn;
        let conversion_ctx = state
            .goal()
            .conversion_context(hero, state.inventory.as_deref());
        let conversions = shown
            .map(|build| build.conversion_hints(&conversion_ctx))
            .unwrap_or_else(|| std::array::from_fn(|_| None));
        let panel = panel_preview(hero, state, shown, worn.as_ref());
        let compact = size.width < 1090.;
        let available = counts.iter().sum();
        let mut equipment = column![
            container(accessories(hero, state, compact)).center_y(57),
            separator(),
            set_line(state, shown, available)
        ]
        .spacing(2)
        .height(Length::Fill)
        .width(Length::FillPortion(39));
        for [left, right] in [[0, 3], [1, 4], [2, 5]] {
            let cell = |slot: usize| {
                let piece = shown
                    .and_then(|build| build.pieces.get(slot))
                    .or_else(|| worn.as_ref()?.get(slot)?.as_ref());
                let card = equipment_cell(
                    slot,
                    shown,
                    conversions[slot].as_ref(),
                    hero,
                    state,
                    db,
                    compact,
                );
                let order = (slot % 3) * 2 + slot / 3;
                motion::change(piece.map(|item| &item.id), order, card)
            };
            equipment = equipment.push(
                row![cell(left), cell(right)]
                    .spacing(if compact { 4 } else { 10 })
                    .height(Length::Fill),
            );
        }
        let divider = || {
            container(Space::new())
                .width(1)
                .height(Length::Fill)
                .style(epic::divider_style)
        };
        let upper = row![
            container(hero_stats(hero, state, current.as_ref(), panel, compact))
                .width(Length::FillPortion(24)),
            divider(),
            equipment,
            divider(),
            container(self.gear_conditions(compact)).width(Length::FillPortion(37))
        ]
        .spacing(if compact { 6 } else { 12 })
        .height((size.height * 0.59).clamp(392., 478.));
        let (update_label, update_icon, update_kind, update_accent, update_msg) =
            if let Some(progress) = &state.update_progress {
                let can_cancel = progress.phase() != crate::app_update::Phase::Verifying;
                (
                    progress.label(),
                    '\u{e148}',
                    ButtonKind::Secondary,
                    Some(epic::GOLD),
                    can_cancel.then(|| action(Event::ApplyUpdate)),
                )
            } else if let Some(release) = &state.available_update {
                let (verb, icon) = if release.can_self_update() {
                    ("更新", '\u{e0b6}')
                } else {
                    ("下载", '\u{e0bd}')
                };
                (
                    format!("{verb} {}", release.tag),
                    icon,
                    ButtonKind::Secondary,
                    Some(epic::GOLD),
                    Some(action(Event::ApplyUpdate)),
                )
            } else if state.checking || state.app_checking {
                (
                    "检查中…".to_owned(),
                    '\u{e148}',
                    ButtonKind::Ghost,
                    None,
                    None,
                )
            } else {
                (
                    "检查更新".to_owned(),
                    '\u{e148}',
                    ButtonKind::Ghost,
                    None,
                    Some(action(Event::Check(true))),
                )
            };
        let mut update_glyph = glyph(update_icon, 14.0);
        let mut update_text = text(update_label)
            .size(12)
            .font(title_font())
            .wrapping(iced::widget::text::Wrapping::None);
        if let Some(color) = update_accent {
            update_glyph = update_glyph.color(color);
            update_text = update_text.color(color);
        }
        let update_hint = if state.update_progress.is_some() {
            Some("点击取消下载并保留进度")
        } else if let Some(release) = &state.available_update {
            Some(if release.can_self_update() {
                "下载校验安装包后自动静默更新"
            } else {
                "打开 GitHub 发布页手动下载"
            })
        } else if state.checking || state.app_checking {
            None
        } else {
            Some("同时检查英雄库与软件新版本")
        };
        let update_btn = button(row![update_glyph, update_text].spacing(5).align_y(Center))
            .width(Length::Shrink)
            .style(move |_, status| epic::button_style(update_kind, status))
            .on_press_maybe(update_msg)
            .padding([3, 8]);
        let update: Element<'_, Message> = if let Some(hint) = update_hint {
            tip(update_btn, hint, tooltip::Position::Top)
        } else {
            update_btn.into()
        };
        let complete = db.complete();
        let info = if complete == db.heroes.len() {
            format!("英雄库 {}  ·  {} 位", db.date, db.heroes.len())
        } else {
            format!(
                "英雄库 {}  ·  {} 位  ·  {} 位含技能",
                db.date,
                db.heroes.len(),
                complete
            )
        };
        let explanation = state
            .tradeoff(hero)
            .or_else(|| {
                result.and_then(|plan| {
                    let data = state.inventory.as_ref()?;
                    let goal = state.applied.as_ref()?;
                    let k = goal.damage_skill?;
                    let m = goal.formula(data, hero, k)?;
                    let value = m.estimate(plan);
                    let old = m.estimate(current.as_ref()?);
                    Some(format!("S{k}{} {value} ({:+})", m.hit_label(), value - old))
                })
            })
            .unwrap_or_default();
        let (note, color) = if state.changed() {
            ("条件已修改，请重新生成", AMBER)
        } else if !state.status.is_empty() {
            (state.status.as_str(), epic::MUTED)
        } else if result.is_some() && !explanation.is_empty() {
            (explanation.as_str(), epic::MUTED)
        } else {
            ("", epic::SUBTLE)
        };
        let footer = row![
            text(info).size(12).color(epic::MUTED),
            motion::change(
                note,
                0,
                text(note.to_owned())
                    .color(color)
                    .size(12)
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Right)
                    .wrapping(iced::widget::text::Wrapping::None)
            ),
            update
        ]
        .spacing(12)
        .align_y(Center);
        let page = column![
            upper,
            separator(),
            motion::change(
                (state.plans.len(), state.running),
                0,
                comparison::table(state, hero, current.as_ref()),
            ),
            footer
        ]
        .spacing(5);
        let Some(menu) = state.menu else {
            return stack![page].into();
        };
        let backdrop = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(action(Event::Menu(None)));
        let overlay = row![
            Space::new().width(Length::FillPortion(24)),
            Space::new().width(1),
            container(bonus_menu(menu, hero, state, compact)).width(Length::FillPortion(39)),
            Space::new().width(1),
            Space::new().width(Length::FillPortion(37))
        ]
        .spacing(if compact { 6 } else { 12 });
        stack![page, iced::widget::opaque(backdrop), overlay].into()
    }
}

#[cfg(test)]
mod tests;
