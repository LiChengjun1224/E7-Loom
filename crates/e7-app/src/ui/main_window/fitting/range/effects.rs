//! 通用战场效果与共用目标调节栏。展开和当前选项不改变伤害配置。
use super::*;
use iced::widget::column;

use iced::Color;

const MINT: Color = Color::from_rgb8(0x7d, 0xe5, 0xcf);
const MUTED: Color = Color::from_rgb8(0x9f, 0xb2, 0xbb);
const INK: Color = Color::from_rgb8(0xdb, 0xe5, 0xea);

pub(super) fn tile(
    active: bool,
    negative: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style + Copy {
    move |_, status| {
        let (fill, stroke, ink) = match (active, negative) {
            (true, false) => (0x173b36, 0x50bea8, 0x91f5de),
            (true, true) => (0x452829, 0xdf7b70, 0xffb3a8),
            (false, false) => (0x20282b, 0x20282b, 0xcfdbe1),
            (false, true) => (0x20282b, 0x20282b, 0xffc0b8),
        };
        let rgb = |hex: u32| Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
        let mut style = button::Style {
            background: Some(rgb(fill).into()),
            text_color: rgb(ink),
            border: iced::Border::default()
                .rounded(5)
                .width(1)
                .color(rgb(stroke)),
            ..Default::default()
        };
        match status {
            button::Status::Hovered => style.border.color = rgb(0x87dece),
            button::Status::Pressed => {
                style.border.color = MINT;
                style.background = Some(rgb(0x27383a).into());
            }
            button::Status::Disabled if !active => style.text_color = epic::SUBTLE,
            button::Status::Disabled => {}
            button::Status::Active => {}
        }
        style
    }
}

fn link(label: String, edit: Edit) -> Element<'static, Message> {
    let color = if matches!(edit, Edit::ExpandEffects(_)) {
        MINT
    } else {
        MUTED
    };
    button(text(label).size(11).color(color))
        .on_press(event(edit))
        .height(22)
        .padding([3, 4])
        .style(iced::widget::button::text)
        .into()
}

pub(super) fn divider() -> Element<'static, Message> {
    container(iced::widget::Space::new())
        .height(1)
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(Color::from_rgb8(0x30, 0x38, 0x3b).into()),
            ..Default::default()
        })
        .into()
}

pub(super) fn panel_style(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Color::from_rgb8(0x11, 0x15, 0x16).into()),
        border: iced::Border::default().rounded(8),
        text_color: Some(INK),
        ..Default::default()
    }
}

impl Range {
    pub(in super::super) fn effect_panel(&self, hero: &Hero) -> Element<'_, Message> {
        container(
            column![
                self.effects(hero, false),
                divider(),
                self.effects(hero, true),
                divider(),
                self.values()
            ]
            .spacing(8),
        )
        .width(Length::Fill)
        .padding([8, 12])
        .style(panel_style)
        .into()
    }

    fn effect_button(&self, hero: &Hero, index: usize) -> Element<'static, Message> {
        let (name, key) = effect_info(index);
        let icon = if index == 7 {
            artwork(&format!("element/{}", element_info(&hero.element).0), 19)
        } else {
            artwork(key, 19)
        };
        let allowed = effect_allowed(hero, self.fight.alternate, index);
        let selected = allowed && self.fight.has(index);
        let negative = matches!(index, 2 | 8 | 10 | 18 | 23 | 24 | 25);
        let control = button(
            row![]
                .extend(icon.map(Into::into))
                .push(text(name).size(12))
                .spacing(7)
                .align_y(Center),
        )
        .width(Length::Fill)
        .height(26)
        .padding([3, 7])
        .style(move |theme, status| {
            let mut style = tile(selected, negative)(theme, status);
            if !allowed {
                style.border.color = epic::RED;
            }
            style
        })
        .on_press_maybe(allowed.then(|| event(Edit::Toggle(index))));
        let hint = match index {
            _ if !allowed => "当前英雄或形态机制下该效果不生效",
            15 => "暴击率提升 50%，影响期望伤害",
            16 => "单一攻击穿透 50%，其他攻击穿透 25%",
            17 => "命中提升 50%，影响期望伤害",
            18 => "命中降低 50%，影响期望伤害",
            19 => "视为目标有防护罩，触发对应技能条件，不扣除防护罩吸收量",
            20 => "暴击抗性提升 50%，影响期望伤害",
            21 => "穿透抗性提升 50%，与输入的穿透抗性合计不超过 100%",
            22 => "回避提升 50%，影响期望伤害",
            23 | 24 => "计入自动弱化数，触发对应技能条件",
            25 => "计入自动弱化数，降低目标暴击抗性和回避，触发对应技能条件",
            26 => "受到全体攻击时伤害降低 50%，与手动设置取较高值",
            _ => "",
        };
        if let Some(effect) = battle_effect(index) {
            let detail = if hint.is_empty() {
                effect.description.as_str()
            } else {
                hint
            };
            toolbar_hint(control, &effect.name, detail)
        } else if !hint.is_empty() {
            tip(control, hint, tooltip::Position::Top)
        } else {
            control.into()
        }
    }

    fn effects(&self, hero: &Hero, target: bool) -> Element<'static, Message> {
        let (title, ids, common) = if target {
            ("目标", battle::TARGET_EFFECTS, 4)
        } else {
            ("自身", battle::SELF_EFFECTS, 8)
        };
        let expanded = self.expanded[target as usize];
        let count = |ids: &[usize]| {
            ids.iter()
                .filter(|&&i| self.fight.has(i) && effect_allowed(hero, self.fight.alternate, i))
                .count()
        };
        let hidden = count(&ids[common..]);
        let more = if expanded {
            "收起 ▴".to_owned()
        } else if hidden > 0 {
            format!("更多 · 已选 {hidden} ▾")
        } else {
            "更多 ▾".to_owned()
        };
        let header = row![
            text(title).size(13).font(title_font()),
            text(format!("· 已选 {}", count(&ids)))
                .size(11)
                .color(Color::from_rgb8(0x99, 0xab, 0xb4))
                .width(Length::Fill),
            link(more, Edit::ExpandEffects(target)),
            link("清空".into(), Edit::ClearEffects(target))
        ]
        .spacing(4)
        .align_y(Center);
        let visible = if expanded { ids.len() } else { common };
        let pairs = ids[..visible].as_chunks::<2>().0.iter().map(|pair| {
            row![
                self.effect_button(hero, pair[0]),
                self.effect_button(hero, pair[1])
            ]
            .spacing(4)
            .into()
        });
        column![header, column![].extend(pairs).spacing(3)]
            .spacing(6)
            .into()
    }

    fn values(&self) -> Element<'_, Message> {
        let header = row![
            text("目标数值")
                .size(13)
                .font(title_font())
                .width(Length::Fill),
            link("重置".into(), Edit::ResetValues)
        ]
        .align_y(Center);
        type Field<'a> = (
            &'static str,
            &'a str,
            fn(String) -> Edit,
            u32,
            u32,
            u32,
            [u32; 4],
        );
        let fields: [Field<'_>; 3] = [
            (
                "防御力",
                &self.defense,
                Edit::Defense,
                1500,
                50,
                9999,
                [1000, 1500, 2000, 2500],
            ),
            (
                "伤害降低",
                &self.reduction,
                Edit::Reduction,
                0,
                5,
                100,
                [0, 15, 30, 50],
            ),
            (
                "穿透抗性",
                &self.resist,
                Edit::Resist,
                0,
                5,
                100,
                [0, 30, 50, 100],
            ),
        ];
        let tabs = fields.iter().enumerate().fold(
            row![].spacing(4),
            |tabs, (i, &(label, value, _, default, ..))| {
                let shown = value.parse::<u32>().unwrap_or(default);
                let suffix = if i == 0 { "" } else { "%" };
                let active = i == self.selected_value;
                tabs.push(
                    button(
                        column![
                            text(label).size(12),
                            text(format!("{shown}{suffix}")).size(14).font(title_font())
                        ]
                        .align_x(Center)
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .height(45)
                    .padding([4, 0])
                    .style(tile(active, false))
                    .on_press(event(Edit::SelectValue(i))),
                )
            },
        );
        let (label, value, edit, default, step, max, options) = fields[self.selected_value];
        let current = value.parse().unwrap_or(default);
        let suffix = if self.selected_value == 0 { "" } else { "%" };
        let controls = row![
            number_input(label, value, edit, default, step, max),
            presets(&options, Some(current), edit, suffix)
        ]
        .spacing(4)
        .align_y(Center);
        column![header, tabs, controls].spacing(6).into()
    }
}
