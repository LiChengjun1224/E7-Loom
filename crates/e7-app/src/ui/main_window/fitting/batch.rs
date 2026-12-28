//! 主页「批量配装」工作区：
//! - 顶部极简操作栏 + 长按撤回一键重置 + 强化版一键穿戴按钮；
//! - 共同条件栏复用单人页原生开关（宽度恒定不跳动）+ 浮层式 `+ 条件` 弹层（不挤压布局）；
//! - 下划线滑动筛选栏（全部 / 未达标 / 已锁）+ 搜索 + 优先顺序重置；
//! - 九项属性归为居中对齐的独立整体，与右侧开锁/关锁图标保持清晰间距；
//! - 悬停左边缘显现六点手柄，拖拽时卡片真实跟手移动，其余卡片 60fps 平滑避让补位。

use super::*;
use crate::gear::prefs::HeroPref;

mod conditions;
mod hover;
use hover::hint;
use iced::advanced::widget::tree::{State as TreeState, Tag};
use iced::advanced::{
    Clipboard, Layout, Overlay, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer,
    widget::Tree,
};
use iced::widget::{button as plain_button, column, operation, toggler};
use iced::{Element, Point, Rectangle, Size, Transformation, Vector, window};
use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

const MAX_UNDO_STEPS: usize = 30;
const BATCH_LIST_ID: &str = "batch-roster-list";
const PRIO_INPUT_ID: &str = "batch-prio-input";
const CHANGE_WIDTH: u32 = 82;
const CARD_GAP: f32 = 4.;
const OVERFLOW_COLOR: iced::Color = iced::Color::from_rgb8(255, 173, 88);
const GRIP_ZONE_WIDTH: f32 = 26.0;
const HOLD_RESET_MS: f32 = 550.0;

const SVG_BACK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3.5L5.5 8 10 12.5"/></svg>"#;
const SVG_CHEVRON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3.5L10.5 8 6 12.5"/></svg>"#;
const SVG_USERS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="6" cy="5.2" r="2.3"/><path d="M1.8 13c.5-2.1 2.1-3.3 4.2-3.3s3.7 1.2 4.2 3.3"/><circle cx="11.3" cy="5.8" r="1.7"/><path d="M11.3 9.7c1.4 0 2.5.9 2.9 2.6"/></svg>"#;
const SVG_PLUS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M8 3.2v9.6M3.2 8h9.6"/></svg>"#;
const SVG_PLAY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path d="M4.2 2.8a.9.9 0 0 1 1.35-.78l7.9 4.7a.9.9 0 0 1 0 1.56l-7.9 4.7A.9.9 0 0 1 4.2 12.2V2.8z"/></svg>"#;
const SVG_EQUIP: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="M8 1.8L13 4v4.2c0 3-2.1 5.1-5 6-2.9-.9-5-3-5-6V4l5-2.2z"/><path d="M5.6 8.2l1.6 1.6 3.3-3.4"/></svg>"#;
const SVG_SAVE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M3 2.5h8.2L13.5 4.8V13a.8.8 0 0 1-.8.8H3.3a.8.8 0 0 1-.8-.8V3.3a.8.8 0 0 1 .5-.8z"/><path d="M5.2 2.5v3.2h5.2V2.5"/><path d="M5.2 13.5V9.2h5.6v4.3"/></svg>"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriState {
    Each,
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriField {
    Borrow,
    Reforge,
    Strict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMode {
    All,
    Unmet,
    Locked,
}

impl FilterMode {
    fn tab_index(self) -> usize {
        match self {
            Self::All => 0,
            Self::Unmet => 1,
            Self::Locked => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverrideField {
    Min(usize),
    Max(usize),
    Borrow,
    Reforge,
    Strict,
    ReqSet,
    ExclSet,
    MainStat(usize),
    ArtifactLevel,
    ImprintGrade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionKind {
    Range,
    ReqSet,
    ExclSet,
    Main,
    Growth,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SharedConditions {
    pub borrow: TriState,
    pub reforge: TriState,
    pub strict: TriState,
    pub stat_min: [Option<f64>; 9],
    pub stat_max: [Option<f64>; 9],
    pub req_sets: Vec<usize>,
    pub excl_sets: Vec<usize>,
    pub mains: [Option<usize>; 3],
    pub artifact_level: Option<u8>,
    pub imprint_grade: Option<u8>,
}

impl Default for SharedConditions {
    fn default() -> Self {
        Self {
            borrow: TriState::Each,
            reforge: TriState::Each,
            strict: TriState::Each,
            stat_min: [None; 9],
            stat_max: [None; 9],
            req_sets: Vec::new(),
            excl_sets: Vec::new(),
            mains: [None; 3],
            artifact_level: None,
            imprint_grade: None,
        }
    }
}

impl SharedConditions {
    pub fn has_any(&self) -> bool {
        self.borrow != TriState::Each
            || self.reforge != TriState::Each
            || self.strict != TriState::Each
            || self.stat_min.iter().any(Option::is_some)
            || self.stat_max.iter().any(Option::is_some)
            || !self.req_sets.is_empty()
            || !self.excl_sets.is_empty()
            || self.mains.iter().any(Option::is_some)
            || self.artifact_level.is_some()
            || self.imprint_grade.is_some()
    }
}

#[derive(Debug, Clone)]
pub enum SharedChipKey {
    StatMin(usize),
    StatMax(usize),
    ReqSet(usize),
    ExclSet(usize),
    Main(usize),
    ArtifactLevel,
    ImprintGrade,
}

#[derive(Debug, Clone)]
pub enum Command {
    Exit,
    OpenPicker,
    Filter(FilterMode),
    ClearFilters,
    Search(String),
    Sort(usize),
    ResetSort,
    ReorderHero(String, usize),
    AutoScroll(f32),
    StartPrioEdit(String, usize),
    PrioEditInput(String),
    CommitPrioEdit,
    CancelPrioEdit,
    ToggleLock(String),
    SetTri(TriField, bool),
    SetAddCondition(bool),
    DraftKind(ConditionKind),
    DraftValue(usize, bool, String),
    ResetDraftPage,
    ApplyDraftCondition,
    ToggleDraft(OverrideField, usize),
    RemoveCondition(SharedChipKey),
    ResetShared,
    OpenRefine(String, Option<usize>),
    StepRefine(i8),
    SolveAll,
    SolveOne,
    Undo,
    ResetAllUndo,
}

#[derive(Clone, Debug)]
pub(super) struct UndoSnapshot {
    pub(super) label: String,
    dirty: bool,
    pending_heroes: HashSet<String>,
    selected_hero: Option<String>,
    pub(super) order: Vec<String>,
    pub(super) instances: BTreeMap<String, Option<String>>,
    pub(super) locked: HashSet<String>,
    pub(super) shared: SharedConditions,
    pub(super) personal_overrides: BTreeMap<String, HashSet<OverrideField>>,
    pub(super) results: BTreeMap<String, Arc<Build>>,
    pub(super) skipped: BTreeMap<String, String>,
    pub(super) prefs: Arc<BTreeMap<String, HeroPref>>,
}

pub(in super::super) struct State {
    pub(super) active: bool,
    pub(super) order: Vec<String>,
    pub(super) instances: BTreeMap<String, Option<String>>,
    pub(super) selected_hero: Option<String>,
    pub(super) locked: HashSet<String>,
    pub(super) shared: SharedConditions,
    pub(super) personal_overrides: BTreeMap<String, HashSet<OverrideField>>,
    pub(super) results: BTreeMap<String, Arc<Build>>,
    pub(super) skipped: BTreeMap<String, String>,
    pub(super) filter: FilterMode,
    pub(super) search: String,
    pub(super) sort: Option<(usize, bool)>,
    pub(super) dirty: bool,
    pub(super) pending_heroes: HashSet<String>,
    pub(super) adding_condition: bool,
    pub(super) draft_kind: ConditionKind,
    draft: SharedConditions,
    pub(in super::super) refine_hero: Option<String>,
    pub(in super::super) refine_focus_stat: Option<usize>,
    pub(super) refine_nav: Vec<String>,
    pub(in super::super) return_to_refine: bool,
    pub(super) editing_prio: Option<(String, String)>,
    pub(super) undo_stack: Vec<UndoSnapshot>,
    pub(super) pending_single_undo: Option<(u64, UndoSnapshot)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            active: false,
            order: Vec::new(),
            instances: BTreeMap::new(),
            selected_hero: None,
            locked: HashSet::new(),
            shared: SharedConditions::default(),
            personal_overrides: BTreeMap::new(),
            results: BTreeMap::new(),
            skipped: BTreeMap::new(),
            filter: FilterMode::All,
            search: String::new(),
            sort: None,
            dirty: false,
            pending_heroes: HashSet::new(),
            adding_condition: false,
            draft_kind: ConditionKind::Range,
            draft: SharedConditions::default(),
            refine_hero: None,
            refine_focus_stat: None,
            refine_nav: Vec::new(),
            return_to_refine: false,
            editing_prio: None,
            undo_stack: Vec::new(),
            pending_single_undo: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct StatGap {
    target: f64,
    diff: f64,
    kind: GapKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GapKind {
    Shared,
    Personal,
    CritTarget,
    Overflow,
}

impl StatGap {
    fn tooltip_text(self, attr: usize) -> String {
        let source = match self.kind {
            GapKind::Shared => "共同条件",
            GapKind::Personal => "个人配置",
            GapKind::CritTarget | GapKind::Overflow => "英雄有效面板",
        };
        let (cmp, label) = if self.kind == GapKind::Overflow {
            ("上限", "溢出")
        } else if self.diff < 0. {
            ("≥", "差")
        } else {
            ("≤", "超出")
        };
        format!(
            "{} {cmp} {}  ·  {label} {}（{}）",
            STAT_NAMES[attr],
            stat_amount(attr, self.target),
            stat_amount(attr, self.diff.abs()),
            source
        )
    }
}

#[derive(Default)]
pub(super) struct Summary {
    pub(super) unmet: usize,
    pub(super) changed: usize,
    pub(super) borrowed: usize,
}

pub(super) fn refine_min_input_id(index: usize) -> &'static str {
    const IDS: [&str; 9] = [
        "batch-refine-min-0",
        "batch-refine-min-1",
        "batch-refine-min-2",
        "batch-refine-min-3",
        "batch-refine-min-4",
        "batch-refine-min-5",
        "batch-refine-min-6",
        "batch-refine-min-7",
        "batch-refine-min-8",
    ];
    IDS[index]
}

fn msg(command: Command) -> Message {
    action(Event::Batch(command))
}

/// 九项属性列宽：严格对称居中，表头与数据行共用。
pub(super) fn batch_stat_width(attr: usize) -> Length {
    Length::FillPortion(match attr {
        0 => 11, // 攻击
        1 => 12, // 生命
        2 => 10, // 防御
        3 => 9,  // 速度
        4 => 10, // 暴击
        5 => 10, // 暴伤
        6 => 10, // 命中
        7 => 10, // 抗性
        _ => 9,  // 夹攻
    })
}

fn short_stat_name(attr: usize) -> &'static str {
    match attr {
        8 => "夹攻",
        _ => LABELS[attr],
    }
}

impl State {
    pub(super) fn needs_solve(&self) -> bool {
        self.dirty || !self.pending_heroes.is_empty()
    }

    fn clear_override(&mut self, field: OverrideField) {
        self.personal_overrides.retain(|_, fields| {
            fields.remove(&field);
            !fields.is_empty()
        });
    }

    pub(super) fn mark_override(&mut self, hero_id: &str, field: OverrideField) {
        self.personal_overrides
            .entry(hero_id.to_owned())
            .or_default()
            .insert(field);
    }

    pub(super) fn has_override(&self, hero_id: &str, field: OverrideField) -> bool {
        self.personal_overrides
            .get(hero_id)
            .is_some_and(|set| set.contains(&field))
    }

    /// 检查某字段是否正在被本批共同条件覆盖（尚未被个人精调显式覆写）。
    pub(super) fn shared_override_hint(
        &self,
        hero_id: &str,
        field: OverrideField,
    ) -> Option<String> {
        if self.has_override(hero_id, field) {
            return None;
        }
        match field {
            OverrideField::Min(i) => {
                self.shared.stat_min[i].map(|v| format!("共同下限 ≥ {}", stat_amount(i, v)))
            }
            OverrideField::Max(i) => {
                self.shared.stat_max[i].map(|v| format!("共同上限 ≤ {}", stat_amount(i, v)))
            }
            OverrideField::Borrow => match self.shared.borrow {
                TriState::Each => None,
                TriState::On => Some("本批统一：开启借装".into()),
                TriState::Off => Some("本批统一：关闭借装".into()),
            },
            OverrideField::Reforge => match self.shared.reforge {
                TriState::Each => None,
                TriState::On => Some("本批统一：开启重铸".into()),
                TriState::Off => Some("本批统一：关闭重铸".into()),
            },
            OverrideField::Strict => match self.shared.strict {
                TriState::Each => None,
                TriState::On => Some("本批统一：开启纯净".into()),
                TriState::Off => Some("本批统一：关闭纯净".into()),
            },
            OverrideField::ReqSet => self.shared.set_summary(true),
            OverrideField::ExclSet => self.shared.set_summary(false),
            OverrideField::MainStat(slot) => self
                .shared
                .mains
                .get(slot)
                .copied()
                .flatten()
                .map(|idx| format!("本批统一{}主属性：{}", SLOTS[slot + 3], MAIN_NAMES[idx])),
            OverrideField::ArtifactLevel => self
                .shared
                .artifact_level
                .map(|lv| format!("本批统一神器：+{lv}")),
            OverrideField::ImprintGrade => self
                .shared
                .imprint_grade
                .map(|g| format!("本批统一刻印：{}", imprint_grade_name(g))),
        }
    }

    pub(super) fn effective_goal(
        &self,
        hero_id: &str,
        pref: &HeroPref,
        plan_limit: usize,
        imported_team: bool,
    ) -> Goal {
        let mut goal = pref.to_goal(plan_limit);
        for i in 0..9 {
            if let Some(min) = self.shared.stat_min[i]
                && !self.has_override(hero_id, OverrideField::Min(i))
            {
                goal.minimum[i] = min;
            }
            if let Some(max) = self.shared.stat_max[i]
                && !self.has_override(hero_id, OverrideField::Max(i))
            {
                goal.maximum[i] = Some(max);
            }
        }
        if !self.has_override(hero_id, OverrideField::Borrow) {
            match self.shared.borrow {
                TriState::Each => {}
                TriState::On => goal.include_equipped = true,
                TriState::Off => goal.include_equipped = false,
            }
        }
        goal.only_current = !goal.include_equipped;
        if !self.has_override(hero_id, OverrideField::Reforge) {
            match self.shared.reforge {
                TriState::Each => {}
                TriState::On => goal.assume_reforge = true,
                TriState::Off => goal.assume_reforge = false,
            }
        }
        if !self.has_override(hero_id, OverrideField::Strict) {
            match self.shared.strict {
                TriState::Each => {}
                TriState::On => goal.strict = true,
                TriState::Off => goal.strict = false,
            }
        }
        if !self.shared.req_sets.is_empty() && !self.has_override(hero_id, OverrideField::ReqSet) {
            goal.sets = self
                .shared
                .req_sets
                .iter()
                .map(|&i| SETS[i].0.to_owned())
                .collect();
            goal.excluded_sets.retain(|s| {
                !self
                    .shared
                    .req_sets
                    .iter()
                    .any(|&i| s == SETS[i].0 || s == SETS[i].1)
            });
        }
        if !self.has_override(hero_id, OverrideField::ExclSet) {
            for &idx in &self.shared.excl_sets {
                let (key, name, _) = SETS[idx];
                if !goal.excluded_sets.iter().any(|s| s == key || s == name) {
                    goal.excluded_sets.push(key.to_owned());
                }
                goal.sets.retain(|s| s != key && s != name);
            }
        }
        for (slot, &main) in self.shared.mains.iter().enumerate() {
            if let Some(idx) = main
                && !self.has_override(hero_id, OverrideField::MainStat(slot))
            {
                goal.main_stats[slot] = Some(gear::ATTRS[idx].to_owned());
            }
        }
        if let Some(lv) = self.shared.artifact_level
            && !self.has_override(hero_id, OverrideField::ArtifactLevel)
        {
            goal.accessories.level = Some(lv);
        }
        if let Some(grade) = self.shared.imprint_grade
            && !self.has_override(hero_id, OverrideField::ImprintGrade)
        {
            let team = goal.imprint.map_or(imported_team, |c| c.team);
            goal.imprint = Some(ImprintChoice { team, grade });
        }
        goal
    }

    pub(super) fn capture_undo_snapshot(
        &self,
        label: impl Into<String>,
        prefs: Arc<BTreeMap<String, HeroPref>>,
    ) -> UndoSnapshot {
        UndoSnapshot {
            label: label.into(),
            dirty: self.dirty,
            pending_heroes: self.pending_heroes.clone(),
            selected_hero: self.selected_hero.clone(),
            order: self.order.clone(),
            instances: self.instances.clone(),
            locked: self.locked.clone(),
            shared: self.shared.clone(),
            personal_overrides: self.personal_overrides.clone(),
            results: self.results.clone(),
            skipped: self.skipped.clone(),
            prefs,
        }
    }

    pub(super) fn push_undo_snapshot(&mut self, snapshot: UndoSnapshot) {
        self.undo_stack.push(snapshot);
        if self.undo_stack.len() > MAX_UNDO_STEPS {
            self.undo_stack.remove(0);
        }
    }

    pub(super) fn push_undo(
        &mut self,
        label: impl Into<String>,
        prefs: Arc<BTreeMap<String, HeroPref>>,
    ) {
        let snap = self.capture_undo_snapshot(label, prefs);
        self.push_undo_snapshot(snap);
    }
}

fn imprint_grade_name(grade: u8) -> &'static str {
    gear::IMPRINT_GRADES
        .get(usize::from(grade))
        .copied()
        .unwrap_or("未刻印")
}

fn hero_avatar(hero: &Hero, fallback_size: u32) -> Element<'static, Message> {
    match artwork(&format!("hero/{}", hero.id), 36) {
        Some(img) => img.into(),
        None => container(
            text(hero.name.chars().next().unwrap_or('？').to_string()).size(fallback_size),
        )
        .center(36)
        .style(epic::ring_style)
        .into(),
    }
}

// ---------------------------------------------------------------------
// 控件 1：悬停六点手柄 + 卡片真实跟手拖拽 + 其余卡片 60fps 平滑避让补位
// ---------------------------------------------------------------------

struct ActiveDrag {
    from_idx: usize,
    grab_offset_y: f32,
    cursor_y: f32,
    target_idx: usize,
    offsets: Vec<f32>,
    last_tick: Instant,
}

#[derive(Default)]
struct DragListState {
    hovered: Option<usize>,
    hover_grip: bool,
    pressed: Option<(usize, Point, bool)>,
    dragging: Option<ActiveDrag>,
}

struct DragCardList<'a> {
    items: Vec<Element<'a, Message>>,
    ids: Vec<String>,
    can_reorder: bool,
    editing_prio: bool,
    spacing: f32,
}

impl<'a> DragCardList<'a> {
    fn new(
        items: Vec<Element<'a, Message>>,
        ids: Vec<String>,
        can_reorder: bool,
        editing_prio: bool,
    ) -> Self {
        Self {
            items,
            ids,
            can_reorder,
            editing_prio,
            spacing: CARD_GAP,
        }
    }

    fn card_at(layout: Layout<'_>, pos: Point) -> Option<(usize, Rectangle)> {
        for (idx, child) in layout.children().enumerate() {
            let bounds = child.bounds();
            if bounds.contains(pos) {
                return Some((idx, bounds));
            }
        }
        None
    }

    /// 拖拽态的光标位置更新：Levitating 光标同样携带位置（land 还原），避免越出列表边界后卡住。
    fn sync_cursor(drag: &mut ActiveDrag, child_bounds: &[Rectangle], cursor: mouse::Cursor) {
        if let Some(position) = cursor.land().position() {
            drag.cursor_y = position.y;
            let dragged_h = child_bounds.get(drag.from_idx).map_or(58.0, |b| b.height);
            let dragged_center = (drag.cursor_y - drag.grab_offset_y) + dragged_h * 0.5;
            drag.target_idx = Self::target_index(child_bounds, dragged_center);
        }
    }

    /// 计算一次重绘期间的自动滚动增量，并推进卡片避让动画。
    ///
    /// `drag.cursor_y` 与 `viewport` 使用同一坐标系（scrollable 传给子组件的坐标，均含滚动平移）；
    /// `content` 是 `layout.bounds()`，包含不含滚动偏移的内容顶部屏幕 y，因此内容底边必须加 `content.y`。
    /// 返回 `(scroll_dy, moving)`；同时按滚动后的位置重算插入目标并推进其余卡片避让动画。
    fn autoscroll_step(
        child_bounds: &[Rectangle],
        drag: &mut ActiveDrag,
        viewport: &iced::Rectangle,
        content: iced::Rectangle,
        spacing: f32,
        dt: f32,
    ) -> (f32, bool) {
        let (vp_top, vp_bottom) = (viewport.y, viewport.y + viewport.height);
        let (content_top, content_bottom) = (content.y, content.y + content.height);
        let edge_zone = 56.0_f32;
        let max_speed = 460.0_f32;
        let mut scroll_dy = 0.0_f32;
        if drag.cursor_y < vp_top + edge_zone && vp_top > content_top + 0.5 {
            let ratio = 1.0 - ((drag.cursor_y - vp_top).max(0.0) / edge_zone).clamp(0.0, 1.0);
            scroll_dy = -(max_speed * ratio.max(0.18) * dt).min(vp_top - content_top);
        } else if drag.cursor_y > vp_bottom - edge_zone && vp_bottom < content_bottom - 0.5 {
            let ratio = 1.0 - ((vp_bottom - drag.cursor_y).max(0.0) / edge_zone).clamp(0.0, 1.0);
            scroll_dy = (max_speed * ratio.max(0.18) * dt).min(content_bottom - vp_bottom);
        }

        let mut moving = false;
        if scroll_dy.abs() > 0.01 {
            drag.cursor_y = (drag.cursor_y + scroll_dy).clamp(content_top, content_bottom);
            let dragged_h = child_bounds.get(drag.from_idx).map_or(58.0, |b| b.height);
            let dragged_center = (drag.cursor_y - drag.grab_offset_y) + dragged_h * 0.5;
            drag.target_idx = Self::target_index(child_bounds, dragged_center);
            moving = true;
        }

        let pitch = child_bounds
            .get(drag.from_idx)
            .map_or(64.0, |b| b.height + spacing);
        let alpha = 1.0 - (-20.0 * dt).exp();
        for (i, offset) in drag.offsets.iter_mut().enumerate() {
            let desired = Self::desired_offset(drag.from_idx, drag.target_idx, i, pitch);
            let diff = desired - *offset;
            if diff.abs() > 0.35 {
                *offset += diff * alpha;
                moving = true;
            } else {
                *offset = desired;
            }
        }
        (scroll_dy, moving)
    }

    fn target_index(bounds: &[Rectangle], dragged_center_y: f32) -> usize {
        if bounds.is_empty() {
            return 0;
        }
        let mut idx = 0;
        for (i, b) in bounds.iter().enumerate() {
            if dragged_center_y > b.center_y() {
                idx = i;
            }
        }
        // 拖过最后一张中线时落到末位，拖到第一张中线之上时落到首位
        if dragged_center_y < bounds[0].center_y() {
            0
        } else {
            idx.min(bounds.len() - 1)
        }
    }

    fn desired_offset(from_idx: usize, target_idx: usize, i: usize, pitch: f32) -> f32 {
        if i == from_idx {
            0.0
        } else if from_idx < target_idx && i > from_idx && i <= target_idx {
            -pitch
        } else if from_idx > target_idx && i >= target_idx && i < from_idx {
            pitch
        } else {
            0.0
        }
    }
}

impl<'a> Widget<Message, iced::Theme, iced::Renderer> for DragCardList<'a> {
    fn tag(&self) -> Tag {
        Tag::of::<DragListState>()
    }

    fn state(&self) -> TreeState {
        TreeState::new(DragListState::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.items
            .iter()
            .map(|el| Tree::new(el.as_widget()))
            .collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.items);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let max_w = limits.max().width;
        let inner_w = (max_w - 10.0).max(0.0);
        let child_limits =
            layout::Limits::new(Size::new(inner_w, 0.0), Size::new(inner_w, f32::INFINITY));
        let mut nodes = Vec::with_capacity(self.items.len());
        let mut y = 0.0f32;
        for (idx, (child, child_tree)) in self
            .items
            .iter_mut()
            .zip(tree.children.iter_mut())
            .enumerate()
        {
            if idx > 0 {
                y += self.spacing;
            }
            let mut node = child
                .as_widget_mut()
                .layout(child_tree, renderer, &child_limits);
            node.move_to_mut(Point::new(0.0, y));
            y += node.size().height;
            nodes.push(node);
        }
        layout::Node::with_children(Size::new(max_w, y), nodes)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<DragListState>();
        let len = self.items.len();
        if state.hovered.is_some_and(|i| i >= len) {
            state.hovered = None;
            state.hover_grip = false;
        }
        if state.pressed.is_some_and(|(i, _, _)| i >= len) {
            state.pressed = None;
        }
        if state
            .dragging
            .as_ref()
            .is_some_and(|d| d.from_idx >= len || d.offsets.len() != len)
        {
            state.dragging = None;
        }

        let child_bounds: Vec<Rectangle> = layout.children().map(|c| c.bounds()).collect();

        // 1. 正在拖拽排序：使用 scroll 偏移后的 cursor.position()，确保卡片与光标 1:1 同步
        if let Some(drag) = state.dragging.as_mut() {
            match event {
                iced::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                    Self::sync_cursor(drag, &child_bounds, cursor);
                    shell.capture_event();
                    shell.request_redraw();
                }
                iced::Event::Window(window::Event::RedrawRequested(now)) => {
                    Self::sync_cursor(drag, &child_bounds, cursor);
                    let dt = now
                        .saturating_duration_since(drag.last_tick)
                        .as_secs_f32()
                        .clamp(0.001, 0.05);
                    drag.last_tick = *now;

                    // viewport.y 与 cursor.position().y 在同一坐标系（均含滚动平移），
                    // 内容范围对应 [layout.bounds().y, layout.bounds().y + content_h]，
                    // 不能拿不含原点的 content_h 直接与 vp_bottom 比较。
                    let (scroll_dy, moving) = Self::autoscroll_step(
                        &child_bounds,
                        drag,
                        viewport,
                        layout.bounds(),
                        self.spacing,
                        dt,
                    );
                    if scroll_dy.abs() > 0.01 {
                        shell.publish(msg(Command::AutoScroll(scroll_dy)));
                    }

                    if moving {
                        shell.request_redraw_at(window::RedrawRequest::NextFrame);
                    }
                }
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    let from_idx = drag.from_idx;
                    let target_idx = drag.target_idx;
                    state.dragging = None;
                    state.pressed = None;
                    if target_idx != from_idx
                        && let Some(id) = self.ids.get(from_idx)
                    {
                        shell.publish(msg(Command::ReorderHero(id.clone(), target_idx)));
                    }
                    shell.capture_event();
                    shell.request_redraw();
                }
                iced::Event::Window(window::Event::Unfocused)
                | iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    ..
                }) => {
                    state.dragging = None;
                    state.pressed = None;
                    shell.capture_event();
                    shell.request_redraw();
                }
                _ => {}
            }
            return;
        }

        // 2. 更新悬停状态与进入拖拽判断（必须用 cursor.position() 以扣掉 scrollable 滚动偏移）
        match event {
            iced::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let pos = cursor.land().position();
                let (next_hover, next_grip) = if cursor.is_over(*viewport)
                    && let Some(position) = pos
                {
                    Self::card_at(layout, position)
                        .map(|(idx, bounds)| (Some(idx), position.x <= bounds.x + GRIP_ZONE_WIDTH))
                        .unwrap_or((None, false))
                } else {
                    (None, false)
                };
                if next_hover != state.hovered || next_grip != state.hover_grip {
                    state.hovered = next_hover;
                    state.hover_grip = next_grip;
                    shell.request_redraw();
                }
                if let (Some((p_idx, start, on_grip)), Some(position)) = (state.pressed, pos) {
                    let threshold = if on_grip { 3.0 } else { 7.0 };
                    if self.can_reorder && (position.y - start.y).abs() > threshold {
                        let card_y = child_bounds.get(p_idx).map_or(start.y, |b| b.y);
                        let grab_offset_y = start.y - card_y;
                        let card_h = child_bounds.get(p_idx).map_or(58.0, |b| b.height);
                        let target_idx = Self::target_index(
                            &child_bounds,
                            (position.y - grab_offset_y) + card_h * 0.5,
                        );
                        state.pressed = None;
                        state.dragging = Some(ActiveDrag {
                            from_idx: p_idx,
                            grab_offset_y,
                            cursor_y: position.y,
                            target_idx,
                            offsets: vec![0.0; len],
                            last_tick: Instant::now(),
                        });
                        shell.capture_event();
                        shell.request_redraw_at(window::RedrawRequest::NextFrame);
                        return;
                    }
                }
            }
            iced::Event::Window(window::Event::Unfocused) => {
                if state.hovered.is_some() || state.hover_grip || state.pressed.is_some() {
                    state.hovered = None;
                    state.hover_grip = false;
                    state.pressed = None;
                    shell.request_redraw();
                }
            }
            iced::Event::Mouse(mouse::Event::CursorLeft) => {
                if state.hovered.is_some() || state.hover_grip {
                    state.hovered = None;
                    state.hover_grip = false;
                    shell.request_redraw();
                }
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some((p_idx, _, on_grip)) = state.pressed.take() {
                    let still_over = cursor.position().is_some_and(|pos| {
                        Self::card_at(layout, pos).is_some_and(|(idx, _)| idx == p_idx)
                    });
                    if still_over
                        && !on_grip
                        && let Some(id) = self.ids.get(p_idx)
                    {
                        shell.publish(msg(Command::OpenRefine(id.clone(), None)));
                    }
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
            }
            _ => {}
        }

        // 2.5 正在就地编辑序号时，按 Esc 取消编辑
        if self.editing_prio
            && matches!(
                event,
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    ..
                })
            )
        {
            shell.publish(msg(Command::CancelPrioEdit));
            shell.capture_event();
            return;
        }

        // 3. 优先派发给子控件（序号按钮/输入框、锁图标、未达标属性按钮、Tooltip）
        for ((child, child_tree), child_layout) in self
            .items
            .iter_mut()
            .zip(tree.children.iter_mut())
            .zip(layout.children())
        {
            child.as_widget_mut().update(
                child_tree,
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }

        // 4. 未被子按钮截获的左键按下：
        // 若正在编辑序号，点空白处或列表外都提交并收起（列表外不截获事件，避免挡住工具栏按钮）；
        // 否则记录卡片按压（点击开精调 / 拖曳调序）。
        if matches!(
            event,
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) && !shell.is_event_captured()
        {
            if self.editing_prio {
                shell.publish(msg(Command::CommitPrioEdit));
                if cursor.is_over(*viewport) {
                    shell.capture_event();
                }
                return;
            }
            if cursor.is_over(*viewport)
                && let Some(pos) = cursor.position()
                && let Some((idx, bounds)) = Self::card_at(layout, pos)
            {
                let on_grip = self.can_reorder && pos.x <= bounds.x + GRIP_ZONE_WIDTH;
                state.pressed = Some((idx, pos, on_grip));
                shell.capture_event();
                shell.request_redraw();
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<DragListState>();
        let layouts: Vec<Layout<'_>> = layout.children().collect();
        let child_bounds: Vec<Rectangle> = layouts.iter().map(|l| l.bounds()).collect();

        let draw_grip = |renderer: &mut iced::Renderer, bounds: Rectangle, color: iced::Color| {
            let dot = 2.5_f32;
            let gap_x = 4.5_f32;
            let gap_y = 5.0_f32;
            // 位于左状态条（x+5..x+8）与序号（x+27）之间，三者互不遮挡
            let start_x = bounds.x + 12.0;
            let start_y = bounds.center_y() - gap_y - dot * 0.5;
            for r in 0..3 {
                for c in 0..2 {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: Rectangle::new(
                                Point::new(start_x + c as f32 * gap_x, start_y + r as f32 * gap_y),
                                Size::new(dot, dot),
                            ),
                            border: iced::Border {
                                radius: (dot * 0.5).into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        color,
                    );
                }
            }
        };

        // 拖拽中：先画目标空槽占位 + 其余避让/补位的卡片，最后在顶层画跟手移动的卡片
        if let Some(drag) = &state.dragging {
            if let Some(&slot_b) = child_bounds.get(drag.target_idx) {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: slot_b,
                        border: iced::Border {
                            color: epic::GOLD.scale_alpha(0.32),
                            width: 1.0,
                            radius: epic::RADIUS_CARD.into(),
                        },
                        ..Default::default()
                    },
                    epic::WELL.scale_alpha(0.75),
                );
            }

            for (i, ((child, child_tree), child_layout)) in self
                .items
                .iter()
                .zip(tree.children.iter())
                .zip(layouts.iter().copied())
                .enumerate()
            {
                if i == drag.from_idx {
                    continue;
                }
                let dy = drag.offsets.get(i).copied().unwrap_or(0.0);
                if dy.abs() < 0.01 {
                    child.as_widget().draw(
                        child_tree,
                        renderer,
                        theme,
                        style,
                        child_layout,
                        mouse::Cursor::Unavailable,
                        viewport,
                    );
                } else {
                    let local_vp = *viewport - Vector::new(0.0, dy);
                    renderer.with_transformation(Transformation::translate(0.0, dy), |renderer| {
                        child.as_widget().draw(
                            child_tree,
                            renderer,
                            theme,
                            style,
                            child_layout,
                            mouse::Cursor::Unavailable,
                            &local_vp,
                        );
                    });
                }
            }

            if let (Some(child), Some(child_tree), Some(&orig_b), Some(&child_layout)) = (
                self.items.get(drag.from_idx),
                tree.children.get(drag.from_idx),
                child_bounds.get(drag.from_idx),
                layouts.get(drag.from_idx),
            ) {
                let first_y = child_bounds.first().map_or(0.0, |b| b.y);
                let last_y = child_bounds.last().map_or(orig_b.y, |b| b.y);
                let clamped_y =
                    (drag.cursor_y - drag.grab_offset_y).clamp(first_y - 6.0, last_y + 6.0);
                let dy = clamped_y - orig_b.y;
                let local_vp = *viewport - Vector::new(0.0, dy);
                renderer.with_layer(*viewport, |renderer| {
                    renderer.with_transformation(Transformation::translate(0.0, dy), |renderer| {
                        child.as_widget().draw(
                            child_tree,
                            renderer,
                            theme,
                            style,
                            child_layout,
                            mouse::Cursor::Unavailable,
                            &local_vp,
                        );
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: orig_b,
                                border: iced::Border {
                                    color: epic::GOLD.scale_alpha(0.85),
                                    width: 1.5,
                                    radius: epic::RADIUS_CARD.into(),
                                },
                                ..Default::default()
                            },
                            epic::GOLD.scale_alpha(0.06),
                        );
                        draw_grip(renderer, orig_b, epic::GOLD);
                    });
                });
            }
            return;
        }

        // 非拖拽态：正常绘制所有卡片，仅在悬停卡片左边缘绘制六点拖动手柄与柔和亮边
        for ((child, child_tree), child_layout) in self
            .items
            .iter()
            .zip(tree.children.iter())
            .zip(layouts.iter().copied())
        {
            child.as_widget().draw(
                child_tree,
                renderer,
                theme,
                style,
                child_layout,
                cursor,
                viewport,
            );
        }

        if let Some(hi) = state.hovered
            && let Some(&b) = child_bounds.get(hi)
        {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: b,
                    border: iced::Border {
                        color: epic::GOLD.scale_alpha(0.42),
                        width: 1.0,
                        radius: epic::RADIUS_CARD.into(),
                    },
                    ..Default::default()
                },
                iced::Color::TRANSPARENT,
            );
            if self.can_reorder {
                let color = if state.hover_grip {
                    epic::GOLD
                } else {
                    epic::MUTED.scale_alpha(0.75)
                };
                draw_grip(renderer, b, color);
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<DragListState>();
        if state.dragging.is_some() {
            return mouse::Interaction::Grabbing;
        }
        for ((child, child_tree), child_layout) in self
            .items
            .iter()
            .zip(tree.children.iter())
            .zip(layout.children())
        {
            let interaction = child.as_widget().mouse_interaction(
                child_tree,
                child_layout,
                cursor,
                viewport,
                renderer,
            );
            if interaction != mouse::Interaction::None {
                return interaction;
            }
        }
        if state.hovered.is_some() {
            if self.can_reorder && state.hover_grip {
                mouse::Interaction::Grab
            } else {
                mouse::Interaction::Pointer
            }
        } else {
            mouse::Interaction::None
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        for ((child, child_tree), child_layout) in self
            .items
            .iter_mut()
            .zip(tree.children.iter_mut())
            .zip(layout.children())
        {
            child
                .as_widget_mut()
                .operate(child_tree, child_layout, renderer, operation);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        if tree
            .state
            .downcast_ref::<DragListState>()
            .dragging
            .is_some()
        {
            return None;
        }
        overlay::from_children(
            &mut self.items,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

// ---------------------------------------------------------------------
// 控件 2：锚定式「+ 条件」浮层（不挤压主页面布局，内部可切换标签与输入）
// ---------------------------------------------------------------------

struct ConditionPopover<'a> {
    trigger: Element<'a, Message>,
    open: bool,
    menu: Option<Element<'a, Message>>,
    menu_width: f32,
}

impl<'a> ConditionPopover<'a> {
    fn new(
        trigger: impl Into<Element<'a, Message>>,
        open: bool,
        menu: Option<Element<'a, Message>>,
        menu_width: f32,
    ) -> Self {
        Self {
            trigger: trigger.into(),
            open,
            menu,
            menu_width,
        }
    }
}

impl<'a> Widget<Message, iced::Theme, iced::Renderer> for ConditionPopover<'a> {
    fn children(&self) -> Vec<Tree> {
        let mut trees = vec![Tree::new(self.trigger.as_widget())];
        if let Some(menu) = &self.menu {
            trees.push(Tree::new(menu.as_widget()));
        } else {
            trees.push(Tree::empty());
        }
        trees
    }

    fn diff(&self, tree: &mut Tree) {
        tree.children[0].diff(self.trigger.as_widget());
        if let Some(menu) = &self.menu {
            tree.children[1].diff(menu.as_widget());
        } else {
            tree.children[1] = Tree::empty();
        }
    }

    fn size(&self) -> Size<Length> {
        self.trigger.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.trigger
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.trigger.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.trigger.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.trigger.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        if !self.open {
            return None;
        }
        let menu = self.menu.as_mut()?;
        Some(overlay::Element::new(Box::new(ConditionOverlay {
            menu,
            tree: &mut tree.children[1],
            trigger: layout.bounds() + translation,
            width: self.menu_width,
        })))
    }
}

struct ConditionOverlay<'b, 'a> {
    menu: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    trigger: Rectangle,
    width: f32,
}

impl Overlay<Message, iced::Theme, iced::Renderer> for ConditionOverlay<'_, '_> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let width = self.width.min((bounds.width - 24.0).max(260.0));
        let limits = layout::Limits::new(
            Size::ZERO,
            Size::new(width, (bounds.height - 24.0).max(120.0)),
        )
        .width(Length::Fixed(width));
        let node = self
            .menu
            .as_widget_mut()
            .layout(&mut *self.tree, renderer, &limits);
        let size = node.size();
        let left = self
            .trigger
            .x
            .min((bounds.width - size.width - 12.0).max(12.0))
            .max(12.0);
        let top = (self.trigger.y + self.trigger.height + 6.0)
            .min((bounds.height - size.height - 12.0).max(12.0));
        node.move_to(Point::new(left, top))
    }

    fn update(
        &mut self,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let bounds = layout.bounds();
        match event {
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                ..
            }) => {
                shell.publish(msg(Command::SetAddCondition(false)));
                shell.capture_event();
                return;
            }
            iced::Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left | mouse::Button::Right | mouse::Button::Middle,
            )) => {
                if cursor.is_over(bounds) {
                    self.menu.as_widget_mut().update(
                        &mut *self.tree,
                        event,
                        layout,
                        cursor,
                        renderer,
                        clipboard,
                        shell,
                        &bounds,
                    );
                } else {
                    shell.publish(msg(Command::SetAddCondition(false)));
                }
                // 无论点击弹层内留白还是弹层外，都阻止鼠标按下穿透到底层卡片。
                shell.capture_event();
                return;
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left | mouse::Button::Right | mouse::Button::Middle,
            )) if cursor.is_over(bounds) => {
                self.menu.as_widget_mut().update(
                    &mut *self.tree,
                    event,
                    layout,
                    cursor,
                    renderer,
                    clipboard,
                    shell,
                    &bounds,
                );
                shell.capture_event();
                return;
            }
            iced::Event::Mouse(mouse::Event::WheelScrolled { .. }) if cursor.is_over(bounds) => {
                self.menu.as_widget_mut().update(
                    &mut *self.tree,
                    event,
                    layout,
                    cursor,
                    renderer,
                    clipboard,
                    shell,
                    &bounds,
                );
                shell.capture_event();
                return;
            }
            _ => {}
        }
        self.menu.as_widget_mut().update(
            &mut *self.tree,
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            &bounds,
        );
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let interaction = self.menu.as_widget().mouse_interaction(
            &*self.tree,
            layout,
            cursor,
            &layout.bounds(),
            renderer,
        );
        // 阻止光标落在条件浮层上时透传到底层英雄行或 Tooltip。
        if interaction == mouse::Interaction::None && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            interaction
        }
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let bounds = layout.bounds().expand(1.0);
        renderer.with_layer(bounds, |renderer| {
            self.menu.as_widget().draw(
                &*self.tree,
                renderer,
                theme,
                style,
                layout,
                cursor,
                &bounds,
            );
        });
    }
}

// ---------------------------------------------------------------------
// 控件 3：长按一键重置的撤销按钮（短按单步撤销，长按 550ms 蓄力重置全部）
// ---------------------------------------------------------------------

#[derive(Default)]
struct HoldUndoState {
    pressed_at: Option<Instant>,
    progress: f32,
    fired_reset: bool,
}

struct HoldUndoButton<'a> {
    content: Element<'a, Message>,
    on_undo: Message,
    on_reset_all: Message,
}

impl<'a> HoldUndoButton<'a> {
    fn new(
        content: impl Into<Element<'a, Message>>,
        on_undo: Message,
        on_reset_all: Message,
    ) -> Self {
        Self {
            content: content.into(),
            on_undo,
            on_reset_all,
        }
    }
}

impl<'a> Widget<Message, iced::Theme, iced::Renderer> for HoldUndoButton<'a> {
    fn tag(&self) -> Tag {
        Tag::of::<HoldUndoState>()
    }

    fn state(&self) -> TreeState {
        TreeState::new(HoldUndoState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.children[0].diff(self.content.as_widget());
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<HoldUndoState>();
        let bounds = layout.bounds();
        let over = cursor.is_over(bounds) && cursor.is_over(*viewport);

        match event {
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => {
                state.pressed_at = Some(Instant::now());
                state.progress = 0.0;
                state.fired_reset = false;
                shell.capture_event();
                shell.request_redraw_at(window::RedrawRequest::NextFrame);
                return;
            }
            iced::Event::Window(window::Event::RedrawRequested(now)) => {
                if let Some(start) = state.pressed_at {
                    if !over {
                        state.pressed_at = None;
                        state.progress = 0.0;
                        shell.request_redraw();
                    } else {
                        let ms = now.saturating_duration_since(start).as_secs_f32() * 1000.0;
                        state.progress = (ms / HOLD_RESET_MS).clamp(0.0, 1.0);
                        if state.progress >= 1.0 && !state.fired_reset {
                            state.fired_reset = true;
                            state.pressed_at = None;
                            state.progress = 0.0;
                            shell.publish(self.on_reset_all.clone());
                            shell.request_redraw();
                        } else {
                            shell.request_redraw_at(window::RedrawRequest::NextFrame);
                        }
                    }
                }
            }
            iced::Event::Window(window::Event::Unfocused)
                if state.pressed_at.is_some() || state.progress > 0.0 =>
            {
                state.pressed_at = None;
                state.progress = 0.0;
                state.fired_reset = false;
                shell.request_redraw();
            }
            iced::Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed_at.is_some() => {
                if !over {
                    state.pressed_at = None;
                    state.progress = 0.0;
                    shell.request_redraw();
                }
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.pressed_at.is_some() || state.fired_reset =>
            {
                let was_holding = state.pressed_at.take().is_some();
                let fired = std::mem::take(&mut state.fired_reset);
                state.progress = 0.0;
                if was_holding && !fired && over {
                    shell.publish(self.on_undo.clone());
                }
                shell.capture_event();
                shell.request_redraw();
                return;
            }
            _ => {}
        }

        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<HoldUndoState>();
        let bounds = layout.bounds();
        let hovered = cursor.is_over(bounds) && cursor.is_over(*viewport);
        let holding = state.pressed_at.is_some();

        // 按钮底色与边框
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: iced::Border {
                    color: if holding {
                        AMBER.scale_alpha(0.75)
                    } else if hovered {
                        epic::BORDER_HI
                    } else {
                        epic::BORDER
                    },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            },
            if hovered || holding {
                iced::Color::from_rgb8(0x25, 0x2C, 0x37)
            } else {
                epic::SURFACE_HI
            },
        );

        // 长按蓄力进度填充（从左到右充能，提示松手前达到 100% 即一键重置）
        if state.progress > 0.01 {
            let fill_w = (bounds.width - 2.0) * state.progress;
            let fill_color = if state.progress > 0.72 {
                epic::RED.scale_alpha(0.32)
            } else {
                AMBER.scale_alpha(0.24)
            };
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle::new(
                        Point::new(bounds.x + 1.0, bounds.y + 1.0),
                        Size::new(fill_w.max(0.0), (bounds.height - 2.0).max(0.0)),
                    ),
                    border: iced::Border {
                        radius: 7.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                fill_color,
            );
        }

        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) && cursor.is_over(*viewport) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }
}

struct BatchRow {
    prio: usize,
    hero: Hero,
    shown: Option<Arc<Build>>,
    assume_reforge: bool,
    gaps: [Option<StatGap>; 9],
    changes: Option<(usize, usize)>,
    unmet: bool,
}

impl Fitting {
    pub(super) fn batch_hero(&self, hero_id: &str) -> Option<Hero> {
        let mut hero = self.catalog.as_ref()?.heroes.get(hero_id)?.clone();
        if let Some(inst) = self.batch.instances.get(hero_id).and_then(Clone::clone) {
            hero.instance = Some(inst);
        }
        Some(hero)
    }

    pub(super) fn batch_effective_goal(&self, hero_id: &str) -> Goal {
        let inst = self.batch.instances.get(hero_id).and_then(|v| v.as_deref());
        let pref = self.hero_pref(hero_id, inst);
        let imported_team = self
            .batch_hero(hero_id)
            .zip(self.inventory.as_deref())
            .and_then(|(hero, inv)| inv.imprint(&hero))
            .is_some_and(|bonus| bonus.choice.team);
        self.batch
            .effective_goal(hero_id, &pref, self.effective_plan_limit(), imported_team)
    }

    /// 取该英雄当前在批量页展示的方案（优先已生成的批量结果，否则回退为当前穿戴）。
    pub(super) fn batch_shown_build(&self, hero: &Hero, goal: &Goal) -> Option<Arc<Build>> {
        if let Some(plan) = self.batch.results.get(&hero.id) {
            return Some(self.batch_preview_build(plan.clone(), hero, goal));
        }
        let inventory = self.inventory.as_deref()?;
        let mut base_goal = goal.clone();
        base_goal.imprint = None;
        base_goal.accessories = Accessories::default();
        let (build, _) = inventory.current_equipment(hero, &base_goal);
        build.map(|plan| self.batch_preview_build(Arc::new(plan), hero, goal))
    }

    fn batch_preview_build(&self, mut plan: Arc<Build>, hero: &Hero, goal: &Goal) -> Arc<Build> {
        // 方案保留原件，仅在需要重铸预测时构造临时切片计算面板，避免每帧无谓克隆 Build
        // 或在原件上留下 level=90 且仍带 reforge 数据的不一致状态。
        let projected: Option<Vec<gear::Piece>> = (goal.assume_reforge
            && plan.pieces.iter().any(gear::Piece::can_reforge_preview))
        .then(|| {
            plan.pieces
                .iter()
                .map(|piece| piece.reforged_preview().unwrap_or_else(|| piece.clone()))
                .collect()
        });
        let eval_pieces = projected.as_deref().unwrap_or(&plan.pieces);
        if let Ok((stats, overflow)) =
            goal.preview_panel(hero, self.inventory.as_deref(), eval_pieces)
            && (stats != plan.stats || overflow != plan.overflow)
        {
            let preview = Arc::make_mut(&mut plan);
            preview.stats = stats;
            preview.overflow = overflow;
        }
        plan
    }

    fn batch_hero_gaps(
        &self,
        hero: &Hero,
        goal: &Goal,
        plan: Option<&Build>,
    ) -> [Option<StatGap>; 9] {
        let Some(plan) = plan else { return [None; 9] };
        let ctx = goal.conversion_context(hero, self.inventory.as_deref());
        let caps = [
            (ctx.cr_cap > 0.).then_some(ctx.cr_cap),
            ctx.crit_damage_cap(plan.stats[3]),
        ];
        std::array::from_fn(|i| {
            let value = plan.stats[i] + plan.overflow.amount(i);
            let cap = match i {
                4 => caps[0],
                5 => caps[1],
                _ => None,
            };
            let min = goal.minimum[i];
            let max = goal.maximum[i];
            let bound = if value + 1e-4 < min {
                Some((min, OverrideField::Min(i), self.batch.shared.stat_min[i]))
            } else if let Some(m) = max
                && value > m + 1e-4
            {
                Some((m, OverrideField::Max(i), self.batch.shared.stat_max[i]))
            } else {
                None
            };
            if let Some((target, field, shared)) = bound {
                let kind = if shared.is_some() && !self.batch.has_override(&hero.id, field) {
                    GapKind::Shared
                } else {
                    GapKind::Personal
                };
                return Some(StatGap {
                    target,
                    diff: value - target,
                    kind,
                });
            }
            // 只有暴击率有默认达标目标；暴伤上限仅用于提示溢出。
            let target = cap.or_else(|| {
                (matches!(i, 4 | 5) && plan.overflow.amount(i) > 0.).then(|| gear::CRIT_CAPS[i - 4])
            })?;
            let diff = value - target;
            let required = i == 4 && ctx.useful[4] && ctx.needs_crit;
            if diff > 1e-4 || (required && min == 0. && max.is_none() && diff < -1e-4) {
                Some(StatGap {
                    target,
                    diff,
                    kind: if diff > 0. {
                        GapKind::Overflow
                    } else {
                        GapKind::CritTarget
                    },
                })
            } else {
                None
            }
        })
    }

    fn batch_row(
        &self,
        prio: usize,
        id: &str,
        pieces: &std::collections::HashMap<(usize, &str), &gear::Piece>,
    ) -> Option<BatchRow> {
        let hero = self.batch_hero(id)?;
        let goal = self.batch_effective_goal(id);
        let mut shown = self.batch_shown_build(&hero, &goal);
        let gaps = self.batch_hero_gaps(&hero, &goal, shown.as_deref());
        let unmet = self.batch.skipped.contains_key(id)
            || gaps
                .iter()
                .flatten()
                .any(|gap| matches!(gap.kind, GapKind::Shared | GapKind::Personal));
        let changes = if let Some(plan) = &mut shown
            && self.batch.results.contains_key(id)
        {
            // 方案是生成时的快照。一键穿戴后只刷新归属，保留重铸预览与方案属性。
            for i in 0..plan.pieces.len() {
                let p = &plan.pieces[i];
                if let Some(current) = pieces.get(&(p.slot, p.id.as_str()))
                    && current.owner != p.owner
                {
                    let owner = current.owner.clone();
                    Arc::make_mut(plan).pieces[i].owner = owner;
                }
            }
            let record = self
                .inventory
                .as_deref()
                .and_then(|inv| Worn::for_hero(&inv.worn, &hero));
            let borrowed = plan.borrowed(&hero, record);
            let free = plan.pieces.iter().filter(|p| p.owner.is_empty()).count();
            Some((free + borrowed, borrowed))
        } else {
            None
        };
        Some(BatchRow {
            prio,
            hero,
            shown,
            assume_reforge: goal.assume_reforge,
            gaps,
            changes,
            unmet,
        })
    }

    /// 统计在筛选前进行，搜索与排序不影响整批汇总。
    fn batch_rows(&self) -> (Summary, Vec<BatchRow>) {
        let mut pieces = std::collections::HashMap::new();
        if !self.batch.results.is_empty()
            && let Some(inv) = &self.inventory
        {
            pieces.extend(inv.items.iter().map(|p| ((p.slot, p.id.as_str()), p)));
        }
        let query = self.batch.search.trim().to_lowercase();
        let mut summary = Summary::default();
        let mut rows: Vec<_> = self
            .batch
            .order
            .iter()
            .enumerate()
            .filter_map(|(i, id)| self.batch_row(i + 1, id, &pieces))
            .filter(|row| {
                summary.unmet += usize::from(row.unmet);
                if let Some((changed, borrowed)) = row.changes {
                    summary.changed += changed;
                    summary.borrowed += borrowed;
                }
                match self.batch.filter {
                    FilterMode::Unmet if !row.unmet => return false,
                    FilterMode::Locked if !self.batch.locked.contains(&row.hero.id) => {
                        return false;
                    }
                    _ => {}
                }
                query.is_empty()
                    || row.hero.name.to_lowercase().contains(&query)
                    || row.hero.english.to_lowercase().contains(&query)
                    || row
                        .shown
                        .as_ref()
                        .is_some_and(|p| p.sets.join(" ").to_lowercase().contains(&query))
            })
            .collect();
        if let Some((attr, descending)) = self.batch.sort {
            let value = |row: &BatchRow| {
                row.shown
                    .as_ref()
                    .map_or(-1., |p| p.stats[attr] + p.overflow.amount(attr))
            };
            rows.sort_by(|a, b| {
                let cmp = value(a).total_cmp(&value(b));
                if descending { cmp.reverse() } else { cmp }
            });
        }
        (summary, rows)
    }

    pub(super) fn batch_visible_entries(&self) -> Vec<(usize, String)> {
        self.batch_rows()
            .1
            .into_iter()
            .map(|row| (row.prio, row.hero.id))
            .collect()
    }

    /// 将当前批量结果同步写回 `self.roster`，以便直接复用「一键穿戴」和「保存到配装库」。
    pub(super) fn sync_batch_to_roster(&mut self) {
        let mut assigned = Vec::new();
        let mut skipped = Vec::new();
        for id in &self.batch.order {
            if let Some(plan) = self.batch.results.get(id) {
                let goal = self.batch_effective_goal(id);
                let instance = self.batch.instances.get(id).and_then(Clone::clone);
                assigned.push(gear::roster::Assignment {
                    hero: id.clone(),
                    instance,
                    goal,
                    plan: (**plan).clone(),
                });
            } else if let Some(reason) = self.batch.skipped.get(id) {
                skipped.push((id.clone(), reason.clone()));
            }
        }
        if assigned.is_empty() && skipped.is_empty() {
            self.roster = None;
        } else {
            self.roster = Some(Arc::new(gear::roster::Report {
                assigned,
                skipped,
                simulation: false,
            }));
        }
    }
}

impl Fitting {
    /// 外部入口切回单人英雄时统一退出批量模式，避免单人页被批量视图遮蔽。
    pub(super) fn exit_batch_for_single_hero(&mut self) {
        self.batch.active = false;
        self.batch.refine_hero = None;
        self.batch.refine_focus_stat = None;
        self.batch.return_to_refine = false;
        self.batch.adding_condition = false;
        self.batch.editing_prio = None;
    }

    fn machine_badge(&self, hero: &Hero) -> Option<String> {
        let inv = self.inventory.as_deref()?;
        let inst = hero.instance.as_deref()?;
        let mut records = Worn::instances(&inv.worn, hero);
        let first = records.next()?;
        records.next()?;
        std::iter::once(first)
            .chain(Worn::instances(&inv.worn, hero).skip(1))
            .position(|r| r.instance.as_deref() == Some(inst))
            .map(|idx| format!("{}号机", idx + 1))
    }
}

impl ShopBotApp {
    fn restore_batch_snapshot(&mut self, snap: UndoSnapshot) {
        self.fitting.revision += 1;
        self.fitting.batch.dirty = snap.dirty;
        self.fitting.batch.pending_heroes = snap.pending_heroes;
        self.fitting.batch.order = snap.order;
        self.fitting.batch.selected_hero = snap
            .selected_hero
            .filter(|id| self.fitting.batch.order.contains(id));
        self.fitting.batch.instances = snap.instances;
        self.fitting.batch.locked = snap.locked;
        self.fitting.batch.shared = snap.shared;
        self.fitting.batch.personal_overrides = snap.personal_overrides;
        self.fitting.batch.results = snap.results;
        self.fitting.batch.skipped = snap.skipped;
        self.fitting.load_pref_for_current();
        self.fitting.refresh_counts();
        self.fitting.sync_batch_to_roster();
    }

    pub(super) fn batch_event(&mut self, command: Command) -> Task<Message> {
        let busy_mutation = matches!(
            command,
            Command::ReorderHero(..)
                | Command::ToggleLock(_)
                | Command::SetTri(..)
                | Command::ApplyDraftCondition
                | Command::RemoveCondition(_)
                | Command::ResetShared
                | Command::OpenRefine(..)
                | Command::StepRefine(_)
                | Command::Undo
                | Command::ResetAllUndo
        );
        if busy_mutation && self.fitting.running {
            self.fitting
                .notify(Notice::Warning, "请等待当前配装计算完成后再调整");
            return Task::none();
        }
        match command {
            Command::Exit => {
                if let Some(id) = self
                    .fitting
                    .batch
                    .selected_hero
                    .clone()
                    .filter(|id| self.fitting.batch.order.contains(id))
                    && self
                        .fitting
                        .catalog
                        .as_ref()
                        .is_some_and(|db| db.heroes.contains_key(&id))
                {
                    let inst = self
                        .fitting
                        .batch
                        .instances
                        .get(&id)
                        .and_then(|v| v.as_deref())
                        .map(str::to_owned);
                    self.fitting.hero = id;
                    self.fitting.sync_instance(inst.as_deref());
                }
                self.fitting.exit_batch_for_single_hero();
                if self.fitting.running {
                    self.fitting.status.clear();
                }
                if self.panel == Some(Panel::BatchRefine) {
                    self.panel = None;
                }
                self.fitting.load_pref_for_current();
                self.fitting.invalidate();
                Task::none()
            }
            Command::OpenPicker => {
                if self.fitting.running || self.fitting.opening {
                    self.fitting
                        .notify(Notice::Warning, "请等待当前配装计算完成后再调整名单");
                    return Task::none();
                }
                self.fitting.batch.adding_condition = false;
                self.fitting.batch.editing_prio = None;
                self.fitting.picker = picker::State::default();
                self.fitting.picker.batch = true;
                self.fitting.picker.selected = self.fitting.batch.order.clone();
                self.fitting.picker.only_selected = !self.fitting.batch.order.is_empty();
                self.show_panel(Panel::Heroes)
            }
            Command::Filter(mode) => {
                self.fitting.batch.editing_prio = None;
                self.fitting.batch.filter = mode;
                Task::none()
            }
            Command::ClearFilters => {
                self.fitting.batch.editing_prio = None;
                self.fitting.batch.filter = FilterMode::All;
                self.fitting.batch.search.clear();
                Task::none()
            }
            Command::Search(query) => {
                self.fitting.batch.editing_prio = None;
                self.fitting.batch.search = query;
                Task::none()
            }
            Command::Sort(attr) => {
                self.fitting.batch.editing_prio = None;
                self.fitting.batch.sort = match self.fitting.batch.sort {
                    Some((prev, true)) if prev == attr => Some((attr, false)),
                    Some((prev, false)) if prev == attr => None,
                    _ => Some((attr, true)),
                };
                Task::none()
            }
            Command::ResetSort => {
                self.fitting.batch.editing_prio = None;
                self.fitting.batch.sort = None;
                Task::none()
            }
            Command::ReorderHero(from_id, visible_dest) => {
                self.fitting.batch.editing_prio = None;
                let visible = self.fitting.batch_visible_entries();
                if visible_dest >= visible.len() {
                    return Task::none();
                }
                let target_id = visible[visible_dest].1.clone();
                if from_id == target_id {
                    return Task::none();
                }
                let Some(from_pos) = self.fitting.batch.order.iter().position(|x| x == &from_id)
                else {
                    return Task::none();
                };
                let Some(target_pos) = self
                    .fitting
                    .batch
                    .order
                    .iter()
                    .position(|x| x == &target_id)
                else {
                    return Task::none();
                };
                let snap = self.fitting.prefs.snapshot();
                self.fitting.batch.push_undo("拖拽调整优先级", snap);
                let item = self.fitting.batch.order.remove(from_pos);
                let insert_at = target_pos.min(self.fitting.batch.order.len());
                self.fitting.batch.order.insert(insert_at, item);
                self.fitting.revision += 1;
                self.fitting.batch.dirty = true;
                self.fitting.sync_batch_to_roster();
                Task::none()
            }
            Command::AutoScroll(dy) => {
                operation::scroll_by(BATCH_LIST_ID, operation::AbsoluteOffset { x: 0.0, y: dy })
            }
            Command::StartPrioEdit(id, prio) => {
                if !self.fitting.batch.order.contains(&id) {
                    return Task::none();
                }
                self.fitting.batch.editing_prio = Some((id, prio.to_string()));
                Task::batch([
                    operation::focus(PRIO_INPUT_ID),
                    operation::select_all(PRIO_INPUT_ID),
                ])
            }
            Command::PrioEditInput(val) => {
                if val.len() <= 3
                    && val.bytes().all(|b| b.is_ascii_digit())
                    && let Some((_, draft)) = self.fitting.batch.editing_prio.as_mut()
                {
                    *draft = val;
                }
                Task::none()
            }
            Command::CommitPrioEdit => {
                let Some((id, draft)) = self.fitting.batch.editing_prio.take() else {
                    return Task::none();
                };
                let Ok(raw) = draft.trim().parse::<usize>() else {
                    return Task::none();
                };
                if raw == 0 || self.fitting.batch.order.is_empty() {
                    return Task::none();
                }
                let target_idx = raw
                    .saturating_sub(1)
                    .min(self.fitting.batch.order.len() - 1);
                let Some(from_pos) = self.fitting.batch.order.iter().position(|x| x == &id) else {
                    return Task::none();
                };
                if from_pos == target_idx {
                    return Task::none();
                }
                let snap = self.fitting.prefs.snapshot();
                self.fitting.batch.push_undo("输入调整优先级", snap);
                let item = self.fitting.batch.order.remove(from_pos);
                self.fitting.batch.order.insert(target_idx, item);
                self.fitting.revision += 1;
                self.fitting.batch.dirty = true;
                self.fitting.sync_batch_to_roster();
                Task::none()
            }
            Command::CancelPrioEdit => {
                self.fitting.batch.editing_prio = None;
                Task::none()
            }
            Command::ToggleLock(id) => {
                self.fitting.batch.editing_prio = None;
                if !self.fitting.batch.order.contains(&id) {
                    return Task::none();
                }
                let Some(hero) = self.fitting.batch_hero(&id) else {
                    return Task::none();
                };
                let snap = self.fitting.prefs.snapshot();
                if self.fitting.batch.locked.contains(&id) {
                    self.fitting
                        .batch
                        .push_undo(format!("解锁 {}", hero.name), snap);
                    self.fitting.batch.locked.remove(&id);
                } else {
                    // 锁定原件，不能把重铸预览写回实际装备。先验证再入栈，撤销可恢复空结果。
                    let plan = self.fitting.batch.results.get(&id).cloned().or_else(|| {
                        let inventory = self.fitting.inventory.as_ref()?;
                        inventory
                            .current_equipment(&hero, &Goal::default())
                            .0
                            .map(Arc::new)
                    });
                    let Some(plan) = plan.filter(|p| p.pieces.len() == 6) else {
                        self.fitting.notify(
                            Notice::Warning,
                            format!("{} 暂无可锁定的六件方案", hero.name),
                        );
                        return Task::none();
                    };
                    if self.fitting.batch.results.iter().any(|(other, build)| {
                        other != &id
                            && build
                                .pieces
                                .iter()
                                .any(|p| plan.pieces.iter().any(|item| item.id == p.id))
                    }) {
                        self.fitting
                            .notify(Notice::Warning, "当前穿戴与本批方案冲突，请先调整装备");
                        return Task::none();
                    }
                    self.fitting
                        .batch
                        .push_undo(format!("锁定 {}", hero.name), snap);
                    self.fitting.batch.results.insert(id.clone(), plan);
                    self.fitting.batch.skipped.remove(&id);
                    self.fitting.batch.pending_heroes.remove(&id);
                    self.fitting.batch.locked.insert(id);
                }
                self.fitting.revision += 1;
                self.fitting.sync_batch_to_roster();
                Task::none()
            }
            Command::SetTri(field, enabled) => {
                self.fitting.batch.editing_prio = None;
                let snap = self.fitting.prefs.snapshot();
                let label = match field {
                    TriField::Borrow => {
                        if enabled {
                            "开启共同借装"
                        } else {
                            "关闭共同借装"
                        }
                    }
                    TriField::Reforge => {
                        if enabled {
                            "开启共同重铸"
                        } else {
                            "关闭共同重铸"
                        }
                    }
                    TriField::Strict => {
                        if enabled {
                            "开启共同纯净"
                        } else {
                            "关闭共同纯净"
                        }
                    }
                };
                self.fitting.batch.push_undo(label, snap);
                let next = if enabled { TriState::On } else { TriState::Off };
                match field {
                    TriField::Borrow => {
                        self.fitting.batch.shared.borrow = next;
                        self.fitting.batch.clear_override(OverrideField::Borrow);
                    }
                    TriField::Reforge => {
                        self.fitting.batch.shared.reforge = next;
                        self.fitting.batch.clear_override(OverrideField::Reforge);
                    }
                    TriField::Strict => {
                        self.fitting.batch.shared.strict = next;
                        self.fitting.batch.clear_override(OverrideField::Strict);
                    }
                }
                self.fitting.revision += 1;
                self.fitting.batch.dirty = true;
                Task::none()
            }
            Command::SetAddCondition(open) => {
                if open {
                    self.fitting.batch.editing_prio = None;
                }
                let batch = &mut self.fitting.batch;
                if open {
                    batch.draft = batch.shared.clone();
                }
                batch.adding_condition = open;
                Task::none()
            }
            Command::DraftKind(kind) => {
                self.fitting.batch.draft_kind = kind;
                Task::none()
            }
            Command::DraftValue(stat, upper, val) => {
                if stat < 9 && val.len() <= 6 && val.bytes().all(|b| b.is_ascii_digit()) {
                    let d = &mut self.fitting.batch.draft;
                    let values = if upper {
                        &mut d.stat_max
                    } else {
                        &mut d.stat_min
                    };
                    values[stat] = val.parse().ok();
                }
                Task::none()
            }
            Command::ResetDraftPage => {
                let batch = &mut self.fitting.batch;
                batch.draft.reset_page(batch.draft_kind);
                Task::none()
            }
            Command::ToggleDraft(key, value) => {
                self.fitting.batch.draft.toggle(key, value);
                Task::none()
            }
            Command::ApplyDraftCondition => {
                let batch = &mut self.fitting.batch;
                if !batch.adding_condition
                    || batch.draft.invalid_range()
                    || batch.draft == batch.shared
                {
                    return Task::none();
                }
                batch.push_undo("修改共同条件", self.fitting.prefs.snapshot());
                batch.commit_draft();
                batch.adding_condition = false;
                self.fitting.revision += 1;
                batch.dirty = true;
                Task::none()
            }
            Command::RemoveCondition(key) => {
                let batch = &mut self.fitting.batch;
                batch.editing_prio = None;
                batch.push_undo("移除共同条件", self.fitting.prefs.snapshot());
                match key {
                    SharedChipKey::StatMin(i) => {
                        batch.shared.stat_min[i] = None;
                        batch.clear_override(OverrideField::Min(i));
                    }
                    SharedChipKey::StatMax(i) => {
                        batch.shared.stat_max[i] = None;
                        batch.clear_override(OverrideField::Max(i));
                    }
                    SharedChipKey::ReqSet(i) => {
                        batch.shared.req_sets.retain(|&v| v != i);
                        batch.clear_override(OverrideField::ReqSet);
                    }
                    SharedChipKey::ExclSet(i) => {
                        batch.shared.excl_sets.retain(|&v| v != i);
                        batch.clear_override(OverrideField::ExclSet);
                    }
                    SharedChipKey::Main(slot) => {
                        batch.shared.mains[slot] = None;
                        batch.clear_override(OverrideField::MainStat(slot));
                    }
                    SharedChipKey::ArtifactLevel => {
                        batch.shared.artifact_level = None;
                        batch.clear_override(OverrideField::ArtifactLevel);
                    }
                    SharedChipKey::ImprintGrade => {
                        batch.shared.imprint_grade = None;
                        batch.clear_override(OverrideField::ImprintGrade);
                    }
                }
                self.fitting.revision += 1;
                batch.dirty = true;
                Task::none()
            }
            Command::ResetShared => {
                self.fitting.batch.editing_prio = None;
                let snap = self.fitting.prefs.snapshot();
                self.fitting.batch.push_undo("重置共同条件", snap);
                self.fitting.batch.shared = SharedConditions::default();
                self.fitting.batch.personal_overrides.clear();
                self.fitting.batch.adding_condition = false;
                self.fitting.revision += 1;
                self.fitting.batch.dirty = true;
                Task::none()
            }
            Command::OpenRefine(id, focus_stat) => {
                if !self.fitting.batch.order.contains(&id) {
                    return Task::none();
                }
                self.fitting.batch.adding_condition = false;
                self.fitting.batch.editing_prio = None;
                self.fitting.batch.selected_hero = Some(id.clone());
                let nav: Vec<String> = self
                    .fitting
                    .batch_visible_entries()
                    .into_iter()
                    .map(|(_, hid)| hid)
                    .collect();
                self.fitting.batch.refine_nav = if nav.contains(&id) {
                    nav
                } else {
                    self.fitting.batch.order.clone()
                };
                self.open_refine_hero(id, focus_stat)
            }
            Command::StepRefine(delta) => {
                let Some(current) = self.fitting.batch.refine_hero.as_deref() else {
                    return Task::none();
                };
                let Some(pos) = self
                    .fitting
                    .batch
                    .refine_nav
                    .iter()
                    .position(|id| id == current)
                else {
                    return Task::none();
                };
                let next = pos as isize + isize::from(delta);
                if next < 0 || next as usize >= self.fitting.batch.refine_nav.len() {
                    return Task::none();
                }
                let next_id = self.fitting.batch.refine_nav[next as usize].clone();
                self.fitting.batch.selected_hero = Some(next_id.clone());
                self.open_refine_hero(next_id, None)
            }
            Command::SolveAll => {
                self.fitting.batch.adding_condition = false;
                self.fitting.batch.editing_prio = None;
                self.run_batch_solve_all()
            }
            Command::SolveOne => {
                let Some(id) = self.fitting.batch.refine_hero.clone() else {
                    return Task::none();
                };
                self.run_batch_solve_for(id)
            }
            Command::Undo | Command::ResetAllUndo => {
                let state = &mut self.fitting;
                state.batch.editing_prio = None;
                let stack = &mut state.batch.undo_stack;
                if stack.is_empty() {
                    return Task::none();
                }
                let index = if matches!(command, Command::Undo) {
                    stack.len() - 1
                } else {
                    0
                };
                if let Err(e) = state.prefs.commit(stack[index].prefs.clone()) {
                    state.notify(Notice::Failure, e);
                    return Task::none();
                }
                let snap = stack.remove(index);
                stack.truncate(index);
                self.restore_batch_snapshot(snap);
                Task::none()
            }
        }
    }

    fn open_refine_hero(&mut self, id: String, focus_stat: Option<usize>) -> Task<Message> {
        let inst = self
            .fitting
            .batch
            .instances
            .get(&id)
            .and_then(|v| v.as_deref())
            .map(str::to_owned);
        self.fitting.hero = id.clone();
        self.fitting.sync_instance(inst.as_deref());
        self.fitting.load_pref_for_current();
        self.fitting.refresh_counts();
        self.fitting.menu = None;
        self.fitting.reset_confirm = false;
        self.fitting.batch.refine_hero = Some(id);
        self.fitting.batch.refine_focus_stat = focus_stat;
        self.fitting.batch.return_to_refine = false;
        self.panel = Some(Panel::BatchRefine);
        if let Some(stat) = focus_stat {
            let input_id = refine_min_input_id(stat);
            Task::batch([operation::focus(input_id), operation::select_all(input_id)])
        } else {
            Task::none()
        }
    }

    pub(super) fn enter_batch_with_ids(&mut self, ids: Vec<String>) -> Task<Message> {
        let (Some(inventory), Some(catalog)) =
            (self.fitting.inventory.clone(), self.fitting.catalog.clone())
        else {
            self.fitting.notify(Notice::Warning, "请先导入装备数据");
            return Task::none();
        };
        let owned: HashSet<String> = self.fitting.owned_ids().iter().cloned().collect();
        let mut order = Vec::new();
        let mut seen = HashSet::new();
        for id in ids {
            if owned.contains(&id) && catalog.heroes.contains_key(&id) && seen.insert(id.clone()) {
                order.push(id);
            }
        }
        if order.is_empty() {
            self.fitting
                .notify(Notice::Warning, "请先选择至少一位已拥有英雄");
            return Task::none();
        }
        if !self.fitting.batch.active {
            // 新一轮批量会话不继承已退出会话的撤销栈、共同条件、筛选、搜索与排序。
            self.fitting.batch = State::default();
        }
        let current_id = self.fitting.current().map(|h| h.id.clone());
        let current_inst = self.fitting.current().and_then(|h| h.instance.clone());
        let mut instances = BTreeMap::new();
        for id in &order {
            if let Some(prev) = self.fitting.batch.instances.get(id) {
                instances.insert(id.clone(), prev.clone());
                continue;
            }
            let hero = &catalog.heroes[id];
            let mut copies = Worn::instances(&inventory.worn, hero);
            if let Some(first) = copies.next()
                && copies.next().is_some()
            {
                let chosen = if current_id.as_deref() == Some(id.as_str()) && current_inst.is_some()
                {
                    current_inst.clone()
                } else {
                    first.instance.clone()
                };
                instances.insert(id.clone(), chosen);
            } else {
                instances.insert(id.clone(), None);
            }
        }
        if self.fitting.batch.active {
            let snap = self.fitting.prefs.snapshot();
            self.fitting.batch.push_undo("调整批量名单", snap);
        }
        let keep: HashSet<&str> = order.iter().map(String::as_str).collect();
        self.fitting
            .batch
            .locked
            .retain(|id| keep.contains(id.as_str()));
        self.fitting
            .batch
            .results
            .retain(|id, _| keep.contains(id.as_str()));
        self.fitting
            .batch
            .skipped
            .retain(|id, _| keep.contains(id.as_str()));
        self.fitting
            .batch
            .personal_overrides
            .retain(|id, _| keep.contains(id.as_str()));
        self.fitting
            .batch
            .pending_heroes
            .retain(|id| keep.contains(id.as_str()));
        if self
            .fitting
            .batch
            .selected_hero
            .as_deref()
            .is_none_or(|id| !keep.contains(id))
        {
            self.fitting.batch.selected_hero = order.first().cloned();
        }
        self.fitting.revision += 1;
        self.fitting.batch.dirty = true;
        self.fitting.batch.order = order;
        self.fitting.batch.instances = instances;
        self.fitting.batch.active = true;
        self.fitting.batch.adding_condition = false;
        self.fitting.batch.editing_prio = None;
        self.fitting.batch.refine_hero = None;
        self.fitting.batch.refine_focus_stat = None;
        self.fitting.batch.refine_nav.clear();
        self.fitting.batch.return_to_refine = false;
        self.panel = None;
        self.filter.clear();
        self.run_batch_solve_all()
    }

    fn run_batch_solve_all(&mut self) -> Task<Message> {
        if self.fitting.running || self.fitting.opening {
            return Task::none();
        }
        let (Some(inventory), Some(catalog)) =
            (self.fitting.inventory.clone(), self.fitting.catalog.clone())
        else {
            self.fitting.notify(Notice::Warning, "请先导入装备数据");
            return Task::none();
        };
        if self.fitting.batch.order.is_empty() {
            return Task::none();
        }
        let mut goals = BTreeMap::new();
        let mut instances = BTreeMap::new();
        let mut locked_plans = BTreeMap::new();
        for id in &self.fitting.batch.order {
            goals.insert(id.clone(), self.fitting.batch_effective_goal(id));
            if let Some(Some(inst)) = self.fitting.batch.instances.get(id) {
                instances.insert(id.clone(), inst.clone());
            }
            if self.fitting.batch.locked.contains(id)
                && let Some(plan) = self.fitting.batch.results.get(id)
            {
                locked_plans.insert(id.clone(), (**plan).clone());
            }
        }
        let count = self.fitting.batch.order.len();
        let request = gear::roster::Request {
            scope: gear::roster::Scope::Listed,
            priority: self.fitting.batch.order.clone(),
            goals,
            instances,
            strict: false,
            include_equipped: self.fitting.batch.shared.borrow == TriState::On,
            pool_selected: true,
            locked_plans,
            respect_goal_flags: true,
        };
        self.fitting.revision += 1;
        self.fitting.running = true;
        self.fitting.status = format!("正在为 {count} 位英雄生成批量配装…");
        let revision = self.fitting.revision;
        background(move || {
            let report = request.run(&catalog, &inventory);
            Event::RosterReady(revision, report.map(Arc::new))
        })
    }

    fn run_batch_solve_for(&mut self, hero_id: String) -> Task<Message> {
        if self.fitting.running || self.fitting.opening {
            return Task::none();
        }
        if !self.fitting.batch.order.contains(&hero_id) {
            return Task::none();
        }
        if self.fitting.batch.locked.contains(&hero_id) {
            self.fitting
                .notify(Notice::Warning, "请先解锁该英雄，再单独配装");
            return Task::none();
        }
        let Some(inventory) = self.fitting.inventory.clone() else {
            self.fitting.notify(Notice::Warning, "请先导入装备数据");
            return Task::none();
        };
        let Some(hero) = self.fitting.batch_hero(&hero_id) else {
            return Task::none();
        };
        let goal = self.fitting.batch_effective_goal(&hero_id);
        // 仅把目标英雄本人与本批已有分配方案的英雄纳入共享池，不剥离已跳过/无解英雄的现有穿戴装备。
        let batch_heroes: Vec<Hero> = self
            .fitting
            .batch
            .order
            .iter()
            .filter(|id| **id == hero_id || self.fitting.batch.results.contains_key(*id))
            .filter_map(|id| self.fitting.batch_hero(id))
            .collect();
        let reserved_ids: HashSet<String> = self
            .fitting
            .batch
            .results
            .iter()
            .filter(|(id, _)| **id != hero_id)
            .flat_map(|(_, plan)| plan.pieces.iter().map(|p| p.id.clone()))
            .collect();

        let snap = self.fitting.prefs.snapshot();
        let undo = self
            .fitting
            .batch
            .capture_undo_snapshot(format!("单独配装 {}", hero.name), snap);

        self.fitting.revision += 1;
        self.fitting.running = true;
        let revision = self.fitting.revision;
        self.fitting.batch.pending_single_undo = Some((revision, undo));
        background(move || {
            let result = gear::roster::solve_single_in_batch(
                &inventory,
                &hero,
                &goal,
                &batch_heroes,
                &reserved_ids,
                true,
            );
            Event::BatchSingleReady(revision, hero_id, result)
        })
    }

    // -----------------------------------------------------------------
    // 视图：主页批量配装
    // -----------------------------------------------------------------

    #[cfg(test)]
    fn batch_page(&self, size: Size) -> Element<'_, Message> {
        self.batch_page_with_summary(size).0
    }

    pub(super) fn batch_page_with_summary(&self, size: Size) -> (Element<'_, Message>, Summary) {
        let compact = size.width < 1090.0;
        let state = &self.fitting;
        let batch = &state.batch;
        let total = batch.order.len();
        let (summary, visible) = state.batch_rows();
        let locked_count = batch.locked.len();

        // 1. 顶部操作栏：返回 + 标题/名单 + 撤销(长按重置) + 一键穿戴 + 生成配装
        let left = row![
            plain_button(
                row![
                    inline_svg(SVG_BACK, 13, epic::MUTED),
                    text("返回").size(12).color(epic::MUTED),
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding([5, 10])
            .on_press(msg(Command::Exit))
            .style(|_, status| epic::button_style(ButtonKind::Ghost, status)),
            text("批量配装")
                .size(15)
                .font(title_font())
                .color(epic::TEXT),
            plain_button(
                row![
                    inline_svg(SVG_USERS, 14, epic::TEXT),
                    text(format!("名单 · {total}")).size(12).color(epic::TEXT),
                ]
                .spacing(5)
                .align_y(Center),
            )
            .padding([5, 10])
            .on_press(msg(Command::OpenPicker))
            .style(|_, status| epic::button_style(ButtonKind::Secondary, status)),
        ]
        .spacing(8)
        .align_y(Center);

        let mut right = row![].spacing(8).align_y(Center);

        // 撤销按钮：短按单步静默撤回，长按蓄力一键重置全部更改
        if let Some(last) = batch.undo_stack.last() {
            let steps = batch.undo_stack.len();
            let inner = container(
                row![
                    inline_svg(SVG_UNDO, 14, epic::TEXT),
                    text(format!("{steps}")).size(12).color(epic::MUTED),
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding([5, 10]);
            let hold_btn: Element<'_, Message> = Element::new(HoldUndoButton::new(
                inner,
                msg(Command::Undo),
                msg(Command::ResetAllUndo),
            ));
            right = right.push(hint(
                hold_btn,
                format!("点击撤销：{}\n长按一键重置全部 {steps} 步更改", last.label),
            ));
        }

        let library = state.using_library_source();
        let ready =
            !batch.results.is_empty() && !batch.needs_solve() && !state.running && !state.opening;
        let all_solved = !batch.order.is_empty()
            && batch
                .order
                .iter()
                .all(|id| batch.results.contains_key(id) || batch.skipped.contains_key(id));
        let accessories_match = state.inventory.as_deref().is_some_and(|inv| {
            batch.results.iter().all(|(id, plan)| {
                let Some(hero) = state.batch_hero(id) else {
                    return true;
                };
                let same_acc = gear::Accessories::default()
                    .resolve(&hero, Some(inv))
                    .is_ok_and(|acc| {
                        acc.artifact == plan.accessories.artifact
                            && acc.level == plan.accessories.level
                            && acc.exclusive_value == plan.accessories.exclusive_value
                    });
                let same_imprint =
                    inv.imprint(&hero).map(|i| i.choice) == plan.imprint.map(|i| i.choice);
                same_acc && same_imprint
            })
        });
        let worn = ready && library && all_solved && summary.changed == 0 && accessories_match;
        let actionable = ready && !worn;
        let (icon, label, command, help) = if library {
            (
                SVG_EQUIP,
                if worn { "已穿戴" } else { "一键穿戴" },
                library::Command::InstallRoster,
                "为已分配英雄一键穿戴方案并更新本地装备归属",
            )
        } else {
            (
                SVG_SAVE,
                "存配装库",
                library::Command::CollectRoster,
                "将本批方案保存到配装库，不改变当前穿戴",
            )
        };
        let action_button = |icon, label: &'static str, primary, message| {
            let kind = if primary {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            };
            let color = if primary {
                iced::Color::from_rgb8(0x1B, 0x15, 0x08)
            } else {
                epic::TEXT
            };
            plain_button(
                container(
                    row![
                        inline_svg(icon, 13, color),
                        text(label).size(13).font(title_font())
                    ]
                    .spacing(5)
                    .align_y(Center),
                )
                .center(Length::Fill),
            )
            .width(108)
            .height(30)
            .padding(0)
            .on_press_maybe(message)
            .style(move |_, status| epic::button_style(kind, status))
        };
        right = right.push(hint(
            action_button(
                icon,
                label,
                actionable,
                actionable.then(|| action(Event::Library(command))),
            ),
            if worn {
                "方案装备均已穿戴"
            } else {
                help
            },
        ));
        let solve_label = if state.running {
            "计算中…"
        } else if batch.results.is_empty() {
            "生成配装"
        } else {
            "重新生成"
        };
        right = right.push(action_button(
            SVG_PLAY,
            solve_label,
            !actionable,
            (!state.running && !state.opening).then(|| msg(Command::SolveAll)),
        ));
        let tabs = self.batch_tabs(total, summary.unmet, locked_count);
        let top_bar = row![left, tabs, Space::new().width(Length::Fill), right]
            .spacing(8)
            .align_y(Center);
        let shared_bar = self.batch_shared_bar(compact);
        let header = self.batch_table_header(compact);

        let list: Element<'_, Message> = if visible.is_empty() {
            container(
                column![
                    text("当前筛选范围内没有匹配英雄")
                        .size(14)
                        .font(title_font())
                        .color(epic::TEXT),
                    plain_button(text("显示全部").size(12))
                        .padding([6, 14])
                        .on_press(msg(Command::ClearFilters))
                        .style(|_, status| epic::button_style(ButtonKind::Secondary, status)),
                ]
                .spacing(10)
                .align_x(Center),
            )
            .center(Length::Fill)
            .into()
        } else {
            let can_reorder = batch.sort.is_none() && visible.len() > 1;
            let ids = visible.iter().map(|row| row.hero.id.clone()).collect();
            let cards = visible
                .into_iter()
                .map(|row| self.batch_hero_card(row, compact))
                .collect();
            let drag_list: Element<'_, Message> = Element::new(DragCardList::new(
                cards,
                ids,
                can_reorder,
                batch.editing_prio.is_some(),
            ));
            // 悬浮细滚动条（不调用 .spacing，0px 布局占用）浮在 DragCardList 预留的 10px 右槽内，
            // 确保无论是否出现滚动条、任意 DPI 下表头与 9 项属性列都逐像素对齐居中。
            scrollable(drag_list)
                .id(BATCH_LIST_ID)
                .direction(scrollable::Direction::Vertical(slim_scrollbar()))
                .height(Length::Fill)
                .style(epic::scrollable_style)
                .into()
        };

        let page = column![top_bar, shared_bar, header, list]
            .spacing(5)
            .height(Length::Fill)
            .width(Length::Fill);
        (page.into(), summary)
    }

    fn batch_tabs(
        &self,
        total: usize,
        unmet_count: usize,
        locked_count: usize,
    ) -> Element<'_, Message> {
        let batch = &self.fitting.batch;
        let tab_item =
            |mode: FilterMode, title: &'static str, count: usize, accent: Option<iced::Color>| {
                let active = batch.filter == mode;
                let title_color = if active { epic::TEXT } else { epic::MUTED };
                let num_color = if let Some(color) = accent
                    && count > 0
                {
                    color
                } else if active {
                    epic::GOLD
                } else {
                    epic::SUBTLE
                };
                plain_button(
                    row![
                        text(title).size(13).color(title_color),
                        text(format!("{count}")).size(13).color(num_color),
                    ]
                    .spacing(5)
                    .align_y(Center),
                )
                .padding([6, 10])
                .on_press(msg(Command::Filter(mode)))
                .style(|_, status| {
                    let hovered = status == button::Status::Hovered;
                    button::Style {
                        background: None,
                        text_color: if hovered { epic::TEXT } else { epic::MUTED },
                        ..Default::default()
                    }
                })
            };

        motion::tabs(
            batch.filter.tab_index(),
            row![
                tab_item(FilterMode::All, "全部", total, None),
                tab_item(FilterMode::Unmet, "未达标", unmet_count, Some(epic::RED)),
                tab_item(FilterMode::Locked, "已锁", locked_count, Some(epic::BLUE)),
            ]
            .spacing(6)
            .align_y(Center),
        )
    }

    fn batch_search(&self, compact: bool) -> Element<'_, Message> {
        let batch = &self.fitting.batch;
        let search = text_input("搜索英雄", &batch.search)
            .on_input(|q| msg(Command::Search(q)))
            .style(epic::input_style)
            .size(12)
            .padding([5, 10])
            .width(if compact { 126 } else { 156 });

        let current_sort = batch.sort;
        let sort_trigger: Element<'_, Message> = {
            let mut inner = row![].spacing(5).align_y(Center);
            if let Some((attr, desc)) = current_sort {
                inner = inner.push(stat_icon(attr, 14)).push(
                    text(format!(
                        "{} {}",
                        short_stat_name(attr),
                        if desc { "↓" } else { "↑" }
                    ))
                    .size(12)
                    .color(epic::GOLD)
                    .wrapping(text::Wrapping::None),
                );
            } else {
                inner = inner.push(
                    text("优先顺序")
                        .size(12)
                        .color(epic::TEXT)
                        .wrapping(text::Wrapping::None),
                );
            }
            inner = inner.push(text("▾").size(11).color(epic::MUTED));
            let active = current_sort.is_some();
            container(inner)
                .padding([5, 10])
                .style(move |_| container::Style {
                    background: Some(if active {
                        iced::Color::from_rgb8(0x1B, 0x35, 0x30).into()
                    } else {
                        epic::SURFACE_HI.into()
                    }),
                    border: iced::Border {
                        color: if active {
                            epic::GOLD.scale_alpha(0.55)
                        } else {
                            epic::BORDER
                        },
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                })
                .into()
        };
        let sort_menu = move || {
            let mut col = column![].spacing(2).width(Length::Fill);
            let is_prio = current_sort.is_none();
            col = col.push(
                plain_button(
                    row![
                        text("优先顺序").size(12).color(if is_prio {
                            epic::GOLD
                        } else {
                            epic::TEXT
                        }),
                        Space::new().width(Length::Fill),
                        text("拖拽调序").size(11).color(epic::MUTED),
                    ]
                    .align_y(Center),
                )
                .width(Length::Fill)
                .padding([5, 8])
                .on_press(msg(Command::ResetSort))
                .style(popup_row_style(is_prio)),
            );
            col = col.push(separator());
            for attr in STAT_ORDER {
                let selected = current_sort.filter(|(c, _)| *c == attr);
                let arrow = selected.map(|(_, desc)| if desc { "↓" } else { "↑" });
                let mut line = row![
                    stat_icon(attr, 14),
                    text(short_stat_name(attr))
                        .size(12)
                        .color(if selected.is_some() {
                            epic::GOLD
                        } else {
                            epic::TEXT
                        }),
                    Space::new().width(Length::Fill),
                ]
                .spacing(6)
                .align_y(Center);
                if let Some(a) = arrow {
                    line = line.push(text(a).size(12).color(epic::GOLD));
                }
                col = col.push(
                    plain_button(line)
                        .width(Length::Fill)
                        .padding([4, 8])
                        .on_press(msg(Command::Sort(attr)))
                        .style(popup_row_style(selected.is_some())),
                );
            }
            popup_panel(col)
        };
        let sort_picker: Element<'_, Message> =
            Element::new(Popup::new(sort_trigger, sort_menu).menu_width(156.0));

        row![search, sort_picker]
            .spacing(8)
            .align_y(Center)
            .padding([0, 2])
            .into()
    }

    fn batch_shared_bar(&self, compact: bool) -> Element<'_, Message> {
        let shared = &self.fitting.batch.shared;
        let borrow_on = shared.borrow == TriState::On;
        let reforge_on = shared.reforge != TriState::Off;
        let strict_on = shared.strict == TriState::On;

        // 直接复用单人页同款原生开关组件，宽度永远恒定，切换时绝不引起周边位移！
        let switch = |field: TriField, label: &'static str, on: bool, hint: &'static str| {
            hover::hint(
                motion::toggle(
                    on,
                    toggler(on)
                        .label(label)
                        .size(16)
                        .spacing(5)
                        .text_size(12)
                        .on_toggle(move |enabled| msg(Command::SetTri(field, enabled))),
                ),
                hint,
            )
        };

        let mut bar = row![
            text("共同条件").size(12).color(epic::SUBTLE),
            switch(
                TriField::Borrow,
                "借装",
                borrow_on,
                "整批统一开启或关闭「借装」（含其他英雄未锁定装备）"
            ),
            switch(
                TriField::Reforge,
                "重铸",
                reforge_on,
                "整批统一开启或关闭「重铸预览」"
            ),
            switch(
                TriField::Strict,
                "纯净",
                strict_on,
                "整批统一开启或关闭「纯净有效词条」"
            ),
        ]
        .spacing(12)
        .align_y(Center);

        let chip =
            |icon_el: Option<Element<'static, Message>>, label: String, key: SharedChipKey| {
                let content = row![]
                    .extend(icon_el)
                    .push(text(label).size(12).color(epic::TEXT))
                    .push(text("×").size(12).color(epic::MUTED))
                    .spacing(5)
                    .align_y(Center);
                plain_button(content)
                    .padding([3, 8])
                    .on_press(msg(Command::RemoveCondition(key)))
                    .style(|_, status| epic::list_item_style(true, status))
            };

        for i in STAT_ORDER {
            if let Some(min) = shared.stat_min[i] {
                bar = bar.push(chip(
                    Some(stat_icon(i, 14).into()),
                    format!("{} ≥ {}", short_stat_name(i), stat_amount(i, min)),
                    SharedChipKey::StatMin(i),
                ));
            }
            if let Some(max) = shared.stat_max[i] {
                bar = bar.push(chip(
                    Some(stat_icon(i, 14).into()),
                    format!("{} ≤ {}", short_stat_name(i), stat_amount(i, max)),
                    SharedChipKey::StatMax(i),
                ));
            }
        }
        for &idx in &shared.req_sets {
            bar = bar.push(chip(
                Some(icon(20 + idx, 15).into()),
                format!("指定 {}", SETS[idx].1),
                SharedChipKey::ReqSet(idx),
            ));
        }
        for &idx in &shared.excl_sets {
            bar = bar.push(chip(
                Some(icon(20 + idx, 15).into()),
                format!("排除 {}", SETS[idx].1),
                SharedChipKey::ExclSet(idx),
            ));
        }
        for (slot, main) in shared.mains.iter().enumerate() {
            if let Some(idx) = *main {
                bar = bar.push(chip(
                    Some(slot_icon(slot + 3, 14).into()),
                    format!("{} {}", SLOTS[slot + 3], MAIN_NAMES[idx]),
                    SharedChipKey::Main(slot),
                ));
            }
        }
        if let Some(lv) = shared.artifact_level {
            bar = bar.push(chip(
                None,
                format!("神器 +{lv}"),
                SharedChipKey::ArtifactLevel,
            ));
        }
        if let Some(g) = shared.imprint_grade {
            let content = row![
                text("刻印").size(12).color(epic::TEXT),
                grade_icon_sized(g as usize, 13),
                text("×").size(12).color(epic::MUTED),
            ]
            .spacing(5)
            .align_y(Center);
            bar = bar.push(
                plain_button(content)
                    .padding([3, 8])
                    .on_press(msg(Command::RemoveCondition(SharedChipKey::ImprintGrade)))
                    .style(|_, status| epic::list_item_style(true, status)),
            );
        }

        // 「+ 条件」触发独立浮层弹层，绝不挤压主页面布局
        let is_open = self.fitting.batch.adding_condition;
        let add_trigger = plain_button(
            row![
                inline_svg(SVG_PLUS, 12, epic::GOLD),
                text("条件").size(12).color(epic::GOLD),
            ]
            .spacing(4)
            .align_y(Center),
        )
        .padding([4, 9])
        .on_press(msg(Command::SetAddCondition(!is_open)))
        .style(move |_, status| epic::list_item_style(is_open, status));

        let popover: Element<'_, Message> = Element::new(ConditionPopover::new(
            add_trigger,
            is_open,
            is_open.then(|| self.batch_condition_popover()),
            conditions::WIDTH,
        ));
        bar = bar.push(popover);

        if shared.has_any() {
            bar = bar.push(
                plain_button(text("重置").size(12).color(epic::MUTED))
                    .padding([4, 8])
                    .on_press(msg(Command::ResetShared))
                    .style(|_, status| epic::button_style(ButtonKind::Ghost, status)),
            );
        }

        container(
            row![bar.width(Length::Fill).wrap(), self.batch_search(compact)]
                .spacing(8)
                .align_y(Center),
        )
        .padding([4, 12])
        .width(Length::Fill)
        .style(epic::sidebar_style)
        .into()
    }

    fn batch_table_header(&self, compact: bool) -> Element<'_, Message> {
        let batch = &self.fitting.batch;
        let hero_width = if compact { 172 } else { 192 };
        let prio_active = batch.sort.is_none();

        let prio = hint(
            plain_button(
                container(
                    text("优先级")
                        .size(12)
                        .wrapping(text::Wrapping::None)
                        .color(if prio_active { epic::GOLD } else { epic::MUTED }),
                )
                .center_x(Length::Fill),
            )
            .padding([2, 0])
            .width(42)
            .on_press(msg(Command::ResetSort))
            .style(|_, status| epic::button_style(ButtonKind::Ghost, status)),
            "序号顺序即装备分配优先级（点击序号可直接输入，悬停左边缘可拖拽）",
        );

        // 与卡片内英雄名称/套装左边缘对齐（头像 36px + 间距 8px）
        let hero_col = container(text("英雄 / 套装").size(12).color(epic::MUTED))
            .padding(iced::Padding::ZERO.left(44.0))
            .width(hero_width);

        // 九项属性作为一个独立整体，每列严格居中且水平内边距为 0，与下方数值像素级对齐
        let mut stats_group = row![].spacing(4).align_y(Center).width(Length::Fill);
        for attr in STAT_ORDER {
            let sorted = batch.sort.filter(|(col, _)| *col == attr);
            let arrow = sorted
                .map(|(_, desc)| if desc { " ↓" } else { " ↑" })
                .unwrap_or("");
            let label = container(
                row![
                    stat_icon(attr, 14),
                    text(format!("{}{arrow}", short_stat_name(attr)))
                        .size(12)
                        .wrapping(text::Wrapping::None)
                        .color(if sorted.is_some() {
                            epic::GOLD
                        } else {
                            epic::MUTED
                        }),
                ]
                .spacing(3)
                .align_y(Center),
            )
            .center_x(Length::Fill);
            stats_group = stats_group.push(
                plain_button(label)
                    .padding([3, 0])
                    .width(batch_stat_width(attr))
                    .on_press(msg(Command::Sort(attr)))
                    .style(|_, status| epic::button_style(ButtonKind::Ghost, status)),
            );
        }

        // 与行内容共用相同的变动列和右侧操作区宽度。
        let line = row![
            row![prio, hero_col].spacing(8).align_y(Center),
            text("变动 / 借装")
                .size(12)
                .color(epic::MUTED)
                .align_x(Center)
                .width(CHANGE_WIDTH),
            stats_group,
            Space::new().width(10),
            Space::new().width(54),
        ]
        .align_y(Center);

        // iced::widget::container 的 layout 仅扣除 padding（不扣除 border），因此：
        // 左 26 = 卡片左内距 26；右 22 = DragCardList 预留 10px 滚动条槽 + 卡片右内距 12
        container(line)
            .padding(iced::Padding::new(2.0).left(26.0).right(22.0))
            .width(Length::Fill)
            .into()
    }

    /// 极简英雄宽卡片：三段分区（优先+英雄 | 属性整体居中 | 明显间距 | 锁图标 + ›）。
    fn batch_hero_card(&self, row: BatchRow, compact: bool) -> Element<'_, Message> {
        let BatchRow {
            prio,
            hero,
            shown,
            assume_reforge,
            gaps,
            changes,
            unmet,
        } = row;
        let batch = &self.fitting.batch;
        let skipped_reason = batch.skipped.get(&hero.id);
        let locked = batch.locked.contains(&hero.id);
        let hero_width = if compact { 172 } else { 192 };

        // Zone 1: 装备分配优先级序号（静止为干净纯文字，点击后仅当前行就地切为微型输入框）
        let prio_widget: Element<'_, Message> = if let Some((edit_id, draft)) = &batch.editing_prio
            && edit_id == &hero.id
        {
            text_input("", draft)
                .id(PRIO_INPUT_ID)
                .on_input(|v| msg(Command::PrioEditInput(v)))
                .on_submit(msg(Command::CommitPrioEdit))
                .align_x(Center)
                .style(epic::input_style)
                .size(13)
                .padding([3, 2])
                .width(42)
                .into()
        } else {
            let prio_color = if locked { epic::BLUE } else { epic::SUBTLE };
            plain_button(
                container(text(format!("{prio:02}")).size(13).color(prio_color))
                    .center_x(Length::Fill),
            )
            .padding([4, 0])
            .width(42)
            .on_press(msg(Command::StartPrioEdit(hero.id.clone(), prio)))
            .style(|_, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: hovered.then(|| epic::SURFACE_HI.into()),
                    border: iced::Border {
                        radius: 6.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            })
            .into()
        };

        // 直接复用原生圆形英雄头像（不套方形底框）
        let avatar = hero_avatar(&hero, 15);

        let mut set_row = row![].spacing(5).align_y(Center);
        if let Some(plan) = &shown {
            let mut count = 0;
            for name in &plan.sets {
                if let Some(idx) = SETS.iter().position(|s| s.1 == name) {
                    set_row = set_row.push(
                        row![
                            icon(20 + idx, 14),
                            text(SETS[idx].1)
                                .size(12)
                                .color(epic::MUTED)
                                .wrapping(text::Wrapping::None)
                        ]
                        .spacing(2)
                        .align_y(Center),
                    );
                    count += 1;
                }
            }
            if count == 0 {
                set_row = set_row.push(text("散件").size(12).color(epic::SUBTLE));
            }
        } else if skipped_reason.is_some() {
            set_row = set_row.push(text("无可用方案").size(12).color(epic::RED));
        } else {
            set_row = set_row.push(text("待生成").size(12).color(epic::SUBTLE));
        }

        let machine = self.fitting.machine_badge(&hero);
        let hero_info = container(
            row![
                avatar,
                column![
                    row![
                        text(hero.name.clone())
                            .size(14)
                            .font(title_font())
                            .color(epic::TEXT)
                            .wrapping(text::Wrapping::None),
                    ]
                    .extend(machine.map(|label| text(label).size(11).color(AMBER).into()))
                    .spacing(5)
                    .align_y(Center),
                    set_row,
                ]
                .spacing(3)
                .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Center)
            .width(Length::Fill),
        )
        .width(hero_width)
        .clip(true);

        let swaps: Element<'_, Message> =
            if let (Some((changed, borrowed)), Some(plan), Some(catalog)) =
                (changes, shown.clone(), self.fitting.catalog.as_deref())
            {
                let counts = row![
                    text(changed)
                        .size(13)
                        .font(title_font())
                        .color(if changed > 0 {
                            epic::GOLD
                        } else {
                            epic::SUBTLE
                        }),
                    text("/").size(12).color(epic::SUBTLE),
                    text(borrowed)
                        .size(13)
                        .font(title_font())
                        .color(if borrowed > 0 {
                            epic::BLUE
                        } else {
                            epic::SUBTLE
                        })
                ]
                .spacing(6)
                .align_y(Center);
                let hero_name = hero.name.clone();
                hover::preview(
                    container(counts).center_x(CHANGE_WIDTH).center_y(36),
                    move || {
                        let mut strip = row![].spacing(7);
                        for piece in &plan.pieces {
                            let projected =
                                assume_reforge.then(|| piece.reforged_preview()).flatten();
                            strip = strip.push(piece_face(
                                piece,
                                self.fitting.inventory.as_deref(),
                                catalog,
                                None,
                                projected.as_ref(),
                                None,
                                artwork,
                            ));
                        }
                        let summary = row![
                            text(hero_name.clone())
                                .size(14)
                                .font(title_font())
                                .wrapping(text::Wrapping::None)
                                .width(Length::Fill),
                            text(format!("变动 {changed} 件"))
                                .size(12)
                                .color(if changed > 0 {
                                    epic::GOLD
                                } else {
                                    epic::SUBTLE
                                }),
                            text(format!("其中借装 {borrowed} 件")).size(12).color(
                                if borrowed > 0 {
                                    epic::BLUE
                                } else {
                                    epic::SUBTLE
                                }
                            ),
                        ]
                        .spacing(9)
                        .align_y(Center);
                        column![summary, strip]
                            .spacing(9)
                            .width(6 * PIECE_FACE_WIDTH + 5 * 7)
                            .into()
                    },
                )
            } else {
                text("—")
                    .size(13)
                    .color(epic::SUBTLE)
                    .width(CHANGE_WIDTH)
                    .align_x(Center)
                    .into()
            };

        // Zone 2: 九项属性整体，每列严格居中对齐表头
        let mut stats_group = row![].spacing(4).align_y(Center).width(Length::Fill);
        for attr in STAT_ORDER {
            let cell: Element<'_, Message> = if let Some(plan) = &shown {
                let value = plan.stats[attr] + plan.overflow.amount(attr);
                let text_val = stat_amount(attr, value);
                if let Some(gap) = gaps[attr] {
                    let color = if gap.kind == GapKind::Overflow {
                        OVERFLOW_COLOR
                    } else {
                        epic::RED
                    };
                    let btn = plain_button(
                        text(text_val)
                            .size(14)
                            .font(title_font())
                            .color(color)
                            .width(Length::Fill)
                            .align_x(Center),
                    )
                    .padding([4, 0])
                    .width(batch_stat_width(attr))
                    .on_press(msg(Command::OpenRefine(hero.id.clone(), Some(attr))))
                    .style(move |_, status| button::Style {
                        background: (status == button::Status::Hovered)
                            .then(|| color.scale_alpha(0.12).into()),
                        border: iced::Border::default().rounded(6),
                        ..Default::default()
                    });
                    hint(btn, gap.tooltip_text(attr))
                } else {
                    let dim = (attr == 4 && value <= 20.0)
                        || (attr == 5 && value <= 155.0)
                        || (attr == 6 && value <= 10.0)
                        || (attr == 7 && value <= 10.0)
                        || (attr == 8 && value <= 3.1);
                    let num = text(text_val)
                        .size(14)
                        .color(if dim { epic::SUBTLE } else { epic::TEXT })
                        .width(batch_stat_width(attr))
                        .align_x(Center);
                    if dim {
                        num.into()
                    } else {
                        num.font(title_font()).into()
                    }
                }
            } else {
                text("—")
                    .size(14)
                    .color(epic::SUBTLE)
                    .width(batch_stat_width(attr))
                    .align_x(Center)
                    .into()
            };
            stats_group = stats_group.push(cell);
        }

        // Zone 3: 开锁 / 关锁图标（复用 ButtonKind::Info / Ghost，保持统一语义） + `›` 引导符
        let lock_btn = hint(
            plain_button(container(batch_lock_icon(locked, 20)).center(Length::Fill))
                .width(28)
                .height(28)
                .padding(0)
                .on_press(msg(Command::ToggleLock(hero.id)))
                .style(move |_, status| {
                    epic::button_style(
                        if locked {
                            ButtonKind::Info
                        } else {
                            ButtonKind::Ghost
                        },
                        status,
                    )
                }),
            if locked {
                "已锁定方案（点击解锁）"
            } else {
                "锁定方案（重新生成时保留）"
            },
        );

        let chevron = container(inline_svg(SVG_CHEVRON, 14, epic::SUBTLE)).center(18);
        let right_zone = row![lock_btn, chevron].spacing(8).align_y(Center).width(54);

        let main_row = row![
            row![prio_widget, hero_info].spacing(8).align_y(Center),
            swaps,
            stats_group,
            Space::new().width(10),
            right_zone,
        ]
        .align_y(Center);

        let card = container(main_row)
            .padding(iced::Padding::new(6.0).left(26.0).right(12.0))
            .width(Length::Fill)
            .style(move |_| container::Style {
                text_color: Some(epic::TEXT),
                background: Some(epic::SURFACE.into()),
                border: iced::Border {
                    color: if locked {
                        epic::BLUE.scale_alpha(0.45)
                    } else {
                        epic::BORDER
                    },
                    width: 1.0,
                    radius: epic::RADIUS_CARD.into(),
                },
                ..Default::default()
            });

        // 属性异常仅在对应单元格着色；跳过整行时以红条提示。
        let bar_color = if locked {
            Some(epic::BLUE)
        } else if unmet && skipped_reason.is_some() {
            Some(epic::RED)
        } else {
            None
        };
        if let Some(color) = bar_color {
            stack![
                card,
                container(
                    container(Space::new())
                        .width(3)
                        .height(Length::Fill)
                        .style(move |_| container::Style {
                            background: Some(color.into()),
                            border: iced::Border {
                                radius: 2.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        })
                )
                .padding(iced::Padding::new(9.0).left(5.0))
                .height(Length::Fill)
            ]
            .width(Length::Fill)
            .into()
        } else {
            card.into()
        }
    }

    // -----------------------------------------------------------------
    // 视图：个人精调弹层（紧凑 540px、无重复面板、100% 复用单人配件与条件组件）
    // -----------------------------------------------------------------

    pub(in super::super) fn gear_batch_refine(&self) -> Element<'_, Message> {
        let state = &self.fitting;
        let batch = &state.batch;
        let Some(hero) = state.current() else {
            return close_button(ButtonKind::Ghost).into();
        };
        let prio = batch
            .order
            .iter()
            .position(|id| id == &hero.id)
            .map_or(0, |i| i + 1);
        let nav_pos = batch.refine_nav.iter().position(|id| id == &hero.id);
        let nav_total = batch.refine_nav.len();

        let avatar = hero_avatar(hero, 16);

        let machine = state.machine_badge(hero);
        let mut header = row![
            avatar,
            column![
                row![
                    text(hero.name.clone()).size(16).font(title_font()),
                    text(format!("#{prio:02}")).size(12).color(epic::SUBTLE),
                ]
                .extend(machine.map(|label| text(label).size(11).color(AMBER).into()))
                .spacing(6)
                .align_y(Center),
                hero_traits(hero, 14, 4),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Center);

        if let Some(pos) = nav_pos
            && nav_total > 1
        {
            let pager = row![
                plain_button(container(text("‹").size(15)).center(Length::Fill))
                    .width(26)
                    .height(26)
                    .padding(0)
                    .on_press_maybe((pos > 0).then(|| msg(Command::StepRefine(-1))))
                    .style(|_, status| epic::button_style(ButtonKind::Secondary, status)),
                container(
                    text(format!("{} / {nav_total}", pos + 1))
                        .size(12)
                        .color(epic::MUTED)
                        .wrapping(text::Wrapping::None),
                )
                .padding([0, 6])
                .center_x(Length::Shrink),
                plain_button(container(text("›").size(15)).center(Length::Fill))
                    .width(26)
                    .height(26)
                    .padding(0)
                    .on_press_maybe((pos + 1 < nav_total).then(|| msg(Command::StepRefine(1))))
                    .style(|_, status| epic::button_style(ButtonKind::Secondary, status)),
            ]
            .spacing(3)
            .align_y(Center);
            header = header.push(pager);
        }

        header = header.push(close_button(ButtonKind::Ghost));

        let accessories_card = container(accessories(hero, state, false))
            .padding([6, 10])
            .width(Length::Fill)
            .style(|_| container::Style {
                text_color: Some(epic::TEXT),
                background: Some(epic::SURFACE.into()),
                border: iced::Border {
                    color: epic::BORDER,
                    width: 1.0,
                    radius: epic::RADIUS_CARD.into(),
                },
                ..Default::default()
            });

        let content = column![header, accessories_card, self.gear_conditions_for_refine(),]
            .spacing(10)
            .height(Length::Fill)
            .width(Length::Fill);

        let panel = container(content)
            .padding(18)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(epic::group_style);

        let Some(menu) = state.menu else {
            return panel.into();
        };
        let backdrop = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(action(Event::Menu(None)));
        let overlay = container(bonus_menu(menu, hero, state, false))
            .padding(iced::Padding::new(18.0).top(66.0).left(28.0));
        stack![panel, iced::widget::opaque(backdrop), overlay].into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::main_window::tests::test_renderer;
    use iced::advanced::renderer::Headless;
    use serde_json::json;

    fn sample_inventory() -> Arc<Inventory> {
        let slots = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"];
        let mains = [
            ("Attack", 500.),
            ("Health", 2700.),
            ("Defense", 300.),
            ("CriticalHitDamagePercent", 65.),
            ("AttackPercent", 60.),
            ("Speed", 40.),
        ];
        let mut items = Vec::new();
        for batch_idx in 0..3usize {
            let set_name = match batch_idx {
                0 => "SpeedSet",
                1 => "CounterSet",
                _ => "LifestealSet",
            };
            let owner = match batch_idx {
                0 => "c1192",
                1 => "c5089",
                _ => "",
            };
            for (slot_idx, slot) in slots.iter().enumerate() {
                let (main_type, main_val) = mains[slot_idx];
                let subs = match slot_idx {
                    3 => json!([
                        { "type": "Speed", "value": 10. + batch_idx as f64 * 2. },
                        { "type": "CriticalHitChancePercent", "value": 15. },
                        { "type": "AttackPercent", "value": 16. },
                        { "type": "HealthPercent", "value": 12. }
                    ]),
                    4 => json!([
                        { "type": "Speed", "value": 10. + batch_idx as f64 * 2. },
                        { "type": "CriticalHitChancePercent", "value": 15. },
                        { "type": "CriticalHitDamagePercent", "value": 18. },
                        { "type": "HealthPercent", "value": 14. }
                    ]),
                    5 => json!([
                        { "type": "CriticalHitChancePercent", "value": 15. },
                        { "type": "CriticalHitDamagePercent", "value": 18. },
                        { "type": "AttackPercent", "value": 16. },
                        { "type": "DefensePercent", "value": 14. }
                    ]),
                    _ => json!([
                        { "type": "Speed", "value": 10. + batch_idx as f64 * 2. },
                        { "type": "CriticalHitChancePercent", "value": 15. },
                        { "type": "CriticalHitDamagePercent", "value": 18. },
                        { "type": "AttackPercent", "value": 16. }
                    ]),
                };
                items.push(json!({
                    "id": format!("item-{batch_idx}-{slot_idx}"),
                    "ingameId": format!("ig-{batch_idx}-{slot_idx}"),
                    "gear": slot,
                    "set": set_name,
                    "rank": "Epic",
                    "level": 85,
                    "enhance": 15,
                    "equippedBy": owner,
                    "main": { "type": main_type, "value": main_val + batch_idx as f64 * 2. },
                    "substats": subs
                }));
            }
        }
        let doc = json!({
            "heroes": [
                { "id": "u1", "code": "c1192" },
                { "id": "u2", "code": "c5089" },
                { "id": "u3", "code": "c1161" }
            ],
            "items": items
        });
        Arc::new(
            Inventory::from_export(
                std::path::Path::new("batch-fixture.json"),
                &serde_json::to_vec(&doc).unwrap(),
                &doc,
            )
            .unwrap()
            .unwrap(),
        )
    }

    fn setup_batch_app() -> ShopBotApp {
        let mut app = ShopBotApp::default();
        app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
        app.fitting.inventory = Some(sample_inventory());
        app.fitting.hero = "c1192".into();
        app.fitting.sync_instance(None);
        app.fitting.load_pref_for_current();
        app
    }

    #[test]
    fn batch_preview_counts_live_owners_and_distinguishes_crit_gaps() {
        let mut app = setup_batch_app();
        let state = &mut app.fitting;
        let hero = state.batch_hero("c1192").unwrap();
        let mut goal = Goal::default();
        let mut plan = gear::solve(state.inventory.as_ref().unwrap(), &hero, &goal)
            .unwrap()
            .remove(0);
        plan.stats[4] = 100.;
        plan.overflow.crit_rate = 5.;
        plan.stats[5] = 310.;
        plan.overflow.crit_damage = 0.;
        let gaps = state.batch_hero_gaps(&hero, &goal, Some(&plan));
        assert_eq!(gaps[4].unwrap().kind, GapKind::Overflow);
        assert_eq!(gaps[4].unwrap().diff, 5.);
        assert!(gaps[5].is_none());
        plan.stats[5] = 350.;
        assert!(state.batch_hero_gaps(&hero, &goal, Some(&plan))[5].is_none());
        plan.overflow.crit_damage = 3.;
        let excess = state.batch_hero_gaps(&hero, &goal, Some(&plan))[5].unwrap();
        assert_eq!(excess.kind, GapKind::Overflow);
        assert_eq!(excess.diff, 3.);
        plan.stats[5] = 310.;
        plan.overflow.crit_damage = 0.;
        goal.minimum[5] = 300.;
        assert!(state.batch_hero_gaps(&hero, &goal, Some(&plan))[5].is_none());
        goal.minimum[5] = 320.;
        let gap = state.batch_hero_gaps(&hero, &goal, Some(&plan))[5].unwrap();
        assert_eq!(gap.kind, GapKind::Personal);
        assert_eq!(gap.diff, -10.);

        let inventory = Arc::make_mut(state.inventory.as_mut().unwrap());
        for (i, piece) in plan.pieces.iter().enumerate() {
            let live = inventory
                .items
                .iter_mut()
                .find(|p| p.id == piece.id && p.slot == piece.slot)
                .unwrap();
            live.owner = match i {
                0 => String::new(),
                1 => "c5089".to_owned(),
                _ => hero.id.clone(),
            };
        }
        state.batch.order.push(hero.id.clone());
        state.batch.results.insert(hero.id, Arc::new(plan));
        let (summary, rows) = state.batch_rows();
        assert_eq!(rows[0].changes, Some((2, 1)));
        assert_eq!((summary.changed, summary.borrowed), (2, 1));
        state.batch.search = "不匹配任何英雄".into();
        let (summary, rows) = state.batch_rows();
        assert!(rows.is_empty());
        assert_eq!((summary.changed, summary.borrowed), (2, 1));
    }

    #[test]
    fn locked_single_is_blocked_and_individual_refresh_keeps_other_edits_pending() {
        let mut app = setup_batch_app();
        let id = "c1192".to_owned();
        app.fitting.batch.active = true;
        app.fitting.batch.order = vec![id.clone(), "c5089".into()];
        app.fitting.batch.locked.insert(id.clone());
        let revision = app.fitting.revision;
        let _ = app.run_batch_solve_for(id.clone());
        assert_eq!(revision, app.fitting.revision);
        assert!(!app.fitting.running);
        assert!(app.fitting.batch.undo_stack.is_empty());
        app.fitting.batch.locked.clear();
        app.fitting
            .batch
            .pending_heroes
            .extend(app.fitting.batch.order.clone());
        let hero = app.fitting.batch_hero(&id).unwrap();
        let plan = gear::solve(
            app.fitting.inventory.as_ref().unwrap(),
            &hero,
            &Goal::default(),
        )
        .unwrap()
        .remove(0);
        app.fitting.running = true;
        let _ = app.gear_event(Event::BatchSingleReady(revision, id.clone(), Ok(plan)));
        assert!(!app.fitting.batch.pending_heroes.contains(&id));
        assert!(app.fitting.batch.needs_solve());
        let _ = app.gear_event(Event::Batch(Command::ToggleLock(id.clone())));
        assert!(app.fitting.batch.locked.contains(&id));
        let _ = app.gear_event(Event::Batch(Command::Undo));
        assert!(!app.fitting.batch.locked.contains(&id));
        assert!(app.fitting.batch.needs_solve());
    }

    #[test]
    fn batch_condition_draft_is_atomic_and_respects_individual_overrides() {
        let mut app = setup_batch_app();
        app.fitting.batch.active = true;
        let id = "c1192";
        app.fitting.batch.order = vec![id.to_owned()];
        app.fitting.batch.mark_override(id, OverrideField::Min(0));
        let before = app.fitting.revision;
        for cmd in [
            Command::SetAddCondition(true),
            Command::DraftValue(3, false, "220".into()),
            Command::DraftValue(3, true, "200".into()),
            Command::DraftKind(ConditionKind::Main),
            Command::ToggleDraft(OverrideField::MainStat(0), 5),
            Command::ToggleDraft(OverrideField::MainStat(1), 8),
            Command::ToggleDraft(OverrideField::MainStat(2), 3),
            Command::ToggleDraft(OverrideField::ReqSet, 3),
            Command::ToggleDraft(OverrideField::ReqSet, 13),
            Command::ToggleDraft(OverrideField::ReqSet, 4),
            Command::ToggleDraft(OverrideField::ExclSet, 3),
            Command::ToggleDraft(OverrideField::ExclSet, 8),
            Command::ToggleDraft(OverrideField::ArtifactLevel, 27),
            Command::ToggleDraft(OverrideField::ImprintGrade, 6),
            Command::ApplyDraftCondition,
        ] {
            let _ = app.gear_event(Event::Batch(cmd));
        }
        assert_eq!(app.fitting.revision, before);
        assert!(!app.fitting.batch.shared.has_any());
        let _ = app.gear_event(Event::Batch(Command::DraftValue(3, true, "250".into())));
        let _ = app.gear_event(Event::Batch(Command::ApplyDraftCondition));
        assert_eq!(app.fitting.revision, before + 1);
        assert!(app.fitting.batch.has_override(id, OverrideField::Min(0)));
        let goal = app.fitting.batch_effective_goal(id);
        assert_eq!((goal.minimum[3], goal.maximum[3]), (220., Some(250.)));
        assert_eq!(
            goal.main_stats,
            [5, 8, 3].map(|i| Some(gear::ATTRS[i].to_owned()))
        );
        assert_eq!(goal.sets, [SETS[3].0, SETS[13].0]);
        assert!(goal.excluded_sets.iter().any(|s| s == SETS[8].0));
        assert_eq!(goal.accessories.level, Some(27));
        assert_eq!(goal.imprint.unwrap().grade, 6);
        let _ = app.gear_event(Event::Batch(Command::Undo));
        assert!(!app.fitting.batch.shared.has_any());
    }

    #[test]
    fn invalid_batch_condition_keeps_history_and_revision() {
        let mut app = setup_batch_app();
        let before = app.fitting.revision;
        let history = app.fitting.batch.undo_stack.len();
        for key in [
            OverrideField::MainStat(2),
            OverrideField::ReqSet,
            OverrideField::ExclSet,
        ] {
            let _ = app.gear_event(Event::Batch(Command::ToggleDraft(key, usize::MAX)));
        }
        assert_eq!(app.fitting.revision, before);
        assert_eq!(app.fitting.batch.undo_stack.len(), history);
    }

    struct DragScrollHarness {
        root: Element<'static, Message>,
        tree: iced::advanced::widget::Tree,
        node: iced::advanced::layout::Node,
        renderer: iced::Renderer,
        size: Size,
        top_y: f32,
        view_h: f32,
        max_scroll: f32,
        now: Instant,
    }

    struct ApplyDelta(f32);
    impl iced::advanced::widget::operation::Operation for ApplyDelta {
        fn traverse(
            &mut self,
            operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::operation::Operation),
        ) {
            operate(self);
        }
        fn scrollable(
            &mut self,
            id: Option<&iced::advanced::widget::Id>,
            bounds: iced::Rectangle,
            content: iced::Rectangle,
            _: Vector,
            state: &mut dyn iced::advanced::widget::operation::scrollable::Scrollable,
        ) {
            if id == Some(&iced::advanced::widget::Id::new(BATCH_LIST_ID)) {
                state.scroll_by(
                    iced::advanced::widget::operation::scrollable::AbsoluteOffset {
                        x: 0.0,
                        y: self.0,
                    },
                    bounds,
                    content,
                );
            }
        }
    }

    impl DragScrollHarness {
        fn new(top_y: f32, view_h: f32) -> Self {
            let count = 20;
            let card_h = 100.0_f32;
            let spacing = CARD_GAP;
            let size = Size::new(520., (top_y + view_h + 60.0).max(480.));
            let list = Element::new(DragCardList::new(
                (0..count)
                    .map(|i| {
                        container(text(format!("hero-{i}")).size(12))
                            .height(card_h)
                            .width(Length::Fill)
                            .into()
                    })
                    .collect(),
                (0..count).map(|i| format!("id-{i}")).collect(),
                true,
                false,
            ));
            let mut root: Element<'static, Message> = iced::widget::column![
                iced::widget::space().height(Length::Fixed(top_y)),
                scrollable(list)
                    .id(BATCH_LIST_ID)
                    .direction(scrollable::Direction::Vertical(slim_scrollbar()))
                    .height(Length::Fixed(view_h)),
            ]
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height))
            .into();
            let mut tree = iced::advanced::widget::Tree::new(&root);
            let renderer = test_renderer();
            let limits = iced::advanced::layout::Limits::new(Size::ZERO, size);
            let node = root.as_widget_mut().layout(&mut tree, &renderer, &limits);
            Self {
                root,
                tree,
                node,
                renderer,
                size,
                top_y,
                view_h,
                max_scroll: count as f32 * (card_h + spacing) - view_h,
                now: Instant::now(),
            }
        }

        fn relayout(&mut self) {
            let limits = iced::advanced::layout::Limits::new(Size::ZERO, self.size);
            self.node = self
                .root
                .as_widget_mut()
                .layout(&mut self.tree, &self.renderer, &limits);
        }

        fn event(&mut self, ev: &iced::Event, screen_cursor: Point) -> Vec<Message> {
            let mut out = Vec::new();
            {
                let mut shell = iced::advanced::Shell::new(&mut out);
                self.root.as_widget_mut().update(
                    &mut self.tree,
                    ev,
                    iced::advanced::Layout::new(&self.node),
                    mouse::Cursor::Available(screen_cursor),
                    &self.renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut shell,
                    &iced::Rectangle::with_size(self.size),
                );
            }
            let mut delta = 0.0_f32;
            out.retain(|m| match m {
                Message::Gear(Event::Batch(Command::AutoScroll(v))) => {
                    delta += v;
                    false
                }
                _ => true,
            });
            if delta.abs() > 0.0 {
                self.root.as_widget_mut().operate(
                    &mut self.tree,
                    iced::advanced::Layout::new(&self.node),
                    &self.renderer,
                    &mut ApplyDelta(delta),
                );
            }
            out
        }

        fn frame(&mut self, screen_cursor: Point) -> Vec<Message> {
            self.now += Duration::from_millis(16);
            let mut msgs = self.event(
                &iced::Event::Mouse(mouse::Event::CursorMoved {
                    position: screen_cursor,
                }),
                screen_cursor,
            );
            msgs.extend(self.event(
                &iced::Event::Window(window::Event::RedrawRequested(self.now)),
                screen_cursor,
            ));
            msgs
        }

        fn press(&mut self, screen_cursor: Point) {
            self.event(
                &iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                screen_cursor,
            );
        }

        fn release(&mut self, screen_cursor: Point) -> Vec<Message> {
            let msgs = self.event(
                &iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                screen_cursor,
            );
            self.relayout();
            msgs
        }
    }

    fn reorders(msgs: Vec<Message>) -> Vec<(String, usize)> {
        msgs.into_iter()
            .filter_map(|m| match m {
                Message::Gear(Event::Batch(Command::ReorderHero(id, target))) => Some((id, target)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn drag_autoscroll_reaches_bottom_and_top_past_viewport_edges() {
        // 场景 A：列表上方有 260px 顶栏，按住第 1 张卡向下拖出列表下边界，自动滚动必须到底并把首卡移到最后。
        let mut h = DragScrollHarness::new(260.0, 340.0);
        h.press(Point::new(120., 290.));
        for i in 1..=10 {
            h.frame(Point::new(120., 290. + i as f32 * 14.));
        }
        let outside_bottom = 260.0 + 340.0 + 30.0;
        for _ in 0..300 {
            h.frame(Point::new(120., outside_bottom));
        }
        let bottom = reorders(h.release(Point::new(120., outside_bottom)));
        assert_eq!(
            bottom,
            vec![("id-0".to_owned(), 19)],
            "向下越界拖拽必须滚到底并把第 1 张移到第 20 位"
        );

        // 场景 B：列表已经在底部，按住末张卡向上拖出列表上边界，自动滚动必须回到顶部并把末卡移到首位。
        // 重新建一个滚到底部的环境，按下最后一卡（内容 y=2014..2114，屏幕 y = 2014 - max_scroll + 260）。
        let mut h2 = DragScrollHarness::new(260.0, 340.0);
        // 先滚到底部
        h2.root.as_widget_mut().operate(
            &mut h2.tree,
            iced::advanced::Layout::new(&h2.node),
            &h2.renderer,
            &mut ApplyDelta(h2.max_scroll),
        );
        h2.relayout();
        let last_screen_y = 19.0 * 106.0 - h2.max_scroll + h2.top_y + 50.0;
        assert!(last_screen_y > h2.top_y && last_screen_y < h2.top_y + h2.view_h);
        h2.press(Point::new(120., last_screen_y));
        for i in 1..=10 {
            h2.frame(Point::new(120., last_screen_y - i as f32 * 14.));
        }
        let outside_top = 260.0 - 30.0;
        for _ in 0..300 {
            h2.frame(Point::new(120., outside_top));
        }
        let top = reorders(h2.release(Point::new(120., outside_top)));
        assert_eq!(
            top,
            vec![("id-19".to_owned(), 0)],
            "向上越界拖拽必须回到顶部并把末卡移到第 1 位"
        );

        // 场景 C：列表紧贴窗口顶部（top_y = 0）时向下拖动同样能到底。
        let mut h3 = DragScrollHarness::new(0.0, 300.0);
        h3.press(Point::new(120., 30.));
        for i in 1..=10 {
            h3.frame(Point::new(120., 30. + i as f32 * 14.));
        }
        for _ in 0..300 {
            h3.frame(Point::new(120., 300.0 - 8.0)); // 仍在框内，仅贴近边缘
        }
        let bottom_inset = reorders(h3.release(Point::new(120., 292.0)));
        assert_eq!(
            bottom_inset,
            vec![("id-0".to_owned(), 19)],
            "光标停在底边边缘区内也应自动滚到底"
        );
    }

    #[test]
    fn batch_changes_invalidate_pending_results_and_restore_dirty_state() {
        let mut app = setup_batch_app();
        app.fitting.batch.active = true;
        app.fitting.batch.order = vec!["c1192".into(), "c5089".into()];
        app.fitting.batch.dirty = true;
        let revision = app.fitting.revision;
        let _ = app.batch_event(Command::SetTri(TriField::Borrow, true));
        assert_ne!(app.fitting.revision, revision);
        let _ = app.batch_event(Command::Undo);
        assert!(app.fitting.batch.dirty);
        app.fitting.applied = Some(Goal::default());
        app.fitting.batch.selected_hero = Some("c5089".into());
        let _ = app.batch_event(Command::Exit);
        assert_eq!(app.fitting.hero, "c5089");
        assert!(app.fitting.applied.is_none());
    }

    #[test]
    fn pref_write_failure_reverts_the_visible_goal_without_overwriting_disk() {
        let mut app = setup_batch_app();
        let path = std::env::temp_dir().join(format!(
            "e7-pref-write-failure-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, b"{").unwrap();
        app.fitting.prefs = gear::prefs::HeroPrefStore::load_from(path.clone());
        let _ = app.gear_event(Event::Minimum(3, "247".into()));
        assert!(app.fitting.inputs[3].is_empty());
        assert_eq!(app.fitting.hero_pref("c1192", None).minimum[3], 0.);
        assert_eq!(std::fs::read(&path).unwrap(), b"{");
        assert!(
            app.fitting
                .notices
                .iter()
                .any(|n| n.kind == Notice::Failure)
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn single_and_batch_share_prefs_silent_undo_and_hold_reset_all() {
        let mut app = setup_batch_app();

        let _ = app.gear_event(Event::Minimum(3, "215".into()));
        assert_eq!(app.fitting.hero_pref("c1192", None).minimum[3], 215.);

        let _ = app.gear_event(Event::Hero("c5089".into()));
        assert!(app.fitting.inputs[3].is_empty());
        let _ = app.gear_event(Event::Hero("c1192".into()));
        assert_eq!(app.fitting.inputs[3], "215");

        app.fitting.batch.active = true;
        app.fitting.batch.order = vec!["c1192".into(), "c5089".into()];
        let _ = app.gear_event(Event::Batch(Command::SetTri(TriField::Borrow, true)));
        assert_eq!(app.fitting.batch.shared.borrow, TriState::On);

        let _ = app.gear_event(Event::Batch(Command::SetAddCondition(true)));
        let _ = app.gear_event(Event::Batch(Command::DraftValue(3, false, "200".into())));
        let _ = app.gear_event(Event::Batch(Command::ApplyDraftCondition));
        assert_eq!(app.fitting.batch_effective_goal("c1192").minimum[3], 200.);
        assert_eq!(app.fitting.batch_effective_goal("c5089").minimum[3], 200.);

        let _ = app.gear_event(Event::Batch(Command::OpenRefine("c5089".into(), Some(3))));
        assert_eq!(app.panel, Some(Panel::BatchRefine));
        let _ = app.gear_event(Event::Minimum(3, "265".into()));
        assert_eq!(app.fitting.batch_effective_goal("c5089").minimum[3], 265.);
        assert_eq!(app.fitting.hero_pref("c5089", None).minimum[3], 265.);

        // 单步静默撤销，不弹提示
        let notices_before = app.fitting.notices.len();
        let _ = app.gear_event(Event::Batch(Command::Undo));
        assert_eq!(app.fitting.hero_pref("c5089", None).minimum[3], 0.);
        assert_eq!(app.fitting.notices.len(), notices_before);

        // 长按一键重置全部历史步骤
        assert!(!app.fitting.batch.undo_stack.is_empty());
        let _ = app.gear_event(Event::Batch(Command::ResetAllUndo));
        assert!(app.fitting.batch.undo_stack.is_empty());
        assert_eq!(app.fitting.batch.shared.borrow, TriState::Each);
        assert_eq!(app.fitting.batch.shared.stat_min[3], None);
    }

    #[test]
    fn later_single_edit_cannot_be_rolled_back_by_last_batch() {
        let mut app = setup_batch_app();
        app.fitting.batch.active = true;
        let _ = app.gear_event(Event::Batch(Command::SetTri(TriField::Borrow, true)));
        assert!(!app.fitting.batch.undo_stack.is_empty());
        let _ = app.gear_event(Event::Batch(Command::Exit));
        let _ = app.gear_event(Event::Minimum(3, "247".into()));
        let _ = app.gear_event(Event::Batch(Command::ResetAllUndo));
        assert_eq!(app.fitting.hero_pref("c1192", None).minimum[3], 247.);
    }

    #[test]
    fn sort_filter_and_drag_reorder_preserve_consistency() {
        let mut app = setup_batch_app();
        app.fitting.batch.active = true;
        app.fitting.batch.order = vec!["c1192".into(), "c5089".into(), "c1161".into()];

        let make_plan = |spd: f64| Build {
            stats: [3500., 14000., 1100., spd, 100., 260., 20., 10., 3.],
            overflow: Default::default(),
            accessories: Default::default(),
            imprint: None,
            score: 88.,
            score_detail: String::new(),
            sets: vec!["速度".into()],
            pieces: vec![],
            approximate: false,
        };
        app.fitting
            .batch
            .results
            .insert("c1192".into(), Arc::new(make_plan(212.)));
        app.fitting
            .batch
            .results
            .insert("c5089".into(), Arc::new(make_plan(267.)));
        app.fitting
            .batch
            .results
            .insert("c1161".into(), Arc::new(make_plan(185.)));

        let _ = app.gear_event(Event::Hero("c5089".into()));
        let _ = app.gear_event(Event::Minimum(3, "270".into()));
        let _ = app.gear_event(Event::Hero("c1161".into()));
        let _ = app.gear_event(Event::Minimum(3, "190".into()));

        let _ = app.gear_event(Event::Batch(Command::Sort(3)));
        let visible = app.fitting.batch_visible_entries();
        assert_eq!(
            visible,
            vec![
                (2, "c5089".to_owned()),
                (1, "c1192".to_owned()),
                (3, "c1161".to_owned()),
            ]
        );
        assert_eq!(app.fitting.batch.order, vec!["c1192", "c5089", "c1161"]);

        let _ = app.gear_event(Event::Batch(Command::Filter(FilterMode::Unmet)));
        let _ = app.gear_event(Event::Batch(Command::OpenRefine("c5089".into(), Some(3))));
        assert_eq!(app.fitting.batch.refine_nav, vec!["c5089", "c1161"]);
        let _ = app.gear_event(Event::Batch(Command::StepRefine(1)));
        assert_eq!(app.fitting.batch.refine_hero.as_deref(), Some("c1161"));

        let _ = app.gear_event(Event::Batch(Command::Filter(FilterMode::All)));
        let _ = app.gear_event(Event::Batch(Command::ResetSort));
        let _ = app.gear_event(Event::Batch(Command::ReorderHero("c1161".into(), 0)));
        assert_eq!(app.fitting.batch.order, vec!["c1161", "c1192", "c5089"]);

        // 点击序号直接输入调序 + 输入相同序号不产生无效撤回记录
        let undo_before = app.fitting.batch.undo_stack.len();
        let _ = app.gear_event(Event::Batch(Command::StartPrioEdit("c5089".into(), 3)));
        let _ = app.gear_event(Event::Batch(Command::PrioEditInput("3".into())));
        let _ = app.gear_event(Event::Batch(Command::CommitPrioEdit));
        assert_eq!(app.fitting.batch.order, vec!["c1161", "c1192", "c5089"]);
        assert_eq!(app.fitting.batch.undo_stack.len(), undo_before);

        let _ = app.gear_event(Event::Batch(Command::StartPrioEdit("c5089".into(), 3)));
        let _ = app.gear_event(Event::Batch(Command::PrioEditInput("1".into())));
        let _ = app.gear_event(Event::Batch(Command::CommitPrioEdit));
        assert_eq!(app.fitting.batch.order, vec!["c5089", "c1161", "c1192"]);
        assert_eq!(app.fitting.batch.undo_stack.len(), undo_before + 1);

        // 从批量页点击「名单」时默认仅展示已选英雄且严格按优先级排序
        let _ = app.gear_event(Event::Batch(Command::OpenPicker));
        assert!(app.fitting.picker.batch);
        assert!(app.fitting.picker.only_selected);
        let picked_ids: Vec<String> = app
            .compute_picker_results()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(picked_ids, vec!["c5089", "c1161", "c1192"]);
    }

    #[test]
    fn locked_plan_is_preserved_and_single_solve_respects_reserved_gear() {
        let catalog = Catalog::embedded().unwrap();
        let inventory = sample_inventory();
        let mut req = gear::roster::Request {
            scope: gear::roster::Scope::Listed,
            priority: vec!["c1192".into(), "c5089".into()],
            pool_selected: true,
            respect_goal_flags: true,
            ..Default::default()
        };
        let first = req.run(&catalog, &inventory).unwrap();
        assert_eq!(first.assigned.len(), 2);
        let locked_plan = first.assigned[0].plan.clone();
        let locked_ids: HashSet<String> = locked_plan.pieces.iter().map(|p| p.id.clone()).collect();

        req.locked_plans.insert("c1192".into(), locked_plan);
        let second = req.run(&catalog, &inventory).unwrap();
        let a = second.assigned.iter().find(|e| e.hero == "c1192").unwrap();
        let b = second.assigned.iter().find(|e| e.hero == "c5089").unwrap();
        let a_ids: HashSet<String> = a.plan.pieces.iter().map(|p| p.id.clone()).collect();
        let b_ids: HashSet<String> = b.plan.pieces.iter().map(|p| p.id.clone()).collect();
        assert_eq!(a_ids, locked_ids);
        req.locked_plans.insert("c5089".into(), a.plan.clone());
        assert!(req.run(&catalog, &inventory).unwrap_err().contains("重复"));
        req.locked_plans.get_mut("c5089").unwrap().pieces[0].id = "missing".into();
        assert!(req.run(&catalog, &inventory).unwrap_err().contains("失效"));
        assert!(a_ids.is_disjoint(&b_ids));

        let batch_heroes = vec![
            catalog.heroes["c1192"].clone(),
            catalog.heroes["c5089"].clone(),
        ];
        let single = gear::roster::solve_single_in_batch(
            &inventory,
            &catalog.heroes["c5089"],
            &Goal::default(),
            &batch_heroes,
            &a_ids,
            true,
        )
        .unwrap();
        let single_ids: HashSet<String> = single.pieces.iter().map(|p| p.id.clone()).collect();
        assert_eq!(single_ids.len(), 6);
        assert!(single_ids.is_disjoint(&a_ids));
    }

    #[test]
    fn batch_page_renders_centered_stats_popover_and_toggles() {
        use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
        platform::install_cjk_font();
        let mut renderer = test_renderer();
        let mut app = setup_batch_app();
        let catalog = app.fitting.catalog.clone().unwrap();
        let inventory = app.fitting.inventory.clone().unwrap();

        let req = gear::roster::Request {
            scope: gear::roster::Scope::Listed,
            priority: vec!["c1192".into(), "c5089".into(), "c1161".into()],
            pool_selected: true,
            respect_goal_flags: true,
            ..Default::default()
        };
        let report = req.run(&catalog, &inventory).unwrap();
        app.fitting.batch.active = true;
        app.fitting.batch.order = vec!["c1192".into(), "c5089".into(), "c1161".into()];
        app.fitting.batch.locked.insert("c1192".into());
        app.fitting
            .batch
            .push_undo("示例撤回", app.fitting.prefs.snapshot());
        app.fitting.source = Some(Source::library());
        for entry in report.assigned {
            app.fitting
                .batch
                .results
                .insert(entry.hero, Arc::new(entry.plan));
        }
        let cur_spd = app.fitting.batch.results["c5089"].stats[3];
        let _ = app.gear_event(Event::Hero("c5089".into()));
        let _ = app.gear_event(Event::Minimum(
            3,
            format!("{}", (cur_spd + 5.).round() as u32),
        ));

        let mut draw_view =
            |mut element: Element<'_, Message>, size: Size, hover_at: Option<Point>, name: &str| {
                let mut tree = Tree::new(element.as_widget());
                let node = element.as_widget_mut().layout(
                    &mut tree,
                    &renderer,
                    &layout::Limits::new(Size::ZERO, size),
                );
                let bounds = node.bounds();
                assert!(
                    bounds.width <= size.width + 0.5 && bounds.height <= size.height + 0.5,
                    "{name}: overflowed {bounds:?} > {size:?}"
                );
                let viewport = iced::Rectangle::with_size(size);
                let mut messages = Vec::new();
                let cursor = hover_at.map_or(
                    iced::mouse::Cursor::Unavailable,
                    iced::mouse::Cursor::Available,
                );
                if let Some(pos) = hover_at {
                    element.as_widget_mut().update(
                        &mut tree,
                        &iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: pos }),
                        Layout::new(&node),
                        cursor,
                        &renderer,
                        &mut iced::advanced::clipboard::Null,
                        &mut iced::advanced::Shell::new(&mut messages),
                        &viewport,
                    );
                }
                element.as_widget_mut().update(
                    &mut tree,
                    &iced::Event::Window(iced::window::Event::RedrawRequested(
                        std::time::Instant::now(),
                    )),
                    Layout::new(&node),
                    cursor,
                    &renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut iced::advanced::Shell::new(&mut messages),
                    &viewport,
                );
                renderer.reset(viewport);
                element.as_widget().draw(
                    &tree,
                    &mut renderer,
                    &epic::app_theme(),
                    &Default::default(),
                    Layout::new(&node),
                    cursor,
                    &viewport,
                );
                if let Some(mut ov) = element.as_widget_mut().overlay(
                    &mut tree,
                    Layout::new(&node),
                    &renderer,
                    &viewport,
                    Vector::ZERO,
                ) {
                    let ov_node = ov.as_overlay_mut().layout(&renderer, size);
                    ov.as_overlay().draw(
                        &mut renderer,
                        &epic::app_theme(),
                        &Default::default(),
                        Layout::new(&ov_node),
                        cursor,
                    );
                }
                let pixels = renderer.screenshot(
                    Size::new(size.width as u32, size.height as u32),
                    1.,
                    epic::BG,
                );
                if let Some(dir) = std::env::var_os("E7_BATCH_RENDER_DIR") {
                    let path = std::path::PathBuf::from(dir).join(format!("{name}.png"));
                    let _ = std::fs::create_dir_all(path.parent().unwrap());
                    ::image::RgbaImage::from_raw(size.width as u32, size.height as u32, pixels)
                        .unwrap()
                        .save(&path)
                        .unwrap();
                }
            };

        let check_alignment = |element: &mut Element<'_, Message>,
                               renderer: &iced::Renderer,
                               size: Size,
                               tag: &str| {
            let mut tree = Tree::new(element.as_widget());
            let node = element.as_widget_mut().layout(
                &mut tree,
                renderer,
                &layout::Limits::new(Size::ZERO, size),
            );
            // batch_page -> column![top_bar, shared_bar, header, list]
            let header_row = &node.children()[2].children()[0];
            let list_node = &node.children()[3];
            let first_card_wrap = &list_node.children()[0].children()[0];
            // card 可能是 stack![container(main_row), bar] 或直接 container(main_row)
            let card_row = if first_card_wrap.children().len() == 2 {
                &first_card_wrap.children()[0].children()[0]
            } else {
                &first_card_wrap.children()[0]
            };
            let h_stats = header_row.children()[2].children();
            let c_stats = card_row.children()[2].children();
            assert_eq!(h_stats.len(), 9, "{tag}: header stats count");
            assert_eq!(c_stats.len(), 9, "{tag}: card stats count");
            for (i, (h, c)) in h_stats.iter().zip(c_stats.iter()).enumerate() {
                let hc = h.bounds().center_x();
                let cc = c.bounds().center_x();
                assert!(
                    (hc - cc).abs() < 0.5,
                    "{tag}: col {i} center mismatch header={hc:.2} card={cc:.2}"
                );
            }
            let h_name_x = header_row.children()[0].children()[1].children()[0]
                .bounds()
                .x;
            let c_name_x = card_row.children()[0].children()[1].children()[0].children()[1]
                .bounds()
                .x;
            assert!(
                (h_name_x - c_name_x).abs() < 0.5,
                "{tag}: hero header x={h_name_x:.2} != hero name x={c_name_x:.2}"
            );
        };

        let page_size = Size::new(1176., 690.);
        {
            let align_renderer = test_renderer();
            let mut page = app.batch_page(page_size);
            check_alignment(&mut page, &align_renderer, page_size, "3rows");
        }
        draw_view(
            app.gear_layout(page_size),
            page_size,
            Some(Point::new(32., 246.)),
            "batch-v6-main",
        );

        draw_view(
            app.gear_layout(page_size),
            page_size,
            Some(Point::new(309., 185.)),
            "batch-equipment-hover",
        );
        draw_view(
            app.gear_layout(page_size),
            page_size,
            Some(Point::new(654., 185.)),
            "batch-gap-hover",
        );
        draw_view(
            app.gear_layout(Size::new(960., 600.)),
            Size::new(960., 600.),
            None,
            "batch-compact",
        );
        // 16 人列表（触发悬浮滚动条 + 验证所有 9 列仍严格对齐居中 + 验证单行属性着色与蓝色锁定竖条）
        let extra: Vec<String> = catalog
            .heroes
            .keys()
            .filter(|id| !app.fitting.batch.order.contains(id))
            .take(13)
            .cloned()
            .collect();
        app.fitting.batch.order.extend(extra);
        let plan_template = app.fitting.batch.results["c1192"].clone();
        for id in app.fitting.batch.order.clone() {
            app.fitting
                .batch
                .results
                .entry(id)
                .or_insert_with(|| plan_template.clone());
        }
        {
            let align_renderer = test_renderer();
            let mut page = app.batch_page(page_size);
            check_alignment(&mut page, &align_renderer, page_size, "16rows-scroll");
        }
        draw_view(
            app.gear_layout(page_size),
            page_size,
            Some(Point::new(32., 246.)),
            "batch-v7-scroll16",
        );

        // 验证点击序号后仅当前行变为微型输入框，其余行保持纯净数字
        let _ = app.gear_event(Event::Batch(Command::StartPrioEdit("c5089".into(), 2)));
        draw_view(
            app.gear_layout(page_size),
            page_size,
            None,
            "batch-v7-prio-edit",
        );
        let _ = app.gear_event(Event::Batch(Command::CancelPrioEdit));

        // 顺带离屏核验伤害计算页「还原状态」默认框与「机制」主题绿边框
        app.fitting.batch.active = false;
        app.fitting.hero = "c1189".into();
        let _ = app.gear_event(Event::Range(range::Edit::Show(true)));
        draw_view(
            app.gear_conditions(false),
            Size::new(460., 540.),
            None,
            "range-reset-idle",
        );
        let _ = app.gear_event(Event::Range(range::Edit::Stunned));
        assert!(app.fitting.range.has_custom_fight());
        draw_view(
            app.gear_conditions(false),
            Size::new(460., 540.),
            None,
            "range-reset-ready",
        );
        let _ = app.gear_event(Event::Range(range::Edit::ResetFight));
        assert!(!app.fitting.range.has_custom_fight());
        app.fitting.batch.active = true;

        // 打开「优先顺序」下拉并模拟鼠标悬停在弹层内部空白上，验证：
        // 1. 选中文字清晰可见；2. overlay.mouse_interaction 返回 Idle/Pointer，阻止 Tooltip 穿透。
        {
            let mut page = app.batch_page(page_size);
            let mut tree = Tree::new(page.as_widget());
            let node = page.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, page_size),
            );
            let sort_bounds = Layout::new(&node)
                .children()
                .nth(1)
                .unwrap()
                .children()
                .next()
                .unwrap()
                .children()
                .last()
                .unwrap()
                .children()
                .last()
                .unwrap()
                .bounds();
            let click_pos = sort_bounds.center();
            let viewport = iced::Rectangle::with_size(page_size);
            let mut messages = Vec::new();
            page.as_widget_mut().update(
                &mut tree,
                &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
                Layout::new(&node),
                iced::mouse::Cursor::Available(click_pos),
                &renderer,
                &mut iced::advanced::clipboard::Null,
                &mut iced::advanced::Shell::new(&mut messages),
                &viewport,
            );
            renderer.reset(viewport);
            page.as_widget().draw(
                &tree,
                &mut renderer,
                &epic::app_theme(),
                &Default::default(),
                Layout::new(&node),
                iced::mouse::Cursor::Unavailable,
                &viewport,
            );
            let mut ov = page
                .as_widget_mut()
                .overlay(
                    &mut tree,
                    Layout::new(&node),
                    &renderer,
                    &viewport,
                    Vector::ZERO,
                )
                .expect("sort popup should open");
            let ov_node = ov.as_overlay_mut().layout(&renderer, page_size);
            // overlay::Nested/Group 可能包裹真实 Menu 节点，取最内层非全屏的菜单矩形
            let mut menu_node = &ov_node;
            while menu_node.bounds().width >= page_size.width - 1.0
                && !menu_node.children().is_empty()
            {
                menu_node = &menu_node.children()[0];
            }
            let menu_bounds = menu_node.bounds();
            // 鼠标位于弹层内部（即使在非按钮边缘空白）也必须返回非 None，屏蔽背后 Tooltip/悬停
            let interaction = ov.as_overlay().mouse_interaction(
                Layout::new(&ov_node),
                iced::mouse::Cursor::Available(Point::new(
                    menu_bounds.x + 2.0,
                    menu_bounds.y + 2.0,
                )),
                &renderer,
            );
            assert_ne!(
                interaction,
                iced::mouse::Interaction::None,
                "popup overlay must swallow cursor over empty space inside menu ({menu_bounds:?})"
            );
            // 推进两帧 RedrawRequested 让 motion::menu 完成展开，再截图核验菜单文字与底色
            let t0 = std::time::Instant::now();
            ov.as_overlay_mut().update(
                &iced::Event::Window(iced::window::Event::RedrawRequested(t0)),
                Layout::new(&ov_node),
                iced::mouse::Cursor::Available(menu_bounds.center()),
                &renderer,
                &mut iced::advanced::clipboard::Null,
                &mut iced::advanced::Shell::new(&mut messages),
            );
            ov.as_overlay_mut().update(
                &iced::Event::Window(iced::window::Event::RedrawRequested(
                    t0 + std::time::Duration::from_millis(250),
                )),
                Layout::new(&ov_node),
                iced::mouse::Cursor::Available(menu_bounds.center()),
                &renderer,
                &mut iced::advanced::clipboard::Null,
                &mut iced::advanced::Shell::new(&mut messages),
            );
            ov.as_overlay().draw(
                &mut renderer,
                &epic::app_theme(),
                &Default::default(),
                Layout::new(&ov_node),
                iced::mouse::Cursor::Available(menu_bounds.center()),
            );
            if let Some(dir) = std::env::var_os("E7_BATCH_RENDER_DIR") {
                let pixels = renderer.screenshot(
                    Size::new(page_size.width as u32, page_size.height as u32),
                    1.,
                    epic::BG,
                );
                let path = std::path::PathBuf::from(dir).join("batch-v6-sort-menu.png");
                let _ = std::fs::create_dir_all(path.parent().unwrap());
                ::image::RgbaImage::from_raw(
                    page_size.width as u32,
                    page_size.height as u32,
                    pixels,
                )
                .unwrap()
                .save(&path)
                .unwrap();
            }
        }
    }

    #[test]
    fn refine_invalid_input_skips_undo_and_roster_edit_prunes_stale_state() {
        let mut app = setup_batch_app();
        app.fitting.batch.active = true;
        app.fitting.batch.order = vec!["c1192".into(), "c5089".into()];
        let _ = app.gear_event(Event::Batch(Command::OpenRefine("c1192".into(), None)));
        let before = app.fitting.batch.undo_stack.len();

        // 非数字输入被拒绝时，不得向撤销栈写入空步骤
        let _ = app.gear_event(Event::Minimum(3, "240abc".into()));
        assert_eq!(app.fitting.batch.undo_stack.len(), before);

        // 合法输入才会记录一步撤销
        let _ = app.gear_event(Event::Minimum(3, "240".into()));
        assert_eq!(app.fitting.batch.undo_stack.len(), before + 1);
        assert!(app.fitting.batch.pending_heroes.contains("c1192"));
        assert!(app.fitting.batch.personal_overrides.contains_key("c1192"));

        // 调整名单移除 c1192 后，应清理其残留覆写、待重算与序号编辑态
        app.fitting.batch.editing_prio = Some(("c1192".into(), "1".into()));
        app.fitting.running = true; // 阻止后台求解抢清状态，专门核验 enter_batch_with_ids 清理逻辑
        let _ = app.enter_batch_with_ids(vec!["c5089".into()]);
        assert!(!app.fitting.batch.personal_overrides.contains_key("c1192"));
        assert!(!app.fitting.batch.pending_heroes.contains("c1192"));
        assert!(app.fitting.batch.editing_prio.is_none());
        assert!(app.fitting.batch.refine_hero.is_none());
        assert!(app.panel.is_none());
    }

    #[test]
    fn batch_condition_tabs_keep_identical_geometry() {
        use iced::advanced::Renderer as _;
        platform::install_cjk_font();
        let mut renderer = test_renderer();
        let mut app = setup_batch_app();
        let draft = &mut app.fitting.batch.draft;
        draft.stat_min[0] = Some(3500.);
        draft.stat_max[0] = Some(4200.);
        draft.stat_min[3] = Some(220.);
        draft.mains = [Some(5), Some(8), Some(3)];
        draft.req_sets = vec![3, 13];
        draft.excl_sets = vec![8, 15];
        draft.artifact_level = Some(30);
        draft.imprint_grade = Some(6);
        let mut baseline = None;
        for kind in [
            ConditionKind::Range,
            ConditionKind::ReqSet,
            ConditionKind::ExclSet,
            ConditionKind::Main,
            ConditionKind::Growth,
        ] {
            app.fitting.batch.draft_kind = kind;
            let mut menu = app.batch_condition_popover();
            let mut tree = Tree::new(menu.as_widget());
            // 靠近右下角，保证尺寸变化也会反映在浮层定位上。
            let mut overlay = ConditionOverlay {
                menu: &mut menu,
                tree: &mut tree,
                trigger: Rectangle {
                    x: 1020.,
                    y: 600.,
                    width: 68.,
                    height: 24.,
                },
                width: conditions::WIDTH,
            };
            let node = overlay.layout(&renderer, Size::new(1176., 690.));
            assert_eq!(node.bounds().width, conditions::WIDTH);
            let mut frame = &node;
            while frame.children().len() == 1 {
                frame = &frame.children()[0];
            }
            assert_eq!(frame.children().len(), 4);
            let geometry = (
                node.bounds(),
                frame.children()[1].bounds(),
                frame.children()[3].bounds(),
            );
            assert_eq!(*baseline.get_or_insert(geometry), geometry, "{kind:?}");
            if let Some(dir) = std::env::var_os("E7_BATCH_RENDER_DIR") {
                let size = Size::new(conditions::WIDTH, node.size().height.ceil());
                let node = node.move_to(Point::ORIGIN);
                let viewport = Rectangle::with_size(size);
                menu.as_widget_mut().update(
                    &mut tree,
                    &iced::Event::Window(iced::window::Event::RedrawRequested(Instant::now())),
                    Layout::new(&node),
                    mouse::Cursor::Unavailable,
                    &renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut Shell::new(&mut Vec::new()),
                    &viewport,
                );
                renderer.reset(viewport);
                menu.as_widget().draw(
                    &tree,
                    &mut renderer,
                    &epic::app_theme(),
                    &Default::default(),
                    Layout::new(&node),
                    mouse::Cursor::Unavailable,
                    &viewport,
                );
                let pixels = renderer.screenshot(
                    Size::new(size.width as u32, size.height as u32),
                    1.,
                    epic::BG,
                );
                let path = std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&path).unwrap();
                ::image::RgbaImage::from_raw(size.width as u32, size.height as u32, pixels)
                    .unwrap()
                    .save(path.join(format!("{kind:?}.png")))
                    .unwrap();
            }
        }
    }

    #[test]
    fn condition_overlay_swallows_padding_click_and_prio_edit_commits_outside() {
        use iced::advanced::{Layout, layout, widget::Tree};
        let renderer = test_renderer();

        // 1. +条件浮层内部空白处点击必须截获事件，防止穿透到底层英雄卡
        let mut app = setup_batch_app();
        app.fitting.batch.active = true;
        app.fitting.batch.order = vec!["c1192".into(), "c5089".into()];
        app.fitting.batch.adding_condition = true;
        let size = Size::new(1176., 690.);
        let viewport = iced::Rectangle::with_size(size);
        let mut page = app.batch_page(size);
        let mut tree = Tree::new(page.as_widget());
        let node = page.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let mut ov = page
            .as_widget_mut()
            .overlay(
                &mut tree,
                Layout::new(&node),
                &renderer,
                &viewport,
                Vector::ZERO,
            )
            .expect("condition overlay should be open");
        let ov_node = ov.as_overlay_mut().layout(&renderer, size);
        let mut pop_node = &ov_node;
        while pop_node.bounds().width >= size.width - 1.0 && !pop_node.children().is_empty() {
            pop_node = &pop_node.children()[0];
        }
        let pad_pos = Point::new(pop_node.bounds().x + 3.0, pop_node.bounds().y + 3.0);
        let mut msgs = Vec::new();
        {
            let mut shell = iced::advanced::Shell::new(&mut msgs);
            ov.as_overlay_mut().update(
                &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
                Layout::new(&ov_node),
                iced::mouse::Cursor::Available(pad_pos),
                &renderer,
                &mut iced::advanced::clipboard::Null,
                &mut shell,
            );
            assert!(
                shell.is_event_captured(),
                "clicking padding inside condition popover must be captured"
            );
        }

        // 2. 编辑序号时点击列表空白区域或列表外工具栏都能提交收起
        let mut list: Element<'static, Message> = Element::new(DragCardList::new(
            vec![
                container(text("row-0").size(12))
                    .height(50.)
                    .width(Length::Fill)
                    .into(),
            ],
            vec!["c1192".into()],
            true,
            true,
        ));
        let mut ltree = Tree::new(list.as_widget());
        let lsize = Size::new(400., 300.);
        let lnode = list.as_widget_mut().layout(
            &mut ltree,
            &renderer,
            &layout::Limits::new(Size::ZERO, lsize),
        );
        let lvp = iced::Rectangle::new(Point::new(0., 0.), lsize);
        let mut out_inside = Vec::new();
        {
            let mut shell = iced::advanced::Shell::new(&mut out_inside);
            list.as_widget_mut().update(
                &mut ltree,
                &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
                Layout::new(&lnode),
                iced::mouse::Cursor::Available(Point::new(100., 220.)),
                &renderer,
                &mut iced::advanced::clipboard::Null,
                &mut shell,
                &lvp,
            );
            assert!(shell.is_event_captured());
        }
        assert!(matches!(
            out_inside.as_slice(),
            [Message::Gear(Event::Batch(Command::CommitPrioEdit))]
        ));

        let mut out_outside = Vec::new();
        {
            let mut shell = iced::advanced::Shell::new(&mut out_outside);
            list.as_widget_mut().update(
                &mut ltree,
                &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
                Layout::new(&lnode),
                iced::mouse::Cursor::Available(Point::new(100., 350.)),
                &renderer,
                &mut iced::advanced::clipboard::Null,
                &mut shell,
                &lvp,
            );
            assert!(
                !shell.is_event_captured(),
                "outside-viewport click should commit edit without blocking toolbar buttons"
            );
        }
        assert!(matches!(
            out_outside.as_slice(),
            [Message::Gear(Event::Batch(Command::CommitPrioEdit))]
        ));
    }

    #[test]
    fn single_solve_respects_skipped_hero_equipped_gear() {
        let catalog = Catalog::embedded().unwrap();
        let inventory = sample_inventory();
        // c5089 在本批中未分配方案（skipped），未纳入 batch_heroes；
        // c1192 在不借装下单独重算，只能使用自身装备或未佩戴装备，不能抢走 c5089 的现穿件。
        let goal = Goal {
            include_equipped: false,
            ..Default::default()
        };
        let batch_heroes = vec![catalog.heroes["c1192"].clone()];
        let plan = gear::roster::solve_single_in_batch(
            &inventory,
            &catalog.heroes["c1192"],
            &goal,
            &batch_heroes,
            &HashSet::new(),
            true,
        )
        .unwrap();
        assert!(
            plan.pieces.iter().all(|p| p.owner != "c5089"),
            "single solve must not steal equipped pieces from skipped batch heroes"
        );
    }

    #[test]
    fn batch_regression_guards_single_err_imprint_team_session_reset_and_remove_override() {
        let mut app = setup_batch_app();
        let id = "c1192".to_owned();

        // 1. 单独配装失败时同样清掉 pending_heroes，避免一键穿戴永久被禁用。
        app.fitting.batch.active = true;
        app.fitting.batch.order = vec![id.clone(), "c5089".into()];
        app.fitting.batch.pending_heroes.insert(id.clone());
        let rev = app.fitting.revision;
        app.fitting.running = true;
        let _ = app.gear_event(Event::BatchSingleReady(
            rev,
            id.clone(),
            Err("无可用方案".into()),
        ));
        assert!(!app.fitting.batch.pending_heroes.contains(&id));
        assert!(!app.fitting.batch.needs_solve());
        assert_eq!(
            app.fitting.batch.skipped.get(&id).map(String::as_str),
            Some("无可用方案")
        );

        // 2. 共同刻印等级保留导入的群阵类型，不强制翻成自身刻印。
        let doc = json!({
            "heroes": [
                {"code": &id, "imprint": {"type": "team", "grade": "S"}},
                {"code": "c5089"}
            ],
            "items": []
        });
        let team_inv = Inventory::from_export(
            std::path::Path::new("team-imprint.json"),
            &serde_json::to_vec(&doc).unwrap(),
            &doc,
        )
        .unwrap()
        .unwrap();
        let inv = Arc::make_mut(app.fitting.inventory.as_mut().unwrap());
        inv.worn = team_inv.worn;
        app.fitting.batch.shared.imprint_grade = Some(7);
        let eff = app.fitting.batch_effective_goal(&id);
        assert_eq!(
            eff.imprint,
            Some(ImprintChoice {
                team: true,
                grade: 7
            })
        );

        // 3. RemoveCondition 同步清理对应个人覆写，ClearFilters 同时清筛选与搜索。
        app.fitting.batch.shared.req_sets = vec![3, 4];
        app.fitting.batch.mark_override(&id, OverrideField::ReqSet);
        let _ = app.batch_event(Command::RemoveCondition(SharedChipKey::ReqSet(4)));
        assert!(!app.fitting.batch.has_override(&id, OverrideField::ReqSet));
        app.fitting.batch.filter = FilterMode::Unmet;
        app.fitting.batch.search = "关键词".into();
        let _ = app.batch_event(Command::ClearFilters);
        assert_eq!(app.fitting.batch.filter, FilterMode::All);
        assert!(app.fitting.batch.search.is_empty());

        // 4. 退出批量后用新名单重新进入时，清空上一轮会话残留的撤销栈、共同条件与筛选。
        app.fitting.batch.shared.stat_min[3] = Some(250.);
        app.fitting.batch.filter = FilterMode::Locked;
        app.fitting.batch.search = "残留".into();
        assert!(!app.fitting.batch.undo_stack.is_empty());
        let _ = app.batch_event(Command::Exit);
        assert!(!app.fitting.batch.active);
        let _ = app.enter_batch_with_ids(vec!["c5089".into()]);
        assert!(app.fitting.batch.active);
        assert!(app.fitting.batch.undo_stack.is_empty());
        assert_eq!(app.fitting.batch.shared, SharedConditions::default());
        assert_eq!(app.fitting.batch.filter, FilterMode::All);
        assert!(app.fitting.batch.search.is_empty());
    }
}
