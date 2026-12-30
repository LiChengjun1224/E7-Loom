use super::*;
use crate::ui::main_window::tests::test_renderer;
use iced::advanced::{
    Layout, Renderer as _, layout, mouse::Cursor, renderer::Headless as _, widget::Tree,
};

fn layout_hint_with_fit(
    r: &mut iced::Renderer,
    hint: Item,
    width: f32,
    name: &str,
    exact_width: bool,
) -> layout::Node {
    let mut el: Item = container(hint).style(epic::well_style).into();
    let mut tree = Tree::new(el.as_widget());
    let node = el.as_widget_mut().layout(
        &mut tree,
        r,
        &layout::Limits::new(Size::ZERO, Size::new(width, 600.)),
    );
    if exact_width {
        assert_eq!(node.size().width, width, "{name}");
    } else {
        assert!(node.size().width <= width + 0.5, "{name} {:?}", node.size());
    }
    assert!(node.size().height < 600.);
    if !name.is_empty()
        && let Some(dir) = std::env::var_os("E7_UI_RENDER_DIR")
    {
        let render_w = node.size().width.ceil();
        let size = Size::new(render_w, node.size().height.ceil());
        let vp = iced::Rectangle::with_size(size);
        el.as_widget_mut().update(
            &mut tree,
            &iced::Event::Window(iced::window::Event::RedrawRequested(
                std::time::Instant::now(),
            )),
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
        let px = r.screenshot(Size::new(render_w as u32, size.height as u32), 1., epic::BG);
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        ::image::RgbaImage::from_raw(render_w as u32, size.height as u32, px)
            .unwrap()
            .save(dir.join(format!("{name}-{width}.png")))
            .unwrap();
    }
    node
}

fn layout_hint(r: &mut iced::Renderer, hint: Item, width: f32, name: &str) -> layout::Node {
    layout_hint_with_fit(r, hint, width, name, true)
}

fn intact(wide: &layout::Node, narrow: &layout::Node, id: &str) {
    if wide.children().is_empty() && wide.size().height > 2. {
        assert_eq!(wide.size(), narrow.size(), "{id} 图标或文字被压缩");
    }
    for (a, b) in wide.children().iter().zip(narrow.children()) {
        assert!(
            b.bounds().x + b.size().width <= narrow.size().width + 0.5,
            "{id} 横向溢出 {:?} {:?}",
            narrow.size(),
            b.bounds()
        );
        assert!(
            b.bounds().y + b.size().height <= narrow.size().height + 0.5,
            "{id} 纵向溢出"
        );
        intact(a, b, id);
    }
}

#[test]
fn specialty_trees_fit_with_native_icons() {
    fn fits(node: &layout::Node, id: &str) {
        for child in node.children() {
            let bounds = child.bounds();
            assert!(
                bounds.x >= -0.5
                    && bounds.x + bounds.width <= node.size().width + 0.5
                    && bounds.y >= -0.5
                    && bounds.y + bounds.height <= node.size().height + 0.5,
                "{id} 转职树溢出 {:?} / {bounds:?}",
                node.size()
            );
            fits(child, id);
        }
    }

    platform::install_cjk_font();
    let mut renderer = test_renderer();
    let db = Catalog::embedded().unwrap();
    let has_effects = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/ui/effect-art.zip")
        .is_file();
    for sc in gear::specialty::ALL {
        let hero = &db.heroes[sc.id];
        let name = format!("sc-{}", sc.id);
        for width in [specialty::WIDTH as f32, 456., 360., 320.] {
            let card = specialty::view(sc, hero.name.clone());
            let node = layout_hint_with_fit(&mut renderer, card, width, &name, false);
            fits(&node, &name);
            let body = Layout::new(&node).child(0).child(0).child(0);
            let slots = sc.changes.iter().filter(|row| !row.is_empty()).count();
            let footer = usize::from(!sc.triggers.is_empty()) + sc.triggers.len();
            assert_eq!(body.children().count(), 3 + slots + footer, "{name}");
            if width == specialty::WIDTH as f32 {
                assert!(
                    node.size().width < specialty::WIDTH as f32,
                    "{name} 应按内容收窄，实际 {:.1}",
                    node.size().width
                );
                if sc.id == "c5001" {
                    assert_eq!(body.child(4).child(1).children().count(), 1, "S2 应为单行");
                }
            }
        }
        for &bonus in sc.stats {
            let (name, _) = bonus.rsplit_once(' ').unwrap();
            assert!(
                STAT_NAMES.iter().any(|stat| name.ends_with(stat)),
                "{} {bonus}",
                sc.id
            );
        }
        let mut marked_effects = Vec::new();
        for line in sc
            .changes
            .iter()
            .flat_map(|row| row.iter())
            .chain(sc.triggers)
        {
            for marked in line.split('【').skip(1) {
                let (name, _) = marked.split_once('】').unwrap();
                let effect = gear::skills::effect_by_name(name).expect(name);
                assert_eq!(effect.name, name, "{} 需要完整效果名", sc.id);
                marked_effects.push(name);
                if has_effects {
                    assert!(skills::effect_icon(effect).is_some(), "{} {name}", sc.id);
                }
            }
        }
        for name in sc.new_effects.into_iter().flatten() {
            assert!(
                marked_effects.contains(name),
                "{} 缺少图文词条 {name}",
                sc.id
            );
        }
    }
}

#[test]
fn native_tooltips_preserve_groups_and_conversion_axis() {
    platform::install_cjk_font();
    let mut r = test_renderer();
    let catalog = std::sync::Arc::new(Catalog::embedded().unwrap());
    let hero = &catalog.heroes["c5019"];
    let mut state = ShopBotApp::default().fitting;
    state.catalog = Some(catalog.clone());
    state.hero = hero.id.clone();
    let goal = Goal {
        damage_skill: Some(3),
        weights: [10, 9, 0, 8, 4, 6, 0, 0, 0],
        useful: Some([true, true, true, true, true, true, false, false, false]),
        ..Default::default()
    };
    let doc = serde_json::Value::Array(
        [
            ("Weapon", "Attack", 525, "EffectResistancePercent", 8),
            ("Helmet", "Health", 2835, "EffectivenessPercent", 7),
            ("Ring", "AttackPercent", 65, "Defense", 31),
        ]
        .map(|(gear, main, value, sub, amount)| {
            serde_json::json!({
                "gear":gear,"set":"SpeedSet","level":90,"enhance":15,
                "main":{"type":main,"value":value},"substats":[{"type":sub,"value":amount}]
            })
        })
        .into(),
    );
    let inv = Inventory::from_export(
        std::path::Path::new("hints.json"),
        &serde_json::to_vec(&doc).unwrap(),
        &doc,
    )
    .unwrap()
    .unwrap();
    let hints =
        [(3, (2, 4), 3.5), (9, (5, 9), 2.9), (5, (4, 8), 2.2)].map(|(key, range, score_delta)| {
            gear::ConversionHint {
                sub: 0,
                kind: gear::ConversionKind::Purify,
                suggest: None,
                delta: 0.,
                remaining: 0.,
                targets: vec![gear::ConversionTarget {
                    key,
                    range,
                    core: true,
                }],
                enhances: None,
                score_delta,
                loss: gear::ConversionLoss::None,
            }
        });
    let changes: Vec<_> = inv.items.iter().zip(&hints).collect();
    let mut single = hints[0].clone();
    single.targets.push(hints[1].targets[0]);
    single.targets.push(hints[2].targets[0]);
    single.enhances = Some(2);
    let mut overflow = single.clone();
    overflow.kind = gear::ConversionKind::Overflow { attr: 4 };
    overflow.delta = 12.;
    overflow.remaining = 4.;
    overflow.score_delta = -4.5;
    overflow.loss = gear::ConversionLoss::Medium;
    let mut repair = single.clone();
    repair.kind = gear::ConversionKind::Repair { attr: 3 };
    repair.delta = 3.;
    repair.targets.clear();
    repair.suggest = Some((3, 3.));
    let mut full = Vec::new();
    let conv_w = (CONV_BODY_WIDTH + u32::from(PAD) * 2) as f32;
    let conv_full = layout_hint(&mut r, conversions(&changes), conv_w, "conversion");
    let conv_detail = layout_hint(
        &mut r,
        single_conversion(&inv.items[0], &single, true),
        conv_w,
        "single",
    );
    let conv_body = Layout::new(&conv_full).child(0).child(0);
    let header_line = conv_body.child(2);
    let first_data = conv_body.child(3);
    for side in [1, 3] {
        let header_cx = header_line
            .child(side)
            .child(0)
            .child(0)
            .bounds()
            .center_x();
        let data_cx = first_data.child(side).child(0).bounds().center_x();
        assert!(
            (header_cx - data_cx).abs() < 0.5,
            "副属性转换表头未相对下方居中: side={side} header_cx={header_cx:.1} data_cx={data_cx:.1}"
        );
    }
    for idx in 2..6 {
        let line = conv_body.child(idx);
        let arrow = line.child(2).bounds();
        let left_item = line.child(1).child(0).bounds();
        let right_item = line.child(3).child(0).bounds();
        let left_gap = arrow.x - (left_item.x + left_item.width);
        let right_gap = right_item.x - (arrow.x + arrow.width);
        assert!(
            (left_gap - right_gap).abs() < 0.5,
            "箭头左右间距不等: left={left_gap:.1} right={right_gap:.1}"
        );
    }
    for idx in 3..6 {
        assert!(
            conv_body.child(idx).bounds().height <= 22.,
            "转换行不应换行: h={}",
            conv_body.child(idx).bounds().height
        );
        let value_start = |row_idx, side| {
            let cell = conv_body.child(row_idx).child(side).child(0);
            cell.child(1).child(0).bounds().x
        };
        let icon_center = |row_idx, side| {
            let cell = conv_body.child(row_idx).child(side).child(0);
            cell.child(0).child(0).bounds().center()
        };
        for side in [1, 3] {
            assert!(
                (value_start(idx, side) - value_start(3, side)).abs() < 0.5,
                "{conv_w} 固定值与百分比首位错位"
            );
        }
        let arrow_y = conv_body.child(idx).child(2).bounds().center_y();
        for side in [1, 3] {
            let point = icon_center(idx, side);
            assert!(
                (point.x - icon_center(3, side).x).abs() < 0.5,
                "{conv_w} 图标偏列"
            );
            assert!((point.y - arrow_y).abs() < 0.5, "{conv_w} 图标偏行");
        }
    }
    // 验证大数值范围（如 347~448）同样单行且箭头左右等距
    let flat_doc = serde_json::Value::Array(
        [
            (
                "Necklace",
                "HealthPercent",
                65,
                "CriticalHitChancePercent",
                10,
            ),
            ("Boots", "Speed", 45, "EffectivenessPercent", 17),
        ]
        .map(|(gear, main, value, sub, amount)| {
            serde_json::json!({
                "gear":gear,"set":"SpeedSet","level":90,"enhance":15,
                "main":{"type":main,"value":value},"substats":[{"type":sub,"value":amount}]
            })
        })
        .into(),
    );
    let flat_inv = Inventory::from_export(
        std::path::Path::new("flat-hints.json"),
        &serde_json::to_vec(&flat_doc).unwrap(),
        &flat_doc,
    )
    .unwrap()
    .unwrap();
    let flat_hints = [
        gear::ConversionHint {
            sub: 0,
            kind: gear::ConversionKind::Purify,
            suggest: None,
            delta: 0.,
            remaining: 0.,
            targets: vec![gear::ConversionTarget {
                key: 2,
                range: (347, 448),
                core: true,
            }],
            enhances: None,
            score_delta: -8.1,
            loss: gear::ConversionLoss::High,
        },
        gear::ConversionHint {
            sub: 0,
            kind: gear::ConversionKind::Purify,
            suggest: None,
            delta: 0.,
            remaining: 0.,
            targets: vec![gear::ConversionTarget {
                key: 2,
                range: (347, 448),
                core: true,
            }],
            enhances: None,
            score_delta: -9.1,
            loss: gear::ConversionLoss::High,
        },
    ];
    let flat_changes: Vec<_> = flat_inv.items.iter().zip(&flat_hints).collect();
    let mut flat_el: Item = container(conversions(&flat_changes))
        .style(epic::well_style)
        .into();
    let mut flat_tree = Tree::new(flat_el.as_widget());
    let flat_node = flat_el.as_widget_mut().layout(
        &mut flat_tree,
        &mut r,
        &layout::Limits::new(Size::ZERO, Size::new(400., 400.)),
    );
    let flat_body = Layout::new(&flat_node).child(0).child(0);
    for idx in 3..5 {
        assert!(
            flat_body.child(idx).bounds().height <= 22.,
            "大数值范围行不应换行: h={}",
            flat_body.child(idx).bounds().height
        );
        let line = flat_body.child(idx);
        let arrow = line.child(2).bounds();
        let left_item = line.child(1).child(0).bounds();
        let right_item = line.child(3).child(0).bounds();
        let left_gap = arrow.x - (left_item.x + left_item.width);
        let right_gap = right_item.x - (arrow.x + arrow.width);
        assert!(
            (left_gap - right_gap).abs() < 0.5,
            "大数值行箭头左右间距不等: left={left_gap:.1} right={right_gap:.1}"
        );
    }
    if let Some(dir) = std::env::var_os("E7_UI_RENDER_DIR") {
        let size = Size::new(
            flat_node.size().width.ceil(),
            flat_node.size().height.ceil(),
        );
        let vp = iced::Rectangle::with_size(size);
        flat_el.as_widget_mut().update(
            &mut flat_tree,
            &iced::Event::Window(iced::window::Event::RedrawRequested(
                std::time::Instant::now(),
            )),
            Layout::new(&flat_node),
            Cursor::Unavailable,
            &mut r,
            &mut iced::advanced::clipboard::Null,
            &mut iced::advanced::Shell::new(&mut Vec::new()),
            &vp,
        );
        r.reset(vp);
        flat_el.as_widget().draw(
            &flat_tree,
            &mut r,
            &epic::app_theme(),
            &Default::default(),
            Layout::new(&flat_node),
            Cursor::Unavailable,
            &vp,
        );
        let px = r.screenshot(
            Size::new(size.width as u32, size.height as u32),
            1.,
            epic::BG,
        );
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        ::image::RgbaImage::from_raw(size.width as u32, size.height as u32, px)
            .unwrap()
            .save(dir.join("conversion-flat.png"))
            .unwrap();
    }
    let detail_body = Layout::new(&conv_detail).child(0).child(0);
    // 0=heading, 1=sep, 2=header, 3=row, 4=sep, 5=转换目的, 6=其他备选
    let alt_row = detail_body.child(6).child(1);
    assert_eq!(
        alt_row.children().len(),
        3,
        "其他备选两项之间应包含竖条分隔符"
    );
    assert!(
        (alt_row.child(1).bounds().width - 1.).abs() < 0.5,
        "其他备选分隔符应为 1px 竖条，实际 {:?}",
        alt_row.child(1).bounds()
    );
    let _ = layout_hint(
        &mut r,
        single_conversion(&inv.items[0], &overflow, false),
        conv_w,
        "",
    );
    let _ = layout_hint(
        &mut r,
        single_conversion(&inv.items[0], &repair, false),
        conv_w,
        "",
    );
    for width in [372., 348., 320.] {
        let goal_node = layout_hint(&mut r, goals(&state, &goal), width, "goals");
        let refer = layout_hint(
            &mut r,
            container(reference(hero, &hero.ranked_builds()[0]))
                .padding(9)
                .into(),
            width,
            "reference",
        );
        let weights = Layout::new(&goal_node).child(0).child(0).child(5).child(1);
        let stats = Layout::new(&refer).child(0).child(0).child(0).child(4);
        for grid in [weights, stats] {
            let mut prev = None;
            for cell in grid.children() {
                let pair = cell.child(0);
                let key = pair.child(0).bounds();
                let value = pair.child(1).bounds();
                assert!((value.x - key.x - key.width - 4.).abs() < 0.5);
                if let Some((y, end)) = prev
                    && key.y == y
                {
                    assert!(key.x - end >= 10., "数值离下一组过近");
                }
                prev = Some((key.y, value.x + value.width));
            }
            assert_eq!(
                grid.child(0).bounds().y,
                grid.child(1).bounds().y,
                "窄屏至少保留两列"
            );
        }
        let rec = layout_hint(&mut r, recommendation_hint_view(hero), width, "recommend");
        let summary = layout_hint(
            &mut r,
            recommendation_summary(hero, &goal),
            width,
            "summary",
        );
        for (idx, node) in [goal_node, refer, rec, summary].into_iter().enumerate() {
            if width == 372. {
                full.push(node);
            } else {
                intact(&full[idx], &node, &format!("{width} 提示{idx}"));
            }
        }
    }
    for hero in catalog.heroes.values() {
        let mut check = |f: &dyn Fn() -> Item| {
            let wide = layout_hint(&mut r, f(), 372., "");
            let narrow = layout_hint(&mut r, f(), 320., "");
            intact(&wide, &narrow, &hero.id);
        };
        state.hero.clone_from(&hero.id);
        check(&|| recommendation_hint_view(hero));
        check(&|| goals(&state, &Goal::default()));
        check(&|| recommendation_summary(hero, &goal));
        for build in hero.ranked_builds() {
            check(&|| container(reference(hero, build)).padding(9).into());
        }
    }
    // 全部 396 位英雄都应有定制详细说明，且标签列宽度与对齐严格一致。
    let render_samples = [
        "c1001", "c1066", "c1129", "c2016", "c2050", "c2128", "c2188", "c5019", "c5089",
    ];
    for hero in catalog.heroes.values() {
        assert!(
            !details::detail_rows(hero, 5).is_empty(),
            "{} 缺少详细说明行",
            hero.id
        );
        assert!(
            !recommendation_notes(hero, 3).is_empty(),
            "{} 缺少推荐说明行",
            hero.id
        );
        let tag = if render_samples.contains(&hero.id.as_str()) {
            format!("rec-{}", hero.id)
        } else {
            String::new()
        };
        let rec_node = layout_hint(&mut r, recommendation_hint_view(hero), 372., &tag);
        let sum_tag = if render_samples.contains(&hero.id.as_str()) {
            format!("sum-{}", hero.id)
        } else {
            String::new()
        };
        let node = layout_hint(&mut r, recommendation_summary(hero, &goal), 372., &sum_tag);
        for target in [rec_node, node] {
            let body = Layout::new(&target).child(0).child(0);
            let mut content_x = None;
            for row in body.children() {
                if row.children().len() >= 2 && row.bounds().height > 2. {
                    let first = row.child(0);
                    let second = row.child(1);
                    if (first.bounds().width - LABEL_WIDTH as f32).abs() < 0.5 {
                        let x = second.bounds().x;
                        match content_x {
                            None => content_x = Some(x),
                            Some(prev) => {
                                assert!((x - prev).abs() < 0.5, "{} 内容列未对齐", hero.id)
                            }
                        }
                        let text_w = first.child(0).bounds().width;
                        assert!(
                            text_w <= LABEL_WIDTH as f32 + 0.5,
                            "{} 标签超宽: {text_w} > {LABEL_WIDTH}",
                            hero.id
                        );
                    }
                }
            }
            assert!(content_x.is_some(), "{} 未找到标签行", hero.id);
        }
    }
}

#[test]
fn hero_positions_and_headings_never_overflow_or_overlap() {
    platform::install_cjk_font();
    let mut r = test_renderer();
    let catalog = std::sync::Arc::new(Catalog::embedded().unwrap());
    let mut state = ShopBotApp::default().fitting;
    state.catalog = Some(catalog.clone());

    let mut positions = std::collections::BTreeMap::<&'static str, usize>::new();
    let mut heading_issues = Vec::new();
    let mut card_issues = Vec::new();

    for hero in catalog.heroes.values() {
        let pos = hero.position_name();
        assert!(
            !pos.contains('（') && !pos.contains('('),
            "{} 定位含括号: {pos}",
            hero.id
        );
        *positions.entry(pos).or_default() += 1;

        state.hero.clone_from(&hero.id);
        state.style = None;
        state.tags.clear();

        // Check hero_stats at real minimum compact (223) and regular (250) widths.
        for (card_w, compact) in [(223., true), (250., false)] {
            let mut el = hero_stats(hero, &state, None, ([0.; 9], Default::default()), compact);
            let mut tree = Tree::new(el.as_widget());
            let node = el.as_widget_mut().layout(
                &mut tree,
                &r,
                &layout::Limits::new(Size::ZERO, Size::new(card_w, 420.)),
            );
            let col = Layout::new(&node);
            // Row 0: choose button (name + pill), Row 2: Lv / stars / position badge
            let lv_row = col.child(2);
            let row_right = lv_row.bounds().x + lv_row.bounds().width;
            let mut prev_end = f32::NEG_INFINITY;
            for child in lv_row.children() {
                if child.bounds().width <= 0.5 {
                    continue;
                }
                let x = child.bounds().x;
                let end = x + child.bounds().width;
                if x < prev_end - 0.5 {
                    card_issues.push(format!(
                        "{} ({}) compact={compact} w={card_w}: lv_row overlap {x:.1} < {prev_end:.1}",
                        hero.id, pos
                    ));
                }
                if end > row_right + 0.5 {
                    card_issues.push(format!(
                        "{} ({}) compact={compact} w={card_w}: lv_row overflow {end:.1} > {row_right:.1}",
                        hero.id, pos
                    ));
                }
                prev_end = end;
            }
            let stars_end = lv_row.child(1).bounds().x + lv_row.child(1).bounds().width;
            let min_badge_w = pos.chars().count() as f32 * 12.0;
            if row_right - stars_end - 4.0 < min_badge_w {
                card_issues.push(format!(
                    "{} ({}) compact={compact} w={card_w}: badge squeezed avail={:.1} < {min_badge_w:.1}",
                    hero.id,
                    pos,
                    row_right - stars_end - 4.0
                ));
            }
        }

        // Check hints::recommendation_hint_view heading at 372 width.
        let tip = layout_hint(&mut r, recommendation_hint_view(hero), 372., "");
        let body = Layout::new(&tip).child(0).child(0);
        let head = body.child(0);
        let head_right = head.bounds().x + head.bounds().width;
        let left = head.child(0);
        let right = head.child(1);
        let left_end = left.bounds().x + left.bounds().width;
        if left_end > right.bounds().x + 0.5
            || right.bounds().x + right.bounds().width > head_right + 0.5
        {
            heading_issues.push(format!(
                "{} {} ({}): left_end={left_end:.1} right_x={:.1} right_end={:.1} head_right={head_right:.1}",
                hero.id,
                hero.name,
                pos,
                right.bounds().x,
                right.bounds().x + right.bounds().width
            ));
        }
        if right.bounds().height > 20. {
            heading_issues.push(format!(
                "{} {} ({}): heading right wrapped h={:.1}",
                hero.id,
                hero.name,
                pos,
                right.bounds().height
            ));
        }
    }

    // Also test worst-case custom style / tags badge on hero_stats
    let sample = &catalog.heroes["c2188"];
    state.hero = sample.id.clone();
    state.style = Some(Style::Counter);
    for (card_w, compact) in [(223., true), (250., false)] {
        let mut el = hero_stats(sample, &state, None, ([0.; 9], Default::default()), compact);
        let mut tree = Tree::new(el.as_widget());
        let node = el.as_widget_mut().layout(
            &mut tree,
            &r,
            &layout::Limits::new(Size::ZERO, Size::new(card_w, 420.)),
        );
        let lv_row = Layout::new(&node).child(2);
        let badge = lv_row.children().last().unwrap();
        let row_right = lv_row.bounds().x + lv_row.bounds().width;
        if badge.bounds().x + badge.bounds().width > row_right + 0.5 {
            card_issues.push(format!(
                "style=Counter compact={compact} w={card_w}: overflow {:.1} > {row_right:.1}",
                badge.bounds().x + badge.bounds().width
            ));
        }
        let stars = lv_row.child(1);
        let stars_end = stars.bounds().x + stars.bounds().width;
        if badge.bounds().x < stars_end - 0.5 {
            card_issues.push(format!(
                "style=Counter compact={compact} w={card_w}: overlap {:.1} < {stars_end:.1}",
                badge.bounds().x
            ));
        }
        if let Some(dir) = std::env::var_os("E7_UI_RENDER_DIR") {
            let vp = iced::Rectangle::with_size(Size::new(card_w, node.size().height.ceil()));
            el.as_widget_mut().update(
                &mut tree,
                &iced::Event::Window(iced::window::Event::RedrawRequested(
                    std::time::Instant::now(),
                )),
                Layout::new(&node),
                Cursor::Unavailable,
                &mut r,
                &mut iced::advanced::clipboard::Null,
                &mut iced::advanced::Shell::new(&mut Vec::new()),
                &vp,
            );
            r.reset(vp);
            el.as_widget().draw(
                &tree,
                &mut r,
                &epic::app_theme(),
                &Default::default(),
                Layout::new(&node),
                Cursor::Unavailable,
                &vp,
            );
            let px = r.screenshot(Size::new(card_w as u32, vp.height as u32), 1., epic::BG);
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            ::image::RgbaImage::from_raw(card_w as u32, vp.height as u32, px)
                .unwrap()
                .save(dir.join(format!("hero-stats-counter-{card_w}.png")))
                .unwrap();
        }
    }
    state.style = None;
    for (name, id) in [
        ("c2188", "c2188"),
        (
            "sup-disrupt",
            catalog
                .heroes
                .values()
                .find(|h| h.position_name() == "高速辅助干扰")
                .unwrap()
                .id
                .as_str(),
        ),
        (
            "res-disrupt",
            catalog
                .heroes
                .values()
                .find(|h| h.position_name() == "高抗辅助干扰")
                .unwrap()
                .id
                .as_str(),
        ),
    ] {
        let h = &catalog.heroes[id];
        state.hero = id.to_owned();
        if let Some(dir) = std::env::var_os("E7_UI_RENDER_DIR") {
            let card_w = 250.;
            let mut el = hero_stats(h, &state, None, ([0.; 9], Default::default()), false);
            let mut tree = Tree::new(el.as_widget());
            let node = el.as_widget_mut().layout(
                &mut tree,
                &r,
                &layout::Limits::new(Size::ZERO, Size::new(card_w, 420.)),
            );
            let vp = iced::Rectangle::with_size(Size::new(card_w, node.size().height.ceil()));
            el.as_widget_mut().update(
                &mut tree,
                &iced::Event::Window(iced::window::Event::RedrawRequested(
                    std::time::Instant::now(),
                )),
                Layout::new(&node),
                Cursor::Unavailable,
                &mut r,
                &mut iced::advanced::clipboard::Null,
                &mut iced::advanced::Shell::new(&mut Vec::new()),
                &vp,
            );
            r.reset(vp);
            el.as_widget().draw(
                &tree,
                &mut r,
                &epic::app_theme(),
                &Default::default(),
                Layout::new(&node),
                Cursor::Unavailable,
                &vp,
            );
            let px = r.screenshot(Size::new(card_w as u32, vp.height as u32), 1., epic::BG);
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            ::image::RgbaImage::from_raw(card_w as u32, vp.height as u32, px)
                .unwrap()
                .save(dir.join(format!("hero-stats-{name}.png")))
                .unwrap();
        }
    }

    eprintln!("positions: {positions:?}");
    assert!(card_issues.is_empty(), "card_issues: {card_issues:#?}");
    assert!(
        heading_issues.is_empty(),
        "heading_issues: {heading_issues:#?}"
    );
}

#[test]
fn single_line_text_tooltips_stay_one_line() {
    platform::install_cjk_font();
    let r = test_renderer();
    let check_single = |label: &str, max_w: u32, copy: &str| {
        let mut el: Item = container(
            text(copy.to_owned())
                .size(12)
                .wrapping(text::Wrapping::WordOrGlyph),
        )
        .max_width(max_w)
        .into();
        let mut tree = Tree::new(el.as_widget());
        let node = el.as_widget_mut().layout(
            &mut tree,
            &r,
            &layout::Limits::new(Size::ZERO, Size::new(600., 200.)),
        );
        assert!(
            node.size().height <= 22.,
            "{label} 应保持 1 行，实际高度={:.1} 宽度={:.1} (max_w={max_w}) 文案={copy}",
            node.size().height,
            node.size().width
        );
    };
    // tip() max_width = 420
    for (name, copy) in [
        (
            "library_locked",
            "已锁定：方案内的 6 件装备不会被借装（不影响批量配装组内互借）",
        ),
        (
            "library_unlocked",
            "未锁定：点击锁定，6 件装备不会被借装（不影响批量配装组内互借）",
        ),
        (
            "undo",
            "回退上次穿戴的装备、神器与刻印，并同步恢复配装库方案",
        ),
        (
            "multi_sort",
            "当前排序：速度↓ → 暴伤↓ → 生命↓（再点此按钮恢复单列）",
        ),
    ] {
        check_single(name, 420, copy);
    }
    // comparison.rs 锁定提示直接使用 tooltip()，未受 tip() 420 px 限制
    for (name, copy) in [
        (
            "comparison_locked",
            "已锁定：保存为主配装后，方案内的装备不会被借装（不影响批量配装组内互借）",
        ),
        (
            "comparison_unlocked",
            "未锁定：开启后保存为主配装，方案内的装备不会被借装（不影响批量配装组内互借）",
        ),
    ] {
        check_single(name, 480, copy);
    }
    // hint_body() max_width = 348
    for (name, copy) in [
        (
            "effect_shield",
            "视为目标有防护罩，触发对应技能条件，不扣除防护罩吸收量",
        ),
        (
            "effect_pen_res",
            "穿透抗性提升 50%，与输入的穿透抗性合计不超过 100%",
        ),
        (
            "effect_sleep",
            "计入自动弱化数，降低目标暴击抗性和回避，触发对应技能条件",
        ),
        (
            "effect_stealth",
            "受到全体攻击时伤害降低 50%，与手动设置取较高值",
        ),
    ] {
        check_single(name, 348, copy);
    }
    // with_hint() max_width = 360
    check_single("blend_together", 360, gear::Blend::Together.hint());
    // capture_widget max_width = 400
    check_single(
        "capture_widget",
        400,
        "需安装 Npcap，兼容 Clash/TUN 及常见本机代理；先点采集再登录进大厅",
    );
}

#[test]
fn penetration_avoid_reasons_distinguish_builtin_penetration() {
    platform::install_cjk_font();
    let mut r = test_renderer();
    let catalog = Catalog::embedded().unwrap();
    let expected = [
        ("c2039", "被动自带百穿，无收益"),
        ("c1178", "被动自带百穿，无收益"),
        ("c2148", "被动自带百穿，无收益"),
        ("c1189", "S1 自带百穿，无收益"),
        ("c7016", "S1 自带百穿，无收益"),
        ("c6024", "常态 S1 自带百穿"),
        ("c2016", "强化 S1 自带百穿，无收益"),
        ("c0002", "无单体攻击，无法触发"),
        ("c1007", "无单体攻击，无法触发"),
        ("c2188", "无单体攻击，无法触发"),
    ];
    for (id, reason) in expected {
        let hero = &catalog.heroes[id];
        assert!(
            hero.avoid_sets.iter().any(|s| s == "PenetrationSet"),
            "{id} 应含 PenetrationSet 提醒"
        );
        assert_eq!(
            details::penetration_avoid_reason(hero).0,
            reason,
            "{id} {}",
            hero.name
        );
        if matches!(
            id,
            "c2039" | "c1178" | "c6024" | "c7016" | "c2016" | "c1189"
        ) {
            let tag = format!("pen-{id}");
            let _ = layout_hint(&mut r, recommendation_hint_view(hero), 372., &tag);
        }
    }
}

#[test]
fn hit_avoid_reasons_distinguish_ignore_er_and_pushback() {
    platform::install_cjk_font();
    let mut r = test_renderer();
    let catalog = Catalog::embedded().unwrap();
    let expected = [
        ("c1182", "驱散无视抗性，无需效命"),
        ("c1122", "驱散无视抗性，无需效命"),
        ("c1152", "弱化无视抗性，无需效命"),
        ("c2188", "弱化/驱散无视抗性，无需效命"),
        ("c1020", "仅推条，满专注无视抗性"),
        ("c2072", "仅推条减强，有盾无视抗性"),
        ("c1006", "仅延长冷却，非主堆效命"),
        ("c2087", "仅含推条，非主堆效命"),
        ("c3092", "仅含推条，非主堆效命"),
        ("c4035", "仅含推条，非主堆效命"),
        ("c6011", "仅含推条，非主堆效命"),
    ];
    for (id, reason) in expected {
        let hero = &catalog.heroes[id];
        assert!(
            hero.avoid_sets.iter().any(|s| s == "HitSet"),
            "{id} 应含 HitSet 提醒"
        );
        assert_eq!(
            details::hit_avoid_reason(hero).0,
            reason,
            "{id} {}",
            hero.name
        );
        if matches!(
            id,
            "c1182" | "c1152" | "c2188" | "c1020" | "c2072" | "c1006"
        ) {
            let tag = format!("hit-{id}");
            let _ = layout_hint(&mut r, recommendation_hint_view(hero), 372., &tag);
        }
    }
    let mut specials = Vec::new();
    for hero in catalog.heroes.values() {
        if hero.avoid_sets.iter().any(|s| s == "HitSet") {
            let r = details::hit_avoid_reason(hero).0;
            if r != "无依赖效命的弱化/驱散" {
                specials.push(format!("{} {}: {r}", hero.id, hero.name));
            }
        }
    }
    eprintln!("hit_avoid specials ({}): {specials:#?}", specials.len());
}
