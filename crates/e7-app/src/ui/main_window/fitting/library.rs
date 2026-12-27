use super::*;

mod artifacts;
mod detail;
mod sources;
use gear::vault::{self, Entry, Plan, PlanRole, Snapshot};
use iced::widget::column;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::LazyLock;

const TABS: [&str; 4] = ["英雄图鉴", "装备库", "神器库", "配装库"];
const TILE_HEIGHT: [f32; 4] = [168., 102., 164., 168.];
const TILE_MIN_WIDTH: [f32; 4] = [152., 214., 130., 152.];
const GAP: f32 = 10.;
const SCROLL_GUTTER: f32 = 15.; // slim_scroll：滚动条 4 + 两侧各 1 + 间隔 9。
const JOBS: [&str; 6] = ["骑士", "战士", "盗贼", "射手", "魔导士", "精灵师"];
const ELEMENTS: [&str; 6] = ["火焰", "寒气", "自然", "光明", "黑暗", "以太"];
const SIGNS: [&str; 12] = [
    "白羊座",
    "金牛座",
    "双子座",
    "巨蟹座",
    "狮子座",
    "处女座",
    "天秤座",
    "天蝎座",
    "射手座",
    "摩羯座",
    "水瓶座",
    "双鱼座",
];
const WORN: [&str; 3] = ["已佩戴", "未佩戴", "库存"];
const OWNERSHIP: [&str; 3] = ["已拥有", "未拥有", "库存"];
const STARS: [&str; 5] = ["1 星", "2 星", "3 星", "4 星", "5 星"];

pub(super) fn artifact_role(item: &Accessory) -> &'static str {
    if item.role().is_empty() {
        return "通用";
    }
    ROLES
        .iter()
        .position(|key| *key == item.role())
        .map_or("职业未知", |index| JOBS[index])
}

/// 神器职业徽标：通用用神器槽位图标，其余用职业图标。
pub(super) fn artifact_class_icon(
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

fn set_counts(data: &Snapshot, plan: &Plan) -> [u8; SETS.len()] {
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

fn matches_plan_sets(data: &Snapshot, plan: &Plan, selected: &Selection) -> bool {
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

fn active_sets(data: &Snapshot, plan: &Plan) -> impl Iterator<Item = usize> {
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

pub(super) fn hero_traits_for_filter(hero: &Hero) -> [&'static str; 4] {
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

pub(super) type Selection = std::collections::BTreeSet<String>;

pub(super) fn toggle_choice(selected: &mut Selection, value: String) {
    if value.starts_with("全部") {
        selected.clear();
    } else if !selected.remove(&value) {
        selected.insert(value);
    }
}

pub(super) fn matches_hero(filters: &[Selection], traits: [&str; 4]) -> bool {
    filters
        .iter()
        .zip(traits)
        .all(|(filter, value)| filter.is_empty() || filter.contains(value))
}

pub(super) fn matches_hero_status(filter: &Selection, owned: bool, all_stored: bool) -> bool {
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

fn facet_groups(tab: usize) -> &'static [FacetGroup] {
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
    fn accepts(&self, data: &Snapshot, catalog: &Catalog, index: usize) -> bool {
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

    fn filter_bar(&self) -> Element<'static, Message> {
        self.facets().filter_bar()
    }

    fn facets(&self) -> Facets<'_> {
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

pub(super) struct Facets<'a> {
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
const SEARCH_WIDTH: f32 = 320.;

impl Facets<'_> {
    fn width(&self) -> f32 {
        if facet_groups(self.tab).len() > 4 {
            116.
        } else {
            FACET_WIDTH
        }
    }

    pub(super) fn filter_bar(&self) -> Element<'static, Message> {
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
                all.clone()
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
                    text(format!("已选：{}", items.join("、"))).size(12),
                    tooltip::Position::Bottom,
                )
                .delay(Duration::from_millis(250))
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

    pub(super) fn results<'a>(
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

    pub(super) fn facet_options(&self, slot: usize) -> Option<Element<'static, Message>> {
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
                            .height(Length::Shrink)
                            .style(epic::scrollable_style)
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

pub(super) fn visible_rows(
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

fn tile(data: &Snapshot, catalog: &Catalog, tab: usize, index: usize) -> Element<'static, Message> {
    if tab == 1 {
        let inventory = data.inventory.as_deref().unwrap();
        let piece = &inventory.items[index];
        return button(piece_card(piece, Some(inventory), catalog, false))
            .padding([7, 6])
            .width(Length::Fill)
            .height(TILE_HEIGHT[tab])
            .on_press(message(Command::Select(index)))
            .style(|_, status| epic::list_item_style(false, status))
            .into();
    }
    let record = description(data, catalog, tab, index);
    let mut badges = row![].spacing(8).align_y(Center);
    let accent = if tab == 0 {
        let hero = &catalog.heroes[&data.atlas[index]];
        let (element, label) = element_info(&hero.element);
        let (job, job_name) = role(hero);
        let symbols = [
            (
                local_facet_icon(&format!("element_{element}_icon"), 19),
                label,
            ),
            (Some(icon(job, 19)), job_name),
            (artwork(&format!("zodiac/{}", hero.zodiac), 19), hero.sign()),
        ];
        for (picture, caption) in symbols {
            if let Some(picture) = picture {
                badges = badges.push(
                    tooltip(picture, text(caption).size(12), tooltip::Position::Top)
                        .padding(4)
                        .style(epic::well_style),
                );
            }
        }
        match element {
            "aether" => epic::GOLD,
            "fire" => epic::RED,
            "water" => epic::BLUE,
            "earth" => epic::GREEN,
            "light" => AMBER,
            _ => iced::Color::from_rgb8(179, 149, 231),
        }
    } else {
        if !data.plans[index].complete() {
            let label = data.plans[index].missing_label();
            badges = badges.push(text(label).size(12).color(epic::MUTED));
        }
        for set in active_sets(data, &data.plans[index]) {
            badges = badges.push(icon(20 + set, 22));
        }
        epic::GOLD
    };
    let hero_stars = if tab == 0 {
        catalog
            .heroes
            .get(&data.atlas[index])
            .map_or(0, gear::battle::stars)
    } else {
        0
    };
    let portrait = record.image(78);
    let portrait = if tab == 0 && index >= data.heroes.len()
        || tab == 3 && !data.heroes.contains(&data.plans[index].hero)
    {
        unowned_portrait(portrait, false)
    } else if tab == 0 {
        let all_stored = catalog
            .heroes
            .get(&data.atlas[index])
            .is_some_and(|hero| hero_all_stored(data.inventory.as_deref(), hero));
        if all_stored {
            storage_portrait(portrait, false)
        } else {
            portrait
        }
    } else if tab == 3 {
        let plan = &data.plans[index];
        let role = if plan.role == PlanRole::Copy {
            Some(("备选", epic::SURFACE_HI, epic::TEXT, epic::BLUE))
        } else if plan.complete()
            && data
                .inventory
                .as_deref()
                .is_some_and(|inventory| !plan.is_worn(inventory, catalog, &data.indices))
        {
            Some(("未穿戴", epic::SURFACE_HI, epic::TEXT, AMBER))
        } else {
            None
        };
        plan_portrait(
            portrait,
            instance_number(data, catalog, plan),
            role,
            plan_is_stored(data, catalog, plan),
        )
    } else {
        portrait
    };
    let name: Element<'static, Message> = if tab == 0 {
        column![
            text(record.name)
                .size(13)
                .font(title_font())
                .line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(16.)))
                .wrapping(iced::widget::text::Wrapping::None)
                .align_x(Center),
            stars(hero_stars, false),
        ]
        .spacing(3)
        .align_x(Center)
        .into()
    } else {
        text(record.name)
            .size(13)
            .font(title_font())
            .line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(16.)))
            .wrapping(iced::widget::text::Wrapping::None)
            .align_x(Center)
            .into()
    };
    let body = column![
        portrait,
        container(name)
            .center_x(Length::Fill)
            .center_y(36)
            .clip(true),
        badges.height(22)
    ]
    .align_x(Center)
    .spacing(6)
    .width(Length::Fill);
    button(body)
        .padding([10, 6])
        .width(Length::Fill)
        .height(TILE_HEIGHT[tab])
        .on_press(message(Command::Select(index)))
        .style(move |_, status| {
            let active = matches!(
                status,
                iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
            );
            iced::widget::button::Style {
                background: Some(epic::SURFACE.into()),
                text_color: epic::TEXT,
                border: iced::Border::default()
                    .rounded(7)
                    .width(if active { 2 } else { 1 })
                    .color(accent.scale_alpha(if active { 0.95 } else { 0.22 })),
                ..Default::default()
            }
        })
        .into()
}

fn ghost_plan_tile(
    data: &Snapshot,
    catalog: &Catalog,
    index: usize,
    alpha: f32,
) -> Element<'static, Message> {
    let plan = &data.plans[index];
    let record = description(data, catalog, 3, index);
    let mut badges = row![].spacing(8).align_y(Center);
    if !plan.complete() {
        badges = badges.push(
            text(plan.missing_label())
                .size(12)
                .color(epic::MUTED.scale_alpha(alpha)),
        );
    }
    for set in active_sets(data, plan) {
        badges = badges.push(icon(20 + set, 22).opacity(alpha));
    }
    let portrait = record.image_alpha(78, alpha);
    let portrait = if !data.heroes.contains(&plan.hero) {
        unowned_portrait(portrait, false)
    } else {
        let role = (plan.role == PlanRole::Copy).then_some((
            "备选",
            epic::SURFACE_HI.scale_alpha(alpha),
            epic::TEXT.scale_alpha(alpha),
            epic::BLUE.scale_alpha(alpha),
        ));
        plan_portrait_alpha(
            portrait,
            instance_number(data, catalog, plan),
            role,
            plan_is_stored(data, catalog, plan),
            alpha,
        )
    };
    let name = text(record.name)
        .size(13)
        .font(title_font())
        .line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(16.)))
        .wrapping(iced::widget::text::Wrapping::None)
        .align_x(Center)
        .color(epic::TEXT.scale_alpha(alpha));
    let body = column![
        portrait,
        container(name)
            .center_x(Length::Fill)
            .center_y(36)
            .clip(true),
        badges.height(22)
    ]
    .align_x(Center)
    .spacing(6)
    .width(Length::Fill);
    container(body)
        .padding([10, 6])
        .width(Length::Fill)
        .height(TILE_HEIGHT[3])
        .style(move |_| container::Style {
            background: Some(epic::SURFACE.scale_alpha(0.92 * alpha).into()),
            border: iced::Border::default()
                .rounded(7)
                .width(1)
                .color(epic::GOLD.scale_alpha(0.22 * alpha)),
            ..Default::default()
        })
        .into()
}

#[derive(Debug, Clone)]
pub enum Command {
    Browse,
    Preview(PathBuf),
    Manage,
    Refresh,
    UseCurrent,
    Move(String, bool),
    AskRemove(Option<String>),
    Remove(String),
    Switch(Entry),
    Confirm,
    Cancel,
    CollectRoster,
    InstallRoster,
    Ready(Result<Option<Loaded>, String>),
    Tab(usize),
    Filter(String),
    SortArtifacts,
    FacetMenu(usize),
    Facet(usize, String),
    Clear,
    Select(usize),
    Scroll(f32),
    EquipAt(usize),
    Install,
    SaveCopy,
    SwitchPrimary(usize),
    ReapplyPrimary(usize),
    AskDeletePlan(Option<usize>),
    DeletePlan(usize),
    Instance(String, String),
}

#[derive(Clone, Debug)]
pub enum Loaded {
    Index(Vec<Entry>),
    Preview(Arc<Snapshot>),
    Saved {
        entries: Vec<Entry>,
        revision: Arc<vault::PlanRevision>,
        dir: PathBuf,
        confirmed: bool,
    },
    Active {
        entries: Vec<Entry>,
        data: Option<Arc<Snapshot>>,
        error: String,
        switch: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CardKey {
    hash: u64,
    occurrence: u32,
}

fn card_keys(data: &Snapshot, tab: usize, indices: &[usize]) -> Vec<CardKey> {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut seen: HashMap<u64, u32> = HashMap::new();
    indices
        .iter()
        .map(|&index| {
            let mut hasher = DefaultHasher::new();
            tab.hash(&mut hasher);
            if tab == 3 {
                let plan = &data.plans[index];
                plan.hero.hash(&mut hasher);
                plan.instance.hash(&mut hasher);
                plan.pieces.hash(&mut hasher);
            } else {
                index.hash(&mut hasher);
            }
            let hash = hasher.finish();
            let occurrence = seen.entry(hash).or_insert(0);
            let key = CardKey {
                hash,
                occurrence: *occurrence,
            };
            *occurrence += 1;
            key
        })
        .collect()
}

const DELETE_GHOST_DELAY: f32 = 0.025;
const DELETE_GHOST_DURATION: f32 = 0.165;
const REFLOW_DELAY: f32 = 0.055;
const REFLOW_SLIDE_DURATION: f32 = 0.245;
const REFLOW_STAGGER_STEP: f32 = 0.014;
const REFLOW_MAX_STAGGER: f32 = 0.084;

#[derive(Clone)]
struct DeletingCard {
    data: Arc<Snapshot>,
    index: usize,
    old_grid_index: usize,
}

#[derive(Clone)]
struct CardMotion {
    started: Instant,
    duration: f32,
    deleted_pos: usize,
    /// `CardKey -> (old_grid_pos, new_grid_pos)`，避免连删叠加时重复计算位移。
    from: HashMap<CardKey, (usize, usize)>,
    ghost: Option<DeletingCard>,
}

impl CardMotion {
    fn ghost_progress(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        ((elapsed - DELETE_GHOST_DELAY) / DELETE_GHOST_DURATION).clamp(0., 1.)
    }

    fn card_delay(&self, from_pos: usize) -> f32 {
        let rank = from_pos.abs_diff(self.deleted_pos).saturating_sub(1);
        REFLOW_DELAY + (rank as f32 * REFLOW_STAGGER_STEP).min(REFLOW_MAX_STAGGER)
    }

    fn card_progress(&self, now: Instant, from_pos: usize) -> f32 {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        ((elapsed - self.card_delay(from_pos)) / REFLOW_SLIDE_DURATION).clamp(0., 1.)
    }

    fn deadline(&self) -> Instant {
        self.started + Duration::from_secs_f32(self.duration)
    }

    fn ghost_tile<'a>(
        &'a self,
        catalog: &'a Catalog,
        ghost: &'a DeletingCard,
    ) -> Element<'a, Message> {
        let render = move |alpha| ghost_plan_tile(&ghost.data, catalog, ghost.index, alpha);
        let initial = render(1. - motion::ease_out(self.ghost_progress(Instant::now())));
        motion::animate(initial, move |now| {
            use window::RedrawRequest::{NextFrame, Wait};
            let progress = motion::ease_out(self.ghost_progress(now));
            motion::Frame {
                offset: iced::Vector::new(0., 10. * progress * progress),
                scale: 1. - 0.14 * progress,
                interactive: false,
                redraw: if progress < 1. { NextFrame } else { Wait },
                replacement: Some(render(1. - progress)),
            }
        })
    }
}

#[derive(Default)]
pub(super) struct State {
    pub(super) entries: Vec<Entry>,
    manager: Option<Page>,
    pub(super) initialized: bool,
    remove: Option<String>,
    pub(super) active: Option<Arc<Snapshot>>,
    pub(super) preview: Option<Arc<Snapshot>>,
    catalog_only: OnceCell<Snapshot>,
    pub(super) busy: bool,
    error: String,
    tab: usize,
    query: String,
    filters: [Selection; 5],
    open_facet: Option<usize>,
    offset: f32,
    matches: OnceCell<Vec<usize>>,
    artifact_groups: OnceCell<Vec<Vec<usize>>>,
    ascending: bool,
    search_text: OnceCell<Vec<OnceCell<String>>>,
    pub(super) selected: Option<usize>,
    confirm_delete_plan: Option<usize>,
    // 图鉴详情里选中的号机；换英雄或刷新数据时回到第一台。
    hero_instance: Option<String>,
    motion: Vec<CardMotion>,
    // 与 matches 同步失效，连删时只保留最新网格的键，所有补位帧共享。
    motion_keys: OnceCell<Vec<CardKey>>,
}

impl State {
    pub(super) fn motion_deadline(&self) -> Option<Instant> {
        self.motion.iter().map(CardMotion::deadline).max()
    }

    pub(super) fn prune_motion(&mut self, now: Instant) {
        self.motion.retain(|motion| motion.deadline() > now);
        if self.motion.is_empty() {
            self.motion_keys.take();
        }
    }

    fn clear_motion(&mut self) {
        self.motion.clear();
        self.motion_keys.take();
    }

    fn plan_keys(&self, data: &Snapshot, tiles: &[usize]) -> &[CardKey] {
        self.motion_keys.get_or_init(|| card_keys(data, 3, tiles))
    }

    /// 每个可见卡片只在布局时查找移动路径，后续帧复用已排版的卡片。
    fn reflow(
        &self,
        item: Element<'static, Message>,
        key: CardKey,
        columns: usize,
        width: f32,
        stride: f32,
    ) -> Element<'_, Message> {
        let mut steps = Vec::new();
        for motion in &self.motion {
            let Some(&(old, new)) = motion.from.get(&key) else {
                continue;
            };
            if old == new {
                continue;
            }
            let offset = iced::Vector::new(
                ((old % columns) as f32 - (new % columns) as f32) * (width + GAP),
                ((old / columns) as f32 - (new / columns) as f32) * stride,
            );
            steps.push((motion, old, offset));
        }
        if steps.is_empty() {
            return item;
        }
        motion::animate(item, move |now| {
            use window::RedrawRequest::{NextFrame, Wait};
            let mut offset = iced::Vector::ZERO;
            let mut scale = 1.0_f32;
            let mut remaining = 0.0_f32;
            for &(motion, old, delta) in &steps {
                let eased = motion::ease_out(motion.card_progress(now, old));
                let rest = 1. - eased;
                remaining = remaining.max(rest);
                offset += delta * rest;
                if delta.y != 0. {
                    // 跨行沿弧线抬起，略缩小避让相邻卡片。
                    let lift = 4. * eased * rest;
                    offset.y -= 16. * lift;
                    scale = scale.min(1. - 0.065 * lift);
                }
            }
            motion::Frame {
                offset,
                scale,
                interactive: remaining < 0.08,
                redraw: if remaining > 0. { NextFrame } else { Wait },
                replacement: None,
            }
        })
    }

    fn display_data(&self, catalog: &Catalog) -> Option<&Snapshot> {
        self.preview
            .as_deref()
            .or(self.active.as_deref())
            .or_else(|| {
                (self.initialized && !self.busy).then(|| {
                    self.catalog_only
                        .get_or_init(|| Snapshot::catalog_only(catalog))
                })
            })
    }

    pub(super) fn refresh_catalog(&mut self, catalog: &Catalog) {
        self.catalog_only.take();
        for data in [&mut self.active, &mut self.preview].into_iter().flatten() {
            Arc::make_mut(data).refresh_atlas(catalog);
        }
        self.invalidate_matches();
    }

    fn reset_view(&mut self) -> Task<Message> {
        self.invalidate_matches();
        self.query.clear();
        self.filters = Default::default();
        self.open_facet = None;
        self.selected = None;
        self.hero_instance = None;
        self.reset_grid()
    }

    pub(super) fn invalidate_matches(&mut self) {
        self.matches.take();
        self.motion_keys.take();
        self.artifact_groups.take();
        self.search_text.take();
    }

    fn reset_grid(&mut self) -> Task<Message> {
        // 同一页的筛选和连续输入仅更新下标，复用搜索文本。
        self.matches.take();
        self.artifact_groups.take();
        self.offset = 0.;
        self.clear_motion();
        iced::widget::operation::snap_to(
            "vault-list",
            iced::widget::operation::RelativeOffset::START,
        )
    }

    fn matching_indices(&self, data: &Snapshot, catalog: &Catalog, count: usize) -> &[usize] {
        self.matches.get_or_init(|| {
            let query = self.query.trim().to_lowercase();
            let search = (!query.is_empty()).then(|| {
                self.search_text
                    .get_or_init(|| vec![OnceCell::new(); count])
            });
            let mut indices: Vec<usize> = (0..count)
                .filter(|&index| self.accepts(data, catalog, index))
                .filter(|&index| {
                    search.is_none_or(|texts| {
                        texts[index]
                            .get_or_init(|| search_text(data, catalog, self.tab, index))
                            .contains(&query)
                    })
                })
                .collect();
            match self.tab {
                0 => indices.sort_by_key(|&index| {
                    (
                        index >= data.heroes.len(),
                        catalog.hero_sort_key(&data.atlas[index]),
                    )
                }),
                3 => indices.sort_by_key(|&index| {
                    let plan = &data.plans[index];
                    (
                        catalog.hero_sort_key(&plan.hero),
                        plan.instance.as_deref().unwrap_or(""),
                        u8::from(matches!(plan.role, PlanRole::Copy)),
                        index,
                    )
                }),
                _ => {}
            }
            indices
        })
    }
}

fn message(command: Command) -> Message {
    action(Event::Library(command))
}

fn load(
    dir: &std::path::Path,
    command: Command,
    catalog: Option<Arc<Catalog>>,
    previous: Option<Arc<Snapshot>>,
    plan: Option<(Arc<Inventory>, Vec<Plan>)>,
    external: Option<PathBuf>,
) -> Result<Option<Loaded>, String> {
    let catalog = || catalog.as_deref().ok_or("英雄资料尚未就绪");
    let removed = matches!(command, Command::Remove(_));
    let entries = match command {
        Command::Browse | Command::Preview(_) => {
            let path = match command {
                Command::Preview(path) => path,
                _ => match gear::browse(true) {
                    Some(path) => path,
                    None => return Ok(None),
                },
            };
            Source::selected(path.clone())?;
            let data = Snapshot::read_without_local(&path, &vault::loadouts_folder(), catalog()?)?;
            return Ok(Some(Loaded::Preview(Arc::new(data))));
        }
        Command::Confirm => {
            let data = previous.ok_or("没有待入库数据")?;
            let (entries, revision) = (*data).clone().confirm_latest(dir, catalog()?)?;
            return Ok(Some(Loaded::Saved {
                entries,
                revision: Arc::new(revision),
                dir: dir.to_owned(),
                confirmed: true,
            }));
        }
        Command::Move(key, up) => {
            return vault::move_source(dir, &key, up)
                .map(Loaded::Index)
                .map(Some);
        }
        Command::Switch(entry) => {
            let entries = vault::entries(dir)?;
            if !entries.contains(&entry) {
                return Err("数据源已移除".into());
            }
            let data = Snapshot::open(dir, entry.clone(), catalog()?)?;
            vault::remember_source(dir, &entry)?;
            return Ok(Some(Loaded::Active {
                entries,
                data: Some(Arc::new(data)),
                error: String::new(),
                switch: true,
            }));
        }
        Command::Remove(key) => {
            let entries = vault::remove_source(dir, &key)?;
            if previous.is_some_and(|data| entries.contains(&data.entry)) || external.is_some() {
                return Ok(Some(Loaded::Index(entries)));
            }
            entries
        }
        Command::CollectRoster => {
            let (inventory, additions) = plan
                .filter(|(_, plans)| !plans.is_empty())
                .ok_or("没有可收藏的配装")?;
            let entries = vault::entries(dir)?;
            let key = inventory.key();
            let Some(entry) = entries.iter().find(|entry| entry.key == key).cloned() else {
                let mut data = Snapshot::read(&inventory.path, catalog()?)?;
                if data.entry.key != key {
                    return Err("外部文件已变化，请重新导入并生成配装".into());
                }
                data.plans.extend(additions);
                return Ok(Some(Loaded::Preview(Arc::new(data))));
            };
            let mut data = Snapshot::open(dir, entry.clone(), catalog()?)?;
            let revision = data.collect_plans(dir, &additions)?;
            vault::clear_plan_undo(dir, key);
            if previous.is_some_and(|data| data.entry == entry) {
                return Ok(Some(Loaded::Saved {
                    entries,
                    revision: Arc::new(revision),
                    dir: dir.to_owned(),
                    confirmed: false,
                }));
            }
            data.activate_revision(dir, catalog()?, revision);
            vault::remember_source(dir, &entry)?;
            return Ok(Some(Loaded::Active {
                entries,
                data: Some(Arc::new(data)),
                error: String::new(),
                switch: false,
            }));
        }
        Command::Refresh => {
            // 外部文件是当前数据源时，图鉴/装备库/神器库跟随该文件，而不是停留在旧的库内快照。
            if let Some(path) = external {
                let data = Snapshot::read(&path, catalog()?)?;
                return Ok(Some(Loaded::Active {
                    entries: vault::entries(dir)?,
                    data: Some(Arc::new(data)),
                    error: String::new(),
                    switch: false,
                }));
            }
            vault::entries(dir)?
        }
        _ => return Ok(None),
    };
    let mut errors = Vec::new();
    let mut data = None;
    let last = vault::last_source(dir, &entries);
    let fallback = entries
        .iter()
        .filter(|entry| removed && Some(*entry) != last.as_ref());
    for entry in last.iter().chain(fallback) {
        match Snapshot::open(dir, entry.clone(), catalog()?) {
            Ok(snapshot) => {
                if Some(entry) != last.as_ref()
                    && let Err(reason) = vault::remember_source(dir, entry)
                {
                    errors.push(reason);
                }
                data = Some(Arc::new(snapshot));
                break;
            }
            Err(reason) => errors.push(format!("{} · {reason}，请切换或重新导入", entry.name)),
        }
    }
    Ok(Some(Loaded::Active {
        entries,
        data,
        error: errors.join("，"),
        switch: false,
    }))
}

impl Fitting {
    pub(super) fn owned_ids(&self) -> &[String] {
        if self.using_library_source()
            || self
                .library
                .active
                .as_ref()
                .zip(self.inventory.as_ref())
                .is_some_and(|(snapshot, data)| snapshot.entry.key == data.key())
        {
            return self
                .library
                .active
                .as_ref()
                .map_or(&[], |data| data.heroes.as_slice());
        }
        let (Some(catalog), Some(inventory)) = (&self.catalog, &self.inventory) else {
            return &[];
        };
        self.external_heroes
            .get_or_init(|| gear::roster::imported(catalog, inventory))
    }

    pub(super) fn sync_library_inventory(&mut self) {
        if self.using_library_source()
            && let Some(data) = &mut self.library.active
        {
            let data = Arc::make_mut(data);
            data.inventory.clone_from(&self.inventory);
            if let Some(catalog) = &self.catalog {
                data.align_worn_roles(catalog);
            }
            self.library.invalidate_matches();
        }
    }

    pub(super) fn library_name(&self) -> Option<&str> {
        self.library
            .active
            .as_ref()
            .filter(|_| self.using_library_source())
            .map(|data| data.entry.name.as_str())
    }

    pub(super) fn using_library_source(&self) -> bool {
        self.source.as_ref().is_some_and(|source| source.library)
    }

    fn bind_library_source(&mut self) {
        let active = self.library.active.as_ref();
        let inventory = active.and_then(|data| data.inventory.clone());
        if self.using_library_source()
            && self
                .inventory
                .as_ref()
                .zip(inventory.as_ref())
                .is_some_and(|(old, current)| Arc::ptr_eq(old, current))
        {
            return;
        }
        self.request += 1;
        self.polling = false;
        self.opening = false;
        self.stamp = None;
        self.source_error.clear();
        self.changes.clear();
        self.picker.invalidate();
        self.inventory = inventory;
        self.external_heroes.take();
        self.source = Some(Source::library());
        self.shared = false;
        self.status = match active {
            Some(data) => format!("资源库 · {}", data.entry.name),
            None => "未选择数据源".into(),
        };
    }

    fn use_library_source(&mut self) {
        let unchanged = self
            .inventory
            .as_ref()
            .zip(
                self.library
                    .active
                    .as_ref()
                    .and_then(|data| data.inventory.as_ref()),
            )
            .is_some_and(|(old, current)| Arc::ptr_eq(old, current) || old.same_loadout(current));
        self.bind_library_source();
        if unchanged {
            return;
        }
        self.hero.clear();
        self.instance = None;
        self.focus_imported_hero();
        self.reset();
    }

    pub(super) fn managing_sources(&self) -> bool {
        self.library.manager.is_some() && self.library.preview.is_none()
    }
}

fn displaced_notice(
    base: &str,
    plans: &[Plan],
    before: &Inventory,
    after: &Inventory,
    catalog: &Catalog,
    indices: &HashMap<String, usize>,
    exclude: (&str, Option<&str>),
) -> String {
    let mut names = Vec::new();
    for plan in plans {
        if plan.role != PlanRole::Primary
            || !plan.complete()
            || (plan.hero.as_str(), plan.instance.as_deref()) == exclude
        {
            continue;
        }
        if plan.is_worn(before, catalog, indices) && !plan.is_worn(after, catalog, indices) {
            let name = catalog
                .heroes
                .get(&plan.hero)
                .map_or(plan.hero.as_str(), |hero| hero.name.as_str());
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    if names.is_empty() {
        base.to_owned()
    } else {
        format!("{base}（已卸下：{}）", names.join("、"))
    }
}

impl ShopBotApp {
    pub(in crate::ui::main_window) fn close_library_facets(&mut self) {
        self.fitting.library.open_facet = None;
        self.fitting.library.confirm_delete_plan = None;
        if !self.fitting.library.busy {
            self.fitting.library.remove = None;
        }
        self.fitting.library.manager = None;
    }

    pub(in crate::ui::main_window) fn open_library(&mut self) -> Task<Message> {
        if self.fitting.catalog.is_none() || self.fitting.library.busy {
            return Task::none();
        }
        if self.fitting.library.initialized
            || self.fitting.library.active.is_some()
            || self.fitting.library.preview.is_some()
        {
            return iced::widget::operation::scroll_to(
                "vault-list",
                iced::widget::operation::AbsoluteOffset {
                    x: 0.,
                    y: self.fitting.library.offset,
                },
            );
        }
        self.library_event(Command::Refresh)
    }

    fn saved_plan_action(&mut self, command: Command, dir: PathBuf) -> Task<Message> {
        let state = &mut self.fitting;
        if state.running || state.opening || state.importing_capture() || state.library.busy {
            return Task::none();
        }
        if state.library.preview.is_some() {
            state.notify(Notice::Warning, "请先点击右上角「确认入库」保存当前文件");
            return Task::none();
        }
        if !state.using_library_source() {
            state.notify(Notice::Warning, "请先在「数据源管理」中切换到库内档案");
            return Task::none();
        }
        let Some(catalog) = state.catalog.clone() else {
            return Task::none();
        };
        match command {
            Command::Install | Command::SaveCopy => {
                if state.changed() {
                    return Task::none();
                }
                let Some(inventory) = state.inventory.clone() else {
                    return Task::none();
                };
                let Some(hero) = state.current().cloned() else {
                    return Task::none();
                };
                let Some(build) = state.plans.get(state.selected).cloned() else {
                    return Task::none();
                };
                let Some(active) = state
                    .library
                    .active
                    .as_ref()
                    .filter(|data| data.entry.key == inventory.key())
                else {
                    state.notify(Notice::Warning, "请先点击「确认入库」保存当前文件");
                    return Task::none();
                };
                let mut plan = match inventory.library_plan(&hero, &build, state.goal()) {
                    Ok(plan) => plan,
                    Err(error) => {
                        state.notify(Notice::Failure, error);
                        return Task::none();
                    }
                };
                let key = active.entry.key.clone();
                let expected_digest = active.plans_digest.clone();
                let existing = active.plans.clone();
                let mut updated = None;
                let (saved, message) = if matches!(command, Command::Install) {
                    plan.role = PlanRole::Primary;
                    let mut next = (*inventory).clone();
                    if let Err(error) = next.install_plan(&hero, &plan) {
                        state.notify(Notice::Failure, error);
                        return Task::none();
                    }
                    match vault::save_primary_checked(
                        &dir,
                        &key,
                        expected_digest.as_deref(),
                        existing.clone(),
                        plan.clone(),
                    ) {
                        Ok(saved) => {
                            vault::save_plan_undo(&dir, &key, &next.revision(), &existing);
                            let note = displaced_notice(
                                "已设为主配装，相关装备已自动换装",
                                &existing,
                                &inventory,
                                &next,
                                catalog.as_ref(),
                                &active.indices,
                                (&plan.hero, plan.instance.as_deref()),
                            );
                            updated = Some(Arc::new(next));
                            (saved, note)
                        }
                        Err(error) => {
                            let message = match next.restore_to(&inventory) {
                                Ok(()) => error,
                                Err(rollback) => format!("{error}（本地归属回滚失败：{rollback}）"),
                            };
                            state.notify(Notice::Failure, message);
                            return Task::none();
                        }
                    }
                } else {
                    plan.role = PlanRole::Copy;
                    match vault::save_copy_checked(
                        &dir,
                        &key,
                        expected_digest.as_deref(),
                        existing,
                        plan,
                    ) {
                        Ok(saved) => {
                            vault::clear_plan_undo(&dir, &key);
                            (saved, "已存为备选方案".to_owned())
                        }
                        Err(error) => {
                            state.notify(Notice::Failure, error);
                            return Task::none();
                        }
                    }
                };
                if let Some(active) = state.library.active.as_mut() {
                    let data = Arc::make_mut(active);
                    if let Some(inventory) = &updated {
                        data.inventory = Some(inventory.clone());
                    }
                    data.activate(&dir, catalog.as_ref(), saved);
                }
                if let Some(inventory) = updated {
                    state.inventory = Some(inventory);
                    state.invalidate();
                }
                state.library.invalidate_matches();
                state.library.selected = None;
                state.notify(Notice::Success, message);
                Task::none()
            }
            Command::SwitchPrimary(index) => {
                let Some(inventory) = state.inventory.clone() else {
                    state.notify(Notice::Failure, "当前没有装备数据，无法切换配装");
                    return Task::none();
                };
                let Some(active) = state
                    .library
                    .active
                    .as_ref()
                    .filter(|data| data.entry.key == inventory.key())
                else {
                    state.notify(Notice::Warning, "当前数据源与配装库不一致，请刷新后再试");
                    return Task::none();
                };
                let key = active.entry.key.clone();
                let expected_digest = active.plans_digest.clone();
                let previous_plans = active.plans.clone();
                let active_indices = active.indices.clone();
                let (mut saved, mut promoted) =
                    match vault::promote_copy(active.plans.clone(), index) {
                        Ok(result) => result,
                        Err(error) => {
                            state.notify(Notice::Failure, error);
                            return Task::none();
                        }
                    };
                let new_index = saved
                    .iter()
                    .position(|p| p.same_unit(&promoted) && p.role == PlanRole::Primary)
                    .or_else(|| saved.iter().position(|p| p.same_unit(&promoted)));
                let had_primary = active
                    .plans
                    .iter()
                    .any(|p| p.same_unit(&promoted) && p.role == PlanRole::Primary);
                let Some(mut hero) = catalog.heroes.get(&promoted.hero).cloned() else {
                    state.notify(Notice::Failure, "找不到方案对应的英雄");
                    return Task::none();
                };
                hero.instance.clone_from(&promoted.instance);
                if promoted.goal.is_none() {
                    let mut goal = Plan::imported_goal(&hero, &inventory);
                    goal.accessories = match goal.accessories.resolve(&hero, Some(&inventory)) {
                        Ok(accessories) => accessories,
                        Err(error) => {
                            state.notify(Notice::Failure, error);
                            return Task::none();
                        }
                    };
                    promoted.goal = Some(goal);
                    let primary = saved
                        .iter_mut()
                        .find(|p| p.same_unit(&promoted) && p.role == PlanRole::Primary)
                        .unwrap();
                    primary.goal.clone_from(&promoted.goal);
                }
                let mut next = (*inventory).clone();
                if let Err(error) = next.install_plan(&hero, &promoted) {
                    state.notify(Notice::Failure, error);
                    return Task::none();
                }
                if let Err(error) =
                    vault::write_saved_checked(&dir, &key, expected_digest.as_deref(), &saved)
                {
                    let message = match next.restore_to(&inventory) {
                        Ok(()) => error,
                        Err(rollback) => format!("{error}（本地归属回滚失败：{rollback}）"),
                    };
                    state.notify(Notice::Failure, message);
                    return Task::none();
                }
                vault::save_plan_undo(&dir, &key, &next.revision(), &previous_plans);
                let note = displaced_notice(
                    if had_primary {
                        "已设为主配装，原方案已转为备选"
                    } else {
                        "已设为主配装并更新装备"
                    },
                    &previous_plans,
                    &inventory,
                    &next,
                    catalog.as_ref(),
                    &active_indices,
                    (&promoted.hero, promoted.instance.as_deref()),
                );
                let updated = Arc::new(next);
                if let Some(active) = state.library.active.as_mut() {
                    let data = Arc::make_mut(active);
                    data.inventory = Some(updated.clone());
                    data.activate(&dir, catalog.as_ref(), saved);
                }
                state.inventory = Some(updated);
                state.invalidate();
                state.library.selected = new_index;
                state.library.invalidate_matches();
                state.library.prune_motion(Instant::now());
                state.notify(Notice::Success, note);
                Task::none()
            }
            Command::ReapplyPrimary(index) => {
                let Some(inventory) = state.inventory.clone() else {
                    state.notify(Notice::Failure, "当前没有装备数据，无法穿戴配装");
                    return Task::none();
                };
                let Some(active) = state
                    .library
                    .active
                    .as_ref()
                    .filter(|data| data.entry.key == inventory.key())
                else {
                    state.notify(Notice::Warning, "当前数据源与配装库不一致，请刷新后再试");
                    return Task::none();
                };
                let Some(plan) = active.plans.get(index).cloned() else {
                    state.notify(Notice::Failure, "配装方案不存在");
                    return Task::none();
                };
                if plan.role != PlanRole::Primary || !plan.complete() {
                    state.notify(Notice::Failure, "只有完整的主配装可以重新穿戴");
                    return Task::none();
                }
                let Some(mut hero) = catalog.heroes.get(&plan.hero).cloned() else {
                    state.notify(Notice::Failure, "找不到方案对应的英雄");
                    return Task::none();
                };
                hero.instance.clone_from(&plan.instance);
                let mut next = (*inventory).clone();
                if let Err(error) = next.install_plan(&hero, &plan) {
                    state.notify(Notice::Failure, error);
                    return Task::none();
                }
                vault::clear_plan_undo(&dir, &active.entry.key);
                let note = displaced_notice(
                    "已重新穿戴该主配装，相关装备已归属该英雄",
                    &active.plans,
                    &inventory,
                    &next,
                    catalog.as_ref(),
                    &active.indices,
                    (&plan.hero, plan.instance.as_deref()),
                );
                let updated = Arc::new(next);
                if let Some(active) = state.library.active.as_mut() {
                    let data = Arc::make_mut(active);
                    data.inventory = Some(updated.clone());
                    data.align_worn_roles(catalog.as_ref());
                }
                state.inventory = Some(updated);
                state.invalidate();
                state.library.invalidate_matches();
                state.notify(Notice::Success, note);
                Task::none()
            }
            Command::InstallRoster => {
                let Some(inventory) = state.inventory.clone() else {
                    state.notify(Notice::Failure, "当前没有装备数据，无法批量穿戴");
                    return Task::none();
                };
                let Some(report) = state.roster.clone() else {
                    state.notify(Notice::Failure, "没有可穿戴的全队配装方案");
                    return Task::none();
                };
                let Some(active) = state
                    .library
                    .active
                    .as_ref()
                    .filter(|data| data.entry.key == inventory.key())
                else {
                    state.notify(Notice::Warning, "请先点击「确认入库」保存当前文件");
                    return Task::none();
                };
                let entries = match inventory.roster_plans_with_heroes(&catalog, &report) {
                    Ok(entries) => entries,
                    Err(error) => {
                        state.notify(Notice::Failure, error);
                        return Task::none();
                    }
                };
                let key = active.entry.key.clone();
                let expected_digest = active.plans_digest.clone();
                let existing = active.plans.clone();
                let count = entries.len();
                let plans: Vec<Plan> = entries.iter().map(|(_, plan)| plan.clone()).collect();
                let mut next = (*inventory).clone();
                if let Err(error) = next.install_plans(&entries) {
                    state.notify(Notice::Failure, error);
                    return Task::none();
                }
                let saved = match vault::save_primaries_checked(
                    &dir,
                    &key,
                    expected_digest.as_deref(),
                    existing.clone(),
                    plans,
                ) {
                    Ok(saved) => saved,
                    Err(error) => {
                        let message = match next.restore_to(&inventory) {
                            Ok(()) => error,
                            Err(rollback) => format!("{error}（本地归属回滚失败：{rollback}）"),
                        };
                        state.notify(Notice::Failure, message);
                        return Task::none();
                    }
                };
                vault::save_plan_undo(&dir, &key, &next.revision(), &existing);
                let updated = Arc::new(next);
                if let Some(active) = state.library.active.as_mut() {
                    let data = Arc::make_mut(active);
                    data.inventory = Some(updated.clone());
                    data.activate(&dir, catalog.as_ref(), saved);
                }
                state.inventory = Some(updated);
                state.invalidate();
                state.library.invalidate_matches();
                state.library.selected = None;
                self.panel = None;
                state.notify(
                    Notice::Success,
                    format!("已为 {count} 位英雄一键穿戴为主配装"),
                );
                Task::none()
            }
            Command::AskDeletePlan(target) => {
                state.library.confirm_delete_plan = target;
                Task::none()
            }
            Command::DeletePlan(index) => {
                state.library.confirm_delete_plan = None;
                let Some(active) = state.library.active.as_ref() else {
                    return Task::none();
                };
                if state
                    .inventory
                    .as_ref()
                    .is_some_and(|inventory| active.entry.key != inventory.key())
                {
                    state.notify(Notice::Warning, "当前数据源与配装库不一致，请刷新后再试");
                    return Task::none();
                }
                let pre_delete = active.clone();
                let expected_digest = active.plans_digest.clone();
                let previous_plans = active.plans.clone();
                let active_indices = active.indices.clone();
                let (old_tiles, old_keys) = if state.library.tab == 3 {
                    let tiles = state
                        .library
                        .matching_indices(active, catalog.as_ref(), active.plans.len())
                        .to_vec();
                    let keys = state.library.plan_keys(active, &tiles).to_vec();
                    (tiles, Some(keys))
                } else {
                    (Vec::new(), None)
                };
                let key = active.entry.key.clone();
                let (mut saved, mut promoted) =
                    match vault::remove_plan(active.plans.clone(), index) {
                        Ok(result) => result,
                        Err(error) => {
                            state.notify(Notice::Failure, error);
                            return Task::none();
                        }
                    };
                let mut updated = None;
                let mut notice = (
                    Notice::Success,
                    if promoted.is_some() {
                        "已删除主配装，首个备选已自动升为主配装".to_owned()
                    } else {
                        "已删除配装方案".to_owned()
                    },
                );
                if let Some(copy) = promoted.as_mut() {
                    let install_error = match (
                        state.inventory.clone(),
                        catalog.heroes.get(&copy.hero).cloned(),
                    ) {
                        (Some(inventory), Some(mut hero)) => {
                            hero.instance.clone_from(&copy.instance);
                            if copy.goal.is_none() {
                                let mut goal = Plan::imported_goal(&hero, &inventory);
                                if let Ok(accessories) =
                                    goal.accessories.resolve(&hero, Some(&inventory))
                                {
                                    goal.accessories = accessories;
                                }
                                copy.goal = Some(goal);
                                if let Some(primary) = saved
                                    .iter_mut()
                                    .find(|p| p.same_unit(copy) && p.role == PlanRole::Primary)
                                {
                                    primary.goal.clone_from(&copy.goal);
                                }
                            }
                            let mut next = (*inventory).clone();
                            match next.install_plan(&hero, copy) {
                                Ok(()) => {
                                    if let Err(error) = vault::write_saved_checked(
                                        &dir,
                                        &key,
                                        expected_digest.as_deref(),
                                        &saved,
                                    ) {
                                        let message = match next.restore_to(&inventory) {
                                            Ok(()) => error,
                                            Err(rollback) => {
                                                format!("{error}（本地归属回滚失败：{rollback}）")
                                            }
                                        };
                                        state.notify(Notice::Failure, message);
                                        return Task::none();
                                    }
                                    vault::save_plan_undo(
                                        &dir,
                                        &key,
                                        &next.revision(),
                                        &previous_plans,
                                    );
                                    notice.1 = displaced_notice(
                                        &notice.1,
                                        &previous_plans,
                                        &inventory,
                                        &next,
                                        catalog.as_ref(),
                                        &active_indices,
                                        (&copy.hero, copy.instance.as_deref()),
                                    );
                                    updated = Some(Arc::new(next));
                                    None
                                }
                                Err(error) => Some(error),
                            }
                        }
                        (None, _) => Some("当前没有装备数据".into()),
                        (_, None) => Some("找不到该备选方案对应的英雄".into()),
                    };
                    if let Some(error) = install_error {
                        if let Err(save_error) = vault::write_saved_checked(
                            &dir,
                            &key,
                            expected_digest.as_deref(),
                            &saved,
                        ) {
                            state.notify(Notice::Failure, save_error);
                            return Task::none();
                        }
                        vault::clear_plan_undo(&dir, &key);
                        notice = (
                            Notice::Warning,
                            format!("已删除主配装并晋升备选，但自动穿戴失败：{error}"),
                        );
                    }
                } else if let Err(error) =
                    vault::write_saved_checked(&dir, &key, expected_digest.as_deref(), &saved)
                {
                    state.notify(Notice::Failure, error);
                    return Task::none();
                } else {
                    vault::clear_plan_undo(&dir, &key);
                }
                if let Some(active) = state.library.active.as_mut() {
                    let data = Arc::make_mut(active);
                    if let Some(inventory) = &updated {
                        data.inventory = Some(inventory.clone());
                    }
                    data.activate(&dir, catalog.as_ref(), saved);
                }
                if let Some(inventory) = updated {
                    state.inventory = Some(inventory);
                    state.invalidate();
                }
                let now = Instant::now();
                state.library.invalidate_matches();
                if state.library.tab == 3
                    && let Some(old_keys) = old_keys
                    && let Some(old_grid_index) = old_tiles.iter().position(|&i| i == index)
                    && let Some(active) = state.library.active.as_ref()
                {
                    let new_tiles = state.library.matching_indices(
                        active,
                        catalog.as_ref(),
                        active.plans.len(),
                    );
                    let new_positions: HashMap<CardKey, usize> = state
                        .library
                        .plan_keys(active, new_tiles)
                        .iter()
                        .copied()
                        .enumerate()
                        .map(|(pos, key)| (key, pos))
                        .collect();
                    let from: HashMap<CardKey, (usize, usize)> = old_keys
                        .iter()
                        .zip(old_tiles.iter())
                        .enumerate()
                        .filter(|(_, (_, raw))| **raw != index)
                        .filter_map(|(old_pos, (key, _))| {
                            let &new_pos = new_positions.get(key)?;
                            Some((*key, (old_pos, new_pos)))
                        })
                        .collect();
                    let max_card_end = from
                        .values()
                        .filter(|(old_pos, new_pos)| old_pos != new_pos)
                        .map(|(old_pos, _)| {
                            let rank = old_pos.abs_diff(old_grid_index).saturating_sub(1);
                            REFLOW_DELAY
                                + (rank as f32 * REFLOW_STAGGER_STEP).min(REFLOW_MAX_STAGGER)
                                + REFLOW_SLIDE_DURATION
                        })
                        .fold(0.0_f32, f32::max);
                    let duration = max_card_end.max(DELETE_GHOST_DELAY + DELETE_GHOST_DURATION);
                    state.library.motion.push(CardMotion {
                        started: now,
                        duration,
                        deleted_pos: old_grid_index,
                        from,
                        ghost: Some(DeletingCard {
                            data: pre_delete,
                            index,
                            old_grid_index,
                        }),
                    });
                    if state.library.motion.len() > 3 {
                        let overflow = state.library.motion.len() - 3;
                        state.library.motion.drain(..overflow);
                    }
                }
                self.panel = None;
                state.library.selected = None;
                state.notify(notice.0, notice.1);
                Task::none()
            }
            _ => Task::none(),
        }
    }

    pub(super) fn undo_last_build(&mut self, dir: PathBuf) -> Task<Message> {
        let state = &mut self.fitting;
        if state.running {
            return Task::none();
        }
        let Some((key, expected)) = state
            .inventory
            .as_ref()
            .map(|inventory| (inventory.key().to_owned(), inventory.revision()))
        else {
            return Task::none();
        };
        let sync_vault = state.using_library_source()
            && state
                .library
                .active
                .as_ref()
                .is_some_and(|data| data.entry.key == key);
        let Some(inventory) = state.inventory.as_mut().map(Arc::make_mut) else {
            return Task::none();
        };
        match inventory.undo_build() {
            Ok(()) => {
                let mut notice = (Notice::Success, "已撤销上次穿戴".to_owned());
                if sync_vault {
                    let digest = state
                        .library
                        .active
                        .as_ref()
                        .and_then(|data| data.plans_digest.as_deref());
                    match vault::undo_plans(&dir, &key, &expected, digest) {
                        Ok(Some(restored)) => {
                            if let (Some(data), Some(catalog)) =
                                (state.library.active.as_mut(), state.catalog.as_deref())
                            {
                                let data = Arc::make_mut(data);
                                data.inventory.clone_from(&state.inventory);
                                data.activate(&dir, catalog, restored);
                            }
                            notice.1 = "已撤销上次穿戴并恢复配装库方案".into();
                        }
                        Ok(None) => {
                            state.sync_library_inventory();
                            notice = (
                                Notice::Warning,
                                "已撤销上次穿戴（无匹配的方案备份，配装库方案未回退）".into(),
                            );
                        }
                        Err(error) => {
                            state.sync_library_inventory();
                            notice = (
                                Notice::Warning,
                                format!("已撤销本地穿戴，但配装库方案恢复失败：{error}"),
                            );
                        }
                    }
                } else {
                    state.sync_library_inventory();
                }
                state.library.invalidate_matches();
                state.accessories = Accessories::default();
                state.imprint = None;
                state.invalidate();
                state.notify(notice.0, notice.1);
            }
            Err(error) => state.notify(Notice::Failure, error),
        }
        Task::none()
    }

    pub(super) fn library_event(&mut self, command: Command) -> Task<Message> {
        if matches!(
            command,
            Command::Install
                | Command::SaveCopy
                | Command::SwitchPrimary(_)
                | Command::ReapplyPrimary(_)
                | Command::InstallRoster
                | Command::DeletePlan(_)
        ) {
            return self.saved_plan_action(command, vault::folder());
        }
        let state = &mut self.fitting;
        let using_library = state.using_library_source();
        if state.importing_capture()
            && matches!(
                command,
                Command::UseCurrent
                    | Command::Switch(_)
                    | Command::Confirm
                    | Command::EquipAt(_)
                    | Command::Remove(_)
            )
        {
            state.notify(Notice::Warning, "正在处理当前数据，请稍后再切换");
            return Task::none();
        }
        let library = &mut state.library;
        let mut plan = None;
        if (library.busy || state.opening && !matches!(command, Command::Refresh))
            && !matches!(command, Command::Ready(_) | Command::Scroll(_))
        {
            return Task::none();
        }
        match command {
            Command::Tab(tab) if tab >= TABS.len() => return Task::none(),
            Command::FacetMenu(slot) | Command::Facet(slot, _)
                if slot >= facet_groups(library.tab).len() =>
            {
                return Task::none();
            }
            Command::Manage => {
                library.remove = None;
                library.open_facet = None;
                if let Some(page) = library.manager.take() {
                    self.page = page;
                    return Task::none();
                }
                library.manager = Some(self.page);
                self.page = Page::Library;
                return Task::batch([self.gear_event(Event::Load), self.open_library()]);
            }
            Command::UseCurrent => {
                if library.preview.is_some()
                    || library
                        .active
                        .as_ref()
                        .is_none_or(|data| data.inventory.is_none())
                {
                    return Task::none();
                }
                library.manager = None;
                self.panel = None;
                if state
                    .inventory
                    .as_ref()
                    .zip(library.active.as_ref())
                    .is_none_or(|(current, snapshot)| {
                        current.key() != snapshot.entry.key
                            || snapshot
                                .inventory
                                .as_ref()
                                .is_some_and(|data| current.path != data.path)
                    })
                {
                    state.use_library_source();
                }
                self.page = Page::Gear;
                return Task::none();
            }
            Command::AskRemove(key) => {
                library.remove = key.filter(|key| {
                    library.manager.is_some()
                        && library.entries.iter().any(|entry| entry.key == *key)
                });
                return Task::none();
            }
            Command::Remove(ref key)
                if library.remove.as_ref() != Some(key) || library.manager.is_none() =>
            {
                return Task::none();
            }
            Command::Move(..) | Command::Switch(_)
                if library.manager.is_none() || library.preview.is_some() =>
            {
                return Task::none();
            }
            Command::Confirm if library.preview.is_none() => return Task::none(),
            Command::Preview(_) | Command::Browse if library.preview.is_some() => {
                state.notify(Notice::Warning, "请先确认或取消当前导入预览");
                return Task::none();
            }
            Command::Scroll(offset) => {
                library.offset = offset;
                return Task::none();
            }
            Command::Instance(id, instance) => {
                let index = library.selected;
                let valid = library.tab == 0
                    && index.is_some_and(|index| {
                        state.catalog.as_deref().is_some_and(|catalog| {
                            let Some(data) = library.display_data(catalog) else {
                                return false;
                            };
                            let Some(hero) = catalog.heroes.get(&id) else {
                                return false;
                            };
                            data.atlas.get(index).is_some_and(|code| code == &id)
                                && data.inventory.as_deref().is_some_and(|inventory| {
                                    Worn::instances(&inventory.worn, hero).any(|record| {
                                        record.instance.as_deref() == Some(instance.as_str())
                                    })
                                })
                        })
                    });
                if valid {
                    library.hero_instance = Some(instance);
                }
                return Task::none();
            }
            Command::Ready(result) => {
                library.busy = false;
                let removing = library.remove.take().is_some();
                let mut close_manager = false;
                let mut switch = false;
                match result {
                    Ok(Some(Loaded::Index(entries))) => {
                        library.entries = entries;
                        return Task::none();
                    }
                    Ok(Some(Loaded::Preview(mut data))) => {
                        if let Some(catalog) = &state.catalog
                            && data.atlas.len() != catalog.heroes.len()
                        {
                            Arc::make_mut(&mut data).refresh_atlas(catalog);
                        }
                        library.preview = Some(data);
                    }
                    Ok(Some(Loaded::Saved {
                        entries,
                        revision,
                        dir,
                        confirmed,
                    })) => {
                        library.entries = entries;
                        push_notice(
                            &mut state.notices,
                            &mut state.notice_seq,
                            Notice::Success,
                            if confirmed {
                                "已确认入库"
                            } else {
                                "配装库已更新"
                            },
                        );
                        if confirmed && let Some(data) = library.preview.take() {
                            close_manager = true;
                            if using_library
                                && let Some(previous) = &mut library.active
                                && previous.entry.key == data.entry.key
                                && previous
                                    .inventory
                                    .as_ref()
                                    .zip(data.inventory.as_ref())
                                    .is_some_and(|(old, current)| old.same_loadout(current))
                            {
                                Arc::make_mut(previous).entry = data.entry.clone();
                            } else {
                                library.active = Some(data);
                                switch = true;
                            }
                        }
                        if let (Some(data), Some(catalog)) = (&mut library.active, &state.catalog) {
                            Arc::make_mut(data).activate_revision(
                                &dir,
                                catalog,
                                Arc::unwrap_or_clone(revision),
                            );
                        }
                    }
                    Ok(Some(Loaded::Active {
                        entries,
                        mut data,
                        error,
                        switch: selected,
                    })) => {
                        if let (Some(snapshot), Some(catalog)) = (&mut data, &state.catalog)
                            && snapshot.atlas.len() != catalog.heroes.len()
                        {
                            Arc::make_mut(snapshot).refresh_atlas(catalog);
                        }
                        switch = selected
                            || using_library
                                && !state.opening
                                && (removing || !library.initialized);
                        close_manager = selected;
                        if !error.is_empty() {
                            push_notice(
                                &mut state.notices,
                                &mut state.notice_seq,
                                Notice::Failure,
                                error.clone(),
                            );
                        }
                        library.error = error;
                        library.entries = entries;
                        library.active = data;
                    }
                    Ok(None) => return Task::none(),
                    Err(error) => {
                        if !error.is_empty() {
                            push_notice(
                                &mut state.notices,
                                &mut state.notice_seq,
                                Notice::Failure,
                                error.clone(),
                            );
                        }
                        library.error = error;
                        return Task::none();
                    }
                }
                library.initialized |= library.preview.is_none();
                let reset = library.reset_view();
                if self.panel == Some(Panel::Vault) {
                    self.panel = None;
                }
                if close_manager
                    && library.manager.take() == Some(Page::Gear)
                    && self.page == Page::Library
                    && library
                        .active
                        .as_ref()
                        .is_some_and(|data| data.inventory.is_some())
                {
                    self.page = Page::Gear;
                }
                if switch {
                    state.use_library_source();
                    if state.library.active.is_none() && !state.library.error.is_empty() {
                        state.source_error.clone_from(&state.library.error);
                    }
                }
                return reset;
            }
            Command::Cancel => {
                if library
                    .preview
                    .take()
                    .is_some_and(|data| !data.pending_plans().is_empty())
                {
                    self.page = Page::Gear;
                }
                library.error.clear();
                let reset = library.reset_view();
                return if library.initialized {
                    reset
                } else {
                    Task::batch([reset, self.open_library()])
                };
            }
            Command::FacetMenu(slot) => {
                library.open_facet = if library.open_facet == Some(slot) {
                    None
                } else {
                    Some(slot)
                };
                return Task::none();
            }
            Command::Tab(_)
            | Command::SortArtifacts
            | Command::Filter(_)
            | Command::Select(_)
            | Command::Facet(..)
            | Command::Clear => {
                library.selected = None;
                library.confirm_delete_plan = None;
                library.hero_instance = None;
                library.open_facet = None;
                match command {
                    Command::Tab(tab) => {
                        library.search_text.take();
                        library.tab = tab;
                        library.filters = Default::default();
                        library.query.clear();
                    }
                    Command::Facet(slot, value) => {
                        toggle_choice(&mut library.filters[slot], value);
                        library.open_facet = Some(slot);
                    }
                    Command::SortArtifacts => library.ascending = !library.ascending,
                    Command::Clear => {
                        library.ascending = false;
                        library.filters = Default::default();
                        library.query.clear();
                    }
                    Command::Filter(query) => library.query = query,
                    Command::Select(index) => {
                        if !state
                            .catalog
                            .as_deref()
                            .and_then(|db| library.display_data(db))
                            .is_some_and(|data| index < data.counts()[library.tab])
                        {
                            return Task::none();
                        }
                        library.selected = Some(index);
                        self.panel = Some(Panel::Vault);
                        return Task::none();
                    }
                    _ => unreachable!(),
                }
                return library.reset_grid();
            }
            Command::CollectRoster => {
                if state.running || state.opening || library.preview.is_some() {
                    return Task::none();
                }
                let Some(inventory) = &state.inventory else {
                    return Task::none();
                };
                let (Some(catalog), Some(report)) = (&state.catalog, &state.roster) else {
                    return Task::none();
                };
                let additions = inventory.roster_plans(catalog, report);
                self.panel = None;
                match additions {
                    Ok(plans) => plan = Some((inventory.clone(), plans)),
                    Err(error) => {
                        state.notify(Notice::Failure, error);
                        return Task::none();
                    }
                }
                self.page = Page::Library;
                state.library.tab = 3;
                state.library.offset = 0.;
                state.library.invalidate_matches();
            }
            Command::EquipAt(selected) => {
                if library.preview.is_some() || state.running || state.opening {
                    return Task::none();
                }
                let Some(data) = &library.active else {
                    return Task::none();
                };
                let Some(inventory) = data.inventory.clone() else {
                    return Task::none();
                };
                let Some(catalog) = &state.catalog else {
                    return Task::none();
                };
                let Some(hero) = (match library.tab {
                    0 => data.atlas.get(selected),
                    3 => data.plans.get(selected).map(|plan| &plan.hero),
                    _ => None,
                })
                .filter(|hero| catalog.heroes.contains_key(*hero))
                .cloned() else {
                    return Task::none();
                };
                let selected_plan = (library.tab == 3)
                    .then(|| data.plans.get(selected))
                    .flatten();
                let instance = selected_plan
                    .and_then(|plan| plan.instance.clone())
                    .or_else(|| {
                        (library.tab == 0)
                            .then(|| library.hero_instance.clone())
                            .flatten()
                    });
                let goal = selected_plan.and_then(|plan| {
                    plan.goal.clone().or_else(|| {
                        let mut unit = catalog.heroes.get(&plan.hero)?.clone();
                        unit.instance.clone_from(&instance);
                        Some(Plan::imported_goal(&unit, &inventory))
                    })
                });
                let restore = selected_plan.is_some_and(Plan::complete);
                if state.inventory.as_ref().is_none_or(|current| {
                    current.path != inventory.path || !current.same_loadout(&inventory)
                }) {
                    state.bind_library_source();
                }
                state.reset_conditions();
                let requested_instance = instance.clone();
                state.hero = hero;
                state.sync_instance(instance.as_deref());
                let instance_missing = requested_instance.is_some()
                    && state.current().is_some_and(|hero| {
                        hero.instance.is_some() && hero.instance != requested_instance
                    });
                if let Some(goal) = goal {
                    state.load_goal(goal);
                }
                state.invalidate();
                if restore {
                    let goal = state.goal();
                    let build = state.current().and_then(|hero| {
                        let data = state.library.active.as_deref()?;
                        let plan = data.plans.get(selected)?;
                        inventory.restore_build(hero, &goal, &plan.pieces, &data.indices)
                    });
                    if let Some(build) = build {
                        state.applied = Some(goal);
                        state.plans = Arc::new(vec![build]);
                        if instance_missing {
                            state.notify(
                                Notice::Warning,
                                "原英雄实例已不存在，已按第一台号机恢复该方案",
                            );
                        } else {
                            state.notify(Notice::Success, "已恢复该方案的六件装备");
                        }
                    } else {
                        state.notify(Notice::Failure, "找不到该方案的装备，请切回保存时的档案");
                    }
                } else if instance_missing {
                    state.notify(Notice::Warning, "原英雄实例已不存在，已切换到第一台号机");
                }
                self.panel = None;
                self.page = Page::Gear;
                return Task::none();
            }
            _ => {}
        }
        let catalog = state.catalog.clone();
        let source = state.source.clone().unwrap_or_else(Source::restore);
        let external = (!source.library
            && matches!(command, Command::Refresh | Command::Remove(_)))
        .then(|| {
            state
                .inventory
                .as_ref()
                .map(|data| data.path.clone())
                .or(source.file)
        })
        .flatten();
        let library = &mut state.library;
        library.busy = true;
        library.error.clear();
        if !matches!(command, Command::Remove(_)) {
            library.remove = None;
        }
        let previous = match command {
            Command::Confirm => library.preview.clone(),
            Command::CollectRoster | Command::Remove(_) => library.active.clone(),
            _ => None,
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    load(&vault::folder(), command, catalog, previous, plan, external)
                })
                .await
                .unwrap_or_else(|_| Err("数据源任务异常，请重试".into()))
            },
            |result| message(Command::Ready(result)),
        )
    }

    pub(in crate::ui::main_window) fn library_tools(&self) -> Element<'_, Message> {
        let state = &self.fitting.library;
        if state.busy {
            return text("正在读取…").size(13).color(epic::MUTED).into();
        }
        if let Some(data) = &state.preview {
            let confirm = if !data.pending_plans().is_empty() {
                "确认入库并保存"
            } else if state
                .entries
                .iter()
                .any(|entry| entry.key == data.entry.key)
            {
                "确认使用"
            } else {
                "确认入库"
            };
            return row![
                action_button("取消", message(Command::Cancel), ButtonKind::Ghost),
                action_button(confirm, message(Command::Confirm), ButtonKind::Primary)
            ]
            .spacing(10)
            .into();
        }
        action_button(
            match state.manager {
                Some(Page::Gear) => "返回智能配装",
                Some(_) => "返回资源库",
                None => "数据源管理",
            },
            message(Command::Manage),
            ButtonKind::Secondary,
        )
        .into()
    }

    pub(in crate::ui::main_window) fn library_page(&self) -> Element<'_, Message> {
        let manager = self.fitting.managing_sources();
        let content = if manager {
            self.source_manager()
        } else {
            self.library_list()
        };
        motion::slide(usize::from(manager), content)
    }

    fn library_list(&self) -> Element<'_, Message> {
        let state = &self.fitting.library;
        let data = self
            .fitting
            .catalog
            .as_deref()
            .and_then(|catalog| state.display_data(catalog));
        let counts = data.map_or([0; 4], Snapshot::counts);
        let tabs = TABS
            .iter()
            .enumerate()
            .fold(row![].spacing(6), |tabs, (index, label)| {
                let selected = state.tab == index;
                tabs.push(
                    button(
                        row![
                            text(*label).size(15).font(title_font()),
                            Space::new().width(Length::Fill),
                            text(match index {
                                0 =>
                                    format!("{}/{}", data.map_or(0, |d| d.heroes.len()), counts[0]),
                                _ => counts[index].to_string(),
                            })
                            .size(18)
                            .font(title_font())
                            .color(if selected {
                                epic::GOLD
                            } else {
                                epic::MUTED
                            })
                        ]
                        .align_y(Center),
                    )
                    .padding([12, 16])
                    .width(Length::Fill)
                    .on_press(message(Command::Tab(index)))
                    .style(move |_, status| epic::list_item_style(selected, status)),
                )
            });
        let page = column![motion::tabs(state.tab, tabs), separator()].spacing(12);
        let (Some(data), Some(catalog)) = (data, &self.fitting.catalog) else {
            let label = if state.busy || self.fitting.loading {
                "读取中…"
            } else {
                "暂无数据源"
            };
            return page
                .push(
                    container(
                        column![
                            text(label).size(18).font(title_font()),
                            text("拖入文件或点击右上角「数据源管理」导入")
                                .size(13)
                                .color(epic::MUTED)
                        ]
                        .spacing(10)
                        .align_x(Center),
                    )
                    .center(Length::Fill),
                )
                .height(Length::Fill)
                .into();
        };
        let file: Element<'_, Message> = if state.preview.is_some() {
            let label = if !data.pending_plans().is_empty() {
                format!("待保存 {} 套配装", data.pending_plans().len())
            } else if state
                .entries
                .iter()
                .any(|entry| entry.key == data.entry.key)
            {
                "已入库".to_owned()
            } else {
                "待确认".to_owned()
            };
            row![
                pill(&label, AMBER),
                text(&data.entry.name)
                    .size(14)
                    .wrapping(iced::widget::text::Wrapping::None)
            ]
            .align_y(Center)
            .spacing(10)
            .into()
        } else if state.active.is_none() {
            text("导入数据源后自动点亮已拥有英雄")
                .size(13)
                .color(epic::MUTED)
                .into()
        } else {
            text(&data.entry.name)
                .size(13)
                .color(epic::MUTED)
                .wrapping(iced::widget::text::Wrapping::None)
                .into()
        };
        let tiles = state.matching_indices(data, catalog, counts[state.tab]);
        let groups = (state.tab == 2).then(|| {
            state
                .artifact_groups
                .get_or_init(|| artifacts::group(data, tiles, state.ascending))
        });
        let summary = match (groups, state.tab) {
            (Some(groups), _) => format!("{} 种 · {} 件", groups.len(), tiles.len()),
            (None, 0) => format!("{} 位", tiles.len()),
            (None, 1) => format!("{} 件", tiles.len()),
            (None, 3) => format!("{} 套", tiles.len()),
            (None, _) => format!("{} 条", tiles.len()),
        };
        let mut search_group = row![motion::input(
            text_input(
                if groups.is_some() {
                    "搜索神器、佩戴者或 +等级"
                } else {
                    "搜索名称、属性或编号"
                },
                &state.query
            )
            .on_input(|query| message(Command::Filter(query)))
            .style(epic::input_style)
            .size(14)
            .padding(9)
            .width(SEARCH_WIDTH)
        ),]
        .spacing(6)
        .align_y(Center);
        if !state.query.is_empty() {
            search_group = search_group.push(action_button(
                "清空",
                message(Command::Filter(String::new())),
                ButtonKind::Ghost,
            ));
        }
        let header = row![
            search_group,
            container(file).width(Length::Fill).clip(true),
            text(summary).size(13).color(epic::MUTED),
        ]
        .extend(groups.map(|_| {
            button(
                text(if state.ascending {
                    "数量 ↑"
                } else {
                    "数量 ↓"
                })
                .size(13),
            )
            .padding([6, 10])
            .on_press(message(Command::SortArtifacts))
            .style(|_, status| epic::button_style(ButtonKind::Secondary, status))
            .into()
        }))
        .extend(
            (data.skipped > 0 || !data.import_notes.is_empty()).then(|| {
                let reason = if data.import_notes.is_empty() {
                    "已跳过格式异常或未识别条目".to_string()
                } else {
                    data.import_notes.join("、")
                };
                let label = if data.skipped == 0 {
                    "采集提示".to_owned()
                } else {
                    format!("跳过 {} 条", data.skipped)
                };
                tooltip(
                    text(label).size(12).color(epic::MUTED),
                    text(reason).size(12),
                    tooltip::Position::Bottom,
                )
                .padding(6)
                .style(epic::well_style)
                .into()
            }),
        )
        .spacing(16)
        .align_y(Center);
        let page = page.push(header);
        let has_filters = !state.query.is_empty() || state.filters.iter().any(|f| !f.is_empty());
        let grid: Element<'_, Message> = if tiles.is_empty() {
            let empty: Element<'_, Message> =
                if state.active.is_none() && state.preview.is_none() && state.tab != 0 {
                    column![
                        text("尚未导入装备数据源")
                            .size(16)
                            .font(title_font())
                            .color(epic::TEXT),
                        text("支持直接拖入 JSON / TXT / pcap 文件，或通过数据源管理导入")
                            .size(13)
                            .color(epic::MUTED),
                        action_button(
                            "打开数据源管理",
                            message(Command::Manage),
                            ButtonKind::Primary,
                        ),
                    ]
                    .spacing(10)
                    .align_x(Center)
                    .into()
                } else if has_filters {
                    column![
                        text("没有匹配记录").size(15).color(epic::MUTED),
                        action_button("清空筛选", message(Command::Clear), ButtonKind::Secondary,),
                    ]
                    .spacing(10)
                    .align_x(Center)
                    .into()
                } else if state.tab == 3 {
                    column![
                        text("暂无已保存的配装方案").size(15).color(epic::TEXT),
                        text("在「智能配装」生成方案后，可穿戴为主配装或存为备选方案")
                            .size(13)
                            .color(epic::MUTED),
                    ]
                    .spacing(8)
                    .align_x(Center)
                    .into()
                } else {
                    text("当前数据源暂无记录").color(epic::MUTED).into()
                };
            container(empty).center(Length::Fill).into()
        } else {
            iced::widget::responsive(move |size| {
                let lines =
                    groups.map(|groups| artifacts::lines(groups, size.width - SCROLL_GUTTER));
                let columns = if lines.is_some() {
                    1
                } else {
                    (((size.width - SCROLL_GUTTER + GAP) / (TILE_MIN_WIDTH[state.tab] + GAP))
                        as usize)
                        .max(1)
                };
                let rows = lines
                    .as_ref()
                    .map_or_else(|| tiles.len().div_ceil(columns), Vec::len);
                let stride = TILE_HEIGHT[state.tab] + GAP;
                let range = visible_rows(rows, stride, state.offset, size.height);
                let padding = iced::Padding::default()
                    .top(range.start as f32 * stride)
                    .bottom((rows - range.end) as f32 * stride);
                let mut grid = column![].spacing(GAP).padding(padding);
                let tile_width =
                    ((size.width - SCROLL_GUTTER - GAP * columns.saturating_sub(1) as f32)
                        / columns as f32)
                        .max(1.);
                let animate = state.tab == 3 && !state.motion.is_empty();
                let keys = animate.then(|| state.plan_keys(data, tiles));
                let now = Instant::now();
                if let Some(lines) = lines {
                    for line in &lines[range.clone()] {
                        grid = grid.push(artifacts::line(data, catalog, line));
                    }
                } else {
                    let visible =
                        &tiles[range.start * columns..(range.end * columns).min(tiles.len())];
                    for (row_offset, group) in visible.chunks(columns).enumerate() {
                        let row_index = range.start + row_offset;
                        let mut line = row![].spacing(GAP);
                        for (col, &index) in group.iter().enumerate() {
                            let item = tile(data, catalog, state.tab, index);
                            let item = if let Some(keys) = keys {
                                let key = keys[row_index * columns + col];
                                state.reflow(item, key, columns, tile_width, stride)
                            } else {
                                item
                            };
                            line = line.push(item);
                        }
                        for _ in group.len()..columns {
                            line = line.push(Space::new().width(Length::Fill));
                        }
                        grid = grid.push(line);
                    }
                }
                // 真实网格决定滚动范围；残影在下层，首行删除时也不会压缩整个列表。
                let mut layers = stack![grid];
                if animate {
                    for motion in &state.motion {
                        let Some(ghost) = &motion.ghost else {
                            continue;
                        };
                        let progress = motion::ease_out(motion.ghost_progress(now));
                        if progress >= 1. {
                            continue;
                        }
                        let old_row = ghost.old_grid_index / columns;
                        let old_col = ghost.old_grid_index % columns;
                        if old_row < range.start || old_row >= range.end {
                            continue;
                        }
                        let slot = container(motion.ghost_tile(catalog, ghost))
                            .width(tile_width)
                            .height(TILE_HEIGHT[state.tab]);
                        layers = layers.push_under(
                            container(slot)
                                .padding(
                                    iced::Padding::default()
                                        .top(old_row as f32 * stride)
                                        .left(old_col as f32 * (tile_width + GAP)),
                                )
                                .width(Length::Fill),
                        );
                    }
                }
                scrollable(container(layers).width(Length::Fill))
                    .direction(slim_scroll())
                    .id("vault-list")
                    .on_scroll(|viewport| message(Command::Scroll(viewport.absolute_offset().y)))
                    .style(epic::scrollable_style)
                    .height(Length::Fill)
                    .into()
            })
            .into()
        };
        let grid = motion::slide(state.tab, grid);
        let results = state.facets().results(state.open_facet, grid);
        let page = page
            .push(column![state.filter_bar(), results])
            .height(Length::Fill);
        // 根元素类型必须恒定：切换 Column/MouseArea 会让 iced 重建整棵树，列表滚动位置归零。
        let area = mouse_area(page);
        match state.open_facet {
            Some(slot) => area.on_press(message(Command::FacetMenu(slot))).into(),
            None => area.into(),
        }
    }
}

fn owner_name(catalog: &Catalog, owner: &str) -> String {
    if owner.is_empty() {
        return "未佩戴".into();
    }
    catalog
        .heroes
        .get(owner)
        .map_or_else(|| owner.into(), |hero| hero.name.clone())
}

struct Description {
    name: String,
    value: String,
    art: String,
    slot: Option<usize>,
}

impl Description {
    fn image(&self, size: u32) -> Element<'static, Message> {
        self.image_alpha(size, 1.0)
    }

    fn image_alpha(&self, size: u32, alpha: f32) -> Element<'static, Message> {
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

fn instance_number(data: &Snapshot, catalog: &Catalog, plan: &Plan) -> Option<usize> {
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

pub(super) fn unowned_portrait(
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

pub(super) fn hero_all_stored(inventory: Option<&Inventory>, hero: &Hero) -> bool {
    let Some(inventory) = inventory else {
        return false;
    };
    let mut copies = Worn::instances(&inventory.worn, hero);
    let Some(first) = copies.next() else {
        return false;
    };
    first.stored && copies.all(|record| record.stored)
}

fn plan_is_stored(data: &Snapshot, catalog: &Catalog, plan: &Plan) -> bool {
    let Some(inventory) = data.inventory.as_deref() else {
        return false;
    };
    let Some(mut hero) = catalog.heroes.get(&plan.hero).cloned() else {
        return false;
    };
    hero.instance.clone_from(&plan.instance);
    Worn::for_hero(&inventory.worn, &hero).is_some_and(|record| record.stored)
}

pub(super) fn storage_portrait(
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

fn plan_portrait(
    picture: Element<'static, Message>,
    number: Option<usize>,
    role: Option<(&'static str, iced::Color, iced::Color, iced::Color)>,
    stored: bool,
) -> Element<'static, Message> {
    plan_portrait_alpha(picture, number, role, stored, 1.0)
}

fn plan_portrait_alpha(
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

fn description(data: &Snapshot, catalog: &Catalog, tab: usize, index: usize) -> Description {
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
fn search_text(data: &Snapshot, catalog: &Catalog, tab: usize, index: usize) -> String {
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
                write!(text, " {}", hero.english).unwrap();
            }
        }
    }
    write!(text, " {}", record.value).unwrap();
    text.to_lowercase()
}

#[cfg(test)]
mod tests;
