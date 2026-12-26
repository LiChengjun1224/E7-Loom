//! 通知只在卡片自己的控件树中刷新，避免倒计时重建配装结果与装备网格。
use super::{Message, NOTICE_SLIDE, Notice, NoticeEntry, epic, motion, notice_body, notice_offset};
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
