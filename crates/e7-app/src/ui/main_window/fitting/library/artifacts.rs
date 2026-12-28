use super::*;
use iced::widget::column;
use std::cmp::Reverse;

pub(super) fn group(data: &Snapshot, indices: &[usize], ascending: bool) -> Vec<Vec<usize>> {
    let mut groups = Vec::<Vec<usize>>::new();
    let mut positions = std::collections::HashMap::new();
    for &index in indices {
        let at = *positions
            .entry(&data.artifacts[index].name)
            .or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
        groups[at].push(index);
    }
    for copies in &mut groups {
        copies.sort_by_key(|&i| Reverse(data.artifacts[i].level));
    }
    groups.sort_by_key(|copies| {
        let count = if ascending {
            copies.len()
        } else {
            usize::MAX - copies.len()
        };
        (count, Reverse(cumulative(data, copies)))
    });
    groups
}

// 百里累计口径：零突破也计一份；缺少突破记录则不展示推算总数。
fn cumulative(data: &Snapshot, group: &[usize]) -> Option<usize> {
    group
        .iter()
        .map(|&i| data.artifacts[i].limit_break.map(|n| usize::from(n.max(1))))
        .sum()
}

// 大组独占一行；小组并排。超宽组按副本切行，保持虚拟列表的固定行高。
pub(super) struct Line<'a> {
    slots: usize,
    cards: Vec<(&'a [usize], &'a [usize])>,
}

pub(super) fn lines(groups: &[Vec<usize>], width: f32) -> Vec<Line<'_>> {
    let columns = ((width + GAP) / (360. + GAP)).floor().max(1.) as usize;
    let capacity = |width: f32| ((width - 16.) / 80.).floor().max(1.) as usize;
    let small = capacity((width + GAP) / columns as f32 - GAP);
    let mut rows = Vec::<Line>::new();
    for group in groups {
        if group.len() > small {
            for chunk in group.chunks(capacity(width)) {
                rows.push(Line {
                    slots: 1,
                    cards: vec![(group, chunk)],
                });
            }
        } else if let Some(last) = rows.last_mut().filter(|r| r.cards.len() < r.slots) {
            last.cards.push((group, group));
        } else {
            rows.push(Line {
                slots: columns,
                cards: vec![(group, group)],
            });
        }
    }
    rows
}

pub(super) fn break_label(copy: &vault::Artifact) -> String {
    copy.limit_break
        .map_or_else(|| "未知".into(), |n| format!("{n}/5"))
}

fn copy_button(data: &Snapshot, catalog: &Catalog, index: usize) -> Element<'static, Message> {
    let copy = &data.artifacts[index];
    let record = description(data, catalog, 2, index);
    let level = container(
        text(copy.level.map_or_else(|| "?".into(), |n| format!("+{n}")))
            .size(12)
            .font(title_font())
            .color(AMBER),
    )
    .padding([1, 4])
    .style(epic::well_style);
    let mut picture = stack![
        container(record.image(62)).center(72),
        container(level).align_right(72)
    ];
    let owner = owner_name(catalog, &copy.owner);
    if let Some(avatar) = (!copy.owner.is_empty())
        .then(|| artwork(&format!("hero/{}", copy.owner), 27))
        .flatten()
    {
        picture = picture.push(container(avatar).align_bottom(72));
    } else if !copy.owner.is_empty() {
        picture = picture.push(
            container(
                container(text("已佩戴").size(10).color(epic::GOLD))
                    .padding([1, 4])
                    .style(epic::well_style),
            )
            .align_bottom(72),
        );
    }
    let meter: Element<'static, Message> = match copy.limit_break {
        None => text("突破未知").size(11).color(epic::MUTED).into(),
        Some(n) => row((0..5).map(|i| {
            let tint = if i < n { epic::GOLD } else { epic::MUTED };
            container(Space::new())
                .width(11)
                .height(4)
                .style(move |_| epic::dot_style(tint))
                .into()
        }))
        .spacing(2)
        .into(),
    };
    let body = column![picture, container(meter).center_y(16)]
        .spacing(2)
        .align_x(Center);
    let hint = format!(
        "{}  {} · 突破 {}\n{}",
        copy.name,
        record.value,
        break_label(copy),
        owner
    );
    tooltip(
        button(body)
            .padding(2)
            .on_press(message(Command::Select(index)))
            .style(|_, status| epic::list_item_style(false, status)),
        container(
            text(hint)
                .size(13)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        )
        .max_width(340),
        tooltip::Position::Top,
    )
    .delay(epic::TIP_PREVIEW)
    .padding(7)
    .style(epic::well_style)
    .into()
}

pub(super) fn line(
    data: &Snapshot,
    catalog: &Catalog,
    line: &Line<'_>,
) -> Element<'static, Message> {
    let mut cards = row![].spacing(GAP);
    for &(group, chunk) in &line.cards {
        let first = &data.artifacts[group[0]];
        let total = cumulative(data, group);
        let mut header = row![].align_y(Center).spacing(6);
        if let Some(item) = first.item {
            header = header.extend(artifact_class_icon(item, 18)).push(star_row(
                item.grade,
                "symbol/star",
                12,
            ));
        }
        let label = if chunk[0] == group[0] {
            first.name.clone()
        } else {
            format!("{}（续）", first.name)
        };
        header = header
            .push(
                container(text(label).size(14).font(title_font()).color(epic::GOLD))
                    .center_y(22)
                    .width(Length::Fill)
                    .clip(true),
            )
            .push(
                text(total.map_or_else(|| "累计 —".into(), |n| format!("累计 {n}")))
                    .size(12)
                    .color(epic::MUTED),
            )
            .push(
                container(text(format!("共 {} 件", group.len())).size(12).color(AMBER))
                    .padding([2, 6])
                    .style(|_| epic::pill_style(AMBER)),
            );
        let copies = row(chunk.iter().map(|&i| copy_button(data, catalog, i))).spacing(4);
        cards = cards.push(
            container(column![header, separator(), copies].spacing(7))
                .padding([10, 8])
                .width(Length::Fill)
                .height(TILE_HEIGHT[2])
                .style(epic::group_style),
        );
    }
    for _ in line.cards.len()..line.slots {
        cards = cards.push(Space::new().width(Length::Fill));
    }
    cards.into()
}
