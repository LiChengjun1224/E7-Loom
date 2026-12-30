use super::*;
use iced::widget::column;
use std::sync::LazyLock;

pub(in super::super) fn artifact_role(item: &Accessory) -> &'static str {
    if item.role().is_empty() {
        return "通用";
    }
    ROLES
        .iter()
        .position(|key| *key == item.role())
        .map_or("职业未知", |index| JOBS[index])
}

/// 神器职业徽标：通用用神器槽位图标，其余用职业图标。
pub(in super::super) fn artifact_class_icon(
    item: &Accessory,
    size: u32,
) -> Option<Element<'static, Message>> {
    ROLES
        .iter()
        .position(|key| *key == item.role())
        .map(|index| icon(index, size).into())
        .or_else(|| local_facet_icon("cm_icon_pararti", size).map(Into::into))
}

/// 筛选下拉每个选项的专属图标（星级由调用方只显示星星，本函数不处理）。
fn facet_icon(tab: usize, slot: usize, label: &str) -> Option<Element<'static, Message>> {
    match (tab, slot) {
        (0 | 3, 0) => {
            let key = match label {
                "火焰" => "element_fire_icon",
                "寒气" => "element_water_icon",
                "自然" => "element_earth_icon",
                "光明" => "element_light_icon",
                "黑暗" => "element_dark_icon",
                "以太" => "element_aether_icon",
                _ => return None,
            };
            local_facet_icon(key, 17).map(Into::into)
        }
        (0, 1) | (3, 1) => JOBS
            .iter()
            .position(|job| *job == label)
            .map(|index| icon(index, 17).into()),
        (2, 0) => {
            if label == "通用" {
                local_facet_icon("cm_icon_pararti", 17).map(Into::into)
            } else {
                JOBS.iter()
                    .position(|job| *job == label)
                    .map(|index| icon(index, 17).into())
            }
        }
        (0 | 3, 2) => {
            let key = match label {
                "白羊座" => "ram",
                "金牛座" => "bull",
                "双子座" => "twins",
                "巨蟹座" => "crab",
                "狮子座" => "lion",
                "处女座" => "maiden",
                "天秤座" => "scales",
                "天蝎座" => "scorpion",
                "射手座" => "archer",
                "摩羯座" => "goat",
                "水瓶座" => "waterbearer",
                "双鱼座" => "fish",
                _ => return None,
            };
            local_facet_icon(&format!("cm_icon_zodiac_{key}"), 17).map(Into::into)
        }
        (1, 0) => SLOTS
            .iter()
            .position(|name| *name == label)
            .map(|index| slot_icon(index, 17).into()),
        (1, 1) | (3, 4) => SETS
            .iter()
            .position(|entry| entry.1 == label)
            .map(|index| icon(20 + index, 18).into()),
        (1, 2) => MAIN_NAMES
            .iter()
            .position(|name| *name == label)
            .map(|index| icon(6 + if index < 8 { index } else { index - 8 }, 17).into()),
        (1, 3) | (2, 2) => local_facet_icon(
            if label == "已佩戴" {
                "icon_filter_equip"
            } else {
                "icon_filter_equip_not"
            },
            17,
        )
        .map(Into::into),
        _ => None,
    }
}

pub(super) fn set_counts(data: &Snapshot, plan: &Plan) -> [u8; SETS.len()] {
    let mut counts = [0; SETS.len()];
    if let Some(inventory) = &data.inventory {
        for id in &plan.pieces {
            if let Some(&position) = data.indices.get(id) {
                counts[inventory.items[position].set] += 1;
            }
        }
    }
    counts
}

pub(super) fn matches_plan_sets(data: &Snapshot, plan: &Plan, selected: &Selection) -> bool {
    if selected.is_empty() {
        return true;
    }
    let counts = set_counts(data, plan);
    // 选 1 套时按包含匹配；选 2 套及以上时要求至少同时激活 2 套不同的所选套装
    //（即 2 套严格交集，3 套及以上覆盖所有两两/三三组合，且保持增选单调不丢失结果）。
    let required = selected.len().min(2);
    let matched = (0..SETS.len())
        .filter(|&set| counts[set] >= SETS[set].2 && selected.contains(SETS[set].1))
        .count();
    matched >= required
}

pub(super) fn active_sets(data: &Snapshot, plan: &Plan) -> impl Iterator<Item = usize> {
    set_counts(data, plan)
        .into_iter()
        .enumerate()
        .flat_map(|(set, count)| std::iter::repeat_n(set, usize::from(count / SETS[set].2)))
}

/// 各页签的筛选分组（标题 + 选项值），按钮面与浮层菜单共用。
type FacetGroup = (&'static str, &'static [&'static str]);

fn hero_facets() -> Vec<FacetGroup> {
    vec![
        ("属性", &ELEMENTS),
        ("职业", &JOBS),
        ("星座", &SIGNS),
        ("初始星级", &STARS[2..]),
    ]
}

pub(in super::super) fn hero_traits_for_filter(hero: &Hero) -> [&'static str; 4] {
    [
        element_info(&hero.element).1,
        role(hero).1,
        hero.sign(),
        STARS
            .get(gear::battle::stars(hero).saturating_sub(1) as usize)
            .copied()
            .unwrap_or(""),
    ]
}

pub(in super::super) type Selection = std::collections::BTreeSet<String>;

pub(in super::super) fn toggle_choice(selected: &mut Selection, value: String) {
    if value.starts_with("全部") {
        selected.clear();
    } else if !selected.remove(&value) {
        selected.insert(value);
    }
}

pub(in super::super) fn matches_hero(filters: &[Selection], traits: [&str; 4]) -> bool {
    filters
        .iter()
        .zip(traits)
        .all(|(filter, value)| filter.is_empty() || filter.contains(value))
}

pub(in super::super) fn matches_hero_status(
    filter: &Selection,
    owned: bool,
    all_stored: bool,
) -> bool {
    if filter.is_empty() {
        return true;
    }
    let label = if !owned {
        "未拥有"
    } else if all_stored {
        "库存"
    } else {
        "已拥有"
    };
    filter.contains(label)
}

pub(super) fn facet_groups(tab: usize) -> &'static [FacetGroup] {
    static SET_NAMES: LazyLock<[&str; SETS.len()]> = LazyLock::new(|| SETS.map(|set| set.1));
    static GROUPS: LazyLock<[Vec<FacetGroup>; 4]> = LazyLock::new(|| {
        [
            {
                let mut groups = hero_facets();
                groups.push(("状态", &OWNERSHIP));
                groups
            },
            vec![
                ("部位", &SLOTS),
                ("套装", &*SET_NAMES),
                ("主属性", &MAIN_NAMES),
                ("佩戴", &WORN),
            ],
            vec![
                (
                    "职业",
                    &["通用", "骑士", "战士", "盗贼", "射手", "魔导士", "精灵师"],
                ),
                ("星级", &STARS),
                ("佩戴", &WORN[..2]),
            ],
            {
                let mut groups = hero_facets();
                groups.push(("套装", &*SET_NAMES));
                groups
            },
        ]
    });
    &GROUPS[tab]
}

impl State {
    pub(super) fn accepts(&self, data: &Snapshot, catalog: &Catalog, index: usize) -> bool {
        let matches = |slot: usize, value: &str| {
            self.filters[slot].is_empty() || self.filters[slot].contains(value)
        };
        let accepts_hero = |id: &str| {
            self.filters[..4].iter().all(Selection::is_empty)
                || catalog
                    .heroes
                    .get(id)
                    .is_some_and(|hero| matches_hero(&self.filters, hero_traits_for_filter(hero)))
        };
        match self.tab {
            0 => {
                let owned = index < data.heroes.len();
                let all_stored = owned
                    && catalog
                        .heroes
                        .get(&data.atlas[index])
                        .is_some_and(|hero| hero_all_stored(data.inventory.as_deref(), hero));
                matches_hero_status(&self.filters[4], owned, all_stored)
                    && accepts_hero(&data.atlas[index])
            }
            1 => {
                let piece = &data.inventory.as_ref().unwrap().items[index];
                let main = if piece.main.percent && piece.main.index < 3 {
                    piece.main.index + 8
                } else {
                    piece.main.index
                };
                let status_ok = self.filters[3].is_empty()
                    || (self.filters[3].contains("库存") && piece.stored)
                    || (self.filters[3].contains("已佩戴") && !piece.owner.is_empty())
                    || (self.filters[3].contains("未佩戴")
                        && piece.owner.is_empty()
                        && !piece.stored);
                matches(0, SLOTS[piece.slot])
                    && matches(1, SETS[piece.set].1)
                    && matches(2, MAIN_NAMES[main])
                    && status_ok
            }
            2 => {
                let artifact = &data.artifacts[index];
                matches(0, artifact.item.map_or("职业未知", artifact_role))
                    && matches(
                        1,
                        artifact
                            .item
                            .and_then(|item| STARS.get(usize::from(item.grade).wrapping_sub(1)))
                            .copied()
                            .unwrap_or(""),
                    )
                    && matches(2, WORN[usize::from(artifact.owner.is_empty())])
            }
            _ => {
                let plan = &data.plans[index];
                accepts_hero(&plan.hero) && matches_plan_sets(data, plan, &self.filters[4])
            }
        }
    }

    pub(in super::super) fn filter_bar(&self) -> Element<'static, Message> {
        self.facets().filter_bar()
    }

    pub(super) fn facets(&self) -> Facets<'_> {
        Facets {
            tab: self.tab,
            filters: &self.filters,
            open: self.open_facet,
            toggle: |slot| message(Command::FacetMenu(slot)),
            choose: |slot, value| message(Command::Facet(slot, value)),
            clear: message(Command::Clear),
        }
    }
}

pub(in super::super) struct Facets<'a> {
    pub tab: usize,
    pub filters: &'a [Selection],
    pub open: Option<usize>,
    pub toggle: fn(usize) -> Message,
    pub choose: fn(usize, String) -> Message,
    pub clear: Message,
}

const SET_MENU_WIDTH: f32 = 244.;
const FACET_WIDTH: f32 = 128.;
const FACET_GAP: f32 = 8.;
const FACET_HEIGHT: f32 = 34.;
pub(super) const SEARCH_WIDTH: f32 = 320.;

impl Facets<'_> {
    fn width(&self) -> f32 {
        if facet_groups(self.tab).len() > 4 {
            116.
        } else {
            FACET_WIDTH
        }
    }

    pub(in super::super) fn filter_bar(&self) -> Element<'static, Message> {
        let slots = facet_groups(self.tab);
        let mut bar = row![].spacing(FACET_GAP).align_y(Center);
        for (slot, (title, _values)) in slots.iter().enumerate() {
            let all = if matches!(self.tab, 0 | 3) && slot == 3 {
                "初始星级".to_owned()
            } else {
                format!("全部{title}")
            };
            let active = !self.filters[slot].is_empty();
            let count = self.filters[slot].len();
            let selected = if count > 1 {
                format!("{title} · {count}")
            } else if active {
                self.filters[slot].first().unwrap().clone()
            } else {
                all
            };
            let tint = if active { epic::GOLD } else { epic::MUTED };
            // 下拉按钮面：专属图标+文字（星级只显示星星图标）。
            let mut face = row![].spacing(6).height(Length::Fill).align_y(Center);
            if matches!((self.tab, slot), (0 | 3, 3) | (2, 1)) && count == 1 {
                let grade = STARS
                    .iter()
                    .position(|name| *name == selected)
                    .map_or(0, |index| index as u8 + 1);
                face = face.push(stars(grade, false));
            } else {
                if count == 1
                    && let Some(picture) = facet_icon(self.tab, slot, &selected)
                {
                    face = face.push(picture);
                }
                face = face.push(text(selected.clone()).size(13).color(tint));
            }
            face = face
                .push(Space::new().width(Length::Fill))
                .push(glyph('\u{e071}', 13.).color(epic::SUBTLE));
            let is_open = self.open == Some(slot);
            let wide_menu = matches!((self.tab, slot), (1, 1) | (3, 4));
            let face = button(face)
                .width(self.width())
                .height(FACET_HEIGHT)
                .padding([0, 10])
                .on_press((self.toggle)(slot))
                .style(move |_, status| {
                    let mut style = epic::button_style(ButtonKind::Secondary, status);
                    if is_open {
                        style.border.color = epic::BORDER_HI;
                        if !wide_menu {
                            style.border.radius.bottom_left = 0.;
                            style.border.radius.bottom_right = 0.;
                        }
                    }
                    style
                });
            let face: Element<'static, Message> = if count > 1 {
                let items: Vec<_> = self.filters[slot].iter().cloned().collect();
                tooltip(
                    face,
                    container(
                        text(format!("已选：{}", items.join("、")))
                            .size(12)
                            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                    )
                    .max_width(320),
                    tooltip::Position::Bottom,
                )
                .delay(epic::TIP_DETAIL)
                .padding(6)
                .style(epic::well_style)
                .into()
            } else {
                face.into()
            };
            bar = bar.push(motion::change(&selected, 0, face));
        }
        let active_count: usize = self.filters.iter().map(Selection::len).sum();
        let clear_label = if active_count > 0 {
            format!("清空筛选 ({active_count})")
        } else {
            "清空筛选".to_owned()
        };
        bar.push(
            button(
                row![glyph('\u{e148}', 14.), text(clear_label).size(13)]
                    .spacing(6)
                    .height(Length::Fill)
                    .align_y(Center),
            )
            .height(FACET_HEIGHT)
            .padding([0, 10])
            .on_press(self.clear.clone())
            .style(|_, status| epic::button_style(ButtonKind::Secondary, status)),
        )
        .into()
    }

    pub(in super::super) fn results<'a>(
        &self,
        open: Option<usize>,
        grid: Element<'a, Message>,
    ) -> Element<'a, Message> {
        use iced::widget::opaque;
        let mut content = stack![
            container(grid)
                .padding(iced::Padding::default().top(FACET_GAP))
                .height(Length::Fill)
                .width(Length::Fill)
        ];
        if let Some(slot) = open
            && let Some(menu) = self.facet_options(slot)
        {
            let backdrop = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                .on_press((self.toggle)(slot));
            let left = slot as f32 * (self.width() + FACET_GAP);
            let offset = if matches!((self.tab, slot), (1, 1) | (3, 4)) {
                left - (SET_MENU_WIDTH - self.width()) / 2.
            } else {
                left
            };
            content = content.push(opaque(backdrop)).push(
                container(motion::menu(
                    slot,
                    opaque(mouse_area(menu).on_press((self.toggle)(slot))),
                ))
                .padding(iced::Padding::default().left(offset)),
            );
        }
        content.into()
    }

    pub(in super::super) fn facet_options(&self, slot: usize) -> Option<Element<'static, Message>> {
        let groups = facet_groups(self.tab);
        let (title, values) = groups.get(slot)?;
        let all = format!("全部{title}");
        let active = !self.filters[slot].is_empty();
        let option = |value: &str| {
            let chosen = if value == all {
                !active
            } else {
                self.filters[slot].contains(value)
            };
            let mut line = row![].spacing(6).height(28).align_y(Center);
            if matches!((self.tab, slot), (0 | 3, 3) | (2, 1)) && value != all.as_str() {
                let grade = STARS
                    .iter()
                    .position(|name| *name == value)
                    .map_or(0, |index| index as u8 + 1);
                line = line.push(stars(grade, false));
            } else {
                if value != all.as_str()
                    && let Some(picture) = facet_icon(self.tab, slot, value)
                {
                    line = line.push(picture);
                }
                line = line.push(text(value.to_string()).size(13).color(if chosen {
                    epic::GOLD
                } else {
                    epic::TEXT
                }));
            }
            if *title == "套装" {
                // 两侧为勾选标记预留相同宽度，选中时图文不移动。
                line = row![
                    Space::new().width(13),
                    container(line).center_x(Length::Fill)
                ]
                .height(28)
                .align_y(Center);
            } else {
                line = line.push(Space::new().width(Length::Fill));
            }
            let check: Element<'static, Message> = if chosen {
                container(glyph('\u{e070}', 13.).color(epic::GOLD))
                    .center_x(13)
                    .into()
            } else {
                Space::new().width(13).into()
            };
            line = line.push(motion::mark(value, chosen, check));
            button(line)
                .width(Length::Fill)
                .padding([0, 4])
                .on_press((self.choose)(slot, value.to_string()))
                .style(|_, status| {
                    let mut style = epic::button_style(ButtonKind::Ghost, status);
                    style.border = iced::Border::default();
                    style
                })
        };
        if *title == "套装" {
            let section = |size: u8| {
                let mut list = column![
                    container(text(format!("{size} 件套")).size(13).color(epic::GOLD))
                        .center_x(Length::Fill)
                        .height(21)
                        .align_y(Center)
                ]
                .width(Length::Fill);
                for &(_, name, pieces) in &SETS {
                    if pieces == size {
                        list = list.push(option(name));
                    }
                }
                list
            };
            let table = row![section(4), section(2)].spacing(2);
            return Some(
                container(
                    column![
                        option(&all),
                        scrollable(table)
                            .direction(scrollable::Direction::Vertical(
                                scrollable::Scrollbar::hidden(),
                            ))
                            .height(Length::Shrink)
                    ]
                    .spacing(1),
                )
                .width(SET_MENU_WIDTH)
                .padding(3)
                .style(epic::well_style)
                .into(),
            );
        }
        let mut options = column![option(&all)];
        for value in *values {
            options = options.push(option(value));
        }
        let body: Element<'static, Message> = if values.len() + 1 > 13 {
            scrollable(options)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::hidden(),
                ))
                .height(364.)
                .style(epic::scrollable_style)
                .into()
        } else {
            options.into()
        };
        Some(
            container(body)
                .width(self.width())
                .padding(iced::Padding {
                    top: 0.,
                    right: 1.,
                    bottom: 1.,
                    left: 1.,
                })
                .style(|theme| {
                    let mut style = epic::well_style(theme);
                    style.border.color = epic::BORDER_HI;
                    style.border.radius = 0.into();
                    style
                })
                .into(),
        )
    }
}

pub(in super::super) fn visible_rows(
    rows: usize,
    stride: f32,
    offset: f32,
    height: f32,
) -> std::ops::Range<usize> {
    let offset = offset.clamp(0., (rows as f32 * stride - height).max(0.));
    let first = (offset / stride).floor() as usize;
    let end = ((offset + height) / stride).ceil() as usize;
    first.saturating_sub(1)..end.saturating_add(1).min(rows)
}

pub(super) fn owner_name(catalog: &Catalog, owner: &str) -> String {
    if owner.is_empty() {
        return "未佩戴".into();
    }
    catalog
        .heroes
        .get(owner)
        .map_or_else(|| owner.into(), |hero| hero.name.clone())
}

pub(super) struct Description {
    pub(super) name: String,
    pub(super) value: String,
    pub(super) art: String,
    pub(super) slot: Option<usize>,
}

impl Description {
    pub(super) fn image(&self, size: u32) -> Element<'static, Message> {
        self.image_alpha(size, 1.0)
    }

    pub(super) fn image_alpha(&self, size: u32, alpha: f32) -> Element<'static, Message> {
        if let Some(picture) = artwork(&self.art, size) {
            picture.opacity(alpha).into()
        } else if let Some(slot) = self.slot {
            icon(14 + slot, size).opacity(alpha).into()
        } else {
            container(
                text(self.name.chars().next().unwrap_or('？').to_string())
                    .size(18)
                    .color(epic::TEXT.scale_alpha(alpha)),
            )
            .center(size)
            .style(move |theme| {
                let mut style = epic::well_style(theme);
                if let Some(iced::Background::Color(color)) = style.background {
                    style.background = Some(color.scale_alpha(alpha).into());
                }
                style
            })
            .into()
        }
    }
}

pub(super) fn instance_number(data: &Snapshot, catalog: &Catalog, plan: &Plan) -> Option<usize> {
    if let (Some(db), Some(hero), Some(id)) = (
        &data.inventory,
        catalog.heroes.get(&plan.hero),
        &plan.instance,
    ) {
        let mut rows = Worn::instances(&db.worn, hero);
        if Worn::instances(&db.worn, hero).nth(1).is_some()
            && let Some(i) = rows.position(|r| r.instance.as_ref() == Some(id))
        {
            return Some(i + 1);
        }
    }
    None
}

pub(in super::super) fn unowned_portrait(
    portrait: Element<'static, Message>,
    compact: bool,
) -> Element<'static, Message> {
    let tag = container(
        text("未拥有")
            .size(if compact { 10 } else { 12 })
            .color(epic::MUTED),
    )
    .padding([1, 3])
    .style(epic::well_style);
    stack![
        portrait,
        container(tag)
            .align_bottom(Length::Fill)
            .center_x(Length::Fill)
    ]
    .into()
}

pub(in super::super) fn hero_all_stored(inventory: Option<&Inventory>, hero: &Hero) -> bool {
    let Some(inventory) = inventory else {
        return false;
    };
    let mut copies = Worn::instances(&inventory.worn, hero);
    let Some(first) = copies.next() else {
        return false;
    };
    first.stored && copies.all(|record| record.stored)
}

pub(super) fn plan_is_stored(data: &Snapshot, catalog: &Catalog, plan: &Plan) -> bool {
    let Some(inventory) = data.inventory.as_deref() else {
        return false;
    };
    let Some(mut hero) = catalog.heroes.get(&plan.hero).cloned() else {
        return false;
    };
    hero.instance.clone_from(&plan.instance);
    Worn::for_hero(&inventory.worn, &hero).is_some_and(|record| record.stored)
}

pub(in super::super) const BETA_COLOR: iced::Color = iced::Color::from_rgb8(0xB0, 0x7D, 0xF0);

pub(in super::super) fn beta_portrait(
    portrait: Element<'static, Message>,
    compact: bool,
) -> Element<'static, Message> {
    let tag = container(
        text("Beta")
            .size(if compact { 10 } else { 11 })
            .font(title_font())
            .color(iced::Color::from_rgb8(0xEB, 0xDD, 0xFF)),
    )
    .padding(if compact { [1, 4] } else { [2, 5] })
    .style(|_| container::Style {
        background: Some(epic::SURFACE_HI.into()),
        border: iced::Border {
            width: 1.,
            color: BETA_COLOR,
            radius: 5.into(),
        },
        ..Default::default()
    });
    stack![
        portrait,
        container(tag)
            .align_bottom(Length::Fill)
            .center_x(Length::Fill)
    ]
    .into()
}

pub(in super::super) fn storage_portrait(
    portrait: Element<'static, Message>,
    compact: bool,
) -> Element<'static, Message> {
    let tag = container(
        text("库存")
            .size(if compact { 10 } else { 11 })
            .font(title_font())
            .color(iced::Color::from_rgb8(0xD7, 0xEC, 0xF5)),
    )
    .padding(if compact { [1, 4] } else { [2, 5] })
    .style(|_| container::Style {
        background: Some(epic::SURFACE_HI.into()),
        border: iced::Border {
            width: 1.,
            color: epic::BLUE,
            radius: 5.into(),
        },
        ..Default::default()
    });
    stack![
        portrait,
        container(tag)
            .align_bottom(Length::Fill)
            .center_x(Length::Fill)
    ]
    .into()
}

pub(super) fn plan_portrait(
    picture: Element<'static, Message>,
    number: Option<usize>,
    role: Option<(&'static str, iced::Color, iced::Color, iced::Color)>,
    stored: bool,
) -> Element<'static, Message> {
    plan_portrait_alpha(picture, number, role, stored, 1.0)
}

pub(super) fn plan_portrait_alpha(
    picture: Element<'static, Message>,
    number: Option<usize>,
    role: Option<(&'static str, iced::Color, iced::Color, iced::Color)>,
    stored: bool,
    alpha: f32,
) -> Element<'static, Message> {
    if number.is_none() && role.is_none() && !stored {
        return picture;
    }
    let role_layer: Element<'static, Message> = role.map_or_else(
        || Space::new().into(),
        |(label, background, foreground, border)| {
            let badge = container(
                text(label)
                    .size(11)
                    .font(title_font())
                    .color(foreground.scale_alpha(alpha)),
            )
            .padding([2, 5])
            .style(move |_| container::Style {
                background: Some(background.scale_alpha(alpha).into()),
                border: iced::Border {
                    width: 1.,
                    color: border.scale_alpha(alpha),
                    radius: 5.into(),
                },
                ..Default::default()
            });
            container(badge)
                .align_left(Length::Fill)
                .align_top(Length::Fill)
                .into()
        },
    );
    let stored_layer: Element<'static, Message> = if stored {
        let badge = container(
            text("库存")
                .size(11)
                .font(title_font())
                .color(iced::Color::from_rgb8(0xD7, 0xEC, 0xF5).scale_alpha(alpha)),
        )
        .padding([2, 5])
        .style(move |_| container::Style {
            background: Some(epic::SURFACE_HI.scale_alpha(alpha).into()),
            border: iced::Border {
                width: 1.,
                color: epic::BLUE.scale_alpha(alpha),
                radius: 5.into(),
            },
            ..Default::default()
        });
        container(badge)
            .align_right(Length::Fill)
            .align_top(Length::Fill)
            .into()
    } else {
        Space::new().into()
    };
    let number_layer: Element<'static, Message> = number.map_or_else(
        || Space::new().into(),
        |number| {
            let badge = container(
                text(format!("{number}号机"))
                    .size(12)
                    .font(title_font())
                    .color(iced::Color::from_rgb8(34, 27, 17).scale_alpha(alpha)),
            )
            .padding([2, 5])
            .style(move |_| container::Style {
                background: Some(AMBER.scale_alpha(alpha).into()),
                border: iced::Border {
                    width: 1.,
                    color: iced::Color::BLACK.scale_alpha(alpha),
                    radius: 6.into(),
                },
                ..Default::default()
            });
            container(badge)
                .align_right(Length::Fill)
                .align_bottom(Length::Fill)
                .into()
        },
    );
    stack![picture, number_layer, role_layer, stored_layer].into()
}

pub(super) fn description(
    data: &Snapshot,
    catalog: &Catalog,
    tab: usize,
    index: usize,
) -> Description {
    match tab {
        1 => {
            let piece = &data.inventory.as_ref().unwrap().items[index];
            let set = SETS[piece.set].1;
            Description {
                name: piece.model.as_ref().map_or_else(
                    || format!("{set}套 · {}", SLOTS[piece.slot]),
                    |model| model.name.clone(),
                ),
                value: format!("{} 分", piece.equipment_score()),
                art: piece
                    .model
                    .as_ref()
                    .map_or_else(String::new, |model| format!("item/{}", model.icon)),
                slot: Some(piece.slot),
            }
        }
        2 => {
            let artifact = &data.artifacts[index];
            Description {
                name: artifact.name.clone(),
                value: artifact
                    .level
                    .map_or_else(|| "等级未知".into(), |level| format!("+{level}")),
                art: artifact
                    .item
                    .map_or_else(String::new, |item| item.icon.clone()),
                slot: None,
            }
        }
        _ => {
            let key = if tab == 0 {
                &data.atlas[index]
            } else {
                &data.plans[index].hero
            };
            Description {
                name: owner_name(catalog, key),
                value: if tab == 0 {
                    catalog
                        .heroes
                        .get(key)
                        .map(|h| format!("初始 {} 星", gear::battle::stars(h)))
                        .unwrap_or_default()
                } else {
                    format!("#{:02}", index + 1)
                },
                art: format!("hero/{key}"),
                slot: None,
            }
        }
    }
}

// 缩略图与详情不构造搜索索引。仅在输入查询且记录通过筛选时生成一次。
pub(super) fn search_text(data: &Snapshot, catalog: &Catalog, tab: usize, index: usize) -> String {
    use std::fmt::Write;
    let record = description(data, catalog, tab, index);
    let mut text = record.name;
    if tab == 3
        && let Some(number) = instance_number(data, catalog, &data.plans[index])
    {
        write!(text, " {number}号机").unwrap();
    }
    match tab {
        1 => {
            let piece = &data.inventory.as_ref().unwrap().items[index];
            write!(
                text,
                " Lv.{} +{}  ·  {}  ·  {} {} {}",
                piece.level,
                piece.enhance,
                SETS[piece.set].1,
                piece.main,
                piece.id,
                SLOTS[piece.slot]
            )
            .unwrap();
            for sub in &piece.subs {
                write!(text, " {sub}").unwrap();
            }
            if piece.stored {
                text.push_str(" 库存");
            }
        }
        2 => {
            let artifact = &data.artifacts[index];
            write!(
                text,
                " {} {}  ·  {}",
                record.value,
                artifact.item.map_or("职业未知", artifact_role),
                owner_name(catalog, &artifact.owner)
            )
            .unwrap();
            if let Some(item) = artifact.item {
                write!(text, " {} {}", item.alias, item.code).unwrap();
            }
        }
        _ => {
            let id = if tab == 0 {
                &data.atlas[index]
            } else {
                &data.plans[index].hero
            };
            let hero = catalog.heroes.get(id);
            let stored = hero.is_some_and(|h| {
                if tab == 0 {
                    hero_all_stored(data.inventory.as_deref(), h)
                } else {
                    plan_is_stored(data, catalog, &data.plans[index])
                }
            });
            text.push_str(if !data.heroes.contains(id) {
                " 未拥有"
            } else if stored {
                " 库存"
            } else {
                " 已拥有"
            });
            if tab == 0 {
                if let Some(hero) = hero {
                    write!(
                        text,
                        " {}  ·  {}  ·  {}",
                        element_info(&hero.element).1,
                        role(hero).1,
                        hero.sign()
                    )
                    .unwrap();
                }
            } else {
                text.push_str(if !data.plans[index].complete() {
                    data.plans[index].missing_label()
                } else {
                    " 6 件装备"
                });
            }
            write!(text, " {id}").unwrap();
            if tab == 3 {
                write!(
                    text,
                    " {}",
                    if data.plans[index].role == PlanRole::Copy {
                        "备选方案 配装副本"
                    } else {
                        "配装"
                    }
                )
                .unwrap();
            }
            if let Some(hero) = hero {
                if hero.beta {
                    text.push_str(" Beta beta 测试 未上线");
                }
                write!(text, " {}", hero.english).unwrap();
            }
        }
    }
    write!(text, " {}", record.value).unwrap();
    text.to_lowercase()
}
