use super::*;
use iced::widget::{button::Status, column};

pub(super) const WIDTH: f32 = 668.0;
const BODY_HEIGHT: u32 = 184;
const LEVELS: [usize; 6] = [15, 18, 21, 24, 27, 30];
const GRADES: [usize; 5] = [3, 4, 5, 6, 7];
const TABS: [(ConditionKind, &str); 5] = [
    (ConditionKind::Range, "属性范围"),
    (ConditionKind::ReqSet, "指定套装"),
    (ConditionKind::ExclSet, "排除套装"),
    (ConditionKind::Main, "主属性"),
    (ConditionKind::Growth, "神器 / 刻印"),
];

impl SharedConditions {
    pub(super) fn set_summary(&self, required: bool) -> Option<String> {
        let (verb, sets) = if required {
            ("指定", &self.req_sets)
        } else {
            ("排除", &self.excl_sets)
        };
        let names = sets.iter().map(|&i| SETS[i].1).collect::<Vec<_>>();
        (!names.is_empty()).then(|| format!("本批统一{verb}：{}套", names.join("、")))
    }

    fn pieces(&self) -> u8 {
        self.req_sets.iter().map(|&i| SETS[i].2).sum()
    }

    fn allowed_set(&self, required: bool, i: usize) -> bool {
        if required {
            !self.excl_sets.contains(&i)
                && (self.req_sets.contains(&i) || self.pieces() + SETS[i].2 <= 6)
        } else {
            !self.req_sets.contains(&i)
        }
    }

    pub(super) fn toggle(&mut self, field: OverrideField, value: usize) {
        fn select<T: Eq>(current: &mut Option<T>, value: T) {
            *current = (current.as_ref() != Some(&value)).then_some(value);
        }
        match field {
            OverrideField::ReqSet | OverrideField::ExclSet if value < SETS.len() => {
                let required = field == OverrideField::ReqSet;
                if !self.allowed_set(required, value) {
                    return;
                }
                let selected = if required {
                    &mut self.req_sets
                } else {
                    &mut self.excl_sets
                };
                match selected.binary_search(&value) {
                    Ok(pos) => {
                        selected.remove(pos);
                    }
                    Err(pos) => selected.insert(pos, value),
                }
            }
            OverrideField::MainStat(slot)
                if gear::MAIN_OPTIONS
                    .get(slot)
                    .is_some_and(|opts| opts.contains(&value)) =>
            {
                select(&mut self.mains[slot], value);
            }
            OverrideField::ArtifactLevel if LEVELS.contains(&value) => {
                select(&mut self.artifact_level, value as u8);
            }
            OverrideField::ImprintGrade if GRADES.contains(&value) => {
                select(&mut self.imprint_grade, value as u8);
            }
            _ => {}
        }
    }

    pub(super) fn reset_page(&mut self, kind: ConditionKind) {
        match kind {
            ConditionKind::Range => {
                self.stat_min.fill(None);
                self.stat_max.fill(None);
            }
            ConditionKind::ReqSet => self.req_sets.clear(),
            ConditionKind::ExclSet => self.excl_sets.clear(),
            ConditionKind::Main => self.mains.fill(None),
            ConditionKind::Growth => {
                self.artifact_level = None;
                self.imprint_grade = None;
            }
        }
    }

    fn invalid(&self, i: usize) -> bool {
        self.stat_min[i]
            .zip(self.stat_max[i])
            .is_some_and(|(lo, hi)| lo > hi)
    }

    pub(super) fn invalid_range(&self) -> bool {
        STAT_ORDER.into_iter().any(|i| self.invalid(i))
    }
}

impl State {
    pub(super) fn commit_draft(&mut self) {
        // 同一次应用只清理实际改过的字段，保留其他个人微调。
        let old = std::mem::replace(&mut self.shared, self.draft.clone());
        for i in STAT_ORDER {
            if old.stat_min[i] != self.shared.stat_min[i] {
                self.clear_override(OverrideField::Min(i));
            }
            if old.stat_max[i] != self.shared.stat_max[i] {
                self.clear_override(OverrideField::Max(i));
            }
        }
        for slot in 0..3 {
            if old.mains[slot] != self.shared.mains[slot] {
                self.clear_override(OverrideField::MainStat(slot));
            }
        }
        if old.req_sets != self.shared.req_sets {
            self.clear_override(OverrideField::ReqSet);
        }
        if old.excl_sets != self.shared.excl_sets {
            self.clear_override(OverrideField::ExclSet);
        }
        if old.artifact_level != self.shared.artifact_level {
            self.clear_override(OverrideField::ArtifactLevel);
        }
        if old.imprint_grade != self.shared.imprint_grade {
            self.clear_override(OverrideField::ImprintGrade);
        }
    }
}

fn surface(accent: Option<iced::Color>) -> container::Style {
    let fill = match accent {
        Some(c) if c == epic::RED => iced::Color::from_rgb8(64, 44, 48),
        Some(_) => iced::Color::from_rgb8(35, 61, 57),
        None => epic::SURFACE,
    };
    container::Style {
        text_color: Some(accent.unwrap_or(epic::TEXT)),
        background: Some(fill.into()),
        border: iced::Border {
            color: accent.unwrap_or(iced::Color::from_rgb8(56, 62, 67)),
            width: 1.,
            radius: 7.into(),
        },
        ..Default::default()
    }
}

fn choice(
    content: impl Into<Element<'static, Message>>,
    field: OverrideField,
    value: usize,
    selected: bool,
    enabled: bool,
) -> Element<'static, Message> {
    let color = if field == OverrideField::ExclSet {
        epic::RED
    } else {
        epic::GOLD
    };
    plain_button(
        container(content)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fill)
    .height(30)
    .padding(0)
    .on_press_maybe(enabled.then(|| msg(Command::ToggleDraft(field, value))))
    .style(move |_, status| {
        let mut skin = surface(selected.then_some(color));
        if status == Status::Hovered {
            skin.border.color = color;
        }
        iced::widget::button::Style {
            background: skin.background,
            border: skin.border,
            text_color: if enabled {
                skin.text_color.unwrap_or(epic::TEXT)
            } else {
                epic::SUBTLE
            },
            ..Default::default()
        }
    })
    .into()
}

fn heading(label: &'static str) -> Element<'static, Message> {
    row![text(label).size(12).color(epic::MUTED), separator()]
        .align_y(Center)
        .spacing(8)
        .into()
}

impl SharedConditions {
    fn ranges(&self) -> Element<'static, Message> {
        let mut grid = column![].spacing(8);
        for chunk in STAT_ORDER.chunks(3) {
            let mut line = row![].spacing(8);
            for &i in chunk {
                let input = |upper: bool, value: Option<f64>| {
                    let label = if upper { "上限" } else { "下限" };
                    text_input(label, &value.map(|v| v.to_string()).unwrap_or_default())
                        .on_input(move |v| msg(Command::DraftValue(i, upper, v)))
                        .on_submit(msg(Command::ApplyDraftCondition))
                        .style(|theme, status| iced::widget::text_input::Style {
                            background: iced::Color::TRANSPARENT.into(),
                            border: iced::Border::default(),
                            ..epic::input_style(theme, status)
                        })
                        .size(12)
                        .padding([5, 1])
                        .align_x(Center)
                        .width(Length::Fill)
                };
                let accent = if self.invalid(i) {
                    Some(epic::RED)
                } else if self.stat_min[i].is_some() || self.stat_max[i].is_some() {
                    Some(epic::GOLD)
                } else {
                    None
                };
                let fields = row![
                    stat_icon(i, 16),
                    text(short_stat_name(i)).size(12),
                    text("│").color(epic::BORDER_HI),
                    input(false, self.stat_min[i]),
                    text("–").color(epic::SUBTLE),
                    input(true, self.stat_max[i])
                ]
                .spacing(4)
                .align_y(Center);
                line = line.push(
                    container(fields)
                        .width(Length::Fill)
                        .center_y(40)
                        .padding([0, 8])
                        .style(move |_| surface(accent)),
                );
            }
            grid = grid.push(line);
        }
        grid.into()
    }

    fn sets_grid(&self, required: bool) -> Element<'static, Message> {
        let (field, selected) = if required {
            (OverrideField::ReqSet, &self.req_sets)
        } else {
            (OverrideField::ExclSet, &self.excl_sets)
        };
        let mut grid = column![].spacing(5);
        for (count, label) in [(4, "四件套"), (2, "两件套")] {
            grid = grid.push(heading(label));
            let ids: Vec<_> = (0..SETS.len()).filter(|&i| SETS[i].2 == count).collect();
            for chunk in ids.chunks(7) {
                let mut line = row![].spacing(6);
                for &i in chunk {
                    let enabled = self.allowed_set(required, i);
                    let content = row![
                        icon(20 + i, 18).opacity(if enabled { 1.0_f32 } else { 0.36_f32 }),
                        text(SETS[i].1).size(12)
                    ]
                    .spacing(6)
                    .align_y(Center);
                    line = line.push(choice(content, field, i, selected.contains(&i), enabled));
                }
                for _ in chunk.len()..7 {
                    line = line.push(Space::new().width(Length::Fill));
                }
                grid = grid.push(line);
            }
        }
        grid.into()
    }

    fn main_grid(&self) -> Element<'static, Message> {
        let mut grid = row![].spacing(8);
        for (slot, options) in gear::MAIN_OPTIONS.iter().enumerate() {
            let mut card = column![
                row![
                    slot_icon(slot + 3, 21),
                    text(SLOTS[slot + 3]).size(13).font(title_font())
                ]
                .align_y(Center)
                .spacing(6)
            ]
            .spacing(6);
            let indices: Vec<_> = [8, 0, 9, 1, 10, 2, 4, 5, 6, 7, 3]
                .into_iter()
                .filter(|i| options.contains(i))
                .collect();
            for pair in indices.chunks(2) {
                let mut line = row![].spacing(6);
                for &i in pair {
                    let name = if i < 8 {
                        short_stat_name(i)
                    } else {
                        MAIN_NAMES[i]
                    };
                    let content = row![main_stat_icon(i, 16), text(name).size(12)]
                        .align_y(Center)
                        .spacing(5);
                    line = line.push(choice(
                        content,
                        OverrideField::MainStat(slot),
                        i,
                        self.mains[slot] == Some(i),
                        true,
                    ));
                }
                card = card.push(line);
            }
            grid = grid.push(container(card).width(Length::Fill).padding(9).style(|_| {
                container::Style {
                    background: Some(iced::Color::from_rgb8(29, 33, 37).into()),
                    ..surface(None)
                }
            }));
        }
        grid.into()
    }

    fn growth(&self) -> Element<'static, Message> {
        let mut levels = row![].spacing(7);
        for lv in LEVELS {
            levels = levels.push(choice(
                text(format!("+{lv}")).size(14).font(title_font()),
                OverrideField::ArtifactLevel,
                lv,
                self.artifact_level == Some(lv as u8),
                true,
            ));
        }
        let mut grades = row![].spacing(7);
        for g in GRADES {
            grades = grades.push(choice(
                grade_icon_sized(g, 20),
                OverrideField::ImprintGrade,
                g,
                self.imprint_grade == Some(g as u8),
                true,
            ));
        }
        column![
            heading("神器等级"),
            levels,
            Space::new().height(5),
            heading("刻印等级"),
            grades
        ]
        .spacing(9)
        .into()
    }
}

impl ShopBotApp {
    pub(super) fn batch_condition_popover(&self) -> Element<'_, Message> {
        let batch = &self.fitting.batch;
        let d = &batch.draft;
        let mut tabs = row![].spacing(6);
        for (kind, label) in TABS {
            let active = kind == batch.draft_kind;
            let underline =
                container(Space::new().width(Length::Fill).height(2)).style(move |_| {
                    container::Style {
                        background: active.then(|| epic::GOLD.into()),
                        ..Default::default()
                    }
                });
            tabs = tabs.push(
                plain_button(
                    column![
                        text(label).size(13).width(Length::Fill).align_x(Center),
                        underline
                    ]
                    .spacing(9),
                )
                .padding(0)
                .width(Length::Fill)
                .on_press(msg(Command::DraftKind(kind)))
                .style(move |_, status| iced::widget::button::Style {
                    text_color: if active || status == Status::Hovered {
                        epic::GOLD
                    } else {
                        epic::MUTED
                    },
                    ..Default::default()
                }),
            );
        }
        let (editor, mut hint) = match batch.draft_kind {
            ConditionKind::Range => (d.ranges(), "可只填一端，留空沿用个人设置".to_owned()),
            ConditionKind::ReqSet => (
                d.sets_grid(true),
                format!("已占 {} / 6 件 · 与排除套装互斥", d.pieces()),
            ),
            ConditionKind::ExclSet => (
                d.sets_grid(false),
                format!("已排除 {} 种 · 与指定套装互斥", d.excl_sets.len()),
            ),
            ConditionKind::Main => (d.main_grid(), "每个部位单选，再次点击取消".to_owned()),
            ConditionKind::Growth => (d.growth(), "只调整等级，保留神器和刻印类型".to_owned()),
        };
        let invalid = d.invalid_range();
        if invalid {
            hint = "属性范围：下限不能大于上限".to_owned();
        }
        let footer = row![
            text(hint)
                .size(12)
                .color(if invalid { epic::RED } else { epic::MUTED }),
            Space::new().width(Length::Fill),
            plain_button(text("重置本页").size(12))
                .padding([6, 10])
                .on_press(msg(Command::ResetDraftPage))
                .style(|_, s| epic::button_style(ButtonKind::Ghost, s)),
            plain_button(text("应用到整批").size(12).font(title_font()))
                .padding([6, 14])
                .on_press_maybe(
                    (!invalid && d != &batch.shared).then(|| msg(Command::ApplyDraftCondition))
                )
                .style(|_, s| epic::button_style(ButtonKind::Primary, s))
        ]
        .align_y(Center)
        .spacing(8);
        // 所有页签共用同一测量框，浮层贴近窗口下沿时也不会随内容重新定位。
        let body = container(editor).width(Length::Fill).center_y(BODY_HEIGHT);
        let card =
            container(column![column![tabs, separator()], body, separator(), footer].spacing(10))
                .padding(14)
                .width(Length::Fill)
                .style(|_| container::Style {
                    text_color: Some(epic::TEXT),
                    background: Some(epic::SURFACE_HI.into()),
                    border: iced::Border {
                        color: epic::BORDER_HI,
                        width: 1.,
                        radius: 10.into(),
                    },
                    ..Default::default()
                });
        motion::menu("batch-condition-popover", card)
    }
}
