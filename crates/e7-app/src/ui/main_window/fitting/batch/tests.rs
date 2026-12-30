use super::widgets::ConditionOverlay;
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
                iced::advanced::widget::operation::scrollable::AbsoluteOffset { x: 0.0, y: self.0 },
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
        score_detail: Default::default(),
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

    let check_alignment =
        |element: &mut Element<'_, Message>, renderer: &iced::Renderer, size: Size, tag: &str| {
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
        while menu_node.bounds().width >= page_size.width - 1.0 && !menu_node.children().is_empty()
        {
            menu_node = &menu_node.children()[0];
        }
        let menu_bounds = menu_node.bounds();
        // 鼠标位于弹层内部（即使在非按钮边缘空白）也必须返回非 None，屏蔽背后 Tooltip/悬停
        let interaction = ov.as_overlay().mouse_interaction(
            Layout::new(&ov_node),
            iced::mouse::Cursor::Available(Point::new(menu_bounds.x + 2.0, menu_bounds.y + 2.0)),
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
            ::image::RgbaImage::from_raw(page_size.width as u32, page_size.height as u32, pixels)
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
    let node =
        page.as_widget_mut()
            .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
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

#[test]
fn index_matches_scan_after_owner_change_and_duplicate_slot() {
    let mut app = setup_batch_app();
    let state = &mut app.fitting;
    state.batch.order = vec!["c1192".into(), "c5089".into()];
    let hero = state.batch_hero("c1192").unwrap();
    let goal = Goal::default();
    let mut index = gear::EquipmentIndex::default();
    for owner in [
        &hero.id,
        &hero.name,
        &hero.english.to_ascii_uppercase(),
        &String::new(),
        &hero.id,
    ] {
        let inventory = state.inventory.as_mut().unwrap();
        Arc::make_mut(inventory).items[0].owner.clone_from(owner);
        index.refresh(inventory);
        let expected = inventory.current_equipment(&hero, &goal).0;
        let actual = index.current(inventory, &hero, &goal);
        assert_eq!(
            actual.as_ref().map(|b| b.stats),
            expected.as_ref().map(|b| b.stats)
        );
        assert_eq!(
            state.batch_visible_entries(),
            state
                .batch_rows()
                .1
                .into_iter()
                .map(|r| (r.prio, r.hero.id))
                .collect::<Vec<_>>()
        );
    }
    let inventory = state.inventory.as_mut().unwrap();
    Arc::make_mut(inventory).items[6].owner.clone_from(&hero.id);
    index.refresh(inventory);
    assert!(index.current(inventory, &hero, &goal).is_none());
}

#[test]
#[ignore = "手动性能基准，避免将机器负载作为正确性条件"]
fn benchmark_batch_equipment_lookup() {
    use std::hint::black_box;
    let mut inventory = sample_inventory();
    let inv = Arc::make_mut(&mut inventory);
    let template = inv.items[0].clone();
    for i in inv.items.len()..10000 {
        let mut piece = template.clone();
        piece.id = format!("bench-{i}");
        piece.owner = format!("other-{}", i % 300);
        inv.items.push(piece);
    }
    let catalog = Catalog::embedded().unwrap();
    let heroes = catalog.heroes.values().take(100).collect::<Vec<_>>();
    let goal = Goal::default();
    let mut index = gear::EquipmentIndex::default();
    let start = Instant::now();
    index.refresh(&inventory);
    let cold = start.elapsed();
    let start = Instant::now();
    for hero in &heroes {
        black_box(inventory.current_equipment(hero, &goal));
    }
    let scan = start.elapsed();
    let start = Instant::now();
    for hero in &heroes {
        black_box(index.current(&inventory, hero, &goal));
    }
    eprintln!(
        "10000 件，{} 英雄，建索引 {cold:?}，原扫描 {scan:?}，索引查询 {:?}",
        heroes.len(),
        start.elapsed()
    );
}

#[test]
fn index_respects_ambiguous_names_and_selected_instances() {
    let catalog = Catalog::embedded().unwrap();
    let mut inv = sample_inventory();
    let mut index = gear::EquipmentIndex::default();
    let goal = Goal::default();
    for (key, id, instance, present) in [
        ("Mercedes", "c0002", None, true),
        ("玫勒赛德丝", "c1005", None, false),
        ("u1", "c1192", Some("u1"), true),
        ("c1192", "c1192", Some("u1"), false),
    ] {
        for piece in &mut Arc::make_mut(&mut inv).items[..6] {
            piece.owner = key.into();
        }
        let mut hero = catalog.heroes[id].clone();
        hero.instance = instance.map(str::to_owned);
        index.refresh(&inv);
        let original = inv.current_equipment(&hero, &goal).0;
        let indexed = index.current(&inv, &hero, &goal);
        assert_eq!(original.is_some(), present, "{key} {id}");
        assert_eq!(original.map(|b| b.stats), indexed.map(|b| b.stats));
    }
}

#[test]
fn four_switches_dispatch_the_displayed_direction_with_or_without_shared_settings() {
    use iced::advanced::{Layout, Shell, clipboard, layout, widget::Tree};
    use iced::{Rectangle, mouse};
    let renderer = test_renderer();
    let mut app = setup_batch_app();
    let id = app.fitting.hero.clone();
    app.fitting.batch.active = true;
    app.fitting.batch.order = vec![id.clone()];
    app.fitting.batch.shared.borrow = TriState::On;
    app.fitting.batch.shared.reforge = TriState::Off;
    app.fitting.batch.shared.full_sets = TriState::On;
    app.fitting.batch.shared.strict = TriState::On;
    let goal = app.fitting.goal();
    let mut inherited = None;
    for (width, refine) in [(338., false), (460., false), (480., true)] {
        let current = if refine {
            app.fitting.batch_effective_goal(&id)
        } else {
            app.fitting.goal()
        };
        let mut root = if refine {
            app.gear_conditions_for_refine()
        } else {
            app.gear_conditions(width < 400.)
        };
        let viewport = Rectangle::with_size(Size::new(width, 510.));
        let mut tree = Tree::new(root.as_widget());
        let node = root.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, viewport.size()),
        );
        let row = node.children().last().unwrap();
        let expected = [
            current.include_equipped,
            current.assume_reforge,
            current.full_sets,
            current.strict,
        ];
        for (index, &checked) in expected.iter().enumerate() {
            let cell = row.children()[index].bounds();
            let center = cell.center() + iced::Vector::new(row.bounds().x, row.bounds().y);
            let mut messages = Vec::new();
            for mouse_event in [
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                root.as_widget_mut().update(
                    &mut tree,
                    &iced::Event::Mouse(mouse_event),
                    Layout::new(&node),
                    mouse::Cursor::Available(center),
                    &renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut messages),
                    &viewport,
                );
            }
            assert_eq!(messages.len(), 1, "{width}: {index}");
            let Message::Gear(event) = messages.pop().unwrap() else {
                panic!()
            };
            let (field, enabled) = match event {
                Event::Equipped(v) => (0, v),
                Event::AssumeReforge(v) => (1, v),
                Event::FullSets(v) => (2, v),
                Event::Strict(v) => (3, v),
                _ => panic!("开关事件路由错误"),
            };
            assert_eq!((field, enabled), (index, !checked));
            if refine && index == 2 {
                inherited = Some(event);
            }
        }
    }
    app.panel = Some(Panel::BatchRefine);
    let _ = app.gear_event(inherited.unwrap());
    let updated = app.fitting.batch_effective_goal(&id);
    assert!(
        !updated.full_sets && updated.strict && updated.include_equipped && !updated.assume_reforge
    );
    assert!(app.fitting.batch.pending_heroes.contains(&id));
    assert_eq!(goal, app.fitting.goal());
    let _ = app.gear_event(Event::Batch(Command::Undo));
    assert!(app.fitting.batch_effective_goal(&id).full_sets);
}

#[test]
fn merged_stat_chip_removes_and_restores_both_bounds_in_one_step() {
    let mut app = setup_batch_app();
    let shared = &mut app.fitting.batch.shared;
    shared.stat_min[0] = Some(1000.);
    assert_eq!(shared.stat_label(0).unwrap(), "攻击 ≥ 1,000");
    shared.stat_max[0] = Some(3000.);
    assert_eq!(shared.stat_label(0).unwrap(), "攻击 1,000–3,000");
    shared.stat_max[3] = Some(250.);
    assert_eq!(shared.stat_label(3).unwrap(), "速度 ≤ 250");
    let _ = app.gear_event(Event::Batch(Command::RemoveCondition(
        SharedChipKey::StatRange(0),
    )));
    assert!(app.fitting.batch.shared.stat_label(0).is_none());
    assert_eq!(app.fitting.batch.shared.stat_max[3], Some(250.));
    let _ = app.gear_event(Event::Batch(Command::Undo));
    assert_eq!(
        app.fitting.batch.shared.stat_label(0).unwrap(),
        "攻击 1,000–3,000"
    );
}

#[test]
fn grouped_sets_wrap_and_click_only_removes_selected_member() {
    use iced::advanced::{Layout, Shell, clipboard, layout, widget::Tree};
    let renderer = test_renderer();
    let mut app = setup_batch_app();
    app.fitting.batch.shared.req_sets = vec![3, 4];
    app.fitting.batch.shared.excl_sets = vec![6, 18];
    for (required, width) in [(true, 400.), (false, 130.)] {
        let mut group = if required {
            set_group("指定", &[3, 4], SharedChipKey::ReqSet)
        } else {
            set_group("排除", &[6, 18], SharedChipKey::ExclSet)
        };
        let mut tree = Tree::new(group.as_widget());
        let viewport = Rectangle::with_size(Size::new(width, 150.));
        let node = group.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, viewport.size()),
        );
        assert!(node.bounds().width <= width);
        let row = Layout::new(&node).child(0);
        let target = row.child(2).child(1).bounds();
        assert_eq!(target.y > row.child(1).bounds().y + 10., !required);
        let mut messages = vec![];
        for event in [
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ] {
            group.as_widget_mut().update(
                &mut tree,
                &iced::Event::Mouse(event),
                Layout::new(&node),
                mouse::Cursor::Available(target.center()),
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut messages),
                &viewport,
            );
        }
        assert_eq!(messages.len(), 1);
        let Message::Gear(event) = messages.pop().unwrap() else {
            panic!()
        };
        let _ = app.gear_event(event);
        let shared = &app.fitting.batch.shared;
        assert_eq!(shared.req_sets, [3]);
        assert_eq!(
            shared.excl_sets,
            if required { vec![6, 18] } else { vec![6] }
        );
    }
}
