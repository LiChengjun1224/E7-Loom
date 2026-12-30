use super::*;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
// 显式导入消歧：prelude 的 `column!` 与 glob 导入的同名宏会打架。
use iced::widget::column;
use iced::{Event, Rectangle, Vector};

/// 按容器可用尺寸构建子树的自适应容器。
///
/// 与 `iced::widget::Responsive` 的区别：同一视图内若可用尺寸未变，`layout()` 直接复用已构建的
/// 子树，避免悬停提示/浮层触发 `shell.invalidate_layout()` 时重建全部子按钮、输入框和开关，
/// 导致它们在尚未收到新一轮 `RedrawRequested` 前按 `Status::Disabled` 闪成灰态。
pub(super) struct Responsive<'a, Message> {
    view: Box<dyn Fn(Size) -> Element<'a, Message> + 'a>,
    width: Length,
    height: Length,
    content: Element<'a, Message>,
    last_size: Option<Size>,
}

pub(super) fn responsive<'a, Message: 'a>(
    view: impl Fn(Size) -> Element<'a, Message> + 'a,
) -> Responsive<'a, Message> {
    Responsive {
        view: Box::new(view),
        width: Length::Fill,
        height: Length::Fill,
        content: Space::new().into(),
        last_size: None,
    }
}

impl<Message> Responsive<'_, Message> {
    pub(super) fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub(super) fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Responsive<'_, Message> {
    fn diff(&self, _tree: &mut Tree) {}

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let limits = limits.width(self.width).height(self.height);
        let size = limits.max();
        if self.last_size != Some(size) || tree.children.is_empty() {
            self.content = (self.view)(size);
            tree.diff_children(std::slice::from_ref(&self.content));
            self.last_size = Some(size);
        }
        let node =
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &limits.loose());
        let resolved = limits.resolve(self.width, self.height, node.size());
        layout::Node::with_children(resolved, vec![node])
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
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.children().next().unwrap(),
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
            layout.children().next().unwrap(),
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
            layout.children().next().unwrap(),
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
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            layout.children().next().unwrap(),
            renderer,
            operation,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.children().next().unwrap(),
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'a> From<Responsive<'a, Message>> for Element<'a, Message> {
    fn from(responsive: Responsive<'a, Message>) -> Self {
        Self::new(responsive)
    }
}

// ---------------------------------------------------------------------------
// 小组件
// ---------------------------------------------------------------------------

pub(super) fn tip<'a>(
    content: impl Into<Element<'a, Message>>,
    hint: impl Into<String>,
    position: tooltip::Position,
) -> Element<'a, Message> {
    tip_element_delayed(
        content,
        container(
            text(hint.into())
                .size(12)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        )
        .max_width(420),
        position,
        epic::TIP_HELP,
    )
}

pub(super) fn tip_element_delayed<'a>(
    content: impl Into<Element<'a, Message>>,
    hint: impl Into<Element<'a, Message>>,
    position: tooltip::Position,
    delay: Duration,
) -> Element<'a, Message> {
    tooltip(content, hint, position)
        .delay(delay)
        .padding(6)
        .gap(4)
        .snap_within_viewport(true)
        .style(epic::well_style)
        .into()
}

pub(super) const RESOURCE_ICON_PX: u32 = 40;
/// 战利品卡（神秘奖牌 / 圣约书签）图标的显示边长。
pub(super) const LOOT_ICON_PX: u32 = 56;
/// 侧栏品牌图标。
pub(super) const BRAND_ICON_PX: u32 = 34;

/// 界面用图，与识别模板无关，内嵌进 exe。
pub(super) struct UiAssets {
    pub(super) mystic: image::Handle,
    pub(super) covenant: image::Handle,
    pub(super) gold: image::Handle,
    pub(super) skystone: image::Handle,
    pub(super) friendship: image::Handle,
    pub(super) lobby: image::Handle,
    pub(super) brand: image::Handle,
}

impl UiAssets {
    pub(super) fn embedded() -> Self {
        Self {
            mystic: embedded_image(
                include_bytes!("../../../../../assets/ui/mystic_medal.png"),
                "mystic_medal.png",
                LOOT_ICON_PX,
            ),
            covenant: embedded_image(
                include_bytes!("../../../../../assets/ui/covenant_bookmark.png"),
                "covenant_bookmark.png",
                LOOT_ICON_PX,
            ),
            gold: embedded_image(
                include_bytes!("../../../../../assets/ui/gold.png"),
                "gold.png",
                RESOURCE_ICON_PX,
            ),
            skystone: embedded_image(
                include_bytes!("../../../../../assets/ui/skystone.png"),
                "skystone.png",
                RESOURCE_ICON_PX,
            ),
            lobby: embedded_image(
                include_bytes!("../../../../../assets/ui/lobby_night_bg.png"),
                "lobby_night_bg.png",
                640,
            ),
            friendship: embedded_image(
                include_bytes!("../../../../../assets/ui/friendship.png"),
                "friendship.png",
                RESOURCE_ICON_PX,
            ),
            brand: embedded_image(
                include_bytes!("../../../../../assets/ui/app_icon.png"),
                "app_icon.png",
                BRAND_ICON_PX,
            ),
        }
    }
}

/// 启动时解码内嵌 PNG，并**预缩放**到显示尺寸的 2 倍，交给 iced 原始 RGBA。
///
/// - 不用 `Handle::from_bytes`：它把解码推迟到渲染器，而 iced 这边故意没编图片解码器；
/// - 预缩放：tiny-skia 每次重绘都要把源图实时缩到显示尺寸（双线性、逐像素），
///   源图越大越慢、缩小倍数越大锯齿越重。2 倍余量兼顾 200% 缩放屏的清晰度。
///   缩放保持纵横比（长边对齐），绝不拉伸。
pub(super) fn embedded_image(bytes: &[u8], name: &str, display_px: u32) -> image::Handle {
    let decoded = ::image::load_from_memory(bytes)
        .unwrap_or_else(|error| panic!("无法解码内嵌 UI 图片 {name}: {error}"))
        .into_rgba8();
    let target = display_px * 2;
    let (width, height) = decoded.dimensions();
    let long = width.max(height);
    let decoded = if long > target {
        let scale = target as f32 / long as f32;
        ::image::imageops::resize(
            &decoded,
            ((width as f32 * scale).round() as u32).max(1),
            ((height as f32 * scale).round() as u32).max(1),
            ::image::imageops::FilterType::Lanczos3,
        )
    } else {
        decoded
    };
    let (width, height) = decoded.dimensions();
    image::Handle::from_rgba(width, height, decoded.into_raw())
}

pub(super) fn title_font() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Bold,
        ..iced::Font::DEFAULT
    }
}

pub(super) fn glyph(code: char, size: f32) -> iced::widget::Text<'static> {
    text(code.to_string())
        .font(iced::Font::with_name("lucide"))
        .size(size)
}

pub(super) fn icon_action(
    code: char,
    label: &'static str,
    message: Message,
    kind: ButtonKind,
) -> motion::Action<'static> {
    button(
        row![glyph(code, 16.0), text(label).size(13).font(title_font())]
            .spacing(8)
            .align_y(iced::Alignment::Center),
    )
    .padding([9, 13])
    .on_press(message)
    .style(move |_, status| epic::button_style(kind, status))
}

pub(super) fn separator() -> Element<'static, Message> {
    container(Space::new().width(Length::Fill).height(1))
        .style(epic::divider_style)
        .into()
}

pub(super) fn action_button(
    label: &str,
    message: Message,
    kind: ButtonKind,
) -> motion::Action<'static> {
    action_button_sized(label, message, kind, 12.0, [7, 14])
}

/// 可指定字号与内边距的按钮（大卡片里按比例放大用）。
pub(super) fn action_button_sized(
    label: &str,
    message: Message,
    kind: ButtonKind,
    size: f32,
    padding: [u16; 2],
) -> motion::Action<'static> {
    button(
        text(label.to_owned())
            .size(size)
            .align_x(iced::alignment::Horizontal::Center),
    )
    .on_press(message)
    .padding(padding)
    .style(move |_, status| epic::button_style(kind, status))
}

/// 弹层右上角的关闭按钮：同色粗体 X 图标。
pub(super) fn close_button(kind: ButtonKind) -> motion::Action<'static> {
    button(glyph('\u{e1b2}', 18.0).font(iced::Font {
        weight: iced::font::Weight::Bold,
        ..iced::Font::with_name("lucide")
    }))
    .padding([6, 8])
    .on_press(Message::Dismiss)
    .style(move |_, status| epic::button_style(kind, status))
}

/// 实心圆点（状态指示）。
pub(super) fn dot(color: iced::Color, size: f32) -> Element<'static, Message> {
    container(Space::new().width(size).height(size))
        .style(move |_| epic::dot_style(color))
        .into()
}

/// 胶囊标签。
///
/// `Wrapping::None` 是必须的：徽标是短中文（「模拟」/「真实」），一旦被父级压窄，
/// 默认的按词换行会把它逐字拆成竖排（「模\n拟」），看起来像个错位的方块。
/// 宁可它溢出，也不要变形。
pub(super) fn pill(label: &str, accent: iced::Color) -> Element<'static, Message> {
    container(
        text(label.to_owned())
            .size(11)
            .wrapping(iced::advanced::text::Wrapping::None),
    )
    .padding([2, 10])
    .style(move |_| epic::pill_style(accent))
    .into()
}

/// 侧栏分组标题：小号灰字 + 可选的右侧说明。
pub(super) fn section_label(title: &str, hint: Option<&str>) -> Element<'static, Message> {
    row![
        text(title.to_owned())
            .font(title_font())
            .size(12)
            .color(epic::MUTED),
        Space::new().width(Length::Fill),
        text(hint.unwrap_or_default().to_owned())
            .size(10)
            .color(epic::SUBTLE),
    ]
    .padding([0, 2])
    .align_y(iced::Alignment::Center)
    .into()
}

pub(super) fn panel_body<'a>(
    title: &'a str,
    subtitle: String,
    placeholder: &'a str,
    filter: &'a str,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    let mut search = row![motion::input(
        text_input(placeholder, filter)
            .id("panel-search")
            .on_input(Message::FilterPanel)
            .style(epic::input_style)
            .padding(10)
            .size(14)
            .width(Length::Fill)
    ),]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    if !filter.is_empty() {
        search = search.push(action_button(
            "清空",
            Message::FilterPanel(String::new()),
            ButtonKind::Ghost,
        ));
    }
    panel_frame(title, subtitle, column![search, body].spacing(14).into())
}

pub(super) fn panel_frame<'a>(
    title: &'a str,
    subtitle: String,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    container(
        column![
            row![
                column![
                    text(title).font(title_font()).size(20).color(epic::TEXT),
                    text(subtitle).size(12).color(epic::MUTED),
                ]
                .spacing(2),
                Space::new().width(Length::Fill),
                close_button(ButtonKind::Ghost),
            ]
            .align_y(iced::Alignment::Center),
            body,
        ]
        .spacing(16)
        .padding([20, 22]),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(epic::group_style)
    .into()
}

/// `1h 02m 03s` / `02m 03s`。
pub(super) fn format_duration(duration: Duration) -> String {
    let secs = duration.as_secs();
    let (h, m, s) = (secs / 3600, (secs / 60) % 60, secs % 60);
    if h > 0 {
        format!("{h}h {m:02}m {s:02}s")
    } else {
        format!("{m:02}m {s:02}s")
    }
}

pub(super) fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut result = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            result.push(',');
        }
        result.push(digit);
    }
    result
}

pub(super) fn log_category(message: &str) -> &'static str {
    if message.contains("错误") || message.contains("失败") {
        "错误"
    } else if message.contains("购买") || message.contains("奖牌") || message.contains("书签")
    {
        "购买"
    } else if message.contains("刷新") {
        "刷新"
    } else {
        "状态"
    }
}

pub(super) fn category_color(category: &str) -> iced::Color {
    match category {
        "购买" => epic::GOLD,
        "刷新" => epic::BLUE,
        "错误" => epic::RED,
        _ => epic::MUTED,
    }
}

/// 一行日志：时间 · 彩色类别 · 内容。不再给每行套边框容器——
/// 几百个带边框的圆角矩形是软渲染下滚动卡顿的来源之一。
pub(super) fn log_entry<'a>(line: &'a LogLine) -> Element<'a, Message> {
    let category = log_category(&line.message);
    row![
        text(line.stamp.as_ref())
            .size(11)
            .color(epic::SUBTLE)
            .width(Length::Fixed(60.0)),
        text(category)
            .size(11)
            .color(category_color(category))
            .width(Length::Fixed(32.0)),
        text(line.message.as_ref())
            .size(12)
            .color(epic::TEXT)
            .width(Length::Fill),
    ]
    .width(Length::Fill)
    .spacing(10)
    .padding([4, 8])
    .align_y(iced::Alignment::Center)
    .into()
}

pub(super) fn labeled_input<'a>(
    label: &'a str,
    value: &'a str,
    on_change: impl Fn(String) -> Message + 'a,
    enabled: bool,
) -> Element<'a, Message> {
    row![
        text(label).size(12).color(epic::MUTED).width(Length::Fill),
        motion::input(
            text_input("不限", value)
                .on_input_maybe(enabled.then_some(on_change))
                .size(13)
                .padding([6, 10])
                .style(epic::input_style)
                .width(Length::Fixed(110.0))
        ),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .into()
}

pub(super) fn overlay_metric(
    label: &str,
    value: String,
    accent: iced::Color,
) -> Element<'static, Message> {
    container(
        column![
            motion::change(
                &value,
                0,
                text(value.clone())
                    .font(title_font())
                    .size(18)
                    .color(accent)
            ),
            text(label.to_owned()).size(10).color(epic::MUTED),
        ]
        .align_x(iced::Alignment::Center),
    )
    .padding([5, 0])
    .center_x(Length::Fill)
    .style(epic::group_style)
    .into()
}

/// Build the title-bar icon from the same embedded artwork used by the portable build.
///
/// Keeping this in the Rust binary avoids a working-directory dependency when the app is
/// launched from a shortcut or from the release ZIP.
pub(super) fn app_icon() -> Option<window::Icon> {
    let decoded =
        ::image::load_from_memory(include_bytes!("../../../../../assets/ui/app_icon.png"))
            .ok()?
            .into_rgba8();
    let width = decoded.width();
    let height = decoded.height();
    window::icon::from_rgba(decoded.into_raw(), width, height).ok()
}
