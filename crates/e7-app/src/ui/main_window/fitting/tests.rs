use super::*;
use crate::ui::main_window::tests::test_renderer;
use iced::advanced::renderer::Headless;
use iced::widget::column;

#[test]
fn exclusions_use_all_available_space_before_showing_a_count() {
    assert_eq!(visible_exclusions(66., 3), 3);
    assert_eq!(visible_exclusions(65., 3), 2);
    assert_eq!(visible_exclusions(66., 4), 2);
    assert_eq!(visible_exclusions(66., 12), 1);
    assert_eq!(visible_exclusions(112., 5), 5);
    assert_eq!(visible_exclusions(112., 6), 4);
    assert_eq!(visible_exclusions(112., 0), 0);
}

#[test]
fn capped_panel_and_comparison_layout_with_overflow_offscreen() {
    use iced::advanced::{Layout, layout, widget::Tree};
    assert_eq!(panel_hint(4, 100., 12.5), "暴击率合计 112.5% · 溢出 12.5%");
    assert_eq!(panel_hint(5, 350., 17.), "暴击伤害合计 367% · 溢出 17%");
    assert_eq!(panel_hint(4, 100., 4.), "暴击率合计 104% · 溢出 4%");
    assert_eq!(panel_hint(8, 30., 2.), "夹攻率合计 32% · 溢出 2%");
    assert_eq!(change_text(5, panel_delta(5, 335., 350.)), "+15%");
    assert_eq!(overflow_text(50., true), "(+50%)");
    assert!(overflow_label(4, 0., false).is_none());
    assert_eq!(overflow_text(1., false), "+1%");
    assert_eq!(panel_delta(4, 100., 100.), 0.);
    assert_eq!(change_text(4, panel_delta(4, 96., 100.)), "+4%");
    assert_eq!(change_text(4, panel_delta(4, 95.5, 100.)), "+4.5%");
    assert_eq!(change_text(4, panel_delta(4, 99.99, 100.)), "+0.01%");
    assert_eq!(change_text(8, panel_delta(8, 11., 3.)), "-8%");
    assert_eq!(stat_amount(6, 165.), "165%");
    assert_eq!(stat_amount(7, 117.5), "117.5%");
    assert_eq!(change_text(7, panel_delta(7, 117., 117.5)), "+0.5%");
    assert_eq!(overflow_text(12.5, true), "(+12.5%)");
    platform::install_cjk_font();
    let renderer = test_renderer();
    let catalog = Catalog::embedded().unwrap();
    let hero = &catalog.heroes["c2016"];
    let mut app = ShopBotApp::default();
    let state = &mut app.fitting;
    let worn = Build {
        stats: [2431., 21804., 1245., 232., 96., 335., 165., 117., 3.],
        overflow: Default::default(),
        pieces: vec![],
        sets: vec![],
        accessories: Default::default(),
        imprint: None,
        score: 0.,
        score_detail: Default::default(),
        approximate: false,
    };
    let mut plan = worn.clone();
    plan.stats[3] = 251.;
    plan.stats[4] = 100.;
    plan.stats[5] = 350.;
    plan.stats[8] = 30.;
    plan.overflow.crit_rate = 19.75;
    plan.overflow.crit_damage = 50.;
    plan.overflow.dual_attack = 1.;
    let panel = (plan.stats, plan.overflow);
    let mut extra = plan.clone();
    extra.overflow.crit_rate = 1.;
    extra.overflow.crit_damage = 49.75;
    extra.overflow.dual_attack = 12.75;
    let mut current_build = worn.clone();
    current_build.stats[4] = 100.;
    current_build.overflow.crit_rate = 1.;
    let candidate = |raw: f64| {
        let mut build = worn.clone();
        build.stats[4] = raw.min(100.);
        build.overflow.crit_rate = (raw - 100.).max(0.);
        build
    };
    state.plans = Arc::new(vec![
        candidate(100.),
        candidate(98.),
        candidate(104.),
        candidate(99.),
        candidate(99.9),
        extra,
        plan,
    ]);
    for (width, compact) in [(650., true), (1250., false)] {
        state.sort = compact.then_some((Metric::Stat(4), true));
        let mut stats = hero_stats(hero, state, Some(&worn), panel, compact);
        let mut tree = Tree::new(stats.as_widget());
        let node = stats.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(width, 450.)),
        );
        assert_eq!(node.size().width, width);
        for row in &node.children()[node.children().len() - 9..] {
            assert!(row.size().height > 15. && row.size().width <= width);
        }
        let mut table = comparison::table(state, hero, Some(&current_build));
        let mut tree = Tree::new(table.as_widget());
        let size = if compact {
            Size::new(650., 161.)
        } else {
            Size::new(1250., 324.)
        };
        let node = table.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        assert!(node.size().width <= size.width && node.size().height <= size.height);
        let layout = Layout::new(&node);
        let header = layout.child(1).child(0);
        let current = layout.child(2);
        let body = layout.child(3).child(0);
        assert_eq!(
            body.bounds().height > layout.child(3).bounds().height,
            compact
        );
        for row in std::iter::once(current).chain(body.children()) {
            let cells = row.child(0).child(0);
            for (column, heading) in header.children().enumerate().skip(2) {
                let title = heading.child(0).child(0).child(1).bounds();
                let cell = cells.child(column);
                let main = cell.bounds();
                assert!(
                    (title.center_x() - main.center_x()).abs() < 0.01,
                    "{column}: {title:?} {main:?}"
                );
            }
        }
    }
}

// 像素断言检查菜单停稳后的原尺寸，另验证入场时请求重绘且会主动停止。
fn settle_menu(
    menu: &mut dyn iced::advanced::Overlay<Message, iced::Theme, iced::Renderer>,
    layout: iced::advanced::Layout<'_>,
    renderer: &iced::Renderer,
) {
    use iced::advanced::{Shell, clipboard};
    use iced::window::RedrawRequest::{NextFrame, Wait};
    let now = Instant::now();
    for (ms, expected) in [(0, NextFrame), (60, NextFrame), (200, Wait)] {
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        let at = now + Duration::from_millis(ms);
        menu.update(
            &iced::Event::Window(window::Event::RedrawRequested(at)),
            layout,
            iced::mouse::Cursor::Unavailable,
            renderer,
            &mut clipboard::Null,
            &mut shell,
        );
        assert_eq!(shell.redraw_request(), expected);
    }
}

#[test]
fn dropdown_scrolls_to_last_option_without_painting_a_scrollbar() {
    use iced::advanced::{Layout, Renderer as _, Shell, clipboard, layout, widget::Tree};
    use iced::mouse::{Button, Cursor, Event as Mouse, ScrollDelta};
    let mut renderer = test_renderer();
    let size = Size::new(180., 240.);
    let viewport = iced::Rectangle::with_size(size);
    renderer.reset(viewport);
    let mut control = artifact_level_popup(Some(0));
    let mut tree = Tree::new(control.as_widget());
    let node = control.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let layout = Layout::new(&node);
    let mut messages = Vec::new();
    let mut shell = Shell::new(&mut messages);
    let press = iced::Event::Mouse(Mouse::ButtonPressed(Button::Left));
    control.as_widget_mut().update(
        &mut tree,
        &press,
        layout,
        Cursor::Available(IcedPoint::new(10., 10.)),
        &renderer,
        &mut clipboard::Null,
        &mut shell,
        &viewport,
    );
    let mut overlay = control
        .as_widget_mut()
        .overlay(&mut tree, layout, &renderer, &viewport, iced::Vector::ZERO)
        .unwrap();
    let menu = overlay.as_overlay_mut();
    let theme = epic::app_theme();
    let node = menu.layout(&renderer, size);
    let layout = Layout::new(&node);
    settle_menu(menu, layout, &renderer);
    let scroll = layout.child(0);
    let grid = scroll.child(0);
    assert!(grid.bounds().height > scroll.bounds().height);
    let last = grid.children().last().unwrap().child(0).bounds();
    let cursor = Cursor::Available(IcedPoint::new(
        last.center_x(),
        scroll.bounds().y + scroll.bounds().height - last.height / 2.,
    ));
    menu.draw(
        &mut renderer,
        &theme,
        &Default::default(),
        layout,
        Cursor::Unavailable,
    );
    let pixels = renderer.screenshot(Size::new(180, 240), 1., iced::Color::BLACK);
    let edge = |column| {
        let bounds = grid.child(0).child(column).bounds();
        let right = (bounds.x + bounds.width).round() as usize;
        (right - 10) * 4..right * 4
    };
    for row in pixels
        .as_chunks::<{ 180 * 4 }>()
        .0
        .iter()
        .skip(35)
        .take(190)
    {
        assert_eq!(&row[edge(1)], &row[edge(2)]);
    }
    for event in [
        Mouse::WheelScrolled {
            delta: ScrollDelta::Lines { x: 0., y: -100. },
        },
        Mouse::CursorMoved {
            position: cursor.position().unwrap(),
        },
        Mouse::ButtonPressed(Button::Left),
        Mouse::ButtonReleased(Button::Left),
    ] {
        menu.update(
            &iced::Event::Mouse(event),
            layout,
            cursor,
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
        );
    }
    assert!(matches!(
        messages.last(),
        Some(Message::Gear(Event::ArtifactLevel(30)))
    ));
}

#[test]
fn selected_unrestricted_stat_has_no_square_backplate() {
    use iced::advanced::{Layout, Renderer as _, Shell, clipboard, layout, widget::Tree};
    use iced::mouse::{Button, Cursor, Event as Mouse};
    let mut renderer = test_renderer();
    let size = Size::new(160., 320.);
    let viewport = iced::Rectangle::with_size(size);
    renderer.reset(viewport);
    let mut control = main_stat_popup(0, None);
    let mut tree = Tree::new(control.as_widget());
    let node = control.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let trigger = Layout::new(&node);
    let mut messages = Vec::new();
    control.as_widget_mut().update(
        &mut tree,
        &iced::Event::Mouse(Mouse::ButtonPressed(Button::Left)),
        trigger,
        Cursor::Available(trigger.bounds().center()),
        &renderer,
        &mut clipboard::Null,
        &mut Shell::new(&mut messages),
        &viewport,
    );
    let mut overlay = control
        .as_widget_mut()
        .overlay(&mut tree, trigger, &renderer, &viewport, iced::Vector::ZERO)
        .unwrap();
    let menu = overlay.as_overlay_mut();
    let node = menu.layout(&renderer, size);
    let layout = Layout::new(&node);
    settle_menu(menu, layout, &renderer);
    menu.draw(
        &mut renderer,
        &epic::app_theme(),
        &Default::default(),
        layout,
        Cursor::Unavailable,
    );
    let pixels = renderer.screenshot(Size::new(160, 320), 2., iced::Color::BLACK);
    let icon = layout.child(0).child(0).child(0).child(0).bounds();
    let pixel = |dx: usize, dy: usize| {
        let pos = ((icon.y as usize * 2 + dy) * 160 + icon.x as usize * 2 + dx) * 4;
        &pixels[pos..pos + 3]
    };
    // 无穷环的上下空白应透出选中行底色，中心应有白色交叉线。
    assert_eq!(pixel(18, 3), pixel(41, 3));
    assert_eq!(pixel(18, 32), pixel(41, 32));
    assert!(pixel(18, 18).iter().all(|&c| c > 225));
}

#[test]
fn tag_panel_composes_toggles_restores_and_resets() {
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c2016".into();
    let initial = app.fitting.goal();
    let _ = app.gear_event(Event::OpenTags);
    assert!(matches!(app.panel, Some(Panel::GearTags)));
    for tag in [
        Tag::Damage,
        Tag::Tank,
        Tag::Defense,
        Tag::NonCrit,
        Tag::Crit,
        Tag::Slow,
        Tag::Speed,
        Tag::Prefer(7),
    ] {
        let _ = app.gear_event(Event::ToggleTag(tag));
    }
    let goal = app.fitting.goal();
    assert_eq!(goal.tags.len(), 6);
    assert!(!goal.tags.contains(&Tag::NonCrit) && !goal.tags.contains(&Tag::Slow));
    let data = serde_json::to_string(&goal).unwrap();
    let _ = app.gear_event(Event::Exclude(7));
    assert!(!app.fitting.tags.contains(&Tag::Prefer(7)));
    app.fitting.load_goal(serde_json::from_str(&data).unwrap());
    assert_eq!(app.fitting.goal(), goal);
    let _ = app.gear_event(Event::ToggleTag(Tag::Tank));
    assert!(!app.fitting.tags.contains(&Tag::Tank));
    let _ = app.gear_event(Event::ResetTags);
    assert_eq!(app.fitting.goal(), initial);
}

#[test]
fn tag_picker_fits_small_window_and_last_preference_is_clickable() {
    use iced::advanced::{Layout, Renderer as _, Shell, clipboard, layout, widget::Tree};
    use iced::mouse::{Button, Cursor, Event as Mouse};
    let mut renderer = test_renderer();
    let size = Size::new(640., TAG_PANEL_HEIGHT as f32);
    let viewport = iced::Rectangle::with_size(size);
    renderer.reset(viewport);
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c2016".into();
    let mut control = app.gear_tags();
    let mut tree = Tree::new(control.as_widget());
    let node = control.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let panel = Layout::new(&node);
    let body = panel.child(0).child(2).child(0);
    let grid = body.child(2);
    let last = grid.child(5).child(4).bounds();
    assert_eq!(panel.bounds().height - last.y - last.height, 18.);
    let row = body.child(0).child(0);
    for cells in body.child(0).children().chain(grid.children()) {
        if cells.bounds().height <= 1. {
            continue;
        }
        for i in 1..=4 {
            let bounds = cells.child(i).bounds();
            assert_eq!(bounds.x, row.child(i).bounds().x);
            assert_eq!(bounds.width, row.child(i).bounds().width);
            assert_eq!(bounds.height, 28.);
        }
    }
    let help = panel.child(0).child(0).child(2).bounds();
    let mut scratch = Vec::new();
    let mut mouse = |pos: iced::Point, delay: Option<Duration>| {
        control.as_widget_mut().update(
            &mut tree,
            &iced::Event::Mouse(Mouse::CursorMoved { position: pos }),
            panel,
            Cursor::Available(pos),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut scratch),
            &viewport,
        );
        if let Some(d) = delay {
            std::thread::sleep(d + Duration::from_millis(25));
            control.as_widget_mut().update(
                &mut tree,
                &iced::Event::Window(window::Event::RedrawRequested(Instant::now())),
                panel,
                Cursor::Available(pos),
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut scratch),
                &viewport,
            );
        }
        control
            .as_widget_mut()
            .overlay(&mut tree, panel, &renderer, &viewport, iced::Vector::ZERO)
            .is_some()
    };
    assert!(!mouse(help.center(), None));
    assert!(mouse(help.center(), Some(epic::TIP_PREVIEW)));
    assert!(!mouse(last.center(), Some(epic::TIP_PREVIEW)));
    assert!(
        last.height >= 22.
            && last.y + last.height <= size.height
            && last.x + last.width <= size.width
    );
    let mut messages = Vec::new();
    for event in [
        Mouse::ButtonPressed(Button::Left),
        Mouse::ButtonReleased(Button::Left),
    ] {
        control.as_widget_mut().update(
            &mut tree,
            &iced::Event::Mouse(event),
            panel,
            Cursor::Available(last.center()),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &viewport,
        );
    }
    assert!(matches!(
        messages.last(),
        Some(Message::Gear(Event::ToggleTag(Tag::Prefer(23))))
    ));
}

#[test]
fn icon_popup_anchors_selects_and_closes() {
    use iced::advanced::{Layout, Renderer as _, Shell, clipboard, layout, widget::Tree};
    use iced::mouse::{Button, Cursor, Event as Mouse};
    let mut renderer = test_renderer();
    let size = Size::new(320., 240.);
    let viewport = iced::Rectangle::with_size(size);
    renderer.reset(viewport);
    let builds = std::cell::Cell::new(0);
    let mut control = Element::new(Popup::new(
        popup_trigger(None, "+0".to_owned(), 12, 64.0, false),
        || {
            builds.set(builds.get() + 1);
            popup_panel(self::column![
                button(text("+30").size(12)).on_press(action(Event::ArtifactLevel(30)))
            ])
        },
    ));
    let mut tree = Tree::new(control.as_widget());
    let node = control.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let trigger = Layout::new(&node);
    let mut messages = Vec::new();
    // 没点开之前没有浮层。
    assert!(
        control
            .as_widget_mut()
            .overlay(&mut tree, trigger, &renderer, &viewport, iced::Vector::ZERO)
            .is_none()
    );
    assert_eq!(builds.get(), 0);
    control.as_widget_mut().update(
        &mut tree,
        &iced::Event::Mouse(Mouse::ButtonPressed(Button::Left)),
        trigger,
        Cursor::Available(IcedPoint::new(10., 10.)),
        &renderer,
        &mut clipboard::Null,
        &mut Shell::new(&mut messages),
        &viewport,
    );
    {
        let mut overlay = control
            .as_widget_mut()
            .overlay(&mut tree, trigger, &renderer, &viewport, iced::Vector::ZERO)
            .expect("点触发器后菜单应展开");
        let menu = overlay.as_overlay_mut();
        let node = menu.layout(&renderer, size);
        let menu_layout = Layout::new(&node);
        // 菜单锚在触发器正下方、以触发器中线居中。
        assert!(
            menu_layout.bounds().y >= trigger.bounds().y + trigger.bounds().height,
            "{:?} vs {:?}",
            menu_layout.bounds(),
            trigger.bounds()
        );
        assert!(
            (menu_layout.bounds().center_x() - trigger.bounds().center_x()).abs() < 0.01,
            "{:?} vs {:?}",
            menu_layout.bounds(),
            trigger.bounds()
        );
        // 展开的那一下松开落在菜单外，不该把菜单收掉。
        menu.update(
            &iced::Event::Mouse(Mouse::ButtonReleased(Button::Left)),
            menu_layout,
            Cursor::Available(IcedPoint::new(10., 10.)),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
        );
        let item = menu_layout.bounds().center();
        for event in [
            Mouse::ButtonPressed(Button::Left),
            Mouse::ButtonReleased(Button::Left),
        ] {
            menu.update(
                &iced::Event::Mouse(event),
                menu_layout,
                Cursor::Available(item),
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut messages),
            );
        }
    }
    assert_eq!(builds.get(), 1);
    assert!(matches!(
        messages.last(),
        Some(Message::Gear(Event::ArtifactLevel(30)))
    ));
    assert!(
        control
            .as_widget_mut()
            .overlay(&mut tree, trigger, &renderer, &viewport, iced::Vector::ZERO)
            .is_none()
    );
}

#[test]
fn first_gear_layout_waits_for_both_reads_but_never_hides_on_retry() {
    for catalog_first in [true, false] {
        let mut app = ShopBotApp::default();
        app.fitting.source = Some(Source::default());
        let _ = app.gear_event(Event::Load);
        let _ = app.gear_event(Event::Poll);
        assert!(app.fitting.initial_load_pending());
        let catalog = Event::Loaded(Ok(Arc::new(Catalog::embedded().unwrap())));
        let items = Event::Imported(
            1,
            Default::default(),
            Source::default(),
            Err("暂无导出".into()),
        );
        let (first, second) = if catalog_first {
            (catalog, items)
        } else {
            (items, catalog)
        };
        let _ = app.gear_event(first);
        assert!(app.fitting.initial_load_pending());
        let _ = app.gear_event(second);
        assert!(!app.fitting.initial_load_pending());
        let _ = app.gear_event(Event::Poll);
        assert!(app.fitting.polling && !app.fitting.initial_load_pending());
    }
}

#[test]
fn sync_discards_old_requests_and_keeps_the_last_good_plans_on_errors() {
    let mut app = ShopBotApp::default();
    let state = &mut app.fitting;
    state.request = 5;
    state.polling = true;
    state.source = Some(Source::default());
    state.revision = 7;
    state.weights[3] = 5;
    let previous = Arc::clone(&state.plans);
    let _ = app.gear_event(Event::Imported(
        4,
        Default::default(),
        Source::default(),
        Err("旧请求".into()),
    ));
    assert!(app.fitting.polling && app.fitting.source_error.is_empty());
    let _ = app.gear_event(Event::Imported(
        5,
        Default::default(),
        Source::default(),
        Err("未写完".into()),
    ));
    assert!(!app.fitting.polling);
    assert_eq!(app.fitting.source_error, "未写完");
    let _ = app.gear_event(Event::Imported(
        5,
        Default::default(),
        Source::default(),
        Ok(None),
    ));
    assert!(app.fitting.source_error.is_empty());
    assert_eq!(app.fitting.revision, 7);
    assert_eq!(app.fitting.weights[3], 5);
    assert!(Arc::ptr_eq(&previous, &app.fitting.plans));
}

#[test]
fn only_generate_starts_a_solve_and_edits_keep_the_previous_table() {
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1001".into();
    let path = std::env::temp_dir().join(format!("gear-adjust-{}.json", std::process::id()));
    let pieces: Vec<_> = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"]
        .into_iter()
        .enumerate()
        .map(|(slot, name)| {
            serde_json::json!({"gear":name, "id":slot+1, "set":"HealthSet",
            "level":85,"enhance":15,"main":{"type":"Attack","value":100},"substats":[]})
        })
        .collect();
    gear::save_json(&path, &pieces).unwrap();
    let inventory = Inventory::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    app.fitting.inventory = Some(Arc::new(inventory));
    let _ = app.gear_event(Event::Minimum(3, "80".into()));
    assert!(!app.fitting.running);
    let _ = app.gear_event(Event::Solve);
    let revision = app.fitting.revision;
    assert!(app.fitting.running && app.fitting.goal().sets.is_empty());
    let _ = app.gear_event(Event::Weight(3, 5));
    let _ = app.gear_event(Event::Solved(revision, Err("旧结果".into())));
    assert!(!app.fitting.running);
    assert!(app.fitting.notices.is_empty());
    assert_eq!(app.fitting.goal().weights[3], 5);
    let _ = app.gear_event(Event::Solve);
    let plans = gear::solve(
        app.fitting.inventory.as_ref().unwrap(),
        app.fitting.current().unwrap(),
        &app.fitting.goal(),
    )
    .unwrap();
    let _ = app.gear_event(Event::Solved(app.fitting.revision, Ok(Arc::new(plans))));
    assert_eq!(app.fitting.plans.len(), 1);
    assert!(matches!(
        app.fitting.latest_notice().map(|entry| entry.kind),
        Some(Notice::Success)
    ));
    assert!(!app.fitting.running && !app.fitting.changed());
    let previous = app.fitting.plans.clone();
    let _ = app.gear_event(Event::Sort(Metric::Stat(3)));
    let sort = app.fitting.sort;
    let _ = app.gear_event(Event::Weight(3, 6));
    assert!(!app.fitting.running && app.fitting.changed());
    assert_eq!(app.fitting.sort, sort);
    assert!(Arc::ptr_eq(&app.fitting.plans, &previous));
    let _ = app.gear_event(Event::Weight(3, 5));
    assert!(!app.fitting.changed());
    let _ = app.gear_event(Event::Solve);
    assert!(app.fitting.running && Arc::ptr_eq(&app.fitting.plans, &previous));
    let _ = app.gear_event(Event::Solved(app.fitting.revision, Err("条件冲突".into())));
    assert!(
        app.fitting
            .latest_notice()
            .is_some_and(|entry| entry.kind == Notice::Warning && entry.message == "条件冲突")
    );
    let _ = app.gear_event(Event::Failed(Job::Solve(app.fitting.revision)));
    assert!(
        app.fitting
            .latest_notice()
            .is_some_and(|entry| entry.kind == Notice::Failure)
    );
    assert!(!app.fitting.running && Arc::ptr_eq(&app.fitting.plans, &previous));
}

#[test]
fn element_names_match_both_catalog_spellings() {
    assert_eq!(element_info("fire"), ("fire", "火焰"));
    for code in ["water", "ice"] {
        assert_eq!(element_info(code), ("water", "寒气"));
    }
    for code in ["earth", "wind"] {
        assert_eq!(element_info(code), ("earth", "自然"));
    }
    assert_eq!(element_info("light").1, "光明");
    assert_eq!(element_info("dark").1, "黑暗");
}

#[test]
fn set_picker_keeps_multiple_choices_and_limits_the_total_to_six() {
    let mut app = ShopBotApp::default();
    let _ = app.gear_event(Event::OpenSets(SetPicker::Required));
    let _ = app.gear_event(Event::AddSet(3));
    let _ = app.gear_event(Event::AddSet(0));
    let _ = app.gear_event(Event::AddSet(1));
    assert_eq!(app.fitting.goal().sets, ["SpeedSet", "HealthSet"]);
    assert_eq!(app.panel, Some(Panel::GearSets(SetPicker::Required)));
    let _ = app.gear_set_picker(SetPicker::Required);

    let _ = app.gear_event(Event::RemoveSet(3));
    let _ = app.gear_event(Event::AddSet(0));
    let _ = app.gear_set_picker(SetPicker::Required);
    let _ = app.gear_event(Event::AddSet(3));
    let _ = app.gear_event(Event::AddSet(1));
    assert_eq!(
        app.fitting.goal().sets,
        ["HealthSet", "HealthSet", "DefenseSet"]
    );
    let _ = app.gear_event(Event::RemoveSet(0));
    assert_eq!(app.fitting.goal().sets, ["HealthSet", "DefenseSet"]);
    let _ = app.gear_event(Event::Exclude(0));
    assert_eq!(app.fitting.goal().sets, ["DefenseSet"]);
    let _ = app.gear_event(Event::AddSet(0));
    assert!(!app.fitting.excluded[0]);
    let _ = app.gear_event(Event::ClearSets);
    assert!(app.fitting.goal().sets.is_empty());

    // CycleSet naturally stacks 2-piece sets (0 -> 1 -> 2 -> 3 -> 0) and toggles 4-piece sets.
    let _ = app.gear_event(Event::CycleSet(0));
    assert_eq!(app.fitting.goal().sets, ["HealthSet"]);
    let _ = app.gear_event(Event::CycleSet(0));
    assert_eq!(app.fitting.goal().sets, ["HealthSet", "HealthSet"]);
    let _ = app.gear_event(Event::CycleSet(0));
    assert_eq!(
        app.fitting.goal().sets,
        ["HealthSet", "HealthSet", "HealthSet"]
    );
    let _ = app.gear_event(Event::CycleSet(0));
    assert!(app.fitting.goal().sets.is_empty());

    let _ = app.gear_event(Event::CycleSet(3));
    let _ = app.gear_event(Event::CycleSet(0));
    assert_eq!(app.fitting.goal().sets, ["SpeedSet", "HealthSet"]);
    // When full (4+2), clicking the 2-piece set again clears it instead of ignoring the click.
    let _ = app.gear_event(Event::CycleSet(0));
    assert_eq!(app.fitting.goal().sets, ["SpeedSet"]);
    let _ = app.gear_event(Event::CycleSet(3));
    assert!(app.fitting.goal().sets.is_empty());

    // Verify every card stays uniform width/height and fits cleanly in the modal bounds.
    use iced::advanced::{Layout, layout, widget::Tree};
    let renderer = test_renderer();
    let max_size = Size::new(516., 516.);
    let assert_fits = |app: &ShopBotApp, mode: SetPicker| {
        let mut control = app.gear_set_picker(mode);
        let mut tree = Tree::new(control.as_widget());
        let node = control.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, max_size),
        );
        let panel = Layout::new(&node);
        assert!(panel.bounds().width <= max_size.width);
        assert!(panel.bounds().height <= max_size.height);
        // Every card's icon and label must be vertically centered inside the 36px card.
        let list = panel.child(0);
        for row_layout in list.children().skip(2) {
            if row_layout.children().count() == 0 {
                continue;
            }
            for cell in row_layout.children() {
                let card = cell.bounds();
                if (card.height - 36.).abs() > 0.5 {
                    continue;
                }
                let row = cell.child(0);
                for item in row.children() {
                    let b = item.bounds();
                    if b.height <= 0. || b.width <= 0. {
                        continue;
                    }
                    assert!(
                        (b.center_y() - card.center_y()).abs() <= 1.0,
                        "card child not vertically centered: child={b:?}, card={card:?}"
                    );
                }
            }
        }
    };
    assert_fits(&app, SetPicker::Required);
    assert_fits(&app, SetPicker::Excluded);
    let _ = app.gear_event(Event::CycleSet(0));
    let _ = app.gear_event(Event::CycleSet(0));
    let _ = app.gear_event(Event::CycleSet(1));
    assert_fits(&app, SetPicker::Required);

    // Grouping keeps scattered duplicates adjacent in UI without mutating slot order.
    assert_eq!(ordered_sets(&[Some(0), Some(1), Some(0)]), vec![0, 0, 1]);

    // Removing an already-active excluded Prefer(i) works instead of getting stuck.
    app.fitting.tags.insert(Tag::Prefer(0));
    app.fitting.excluded[0] = true;
    let _ = app.gear_event(Event::ToggleTag(Tag::Prefer(0)));
    assert!(!app.fitting.tags.contains(&Tag::Prefer(0)));

    // Switching away to OpenSets closes the current menu and replaces the tag panel.
    let _ = app.gear_event(Event::OpenTags);
    let _ = app.gear_event(Event::ReferenceMenu(true));
    assert_eq!(app.panel, Some(Panel::GearTags));
    let _ = app.gear_event(Event::OpenSets(SetPicker::Required));
    assert_eq!(app.panel, Some(Panel::GearSets(SetPicker::Required)));
    assert!(!app.fitting.reference_menu);

    // Entering frontier mode clears stale editing_link state cleanly.
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1003".into();
    let link = Tag::Link(gear::Link {
        factors: 0b1100,
        ..Default::default()
    });
    let _ = app.gear_event(Event::ToggleTag(link));
    let _ = app.gear_event(Event::EditLink(Some(link)));
    assert_eq!(app.fitting.editing_link, Some(link));
    let _ = app.gear_event(Event::Analysis(Some(
        app.fitting.suggested_analysis(&app.fitting.goal()),
    )));
    assert!(app.fitting.editing_link.is_none());
}

#[test]
fn dual_attack_filters_round_trip_and_reset() {
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1001".into();
    let _ = app.gear_event(Event::Minimum(8, "11".into()));
    let _ = app.gear_event(Event::Maximum(8, "19".into()));
    let _ = app.gear_event(Event::Weight(8, 7));
    let goal = app.fitting.goal();
    assert_eq!(goal.minimum[8], 11.);
    assert_eq!(goal.maximum[8], Some(19.));
    assert_eq!(goal.weights[8], 7);
    let _ = app.gear_event(Event::Reset);
    assert_eq!(app.fitting.goal().minimum[8], 0.);
    assert_eq!(app.fitting.goal().maximum[8], None);
    assert_eq!(app.fitting.goal().weights[8], 0);
    app.fitting.apply_goal(goal);
    assert_eq!(app.fitting.inputs[8], "11");
    assert_eq!(app.fitting.limits[8], "19");
    assert_eq!(app.fitting.weights[8], 7);
}

#[test]
fn effective_hp_uses_the_selected_heroes_health_and_defense() {
    let catalog = Catalog::embedded().unwrap();
    assert_eq!(gear::effective_hp(catalog.heroes["c1001"].base), 18876.);
    assert_eq!(gear::effective_hp(catalog.heroes["c1002"].base), 21333.);
}

#[test]
fn bonus_menus_keep_grade_and_edit_the_draft_only() {
    let catalog = Catalog::embedded().unwrap();
    let hero = &catalog.heroes["c1002"];
    let personal = ImprintChoice {
        grade: 7,
        team: false,
    };
    let team = alternate_imprint(hero, personal).unwrap();
    assert!(team.team && team.grade == personal.grade);
    assert_eq!(alternate_imprint(hero, team), Some(personal));
    let mut app = ShopBotApp::default();
    let _ = app.gear_event(Event::Menu(Some(BonusMenu::Imprint)));
    assert_eq!(app.fitting.menu, Some(BonusMenu::Imprint));
    let _ = app.gear_event(Event::Imprint(Some(team)));
    assert!(app.fitting.menu.is_none());
    assert_eq!(app.fitting.goal().imprint, Some(team));
    let _ = app.gear_event(Event::Menu(Some(BonusMenu::Exclusive)));
    let _ = app.gear_event(Event::ExclusiveValue(8));
    let _ = app.gear_event(Event::ExclusiveValue(16));
    let _ = app.gear_event(Event::ArtifactLevel(30));
    assert!(app.fitting.menu.is_none() && !app.fitting.running);
    let goal = app.fitting.goal();
    assert_eq!(goal.accessories.exclusive_value, Some(16));
    assert_eq!(goal.accessories.level, Some(30));
}

#[test]
fn reset_clears_plans_applied_goal_and_counts() {
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1001".into();
    let path = std::env::temp_dir().join(format!("gear-reset-{}.json", std::process::id()));
    let pieces: Vec<_> = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"]
        .into_iter()
        .enumerate()
        .map(|(slot, name)| {
            serde_json::json!({"gear":name, "id":slot+1, "set":"HealthSet",
            "level":85,"enhance":15,"main":{"type":"Attack","value":100},"substats":[]})
        })
        .collect();
    gear::save_json(&path, &pieces).unwrap();
    app.fitting.inventory = Some(Arc::new(Inventory::load(&path).unwrap()));
    std::fs::remove_file(path).unwrap();
    // 模拟已生成过一轮配装：有方案、已应用条件（纯净会让右侧三件计数归零）。
    app.fitting.style = Some(Style::Tank);
    app.fitting.strict = true;
    app.fitting.full_sets = true;
    app.fitting.include_equipped = true;
    app.fitting.weights[3] = 5;
    app.fitting.inputs[0] = "100".into();
    app.fitting.accessories = Accessories {
        artifact: Some("efk01".into()),
        level: Some(15),
        exclusive_value: None,
        imported: true,
        ..Default::default()
    };
    app.fitting.imprint = Some(ImprintChoice::default());
    app.fitting.excluded[0] = true; // 排除生命套装：六件均为生命套，计数归零
    app.fitting.applied = Some(app.fitting.goal());
    app.fitting.plans = Arc::new(vec![Build {
        stats: [0.; LABELS.len()],
        overflow: Default::default(),
        accessories: Accessories::default(),
        imprint: None,
        score: 0.,
        score_detail: Default::default(),
        sets: vec![],
        pieces: vec![],
        approximate: false,
    }]);
    app.fitting.sort = Some((Metric::Score, true));
    app.fitting.refresh_counts();
    assert_eq!(app.fitting.available, [0, 0, 0, 0, 0, 0]);

    let _ = app.gear_event(Event::Reset);

    // 回到未生成配装时：方案清空、已应用条件清空、可用件数按默认条件重数。
    assert!(app.fitting.plans.is_empty());
    assert!(app.fitting.applied.is_none());
    assert_eq!(app.fitting.selected, 0);
    assert!(app.fitting.sort.is_none());
    assert!(!app.fitting.changed());
    assert_eq!(app.fitting.available, [1, 1, 1, 1, 1, 1]);
    let goal = app.fitting.goal();
    assert_eq!(goal.style, None);
    assert!(!goal.strict && !goal.full_sets && !goal.include_equipped);
    assert_eq!(goal.weights, [0; LABELS.len()]);
    assert_eq!(goal.minimum, [0.; LABELS.len()]);
    assert_eq!(goal.accessories, Accessories::default());
    assert_eq!(goal.imprint, None);
    assert!(goal.excluded_sets.is_empty());
}

#[test]
fn panel_preview_reflects_draft_accessories_imprint_and_exclusive() {
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    // 神器：等级 0 → 30，攻击面板随草稿变化（无需重新生成配装）。
    app.fitting.hero = "c1106".into();
    let senya = app.fitting.current().unwrap().clone();
    app.fitting.accessories = Accessories {
        artifact: Some("efk01".into()),
        level: Some(0),
        exclusive_value: None,
        imported: true,
        ..Default::default()
    };
    let low = panel_preview(&senya, &app.fitting, None, None).0;
    app.fitting.accessories.level = Some(30);
    let high = panel_preview(&senya, &app.fitting, None, None).0;
    assert!(high[0] > low[0], "神器等级应反映到属性面板预览");
    // 刻印：自身满级相对不选，生命应上升。
    app.fitting.hero = "c1002".into();
    let hero = app.fitting.current().unwrap().clone();
    app.fitting.accessories = Accessories::default();
    let plain = panel_preview(&hero, &app.fitting, None, None).0;
    app.fitting.imprint = Some(ImprintChoice {
        grade: 7,
        team: false,
    });
    let imprinted = panel_preview(&hero, &app.fitting, None, None).0;
    assert!(imprinted[1] > plain[1], "刻印应反映到属性面板预览");
    // 专属装备：数值取下限→上限，对应属性应上升。
    let path =
        std::env::temp_dir().join(format!("gear-panel-exclusive-{}.json", std::process::id()));
    gear::save_json(
        &path,
        &serde_json::json!({
            "heroes":[{"code":"c1002","id":"u1","exclusiveEquipment":123,"eeNumber":16}],
            "items":[{"id":123,"code":"exc100201","equippedById":"u1"}],
        }),
    )
    .unwrap();
    let inventory = Inventory::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    app.fitting.inventory = Some(Arc::new(inventory));
    app.fitting.imprint = None;
    let exclusive = Accessories::exclusive(&hero, app.fitting.inventory.as_deref()).unwrap();
    let range = exclusive.range.unwrap();
    if range.max > range.min {
        let index = range.stat_index();
        app.fitting.accessories.exclusive_value = Some(range.min);
        let lo = panel_preview(&hero, &app.fitting, None, None).0;
        app.fitting.accessories.exclusive_value = Some(range.max);
        let hi = panel_preview(&hero, &app.fitting, None, None).0;
        assert!(hi[index] > lo[index], "专属数值应反映到属性面板预览");
    }
}

#[test]
fn range_controls_and_preview_are_consistent() {
    use range::Edit;
    let mut app = ShopBotApp::default();
    let state = &mut app.fitting;
    state.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    state.hero = "c1001".into();
    let path = std::env::temp_dir().join(format!("range-ui-{}.json", std::process::id()));
    let mut items = vec![];
    for name in ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"] {
        for (level, grade, enhance) in [(85, 4, 12), (90, 5, 15)] {
            items.push(serde_json::json!({"gear":name,"set":"HealthSet","level":level,"grade":grade,"enhance":enhance,"main":{"type":"HealthPercent","value":if level==85 {40}else{10}},"substats":[]}));
        }
    }
    gear::save_json(&path, &items).unwrap();
    state.inventory = Some(Arc::new(Inventory::load(&path).unwrap()));
    std::fs::remove_file(path).unwrap();
    state.invalidate();
    assert_eq!(state.available, [2; 6]);
    let revision = state.revision;
    let _ = app.gear_event(Event::Range(Edit::Show(true)));
    assert_eq!(app.fitting.revision, revision);
    let _ = app.gear_event(Event::Range(Edit::Objective(1)));
    let sorted = app.fitting.goal();
    let revision = app.fitting.revision;
    let _ = app.gear_event(Event::Range(Edit::Inspect(3)));
    assert_eq!(app.fitting.revision, revision);
    assert_eq!(app.fitting.goal(), sorted);
    assert_eq!(sorted.damage_skill, Some(1));
    for event in [
        Edit::Resist("36".into()),
        Edit::Resist("101".into()),
        Edit::Hit(3),
        Edit::Burn,
    ] {
        let _ = app.gear_event(Event::Range(event));
    }
    let goal = app.fitting.goal();
    assert_eq!(goal.battle.pen_resist, 36);
    assert_eq!(goal.battle.hit, 3);
    assert!(goal.battle.soulburn);
    assert_eq!(goal.damage_skill, Some(1));
    assert_eq!(goal.min_score, 0);
    app.fitting.reset();
    app.fitting
        .apply_goal(serde_json::from_value(serde_json::json!(goal)).unwrap());
    assert_eq!(app.fitting.goal(), goal);
    let _ = app.gear_event(Event::Range(Edit::ResetFight));
    assert_eq!(app.fitting.goal().battle.pen_resist, 0);
    assert!(!app.fitting.goal().battle.soulburn);
    assert_eq!(app.fitting.goal().damage_skill, Some(1));
    let _ = app.gear_event(Event::Range(Edit::Objective(0)));
    assert!(app.fitting.goal().damage_skill.is_none());
    let _ = app.gear_event(Event::AddSet(3));
    assert!(app.fitting.range_problem().unwrap().contains("速度"));
    let _ = app.gear_event(Event::Range(Edit::Show(false)));
    // 库存只有生命套。排除该套后，缺件提示不应切换到伤害页。
    let _ = app.gear_event(Event::Exclude(
        SETS.iter().position(|set| set.0 == "HealthSet").unwrap(),
    ));
    let _ = app.gear_event(Event::Solve);
    assert!(!app.fitting.range.open && !app.fitting.running);
    let entry = app.fitting.notices.first_mut().unwrap();
    assert_eq!(entry.kind, Notice::Warning);
    assert!(entry.message.contains("排除套装"));
    assert!(entry.message.contains(SLOTS[0]));
    entry.last_tick -= Duration::from_secs(4);
    let _ = app.gear_event(Event::AnimationCleanup);
    assert!(app.fitting.notices.is_empty());
}

#[test]
fn required_sets_cannot_use_the_same_slot_twice() {
    let mut slots = [0; SETS.len()];
    slots[3] = 0b001111;
    slots[0] = 0b011100;
    let sets = [Some(3), Some(0), None];
    assert!(range::set_conflict(sets, slots).is_some());
    slots[0] |= 0b100000;
    assert!(range::set_conflict(sets, slots).is_none());
    assert!(range::set_conflict([Some(0); 3], slots).is_some());
}

#[test]
fn soulburn_effect_is_text_only_inside_the_toggle_tooltip() {
    use iced::advanced::{Layout, Shell, clipboard, layout, widget::Tree};
    use iced::mouse::{Button, Cursor, Event as Mouse};
    let catalog = Catalog::embedded().unwrap();
    let hero = &catalog.heroes["c1005"];
    let skill = gear::skills::preview(hero, 3, false).unwrap();
    assert_eq!(
        skill.burn,
        "消耗10点灵魂 · 此技能赋予的强化效果持续回合数增加1回合。"
    );
    let renderer = test_renderer();
    let size = Size::new(360., 120.);
    let viewport = iced::Rectangle::with_size(size);
    let mut control = range::burn_control(skill, false).unwrap();
    let mut tree = Tree::new(control.as_widget());
    let node = control.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let tooltip = &tree.children[0];
    assert_eq!(tooltip.children.len(), 2);
    let trigger = &tooltip.children[0].children[0];
    assert_eq!(trigger.children[0].children.len(), 2);
    let tip = &tooltip.children[1];
    let expected: Element<'_, Message> = text(&skill.burn).into();
    assert_eq!(tip.tag, expected.as_widget().tag());
    assert!(tip.children.is_empty());
    let mut messages = Vec::new();
    for event in [
        Mouse::ButtonPressed(Button::Left),
        Mouse::ButtonReleased(Button::Left),
    ] {
        control.as_widget_mut().update(
            &mut tree,
            &iced::Event::Mouse(event),
            Layout::new(&node),
            Cursor::Available(node.bounds().center()),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &viewport,
        );
    }
    assert!(matches!(
        messages.as_slice(),
        [Message::Gear(Event::Range(range::Edit::Burn))]
    ));
    let plain = gear::skills::preview(hero, 1, false).unwrap();
    assert!(range::burn_control(plain, false).is_none());
}

#[test]
fn range_panel_fits_compact_and_regular_layout_offscreen() {
    use iced::advanced::{layout, widget::Tree};
    platform::install_cjk_font();
    let renderer = test_renderer();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1170".into();
    for open in [true, false] {
        let _ = app.gear_event(Event::Range(range::Edit::Show(open)));
        for (width, height) in [(338., 392.), (460., 478.)] {
            let mut controls = app.gear_conditions(width < 400.);
            let mut tree = Tree::new(controls.as_widget());
            let node = controls.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, Size::new(width, height)),
            );
            let controls = node.children().last().unwrap();
            assert!(
                controls
                    .children()
                    .iter()
                    .all(|item| item.bounds().x + item.bounds().width <= width + 1.),
                "{:?}",
                controls.children()
            );
            let body = &node.children()[3].children()[1];
            if open {
                let table = &body.children()[0];
                assert_eq!(table.children().len(), 4);
                let header = &table.children()[0];
                assert_eq!(header.children().len(), 6);
                for row in [
                    table.children()[1].children()[0].clone(),
                    table.children()[3].children()[0].clone(),
                ] {
                    assert_eq!(row.children().len(), 6);
                    for (label, value) in header.children().iter().zip(row.children()).skip(1) {
                        assert!((label.bounds().x - value.bounds().x).abs() < 1.);
                        assert!(value.size().width >= 52.);
                    }
                }
                assert_eq!(table.children()[2].children()[0].children().len(), 2);
                let scroll = &body.children()[2];
                assert!(scroll.size().height >= 60., "{:?}", scroll.size());
                let settings = &scroll.children()[0];
                assert_eq!(settings.children()[0].children().len(), 4); // 图标 + 斐妮 S1 + 烧魂 + 排序
                assert_eq!(settings.children()[1].size().height, 1.); // 技能标题与内容区之间的分割线
                let groups = settings.children()[2].children()[0].children();
                let values = groups[4].children();
                assert_eq!(values.len(), 3);
                assert_eq!(values[2].children().len(), 2);
                let defense = values[1].children();
                assert_eq!(defense.len(), 3);
                assert_eq!(defense[0].bounds().x, groups[2].children()[1].bounds().x);
                assert!(
                    defense
                        .iter()
                        .all(|col| (col.size().width - defense[0].size().width).abs() < 1.)
                );
                for (index, rows) in [(0, 4), (2, 2)] {
                    let pairs = groups[index].children()[1].children();
                    assert_eq!(pairs.len(), rows);
                    for pair in pairs {
                        assert_eq!(pair.children().len(), 2);
                        for button in pair.children() {
                            assert_eq!(button.children()[0].children().len(), 2); // 图标和全名
                        }
                        assert!(
                            pair.children()
                                .iter()
                                .all(|button| button.size().height <= 26.)
                        );
                    }
                }
                assert!(settings.size().height > scroll.size().height);
            }
            for (i, child) in body.children().iter().enumerate() {
                let rect = child.bounds();
                if open && i == 1 {
                    assert_eq!(rect.height, 1.);
                    continue;
                }
                assert!(
                    rect.height >= 12.
                        && rect.y + rect.height <= body.size().height + 1.
                        && rect.width <= width + 1.,
                    "{open}, {width}: {rect:?} / {:?}",
                    body.size()
                );
            }
            assert!(node.children().last().unwrap().size().height >= 26.);
        }
    }
}

#[test]
fn nil_adjustments_align_with_target_effects() {
    use iced::advanced::{layout, widget::Tree};
    platform::install_cjk_font();
    let renderer = test_renderer();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1189".into();
    let _ = app.gear_event(Event::Range(range::Edit::Show(true)));
    for width in [338., 460.] {
        let mut panel = app.gear_conditions(width < 400.);
        let mut tree = Tree::new(panel.as_widget());
        let layout = panel.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(width, 478.)),
        );
        let settings = layout.children()[3].children()[1].children()[2].children()[0].children();
        // 标题下方为分割线（index 1），专属机制块置顶在 index 2，与自身/目标标签对齐。
        let mechanism = settings[2].children()[0].children();
        assert_eq!(mechanism[0].bounds().x, mechanism[2].bounds().x);
        assert_eq!(
            settings[3].children()[0].children()[0].bounds().x,
            settings[3].children()[0].children()[2].bounds().x
        );
    }
}

#[test]
fn sanctuary_disables_buff_options_and_uses_red_border() {
    use range::Edit;
    let db = Catalog::embedded().unwrap();
    let hero = &db.heroes["c2181"];
    for index in 0..12 {
        assert_eq!(range::effect_allowed(hero, true, index), index == 7);
        assert!(range::effect_allowed(hero, false, index));
    }
    let style =
        range::effect_style(false, true)(&Theme::Light, iced::widget::button::Status::Active);
    assert_eq!(style.border.color, epic::RED);
    assert_eq!(style.border.width, 1.);
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(db));
    app.fitting.hero = "c2181".into();
    for index in [0, 7, 8] {
        let _ = app.gear_event(Event::Range(Edit::Toggle(index)));
    }
    assert_eq!(
        app.fitting.goal().battle.flags,
        (1 << 0) | (1 << 7) | (1 << 8)
    );
    let _ = app.gear_event(Event::Range(Edit::SwitchForm { passive_s2: true }));
    assert!(app.fitting.range.alternate());
    assert_eq!(app.fitting.goal().battle.flags, 1 << 7);
    let _ = app.gear_event(Event::Range(Edit::Toggle(8)));
    assert_eq!(app.fitting.goal().battle.flags, 1 << 7);
    let _ = app.gear_event(Event::Range(Edit::SwitchForm { passive_s2: true }));
    assert!(!app.fitting.range.alternate());
    let _ = app.gear_event(Event::Range(Edit::Toggle(8)));
    assert_eq!(app.fitting.goal().battle.flags, (1 << 7) | (1 << 8));
}

#[test]
fn form_switch_changes_preview_and_sort_together() {
    use range::Edit;
    let db = Catalog::embedded().unwrap();
    for id in ["c2181", "c2188", "c2185", "c1067"] {
        let hero = &db.heroes[id];
        let mut range = range::Range::default();
        range.edit(Edit::Show(true));
        range.edit(range.inspect_action(hero, 2));
        assert!(matches!(range.inspect_action(hero, 1), Edit::Inspect(1)));
        range.edit(range.inspect_action(hero, 2));
        range.edit(Edit::Objective(2));
        let mut goal = Goal::default();
        range.apply(&mut goal);
        assert!(goal.battle.alternate);
        assert_eq!(goal.damage_skill, Some(2));
        for n in [1, 2] {
            let alt = gear::skills::preview(hero, n, true).unwrap();
            assert!(!alt.multipliers.is_empty(), "{id} S{n}");
            assert_ne!(
                alt.name,
                gear::skills::preview(hero, n, false).unwrap().name
            );
            assert_eq!(
                goal.template_formula(hero, n).is_some(),
                !(id == "c1067" && n == 2)
            );
        }
        range.edit(range.inspect_action(hero, 2));
        range.apply(&mut goal);
        assert!(!goal.battle.alternate);
        assert_eq!(goal.damage_skill.is_none(), matches!(id, "c2181" | "c2188"));
    }
}

#[test]
fn psyche_uses_transformed_art_and_max_crit_even_with_low_gear() {
    for name in ["超越者", "歌姬", "斗神"] {
        assert!(form_effect_icon(name).is_some());
    }
    for name in ["常态", "里安娜", "路西艾拉"] {
        assert!(form_effect_icon(name).is_none());
    }
    let db = Catalog::embedded().unwrap();
    let hero = &db.heroes["c2188"];
    let mut goal = Goal::default();
    let low = [2300., 12000., 1000., 150., 0., 150., 0., 0., 3.];
    let mut capped = low;
    capped[4] = 100.;
    capped[5] = 350.;
    let base = goal
        .template_formula(hero, 1)
        .unwrap()
        .preview(low, std::iter::empty());
    assert_ne!(base[0], base[1]);
    goal.battle.alternate = true;
    for n in [1, 2] {
        let picture = alternate_picture(&hero.id, n).unwrap();
        assert_ne!(
            picture.id(),
            artwork_handle(&format!("skill/c2188/{n}")).unwrap().id()
        );
        let f = goal.template_formula(hero, n).unwrap();
        let values = f.preview(low, std::iter::empty());
        assert_eq!(values, f.preview(capped, std::iter::empty()));
        assert_eq!(values[0], values[1]);
        assert!((values[1].unwrap() - values[2].unwrap() * 3.5).abs() < 2.5);
    }
    assert!(alternate_picture(&hero.id, 3).is_none());
}

#[test]
fn nil_mist_stacks_apply_once_after_attack_modifiers() {
    use range::Edit;
    let db = Catalog::embedded().unwrap();
    let hero = &db.heroes["c1189"];
    assert_eq!(hero.name, "倪尔");
    assert_eq!(&hero.base[..4], &[621., 6034., 775., 100.]);
    assert!(form_effect_icon("毒雾").is_some());
    let mut range = range::Range::default();
    let mut goal = Goal::default();
    range.edit(Edit::Toggle(0));
    for n in [0, 1, 20] {
        range.edit(Edit::PoisonMist(n.to_string()));
        assert!(!range.edit(Edit::PoisonMist("21".into())));
        range.apply(&mut goal);
        let atk = 621. * 1.5 + 350. * f64::from(n);
        assert!(goal.template_formula(hero, 2).is_none());
        for (slot, rate) in [(1, 0.65), (3, 1.)] {
            let f = goal.template_formula(hero, slot).unwrap();
            let values = f.preview(hero.base, std::iter::empty());
            assert_eq!(values[0], Some((atk * rate * 1.871 * 1.3).round()));
            assert_eq!(values[0], values[2]);
            assert_eq!((values[1], values[3]), (None, None));
        }
    }
    range.edit(Edit::ResetFight);
    range.apply(&mut goal);
    assert_eq!(goal.battle.poison_mist, 0);
}

#[test]
fn embedded_art_uses_stored_bytes_and_reuses_handles_across_views() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ui");
    let mut packs = Vec::new();
    for name in ["gear-art.zip", "skill-art.zip", "effect-art.zip"] {
        let Ok(bytes) = std::fs::read(base.join(name)) else {
            return;
        };
        packs.push(bytes);
    }
    for bytes in &packs {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes.as_slice())).unwrap();
        for index in 0..archive.len() {
            let asset = archive.by_index_raw(index).unwrap();
            assert_eq!(
                asset.compression(),
                zip::CompressionMethod::Stored,
                "{}",
                asset.name()
            );
        }
    }
    for key in ["hero/c1005", "skill/c1005/3", "effect/stic_att_up"] {
        let first = artwork_handle(key).unwrap();
        assert!(std::ptr::eq(first, artwork_handle(key).unwrap()));
        assert!(artwork_sized(key, 16, 16).is_some());
    }
    assert!(artwork_handle("hero/unknown").is_none());
}

#[test]
fn every_transformed_slot_has_different_pixels_from_base() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/ui/skill-art.zip");
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes.as_slice())).unwrap();
    for (id, slot, bytes) in [
        (
            "c1067",
            1,
            include_bytes!("../../../../../../assets/ui/gear/sk_c1067_4.png").as_slice(),
        ),
        (
            "c1067",
            2,
            include_bytes!("../../../../../../assets/ui/gear/sk_c1067_5.png").as_slice(),
        ),
        (
            "c2181",
            1,
            include_bytes!("../../../../../../assets/ui/gear/sk_c2181_1t.png").as_slice(),
        ),
        (
            "c2181",
            2,
            include_bytes!("../../../../../../assets/ui/gear/sk_c2181_2.png").as_slice(),
        ),
        (
            "c2185",
            1,
            include_bytes!("../../../../../../assets/ui/gear/sk_c2185_1t.png").as_slice(),
        ),
        (
            "c2185",
            2,
            include_bytes!("../../../../../../assets/ui/gear/sk_c2185_2t.png").as_slice(),
        ),
        (
            "c2188",
            1,
            include_bytes!("../../../../../../assets/ui/gear/sk_c2188_1t.png").as_slice(),
        ),
        (
            "c2188",
            2,
            include_bytes!("../../../../../../assets/ui/gear/sk_c2188_2t.png").as_slice(),
        ),
    ] {
        let mut base = Vec::new();
        std::io::Read::read_to_end(
            &mut archive.by_name(&format!("skill/{id}/{slot}")).unwrap(),
            &mut base,
        )
        .unwrap();
        let pixels = |data: &[u8]| ::image::load_from_memory(data).unwrap().to_rgba8();
        if id == "c2181" && slot == 2 {
            // 两张图互换后仍然不同，单独校验决斗火花和神之审判的顺序。
            use sha2::{Digest, Sha256};
            assert_eq!(
                format!("{:x}", Sha256::digest(&base)),
                "f8de523acf7cec0658f36b9f1dce925fb1c11f2b6f4673a913a2ee466e9a5937"
            );
            assert_eq!(
                format!("{:x}", Sha256::digest(bytes)),
                "21da6c6d8c15b7acfe7d5f033a4614d712481f4ce43a6289ad42a866788f3c29"
            );
        }
        assert!(pixels(&base) != pixels(bytes), "{id} S{slot}");
        assert!(alternate_picture(id, slot).is_some());
    }
}

#[test]
fn moro_effects_use_client_icons_only() {
    let db = Catalog::embedded().unwrap();
    let skill = gear::skills::get(&db.heroes["c2187"], 2).unwrap();
    for (name, key) in [
        ("秘策强化效果", ""),
        ("穿透提升", "stic_pen_up"),
        ("穿透大幅提升", "stic_pen_up2"),
        ("大幅速攻", "stic_rush2"),
    ] {
        let effect = skill.effects.iter().find(|e| e.name == name).unwrap();
        assert_eq!(effect.icon, key);
        assert_eq!(skills::effect_icon(effect).is_some(), !key.is_empty());
    }
    for slot in [1, 2] {
        let s = gear::skills::get(&db.heroes["c7016"], slot).unwrap();
        let resolve = s
            .effects
            .iter()
            .find(|e| e.name == "决意（无法解除）")
            .unwrap();
        assert_eq!(resolve.icon, "stic_debt_keep");
        assert!(skills::effect_icon(resolve).is_some());
    }
}

#[test]
fn tag_page_navigation_does_not_change_goal_until_added() {
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c2016".into();
    let before = app.fitting.goal();
    let draft = gear::Link {
        factors: 0b1100,
        ..Default::default()
    };
    let _ = app.gear_event(Event::TagPage(traits::Page::Links));
    let _ = app.gear_event(Event::Draft(draft));
    assert_eq!(app.fitting.goal(), before);
    assert_eq!(app.fitting.tag_page, traits::Page::Links);
    let _ = app.gear_event(Event::ToggleTag(Tag::Link(draft)));
    assert_eq!(app.fitting.tag_draft, gear::Link::default());
    assert_eq!(app.fitting.tag_page, traits::Page::Basics);
    let _ = app.gear_event(Event::TagPage(traits::Page::Links));
    let _ = app.gear_event(Event::ToggleTag(Tag::Link(draft)));
    assert_eq!(app.fitting.tag_page, traits::Page::Links);
    let edited = gear::Link { weight: 3, ..draft };
    let _ = app.gear_event(Event::ToggleTag(Tag::Link(edited)));
    assert_eq!(app.fitting.tags, Tags::from([Tag::Link(edited)]));
    let _ = app.gear_event(Event::EditLink(Some(Tag::Link(edited))));
    assert_eq!(app.fitting.tag_draft, edited);
    let replace = gear::Link {
        factors: (1 << 12) | (1 << 3) | (1 << 7),
        ..edited
    };
    let _ = app.gear_event(Event::ToggleTag(Tag::Link(replace)));
    assert_eq!(app.fitting.tags, Tags::from([Tag::Link(replace)]));
    let _ = app.gear_event(Event::ToggleTag(Tag::Link(edited)));
    assert_eq!(app.fitting.tags.len(), 2);
    let _ = app.gear_event(Event::ToggleTag(Tag::Link(replace)));
    assert_eq!(app.fitting.tags, Tags::from([Tag::Link(edited)]));
    let _ = app.gear_event(Event::ToggleTag(Tag::Skill(1)));
    let _ = app.gear_event(Event::ToggleTag(Tag::Reference(1)));
    let goal = app.fitting.goal();
    app.fitting
        .load_goal(serde_json::from_str(&serde_json::to_string(&goal).unwrap()).unwrap());
    assert_eq!(app.fitting.goal(), goal);
    let _ = app.gear_event(Event::ToggleTag(Tag::Slow));
    assert!(!app.fitting.tags.contains(&Tag::Link(edited)));
    let _ = app.gear_event(Event::Hero("c1133".into()));
    let before = app.fitting.goal();
    let control = app
        .fitting
        .current()
        .unwrap()
        .ranked_builds()
        .iter()
        .position(|b| b.name == "速控")
        .unwrap();
    let child_tags = |app: &ShopBotApp| {
        let goal = app.fitting.goal();
        let el = app.fitting.hero_tags(&goal);
        let tree = iced::advanced::widget::Tree::new(el.as_widget());
        (tree.children[0].tag, tree.children[2].tag)
    };
    let closed_tags = child_tags(&app);
    let _ = app.gear_event(Event::ReferenceMenu(true));
    assert!(app.fitting.reference_menu);
    assert_eq!(child_tags(&app), closed_tags);
    let _ = app.gear_event(Event::ReferenceMenu(false));
    assert!(!app.fitting.reference_menu);
    assert_eq!(child_tags(&app), closed_tags);
    let _ = app.gear_event(Event::ReferenceMenu(true));
    let _ = app.gear_event(Event::ReferenceBuild(control));
    assert!(!app.fitting.reference_menu);

    assert_eq!(app.fitting.goal(), before);
    let _ = app.gear_event(Event::ToggleTag(Tag::Reference(6)));
    assert_eq!(app.fitting.goal().reference_build, control);
    let display = app.fitting.tag_summary();
    let _ = app.gear_event(Event::ReferenceBuild(0));
    assert_ne!(app.fitting.tag_summary(), display);
    let _ = app.gear_event(Event::ToggleTag(Tag::Reference(4)));
    let _ = app.gear_event(Event::ReferenceBuild(control));
    assert!(!app.fitting.tags.contains(&Tag::Reference(4)));
    assert!(app.fitting.tags.contains(&Tag::Reference(6)));
}

#[test]
fn render_tag_pages() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    use iced::mouse::Cursor;
    let mut renderer = test_renderer();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1003".into();
    app.fitting.tags = Tags::from([
        Tag::Support,
        Tag::Tank,
        Tag::Prefer(3),
        Tag::Prefer(9),
        Tag::Shield(2),
        Tag::Defense,
        Tag::Cycling,
        Tag::Reference(2),
    ]);
    app.fitting.tag_draft = gear::Link {
        factors: 0b1100,
        ..Default::default()
    };
    for (page, frontier) in [
        (traits::Page::Basics, false),
        (traits::Page::Hero, false),
        (traits::Page::Links, false),
        (traits::Page::Links, true),
    ] {
        if frontier {
            app.fitting.analysis = Some(app.fitting.suggested_analysis(&app.fitting.goal()));
        }
        app.fitting.tag_page = page;
        let size = Size::new(640., TAG_PANEL_HEIGHT as f32);
        let viewport = iced::Rectangle::with_size(size);
        renderer.reset(viewport);
        let mut control = app.gear_tags();
        let mut tree = Tree::new(control.as_widget());
        let node = control.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let panel = Layout::new(&node);
        let scroll = panel.child(0).child(2);
        let body = scroll.child(0);
        assert_eq!(
            body.children().count(),
            if page == traits::Page::Basics { 3 } else { 1 }
        );
        assert!(body.bounds().width <= size.width);
        assert!(
            body.bounds().height <= scroll.bounds().height + 0.5,
            "page {page:?} overflowed scroll viewport: body={} > scroll={}",
            body.bounds().height,
            scroll.bounds().height
        );
        control.as_widget_mut().update(
            &mut tree,
            &iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            )),
            panel,
            Cursor::Unavailable,
            &renderer,
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut Vec::new()),
            &viewport,
        );
        control.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &Default::default(),
            panel,
            Cursor::Unavailable,
            &viewport,
        );
        let pixels = renderer.screenshot(Size::new(640, TAG_PANEL_HEIGHT), 1., iced::Color::BLACK);
        let (pixels, _) = pixels.as_chunks::<4>();
        assert!(
            pixels
                .iter()
                .filter(|p| p[1] > 200 && p[0] < 150 && p[2] > 160)
                .count()
                > 200
        );
    }

    // 全部 396 位英雄在「技能与参考」页都应一页展示无滚动条。
    app.fitting.tag_page = traits::Page::Hero;
    app.fitting.analysis = None;
    let size = Size::new(640., TAG_PANEL_HEIGHT as f32);
    let ids: Vec<String> = app
        .fitting
        .catalog
        .as_ref()
        .unwrap()
        .heroes
        .keys()
        .cloned()
        .collect();
    for id in ids {
        app.fitting.hero = id.clone();
        let mut control = app.gear_tags();
        let mut tree = Tree::new(control.as_widget());
        let node = control.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let panel = Layout::new(&node);
        let scroll = panel.child(0).child(2);
        let body = scroll.child(0);
        assert!(
            body.bounds().height <= scroll.bounds().height + 0.5,
            "hero {id} overflowed Hero tab: body={} > scroll={}",
            body.bounds().height,
            scroll.bounds().height
        );
    }
}

#[test]
fn tag_tabs_keep_fixed_bounds_and_animate_smoothly() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    use iced::mouse::Cursor;
    let mut renderer = test_renderer();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1003".into();
    let size = Size::new(640., TAG_PANEL_HEIGHT as f32);
    let viewport = iced::Rectangle::with_size(size);

    let measure = |app: &ShopBotApp| {
        let mut control = app.gear_tags();
        let mut tree = Tree::new(control.as_widget());
        let node = control.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let panel = Layout::new(&node);
        let tab_bar = panel.child(0).child(1);
        let tab_row = tab_bar.child(0);
        let tab_bounds = [
            tab_row.child(0).bounds(),
            tab_row.child(1).bounds(),
            tab_row.child(2).bounds(),
        ];
        (panel.bounds(), tab_bar.bounds(), tab_bounds)
    };

    let (base_panel, base_bar, base_tabs) = measure(&app);
    assert_eq!(base_panel.height, size.height);

    for (page, frontier) in [
        (traits::Page::Hero, false),
        (traits::Page::Links, false),
        (traits::Page::Links, true),
        (traits::Page::Basics, false),
    ] {
        app.fitting.analysis =
            frontier.then(|| app.fitting.suggested_analysis(&app.fitting.goal()));
        app.fitting.tag_page = page;
        let (panel_bounds, bar_bounds, tab_bounds) = measure(&app);
        assert_eq!(panel_bounds, base_panel);
        assert_eq!(bar_bounds, base_bar);
        assert_eq!(tab_bounds, base_tabs);
    }

    // 真实的窗口树在重建 view 时保持，逐帧验证中断、重新定向和收帧。
    use iced::advanced::{Shell, clipboard};
    use iced::window::RedrawRequest::{NextFrame, Wait};
    let window = window::Id::unique();
    let mut tree = Tree::new(app.view(window).as_widget());
    let start = Instant::now();
    let mut redraw = |app: &ShopBotApp, millis| {
        let mut view = app.view(window);
        tree.diff(view.as_widget());
        let size = Size::new(1280., 800.);
        let node = view.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        view.as_widget_mut().update(
            &mut tree,
            &iced::Event::Window(window::Event::RedrawRequested(
                start + Duration::from_millis(millis),
            )),
            Layout::new(&node),
            Cursor::Unavailable,
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &iced::Rectangle::with_size(size),
        );
        shell.redraw_request()
    };
    let _ = app.gear_event(Event::OpenTags);
    assert_eq!(redraw(&app, 0), NextFrame);
    assert_eq!(redraw(&app, 80), NextFrame);
    let _ = app.update(Message::Dismiss);
    assert_eq!(redraw(&app, 90), NextFrame);
    assert_eq!(redraw(&app, 300), Wait);
    let _ = app.gear_event(Event::OpenTags);
    assert_eq!(redraw(&app, 400), NextFrame);
    assert_eq!(redraw(&app, 700), Wait);
    let _ = app.gear_event(Event::TagPage(traits::Page::Links));
    assert_eq!(redraw(&app, 720), NextFrame);
    assert_eq!(redraw(&app, 820), NextFrame);
    assert_eq!(redraw(&app, 1000), Wait);

    let pair = app.fitting.suggested_analysis(&app.fitting.goal());
    // 二级选项可以回弹，但必须在 160ms 后停稳，单独切换不重播更长的页面过渡。
    for (index, event) in [
        Event::Analysis(Some(pair)),
        Event::ChooseAxis(true),
        Event::ChooseAxis(false),
        Event::Analysis(None),
    ]
    .into_iter()
    .enumerate()
    {
        let _ = app.gear_event(event);
        let at = 1100 + index as u64 * 200;
        let _ = redraw(&app, at);
        assert_eq!(redraw(&app, at + 165), Wait);
    }

    // 评分模式与下方属性行首列对齐。
    let mut links_view = app.gear_tags();
    let mut links_tree = Tree::new(links_view.as_widget());
    let links_node = links_view.as_widget_mut().layout(
        &mut links_tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let links_panel = Layout::new(&links_node);
    let links_body = links_panel.child(0).child(2).child(0).child(0);
    let mode_first_btn = links_body.child(0).child(1).bounds();
    let next_row_first = links_body.child(1).child(1).bounds();
    assert!((next_row_first.x - mode_first_btn.x).abs() <= 0.5);
    drop(links_view);

    let _ = app.gear_event(Event::TagPage(traits::Page::Hero));
    assert_eq!(app.fitting.tag_page, traits::Page::Hero);

    // 复用上一页的树，绘制切换中的内容和滑动指示条。
    renderer.reset(viewport);
    let mut control = app.gear_tags();
    let mut tree = links_tree;
    tree.diff(control.as_widget());
    let node = control.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let panel = Layout::new(&node);
    control.as_widget().draw(
        &tree,
        &mut renderer,
        &Theme::Dark,
        &Default::default(),
        panel,
        Cursor::Unavailable,
        &viewport,
    );
    drop(control);
}

#[test]
fn header_help_leads_auto_and_new_link_follows_existing_links() {
    use iced::advanced::{Layout, layout, widget::Tree};
    let renderer = test_renderer();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1003".into();
    let size = Size::new(640., TAG_PANEL_HEIGHT as f32);
    let measure = |app: &ShopBotApp| {
        let mut control = app.gear_tags();
        let mut tree = Tree::new(control.as_widget());
        let node = control.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let panel = Layout::new(&node);
        let header = panel.child(0).child(0);
        let help = header.child(2).bounds();
        let auto = header.child(3).bounds();
        let done = header.child(4).bounds();
        assert!(
            help.x + help.width <= auto.x,
            "help should sit left of auto"
        );
        assert!(
            auto.x + auto.width <= done.x,
            "auto should sit left of done"
        );
        let row = panel.child(0).child(2).child(0).child(0).child(2);
        let bounds = row.bounds();
        let cell = |i: usize| row.child(i).bounds();
        (bounds, cell(1), cell(2), cell(3), cell(4))
    };

    let (_, first, second, ..) = measure(&app);
    assert!(first.x < second.x, "new link should follow an empty slot");
    assert!((first.width - second.width).abs() < 0.5);

    let _ = app.gear_event(Event::ToggleTag(Tag::Link(gear::Link {
        factors: 0b1100,
        ..Default::default()
    })));
    let (row, chip, new_button, third, fourth) = measure(&app);
    assert!(
        chip.x < new_button.x,
        "new link should come after existing link"
    );
    assert!(new_button.x < third.x && third.x < fourth.x);
    for cell in [chip, new_button, third, fourth] {
        assert!((cell.width - chip.width).abs() < 0.5);
        assert!(cell.x + cell.width <= row.x + row.width + 0.5);
    }

    use iced::advanced::{Shell, clipboard};
    use iced::mouse::{Cursor, Event as Mouse};
    let renderer = test_renderer();
    let viewport = iced::Rectangle::with_size(size);
    let mut control = app.gear_tags();
    let mut tree = Tree::new(control.as_widget());
    let node = control.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let panel = Layout::new(&node);
    let chip = panel
        .child(0)
        .child(2)
        .child(0)
        .child(0)
        .child(2)
        .child(1)
        .bounds();
    let mut scratch = Vec::new();
    let mut mouse = |pos: iced::Point, delay: Option<Duration>| {
        control.as_widget_mut().update(
            &mut tree,
            &iced::Event::Mouse(Mouse::CursorMoved { position: pos }),
            panel,
            Cursor::Available(pos),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut scratch),
            &viewport,
        );
        if let Some(d) = delay {
            std::thread::sleep(d + Duration::from_millis(25));
            control.as_widget_mut().update(
                &mut tree,
                &iced::Event::Window(window::Event::RedrawRequested(Instant::now())),
                panel,
                Cursor::Available(pos),
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut scratch),
                &viewport,
            );
        }
        control
            .as_widget_mut()
            .overlay(&mut tree, panel, &renderer, &viewport, iced::Vector::ZERO)
            .is_some()
    };
    assert!(
        !mouse(chip.center(), None),
        "link chip should wait for delay before revealing details"
    );
    assert!(
        mouse(chip.center(), Some(epic::TIP_DETAIL)),
        "link chip should reveal its details on hover"
    );
    assert!(!mouse(panel.bounds().center(), Some(epic::TIP_DETAIL)));
}

#[test]
fn cloud_panel_renders_login_and_session_states() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    let mut renderer = test_renderer();
    let mut app = ShopBotApp::default();
    let _ = app.gear_event(Event::CloudEmail("me@example.com".into()));
    let _ = app.gear_event(Event::CloudCode("123456".into()));
    assert_eq!(app.fitting.cloud_email, "me@example.com");
    assert_eq!(app.fitting.cloud_code, "123456");
    let size = Size::new(500., 420.);
    for email in [None, Some("me@example.com".into())] {
        app.fitting.cloud = email;
        renderer.reset(iced::Rectangle::with_size(size));
        let mut control = app.gear_cloud();
        let mut tree = Tree::new(control.as_widget());
        let node = control.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        assert!(Layout::new(&node).bounds().height <= size.height);
    }
    // AskSync opens confirmation overlay without starting sync; CancelSync closes it.
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    let _ = app.gear_event(Event::CloudAskSync);
    assert!(app.fitting.cloud_confirm);
    assert_eq!(app.fitting.cloud_stage, cloud::Stage::Idle);
    let mut confirm_view = app.gear_cloud();
    let mut tree = Tree::new(confirm_view.as_widget());
    let node = confirm_view.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(920., 680.)),
    );
    assert!(Layout::new(&node).bounds().width <= 920.);
    drop(confirm_view);
    let _ = app.gear_event(Event::CloudCancelSync);
    assert!(!app.fitting.cloud_confirm);
}

#[test]
fn cloud_and_capture_cannot_overwrite_each_other() {
    let mut app = ShopBotApp::default();
    app.fitting.capture_busy = true;
    let _ = app.gear_event(Event::CloudLogin);
    assert!(app.fitting.cloud_stage == cloud::Stage::Idle);
    app.fitting.capture_busy = false;
    for stage in [cloud::Stage::Login, cloud::Stage::Sync] {
        app.fitting.cloud_stage = stage;
        let _ = app.gear_event(Event::SniffToggle);
        assert!(app.fitting.sniff.is_none());
        assert!(!app.fitting.capture_busy);
    }
}

#[test]
fn cloud_send_code_cooldown_only_starts_after_success() {
    let mut app = ShopBotApp::default();
    let _ = app.gear_event(Event::CloudEmail("test@example.com".into()));
    let _ = app.gear_event(Event::CloudSendCode);
    assert_eq!(app.fitting.cloud_stage, cloud::Stage::Code);
    assert_eq!(app.fitting.cloud_code_until, None);
    let _ = app.gear_event(Event::CloudCodeSent(Err("请求失败".into())));
    assert_eq!(app.fitting.cloud_code_until, None);
    let _ = app.gear_event(Event::CloudSendCode);
    assert_eq!(app.fitting.cloud_stage, cloud::Stage::Code);
    let before = Instant::now();
    let _ = app.gear_event(Event::CloudCodeSent(Ok(())));
    let until = app.fitting.cloud_code_until.unwrap();
    let start = until - Duration::from_secs(30);
    assert!(start >= before && start <= Instant::now());
    assert_eq!(app.fitting.code_seconds(start), 30);
    assert_eq!(
        app.fitting.next_code_tick(start),
        Some(start + Duration::from_secs(1))
    );
    assert_eq!(
        app.fitting.code_seconds(until - Duration::from_millis(1)),
        1
    );
    assert_eq!(app.fitting.next_code_tick(until), None);
    app.panel = None;
    app.panel = Some(Panel::CloudSync);
    let _ = app.gear_event(Event::CloudSendCode);
    assert_eq!(app.fitting.cloud_stage, cloud::Stage::Idle);
    assert_eq!(app.fitting.cloud_code_until, Some(until));
    app.fitting.cloud_code_until = Some(Instant::now());
    let _ = app.gear_event(Event::CloudSendCode);
    assert_eq!(app.fitting.cloud_stage, cloud::Stage::Code);
}

#[test]
fn changing_cloud_email_discards_old_code() {
    let mut app = ShopBotApp::default();
    let _ = app.gear_event(Event::CloudCode("123456".into()));
    let _ = app.gear_event(Event::CloudEmail("new@example.com".into()));
    assert!(app.fitting.cloud_code.is_empty());
}

#[test]
fn reference_hint_offscreen() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    let db = Catalog::embedded().unwrap();
    let mut renderer = test_renderer();
    let size = Size::new(280., 38.);
    let viewport = iced::Rectangle::with_size(size);
    let mut cases = [false; 4];
    for hero in db.heroes.values() {
        let builds = hero.ranked_builds();
        for build in builds {
            let case = if build.rank == 0 {
                0
            } else if build.sets.contains("散件") {
                1
            } else if build.sets.contains("×3") {
                2
            } else if build.source == "Fribbels" {
                3
            } else {
                continue;
            };
            if cases[case] {
                continue;
            }
            renderer.reset(viewport);
            let mut control = traits::reference_hint(build);
            let mut tree = Tree::new(control.as_widget());
            let node = control.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, size),
            );
            let panel = Layout::new(&node);
            assert!(panel.bounds().width < 280. && panel.bounds().height <= 24.);
            control.as_widget().draw(
                &tree,
                &mut renderer,
                &Theme::Dark,
                &Default::default(),
                panel,
                iced::mouse::Cursor::Unavailable,
                &viewport,
            );
            let pixels = renderer.screenshot(Size::new(280, 38), 1., iced::Color::BLACK);
            let (pixels, _) = pixels.as_chunks::<4>();
            assert!(pixels.iter().filter(|p| p[0] > 90 || p[1] > 90).count() > 100);
            cases[case] = true;
        }
    }
    assert_eq!(cases, [true; 4]);
}

#[test]
fn notice_stack_dedups_pauses_on_hover_and_dismisses_smoothly() {
    let mut notices = Vec::new();
    let mut seq = 0;
    push_notice(&mut notices, &mut seq, Notice::Success, "已存为备选方案");
    push_notice(&mut notices, &mut seq, Notice::Success, "已存为备选方案");
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].count, 2);
    for index in 0..4 {
        push_notice(
            &mut notices,
            &mut seq,
            Notice::Warning,
            format!("提示 {index}"),
        );
    }
    assert_eq!(notices.len(), MAX_NOTICES);
    let now = Instant::now();
    let entry = &mut notices[0];
    entry.set_hovered(true, now);
    entry.advance(now + Duration::from_secs(10));
    assert!(entry.elapsed < entry.duration);
    assert!(entry.is_paused_settled());
    let paused_remaining = entry.remaining();
    assert!((paused_remaining - 1.0).abs() < 0.01);
    // 悬停在倒计时中段同样冻结进度条。
    entry.hovered = false;
    assert!(entry.tick(now + Duration::from_secs(11)));
    entry.set_hovered(true, now + Duration::from_secs(11));
    let mid_remaining = entry.remaining();
    assert!(mid_remaining < 0.9 && mid_remaining > 0.1);
    entry.advance(now + Duration::from_secs(20));
    assert!((entry.remaining() - mid_remaining).abs() < 0.05);
    entry.set_hovered(false, now + Duration::from_secs(20));
    assert!(entry.tick(now + Duration::from_secs(21)));
    assert!(!entry.tick(now + Duration::from_secs(25)));
}

#[test]
fn pressing_a_notice_closes_only_that_card_without_clicking_through() {
    use iced::advanced::{Layout, Shell, clipboard, layout, widget::Tree};
    use iced::mouse::{Button, Cursor, Event as Mouse};
    let mut app = ShopBotApp::default();
    app.fitting.notify(Notice::Warning, "first");
    app.fitting.notify(Notice::Success, "second");
    let now = Instant::now();
    let id = app.fitting.notices[0].id;
    for entry in &mut app.fitting.notices {
        entry.elapsed = 0.5;
        entry.last_tick = now;
    }
    app.fitting.notices[0].set_hovered(true, now);
    let renderer = test_renderer();
    let size = Size::new(800., 400.);
    let viewport = iced::Rectangle::with_size(size);
    let mut messages = Vec::new();
    {
        let behind = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(Message::Dismiss);
        let mut view: Element<'_, Message> = stack![behind, app.gear_notices().unwrap()].into();
        let mut tree = Tree::new(view.as_widget());
        let node = view.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let mut shell = Shell::new(&mut messages);
        view.as_widget_mut().update(
            &mut tree,
            &iced::Event::Mouse(Mouse::ButtonPressed(Button::Left)),
            Layout::new(&node),
            Cursor::Available(IcedPoint::new(575., 55.)),
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &viewport,
        );
        assert!(shell.is_event_captured());
    }
    assert!(!messages.iter().any(|msg| matches!(msg, Message::Dismiss)));
    assert!(
        messages
            .iter()
            .any(|msg| matches!(msg, Message::Gear(Event::NoticeDismiss(key)) if *key == id))
    );
    for msg in messages {
        let _ = app.update(msg);
    }
    assert_eq!(app.fitting.notices.len(), 2);
    let closing = &app.fitting.notices[0];
    assert_eq!(closing.dismissed_at, Some(0.5));
    let deadline = closing.deadline().unwrap();
    let _ = app.gear_event(Event::NoticeDismiss(id));
    let closing = &mut app.fitting.notices[0];
    assert!(
        closing
            .deadline()
            .unwrap()
            .saturating_duration_since(deadline)
            < Duration::from_millis(1)
    );
    assert!(closing.tick(deadline - Duration::from_millis(100)));
    app.fitting
        .notices
        .retain_mut(|entry| entry.tick(deadline + Duration::from_millis(1)));
    assert_eq!(app.fitting.notices.len(), 1);
    assert_eq!(app.fitting.notices[0].message, "first");
}

#[test]
fn notice_slides_horizontally_and_next_card_fills_the_gap() {
    use iced::advanced::{Layout, Renderer as _, Shell, clipboard, layout, widget::Tree};
    use iced::mouse::Cursor;
    let mut app = ShopBotApp::default();
    app.fitting.notify(Notice::Success, "方案已保存");
    app.fitting.notify(Notice::Warning, "请先选择英雄");
    let now = Instant::now();
    for entry in &mut app.fitting.notices {
        entry.elapsed = 0.5;
        entry.last_tick = now;
        entry.hovered = true;
    }
    let mut renderer = test_renderer();
    let size = Size::new(384., 300.);
    let viewport = iced::Rectangle::with_size(size);
    let mut tree = Tree::new(app.gear_notices().unwrap().as_widget());
    let mut render = |app: &ShopBotApp, at| {
        let mut view = app.gear_notices().unwrap();
        tree.diff(view.as_widget());
        renderer.reset(viewport);
        let node = view.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        view.as_widget_mut().update(
            &mut tree,
            &iced::Event::Window(window::Event::RedrawRequested(at)),
            Layout::new(&node),
            Cursor::Unavailable,
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut Vec::new()),
            &viewport,
        );
        view.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &Default::default(),
            Layout::new(&node),
            Cursor::Unavailable,
            &viewport,
        );
        let pixels = renderer.screenshot(Size::new(384, 300), 1., iced::Color::BLACK);
        let rows = pixels
            .as_chunks::<{ 384 * 4 }>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, row)| row[180 * 4 + 1] > 5)
            .map(|(y, _)| y)
            .collect::<Vec<_>>();
        let left = pixels
            .as_chunks::<{ 384 * 4 }>()
            .0
            .get(50)
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .position(|p| p[1] > 5);
        (rows[0], *rows.last().unwrap(), rows.len(), left)
    };
    app.fitting.notices[0].elapsed = 0.;
    let entering = render(&app, now + Duration::from_millis(110));
    app.fitting.notices[0].elapsed = 0.5;
    let before = render(&app, now);
    assert!(entering.3 > before.3);
    let click = Instant::now();
    app.fitting.notices[0].dismiss(click);
    let end = app.fitting.notices[0].deadline().unwrap();
    let during = render(&app, click + Duration::from_millis(110));
    assert!(during.3 > before.3);
    assert_eq!(
        (during.0, during.1, during.2),
        (before.0, before.1, before.2)
    );
    let leaving = render(&app, click + Duration::from_millis(170));
    assert_eq!(leaving.3, entering.3);
    assert_eq!(render(&app, end).3, None);
    app.fitting.notices.remove(0);
    let start = render(&app, end);
    let middle = render(&app, end + Duration::from_millis(80));
    let finish = render(&app, end + Duration::from_millis(200));
    assert_eq!(start.1, before.1);
    assert!(start.0 > middle.0 && middle.0 > finish.0);
    assert_eq!(finish.0, before.0);
}

#[test]
fn notice_countdown_moves_on_consecutive_frames_without_relayout() {
    use iced::advanced::{Layout, Renderer as _, Shell, clipboard, layout, widget::Tree};
    use iced::mouse::Cursor;
    let mut renderer = test_renderer();
    let now = Instant::now();
    let entry = NoticeEntry::new(1, Notice::Success, "已保存".into(), now);
    let mut card = gear_notice(&entry);
    let mut tree = Tree::new(card.as_widget());
    let size = Size::new(368., 116.);
    let viewport = iced::Rectangle::with_size(size);
    let node =
        card.as_widget_mut()
            .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
    let mut widths = Vec::new();
    for frame in 0..12 {
        let at = now + Duration::from_secs_f32(0.7 + frame as f32 / 60.);
        renderer.reset(viewport);
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        card.as_widget_mut().update(
            &mut tree,
            &iced::Event::Window(window::Event::RedrawRequested(at)),
            Layout::new(&node),
            Cursor::Unavailable,
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &viewport,
        );
        assert!(!shell.is_layout_invalid());
        card.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &Default::default(),
            Layout::new(&node),
            Cursor::Unavailable,
            &viewport,
        );
        let pixels = renderer.screenshot(Size::new(368, 116), 1., iced::Color::BLACK);
        let width = pixels
            .as_chunks::<{ 368 * 4 }>()
            .0
            .iter()
            .map(|row| {
                row.as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|pixel| pixel[1] > 110)
                    .count()
            })
            .max()
            .unwrap();
        widths.push(width);
    }
    // 成功提示的 309 像素进度条在 2.24 秒内走完，每帧约 2.3 像素。
    assert!(
        widths
            .windows(2)
            .all(|w| (1..=4).contains(&(w[0] as i32 - w[1] as i32))),
        "{widths:?}"
    );
}

#[test]
fn notification_clock_stops_when_hovered_and_resumes_at_the_same_position() {
    use iced::advanced::{Layout, Shell, clipboard, layout, widget::Tree};
    use iced::window::RedrawRequest::{NextFrame, Wait};
    let renderer = test_renderer();
    let size = Size::new(400., 200.);
    let now = Instant::now();
    let mut entry = NoticeEntry::new(1, Notice::Success, "status".into(), now);
    let redraw = |entry: &NoticeEntry, at| {
        let mut control = gear_notice(entry);
        let mut tree = Tree::new(control.as_widget());
        let node = control.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        control.as_widget_mut().update(
            &mut tree,
            &iced::Event::Window(window::Event::RedrawRequested(at)),
            Layout::new(&node),
            iced::mouse::Cursor::Unavailable,
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &iced::Rectangle::with_size(size),
        );
        shell.redraw_request()
    };
    assert_eq!(redraw(&entry, now), NextFrame);
    let mid = now + Duration::from_secs(1);
    assert_eq!(redraw(&entry, mid), NextFrame);
    entry.set_hovered(true, mid);
    assert!(entry.deadline().is_none());
    let later = mid + Duration::from_secs(10);
    assert_eq!(redraw(&entry, later), Wait);
    entry.set_hovered(false, later);
    assert_eq!(entry.elapsed, 1.);
    let end = entry.deadline().unwrap();
    assert_eq!(redraw(&entry, end - Duration::from_millis(100)), NextFrame);
    assert_eq!(redraw(&entry, end + Duration::from_millis(100)), Wait);
}

#[test]
fn notice_cards_render_offscreen_for_visual_review() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    platform::install_cjk_font();
    let mut renderer = test_renderer();
    let size = Size::new(368., 116.);
    let viewport = iced::Rectangle::with_size(size);
    let now = Instant::now();
    let at = |mut entry: NoticeEntry, elapsed: f32, hovered: bool, count: u32| {
        entry.elapsed = elapsed;
        entry.last_tick = now;
        entry.hovered = hovered;
        entry.count = count;
        entry
    };
    let cases = [
        (
            "success",
            at(
                NoticeEntry::new(
                    1,
                    Notice::Success,
                    "已存为备选方案，可在配装库中查看".into(),
                    now,
                ),
                1.05,
                false,
                1,
            ),
        ),
        (
            "warning",
            at(
                NoticeEntry::new(2, Notice::Warning, "请先确认入库当前数据源".into(), now),
                1.95,
                false,
                1,
            ),
        ),
        (
            "failure",
            at(
                NoticeEntry::new(3, Notice::Failure, "入库文件校验失败".into(), now),
                1.10,
                false,
                1,
            ),
        ),
        (
            "hovered",
            at(
                NoticeEntry::new(
                    4,
                    Notice::Success,
                    "已设为主配装，原主配装已转为备选方案".into(),
                    now,
                ),
                1.35,
                true,
                1,
            ),
        ),
        (
            "repeat",
            at(
                NoticeEntry::new(
                    5,
                    Notice::Warning,
                    "请等待当前快照处理完成后再切换".into(),
                    now,
                ),
                0.85,
                false,
                3,
            ),
        ),
    ];
    for (name, entry) in cases {
        renderer.reset(viewport);
        let mut control = gear_notice(&entry);
        let mut tree = Tree::new(control.as_widget());
        let node = control.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let panel = Layout::new(&node);
        control.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &Default::default(),
            panel,
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        let pixels = renderer.screenshot(Size::new(368, 116), 1., epic::BG);
        let path = std::env::temp_dir().join(format!("e7-notice-{name}.png"));
        ::image::RgbaImage::from_raw(368, 116, pixels)
            .unwrap()
            .save(&path)
            .unwrap();
        assert!(path.exists());
    }
}

#[test]
fn analysis_switching_preserves_results_and_restores_regular_sort() {
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1023".into();
    let _ = app.gear_event(Event::Range(range::Edit::Show(true)));
    let _ = app.gear_event(Event::Range(range::Edit::Inspect(3)));
    let _ = app.gear_event(Event::Range(range::Edit::SelfLostHp("80".into())));
    let _ = app.gear_event(Event::Analysis(Some(Analysis {
        axis: 3,
        target: Objective::Skill(3),
    })));
    let path = std::env::temp_dir().join(format!("gear-frontier-{}.json", std::process::id()));
    let mut pieces: Vec<_> = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"]
        .into_iter()
        .enumerate()
        .map(|(slot, name)| {
            serde_json::json!({"gear":name, "id":slot+1, "set":"HealthSet",
            "level":85,"enhance":15,"main":{"type":"Attack","value":100},"substats":[]})
        })
        .collect();
    for i in 1..8 {
        pieces.push(serde_json::json!({"gear":"Weapon","id":i+8,"set":"HealthSet","level":85,"enhance":15,"main":{"type":"Attack","value":100},"substats":[{"type":"AttackPercent","value":40-i*4},{"type":"Speed","value":i*3}]}));
    }
    gear::save_json(&path, &pieces).unwrap();
    let inventory = Inventory::load(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    app.fitting.inventory = Some(Arc::new(inventory));
    let state = &app.fitting;
    let plans = gear::analyze(
        state.inventory.as_ref().unwrap(),
        state.current().unwrap(),
        &state.goal(),
        state.analysis.unwrap(),
    )
    .unwrap();
    assert!(plans.len() > 1);
    let _ = app.gear_event(Event::Solved(app.fitting.revision, Ok(Arc::new(plans))));
    let _ = app.gear_event(Event::Select(1));
    let state = &app.fitting;
    assert!(
        state
            .tradeoff(state.current().unwrap())
            .unwrap()
            .contains("相比方案")
    );
    let _ = app.gear_event(Event::Analysis(None));
    assert!(app.fitting.changed());
    assert_eq!(app.fitting.goal().damage_skill, None);
    assert!(app.fitting.applied_analysis.is_some());
    let _ = app.gear_event(Event::Reset);
    assert!(app.fitting.applied_analysis.is_none());
}

#[test]
fn merged_goals_fill_the_set_row_and_reuse_the_selected_pair() {
    use iced::advanced::{Layout, layout, widget::Tree};
    let renderer = test_renderer();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1023".into();
    let link = gear::Link {
        factors: (1 << 7) | (1 << 9),
        ..Default::default()
    };
    let _ = app.gear_event(Event::ToggleTag(Tag::Link(link)));
    let pair = app.fitting.suggested_analysis(&app.fitting.goal());
    assert_eq!(
        pair,
        Analysis {
            axis: 7,
            target: Objective::Bulk
        }
    );
    let _ = app.gear_event(Event::Analysis(Some(pair)));
    let _ = app.gear_event(Event::OpenTags);
    assert_eq!(app.panel, Some(Panel::GearTags));
    assert_eq!(app.fitting.tag_page, traits::Page::Links);
    for width in [330., 420., 540.] {
        let mut panel = app.gear_conditions(width < 400.);
        let mut tree = Tree::new(panel.as_widget());
        let node = panel.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(width, 480.)),
        );
        let conditions = Layout::new(&node);
        let goals = conditions.child(0);
        let sets = conditions.child(1);
        assert_eq!(goals.children().count(), 2);
        let field = goals.child(1).bounds();
        assert_eq!(field.x, sets.child(1).bounds().x);
        assert_eq!(
            field.x + field.width,
            sets.child(3).bounds().x + sets.child(3).bounds().width
        );
        assert_eq!(field.height, sets.child(1).bounds().height);
    }
    let _ = app.gear_event(Event::Analysis(None));
    assert_eq!(app.fitting.tags, Tags::from([Tag::Link(link)]));
    let _ = app.gear_event(Event::Analysis(Some(pair)));
    let _ = app.gear_event(Event::ResetTags);
    assert_eq!(app.fitting.analysis, None);
    assert!(app.fitting.tags.is_empty());
}

#[test]
fn damage_panel_kayron_renders_offscreen() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    platform::install_cjk_font();
    let mut renderer = test_renderer();
    let size = Size::new(420., 480.);
    let viewport = iced::Rectangle::with_size(size);
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1023".into();
    let _ = app.gear_event(Event::Range(range::Edit::Show(true)));
    let _ = app.gear_event(Event::Range(range::Edit::Inspect(3)));
    let _ = app.gear_event(Event::Range(range::Edit::SelfLostHp("80".into())));
    renderer.reset(viewport);
    let mut panel = app.gear_conditions(false);
    let mut tree = Tree::new(panel.as_widget());
    let node =
        panel
            .as_widget_mut()
            .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
    panel.as_widget().draw(
        &tree,
        &mut renderer,
        &Theme::Dark,
        &Default::default(),
        Layout::new(&node),
        iced::mouse::Cursor::Unavailable,
        &viewport,
    );
    let pixels = renderer.screenshot(Size::new(420, 480), 1., epic::BG);
    let path = std::env::temp_dir().join("e7-damage-kayron.png");
    ::image::RgbaImage::from_raw(420, 480, pixels)
        .unwrap()
        .save(&path)
        .unwrap();
    assert!(path.exists());
}

#[test]
fn imprint_dropdown_renders_without_inner_borders() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    platform::install_cjk_font();
    let mut renderer = test_renderer();
    let size = Size::new(220., 290.);
    let viewport = iced::Rectangle::with_size(size);
    let mut app = ShopBotApp::default();
    let db = Catalog::embedded().unwrap();
    let hero = db.heroes["c1001"].clone();
    app.fitting.catalog = Some(Arc::new(db));
    app.fitting.hero = hero.id.clone();
    renderer.reset(viewport);
    let mut menu = bonus_menu(BonusMenu::Imprint, &hero, &app.fitting, false);
    let mut tree = Tree::new(menu.as_widget());
    let node =
        menu.as_widget_mut()
            .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
    menu.as_widget().draw(
        &tree,
        &mut renderer,
        &Theme::Dark,
        &Default::default(),
        Layout::new(&node),
        iced::mouse::Cursor::Unavailable,
        &viewport,
    );
    let pixels = renderer.screenshot(Size::new(220, 290), 1., epic::BG);
    let path = std::env::temp_dir().join("e7-imprint-dropdown.png");
    ::image::RgbaImage::from_raw(220, 290, pixels)
        .unwrap()
        .save(&path)
        .unwrap();
    assert!(path.exists());
}

#[test]
fn imprint_dropdown_aligns_imported_row_and_deduplicates_same_mode() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    platform::install_cjk_font();
    let mut renderer = test_renderer();
    let size = Size::new(260., 320.);
    let viewport = iced::Rectangle::with_size(size);
    let mut app = ShopBotApp::default();
    let db = Catalog::embedded().unwrap();
    let hero = db.heroes["c1002"].clone();
    app.fitting.catalog = Some(Arc::new(db));
    app.fitting.hero = hero.id.clone();
    let path = std::env::temp_dir().join(format!("imprint-align-{}.json", std::process::id()));
    std::fs::write(
        &path,
        serde_json::json!({
            "heroes": [{"code": "c1002", "imprint": {"mode": "self", "grade": "S"}}],
            "items": []
        })
        .to_string(),
    )
    .unwrap();
    let inventory = Arc::new(Inventory::load(&path).unwrap());
    let _ = std::fs::remove_file(&path);
    app.fitting.inventory = Some(inventory);
    // 同模式（自身）：不再在底部重复一行「导入 · 自身 S」。
    app.fitting.imprint = Some(ImprintChoice {
        team: false,
        grade: 5,
    });
    renderer.reset(viewport);
    let mut same_mode = bonus_menu(BonusMenu::Imprint, &hero, &app.fitting, false);
    let mut tree = Tree::new(same_mode.as_widget());
    let node = same_mode.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    same_mode.as_widget().draw(
        &tree,
        &mut renderer,
        &Theme::Dark,
        &Default::default(),
        Layout::new(&node),
        iced::mouse::Cursor::Unavailable,
        &viewport,
    );
    let same_pixels = renderer.screenshot(Size::new(260, 320), 1., epic::BG);
    let same_preview = std::env::temp_dir().join("e7-imprint-same-mode.png");
    ::image::RgbaImage::from_raw(260, 320, same_pixels)
        .unwrap()
        .save(&same_preview)
        .unwrap();
    let mut same_entries = Layout::new(&node);
    while same_entries.children().len() <= 2 {
        same_entries = same_entries.children().last().unwrap();
    }
    let same_count = same_entries.children().len();
    let expected_same = 1 + hero.imprints.options().filter(|entry| !entry.team).count();
    assert_eq!(same_count, expected_same);
    // 切换至群阵时：底部出现分隔线 + 对齐后的「导入 · 自身 S」，文字左边缘与上方选项一致。
    app.fitting.imprint = Some(ImprintChoice {
        team: true,
        grade: 5,
    });
    renderer.reset(viewport);
    let mut other_mode = bonus_menu(BonusMenu::Imprint, &hero, &app.fitting, false);
    let mut tree = Tree::new(other_mode.as_widget());
    let node = other_mode.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    other_mode.as_widget().draw(
        &tree,
        &mut renderer,
        &Theme::Dark,
        &Default::default(),
        Layout::new(&node),
        iced::mouse::Cursor::Unavailable,
        &viewport,
    );
    let pixels = renderer.screenshot(Size::new(260, 320), 1., epic::BG);
    let preview = std::env::temp_dir().join("e7-imprint-aligned.png");
    ::image::RgbaImage::from_raw(260, 320, pixels)
        .unwrap()
        .save(&preview)
        .unwrap();
    let mut other_entries = Layout::new(&node);
    while other_entries.children().len() <= 2 {
        other_entries = other_entries.children().last().unwrap();
    }
    let expected_other = 1 + hero.imprints.options().filter(|entry| entry.team).count() + 2;
    assert_eq!(other_entries.children().len(), expected_other);
    let first_text_x = other_entries.child(0).child(0).child(1).bounds().x;
    let imported_text_x = other_entries
        .child(expected_other - 1)
        .child(0)
        .child(1)
        .bounds()
        .x;
    assert!(
        (first_text_x - imported_text_x).abs() < 0.5,
        "first_text_x={first_text_x}, imported_text_x={imported_text_x}"
    );
}

#[test]
fn tinted_conversion_icon_renders_in_theme_green() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    platform::install_cjk_font();
    let mut renderer = test_renderer();
    let size = Size::new(240., 120.);
    let viewport = iced::Rectangle::with_size(size);
    let db = Catalog::embedded().unwrap();
    let path = std::env::temp_dir().join(format!("piece-convert-{}.json", std::process::id()));
    std::fs::write(
        &path,
        serde_json::json!({
            "heroes": [],
            "items": [{
                "gear": "Weapon",
                "set": "SpeedSet",
                "level": 85,
                "enhance": 15,
                "main": {"type": "Attack", "value": 525},
                "substats": [
                    {"type": "AttackPercent", "value": 16},
                    {"type": "Speed", "value": 12},
                    {"type": "CriticalHitChancePercent", "value": 9},
                    {"type": "EffectResistancePercent", "value": 7}
                ]
            }]
        })
        .to_string(),
    )
    .unwrap();
    let inventory = Inventory::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    let piece = &inventory.items[0];
    renderer.reset(viewport);
    let hint = gear::ConversionHint {
        sub: 3,
        kind: gear::ConversionKind::Purify,
        suggest: None,
        delta: 0.,
        remaining: 0.,
        targets: vec![gear::ConversionTarget {
            key: 5,
            range: (4, 7),
            core: true,
        }],
        enhances: Some(0),
        score_delta: -0.7,
        loss: gear::ConversionLoss::Low,
    };
    let mut card = draw_piece_card(piece, None, &db, None, false, Some(&hint), artwork);
    let mut tree = Tree::new(card.as_widget());
    let node =
        card.as_widget_mut()
            .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
    card.as_widget().draw(
        &tree,
        &mut renderer,
        &Theme::Dark,
        &Default::default(),
        Layout::new(&node),
        iced::mouse::Cursor::Unavailable,
        &viewport,
    );
    let pixels = renderer.screenshot(Size::new(240, 120), 1., epic::BG);
    let target_r = (epic::GOLD.r * 255.).round() as i32;
    let target_g = (epic::GOLD.g * 255.).round() as i32;
    let target_b = (epic::GOLD.b * 255.).round() as i32;
    let (pixel_chunks, _) = pixels.as_chunks::<4>();
    let has_theme_green = pixel_chunks.iter().any(|px| {
        (i32::from(px[0]) - target_r).abs() <= 16
            && (i32::from(px[1]) - target_g).abs() <= 16
            && (i32::from(px[2]) - target_b).abs() <= 16
    });
    assert!(
        has_theme_green,
        "expected theme-green conversion icon pixels"
    );
    let preview = std::env::temp_dir().join("e7-piece-conversion.png");
    ::image::RgbaImage::from_raw(240, 120, pixels)
        .unwrap()
        .save(&preview)
        .unwrap();
}

#[test]
fn conversion_hints_follow_strict_useful_selection_even_after_turning_strict_off() {
    let mut app = ShopBotApp::default();
    let db = Catalog::embedded().unwrap();
    let hero = db.heroes["c1001"].clone();
    app.fitting.catalog = Some(Arc::new(db));
    app.fitting.hero = hero.id.clone();
    let path = std::env::temp_dir().join(format!("useful-convert-{}.json", std::process::id()));
    let items: Vec<_> = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"]
        .into_iter()
        .enumerate()
        .map(|(slot, gear)| {
            let main = match slot {
                0 => ("Attack", 500),
                1 => ("Health", 2700),
                2 => ("Defense", 300),
                3 => ("CriticalHitDamagePercent", 65),
                4 => ("AttackPercent", 60),
                _ => ("Speed", 40),
            };
            let subs = if slot == 0 {
                serde_json::json!([
                    {"type": "AttackPercent", "value": 10},
                    {"type": "Speed", "value": 8},
                    {"type": "CriticalHitChancePercent", "value": 6},
                    {"type": "EffectivenessPercent", "value": 8}
                ])
            } else {
                serde_json::json!([
                    {"type": "DefensePercent", "value": 8},
                    {"type": "HealthPercent", "value": 10}
                ])
            };
            serde_json::json!({
                "gear": gear,
                "set": if slot < 4 { "SpeedSet" } else { "CriticalSet" },
                "level": 85,
                "enhance": 15,
                "main": {"type": main.0, "value": main.1},
                "substats": subs
            })
        })
        .collect();
    std::fs::write(
        &path,
        serde_json::json!({"heroes": [], "items": items}).to_string(),
    )
    .unwrap();
    let inventory = Arc::new(Inventory::load(&path).unwrap());
    let _ = std::fs::remove_file(&path);
    let build = Build {
        accessories: Default::default(),
        imprint: None,
        stats: [0.; 9],
        overflow: Default::default(),
        score: 0.,
        score_detail: Default::default(),
        sets: vec!["速度".into(), "暴击".into()],
        pieces: inventory.items.clone(),
        approximate: false,
    };
    app.fitting.inventory = Some(inventory);
    app.fitting.style = Some(Style::Damage);
    // 默认有效属性（暴击输出默认 6 号位命中为 false）。
    let _ = app.gear_event(Event::Strict(true));
    let useful_before = app.fitting.goal().effective_attributes(&hero);
    assert!(!useful_before[6], "useful_before={useful_before:?}");
    assert_eq!(
        build.purification_hints(&useful_before),
        [Some(3), None, None, None, None, None]
    );
    // 用户在纯净模式下纳入「命中」为有效属性：转换提示立即消失；关闭纯净开关后仍保持生效。
    let _ = app.gear_event(Event::Useful(6));
    let _ = app.gear_event(Event::Strict(false));
    assert_eq!(
        build.purification_hints(&app.fitting.goal().effective_attributes(&hero)),
        [None; 6]
    );
}

#[test]
fn lucide_glyph_probe_renders_offscreen() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    let mut renderer = test_renderer();
    let size = Size::new(760., 560.);
    let viewport = iced::Rectangle::with_size(size);
    let codes: Vec<u32> = [
        0xe1b2, 0xe2c0, 0xe1b9, 0xe0a4, 0xe0a2, 0xe171, 0xe013, 0xe073, 0xe080, 0xe07b, 0xe088,
        0xe226, 0xe221, 0xe1b4, 0xe05d, 0xe0ff, 0xe193, 0xe10d, 0xe296, 0xe0a0, 0xe0a1, 0xe0a9,
        0xe0ac, 0xe2c1, 0xe2c2, 0xe2c3, 0xe1b0, 0xe1b1, 0xe1b3, 0xe1b5, 0xe1b6, 0xe1b7,
    ]
    .to_vec();
    let mut cells = iced::widget::column![].spacing(4);
    for chunk in codes.chunks(8) {
        let mut line = iced::widget::row![].spacing(6);
        for code in chunk {
            line = line.push(
                iced::widget::column![
                    container(glyph(char::from_u32(*code).unwrap(), 34.))
                        .center(48)
                        .style(epic::well_style),
                    text(format!("{code:x}")).size(12).color(epic::MUTED),
                ]
                .align_x(Center)
                .width(88),
            );
        }
        cells = cells.push(line);
    }
    renderer.reset(viewport);
    let mut control: Element<'_, Message> = container(cells).padding(6).into();
    let mut tree = Tree::new(control.as_widget());
    let node = control.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    control.as_widget().draw(
        &tree,
        &mut renderer,
        &Theme::Dark,
        &Default::default(),
        Layout::new(&node),
        iced::mouse::Cursor::Unavailable,
        &viewport,
    );
    let pixels = renderer.screenshot(Size::new(760, 560), 1., epic::BG);
    let path = std::env::temp_dir().join("e7-lucide-probe.png");
    ::image::RgbaImage::from_raw(760, 560, pixels)
        .unwrap()
        .save(&path)
        .unwrap();
    assert!(path.exists());
}

#[test]
fn specialty_badge_renders_on_sc_heroes_only() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    platform::install_cjk_font();
    let db = Catalog::embedded().unwrap();
    let hazel_sc = &db.heroes["c4041"];
    let momo_sc = &db.heroes["c4042"];
    let hazel_base = &db.heroes["c3041"];
    assert!(specialty_badge(hazel_sc, 17).is_some());
    assert!(specialty_badge(hazel_base, 17).is_none());

    let mut renderer = test_renderer();
    let size = Size::new(280., 40.);
    let viewport = iced::Rectangle::with_size(size);
    renderer.reset(viewport);
    let mut control: Element<'_, Message> = container(hero_traits(momo_sc, 17, 4))
        .padding([10, 12])
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    let mut tree = Tree::new(control.as_widget());
    let node = control.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    control.as_widget().draw(
        &tree,
        &mut renderer,
        &Theme::Dark,
        &Default::default(),
        Layout::new(&node),
        iced::mouse::Cursor::Unavailable,
        &viewport,
    );
    let pixels = renderer.screenshot(Size::new(280, 40), 1., epic::BG);
    let path = std::env::temp_dir().join("e7-sc-badge.png");
    ::image::RgbaImage::from_raw(280, 40, pixels)
        .unwrap()
        .save(&path)
        .unwrap();
    assert!(path.exists());

    // 吉祥物海兹 S3：应显示转职树新增的「持续恢复」词条及其图标，且与原技能无重复。
    let hazel_s3_extra = gear::specialty::skill_effects("c4041", 3);
    assert_eq!(hazel_s3_extra.len(), 1);
    assert_eq!(hazel_s3_extra[0].name, "持续恢复");
    assert!(skills::effect_icon(hazel_s3_extra[0]).is_some());
    let s3_size = Size::new(320., 560.);
    let s3_viewport = iced::Rectangle::with_size(s3_size);
    renderer.reset(s3_viewport);
    let mut card: Element<'_, Message> = container(skills::detail(hazel_sc, 3, None))
        .padding(14)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    let mut card_tree = Tree::new(card.as_widget());
    let card_node = card.as_widget_mut().layout(
        &mut card_tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, s3_size),
    );
    card.as_widget().draw(
        &card_tree,
        &mut renderer,
        &Theme::Dark,
        &Default::default(),
        Layout::new(&card_node),
        iced::mouse::Cursor::Unavailable,
        &s3_viewport,
    );
    let s3_pixels = renderer.screenshot(Size::new(320, 560), 1., epic::BG);
    let s3_path = std::env::temp_dir().join("e7-sc-skill-s3.png");
    ::image::RgbaImage::from_raw(320, 560, s3_pixels)
        .unwrap()
        .save(&s3_path)
        .unwrap();
    assert!(s3_path.exists());
}

#[test]
fn recommendations_deduplicate_current_gear_regardless_of_order_or_bonuses() {
    let mut app = ShopBotApp::default();
    let path = std::env::temp_dir().join(format!("dedup-current-{}.json", std::process::id()));
    let items: Vec<_> = [
        ("Weapon", "Attack", 525),
        ("Helmet", "Health", 2700),
        ("Armor", "Defense", 300),
        ("Necklace", "HealthPercent", 65),
        ("Ring", "HealthPercent", 65),
        ("Boots", "Speed", 45),
    ]
    .into_iter()
    .map(|(gear, main, value)| {
        serde_json::json!({
            "gear": gear,
            "set": "HealthSet",
            "level": 85,
            "enhance": 15,
            "main": {"type": main, "value": value},
            "substats": [{"type": "DefensePercent", "value": 10}]
        })
    })
    .collect();
    std::fs::write(
        &path,
        serde_json::json!({"heroes": [], "items": items}).to_string(),
    )
    .unwrap();
    let inventory = Inventory::load(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    let make = |pieces: Vec<gear::Piece>| Build {
        accessories: Default::default(),
        imprint: None,
        stats: [0.; 9],
        overflow: Default::default(),
        score: 0.,
        score_detail: Default::default(),
        sets: vec![],
        pieces,
        approximate: false,
    };
    let catalog = Catalog::embedded().unwrap();
    let current = make(inventory.items.clone());
    let mut same_reversed = make(inventory.items.iter().rev().cloned().collect());
    same_reversed.imprint = catalog.heroes["c1007"].imprints.get(gear::ImprintChoice {
        team: false,
        grade: 7,
    });
    let mut diff_pieces = inventory.items;
    diff_pieces[0].id = "different-weapon".into();
    let diff = make(diff_pieces);

    app.fitting.equipped = Some(current);
    app.fitting
        .set_recommendations(Arc::new(vec![same_reversed, diff.clone()]), 1);
    assert_eq!(app.fitting.plans.len(), 1);
    assert_eq!(app.fitting.plans[0].pieces[0].id, diff.pieces[0].id);
    assert_eq!(app.fitting.selected, 0);
}

#[test]
fn ux_confirm_dialogs_and_quick_controls_behave_predictably() {
    use iced::advanced::{Layout, Renderer as _, Shell, clipboard, layout, widget::Tree};
    use iced::keyboard::{Event as KeyEvent, Key, Modifiers, key::Named};
    use iced::mouse::{Button, Cursor, Event as Mouse};

    // 1. 云同步首次登录确认弹窗高度充足，不被无摘要占位裁剪。
    let mut renderer = test_renderer();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.cloud = Some("user@example.com".into());
    app.fitting.cloud_summary = None;
    let _ = app.gear_event(Event::CloudAskSync);
    assert!(app.fitting.cloud_confirm);
    let size = Size::new(920., 680.);
    renderer.reset(iced::Rectangle::with_size(size));
    let mut confirm_view = app.gear_cloud();
    let mut tree = Tree::new(confirm_view.as_widget());
    let node = confirm_view.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let bounds = Layout::new(&node).bounds();
    assert!(
        bounds.height >= 340. && bounds.height <= size.height,
        "cloud confirm container height should fit confirmation dialog without clipping: {:?}",
        bounds
    );
    drop(confirm_view);

    // 2. 重置按钮二次确认、手动关闭通知、恢复默认排序与不堆速度帕累托轴。
    app.fitting.notify(Notice::Warning, "可手动关闭的通知");
    let notice_id = app.fitting.latest_notice().unwrap().id;
    let _ = app.gear_event(Event::NoticeDismiss(notice_id));
    assert!(app.fitting.notices[0].dismissed_at.is_some());

    let _ = app.gear_event(Event::AskReset);
    assert!(app.fitting.reset_confirm);
    let _ = app.gear_event(Event::Minimum(3, "200".into()));
    assert!(!app.fitting.reset_confirm);

    app.fitting.sort = Some((comparison::Metric::Stat(3), true));
    app.fitting.multi_sort = true;
    let _ = app.gear_event(Event::ResetSort);
    assert!(app.fitting.sort.is_none() && !app.fitting.multi_sort);

    app.fitting.tags.insert(Tag::Slow);
    let suggested = app.fitting.suggested_analysis(&app.fitting.goal());
    assert_ne!(suggested.axis, 3, "勾选不堆速度后默认提升轴不应硬选速度");

    // 3. 伤害计算命中类型变更纳入 has_custom_fight。
    let _ = app.gear_event(Event::Range(range::Edit::Hit(1)));
    assert!(app.fitting.range.has_custom_fight());
    let _ = app.gear_event(Event::Range(range::Edit::ResetFight));
    assert!(!app.fitting.range.has_custom_fight());

    // 4. HotspotOpen 打开面板而不中断热点状态。
    let _ = app.gear_event(Event::HotspotOpen);
    assert_eq!(app.panel, Some(Panel::Hotspot));

    // 5. Popup 支持 Esc 关闭且拖动滚动不会误关闭。
    let size = Size::new(320., 240.);
    let viewport = iced::Rectangle::with_size(size);
    renderer.reset(viewport);
    let mut control = Element::new(Popup::new(
        popup_trigger(None, "+0".to_owned(), 12, 64.0, false),
        || {
            popup_panel(self::column![
                button(text("+30").size(12)).on_press(action(Event::ArtifactLevel(30)))
            ])
        },
    ));
    let mut tree = Tree::new(control.as_widget());
    let node = control.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, size),
    );
    let trigger = Layout::new(&node);
    let mut messages = Vec::new();
    control.as_widget_mut().update(
        &mut tree,
        &iced::Event::Mouse(Mouse::ButtonPressed(Button::Left)),
        trigger,
        Cursor::Available(IcedPoint::new(10., 10.)),
        &renderer,
        &mut clipboard::Null,
        &mut Shell::new(&mut messages),
        &viewport,
    );
    {
        let mut overlay = control
            .as_widget_mut()
            .overlay(&mut tree, trigger, &renderer, &viewport, iced::Vector::ZERO)
            .expect("popup should open");
        let menu = overlay.as_overlay_mut();
        let menu_node = menu.layout(&renderer, size);
        let menu_layout = Layout::new(&menu_node);
        // 拖动 >6px 松开不关闭菜单
        let start = menu_layout.bounds().center();
        let dragged = IcedPoint::new(start.x, start.y + 12.);
        menu.update(
            &iced::Event::Mouse(Mouse::ButtonPressed(Button::Left)),
            menu_layout,
            Cursor::Available(start),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
        );
        menu.update(
            &iced::Event::Mouse(Mouse::ButtonReleased(Button::Left)),
            menu_layout,
            Cursor::Available(dragged),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
        );
    }
    assert!(
        control
            .as_widget_mut()
            .overlay(&mut tree, trigger, &renderer, &viewport, iced::Vector::ZERO)
            .is_some(),
        "拖动操作不应误关浮层"
    );
    // 按 Esc 关闭浮层
    {
        let mut overlay = control
            .as_widget_mut()
            .overlay(&mut tree, trigger, &renderer, &viewport, iced::Vector::ZERO)
            .unwrap();
        let menu = overlay.as_overlay_mut();
        let menu_node = menu.layout(&renderer, size);
        menu.update(
            &iced::Event::Keyboard(KeyEvent::KeyPressed {
                key: Key::Named(Named::Escape),
                modified_key: Key::Named(Named::Escape),
                physical_key: iced::keyboard::key::Physical::Code(
                    iced::keyboard::key::Code::Escape,
                ),
                location: iced::keyboard::Location::Standard,
                modifiers: Modifiers::empty(),
                text: None,
                repeat: false,
            }),
            Layout::new(&menu_node),
            Cursor::Unavailable,
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
        );
    }
    assert!(
        control
            .as_widget_mut()
            .overlay(&mut tree, trigger, &renderer, &viewport, iced::Vector::ZERO)
            .is_none(),
        "按 Esc 应关闭浮层"
    );
}

#[test]
fn reset_confirm_clears_on_unrelated_interaction_but_survives_background_ticks() {
    let mut app = ShopBotApp::default();
    let _ = app.gear_event(Event::AskReset);
    assert!(app.fitting.reset_confirm);
    let _ = app.gear_event(Event::Poll);
    assert!(app.fitting.reset_confirm);
    let _ = app.gear_event(Event::UpdateTick);
    assert!(app.fitting.reset_confirm);
    let _ = app.gear_event(Event::Select(0));
    assert!(!app.fitting.reset_confirm);

    let _ = app.gear_event(Event::AskReset);
    assert!(app.fitting.reset_confirm);
    let _ = app.update(Message::Dismiss);
    assert!(!app.fitting.reset_confirm);

    let _ = app.gear_event(Event::AskReset);
    assert!(app.fitting.reset_confirm);
    let _ = app.update(Message::SelectPage(Page::Stats));
    assert!(!app.fitting.reset_confirm);
}

#[test]
fn required_and_excluded_set_row_do_not_overlap_and_update_button_is_single_line() {
    use iced::advanced::{layout, widget::Tree};
    platform::install_cjk_font();
    let renderer = test_renderer();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1170".into();

    for (width, compact, confirm) in [
        (338., true, false),
        (338., true, true),
        (391., false, true),
        (460., false, false),
    ] {
        app.fitting.reset_confirm = confirm;
        app.fitting.full_sets = confirm;
        let mut controls = app.gear_conditions(compact);
        let mut tree = Tree::new(controls.as_widget());
        let node = controls.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(width, 478.)),
        );
        let required_row = &node.children()[1];
        let items = required_row.children();
        assert_eq!(items.len(), 4);
        for pair in items.windows(2) {
            assert!(
                pair[0].bounds().x + pair[0].bounds().width <= pair[1].bounds().x + 0.5,
                "width={width}: overlap between {:?} and {:?}",
                pair[0].bounds(),
                pair[1].bounds()
            );
        }
        assert!(
            (items[1].bounds().width - items[3].bounds().width).abs() <= 1.,
            "width={width}: unequal set buttons {} vs {}",
            items[1].bounds().width,
            items[3].bounds().width
        );
        let controls_row = node.children().last().unwrap();
        let ctrl_items = controls_row.children();
        assert_eq!(ctrl_items.len(), 6);
        for (i, item) in ctrl_items.iter().enumerate() {
            assert!(
                item.bounds().width >= 48. && item.bounds().height <= 31.,
                "width={width} control={i} clipped: {:?}",
                item.bounds()
            );
        }
        let toggles = &ctrl_items[..4];
        let step = toggles[1].bounds().x - toggles[0].bounds().x;
        for pair in toggles.windows(2) {
            assert!((pair[0].bounds().width - pair[1].bounds().width).abs() < 0.5);
            assert!((pair[1].bounds().x - pair[0].bounds().x - step).abs() < 0.5);
            assert!(pair[0].children()[0].bounds().width <= pair[0].bounds().width + 0.5);
        }
        for pair in ctrl_items.windows(2) {
            assert!(
                pair[0].bounds().x + pair[0].bounds().width <= pair[1].bounds().x + 0.5,
                "width={width}: controls overlap between {:?} and {:?}",
                pair[0].bounds(),
                pair[1].bounds()
            );
        }
        let last_ctrl = ctrl_items.last().unwrap().bounds();
        assert!(
            last_ctrl.width >= 66.,
            "width={width}: generate button {last_ctrl:?}"
        );
        assert!(
            last_ctrl.x + last_ctrl.width <= width + 0.5,
            "width={width}: controls overflow right edge {:?}",
            last_ctrl
        );
    }

    let mut page = app.gear_page();
    let mut tree = Tree::new(page.as_widget());
    let node = page.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(1176., 700.)),
    );
    let footer = node.children()[0].children().last().unwrap();
    let update_btn = footer.children().last().unwrap();
    assert!(
        update_btn.bounds().height <= 28.,
        "检查更新按钮疑似换行：{:?}",
        update_btn.bounds()
    );
    assert!(
        update_btn.bounds().width >= 70.,
        "检查更新按钮宽度异常：{:?}",
        update_btn.bounds()
    );
}

#[test]
fn reforge_toggle_and_piece_score_preview_link_with_conversion_hints() {
    let mut app = ShopBotApp::default();
    let db = Catalog::embedded().unwrap();
    let hero = db.heroes["c1001"].clone();
    assert!(app.fitting.goal().assume_reforge);
    app.fitting.catalog = Some(Arc::new(db));
    app.fitting.hero = hero.id.clone();

    let path = std::env::temp_dir().join(format!("reforge-preview-{}.json", std::process::id()));
    let items = vec![
        serde_json::json!({
            "gear": "Weapon",
            "ingameId": "w-85",
            "set": "SpeedSet",
            "level": 85,
            "grade": 5,
            "enhance": 15,
            "reforgeable": 1,
            "main": {"type": "Attack", "value": 500},
            "substats": [
                {"type": "CriticalHitChancePercent", "value": 10, "rolls": 3},
                {"type": "Speed", "value": 10, "rolls": 3},
                {"type": "AttackPercent", "value": 12, "rolls": 2},
                {"type": "CriticalHitDamagePercent", "value": 6, "rolls": 1}
            ]
        }),
        serde_json::json!({
            "gear": "Helmet",
            "ingameId": "h-90",
            "set": "SpeedSet",
            "level": 90,
            "grade": 5,
            "enhance": 15,
            "main": {"type": "Health", "value": 2835},
            "substats": [
                {"type": "CriticalHitChancePercent", "value": 15},
                {"type": "Speed", "value": 10},
                {"type": "AttackPercent", "value": 15},
                {"type": "CriticalHitDamagePercent", "value": 15}
            ]
        }),
        serde_json::json!({
            "gear": "Armor",
            "ingameId": "a-90",
            "set": "SpeedSet",
            "level": 90,
            "grade": 5,
            "enhance": 15,
            "main": {"type": "Defense", "value": 310},
            "substats": [
                {"type": "CriticalHitChancePercent", "value": 15},
                {"type": "Speed", "value": 10},
                {"type": "HealthPercent", "value": 15},
                {"type": "CriticalHitDamagePercent", "value": 15}
            ]
        }),
        serde_json::json!({
            "gear": "Necklace",
            "ingameId": "n-90",
            "set": "SpeedSet",
            "level": 90,
            "grade": 5,
            "enhance": 15,
            "main": {"type": "CriticalHitDamagePercent", "value": 70},
            "substats": [
                {"type": "CriticalHitChancePercent", "value": 15},
                {"type": "Speed", "value": 10},
                {"type": "AttackPercent", "value": 15},
                {"type": "Attack", "value": 35}
            ]
        }),
        serde_json::json!({
            "gear": "Ring",
            "ingameId": "r-90",
            "set": "CriticalSet",
            "level": 90,
            "grade": 5,
            "enhance": 15,
            "main": {"type": "AttackPercent", "value": 65},
            "substats": [
                {"type": "CriticalHitChancePercent", "value": 14},
                {"type": "Speed", "value": 10},
                {"type": "CriticalHitDamagePercent", "value": 15},
                {"type": "HealthPercent", "value": 10}
            ]
        }),
        serde_json::json!({
            "gear": "Boots",
            "ingameId": "b-90",
            "set": "CriticalSet",
            "level": 90,
            "grade": 5,
            "enhance": 15,
            "main": {"type": "Speed", "value": 45},
            "substats": [
                {"type": "CriticalHitChancePercent", "value": 2},
                {"type": "AttackPercent", "value": 15},
                {"type": "CriticalHitDamagePercent", "value": 15},
                {"type": "HealthPercent", "value": 10}
            ]
        }),
    ];
    std::fs::write(
        &path,
        serde_json::json!({"heroes": [], "items": items}).to_string(),
    )
    .unwrap();
    let inventory = Arc::new(Inventory::load(&path).unwrap());
    let _ = std::fs::remove_file(&path);
    app.fitting.inventory = Some(inventory.clone());

    let raw_goal = Goal {
        assume_reforge: false,
        ..Default::default()
    };
    let base_build = gear::solve(&inventory, &hero, &raw_goal).unwrap()[0].clone();
    assert!(app.fitting.reforge_active(&base_build.pieces[0]));
    let preview_on = app.fitting.preview_build(&base_build, &hero);
    assert_eq!(preview_on.pieces[0].level, 90);
    assert!((preview_on.stats[3] - base_build.stats[3] - 2.).abs() < 1e-4);

    let _ = app.gear_event(Event::ToggleReforgePreview("w-85".into()));
    assert!(!app.fitting.reforge_active(&base_build.pieces[0]));
    let preview_off = app.fitting.preview_build(&base_build, &hero);
    assert_eq!(preview_off.pieces[0].level, 85);
    assert!((preview_off.stats[3] - base_build.stats[3]).abs() < 1e-4);

    let _ = app.gear_event(Event::AssumeReforge(false));
    assert!(!app.fitting.goal().assume_reforge);
    assert!(!app.fitting.reforge_active(&base_build.pieces[0]));
    let _ = app.gear_event(Event::ToggleReforgePreview("w-85".into()));
    assert!(app.fitting.reforge_active(&base_build.pieces[0]));

    // 悬停提示结构精简清晰：标题 + 推荐目标区间 + 预计亏损。
    let text = conversion_hint_text(
        &gear::ConversionHint {
            sub: 3,
            kind: gear::ConversionKind::Purify,
            suggest: None,
            delta: 0.,
            remaining: 0.,
            targets: vec![gear::ConversionTarget {
                key: 5,
                range: (5, 8),
                core: true,
            }],
            enhances: Some(0),
            score_delta: -0.6,
            loss: gear::ConversionLoss::Low,
        },
        false,
    );
    assert_eq!(
        text,
        "净化转换 · 0次强化\n推荐：暴伤 5~8%\n预计：轻度亏损 -0.6 分"
    );

    // 离屏验证重铸预览开启/关闭时的装备卡片（含可点分数）和整页在窄屏/默认/宽屏下无重叠、无换行溢出。
    use iced::advanced::{layout, widget::Tree};
    app.fitting.plans = Arc::new(vec![base_build.clone()]);
    let renderer = test_renderer();
    let db_ref = app.fitting.catalog.as_ref().unwrap();
    for previewing in [true, false] {
        let mut card = cards::draw_piece_card_with_reforge(
            &base_build.pieces[0],
            Some(&inventory),
            db_ref,
            None,
            false,
            None,
            previewing,
            Some(action(Event::ToggleReforgePreview("w-85".into()))),
            artwork,
        );
        let mut tree = Tree::new(card.as_widget());
        let node = card.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(220., 116.)),
        );
        let row_children = node.children()[0].children();
        assert_eq!(row_children.len(), 2);
        let face_bounds = row_children[0].bounds();
        let detail_bounds = row_children[1].bounds();
        assert!(
            face_bounds.x + face_bounds.width <= detail_bounds.x + 0.5,
            "previewing={previewing}: face {face_bounds:?} overlaps details {detail_bounds:?}"
        );
        assert!(
            face_bounds.height <= 116.5 && detail_bounds.height <= 116.5,
            "previewing={previewing}: card overflows height face={face_bounds:?} detail={detail_bounds:?}"
        );
    }
    for size in [
        Size::new(960., 680.),
        Size::new(1080., 700.),
        Size::new(1220., 760.),
        Size::new(1440., 900.),
    ] {
        let mut view = app.gear_layout(size);
        let mut tree = Tree::new(view.as_widget());
        let node = view.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let upper = &node.children()[0].children()[0];
        let upper_children = upper.children();
        assert_eq!(upper_children.len(), 5, "size={size:?}");
        for pair in upper_children.windows(2) {
            assert!(
                pair[0].bounds().x + pair[0].bounds().width <= pair[1].bounds().x + 0.5,
                "size={size:?}: upper panes overlap {:?} vs {:?}",
                pair[0].bounds(),
                pair[1].bounds()
            );
        }
        let cond_box = upper_children[4].bounds();
        assert!(
            cond_box.x + cond_box.width <= size.width + 0.5,
            "size={size:?}: conditions pane overflows right edge {cond_box:?}"
        );
        let cond_col = &upper_children[4].children()[0];
        let ctrl_row = cond_col.children().last().unwrap();
        assert!(
            ctrl_row.bounds().height <= 30.5,
            "size={size:?}: controls row wrapped vertically: {:?}",
            ctrl_row.bounds()
        );
        let last_btn = ctrl_row.children().last().unwrap().bounds();
        assert!(
            last_btn.x + last_btn.width <= cond_box.x + cond_box.width + 0.5,
            "size={size:?}: controls row overflows conditions box: {last_btn:?} vs {cond_box:?}"
        );
    }
}

#[test]
fn mechanic_panel_keeps_layout_when_values_change() {
    use iced::advanced::{layout, widget::Tree};
    use range::Edit;
    platform::install_cjk_font();
    let renderer = test_renderer();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.range.edit(Edit::Show(true));
    for (id, slot, edit) in [
        ("c2050", 3, Edit::TargetDebuffs("10".into())),
        ("c1192", 3, Edit::Stacks(5)),
        ("c1193", 2, Edit::Stacks(10)),
        ("c1189", 1, Edit::PoisonMist("20".into())),
        ("c3158", 3, Edit::SelfLostHp("70".into())),
        ("c5089", 3, Edit::TargetStat("99999".into())),
        ("c1161", 3, Edit::TargetStat("1000".into())),
        ("c1072", 3, Edit::TargetDebuffs("7".into())),
        ("c1004", 1, Edit::Focus(2)),
        ("c1009", 3, Edit::SecondaryTarget),
        ("c5110", 1, Edit::AlternateAttack),
        ("c5019", 1, Edit::SelfCurrentHp("60".into())),
        ("c5019", 3, Edit::SelfCurrentHp("40".into())),
    ] {
        app.fitting.hero = id.into();
        for width in [338., 460.] {
            app.fitting.range.edit(Edit::ResetFight);
            app.fitting.range.edit(Edit::Inspect(slot));
            let bounds = [false, true].map(|changed| {
                if changed {
                    app.fitting.range.edit(edit.clone());
                }
                let mut panel = app.gear_conditions(width < 400.);
                let mut tree = Tree::new(panel.as_widget());
                let root = panel.as_widget_mut().layout(
                    &mut tree,
                    &renderer,
                    &layout::Limits::new(Size::ZERO, Size::new(width, 478.)),
                );
                let settings =
                    root.children()[3].children()[1].children()[2].children()[0].children();
                let block = settings[2].children()[0].children();
                assert!(block.len() >= 3, "{id}");
                settings[2].bounds()
            });
            assert_eq!(bounds[0], bounds[1], "{id} {width}");
        }
    }
}

#[test]
fn battle_terms_follow_the_skill_catalog() {
    for i in 0..gear::battle::EFFECT_COUNT {
        let (short, key) = range::effect_info(i);
        if i == 7 {
            assert_eq!(short, "属性克制");
            continue;
        }
        let entry = gear::skills::effect_by_icon(key.strip_prefix("effect/").unwrap()).unwrap();
        assert_eq!(short, entry.short_name());
        assert_eq!(range::effect_full_name(i), entry.name);
    }
    assert_eq!(range::effect_info(3), range::effect_info(11));
    assert_eq!(range::effect_info(17).0, "命中提升");
    assert_eq!(&LABELS[6..8], &["效命", "效抗"]);
    assert_eq!(&STAT_NAMES[6..8], &["效果命中", "效果抗性"]);
    assert_eq!((SETS[5].1, SETS[9].1), ("命中", "抵抗"));
}

#[test]
fn shared_range_controls_expand_and_reset_independently() {
    use iced::advanced::{layout, widget::Tree};
    use range::Edit;
    platform::install_cjk_font();
    let renderer = test_renderer();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1170".into();
    let r = &mut app.fitting.range;
    r.edit(Edit::Show(true));
    for target in [false, true] {
        assert!(!r.edit(Edit::ExpandEffects(target)));
    }
    for i in [15, 19, 23, 24, 25] {
        assert!(r.edit(Edit::Toggle(i)));
    }
    r.edit(Edit::Defense("1750".into()));
    r.edit(Edit::Reduction("20".into()));
    r.edit(Edit::Resist("15".into()));
    assert_eq!(range::effect_info(19).1, "effect/stic_protect");
    for width in [338., 460.] {
        for selected in 0..3 {
            assert!(!app.fitting.range.edit(Edit::SelectValue(selected)));
            let mut panel = app.gear_conditions(width < 400.);
            let mut tree = Tree::new(panel.as_widget());
            let node = panel.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, Size::new(width, 478.)),
            );
            let settings = node.children()[3].children()[1].children()[2].children()[0].children();
            let groups = settings[2].children()[0].children();
            for i in [0, 2] {
                let rows = groups[i].children()[1].children();
                assert_eq!(rows.len(), 6);
                for row in rows {
                    assert_eq!(row.children().len(), 2);
                    for control in row.children() {
                        assert_eq!(control.size().height, 26.);
                        let content = control.children()[0].children();
                        assert_eq!(content.len(), 2);
                        assert!(content[1].size().height <= 20.);
                    }
                }
            }
            let bar = groups[4].children()[2].children();
            assert_eq!(bar[1].children().len(), 4);
            assert!(bar[1].bounds().x + bar[1].size().width <= groups[4].size().width + 1.);
        }
    }
    let r = &mut app.fitting.range;
    r.edit(Edit::ExpandEffects(true));
    r.edit(Edit::ClearEffects(false));
    let g = app.fitting.goal();
    assert!(
        !g.battle.crit_up
            && g.battle.target_shield
            && g.battle.taunted
            && g.battle.sleeping
            && g.battle.stunned
    );
    assert_eq!(g.target_defense, Some(1750));
    app.fitting.range.edit(Edit::ResetValues);
    let g = app.fitting.goal();
    assert_eq!(
        (g.target_defense, g.battle.reduction, g.battle.pen_resist),
        (None, 0, 0)
    );
    assert!(g.battle.target_shield);
    app.fitting.range.edit(Edit::ClearEffects(true));
    assert!(!app.fitting.range.has_custom_fight());
}

#[test]
fn render_effect_panel_offscreen() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    use range::Edit;
    platform::install_cjk_font();
    let render = |mut panel: Element<'_, Message>, name: &str| {
        let mut renderer = test_renderer();
        let mut tree = Tree::new(panel.as_widget());
        let node = panel.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(338., 800.)),
        );
        let size = node.size();
        let viewport = iced::Rectangle::with_size(size);
        let mut messages = Vec::new();
        panel.as_widget_mut().update(
            &mut tree,
            &iced::Event::Window(iced::window::Event::RedrawRequested(
                std::time::Instant::now(),
            )),
            Layout::new(&node),
            iced::mouse::Cursor::Unavailable,
            &renderer,
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut messages),
            &viewport,
        );
        renderer.reset(viewport);
        panel.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &Default::default(),
            Layout::new(&node),
            iced::mouse::Cursor::Unavailable,
            &viewport,
        );
        let width = size.width as u32;
        let height = size.height.ceil() as u32;
        let pixels = renderer.screenshot(Size::new(width, height), 1., epic::BG);
        let image = ::image::RgbaImage::from_raw(width, height, pixels).unwrap();
        if let Some(dir) = std::env::var_os("E7_EFFECT_RENDER_DIR") {
            image
                .save(std::path::PathBuf::from(dir).join(format!("{name}.png")))
                .unwrap();
        }
        assert_eq!(width, 338);
        assert!(image.pixels().any(|p| p.0 == [0x17, 0x3b, 0x36, 255]));
        image
    };
    let db = Catalog::embedded().unwrap();
    let hero = &db.heroes["c1023"];
    let mut range = range::Range::default();
    for i in [0, 6, 8, 10] {
        range.edit(Edit::Toggle(i));
    }
    range.edit(Edit::Reduction("15".into()));
    range.edit(Edit::Resist("30".into()));
    for (expanded, selected) in [(false, 1), (true, 2)] {
        if expanded {
            for target in [true, false] {
                range.edit(Edit::ExpandEffects(target));
            }
        }
        range.edit(Edit::SelectValue(selected));
        let image = render(range.effect_panel(hero), &format!("effects-{selected}"));
        assert!(image.pixels().any(|p| p.0 == [0x45, 0x28, 0x29, 255]));
    }
    let mut app = ShopBotApp::default();
    for (id, edit) in [
        ("c2050", Edit::TargetDebuffs("6".into())),
        ("c1192", Edit::Toggle(19)),
        ("c1161", Edit::TargetStat("2500".into())),
    ] {
        app.fitting.range.edit(Edit::ResetFight);
        app.fitting.range.edit(Edit::Stacks(3));
        app.fitting.range.edit(edit);
        let items = app.fitting.mechanic_controls(
            &db.heroes[id],
            3,
            [3500., 12000., 1000., 200., 100., 250., 0., 0., 0.],
            None,
            0.,
            0.,
        );
        render(range::mechanism_panel(items), id);
    }
}

#[test]
fn hint_body_wraps_long_unbroken_filename_without_overflowing() {
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    use iced::mouse::Cursor;
    let size = Size::new(500., 160.);
    let viewport = iced::Rectangle::with_size(size);
    let mut renderer = test_renderer();
    let long = "装备 2555 · 英雄 308\n9b94a13f51245e791d35434a76077cbd12b93ffb6c4825ab41b2261263e56a99.json · 文件保存于 4 分钟前";
    let mut card: Element<'_, Message> = container(hint_body("资源库 · 当前数据源", long))
        .padding(9)
        .style(epic::well_style)
        .into();
    let mut tree = Tree::new(card.as_widget());
    let node =
        card.as_widget_mut()
            .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
    let bounds = node.bounds();
    assert!(
        bounds.width <= 368.5,
        "hint card must stay within max_width + padding, got {}",
        bounds.width
    );
    renderer.reset(viewport);
    card.as_widget().draw(
        &tree,
        &mut renderer,
        &epic::app_theme(),
        &Default::default(),
        Layout::new(&node),
        Cursor::Unavailable,
        &viewport,
    );
    let px = renderer.screenshot(
        Size::new(size.width as u32, size.height as u32),
        1.,
        iced::Color::BLACK,
    );
    if let Some(dir) = std::env::var_os("E7_UI_RENDER_DIR") {
        let out = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&out).unwrap();
        ::image::RgbaImage::from_raw(size.width as u32, size.height as u32, px.clone())
            .unwrap()
            .save(out.join("hint-wrap.png"))
            .unwrap();
    }
    let w = size.width as usize;
    let right_edge = (bounds.x + bounds.width).ceil() as usize + 2;
    for y in 0..size.height as usize {
        for x in right_edge..w {
            let idx = (y * w + x) * 4;
            assert_eq!(
                &px[idx..idx + 4],
                &[0, 0, 0, 255],
                "glyph overflowed past tooltip border at ({x}, {y})"
            );
        }
    }
}

#[test]
fn catalog_completion_preserves_independent_app_tasks() {
    let mut app = ShopBotApp::default();
    app.fitting.checking = true;
    app.fitting.app_checking = true;
    app.fitting.update_progress = Some(Default::default());
    let _ = app.gear_event(Event::Updated(Err("离线".into())));
    assert!(!app.fitting.checking);
    assert!(app.fitting.app_checking);
    assert!(app.fitting.update_progress.is_some());
}

#[test]
fn worker_failure_only_releases_its_own_request() {
    let mut app = ShopBotApp::default();
    app.fitting.request = 8;
    app.fitting.polling = true;
    app.fitting.opening = true;
    app.fitting.library.busy = true;
    app.fitting.running = true;
    app.fitting.update_progress = Some(Default::default());
    let _ = app.gear_event(Event::Failed(Job::Source(7)));
    assert!(app.fitting.polling && app.fitting.opening);
    let _ = app.gear_event(Event::Failed(Job::Source(8)));
    assert!(!app.fitting.polling && !app.fitting.opening);
    assert!(app.fitting.running && app.fitting.library.busy);
    assert!(!app.fitting.update_progress.unwrap().is_cancelled());
}

#[test]
fn full_sets_preferences_and_batch_overrides_are_independent_of_strict() {
    let mut app = ShopBotApp::default();
    let mut goal = app.fitting.goal();
    assert!(!goal.full_sets);
    goal.full_sets = true;
    let pref = gear::prefs::HeroPref::from_goal(&goal);
    let saved = serde_json::to_vec(&pref).unwrap();
    let pref: gear::prefs::HeroPref = serde_json::from_slice(&saved).unwrap();
    let batch = &mut app.fitting.batch;
    assert!(batch.effective_goal("c1001", &pref, 10, false).full_sets);
    batch.shared.full_sets = batch::TriState::Off;
    assert!(!batch.effective_goal("c1001", &pref, 10, false).full_sets);
    batch.mark_override("c1001", batch::OverrideField::FullSets);
    let own = batch.effective_goal("c1001", &pref, 10, false);
    assert!(own.full_sets && !own.strict);
    assert!(!batch.effective_goal("c1002", &pref, 10, false).full_sets);
}

#[test]
fn unique_sets_toggle_off_without_adding_duplicate_or_consuming_revision() {
    for set in [12, 13, 21, 23] {
        let mut app = ShopBotApp::default();
        let _ = app.gear_event(Event::CycleSet(set));
        let revision = app.fitting.revision;
        let _ = app.gear_event(Event::AddSet(set));
        assert_eq!(app.fitting.revision, revision);
        assert_eq!(ordered_sets(&app.fitting.sets), [set]);
        let _ = app.gear_event(Event::CycleSet(set));
        assert_eq!(selected_pieces(&app.fitting.sets), 0);
        let mut pref = gear::prefs::HeroPref::default();
        pref.sets.extend([
            SETS[set].0.to_owned(),
            SETS[set].1.to_owned(),
            "生命".into(),
        ]);
        assert_eq!(pref.to_goal(10).sets, [SETS[set].0, "生命"]);
        assert_eq!(pref.sets.len(), 3);
    }
}

#[test]
fn weight_sliders_sync_with_strict_toggle_and_useful_edits() {
    use iced::advanced::{layout, widget::Tree};

    let renderer = test_renderer();
    let weight_has_slider = |app: &ShopBotApp, refine: bool, stat: usize| {
        let mut root = if refine {
            app.gear_conditions_for_refine()
        } else {
            app.gear_conditions(false)
        };
        let size = Size::new(480., 510.);
        let mut tree = Tree::new(root.as_widget());
        let node = root.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        // column![settings, required, restrictions, middle, controls]
        let fields = if refine {
            &node.children()[3]
        } else {
            // range_controls returns column![tabs, fields]
            &node.children()[3].children()[1]
        };
        let pos = STAT_ORDER.iter().position(|&i| i == stat).unwrap();
        let row = if refine {
            &fields.children()[1 + pos].children()[0]
        } else {
            &fields.children()[1 + pos]
        };
        // row![label, min_widget, max_widget, weight]: slider row has 2 children, "已排除" has 1.
        row.children()[3].children().len() == 2
    };

    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1002".into();
    app.fitting.style = Some(Style::Control);
    let hero = app.fitting.current().unwrap().clone();
    let excluded = [0usize, 4, 5, 7, 8];
    let default_useful = app.fitting.goal().effective_attributes(&hero);
    for &i in &excluded {
        assert!(!default_useful[i], "expected stat {i} excluded by default");
    }

    // 1. 默认（纯净关闭，useful = None）：所有允许属性都显示权重滑块。
    for i in 0..9 {
        assert!(weight_has_slider(&app, false, i), "default {i}");
    }

    // 2. 打开纯净（useful = None）：被排除属性（含普通英雄的夹攻率）立即切换为「已排除」。
    let _ = app.gear_event(Event::Strict(true));
    for (i, &expected) in default_useful.iter().enumerate() {
        assert_eq!(
            weight_has_slider(&app, false, i),
            expected,
            "strict on (auto) {i}"
        );
    }
    assert!(!weight_has_slider(&app, false, 8));

    // 2b. 指定夹攻套时，纯净模式下夹攻率自动纳入并显示滑块；取消指定后恢复排除。
    app.fitting.sets[0] = Some(gear::UNITY_SET);
    assert!(weight_has_slider(&app, false, 8));
    app.fitting.sets[0] = None;
    assert!(!weight_has_slider(&app, false, 8));

    // 3. 点击单个属性名纳入（useful = Some）：仅该属性出现滑块，其余保持同步。
    let _ = app.gear_event(Event::Useful(0));
    assert!(weight_has_slider(&app, false, 0));
    for &i in &[4usize, 5, 7, 8] {
        assert!(!weight_has_slider(&app, false, i), "after toggle {i}");
    }
    // 再次点击排除攻击后，滑块立即收起。
    let _ = app.gear_event(Event::Useful(0));
    assert!(!weight_has_slider(&app, false, 0));

    // 4. 关闭纯净（useful 仍为 Some）：所有允许属性的滑块立即复原。
    let _ = app.gear_event(Event::Strict(false));
    for i in 0..9 {
        assert!(weight_has_slider(&app, false, i), "strict off restore {i}");
    }
    // 关闭纯净后拖动已复原的滑块（权重 > 0），有效属性同步纳入该项，避免求解器忽略权重。
    let _ = app.gear_event(Event::Weight(4, 5));
    assert!(app.fitting.goal().effective_attributes(&hero)[4]);

    // 5. 批量微调视图遵循 effective_goal.strict（即使个人 state.strict 为 false）。
    app.fitting.batch.active = true;
    app.fitting.batch.order = vec![app.fitting.hero.clone()];
    app.fitting.batch.shared.strict = batch::TriState::On;
    assert!(!weight_has_slider(&app, true, 5));
    app.fitting.batch.shared.strict = batch::TriState::Off;
    assert!(weight_has_slider(&app, true, 5));
}

#[test]
fn plan_limit_uses_stepper_box_and_repeating_steppers() {
    use iced::advanced::{Layout, clipboard, layout, widget::Tree};
    use iced::mouse::{Button, Cursor, Event as Mouse};
    use iced::{Event as IcedEvent, Point};

    let previous = Source::load_plan_limit();
    let renderer = test_renderer();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    app.fitting.hero = "c1002".into();
    let hero = app.fitting.current().unwrap().clone();
    app.fitting.plan_limit = 30;
    app.fitting.plan_limit_input = "30".into();

    let click_stepper = |state: &Fitting, stepper_index: usize| {
        let mut root = comparison::table(state, &hero, None);
        let size = Size::new(900., 360.);
        let mut tree = Tree::new(root.as_widget());
        let node = root.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        // table -> column![controls, ...] -> controls -> row![label, stepper] -> stepper -> row![−, fraction_box, +]
        let title_row = &node.children()[0].children()[0];
        let stepper = &title_row.children()[1];
        let target = &stepper.children()[stepper_index];
        let center = Point::new(
            node.children()[0].bounds().x
                + title_row.bounds().x
                + stepper.bounds().x
                + target.bounds().x
                + target.bounds().width / 2.,
            node.children()[0].bounds().y
                + title_row.bounds().y
                + stepper.bounds().y
                + target.bounds().y
                + target.bounds().height / 2.,
        );
        let mut messages = Vec::new();
        for ev in [
            IcedEvent::Mouse(Mouse::ButtonPressed(Button::Left)),
            IcedEvent::Mouse(Mouse::ButtonReleased(Button::Left)),
        ] {
            root.as_widget_mut().update(
                &mut tree,
                &ev,
                Layout::new(&node),
                Cursor::Available(center),
                &renderer,
                &mut clipboard::Null,
                &mut iced::advanced::Shell::new(&mut messages),
                &iced::Rectangle::with_size(size),
            );
        }
        messages
    };

    // 1. 输入越界/空草稿不覆写生效上限；后台 tick 不清空草稿；回车回退无效草稿
    let _ = app.gear_event(Event::PlanLimit("5".into()));
    assert_eq!(app.fitting.effective_plan_limit(), 30);
    let _ = app.gear_event(Event::PlanLimit("".into()));
    assert_eq!(app.fitting.effective_plan_limit(), 30);
    let _ = app.gear_event(Event::UpdateTick);
    assert_eq!(app.fitting.plan_limit_input, "");
    let _ = app.gear_event(Event::PlanLimitCommit);
    assert_eq!(app.fitting.plan_limit_input, "30");

    let _ = app.gear_event(Event::PlanLimit("45".into()));
    assert_eq!(app.fitting.effective_plan_limit(), 45);
    let _ = app.gear_event(Event::PlanLimitCommit);
    assert_eq!(app.fitting.plan_limit_input, "45");

    // 2. − / + 按钮每次 ±5，并受 10..=100 边界约束
    for (idx, expected) in [(0usize, 40usize), (2usize, 45usize)] {
        let msgs = click_stepper(&app.fitting, idx);
        assert_eq!(msgs.len(), 1);
        let Message::Gear(ev) = msgs.into_iter().next().unwrap() else {
            panic!("expected gear event");
        };
        let _ = app.gear_event(ev);
        assert_eq!(app.fitting.effective_plan_limit(), expected);
    }

    // 3. 边界值禁用对应按钮
    app.fitting.plan_limit = gear::PLAN_LIMIT_MIN;
    app.fitting.plan_limit_input = gear::PLAN_LIMIT_MIN.to_string();
    assert!(click_stepper(&app.fitting, 0).is_empty());
    let _ = app.gear_event(Event::PlanLimitStep(-5));
    assert_eq!(app.fitting.effective_plan_limit(), gear::PLAN_LIMIT_MIN);

    app.fitting.plan_limit = gear::PLAN_LIMIT_MAX;
    app.fitting.plan_limit_input = gear::PLAN_LIMIT_MAX.to_string();
    assert!(click_stepper(&app.fitting, 2).is_empty());
    let _ = app.gear_event(Event::PlanLimitStep(5));
    assert_eq!(app.fitting.effective_plan_limit(), gear::PLAN_LIMIT_MAX);

    // 4. 其他用户操作回退无效草稿
    let _ = app.gear_event(Event::PlanLimit("9".into()));
    let _ = app.gear_event(Event::MultiSort);
    assert_eq!(
        app.fitting.plan_limit_input,
        gear::PLAN_LIMIT_MAX.to_string()
    );

    // 5. 验证不同数量（0/0、1/12、100/100）下步进框 X 坐标与宽度完全一致，无布局跳动
    let stepper_rect = |state: &Fitting| {
        let mut root = comparison::table(state, &hero, None);
        let size = Size::new(780., 200.);
        let mut tree = Tree::new(root.as_widget());
        let node = root.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let title_row = &node.children()[0].children()[0];
        let b = title_row.children()[1].bounds();
        (title_row.bounds().x + b.x, b.width)
    };
    let make_plans = |n: usize| {
        Arc::new(
            (0..n)
                .map(|_| Build {
                    stats: [0.; LABELS.len()],
                    overflow: Default::default(),
                    accessories: Accessories::default(),
                    imprint: None,
                    score: 0.,
                    score_detail: Default::default(),
                    sets: vec![],
                    pieces: vec![],
                    approximate: false,
                })
                .collect::<Vec<_>>(),
        )
    };
    app.fitting.plan_limit = 30;
    app.fitting.plan_limit_input = "30".into();
    app.fitting.plans = make_plans(0);
    let r0 = stepper_rect(&app.fitting);
    app.fitting.plans = make_plans(12);
    let r12 = stepper_rect(&app.fitting);
    app.fitting.plan_limit = 100;
    app.fitting.plan_limit_input = "100".into();
    app.fitting.plans = make_plans(100);
    app.fitting.selected = 99;
    let r100 = stepper_rect(&app.fitting);
    assert_eq!(r0, r12, "stepper shifted between 0/0 and 1/12");
    assert_eq!(r0, r100, "stepper shifted between 0/0 and 100/100");
    app.fitting.selected = 0;

    if let Some(dir) = std::env::var_os("E7_UI_RENDER_DIR") {
        use iced::advanced::Renderer as _;
        let out = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&out).unwrap();
        let mut renderer = renderer;
        let render_row = |renderer: &mut iced::Renderer, state: &Fitting, label: &str| {
            let mut root: Element<'_, Message> = container(
                iced::widget::column![
                    text(label).size(11).color(epic::SUBTLE),
                    comparison::table(state, &hero, None),
                ]
                .spacing(6),
            )
            .padding([12, 16])
            .width(Length::Fill)
            .style(|_| container::Style {
                background: Some(epic::BG.into()),
                ..Default::default()
            })
            .into();
            let size = Size::new(780., 78.);
            let viewport = iced::Rectangle::with_size(size);
            let mut tree = Tree::new(root.as_widget());
            let node = root.as_widget_mut().layout(
                &mut tree,
                renderer,
                &layout::Limits::new(Size::ZERO, size),
            );
            let mut messages = Vec::new();
            root.as_widget_mut().update(
                &mut tree,
                &IcedEvent::Window(iced::window::Event::RedrawRequested(
                    std::time::Instant::now(),
                )),
                Layout::new(&node),
                Cursor::Unavailable,
                renderer,
                &mut clipboard::Null,
                &mut iced::advanced::Shell::new(&mut messages),
                &viewport,
            );
            renderer.reset(viewport);
            root.as_widget().draw(
                &tree,
                renderer,
                &epic::app_theme(),
                &Default::default(),
                Layout::new(&node),
                Cursor::Unavailable,
                &viewport,
            );
            let scale = 2.0_f32;
            let w = (size.width * scale) as u32;
            let h = (size.height * scale) as u32;
            let px = renderer.screenshot(Size::new(w, h), scale, epic::BG);
            ::image::RgbaImage::from_raw(w, h, px).unwrap()
        };

        let plans_0 = make_plans(0);
        let plans_12 = make_plans(12);
        let plans_100 = make_plans(100);
        let cases = [
            ("1. 默认空方案（0 / 30）", 30usize, "30", 0usize, &plans_0),
            ("2. 越界输入红框态（沿用 30）", 30, "5", 0, &plans_0),
            ("3. 下界 10（− 号禁用）", 10, "10", 0, &plans_0),
            ("4. 上界 100（+ 号禁用）", 100, "100", 0, &plans_0),
            (
                "5. 已有 12 个方案（选中第 1 个，上限 30）",
                30,
                "30",
                0,
                &plans_12,
            ),
            (
                "6. 满额 100 / 100（位置完全对齐）",
                100,
                "100",
                99,
                &plans_100,
            ),
        ];

        let mut images = Vec::new();
        for (label, limit, input, selected, plans) in cases {
            app.fitting.plan_limit = limit;
            app.fitting.plan_limit_input = input.into();
            app.fitting.selected = selected;
            app.fitting.plans = Arc::clone(plans);
            images.push(render_row(&mut renderer, &app.fitting, label));
        }
        let width = images[0].width();
        let row_h = images[0].height();
        let mut sheet = ::image::RgbaImage::new(width, row_h * images.len() as u32);
        for (i, img) in images.iter().enumerate() {
            ::image::imageops::overlay(&mut sheet, img, 0, (i as u32 * row_h) as i64);
        }
        sheet.save(out.join("plan-limit-states.png")).unwrap();
    }

    let _ = Source::save_plan_limit(previous);
}
