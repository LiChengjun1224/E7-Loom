use super::*;
use Tag::*;
use gear::Blend;
use iced::widget::column;

pub(super) fn reference_hint(build: &gear::RankedBuild) -> Element<'_, Message> {
    let rank = text(if build.rank == 0 {
        if build.source == "社区参考" {
            "参考".to_owned()
        } else {
            "估算".to_owned()
        }
    } else {
        format!("#{}", build.rank)
    })
    .size(12)
    .color(epic::GOLD)
    .width(33);
    let mut hint = row![
        container(text(&build.source).size(12).color(epic::MUTED)).width(66),
        rank,
    ]
    .height(22)
    .align_y(Center)
    .spacing(6);
    for part in build.sets.split('＋') {
        if part == "散件" {
            hint = hint.push(text("散件").size(11).color(epic::MUTED));
            continue;
        }
        let (name, count) = match part.split_once('×') {
            Some((name, "2")) => (name, 2),
            Some((name, "3")) => (name, 3),
            _ => (part, 1),
        };
        if let Some(index) = SETS.iter().position(|set| set.1 == name) {
            for _ in 0..count {
                hint = hint.push(icon(20 + index, 19));
            }
        }
    }
    hint.into()
}

const GUTTER: u32 = 68;
const GAP: u32 = 6;
const HEIGHT: u32 = 28;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Basics,
    Hero,
    Links,
}

fn page_of(tag: Tag) -> Option<Page> {
    match tag {
        Prefer(_) => None,
        Skill(_) | Shield(_) | Heal(_) | Reference(_) => Some(Page::Hero),
        _ if tag.as_link().is_some() => Some(Page::Links),
        _ => Some(Page::Basics),
    }
}

impl Fitting {
    pub(super) fn tag_summary(&self) -> String {
        if self.tags.is_empty() {
            return self.style.map_or("智能推荐", Style::name).to_owned();
        }
        self.tags
            .iter()
            .map(|&t| match t {
                Prefer(_) => format!("{}套", t.label()),
                Skill(n) | Heal(n) | Shield(n) => format!("S{n} {}", t.label()),
                Reference(i) => self
                    .current()
                    .and_then(|h| h.reference(self.reference_build, i as usize))
                    .map_or_else(|| t.label().to_owned(), |n| format!("{} {n}", t.label())),
                Link(link) => link.label(),
                _ => t.label().to_owned(),
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub(super) fn tag_trigger(&self) -> Element<'static, Message> {
        let mut label = self.tag_summary();
        if label.chars().count() > (if self.analysis.is_some() { 9 } else { 17 })
            && let Some(first) = self.tags.first()
        {
            let short = match first {
                Link(link) => link.short(),
                _ => first.label().to_owned(),
            };
            label = if self.tags.len() > 1 {
                format!("{short} +{}", self.tags.len() - 1)
            } else {
                short
            };
        }
        let mode = if let Some(a) = self.analysis {
            Some(format!(
                "帕累托前沿 · {} × {}",
                LABELS[a.axis],
                analysis::name(a.target)
            ))
        } else {
            self.range.objective().map(|n| format!("S{n} 伤害优先"))
        };
        button(
            row![
                text(label)
                    .size(13)
                    .width(Length::Fill)
                    .wrapping(iced::widget::text::Wrapping::None),
            ]
            .extend(mode.map(|name| text(name).size(12).color(epic::GREEN).into()))
            .push(glyph('\u{e071}', 14.).width(14))
            .align_y(Center)
            .height(20)
            .spacing(6),
        )
        .padding([3, 6])
        .width(Length::Fill)
        .style(|_, status| epic::button_style(ButtonKind::Secondary, status))
        .on_press(action(Event::OpenTags))
        .into()
    }

    fn tag_help(&self, goal: &Goal) -> Element<'static, Message> {
        let mark = container(text("?").size(14).font(title_font()))
            .center(22)
            .style(|_| container::Style {
                border: iced::Border {
                    color: epic::MUTED,
                    width: 1.,
                    radius: 11.into(),
                },
                text_color: Some(epic::TEXT),
                ..Default::default()
            });
        let mut info = column![].spacing(7);
        if let Some(hero) = self.current() {
            let active = LABELS
                .iter()
                .zip(goal.effective_attributes(hero))
                .filter_map(|(&name, on)| on.then_some(name))
                .collect::<Vec<_>>()
                .join("、");
            info = info
                .push(text(recommendation_hint(hero)).size(13).color(epic::GOLD))
                .push(text(format!("当前计分属性：{active}")).size(12));
        }
        let explanation = match self.tag_page {
            Page::Basics => {
                "先比较配装目标，再比较属性权重。抢一速先比速度，高速循环兼顾定位，不堆速度会停用速度权重。"
            }
            Page::Hero => {
                "按主力技能的伤害、治疗或护盾评分；也可点选高分参考中的单项面板作为目标。"
            }
            Page::Links => {
                "组合评分可同时兼顾多项属性；帕累托前沿用于对比两项目标的取舍，例如提速与掉伤。"
            }
        };
        info = info
            .push(separator())
            .push(text(explanation).size(12))
            .push(
                text("配装目标和权重相同时优先成套，再看套装偏好。「套装」过滤散件，必穿哪一套请用「指定套装」。")
                    .size(12)
                    .color(epic::MUTED),
            );
        if let Some(a) = self.analysis {
            info = info.push(
                text(format!(
                    "当前对比：{} × {}。勾选「有效分」可将其他偏好纳入比较。",
                    LABELS[a.axis],
                    analysis::name(a.target)
                ))
                .size(12)
                .color(AMBER),
            );
        } else if let Some(slot) = goal.damage_skill {
            info = info.push(
                text(format!(
                    "当前按 S{slot} 伤害排序；取消指定技能后恢复综合评分。"
                ))
                .size(12)
                .color(AMBER),
            );
        }
        tooltip(
            container(mark).center(30),
            container(info).width(300),
            tooltip::Position::Bottom,
        )
        .delay(epic::TIP_PREVIEW)
        .padding(12)
        .gap(6)
        .snap_within_viewport(true)
        .style(epic::well_style)
        .into()
    }

    fn tabs(&self) -> Element<'static, Message> {
        let mut tabs = row![].spacing(6).height(26);
        for (page, title) in [
            (Page::Basics, "常用目标"),
            (Page::Hero, "技能与参考"),
            (Page::Links, "组合与取舍"),
        ] {
            let n = self
                .tags
                .iter()
                .filter(|&&tag| page_of(tag) == Some(page))
                .count();
            let active = page == self.tag_page;
            let show_frontier = page == Page::Links && self.analysis.is_some();
            let label = if show_frontier {
                "组合与取舍 · 前沿"
            } else {
                title
            };
            let mut content = row![
                text(label)
                    .size(13)
                    .font(title_font())
                    .wrapping(iced::widget::text::Wrapping::None)
            ]
            .spacing(5)
            .align_y(Center);
            if !show_frontier && n > 0 {
                let badge = container(text(n.to_string()).size(11).color(if active {
                    epic::GOLD
                } else {
                    epic::TEXT
                }))
                .padding([1, 5])
                .style(move |_| container::Style {
                    background: Some(
                        if active {
                            epic::GOLD.scale_alpha(0.16)
                        } else {
                            epic::BORDER_HI
                        }
                        .into(),
                    ),
                    border: iced::Border {
                        radius: 999.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });
                content = content.push(motion::mark(title, n, badge));
            }
            let tab = button(
                container(content)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill),
            )
            .width(Length::Fill)
            .height(26)
            .padding([0, 4])
            .on_press(action(Event::TagPage(page)))
            .style(move |_, status| button::Style {
                text_color: if active {
                    epic::GOLD
                } else if status == button::Status::Hovered {
                    epic::TEXT
                } else {
                    epic::MUTED
                },
                ..Default::default()
            });
            tabs = tabs.push(tab);
        }
        column![motion::tabs(self.tag_page as usize, tabs)]
            .padding(iced::Padding::default().bottom(6))
            .into()
    }

    fn basics(&self) -> Element<'static, Message> {
        let mut body = column![].spacing(GAP);
        for (name, options) in [
            ("定位", &[Damage, Tank, Support, Control][..]),
            ("核心成长", &[Attack, Health, Defense, Speed]),
            ("暴击", &[Crit, Guaranteed, NonCrit]),
            ("出手节奏", &[Opener, Cycling, Slow]),
            ("额外侧重", &[Accuracy, Resistance, Dual]),
        ] {
            if name == "暴击" {
                let mut links = grid_row("组合");
                if let Some(a) = self.analysis {
                    links = links.push(choice(
                        format!("{} × {}", LABELS[a.axis], analysis::name(a.target)),
                        true,
                        Some(Event::TagPage(Page::Links)),
                    ));
                    for _ in 0..3 {
                        links = links.push(Space::new().width(Length::Fill).height(HEIGHT));
                    }
                    body = body.push(links).push(section_rule());
                } else {
                    let active = self
                        .tags
                        .iter()
                        .copied()
                        .filter(|tag| tag.as_link().is_some())
                        .collect::<Vec<_>>();
                    let mut cells = 0;
                    for &t in active
                        .iter()
                        .take(if active.len() > 3 { 2 } else { active.len() })
                    {
                        let label = match t {
                            Link(link) => link.short(),
                            _ => t.label().to_owned(),
                        };
                        links = links.push(link_choice(label, t, Some(Event::EditLink(Some(t)))));
                        cells += 1;
                    }
                    if active.len() > 3 {
                        links = links.push(choice(
                            format!("另 {} 组", active.len() - 2),
                            true,
                            Some(Event::TagPage(Page::Links)),
                        ));
                        cells += 1;
                    }
                    // 已建联动在前，新建入口紧随其后，固定四列不破版。
                    links = links.push(choice("＋ 添加组合", false, Some(Event::EditLink(None))));
                    if cells < 3 && !self.batch.return_to_refine {
                        links = links.push(choice(
                            "帕累托前沿",
                            false,
                            Some(Event::Analysis(Some(self.suggested_analysis(&self.goal())))),
                        ));
                        cells += 1;
                    }
                    for _ in cells + 1..4 {
                        links = links.push(Space::new().width(Length::Fill).height(HEIGHT));
                    }
                    body = body.push(links).push(section_rule());
                }
            }
            let mut line = grid_row(name);
            for &tag in options {
                let enabled = match tag {
                    Crit => self.current().is_some_and(|h| h.crit_rate_score_cap() > 0.),
                    Guaranteed => self.current().is_some_and(|h| h.crit),
                    _ => true,
                };
                line = line.push(self.tag_button(tag, tag.label().into(), enabled));
            }
            if options.len() == 3 {
                let auto = !options.iter().any(|t| self.tags.contains(t));
                line = line.push(choice(
                    "默认",
                    auto,
                    (!auto).then_some(Event::ClearTags(options)),
                ));
            }
            body = body.push(line);
        }
        body.into()
    }

    pub(super) fn hero_tags(&self, goal: &Goal) -> Element<'static, Message> {
        let Some(hero) = self.current() else {
            return text("请先选择英雄").into();
        };
        let mut body = column![].spacing(GAP);
        for n in 1..=3 {
            let mut line = row![
                container(
                    row![skills::icon(hero, n, 28), text(format!("S{n}")).size(12)]
                        .spacing(6)
                        .align_y(Center)
                )
                .width(GUTTER)
            ]
            .spacing(GAP)
            .height(if n == 2 { 40 } else { 39 })
            .align_y(Center);
            let name = gear::skills::get(hero, n).map_or("—", |s| s.name.as_str());
            line = line.push(text(name).size(12).width(Length::Fill));
            for tag in [Skill(n), Heal(n), Shield(n)] {
                let label = if matches!(tag, Skill(_)) {
                    goal.equipped_formula(hero, n, self.inventory.as_deref())
                        .map(|_| "期望伤害".into())
                } else {
                    hero.sustain_stat(tag)
                        .map(|i| format!("{}{}", LABELS[i], tag.label()))
                };
                if let Some(label) = label {
                    line = line.push(self.tag_button(tag, label, true));
                } else if self.tags.contains(&tag) {
                    line =
                        line.push(self.tag_button(tag, format!("{}不可用 ×", tag.label()), true));
                } else {
                    line = line.push(
                        container(text("—").size(12).color(epic::SUBTLE))
                            .center_x(Length::Fill)
                            .height(HEIGHT)
                            .align_y(Center),
                    );
                }
            }
            body = body.push(line);
        }
        body = body.push(section_rule());
        let builds = hero.ranked_builds();
        for start in [0, 4] {
            let mut line = if start == 0 {
                grid_row("高分参考")
            } else if let Some(build) = builds.get(self.reference_build) {
                let label = if self.reference_menu {
                    "收起 ▾".to_owned()
                } else {
                    format!("{} ▴", build.name)
                };
                let trigger = button(
                    container(text(label).size(12))
                        .center_x(GUTTER)
                        .center_y(HEIGHT),
                )
                .padding(0)
                .style(|_, status| chip_style(true, status))
                .on_press(action(Event::ReferenceMenu(!self.reference_menu)));
                row![trigger].spacing(GAP).align_y(Center)
            } else {
                grid_row("暂无参考")
            };
            for (i, _) in LABELS.iter().enumerate().skip(start).take(4) {
                let target = hero.reference(self.reference_build, i);
                let value = target.map_or_else(|| "—".into(), |v| stat_amount(i, v));
                line = line.push(self.tag_button(
                    Reference(i as u8),
                    format!("{} {value}", LABELS[i]),
                    target.is_some(),
                ));
            }
            body = body.push(line);
        }
        let active = LABELS
            .iter()
            .zip(goal.effective_attributes(hero))
            .filter_map(|(&name, on)| on.then_some(name))
            .collect::<Vec<_>>()
            .join("、");
        let summary_content = column![
            text("当前英雄参考")
                .size(12)
                .font(title_font())
                .color(epic::GOLD),
            text(recommendation_hint(hero)).size(12).color(epic::TEXT),
            text(format!("计分属性：{active}"))
                .size(11)
                .color(epic::MUTED),
        ]
        .spacing(6);
        let summary_card = container(summary_content)
            .padding([10, 12])
            .width(Length::Fill)
            .style(epic::well_style);
        // 保持 top_section (Stack) 与 bottom (MouseArea) 标签恒定，避免开关下拉时重建子树。
        let mut top_section = stack![body];
        let mut bottom = mouse_area(summary_card);
        if self.reference_menu && !builds.is_empty() {
            let mut choices = column![].spacing(2);
            for (i, build) in builds.iter().enumerate() {
                let selected = i == self.reference_build;
                let name = text(&build.name).size(12).width(GUTTER).color(if selected {
                    epic::GOLD
                } else {
                    epic::TEXT
                });
                let item = row![
                    name,
                    reference_hint(build),
                    Space::new().width(Length::Fill),
                    text(if selected {
                        "已选"
                    } else if i == 0 {
                        "默认"
                    } else {
                        ""
                    })
                    .size(11)
                    .color(epic::GOLD)
                ]
                .spacing(5)
                .align_y(Center);
                choices = choices.push(
                    button(item)
                        .width(Length::Fill)
                        .padding([2, 6])
                        .style(|_, status| {
                            let mut style = epic::button_style(ButtonKind::Ghost, status);
                            style.border = iced::Border::default();
                            style
                        })
                        .on_press(action(Event::ReferenceBuild(i))),
                );
            }
            let menu = container(choices)
                .width(328)
                .padding(4)
                .style(epic::well_style);
            let dismiss = action(Event::ReferenceMenu(false));
            let backdrop = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                .on_press(dismiss.clone());
            let layer = container(iced::widget::opaque(
                mouse_area(motion::menu((), menu)).on_press(dismiss.clone()),
            ))
            .height(Length::Fill)
            .align_y(iced::Alignment::End)
            .padding(iced::Padding::default().bottom(HEIGHT as f32));
            top_section = top_section.push(iced::widget::opaque(backdrop)).push(layer);
            bottom = bottom.on_press(dismiss);
        }
        column![top_section, section_rule(), bottom]
            .spacing(12)
            .into()
    }

    pub(super) fn link_available(&self, link: gear::Link, goal: &Goal) -> bool {
        self.current().is_some_and(|hero| {
            link.available(hero)
                && (1..=3).all(|n| {
                    !link.uses_skill(n)
                        || goal
                            .equipped_formula(hero, n, self.inventory.as_deref())
                            .is_some()
                })
        })
    }

    fn links(&self, goal: &Goal) -> Element<'static, Message> {
        let suggested = self.suggested_analysis(goal);
        let mut mode = grid_row("评分模式").push(choice(
            if self.range.objective().is_some() {
                "技能优先"
            } else {
                "综合评分"
            },
            self.analysis.is_none(),
            Some(Event::Analysis(None)),
        ));
        if !self.batch.return_to_refine {
            mode = mode.push(choice(
                "帕累托前沿（双目标）",
                self.analysis.is_some(),
                Some(Event::Analysis(Some(suggested))),
            ));
        }
        let mut body = column![mode].spacing(GAP);
        if let Some(a) = self.analysis {
            let axis = self.choosing_axis;
            body = body.push(
                grid_row("对比维度")
                    .push(choice(
                        format!("提高 · {}", LABELS[a.axis]),
                        axis,
                        Some(Event::ChooseAxis(true)),
                    ))
                    .push(choice(
                        format!("对比 · {}", analysis::name(a.target)),
                        !axis,
                        Some(Event::ChooseAxis(false)),
                    )),
            );
        } else if self.range.objective().is_some() {
            body = body.push(
                row![
                    Space::new().width(GUTTER),
                    text("当前按技能伤害排序")
                        .size(12)
                        .color(epic::MUTED)
                        .width(Length::Fill),
                    action_button_sized(
                        "恢复组合评分",
                        action(Event::Range(range::Edit::Objective(0))),
                        ButtonKind::Secondary,
                        12.,
                        [3, 8],
                    ),
                ]
                .spacing(GAP)
                .align_y(Center),
            );
        }
        let draft = self.tag_draft;
        for (r, names) in gear::Link::NAMES.chunks(4).enumerate() {
            let mut line = grid_row(["基础属性", "战斗属性", "其他指标", "技能效果"][r]);
            if self.analysis.is_some() && self.choosing_axis && r == 3 {
                break;
            }
            for (j, &name) in names.iter().enumerate() {
                let i = r * 4 + j;
                if let Some(a) = self.analysis {
                    let target = match i {
                        0..=8 => Objective::Stat(i),
                        9 => Objective::Bulk,
                        10 => Objective::Score,
                        12..=14 => Objective::Skill((i - 11) as u8),
                        _ => {
                            line = line.push(Space::new().width(Length::Fill));
                            continue;
                        }
                    };
                    if self.choosing_axis && i >= LABELS.len() {
                        line = line.push(Space::new().width(Length::Fill));
                        continue;
                    }
                    let (selected, enabled, next) = if self.choosing_axis {
                        (a.axis == i, a.target != target, Analysis { axis: i, ..a })
                    } else {
                        let enabled = match target {
                            Objective::Stat(index) => index != a.axis,
                            Objective::Skill(n) => self.can_compare_skill(goal, n),
                            _ => true,
                        };
                        (a.target == target, enabled, Analysis { target, ..a })
                    };
                    line = line.push(choice(
                        analysis::name(target),
                        selected,
                        enabled.then_some(Event::Analysis(Some(next))),
                    ));
                    continue;
                }
                let next = gear::Link {
                    factors: draft.factors ^ (1 << i),
                    ..draft
                };
                let enabled = draft.contains(i)
                    || self.link_available(
                        gear::Link {
                            factors: 1 << i,
                            ..draft
                        },
                        goal,
                    );
                line = line.push(choice(
                    name,
                    draft.contains(i),
                    enabled.then_some(Event::Draft(next)),
                ));
            }
            body = body.push(line);
        }
        if self.analysis.is_some() {
            return body.into();
        }
        body = body.push(section_rule());
        let mut method = grid_row("兼顾方式");
        for blend in [Blend::Together, Blend::Weakest, Blend::Average] {
            method = method.push(with_hint(
                choice(
                    blend.name(),
                    draft.blend == blend,
                    Some(Event::Draft(gear::Link { blend, ..draft })),
                ),
                blend.hint(),
            ));
        }
        let reset_label = if self.editing_link.is_some() {
            "取消编辑"
        } else {
            "清空勾选"
        };
        body = body.push(
            method.push(
                button(text(reset_label).size(12).align_x(Center))
                    .width(Length::Fill)
                    .padding([5, 6])
                    .on_press_maybe(
                        (draft.factors != 0 || self.editing_link.is_some())
                            .then(|| action(Event::EditLink(None))),
                    )
                    .style(|_, s| epic::button_style(ButtonKind::Ghost, s)),
            ),
        );
        let mut weight_row = grid_row("权重");
        for weight in 1..=3 {
            weight_row = weight_row.push(choice(
                ["常规", "偏重", "核心"][usize::from(weight - 1)],
                weight == draft.weight,
                Some(Event::Draft(gear::Link { weight, ..draft })),
            ));
        }
        let tag = Link(draft);
        let exists = self.tags.contains(&tag);
        let replace = self
            .tags
            .iter()
            .any(|&other| matches!(other, Link(_)) && tag.conflicts(other));
        let ready = draft.valid() && !exists && self.link_available(draft, goal);
        let name = if exists {
            "已添加"
        } else if self.editing_link.is_some() || replace {
            "保存修改"
        } else {
            "添加组合"
        };
        body = body.push(
            weight_row.push(
                button(text(name).size(12).font(title_font()).align_x(Center))
                    .width(Length::Fill)
                    .padding([5, 6])
                    .on_press_maybe(ready.then(|| action(Event::ToggleTag(tag))))
                    .style(move |_, s| {
                        epic::button_style(
                            if ready {
                                ButtonKind::Primary
                            } else {
                                ButtonKind::Secondary
                            },
                            s,
                        )
                    }),
            ),
        );
        let saved: Vec<Tag> = self
            .tags
            .iter()
            .copied()
            .filter(|tag| tag.as_link().is_some())
            .collect();
        if !saved.is_empty() {
            body = body.push(section_rule()).push(
                text(format!("已添加组合（{}）", saved.len()))
                    .size(12)
                    .font(title_font())
                    .color(epic::MUTED),
            );
            for tag in saved {
                let label = if let Link(link) = tag {
                    link.label()
                } else {
                    tag.label().to_string()
                };
                let edit = button(text(label).size(12).color(epic::GOLD))
                    .width(Length::Fill)
                    .style(|_, s| epic::button_style(ButtonKind::Ghost, s))
                    .on_press(action(Event::EditLink(Some(tag))));
                body = body.push(
                    row![
                        edit,
                        button(text("移除").size(12))
                            .padding([5, 10])
                            .style(|_, s| epic::button_style(ButtonKind::Danger, s))
                            .on_press(action(Event::ToggleTag(tag)))
                    ]
                    .align_y(Center),
                );
            }
        }
        body.into()
    }

    fn tag_button(&self, tag: Tag, label: String, enabled: bool) -> Element<'static, Message> {
        let active = self.tags.contains(&tag);
        choice(
            label,
            active,
            (enabled || active).then_some(Event::ToggleTag(tag)),
        )
    }

    fn set_tags(&self) -> Element<'static, Message> {
        let mut grid = column![].spacing(4);
        for (r, sets) in SETS.chunks(4).enumerate() {
            let mut line = if r == 0 {
                grid_row("套装偏好")
            } else {
                grid_row("")
            };
            for (j, &(_, name, _)) in sets.iter().enumerate() {
                let i = r * 4 + j;
                let enabled = !self.excluded[i]
                    && match i {
                        4 => self.current().is_some_and(|h| h.crit_rate_score_cap() > 0.),
                        6 => self.current().is_some_and(|h| h.crit),
                        _ => true,
                    };
                let tag = Prefer(i);
                let active = self.tags.contains(&tag);
                let label = row![icon(20 + i, 18), text(name).size(13).width(32)]
                    .align_y(Center)
                    .spacing(7);
                line = line.push(
                    button(
                        container(label)
                            .center_x(Length::Fill)
                            .height(HEIGHT)
                            .align_y(Center),
                    )
                    .width(Length::Fill)
                    .padding(0)
                    .style(move |_, s| chip_style(active, s))
                    .on_press_maybe((enabled || active).then_some(action(Event::ToggleTag(tag)))),
                );
            }
            grid = grid.push(line);
        }
        grid.into()
    }
}

fn section_rule() -> Element<'static, Message> {
    container(Space::new())
        .width(Length::Fill)
        .height(1)
        .style(|_| container::Style {
            background: Some(epic::MUTED.scale_alpha(0.26).into()),
            ..Default::default()
        })
        .into()
}

fn link_hint(tag: Tag) -> String {
    tag.as_link()
        .map(|link| link.label())
        .unwrap_or_else(|| tag.label().to_owned())
}

fn link_choice(
    label: impl Into<String>,
    tag: Tag,
    event: Option<Event>,
) -> Element<'static, Message> {
    with_hint(choice(label, true, event), link_hint(tag))
}

fn with_hint(
    content: Element<'static, Message>,
    hint: impl Into<String>,
) -> Element<'static, Message> {
    tooltip(
        content,
        container(
            text(hint.into())
                .size(12)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        )
        .max_width(300),
        tooltip::Position::Top,
    )
    .delay(epic::TIP_DETAIL)
    .padding(8)
    .gap(5)
    .snap_within_viewport(true)
    .style(epic::well_style)
    .into()
}

fn grid_row(name: &'static str) -> iced::widget::Row<'static, Message> {
    row![
        container(text(name).font(title_font()).size(13))
            .center_x(GUTTER)
            .center_y(HEIGHT)
    ]
    .spacing(GAP)
    .align_y(Center)
}

fn choice(
    label: impl Into<String>,
    active: bool,
    event: Option<Event>,
) -> Element<'static, Message> {
    let label = label.into();
    button(
        container(motion::mark(&label, active, text(label.clone()).size(13)))
            .center_x(Length::Fill)
            .height(HEIGHT)
            .align_y(Center),
    )
    .width(Length::Fill)
    .padding(0)
    .style(move |_, s| chip_style(active, s))
    .on_press_maybe(event.map(action))
    .into()
}

fn chip_style(active: bool, status: button::Status) -> button::Style {
    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let (bg, fg, edge) = if status == button::Status::Disabled && !active {
        (
            epic::SURFACE.scale_alpha(0.35),
            epic::SUBTLE,
            iced::Color::TRANSPARENT,
        )
    } else if active {
        (
            epic::GOLD.scale_alpha(0.1),
            epic::GOLD,
            epic::GOLD.scale_alpha(0.62),
        )
    } else if hover {
        (epic::SURFACE, epic::TEXT, epic::GOLD.scale_alpha(0.48))
    } else {
        (epic::SURFACE, epic::MUTED, iced::Color::TRANSPARENT)
    };
    button::Style {
        background: Some(bg.into()),
        text_color: fg,
        border: iced::Border {
            width: 1.,
            radius: 6.into(),
            color: edge,
        },
        ..Default::default()
    }
}

impl ShopBotApp {
    pub(in crate::ui::main_window) fn gear_tags(&self) -> Element<'_, Message> {
        let state = &self.fitting;
        let goal = state.goal();
        let automatic = state.style.is_none()
            && state.tags.is_empty()
            && state.analysis.is_none()
            && goal.damage_skill.is_none();
        let auto = button(
            row![auto_icon(), text("智能推荐").size(13)]
                .align_y(Center)
                .spacing(5),
        )
        .padding([5, 9])
        .style(popup_item_style(automatic))
        .on_press(action(Event::ResetTags));
        let header = row![
            text("配装目标").size(17).font(title_font()),
            Space::new().width(Length::Fill),
            state.tag_help(&goal),
            auto,
            action_button_sized(
                "完成",
                Message::Dismiss,
                ButtonKind::Secondary,
                13.,
                [5, 12]
            )
        ]
        .height(32)
        .spacing(8)
        .align_y(Center);
        let content = match state.tag_page {
            Page::Basics => state.basics(),
            Page::Hero => state.hero_tags(&goal),
            Page::Links => state.links(&goal),
        };
        let mut body = column![content].spacing(10).width(Length::Fill);
        if state.tag_page == Page::Basics {
            body = body.push(section_rule()).push(state.set_tags());
        }
        let scroll = motion::slide(
            state.tag_page as usize,
            scrollable(body)
                .height(Length::Fill)
                .direction(slim_scroll())
                .style(epic::scrollable_style),
        );
        container(
            column![header, state.tabs(), scroll]
                .spacing(12)
                .height(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(epic::group_style)
        .into()
    }
}
