use super::*;
mod repeat;
use iced::widget::column;

pub(super) fn caption(label: &'static str) -> Element<'static, Message> {
    text(label).size(12).color(epic::MUTED).width(74).into()
}

pub(super) fn result(value: String) -> Element<'static, Message> {
    text(value)
        .size(12)
        .font(title_font())
        .color(AMBER)
        .align_x(iced::Right)
        .width(Length::Fill)
        .wrapping(iced::widget::text::Wrapping::None)
        .into()
}

pub(super) fn square(n: u8, active: bool, edit: Edit, side: f32) -> motion::Action<'static> {
    choice_fixed(&n.to_string(), active, edit, side, side)
        .padding(0)
        .style(effects::tile(active, false))
}

pub(super) fn number_strip(
    min: u8,
    max: u8,
    current: Option<u8>,
    edit: fn(u8) -> Edit,
) -> Element<'static, Message> {
    responsive(move |size| {
        let count = f32::from(max.saturating_sub(min) + 1);
        let spans = (count - 1.).max(1.);
        let side = ((size.width - 2. * (count - 1.)) / count)
            .floor()
            .clamp(1., 26.);
        let gap = ((size.width - count * side) / spans).clamp(2., 8.);
        (min..=max)
            .fold(row![].spacing(gap), |r, n| {
                r.push(square(n, current == Some(n), edit(n), side))
            })
            .into()
    })
    .height(26)
    .into()
}

// 六格数字与二选一共用左右边界；每个选项覆盖三格及两个内部间隙。
fn digit_side(width: f32, label_width: f32, count: f32) -> f32 {
    ((width - label_width - 86. - 8. - 3. * (count - 1.)) / count)
        .floor()
        .clamp(19., 26.)
}

pub(super) fn digits(
    label: &'static str,
    n: u8,
    min: u8,
    max: u8,
    edit: fn(u8) -> Edit,
    output: String,
) -> Element<'static, Message> {
    responsive(move |size| {
        let count = f32::from(max - min + 1);
        let side = digit_side(size.width, 74., count);
        let buttons = (min..=max).fold(row![].spacing(3), |r, i| {
            r.push(square(i, i == n, edit(i), side))
        });
        row![caption(label), buttons, result(output.clone())]
            .spacing(4)
            .height(26)
            .align_y(Center)
            .into()
    })
    .height(26)
    .into()
}

pub(super) fn stack_pills(
    label: &'static str,
    count: u8,
    max: u8,
    readout: String,
) -> Element<'static, Message> {
    if max <= 5 {
        return digits(label, count, 0, max, Edit::Stacks, readout);
    }
    column![
        row![caption(label), result(readout)].align_y(Center),
        number_strip(0, max, Some(count), Edit::Stacks)
    ]
    .spacing(4)
    .into()
}

pub(super) fn stepper<'a>(
    label: &'static str,
    value: &'a str,
    edit: fn(String) -> Edit,
    default: u32,
    step: u32,
    max: u32,
    output: String,
) -> Element<'a, Message> {
    let input = number_input(label, value, edit, default, step, max);
    row![
        text(label)
            .size(12)
            .color(epic::MUTED)
            .width(if label.chars().count() > 6 { 86 } else { 74 }),
        input,
        result(output)
    ]
    .spacing(3)
    .align_y(Center)
    .into()
}

pub(super) fn presets(
    values: &[u32],
    current: Option<u32>,
    edit: fn(String) -> Edit,
    suffix: &str,
) -> Element<'static, Message> {
    values
        .iter()
        .fold(row![].spacing(4), |r, &n| {
            r.push(
                button(container(text(format!("{n}{suffix}")).size(12)).center(Length::Fill))
                    .padding(0)
                    .width(Length::Fill)
                    .height(27)
                    .style(effects::tile(Some(n) == current, false))
                    .on_press(event(edit(n.to_string()))),
            )
        })
        .into()
}

pub(super) fn percent<'a>(
    label: &'static str,
    value: &'a str,
    edit: fn(String) -> Edit,
    default: u8,
    max: u32,
    values: &[u32],
    output: String,
) -> Element<'a, Message> {
    column![
        stepper(label, value, edit, default.into(), 5, max, output),
        presets(
            values,
            Some(value.parse().unwrap_or(default.into())),
            edit,
            "%"
        )
    ]
    .spacing(4)
    .into()
}

pub(super) fn condition(
    label: &'static str,
    active: bool,
    edit: Edit,
    output: String,
) -> Element<'static, Message> {
    let label = label.split(['·', '（']).next().unwrap().trim();
    let pair = if matches!(edit, Edit::TargetShield) {
        ["无", "有"]
    } else {
        ["否", "是"]
    };
    let label_width = if label.chars().count() <= 6 { 74. } else { 98. };
    responsive(move |size| {
        let width = 3. * digit_side(size.width, label_width, 6.) + 6.;
        let option = |i: usize| {
            let selected = active == (i == 1);
            choice_fixed(pair[i], selected, edit.clone(), width, 26.)
                .style(effects::tile(selected, false))
                .on_press_maybe((!selected).then(|| event(edit.clone())))
        };
        row![
            text(label).size(12).width(label_width).color(epic::MUTED),
            row![option(0), option(1)].spacing(3),
            result(if active {
                output.clone()
            } else {
                "未触发".into()
            })
        ]
        .spacing(4)
        .align_y(Center)
        .height(26)
        .into()
    })
    .height(26)
    .into()
}

pub(in super::super) fn stepper_wrap(
    label: &'static str,
    center: Element<'static, Message>,
    height: f32,
    minus: Option<Message>,
    plus: Option<Message>,
) -> Element<'static, Message> {
    let adjust = |symbol: &'static str, action: Option<Message>| {
        let control = button(container(text(symbol).size(16)).center(Length::Fill))
            .width(height - 2.)
            .height(height)
            .padding(0)
            .style(|theme, status| {
                let mut style = effects::tile(false, false)(theme, status);
                if status != button::Status::Disabled {
                    style.text_color = iced::Color::from_rgb8(0x7d, 0xe8, 0xd0);
                }
                style
            })
            .on_press_maybe(action.clone());
        repeat::wrap((label, symbol), control.into(), action)
    };
    row![adjust("−", minus), center, adjust("+", plus)]
        .spacing(4)
        .align_y(Center)
        .into()
}

#[allow(clippy::too_many_arguments)]
fn stepper_box(
    label: &'static str,
    placeholder: String,
    value: &str,
    width: f32,
    height: f32,
    invalid: bool,
    on_input: impl Fn(String) -> Message + 'static,
    on_submit: Option<Message>,
    minus: Option<Message>,
    plus: Option<Message>,
) -> Element<'static, Message> {
    let mut input = text_input(&placeholder, value)
        .size(12)
        .width(width)
        .align_x(Center)
        .padding([(height - 17.).max(2.) / 2., 2.])
        .style(move |theme, status| {
            let mut style = epic::input_style(theme, status);
            style.background = iced::Color::from_rgb8(0x10, 0x17, 0x19).into();
            style.border = iced::Border::default()
                .rounded(5)
                .width(1)
                .color(if invalid {
                    epic::RED
                } else if matches!(
                    status,
                    iced::widget::text_input::Status::Hovered
                        | iced::widget::text_input::Status::Focused { .. }
                ) {
                    iced::Color::from_rgb8(0x87, 0xde, 0xce)
                } else {
                    iced::Color::from_rgb8(0x40, 0x54, 0x5a)
                });
            style.value = iced::Color::WHITE;
            style.placeholder = iced::Color::WHITE;
            style
        })
        .on_input(on_input);
    if let Some(submit) = on_submit {
        input = input.on_submit(submit);
    }
    stepper_wrap(label, motion::input(input), height, minus, plus)
}

pub(super) fn number_input<'a>(
    label: &'static str,
    value: &'a str,
    edit: fn(String) -> Edit,
    default: u32,
    step: u32,
    max: u32,
) -> Element<'a, Message> {
    let current = value.parse::<u32>().unwrap_or(default).min(max);
    let step_msg = |next: u32| (current != next).then(|| event(edit(next.to_string())));
    stepper_box(
        label,
        default.to_string(),
        value,
        54.,
        27.,
        false,
        move |v| event(edit(v)),
        None,
        step_msg(current.saturating_sub(step)),
        step_msg((current + step).min(max)),
    )
}
