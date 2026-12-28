//! 界面主题：扁平深色 + 金色强调。
//!
//! **为什么全部是纯色、没有渐变和阴影**：本程序只编了 tiny-skia 软渲染（见
//! `e7-app/Cargo.toml`），每一像素都由 CPU 填充。渐变要逐像素求色，带模糊的阴影
//! 在 `iced_tiny_skia` 里是「每帧新建一张 pixmap + 逐像素算圆角 SDF」——
//! 在 150%/200% 缩放的屏幕上，主窗口是 300 万+ 物理像素，旧主题光是整窗渐变
//! 背景加按钮发光就足以让每次重绘掉到几十毫秒，表现为点击和悬停「黏手」。
//! 纯色填充是 tiny-skia 最快的路径，配合它的脏矩形重绘，悬停只重画按钮那一小块。
//!
//! 因此：**不要在这里重新引入 `gradient` 或 `blur_radius > 0` 的阴影**，
//! 测试会拦。

use iced::widget::{button, container, progress_bar, scrollable, text_input, toggler};
use iced::{Background, Border, Color, Shadow, Theme};
use std::time::Duration;

// ---------------------------------------------------------------------------
// 调色板
// ---------------------------------------------------------------------------

/// 窗口底色。
pub(super) const BG: Color = rgb(0x10, 0x12, 0x14);
/// 侧栏 / 卡片表面。
pub(super) const SURFACE: Color = rgb(0x19, 0x1C, 0x1F);
/// 卡片内的次级表面（输入框、悬停态）。
pub(super) const SURFACE_HI: Color = rgb(0x23, 0x27, 0x2B);
/// 下沉的「井」：日志区、图标底座之外的嵌入区域。
pub(super) const WELL: Color = rgb(0x12, 0x14, 0x16);
pub(super) const BORDER: Color = rgb(0x30, 0x34, 0x37);
pub(super) const BORDER_HI: Color = rgb(0x33, 0x3B, 0x48);

pub(super) const TEXT: Color = rgb(0xE8, 0xEB, 0xF0);
pub(super) const MUTED: Color = rgb(0xAD, 0xB6, 0xBE);
pub(super) const SUBTLE: Color = rgb(0x89, 0x93, 0x9A);

pub(super) const GOLD: Color = rgb(0x76, 0xE8, 0xCA);
pub(super) const BLUE: Color = rgb(0x6A, 0xB0, 0xF3);
pub(super) const GREEN: Color = rgb(0x4C, 0xC3, 0x8A);
pub(super) const RED: Color = rgb(0xEF, 0x6F, 0x6C);
/// 金色实底按钮上的文字。
const ON_GOLD: Color = rgb(0x1B, 0x15, 0x08);

pub(super) const RADIUS_CARD: f32 = 8.0;
pub(super) const OVERLAY_RADIUS: f32 = 14.0;
const RADIUS_CONTROL: f32 = 8.0;

// ---------------------------------------------------------------------------
// 悬浮提示触发延迟（按场景分层）
// ---------------------------------------------------------------------------

/// 图标/角标等无文字控件：快速识义，同时避免 0ms 划过闪烁。
pub(super) const TIP_ICON: Duration = Duration::from_millis(180);
/// 数值差异、截断文本、禁用原因、已选摘要等短信息核查。
pub(super) const TIP_DETAIL: Duration = Duration::from_millis(260);
/// 装备组、神器卡、专属装备、技能/特质等重内容预览卡。
pub(super) const TIP_PREVIEW: Duration = Duration::from_millis(320);
/// 有清晰文字标签的按钮/开关/配置项补充说明。
pub(super) const TIP_HELP: Duration = Duration::from_millis(480);

// ---------------------------------------------------------------------------
// 容器
// ---------------------------------------------------------------------------

/// 窗口根容器：**故意不画背景**。
///
/// 窗口底色由 iced 在每帧开头用主题色（`app_theme` 的 `background` = [`BG`]）清屏，
/// 这里再铺一层整窗大小的纯色是重复劳动，而且代价极高：tiny-skia 填一个矩形时，
/// 无论本次只需重画哪一小块，都会把**整个矩形**的路径栅格化一遍再套裁剪。
/// 整窗背景因此让每一次局部重绘都退化成整窗重填——实测（进程 CPU 时间，200% 缩放，
/// 1220×760 逻辑像素）切一次页 320ms，去掉它后降到 50~90ms。
/// 同理：别给大面积容器加底色，能用窗口底色就用窗口底色。
pub(super) fn root_style(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

pub(super) fn sidebar_style(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(SURFACE)),
        ..container::Style::default()
    }
}

/// 1px 竖向分隔线（iced 的 Border 不支持单侧边框，用细容器代替）。
pub(super) fn divider_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BORDER)),
        ..container::Style::default()
    }
}

/// 侧栏里的分组块：比侧栏底色略亮一档，不画边框。
pub(super) fn group_style(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(SURFACE_HI)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        ..container::Style::default()
    }
}

pub(super) fn well_style(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(WELL)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..container::Style::default()
    }
}

/// 图标底座：强调色 12% 的方块。
pub(super) fn tile_style(accent: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(over(accent.scale_alpha(0.12), SURFACE))),
        border: Border {
            color: accent.scale_alpha(0.22),
            width: 1.0,
            radius: 10.0.into(),
        },
        ..container::Style::default()
    }
}

/// 状态胶囊。
pub(super) fn pill_style(accent: Color) -> container::Style {
    container::Style {
        text_color: Some(accent),
        background: Some(Background::Color(over(accent.scale_alpha(0.14), SURFACE))),
        border: Border {
            color: accent.scale_alpha(0.35),
            width: 1.0,
            radius: 999.0.into(),
        },
        ..container::Style::default()
    }
}

/// 状态灯外圈：正圆描边，不随水平留白拉成椭圆。
pub(super) fn ring_style(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(WELL)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 999.0.into(),
        },
        ..container::Style::default()
    }
}

/// 6px 圆点。
pub(super) fn dot_style(color: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(color)),
        border: Border {
            radius: 999.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

// ---------------------------------------------------------------------------
// 按钮
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonKind {
    /// 金色实底：每屏只出现一次的主操作（开始委托、确认提交）。
    Primary,
    /// 蓝色淡底：换文件、导入偏好、外部读取、云同步等数据来源/辅助操作。
    Info,
    /// 次级：深色底 + 细边框。
    Secondary,
    /// 幽灵：无底色，悬停才显形。用于关闭、展开这类低权重操作。
    Ghost,
    /// 危险：红色淡底。用于删除、停止、放弃当前预览的醒目取消。
    Danger,
}

pub(super) fn button_style(kind: ButtonKind, status: button::Status) -> button::Style {
    let radius = RADIUS_CONTROL.into();
    if status == button::Status::Disabled {
        return button::Style {
            background: Some(Background::Color(rgb(0x1A, 0x1F, 0x27))),
            text_color: MUTED,
            border: Border {
                color: BORDER,
                width: 1.0,
                radius,
            },
            shadow: Shadow::default(),
            snap: false,
        };
    }
    let hovered = status == button::Status::Hovered;
    let pressed = status == button::Status::Pressed;
    let (background, text_color, border) = match kind {
        ButtonKind::Primary => (
            if pressed {
                rgb(0x4A, 0xC1, 0xA3)
            } else if hovered {
                rgb(0x98, 0xF5, 0xDB)
            } else {
                GOLD
            },
            ON_GOLD,
            Color::TRANSPARENT,
        ),
        ButtonKind::Info => (
            over(
                BLUE.scale_alpha(if pressed {
                    0.08
                } else if hovered {
                    0.22
                } else {
                    0.14
                }),
                SURFACE,
            ),
            rgb(0xA6, 0xD1, 0xFA),
            BLUE.scale_alpha(if hovered { 0.70 } else { 0.40 }),
        ),
        ButtonKind::Secondary => (
            if pressed {
                SURFACE
            } else if hovered {
                rgb(0x25, 0x2C, 0x37)
            } else {
                SURFACE_HI
            },
            TEXT,
            if hovered { BORDER_HI } else { BORDER },
        ),
        ButtonKind::Ghost => (
            if pressed {
                SURFACE
            } else if hovered {
                SURFACE_HI
            } else {
                Color::TRANSPARENT
            },
            if hovered || pressed { TEXT } else { MUTED },
            Color::TRANSPARENT,
        ),
        ButtonKind::Danger => (
            over(
                RED.scale_alpha(if pressed {
                    0.08
                } else if hovered {
                    0.22
                } else {
                    0.14
                }),
                SURFACE,
            ),
            rgb(0xF6, 0xA3, 0xA0),
            RED.scale_alpha(if hovered { 0.70 } else { 0.40 }),
        ),
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color,
        border: Border {
            color: border,
            width: 1.0,
            radius,
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

// 选中时保留原强调色的 35%，主要靠描边和文字区分状态。
fn selected_surface() -> Color {
    over(rgb(0x27, 0x68, 0x58).scale_alpha(0.35), SURFACE)
}

/// 分段控件（页面切换）里的一段。
pub(super) fn segment_style(selected: bool, status: button::Status) -> button::Style {
    let hovered = status == button::Status::Hovered;
    button::Style {
        background: Some(Background::Color(if selected {
            selected_surface()
        } else if hovered {
            SURFACE_HI
        } else {
            Color::TRANSPARENT
        })),
        text_color: if selected {
            GOLD
        } else if hovered {
            TEXT
        } else {
            MUTED
        },
        border: Border {
            color: if selected { GOLD } else { Color::TRANSPARENT },
            width: 1.0,
            radius: 7.0.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

/// 列表里可选中的一行（窗口选择器）。
pub(super) fn list_item_style(selected: bool, status: button::Status) -> button::Style {
    let hovered = status == button::Status::Hovered;
    button::Style {
        background: Some(Background::Color(if selected {
            selected_surface()
        } else if hovered {
            SURFACE_HI
        } else {
            SURFACE
        })),
        text_color: if selected { GOLD } else { TEXT },
        border: Border {
            color: if selected { GOLD } else { BORDER },
            width: if selected { 1.5 } else { 1.0 },
            radius: RADIUS_CONTROL.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

// ---------------------------------------------------------------------------
// 表单控件
// ---------------------------------------------------------------------------

pub(super) fn toggler_style(_theme: &Theme, status: toggler::Status) -> toggler::Style {
    let (is_toggled, hovered) = match status {
        toggler::Status::Active { is_toggled } => (is_toggled, false),
        toggler::Status::Hovered { is_toggled } => (is_toggled, true),
        toggler::Status::Disabled { is_toggled } => (is_toggled, false),
    };
    toggler::Style {
        background: Background::Color(if is_toggled {
            if hovered { rgb(0x8C, 0xC6, 0xF7) } else { BLUE }
        } else if hovered {
            BORDER_HI
        } else {
            BORDER
        }),
        foreground: Background::Color(if is_toggled { TEXT } else { MUTED }),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        background_border_width: 0.0,
        background_border_color: Color::TRANSPARENT,
        // 文字不画在滑块上，保持主题默认；圆角由高度决定（椭圆滑块）。
        text_color: None,
        border_radius: None,
        // 滑块与边框之间的相对间距，取 iced 0.14 默认值。
        padding_ratio: 0.1,
    }
}

pub(super) fn input_style(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let (border, value) = match status {
        text_input::Status::Active => (BORDER, TEXT),
        text_input::Status::Hovered => (BORDER_HI, TEXT),
        text_input::Status::Focused { .. } => (GOLD.scale_alpha(0.80), TEXT),
        text_input::Status::Disabled => (BORDER, MUTED),
    };
    text_input::Style {
        background: Background::Color(WELL),
        border: Border {
            color: border,
            width: 1.0,
            radius: RADIUS_CONTROL.into(),
        },
        icon: MUTED,
        placeholder: SUBTLE,
        value,
        selection: rgb(0x3A, 0x55, 0x75),
    }
}

pub(super) fn progress_style(accent: Color) -> progress_bar::Style {
    progress_bar::Style {
        background: Background::Color(BORDER),
        bar: Background::Color(accent),
        border: Border {
            radius: 999.0.into(),
            ..Border::default()
        },
    }
}

pub(super) fn slim_scrollbar() -> scrollable::Scrollbar {
    scrollable::Scrollbar::new()
        .width(4)
        .scroller_width(4)
        .margin(1)
}

pub(super) fn slim_scroll() -> scrollable::Direction {
    scrollable::Direction::Vertical(slim_scrollbar().spacing(9))
}

/// 滚动条样式：与原英雄详情弹层一致，采用 iced 默认主题配色（带轨道底色，触碰/拖动滑块时主题色高亮）。
pub(super) fn scrollable_style(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    scrollable::default(theme, status)
}

// ---------------------------------------------------------------------------
// 悬浮窗与主题
// ---------------------------------------------------------------------------

pub(super) fn overlay_style() -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(SURFACE)),
        border: Border {
            color: GOLD.scale_alpha(0.55),
            width: 1.0,
            radius: RADIUS_CARD.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

/// 独立悬浮窗卡片：圆角与 `SetWindowRgn` 裁剪半径（[`OVERLAY_RADIUS`]）保持一致，
/// 2px 描边避免 GDI 整数圆角区域在四角切掉细线。
pub(super) fn overlay_card_style() -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(SURFACE)),
        border: Border {
            color: GOLD.scale_alpha(0.55),
            width: 2.0,
            radius: OVERLAY_RADIUS.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

/// 悬浮圆球：实心底 + 状态色描边。
///
/// 窗口本身被 `SetWindowRgn` 裁成椭圆，这里 radius 只是让描边跟着走圆弧。
/// 宽度从 3.0 减到 2.0：描边越粗，椭圆边缘被裁切时的「阶梯感」越明显
/// （软渲染下没有抗锯齿，粗描边会在圆弧上看出方块）；2px 在 80px 直径上
/// 比例仍清楚，又比 3px 更贴椭圆。
pub(super) fn ball_style(accent: Color) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(SURFACE)),
        border: Border {
            color: accent,
            width: 2.0,
            radius: 999.0.into(),
        },
        ..container::Style::default()
    }
}

pub(super) fn app_theme() -> Theme {
    Theme::custom(
        "e7".to_owned(),
        iced::theme::Palette {
            background: BG,
            text: TEXT,
            primary: GOLD,
            success: GREEN,
            warning: GOLD,
            danger: RED,
        },
    )
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}

/// 把半透明色预先合成到底色上，得到不透明的纯色。
///
/// 预合成而不是直接交给渲染器混合：结果可在测试里算对比度，而且纯不透明色
/// 在 tiny-skia 里走的是最快的填充路径。
pub(super) fn over(top: Color, bottom: Color) -> Color {
    let a = top.a;
    Color::from_rgb(
        top.r * a + bottom.r * (1.0 - a),
        top.g * a + bottom.g * (1.0 - a),
        top.b * a + bottom.b * (1.0 - a),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color) -> f32 {
        fn linear(channel: f32) -> f32 {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    fn contrast(first: Color, second: Color) -> f32 {
        let first = luminance(first);
        let second = luminance(second);
        (first.max(second) + 0.05) / (first.min(second) + 0.05)
    }

    fn solid(background: Option<Background>, under: Color) -> Color {
        match background {
            Some(Background::Color(color)) => over(color, under),
            other => panic!("只允许纯色背景（软渲染性能），实际 {other:?}"),
        }
    }

    const KINDS: [ButtonKind; 5] = [
        ButtonKind::Primary,
        ButtonKind::Info,
        ButtonKind::Secondary,
        ButtonKind::Ghost,
        ButtonKind::Danger,
    ];
    const STATUSES: [button::Status; 4] = [
        button::Status::Active,
        button::Status::Hovered,
        button::Status::Pressed,
        button::Status::Disabled,
    ];

    #[test]
    fn overlay_keeps_opaque_background_and_readable_text() {
        let style = overlay_style();
        let Some(Background::Color(background)) = style.background else {
            panic!("悬浮层必须使用纯色背景");
        };
        assert_eq!(background.a, 1.0);
        assert!(contrast(style.text_color.unwrap(), background) >= 7.0);
    }

    #[test]
    fn app_theme_is_single_and_readable() {
        let theme = app_theme();
        assert_eq!(theme.to_string(), "e7");
        assert!(luminance(theme.palette().background) < 0.08);
        assert!(contrast(TEXT, theme.palette().background) >= 7.0);
        assert!(contrast(MUTED, SURFACE) >= 4.5, "次要文字在卡片上必须可读");
    }

    /// 软渲染下渐变与模糊阴影是主要的重绘开销；所有按钮只能是纯色、无阴影。
    #[test]
    fn buttons_are_flat_and_readable_in_every_status() {
        for kind in KINDS {
            for status in STATUSES {
                let style = button_style(kind, status);
                assert_eq!(
                    style.shadow.blur_radius, 0.0,
                    "{kind:?} {status:?} 不应有模糊阴影"
                );
                let background = solid(style.background, SURFACE);
                assert!(
                    contrast(style.text_color, background) >= 4.5,
                    "{kind:?} {status:?} 文字对比度不足"
                );
            }
            assert_ne!(
                button_style(kind, button::Status::Active),
                button_style(kind, button::Status::Hovered),
                "{kind:?} 悬停必须有反馈"
            );
        }
    }

    #[test]
    fn segments_and_list_items_are_flat_and_readable() {
        for selected in [true, false] {
            for status in STATUSES {
                for style in [
                    segment_style(selected, status),
                    list_item_style(selected, status),
                ] {
                    let background = solid(style.background, SURFACE);
                    assert!(contrast(style.text_color, background) >= 4.5);
                }
            }
        }
    }

    /// 根容器不得再铺整窗背景，见 `root_style` 的说明。
    #[test]
    fn root_container_has_no_fullscreen_fill() {
        assert!(root_style(&app_theme()).background.is_none());
    }

    #[test]
    fn containers_have_no_blurred_shadow() {
        let theme = app_theme();
        for style in [
            sidebar_style(&theme),
            group_style(&theme),
            well_style(&theme),
            tile_style(GOLD),
            pill_style(GREEN),
            overlay_style(),
            ball_style(GREEN),
        ] {
            assert_eq!(style.shadow.blur_radius, 0.0);
            solid(style.background, BG);
        }
    }
}
