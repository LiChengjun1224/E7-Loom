//! iced 控件保留原来的尺寸、事件和样式，在转成 Element 时接入统一动效。

use super::{Effect, Message, Theme};
use iced::widget;
use iced::{Element, Length, Padding, Pixels};
use std::time::Duration;

pub mod button {
    pub use iced::widget::button::{Status, Style};
}

pub struct Action<'a>(widget::Button<'a, Message>);

pub fn button<'a>(content: impl Into<Element<'a, Message>>) -> Action<'a> {
    Action(widget::button(content))
}

impl<'a> Action<'a> {
    pub fn width(self, width: impl Into<Length>) -> Self {
        Self(self.0.width(width))
    }

    pub fn height(self, height: impl Into<Length>) -> Self {
        Self(self.0.height(height))
    }

    pub fn padding(self, padding: impl Into<Padding>) -> Self {
        Self(self.0.padding(padding))
    }

    pub fn on_press(self, message: Message) -> Self {
        Self(self.0.on_press(message))
    }

    pub fn on_press_maybe(self, message: Option<Message>) -> Self {
        Self(self.0.on_press_maybe(message))
    }

    pub fn style(self, style: impl Fn(&Theme, button::Status) -> button::Style + 'a) -> Self {
        Self(self.0.style(style))
    }
}

impl<'a> From<Action<'a>> for Element<'a, Message> {
    fn from(button: Action<'a>) -> Self {
        Effect::Button.wrap(button.0)
    }
}

pub mod tooltip {
    pub use iced::widget::tooltip::Position;
}

pub struct Hint<'a> {
    inner: widget::Tooltip<'a, Message>,
    position: tooltip::Position,
    keep_on_press: bool,
}

pub fn tooltip<'a>(
    content: impl Into<Element<'a, Message>>,
    body: impl Into<Element<'a, Message>>,
    position: tooltip::Position,
) -> Hint<'a> {
    Hint {
        inner: widget::tooltip(content, body, position),
        position,
        keep_on_press: false,
    }
}

impl<'a> Hint<'a> {
    pub fn gap(mut self, gap: impl Into<Pixels>) -> Self {
        self.inner = self.inner.gap(gap);
        self
    }

    pub fn padding(mut self, padding: impl Into<Pixels>) -> Self {
        self.inner = self.inner.padding(padding);
        self
    }

    pub fn delay(mut self, delay: Duration) -> Self {
        self.inner = self.inner.delay(delay);
        self
    }

    pub fn snap_within_viewport(mut self, snap: bool) -> Self {
        self.inner = self.inner.snap_within_viewport(snap);
        self
    }

    pub fn style(mut self, style: impl Fn(&Theme) -> widget::container::Style + 'a) -> Self {
        self.inner = self.inner.style(style);
        self
    }

    /// 点击控件后保留悬浮提示，适用于就地切换状态/形态的按钮。
    pub fn keep_on_press(mut self, keep: bool) -> Self {
        self.keep_on_press = keep;
        self
    }
}

impl<'a> From<Hint<'a>> for Element<'a, Message> {
    fn from(hint: Hint<'a>) -> Self {
        Effect::Hint(hint.position, hint.keep_on_press).wrap(hint.inner)
    }
}
