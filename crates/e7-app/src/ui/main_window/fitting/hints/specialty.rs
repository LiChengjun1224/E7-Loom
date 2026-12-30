//! 满强化转职树提示。与技能详情共用状态图标，正文按技能和触发条件分组。
use super::*;
use gear::specialty::SpecialtyChange;
use iced::advanced::{Layout, Widget, layout, mouse, renderer, widget::Tree};
use iced::widget::{column, rich_text, span};
use iced::{Point, Rectangle};

pub(super) const WIDTH: u32 = 508;
const SLOT_WIDTH: u32 = 48;
const SLOT_GAP: u32 = 6;
const ART_SIZE: u32 = 23;
const HEADER_GAP: u32 = 14;
const STAT_GAP: u32 = 12;
const ELEMENT_TOKENS: [(&str, &str); 5] = [
    ("火焰属性", "fire"),
    ("寒气属性", "ice"),
    ("自然属性", "wind"),
    ("光明属性", "light"),
    ("黑暗属性", "dark"),
];

fn find_element(source: &'static str) -> Option<(usize, &'static str, &'static str)> {
    ELEMENT_TOKENS
        .iter()
        .filter_map(|&(token, key)| source.find(token).map(|pos| (pos, token, key)))
        .min_by_key(|&(pos, _, _)| pos)
}

fn element_icon(key: &str) -> Option<Item> {
    portrait_element(key).map(|img| img.width(ICON_SIZE).height(ICON_SIZE).into())
}

fn push_text(
    mut group: iced::widget::Row<'static, Message>,
    mut tail: &'static str,
) -> iced::widget::Row<'static, Message> {
    while let Some((pos, token, key)) = find_element(tail) {
        if pos > 0 {
            group = group.push(numbers(&tail[..pos]));
        }
        let after = &tail[pos + token.len()..];
        if let Some(icon) = element_icon(key) {
            if matches!(after, "，" | "。") {
                group = group.push(row![icon, label(after, epic::TEXT)].align_y(Center));
                return group;
            }
            group = group.push(icon);
        } else {
            group = group.push(label(token, epic::TEXT));
        }
        tail = after;
    }
    if !tail.is_empty() {
        group = group.push(numbers(tail));
    }
    group
}

fn identity(id: &str, name: &str) -> Item {
    row![]
        .extend(artwork(&format!("hero/{id}"), 21).map(Into::into))
        .push(
            text(name.to_owned())
                .font(title_font())
                .size(BODY_SIZE)
                .color(epic::TEXT),
        )
        .spacing(4)
        .align_y(Center)
        .into()
}

fn header(sc: &SpecialtyChange, name: &str) -> Item {
    let title = row![
        tinted_classchange_icon(17),
        text("转职树")
            .font(title_font())
            .size(TITLE_SIZE)
            .color(epic::GOLD),
    ]
    .align_y(Center)
    .spacing(5);
    let names = row![
        identity(sc.from, sc.from_name),
        text("→").size(14).color(epic::MUTED),
        identity(sc.id, name),
    ]
    .spacing(6)
    .align_y(Center)
    .wrap()
    .vertical_spacing(2);
    row![title, names]
        .spacing(HEADER_GAP)
        .align_y(Center)
        .wrap()
        .vertical_spacing(3)
        .into()
}

fn stat_bonus(bonus: &'static str) -> Item {
    let Some((name, value)) = bonus.rsplit_once(' ') else {
        return label(bonus, epic::TEXT);
    };
    let mut name_row = row![].align_y(Center).spacing(4);
    if let Some(i) = STAT_NAMES.iter().position(|stat| name.ends_with(stat)) {
        let stat_name = STAT_NAMES[i];
        let prefix = &name[..name.len() - stat_name.len()];
        if !prefix.is_empty() {
            name_row = name_row.push(push_text(row![].align_y(Center).spacing(2), prefix));
        }
        name_row = name_row.push(
            row![stat_icon(i, ICON_SIZE), label(stat_name, epic::TEXT)]
                .align_y(Center)
                .spacing(3),
        );
    } else {
        name_row = name_row.push(push_text(row![].align_y(Center).spacing(2), name));
    }
    row![
        name_row,
        text(value)
            .size(BODY_SIZE)
            .font(title_font())
            .color(epic::GOLD),
    ]
    .align_y(Center)
    .spacing(4)
    .into()
}

fn stats(sc: &SpecialtyChange, width: f32) -> Item {
    let show_divider = width >= 410. && (sc.stats.len() <= 3 || width >= 450.);
    let mut bonuses = row![].align_y(Center).spacing(STAT_GAP);
    for bonus in sc.stats {
        if show_divider && (bonus.starts_with("全队") || bonus.contains("属性队友")) {
            bonuses = bonuses.push(
                row![vertical_divider(), stat_bonus(bonus)]
                    .spacing(STAT_GAP)
                    .align_y(Center),
            );
        } else {
            bonuses = bonuses.push(stat_bonus(bonus));
        }
    }
    bonuses.wrap().vertical_spacing(4).into()
}

// 保留原句和标点，仅对加减值、阈值、回合等数字着色；S1–S3 技能代号复用槽位粗体样式。
fn numbers(mut source: &'static str) -> Item {
    let mut spans = Vec::new();
    while let Some(start) = source.find(|c: char| c.is_ascii_digit() || "+−≥≤".contains(c)) {
        let value = &source[start..];
        let raw_end = start
            + value
                .find(|c: char| !c.is_ascii_digit() && !"+−≥≤% ".contains(c))
                .unwrap_or(value.len());
        let end = start + source[start..raw_end].trim_end().len();
        let before = &source[..start];
        let is_skill_slot = before.ends_with('S')
            && !before
                .chars()
                .rev()
                .nth(1)
                .is_some_and(|c| c.is_ascii_alphabetic())
            && matches!(&source[start..end], "1" | "2" | "3");
        if is_skill_slot {
            let slot_start = start - 1;
            if slot_start > 0 {
                spans.push(span::<(), _>(&source[..slot_start]));
            }
            spans.push(span(&source[slot_start..end]).font(title_font()));
        } else {
            if start > 0 {
                spans.push(span::<(), _>(before));
            }
            spans.push(
                span(&source[start..end])
                    .color(epic::GOLD)
                    .font(title_font()),
            );
        }
        source = &source[end..];
    }
    if !source.is_empty() {
        spans.push(span(source));
    }
    rich_text(spans)
        .color(epic::TEXT)
        .size(BODY_SIZE)
        .wrapping(text::Wrapping::WordOrGlyph)
        .into()
}

fn effect(name: &'static str) -> Item {
    let Some(entry) = gear::skills::effect_by_name(name) else {
        return label(name, epic::TEXT);
    };
    let color = match entry.kind.as_str() {
        "buff" => epic::BLUE,
        "debuff" => epic::RED,
        _ => epic::TEXT,
    };
    row![]
        .extend(skills::effect_icon(entry))
        .push(text(name).size(BODY_SIZE).font(title_font()).color(color))
        .spacing(2)
        .align_y(Center)
        .into()
}

// 每个图标跟随完整的效果名称换行。短句先按逗号分段，避免把整行宽度
// 都留给前半句，导致后面的图标或数值被挤掉。
fn sentence(source: &'static str) -> Item {
    let mut parts = row![].align_y(Center);
    for clause in source.split_inclusive(['，', '。']) {
        let mut tail = clause;
        let mut group = row![].align_y(Center).spacing(1);
        while let Some((before, marked)) = tail.split_once('【') {
            let Some((name, after)) = marked.split_once('】') else {
                break;
            };
            if !before.is_empty() {
                group = push_text(group, before);
            }
            // 标点跟随词条，避免窄屏将逗号或句号挤到下一行。
            if matches!(after, "，" | "。") {
                group = group.push(row![effect(name), label(after, epic::TEXT)].align_y(Center));
                tail = "";
            } else {
                group = group.push(effect(name));
                tail = after;
            }
        }
        if !tail.is_empty() {
            group = push_text(group, tail);
        }
        parts = parts.push(group.wrap().vertical_spacing(2));
    }
    parts.wrap().vertical_spacing(2).into()
}

fn skill_row(id: &str, slot: usize, phrases: &'static [&'static str], available: f32) -> Item {
    let source = row![]
        .extend(artwork(&format!("skill/{id}/{slot}"), ART_SIZE).map(Into::into))
        .push(
            text(format!("S{slot}"))
                .font(title_font())
                .size(BODY_SIZE)
                .color(epic::TEXT),
        )
        .align_y(Center)
        .spacing(4)
        .width(SLOT_WIDTH);

    let mut lines = column![].spacing(3);
    let mut line = row![].align_y(Center).spacing(5);
    let mut used = 0;
    for &phrase in phrases {
        // 为中文和较宽的百分号预留全角宽度，属性词替换为图标后按图标宽度扣减。
        let elem_count = ELEMENT_TOKENS
            .iter()
            .map(|&(token, _)| phrase.matches(token).count())
            .sum::<usize>();
        let units: usize = phrase
            .chars()
            .map(|c| if c.is_ascii() && c != '%' { 1 } else { 2 })
            .sum::<usize>()
            .saturating_sub(elem_count * 5);
        let width = units * BODY_SIZE as usize / 2;
        if used > 0 && (used + 14 + width) as f32 > available {
            lines = lines.push(line);
            line = row![].align_y(Center).spacing(5);
            used = 0;
        }
        if used > 0 {
            line = line.push(vertical_divider());
            used += 14;
        }
        line = line.push(sentence(phrase));
        used += width;
    }
    row![source, lines.push(line)]
        .spacing(SLOT_GAP)
        .align_y(Center)
        .into()
}

/// 按正文实际最大宽度收窄卡片，并让分隔线仅撑满该宽度。
struct CardBody {
    children: Vec<Item>,
    separators: Vec<bool>,
    spacing: f32,
}

impl CardBody {
    fn new(spacing: f32) -> Self {
        Self {
            children: Vec::new(),
            separators: Vec::new(),
            spacing,
        }
    }

    fn push(mut self, child: Item) -> Self {
        self.children.push(child);
        self.separators.push(false);
        self
    }

    fn push_separator(mut self) -> Self {
        self.children.push(separator());
        self.separators.push(true);
        self
    }
}

impl Widget<Message, iced::Theme, iced::Renderer> for CardBody {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn children(&self) -> Vec<Tree> {
        self.children
            .iter()
            .map(|c| Tree::new(c.as_widget()))
            .collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let max_w = limits.max().width;
        let loose = layout::Limits::new(Size::ZERO, Size::new(max_w, limits.max().height));
        let mut nodes = Vec::with_capacity(self.children.len());
        let mut content_w: f32 = 0.;
        for ((child, child_tree), &is_sep) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(&self.separators)
        {
            if is_sep {
                nodes.push(layout::Node::new(Size::new(0., 1.)));
            } else {
                let node = child.as_widget_mut().layout(child_tree, renderer, &loose);
                content_w = content_w.max(node.size().width);
                nodes.push(node);
            }
        }
        content_w = content_w.min(max_w);
        let sep_limits = layout::Limits::new(Size::new(content_w, 1.), Size::new(content_w, 1.));
        let mut y = 0.;
        for (i, ((child, child_tree), &is_sep)) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(&self.separators)
            .enumerate()
        {
            if is_sep {
                nodes[i] = child
                    .as_widget_mut()
                    .layout(child_tree, renderer, &sep_limits);
            }
            if i > 0 {
                y += self.spacing;
            }
            nodes[i].move_to_mut(Point::new(0., y));
            y += nodes[i].size().height;
        }
        layout::Node::with_children(Size::new(content_w, y), nodes)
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
        for ((child, child_tree), child_layout) in self
            .children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
        {
            child.as_widget().draw(
                child_tree,
                renderer,
                theme,
                style,
                child_layout,
                cursor,
                viewport,
            );
        }
    }
}

pub(in crate::ui::main_window::fitting) fn view(
    sc: &'static SpecialtyChange,
    name: String,
) -> Item {
    // 转职徽标也出现在图鉴列表里。悬停时再构造完整的图文内容。
    let content = responsive(move |size| {
        let available = size.width - (SLOT_WIDTH + SLOT_GAP) as f32;
        let mut body = CardBody::new(5.)
            .push(header(sc, &name))
            .push(stats(sc, size.width))
            .push_separator();
        for (slot, phrases) in sc.changes.iter().enumerate() {
            if !phrases.is_empty() {
                body = body.push(skill_row(sc.id, slot + 1, phrases, available));
            }
        }
        if !sc.triggers.is_empty() {
            body = body.push_separator();
            for trigger in sc.triggers {
                body = body.push(sentence(trigger));
            }
        }
        Element::new(body)
    })
    .width(Length::Shrink)
    .height(Length::Shrink);
    container(content).max_width(WIDTH).padding([9, 11]).into()
}
