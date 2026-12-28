use super::*;
use iced::widget::column;

macro_rules! art {
    ($name:literal) => {{
        static HANDLE: OnceLock<image::Handle> = OnceLock::new();
        HANDLE.get_or_init(|| embedded_image(
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/ui/gear/", $name, ".png")),
            $name, 40,
        ))
    }};
    ($($name:literal),+ $(,)?) => {{
        static ICONS: &[fn() -> &'static image::Handle] = &[$(|| art!($name)),+];
        ICONS
    }};
}

/// 主属性占第 0 行，改造位从第 1 条副属性开始。
pub(super) fn conversion_icon(mods: u8, row: usize) -> Option<iced::widget::Image> {
    ((1..=4).contains(&row) && mods & (1 << (row - 1)) != 0)
        .then(|| image(art!("icon_menu_rotate").clone()).width(11).height(11))
}

fn icon_handle_styled(
    bytes: &[u8],
    crop: Option<(u32, u32, u32, u32)>,
    target: u32,
    color: Option<iced::Color>,
) -> image::Handle {
    let img = ::image::load_from_memory(bytes)
        .expect("图标素材")
        .into_rgba8();
    let base = match crop {
        Some((x, y, w, h)) => ::image::imageops::crop_imm(&img, x, y, w, h).to_image(),
        None => img,
    };
    let (width, height) = base.dimensions();
    let long = width.max(height);
    let mut mask = if long > target {
        let scale = target as f32 / long as f32;
        ::image::imageops::resize(
            &base,
            ((width as f32 * scale).round() as u32).max(1),
            ((height as f32 * scale).round() as u32).max(1),
            ::image::imageops::FilterType::Lanczos3,
        )
    } else {
        base
    };
    if let Some(color) = color {
        let tint = [
            (color.r * 255.).round() as u8,
            (color.g * 255.).round() as u8,
            (color.b * 255.).round() as u8,
        ];
        for pixel in mask.pixels_mut() {
            for (channel, value) in pixel.0.iter_mut().zip(tint) {
                *channel = (u16::from(*channel) * u16::from(value) / 255) as u8;
            }
        }
    }
    image::Handle::from_rgba(mask.width(), mask.height(), mask.into_raw())
}

pub(super) fn tinted_icon_handle(bytes: &[u8], target: u32) -> image::Handle {
    icon_handle_styled(bytes, None, target, Some(epic::GOLD))
}

pub(super) fn tinted_conversion_icon() -> iced::widget::Image {
    static HANDLE: OnceLock<image::Handle> = OnceLock::new();
    let handle = HANDLE.get_or_init(|| {
        tinted_icon_handle(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/ui/gear/icon_menu_rotate.png"
            )),
            24,
        )
    });
    image(handle.clone()).width(11).height(11)
}

pub(super) fn tinted_classchange_icon(size: u32) -> iced::widget::Image {
    static HANDLE: OnceLock<image::Handle> = OnceLock::new();
    let handle = HANDLE.get_or_init(|| {
        tinted_icon_handle(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/ui/gear/icon_menu_classchange.png"
            )),
            36,
        )
    });
    image(handle.clone()).width(size).height(size)
}

/// 批量卡片锁定/未锁定图标：裁去原生 50×50 素材多余留白，在保持 28×28 按钮边框不变下放大锁本体；
/// 关锁着蓝色（`epic::BLUE`），开锁柔和半透明。
pub(super) fn batch_lock_icon(locked: bool, size: u32) -> iced::widget::Image {
    if locked {
        static LOCKED: OnceLock<image::Handle> = OnceLock::new();
        let handle = LOCKED.get_or_init(|| {
            icon_handle_styled(
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../assets/ui/gear/icon_filter_lock.png"
                )),
                Some((12, 12, 26, 26)),
                26,
                Some(epic::BLUE),
            )
        });
        image(handle.clone()).width(size).height(size)
    } else {
        static UNLOCKED: OnceLock<image::Handle> = OnceLock::new();
        let handle = UNLOCKED.get_or_init(|| {
            icon_handle_styled(
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../assets/ui/gear/icon_filter_unlock.png"
                )),
                Some((12, 12, 26, 26)),
                26,
                None,
            )
        });
        image(handle.clone())
            .width(size)
            .height(size)
            .opacity(0.60_f32)
    }
}

pub(super) fn cached_svg_handle(bytes: &'static [u8]) -> iced::widget::svg::Handle {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static HANDLES: RefCell<HashMap<(usize, usize), iced::widget::svg::Handle>> =
            RefCell::new(HashMap::new());
    }
    let key = (bytes.as_ptr() as usize, bytes.len());
    HANDLES.with_borrow_mut(|cache| {
        cache
            .entry(key)
            .or_insert_with(|| iced::widget::svg::Handle::from_memory(bytes))
            .clone()
    })
}

pub(super) fn inline_svg(
    bytes: &'static [u8],
    size: u32,
    color: iced::Color,
) -> iced::widget::Svg<'static> {
    iced::widget::svg(cached_svg_handle(bytes))
        .width(size)
        .height(size)
        .style(move |_, _| iced::widget::svg::Style { color: Some(color) })
}

pub(super) fn specialty_badge(hero: &Hero, size: u32) -> Option<Element<'static, Message>> {
    let sc = gear::specialty::info(&hero.id)?;
    let mut body = column![
        row![
            text("转职树").size(12).font(title_font()).color(epic::GOLD),
            text(format!("由 {} 转职", sc.from_name))
                .size(11)
                .color(epic::MUTED),
        ]
        .spacing(8)
        .align_y(Center),
        row![
            text("属性").size(11).color(epic::MUTED),
            text(sc.stats.join(" · "))
                .size(12)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(6)
        .align_y(Center),
    ]
    .spacing(5)
    .max_width(330);
    let mut changes = column![].spacing(3);
    for line in sc.changes {
        changes = changes.push(
            text(format!("· {line}"))
                .size(11)
                .color(epic::MUTED)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    }
    body = body.push(separator()).push(changes);
    Some(
        tooltip(
            container(tinted_classchange_icon(size + 1))
                .padding(iced::Padding::default().left(5).right(1)),
            body,
            tooltip::Position::Bottom,
        )
        .gap(6)
        .padding(10)
        .delay(epic::TIP_ICON)
        .snap_within_viewport(true)
        .style(epic::well_style)
        .into(),
    )
}

#[test]
pub(super) fn conversion_icon_follows_substat_bits() {
    for row in 0..=4 {
        assert_eq!(conversion_icon(0b0101, row).is_some(), matches!(row, 1 | 3));
    }
}

pub(super) fn alternate_picture(id: &str, slot: u8) -> Option<&'static image::Handle> {
    Some(match (id, slot) {
        ("c1067", 1) => art!("sk_c1067_4"),
        ("c1067", 2) => art!("sk_c1067_5"),
        ("c2181", 1) => art!("sk_c2181_1t"),
        // 诺托斯 S2 的资源命名与其他变身技能相反：2t 为常态，2 为斗神。
        ("c2181", 2) => art!("sk_c2181_2"),
        ("c2185", 1) => art!("sk_c2185_1t"),
        ("c2185", 2) => art!("sk_c2185_2t"),
        ("c2188", 1) => art!("sk_c2188_1t"),
        ("c2188", 2) => art!("sk_c2188_2t"), // 光明激流
        _ => return None,
    })
}

pub(super) fn form_effect_icon(form: &str) -> Option<iced::widget::Image> {
    match form {
        "毒雾" => Some(
            image(art!("stic_poisonmist_aura").clone())
                .width(18)
                .height(18),
        ),
        "超越者" => Some(
            image(art!("stic_transcendent_aura").clone())
                .width(18)
                .height(18),
        ),
        "斗神" => artwork("effect/stic_battlegod_aura", 18),
        "歌姬" => artwork("effect/stic_showtime_aura", 18),
        _ => None,
    }
}

pub(super) fn soul_icon() -> iced::widget::Image {
    image(art!("soul_star").clone()).width(15).height(20)
}

pub(super) fn stat_icon(index: usize, size: u32) -> iced::widget::Image {
    if index == 8 {
        image(art!("cm_icon_stat_coop").clone())
            .width(size)
            .height(size)
    } else {
        icon(6 + index, size)
    }
}

pub(super) fn icon(index: usize, size: u32) -> iced::widget::Image {
    let icons = art!(
        "cm_icon_role_knight",
        "cm_icon_role_warrior",
        "cm_icon_role_assassin",
        "cm_icon_role_ranger",
        "cm_icon_role_mage",
        "cm_icon_role_manauser",
        "cm_icon_stat_att",
        "cm_icon_stat_max_hp",
        "cm_icon_stat_def",
        "cm_icon_stat_speed",
        "cm_icon_stat_cri",
        "cm_icon_stat_cri_dmg",
        "cm_icon_stat_acc",
        "cm_icon_stat_res",
        "eq_weapon_constelf001",
        "eq_helm_constelf001",
        "eq_armor_constelf001",
        "eq_neck_constelf001",
        "eq_ring_constelf001",
        "eq_boot_constelf001",
        "icon_set_max_hp",
        "icon_set_def",
        "icon_set_att",
        "icon_set_speed",
        "icon_set_cri",
        "icon_set_acc",
        "icon_set_cri_dmg",
        "icon_set_vampire",
        "icon_set_counter",
        "icon_set_res",
        "icon_set_coop",
        "icon_set_rage",
        "icon_set_immune",
        "icon_set_penetrate",
        "icon_set_revenge",
        "icon_set_scar",
        "icon_set_shield",
        "icon_set_torrent",
        "icon_set_revenant",
        "icon_set_riposte",
        "icon_set_opener",
        "icon_set_chase",
        "icon_set_weak",
        "icon_set_might"
    );
    image(icons[index]().clone()).width(size).height(size)
}

/// 未配置装备槽位的白色扁平图标（本地素材库 `cm_icon_par*`，按 [`SLOTS`] 顺序）；
/// 已配置的单件（预览方案或本身现况）一律用该件专属图标，不用此占位。
pub(super) fn slot_icon(slot: usize, size: u32) -> iced::widget::Image {
    let icons = art!(
        "cm_icon_parweapon",
        "cm_icon_parhelm",
        "cm_icon_pararmor",
        "cm_icon_parneck",
        "cm_icon_parring",
        "cm_icon_parboots"
    );
    image(icons[slot]().clone()).width(size).height(size)
}

pub(super) fn local_facet_icon(name: &str, size: u32) -> Option<iced::widget::Image> {
    macro_rules! facet_icons {
        ($($key:literal),+ $(,)?) => {
            match name {
                $($key => art!($key),)+
                _ => return None,
            }
        };
    }
    let handle = facet_icons!(
        "element_fire_icon",
        "element_water_icon",
        "element_earth_icon",
        "element_light_icon",
        "element_dark_icon",
        "element_aether_icon",
        "cm_icon_zodiac_ram",
        "cm_icon_zodiac_bull",
        "cm_icon_zodiac_twins",
        "cm_icon_zodiac_crab",
        "cm_icon_zodiac_lion",
        "cm_icon_zodiac_maiden",
        "cm_icon_zodiac_scales",
        "cm_icon_zodiac_scorpion",
        "cm_icon_zodiac_archer",
        "cm_icon_zodiac_goat",
        "cm_icon_zodiac_waterbearer",
        "cm_icon_zodiac_fish",
        "icon_filter_equip",
        "icon_filter_equip_not",
        "icon_filter_lock",
        "icon_filter_unlock",
        "cm_icon_pararti"
    );
    Some(image(handle.clone()).width(size).height(size))
}

/// 导入工具栏统一悬停提示：标题 + 说明、限宽换行，短延时避免扫过相邻按钮时闪烁。
pub(super) fn toolbar_hint<'a>(
    content: impl Into<Element<'a, Message>>,
    title: &str,
    body: &str,
) -> Element<'a, Message> {
    hint_content(content, hint_body(title, body))
}

pub(super) fn hint_body(title: &str, body: &str) -> Element<'static, Message> {
    column![
        container(
            text(title.to_owned())
                .size(12)
                .font(title_font())
                .wrapping(text::Wrapping::WordOrGlyph),
        )
        .max_width(280),
        container(
            text(body.to_owned())
                .size(12)
                .color(epic::MUTED)
                .wrapping(text::Wrapping::WordOrGlyph),
        )
        .max_width(280),
    ]
    .spacing(4)
    .into()
}

pub(super) const HINT_DELAY: Duration = epic::TIP_HELP;

pub(super) fn hint_content<'a>(
    content: impl Into<Element<'a, Message>>,
    body: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    delayed_hint(content, body, HINT_DELAY)
}

pub(super) fn delayed_hint<'a>(
    content: impl Into<Element<'a, Message>>,
    body: impl Into<Element<'a, Message>>,
    delay: Duration,
) -> Element<'a, Message> {
    delayed_hint_with(content, body, delay, false)
}

pub(super) fn delayed_hint_with<'a>(
    content: impl Into<Element<'a, Message>>,
    body: impl Into<Element<'a, Message>>,
    delay: Duration,
    keep_on_press: bool,
) -> Element<'a, Message> {
    tooltip(content, body, tooltip::Position::Bottom)
        .gap(8)
        .padding(9)
        .delay(delay)
        .snap_within_viewport(true)
        .keep_on_press(keep_on_press)
        .style(epic::well_style)
        .into()
}

pub(super) fn role(hero: &Hero) -> (usize, &'static str) {
    let index = ROLES
        .iter()
        .position(|role| *role == hero.role)
        .unwrap_or_default();
    (
        index,
        ["骑士", "战士", "盗贼", "射手", "魔导士", "精灵师"][index],
    )
}

pub(super) fn action(event: Event) -> Message {
    Message::Gear(event)
}

include!(concat!(env!("OUT_DIR"), "/art_packs.rs"));

pub(super) fn artwork_handle(key: &str) -> Option<&'static image::Handle> {
    use std::io::Cursor;
    struct Images {
        archive: zip::ZipArchive<Cursor<&'static [u8]>>,
        handles: Box<[OnceLock<image::Handle>]>,
    }
    static GEAR: OnceLock<Images> = OnceLock::new();
    static SKILLS: OnceLock<Images> = OnceLock::new();
    static EFFECTS: OnceLock<Images> = OnceLock::new();
    let (images, bytes): (_, &'static [u8]) = match key.split_once('/')?.0 {
        "skill" => (&SKILLS, SKILL_ART),
        "effect" => (&EFFECTS, EFFECT_ART),
        _ => (&GEAR, GEAR_ART),
    };
    if bytes.is_empty() {
        return None;
    }
    let images = images.get_or_init(|| {
        let archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("内置图片包");
        let handles = (0..archive.len()).map(|_| OnceLock::new()).collect();
        Images { archive, handles }
    });
    let index = images.archive.index_for_name(key)?;
    Some(images.handles[index].get_or_init(|| {
        let mut archive = images.archive.clone();
        let file = archive.by_index_raw(index).expect("内置图标");
        let start = file.data_start() as usize;
        let end = start + file.size() as usize;
        image::Handle::from_bytes(&bytes[start..end])
    }))
}

pub(super) fn artwork(key: &str, size: u32) -> Option<iced::widget::Image> {
    Some(image(artwork_handle(key)?.clone()).width(size).height(size))
}

pub(super) fn artwork_sized(key: &str, width: u32, height: u32) -> Option<iced::widget::Image> {
    Some(
        image(artwork_handle(key)?.clone())
            .width(width)
            .height(height),
    )
}

pub(super) fn exclusive_background(width: u32, height: u32) -> iced::widget::Image {
    image(art!("_itembg_private").clone())
        .width(width)
        .height(height)
}

pub(super) fn exclusive_frame(width: u32, height: u32) -> iced::widget::Image {
    image(art!("cm_item_slot_private").clone())
        .width(width)
        .height(height)
}

pub(super) fn exclusive_placeholder_frame(width: u32, height: u32) -> iced::widget::Image {
    image(art!("cm_item_slot_private_none").clone())
        .width(width)
        .height(height)
}

pub(super) fn equipment_artwork(key: &str, size: u32) -> Option<iced::widget::Image> {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    thread_local! {
        static ICONS: RefCell<VecDeque<(String, image::Handle)>> = const { RefCell::new(VecDeque::new()) };
    }
    ICONS.with_borrow_mut(|icons| {
        if let Some((_, handle)) = icons.iter().find(|(name, _)| name == key) {
            return Some(image(handle.clone()).width(size).height(size));
        }
        let image::Handle::Bytes(_, bytes) = artwork_handle(key)? else {
            return artwork(key, size);
        };
        let handle = embedded_image(bytes, key, 64);
        if icons.len() == 32 {
            icons.pop_front();
        }
        icons.push_back((key.to_owned(), handle.clone()));
        Some(image(handle).width(size).height(size))
    })
}

pub(super) fn element_info(element: &str) -> (&'static str, &'static str) {
    match element {
        "fire" => ("fire", "火焰"),
        "water" | "ice" => ("water", "寒气"),
        "earth" | "wind" => ("earth", "自然"),
        "light" => ("light", "光明"),
        "dark" => ("dark", "黑暗"),
        _ => ("aether", "以太"),
    }
}

pub(super) fn hero_traits(
    hero: &Hero,
    size: u32,
    spacing: u32,
) -> iced::widget::Row<'static, Message> {
    hero_traits_sized(hero, size, spacing, 12)
}

pub(super) fn hero_traits_sized(
    hero: &Hero,
    size: u32,
    spacing: u32,
    text_size: u32,
) -> iced::widget::Row<'static, Message> {
    let (index, job) = role(hero);
    let (element, label) = element_info(&hero.element);
    row![]
        .spacing(spacing)
        .align_y(Center)
        .extend(local_facet_icon(&format!("element_{element}_icon"), size).map(Into::into))
        .push(text(label).size(text_size).color(epic::MUTED))
        .push(icon(index, size))
        .push(text(job).size(text_size).color(epic::MUTED))
        .extend(artwork(&format!("zodiac/{}", hero.zodiac), size).map(Into::into))
        .push(text(hero.sign()).size(text_size).color(epic::MUTED))
        .extend(specialty_badge(hero, size))
}

pub(super) fn recommendation_hint(hero: &Hero) -> String {
    let sets = hero
        .gear_sets
        .iter()
        .filter_map(|key| SETS.iter().find(|set| set.0 == key).map(|set| set.1))
        .collect::<Vec<_>>()
        .join("、");
    let mut lines = vec![format!("推荐定位：{}", hero.recommended().name())];
    if !sets.is_empty() {
        lines.push(format!("常用套装：{sets}"));
    }
    let goal = gear::Goal::default();
    let useful = goal.effective_attributes(hero);
    let core = goal.core_attributes(hero);
    let show_dual = hero.gear_sets.iter().any(|key| key == "UnitySet") || hero.id == "c3032";
    for (label, primary) in [("核心属性", true), ("次要属性", false)] {
        let names = gear::LABELS
            .iter()
            .enumerate()
            .filter_map(|(i, name)| {
                (useful[i] && core[i] == primary && (primary || i != 8 || show_dual))
                    .then_some(*name)
            })
            .collect::<Vec<_>>();
        if !names.is_empty() {
            lines.push(format!("{label}：{}", names.join("、")));
        }
    }
    if let Some(note) = hero.scoring_note() {
        lines.push(format!("机制提示：{note}"));
    }
    lines.join("\n")
}

pub(super) use epic::{slim_scroll, slim_scrollbar};

/// 主属性选项的图标：百分比与固定值共用同一属性图标。
pub(super) const MAIN_ICONS: [usize; MAIN_NAMES.len()] = [0, 1, 2, 3, 4, 5, 6, 7, 0, 1, 2];

pub(super) fn main_stat_icon(index: usize, size: u32) -> iced::widget::Image {
    stat_icon(MAIN_ICONS[index], size)
}

/// 图文下拉的触发器：图标 + 文字 + 下拉箭头。
pub(super) fn popup_trigger(
    icon: Option<Element<'static, Message>>,
    label: String,
    size: u32,
    width: impl Into<Length>,
    shared_override: bool,
) -> Element<'static, Message> {
    button(
        row![]
            .extend(icon)
            .push(
                text(label)
                    .size(size)
                    .wrapping(iced::widget::text::Wrapping::None),
            )
            .push(Space::new().width(Length::Fill))
            .push(glyph('\u{e071}', 12.0).color(epic::MUTED))
            .spacing(5)
            .align_y(Center)
            .width(Length::Fill),
    )
    .padding(4)
    .width(width)
    .style(move |_, status| {
        let mut style = epic::button_style(ButtonKind::Secondary, status);
        if shared_override {
            style.border.color = epic::BLUE.scale_alpha(0.75);
        }
        style
    })
    .into()
}

/// 浮层菜单底板：内容超过浮层高度时在内部滚动。
pub(super) fn popup_panel<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding(4)
        .style(|_| epic::overlay_style())
        .into()
}

/// 菜单选项：选中项用强调色实底，其余悬停才显形。
pub(super) fn popup_item_style(
    selected: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style + Copy {
    move |_, status| {
        if !selected {
            return epic::button_style(ButtonKind::Ghost, status);
        }
        button::Style {
            background: Some(iced::Background::Color(match status {
                button::Status::Pressed => iced::Color::from_rgb8(0x4A, 0xC1, 0xA3),
                button::Status::Hovered => iced::Color::from_rgb8(0x98, 0xF5, 0xDB),
                _ => epic::GOLD,
            })),
            text_color: iced::Color::from_rgb8(0x1B, 0x15, 0x08),
            border: iced::Border {
                color: iced::Color::TRANSPARENT,
                width: 0.0,
                radius: epic::RADIUS_CARD.into(),
            },
            ..epic::button_style(ButtonKind::Ghost, status)
        }
    }
}

/// 下拉菜单内行样式：去掉内嵌圆角边框，仅用轻底色区分选中与悬停。
pub(super) fn popup_row_style(
    selected: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style + Copy {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if selected {
                Some(iced::Background::Color(epic::GOLD.scale_alpha(0.16)))
            } else if hovered {
                Some(iced::Background::Color(epic::SURFACE_HI))
            } else {
                None
            },
            text_color: if selected {
                epic::GOLD
            } else if hovered {
                epic::TEXT
            } else {
                epic::MUTED
            },
            border: iced::Border::default().rounded(6),
            ..Default::default()
        }
    }
}
