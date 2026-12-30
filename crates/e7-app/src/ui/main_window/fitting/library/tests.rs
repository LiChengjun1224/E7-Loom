use super::*;
use serde_json::json;

#[test]
fn hero_tile_hover_changes_only_the_outline() {
    use iced::advanced::renderer::Headless;
    use iced::advanced::{Layout, Renderer as _, Shell, clipboard, layout, widget::Tree};
    use iced::mouse::Cursor;
    let catalog = Catalog::embedded().unwrap();
    let data = Snapshot::catalog_only(&catalog);
    let mut renderer = crate::ui::main_window::tests::test_renderer();
    let width = TILE_MIN_WIDTH[0] as u32;
    let height = TILE_HEIGHT[0] as u32;
    let size = Size::new(width as f32, height as f32);
    let viewport = iced::Rectangle::with_size(size);
    let mut card = tile(&data, &catalog, 0, 0);
    let mut tree = Tree::new(card.as_widget());
    let node =
        card.as_widget_mut()
            .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
    let mut render = |cursor| {
        renderer.reset(viewport);
        let now = Instant::now();
        for time in [now, now + Duration::from_millis(300)] {
            card.as_widget_mut().update(
                &mut tree,
                &iced::Event::Window(iced::window::Event::RedrawRequested(time)),
                Layout::new(&node),
                cursor,
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut Vec::new()),
                &viewport,
            );
        }
        card.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &Default::default(),
            Layout::new(&node),
            cursor,
            &viewport,
        );
        renderer.screenshot(Size::new(width, height), 1., iced::Color::BLACK)
    };
    let idle = render(Cursor::Unavailable);
    let hover = render(Cursor::Available(iced::Point::new(12., 12.)));
    assert_ne!(idle, hover);
    for y in 5..(height as usize - 5) {
        let inner = (y * width as usize + 5) * 4..(y * width as usize + width as usize - 5) * 4;
        assert_eq!(idle[inner.clone()], hover[inner]);
    }
}

#[test]
fn longest_hero_name_fits_single_line_in_codex_tile() {
    use iced::advanced::renderer::Headless;
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    use iced::mouse::Cursor;
    platform::install_cjk_font();
    let catalog = Catalog::embedded().unwrap();
    let data = Snapshot::catalog_only(&catalog);
    let longest_index = data
        .atlas
        .iter()
        .enumerate()
        .max_by_key(|(_, id)| catalog.heroes[*id].name.chars().count())
        .unwrap()
        .0;
    let longest_name = &catalog.heroes[&data.atlas[longest_index]].name;
    let size = Size::new(TILE_MIN_WIDTH[0], TILE_HEIGHT[0]);
    let viewport = iced::Rectangle::with_size(size);
    let mut renderer = crate::ui::main_window::tests::test_renderer();
    renderer.reset(viewport);
    let mut card = tile(&data, &catalog, 0, longest_index);
    let mut tree = Tree::new(card.as_widget());
    let node =
        card.as_widget_mut()
            .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
    let body = &node.children()[0];
    let name_slot = &body.children()[1];
    let name_col = &name_slot.children()[0];
    let name_text = &name_col.children()[0];
    // Text line height must stay strictly single-line (<= 20px) and fit inside inner card width.
    assert!(
        name_text.size().height <= 20.,
        "{longest_name} wrapped: {:?}",
        name_text.size()
    );
    assert!(
        name_text.size().width <= TILE_MIN_WIDTH[0] - 12.,
        "{longest_name} clipped: {:?} in {}",
        name_text.size(),
        TILE_MIN_WIDTH[0]
    );
    // Visually save a 2x proof render for sanity checking only when inspecting locally.
    card.as_widget().draw(
        &tree,
        &mut renderer,
        &Theme::Dark,
        &Default::default(),
        Layout::new(&node),
        Cursor::Unavailable,
        &viewport,
    );
    let pixels = renderer.screenshot(
        Size::new(size.width as u32 * 2, size.height as u32 * 2),
        2.,
        epic::BG,
    );
    assert_eq!(
        pixels.len(),
        (size.width as usize * 2) * (size.height as usize * 2) * 4
    );
}

#[test]
fn saved_copy_only_previews_and_first_copy_promotes_with_equipment() {
    let root = std::env::temp_dir().join(format!("e7-plan-copy-ui-{}", std::process::id()));
    let dir = root.join("vault");
    let export = root.join("export.json");
    std::fs::create_dir_all(&root).unwrap();
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let slots = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"];
    let items: Vec<_> = ["a", "b", "c"]
        .into_iter()
        .flat_map(|tag| {
            slots.iter().map(move |slot| {
                json!({
                    "id":format!("{tag}-{slot}"), "gear":slot, "level":90, "enhance":15,
                    "set":"SpeedSet", "main":{"type":"Attack","value":525}, "substats":[]
                })
            })
        })
        .collect();
    let doc = json!({"items":items,"heroes":[{"code":"c1001"},{"code":"c1002"}]});
    std::fs::write(&export, serde_json::to_vec(&doc).unwrap()).unwrap();
    let active = Snapshot::read(&export, &catalog).unwrap();
    active.store(&dir).unwrap();
    let mut active = Snapshot::open(&dir, active.entry, &catalog).unwrap();
    let key = active.entry.key.clone();
    let sets = {
        let inventory = Arc::make_mut(active.inventory.as_mut().unwrap());
        inventory.set_local_path(root.join(format!("{key}.json")));
        for (index, piece) in inventory.items.iter_mut().enumerate() {
            piece.owner = match index / 6 {
                0 => "@import:0",
                1 => "@import:1",
                _ => "",
            }
            .into();
        }
        (0..3)
            .map(|set| inventory.items[set * 6..set * 6 + 6].to_vec())
            .collect::<Vec<_>>()
    };
    let build = |set: usize| gear::Build {
        accessories: Default::default(),
        imprint: None,
        stats: [0.; 9],
        overflow: Default::default(),
        score: 0.,
        score_detail: Default::default(),
        sets: Vec::new(),
        pieces: sets[set].clone(),
        approximate: false,
    };
    let primary = active
        .inventory
        .as_ref()
        .unwrap()
        .library_plan(&catalog.heroes["c1001"], &build(0), Goal::default())
        .unwrap();
    let saved = vault::save_primary(&dir, &key, Vec::new(), primary).unwrap();
    active.activate(&dir, &catalog, saved);
    let inventory = active.inventory.clone().unwrap();
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(catalog.clone());
    app.fitting.inventory = Some(inventory);
    app.fitting.source = Some(Source::library());
    app.fitting.hero = "c1001".into();
    app.fitting.plans = Arc::new(vec![build(1)]);
    app.fitting.library.active = Some(Arc::new(active));
    app.fitting.library.entries = vault::entries(&dir).unwrap();
    app.fitting.library.initialized = true;
    app.fitting.library.tab = 3;
    let owners = |app: &ShopBotApp| {
        app.fitting
            .inventory
            .as_ref()
            .unwrap()
            .items
            .iter()
            .map(|piece| piece.owner.clone())
            .collect::<Vec<_>>()
    };
    let _ = app.saved_plan_action(Command::SaveCopy, dir.clone());
    let plans = vault::saved(&dir, &key).unwrap().0;
    assert_eq!(plans.len(), 2);
    assert_eq!(plans[1].role, PlanRole::Copy);
    assert_eq!(
        owners(&app),
        [vec!["@import:0"; 6], vec!["@import:1"; 6], vec![""; 6]].concat()
    );
    app.fitting.plans = Arc::new(vec![build(2)]);
    let _ = app.saved_plan_action(Command::SaveCopy, dir.clone());
    assert_eq!(vault::saved(&dir, &key).unwrap().0.len(), 3);
    assert_eq!(
        owners(&app),
        [vec!["@import:0"; 6], vec!["@import:1"; 6], vec![""; 6]].concat()
    );
    let _ = app.saved_plan_action(Command::SwitchPrimary(2), dir.clone());
    let plans = vault::saved(&dir, &key).unwrap().0;
    assert_eq!(plans[0].pieces[0], "c-Weapon");
    assert_eq!(plans[0].role, PlanRole::Primary);
    assert_eq!(plans[1].pieces[0], "b-Weapon");
    assert_eq!(plans[2].pieces[0], "a-Weapon");
    assert_eq!(plans[2].role, PlanRole::Copy);
    assert_eq!(
        owners(&app),
        [vec![""; 6], vec!["@import:1"; 6], vec!["@import:0"; 6]].concat()
    );
    let _ = app.saved_plan_action(Command::SwitchPrimary(1), dir.clone());
    let plans = vault::saved(&dir, &key).unwrap().0;
    assert_eq!(plans[0].pieces[0], "b-Weapon");
    assert_eq!(plans[0].role, PlanRole::Primary);
    assert_eq!(plans[1].pieces[0], "a-Weapon");
    assert_eq!(plans[2].pieces[0], "c-Weapon");
    assert_eq!(plans[2].role, PlanRole::Copy);
    assert_eq!(
        owners(&app),
        [vec![""; 6], vec!["@import:0"; 6], vec![""; 6]].concat()
    );
    let _ = app.saved_plan_action(Command::DeletePlan(0), dir.clone());
    let plans = vault::saved(&dir, &key).unwrap().0;
    assert_eq!(plans.len(), 2);
    assert_eq!(plans[0].pieces[0], "a-Weapon");
    assert_eq!(plans[0].role, PlanRole::Primary);
    assert_eq!(plans[1].role, PlanRole::Copy);
    assert_eq!(
        owners(&app),
        [vec!["@import:0"; 6], vec![""; 6], vec![""; 6]].concat()
    );
    let _ = app.saved_plan_action(Command::DeletePlan(1), dir.clone());
    assert_eq!(vault::saved(&dir, &key).unwrap().0.len(), 1);
    assert_eq!(
        owners(&app),
        [vec!["@import:0"; 6], vec![""; 6], vec![""; 6]].concat()
    );
    app.fitting.plans = Arc::new(vec![build(2)]);
    let _ = app.saved_plan_action(Command::Install, dir.clone());
    let plans = vault::saved(&dir, &key).unwrap().0;
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].pieces[0], "c-Weapon");
    assert_eq!(plans[0].role, PlanRole::Primary);
    assert_eq!(
        owners(&app),
        [vec![""; 6], vec![""; 6], vec!["@import:0"; 6]].concat()
    );
    assert!(
        app.fitting
            .library
            .active
            .as_ref()
            .unwrap()
            .inventory
            .is_some()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn worn_primary_beats_legacy_order_and_copy_can_be_loaded_promoted_and_deleted() {
    let root = std::env::temp_dir().join(format!("e7-imported-primary-{}", std::process::id()));
    let dir = root.join("vault");
    let export = root.join("export.json");
    std::fs::create_dir_all(&root).unwrap();
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let slots = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"];
    let items: Vec<_> = ["a", "b"]
        .into_iter()
        .flat_map(|tag| {
            slots.iter().map(move |slot| {
                json!({
                    "id":format!("{tag}-{slot}"), "gear":slot, "level":90, "enhance":15,
                    "set":"SpeedSet", "main":{"type":"Attack","value":525}, "substats":[]
                })
            })
        })
        .collect();
    let mut items = items;
    for piece in items[..4].iter_mut() {
        piece["equippedById"] = json!("unit");
    }
    for piece in &mut items[10..] {
        piece["equippedById"] = json!("unit");
    }
    let doc = json!({"items": items, "heroes": [{"code":"c1001","id":"unit"}]});
    std::fs::write(&export, serde_json::to_vec(&doc).unwrap()).unwrap();
    let snapshot = Snapshot::read(&export, &catalog).unwrap();
    snapshot.store(&dir).unwrap();
    let mut active = Snapshot::open(&dir, snapshot.entry.clone(), &catalog).unwrap();
    let key = active.entry.key.clone();
    let sets = {
        let inventory = Arc::make_mut(active.inventory.as_mut().unwrap());
        inventory.set_local_path(root.join(format!("{key}.json")));
        for (index, piece) in inventory.items.iter_mut().enumerate() {
            piece.owner = if index < 6 { "@import:0" } else { "" }.into();
        }
        (0..2)
            .map(|set| inventory.items[set * 6..set * 6 + 6].to_vec())
            .collect::<Vec<_>>()
    };
    let build = |set: usize| gear::Build {
        accessories: Default::default(),
        imprint: None,
        stats: [0.; 9],
        overflow: Default::default(),
        score: 0.,
        score_detail: Default::default(),
        sets: Vec::new(),
        pieces: sets[set].clone(),
        approximate: false,
    };
    let primary = active
        .inventory
        .as_ref()
        .unwrap()
        .library_plan(&catalog.heroes["c1001"], &build(0), Goal::default())
        .unwrap();
    gear::save_json(&dir.join(format!("{key}.plans")), &[primary]).unwrap();
    active = Snapshot::open(&dir, snapshot.entry.clone(), &catalog).unwrap();
    Arc::make_mut(active.inventory.as_mut().unwrap())
        .set_local_path(root.join(format!("{key}.json")));
    assert_eq!(active.plans.len(), 2);
    assert_eq!(active.plans[0].role, PlanRole::Copy);
    assert_eq!(active.plans[1].role, PlanRole::Primary);
    assert_eq!(active.plans[1].pieces[4], "b-Ring");
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(catalog.clone());
    app.fitting.inventory = active.inventory.clone();
    app.fitting.source = Some(Source::library());
    app.fitting.hero = "c1001".into();
    app.fitting.library.active = Some(Arc::new(active));
    app.fitting.library.entries = vault::entries(&dir).unwrap();
    app.fitting.library.initialized = true;
    app.fitting.library.tab = 3;
    let _ = app.library_event(Command::EquipAt(0));
    assert_eq!(app.fitting.plans[0].pieces[4].id, "a-Ring");
    let _ = app.saved_plan_action(Command::SwitchPrimary(0), dir.clone());
    let saved = vault::saved(&dir, &key).unwrap().0;
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].pieces[4], "a-Ring");
    assert_eq!(saved[0].role, PlanRole::Primary);
    assert!(saved[0].goal.is_some());
    assert_eq!(saved[1].pieces[4], "b-Ring");
    assert_eq!(saved[1].role, PlanRole::Copy);
    let active = app.fitting.library.active.as_ref().unwrap();
    assert_eq!(active.plans.len(), 2);
    assert_eq!(active.plans[0].pieces[4], "a-Ring");
    assert_eq!(active.plans[0].role, PlanRole::Primary);
    assert_eq!(active.plans[1].role, PlanRole::Copy);
    let owners: Vec<_> = app
        .fitting
        .inventory
        .as_ref()
        .unwrap()
        .items
        .iter()
        .map(|piece| piece.owner.as_str())
        .collect();
    assert!(owners[..6].iter().all(|owner| *owner == "unit"));
    assert!(owners[6..].iter().all(|owner| owner.is_empty()));
    let restored = Snapshot::open(&dir, snapshot.entry.clone(), &catalog).unwrap();
    assert_eq!(restored.plans[0].role, PlanRole::Copy);
    assert_eq!(restored.plans[1].role, PlanRole::Primary);
    let _ = app.saved_plan_action(Command::DeletePlan(0), dir.clone());
    let reopened = Snapshot::open(&dir, snapshot.entry, &catalog).unwrap();
    assert_eq!(reopened.plans.len(), 1);
    assert_eq!(reopened.plans[0].pieces[4], "b-Ring");
    assert_eq!(reopened.plans[0].role, PlanRole::Primary);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saving_an_external_simulation_previews_the_exact_inventory_before_writing() {
    let root = std::env::temp_dir().join(format!("e7-external-plan-{}", std::process::id()));
    let vault = root.join("vault");
    let file = root.join("current.json");
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let pieces = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"].map(|slot| {
        json!({"id":slot, "gear":slot, "level":90, "enhance":15, "set":"SpeedSet",
            "main":{"type":"Attack","value":525}, "substats":[]})
    });
    let original = json!({"heroes":[{"code":"c1001"}], "items":pieces});
    gear::save_json(&file, &original).unwrap();
    let inventory = Arc::new(Inventory::load(&file).unwrap());
    let hero = &catalog.heroes["c2188"];
    let solved = gear::solve(&inventory, hero, &Goal::default()).unwrap();
    let plan = inventory
        .library_plan(hero, &solved[0], Goal::default())
        .unwrap();
    let collect = || {
        load(
            &vault,
            Command::CollectRoster,
            Some(catalog.clone()),
            None,
            Some((inventory.clone(), vec![plan.clone()])),
            None,
        )
    };
    gear::save_json(&file, &json!({"items":pieces})).unwrap();
    assert!(collect().is_err());
    gear::save_json(&file, &original).unwrap();
    let Some(Loaded::Preview(data)) = collect().unwrap() else {
        panic!("缺少入库预览")
    };
    assert_eq!(data.pending_plans(), std::slice::from_ref(&plan));
    assert_eq!(data.heroes, ["c1001"]);
    assert!(!vault.exists());
    let mut app = ShopBotApp {
        page: Page::Library,
        ..Default::default()
    };
    app.fitting.catalog = Some(catalog.clone());
    app.fitting.library.initialized = true;
    let _ = app.library_event(Command::Ready(Ok(Some(Loaded::Preview(data.clone())))));
    let _ = app.library_event(Command::Cancel);
    assert!(!vault.exists());
    assert_eq!(app.page, Page::Gear);
    let result = load(
        &vault,
        Command::Confirm,
        Some(catalog.clone()),
        Some(data.clone()),
        None,
        None,
    )
    .unwrap();
    assert!(matches!(
        result,
        Some(Loaded::Saved {
            confirmed: true,
            ..
        })
    ));
    let saved = Snapshot::open(&vault, data.entry.clone(), &catalog).unwrap();
    assert_eq!(saved.heroes, ["c1001"]);
    assert!(saved.pending_plans().is_empty());
    assert_eq!(saved.plans, std::slice::from_ref(&plan));
    assert!(matches!(collect().unwrap(), Some(Loaded::Active { .. })));
    assert_eq!(vault::saved(&vault, inventory.key()).unwrap().0, [plan]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn managing_sources_keeps_the_order_inventory_and_simulated_plans_in_sync() {
    use iced::advanced::{layout, widget::Tree};
    let root = std::env::temp_dir().join(format!("e7-manage-sources-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let vault = root.join("vault");
    let export = |id: &str| {
        let file = root.join(format!("测试导出-{id}.json"));
        let pieces = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"].map(|slot| {
            json!({"id":slot, "gear":slot, "level":90, "enhance":15, "set":"SpeedSet",
                "main":{"type":"Attack", "value":525}, "substats":[]})
        });
        gear::save_json(
            &file,
            &json!({"items":pieces, "heroes":[{"code":id},{"code":id}]}),
        )
        .unwrap();
        file
    };
    let first = export("c1001");
    let second = export("c1170");
    let mut app = ShopBotApp {
        page: Page::Library,
        ..Default::default()
    };
    app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
    let run = |app: &mut ShopBotApp, command: Command| {
        let library = &app.fitting.library;
        let previous = if matches!(command, Command::Confirm) {
            library.preview.clone()
        } else {
            library.active.clone()
        };
        let result = load(
            &vault,
            command,
            app.fitting.catalog.clone(),
            previous,
            None,
            None,
        );
        let _ = app.library_event(Command::Ready(result));
        assert!(
            app.fitting.library.error.is_empty(),
            "{}",
            app.fitting.library.error
        );
    };
    run(&mut app, Command::Refresh);
    let catalog = app.fitting.catalog.as_ref().unwrap();
    let empty = app.fitting.library.display_data(catalog).unwrap();
    assert_eq!(empty.counts(), [catalog.heroes.len(), 0, 0, 0]);
    assert!(empty.heroes.is_empty());
    let _ = app.library_event(Command::Select(0));
    assert_eq!(app.library_detail().1, 936);
    let _ = app.update(Message::Dismiss);
    run(&mut app, Command::Preview(first.clone()));
    assert!(vault::entries(&vault).unwrap().is_empty());
    assert!(app.fitting.inventory.is_none());
    let _ = app.library_event(Command::Cancel);
    assert!(app.fitting.library.preview.is_none());
    assert!(!app.fitting.library.busy);
    assert!(app.fitting.inventory.is_none());
    app.fitting.inventory = Some(Arc::new(Inventory::load(&first).unwrap()));
    app.fitting.source = Some(Source::selected(first.clone()).unwrap());
    app.fitting.hero = "c2188".into();
    app.fitting.inputs[3] = "210".into();
    let external_revision = app.fitting.revision;
    for file in [&first, &second] {
        run(&mut app, Command::Preview(file.clone()));
        let before = app
            .fitting
            .library
            .preview
            .as_ref()
            .unwrap()
            .inventory
            .as_ref()
            .unwrap()
            .items
            .as_ptr();
        run(&mut app, Command::Confirm);
        assert_eq!(
            app.fitting.inventory.as_ref().unwrap().items.as_ptr(),
            before
        );
        assert!(app.fitting.using_library_source());
        assert_eq!(app.fitting.library.active.as_ref().unwrap().heroes.len(), 1);
        if file == &first {
            assert_eq!(app.fitting.hero, "c2188");
            assert_eq!(app.fitting.inputs[3], "210");
            assert_eq!(app.fitting.revision, external_revision);
            assert!(
                app.fitting
                    .inventory
                    .as_ref()
                    .unwrap()
                    .path
                    .starts_with(&vault)
            );
        }
    }
    let used = app.fitting.inventory.clone().unwrap();
    let previous_revision = app.fitting.revision;
    run(&mut app, Command::Preview(second.clone()));
    run(&mut app, Command::Confirm);
    assert!(Arc::ptr_eq(&used, app.fitting.inventory.as_ref().unwrap()));
    assert_eq!(app.fitting.revision, previous_revision);
    assert_eq!(app.fitting.library.entries.len(), 2);
    let first_entry = app.fitting.library.entries[1].clone();
    let second_entry = app.fitting.library.entries[0].clone();
    let _ = app.library_event(Command::Manage);
    let _ = app.library_event(Command::Remove(first_entry.key.clone()));
    assert!(!app.fitting.library.busy);
    run(&mut app, Command::Move(first_entry.key.clone(), true));
    let reordered = vault::entries(&vault).unwrap();
    assert_eq!(reordered, [first_entry.clone(), second_entry.clone()]);
    assert_eq!(
        vault::last_source(&vault, &reordered),
        Some(second_entry.clone())
    );
    let mut restored = ShopBotApp::default();
    restored.fitting.catalog = app.fitting.catalog.clone();
    restored.fitting.source = Some(Source::library());
    run(&mut restored, Command::Refresh);
    assert_eq!(restored.fitting.hero, "c1170");
    assert_eq!(
        restored.fitting.inventory.as_ref().unwrap().key(),
        second_entry.key
    );
    let renderer = crate::ui::main_window::tests::test_renderer();
    for width in [956., 1176.] {
        let _ = app.library_event(Command::AskRemove(Some(first_entry.key.clone())));
        let mut page = app.library_page();
        let mut tree = Tree::new(page.as_widget());
        let size = Size::new(width, 590.);
        let node = page.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        assert_eq!(node.size(), size);
    }
    let _ = app.library_event(Command::AskRemove(None));
    let broken = vault.join(format!("{}.json", first_entry.key));
    std::fs::write(&broken, b"{}").unwrap();
    let error = load(
        &vault,
        Command::Switch(first_entry.clone()),
        app.fitting.catalog.clone(),
        None,
        None,
        None,
    );
    assert!(error.is_err());
    let _ = app.library_event(Command::Ready(error));
    assert_eq!(
        app.fitting.inventory.as_ref().unwrap().key(),
        second_entry.key
    );
    assert_eq!(
        vault::last_source(&vault, &reordered),
        Some(second_entry.clone())
    );
    std::fs::copy(&first, &broken).unwrap();
    let old_request = app.fitting.request;
    run(&mut app, Command::Switch(first_entry.clone()));
    assert_eq!(app.fitting.hero, "c1001");
    assert!(app.fitting.request > old_request);
    let _ = app.gear_event(Event::Imported(
        old_request,
        Default::default(),
        Source::default(),
        Err("过期".into()),
    ));
    assert!(app.fitting.source_error.is_empty());
    assert_eq!(
        app.fitting.inventory.as_ref().unwrap().key(),
        first_entry.key
    );
    let data = app.fitting.library.active.as_ref().unwrap();
    let index = data.atlas.iter().position(|id| id == "c2188").unwrap();
    let request = app.fitting.request;
    let _ = app.library_event(Command::EquipAt(index));
    assert_eq!(app.fitting.request, request);
    let hero = app.fitting.current().unwrap();
    assert!(!app.fitting.owns_hero(hero));
    let goal = app.fitting.goal();
    let inventory = app.fitting.inventory.as_ref().unwrap();
    let plans = gear::solve(inventory, hero, &goal).unwrap();
    let plan = inventory.library_plan(hero, &plans[0], goal).unwrap();
    let inventory = inventory.clone();
    for _ in 0..2 {
        let result = load(
            &vault,
            Command::CollectRoster,
            app.fitting.catalog.clone(),
            app.fitting.library.active.clone(),
            Some((inventory.clone(), vec![plan.clone()])),
            None,
        );
        let _ = app.library_event(Command::Ready(result));
        let data = app.fitting.library.active.as_ref().unwrap();
        assert!(Arc::ptr_eq(data.inventory.as_ref().unwrap(), &inventory));
        assert_eq!(data.plans.len(), 1);
        assert!(!data.heroes.contains(&plan.hero));
    }
    let _ = app.library_event(Command::Tab(3));
    let _ = app.library_event(Command::EquipAt(0));
    assert_eq!(app.fitting.hero, "c2188");
    assert_eq!(app.fitting.plans.len(), 1);
    let third = export("c1002");
    let mut spare = Snapshot::read(&third, app.fitting.catalog.as_deref().unwrap()).unwrap();
    let corrupt = spare.entry.clone();
    spare.store(&vault).unwrap();
    std::fs::write(vault.join(format!("{}.json", corrupt.key)), b"{}").unwrap();
    let fallback = load(
        &vault,
        Command::Remove(first_entry.key.clone()),
        app.fitting.catalog.clone(),
        app.fitting.library.active.clone(),
        None,
        None,
    )
    .unwrap();
    let Some(Loaded::Active {
        data: Some(data),
        error,
        ..
    }) = fallback
    else {
        panic!("未能跳过损坏的副本")
    };
    assert_eq!(data.entry, second_entry);
    assert!(error.contains(&corrupt.name));
    assert_eq!(
        vault::last_source(&vault, &vault::entries(&vault).unwrap()),
        Some(second_entry.clone())
    );
    vault::remove_source(&vault, &corrupt.key).unwrap();
    spare = Snapshot::read(&first, app.fitting.catalog.as_deref().unwrap()).unwrap();
    spare.store(&vault).unwrap();
    vault::remember_source(&vault, &first_entry).unwrap();
    let _ = app.library_event(Command::Manage);
    for entry in [&first_entry, &second_entry] {
        let _ = app.library_event(Command::AskRemove(Some(entry.key.clone())));
        run(&mut app, Command::Remove(entry.key.clone()));
        assert!(!vault.join(format!("{}.json", entry.key)).exists());
        if entry == &first_entry {
            assert_eq!(app.fitting.hero, "c1170");
            assert_eq!(
                app.fitting.inventory.as_ref().unwrap().key(),
                second_entry.key
            );
        }
    }
    assert!(first.is_file() && second.is_file());
    assert!(app.fitting.library.entries.is_empty());
    assert!(app.fitting.library.active.is_none());
    assert!(app.fitting.inventory.is_none());
    assert!(app.fitting.plans.is_empty());
    run(&mut app, Command::Preview(first));
    run(&mut app, Command::Confirm);
    let restored = app.fitting.library.active.as_ref().unwrap();
    assert_eq!(restored.plans[0].hero, "c2188");
    assert_eq!(restored.heroes, ["c1001"]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn hero_grid_and_saved_plans_show_dual_attack_as_a_percentage() {
    let base = Catalog::embedded().unwrap().heroes["c1001"].base;
    let mut equipped = base;
    equipped[8] += 8.;
    assert_eq!(stat_amount(8, base[8]), "3%");
    assert_eq!(stat_amount(8, equipped[8]), "11%");
    let _ = detail::stat_grid(base, Some((equipped, gear::Overflow::default())));
}

#[test]
fn virtual_grid_bounds_work_and_covers_partial_last_row() {
    assert_eq!(visible_rows(0, 112., 600., 640.), 0..0);
    for height in TILE_HEIGHT {
        let stride = height + GAP;
        let rows = 50_003usize.div_ceil(5);
        let top = visible_rows(rows, stride, 0., 660.);
        let middle = visible_rows(rows, stride, 512.5 * stride, 660.);
        let bottom = visible_rows(rows, stride, rows as f32 * stride, 660.);
        assert_eq!(top.start, 0);
        assert_eq!(middle.start, 511);
        assert_eq!(bottom.end, rows);
        for range in [top, middle, bottom] {
            assert!(range.len() <= (660. / stride).ceil() as usize + 3);
            let rendered = range.len() as f32 * stride - GAP;
            let padding = (range.start + rows - range.end) as f32 * stride;
            assert_eq!(padding + rendered, rows as f32 * stride - GAP);
        }
    }
}

#[test]
fn facet_menus_toggle_render_with_local_icons_and_stay_open_on_select() {
    let mut app = ShopBotApp::default();
    // 每个页签的每个下拉按钮面与浮层菜单都能渲染（图标+文字，星级只星星）。
    for tab in 0..4 {
        app.fitting.library.tab = tab;
        for slot in 0..5 {
            app.fitting.library.open_facet = Some(slot);
            let _ = app.fitting.library.filter_bar();
            if slot < facet_groups(tab).len() {
                assert!(
                    app.fitting.library.facets().facet_options(slot).is_some(),
                    "tab {tab} slot {slot}"
                );
            }
        }
        app.fitting.library.open_facet = None;
    }
    // 星级选中后下拉面只显示星星，筛选值仍存文字标签。
    app.fitting.library.tab = 2;
    let _ = app.library_event(Command::FacetMenu(1));
    assert_eq!(app.fitting.library.open_facet, Some(1));
    let _ = app.library_event(Command::FacetMenu(1));
    assert_eq!(app.fitting.library.open_facet, None);
    let _ = app.library_event(Command::FacetMenu(1));
    let _ = app.library_event(Command::Facet(1, "3 星".into()));
    assert!(app.fitting.library.filters[1].contains("3 星"));
    assert_eq!(app.fitting.library.open_facet, Some(1));
    let _ = app.library_event(Command::Facet(1, "5 星".into()));
    assert_eq!(app.fitting.library.filters[1].len(), 2);
    let _ = app.library_event(Command::Facet(1, "3 星".into()));
    assert!(!app.fitting.library.filters[1].contains("3 星"));
    let _ = app.library_event(Command::Facet(1, "全部星级".into()));
    assert!(app.fitting.library.filters[1].is_empty());
    let _ = app.fitting.library.filter_bar();
    // 清空筛选同时关闭下拉。
    let _ = app.library_event(Command::FacetMenu(0));
    let _ = app.library_event(Command::Clear);
    assert_eq!(app.fitting.library.open_facet, None);
    assert!(
        app.fitting
            .library
            .filters
            .iter()
            .all(|value| value.is_empty())
    );
    let _ = app.library_event(Command::Scroll(1234.));
    let _ = app.library_event(Command::FacetMenu(0));
    let _ = app.library_event(Command::Filter("x".into()));
    assert_eq!(app.fitting.library.offset, 0.);
    assert_eq!(app.fitting.library.open_facet, None);
    let _ = app.library_event(Command::FacetMenu(0));
    let _ = app.library_event(Command::Tab(1));
    assert_eq!(app.fitting.library.open_facet, None);
    let _ = app.library_event(Command::FacetMenu(0));
    let _ = app.update(Message::SelectPage(Page::Gear));
    assert_eq!(app.fitting.library.open_facet, None);
    let _ = app.library_event(Command::FacetMenu(0));
    let _ = app.update(Message::Dismiss);
    assert_eq!(app.fitting.library.open_facet, None);
}

#[test]
fn opening_a_facet_menu_keeps_the_scroll_position() {
    // 下拉展开/收起时根元素标签必须不变，否则 iced 会重建整棵树，列表回到顶层。
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(catalog);
    app.fitting.library.initialized = true;
    app.fitting.library.tab = 0;
    let tag = |app: &ShopBotApp| app.library_page().as_widget().tag();
    let closed = tag(&app);
    app.fitting.library.open_facet = Some(0);
    assert_eq!(tag(&app), closed);
    app.fitting.library.open_facet = None;
    assert_eq!(tag(&app), closed);
}

#[test]
fn filters_match_personal_records_and_detail_preserves_search() {
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let file = std::env::temp_dir().join(format!(
        "vault-filter-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let slots = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"];
    let mut items = slots.map(|slot| {
        json!({
            "gear":slot, "id":slot, "level":90, "set":"SpeedSet", "enhance":15,
            "main":{"type":"Attack","value":525}, "substats":[]
        })
    });
    items[0]["substats"] = json!([
        {"type":"CriticalHitDamagePercent","value":21}, {"type":"HealthPercent","value":19},
        {"type":"DefensePercent","value":13}, {"type":"Speed","value":7}
    ]);
    let doc = json!({"items":items,"heroes":[{"code":"c1001","artifact":"ef101","artifactLevel":10,"builds":[{"items":slots}]},{"code":"c1170"}]});
    std::fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
    let mut data = Snapshot::read(&file, &catalog).unwrap();
    std::fs::remove_file(file).unwrap();
    let five_star = gear::artifacts()
        .find(|artifact| artifact.grade == 5)
        .unwrap();
    data.artifacts.push(vault::Artifact {
        name: five_star.name.clone(),
        item: Some(five_star),
        owner: String::new(),
        level: Some(30),
        limit_break: Some(5),
    });
    for (level, owner) in [(Some(12), "c1170"), (None, ""), (Some(30), "")] {
        data.artifacts.push(vault::Artifact {
            name: five_star.name.clone(),
            item: Some(five_star),
            owner: owner.into(),
            level,
            limit_break: None,
        });
    }
    let mut grouped = State {
        tab: 2,
        ..Default::default()
    };
    let count = data.artifacts.len();
    let indices = grouped.matching_indices(&data, &catalog, count);
    let groups = artifacts::group(&data, indices, false);
    assert_eq!(groups, [vec![1, 4, 2, 3], vec![0]]);
    assert_eq!(artifacts::group(&data, indices, true)[0], [0]);
    grouped.filters[2].insert("已佩戴".into());
    grouped.query = "+12".into();
    grouped.invalidate_matches();
    assert_eq!(grouped.matching_indices(&data, &catalog, count), &[2]);
    let copies = detail::artifact_copies(&data, 2);
    assert_eq!(
        copies.iter().map(|a| a.level).collect::<Vec<_>>(),
        [Some(30), Some(30), Some(12), None]
    );
    assert_eq!(copies[2].owner, "c1170");
    let simulated = data.atlas.iter().position(|id| id == "c2188").unwrap();
    assert!(simulated >= data.heroes.len());
    assert!(search_text(&data, &catalog, 0, simulated).contains("未拥有"));
    let data = Arc::new(data);
    assert_eq!(active_sets(&data, &data.plans[0]).collect::<Vec<_>>(), [3]);
    let mut app = ShopBotApp {
        page: Page::Library,
        ..Default::default()
    };
    app.fitting.catalog = Some(catalog.clone());
    app.fitting.library.active = Some(data.clone());
    use iced::advanced::{layout, widget::Tree};
    platform::install_cjk_font();
    let renderer = crate::ui::main_window::tests::test_renderer();
    for width in [340., 800., 1200.] {
        let lines = artifacts::lines(&groups, width);
        for line in &lines {
            let mut card = artifacts::line(&data, &catalog, line);
            let size = Size::new(width, TILE_HEIGHT[2]);
            let mut tree = Tree::new(card.as_widget());
            let node = card.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, size),
            );
            assert_eq!(node.size(), size);
            for group in node.children().iter().filter(|n| !n.children().is_empty()) {
                let content = &group.children()[0];
                let copies = content.children().last().unwrap();
                assert!(copies.size().height >= 94.);
                assert!(copies.children().iter().all(|c| c.size().width >= 76.));
            }
        }
    }
    let _ = app.library_event(Command::Manage);
    let _ = app.library_page();
    let _ = app.library_event(Command::Manage);
    let _ = app.library_event(Command::EquipAt(simulated));
    let state = &app.fitting;
    let unowned = state.current().unwrap();
    assert_eq!(unowned.id, "c2188");
    assert!(!state.owns_hero(unowned));
    let inventory = state.inventory.as_ref().unwrap();
    let goal = Goal::default();
    let plans = gear::solve(inventory, unowned, &goal).unwrap();
    let saved = inventory.library_plan(unowned, &plans[0], goal).unwrap();
    assert_eq!(saved.hero, "c2188");
    assert!(saved.complete());
    assert!(!data.heroes.contains(&saved.hero));
    assert_eq!(
        facet_groups(3)
            .iter()
            .map(|group| group.0)
            .collect::<Vec<_>>(),
        ["属性", "职业", "星座", "初始星级", "套装"]
    );
    for (status, count) in [
        ("已拥有", data.heroes.len()),
        ("未拥有", data.atlas.len() - data.heroes.len()),
    ] {
        let _ = app.library_event(Command::Facet(4, "全部状态".into()));
        let _ = app.library_event(Command::Facet(4, status.into()));
        let state = &app.fitting.library;
        let matching = state.matching_indices(&data, &catalog, data.atlas.len());
        assert_eq!(matching.len(), count);
        assert!(
            matching
                .iter()
                .all(|index| (*index < data.heroes.len()) == (status == "已拥有"))
        );
    }
    for (tab, filters) in [
        (0, vec!["火焰", "骑士", "天秤座"]),
        (1, vec!["武器", "速度", "攻击", "未佩戴"]),
        (2, vec!["通用", "1 星", "已佩戴"]),
        (3, vec!["火焰", "骑士", "天秤座", "3 星", "速度"]),
    ] {
        let _ = app.library_event(Command::Tab(tab));
        for (slot, value) in filters.iter().enumerate() {
            let _ = app.library_event(Command::Facet(slot, (*value).into()));
        }
        assert!(app.fitting.library.accepts(&data, &catalog, 0), "{tab}");
        for width in [956., 1176.] {
            let mut page = app.library_page();
            let mut tree = Tree::new(page.as_widget());
            let size = Size::new(width, 590.);
            let node = page.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, size),
            );
            assert_eq!(node.size(), size);
        }
        let _ = app.library_event(Command::Scroll(112.));
        assert!(app.fitting.library.matches.get().is_some());
        assert!(app.fitting.library.search_text.get().is_none());
        if tab == 1 {
            for query in ["武", "武器"] {
                let _ = app.library_event(Command::Filter(query.into()));
                let state = &app.fitting.library;
                assert_eq!(state.matching_indices(&data, &catalog, slots.len()), &[0]);
                let texts = state.search_text.get().unwrap();
                assert_eq!(texts.iter().filter(|s| s.get().is_some()).count(), 1);
            }
        }
        let _ = app.library_event(Command::Filter("test".into()));
        assert!(app.fitting.library.matches.get().is_none());
        let _ = app.library_event(Command::Scroll(224.));
        let selection = if tab == 0 {
            data.heroes.iter().position(|code| code == "c1170").unwrap()
        } else {
            0
        };
        let _ = app.library_event(Command::Select(selection));
        assert_eq!(app.panel, Some(Panel::Vault));
        {
            let (mut panel, width, height) = app.library_detail();
            // 最小窗口 1000 × 680，弹层四周各保留 32。
            assert!(
                width <= 936 && height <= 616,
                "tab {tab}: {width} × {height}"
            );
            let size = Size::new(width as f32, height as f32);
            let mut tree = Tree::new(panel.as_widget());
            let node = panel.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, size),
            );
            if tab == 1 {
                assert!(
                    node.size().width == 736. && node.size().height <= 442.,
                    "{:?}",
                    node.size()
                );
            }
            let body = node.children()[0].children().last().unwrap();
            let detail = if tab == 0 {
                let scroll = &body.children()[2];
                let columns = &scroll.children()[0];
                assert_eq!(columns.children().len(), 3);
                for column in columns.children() {
                    assert!(column.size().width >= 270.);
                    assert!((column.size().width - columns.children()[0].size().width).abs() < 1.);
                    assert!(column.bounds().x + column.size().width <= scroll.size().width);
                }
                assert!(scroll.size().height >= 420.);
                assert!(columns.size().height > scroll.size().height);
                assert_eq!(body.children().len(), 3);
                assert!((scroll.bounds().y + scroll.size().height - body.size().height).abs() < 1.);
                body
            } else {
                &body.children()[0]
            };
            if tab == 1 {
                let [info, divider, grid] = detail.children() else {
                    panic!("装备详情应左右分栏")
                };
                assert_eq!(info.children().len(), 8);
                assert_eq!(divider.size().width, 1.);
                assert_eq!(grid.children().len(), 4);
                assert!(grid.bounds().x + grid.size().width <= detail.size().width + 0.1);
                for line in &grid.children()[1..] {
                    assert_eq!(line.children().len(), 5);
                    assert!(line.size().height >= 80., "推荐被裁剪：{:?}", line.size());
                    assert!(line.children().iter().all(|cell| cell.size().width >= 66.));
                }
                assert!(body.children()[1].size().height >= 28.);
            }
            assert!(
                detail.size().height >= body.size().height - 48.,
                "tab {tab}: detail {:?}, body {:?}",
                detail.size(),
                body.size()
            );
        }
        let _ = app.update(Message::Dismiss);
        assert!(app.panel.is_none());
        assert_eq!(app.fitting.library.query, "test");
        assert_eq!(app.fitting.library.offset, 224.);
        let _ = app.library_event(Command::Facet(0, "不存在".into()));
        // 同组追加不同条件仍保留原始匹配，取消原值后才应排除。
        assert!(app.fitting.library.accepts(&data, &catalog, 0));
        let slot = app
            .fitting
            .library
            .filters
            .iter()
            .position(|v| v.len() > 1)
            .unwrap();
        let _ = app.library_event(Command::Facet(slot, filters[slot].into()));
        assert!(!app.fitting.library.accepts(&data, &catalog, 0));
        let _ = app.library_event(Command::Clear);
        assert!(app.fitting.library.accepts(&data, &catalog, 0));
        assert!(app.fitting.library.query.is_empty());
        if matches!(tab, 1 | 2) {
            app.page = Page::Library;
            let _ = app.library_event(Command::Select(0));
            let _ = app.library_event(Command::UseCurrent);
            assert_eq!(app.page, Page::Gear);
            assert_eq!(app.panel, None);
            assert_eq!(app.fitting.hero, "c2188");
        }
    }
}

fn with_plan_detail<R>(
    hero_code: &str,
    equipped_exclusive: bool,
    overflow: bool,
    render: impl FnOnce(Element<'_, Message>, u32, u32) -> R,
) -> R {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let file = std::env::temp_dir().join(format!(
        "vault-plan-layout-{}-{}.json",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let slots = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"];
    let mut items: Vec<serde_json::Value> = slots
        .iter()
        .enumerate()
        .map(|(index, slot)| {
            let substats = if overflow && index == 0 {
                json!([{"type": "CriticalHitChancePercent", "value": 120}])
            } else {
                json!([])
            };
            json!({
                "gear":slot, "id":slot, "level":90, "set":"SpeedSet", "enhance":15,
                "main":{"type":"Attack","value":525}, "substats":substats
            })
        })
        .collect();
    if equipped_exclusive {
        items.push(json!({"id":123,"code":"exc100201","equippedById":"u1"}));
    }
    let doc = json!({
        "items": items,
        "heroes": [{
            "code": hero_code,
            "id": "u1",
            "exclusiveEquipment": if equipped_exclusive { 123 } else { 0 },
            "eeNumber": if equipped_exclusive { 16 } else { 0 },
            "imprint": "SSS",
            "imprintMode": "self",
            "artifact": "ef101",
            "artifactLevel": 10,
            "builds": [{"items": slots}]
        }]
    });
    std::fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
    let data = Arc::new(Snapshot::read(&file, &catalog).unwrap());
    std::fs::remove_file(file).unwrap();

    let mut app = ShopBotApp {
        page: Page::Library,
        ..Default::default()
    };
    app.fitting.catalog = Some(catalog);
    app.fitting.library.active = Some(data);
    let _ = app.library_event(Command::Tab(3));
    let _ = app.library_event(Command::Select(0));

    let (panel, width, height) = app.library_detail();
    assert_eq!((width, height), (920, 600));
    platform::install_cjk_font();
    render(panel, width, height)
}

fn plan_detail_layout(
    hero_code: &str,
    equipped_exclusive: bool,
    overflow: bool,
) -> iced::advanced::layout::Node {
    with_plan_detail(
        hero_code,
        equipped_exclusive,
        overflow,
        |mut panel, width, height| {
            let renderer = crate::ui::main_window::tests::test_renderer();
            use iced::advanced::{layout, widget::Tree};
            let size = Size::new(width as f32, height as f32);
            let mut tree = Tree::new(panel.as_widget());
            panel.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, size),
            )
        },
    )
}

#[test]
fn plan_detail_header_layout_and_fits_offscreen() {
    let node = plan_detail_layout("c1001", false, false);
    let body = node.children()[0].children().last().unwrap();
    let detail = &body.children()[0];
    let left = &detail.children()[0];
    let equipment = &detail.children()[2];
    assert!(left.size().height <= detail.size().height + 0.01);
    assert!(equipment.size().height <= detail.size().height + 0.01);

    let header = &left.children()[0];
    assert_eq!(header.children().len(), 2);
    let avatar = &header.children()[0];
    let info = &header.children()[1];
    assert!((avatar.size().width - 74.).abs() < 0.5);
    assert!((avatar.size().height - 74.).abs() < 0.5);
    assert!((header.size().height - 74.).abs() < 0.5);
    assert!(avatar.bounds().x + avatar.size().width <= info.bounds().x + 0.5);
    assert_eq!(info.children().len(), 2);
    let name_row = &info.children()[0];
    let traits_row = info.children().last().unwrap();
    assert!(name_row.bounds().y < traits_row.bounds().y);
    assert!((name_row.bounds().x - traits_row.bounds().x).abs() < 0.5);
    let avatar_center = avatar.bounds().y + avatar.size().height / 2.;
    let info_center = info.bounds().y + info.size().height / 2.;
    assert!((avatar_center - info_center).abs() < 0.5);
    assert!(info.bounds().y > avatar.bounds().y);
    assert!(name_row.size().height > traits_row.size().height);

    let left_divider = &left.children()[1];
    let right_divider = &equipment.children()[1];
    assert!(
        (left_divider.bounds().y - right_divider.bounds().y).abs() < 1.,
        "left divider {:?} should align with right divider {:?}",
        left_divider.bounds(),
        right_divider.bounds()
    );

    let imprint = &left.children()[2];
    assert_eq!(imprint.size().height, 36.);
    assert!((imprint.bounds().x - left.bounds().x).abs() < 0.5);
    assert_eq!(imprint.children().len(), 3);
    let skills = &left.children()[3];
    assert_eq!(skills.children().len(), 3);
    assert!((skills.bounds().y + skills.size().height - imprint.bounds().y - 112.).abs() < 0.5);
    assert_eq!(imprint.size().width, skills.size().width);
    let bonus = &imprint.children()[2];
    assert!(bonus.size().height <= 20.);
    let grade = &imprint.children()[1];
    assert_eq!(bonus.bounds().x - grade.bounds().x - grade.size().width, 6.);
    assert!(bonus.bounds().x + bonus.size().width <= skills.size().width);
    for (index, skill) in skills.children().iter().enumerate() {
        assert_eq!(skill.size(), Size::new(70., 70.));
        assert!((skill.bounds().x - index as f32 * 75.).abs() < 0.5);
    }

    let stats = &left.children()[4];
    assert_eq!(stats.children().len(), 17);
    let rows: Vec<_> = stats.children().iter().step_by(2).collect();
    assert_eq!(rows.len(), 9);
    let gap = |index: usize| {
        rows[index + 1].bounds().y - (rows[index].bounds().y + rows[index].size().height)
    };
    let first_gap = gap(0);
    assert!(first_gap > 8., "stat row gap did not grow: {first_gap}");
    assert!(
        (first_gap - gap(7)).abs() < 0.5,
        "stat rows should be evenly spaced"
    );
    let first = &rows[0].children()[0];
    assert_eq!(first.children().len(), 4);
    let label = &first.children()[1];
    let value = &first.children()[3];
    let key_gap = value.bounds().x - (label.bounds().x + label.size().width);
    assert!(key_gap > 50., "stat key/value gap too small: {key_gap}");
    let value_end = value.bounds().x + value.size().width;
    let skill_end = skills.bounds().x + skills.size().width;
    assert!((value_end - skill_end).abs() < 0.5);
    assert!((value_end - 220.).abs() < 0.5);

    let bottom = equipment.bounds().y + equipment.size().height;
    assert!((left.bounds().y + left.size().height - bottom).abs() < 0.5);
    assert!((stats.bounds().y + stats.size().height - bottom).abs() < 0.5);
    let last = rows[8];
    assert!((last.bounds().y + last.size().height - stats.size().height).abs() < 0.5);

    let accessories = &equipment.children()[0];
    assert_eq!(accessories.children().len(), 1);
    assert!(accessories.children()[0].size().width > equipment.size().width * 0.9);

    for child in left.children() {
        assert!(
            child.bounds().y + child.size().height <= left.bounds().y + left.size().height + 0.5,
            "left overflow: {:?} in {:?}",
            child.bounds(),
            left.bounds()
        );
    }
    for child in equipment.children() {
        assert!(
            child.bounds().y + child.size().height
                <= equipment.bounds().y + equipment.size().height + 0.5,
            "equipment overflow: {:?} in {:?}",
            child.bounds(),
            equipment.bounds()
        );
    }
}

#[test]
fn plan_detail_shows_hexagon_exclusive_placeholder_only_when_available() {
    let node = plan_detail_layout("c1002", false, false);
    let body = node.children()[0].children().last().unwrap();
    let detail = &body.children()[0];
    let equipment = &detail.children()[2];
    let accessories = &equipment.children()[0];
    assert_eq!(accessories.children().len(), 2);
    let artifact = &accessories.children()[0];
    let exclusive = &accessories.children()[1];
    assert!((artifact.size().width - exclusive.size().width).abs() < 1.0);
    assert!((artifact.bounds().y - exclusive.bounds().y).abs() < 0.5);
    let picture = &exclusive.children()[0].children()[0];
    assert!((picture.size().width - 56.).abs() < 0.5);
    assert!((picture.size().height - 65.).abs() < 0.5);
}

#[test]
fn plan_detail_equipped_exclusive_aligns_rows_and_reduces_key_gaps() {
    let node = plan_detail_layout("c1002", true, false);
    let body = node.children()[0].children().last().unwrap();
    let detail = &body.children()[0];
    let equipment = &detail.children()[2];
    let accessories = &equipment.children()[0];
    assert_eq!(accessories.children().len(), 2);
    let artifact_info = &accessories.children()[0].children()[0].children()[1];
    let exclusive_info = &accessories.children()[1].children()[0].children()[1];
    let label_y = |info: &iced::advanced::layout::Node| info.children()[0].bounds().y;
    let name_y = |info: &iced::advanced::layout::Node| info.children()[1].bounds().y;
    assert!((label_y(artifact_info) - label_y(exclusive_info)).abs() < 0.5);
    assert!((name_y(artifact_info) - name_y(exclusive_info)).abs() < 0.5);
    let artifact_stats = &artifact_info.children()[2];
    let exclusive_stats = &exclusive_info.children()[2];
    assert_eq!(artifact_stats.children().len(), 2);
    assert_eq!(exclusive_stats.children().len(), 1);
    let artifact_stat = &artifact_stats.children()[0];
    let exclusive_stat = &exclusive_stats.children()[0];
    assert!((artifact_stat.bounds().y - exclusive_stat.bounds().y).abs() < 0.5);
    for stat in [artifact_stat, exclusive_stat] {
        let label = &stat.children()[1];
        let value = &stat.children()[2];
        let key_gap = value.bounds().x - (label.bounds().x + label.size().width);
        assert!(
            key_gap <= 8.,
            "accessory key/value gap too large: {key_gap}"
        );
    }
}

#[test]
fn plan_detail_shows_overflow_after_stat_value_with_hover_hint() {
    let node = plan_detail_layout("c1002", true, true);
    let body = node.children()[0].children().last().unwrap();
    let detail = &body.children()[0];
    let left = &detail.children()[0];
    let stats = &left.children()[4];
    let rows: Vec<_> = stats.children().iter().step_by(2).collect();
    let crit = rows[4];
    assert_eq!(
        crit.children().len(),
        2,
        "overflow label should follow the overflowed stat value"
    );
    let excess = &crit.children()[1];
    for line in rows {
        let number = &line.children()[0].children()[3];
        let right_edge = number.bounds().x + number.size().width;
        assert!((right_edge - 220.).abs() < 0.5);
        assert!(excess.bounds().x > right_edge);
    }
    assert!(excess.size().width > 30.);
    assert!(excess.bounds().x + excess.size().width <= stats.size().width);
    assert_eq!(panel_hint(4, 100., 35.), "暴击率合计 135% · 溢出 35%");
    assert_eq!(overflow_text(35., true), "(+35%)");
}

#[test]
fn plan_stat_list_wraps_capped_stats_in_hover_tooltip() {
    let mut stats = gear::Stats::default();
    stats[4] = 100.;
    let overflow = gear::Overflow {
        crit_rate: 35.,
        ..Default::default()
    };
    let mut list = detail::plan_stat_list(stats, overflow);
    platform::install_cjk_font();
    let renderer = crate::ui::main_window::tests::test_renderer();
    use iced::advanced::{layout, widget::Tree};
    let mut tree = Tree::new(list.as_widget());
    let _ = list.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(310., 300.)),
    );
    assert_eq!(tree.children.len(), 17);
    let crit_tree = &tree.children[8].children[0];
    assert_eq!(
        crit_tree.children.len(),
        2,
        "overflowed stat should be wrapped in a tooltip"
    );
    assert_eq!(crit_tree.children[0].children.len(), 2);
    assert_eq!(crit_tree.children[0].children[0].children.len(), 4);
    let crit_dmg_tree = &tree.children[10];
    assert_eq!(
        crit_dmg_tree.children.len(),
        1,
        "non-overflowed capped stat should stay a plain row"
    );
    let attack_tree = &tree.children[0];
    assert_eq!(
        attack_tree.children.len(),
        1,
        "uncapped stat should stay a plain row"
    );
}

#[test]
fn machine_badge_preserves_the_portrait_bounds() {
    use iced::advanced::{layout, widget::Tree};
    let renderer = crate::ui::main_window::tests::test_renderer();
    for size in [74, 78] {
        for number in [None, Some(1), Some(12)] {
            for role in [
                None,
                Some(("主配装", epic::GOLD, iced::Color::WHITE, epic::GOLD)),
                Some(("副本", epic::SURFACE_HI, iced::Color::WHITE, epic::BLUE)),
            ] {
                let mut item = plan_portrait(
                    Space::new().width(size).height(size).into(),
                    number,
                    role,
                    false,
                );
                let mut tree = Tree::new(item.as_widget());
                let node = item.as_widget_mut().layout(
                    &mut tree,
                    &renderer,
                    &layout::Limits::new(Size::ZERO, Size::new(320., 180.)),
                );
                assert_eq!(node.size(), Size::new(size as f32, size as f32));
                if number.is_some() {
                    let badge = node.children()[1].children()[0].bounds();
                    assert!(badge.x > 0. && badge.y > 0.);
                    assert_eq!(badge.x + badge.width, size as f32);
                }
                if role.is_some() {
                    let badge = node.children()[2].children()[0].bounds();
                    assert!(badge.x >= 0. && badge.y >= 0.);
                    assert!(badge.x + badge.width <= size as f32);
                    assert!(badge.y + badge.height < size as f32);
                }
            }
        }
    }
}

#[test]
fn hero_detail_instance_switch_resolves_exclusive_and_propagates_to_fitting() {
    use iced::advanced::{layout, widget::Tree};
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let file =
        std::env::temp_dir().join(format!("vault-instance-detail-{}.json", std::process::id()));
    let doc = json!({
        "items": [],
        "heroes": [
            {"code":"c1002","id":"a","exclusiveEquipment":"exc100201","exclusiveValue":12},
            {"code":"c1002","id":"b","exclusiveEquipment":"exc100201"}
        ],
        "exclusives": [
            {"code":"exc100201","equippedById":"b","attributes":[["acc",0.1],["ek_c100201",3]]},
            {"code":"exc100201","equippedById":"a","attributes":[["acc",0.12],["ek_c100201",2]]}
        ]
    });
    std::fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
    let data = Arc::new(Snapshot::read(&file, &catalog).unwrap());
    std::fs::remove_file(file).unwrap();
    let inventory = data.inventory.as_deref().unwrap();
    let base = &catalog.heroes["c1002"];

    // 未绑号机时复现原问题：两条佩戴记录让 Worn::for_hero 选不出专属装备。
    assert!(gear::skills::exclusive(base, Some(inventory)).is_none());
    let (first, first_id) = super::detail::detail_hero(base, Some(inventory), None);
    assert_eq!(first_id.as_deref(), Some("a"));
    assert_eq!(
        gear::skills::exclusive(&first, Some(inventory)).unwrap().1,
        2
    );
    let (second, second_id) = super::detail::detail_hero(base, Some(inventory), Some("b"));
    assert_eq!(second_id.as_deref(), Some("b"));
    assert_eq!(
        gear::skills::exclusive(&second, Some(inventory)).unwrap().1,
        3
    );
    let (_, fallback) = super::detail::detail_hero(base, Some(inventory), Some("missing"));
    assert_eq!(fallback.as_deref(), Some("a"));

    let mut app = ShopBotApp {
        page: Page::Library,
        ..Default::default()
    };
    app.fitting.catalog = Some(catalog);
    app.fitting.library.active = Some(data.clone());
    let index = data.heroes.iter().position(|code| code == "c1002").unwrap();
    let _ = app.library_event(Command::Tab(0));
    let _ = app.library_event(Command::Select(index));
    let _ = app.library_event(Command::Instance("c1002".into(), "missing".into()));
    assert!(app.fitting.library.hero_instance.is_none());
    let _ = app.library_event(Command::Instance("c1002".into(), "b".into()));
    assert_eq!(app.fitting.library.hero_instance.as_deref(), Some("b"));

    {
        let (mut panel, width, height) = app.library_detail();
        assert!(width <= 936 && height <= 616, "{width} × {height}");
        platform::install_cjk_font();
        let renderer = crate::ui::main_window::tests::test_renderer();
        let size = Size::new(width as f32, height as f32);
        let mut tree = Tree::new(panel.as_widget());
        let node = panel.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        assert!(node.size().height <= height as f32 + 0.01);
        assert!(node.size().width <= width as f32 + 0.01);
    }

    // 切到别的页签会清掉号机选择。
    let _ = app.library_event(Command::Tab(1));
    assert!(app.fitting.library.hero_instance.is_none());
    let _ = app.library_event(Command::Tab(0));
    let _ = app.library_event(Command::Select(index));
    let _ = app.library_event(Command::Instance("c1002".into(), "b".into()));
    let _ = app.library_event(Command::EquipAt(index));
    assert_eq!(app.page, Page::Gear);
    assert_eq!(app.fitting.hero, "c1002");
    assert_eq!(
        app.fitting
            .current()
            .and_then(|hero| hero.instance.as_deref()),
        Some("b")
    );
}

#[test]
fn external_refresh_loads_current_file_with_breakthrough() {
    let root = std::env::temp_dir().join(format!("e7-external-follow-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let file = root.join("latest.json");
    let vault = root.join("vault");
    let catalog = Arc::new(Catalog::embedded().unwrap());
    gear::save_json(
        &file,
        &json!({
            "heroes": [{"code": "c1001"}],
            "items": [],
            "artifacts": [
                {"id": "a1", "code": "ef101", "level": 30, "limitBreak": 5},
                {"id": "a2", "code": "ef101", "level": 15, "limitBreak": 0},
                {"id": "a3", "code": "ef101", "level": 0}
            ]
        }),
    )
    .unwrap();
    let Some(Loaded::Active {
        data: Some(data),
        switch,
        ..
    }) = load(
        &vault,
        Command::Refresh,
        Some(catalog.clone()),
        None,
        None,
        Some(file),
    )
    .unwrap()
    else {
        panic!("缺少外部快照")
    };
    assert!(!switch);
    assert_eq!(
        data.artifacts
            .iter()
            .map(|a| a.limit_break)
            .collect::<Vec<_>>(),
        [Some(5), Some(0), None]
    );
    assert!(!vault.exists());
    let missing = root.join("missing.json");
    assert!(
        load(
            &vault,
            Command::Refresh,
            Some(catalog),
            None,
            None,
            Some(missing)
        )
        .is_err()
    );
}

fn motion_fixture(count: usize) -> (ShopBotApp, PathBuf, String) {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "e7-vault-motion-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let dir = root.join("vault");
    let export = root.join("export.json");
    std::fs::create_dir_all(&root).unwrap();
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let slots = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"];
    let items: Vec<_> = ["a", "b", "c"]
        .into_iter()
        .flat_map(|tag| {
            slots.iter().map(move |slot| {
                json!({
                    "id": format!("{tag}-{slot}"), "gear": slot, "level": 90, "enhance": 15,
                    "set": "SpeedSet", "main": {"type": "Attack", "value": 525}, "substats": []
                })
            })
        })
        .collect();
    let doc = json!({"items": items, "heroes": [{"code": "c1001"}, {"code": "c1002"}]});
    std::fs::write(&export, serde_json::to_vec(&doc).unwrap()).unwrap();
    let active = Snapshot::read(&export, &catalog).unwrap();
    active.store(&dir).unwrap();
    let mut active = Snapshot::open(&dir, active.entry, &catalog).unwrap();
    let key = active.entry.key.clone();
    let sets = {
        let inventory = Arc::make_mut(active.inventory.as_mut().unwrap());
        inventory.set_local_path(root.join(format!("{key}.json")));
        for (index, piece) in inventory.items.iter_mut().enumerate() {
            piece.owner = match index / 6 {
                0 => "@import:0",
                1 => "@import:1",
                _ => "",
            }
            .into();
        }
        (0..3)
            .map(|set| inventory.items[set * 6..set * 6 + 6].to_vec())
            .collect::<Vec<_>>()
    };
    let build = |set: usize| gear::Build {
        accessories: Default::default(),
        imprint: None,
        stats: [0.; 9],
        overflow: Default::default(),
        score: 0.,
        score_detail: Default::default(),
        sets: Vec::new(),
        pieces: sets[set].clone(),
        approximate: false,
    };
    let inventory = active.inventory.clone().unwrap();
    let primary = inventory
        .library_plan(&catalog.heroes["c1001"], &build(0), Goal::default())
        .unwrap();
    let saved = vault::save_primary(&dir, &key, Vec::new(), primary).unwrap();
    active.activate(&dir, &catalog, saved);
    for set in 1..count {
        let copy = inventory
            .library_plan(&catalog.heroes["c1001"], &build(set), Goal::default())
            .unwrap();
        let saved = vault::saved(&dir, &key).unwrap().0;
        let saved = vault::save_copy(&dir, &key, saved, copy).unwrap();
        active.activate(&dir, &catalog, saved);
    }
    let mut app = ShopBotApp {
        page: Page::Library,
        ..ShopBotApp::default()
    };
    app.fitting.catalog = Some(catalog);
    app.fitting.inventory = Some(inventory);
    app.fitting.source = Some(Source::library());
    app.fitting.hero = "c1001".into();
    app.fitting.plans = Arc::new(vec![build(1)]);
    app.fitting.library.active = Some(Arc::new(active));
    app.fitting.library.entries = vault::entries(&dir).unwrap();
    app.fitting.library.initialized = true;
    app.fitting.library.tab = 3;
    (app, dir, key)
}

#[test]
fn save_stays_on_current_page_and_preserves_library_view() {
    let (mut app, dir, key) = motion_fixture(1);
    app.page = Page::Gear;
    app.fitting.library.tab = 1;
    app.fitting.library.query = "速度".into();
    app.fitting.library.filters[0].insert("武器".into());
    app.fitting.library.offset = 96.;
    let _ = app.saved_plan_action(Command::SaveCopy, dir.clone());
    assert_eq!(vault::saved(&dir, &key).unwrap().0.len(), 2);
    assert_eq!(app.page, Page::Gear);
    assert_eq!(app.fitting.library.tab, 1);
    assert_eq!(app.fitting.library.query, "速度");
    assert!(app.fitting.library.filters[0].contains("武器"));
    assert_eq!(app.fitting.library.offset, 96.);
    let notice = app.fitting.latest_notice().unwrap();
    assert_eq!(notice.kind, Notice::Success);
    assert!(notice.message.contains("备选方案"));
}

#[test]
fn switch_primary_keeps_modal_and_filters_and_updates_badge_state() {
    let (mut app, dir, key) = motion_fixture(3);
    app.panel = Some(Panel::Vault);
    app.fitting.library.selected = Some(1);
    app.fitting.library.query = "c1001".into();
    app.fitting.library.filters[0].insert("战士".into());
    app.fitting.library.offset = 48.;
    let _ = app.saved_plan_action(Command::SwitchPrimary(1), dir.clone());
    assert_eq!(app.panel, Some(Panel::Vault));
    assert_eq!(app.fitting.library.query, "c1001");
    assert!(app.fitting.library.filters[0].contains("战士"));
    assert_eq!(app.fitting.library.offset, 48.);
    let selected = app.fitting.library.selected.unwrap();
    let active = app.fitting.library.active.as_ref().unwrap();
    assert_eq!(active.plans[selected].role, PlanRole::Primary);
    assert_eq!(active.plans[selected].pieces[0], "b-Weapon");
    assert!(
        active
            .plans
            .iter()
            .any(|plan| { plan.pieces[0] == "a-Weapon" && plan.role == PlanRole::Copy })
    );
    assert_eq!(
        vault::saved(&dir, &key).unwrap().0[selected].pieces[0],
        "b-Weapon"
    );
}

#[test]
fn delete_plan_closes_modal_and_starts_card_reflow_motion() {
    let (mut app, dir, key) = motion_fixture(3);
    app.panel = Some(Panel::Vault);
    app.fitting.library.selected = Some(1);
    app.fitting.library.offset = 32.;
    let _ = app.saved_plan_action(Command::DeletePlan(1), dir.clone());
    assert_eq!(vault::saved(&dir, &key).unwrap().0.len(), 2);
    assert!(app.panel.is_none());
    assert!(app.fitting.library.selected.is_none());
    assert_eq!(app.fitting.library.offset, 32.);
    assert_eq!(app.fitting.library.motion.len(), 1);
    let motion = &app.fitting.library.motion[0];
    assert_eq!(motion.deleted_pos, 1);
    assert_eq!(motion.from.len(), 2);
    assert!(
        motion
            .from
            .values()
            .any(|&(old_pos, new_pos)| old_pos == 2 && new_pos == 1)
    );
    assert!(
        motion
            .from
            .values()
            .any(|&(old_pos, new_pos)| old_pos == 0 && new_pos == 0)
    );
    assert!(motion.ghost.is_some());
    assert!(motion.card_delay(2) < motion.card_delay(4));
    assert!((motion.card_delay(20) - (REFLOW_DELAY + REFLOW_MAX_STAGGER)).abs() < f32::EPSILON);
    assert!(app.fitting.library.motion_deadline().is_some());
    assert_eq!(app.fitting.library.motion_keys.get().unwrap().len(), 2);
    // 连删第二张时叠加两段独立位移，不重复计算。
    let _ = app.saved_plan_action(Command::DeletePlan(0), dir);
    assert_eq!(app.fitting.library.motion.len(), 2);
    let second = &app.fitting.library.motion[1];
    assert_eq!(second.from.len(), 1);
    assert!(
        second
            .from
            .values()
            .all(|&(old_pos, new_pos)| old_pos == 1 && new_pos == 0)
    );
    let later = Instant::now() + Duration::from_secs(1);
    app.fitting.library.prune_motion(later);
    assert!(app.fitting.library.motion_deadline().is_none());
    assert!(app.fitting.library.motion_keys.get().is_none());
}

#[test]
fn hero_catalog_and_plans_sort_by_stars_desc_and_group_families() {
    let catalog = Catalog::embedded().unwrap();
    let mut data = Snapshot::catalog_only(&catalog);
    let mut app = ShopBotApp::default();
    app.fitting.library.tab = 0;
    let ids: Vec<&str> = app
        .fitting
        .library
        .matching_indices(&data, &catalog, data.atlas.len())
        .iter()
        .map(|&i| data.atlas[i].as_str())
        .collect();
    let pos = |id: &str| ids.iter().position(|&k| k == id).unwrap();
    // 同源家族紧邻并列：维德瑞、科尔布思、海兹、拉斯、玫勒赛德丝、赛娜、艾庭。
    assert_eq!(pos("c1007") + 1, pos("c2007"));
    assert_eq!(pos("c2012") + 1, pos("c1012"));
    assert_eq!(pos("c3041") + 1, pos("c4041"));
    assert_eq!(pos("c2001") + 1, pos("c1001"));
    assert_eq!(pos("c1001") + 1, pos("c5001"));
    assert_eq!(pos("c5004") + 1, pos("c6005"));
    assert_eq!(pos("c6005") + 1, pos("c0002"));
    assert_eq!(pos("c0002") + 1, pos("c1005"));
    assert_eq!(pos("c1005") + 1, pos("c2005"));
    assert_eq!(pos("c1106") + 1, pos("c1162"));
    assert_eq!(pos("c1162") + 1, pos("c2106"));
    assert_eq!(pos("c2165") + 1, pos("c3143"));
    // 高星级排在低星级前面。
    assert!(pos("c1007") < pos("c3041"));
    assert!(pos("c2012") < pos("c3041"));

    // 未拥有的英雄按星级排在最后。
    data.heroes = vec!["c3041".into(), "c1007".into()];
    data.refresh_atlas(&catalog);
    let mut mixed_app = ShopBotApp::default();
    mixed_app.fitting.library.tab = 0;
    let mixed_ids: Vec<&str> = mixed_app
        .fitting
        .library
        .matching_indices(&data, &catalog, data.atlas.len())
        .iter()
        .map(|&i| data.atlas[i].as_str())
        .collect();
    assert_eq!(&mixed_ids[..2], ["c1007", "c3041"]);
    let unowned_pos = |id: &str| mixed_ids[2..].iter().position(|&k| k == id).unwrap();
    assert!(unowned_pos("c2007") < unowned_pos("c4041"));

    // 配装库同理按星级降序、同源家族并列。
    data.plans = ["c3041", "c2007", "c4041", "c1007"]
        .into_iter()
        .map(|id| Plan {
            hero: id.into(),
            instance: None,
            pieces: Default::default(),
            stats: None,
            overflow: Default::default(),
            goal: None,
            role: PlanRole::Primary,
            borrow_locked: false,
        })
        .collect();
    let mut plan_app = ShopBotApp::default();
    plan_app.fitting.library.tab = 3;
    let plan_heroes: Vec<&str> = plan_app
        .fitting
        .library
        .matching_indices(&data, &catalog, data.plans.len())
        .iter()
        .map(|&i| data.plans[i].hero.as_str())
        .collect();
    assert_eq!(plan_heroes, ["c1007", "c2007", "c3041", "c4041"]);
}

#[test]
fn plan_set_filter_matches_pairs_and_triples_monotonically() {
    let catalog = Catalog::embedded().unwrap();
    let set_json = |name: &str| SETS.iter().find(|s| s.1 == name).unwrap().0;
    let slots = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"];
    let builds: &[(&str, &[&str])] = &[
        ("spd_imm", &["速度", "速度", "速度", "速度", "免疫", "免疫"]),
        ("spd_cri", &["速度", "速度", "速度", "速度", "暴击", "暴击"]),
        ("spd_pen", &["速度", "速度", "速度", "速度", "穿透", "穿透"]),
        ("cnt_imm", &["反击", "反击", "反击", "反击", "免疫", "免疫"]),
        (
            "imm_cri_hit",
            &["免疫", "免疫", "暴击", "暴击", "命中", "命中"],
        ),
        (
            "imm_cri_pen",
            &["免疫", "免疫", "暴击", "暴击", "穿透", "穿透"],
        ),
        (
            "imm_cri_brk",
            &["免疫", "免疫", "暴击", "暴击", "速度", "命中"],
        ),
        ("cri_x3", &["暴击", "暴击", "暴击", "暴击", "暴击", "暴击"]),
        ("spd_brk", &["速度", "速度", "速度", "速度", "免疫", "暴击"]),
    ];
    let mut raw_items = Vec::new();
    let mut indices = std::collections::HashMap::new();
    let mut plans = Vec::new();
    for (tag, set_names) in builds {
        let mut pieces: [String; 6] = Default::default();
        for (slot, set_name) in set_names.iter().enumerate() {
            let id = format!("{tag}-{}", slots[slot]);
            indices.insert(id.clone(), raw_items.len());
            raw_items.push(serde_json::json!({
                "id": id,
                "gear": slots[slot],
                "set": set_json(set_name),
                "level": 85,
                "enhance": 15,
                "main": {"type": if slot < 3 { "Attack" } else { "HealthPercent" }, "value": 100},
                "substats": [{"type": "DefensePercent", "value": 10}]
            }));
            pieces[slot] = id;
        }
        plans.push(Plan {
            hero: "c1007".into(),
            instance: None,
            pieces,
            stats: None,
            overflow: Default::default(),
            goal: None,
            role: PlanRole::Primary,
            borrow_locked: false,
        });
    }
    let path = std::env::temp_dir().join(format!("plan-set-filter-{}.json", std::process::id()));
    std::fs::write(
        &path,
        serde_json::json!({"heroes": [], "items": raw_items}).to_string(),
    )
    .unwrap();
    let inventory = Arc::new(Inventory::load(&path).unwrap());
    let _ = std::fs::remove_file(&path);
    let mut data = Snapshot::catalog_only(&catalog);
    data.inventory = Some(inventory);
    data.indices = indices;
    data.plans = plans;
    let run = |selected: &[&str]| -> Vec<&'static str> {
        let mut state = State {
            tab: 3,
            ..Default::default()
        };
        for name in selected {
            state.filters[4].insert((*name).into());
        }
        let mut names: Vec<_> = state
            .matching_indices(&data, &catalog, data.plans.len())
            .iter()
            .map(|&i| builds[i].0)
            .collect();
        names.sort_unstable();
        names
    };

    assert_eq!(run(&[]).len(), builds.len());
    assert_eq!(run(&["速度"]), ["spd_brk", "spd_cri", "spd_imm", "spd_pen"]);
    assert_eq!(run(&["速度", "免疫"]), ["spd_imm"]);
    assert_eq!(
        run(&["免疫", "暴击"]),
        ["imm_cri_brk", "imm_cri_hit", "imm_cri_pen"]
    );
    assert_eq!(
        run(&["速度", "免疫", "暴击"]),
        [
            "imm_cri_brk",
            "imm_cri_hit",
            "imm_cri_pen",
            "spd_cri",
            "spd_imm"
        ]
    );
    assert_eq!(
        run(&["免疫", "暴击", "命中"]),
        ["imm_cri_brk", "imm_cri_hit", "imm_cri_pen"]
    );
    assert_eq!(
        run(&["速度", "反击", "免疫", "暴击"]),
        [
            "cnt_imm",
            "imm_cri_brk",
            "imm_cri_hit",
            "imm_cri_pen",
            "spd_cri",
            "spd_imm"
        ]
    );
    assert_eq!(run(&["速度", "反击"]), Vec::<&str>::new());
}

#[test]
fn undo_after_install_restores_both_owners_and_saved_plan() {
    let (mut app, dir, key) = motion_fixture(1);
    let root = dir.parent().unwrap().to_path_buf();
    let _ = app.saved_plan_action(Command::Install, dir.clone());
    assert_eq!(vault::saved(&dir, &key).unwrap().0[0].pieces[0], "b-Weapon");
    assert!(
        app.fitting.inventory.as_ref().unwrap().items[6..12]
            .iter()
            .all(|piece| piece.owner == "@import:0")
    );
    let _ = app.undo_last_build(dir.clone());
    let plans = vault::saved(&dir, &key).unwrap().0;
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].pieces[0], "a-Weapon");
    assert_eq!(
        app.fitting.library.active.as_ref().unwrap().plans[0].pieces[0],
        "a-Weapon"
    );
    assert!(
        app.fitting.inventory.as_ref().unwrap().items[..6]
            .iter()
            .all(|piece| piece.owner == "@import:0")
    );
    assert!(
        app.fitting.inventory.as_ref().unwrap().items[6..12]
            .iter()
            .all(|piece| piece.owner == "@import:1")
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn undo_after_save_copy_keeps_new_copy_and_only_reverts_owners() {
    let (mut app, dir, key) = motion_fixture(1);
    let root = dir.parent().unwrap().to_path_buf();
    let candidate = app.fitting.plans.clone();
    let _ = app.saved_plan_action(Command::Install, dir.clone());
    app.fitting.plans = candidate;
    app.fitting.applied = Some(app.fitting.goal());
    let _ = app.saved_plan_action(Command::SaveCopy, dir.clone());
    assert_eq!(vault::saved(&dir, &key).unwrap().0.len(), 2);
    let _ = app.undo_last_build(dir.clone());
    let plans = vault::saved(&dir, &key).unwrap().0;
    assert_eq!(plans.len(), 2);
    assert_eq!(plans[0].pieces[0], "b-Weapon");
    assert_eq!(plans[1].role, PlanRole::Copy);
    assert!(
        app.fitting.inventory.as_ref().unwrap().items[..6]
            .iter()
            .all(|piece| piece.owner == "@import:0")
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn reapply_primary_restores_multi_copy_hero_ownership() {
    let root = std::env::temp_dir().join(format!(
        "e7-reapply-multi-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let dir = root.join("vault");
    let export = root.join("export.json");
    std::fs::create_dir_all(&root).unwrap();
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let slots = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"];
    let mut items: Vec<_> = ["old", "new"]
        .into_iter()
        .flat_map(|tag| {
            slots.iter().map(move |slot| {
                json!({
                    "id":format!("{tag}-{slot}"), "gear":slot, "level":90, "enhance":15,
                    "set":"SpeedSet", "main":{"type":"Attack","value":525}, "substats":[]
                })
            })
        })
        .collect();
    for piece in &mut items[..6] {
        piece["equippedById"] = json!("unit-1");
    }
    let doc = json!({
        "items": items,
        "heroes": [
            {"code":"c1123","id":"unit-1"},
            {"code":"c1123","id":"unit-2"}
        ]
    });
    std::fs::write(&export, serde_json::to_vec(&doc).unwrap()).unwrap();
    let snapshot = Snapshot::read(&export, &catalog).unwrap();
    snapshot.store(&dir).unwrap();
    let mut active = Snapshot::open(&dir, snapshot.entry, &catalog).unwrap();
    let key = active.entry.key.clone();
    let inventory = Arc::make_mut(active.inventory.as_mut().unwrap());
    inventory.set_local_path(root.join(format!("{key}.json")));
    let mut hero = catalog.heroes["c1123"].clone();
    hero.instance = Some("unit-1".into());
    let new_pieces = inventory.items[6..12].to_vec();
    let build = gear::Build {
        accessories: Default::default(),
        imprint: None,
        stats: [0.; 9],
        overflow: Default::default(),
        score: 0.,
        score_detail: Default::default(),
        sets: Vec::new(),
        pieces: new_pieces,
        approximate: false,
    };
    let plan = inventory
        .library_plan(&hero, &build, Goal::default())
        .unwrap();
    let saved = vault::save_primary(&dir, &key, active.plans.clone(), plan).unwrap();
    active.activate(&dir, &catalog, saved);
    let inventory = active.inventory.clone().unwrap();
    assert!(!active.plans[0].is_worn(&inventory, &catalog, &active.indices));
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(catalog.clone());
    app.fitting.inventory = Some(inventory);
    app.fitting.source = Some(Source::library());
    app.fitting.hero = "c1123".into();
    app.fitting.library.active = Some(Arc::new(active));
    app.fitting.library.entries = vault::entries(&dir).unwrap();
    app.fitting.library.initialized = true;
    app.fitting.library.tab = 3;
    let _ = app.saved_plan_action(Command::ReapplyPrimary(0), dir.clone());
    let updated = app.fitting.inventory.as_ref().unwrap();
    assert!(
        updated.items[..6]
            .iter()
            .all(|piece| piece.owner.is_empty())
    );
    assert!(
        updated.items[6..12]
            .iter()
            .all(|piece| piece.owner == "unit-1")
    );
    let active = app.fitting.library.active.as_ref().unwrap();
    assert!(active.plans[0].is_worn(updated, &catalog, &active.indices));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn delete_primary_succeeds_even_when_promoted_copy_has_missing_gear() {
    let (mut app, dir, key) = motion_fixture(2);
    let root = dir.parent().unwrap().to_path_buf();
    let mut plans = vault::saved(&dir, &key).unwrap().0;
    plans[1].pieces[0] = "missing-weapon".into();
    vault::write_saved(&dir, &key, &plans).unwrap();
    if let (Some(active), Some(catalog)) = (
        app.fitting.library.active.as_mut(),
        app.fitting.catalog.as_deref(),
    ) {
        Arc::make_mut(active).activate(&dir, catalog, plans);
    }
    let _ = app.saved_plan_action(Command::DeletePlan(0), dir.clone());
    let saved = vault::saved(&dir, &key).unwrap().0;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].role, PlanRole::Primary);
    assert_eq!(saved[0].pieces[0], "missing-weapon");
    let notice = app.fitting.latest_notice().unwrap();
    assert_eq!(notice.kind, Notice::Warning);
    assert!(notice.message.contains("自动穿戴失败"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn install_notice_reports_displaced_primary_hero() {
    let (mut app, dir, key) = motion_fixture(1);
    let root = dir.parent().unwrap().to_path_buf();
    let catalog = app.fitting.catalog.clone().unwrap();
    let active = app.fitting.library.active.as_mut().unwrap();
    let b_pieces: [String; 6] = active.inventory.as_ref().unwrap().items[6..12]
        .iter()
        .map(|p| p.id.clone())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    let mut plans = active.plans.clone();
    plans.push(Plan {
        hero: "c1002".into(),
        instance: Some("@import:1".into()),
        pieces: b_pieces,
        stats: None,
        overflow: Default::default(),
        goal: Some(Goal::default()),
        role: PlanRole::Primary,
        borrow_locked: false,
    });
    vault::write_saved(&dir, &key, &plans).unwrap();
    Arc::make_mut(active).activate(&dir, &catalog, plans);
    let _ = app.saved_plan_action(Command::Install, dir);
    let notice = app.fitting.latest_notice().unwrap();
    assert_eq!(notice.kind, Notice::Success);
    assert!(notice.message.contains("已卸下"));
    assert!(notice.message.contains(&catalog.heroes["c1002"].name));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn equip_at_warns_when_saved_instance_is_missing() {
    let root = std::env::temp_dir().join(format!(
        "e7-missing-inst-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let dir = root.join("vault");
    let export = root.join("export.json");
    std::fs::create_dir_all(&root).unwrap();
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let slots = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"];
    let items: Vec<_> = slots
        .iter()
        .map(|slot| {
            json!({
                "id":slot, "gear":slot, "level":90, "enhance":15,
                "set":"SpeedSet", "main":{"type":"Attack","value":525}, "substats":[]
            })
        })
        .collect();
    let doc = json!({
        "items": items,
        "heroes": [
            {"code":"c1123","id":"unit-1"},
            {"code":"c1123","id":"unit-2"}
        ]
    });
    std::fs::write(&export, serde_json::to_vec(&doc).unwrap()).unwrap();
    let snapshot = Snapshot::read(&export, &catalog).unwrap();
    snapshot.store(&dir).unwrap();
    let mut active = Snapshot::open(&dir, snapshot.entry, &catalog).unwrap();
    let key = active.entry.key.clone();
    let inventory = Arc::make_mut(active.inventory.as_mut().unwrap());
    inventory.set_local_path(root.join(format!("{key}.json")));
    let plan = Plan {
        hero: "c1123".into(),
        instance: Some("deleted-unit".into()),
        pieces: slots.map(str::to_owned),
        stats: None,
        overflow: Default::default(),
        goal: Some(Goal::default()),
        role: PlanRole::Primary,
        borrow_locked: false,
    };
    let saved = vault::save_primary(&dir, &key, Vec::new(), plan).unwrap();
    active.activate(&dir, &catalog, saved);
    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(catalog);
    app.fitting.inventory = active.inventory.clone();
    app.fitting.source = Some(Source::library());
    app.fitting.library.active = Some(Arc::new(active));
    app.fitting.library.tab = 3;
    let _ = app.library_event(Command::EquipAt(0));
    let notice = app.fitting.latest_notice().unwrap();
    assert_eq!(notice.kind, Notice::Warning);
    assert!(notice.message.contains("原英雄实例已不存在"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn unequip_artifact_keeps_exclusive_value() {
    let mut app = ShopBotApp::default();
    app.fitting.accessories = Accessories {
        artifact: Some("efh15".into()),
        level: Some(15),
        exclusive_value: Some(14),
        ..Default::default()
    };
    let _ = app.gear_event(Event::UnequipArtifact);
    assert_eq!(app.fitting.accessories.artifact.as_deref(), Some(""));
    assert_eq!(app.fitting.accessories.level, None);
    assert_eq!(app.fitting.accessories.exclusive_value, Some(14));
    assert!(!app.fitting.accessories.imported);
}

#[test]
fn install_rejects_stale_plans_and_rolls_back_loadout() {
    let (mut app, dir, key) = motion_fixture(1);
    let root = dir.parent().unwrap().to_path_buf();
    let mut external_plans = vault::saved(&dir, &key).unwrap().0;
    external_plans.push(Plan {
        hero: "c1002".into(),
        instance: Some("@import:1".into()),
        pieces: std::array::from_fn(|i| format!("ext-{i}")),
        stats: None,
        overflow: Default::default(),
        goal: None,
        role: PlanRole::Copy,
        borrow_locked: false,
    });
    vault::write_saved(&dir, &key, &external_plans).unwrap();
    let _ = app.saved_plan_action(Command::Install, dir.clone());
    let notice = app.fitting.latest_notice().unwrap();
    assert_eq!(notice.kind, Notice::Failure);
    assert!(notice.message.contains("已在其他窗口或进程中变更"));
    // External plan list is preserved untouched.
    assert_eq!(vault::saved(&dir, &key).unwrap().0.len(), 2);
    // Loadout state in memory and on disk is rolled back cleanly.
    assert!(
        app.fitting.inventory.as_ref().unwrap().items[..6]
            .iter()
            .all(|piece| piece.owner == "@import:0")
    );
    assert!(
        app.fitting.inventory.as_ref().unwrap().items[6..12]
            .iter()
            .all(|piece| piece.owner == "@import:1")
    );
    let disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(format!("{key}.json"))).unwrap())
            .unwrap();
    assert_eq!(disk["current"]["hero"], "");
    assert_eq!(disk["previous"], serde_json::Value::Null);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn install_roster_equips_whole_team_and_single_undo_reverts_all() {
    let (mut app, dir, key) = motion_fixture(1);
    let root = dir.parent().unwrap().to_path_buf();
    let inv = app.fitting.inventory.as_ref().unwrap();
    let set_a = inv.items[0..6].to_vec();
    let set_b = inv.items[6..12].to_vec();
    let set_c = inv.items[12..18].to_vec();
    let make_build = |pieces: Vec<gear::Piece>| gear::Build {
        accessories: Default::default(),
        imprint: None,
        stats: [0.; 9],
        overflow: Default::default(),
        score: 100.,
        score_detail: Default::default(),
        sets: Vec::new(),
        pieces,
        approximate: false,
    };
    app.fitting.roster = Some(Arc::new(gear::roster::Report {
        assigned: vec![
            gear::roster::Assignment {
                hero: "c1001".into(),
                instance: None,
                goal: Goal::default(),
                plan: make_build(set_c),
            },
            gear::roster::Assignment {
                hero: "c1002".into(),
                instance: None,
                goal: Goal::default(),
                plan: make_build(set_a),
            },
        ],
        skipped: Vec::new(),
        simulation: false,
    }));
    let _ = set_b;
    let _ = app.saved_plan_action(Command::InstallRoster, dir.clone());
    let notice = app.fitting.latest_notice().unwrap();
    assert_eq!(notice.kind, Notice::Success, "notice: {}", notice.message);
    let updated = app.fitting.inventory.as_ref().unwrap();
    assert!(updated.items[0..6].iter().all(|p| p.owner == "@import:1"));
    assert!(updated.items[6..12].iter().all(|p| p.owner.is_empty()));
    assert!(updated.items[12..18].iter().all(|p| p.owner == "@import:0"));
    let saved = vault::saved(&dir, &key).unwrap().0;
    assert_eq!(saved.len(), 2);
    assert!(saved.iter().all(|p| p.role == PlanRole::Primary));

    // One undo reverts both heroes' equipment ownership AND the saved plans!
    let _ = app.undo_last_build(dir.clone());
    let reverted = app.fitting.inventory.as_ref().unwrap();
    assert!(reverted.items[0..6].iter().all(|p| p.owner == "@import:0"));
    assert!(reverted.items[6..12].iter().all(|p| p.owner == "@import:1"));
    assert!(reverted.items[12..18].iter().all(|p| p.owner.is_empty()));
    let saved_after_undo = vault::saved(&dir, &key).unwrap().0;
    assert_eq!(saved_after_undo.len(), 1);
    assert_eq!(saved_after_undo[0].pieces[0], "a-Weapon");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn status_filters_distinguish_stored_heroes_and_stored_equipment() {
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let doc = json!({
        "heroes": [
            {"code": "c1001", "id": "active-1"},
            {"code": "c1002", "id": "stored-1", "storage": true}
        ],
        "items": [
            {"id": "w1", "gear": "Weapon", "level": 90, "enhance": 15, "set": "SpeedSet", "main": {"type": "Attack", "value": 525}, "substats": [], "equippedById": "active-1"},
            {"id": "w2", "gear": "Weapon", "level": 90, "enhance": 15, "set": "SpeedSet", "main": {"type": "Attack", "value": 525}, "substats": []},
            {"id": "w3", "gear": "Weapon", "level": 90, "enhance": 15, "set": "SpeedSet", "main": {"type": "Attack", "value": 525}, "substats": [], "storage": true}
        ]
    });
    let root = std::env::temp_dir().join(format!(
        "e7-stored-filter-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let export = root.join("export.json");
    std::fs::write(&export, serde_json::to_vec(&doc).unwrap()).unwrap();
    let data = Snapshot::read(&export, &catalog).unwrap();
    let _ = std::fs::remove_dir_all(&root);

    let mut state = State {
        tab: 0,
        ..Default::default()
    };
    state.filters[4].insert("库存".into());
    let stored_heroes = state.matching_indices(&data, &catalog, data.atlas.len());
    assert_eq!(stored_heroes.len(), 1);
    assert_eq!(data.atlas[stored_heroes[0]], "c1002");

    state.filters[4].clear();
    state.filters[4].insert("已拥有".into());
    state.invalidate_matches();
    let active_heroes = state.matching_indices(&data, &catalog, data.atlas.len());
    assert_eq!(active_heroes.len(), 1);
    assert_eq!(data.atlas[active_heroes[0]], "c1001");

    state.filters[4].clear();
    state.tab = 1;
    state.filters[3].insert("库存".into());
    state.invalidate_matches();
    assert_eq!(state.matching_indices(&data, &catalog, 3), vec![2]);
    state.filters[3].clear();
    state.filters[3].insert("未佩戴".into());
    state.invalidate_matches();
    assert_eq!(state.matching_indices(&data, &catalog, 3), vec![1]);
    state.filters[3].clear();
    state.filters[3].insert("已佩戴".into());
    state.invalidate_matches();
    assert_eq!(state.matching_indices(&data, &catalog, 3), vec![0]);

    // Ensure artifact tab filter does not include 库存.
    assert_eq!(facet_groups(2)[2].1, ["已佩戴", "未佩戴"]);
    assert_eq!(facet_groups(1)[3].1, ["已佩戴", "未佩戴", "库存"]);
    assert_eq!(facet_groups(0)[4].1, ["已拥有", "未拥有", "库存"]);
}

#[test]
fn ask_delete_plan_through_library_event_opens_confirmation_without_busy_flash() {
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let root = std::env::temp_dir().join(format!(
        "e7-ask-delete-copy-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let dir = root.join("vault");
    std::fs::create_dir_all(&dir).unwrap();
    let slots = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"];
    let mut items = Vec::new();
    for (tag, owner) in [("a", Some("hero-1")), ("b", None)] {
        for slot in slots {
            let mut item = json!({
                "id": format!("{tag}-{slot}"),
                "gear": slot,
                "level": 90,
                "enhance": 15,
                "set": "SpeedSet",
                "main": {"type": "Attack", "value": 525},
                "substats": []
            });
            if let Some(o) = owner {
                item["equippedById"] = json!(o);
            }
            items.push(item);
        }
    }
    let export = root.join("export.json");
    gear::save_json(
        &export,
        &json!({"heroes": [{"code": "c1001", "id": "hero-1"}], "items": items}),
    )
    .unwrap();
    let mut snap = Snapshot::read(&export, &catalog).unwrap();
    let key = snap.entry.key.clone();
    let entries = snap.store(&dir).unwrap();
    let copy = Plan {
        hero: "c1001".into(),
        instance: Some("hero-1".into()),
        pieces: slots.map(|slot| format!("b-{slot}")),
        stats: None,
        overflow: Default::default(),
        goal: Some(Goal::default()),
        role: PlanRole::Copy,
        borrow_locked: false,
    };
    let saved = vault::save_copy(&dir, &key, snap.plans.clone(), copy).unwrap();
    snap.activate(&dir, &catalog, saved);

    let mut app = ShopBotApp {
        page: Page::Library,
        ..Default::default()
    };
    app.fitting.catalog = Some(catalog);
    app.fitting.source = Some(Source::library());
    app.fitting.inventory = snap.inventory.clone();
    app.fitting.library.entries = entries;
    app.fitting.library.active = Some(Arc::new(snap));
    app.fitting.library.initialized = true;
    app.fitting.library.tab = 3;

    let _ = app.library_event(Command::Select(1));
    assert_eq!(app.panel, Some(Panel::Vault));
    assert_eq!(app.fitting.library.selected, Some(1));

    // 点击「删除方案」走真正的 library_event 分发，不得触发 busy 闪屏。
    let _ = app.library_event(Command::AskDeletePlan(Some(1)));
    assert!(!app.fitting.library.busy);
    assert_eq!(app.fitting.library.confirm_delete_plan, Some(1));

    // 点「取消」恢复常态。
    let _ = app.library_event(Command::AskDeletePlan(None));
    assert!(!app.fitting.library.busy);
    assert_eq!(app.fitting.library.confirm_delete_plan, None);

    // 再次确认并删除备选方案。
    let _ = app.library_event(Command::AskDeletePlan(Some(1)));
    assert_eq!(app.fitting.library.confirm_delete_plan, Some(1));
    let _ = app.saved_plan_action(Command::DeletePlan(1), dir.clone());
    assert_eq!(app.fitting.library.confirm_delete_plan, None);
    assert!(app.panel.is_none());
    assert_eq!(app.fitting.library.active.as_ref().unwrap().plans.len(), 1);

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn dismissing_cloud_modal_keeps_source_manager_open() {
    let mut app = ShopBotApp {
        page: Page::Library,
        ..Default::default()
    };
    let _ = app.library_event(Command::Manage);
    assert!(app.fitting.managing_sources());
    let _ = app.show_panel(Panel::CloudSync);
    assert_eq!(app.panel, Some(Panel::CloudSync));

    // 关闭云同步弹窗后仍停留在数据源管理页面。
    let _ = app.update(Message::Dismiss);
    assert!(app.panel.is_none());
    assert!(app.fitting.managing_sources());

    // 切离资源库页面才关闭数据源管理。
    let _ = app.update(Message::SelectPage(Page::Gear));
    assert!(!app.fitting.managing_sources());
}

#[test]
fn fribbels_confirmation_only_updates_personal_preferences() {
    let (mut app, root, _) = motion_fixture(1);
    let state = &mut app.fitting;
    state.library.manager = Some(Page::Gear);
    state.source = Some(Source::library());
    let active = state.library.active.clone().unwrap();
    state.inventory = active.inventory.clone();
    let inv = state.inventory.clone().unwrap();
    let source = root.join("autosave.json");
    let bytes=serde_json::to_vec(&json!({"heroes":[{"code":"c1001","optimizationRequest":{"inputSpdMinLimit":222}},{"code":"c1002","optimizationRequest":{"inputDefMinLimit":1400}}]})).unwrap();
    std::fs::write(&source, &bytes).unwrap();
    let prefs_path = root.join("hero-prefs.json");
    state.prefs = gear::prefs::HeroPrefStore::load_from(prefs_path.clone());
    state.hero = "c1001".into();
    state.sync_instance(None);
    let preview = Arc::new(
        PrefPreview::read(
            &source,
            state.catalog.as_deref().unwrap(),
            &inv,
            state.pref_scope(),
            state.prefs.snapshot(),
        )
        .unwrap(),
    );
    let _ = app.library_event(Command::PrefsReady(Ok(Some(preview.clone()))));
    let _ = app.library_event(Command::CancelPrefs);
    assert!(!prefs_path.exists());
    let _ = app.library_event(Command::PrefsReady(Ok(Some(preview))));
    let _ = app.library_event(Command::TogglePref(1));
    let _ = app.library_event(Command::ApplyPrefs);
    assert_eq!(app.fitting.inputs[3], "222");
    assert_eq!(app.fitting.hero_pref("c1002", None).minimum[2], 0.);
    assert!(prefs_path.is_file());
    assert!(Arc::ptr_eq(
        &active,
        app.fitting.library.active.as_ref().unwrap()
    ));
    assert!(Arc::ptr_eq(&inv, app.fitting.inventory.as_ref().unwrap()));
    assert_eq!(std::fs::read(&source).unwrap(), bytes);

    // Esc (Message::Dismiss) 可在资源库偏好预览态下取消预览；过期档案预览会被 PrefsReady 拒绝。
    let stale_preview = Arc::new(
        PrefPreview::read(
            &source,
            app.fitting.catalog.as_deref().unwrap(),
            &inv,
            "different-scope".into(),
            app.fitting.prefs.snapshot(),
        )
        .unwrap(),
    );
    app.page = Page::Library;
    let _ = app.library_event(Command::PrefsReady(Ok(Some(stale_preview))));
    assert!(!app.fitting.can_dismiss_prefs_preview());

    let fresh_preview = Arc::new(
        PrefPreview::read(
            &source,
            app.fitting.catalog.as_deref().unwrap(),
            &inv,
            app.fitting.pref_scope(),
            app.fitting.prefs.snapshot(),
        )
        .unwrap(),
    );
    let _ = app.library_event(Command::PrefsReady(Ok(Some(fresh_preview))));
    assert!(app.fitting.can_dismiss_prefs_preview());
    let _ = app.update(Message::Dismiss);
    assert!(!app.fitting.can_dismiss_prefs_preview());

    // 批量模式激活时，补录单人当前英雄偏好（invalidate）不能清空 state.roster。
    app.fitting.batch.active = true;
    app.fitting.batch.order = vec!["c1002".into()];
    let c1002 = app.fitting.catalog.as_ref().unwrap().heroes["c1002"].clone();
    if let Ok(plans) = gear::solve(&inv, &c1002, &Goal::default())
        && let Some(plan) = plans.into_iter().next()
    {
        app.fitting
            .batch
            .results
            .insert("c1002".into(), Arc::new(plan));
        app.fitting.sync_batch_to_roster();
        assert!(app.fitting.roster.is_some());
        let source2 = root.join("autosave2.json");
        std::fs::write(
            &source2,
            serde_json::to_vec(&json!({"heroes":[{"code":"c1001","optimizationRequest":{"inputAtkMinLimit":3200}}]})).unwrap(),
        )
        .unwrap();
        let preview2 = Arc::new(
            PrefPreview::read(
                &source2,
                app.fitting.catalog.as_deref().unwrap(),
                &inv,
                app.fitting.pref_scope(),
                app.fitting.prefs.snapshot(),
            )
            .unwrap(),
        );
        let _ = app.library_event(Command::PrefsReady(Ok(Some(preview2))));
        let _ = app.library_event(Command::ApplyPrefs);
        assert!(
            app.fitting.roster.is_some(),
            "applying prefs for a non-batch hero must keep active batch roster intact"
        );
    }

    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pref_preview_filters_conflict_toggle_and_renders_offscreen() {
    use iced::advanced::renderer::Headless;
    use iced::advanced::{Layout, Renderer as _, layout, widget::Tree};
    use iced::mouse::Cursor;

    platform::install_cjk_font();
    let (mut app, root, _) = motion_fixture(1);
    let state = &mut app.fitting;
    state.library.manager = Some(Page::Gear);
    state.source = Some(Source::library());
    let active = state.library.active.clone().unwrap();
    state.inventory = active.inventory.clone();
    let inv = state.inventory.clone().unwrap();

    // 预置 c1001 本地偏好，制造冲突 + 相同 + 补入混合场景
    let prefs_path = root.join("hero-prefs.json");
    let mut store = gear::prefs::HeroPrefStore::load_from(prefs_path);
    let mut local = gear::prefs::HeroPref::default();
    local.minimum[0] = 3500.;
    local.minimum[4] = 100.;
    local.include_equipped = false;
    let key_c1001 = gear::prefs::HeroPrefStore::key(&state.pref_scope(), "c1001", None);
    store.set(key_c1001, local).unwrap();
    state.prefs = store;

    let source = root.join("autosave.json");
    let doc = json!({
        "heroes": [
            {
                "code": "c1001",
                "optimizationRequest": {
                    "inputAtkMinLimit": 3800,
                    "inputSpdMinLimit": 210,
                    "inputCrMinLimit": 100,
                    "inputSets": [["SpeedSet"], ["CriticalSet"]],
                    "inputNecklaceStat": ["CriticalHitDamagePercent"],
                    "inputBootsStat": ["Speed"],
                    "inputAllowEquippedItems": true,
                    "inputSpdPriority": 3
                }
            },
            {
                "code": "c1002",
                "optimizationRequest": {
                    "inputDefMinLimit": 1400,
                    "inputHpMinLimit": 14000
                }
            },
            {
                "code": "c1003",
                "optimizationRequest": {
                    "inputSpdMinLimit": 240,
                    "inputSets": [["SpeedSet"], ["HealthSet", "HitSet"]]
                }
            },
            {
                "name": "不存在的英雄XYZ",
                "optimizationRequest": {
                    "inputSpdMinLimit": 200
                }
            }
        ]
    });
    std::fs::write(&source, serde_json::to_vec(&doc).unwrap()).unwrap();
    let preview = Arc::new(
        PrefPreview::read(
            &source,
            state.catalog.as_deref().unwrap(),
            &inv,
            state.pref_scope(),
            state.prefs.snapshot(),
        )
        .unwrap(),
    );
    let _ = app.library_event(Command::PrefsReady(Ok(Some(preview))));
    assert_eq!(
        app.fitting
            .library
            .prefs_preview
            .as_ref()
            .unwrap()
            .filter_counts(),
        [4, 3, 1, 1]
    );

    // 默认 KeepLocal：仅补空缺，不覆盖攻击下限 3500 与借装 false
    let _ = app.library_event(Command::TogglePrefField(0, 0)); // 攻击下限切为覆盖
    let p = app.fitting.library.prefs_preview.as_ref().unwrap();
    assert_eq!(p.rows[0].conflict_count(), 2);
    assert!(p.rows[0].fields[0].overwrite);
    assert!(
        !p.rows[0]
            .fields
            .iter()
            .find(|f| f.label == "允许借装")
            .unwrap()
            .overwrite
    );

    // 筛选 & 策略切换 & 重置
    let _ = app.library_event(Command::SetPrefFilter(PrefFilter::NeedsReview));
    assert_eq!(
        app.fitting
            .library
            .prefs_preview
            .as_ref()
            .unwrap()
            .visible_indices(),
        vec![0]
    );
    let _ = app.library_event(Command::SetPrefPolicy(PrefPolicy::OverwriteConflicts));
    assert!(
        app.fitting.library.prefs_preview.as_ref().unwrap().rows[0]
            .fields
            .iter()
            .filter(|f| f.status == PrefFieldStatus::Conflict)
            .all(|f| f.overwrite)
    );
    let _ = app.library_event(Command::ResetPrefsSelection);
    let p = app.fitting.library.prefs_preview.as_ref().unwrap();
    assert_eq!(p.filter, PrefFilter::All);
    assert_eq!(p.policy, PrefPolicy::KeepLocal);
    assert!(
        p.rows[0]
            .fields
            .iter()
            .filter(|f| f.status == PrefFieldStatus::Conflict)
            .all(|f| !f.overwrite)
    );

    if let Some(dir) = std::env::var_os("E7_UI_RENDER_DIR") {
        let out_dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&out_dir).unwrap();
        let size = Size::new(1120., 680.);
        let vp = iced::Rectangle::with_size(size);
        let mut renderer = crate::ui::main_window::tests::test_renderer();
        let render = |name: &str, inner: Element<'_, Message>, r: &mut iced::Renderer| {
            let mut el: Element<'_, Message> = container(inner)
                .padding(16)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(epic::root_style)
                .into();
            let mut tree = Tree::new(el.as_widget());
            let node =
                el.as_widget_mut()
                    .layout(&mut tree, r, &layout::Limits::new(Size::ZERO, size));
            el.as_widget_mut().update(
                &mut tree,
                &iced::Event::Window(iced::window::Event::RedrawRequested(Instant::now())),
                Layout::new(&node),
                Cursor::Unavailable,
                r,
                &mut iced::advanced::clipboard::Null,
                &mut iced::advanced::Shell::new(&mut Vec::new()),
                &vp,
            );
            r.reset(vp);
            el.as_widget().draw(
                &tree,
                r,
                &epic::app_theme(),
                &Default::default(),
                Layout::new(&node),
                Cursor::Unavailable,
                &vp,
            );
            let px = r.screenshot(
                Size::new(size.width as u32, size.height as u32),
                1.,
                epic::BG,
            );
            ::image::RgbaImage::from_raw(size.width as u32, size.height as u32, px)
                .unwrap()
                .save(out_dir.join(format!("{name}.png")))
                .unwrap();
        };
        render("pref-preview", app.source_manager(), &mut renderer);
        let _ = app.library_event(Command::CancelPrefs);
        render("source-manager", app.source_manager(), &mut renderer);
    }

    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn gear_detail_and_tooltip_render_offscreen() {
    use iced::advanced::{
        Layout, Renderer as _, layout, mouse::Cursor, renderer::Headless as _, widget::Tree,
    };
    use iced::window;
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let file = std::env::temp_dir().join(format!(
        "vault-detail-check-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let sample = json!({
        "id": "neck-1",
        "itemCode": "eus8n",
        "gear": "Necklace",
        "rank": "Epic",
        "set": "LifestealSet",
        "level": 90,
        "enhance": 15,
        "main": {"type": "HealthPercent", "value": 65},
        "substats": [
            {"type": "Speed", "value": 4, "modified": true},
            {"type": "DefensePercent", "value": 34},
            {"type": "AttackPercent", "value": 17},
            {"type": "EffectResistancePercent", "value": 17}
        ]
    });
    let doc = json!({"heroes": [{"code": "c1001"}], "items": [sample]});
    std::fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
    let data = Arc::new(Snapshot::read(&file, &catalog).unwrap());
    std::fs::remove_file(&file).unwrap();

    let piece = &data.inventory.as_ref().unwrap().items[0];
    let model = piece.model.as_ref().expect("eus8n model");
    assert_eq!(model.name, "深渊勇士项链");
    let ranked = piece.recommended_heroes(&catalog);
    let fit = ranked
        .iter()
        .find(|f| f.hero.id == "c2047")
        .or_else(|| ranked.first())
        .expect("recommended hero");

    let mut renderer = crate::ui::main_window::tests::test_renderer();
    let mut app = ShopBotApp::new(e7_core::BotConfig::default());
    app.fitting.catalog = Some(catalog.clone());
    app.fitting.inventory.clone_from(&data.inventory);
    app.fitting.library.initialized = true;
    app.fitting.library.active = Some(Arc::clone(&data));
    app.fitting.library.tab = 1;
    app.fitting.library.selected = Some(0);

    let out_dir = std::env::var_os("E7_UI_RENDER_DIR").map(std::path::PathBuf::from);
    if let Some(dir) = &out_dir {
        std::fs::create_dir_all(dir).unwrap();
    }
    let save_if = |name: &str,
                   el: &mut Element<'_, Message>,
                   tree: &mut Tree,
                   node: &layout::Node,
                   r: &mut iced::Renderer| {
        let Some(dir) = &out_dir else {
            return;
        };
        let sz = Size::new(node.size().width.ceil(), node.size().height.ceil());
        let vp = iced::Rectangle::with_size(sz);
        el.as_widget_mut().update(
            tree,
            &iced::Event::Window(window::Event::RedrawRequested(Instant::now())),
            Layout::new(node),
            Cursor::Unavailable,
            r,
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut Vec::new()),
            &vp,
        );
        r.reset(vp);
        el.as_widget().draw(
            tree,
            r,
            &epic::app_theme(),
            &Default::default(),
            Layout::new(node),
            Cursor::Unavailable,
            &vp,
        );
        let px = r.screenshot(Size::new(sz.width as u32, sz.height as u32), 1., epic::BG);
        ::image::RgbaImage::from_raw(sz.width as u32, sz.height as u32, px)
            .unwrap()
            .save(dir.join(format!("{name}.png")))
            .unwrap();
    };

    {
        let (mut detail_el, w, h) = app.library_detail();
        let detail_size = Size::new(w as f32, h as f32);
        let mut tree = Tree::new(detail_el.as_widget());
        let node = detail_el.as_widget_mut().layout(
            &mut tree,
            &mut renderer,
            &layout::Limits::new(Size::ZERO, detail_size),
        );
        assert!(node.size().width <= detail_size.width + 0.5);
        assert!(node.size().height <= detail_size.height + 0.5);
        save_if(
            "gear-detail",
            &mut detail_el,
            &mut tree,
            &node,
            &mut renderer,
        );
    }

    let mut tip_el: Element<'_, Message> = container(hints::affinity(piece, fit))
        .style(epic::well_style)
        .into();
    let tip_max = Size::new(372., 420.);
    let mut tip_tree = Tree::new(tip_el.as_widget());
    let tip_node = tip_el.as_widget_mut().layout(
        &mut tip_tree,
        &mut renderer,
        &layout::Limits::new(Size::ZERO, tip_max),
    );
    assert!(
        tip_node.size().width == tip_max.width && tip_node.size().height < tip_max.height,
        "tooltip {:?} 超出预期尺寸",
        tip_node.size()
    );
    save_if(
        "rec-tooltip",
        &mut tip_el,
        &mut tip_tree,
        &tip_node,
        &mut renderer,
    );

    let tank_hero = catalog
        .heroes
        .values()
        .find(|hero| hero.position_name() == "承伤干扰")
        .expect("承伤干扰 hero");
    let tip_max = Size::new(372., 360.);
    let mut role_el: Element<'_, Message> = container(recommendation_hint_view(tank_hero))
        .style(epic::well_style)
        .into();
    let mut role_tree = Tree::new(role_el.as_widget());
    let role_node = role_el.as_widget_mut().layout(
        &mut role_tree,
        &mut renderer,
        &layout::Limits::new(Size::ZERO, tip_max),
    );
    assert!(
        role_node.size().width == tip_max.width && role_node.size().height < tip_max.height,
        "role hint {:?} 超出预期尺寸",
        role_node.size()
    );
    save_if(
        "role-hint",
        &mut role_el,
        &mut role_tree,
        &role_node,
        &mut renderer,
    );

    let ravi_hero = &catalog.heroes["c5019"];
    let mut ravi_role_el: Element<'_, Message> = container(recommendation_hint_view(ravi_hero))
        .style(epic::well_style)
        .into();
    let mut ravi_role_tree = Tree::new(ravi_role_el.as_widget());
    let ravi_role_node = ravi_role_el.as_widget_mut().layout(
        &mut ravi_role_tree,
        &mut renderer,
        &layout::Limits::new(Size::ZERO, tip_max),
    );
    assert!(
        ravi_role_node.size().width == tip_max.width && ravi_role_node.size().height <= 300.,
        "c5019 role hint {:?} 超出预期尺寸",
        ravi_role_node.size()
    );
    save_if(
        "c5019-role-hint",
        &mut ravi_role_el,
        &mut ravi_role_tree,
        &ravi_role_node,
        &mut renderer,
    );

    app.fitting.library.tab = 0;
    let ravi_pos = data
        .atlas
        .iter()
        .position(|id| id == "c5019")
        .expect("c5019 in atlas");
    app.fitting.library.selected = Some(ravi_pos);
    let (mut ravi_detail, bw, bh) = app.library_detail();
    let ravi_size = Size::new(bw as f32, bh as f32);
    let mut ravi_tree = Tree::new(ravi_detail.as_widget());
    let ravi_node = ravi_detail.as_widget_mut().layout(
        &mut ravi_tree,
        &mut renderer,
        &layout::Limits::new(Size::ZERO, ravi_size),
    );
    assert!(ravi_node.size().width <= ravi_size.width + 0.5);
    assert!(ravi_node.size().height <= ravi_size.height + 0.5);
    save_if(
        "c5019-detail",
        &mut ravi_detail,
        &mut ravi_tree,
        &ravi_node,
        &mut renderer,
    );
}

#[test]
#[ignore = "仅对指定的本地快照做只读校验"]
fn inspect_all_libraries() {
    let catalog = Catalog::embedded().unwrap();
    let path = std::path::PathBuf::from(std::env::var_os("E7_CHECK_SNAPSHOT").unwrap());
    let data = Snapshot::read(&path, &catalog).unwrap();
    let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        data.artifacts.len(),
        raw["artifacts"].as_array().unwrap().len()
    );
    let mut state = State::default();
    for (tab, count) in data.counts().into_iter().enumerate() {
        state.tab = tab;
        let _ = state.reset_view();
        state.query = "__NO_MATCH__".into();
        assert!(state.matching_indices(&data, &catalog, count).is_empty());
        state.reset_transient();
        let _ = state.reset_view();
        let tiles = state.matching_indices(&data, &catalog, count);
        assert_eq!(tiles.len(), count, "{}", TABS[tab]);
        if tab == 2 {
            let groups = artifacts::group(&data, tiles, state.ascending);
            assert_eq!(groups.iter().map(Vec::len).sum::<usize>(), count);
        }
    }
    eprintln!(
        "持有英雄 {}，图鉴、装备、神器、配装 {:?}",
        data.heroes.len(),
        data.counts()
    );
}

#[test]
fn plan_borrow_lock_ui_and_persistence() {
    use iced::advanced::{
        Layout, Renderer as _, layout, mouse::Cursor, renderer::Headless as _, widget::Tree,
    };
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("e7-plan-borrow-lock-ui-{nonce}"));
    std::fs::create_dir_all(&dir).unwrap();
    let catalog = Arc::new(Catalog::embedded().unwrap());
    let hero = catalog.heroes["c1001"].clone();
    let gears = [
        ("Weapon", "Attack", 500),
        ("Helmet", "Health", 2700),
        ("Armor", "Defense", 300),
        ("Necklace", "CriticalHitDamagePercent", 65),
        ("Ring", "AttackPercent", 60),
        ("Boots", "Speed", 40),
    ];
    let items: Vec<_> = gears
        .iter()
        .enumerate()
        .map(|(s, (g, m, v))| {
            let sub = if s == 5 {
                serde_json::json!([{"type": "AttackPercent", "value": 10}])
            } else {
                serde_json::json!([{"type": "Speed", "value": 10}])
            };
            serde_json::json!({
                "gear": g,
                "id": format!("ulock-{nonce}-{s}"),
                "set": "SpeedSet",
                "level": 85,
                "enhance": 15,
                "main": {"type": m, "value": v},
                "substats": sub
            })
        })
        .collect();
    let doc = serde_json::json!({"heroes": [{"code": hero.id, "id": "h-1"}], "items": items});
    let bytes = serde_json::to_vec(&doc).unwrap();
    let local_dir = dir.join("local");
    std::fs::create_dir_all(&local_dir).unwrap();
    let export = dir.join("ui-lock.json");
    std::fs::write(&export, &bytes).unwrap();
    let snap = Snapshot::read_without_local(&export, &local_dir, &catalog).unwrap();
    snap.store(&dir).unwrap();
    let mut snap = Snapshot::open(&dir, snap.entry, &catalog).unwrap();
    let inv = {
        let inventory = Arc::make_mut(snap.inventory.as_mut().unwrap());
        inventory.set_local_path(local_dir.join(format!("{}.json", snap.entry.key)));
        snap.inventory.clone().unwrap()
    };

    let mut app = ShopBotApp::default();
    app.fitting.catalog = Some(catalog.clone());
    app.fitting.hero = hero.id.clone();
    app.fitting.inventory = Some(inv.clone());
    app.fitting.source = Some(Source::library());
    app.fitting.applied = Some(app.fitting.goal());
    app.fitting.library.active = Some(Arc::new(snap));

    let solved = gear::solve(&inv, &hero, &Goal::default()).unwrap();
    let second = solved[0].clone();
    app.fitting.plans = Arc::new(vec![solved[0].clone(), second]);
    app.fitting.selected = 0;

    // 闭锁开关独立于预览方案：无方案、切换选中、重新求解均不影响开关本身
    assert!(!app.fitting.borrow_lock_on_install);
    let _ = app.gear_event(Event::TogglePlanLock);
    assert!(app.fitting.borrow_lock_on_install);
    let _ = app.gear_event(Event::Select(1));
    assert!(app.fitting.borrow_lock_on_install);
    app.fitting.selected = 0;

    // 开关开启时存为备选：副本不得带 borrow_locked，且开关保持开启
    let _ = app.saved_plan_action(Command::SaveCopy, dir.clone());
    assert!(
        !app.fitting
            .library
            .active
            .as_ref()
            .unwrap()
            .plans
            .is_empty(),
        "SaveCopy 失败 notices={:?}",
        app.fitting
            .notices
            .iter()
            .map(|n| &n.message)
            .collect::<Vec<_>>()
    );
    assert!(
        !app.fitting.library.active.as_ref().unwrap().plans[0].borrow_locked,
        "存为备选方案不得携带 borrow_locked"
    );
    assert!(app.fitting.borrow_lock_on_install);

    // 开关开启时保存为主配装：持久化 borrow_locked = true，开关本身保持原状态
    let _ = app.saved_plan_action(Command::Install, dir.clone());
    assert!(app.fitting.borrow_lock_on_install);
    let primary_idx = app
        .fitting
        .library
        .active
        .as_ref()
        .unwrap()
        .plans
        .iter()
        .position(|p| p.role == PlanRole::Primary)
        .unwrap();
    let copy_idx = app
        .fitting
        .library
        .active
        .as_ref()
        .unwrap()
        .plans
        .iter()
        .position(|p| p.role == PlanRole::Copy)
        .unwrap();
    assert!(app.fitting.library.active.as_ref().unwrap().plans[primary_idx].borrow_locked);

    // 只有一个实例时，选中英雄没有显式实例 ID，主配装仍属于本人。
    assert!(app.fitting.current().unwrap().instance.is_none());
    let active = app.fitting.library.active.as_ref().unwrap();
    let inventory = app.fitting.inventory.as_deref().unwrap();
    let own = vault::borrow_reserved(&active.plans, inventory, &hero);
    assert_eq!(own, vec![false; 6]);
    assert_eq!(app.fitting.available, [1; 6]);

    app.fitting.hero = "c1002".into();
    app.fitting.include_equipped = true;
    app.fitting.refresh_candidates();
    assert_eq!(app.fitting.available, [0; 6]);
    assert!(app.fitting.range_problem().unwrap().contains("主配装锁定"));

    // 详情页连续两次点击切换主配装闭锁（无 digest 冲突），并验证图文按钮在未锁定/已闭锁下离屏布局无溢出
    app.fitting.library.tab = 3;
    app.fitting.library.selected = Some(primary_idx);
    app.fitting.library.initialized = true;
    let mut renderer = crate::ui::main_window::tests::test_renderer();
    for (step, expected_locked) in [(0, false), (1, true)] {
        if expected_locked {
            app.fitting.plans = Arc::new(vec![solved[0].clone()]);
        }
        let _ = app.saved_plan_action(Command::TogglePlanBorrowLock(primary_idx), dir.clone());
        assert_eq!(app.fitting.available, [usize::from(!expected_locked); 6]);
        assert!(app.fitting.plans.is_empty());
        assert_eq!(
            app.fitting.library.active.as_ref().unwrap().plans[primary_idx].borrow_locked,
            expected_locked
        );
        let (mut detail, w, h) = app.library_detail();
        let size = Size::new(w as f32, h as f32);
        let mut tree = Tree::new(detail.as_widget());
        let node = detail.as_widget_mut().layout(
            &mut tree,
            &mut renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        assert!(node.size().width <= size.width + 0.5);
        assert!(node.size().height <= size.height + 0.5);
        if let Some(out) = std::env::var_os("E7_UI_RENDER_DIR") {
            let vp = iced::Rectangle::with_size(size);
            detail.as_widget_mut().update(
                &mut tree,
                &iced::Event::Window(iced::window::Event::RedrawRequested(
                    std::time::Instant::now(),
                )),
                Layout::new(&node),
                Cursor::Unavailable,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut iced::advanced::Shell::new(&mut Vec::new()),
                &vp,
            );
            renderer.reset(vp);
            detail.as_widget().draw(
                &tree,
                &mut renderer,
                &epic::app_theme(),
                &Default::default(),
                Layout::new(&node),
                Cursor::Unavailable,
                &vp,
            );
            let px = renderer.screenshot(Size::new(w, h), 1., epic::BG);
            let out = std::path::PathBuf::from(out);
            std::fs::create_dir_all(&out).unwrap();
            ::image::RgbaImage::from_raw(w, h, px)
                .unwrap()
                .save(out.join(format!("plan-detail-lock-{step}.png")))
                .unwrap();
        }
    }

    // 对备选方案与越界索引调用切换：安全忽略
    let _ = app.saved_plan_action(Command::TogglePlanBorrowLock(copy_idx), dir.clone());
    assert!(!app.fitting.library.active.as_ref().unwrap().plans[copy_idx].borrow_locked);
    let _ = app.saved_plan_action(Command::TogglePlanBorrowLock(999), dir.clone());

    // 重新从磁盘读取仍为 true
    let reloaded = vault::saved(
        &dir,
        &app.fitting.library.active.as_ref().unwrap().entry.key,
    )
    .unwrap()
    .0;
    assert!(reloaded[primary_idx].borrow_locked);

    // 关闭开关后再次 Install 同一英雄：覆盖主配装时写入 false
    app.fitting.hero = hero.id.clone();
    app.fitting.include_equipped = false;
    let _ = app.gear_event(Event::TogglePlanLock);
    assert!(!app.fitting.borrow_lock_on_install);
    let re_solved = gear::solve(&inv, &hero, &Goal::default()).unwrap();
    app.fitting.applied = Some(app.fitting.goal());
    app.fitting.plans = Arc::new(re_solved);
    app.fitting.selected = 0;
    let _ = app.saved_plan_action(Command::Install, dir.clone());
    let primary_after = app
        .fitting
        .library
        .active
        .as_ref()
        .unwrap()
        .plans
        .iter()
        .find(|p| p.role == PlanRole::Primary)
        .unwrap();
    assert!(!primary_after.borrow_locked);

    // Solved 刷新不改变独立开关状态
    let _ = app.gear_event(Event::TogglePlanLock);
    assert!(app.fitting.borrow_lock_on_install);
    app.fitting.revision += 1;
    let rev = app.fitting.revision;
    let _ = app.gear_event(Event::Solved(rev, Ok(Arc::new(Vec::new()))));
    assert!(app.fitting.borrow_lock_on_install);

    let _ = std::fs::remove_dir_all(dir);
}
