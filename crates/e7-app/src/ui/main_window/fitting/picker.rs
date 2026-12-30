use super::*;
use iced::widget::{column, operation};

const COLUMNS: usize = 3;
const STRIDE: f32 = 60.;
const LIST: &str = "hero-picker-list";

#[derive(Debug, Clone)]
pub enum Command {
    Toggle(usize),
    Choose(usize, String),
    Search(String),
    Clear,
    Scroll(f32),
    ToggleBatch,
    ToggleSelectedOnly,
    PickHero(String),
    SelectAllVisible,
    ClearSelected,
    RunBatch,
}

#[derive(Default)]
pub(super) struct State {
    filters: [library::Selection; 5],
    open: Option<usize>,
    offset: f32,
    results: std::cell::OnceCell<Vec<(String, bool)>>,
    pub(super) batch: bool,
    pub(super) only_selected: bool,
    pub(super) selected: Vec<String>,
}

fn message(command: Command) -> Message {
    action(Event::Picker(command))
}

impl State {
    pub(super) fn invalidate(&mut self) {
        self.results.take();
    }
    fn matches(&self, hero: &Hero, terms: &[&str]) -> bool {
        let traits = library::hero_traits_for_filter(hero);
        if !library::matches_hero(&self.filters, traits) {
            return false;
        }
        if terms.is_empty() {
            return true;
        }
        let english = hero.english.to_lowercase();
        let name = hero.name.to_lowercase();
        terms.iter().all(|term| {
            [
                name.as_str(),
                english.as_str(),
                hero.id.as_str(),
                hero.position_name(),
                if !hero.crit_needed() { "非暴击" } else { "" },
                if hero.beta {
                    "beta 未上线 测试"
                } else {
                    ""
                },
            ]
            .into_iter()
            .chain(traits)
            .any(|field| field.contains(*term))
        })
    }
}

impl Fitting {
    pub(super) fn owns_hero(&self, hero: &Hero) -> bool {
        self.owned_ids().contains(&hero.id)
    }
}

pub(super) fn instance_buttons(state: &Fitting, hero: &Hero) -> Option<Element<'static, Message>> {
    let selected = hero.instance.as_deref()?;
    instance_selector(
        state.inventory.as_deref(),
        hero,
        Some(selected),
        false,
        Event::Instance,
    )
}

/// 多号机切换矩形按钮。配装页和英雄图鉴详情共用；不足两个号机时不显示。
pub(super) fn instance_selector(
    inventory: Option<&Inventory>,
    hero: &Hero,
    selected: Option<&str>,
    horizontal: bool,
    on_press: impl Fn(String, String) -> Event,
) -> Option<Element<'static, Message>> {
    let inventory = inventory?;
    let records: Vec<_> = Worn::instances(&inventory.worn, hero).collect();
    if records.len() <= 1 {
        return None;
    }
    let selected = selected
        .filter(|id| {
            records
                .iter()
                .any(|record| record.instance.as_deref() == Some(*id))
        })
        .or_else(|| {
            records
                .first()
                .and_then(|record| record.instance.as_deref())
        });

    let mut buttons = Vec::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        let instance = record.instance.as_deref()?;
        let active = selected == Some(instance);
        buttons.push(
            button(
                container(text(format!("{}号机", index + 1)).size(12))
                    .center_x(46)
                    .center_y(20),
            )
            .padding(0)
            .style(move |_, status| {
                let mut style = epic::list_item_style(active, status);
                style.border.radius = 3.0.into();
                style.border.width = 1.;
                if active {
                    style.border.color = epic::GOLD;
                }
                style
            })
            .on_press(action(on_press(hero.id.clone(), instance.to_owned())))
            .into(),
        );
    }
    if horizontal {
        Some(row(buttons).spacing(4).align_y(Center).into())
    } else {
        Some(column(buttons).spacing(2).align_x(Center).into())
    }
}

fn card(
    hero: &Hero,
    selected: bool,
    owned: bool,
    stored: bool,
    batch: bool,
    batch_order: Option<usize>,
) -> Element<'_, Message> {
    let portrait: Element<'static, Message> = match artwork(&format!("hero/{}", hero.id), 42) {
        Some(face) => face.into(),
        None => container(text(hero.name.chars().next().unwrap_or('？').to_string()).size(18))
            .center(42)
            .style(epic::well_style)
            .into(),
    };
    let portrait = if hero.beta {
        library::beta_portrait(portrait, true)
    } else if !owned {
        library::unowned_portrait(portrait, true)
    } else if stored {
        library::storage_portrait(portrait, true)
    } else {
        portrait
    };
    let heading = row![
        text(&hero.name)
            .font(title_font())
            .size(if hero.name.chars().count() > 9 {
                12
            } else {
                14
            })
            .width(Length::Fill)
            .wrapping(iced::widget::text::Wrapping::None),
        stars(gear::battle::stars(hero), false),
    ]
    .align_y(Center)
    .spacing(4);
    let mut traits_row = row![hero_traits(hero, 16, 4)]
        .align_y(Center)
        .spacing(4)
        .width(Length::Fill);
    if batch && owned {
        let marker: Element<'static, Message> = if let Some(order) = batch_order {
            container(
                text(format!("{}", order + 1))
                    .size(11)
                    .font(title_font())
                    .color(epic::BG),
            )
            .center_x(if order >= 9 { 24 } else { 18 })
            .center_y(18)
            .style(|_| container::Style {
                background: Some(epic::GOLD.into()),
                border: iced::Border::default().rounded(9),
                ..Default::default()
            })
            .into()
        } else {
            container(Space::new())
                .width(18)
                .height(18)
                .style(|_| container::Style {
                    border: iced::Border {
                        color: epic::MUTED,
                        width: 1.5,
                        radius: 9.0.into(),
                    },
                    ..Default::default()
                })
                .into()
        };
        traits_row = traits_row
            .push(Space::new().width(Length::Fill))
            .push(motion::mark(&hero.id, batch_order, marker));
    }
    let body = row![
        portrait,
        column![heading, traits_row].spacing(4).width(Length::Fill),
    ]
    .height(Length::Fill)
    .align_y(Center)
    .spacing(8);
    let active = if batch {
        batch_order.is_some()
    } else {
        selected
    };
    let mut card = button(body)
        .width(Length::Fill)
        .height(56)
        .padding([7, 8])
        .style(move |_, status| {
            let mut style = epic::list_item_style(active, status);
            if batch && active {
                style.border.color = epic::GOLD;
                style.border.width = 1.;
            }
            style
        });
    if batch {
        if owned {
            card = card.on_press(message(Command::PickHero(hero.id.clone())));
        } else {
            return tooltip(
                card,
                text("未拥有该英雄，无法参与批量配装").size(12),
                tooltip::Position::Top,
            )
            .delay(epic::TIP_DETAIL)
            .padding(6)
            .gap(4)
            .snap_within_viewport(true)
            .style(epic::well_style)
            .into();
        }
    } else {
        card = card.on_press(action(Event::Hero(hero.id.clone())));
    }
    card.into()
}

impl ShopBotApp {
    pub(super) fn compute_picker_results(&self) -> Vec<(String, bool)> {
        let Some(db) = self.fitting.catalog.as_ref() else {
            return Vec::new();
        };
        let state = &self.fitting.picker;
        let query = self.filter.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        let owned: std::collections::HashSet<_> = self.fitting.owned_ids().iter().collect();

        // 从批量页「名单」打开时，默认只展示已选英雄，并严格按当前优先级序号排列。
        if state.batch && state.only_selected {
            return state
                .selected
                .iter()
                .filter_map(|id| {
                    let hero = db.heroes.get(id)?;
                    if !state.matches(hero, &terms) {
                        return None;
                    }
                    let lit = owned.contains(&hero.id);
                    let all_stored =
                        lit && library::hero_all_stored(self.fitting.inventory.as_deref(), hero);
                    if !library::matches_hero_status(&state.filters[4], lit, all_stored) {
                        return None;
                    }
                    Some((hero.id.clone(), lit))
                })
                .collect();
        }

        let mut selected = None;
        let mut owned_matches = Vec::new();
        let mut others = Vec::new();
        for hero in db
            .heroes
            .values()
            .filter(|hero| state.matches(hero, &terms))
        {
            let lit = owned.contains(&hero.id);
            let all_stored =
                lit && library::hero_all_stored(self.fitting.inventory.as_deref(), hero);
            if !library::matches_hero_status(&state.filters[4], lit, all_stored) {
                continue;
            }
            let entry = (hero.id.clone(), lit);
            if hero.id == self.fitting.hero {
                selected = Some(entry);
            } else if lit {
                owned_matches.push(entry);
            } else {
                others.push(entry);
            }
        }
        owned_matches.sort_by(|a, b| db.hero_sort_key(&a.0).cmp(&db.hero_sort_key(&b.0)));
        others.sort_by(|a, b| db.hero_sort_key(&a.0).cmp(&db.hero_sort_key(&b.0)));
        selected
            .into_iter()
            .chain(owned_matches)
            .chain(others)
            .collect()
    }

    pub(super) fn picker_event(&mut self, command: Command) -> Task<Message> {
        if matches!(&command, Command::Toggle(slot)|Command::Choose(slot,_) if *slot >= self.fitting.picker.filters.len())
            || self.panel != Some(Panel::Heroes)
        {
            return Task::none();
        }
        match command {
            Command::Toggle(slot) => {
                let state = &mut self.fitting.picker;
                state.open = (state.open != Some(slot)).then_some(slot);
                return Task::none();
            }
            Command::Scroll(offset) => {
                self.fitting.picker.offset = offset;
                return Task::none();
            }
            Command::ToggleBatch => {
                if self.fitting.inventory.is_none() || self.fitting.running {
                    return Task::none();
                }
                let state = &mut self.fitting.picker;
                state.open = None;
                state.batch = !state.batch;
                state.only_selected = false;
                if !state.batch {
                    state.selected.clear();
                }
            }
            Command::ToggleSelectedOnly => {
                let state = &mut self.fitting.picker;
                if !state.batch {
                    return Task::none();
                }
                state.open = None;
                state.only_selected = !state.only_selected;
            }
            Command::PickHero(id) => {
                let owned = self.fitting.owned_ids().contains(&id);
                let state = &mut self.fitting.picker;
                state.open = None;
                if state.batch && owned {
                    if let Some(pos) = state.selected.iter().position(|item| item == &id) {
                        state.selected.remove(pos);
                        if state.only_selected {
                            if state.selected.is_empty() {
                                state.only_selected = false;
                            }
                            state.results.take();
                            state.offset = 0.;
                            return iced::widget::operation::snap_to(
                                LIST,
                                iced::widget::operation::RelativeOffset::START,
                            );
                        }
                    } else {
                        state.selected.push(id);
                    }
                }
                return Task::none();
            }
            Command::SelectAllVisible => {
                if !self.fitting.picker.batch {
                    return Task::none();
                }
                let visible_owned: Vec<String> = self
                    .compute_picker_results()
                    .into_iter()
                    .filter_map(|(id, owned)| owned.then_some(id))
                    .collect();
                let state = &mut self.fitting.picker;
                state.open = None;
                if visible_owned.is_empty() {
                    return Task::none();
                }
                let all_selected = visible_owned.iter().all(|id| state.selected.contains(id));
                if all_selected {
                    state
                        .selected
                        .retain(|id| !visible_owned.iter().any(|visible| visible == id));
                    if state.only_selected {
                        if state.selected.is_empty() {
                            state.only_selected = false;
                        }
                        state.results.take();
                        state.offset = 0.;
                        return iced::widget::operation::snap_to(
                            LIST,
                            iced::widget::operation::RelativeOffset::START,
                        );
                    }
                } else {
                    for id in visible_owned {
                        if !state.selected.contains(&id) {
                            state.selected.push(id);
                        }
                    }
                }
                return Task::none();
            }
            Command::ClearSelected => {
                let state = &mut self.fitting.picker;
                state.open = None;
                state.selected.clear();
                if state.only_selected {
                    state.only_selected = false;
                    state.results.take();
                    state.offset = 0.;
                    return iced::widget::operation::snap_to(
                        LIST,
                        iced::widget::operation::RelativeOffset::START,
                    );
                }
                return Task::none();
            }
            Command::RunBatch => {
                if self.fitting.running || self.fitting.opening {
                    self.fitting
                        .notify(Notice::Warning, "请等待当前配装计算完成后再调整名单");
                    return Task::none();
                }
                if !self.fitting.picker.batch || self.fitting.picker.selected.is_empty() {
                    return Task::none();
                }
                let ids = std::mem::take(&mut self.fitting.picker.selected);
                self.fitting.picker.batch = false;
                self.fitting.picker.only_selected = false;
                self.fitting.picker.open = None;
                return self.gear_event(Event::RosterTeam(ids));
            }
            Command::Choose(slot, value) => {
                let state = &mut self.fitting.picker;
                library::toggle_choice(&mut state.filters[slot], value);
                state.only_selected = false;
                state.open = Some(slot);
            }
            Command::Search(query) => {
                self.fitting.picker.open = None;
                if query != self.filter {
                    self.fitting.picker.only_selected = false;
                }
                self.filter = query;
            }
            Command::Clear => {
                let state = &mut self.fitting.picker;
                state.open = None;
                state.only_selected = false;
                self.filter.clear();
                state.filters = Default::default();
            }
        }
        let state = &mut self.fitting.picker;
        state.results.take();
        state.offset = 0.;
        operation::snap_to(LIST, operation::RelativeOffset::START)
    }

    pub(in crate::ui::main_window) fn hero_picker(&self) -> Element<'_, Message> {
        let state = &self.fitting.picker;
        let facets = library::Facets {
            tab: 0,
            filters: &state.filters,
            open: state.open,
            toggle: |slot| message(Command::Toggle(slot)),
            choose: |slot, value| message(Command::Choose(slot, value)),
            clear: message(Command::Clear),
        };
        let Some(db) = self.fitting.catalog.as_ref() else {
            return text("正在加载图鉴…").into();
        };
        let heroes = state.results.get_or_init(|| self.compute_picker_results());
        let visible_owned_count = heroes.iter().filter(|(_, owned)| *owned).count();
        let all_visible_selected = visible_owned_count > 0
            && heroes
                .iter()
                .filter(|(_, owned)| *owned)
                .all(|(id, _)| state.selected.contains(id));

        let mut search = text_input("搜索名称、属性、职业、星座或定位", &self.filter)
            .id("panel-search")
            .on_input(|query| message(Command::Search(query)))
            .style(epic::input_style)
            .padding([7, 10])
            .line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(18.)))
            .size(13);
        if let [(hero, owned)] = heroes.as_slice() {
            if state.batch {
                if *owned {
                    search = search.on_submit(message(Command::PickHero(hero.clone())));
                }
            } else {
                search = search.on_submit(action(Event::Hero(hero.clone())));
            }
        }
        let rows = heroes.len().div_ceil(COLUMNS);
        let viewport_height = if state.batch { 490. } else { 540. };
        let range = library::visible_rows(rows, STRIDE, state.offset, viewport_height);
        let mut grid = column![].spacing(4).padding(
            iced::Padding::default()
                .top(range.start as f32 * STRIDE)
                .bottom((rows - range.end) as f32 * STRIDE),
        );
        for index in range {
            let chunk = &heroes[index * COLUMNS..heroes.len().min((index + 1) * COLUMNS)];
            let mut line = row![].spacing(6);
            for (id, owned) in chunk {
                let hero = &db.heroes[id];
                let order = state
                    .batch
                    .then(|| state.selected.iter().position(|item| item == id))
                    .flatten();
                let stored = *owned
                    && self.fitting.inventory.as_deref().is_some_and(|inv| {
                        let mut copies = Worn::instances(&inv.worn, hero);
                        copies
                            .next()
                            .is_some_and(|first| first.stored && copies.all(|r| r.stored))
                    });
                line = line.push(card(
                    hero,
                    hero.id == self.fitting.hero,
                    *owned,
                    stored,
                    state.batch,
                    order,
                ));
            }
            for _ in chunk.len()..COLUMNS {
                line = line.push(Space::new().width(Length::Fill));
            }
            grid = grid.push(line);
        }
        if heroes.is_empty() {
            grid = grid.push(
                container(text("没有匹配的英雄").size(14).color(epic::MUTED))
                    .center_x(Length::Fill)
                    .padding(24),
            );
        }
        let list = scrollable(grid.width(Length::Fill))
            .direction(slim_scroll())
            .height(Length::Fill)
            .id(LIST)
            .on_scroll(|viewport| message(Command::Scroll(viewport.absolute_offset().y)))
            .style(epic::scrollable_style);
        let content = facets.results(state.open, list.into());

        let title = if state.batch {
            "批量配装"
        } else {
            "选择英雄"
        };
        let subtitle = if state.batch && state.only_selected {
            format!("当前显示已选 {} 位（按优先级排序）", heroes.len())
        } else if state.batch {
            format!("已选 {} / {} 位", state.selected.len(), visible_owned_count)
        } else {
            format!("{} 位", heroes.len())
        };
        let mut heading = row![
            column![
                text(title).font(title_font()).size(19).color(epic::TEXT),
                motion::change(
                    (state.batch, state.only_selected, state.selected.len()),
                    0,
                    text(subtitle).size(12).color(epic::MUTED)
                ),
            ]
            .spacing(2),
            Space::new().width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Center);
        if state.batch && (!state.selected.is_empty() || state.only_selected) {
            let only = state.only_selected;
            let scope_btn = button(
                text(format!("仅看已选 ({})", state.selected.len()))
                    .size(13)
                    .color(if only { epic::GOLD } else { epic::TEXT }),
            )
            .padding([7, 13])
            .on_press(message(Command::ToggleSelectedOnly))
            .style(move |_, status| epic::list_item_style(only, status));
            heading = heading.push(scope_btn);
        }
        let can_batch = self.fitting.inventory.is_some() && !self.fitting.running;
        let toggle_btn = action_button_sized(
            if state.batch {
                "退出多选"
            } else {
                "批量配装"
            },
            message(Command::ToggleBatch),
            if state.batch {
                ButtonKind::Danger
            } else {
                ButtonKind::Primary
            },
            14.,
            [8, 16],
        )
        .on_press_maybe(can_batch.then(|| message(Command::ToggleBatch)));
        let toggle_widget: Element<'_, Message> = if !can_batch {
            tooltip(
                toggle_btn,
                text(if self.fitting.running {
                    "正在计算中"
                } else {
                    "请先导入装备数据"
                })
                .size(12),
                tooltip::Position::Bottom,
            )
            .delay(epic::TIP_DETAIL)
            .padding(6)
            .gap(4)
            .snap_within_viewport(true)
            .style(epic::well_style)
            .into()
        } else {
            toggle_btn.into()
        };
        heading = heading.push(toggle_widget);
        heading = heading.push(close_button(ButtonKind::Ghost));

        let mut search_bar = row![facets.filter_bar(), motion::input(search)]
            .spacing(8)
            .align_y(Center);
        if !self.filter.is_empty() {
            search_bar = search_bar.push(action_button_sized(
                "清空",
                message(Command::Search(String::new())),
                ButtonKind::Ghost,
                12.,
                [6, 8],
            ));
        }
        // 将筛选栏与结果层包进零间距列，确保下拉菜单紧贴按钮底边（grid 自带 top 间距）。
        let body = column![search_bar, content].height(Length::Fill);
        let mut layout = column![heading, body].spacing(12).padding([18, 22]);

        if state.batch {
            let select_all_label = if all_visible_selected {
                "取消全选"
            } else {
                "全选当前"
            };
            let mut select_all_btn = button(text(select_all_label).size(13))
                .padding([6, 12])
                .style(|_, status| epic::button_style(ButtonKind::Secondary, status));
            if visible_owned_count > 0 {
                select_all_btn = select_all_btn.on_press(message(Command::SelectAllVisible));
            }
            let mut clear_btn = button(text("清空已选").size(13))
                .padding([6, 10])
                .style(|_, status| epic::button_style(ButtonKind::Ghost, status));
            if !state.selected.is_empty() {
                clear_btn = clear_btn.on_press(message(Command::ClearSelected));
            }
            let has_multi_copy = self.fitting.inventory.as_deref().is_some_and(|inv| {
                state.selected.iter().any(|id| {
                    db.heroes
                        .get(id)
                        .is_some_and(|h| Worn::instances(&inv.worn, h).count() > 1)
                })
            });
            let hint = if state.selected.is_empty() {
                ""
            } else if has_multi_copy {
                "按勾选顺序优先 · 多号机取当前号机"
            } else {
                "按勾选顺序优先分配"
            };
            let run_label = if state.selected.is_empty() {
                "开始批量配装".to_owned()
            } else {
                format!("批量配装 ({})", state.selected.len())
            };
            let mut run_btn = button(text(run_label).size(13).font(title_font()))
                .padding([6, 16])
                .style(|_, status| epic::button_style(ButtonKind::Primary, status));
            if !state.selected.is_empty() && !self.fitting.running {
                run_btn = run_btn.on_press(message(Command::RunBatch));
            }
            let footer = container(
                row![
                    select_all_btn,
                    clear_btn,
                    text(hint).size(12).color(epic::MUTED),
                    Space::new().width(Length::Fill),
                    run_btn,
                ]
                .spacing(8)
                .align_y(Center),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(epic::well_style);
            layout = layout.push(footer);
        }

        let panel: Element<'_, Message> = container(layout)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(epic::group_style)
            .into();
        // 根元素类型必须恒定：切换 Container/MouseArea 会让 iced 重建整棵树，导致打开筛选框时刷新页面、滚动归零并失焦。
        let area = mouse_area(panel);
        match state.open {
            Some(slot) => area.on_press(message(Command::Toggle(slot))).into(),
            None => area.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_instances_switch_panels_and_blank_opens_picker_offscreen() {
        use crate::ui::main_window::tests::test_renderer;
        use iced::advanced::{Layout, Renderer as _, Shell, clipboard, layout, widget::Tree};
        use iced::mouse::{Button, Cursor, Event as Mouse};
        use serde_json::json;
        let mut app = ShopBotApp::default();
        app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
        assert!(app.fitting.owned_ids().is_empty());
        let doc = json!({
            "heroes": (1..=4).map(|n| json!({"id":format!("unit{n}"),"code":"c1002", "artifact":"efk01","artifactLevel":n*5})).collect::<Vec<_>>(),
            "items":[], "artifacts":[{"code":"ef101"},{"code":"ef101"}]
        });
        let inventory = Inventory::from_export(
            std::path::Path::new("fixture.json"),
            &serde_json::to_vec(&doc).unwrap(),
            &doc,
        )
        .unwrap()
        .unwrap();
        assert_eq!(inventory.imported_artifacts().count(), 2);
        app.fitting.inventory = Some(Arc::new(inventory));
        assert_eq!(app.fitting.owned_ids(), ["c1002"]);
        app.fitting.focus_imported_hero();
        let mut renderer = test_renderer();
        let size = Size::new(248., 450.);
        let viewport = iced::Rectangle::with_size(size);
        renderer.reset(viewport);
        let mut panels = Vec::new();
        for (button_index, expected) in [(0, 1), (1, 2), (2, 3), (3, 4), (0, 1), (5, 0)] {
            let event = {
                let state = &app.fitting;
                let hero = state.current().unwrap();
                let mut stats = hero_stats(hero, state, None, ([0.; 9], Default::default()), true);
                let mut tree = Tree::new(stats.as_widget());
                let node = stats.as_widget_mut().layout(
                    &mut tree,
                    &renderer,
                    &layout::Limits::new(Size::ZERO, size),
                );
                let layout = Layout::new(&node);
                let row = layout.child(0).child(0).child(1);
                assert_eq!(row.children().count(), 4);
                assert!(row.bounds().x > size.width * 0.7);
                assert!(row.child(0).bounds().y < row.child(1).bounds().y);
                assert_eq!(row.child(0).bounds().x, row.child(2).bounds().x);
                let point = if button_index == 5 {
                    IcedPoint::new(10., row.bounds().center_y())
                } else {
                    row.child(button_index).bounds().center()
                };
                let mut messages = Vec::new();
                for mouse in [
                    Mouse::ButtonPressed(Button::Left),
                    Mouse::ButtonReleased(Button::Left),
                ] {
                    stats.as_widget_mut().update(
                        &mut tree,
                        &iced::Event::Mouse(mouse),
                        layout,
                        Cursor::Available(point),
                        &renderer,
                        &mut clipboard::Null,
                        &mut Shell::new(&mut messages),
                        &viewport,
                    );
                }
                assert_eq!(messages.len(), 1);
                let Some(Message::Gear(event)) = messages.pop() else {
                    panic!()
                };
                event
            };
            let _ = app.gear_event(event);
            if expected == 0 {
                assert!(matches!(app.panel, Some(Panel::Heroes)));
                continue;
            }
            let state = &app.fitting;
            let hero = state.current().unwrap();
            let data = state.inventory.as_deref().unwrap();
            assert_eq!(
                Worn::for_hero(&data.worn, hero).unwrap().level,
                Some(expected * 5)
            );
            let panel = state.goal().preview_panel(hero, Some(data), []).unwrap().0;
            if panels.len() < 4 {
                assert!(!panels.contains(&panel));
                panels.push(panel);
            } else {
                assert_eq!(panels[0], panel);
            }
        }
    }

    #[test]
    fn combined_filters_reset_scroll_and_leave_the_active_build_untouched() {
        let mut app = ShopBotApp::default();
        let catalog = Arc::new(Catalog::embedded().unwrap());
        app.fitting.catalog = Some(catalog.clone());
        let hero = &catalog.heroes["c1002"];
        let _ = app.gear_event(Event::Heroes);
        for (slot, value) in [element_info(&hero.element).1, role(hero).1, hero.sign()]
            .into_iter()
            .enumerate()
        {
            let _ = app.picker_event(Command::Toggle(slot));
            let _ = app.hero_picker();
            let _ = app.picker_event(Command::Choose(slot, value.into()));
            assert!(app.fitting.picker.open.is_some());
        }
        assert!(app.fitting.picker.matches(hero, &["c1002", hero.sign()]));
        assert!(
            catalog
                .heroes
                .values()
                .any(|other| !app.fitting.picker.matches(other, &[]))
        );
        let _ = app.picker_event(Command::Scroll(3600.));
        let _ = app.picker_event(Command::Search("C1002".into()));
        assert_eq!(app.fitting.picker.offset, 0.);
        let _ = app.hero_picker();
        let _ = app.picker_event(Command::Clear);
        assert!(app.filter.is_empty());
        assert!(
            app.fitting
                .picker
                .filters
                .iter()
                .all(library::Selection::is_empty)
        );
        assert_eq!(app.fitting.revision, 0);
        let _ = app.picker_event(Command::Scroll(3600.));
        let _ = app.hero_picker();
        let doc = serde_json::json!({"heroes":[{"code":"c1001", "artifact":"ef101"}]});
        app.fitting.inventory = Inventory::from_export(
            std::path::Path::new("picker.json"),
            &serde_json::to_vec(&doc).unwrap(),
            &doc,
        )
        .unwrap()
        .map(Arc::new);
        for (status, owned) in [("已拥有", true), ("未拥有", false)] {
            let _ = app.picker_event(Command::Choose(4, "全部状态".into()));
            let _ = app.picker_event(Command::Choose(4, status.into()));
            let _ = app.hero_picker();
            let entries = app.fitting.picker.results.get().unwrap();
            assert!(!entries.is_empty());
            assert!(
                entries
                    .iter()
                    .all(|(id, lit)| *lit == owned && (id == "c1001") == owned)
            );
        }
    }

    #[test]
    fn batch_picker_supports_filtered_select_all_and_fits_layout_offscreen() {
        use crate::ui::main_window::tests::test_renderer;
        use iced::advanced::{Layout, layout, widget::Tree};
        let mut app = ShopBotApp::default();
        let catalog = Arc::new(Catalog::embedded().unwrap());
        app.fitting.catalog = Some(catalog);
        let doc = serde_json::json!({
            "heroes": [
                {"code": "c1001", "id": "u1", "artifact": "ef101"},
                {"code": "c1002", "id": "u2"},
                {"code": "c1123", "id": "u3"}
            ],
            "items": []
        });
        app.fitting.inventory = Inventory::from_export(
            std::path::Path::new("batch-picker.json"),
            &serde_json::to_vec(&doc).unwrap(),
            &doc,
        )
        .unwrap()
        .map(Arc::new);
        let _ = app.gear_event(Event::Heroes);
        assert!(!app.fitting.picker.batch);
        let _ = app.picker_event(Command::ToggleBatch);
        assert!(app.fitting.picker.batch);

        // SelectAllVisible only selects owned heroes matching the active filter.
        let _ = app.picker_event(Command::Search("c1001".into()));
        let _ = app.picker_event(Command::SelectAllVisible);
        assert_eq!(app.fitting.picker.selected, vec!["c1001".to_string()]);
        // Clicking SelectAllVisible again when all visible owned are selected deselects them.
        let _ = app.picker_event(Command::SelectAllVisible);
        assert!(app.fitting.picker.selected.is_empty());

        // Combine manual / filtered selections across filters.
        let _ = app.picker_event(Command::PickHero("c1001".into()));
        let _ = app.picker_event(Command::PickHero("c1130".into())); // unowned ignored
        assert_eq!(app.fitting.picker.selected, vec!["c1001".to_string()]);
        let _ = app.picker_event(Command::Clear);
        let _ = app.picker_event(Command::SelectAllVisible);
        assert_eq!(app.fitting.picker.selected.len(), 3);
        assert!(app.fitting.picker.selected.contains(&"c1001".to_string()));
        assert!(app.fitting.picker.selected.contains(&"c1002".to_string()));
        assert!(app.fitting.picker.selected.contains(&"c1123".to_string()));

        // Verify offscreen layout fits within the 960x690 modal without clipping or overlap.
        let renderer = test_renderer();
        let size = Size::new(960., 690.);
        let mut view = app.hero_picker();
        let mut tree = Tree::new(view.as_widget());
        let node = view.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let layout = Layout::new(&node);
        let bounds = layout.bounds();
        assert!(bounds.width <= size.width + 0.5);
        assert!(bounds.height <= size.height + 0.5);
        // MouseArea forwards its child container's layout node directly, so child(0) is the column:
        // heading, zero-gap filter+content group, footer.
        let col = layout.child(0);
        assert_eq!(col.children().count(), 3);
        let header = col.child(0).bounds();
        let body = col.child(1);
        let filter_row = body.child(0).bounds();
        let grid = body.child(1).bounds();
        let footer = col.child(2).bounds();
        assert!(header.y + header.height <= filter_row.y + 0.5);
        assert!(
            (filter_row.y + filter_row.height - grid.y).abs() <= 0.5,
            "dropdown results must sit flush under filter bar: filter bottom={}, grid top={}",
            filter_row.y + filter_row.height,
            grid.y
        );
        let first_facet = body.child(0).child(0).child(0).bounds();
        assert!(
            (first_facet.y + first_facet.height - (filter_row.y + filter_row.height)).abs() <= 0.5,
            "facet button bottom must align with search bar bottom: button={}, row={}",
            first_facet.y + first_facet.height,
            filter_row.y + filter_row.height
        );
        assert!(grid.height > 200.);
        assert!(grid.y + grid.height <= footer.y + 0.5);
        assert!(footer.y + footer.height <= size.height + 0.5);
    }

    #[test]
    fn opening_a_filter_menu_keeps_the_widget_tree_stable() {
        let catalog = Arc::new(Catalog::embedded().unwrap());
        let mut app = ShopBotApp::default();
        app.fitting.catalog = Some(catalog);
        let _ = app.gear_event(Event::Heroes);
        let tag = |app: &ShopBotApp| app.hero_picker().as_widget().tag();
        let closed = tag(&app);
        for slot in 0..app.fitting.picker.filters.len() {
            let _ = app.picker_event(Command::Toggle(slot));
            assert_eq!(app.fitting.picker.open, Some(slot));
            assert_eq!(tag(&app), closed);
            let _ = app.picker_event(Command::Toggle(slot));
            assert_eq!(app.fitting.picker.open, None);
            assert_eq!(tag(&app), closed);
        }
    }

    #[test]
    fn modifying_filters_clears_selected_only_in_batch_picker() {
        let mut app = ShopBotApp::default();
        app.fitting.catalog = Some(Arc::new(Catalog::embedded().unwrap()));
        let doc = serde_json::json!({
            "heroes": [
                {"code": "c1001", "id": "u1", "artifact": "ef101"},
                {"code": "c1002", "id": "u2"}
            ],
            "items": []
        });
        app.fitting.inventory = Inventory::from_export(
            std::path::Path::new("selected-only.json"),
            &serde_json::to_vec(&doc).unwrap(),
            &doc,
        )
        .unwrap()
        .map(Arc::new);
        let _ = app.gear_event(Event::Heroes);
        let _ = app.picker_event(Command::ToggleBatch);
        let _ = app.picker_event(Command::PickHero("c1001".into()));
        let _ = app.picker_event(Command::ToggleSelectedOnly);
        assert!(app.fitting.picker.only_selected);

        // No-op search keeps selected-only active; real search clears it.
        let _ = app.picker_event(Command::Search(String::new()));
        assert!(app.fitting.picker.only_selected);
        let _ = app.picker_event(Command::Search("c1002".into()));
        assert!(!app.fitting.picker.only_selected);

        // Dropdown filter change clears selected-only.
        let _ = app.picker_event(Command::ToggleSelectedOnly);
        assert!(app.fitting.picker.only_selected);
        let _ = app.picker_event(Command::Choose(0, "火焰".into()));
        assert!(!app.fitting.picker.only_selected);

        // Clearing filters also exits selected-only view.
        let _ = app.picker_event(Command::ToggleSelectedOnly);
        assert!(app.fitting.picker.only_selected);
        let _ = app.picker_event(Command::Clear);
        assert!(!app.fitting.picker.only_selected);
    }

    #[test]
    fn picker_matches_atlas_sort_order_after_selected_hero() {
        let mut app = ShopBotApp::default();
        let catalog = Arc::new(Catalog::embedded().unwrap());
        app.fitting.catalog = Some(catalog.clone());
        let doc = serde_json::json!({
            "heroes": [
                {"code": "c3001", "id": "u1", "artifact": "ef101"},
                {"code": "c1001", "id": "u2"},
                {"code": "c2001", "id": "u3"},
                {"code": "c1002", "id": "u4"}
            ],
            "items": []
        });
        app.fitting.inventory = Inventory::from_export(
            std::path::Path::new("picker-sort.json"),
            &serde_json::to_vec(&doc).unwrap(),
            &doc,
        )
        .unwrap()
        .map(Arc::new);
        app.fitting.hero = "c3001".into();

        let results = app.compute_picker_results();
        // 第 1 位保持当前选中英雄。
        assert_eq!(results[0], ("c3001".into(), true));

        let owned_ids: Vec<&str> = results[1..]
            .iter()
            .take_while(|(_, owned)| *owned)
            .map(|(id, _)| id.as_str())
            .collect();
        let unowned_ids: Vec<&str> = results[1 + owned_ids.len()..]
            .iter()
            .map(|(id, _)| id.as_str())
            .collect();

        // 已拥有与未拥有两段均与图鉴 hero_sort_key 完全一致（含同源家族并列与星级降序）。
        assert_eq!(owned_ids, ["c2001", "c1001", "c1002"]);
        assert!(
            owned_ids
                .windows(2)
                .all(|w| catalog.hero_sort_key(w[0]) <= catalog.hero_sort_key(w[1]))
        );
        assert!(!unowned_ids.is_empty());
        assert!(
            unowned_ids
                .windows(2)
                .all(|w| catalog.hero_sort_key(w[0]) <= catalog.hero_sort_key(w[1]))
        );
    }
}
