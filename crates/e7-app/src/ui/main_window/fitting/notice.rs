//! 通知只在卡片自己的控件树中刷新，避免倒计时重建配装结果与装备网格。
use super::*;
use iced::widget::column;
use iced::widget::svg::Handle;
use iced::window::RedrawRequest::{NextFrame, Wait};
use iced::{Element, Vector};
use std::sync::OnceLock;

pub(super) fn icon(kind: Notice) -> Handle {
    static ICONS: [OnceLock<Handle>; 3] = [const { OnceLock::new() }; 3];
    ICONS[kind as usize].get_or_init(|| {
        let (accent, _, shape) = kind.meta();
        let [red, green, blue, _] = accent.into_rgba8();
        let art = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="rgb({red},{green},{blue})" stroke-linecap="round" stroke-linejoin="round" stroke-width="2.1">{shape}</svg>"##
        );
        Handle::from_memory(art.into_bytes())
    }).clone()
}

pub(super) fn pause_icon() -> Handle {
    static PAUSE: OnceLock<Handle> = OnceLock::new();
    PAUSE.get_or_init(|| {
        let [r, g, b, _] = epic::MUTED.into_rgba8();
        let art = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="rgb({r},{g},{b})"><rect x="2.2" y="2" width="2.4" height="8" rx="1"/><rect x="7.4" y="2" width="2.4" height="8" rx="1"/></svg>"##
        );
        Handle::from_memory(art.into_bytes())
    }).clone()
}

pub(super) fn card(entry: &NoticeEntry) -> Element<'_, Message> {
    motion::animate(notice_body(entry), move |now| {
        let elapsed = entry.elapsed_at(now);
        let paused = entry.hovered && (NOTICE_SLIDE..entry.exit_start()).contains(&elapsed);
        motion::Frame {
            offset: Vector::new(notice_offset(entry, elapsed), 0.),
            scale: 1.,
            interactive: true,
            redraw: if elapsed >= entry.duration || paused {
                Wait
            } else {
                NextFrame
            },
            replacement: None,
        }
    })
}

pub(super) const MAX_NOTICES: usize = 3;
pub(super) const NOTICE_SLIDE: f32 = 0.28;
pub(super) const NOTICE_INSET: f32 = 16.;
pub(super) const NOTICE_WIDTH: f32 = 336.;
pub(super) const NOTICE_PAD_LEFT: f32 = 13.;
pub(super) const NOTICE_PAD_RIGHT: f32 = 14.;
pub(super) const NOTICE_BAR_WIDTH: f32 = NOTICE_WIDTH - NOTICE_PAD_LEFT - NOTICE_PAD_RIGHT;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Notice {
    Success,
    Warning,
    Failure,
}

impl Notice {
    pub(super) fn duration(self) -> f32 {
        match self {
            Notice::Success => 2.8,
            Notice::Warning => 3.8,
            Notice::Failure => 5.0,
        }
    }

    pub(super) fn meta(self) -> (iced::Color, &'static str, &'static str) {
        match self {
            Notice::Success => (
                epic::GREEN,
                "已完成",
                r#"<circle cx="12" cy="12" r="9.2"/><path d="M8.3 12.2l2.5 2.5 4.9-5.2"/>"#,
            ),
            Notice::Warning => (
                iced::Color::from_rgb8(0xF5, 0xC4, 0x51),
                "提示",
                r#"<path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/><path d="M12 9v4.2"/><path d="M12 17h.01"/>"#,
            ),
            Notice::Failure => (
                epic::RED,
                "操作失败",
                r#"<circle cx="12" cy="12" r="9.2"/><path d="M9.3 9.3l5.4 5.4M14.7 9.3l-5.4 5.4"/>"#,
            ),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct NoticeEntry {
    pub(super) id: u64,
    pub(super) kind: Notice,
    pub(super) message: String,
    pub(super) duration: f32,
    pub(super) count: u32,
    pub(super) elapsed: f32,
    pub(super) last_tick: Instant,
    pub(super) hovered: bool,
    pub(super) dismissed_at: Option<f32>,
}

impl NoticeEntry {
    pub(super) fn new(id: u64, kind: Notice, message: String, now: Instant) -> Self {
        Self {
            id,
            kind,
            duration: kind.duration()
                + if message.chars().nth(36).is_some() {
                    1.8
                } else {
                    0.
                },
            message,
            count: 1,
            elapsed: 0.,
            last_tick: now,
            hovered: false,
            dismissed_at: None,
        }
    }

    pub(super) fn dismiss(&mut self, now: Instant) {
        self.advance(now);
        if self.elapsed >= self.exit_start() {
            return;
        }
        // 冻结入场姿态和进度条，退出期间不再响应悬停暂停。
        self.dismissed_at = Some(self.elapsed);
        self.elapsed = self.exit_start();
    }

    pub(super) fn exit_start(&self) -> f32 {
        (self.duration - NOTICE_SLIDE).max(NOTICE_SLIDE)
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        if self.hovered && self.elapsed < self.exit_start() {
            None
        } else {
            Some(self.last_tick + Duration::from_secs_f32((self.duration - self.elapsed).max(0.)))
        }
    }

    #[cfg(test)]
    pub(super) fn is_paused_settled(&self) -> bool {
        self.hovered && self.elapsed >= NOTICE_SLIDE && self.elapsed < self.exit_start()
    }

    #[cfg(test)]
    pub(super) fn remaining(&self) -> f32 {
        self.remaining_at(self.current_elapsed())
    }

    pub(super) fn remaining_at(&self, elapsed: f32) -> f32 {
        let hold = (self.exit_start() - NOTICE_SLIDE).max(0.01);
        (1. - (elapsed - NOTICE_SLIDE) / hold).clamp(0., 1.)
    }

    pub(super) fn refresh(&mut self, now: Instant) {
        self.count = self.count.saturating_add(1);
        self.elapsed = self.elapsed_at(now).min(NOTICE_SLIDE);
        self.last_tick = now;
    }

    pub(super) fn set_hovered(&mut self, hovered: bool, now: Instant) {
        self.advance(now);
        if self.dismissed_at.is_none() {
            self.hovered = hovered;
        }
    }

    pub(super) fn advance(&mut self, now: Instant) {
        self.elapsed = self.elapsed_at(now);
        self.last_tick = now;
    }

    pub(super) fn tick(&mut self, now: Instant) -> bool {
        self.advance(now);
        self.elapsed < self.duration
    }

    #[cfg(test)]
    pub(super) fn current_elapsed(&self) -> f32 {
        self.elapsed_at(Instant::now())
    }

    pub(super) fn elapsed_at(&self, now: Instant) -> f32 {
        let dt = now.saturating_duration_since(self.last_tick).as_secs_f32();
        if self.hovered && self.elapsed < self.exit_start() {
            if self.elapsed < NOTICE_SLIDE {
                (self.elapsed + dt).min(NOTICE_SLIDE)
            } else {
                self.elapsed
            }
        } else {
            self.elapsed + dt
        }
    }
}

pub(super) fn push_notice(
    notices: &mut Vec<NoticeEntry>,
    seq: &mut u64,
    kind: Notice,
    message: impl Into<String>,
) {
    let message = message.into();
    let now = Instant::now();
    if let Some(existing) = notices.first_mut().filter(|entry| {
        entry.dismissed_at.is_none() && entry.kind == kind && entry.message == message
    }) {
        existing.refresh(now);
        return;
    }
    *seq = seq.wrapping_add(1);
    notices.insert(0, NoticeEntry::new(*seq, kind, message, now));
    notices.truncate(MAX_NOTICES);
}

impl ShopBotApp {
    pub(in super::super) fn app_update_button(&self) -> Option<Element<'_, Message>> {
        let release = self.fitting.available_update.as_ref()?;
        let (icon, label, on_press) = if let Some(progress) = &self.fitting.update_progress {
            let can_cancel = progress.phase() != crate::app_update::Phase::Verifying;
            (
                '\u{e148}',
                progress.label(),
                can_cancel.then(|| action(Event::ApplyUpdate)),
            )
        } else if release.can_self_update() {
            (
                '\u{e0b6}',
                format!("更新 {}", release.tag),
                Some(action(Event::ApplyUpdate)),
            )
        } else {
            (
                '\u{e0bd}',
                format!("下载 {}", release.tag),
                Some(action(Event::ApplyUpdate)),
            )
        };
        let kind = if self.fitting.update_progress.is_some() && on_press.is_some() {
            ButtonKind::Danger
        } else {
            ButtonKind::Info
        };
        Some(
            button(
                row![
                    glyph(icon, 14.0),
                    text(label)
                        .size(12)
                        .font(title_font())
                        .wrapping(iced::widget::text::Wrapping::None)
                ]
                .spacing(6)
                .align_y(Center),
            )
            .width(Length::Shrink)
            .style(move |_, status| epic::button_style(kind, status))
            .on_press_maybe(on_press)
            .padding([6, 12])
            .into(),
        )
    }

    pub(in super::super) fn gear_notices(&self) -> Option<Element<'_, Message>> {
        if self.fitting.notices.is_empty() {
            return None;
        }
        let mut cards = iced::widget::keyed::Column::new()
            .spacing(10)
            .align_items(iced::Alignment::End);
        for entry in &self.fitting.notices {
            cards = cards.push(entry.id, motion::notice_slot(gear_notice(entry)));
        }
        Some(
            container(cards)
                .padding(NOTICE_INSET)
                .align_right(Length::Fill)
                .into(),
        )
    }
}

pub(super) fn gear_notice(entry: &NoticeEntry) -> Element<'_, Message> {
    notice::card(entry)
}

pub(super) fn notice_offset(entry: &NoticeEntry, elapsed: f32) -> f32 {
    let exit_start = entry.exit_start();
    let source = entry.dismissed_at.unwrap_or(elapsed);
    // 右边缘外起步，沿同一条水平轨迹返回；中途关闭只滑完剩余距离。
    let smooth = |t: f32| {
        let t = t.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let visible =
        smooth(source / NOTICE_SLIDE) * (1. - smooth((elapsed - exit_start) / NOTICE_SLIDE));
    (NOTICE_WIDTH + NOTICE_INSET) * (1. - visible)
}

pub(super) fn notice_body(entry: &NoticeEntry) -> Element<'_, Message> {
    let paused = entry.hovered;
    let (accent, label, _) = entry.kind.meta();
    let base_bg = if paused {
        iced::Color::from_rgb8(0x21, 0x25, 0x2B)
    } else {
        iced::Color::from_rgb8(0x1C, 0x20, 0x25)
    };
    let card_bg = epic::over(
        accent.scale_alpha(if paused { 0.06 } else { 0.03 }),
        base_bg,
    );
    let icon_bg = epic::over(
        accent.scale_alpha(if paused { 0.17 } else { 0.13 }),
        card_bg,
    );
    let track_bg = epic::over(iced::Color::BLACK.scale_alpha(0.32), card_bg);
    let badge = iced::widget::svg(notice::icon(entry.kind))
        .width(22)
        .height(22);

    let mut header = row![
        text(label).size(11).font(title_font()).color(accent),
        Space::new().width(Length::Fill),
    ]
    .height(18)
    .spacing(6)
    .align_y(Center);

    if paused {
        let pause_pill = container(
            row![
                iced::widget::svg(notice::pause_icon()).width(9).height(9),
                text("已暂停").size(10).color(epic::MUTED),
            ]
            .spacing(3)
            .align_y(Center),
        )
        .padding([1, 6])
        .style(move |_| container::Style {
            background: Some(epic::SURFACE_HI.into()),
            border: iced::Border::default()
                .rounded(999)
                .width(1)
                .color(epic::BORDER_HI),
            ..Default::default()
        });
        header = header.push(pause_pill);
    }

    if entry.count > 1 {
        let count_pill = container(
            text(format!("×{}", entry.count))
                .size(10)
                .font(title_font())
                .color(accent),
        )
        .padding([1, 6])
        .style(move |_| container::Style {
            background: Some(icon_bg.into()),
            border: iced::Border::default()
                .rounded(999)
                .width(1)
                .color(accent.scale_alpha(0.32)),
            ..Default::default()
        });
        header = header.push(motion::change(entry.count, 0, count_pill));
    }

    let id = entry.id;
    header = header.push(container(text("×").size(13).color(epic::MUTED)).padding([0, 4]));

    let copy = column![
        header,
        text(&entry.message)
            .size(13)
            .line_height(1.32)
            .width(Length::Fill)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
            .color(epic::TEXT),
    ]
    .spacing(3)
    .width(Length::Fill);

    let main_row = row![badge, copy].spacing(11).align_y(Center);

    // 固定布局，只改变填充比例。重绘时不用重新测量整张卡片。
    let progress_track = motion::countdown(
        container(Space::new())
            .width(NOTICE_BAR_WIDTH)
            .height(3)
            .style(move |_| container::Style {
                background: Some(track_bg.into()),
                border: iced::Border::default().rounded(999),
                snap: false,
                ..Default::default()
            }),
        accent.scale_alpha(if paused { 0.56 } else { 0.92 }),
        move |now| entry.remaining_at(entry.dismissed_at.unwrap_or_else(|| entry.elapsed_at(now))),
    );

    let card = container(column![main_row, progress_track].spacing(9))
        .width(NOTICE_WIDTH)
        .padding(iced::Padding {
            top: 11.,
            right: NOTICE_PAD_RIGHT,
            bottom: 9.,
            left: NOTICE_PAD_LEFT,
        })
        .style(move |_| container::Style {
            background: Some(card_bg.into()),
            border: iced::Border::default()
                .rounded(10)
                .width(1)
                .color(accent.scale_alpha(if paused { 0.58 } else { 0.30 })),
            shadow: iced::Shadow::default(),
            snap: false,
            ..Default::default()
        });
    let interactive = mouse_area(card)
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(action(Event::NoticeDismiss(id)))
        .on_enter(action(Event::NoticeHover(id, true)))
        .on_exit(action(Event::NoticeHover(id, false)));
    interactive.into()
}
