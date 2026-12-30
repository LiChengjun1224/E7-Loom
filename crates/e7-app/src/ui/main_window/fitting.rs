use super::*;
use crate::gear::{
    self, Accessories, Accessory, Build, Catalog, Goal, Hero, Imprint, ImprintChoice, Inventory,
    LABELS, ROLES, SETS, SLOTS, Style, Tag, Tags, Worn,
};
use iced::Alignment::Center;

mod analysis;
#[macro_use]
mod assets;
mod batch;

const SVG_UNDO: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M5.5 3.5L2.5 6.5L5.5 9.5"/><path d="M3 6.5H9.5A3.5 3.5 0 1 1 9.5 13.5H6"/></svg>"#;
mod cards;
mod cloud;
mod comparison;
mod events;
mod hints;
mod hotspot;
mod library;
mod notice;
mod picker;
mod popup;
mod range;
mod skills;
mod traits;
mod view;

use assets::*;
use cards::*;
use comparison::Metric;
use gear::sync::{Source, Stamp, Update};
use gear::{Analysis, Objective};
#[cfg(test)]
use notice::{MAX_NOTICES, gear_notice};
use notice::{Notice, NoticeEntry, push_notice};
use popup::Popup;

// 三页共用常用目标的内容高度，末行下方保留与左右一致的 18 px。
pub(super) const TAG_PANEL_HEIGHT: u32 = 538;
const STAT_ORDER: [usize; LABELS.len()] = [0, 2, 1, 3, 4, 5, 6, 7, 8];
use gear::STAT_NAMES;
const MAIN_NAMES: [&str; 11] = [
    LABELS[0],
    LABELS[1],
    LABELS[2],
    LABELS[3],
    STAT_NAMES[4],
    STAT_NAMES[5],
    STAT_NAMES[6],
    STAT_NAMES[7],
    "攻击 %",
    "生命 %",
    "防御 %",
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

#[derive(Debug, Clone, Copy)]
pub enum Job {
    Load,
    Catalog,
    CheckApp,
    Download,
    Source(u64),
    Capture,
    Cloud,
    Solve(u64),
}

#[derive(Debug, Clone)]
pub enum Event {
    Library(library::Command),
    Failed(Job),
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
    Imported(
        u64,
        gear::sync::FailedExports,
        Source,
        Result<Option<Update>, String>,
    ),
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
    AssumeReforge(bool),
    ToggleReforgePreview(String),
    Strict(bool),
    FullSets(bool),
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
    TogglePlanLock,
    Sort(Metric),
    RemoveSort(Metric),
    ResetSort,
    MultiSort,
    PlanLimit(String),
    PlanLimitCommit,
    PlanLimitStep(i32),
    Undo,
    Share(bool),
    Recommendation,
    Roster(bool),
    RosterTeam(Vec<String>),
    RosterReady(u64, Result<Arc<gear::roster::Report>, String>),
    Batch(batch::Command),
    BatchSingleReady(u64, String, Result<Build, String>),
    InspectRoster(usize),
    ShowRoster,
}

/// 默认开启的布尔开关，便于 `#[derive(Default)]` 自动保持开启态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DefaultTrue(pub(super) bool);

impl Default for DefaultTrue {
    fn default() -> Self {
        Self(true)
    }
}

#[derive(Default)]
pub(super) struct Fitting {
    library: library::State,
    picker: picker::State,
    pub(super) batch: batch::State,
    prefs: gear::prefs::HeroPrefStore,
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
    failed_exports: gear::sync::FailedExports,
    request: u64,
    source_error: String,
    inventory: Option<Arc<Inventory>>,
    equipment_index: std::cell::RefCell<gear::EquipmentIndex>,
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
    assume_reforge: DefaultTrue,
    reforge_overrides: std::collections::HashSet<String>,
    strict: bool,
    full_sets: bool,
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
    borrow_lock_on_install: bool,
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
    cloud_code_until: Option<Instant>,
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
            full_sets: self.full_sets,
            assume_reforge: self.assume_reforge.0,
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
        let mut failed = if manual {
            Default::default()
        } else {
            std::mem::take(&mut self.failed_exports)
        };
        background(Job::Source(request), move || {
            let result = source.poll_cached(previous.as_ref(), &mut failed);
            Event::Imported(request, failed, source, result)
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
        self.multi_sort = false;
        self.roster = None;
        if self.batch.active {
            self.sync_batch_to_roster();
        }
        self.refresh_counts();
    }
    fn refresh_candidates(&mut self) -> Vec<bool> {
        let mut counts = [0; 6];
        let mut slots = [0u8; SETS.len()];
        let mut exclusions = std::array::from_fn(|_| std::collections::BTreeMap::new());
        let mut reserved = Vec::new();
        if let (Some(inventory), Some(hero)) = (&self.inventory, self.current()) {
            if let Some(data) = &self.library.active
                && data.entry.key == inventory.key()
                && !self.batch.active
            {
                reserved = gear::vault::borrow_reserved(&data.plans, inventory, hero);
            }
            let goal = self.goal();
            let record = Worn::for_hero(&inventory.worn, hero);
            let rejection = goal.piece_filter(hero, record);
            for (index, piece) in inventory.items.iter().enumerate() {
                if reserved.get(index) == Some(&true) {
                    *exclusions[piece.slot].entry("主配装锁定").or_default() += 1;
                    continue;
                }
                let effective = if goal.assume_reforge {
                    piece.reforged_preview()
                } else {
                    None
                };
                let candidate = effective.as_ref().unwrap_or(piece);
                if let Some(reason) = rejection(candidate) {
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
        reserved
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
        let reserved = self.refresh_candidates();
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
        background(Job::Solve(revision), move || {
            Event::Solved(
                revision,
                match analysis {
                    Some(options) => {
                        gear::analyze_available(&inventory, &hero, &goal, &reserved, options)
                    }
                    None => gear::solve_available(&inventory, &hero, &goal, &reserved),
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
        self.full_sets = false;
        self.assume_reforge = DefaultTrue(true);
        self.reforge_overrides.clear();
        self.useful = None;
        self.weights = [0; LABELS.len()];
        self.excluded.fill(false);
        self.imprint = None;
    }

    /// 当前配装界面是否以重铸后 Lv90 属性预览指定装备。
    pub(super) fn reforge_active(&self, piece: &gear::Piece) -> bool {
        piece.can_reforge_preview()
            && (self.assume_reforge.0 ^ self.reforge_overrides.contains(&piece.id))
    }

    pub(super) fn preview_piece(&self, piece: &gear::Piece) -> gear::Piece {
        if self.reforge_active(piece)
            && let Some(projected) = piece.reforged_preview()
        {
            projected
        } else {
            piece.clone()
        }
    }

    /// 按当前配装页的重铸开关与单件切换状态，返回用于面板/溢出/属性转换联动的预览方案。
    pub(super) fn preview_build(&self, build: &Build, hero: &Hero) -> Build {
        let mut preview = build.clone();
        let mut any_changed = false;
        for piece in &mut preview.pieces {
            if self.reforge_active(piece)
                && let Some(projected) = piece.reforged_preview()
            {
                *piece = projected;
                any_changed = true;
            }
        }
        // 当存在重铸预览，或原本由重铸模式求出的方案被手动关闭了重铸/单件还原时，统一重算面板与溢出。
        // 沿用方案自身固化的刻印与神器，避免把单人页草稿注入「当前」行或其他已生成候选行。
        let needs_recalc =
            any_changed || preview.pieces.iter().any(gear::Piece::can_reforge_preview);
        if needs_recalc {
            let mut accessories = build.accessories.clone();
            accessories.artifact.get_or_insert_with(String::new);
            let goal = Goal {
                imprint: Some(build.imprint.map(|bonus| bonus.choice).unwrap_or_default()),
                accessories,
                ..Default::default()
            };
            if let Ok((stats, overflow)) =
                goal.preview_panel(hero, self.inventory.as_deref(), &preview.pieces)
            {
                preview.stats = stats;
                preview.overflow = overflow;
            }
        }
        preview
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
        background(Job::Catalog, move || {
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

fn background(kind: Job, job: impl FnOnce() -> Event + Send + 'static) -> Task<Message> {
    Task::perform(
        async move { tokio::task::spawn_blocking(job).await },
        move |result| Message::Gear(result.unwrap_or(Event::Failed(kind))),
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
        } else if self.page == Page::Gear && self.fitting.sniff.is_some() {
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
        // 与通知共用单次唤醒，面板隐藏期间只保留截止时间。
        let code_tick = if self.panel == Some(Panel::CloudSync) && self.fitting.cloud.is_none() {
            self.fitting.next_code_tick(Instant::now())
        } else {
            None
        };
        let deadline = self
            .fitting
            .notice_deadline()
            .into_iter()
            .chain(self.fitting.library.motion_deadline())
            .chain(code_tick)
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
}

impl Fitting {
    pub(super) fn pref_scope(&self) -> String {
        if self.using_library_source()
            && let Some(active) = &self.library.active
        {
            return active.preference_scope();
        }
        if let Some(inventory) = &self.inventory {
            return inventory.key().to_owned();
        }
        "default".to_owned()
    }

    pub(super) fn pref_key(&self, hero_id: &str, instance: Option<&str>) -> String {
        gear::prefs::HeroPrefStore::key(&self.pref_scope(), hero_id, instance)
    }

    pub(super) fn hero_pref(&self, hero_id: &str, instance: Option<&str>) -> gear::prefs::HeroPref {
        let key = self.pref_key(hero_id, instance);
        self.prefs.get(&key).cloned().unwrap_or_default()
    }

    pub(super) fn migrate_active_scope(&mut self) {
        if self.using_library_source()
            && let Some(active) = &self.library.active
            && let Err(e) = self
                .prefs
                .migrate_scope(&active.entry.key, &active.preference_scope())
        {
            self.notify(Notice::Failure, e);
        }
    }

    pub(super) fn load_pref_for_current(&mut self) {
        let Some((hero_id, instance)) = self.current().map(|h| (h.id.clone(), h.instance.clone()))
        else {
            self.reset_conditions();
            return;
        };
        let key = self.pref_key(&hero_id, instance.as_deref());
        if let Some(pref) = self.prefs.get(&key).cloned() {
            let goal = pref.to_goal(self.effective_plan_limit());
            self.load_goal(goal);
        } else {
            self.reset_conditions();
        }
    }

    fn write_current_pref(
        &mut self,
        pref: gear::prefs::HeroPref,
        in_refine: bool,
    ) -> Result<bool, String> {
        let Some(hero) = self.current() else {
            return Ok(false);
        };
        let key = self.pref_key(&hero.id, hero.instance.as_deref());
        let changed = self.prefs.set(key, pref)?;
        if changed && !in_refine {
            // 单人编辑结束上一轮批量撤销历史，避免旧快照回滚后来的单人修改。
            self.batch.undo_stack.clear();
        }
        Ok(changed)
    }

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
        self.reforge_overrides.clear();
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
        self.assume_reforge = DefaultTrue(goal.assume_reforge);
        self.strict = goal.strict;
        self.full_sets = goal.full_sets;
        self.useful = goal.useful;
        if (gear::PLAN_LIMIT_MIN..=gear::PLAN_LIMIT_MAX).contains(&goal.plan_limit) {
            self.plan_limit = goal.plan_limit;
            self.plan_limit_input = goal.plan_limit.to_string();
        }
    }
}

#[cfg(test)]
mod tests;
