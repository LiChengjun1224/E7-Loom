use super::*;
use iced::widget::column;

impl ShopBotApp {
    pub(super) fn view_main(&self) -> Element<'_, Message> {
        let segments = Page::ALL.into_iter().fold(row![], |segments, page| {
            let selected = self.page == page;
            segments.push(
                button(container(text(page.label()).size(14)).center(Length::Fill))
                    .width(TAB_W)
                    .height(TAB_H)
                    .padding(0)
                    .on_press_maybe((!selected).then_some(Message::SelectPage(page)))
                    .style(move |_, status| epic::segment_style(selected, status)),
            )
        });
        let index = self.page as usize;
        let tabs = container(motion::tabs(index, segments))
            .padding(3)
            .style(epic::well_style);
        let (left, right): (Element<'_, Message>, Element<'_, Message>) = match self.page {
            Page::Stats => {
                let (label, action) = if self.overlay_window.is_some() {
                    ("隐藏悬浮窗", Message::HideOverlay)
                } else {
                    ("悬浮窗", Message::ShowOverlay)
                };
                let brand = row![
                    image(self.assets.brand.clone()).width(36).height(36),
                    column![
                        text("E7-Loom").font(title_font()).size(18),
                        text("第七史诗桌面助手").size(11).color(epic::MUTED)
                    ],
                    motion::change(&self.status, 0, pill(&self.status, self.status_color()))
                ]
                .align_y(iced::Alignment::Center)
                .spacing(10);
                let overlay =
                    icon_action('\u{e3b2}', label, action, ButtonKind::Secondary).padding([6, 12]);
                let right: Element<'_, Message> = if let Some(update) = self.app_update_button() {
                    row![update, overlay]
                        .spacing(8)
                        .align_y(iced::Alignment::Center)
                        .into()
                } else {
                    overlay.into()
                };
                (brand.into(), right)
            }
            Page::Gear => (self.gear_import(), self.gear_mcp()),
            Page::Library => (
                text("资源库").font(title_font()).size(18).into(),
                self.library_tools(),
            ),
        };
        let header = row![
            container(motion::change(index, 0, left))
                .width(Length::Fill)
                .clip(true),
            tabs,
            container(motion::change(index, 2, right))
                .align_right(Length::Fill)
                .clip(true)
        ]
        .height(TAB_H + 6.0)
        .spacing(12)
        .align_y(iced::Alignment::Center);
        let content = match self.page {
            Page::Stats => row![
                container(self.view_sidebar())
                    .width(f32::from(SIDEBAR_WIDTH))
                    .height(Length::Fill)
                    .style(epic::sidebar_style),
                container(Space::new())
                    .width(1)
                    .height(Length::Fill)
                    .style(epic::divider_style),
                container(self.view_stats())
                    .padding([16, 26])
                    .width(Length::Fill)
                    .height(Length::Fill),
            ]
            .into(),
            Page::Gear => self.gear_page(),
            Page::Library => self.library_page(),
        };
        let padding = if self.page == Page::Stats {
            iced::Padding::ZERO
        } else {
            iced::Padding::from([7, 22]).bottom(10)
        };
        container(column![
            container(header).padding(iced::Padding::from([7, 22]).top(10)),
            separator(),
            container(content)
                .padding(padding)
                .width(Length::Fill)
                .height(Length::Fill)
                .clip(true)
        ])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(epic::root_style)
        .into()
    }
}
