use super::*;

mod artifacts;
mod detail;
mod facets;
mod plans;
mod sources;
use facets::*;
pub(super) use facets::{
    BETA_COLOR, Facets, Selection, artifact_class_icon, artifact_role, beta_portrait,
    hero_all_stored, hero_traits_for_filter, matches_hero, matches_hero_status, storage_portrait,
    toggle_choice, unowned_portrait, visible_rows,
};
use gear::prefs::fribbels::{
    FieldStatus as PrefFieldStatus, Filter as PrefFilter, Policy as PrefPolicy,
    Preview as PrefPreview,
};
use gear::vault::{self, Entry, Plan, PlanRole, Snapshot};
use iced::widget::column;
use plans::*;
use std::cell::OnceCell;
use std::collections::HashMap;

const TABS: [&str; 4] = ["英雄图鉴", "装备库", "神器库", "配装库"];
const TILE_HEIGHT: [f32; 4] = [168., 102., 164., 168.];
const TILE_MIN_WIDTH: [f32; 4] = [152., 214., 130., 152.];
const GAP: f32 = 10.;
const SCROLL_GUTTER: f32 = 15.; // slim_scroll：滚动条 4 + 两侧各 1 + 间隔 9。
const JOBS: [&str; 6] = ["骑士", "战士", "盗贼", "射手", "魔导士", "精灵师"];
const ELEMENTS: [&str; 6] = ["火焰", "寒气", "自然", "光明", "黑暗", "以太"];
const SIGNS: [&str; 12] = [
    "白羊座",
    "金牛座",
    "双子座",
    "巨蟹座",
    "狮子座",
    "处女座",
    "天秤座",
    "天蝎座",
    "射手座",
    "摩羯座",
    "水瓶座",
    "双鱼座",
];
const WORN: [&str; 3] = ["已佩戴", "未佩戴", "库存"];
const OWNERSHIP: [&str; 3] = ["已拥有", "未拥有", "库存"];
const STARS: [&str; 5] = ["1 星", "2 星", "3 星", "4 星", "5 星"];

fn tile(data: &Snapshot, catalog: &Catalog, tab: usize, index: usize) -> Element<'static, Message> {
    if tab == 1 {
        let inventory = data.inventory.as_deref().unwrap();
        let piece = &inventory.items[index];
        return button(piece_card(piece, Some(inventory), catalog, false))
            .padding([7, 6])
            .width(Length::Fill)
            .height(TILE_HEIGHT[tab])
            .on_press(message(Command::Select(index)))
            .style(|_, status| epic::list_item_style(false, status))
            .into();
    }
    let record = description(data, catalog, tab, index);
    let mut badges = row![].spacing(8).align_y(Center);
    let accent = if tab == 0 {
        let hero = &catalog.heroes[&data.atlas[index]];
        let (element, label) = element_info(&hero.element);
        let (job, job_name) = role(hero);
        let symbols = [
            (
                local_facet_icon(&format!("element_{element}_icon"), 19),
                label,
            ),
            (Some(icon(job, 19)), job_name),
            (artwork(&format!("zodiac/{}", hero.zodiac), 19), hero.sign()),
        ];
        for (picture, caption) in symbols {
            if let Some(picture) = picture {
                badges = badges.push(
                    tooltip(picture, text(caption).size(12), tooltip::Position::Top)
                        .delay(epic::TIP_ICON)
                        .padding(4)
                        .style(epic::well_style),
                );
            }
        }
        match element {
            "aether" => epic::GOLD,
            "fire" => epic::RED,
            "water" => epic::BLUE,
            "earth" => epic::GREEN,
            "light" => AMBER,
            _ => iced::Color::from_rgb8(179, 149, 231),
        }
    } else {
        if !data.plans[index].complete() {
            let label = data.plans[index].missing_label();
            badges = badges.push(text(label).size(12).color(epic::MUTED));
        }
        for set in active_sets(data, &data.plans[index]) {
            badges = badges.push(icon(20 + set, 22));
        }
        epic::GOLD
    };
    let hero_stars = if tab == 0 {
        catalog
            .heroes
            .get(&data.atlas[index])
            .map_or(0, gear::battle::stars)
    } else {
        0
    };
    let portrait = record.image(78);
    let is_beta = tab == 0
        && catalog
            .heroes
            .get(&data.atlas[index])
            .is_some_and(|hero| hero.beta);
    let portrait = if is_beta {
        beta_portrait(portrait, false)
    } else if tab == 0 && index >= data.heroes.len()
        || tab == 3 && !data.heroes.contains(&data.plans[index].hero)
    {
        unowned_portrait(portrait, false)
    } else if tab == 0 {
        let all_stored = catalog
            .heroes
            .get(&data.atlas[index])
            .is_some_and(|hero| hero_all_stored(data.inventory.as_deref(), hero));
        if all_stored {
            storage_portrait(portrait, false)
        } else {
            portrait
        }
    } else if tab == 3 {
        let plan = &data.plans[index];
        let role = if plan.role == PlanRole::Copy {
            Some(("备选", epic::SURFACE_HI, epic::TEXT, epic::BLUE))
        } else if plan.complete()
            && data
                .inventory
                .as_deref()
                .is_some_and(|inventory| !plan.is_worn(inventory, catalog, &data.indices))
        {
            Some(("未穿戴", epic::SURFACE_HI, epic::TEXT, AMBER))
        } else {
            None
        };
        plan_portrait(
            portrait,
            instance_number(data, catalog, plan),
            role,
            plan_is_stored(data, catalog, plan),
        )
    } else {
        portrait
    };
    let name: Element<'static, Message> = if tab == 0 {
        column![
            text(record.name)
                .size(13)
                .font(title_font())
                .line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(16.)))
                .wrapping(iced::widget::text::Wrapping::None)
                .align_x(Center),
            stars(hero_stars, false),
        ]
        .spacing(3)
        .align_x(Center)
        .into()
    } else {
        text(record.name)
            .size(13)
            .font(title_font())
            .line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(16.)))
            .wrapping(iced::widget::text::Wrapping::None)
            .align_x(Center)
            .into()
    };
    let body = column![
        portrait,
        container(name)
            .center_x(Length::Fill)
            .center_y(36)
            .clip(true),
        badges.height(22)
    ]
    .align_x(Center)
    .spacing(6)
    .width(Length::Fill);
    button(body)
        .padding([10, 6])
        .width(Length::Fill)
        .height(TILE_HEIGHT[tab])
        .on_press(message(Command::Select(index)))
        .style(move |_, status| {
            let active = matches!(
                status,
                iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
            );
            iced::widget::button::Style {
                background: Some(epic::SURFACE.into()),
                text_color: epic::TEXT,
                border: iced::Border::default()
                    .rounded(7)
                    .width(if active { 2 } else { 1 })
                    .color(accent.scale_alpha(if active { 0.95 } else { 0.22 })),
                ..Default::default()
            }
        })
        .into()
}

fn ghost_plan_tile(
    data: &Snapshot,
    catalog: &Catalog,
    index: usize,
    alpha: f32,
) -> Element<'static, Message> {
    let plan = &data.plans[index];
    let record = description(data, catalog, 3, index);
    let mut badges = row![].spacing(8).align_y(Center);
    if !plan.complete() {
        badges = badges.push(
            text(plan.missing_label())
                .size(12)
                .color(epic::MUTED.scale_alpha(alpha)),
        );
    }
    for set in active_sets(data, plan) {
        badges = badges.push(icon(20 + set, 22).opacity(alpha));
    }
    let portrait = record.image_alpha(78, alpha);
    let portrait = if !data.heroes.contains(&plan.hero) {
        unowned_portrait(portrait, false)
    } else {
        let role = (plan.role == PlanRole::Copy).then_some((
            "备选",
            epic::SURFACE_HI.scale_alpha(alpha),
            epic::TEXT.scale_alpha(alpha),
            epic::BLUE.scale_alpha(alpha),
        ));
        plan_portrait_alpha(
            portrait,
            instance_number(data, catalog, plan),
            role,
            plan_is_stored(data, catalog, plan),
            alpha,
        )
    };
    let name = text(record.name)
        .size(13)
        .font(title_font())
        .line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(16.)))
        .wrapping(iced::widget::text::Wrapping::None)
        .align_x(Center)
        .color(epic::TEXT.scale_alpha(alpha));
    let body = column![
        portrait,
        container(name)
            .center_x(Length::Fill)
            .center_y(36)
            .clip(true),
        badges.height(22)
    ]
    .align_x(Center)
    .spacing(6)
    .width(Length::Fill);
    container(body)
        .padding([10, 6])
        .width(Length::Fill)
        .height(TILE_HEIGHT[3])
        .style(move |_| container::Style {
            background: Some(epic::SURFACE.scale_alpha(0.92 * alpha).into()),
            border: iced::Border::default()
                .rounded(7)
                .width(1)
                .color(epic::GOLD.scale_alpha(0.22 * alpha)),
            ..Default::default()
        })
        .into()
}

#[derive(Debug, Clone)]
pub enum Command {
    ImportPrefs,
    ChoosePrefsFile,
    PrefsReady(Result<Option<Arc<PrefPreview>>, String>),
    TogglePref(usize),
    SelectPrefRow(usize),
    TogglePrefField(usize, usize),
    SetPrefFilter(PrefFilter),
    SetPrefPolicy(PrefPolicy),
    ToggleAllPrefs,
    ResetPrefsSelection,
    ApplyPrefs,
    CancelPrefs,
    Browse,
    Preview(PathBuf),
    Manage,
    Refresh,
    UseCurrent,
    Move(String, bool),
    AskRemove(Option<String>),
    Remove(String),
    Switch(Entry),
    Confirm,
    Cancel,
    CollectRoster,
    InstallRoster,
    Ready(Result<Option<Loaded>, String>),
    Tab(usize),
    Filter(String),
    SortArtifacts,
    FacetMenu(usize),
    Facet(usize, String),
    Clear,
    Select(usize),
    Scroll(f32),
    EquipAt(usize),
    Install,
    SaveCopy,
    SwitchPrimary(usize),
    ReapplyPrimary(usize),
    TogglePlanBorrowLock(usize),
    AskDeletePlan(Option<usize>),
    DeletePlan(usize),
    Instance(String, String),
    ToggleReforgePreview(String),
}

#[derive(Clone, Debug)]
pub enum Loaded {
    Index(Vec<Entry>),
    Preview(Arc<Snapshot>),
    Saved {
        entries: Vec<Entry>,
        revision: Arc<vault::PlanRevision>,
        dir: PathBuf,
        confirmed: bool,
    },
    Active {
        entries: Vec<Entry>,
        data: Option<Arc<Snapshot>>,
        error: String,
        switch: bool,
    },
}

#[derive(Default)]
pub(super) struct State {
    pub(super) entries: Vec<Entry>,
    manager: Option<Page>,
    prefs_preview: Option<PrefPreview>,
    pub(super) initialized: bool,
    remove: Option<String>,
    pub(super) active: Option<Arc<Snapshot>>,
    pub(super) preview: Option<Arc<Snapshot>>,
    catalog_only: OnceCell<Snapshot>,
    pub(super) busy: bool,
    error: String,
    tab: usize,
    query: String,
    filters: [Selection; 5],
    open_facet: Option<usize>,
    offset: f32,
    matches: OnceCell<Vec<usize>>,
    artifact_groups: OnceCell<Vec<Vec<usize>>>,
    ascending: bool,
    search_text: OnceCell<Vec<OnceCell<String>>>,
    pub(super) selected: Option<usize>,
    confirm_delete_plan: Option<usize>,
    // 图鉴详情里选中的号机；换英雄或刷新数据时回到第一台。
    hero_instance: Option<String>,
    // 详情弹窗里临时切换重铸后预览的装备 ID（仅弹窗内预览，默认空，关闭或切换时清空）。
    reforge_preview: std::collections::HashSet<String>,
    motion: Vec<CardMotion>,
    // 与 matches 同步失效，连删时只保留最新网格的键，所有补位帧共享。
    motion_keys: OnceCell<Vec<CardKey>>,
}

impl State {
    pub(super) fn motion_deadline(&self) -> Option<Instant> {
        self.motion.iter().map(CardMotion::deadline).max()
    }

    pub(super) fn prune_motion(&mut self, now: Instant) {
        self.motion.retain(|motion| motion.deadline() > now);
        if self.motion.is_empty() {
            self.motion_keys.take();
        }
    }

    fn clear_motion(&mut self) {
        self.motion.clear();
        self.motion_keys.take();
    }

    fn plan_keys(&self, data: &Snapshot, tiles: &[usize]) -> &[CardKey] {
        self.motion_keys.get_or_init(|| card_keys(data, 3, tiles))
    }

    /// 每个可见卡片只在布局时查找移动路径，后续帧复用已排版的卡片。
    fn reflow(
        &self,
        item: Element<'static, Message>,
        key: CardKey,
        columns: usize,
        width: f32,
        stride: f32,
    ) -> Element<'_, Message> {
        let mut steps = Vec::new();
        for motion in &self.motion {
            let Some(&(old, new)) = motion.from.get(&key) else {
                continue;
            };
            if old == new {
                continue;
            }
            let offset = iced::Vector::new(
                ((old % columns) as f32 - (new % columns) as f32) * (width + GAP),
                ((old / columns) as f32 - (new / columns) as f32) * stride,
            );
            steps.push((motion, old, offset));
        }
        if steps.is_empty() {
            return item;
        }
        motion::animate(item, move |now| {
            use window::RedrawRequest::{NextFrame, Wait};
            let mut offset = iced::Vector::ZERO;
            let mut scale = 1.0_f32;
            let mut remaining = 0.0_f32;
            for &(motion, old, delta) in &steps {
                let eased = motion::ease_out(motion.card_progress(now, old));
                let rest = 1. - eased;
                remaining = remaining.max(rest);
                offset += delta * rest;
                if delta.y != 0. {
                    // 跨行沿弧线抬起，略缩小避让相邻卡片。
                    let lift = 4. * eased * rest;
                    offset.y -= 16. * lift;
                    scale = scale.min(1. - 0.065 * lift);
                }
            }
            motion::Frame {
                offset,
                scale,
                interactive: remaining < 0.08,
                redraw: if remaining > 0. { NextFrame } else { Wait },
                replacement: None,
            }
        })
    }

    fn display_data(&self, catalog: &Catalog) -> Option<&Snapshot> {
        self.preview
            .as_deref()
            .or(self.active.as_deref())
            .or_else(|| {
                (self.initialized && !self.busy).then(|| {
                    self.catalog_only
                        .get_or_init(|| Snapshot::catalog_only(catalog))
                })
            })
    }

    pub(super) fn refresh_catalog(&mut self, catalog: &Catalog) {
        self.catalog_only.take();
        for data in [&mut self.active, &mut self.preview].into_iter().flatten() {
            Arc::make_mut(data).refresh_atlas(catalog);
        }
        self.invalidate_matches();
    }

    pub(in crate::ui::main_window) fn has_prefs_preview(&self) -> bool {
        self.prefs_preview.is_some()
    }

    pub(super) fn reset_view(&mut self) -> Task<Message> {
        self.prefs_preview = None;
        self.invalidate_matches();
        self.query.clear();
        self.filters = Default::default();
        self.open_facet = None;
        self.selected = None;
        self.hero_instance = None;
        self.reforge_preview.clear();
        self.reset_grid()
    }

    pub(super) fn invalidate_matches(&mut self) {
        self.matches.take();
        self.motion_keys.take();
        self.artifact_groups.take();
        self.search_text.take();
    }

    pub(super) fn reset_transient(&mut self) {
        self.prefs_preview = None;
        self.invalidate_matches();
        self.clear_motion();
        self.error.clear();
        self.open_facet = None;
        self.selected = None;
        self.confirm_delete_plan = None;
        self.remove = None;
        self.hero_instance = None;
        self.reforge_preview.clear();
    }

    fn reset_grid(&mut self) -> Task<Message> {
        // 同一页的筛选和连续输入仅更新下标，复用搜索文本。
        self.matches.take();
        self.artifact_groups.take();
        self.offset = 0.;
        self.clear_motion();
        iced::widget::operation::snap_to(
            "vault-list",
            iced::widget::operation::RelativeOffset::START,
        )
    }

    fn matching_indices(&self, data: &Snapshot, catalog: &Catalog, count: usize) -> &[usize] {
        self.matches.get_or_init(|| {
            let query = self.query.trim().to_lowercase();
            let search = (!query.is_empty()).then(|| {
                self.search_text
                    .get_or_init(|| vec![OnceCell::new(); count])
            });
            let mut indices: Vec<usize> = (0..count)
                .filter(|&index| self.accepts(data, catalog, index))
                .filter(|&index| {
                    search.is_none_or(|texts| {
                        texts[index]
                            .get_or_init(|| search_text(data, catalog, self.tab, index))
                            .contains(&query)
                    })
                })
                .collect();
            match self.tab {
                0 => indices.sort_by_key(|&index| {
                    (
                        index >= data.heroes.len(),
                        catalog.hero_sort_key(&data.atlas[index]),
                    )
                }),
                3 => indices.sort_by_key(|&index| {
                    let plan = &data.plans[index];
                    (
                        catalog.hero_sort_key(&plan.hero),
                        plan.instance.as_deref().unwrap_or(""),
                        u8::from(matches!(plan.role, PlanRole::Copy)),
                        index,
                    )
                }),
                _ => {}
            }
            indices
        })
    }
}

fn message(command: Command) -> Message {
    action(Event::Library(command))
}

fn load(
    dir: &std::path::Path,
    command: Command,
    catalog: Option<Arc<Catalog>>,
    previous: Option<Arc<Snapshot>>,
    plan: Option<(Arc<Inventory>, Vec<Plan>)>,
    external: Option<PathBuf>,
) -> Result<Option<Loaded>, String> {
    let catalog = || catalog.as_deref().ok_or("英雄资料尚未就绪");
    let removed = matches!(command, Command::Remove(_));
    let entries = match command {
        Command::Browse | Command::Preview(_) => {
            let path = match command {
                Command::Preview(path) => path,
                _ => match gear::browse(true) {
                    Some(path) => path,
                    None => return Ok(None),
                },
            };
            let target = if path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("pcap") || ext.eq_ignore_ascii_case("pcapng")
            }) {
                gear::capture::finish_capture(&path, "pcap-file")?.path
            } else {
                Source::selected(path.clone())?;
                path
            };
            let data =
                Snapshot::read_without_local(&target, &vault::loadouts_folder(), catalog()?)?;
            return Ok(Some(Loaded::Preview(Arc::new(data))));
        }
        Command::Confirm => {
            let data = previous.ok_or("没有待入库数据")?;
            let (entries, revision) = (*data).clone().confirm_latest(dir, catalog()?)?;
            return Ok(Some(Loaded::Saved {
                entries,
                revision: Arc::new(revision),
                dir: dir.to_owned(),
                confirmed: true,
            }));
        }
        Command::Move(key, up) => {
            return vault::move_source(dir, &key, up)
                .map(Loaded::Index)
                .map(Some);
        }
        Command::Switch(entry) => {
            let entries = vault::entries(dir)?;
            if !entries.contains(&entry) {
                return Err("数据源已移除".into());
            }
            let data = Snapshot::open(dir, entry.clone(), catalog()?)?;
            vault::remember_source(dir, &entry)?;
            return Ok(Some(Loaded::Active {
                entries,
                data: Some(Arc::new(data)),
                error: String::new(),
                switch: true,
            }));
        }
        Command::Remove(key) => {
            let entries = vault::remove_source(dir, &key)?;
            if previous.is_some_and(|data| entries.contains(&data.entry)) || external.is_some() {
                return Ok(Some(Loaded::Index(entries)));
            }
            entries
        }
        Command::CollectRoster => {
            let (inventory, additions) = plan
                .filter(|(_, plans)| !plans.is_empty())
                .ok_or("没有可收藏的配装")?;
            let entries = vault::entries(dir)?;
            let key = inventory.key();
            let Some(entry) = entries.iter().find(|entry| entry.key == key).cloned() else {
                let mut data = Snapshot::read_without_local(
                    &inventory.path,
                    &vault::loadouts_folder(),
                    catalog()?,
                )?;
                if data.entry.key != key {
                    return Err("外部文件已变化，请重新导入并生成配装".into());
                }
                data.plans.extend(additions);
                return Ok(Some(Loaded::Preview(Arc::new(data))));
            };
            let mut data = Snapshot::open(dir, entry.clone(), catalog()?)?;
            let revision = data.collect_plans(dir, &additions)?;
            vault::clear_plan_undo(dir, key);
            if previous.is_some_and(|data| data.entry == entry) {
                return Ok(Some(Loaded::Saved {
                    entries,
                    revision: Arc::new(revision),
                    dir: dir.to_owned(),
                    confirmed: false,
                }));
            }
            data.activate_revision(dir, catalog()?, revision);
            vault::remember_source(dir, &entry)?;
            return Ok(Some(Loaded::Active {
                entries,
                data: Some(Arc::new(data)),
                error: String::new(),
                switch: false,
            }));
        }
        Command::Refresh => {
            // 外部文件是当前数据源时，图鉴/装备库/神器库跟随该文件，而不是停留在旧的库内快照。
            if let Some(path) = external {
                let data = Snapshot::read(&path, catalog()?)?;
                return Ok(Some(Loaded::Active {
                    entries: vault::entries(dir)?,
                    data: Some(Arc::new(data)),
                    error: String::new(),
                    switch: false,
                }));
            }
            vault::entries(dir)?
        }
        _ => return Ok(None),
    };
    let mut errors = Vec::new();
    let mut data = None;
    let last = vault::last_source(dir, &entries);
    let fallback = entries
        .iter()
        .filter(|entry| removed && Some(*entry) != last.as_ref());
    for entry in last.iter().chain(fallback) {
        match Snapshot::open(dir, entry.clone(), catalog()?) {
            Ok(snapshot) => {
                if Some(entry) != last.as_ref()
                    && let Err(reason) = vault::remember_source(dir, entry)
                {
                    errors.push(reason);
                }
                data = Some(Arc::new(snapshot));
                break;
            }
            Err(reason) => errors.push(format!("{} · {reason}，请切换或重新导入", entry.name)),
        }
    }
    Ok(Some(Loaded::Active {
        entries,
        data,
        error: errors.join("，"),
        switch: false,
    }))
}

impl Fitting {
    pub(super) fn owned_ids(&self) -> &[String] {
        if self.using_library_source()
            || self
                .library
                .active
                .as_ref()
                .zip(self.inventory.as_ref())
                .is_some_and(|(snapshot, data)| snapshot.entry.key == data.key())
        {
            return self
                .library
                .active
                .as_ref()
                .map_or(&[], |data| data.heroes.as_slice());
        }
        let (Some(catalog), Some(inventory)) = (&self.catalog, &self.inventory) else {
            return &[];
        };
        self.external_heroes
            .get_or_init(|| gear::roster::imported(catalog, inventory))
    }

    pub(super) fn sync_library_inventory(&mut self) {
        if self.using_library_source()
            && let Some(data) = &mut self.library.active
        {
            let data = Arc::make_mut(data);
            data.inventory.clone_from(&self.inventory);
            if let Some(catalog) = &self.catalog {
                data.align_worn_roles(catalog);
            }
            self.library.invalidate_matches();
        }
    }

    pub(super) fn library_name(&self) -> Option<&str> {
        self.library
            .active
            .as_ref()
            .filter(|_| self.using_library_source())
            .map(|data| data.entry.name.as_str())
    }

    pub(super) fn using_library_source(&self) -> bool {
        self.source.as_ref().is_some_and(|source| source.library)
    }

    fn bind_library_source(&mut self) {
        let active = self.library.active.as_ref();
        let inventory = active.and_then(|data| data.inventory.clone());
        if self.using_library_source()
            && self
                .inventory
                .as_ref()
                .zip(inventory.as_ref())
                .is_some_and(|(old, current)| Arc::ptr_eq(old, current))
        {
            return;
        }
        self.request += 1;
        self.polling = false;
        self.opening = false;
        self.stamp = None;
        self.source_error.clear();
        self.changes.clear();
        self.picker.invalidate();
        if !self
            .inventory
            .as_ref()
            .zip(inventory.as_ref())
            .is_some_and(|(old, current)| old.same_loadout(current))
        {
            self.batch = Default::default();
        }
        self.inventory = inventory;
        self.external_heroes.take();
        self.source = Some(Source::library());
        self.shared = false;
        self.status = match active {
            Some(data) => format!("资源库 · {}", data.entry.name),
            None => "未选择数据源".into(),
        };
        self.migrate_active_scope();
    }

    fn use_library_source(&mut self) {
        let previous_scope = self.pref_scope();
        let unchanged = self
            .inventory
            .as_ref()
            .zip(
                self.library
                    .active
                    .as_ref()
                    .and_then(|data| data.inventory.as_ref()),
            )
            .is_some_and(|(old, current)| Arc::ptr_eq(old, current) || old.same_loadout(current));
        self.bind_library_source();
        if unchanged {
            if previous_scope != self.pref_scope() {
                self.load_pref_for_current();
            }
            return;
        }
        self.hero.clear();
        self.instance = None;
        self.focus_imported_hero();
        self.reset_confirm = false;
        self.load_pref_for_current();
        self.invalidate();
    }

    pub(super) fn managing_sources(&self) -> bool {
        self.library.manager.is_some() && self.library.preview.is_none()
    }

    pub(in crate::ui::main_window) fn can_dismiss_prefs_preview(&self) -> bool {
        self.library.has_prefs_preview() && !self.library.busy
    }

    pub(in crate::ui::main_window) fn cancel_prefs_preview(&mut self) {
        self.library.prefs_preview = None;
    }

    pub(in crate::ui::main_window) fn close_source_manager(&mut self) {
        self.library.manager = None;
        self.library.prefs_preview = None;
    }

    pub(super) fn sync_mcp_inventory(&mut self) {
        let sharing = match &self.inventory {
            Some(inventory) => gear::mcp::switch_inventory(inventory),
            None => gear::mcp::stop_sharing().map(|_| false),
        };
        match sharing {
            Ok(enabled) => self.shared = enabled,
            Err(error) => self.source_error = error,
        }
    }
}

impl ShopBotApp {
    pub(in crate::ui::main_window) fn close_library_facets(&mut self) {
        self.fitting.library.open_facet = None;
        self.fitting.library.confirm_delete_plan = None;
        self.fitting.library.reforge_preview.clear();
        if !self.fitting.library.busy {
            self.fitting.library.remove = None;
        }
    }

    pub(in crate::ui::main_window) fn open_library(&mut self) -> Task<Message> {
        if self.fitting.catalog.is_none() || self.fitting.library.busy {
            return Task::none();
        }
        if self.fitting.library.initialized
            || self.fitting.library.active.is_some()
            || self.fitting.library.preview.is_some()
        {
            return iced::widget::operation::scroll_to(
                "vault-list",
                iced::widget::operation::AbsoluteOffset {
                    x: 0.,
                    y: self.fitting.library.offset,
                },
            );
        }
        self.library_event(Command::Refresh)
    }

    pub(super) fn library_event(&mut self, command: Command) -> Task<Message> {
        if matches!(command, Command::InstallRoster | Command::CollectRoster)
            && self.fitting.batch.active
            && (self.fitting.batch.needs_solve() || self.fitting.running || self.fitting.opening)
        {
            self.fitting
                .notify(Notice::Warning, "请等待最新批量配装生成后再应用");
            return Task::none();
        }
        if matches!(
            command,
            Command::Install
                | Command::SaveCopy
                | Command::SwitchPrimary(_)
                | Command::ReapplyPrimary(_)
                | Command::TogglePlanBorrowLock(_)
                | Command::InstallRoster
                | Command::AskDeletePlan(_)
                | Command::DeletePlan(_)
        ) {
            return self.saved_plan_action(command, vault::folder());
        }
        let state = &mut self.fitting;
        let using_library = state.using_library_source();
        if state.importing_capture()
            && matches!(
                command,
                Command::UseCurrent
                    | Command::Switch(_)
                    | Command::Confirm
                    | Command::EquipAt(_)
                    | Command::Remove(_)
            )
        {
            state.notify(Notice::Warning, "正在处理当前数据，请稍后再切换");
            return Task::none();
        }
        let library = &mut state.library;
        let mut plan = None;
        if (library.busy || state.opening && !matches!(command, Command::Refresh))
            && !matches!(
                command,
                Command::Ready(_) | Command::PrefsReady(_) | Command::Scroll(_)
            )
        {
            return Task::none();
        }
        match command {
            Command::Tab(tab) if tab >= TABS.len() => return Task::none(),
            Command::FacetMenu(slot) | Command::Facet(slot, _)
                if slot >= facet_groups(library.tab).len() =>
            {
                return Task::none();
            }
            Command::ImportPrefs | Command::ChoosePrefsFile => {
                let automatic = matches!(command, Command::ImportPrefs);
                if state.library.manager.is_none()
                    || state.library.preview.is_some()
                    || (automatic && state.library.prefs_preview.is_some())
                {
                    return Task::none();
                }
                if state.running
                    || state.opening
                    || state.importing_capture()
                    || state.cloud_stage != cloud::Stage::Idle
                {
                    state.notify(Notice::Warning, "请等待当前操作完成后再导入偏好");
                    return Task::none();
                }
                let Some(inventory) = state.inventory.clone() else {
                    state.notify(Notice::Warning, "请先选择目标装备档案");
                    return Task::none();
                };
                let Some(catalog) = state.catalog.clone() else {
                    state.notify(Notice::Warning, "英雄库正在加载，请稍后再试");
                    return Task::none();
                };
                if let Some(e) = state.prefs.load_error.clone() {
                    state.notify(Notice::Failure, e);
                    return Task::none();
                }
                state.library.busy = true;
                state.library.error.clear();
                let scope = state.pref_scope();
                let base = state.prefs.snapshot();
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let read = |path: PathBuf| {
                                PrefPreview::read(
                                    &path,
                                    &catalog,
                                    &inventory,
                                    scope.clone(),
                                    base.clone(),
                                )
                                .map(Arc::new)
                            };
                            if automatic {
                                if let Some(path) = gear::sync::fribbels_autosave() {
                                    match read(path) {
                                        Ok(preview) => Ok(Some(preview)),
                                        Err(local_error) => match gear::browse_json() {
                                            Some(path) => read(path).map(Some),
                                            None => Err(format!("{local_error}，未选择其他文件")),
                                        },
                                    }
                                } else {
                                    gear::browse_json().map(read).transpose()
                                }
                            } else {
                                gear::browse_json().map(read).transpose()
                            }
                        })
                        .await
                        .unwrap_or_else(|_| Err("读取偏好任务异常，请重试".into()))
                    },
                    |result| message(Command::PrefsReady(result)),
                );
            }
            Command::PrefsReady(result) => {
                library.busy = false;
                if library.manager.is_some() && library.preview.is_none() {
                    match result {
                        Ok(Some(preview)) => {
                            let scope = state.pref_scope();
                            let matches_current = state
                                .inventory
                                .as_deref()
                                .is_some_and(|inv| inv.key() == preview.inventory_key)
                                && preview.scope == scope;
                            if matches_current {
                                state.library.prefs_preview = Some(Arc::unwrap_or_clone(preview));
                            } else {
                                state.notify(Notice::Warning, "当前装备档案已变化，请重新导入偏好");
                            }
                        }
                        Ok(None) => {}
                        Err(error) => state.notify(Notice::Failure, error),
                    }
                }
                return Task::none();
            }
            Command::TogglePref(i) => {
                if let Some(preview) = library.prefs_preview.as_mut()
                    && let Some(row) = preview.rows.get_mut(i)
                    && row.has_actionable()
                {
                    row.selected = !row.selected;
                    preview.active = i;
                }
                return Task::none();
            }
            Command::SelectPrefRow(i) => {
                if let Some(preview) = library.prefs_preview.as_mut()
                    && i < preview.rows.len()
                {
                    preview.active = i;
                }
                return Task::none();
            }
            Command::TogglePrefField(row_idx, field_idx) => {
                if let Some(preview) = library.prefs_preview.as_mut() {
                    if let Err(err) = preview.toggle_field(row_idx, field_idx) {
                        state.notify(Notice::Warning, err);
                    } else {
                        preview.active = row_idx;
                    }
                }
                return Task::none();
            }
            Command::SetPrefFilter(filter) => {
                if let Some(preview) = library.prefs_preview.as_mut() {
                    preview.filter = filter;
                    preview.ensure_active_visible();
                }
                return Task::none();
            }
            Command::SetPrefPolicy(policy) => {
                if let Some(preview) = library.prefs_preview.as_mut() {
                    preview.set_policy(policy);
                }
                return Task::none();
            }
            Command::ToggleAllPrefs => {
                if let Some(preview) = library.prefs_preview.as_mut() {
                    preview.toggle_all_visible();
                }
                return Task::none();
            }
            Command::ResetPrefsSelection => {
                if let Some(preview) = library.prefs_preview.as_mut() {
                    preview.reset_selection();
                }
                return Task::none();
            }
            Command::CancelPrefs => {
                library.prefs_preview = None;
                return Task::none();
            }
            Command::ApplyPrefs => {
                if library.manager.is_none()
                    || state.running
                    || state.opening
                    || state.importing_capture()
                    || state.cloud_stage != cloud::Stage::Idle
                {
                    state.notify(Notice::Warning, "请等待当前操作完成后再补录");
                    return Task::none();
                }
                let (Some(preview), Some(inv)) = (&state.library.prefs_preview, &state.inventory)
                else {
                    return Task::none();
                };
                let scope = state.pref_scope();
                let (heroes, fields) = preview.counts();
                let refresh = state.current().is_some_and(|h| {
                    preview.affects(&state.pref_key(&h.id, h.instance.as_deref()))
                });
                let batch_changed = state
                    .batch
                    .order
                    .iter()
                    .any(|id| preview.affects(&state.pref_key(id, None)));
                match preview.apply(&mut state.prefs, &scope, inv.key()) {
                    Err(e) => state.notify(Notice::Failure, e),
                    Ok(false) => state.notify(Notice::Warning, "没有待补录的偏好"),
                    Ok(true) => {
                        state.library.prefs_preview = None;
                        state.batch.undo_stack.clear();
                        if refresh {
                            state.load_pref_for_current();
                            state.invalidate();
                        }
                        if batch_changed {
                            state.batch.dirty = true;
                        }
                        state.notify(
                            Notice::Success,
                            format!("已补录 {heroes} 位英雄的 {fields} 项配装偏好"),
                        );
                    }
                }
                return Task::none();
            }
            Command::Manage => {
                library.prefs_preview = None;
                library.remove = None;
                library.open_facet = None;
                if let Some(page) = library.manager.take() {
                    self.page = page;
                    return Task::none();
                }
                library.manager = Some(self.page);
                self.page = Page::Library;
                return Task::batch([self.gear_event(Event::Load), self.open_library()]);
            }
            Command::UseCurrent => {
                if library.preview.is_some()
                    || library
                        .active
                        .as_ref()
                        .is_none_or(|data| data.inventory.is_none())
                {
                    return Task::none();
                }
                library.manager = None;
                self.panel = None;
                if library.active.as_ref().is_some_and(|snapshot| {
                    snapshot.is_stored()
                        && (!using_library
                            || state.inventory.as_ref().is_none_or(|current| {
                                current.key() != snapshot.entry.key
                                    || snapshot
                                        .inventory
                                        .as_ref()
                                        .is_some_and(|data| current.path != data.path)
                            }))
                }) {
                    state.use_library_source();
                }
                self.page = Page::Gear;
                return Task::none();
            }
            Command::AskRemove(key) => {
                library.remove = key.filter(|key| {
                    library.manager.is_some()
                        && library.entries.iter().any(|entry| entry.key == *key)
                });
                return Task::none();
            }
            Command::Remove(ref key)
                if library.remove.as_ref() != Some(key) || library.manager.is_none() =>
            {
                return Task::none();
            }
            Command::Move(..) | Command::Switch(_)
                if library.manager.is_none() || library.preview.is_some() =>
            {
                return Task::none();
            }
            Command::Confirm if library.preview.is_none() => return Task::none(),
            Command::Preview(_) | Command::Browse if library.prefs_preview.is_some() => {
                state.notify(Notice::Warning, "请先完成或取消当前偏好导入");
                return Task::none();
            }
            Command::Preview(_) | Command::Browse if library.preview.is_some() => {
                state.notify(Notice::Warning, "请先确认或取消当前导入预览");
                return Task::none();
            }
            Command::Scroll(offset) => {
                library.offset = offset;
                return Task::none();
            }
            Command::Instance(id, instance) => {
                let index = library.selected;
                let valid = library.tab == 0
                    && index.is_some_and(|index| {
                        state.catalog.as_deref().is_some_and(|catalog| {
                            let Some(data) = library.display_data(catalog) else {
                                return false;
                            };
                            let Some(hero) = catalog.heroes.get(&id) else {
                                return false;
                            };
                            data.atlas.get(index).is_some_and(|code| code == &id)
                                && data.inventory.as_deref().is_some_and(|inventory| {
                                    Worn::instances(&inventory.worn, hero).any(|record| {
                                        record.instance.as_deref() == Some(instance.as_str())
                                    })
                                })
                        })
                    });
                if valid {
                    library.hero_instance = Some(instance);
                }
                return Task::none();
            }
            Command::Ready(result) => {
                library.busy = false;
                let removing = library.remove.take().is_some();
                let mut close_manager = false;
                let mut switch = false;
                match result {
                    Ok(Some(Loaded::Index(entries))) => {
                        library.entries = entries;
                        return Task::none();
                    }
                    Ok(Some(Loaded::Preview(mut data))) => {
                        if let Some(catalog) = &state.catalog
                            && data.atlas.len() != catalog.heroes.len()
                        {
                            Arc::make_mut(&mut data).refresh_atlas(catalog);
                        }
                        library.preview = Some(data);
                        if self.page != Page::Library {
                            self.panel = None;
                            self.page = Page::Library;
                            push_notice(
                                &mut state.notices,
                                &mut state.notice_seq,
                                Notice::Warning,
                                "已打开文件预览，请确认入库或取消",
                            );
                        }
                    }
                    Ok(Some(Loaded::Saved {
                        entries,
                        revision,
                        dir,
                        confirmed,
                    })) => {
                        library.entries = entries;
                        push_notice(
                            &mut state.notices,
                            &mut state.notice_seq,
                            Notice::Success,
                            if confirmed {
                                "已确认入库"
                            } else {
                                "配装库已更新"
                            },
                        );
                        if confirmed && let Some(data) = library.preview.take() {
                            close_manager = true;
                            if using_library
                                && let Some(previous) = &mut library.active
                                && previous.entry.key == data.entry.key
                                && previous
                                    .inventory
                                    .as_ref()
                                    .zip(data.inventory.as_ref())
                                    .is_some_and(|(old, current)| old.same_loadout(current))
                            {
                                Arc::make_mut(previous).entry = data.entry.clone();
                            } else {
                                library.active = Some(data);
                                switch = true;
                            }
                        }
                        if let (Some(data), Some(catalog)) = (&mut library.active, &state.catalog) {
                            Arc::make_mut(data).activate_revision(
                                &dir,
                                catalog,
                                Arc::unwrap_or_clone(revision),
                            );
                        }
                    }
                    Ok(Some(Loaded::Active {
                        entries,
                        mut data,
                        error,
                        switch: selected,
                    })) => {
                        if let (Some(snapshot), Some(catalog)) = (&mut data, &state.catalog)
                            && snapshot.atlas.len() != catalog.heroes.len()
                        {
                            Arc::make_mut(snapshot).refresh_atlas(catalog);
                        }
                        switch = selected
                            || using_library
                                && !state.opening
                                && (removing || !library.initialized);
                        close_manager = selected;
                        if !error.is_empty() {
                            push_notice(
                                &mut state.notices,
                                &mut state.notice_seq,
                                Notice::Failure,
                                error.clone(),
                            );
                        }
                        library.error = error;
                        library.entries = entries;
                        library.active = data;
                    }
                    Ok(None) => return Task::none(),
                    Err(error) => {
                        if !error.is_empty() {
                            push_notice(
                                &mut state.notices,
                                &mut state.notice_seq,
                                Notice::Failure,
                                error.clone(),
                            );
                        }
                        library.error = error;
                        return Task::none();
                    }
                }
                library.initialized |= library.preview.is_none();
                let reset = library.reset_view();
                if self.panel == Some(Panel::Vault) {
                    self.panel = None;
                }
                if close_manager
                    && library.manager.take() == Some(Page::Gear)
                    && self.page == Page::Library
                    && library
                        .active
                        .as_ref()
                        .is_some_and(|data| data.inventory.is_some())
                {
                    self.page = Page::Gear;
                }
                if switch {
                    state.use_library_source();
                    if state.library.active.is_none() && !state.library.error.is_empty() {
                        state.source_error.clone_from(&state.library.error);
                    }
                }
                return reset;
            }
            Command::Cancel => {
                if library
                    .preview
                    .take()
                    .is_some_and(|data| !data.pending_plans().is_empty())
                {
                    self.page = Page::Gear;
                }
                library.error.clear();
                let reset = library.reset_view();
                return if library.initialized {
                    reset
                } else {
                    Task::batch([reset, self.open_library()])
                };
            }
            Command::FacetMenu(slot) => {
                library.open_facet = if library.open_facet == Some(slot) {
                    None
                } else {
                    Some(slot)
                };
                return Task::none();
            }
            Command::ToggleReforgePreview(id) => {
                if !library.reforge_preview.remove(&id) {
                    library.reforge_preview.insert(id);
                }
                return Task::none();
            }
            Command::Tab(_)
            | Command::SortArtifacts
            | Command::Filter(_)
            | Command::Select(_)
            | Command::Facet(..)
            | Command::Clear => {
                library.selected = None;
                library.confirm_delete_plan = None;
                library.hero_instance = None;
                library.reforge_preview.clear();
                library.open_facet = None;
                match command {
                    Command::Tab(tab) => {
                        library.search_text.take();
                        library.tab = tab;
                        library.filters = Default::default();
                        library.query.clear();
                    }
                    Command::Facet(slot, value) => {
                        toggle_choice(&mut library.filters[slot], value);
                        library.open_facet = Some(slot);
                    }
                    Command::SortArtifacts => library.ascending = !library.ascending,
                    Command::Clear => {
                        library.ascending = false;
                        library.filters = Default::default();
                        library.query.clear();
                    }
                    Command::Filter(query) => library.query = query,
                    Command::Select(index) => {
                        if !state
                            .catalog
                            .as_deref()
                            .and_then(|db| library.display_data(db))
                            .is_some_and(|data| index < data.counts()[library.tab])
                        {
                            return Task::none();
                        }
                        library.selected = Some(index);
                        self.panel = Some(Panel::Vault);
                        return Task::none();
                    }
                    _ => unreachable!(),
                }
                return library.reset_grid();
            }
            Command::CollectRoster => {
                if state.running || state.opening {
                    return Task::none();
                }
                if library.preview.is_some() {
                    self.panel = None;
                    self.page = Page::Library;
                    state.notify(Notice::Warning, "请先点击右上角「确认入库」保存当前文件");
                    return Task::none();
                }
                let Some(inventory) = &state.inventory else {
                    return Task::none();
                };
                let (Some(catalog), Some(report)) = (&state.catalog, &state.roster) else {
                    return Task::none();
                };
                let additions = inventory.roster_plans(catalog, report);
                self.panel = None;
                match additions {
                    Ok(plans) => plan = Some((inventory.clone(), plans)),
                    Err(error) => {
                        state.notify(Notice::Failure, error);
                        return Task::none();
                    }
                }
                self.page = Page::Library;
                state.library.tab = 3;
                state.library.offset = 0.;
                state.library.invalidate_matches();
            }
            Command::EquipAt(selected) => {
                if library.preview.is_some() || state.running || state.opening {
                    return Task::none();
                }
                let Some(data) = &library.active else {
                    return Task::none();
                };
                let Some(inventory) = data.inventory.clone() else {
                    return Task::none();
                };
                let Some(catalog) = &state.catalog else {
                    return Task::none();
                };
                let Some(hero) = (match library.tab {
                    0 => data.atlas.get(selected),
                    3 => data.plans.get(selected).map(|plan| &plan.hero),
                    _ => None,
                })
                .filter(|hero| catalog.heroes.contains_key(*hero))
                .cloned() else {
                    return Task::none();
                };
                let selected_plan = (library.tab == 3)
                    .then(|| data.plans.get(selected))
                    .flatten();
                let instance = selected_plan
                    .and_then(|plan| plan.instance.clone())
                    .or_else(|| {
                        (library.tab == 0)
                            .then(|| library.hero_instance.clone())
                            .flatten()
                    });
                let goal = selected_plan.and_then(|plan| {
                    let mut unit = catalog.heroes.get(&plan.hero)?.clone();
                    unit.instance.clone_from(&instance);
                    Some(plan.saved_goal(&unit, &inventory))
                });
                let restore = selected_plan.is_some_and(Plan::complete);
                if state.inventory.as_ref().is_none_or(|current| {
                    current.path != inventory.path || !current.same_loadout(&inventory)
                }) {
                    state.bind_library_source();
                }
                state.exit_batch_for_single_hero();
                state.reset_conditions();
                let requested_instance = instance.clone();
                state.hero = hero;
                state.sync_instance(instance.as_deref());
                let instance_missing = requested_instance.is_some()
                    && state.current().is_some_and(|hero| {
                        hero.instance.is_some() && hero.instance != requested_instance
                    });
                if let Some(goal) = goal {
                    state.load_goal(goal);
                } else {
                    state.load_pref_for_current();
                }
                state.invalidate();
                if restore {
                    let goal = state.goal();
                    let build = state.current().and_then(|hero| {
                        let data = state.library.active.as_deref()?;
                        let plan = data.plans.get(selected)?;
                        inventory.restore_build(hero, &goal, &plan.pieces, &data.indices)
                    });
                    if let Some(build) = build {
                        state.applied = Some(goal);
                        state.plans = Arc::new(vec![build]);
                        if instance_missing {
                            state.notify(
                                Notice::Warning,
                                "原英雄实例已不存在，已按第一台号机恢复该方案",
                            );
                        } else {
                            state.notify(Notice::Success, "已恢复该方案的六件装备");
                        }
                    } else {
                        state.notify(Notice::Failure, "找不到该方案的装备，请切回保存时的档案");
                    }
                } else if instance_missing {
                    state.notify(Notice::Warning, "原英雄实例已不存在，已切换到第一台号机");
                }
                self.panel = None;
                self.page = Page::Gear;
                return Task::none();
            }
            _ => {}
        }
        let catalog = state.catalog.clone();
        let source = state.source.clone().unwrap_or_else(Source::restore);
        let external = (!source.library
            && matches!(command, Command::Refresh | Command::Remove(_)))
        .then(|| {
            state
                .inventory
                .as_ref()
                .map(|data| data.path.clone())
                .or(source.file)
        })
        .flatten();
        let library = &mut state.library;
        library.busy = true;
        library.error.clear();
        if !matches!(command, Command::Remove(_)) {
            library.remove = None;
        }
        let previous = match command {
            Command::Confirm => library.preview.clone(),
            Command::CollectRoster | Command::Remove(_) => library.active.clone(),
            _ => None,
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    load(&vault::folder(), command, catalog, previous, plan, external)
                })
                .await
                .unwrap_or_else(|_| Err("数据源任务异常，请重试".into()))
            },
            |result| message(Command::Ready(result)),
        )
    }

    pub(in crate::ui::main_window) fn library_tools(&self) -> Element<'_, Message> {
        let state = &self.fitting.library;
        if state.busy {
            return text("正在读取…").size(13).color(epic::MUTED).into();
        }
        if let Some(data) = &state.preview {
            let confirm = if !data.pending_plans().is_empty() {
                "确认入库并保存"
            } else if state
                .entries
                .iter()
                .any(|entry| entry.key == data.entry.key)
            {
                "确认使用"
            } else {
                "确认入库"
            };
            return row![
                action_button("取消", message(Command::Cancel), ButtonKind::Danger),
                action_button(confirm, message(Command::Confirm), ButtonKind::Primary)
            ]
            .spacing(10)
            .into();
        }
        if state.prefs_preview.is_some() {
            return action_button(
                "返回数据源管理",
                message(Command::CancelPrefs),
                ButtonKind::Secondary,
            )
            .into();
        }
        action_button(
            match state.manager {
                Some(Page::Gear) => "返回智能配装",
                Some(_) => "返回资源库",
                None => "数据源管理",
            },
            message(Command::Manage),
            ButtonKind::Secondary,
        )
        .into()
    }

    pub(in crate::ui::main_window) fn library_page(&self) -> Element<'_, Message> {
        let manager = self.fitting.managing_sources();
        let content = if manager {
            self.source_manager()
        } else {
            self.library_list()
        };
        motion::slide(usize::from(manager), content)
    }

    fn library_list(&self) -> Element<'_, Message> {
        let state = &self.fitting.library;
        let data = self
            .fitting
            .catalog
            .as_deref()
            .and_then(|catalog| state.display_data(catalog));
        let counts = data.map_or([0; 4], Snapshot::counts);
        let tabs = TABS
            .iter()
            .enumerate()
            .fold(row![].spacing(6), |tabs, (index, label)| {
                let selected = state.tab == index;
                tabs.push(
                    button(
                        row![
                            text(*label).size(15).font(title_font()),
                            Space::new().width(Length::Fill),
                            text(match index {
                                0 =>
                                    format!("{}/{}", data.map_or(0, |d| d.heroes.len()), counts[0]),
                                _ => counts[index].to_string(),
                            })
                            .size(18)
                            .font(title_font())
                            .color(if selected {
                                epic::GOLD
                            } else {
                                epic::MUTED
                            })
                        ]
                        .align_y(Center),
                    )
                    .padding([12, 16])
                    .width(Length::Fill)
                    .on_press(message(Command::Tab(index)))
                    .style(move |_, status| epic::list_item_style(selected, status)),
                )
            });
        let page = column![motion::tabs(state.tab, tabs), separator()].spacing(12);
        let (Some(data), Some(catalog)) = (data, &self.fitting.catalog) else {
            let label = if state.busy || self.fitting.loading {
                "读取中…"
            } else {
                "暂无数据源"
            };
            return page
                .push(
                    container(
                        column![
                            text(label).size(18).font(title_font()),
                            text("拖入文件或点击右上角「数据源管理」导入")
                                .size(13)
                                .color(epic::MUTED)
                        ]
                        .spacing(10)
                        .align_x(Center),
                    )
                    .center(Length::Fill),
                )
                .height(Length::Fill)
                .into();
        };
        let file: Element<'_, Message> = if state.preview.is_some() {
            let label = if !data.pending_plans().is_empty() {
                format!("待保存 {} 套配装", data.pending_plans().len())
            } else if state
                .entries
                .iter()
                .any(|entry| entry.key == data.entry.key)
            {
                "已入库".to_owned()
            } else {
                "待确认".to_owned()
            };
            row![
                pill(&label, AMBER),
                text(&data.entry.name)
                    .size(14)
                    .wrapping(iced::widget::text::Wrapping::None)
            ]
            .align_y(Center)
            .spacing(10)
            .into()
        } else if state.active.is_none() {
            text("导入数据源后自动点亮已拥有英雄")
                .size(13)
                .color(epic::MUTED)
                .into()
        } else {
            text(&data.entry.name)
                .size(13)
                .color(epic::MUTED)
                .wrapping(iced::widget::text::Wrapping::None)
                .into()
        };
        let tiles = state.matching_indices(data, catalog, counts[state.tab]);
        let groups = (state.tab == 2).then(|| {
            state
                .artifact_groups
                .get_or_init(|| artifacts::group(data, tiles, state.ascending))
        });
        let total = counts[state.tab];
        let visible = tiles.len();
        let unit = ["位", "件", "件", "套"][state.tab];
        let amount = if visible < total {
            format!("{visible} / {total} {unit}")
        } else {
            format!("{total} {unit}")
        };
        let summary = match groups {
            Some(groups) => format!("{} 种 · {amount}", groups.len()),
            None if state.tab == 0 => format!("已拥有 {} · 图鉴 {amount}", data.heroes.len()),
            None => amount,
        };
        let mut search_group = row![motion::input(
            text_input(
                if groups.is_some() {
                    "搜索神器、佩戴者或 +等级"
                } else {
                    "搜索名称、属性或编号"
                },
                &state.query
            )
            .on_input(|query| message(Command::Filter(query)))
            .style(epic::input_style)
            .size(14)
            .padding(9)
            .width(SEARCH_WIDTH)
        ),]
        .spacing(6)
        .align_y(Center);
        if !state.query.is_empty() {
            search_group = search_group.push(action_button(
                "清空",
                message(Command::Filter(String::new())),
                ButtonKind::Ghost,
            ));
        }
        let header = row![
            search_group,
            container(file).width(Length::Fill).clip(true),
            text(summary).size(13).color(epic::MUTED),
        ]
        .extend(groups.map(|_| {
            button(
                text(if state.ascending {
                    "数量 ↑"
                } else {
                    "数量 ↓"
                })
                .size(13),
            )
            .padding([6, 10])
            .on_press(message(Command::SortArtifacts))
            .style(|_, status| epic::button_style(ButtonKind::Secondary, status))
            .into()
        }))
        .extend(
            (data.skipped > 0 || !data.import_notes.is_empty()).then(|| {
                let reason = if data.import_notes.is_empty() {
                    "已跳过格式异常或未识别条目".to_string()
                } else {
                    data.import_notes.join("、")
                };
                let label = if data.skipped == 0 {
                    "采集提示".to_owned()
                } else {
                    format!("跳过 {} 条", data.skipped)
                };
                tooltip(
                    text(label).size(12).color(epic::MUTED),
                    container(
                        text(reason)
                            .size(12)
                            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                    )
                    .max_width(340),
                    tooltip::Position::Bottom,
                )
                .delay(epic::TIP_DETAIL)
                .padding(6)
                .style(epic::well_style)
                .into()
            }),
        )
        .spacing(16)
        .align_y(Center);
        let page = page.push(header);
        let has_filters = !state.query.is_empty() || state.filters.iter().any(|f| !f.is_empty());
        let grid: Element<'_, Message> = if tiles.is_empty() {
            let empty: Element<'_, Message> =
                if state.active.is_none() && state.preview.is_none() && state.tab != 0 {
                    column![
                        text("尚未导入装备数据源")
                            .size(16)
                            .font(title_font())
                            .color(epic::TEXT),
                        text("支持直接拖入 JSON / TXT / pcap 文件，或通过数据源管理导入")
                            .size(13)
                            .color(epic::MUTED),
                        action_button(
                            "打开数据源管理",
                            message(Command::Manage),
                            ButtonKind::Primary,
                        ),
                    ]
                    .spacing(10)
                    .align_x(Center)
                    .into()
                } else if has_filters && total > 0 {
                    column![
                        text("没有匹配记录").size(15).color(epic::MUTED),
                        action_button("清空筛选", message(Command::Clear), ButtonKind::Secondary,),
                    ]
                    .spacing(10)
                    .align_x(Center)
                    .into()
                } else if state.tab == 1 {
                    text("当前数据源没有可用装备，请检查装备背包和仓库的采集结果")
                        .color(epic::MUTED)
                        .into()
                } else if state.tab == 2 {
                    text("当前数据源未提供神器记录，请检查采集结果及装备仓库覆盖情况")
                        .color(epic::MUTED)
                        .into()
                } else if state.tab == 3 {
                    column![
                        text("暂无穿戴记录或已保存的配装方案")
                            .size(15)
                            .color(epic::TEXT),
                        text("在「智能配装」生成方案后，可穿戴为主配装或存为备选方案")
                            .size(13)
                            .color(epic::MUTED),
                    ]
                    .spacing(8)
                    .align_x(Center)
                    .into()
                } else {
                    text("当前数据源暂无记录").color(epic::MUTED).into()
                };
            container(empty).center(Length::Fill).into()
        } else {
            responsive(move |size| {
                let lines =
                    groups.map(|groups| artifacts::lines(groups, size.width - SCROLL_GUTTER));
                let columns = if lines.is_some() {
                    1
                } else {
                    (((size.width - SCROLL_GUTTER + GAP) / (TILE_MIN_WIDTH[state.tab] + GAP))
                        as usize)
                        .max(1)
                };
                let rows = lines
                    .as_ref()
                    .map_or_else(|| tiles.len().div_ceil(columns), Vec::len);
                let stride = TILE_HEIGHT[state.tab] + GAP;
                let range = visible_rows(rows, stride, state.offset, size.height);
                let padding = iced::Padding::default()
                    .top(range.start as f32 * stride)
                    .bottom((rows - range.end) as f32 * stride);
                let mut grid = column![].spacing(GAP).padding(padding);
                let tile_width =
                    ((size.width - SCROLL_GUTTER - GAP * columns.saturating_sub(1) as f32)
                        / columns as f32)
                        .max(1.);
                let animate = state.tab == 3 && !state.motion.is_empty();
                let keys = animate.then(|| state.plan_keys(data, tiles));
                let now = Instant::now();
                if let Some(lines) = lines {
                    for line in &lines[range.clone()] {
                        grid = grid.push(artifacts::line(data, catalog, line));
                    }
                } else {
                    let visible =
                        &tiles[range.start * columns..(range.end * columns).min(tiles.len())];
                    for (row_offset, group) in visible.chunks(columns).enumerate() {
                        let row_index = range.start + row_offset;
                        let mut line = row![].spacing(GAP);
                        for (col, &index) in group.iter().enumerate() {
                            let item = tile(data, catalog, state.tab, index);
                            let item = if let Some(keys) = keys {
                                let key = keys[row_index * columns + col];
                                state.reflow(item, key, columns, tile_width, stride)
                            } else {
                                item
                            };
                            line = line.push(item);
                        }
                        for _ in group.len()..columns {
                            line = line.push(Space::new().width(Length::Fill));
                        }
                        grid = grid.push(line);
                    }
                }
                // 真实网格决定滚动范围；残影在下层，首行删除时也不会压缩整个列表。
                let mut layers = stack![grid];
                if animate {
                    for motion in &state.motion {
                        let Some(ghost) = &motion.ghost else {
                            continue;
                        };
                        let progress = motion::ease_out(motion.ghost_progress(now));
                        if progress >= 1. {
                            continue;
                        }
                        let old_row = ghost.old_grid_index / columns;
                        let old_col = ghost.old_grid_index % columns;
                        if old_row < range.start || old_row >= range.end {
                            continue;
                        }
                        let slot = container(motion.ghost_tile(catalog, ghost))
                            .width(tile_width)
                            .height(TILE_HEIGHT[state.tab]);
                        layers = layers.push_under(
                            container(slot)
                                .padding(
                                    iced::Padding::default()
                                        .top(old_row as f32 * stride)
                                        .left(old_col as f32 * (tile_width + GAP)),
                                )
                                .width(Length::Fill),
                        );
                    }
                }
                scrollable(container(layers).width(Length::Fill))
                    .direction(slim_scroll())
                    .id("vault-list")
                    .on_scroll(|viewport| message(Command::Scroll(viewport.absolute_offset().y)))
                    .style(epic::scrollable_style)
                    .height(Length::Fill)
                    .into()
            })
            .into()
        };
        let grid = motion::slide(state.tab, grid);
        let results = state.facets().results(state.open_facet, grid);
        let page = page
            .push(column![state.filter_bar(), results])
            .height(Length::Fill);
        // 根元素类型必须恒定：切换 Column/MouseArea 会让 iced 重建整棵树，列表滚动位置归零。
        let area = mouse_area(page);
        match state.open_facet {
            Some(slot) => area.on_press(message(Command::FacetMenu(slot))).into(),
            None => area.into(),
        }
    }
}

#[cfg(test)]
mod tests;
