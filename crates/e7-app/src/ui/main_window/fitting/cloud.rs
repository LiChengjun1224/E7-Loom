use super::*;
use gear::baili::{SPEEDS, Summary};
use iced::widget::{column, svg};
use iced::{Color, Length::Fill};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Stage {
    #[default]
    Idle,
    Reading,
    Code,
    Login,
    Sync,
    Logout,
}

impl Fitting {
    pub(super) fn code_seconds(&self, now: Instant) -> u64 {
        self.cloud_code_until.map_or(0, |until| {
            until
                .saturating_duration_since(now)
                .as_nanos()
                .div_ceil(1_000_000_000) as u64
        })
    }

    pub(super) fn next_code_tick(&self, now: Instant) -> Option<Instant> {
        let seconds = self.code_seconds(now).checked_sub(1)?;
        Some(self.cloud_code_until? - Duration::from_secs(seconds))
    }
}

impl ShopBotApp {
    pub(in crate::ui::main_window) fn gear_cloud(&self) -> Element<'_, Message> {
        let state = &self.fitting;
        let mut header = row![text("百里账号").size(17).font(title_font())]
            .spacing(10)
            .align_y(Center);
        if let Some(email) = &state.cloud {
            header = header.push(
                container(
                    text(email.clone())
                        .size(12)
                        .color(epic::MUTED)
                        .wrapping(text::Wrapping::None),
                )
                .width(Fill)
                .clip(true),
            );
            if let Some((stamp, _)) = &state.cloud_summary {
                header = header.push(
                    text(format!("上次同步 · {}", stamp.age()))
                        .size(12)
                        .color(epic::MUTED),
                );
            }
            let idle = state.cloud_stage == Stage::Idle;
            let cloud_btn = |label: &'static str, event: Event, kind: ButtonKind| {
                button(text(label).size(13).align_x(Center))
                    .on_press_maybe(idle.then_some(action(event)))
                    .padding([6, 12])
                    .style(move |_, s| epic::button_style(kind, s))
            };
            header = header
                .push(cloud_btn(
                    if state.cloud_stage == Stage::Logout {
                        "退出中…"
                    } else {
                        "退出登录"
                    },
                    Event::CloudLogout,
                    ButtonKind::Danger,
                ))
                .push(cloud_btn(
                    match state.cloud_stage {
                        Stage::Sync => "同步中…",
                        Stage::Reading => "读取中…",
                        _ => "立即同步",
                    },
                    Event::CloudAskSync,
                    ButtonKind::Primary,
                ));
        } else {
            header = header.push(Space::new().width(Fill));
        }
        let mut panel = column![header.push(action_button_sized(
            if state.cloud.is_some() {
                "完成"
            } else {
                "关闭"
            },
            Message::Dismiss,
            ButtonKind::Secondary,
            13.,
            [6, 12],
        ))]
        .spacing(10);
        if !state.cloud_note.is_empty() {
            let note_color = if state.cloud_note.contains("失败")
                || state.cloud_note.contains("错误")
                || state.cloud_note.contains("无效")
                || state.cloud_note.contains("请先")
                || state.cloud_note.contains("无法")
                || state.cloud_note.contains("过期")
                || state.cloud_note.contains("未")
            {
                epic::RED
            } else if state.cloud_note.contains("已发送") || state.cloud_note.contains("完成")
            {
                epic::GREEN
            } else {
                epic::MUTED
            };
            panel = panel.push(motion::change(
                &state.cloud_note,
                0,
                text(&state.cloud_note).size(12).color(note_color),
            ));
        }
        let body: Element<'_, Message> = match &state.cloud {
            Some(_) => match &state.cloud_summary {
                Some((_, data)) if data.count > 0 => scrollable(
                    column![
                        row![radar(data.power), metrics(data)].spacing(10),
                        heatmap(data, state.cloud_quality),
                    ]
                    .spacing(10),
                )
                .direction(scrollable::Direction::Vertical(slim_scrollbar()))
                .style(epic::scrollable_style)
                .into(),
                _ => container(
                    text(match state.cloud_stage {
                        Stage::Reading => "正在读取上次同步的装备…",
                        Stage::Sync => "正在同步云端装备…",
                        _ => "暂无装备数据。在百里助手中同步一次，再点击「立即同步」。",
                    })
                    .size(13)
                    .color(epic::MUTED),
                )
                .center_x(Fill)
                .center_y(if state.cloud_confirm { 310 } else { 96 })
                .style(epic::well_style)
                .into(),
            },
            None => {
                let seconds = state.code_seconds(Instant::now());
                let has_email = !state.cloud_email.trim().is_empty();
                let can_login = has_email && !state.cloud_code.trim().is_empty();
                column![
                    separator(),
                    text("使用百里助手账号登录。请先在百里助手中开启账号云同步并同步一次。")
                        .size(12)
                        .color(epic::MUTED),
                    text("邮箱").size(12).color(epic::MUTED),
                    motion::input(
                        text_input("name@example.com", &state.cloud_email)
                            .on_input(|value| action(Event::CloudEmail(value)))
                            .on_submit(action(if can_login {
                                Event::CloudLogin
                            } else {
                                Event::CloudSendCode
                            }))
                            .style(epic::input_style)
                            .size(13)
                            .padding([6, 8])
                    ),
                    text("邮箱验证码").size(12).color(epic::MUTED),
                    row![
                        motion::input(
                            text_input("邮箱收到的验证码", &state.cloud_code)
                                .on_input(|value| action(Event::CloudCode(value)))
                                .on_submit(action(Event::CloudLogin))
                                .style(epic::input_style)
                                .size(13)
                                .padding([6, 8])
                        ),
                        button(
                            text(if state.cloud_stage == Stage::Code {
                                "发送中…".to_owned()
                            } else if seconds > 0 {
                                format!("{seconds} 秒后重发")
                            } else {
                                "获取验证码".to_owned()
                            })
                            .size(13)
                            .align_x(Center),
                        )
                        .on_press_maybe(
                            (state.cloud_stage == Stage::Idle && has_email && seconds == 0)
                                .then_some(action(Event::CloudSendCode)),
                        )
                        .padding([6, 12])
                        .style(|_, s| epic::button_style(ButtonKind::Info, s)),
                    ]
                    .spacing(8)
                    .align_y(Center),
                    button(
                        text(if state.cloud_stage == Stage::Login {
                            "登录中…"
                        } else {
                            "登录并同步"
                        })
                        .size(13)
                        .align_x(Center),
                    )
                    .on_press_maybe(
                        (state.cloud_stage == Stage::Idle && can_login)
                            .then_some(action(Event::CloudLogin)),
                    )
                    .padding([6, 12])
                    .style(|_, s| epic::button_style(ButtonKind::Primary, s)),
                ]
                .spacing(10)
                .into()
            }
        };
        let main: Element<'_, Message> = container(panel.push(motion::change(
            (state.cloud.is_some(), state.cloud_summary.is_some()),
            1,
            body,
        )))
        .padding(16)
        .width(Fill)
        .max_width(if state.cloud.is_some() { 920 } else { 500 })
        .style(epic::group_style)
        .into();
        let confirming = state.cloud_confirm && state.cloud_stage == Stage::Idle;
        let backdrop = motion::backdrop(confirming.then(|| action(Event::CloudCancelSync)));
        if confirming {
            let dialog = iced::widget::opaque(
                container(
                    column![
                        text("确认执行云同步").size(17).font(title_font()),
                        separator(),
                        text("将以云端最新快照为准更新本地数据：")
                            .size(13)
                            .color(epic::TEXT),
                        column![
                            text("• 主配装与装备归属按云端更新，不会修改百里云端数据。")
                                .size(12)
                                .color(epic::MUTED),
                            text("• 与云端不同的本地主配装自动转为备选；已有备选保留，缺失装备标记失效。")
                                .size(12)
                                .color(epic::MUTED),
                            text("• 持有英雄和装备以本次采集为准。")
                                .size(12)
                                .color(epic::MUTED),
                            text("• 未采集仓库时，旧仓库的英雄与装备会从当前库存移除。")
                                .size(12)
                                .color(epic::MUTED),
                        ]
                        .spacing(5),
                        row![
                            Space::new().width(Fill),
                            action_button(
                                "取消",
                                action(Event::CloudCancelSync),
                                ButtonKind::Secondary,
                            ),
                            action_button(
                                "确认同步",
                                action(Event::CloudSync),
                                ButtonKind::Primary,
                            ),
                        ]
                        .spacing(8)
                        .align_y(Center),
                    ]
                    .spacing(10),
                )
                .padding(18)
                .width(460)
                .style(epic::group_style),
            );
            stack![
                main,
                backdrop,
                container(motion::dialog((), dialog)).center(Fill)
            ]
            .into()
        } else {
            stack![main, backdrop].into()
        }
    }
}

// 轴标由 iced 绘制，避免 SVG 渲染器找不到界面使用的中文字体。
fn radar(power: [u32; 6]) -> Element<'static, Message> {
    use std::fmt::Write;
    let peak = *power.iter().max().unwrap();
    let step = (peak.max(1).div_ceil(5)).next_multiple_of(if peak > 250 { 50 } else { 5 });
    let mut art = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 168 168"><g fill="none" stroke="#394246">"##,
    );
    let mut vertices = String::new();
    for ring in 1..=5 {
        write!(art, r#"<circle cx="84" cy="84" r="{}"/>"#, ring * 16).unwrap();
    }
    for (i, points) in power.into_iter().enumerate() {
        let (sin, cos) = (i as f32 * -std::f32::consts::FRAC_PI_3).sin_cos();
        let r = 16. * points as f32 / step as f32;
        let (x, y) = (84. + r * cos, 84. + r * sin);
        write!(art, r#"<path d="M84 84l{} {}"/>"#, 80. * cos, 80. * sin).unwrap();
        write!(vertices, "{x},{y} ").unwrap();
    }
    write!(art, r##"</g><polygon points="{vertices}" stroke="#76e8ca" stroke-width="2" stroke-linejoin="miter" fill="#36b498" fill-opacity=".55"/></svg>"##).unwrap();
    let label = |i: usize| {
        column![
            text(["一速", "速度", "输出", "坦克", "双效", "半肉"][i])
                .size(12)
                .color(epic::MUTED),
            text(power[i].to_string()).size(16).font(title_font()),
        ]
        .align_x(Center)
        .width(58)
    };
    let pair = |a, b| row![label(a), label(b)].spacing(54);
    let labels = column![
        pair(2, 1),
        Space::new().height(Fill),
        row![label(3), Space::new().width(Fill), label(0)].align_y(Center),
        Space::new().height(Fill),
        pair(4, 5)
    ]
    .align_x(Center)
    .padding([6, 9]);
    let graph = svg(svg::Handle::from_memory(art.into_bytes()))
        .width(156)
        .height(156);
    container(stack![container(graph).center_x(312).center_y(226), labels])
        .style(epic::well_style)
        .into()
}

fn metrics(data: &Summary) -> Element<'static, Message> {
    let axes = data.power.iter().sum::<u32>();
    let headline = row![
        text((axes + data.future).to_string())
            .size(41)
            .font(title_font())
            .color(epic::GOLD),
        column![
            text("百里战力").size(14).font(title_font()),
            text("v5.0").size(12).color(epic::MUTED)
        ],
        Space::new().width(Fill),
        text(format!("六维合计  {axes}")).size(13),
        text("+").size(13).color(epic::SUBTLE),
        tooltip(
            container(text(format!("未来可期  {}", data.future)).size(12))
                .padding([4, 9])
                .style(|_| epic::pill_style(AMBER)),
            container(
                text("副属性装等 ≥75 的高潜力装备额外加分")
                    .size(12)
                    .wrapping(text::Wrapping::WordOrGlyph),
            )
            .max_width(240),
            tooltip::Position::Bottom,
        )
        .gap(6)
        .padding(7)
        .delay(epic::TIP_DETAIL)
        .snap_within_viewport(true)
        .style(epic::well_style),
    ]
    .spacing(12)
    .align_y(Center);
    let mut gear = row![].spacing(4);
    let mut speed = row![].spacing(4);
    for (i, name) in ["90/88 装", "75+ 装备", "70+ 装备", "重铸 75+", "重铸 70+"]
        .into_iter()
        .enumerate()
    {
        let [fast, all] = data.speed[i];
        gear = gear.push(
            column![
                text(name).size(12).color(epic::MUTED),
                text(data.high[i].to_string()).size(21).font(title_font()),
            ]
            .spacing(1)
            .width(Fill)
            .align_x(Center),
        );
        speed = speed.push(
            column![
                text(format!("{}+ 速", SPEEDS[i]))
                    .size(12)
                    .color(epic::MUTED),
                row![
                    text(fast.to_string())
                        .color(epic::GOLD)
                        .size(17)
                        .font(title_font()),
                    text("/").color(epic::SUBTLE).size(14),
                    text(all.to_string()).size(17).font(title_font())
                ]
                .spacing(4)
                .align_y(Center),
            ]
            .spacing(1)
            .width(Fill)
            .align_x(Center),
        );
    }
    let speed_key = row![
        text("速度副属性").size(12).font(title_font()),
        Space::new().width(Fill),
        text("速度套").size(11).color(epic::GOLD),
        text("/ 全部套装").size(11).color(epic::MUTED)
    ]
    .spacing(4);
    let stats = column![headline, separator(), gear, separator(), speed_key, speed].spacing(7);
    container(stats)
        .padding([8, 18])
        .width(Fill)
        .center_y(226)
        .style(epic::well_style)
        .into()
}

fn heatmap(data: &Summary, quality: bool) -> Element<'static, Message> {
    let ramp = [0x33645f, 0x337d73, 0x3e9a8b, 0x4abb9f, 0x76e8ca]
        .map(|rgb| Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8));
    let tint = |color: Color| {
        move |_: &Theme| container::Style {
            background: Some(color.into()),
            border: iced::border::rounded(4),
            ..Default::default()
        }
    };
    let mut header = row![
        text("装备热力图").size(15).font(title_font()),
        text(format!("{} 件 · 套装 × 部位", data.count))
            .size(12)
            .color(epic::MUTED),
        Space::new().width(Fill)
    ]
    .spacing(8)
    .align_y(Center);
    let levels = if quality {
        [50, 60, 70, 75]
    } else {
        [11, 21, 31, 51]
    };
    let mut key = row![].spacing(3).align_y(Center);
    for (i, color) in ramp.into_iter().enumerate() {
        let label = match i {
            0 if !quality => format!("≤{}", levels[0] - 1),
            0 => format!("<{}", levels[0]),
            4 => format!("{}+", levels[3]),
            _ => format!("{}–{}", levels[i - 1], levels[i] - 1),
        };
        key = key.push(
            row![
                container(Space::new().width(11).height(11)).style(tint(color)),
                text(label).size(11).color(epic::MUTED).width(37)
            ]
            .spacing(4)
            .align_y(Center),
        );
    }
    header = header.push(key);
    for (mode, label) in [(false, "件数"), (true, "平均装等")] {
        header = header.push(
            button(text(label).size(12))
                .padding([4, 12])
                .style(move |_, status| epic::segment_style(mode == quality, status))
                .on_press(action(Event::CloudQuality(mode))),
        );
    }
    let mut sets: Vec<_> = data
        .heat
        .iter()
        .enumerate()
        .map(|(i, cells)| (i, cells.iter().map(|cell| cell.count).sum::<u32>()))
        .filter(|&(_, n)| n > 0)
        .collect();
    sets.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    let mut grid = row![].spacing(22);
    for block in sets.chunks(sets.len().div_ceil(2)) {
        let mut titles = row![text("套装").size(11).color(epic::MUTED).width(84)].spacing(3);
        for slot in SLOTS {
            titles = titles.push(
                text(slot)
                    .size(11)
                    .color(epic::MUTED)
                    .width(Fill)
                    .align_x(Center),
            );
        }
        let mut table = column![titles].width(Fill).spacing(3);
        for &(i, n) in block {
            let name = SETS[i].1;
            let mut line = row![
                row![
                    icon(20 + i, 16),
                    text(name).size(12),
                    text(n.to_string())
                        .size(11)
                        .color(epic::SUBTLE)
                        .align_x(iced::Alignment::End)
                        .width(Fill)
                ]
                .spacing(4)
                .align_y(Center)
                .width(84)
            ]
            .spacing(3)
            .align_y(Center);
            for (slot, cell) in SLOTS.iter().zip(data.heat[i]) {
                if cell.count == 0 {
                    line = line.push(
                        container(Space::new())
                            .width(Fill)
                            .height(19)
                            .style(tint(epic::SURFACE_HI)),
                    );
                    continue;
                }
                let avg = cell.sum as f64 / cell.count as f64;
                let value = if quality { avg } else { f64::from(cell.count) };
                let level = levels.partition_point(|&min| value >= f64::from(min));
                let label = if quality {
                    format!("{avg:.1}")
                } else {
                    cell.count.to_string()
                };
                let tile = container(text(label).size(12).color(if level < 2 {
                    Color::WHITE
                } else {
                    epic::BG
                }))
                .center_x(Fill)
                .center_y(19)
                .style(tint(ramp[level]));
                line = line.push(toolbar_hint(
                    tile,
                    &format!("{name} · {slot}  {} 件", cell.count),
                    &format!("平均装等 {avg:.1}  ·  最高装等 {}", cell.best),
                ));
            }
            table = table.push(line);
        }
        grid = grid.push(table);
    }
    container(column![header, motion::slide(usize::from(quality), grid)].spacing(8))
        .padding([10, 16])
        .width(Fill)
        .style(epic::well_style)
        .into()
}
