//! 仅批量页使用的固定锚点悬停提示。水平居中目标区域，装备卡在悬停后构建。
use super::*;

pub(super) fn hint<'a>(
    content: impl Into<Element<'a, Message>>,
    label: impl Into<String>,
) -> Element<'a, Message> {
    let label = label.into();
    Element::new(TargetHint {
        content: content.into(),
        body: Box::new(move || {
            text(label.clone())
                .size(12)
                .wrapping(text::Wrapping::WordOrGlyph)
                .into()
        }),
        delay: epic::TIP_DETAIL,
    })
}

pub(super) fn preview<'a>(
    content: impl Into<Element<'a, Message>>,
    body: impl Fn() -> Element<'static, Message> + 'a,
) -> Element<'a, Message> {
    Element::new(TargetHint {
        content: content.into(),
        body: Box::new(body),
        delay: epic::TIP_PREVIEW,
    })
}

struct TargetHint<'a> {
    content: Element<'a, Message>,
    body: Box<dyn Fn() -> Element<'static, Message> + 'a>,
    delay: Duration,
}

#[derive(Default)]
struct Hover {
    hovered: bool,
    entered_at: Option<Instant>,
    visible: bool,
    last_bounds: Option<Rectangle>,
    // 渲染器在提交帧时才读取字形，不能让段落随临时 overlay 提前释放。
    body: Option<Tree>,
}

impl Widget<Message, iced::Theme, iced::Renderer> for TargetHint<'_> {
    fn tag(&self) -> Tag {
        Tag::of::<Hover>()
    }
    fn state(&self) -> TreeState {
        TreeState::new(Hover::default())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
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
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        let clear = matches!(
            event,
            iced::Event::Window(window::Event::Unfocused | window::Event::Resized(..))
                | iced::Event::Mouse(
                    mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }
                )
        );
        let bounds = layout.bounds();
        let moved = state_moved(tree.state.downcast_ref::<Hover>().last_bounds, bounds);
        let hovered = !clear && cursor.is_over(bounds) && cursor.is_over(*viewport);
        let state = tree.state.downcast_mut::<Hover>();
        if moved && (state.visible || state.entered_at.is_some()) {
            let was_visible = state.visible;
            state.entered_at = None;
            state.visible = false;
            state.body = None;
            if was_visible {
                // 必须失效布局，让 UserInterface 丢弃旧位置的 overlay 缓存。
                shell.invalidate_layout();
                shell.request_redraw();
            }
        }
        state.last_bounds = Some(bounds);
        if hovered != state.hovered {
            state.hovered = hovered;
            if !hovered {
                let was_visible = state.visible;
                state.entered_at = None;
                state.visible = false;
                state.body = None;
                if was_visible {
                    shell.invalidate_layout();
                    shell.request_redraw();
                }
            } else if self.delay.is_zero() {
                state.visible = true;
                shell.invalidate_layout();
                shell.request_redraw();
            } else {
                // 等待下一帧获取统一时钟 `now`，避免混合系统时钟与事件时钟。
                state.entered_at = None;
                shell.request_redraw();
            }
        }
        if state.hovered
            && !state.visible
            && let iced::Event::Window(window::Event::RedrawRequested(now)) = event
        {
            let entered = *state.entered_at.get_or_insert(*now);
            let deadline = entered + self.delay;
            if *now >= deadline {
                state.visible = true;
                shell.invalidate_layout();
                shell.request_redraw();
            } else {
                shell.request_redraw_at(deadline);
            }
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
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let state = tree.state.downcast_mut::<Hover>();
        // scrollable::overlay 传入的 viewport 已是屏幕坐标，必须先平移 bounds 再求交。
        let screen_bounds = layout.bounds() + translation;
        if !state.visible || !viewport.intersects(&screen_bounds) {
            return self.content.as_widget_mut().overlay(
                &mut tree.children[0],
                layout,
                renderer,
                viewport,
                translation,
            );
        }
        let body: Element<'static, Message> = container((self.body)())
            .padding(11)
            .style(|theme| container::Style {
                background: Some(epic::SURFACE_HI.into()),
                border: iced::Border {
                    color: epic::BORDER_HI,
                    width: 1.,
                    radius: 10.into(),
                },
                ..epic::well_style(theme)
            })
            .into();
        let tree = state.body.get_or_insert_with(|| Tree::new(&body));
        tree.diff(&body);
        let visible = screen_bounds
            .intersection(viewport)
            .unwrap_or(screen_bounds);
        Some(overlay::Element::new(Box::new(Bubble {
            target: visible,
            tree,
            body,
        })))
    }
}

struct Bubble<'a> {
    target: Rectangle,
    tree: &'a mut Tree,
    body: Element<'static, Message>,
}

fn state_moved(previous: Option<Rectangle>, current: Rectangle) -> bool {
    previous.is_some_and(|prev| {
        (prev.x - current.x).abs() > 0.5
            || (prev.y - current.y).abs() > 0.5
            || (prev.width - current.width).abs() > 0.5
            || (prev.height - current.height).abs() > 0.5
    })
}

fn origin(target: Rectangle, size: Size, bounds: Size) -> Point {
    const GAP: f32 = 8.;
    const MARGIN: f32 = 8.;
    let above = target.y - size.height - GAP;
    let y = if above >= MARGIN {
        above
    } else {
        target.y + target.height + GAP
    };
    Point::new(
        (target.center_x() - size.width / 2.)
            .clamp(MARGIN, (bounds.width - size.width - MARGIN).max(MARGIN))
            .round(),
        y.clamp(MARGIN, (bounds.height - size.height - MARGIN).max(MARGIN))
            .round(),
    )
}

impl Overlay<Message, iced::Theme, iced::Renderer> for Bubble<'_> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(
            Size::ZERO,
            Size::new((bounds.width - 16.).max(0.), (bounds.height - 16.).max(0.)),
        );
        let node = self
            .body
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let pos = origin(self.target, node.size(), bounds);
        node.move_to(pos)
    }
    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
    ) {
        let bounds = layout.bounds().expand(1.0);
        renderer.with_layer(bounds, |renderer| {
            self.body.as_widget().draw(
                self.tree,
                renderer,
                theme,
                style,
                layout,
                mouse::Cursor::Unavailable,
                &bounds,
            );
        });
    }
}

#[test]
fn batch_target_center_and_edges() {
    let pos = |x, y, w, h| {
        origin(
            Rectangle::new(Point::new(x, y), Size::new(w, h)),
            Size::new(500., 100.),
            Size::new(1000., 600.),
        )
    };
    assert_eq!(pos(510., 250., 100., 36.), Point::new(310., 142.));
    assert_eq!(pos(0., 20., 80., 36.), Point::new(8., 64.));
    assert_eq!(pos(920., 560., 80., 36.), Point::new(492., 452.));
}

#[test]
fn target_hint_waits_for_scene_delay_and_clears_on_leave() {
    let renderer = crate::ui::main_window::tests::test_renderer();
    let viewport = Rectangle::with_size(Size::new(240., 80.));
    let mut widget = hint(container(text("99%")).width(60).height(24), "差 1%");
    let mut tree = Tree::new(widget.as_widget());
    let node = widget.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, viewport.size()),
    );
    let inside = mouse::Cursor::Available(node.bounds().center());
    let step = |w: &mut Element<'_, Message>, t: &mut Tree, ev, cursor| {
        let mut msgs = Vec::new();
        let mut shell = Shell::new(&mut msgs);
        w.as_widget_mut().update(
            t,
            &ev,
            Layout::new(&node),
            cursor,
            &renderer,
            &mut iced::advanced::clipboard::Null,
            &mut shell,
            &viewport,
        );
        let invalidated = shell.is_layout_invalid();
        let visible = w
            .as_widget_mut()
            .overlay(t, Layout::new(&node), &renderer, &viewport, Vector::ZERO)
            .is_some();
        (visible, invalidated)
    };
    let start = Instant::now();
    let frame = |at| iced::Event::Window(window::Event::RedrawRequested(at));
    assert_eq!(
        step(&mut widget, &mut tree, frame(start), inside),
        (false, false)
    );
    assert_eq!(
        step(
            &mut widget,
            &mut tree,
            frame(start + Duration::from_millis(200)),
            inside
        ),
        (false, false)
    );
    assert_eq!(
        step(
            &mut widget,
            &mut tree,
            frame(start + epic::TIP_DETAIL),
            inside
        ),
        (true, true)
    );
    assert_eq!(
        step(
            &mut widget,
            &mut tree,
            iced::Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0., y: -1. },
            }),
            inside
        ),
        (false, true)
    );
    assert_eq!(
        step(
            &mut widget,
            &mut tree,
            frame(start + epic::TIP_DETAIL + Duration::from_millis(20)),
            inside
        ),
        (false, false)
    );
    assert_eq!(
        step(
            &mut widget,
            &mut tree,
            frame(start + epic::TIP_DETAIL * 2 + Duration::from_millis(20)),
            inside
        ),
        (true, true)
    );
    assert_eq!(
        step(
            &mut widget,
            &mut tree,
            frame(start + epic::TIP_DETAIL * 2 + Duration::from_millis(40)),
            mouse::Cursor::Unavailable
        ),
        (false, true)
    );
}

#[test]
fn target_hint_translates_bounds_before_viewport_intersection() {
    let renderer = crate::ui::main_window::tests::test_renderer();
    let mut widget = hint(container(text("6 / 2")).width(60).height(24), "差 1%");
    let mut tree = Tree::new(widget.as_widget());
    let content_vp = Rectangle::new(Point::new(0., 600.), Size::new(400., 400.));
    let node = widget
        .as_widget_mut()
        .layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(60., 24.)),
        )
        .move_to(Point::new(100., 800.));
    let cursor = mouse::Cursor::Available(Point::new(130., 812.));
    let start = Instant::now();
    for at in [start, start + epic::TIP_DETAIL] {
        let mut msgs = Vec::new();
        let mut shell = Shell::new(&mut msgs);
        widget.as_widget_mut().update(
            &mut tree,
            &iced::Event::Window(window::Event::RedrawRequested(at)),
            Layout::new(&node),
            cursor,
            &renderer,
            &mut iced::advanced::clipboard::Null,
            &mut shell,
            &content_vp,
        );
    }
    let screen_vp = Rectangle::new(Point::new(0., 140.), Size::new(400., 400.));
    let mut overlay = overlay::Nested::new(
        widget
            .as_widget_mut()
            .overlay(
                &mut tree,
                Layout::new(&node),
                &renderer,
                &screen_vp,
                Vector::new(0., -600.),
            )
            .expect("scrolled-in target must still display its overlay"),
    );
    let laid_out = overlay.layout(&renderer, Size::new(400., 600.));
    // target sits at screen y=200 (800 - 600), so bubble renders above y=200.
    assert!(laid_out.bounds().y + laid_out.bounds().height <= 200.);
}
