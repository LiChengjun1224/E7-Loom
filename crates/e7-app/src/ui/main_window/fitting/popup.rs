//! 图文下拉：触发器 + 锚定在触发器正下方（贴近底边时翻到上方）的浮层菜单。
//!
//! 内置下拉（`pick_list`）的选项只能渲染纯文字；需要「图标 + 文字」或多列网格时用这里
//! 的浮层：位置跟随触发器，点选项即选中并收起，点菜单外或触发器本身也收起。

use iced::advanced::widget::tree::{State as TreeState, Tag};
use iced::advanced::{
    Clipboard, Layout, Overlay, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer,
    widget::Tree,
};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// 触发器与菜单之间的间隙。
const GAP: f32 = 2.0;

#[derive(Default)]
struct State {
    is_open: bool,
    opening: u64,
    /// 在菜单里按下、还没松开：记录按下位置，区分「点击选项」与「拖动滚动条」。
    pressed_at: Option<Point>,
}

pub(super) struct Popup<'a, Message> {
    content: Element<'a, Message>,
    make_menu: Box<dyn Fn() -> Element<'a, Message> + 'a>,
    menu: Option<Element<'a, Message>>,
    menu_width: Option<f32>,
}

impl<'a, Message> Popup<'a, Message> {
    pub(super) fn new(
        content: impl Into<Element<'a, Message>>,
        make_menu: impl Fn() -> Element<'a, Message> + 'a,
    ) -> Self {
        Self {
            content: content.into(),
            make_menu: Box::new(make_menu),
            menu: None,
            menu_width: None,
        }
    }

    /// 菜单固定宽度；不给则跟触发器等宽。
    pub(super) fn menu_width(mut self, width: f32) -> Self {
        self.menu_width = Some(width);
        self
    }
}

impl<'a, Message: 'a> Widget<Message, iced::Theme, iced::Renderer> for Popup<'a, Message> {
    fn tag(&self) -> Tag {
        Tag::of::<State>()
    }

    fn state(&self) -> TreeState {
        TreeState::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget()), Tree::empty()]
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
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) && cursor.is_over(layout.bounds())
        {
            let state = tree.state.downcast_mut::<State>();
            state.is_open = true;
            state.opening = state.opening.wrapping_add(1);
            self.menu = None;
            state.pressed_at = None;
            shell.capture_event();
            shell.invalidate_layout();
            shell.request_redraw();
            return;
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
        if cursor.is_over(layout.bounds()) && cursor.is_over(*viewport) {
            mouse::Interaction::Pointer
        } else {
            self.content.as_widget().mouse_interaction(
                &tree.children[0],
                layout,
                cursor,
                viewport,
                renderer,
            )
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let state = tree.state.downcast_mut::<State>();
        if !state.is_open {
            return None;
        }
        // 收起时只构建触发器，打开后同一视图复用菜单和滚动状态。
        let menu = self.menu.get_or_insert_with(|| {
            let menu = super::motion::menu(state.opening, (self.make_menu)());
            tree.children[1].diff(menu.as_widget());
            menu
        });
        Some(overlay::Element::new(Box::new(Menu {
            menu,
            tree: &mut tree.children[1],
            state,
            trigger: layout.bounds() + translation,
            width: self.menu_width,
        })))
    }
}

struct Menu<'b, 'a, Message> {
    menu: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    state: &'b mut State,
    trigger: Rectangle,
    width: Option<f32>,
}

impl<Message> Menu<'_, '_, Message> {
    fn forward(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let bounds = layout.bounds();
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
}

impl<Message> Overlay<Message, iced::Theme, iced::Renderer> for Menu<'_, '_, Message> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let width = self.width.unwrap_or(self.trigger.width);
        let space_below = bounds.height - (self.trigger.y + self.trigger.height + GAP);
        let space_above = self.trigger.y - GAP;
        let room = space_below.max(space_above).max(40.0);
        let limits = layout::Limits::new(Size::ZERO, Size::new(bounds.width, bounds.height))
            .width(Length::Fixed(width))
            .max_height(room.min(360.0));

        let node = self
            .menu
            .as_widget_mut()
            .layout(&mut *self.tree, renderer, &limits);
        let size = node.size();

        let below = space_below >= size.height || space_below >= space_above;
        let left = self.trigger.center_x() - size.width / 2.0;
        let left = left.min((bounds.width - size.width).max(0.0)).max(0.0);
        let top = if below {
            self.trigger.y + self.trigger.height + GAP
        } else {
            self.trigger.y - GAP - size.height
        };
        node.move_to(Point::new(left, top.max(0.0)))
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let bounds = layout.bounds();
        let inside = cursor.is_over(bounds);
        match event {
            Event::Window(iced::window::Event::Unfocused) => {
                self.state.is_open = false;
                self.state.pressed_at = None;
                shell.invalidate_layout();
                shell.request_redraw();
            }
            Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                ..
            }) => {
                self.state.is_open = false;
                self.state.pressed_at = None;
                shell.capture_event();
                shell.invalidate_layout();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left | mouse::Button::Right | mouse::Button::Middle,
            )) => {
                if inside
                    && matches!(
                        event,
                        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                    )
                {
                    self.state.pressed_at = cursor.position();
                    self.forward(event, layout, cursor, renderer, clipboard, shell);
                } else {
                    // 点菜单外（含触发器本身）：收起，且不让底下的控件跟着响应。
                    self.state.is_open = false;
                    self.state.pressed_at = None;
                    shell.invalidate_layout();
                    shell.request_redraw();
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let Some(start) = self.state.pressed_at.take() else {
                    // 展开的那一下松开，落在菜单外，不算选中。
                    self.forward(event, layout, cursor, renderer, clipboard, shell);
                    return;
                };
                let dragged = cursor.position().is_some_and(|end| {
                    (end.x - start.x).abs() > 6.0 || (end.y - start.y).abs() > 6.0
                });
                if inside {
                    self.forward(event, layout, cursor, renderer, clipboard, shell);
                }
                if !dragged && (!inside || shell.is_event_captured()) {
                    self.state.is_open = false;
                    shell.invalidate_layout();
                }
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::WheelScrolled { .. }) if inside => {
                self.forward(event, layout, cursor, renderer, clipboard, shell);
                shell.capture_event();
            }
            _ => self.forward(event, layout, cursor, renderer, clipboard, shell),
        }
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
        // 只要光标落在菜单内就返回非 None（Idle），阻止 iced 把 cursor 透传给底层触发悬停或 Tooltip。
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
