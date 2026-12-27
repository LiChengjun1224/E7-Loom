//! 局部动效。控件树保留上一帧，业务数据按点击立即更新。
//! 只在 RedrawRequested 上采样；运行快照、搜索和鼠标移动重建 view 时不重播。

mod controls;
#[cfg(test)]
mod tests;

pub(super) use crate::ui::ease_out;

use super::{Message, epic};
pub(super) use controls::{Action, button, tooltip};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer,
};
use iced::widget::{self, Toggler};
use iced::{
    Element, Event, Length, Rectangle, Renderer, Size, Theme, Transformation, Vector, window,
};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

fn key(value: impl Hash) -> u64 {
    let mut hash = DefaultHasher::new();
    value.hash(&mut hash);
    hash.finish()
}

pub(super) fn notice_slot(card: Element<'_, Message>) -> Element<'_, Message> {
    Effect::NoticeSlot.wrap(card)
}

pub(super) fn tabs<'a>(
    selected: usize,
    row: iced::widget::Row<'a, Message>,
) -> Element<'a, Message> {
    Effect::Tabs(selected).wrap(row)
}

pub(super) fn slide<'a>(
    _index: usize,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    content.into()
}

/// 数据更新时保持阅读位置，不逐行闪动。
pub(super) fn change<'a>(
    _value: impl Hash,
    _order: usize,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    content.into()
}

/// 只弹动同一项目内变化的标记，虚拟列表复用行时直接显示新项目的最终状态。
pub(super) fn mark<'a>(
    item: impl Hash,
    value: impl Hash,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Effect::Mark(key(item), key(value)).wrap(content)
}

pub(super) fn dialog<'a>(
    id: impl Hash,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Effect::Dialog(key(id)).wrap(content)
}

pub(super) fn menu<'a, M: 'a>(id: impl Hash, content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Effect::Menu(key(id)).wrap(content)
}

pub(super) fn backdrop<'a>(dismiss: Option<Message>) -> Element<'a, Message> {
    use iced::widget::{Space, mouse_area, opaque};
    let space = Space::new().width(Length::Fill).height(Length::Fill);
    match dismiss {
        Some(message) => Effect::Shade(true).wrap(opaque(mouse_area(space).on_press(message))),
        None => Effect::Shade(false).wrap(space),
    }
}

pub(super) fn input<'a>(field: widget::TextInput<'a, Message>) -> Element<'a, Message> {
    Effect::Input.wrap(field)
}

pub(super) fn slider<'a>(control: widget::Slider<'a, u8, Message>) -> Element<'a, Message> {
    Effect::Slider.wrap(control)
}

pub(super) fn progress(value: f32, height: f32) -> Element<'static, Message> {
    let track = widget::progress_bar(0.0..=1.0, 0.0)
        .girth(height)
        .style(|_| epic::progress_style(epic::GOLD));
    Effect::Progress(value.clamp(0., 1.)).wrap(track)
}

pub(super) fn toggle<'a>(on: bool, switch: Toggler<'a, Message>) -> Element<'a, Message> {
    Effect::Toggle(on).wrap(switch.style(|theme, status| {
        let mut style = epic::toggler_style(theme, status);
        // 标签、轨道和交互交给 iced，只绘制移动中的滑块。
        style.foreground = iced::Color::TRANSPARENT.into();
        style
    }))
}

/// 绝对时间驱动的通知和网格补位。只在原有布局内更新位置或绘制内容。
pub(super) struct Frame<'a, M = Message> {
    pub offset: Vector,
    pub scale: f32,
    pub interactive: bool,
    pub redraw: window::RedrawRequest,
    pub replacement: Option<Element<'a, M>>,
}

enum Timeline<'a, M> {
    Transform(Box<dyn FnMut(Instant) -> Frame<'a, M> + 'a>),
    Countdown(Box<dyn Fn(Instant) -> f32 + 'a>),
}

pub(super) fn animate<'a>(
    content: Element<'a, Message>,
    sample: impl FnMut(Instant) -> Frame<'a> + 'a,
) -> Element<'a, Message> {
    Element::new(Motion {
        effect: Effect::Positioned(Vector::ZERO, 1., true),
        content,
        timeline: Some(Timeline::Transform(Box::new(sample))),
    })
}

/// 父卡片负责请求重绘，细条只读取同一帧的时间，不另启定时器。
pub(super) fn countdown<'a>(
    track: impl Into<Element<'a, Message>>,
    color: iced::Color,
    remaining: impl Fn(Instant) -> f32 + 'a,
) -> Element<'a, Message> {
    Element::new(Motion {
        effect: Effect::Countdown(remaining(Instant::now()), color),
        content: track.into(),
        timeline: Some(Timeline::Countdown(Box::new(remaining))),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Effect {
    NoticeSlot,
    Tabs(usize),
    Countdown(f32, iced::Color),
    Mark(u64, u64),
    Dialog(u64),
    Menu(u64),
    Shade(bool),
    Button,
    Input,
    Slider,
    Hint(tooltip::Position, bool),
    Progress(f32),
    Toggle(bool),
    Positioned(Vector, f32, bool),
}

impl Effect {
    fn wrap<'a, M: 'a>(self, content: impl Into<Element<'a, M>>) -> Element<'a, M> {
        Element::new(Motion {
            effect: self,
            content: content.into(),
            timeline: None,
        })
    }

    fn duration_ms(self, target: f32) -> f32 {
        match self {
            Self::NoticeSlot => 174.,
            Self::Tabs(_) => 192.,
            Self::Countdown(..) => 0.,
            Self::Dialog(_) => 160.,
            Self::Menu(_) => 136.,
            Self::Toggle(_) | Self::Mark(..) => crate::ui::SWITCH_MS,
            Self::Shade(true) => 160.,
            Self::Shade(false) => 116.,
            Self::Button if target > 0. => 72.,
            Self::Button => 246.,
            Self::Slider | Self::Input => 140.,
            Self::Hint(..) => 118.,
            Self::Progress(_) => 210.,
            Self::Positioned(..) => 0.,
        }
    }

    fn target(self) -> f32 {
        match self {
            Self::Tabs(index) => index as f32,
            Self::Progress(value) | Self::Countdown(value, _) => value,
            Self::Toggle(on) | Self::Shade(on) => f32::from(on),
            _ => 0.,
        }
    }

    fn interactive(self) -> bool {
        !matches!(self, Self::Positioned(_, _, false))
    }
}

/// 收尾轻微越过终点再归位。只用于有弹性的物件；文字和平移轨道保持单调。
fn settle(t: f32) -> f32 {
    let rest = 1. - t;
    1. - rest * rest * (1.95 * rest - 0.95)
}

#[derive(Clone, Copy)]
struct State {
    effect: Effect,
    started: Option<Instant>,
    from: f32,
    to: f32,
    progress: f32,
    hint_dismissed: bool,
    slot_y: Option<f32>,
    initial_stretch: f32,
}

impl State {
    fn new(effect: Effect) -> Self {
        let target = effect.target();
        let mut state = Self {
            effect,
            started: None,
            from: target,
            to: target,
            progress: 1.,
            hint_dismissed: false,
            slot_y: None,
            initial_stretch: 0.,
        };
        match effect {
            Effect::Dialog(_) | Effect::Menu(_) => state.start(1., 0.),
            Effect::Shade(true) => state.start(0., 1.),
            _ => {}
        }
        state
    }

    fn start(&mut self, from: f32, to: f32) {
        self.from = from;
        self.to = to;
        self.started = None;
        self.progress = if from == to { 1. } else { 0. };
    }

    fn tab_stretch(&self) -> f32 {
        let t = self.progress;
        let pulse = 4. * t * (1. - t);
        self.initial_stretch * (1. - t) * (1. - t)
            + 22. * (self.to - self.from).abs().min(1.) * pulse * pulse
    }

    fn retarget(&mut self, effect: Effect) {
        let previous = self.effect;
        if previous == effect {
            return;
        }
        let value = self.value();
        self.effect = effect;
        match (previous, effect) {
            (Effect::Mark(old, _), Effect::Mark(new, _)) if old == new => self.start(1., 0.),
            (Effect::Tabs(_), Effect::Tabs(_)) => {
                self.initial_stretch = self.tab_stretch();
                self.start(value, effect.target());
            }
            (Effect::Progress(_), Effect::Progress(_))
            | (Effect::Toggle(_), Effect::Toggle(_))
            | (Effect::Shade(_), Effect::Shade(_)) => self.start(value, effect.target()),
            _ => *self = Self::new(effect),
        }
    }

    fn advance(&mut self, now: Instant) -> bool {
        if self.progress >= 1. {
            return false;
        }
        let start = *self.started.get_or_insert(now);
        let elapsed = now.saturating_duration_since(start).as_secs_f32() * 1000.;
        self.progress = (elapsed / self.effect.duration_ms(self.to)).clamp(0., 1.);
        self.progress < 1.
    }

    fn value(&self) -> f32 {
        if self.progress >= 1. {
            return self.to;
        }
        let t = self.progress;
        let amount = match self.effect {
            Effect::Tabs(_) | Effect::Toggle(_) | Effect::Shade(false) => t * t * (3. - 2. * t),
            // 位移、遮罩和浮层共用缓出，末端速度和加速度都归零。
            Effect::Dialog(_)
            | Effect::Menu(_)
            | Effect::Hint(..)
            | Effect::Shade(true)
            | Effect::NoticeSlot => {
                let rest = 1. - t;
                1. - rest * rest * rest * (1. + 2. * t)
            }
            Effect::Mark(..) => settle(t),
            Effect::Button if self.to == 0. => {
                // 松手只越过原位一次，峰值约为按压幅度的 16%。
                let rest = 1. - t;
                1. - rest * rest * (3.3 * rest - 2.3)
            }
            _ => ease_out(t),
        };
        self.from + (self.to - self.from) * amount
    }

    fn pose(&self, bounds: Rectangle) -> Option<Pose> {
        let (offset, scale) = match self.effect {
            Effect::Positioned(offset, scale, _) => (offset, scale),
            Effect::Button => {
                // 按压围绕中心，不移动命中区；大行不缩放文字。
                let extent = bounds.width.max(bounds.height).max(1.);
                let squeeze = if extent > 320. {
                    0.
                } else {
                    (3.6 / extent).min(0.045)
                };
                (Vector::ZERO, 1. - squeeze * self.value())
            }
            _ if self.progress >= 1. => return None,
            Effect::NoticeSlot => (Vector::new(0., self.value()), 1.),
            Effect::Mark(..) => (Vector::ZERO, 1. - 0.045 * self.value()),
            Effect::Dialog(_) => (Vector::new(0., 4. * self.value()), 1.),
            Effect::Menu(_) => (Vector::new(0., -3. * self.value()), 1.),
            _ => return None,
        };
        if scale == 1. && offset == Vector::ZERO {
            return None;
        }
        let center = bounds.center();
        Some(Pose {
            offset,
            scale,
            origin: Vector::new(center.x, center.y) * (1. - scale) + offset,
        })
    }

    fn local(
        &self,
        bounds: Rectangle,
        cursor: mouse::Cursor,
        viewport: Rectangle,
    ) -> (mouse::Cursor, Rectangle) {
        // 按压和图标回弹不收缩热区。
        if matches!(self.effect, Effect::Button | Effect::Mark(..)) {
            return (cursor, viewport);
        }
        match self.pose(bounds) {
            Some(pose) => pose.local(cursor, viewport),
            None => (cursor, viewport),
        }
    }

    fn feedback(
        &mut self,
        event: &Event,
        over: bool,
        enabled: bool,
        focused: bool,
        captured: bool,
    ) -> bool {
        let target = match self.effect {
            Effect::Input if focused => 1.,
            Effect::Input => {
                if over && enabled {
                    0.3
                } else {
                    0.
                }
            }
            Effect::Button => match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                | Event::Touch(iced::touch::Event::FingerPressed { .. })
                    if captured && over && enabled =>
                {
                    1.
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                | Event::Touch(iced::touch::Event::FingerLifted { .. })
                | Event::Touch(iced::touch::Event::FingerLost { .. })
                | Event::Window(window::Event::Unfocused) => 0.,
                _ if !over || !enabled => 0.,
                _ => return false,
            },
            Effect::Slider => match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                | Event::Touch(iced::touch::Event::FingerPressed { .. })
                    if captured && over && enabled =>
                {
                    2.
                }
                Event::Window(window::Event::Unfocused)
                | Event::Touch(iced::touch::Event::FingerLost { .. }) => 0.,
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                | Event::Touch(iced::touch::Event::FingerLifted { .. }) => {
                    f32::from(over && enabled)
                }
                _ if self.to > 1. && over && enabled => return false,
                _ => f32::from(over && enabled),
            },
            _ => return false,
        };
        if self.to == target {
            return false;
        }
        let mut from = self.value();
        if target > 0. && self.effect == Effect::Button {
            // 按下和释放可能落在同一刷新周期，先给出可见的压缩再平滑回弹。
            from = from.max(0.42);
        }
        self.start(from, target);
        true
    }

    fn draw_accent(&self, renderer: &mut Renderer, layout: Layout<'_>) {
        if matches!(
            self.effect,
            Effect::Positioned(..)
                | Effect::NoticeSlot
                | Effect::Mark(..)
                | Effect::Dialog(_)
                | Effect::Menu(_)
                | Effect::Hint(..)
        ) {
            return;
        }
        let value = match self.effect {
            Effect::Countdown(value, _) => value,
            _ => self.value(),
        };
        if value <= 0. && !matches!(self.effect, Effect::Tabs(_) | Effect::Toggle(_)) {
            return;
        }
        let (bounds, color, radius) = match self.effect {
            Effect::Tabs(_) => {
                let Some(last) = layout.children().len().checked_sub(1) else {
                    return;
                };
                let value = value.clamp(0., last as f32);
                let left = layout.child(value.floor() as usize).bounds();
                let right = layout.child(value.ceil() as usize).bounds();
                let t = value.fract();
                let center = left.center_x() + (right.center_x() - left.center_x()) * t;
                // 跨过中间标签也只伸缩一次，反向时从当前宽度续接。
                let width = ((left.width + (right.width - left.width) * t) * 0.40).min(84.)
                    + self.tab_stretch();
                let bounds = Rectangle {
                    x: center - width / 2.,
                    y: layout.bounds().y + layout.bounds().height - 3.,
                    width,
                    height: 2.,
                };
                (bounds, epic::GOLD, 1.)
            }
            Effect::Toggle(_) => {
                let track = layout.child(0).bounds();
                let padding = (track.height * 0.1).round();
                let size = track.height - 2. * padding;
                if size <= 0. {
                    return;
                }
                let stretch = 4. * value * (1. - value);
                let width = size * (1. + 0.22 * stretch);
                let height = size * size / width;
                let bounds = Rectangle {
                    x: track.x + padding + (track.width - width - 2. * padding) * value,
                    y: track.center_y() - height / 2.,
                    width,
                    height,
                };
                (
                    bounds,
                    epic::over(epic::TEXT.scale_alpha(value), epic::MUTED),
                    height / 2.,
                )
            }
            Effect::Countdown(fraction, color) if fraction > 0. => {
                let mut bar = layout.bounds();
                bar.width *= fraction;
                (bar, color, bar.height.min(bar.width) / 2.)
            }
            Effect::Progress(_) if value > 0. => {
                let mut bar = layout.bounds();
                bar.width *= value;
                (bar, epic::GOLD, bar.height / 2.)
            }
            Effect::Input if value > 0. => {
                let area = layout.bounds();
                let width = ((area.width - 12.) * value.min(1.)).max(0.);
                let bar = Rectangle {
                    x: area.center_x() - width / 2.,
                    y: area.y + area.height - 2.,
                    width,
                    height: 2.,
                };
                (bar, epic::GOLD.scale_alpha(0.76 * value.min(1.)), 1.)
            }
            Effect::Shade(_) if value > 0. => (
                layout.bounds(),
                iced::Color::BLACK.scale_alpha(0.60 * value),
                0.,
            ),
            _ => return,
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: iced::Border::default().rounded(radius),
                snap: false,
                ..Default::default()
            },
            color,
        );
    }
}

/// 仅在实际平移或缩放时构造矩阵。逆变换直接由等比缩放与平移求出。
#[derive(Clone, Copy)]
struct Pose {
    offset: Vector,
    scale: f32,
    origin: Vector,
}

impl Pose {
    fn transform(self) -> Transformation {
        let shift = Transformation::translate(self.origin.x, self.origin.y);
        if self.scale == 1. {
            shift
        } else {
            shift * Transformation::scale(self.scale)
        }
    }

    fn local(self, cursor: mouse::Cursor, viewport: Rectangle) -> (mouse::Cursor, Rectangle) {
        if self.scale == 1. {
            return (cursor - self.origin, viewport - self.origin);
        }
        let inverse = Transformation::scale(1. / self.scale)
            * Transformation::translate(-self.origin.x, -self.origin.y);
        (cursor * inverse, viewport * inverse)
    }
}

struct Motion<'a, M> {
    effect: Effect,
    content: Element<'a, M>,
    timeline: Option<Timeline<'a, M>>,
}

impl<M> Widget<M, Theme, Renderer> for Motion<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::new(self.effect))
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.state.downcast_mut::<State>().retarget(self.effect);
        tree.children[0].diff(self.content.as_widget());
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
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
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let child = &mut tree.children[0];
        let bounds = layout.bounds();
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            if self.effect == Effect::NoticeSlot {
                // 同一张通知保留上次的实际位置；只在上方卡片回收时补位。
                if let Some(old) = state.slot_y.replace(bounds.y) {
                    if old > bounds.y {
                        state.start(old - bounds.y + state.value(), 0.);
                    } else if old < bounds.y {
                        state.start(0., 0.);
                    }
                }
            }
            if let Some(Timeline::Countdown(remaining)) = &self.timeline {
                if let Effect::Countdown(value, _) = &mut state.effect {
                    *value = remaining(*now);
                }
            } else if let Some(Timeline::Transform(sample)) = &mut self.timeline {
                let frame = sample(*now);
                self.effect = Effect::Positioned(frame.offset, frame.scale, frame.interactive);
                state.effect = self.effect;
                if let Some(content) = frame.replacement {
                    self.content = content;
                    child.diff(self.content.as_widget());
                }
                if bounds.intersects(viewport) || (bounds + frame.offset).intersects(viewport) {
                    shell.request_redraw_at(frame.redraw);
                }
                if frame.redraw == window::RedrawRequest::Wait {
                    self.timeline = None;
                }
            } else if state.advance(*now) && bounds.intersects(viewport) {
                shell.request_redraw();
            }
        }
        if !self.effect.interactive() {
            return;
        }
        let content = self.content.as_widget_mut();
        let (cursor, viewport) = state.local(bounds, cursor, *viewport);
        let already_captured = shell.is_event_captured();
        content.update(
            child, event, layout, cursor, renderer, clipboard, shell, &viewport,
        );

        // 静止按钮无需在每个动画帧重新查询子控件的鼠标状态。
        if self.effect == Effect::Button
            && state.to == 0.
            && !matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                    | Event::Touch(iced::touch::Event::FingerPressed { .. })
            )
        {
            return;
        }
        if matches!(self.effect, Effect::Button | Effect::Input | Effect::Slider) {
            let over = cursor.is_over(bounds) && cursor.is_over(viewport);
            let enabled = over
                && !matches!(
                    content.mouse_interaction(child, layout, cursor, &viewport, renderer),
                    mouse::Interaction::None
                        | mouse::Interaction::Idle
                        | mouse::Interaction::NotAllowed
                );
            let focused = self.effect == Effect::Input
                && child
                    .state
                    .downcast_ref::<widget::text_input::State<
                        <Renderer as iced::advanced::text::Renderer>::Paragraph,
                    >>()
                    .is_focused();
            if state.feedback(
                event,
                over,
                enabled,
                focused,
                !already_captured && shell.is_event_captured(),
            ) {
                shell.request_redraw();
            }
        }
        if let Effect::Hint(_, keep_on_press) = self.effect {
            if !cursor.is_over(bounds) || !cursor.is_over(viewport) {
                state.hint_dismissed = false;
            } else if !keep_on_press
                && matches!(
                    event,
                    Event::Mouse(mouse::Event::ButtonPressed(_))
                        | Event::Touch(iced::touch::Event::FingerPressed { .. })
                )
            {
                // 仅在提示已显现时收回，避免未触发的提示闪现或被永久压制。
                if state.to > 0. || state.value() > 0. {
                    state.hint_dismissed = true;
                    state.start(state.value().max(0.65), 0.);
                    shell.request_redraw();
                }
            } else if shell.is_layout_invalid() && !state.hint_dismissed {
                shell.request_redraw();
            }
        }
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
        let state = tree.state.downcast_ref::<State>();
        let content = self.content.as_widget();
        let child = &tree.children[0];
        let Some(pose) = state.pose(layout.bounds()) else {
            content.draw(child, renderer, theme, style, layout, cursor, viewport);
            state.draw_accent(renderer, layout);
            return;
        };
        {
            let (cursor, local_viewport) =
                if matches!(self.effect, Effect::Button | Effect::Mark(..)) {
                    (cursor, *viewport)
                } else {
                    pose.local(cursor, *viewport)
                };
            renderer.with_transformation(pose.transform(), |renderer| {
                content.draw(
                    child,
                    renderer,
                    theme,
                    style,
                    layout,
                    cursor,
                    &local_viewport,
                );
                state.draw_accent(renderer, layout);
            });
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
        if !self.effect.interactive() {
            return mouse::Interaction::None;
        }
        let (cursor, viewport) =
            tree.state
                .downcast_ref::<State>()
                .local(layout.bounds(), cursor, *viewport);
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            &viewport,
            renderer,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        if !self.effect.interactive() {
            return None;
        }
        let state = tree.state.downcast_mut::<State>();
        if state.hint_dismissed && state.progress >= 1. {
            return None;
        }
        let offset = if let Effect::Hint(position, _) = self.effect {
            use tooltip::Position;
            let distance = 3. * (1. - state.value());
            match position {
                Position::Top => Vector::new(0., distance),
                Position::Bottom => Vector::new(0., -distance),
                Position::Left => Vector::new(distance, 0.),
                Position::Right => Vector::new(-distance, 0.),
                Position::FollowCursor => Vector::ZERO,
            }
        } else {
            state
                .pose(layout.bounds())
                .map_or(Vector::ZERO, |pose| pose.offset)
        };
        let layer = self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation + offset,
        );
        if matches!(self.effect, Effect::Hint(position, _) if position != tooltip::Position::FollowCursor)
        {
            if layer.is_some() && state.to == 0. && !state.hint_dismissed {
                state.start(0., 1.);
            } else if layer.is_none() && state.to != 0. && !state.hint_dismissed {
                state.start(0., 0.);
            }
        }
        layer
    }
}
