use super::super::tests::test_renderer;
use super::*;
use iced::advanced::{clipboard, renderer};
use iced::mouse::{Button, Cursor, Event as Mouse};
use iced::widget::{Space, text};
use iced::window::RedrawRequest::{self, NextFrame, Wait};
use std::time::Duration;

fn frame(now: Instant) -> Event {
    Event::Window(window::Event::RedrawRequested(now))
}

fn update(
    element: &mut Element<'_, Message>,
    tree: &mut Tree,
    renderer: &Renderer,
    event: Event,
    cursor: Cursor,
    viewport: Rectangle,
) -> (RedrawRequest, Vec<Message>) {
    let node = element.as_widget_mut().layout(
        tree,
        renderer,
        &layout::Limits::new(Size::ZERO, Size::new(240., 64.)),
    );
    let mut messages = Vec::new();
    let mut shell = Shell::new(&mut messages);
    element.as_widget_mut().update(
        tree,
        &event,
        Layout::new(&node),
        cursor,
        renderer,
        &mut clipboard::Null,
        &mut shell,
        &viewport,
    );
    (shell.redraw_request(), messages)
}

#[test]
fn rapid_retarget_and_recycled_rows_settle_without_extra_frames() {
    let now = Instant::now();
    let later = now + Duration::from_millis(60);
    for (start, end) in [
        (Effect::Toggle(false), Effect::Toggle(true)),
        (Effect::Progress(0.), Effect::Progress(1.)),
        (Effect::Tabs(0), Effect::Tabs(1)),
        (Effect::Shade(false), Effect::Shade(true)),
    ] {
        let mut state = State::new(start);
        state.retarget(end);
        assert!(state.advance(now));
        assert!(state.advance(later));
        let shown = state.value();
        assert!(shown > 0. && shown < 1.);
        state.retarget(start);
        assert_eq!(state.value(), shown);
        assert!(state.advance(later));
        assert!(!state.advance(later + Duration::from_secs(1)));
        assert_eq!(state.value(), 0.);
        assert!(!state.advance(later + Duration::from_secs(2)));
    }
    let mut mark = State::new(Effect::Mark(1, 0));
    mark.retarget(Effect::Mark(1, 1));
    assert!(mark.advance(now));
    mark.retarget(Effect::Mark(2, 0));
    assert!(!mark.advance(later));

    let mut tabs = State::new(Effect::Tabs(0));
    tabs.retarget(Effect::Tabs(2));
    tabs.advance(now);
    tabs.advance(now + Duration::from_millis(96));
    assert_eq!(tabs.value(), 1.);
    assert_eq!(tabs.tab_stretch(), 22.);
    tabs.retarget(Effect::Tabs(0));
    assert_eq!(tabs.tab_stretch(), 22.);
}

#[test]
fn press_rebounds_once_without_hover_animation() {
    let now = Instant::now();
    let bounds = Rectangle::with_size(Size::new(120., 160.));
    let mut state = State::new(Effect::Button);
    assert!(!state.feedback(&frame(now), true, true, false));
    let press = Event::Mouse(Mouse::ButtonPressed(Button::Left));
    let release = Event::Mouse(Mouse::ButtonReleased(Button::Left));
    assert!(state.feedback(&press, true, true, true));
    assert!(state.advance(now));
    assert!(!state.advance(now + Duration::from_millis(72)));
    let down = state.pose(bounds).unwrap();
    assert_eq!(down.offset, Vector::ZERO);
    assert!((0.97..1.).contains(&down.scale));
    assert!(state.feedback(&release, true, true, true));
    let start = now + Duration::from_millis(80);
    assert!(state.advance(start));
    assert_eq!(state.pose(bounds).unwrap().scale, down.scale);
    assert!(state.advance(start + Duration::from_millis(130)));
    let peak = state.pose(bounds).unwrap().scale;
    assert!(peak > 1. && peak < 1.005);
    assert!(!state.advance(start + Duration::from_millis(250)));
    assert!(state.pose(bounds).is_none());
}

#[test]
fn controls_redraw_only_during_visible_transitions_and_keep_clicks() {
    let renderer = test_renderer();
    let now = Instant::now();
    let over = Cursor::Available(iced::Point::new(8., 8.));
    let viewport = Rectangle::with_size(Size::new(240., 64.));
    let mut control: Element<'_, Message> = button(text("OK"))
        .width(80)
        .height(32)
        .on_press(Message::Dismiss)
        .into();
    let mut tree = Tree::new(control.as_widget());
    let press = Event::Mouse(Mouse::ButtonPressed(Button::Left));
    let release = Event::Mouse(Mouse::ButtonReleased(Button::Left));
    assert_eq!(
        update(
            &mut control,
            &mut tree,
            &renderer,
            press.clone(),
            over,
            viewport
        )
        .0,
        NextFrame
    );
    let state = tree.state.downcast_ref::<State>();
    assert!(state.pose(viewport).unwrap().scale < 1.);
    let (_, messages) = update(&mut control, &mut tree, &renderer, release, over, viewport);
    assert!(matches!(messages.as_slice(), [Message::Dismiss]));
    assert_eq!(
        update(
            &mut control,
            &mut tree,
            &renderer,
            frame(now),
            over,
            viewport
        )
        .0,
        NextFrame
    );
    assert_eq!(
        update(
            &mut control,
            &mut tree,
            &renderer,
            frame(now + Duration::from_secs(1)),
            over,
            viewport
        )
        .0,
        Wait
    );
    assert!(tree.state.downcast_ref::<State>().pose(viewport).is_none());

    let mut input = input(widget::text_input("", "").on_input(Message::FilterPanel));
    let mut tree = Tree::new(input.as_widget());
    let (redraw, _) = update(&mut input, &mut tree, &renderer, press, over, viewport);
    assert_eq!(redraw, Wait);

    let mut control = toggle(
        false,
        widget::toggler(false).on_toggle(Message::ToggleFakeMode),
    );
    let mut tree = Tree::new(control.as_widget());
    control = toggle(
        true,
        widget::toggler(true).on_toggle(Message::ToggleFakeMode),
    );
    tree.diff(control.as_widget());
    let outside = viewport + Vector::new(0., 120.);
    assert_eq!(
        update(
            &mut control,
            &mut tree,
            &renderer,
            frame(now),
            Cursor::Unavailable,
            outside
        )
        .0,
        Wait
    );
    assert_eq!(
        update(
            &mut control,
            &mut tree,
            &renderer,
            frame(now + Duration::from_millis(40)),
            Cursor::Unavailable,
            viewport
        )
        .0,
        NextFrame
    );
    assert_eq!(
        update(
            &mut control,
            &mut tree,
            &renderer,
            frame(now + Duration::from_secs(1)),
            Cursor::Unavailable,
            viewport
        )
        .0,
        Wait
    );
}

#[test]
fn transforms_follow_the_hit_area_and_tab_count_can_shrink() {
    let state = State::new(Effect::Positioned(Vector::new(47., -6.), 0.72, true));
    let viewport = Rectangle::with_size(Size::new(240., 64.));
    let pose = state.pose(viewport).unwrap();
    let point = iced::Point::new(10., 10.);
    let mouse = Cursor::Available(point * pose.transform());
    let (local, visible) = state.local(viewport, mouse, viewport * pose.transform());
    assert!(point.distance(local.position().unwrap()) < 0.001);
    assert!((visible.width - viewport.width).abs() < 0.001);

    let mut renderer = test_renderer();
    renderer.reset(viewport);
    let mut tabs = tabs(9, widget::row![Space::new().width(32).height(20)]);
    let mut tree = Tree::new(tabs.as_widget());
    let layout = tabs.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, viewport.size()),
    );
    tabs.as_widget().draw(
        &tree,
        &mut renderer,
        &Theme::Dark,
        &renderer::Style::default(),
        Layout::new(&layout),
        Cursor::Unavailable,
        &viewport,
    );
}

#[test]
fn hint_motion_only_invalidates_layout_when_overlay_changes() {
    let renderer = test_renderer();
    let viewport = Rectangle::with_size(Size::new(240., 64.));
    let mut hint: Element<'_, Message> = tooltip(
        Space::new().width(80).height(28),
        text("hint"),
        tooltip::Position::Bottom,
    )
    .into();
    let mut tree = Tree::new(&hint);
    let node = hint.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, viewport.size()),
    );
    let cursor = Cursor::Available(node.bounds().center());
    let mut step = |event| {
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        hint.as_widget_mut().update(
            &mut tree,
            &event,
            Layout::new(&node),
            cursor,
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &viewport,
        );
        let visible = hint
            .as_widget_mut()
            .overlay(
                &mut tree,
                Layout::new(&node),
                &renderer,
                &viewport,
                Vector::ZERO,
            )
            .is_some();
        (shell.is_layout_invalid(), shell.redraw_request(), visible)
    };
    let now = Instant::now();
    let at = |ms| frame(now + Duration::from_millis(ms));
    assert_eq!(step(at(0)), (true, NextFrame, true));
    for ms in [0, 60, 120] {
        assert_eq!(step(at(ms)), (false, NextFrame, true));
    }
    assert_eq!(step(at(140)), (false, Wait, true));
    assert_eq!(
        step(Event::Mouse(Mouse::ButtonPressed(Button::Left))),
        (false, NextFrame, true)
    );
    for ms in [160, 220] {
        assert_eq!(step(at(ms)), (false, NextFrame, true));
    }
    assert_eq!(step(at(300)), (true, Wait, false));
    assert_eq!(step(at(320)), (false, Wait, false));
}

#[test]
fn click_animates_hint_retraction_and_dispatches_the_button_once() {
    let renderer = test_renderer();
    let viewport = Rectangle::with_size(Size::new(240., 64.));
    let mut hint: Element<'_, Message> = tooltip(
        button("OK").width(80).height(28).on_press(Message::Dismiss),
        text("hint"),
        tooltip::Position::Bottom,
    )
    .into();
    let mut tree = Tree::new(hint.as_widget());
    let node = hint.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, viewport.size()),
    );
    let cursor = Cursor::Available(node.bounds().center());
    let mut check = |event, cursor, visible| {
        let (_, messages) = update(&mut hint, &mut tree, &renderer, event, cursor, viewport);
        let overlay = hint.as_widget_mut().overlay(
            &mut tree,
            Layout::new(&node),
            &renderer,
            &viewport,
            Vector::ZERO,
        );
        assert_eq!(overlay.is_some(), visible);
        messages
    };
    let now = Instant::now();
    check(frame(now), cursor, true);
    check(frame(now + Duration::from_millis(16)), cursor, true);
    check(frame(now + Duration::from_millis(32)), cursor, true);
    check(
        Event::Mouse(Mouse::ButtonPressed(Button::Left)),
        cursor,
        true,
    );
    let messages = check(
        Event::Mouse(Mouse::ButtonReleased(Button::Left)),
        cursor,
        true,
    );
    assert!(matches!(messages.as_slice(), [Message::Dismiss]));
    check(frame(now + Duration::from_millis(60)), cursor, true);
    check(frame(now + Duration::from_millis(300)), cursor, false);
    check(
        frame(now + Duration::from_secs(2)),
        Cursor::Unavailable,
        false,
    );
    check(frame(now + Duration::from_secs(3)), cursor, true);
}

#[test]
fn keep_on_press_hint_stays_visible_and_closed_hint_does_not_suppress_on_click() {
    let renderer = test_renderer();
    let viewport = Rectangle::with_size(Size::new(240., 64.));
    let make = |keep: bool, delay: Duration| -> Element<'_, Message> {
        tooltip(
            button("Skill")
                .width(80)
                .height(28)
                .on_press(Message::Dismiss),
            text("hint"),
            tooltip::Position::Bottom,
        )
        .delay(delay)
        .keep_on_press(keep)
        .into()
    };

    // 1. keep_on_press: clicking while open never dismisses or retracts the tooltip.
    let mut hint = make(true, Duration::ZERO);
    let mut tree = Tree::new(hint.as_widget());
    let node = hint.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, viewport.size()),
    );
    let cursor = Cursor::Available(node.bounds().center());
    let now = Instant::now();
    update(
        &mut hint,
        &mut tree,
        &renderer,
        frame(now),
        cursor,
        viewport,
    );
    assert!(
        hint.as_widget_mut()
            .overlay(
                &mut tree,
                Layout::new(&node),
                &renderer,
                &viewport,
                Vector::ZERO
            )
            .is_some()
    );
    let (_, messages) = update(
        &mut hint,
        &mut tree,
        &renderer,
        Event::Mouse(Mouse::ButtonPressed(Button::Left)),
        cursor,
        viewport,
    );
    assert!(messages.is_empty());
    let (_, messages) = update(
        &mut hint,
        &mut tree,
        &renderer,
        Event::Mouse(Mouse::ButtonReleased(Button::Left)),
        cursor,
        viewport,
    );
    assert!(matches!(messages.as_slice(), [Message::Dismiss]));
    update(
        &mut hint,
        &mut tree,
        &renderer,
        frame(now + Duration::from_millis(300)),
        cursor,
        viewport,
    );
    assert!(!tree.state.downcast_ref::<State>().hint_dismissed);
    assert!(
        hint.as_widget_mut()
            .overlay(
                &mut tree,
                Layout::new(&node),
                &renderer,
                &viewport,
                Vector::ZERO
            )
            .is_some()
    );

    // 2. Normal hint clicked BEFORE opening: must not start a phantom retract or suppress it.
    let mut delayed = make(false, Duration::from_secs(10));
    let mut tree = Tree::new(delayed.as_widget());
    let node = delayed.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, viewport.size()),
    );
    update(
        &mut delayed,
        &mut tree,
        &renderer,
        frame(now),
        cursor,
        viewport,
    );
    assert!(
        delayed
            .as_widget_mut()
            .overlay(
                &mut tree,
                Layout::new(&node),
                &renderer,
                &viewport,
                Vector::ZERO
            )
            .is_none()
    );
    update(
        &mut delayed,
        &mut tree,
        &renderer,
        Event::Mouse(Mouse::ButtonPressed(Button::Left)),
        cursor,
        viewport,
    );
    let state = tree.state.downcast_ref::<State>();
    assert!(!state.hint_dismissed);
    assert_eq!(state.value(), 0.);
}

#[test]
fn non_interactive_motion_keeps_child_buttons_active_while_blocking_clicks() {
    use iced::advanced::renderer::Headless as _;
    let mut renderer = test_renderer();
    let viewport = Rectangle::with_size(Size::new(140., 56.));
    let make_btn = || {
        button(text("确认"))
            .width(100)
            .height(36)
            .on_press(Message::Dismiss)
            .style(|_, status| epic::button_style(epic::ButtonKind::Primary, status))
    };

    let mut plain: Element<'_, Message> = make_btn().into();
    let mut plain_tree = Tree::new(plain.as_widget());
    let limits = layout::Limits::new(Size::ZERO, viewport.size());
    let plain_node = plain
        .as_widget_mut()
        .layout(&mut plain_tree, &renderer, &limits);
    let now = Instant::now();
    let _ = update(
        &mut plain,
        &mut plain_tree,
        &renderer,
        frame(now),
        Cursor::Unavailable,
        viewport,
    );
    let theme = epic::app_theme();
    renderer.reset(viewport);
    plain.as_widget().draw(
        &plain_tree,
        &mut renderer,
        &theme,
        &renderer::Style::default(),
        Layout::new(&plain_node),
        Cursor::Unavailable,
        &viewport,
    );
    let expected = renderer.screenshot(Size::new(140, 56), 1., epic::BG);

    let mut sliding = animate(make_btn().into(), |_| Frame {
        offset: Vector::ZERO,
        scale: 1.,
        interactive: false,
        redraw: NextFrame,
        replacement: None,
    });
    let mut sliding_tree = Tree::new(sliding.as_widget());
    let sliding_node = sliding
        .as_widget_mut()
        .layout(&mut sliding_tree, &renderer, &limits);
    let over = Cursor::Available(iced::Point::new(20., 18.));
    let _ = update(
        &mut sliding,
        &mut sliding_tree,
        &renderer,
        frame(now),
        over,
        viewport,
    );
    let (_, messages) = update(
        &mut sliding,
        &mut sliding_tree,
        &renderer,
        Event::Mouse(Mouse::ButtonPressed(Button::Left)),
        over,
        viewport,
    );
    assert!(messages.is_empty());
    let (_, messages) = update(
        &mut sliding,
        &mut sliding_tree,
        &renderer,
        Event::Mouse(Mouse::ButtonReleased(Button::Left)),
        over,
        viewport,
    );
    assert!(messages.is_empty());

    renderer.reset(viewport);
    sliding.as_widget().draw(
        &sliding_tree,
        &mut renderer,
        &theme,
        &renderer::Style::default(),
        Layout::new(&sliding_node),
        over,
        &viewport,
    );
    let actual = renderer.screenshot(Size::new(140, 56), 1., epic::BG);
    let idx = (6 * 140 + 6) * 4;
    assert_eq!(
        &actual[idx..idx + 4],
        &expected[idx..idx + 4],
        "non-interactive animating button should keep Active style instead of Disabled"
    );
}

#[test]
fn rapid_hint_click_never_jumps_forward_or_restarts_exit() {
    let renderer = test_renderer();
    let viewport = Rectangle::with_size(Size::new(240., 64.));
    let cursor = Cursor::Available(iced::Point::new(10., 10.));
    let mut hint: Element<'_, Message> = tooltip(
        Space::new().width(80).height(28),
        text("提示"),
        tooltip::Position::Bottom,
    )
    .into();
    let mut tree = Tree::new(hint.as_widget());
    let state = tree.state.downcast_mut::<State>();
    state.start(0., 1.);
    state.progress = 0.1;
    let before = state.value();
    assert!(before > 0. && before < 0.65);
    for n in 0..2 {
        let progress = tree.state.downcast_ref::<State>().progress;
        update(
            &mut hint,
            &mut tree,
            &renderer,
            Event::Mouse(Mouse::ButtonPressed(Button::Left)),
            cursor,
            viewport,
        );
        let state = tree.state.downcast_mut::<State>();
        assert!(state.hint_dismissed && state.value() <= before);
        if n == 1 {
            assert_eq!(state.progress, progress);
        }
        state.progress = 0.5;
    }
}
