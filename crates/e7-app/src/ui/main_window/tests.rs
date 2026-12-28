use super::*;

pub(super) fn test_renderer() -> iced::Renderer {
    use iced::advanced::renderer::Headless;
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(iced::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.),
            Some("tiny-skia"),
        ))
        .expect("初始化离屏渲染器")
}

#[test]
fn preview_preserves_aspect_ratio_inside_bounds() {
    use workspace::preview_dimensions;
    assert_eq!(preview_dimensions(1920, 1080), (640, 360));
    assert_eq!(preview_dimensions(1080, 1920), (270, 480));
    assert_eq!(preview_dimensions(900, 900), (480, 480));
    assert_eq!(preview_dimensions(2560, 1080), (640, 270));
    assert_eq!(preview_dimensions(320, 240), (320, 240));
    assert_eq!(preview_dimensions(1, 4096), (1, 480));
}

#[test]
fn dialogs_stay_inside_main_window_and_clear_filters() {
    let mut app = ShopBotApp::default();
    let _ = app.update(Message::ShowLogDetails);
    assert_eq!(app.panel, Some(Panel::Logs));
    let _ = app.update(Message::FilterPanel("test".into()));
    let _ = app.update(Message::Dismiss);
    assert!(app.panel.is_none() && app.filter.is_empty());
    let _ = app.update(Message::ShowWindowPicker);
    assert_eq!(app.panel, Some(Panel::Windows));
    assert!(app.overlay_window.is_none());
}

#[test]
fn task_switch_clears_sale_authorization_and_logs_are_incremental() {
    let mut app = ShopBotApp::default();
    let _ = app.update(Message::ForgeMode(true));
    let _ = app.update(Message::ToggleFakeMode(true));
    let _ = app.update(Message::ForgeOption(ForgeSetting::Sell, true));
    assert!(app.forge.sell.is_some());
    let _ = app.update(Message::ToggleFakeMode(false));
    assert!(app.forge.sell.is_none());
    let mut state = RunnerShared::default();
    state.logs.push(LogLine::now("测试".into()));
    assert_eq!(state.take_snapshot().logs.len(), 1);
    assert!(state.take_snapshot().logs.is_empty());
}

#[test]
fn tabs_switch_immediately_and_preserve_purchase_targets() {
    let mut app = ShopBotApp::default();
    let _ = app.update(Message::CovenantTargetChanged("2".into()));
    let _ = app.update(Message::ToggleFriendship(true));
    for page in [Page::Gear, Page::Library, Page::Gear, Page::Stats] {
        let _ = app.update(Message::SelectPage(page));
        assert_eq!(app.page, page);
        assert_eq!(
            app.build_stop_conditions().covenant_target_purchases,
            Some(2)
        );
        assert!(app.config.profile.buy_friendship);
    }
}

#[test]
fn navigation_stays_centered_across_pages_and_window_sizes() {
    use iced::advanced::{Layout, layout::Limits, widget::Tree};

    fn navigation(layout: Layout<'_>) -> Option<iced::Rectangle> {
        if layout.children().len() == Page::ALL.len()
            && layout
                .children()
                .all(|child| child.bounds().size() == Size::new(TAB_W, TAB_H))
        {
            return Some(layout.bounds());
        }
        layout.children().find_map(navigation)
    }

    let renderer = test_renderer();
    let mut app = ShopBotApp::default();
    for size in [
        Size::new(960., 680.),
        Size::new(1080., 700.),
        Size::new(1220., 760.),
        Size::new(1600., 900.),
    ] {
        let mut tree = Tree::empty();
        for page in Page::ALL {
            app.page = page;
            let mut view = app.view_main();
            tree.diff(view.as_widget());
            let node =
                view.as_widget_mut()
                    .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
            let tabs = navigation(Layout::new(&node)).expect("navigation row");
            assert_eq!(tabs.center_x(), size.width / 2., "{page:?} @ {size:?}");
            assert_eq!(tabs.y, 13., "{page:?} @ {size:?}");
            // 校验顶部栏左、中、右三段互不重叠，品牌与状态胶囊不超出左槽、不换行遮挡。
            let header = &node.children()[0].children()[0].children()[0];
            assert_eq!(header.children().len(), 3, "{page:?} @ {size:?}");
            let left_slot = header.children()[0].bounds();
            let mid_slot = header.children()[1].bounds();
            let right_slot = header.children()[2].bounds();
            assert!(
                left_slot.x + left_slot.width <= mid_slot.x + 0.5,
                "{page:?} @ {size:?}: left header {left_slot:?} overlaps tabs {mid_slot:?}"
            );
            assert!(
                mid_slot.x + mid_slot.width <= right_slot.x + 0.5,
                "{page:?} @ {size:?}: tabs {mid_slot:?} overlaps right header {right_slot:?}"
            );
            if page == Page::Stats {
                let brand_row = &header.children()[0].children()[0].children()[0];
                let brand_bounds = brand_row.bounds();
                assert!(
                    brand_bounds.width <= left_slot.width + 0.5,
                    "Stats @ {size:?}: E7-Loom brand clipped: {brand_bounds:?} > {left_slot:?}"
                );
                assert!(
                    brand_bounds.height <= left_slot.height + 0.5,
                    "Stats @ {size:?}: E7-Loom brand wrapped vertically: {brand_bounds:?} > {left_slot:?}"
                );
                for pair in brand_row.children().windows(2) {
                    assert!(
                        pair[0].bounds().x + pair[0].bounds().width <= pair[1].bounds().x + 0.5,
                        "Stats @ {size:?}: brand items overlap {:?} vs {:?}",
                        pair[0].bounds(),
                        pair[1].bounds()
                    );
                }
            }
        }
    }
}

#[test]
fn diagnostics_returns_from_window_picker_without_starting_a_check() {
    let mut app = ShopBotApp::default();
    assert_eq!(Page::ALL, [Page::Stats, Page::Gear, Page::Library]);
    assert_eq!(Page::Library.label(), "资源库");
    let _ = app.update(Message::ShowDiagnostics);
    assert_eq!(app.panel, Some(Panel::Diagnostics));
    assert!(!app.preview_busy && app.doctor_report.is_none());
    let _ = app.show_panel(Panel::Windows);
    let _ = app.show_panel(Panel::Windows);
    assert_eq!(app.panel, Some(Panel::DiagnosticWindows));
    let _ = app.update(Message::Dismiss);
    assert_eq!(app.panel, Some(Panel::Diagnostics));
    let _ = app.show_panel(Panel::Windows);
    let _ = app.update(Message::SelectWindow(42));
    assert_eq!(app.panel, Some(Panel::Diagnostics));
    assert_eq!(app.selected_window, Some(42));
    let _ = app.update(Message::Dismiss);
    assert!(app.panel.is_none() && !app.preview_busy);
    assert_eq!(app.page, Page::Stats);
}

#[test]
fn displayed_budget_matches_limits_and_ignores_disabled_fields() {
    let mut app = ShopBotApp::default();
    let _ = app.update(Message::MaxRefreshesChanged("10".into()));
    let _ = app.update(Message::MaxSkystonesChanged("14".into()));
    assert_eq!(app.build_stop_conditions().refresh_budget(3), 4);
    let _ = app.update(Message::MaxRefreshesChanged("0".into()));
    assert_eq!(app.build_stop_conditions().refresh_budget(3), 0);
    assert_eq!(app.build_stop_conditions().max_skystones, None);
}

/// 悬浮窗必须保持"深底浅字"，否则浅色主题下整窗文字不可见。
///
/// 这条测试存在的意义：`text_color` 看起来像冗余代码，容易被后来者"顺手清理"掉，
/// 而后果是悬浮窗彻底看不见字——一个只有截图才能发现的回归。
#[test]
fn overlay_style_keeps_text_readable() {
    let style = epic::overlay_style();

    let background = match style.background {
        Some(iced::Background::Color(color)) => color,
        other => panic!("悬浮窗必须有纯色背景，实际 {other:?}"),
    };
    let foreground = style
        .text_color
        .expect("悬浮窗必须显式指定文字色，否则浅色主题下深字深底、整窗看不见字");

    // 相对亮度（sRGB 系数）之差作为简易对比度指标。
    let luminance = |color: iced::Color| 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    let contrast = (luminance(foreground) - luminance(background)).abs();
    assert!(
        contrast > 0.4,
        "悬浮窗文字与背景对比度不足（{contrast:.2}），文字会看不清"
    );
}

/// 固定主题的文字色必须与背景形成足够对比。
#[test]
fn app_theme_palette_keeps_text_readable() {
    let luminance = |color: iced::Color| 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    let theme = epic::app_theme();
    let palette = theme.palette();
    let contrast = (luminance(palette.text) - luminance(palette.background)).abs();
    assert!(
        contrast > 0.4,
        "固定主题的文字与背景对比度不足（{contrast:.2}）"
    );
}

#[test]
fn park_requests_are_idempotent_and_shop_only() {
    let mut app = ShopBotApp {
        is_running: true,
        ..ShopBotApp::default()
    };
    app.shared.lock().unwrap().running = true;
    for (fake, forge, expected) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        app.fake_mode = fake;
        app.forge_mode = forge;
        let _ = app.update(Message::TogglePark);
        let _ = app.update(Message::TogglePark);
        assert_eq!(app.shared.lock().unwrap().park_requested, expected);
    }
    app.shared.lock().unwrap().parked = true;
    let _ = app.update(Message::TogglePark);
    assert!(!app.shared.lock().unwrap().park_requested);
}

#[test]
fn parked_blank_frame_cannot_reach_runner() {
    for value in [0, 128, 255] {
        let frame = ::image::RgbImage::from_pixel(320, 180, ::image::Rgb([value; 3]));
        assert!(runner::check_park_frame(frame).is_err());
    }
    let frame = ::image::RgbImage::from_fn(320, 180, |x, y| ::image::Rgb([x as u8, y as u8, 127]));
    assert!(runner::check_park_frame(frame).is_ok());
}

#[test]
fn tooltip_invalidation_does_not_flicker_responsive_controls() {
    use iced::advanced::renderer::Headless as _;
    use iced::advanced::widget::Tree;
    use iced::advanced::{Layout, Renderer as _, Shell, clipboard, layout, renderer};
    use iced::{Event, Point, Rectangle};
    use std::cell::Cell;
    use std::rc::Rc;

    let mut renderer = test_renderer();
    let builds = Rc::new(Cell::new(0usize));
    let builds_clone = Rc::clone(&builds);
    let mut root: Element<'_, Message> = responsive(move |_size| {
        builds_clone.set(builds_clone.get() + 1);
        row![
            action_button("确认", Message::Dismiss, ButtonKind::Primary)
                .width(100)
                .height(36),
            tip_element_delayed(
                container(text("悬停")).width(80).height(36),
                text("说明"),
                tooltip::Position::Bottom,
                Duration::ZERO,
            ),
        ]
        .spacing(12)
        .into()
    })
    .into();

    let viewport = Rectangle::with_size(Size::new(260., 80.));
    let limits = layout::Limits::new(Size::ZERO, viewport.size());
    let mut tree = Tree::new(root.as_widget());
    let mut node = root.as_widget_mut().layout(&mut tree, &renderer, &limits);
    assert_eq!(builds.get(), 1);

    let theme = epic::app_theme();
    let sample_button_pixel =
        |root: &Element<'_, Message>, tree: &Tree, node: &layout::Node, r: &mut iced::Renderer| {
            r.reset(viewport);
            root.as_widget().draw(
                tree,
                r,
                &theme,
                &renderer::Style::default(),
                Layout::new(node),
                iced::mouse::Cursor::Unavailable,
                &viewport,
            );
            let pixels = r.screenshot(Size::new(260, 80), 1., epic::BG);
            let idx = (6 * 260 + 6) * 4;
            [
                pixels[idx],
                pixels[idx + 1],
                pixels[idx + 2],
                pixels[idx + 3],
            ]
        };

    // 首帧 RedrawRequested 初始化按钮状态为 Active。
    let now = Instant::now();
    let mut messages = Vec::new();
    let mut shell = Shell::new(&mut messages);
    root.as_widget_mut().update(
        &mut tree,
        &Event::Window(window::Event::RedrawRequested(now)),
        Layout::new(&node),
        iced::mouse::Cursor::Unavailable,
        &renderer,
        &mut clipboard::Null,
        &mut shell,
        &viewport,
    );
    let active_pixel = sample_button_pixel(&root, &tree, &node, &mut renderer);

    // 悬停到右侧提示触发器，触发 shell.invalidate_layout()，模拟 UserInterface::update
    // 在 RedrawRequested 结束后立刻重跑 layout() 再 draw()（中间没有新一轮 RedrawRequested）。
    let hover = iced::mouse::Cursor::Available(Point::new(140., 18.));
    let mut shell = Shell::new(&mut messages);
    root.as_widget_mut().update(
        &mut tree,
        &Event::Window(window::Event::RedrawRequested(
            now + Duration::from_millis(16),
        )),
        Layout::new(&node),
        hover,
        &renderer,
        &mut clipboard::Null,
        &mut shell,
        &viewport,
    );
    assert!(
        shell.is_layout_invalid(),
        "tooltip trigger should invalidate layout"
    );
    node = root.as_widget_mut().layout(&mut tree, &renderer, &limits);
    assert_eq!(
        builds.get(),
        1,
        "same-size revalidate_layout must reuse responsive subtree instead of rebuilding"
    );
    let after_tooltip_pixel = sample_button_pixel(&root, &tree, &node, &mut renderer);
    assert_eq!(
        after_tooltip_pixel, active_pixel,
        "sibling button must not flash to Disabled colors when tooltip triggers"
    );

    // 容器真正改变尺寸时仍应重建子树。
    let resized = layout::Limits::new(Size::ZERO, Size::new(320., 80.));
    let _ = root.as_widget_mut().layout(&mut tree, &renderer, &resized);
    assert_eq!(builds.get(), 2);
}
