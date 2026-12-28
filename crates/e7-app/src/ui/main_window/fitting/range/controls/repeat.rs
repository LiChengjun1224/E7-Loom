//! 只为机制步进按钮安排长按重绘；普通点击仍由原按钮处理。
use super::Message;
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, window};
use std::time::{Duration, Instant};

type Key = (&'static str, &'static str);
const DELAY: Duration = Duration::from_secs(1);

struct Hold {
    key: Key,
    start: Instant,
    next: Instant,
}

struct Repeat {
    key: Key,
    content: Element<'static, Message>,
    action: Option<Message>,
}

pub(super) fn wrap(
    key: Key,
    content: Element<'static, Message>,
    action: Option<Message>,
) -> Element<'static, Message> {
    Element::new(Repeat {
        key,
        content,
        action,
    })
}

impl Widget<Message, Theme, Renderer> for Repeat {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Option<Hold>>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(None::<Hold>)
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }
    fn diff(&self, tree: &mut Tree) {
        let hold = tree.state.downcast_mut::<Option<Hold>>();
        if self.action.is_none() || hold.as_ref().is_some_and(|h| h.key != self.key) {
            *hold = None;
        }
        tree.children[0].diff(self.content.as_widget());
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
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
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let hold = tree.state.downcast_mut::<Option<Hold>>();
        let over = cursor.is_over(layout.bounds()) && cursor.is_over(*viewport);
        if !over
            || matches!(
                event,
                Event::Window(window::Event::Unfocused) | Event::Mouse(mouse::Event::CursorLeft)
            )
        {
            *hold = None;
        }
        // 长按已发过消息或指针曾离开时，只让原按钮清除按下态，避免松手再走一步。
        let cursor = if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        ) && !hold.take().is_some_and(|h| h.next == h.start + DELAY)
        {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        let captured = shell.is_event_captured();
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
        let Some(action) = &self.action else { return };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if over && !captured && shell.is_event_captured() =>
            {
                let start = Instant::now();
                *hold = Some(Hold {
                    key: self.key,
                    start,
                    next: start + DELAY,
                });
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                if let Some(h) = hold
                    && *now >= h.next
                {
                    shell.publish(action.clone());
                    // 每秒增加 4 次，最高 20 次/秒。卡顿恢复时不补发积压的步数。
                    let elapsed = (*now - h.start - DELAY).as_secs_f64();
                    h.next = *now + Duration::from_secs_f64(1. / (5. + 4. * elapsed).min(20.));
                }
            }
            _ => return,
        }
        if let Some(h) = hold {
            shell.request_redraw_at(window::RedrawRequest::At(h.next));
        }
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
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
}

#[cfg(test)]
mod tests {
    use super::super::{Edit, button, event};
    use super::*;
    use crate::ui::main_window::tests::test_renderer;
    use iced::{Point, advanced::clipboard, widget::text};

    fn make(enabled: bool) -> Element<'static, Message> {
        let action = enabled.then(|| event(Edit::TargetStat("100".into())));
        let child = button(text("+"))
            .width(24)
            .height(26)
            .on_press_maybe(action.clone());
        wrap(("目标攻击力", "+"), child.into(), action)
    }
    #[test]
    fn stepper_repeat_accelerates_and_stops_without_an_extra_click() {
        let renderer = test_renderer();
        let mut tree = Tree::new(make(true).as_widget());
        let over = mouse::Cursor::Available(Point::new(12., 13.));
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let frame = |t| Event::Window(window::Event::RedrawRequested(t));
        let mut send = |ev, cursor, enabled| {
            let mut widget = make(enabled);
            tree.diff(widget.as_widget());
            let size = Size::new(24., 26.);
            let node = widget.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, size),
            );
            let mut messages = Vec::new();
            widget.as_widget_mut().update(
                &mut tree,
                &ev,
                Layout::new(&node),
                cursor,
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut messages),
                &Rectangle::with_size(size),
            );
            (
                messages.len(),
                tree.state
                    .downcast_ref::<Option<Hold>>()
                    .as_ref()
                    .map(|h| h.next),
            )
        };
        assert_eq!(send(press.clone(), over, true).0, 0);
        assert_eq!(send(release.clone(), over, true), (1, None));
        let start = send(press.clone(), over, true).1.unwrap();
        assert_eq!(
            send(frame(start - Duration::from_millis(1)), over, true).0,
            0
        );
        assert_eq!(
            send(frame(start), over, true),
            (1, Some(start + Duration::from_millis(200)))
        );
        let fast = start + Duration::from_secs(5);
        assert_eq!(
            send(frame(fast), over, true),
            (1, Some(fast + Duration::from_millis(50)))
        );
        assert_eq!(send(release.clone(), over, true), (0, None));
        for (ev, cursor, enabled) in [
            (Event::Window(window::Event::Unfocused), over, true),
            (frame(fast), mouse::Cursor::Unavailable, true),
            (frame(fast), over, false),
        ] {
            send(press.clone(), over, true);
            assert_eq!(send(ev, cursor, enabled), (0, None));
            assert_eq!(send(frame(fast), over, true), (0, None));
            assert_eq!(send(release.clone(), over, true), (0, None));
        }
    }
}
