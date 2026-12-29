//! 商店页面级颜色规则（从 Android 版 `recognition/catalog.lua` 移植）。
//!
//! 这里只做**正向证据**：规则命中返回 `Some(true)`，没命中返回 `None`。
//! 桌面版和移动版的 UI 布局并不完全一致，负向判断交给状态机的通用启发式，
//! 避免一条移动端坐标规则在桌面上不命中就把整页判成「不在商店」。
//!
//! 坐标系：Android 版设计分辨率 1280x720。**颜色规则与点击共用**
//! [`FrameGeometry`]（`e7-core::layout`），它由截图推断出的内容区构造，
//! 因此黑边/非 16:9 窗口下两边不会错开。颜色规则里的
//! `F(x1,y1,x2,y2,base,offsets,similarity)` 与 `C(x,y,pattern,sim)`
//! 按同样顺序移植。
//!
//! 除了页面信号，这里还移植了商品行的两条规则（`shop.holy` / `shop.mystery`）。
//! 它们构成**颜色快路径**：先花 1ms 扫行颜色，命中就直接给候选，
//! 不再跑整块 ROI 的模板搜索（那是每 tick 上百毫秒的大头）。

use e7_core::item::ItemKind;
use e7_core::layout::{AspectMode, ContentRect, FrameGeometry, LayoutAnchor, green_strip_span};
use e7_core::ports::PageSignals;
use image::RgbImage;

/// 解析一帧的统一几何（`Auto` 会先从像素推断内容区）。
pub fn geometry_for(image: &RgbImage) -> Option<FrameGeometry> {
    let normal = FrameGeometry::for_frame(image, AspectMode::Auto)?;
    let content = normal.content;
    let ratio = content.width as f32 / content.height as f32;
    // 原生加宽和横向拉伸不可混用。只在原坐标缺失、拉伸坐标同时命中价格带和四行文字时切换。
    if !(1.65..=1.85).contains(&ratio)
        && !(gold_bands(image, &normal) && shop_rows_ready(image, &normal))
    {
        let stretched = FrameGeometry::stretched(content)?;
        if gold_bands(image, &stretched) && shop_rows_ready(image, &stretched) {
            return Some(stretched);
        }
    }
    Some(normal)
}

/// 颜色容差。Lua 版用 `255*(100-percent)/100` 取整，再拼成 RRGGBB。
fn tolerance(similarity: f32) -> u8 {
    (((1.0 - similarity.clamp(0.0, 1.0)) * 255.0).floor() as i32).clamp(0, 255) as u8
}

type Probe = (f32, f32, [u8; 3]);

const fn rgb(hex: u32) -> [u8; 3] {
    assert!(hex <= 0xffffff);
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b]
}

fn pixel_close(image: &RgbImage, x: i32, y: i32, color: [u8; 3], tolerance: u8) -> bool {
    if x < 0 || y < 0 || x as u32 >= image.width() || y as u32 >= image.height() {
        return false;
    }
    let pixel = image.get_pixel(x as u32, y as u32);
    pixel[0].abs_diff(color[0]) <= tolerance
        && pixel[1].abs_diff(color[1]) <= tolerance
        && pixel[2].abs_diff(color[2]) <= tolerance
}

/// 对应 `findMultiColor`：在矩形内找一个基准色像素，并校验所有相对偏移色。
///
/// `findArgs` 会先用偏移点的 min/max 调整搜索矩形，移植时保留这一步——
/// 否则靠近矩形边缘的目标会因为偏移点落到矩形外而漏检。
/// 返回命中点（截图坐标），未命中返回 `None`。
fn find(
    image: &RgbImage,
    geometry: &FrameGeometry,
    [x1, y1, x2, y2]: [f32; 4],
    base: [u8; 3],
    offsets: &[Probe],
    similarity: f32,
    anchor: LayoutAnchor,
) -> Option<(i32, i32)> {
    let tolerance = tolerance(similarity);

    let (mut min_x, mut min_y, mut max_x, mut max_y) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for (x, y, _) in offsets {
        min_x = min_x.min(*x);
        min_y = min_y.min(*y);
        max_x = max_x.max(*x);
        max_y = max_y.max(*y);
    }
    let (px1, py1) = geometry.point(x1 - min_x, y1 - min_y, anchor);
    let (px2, py2) = geometry.point(x2 - max_x, y2 - max_y, anchor);
    let (left, right) = (px1.min(px2), px1.max(px2));
    let (top, bottom) = (py1.min(py2), py1.max(py2));
    if left < 0 || top < 0 || right < left || bottom < top {
        return None;
    }
    let right = right.min(image.width().saturating_sub(1) as i32);
    let bottom = bottom.min(image.height().saturating_sub(1) as i32);

    if left > right || top > bottom || image.width() == 0 || image.height() == 0 {
        return None;
    }
    let stride = image.width() as usize * 3;
    for y in top..=bottom {
        let start = y as usize * stride + left as usize * 3;
        let row = &image.as_raw()[start..start + (right - left + 1) as usize * 3];
        for (i, &[r, g, b]) in row.as_chunks::<3>().0.iter().enumerate() {
            if r.abs_diff(base[0]) > tolerance
                || g.abs_diff(base[1]) > tolerance
                || b.abs_diff(base[2]) > tolerance
            {
                continue;
            }
            let x = left + i as i32;
            let all = offsets.iter().all(|(dx, dy, color)| {
                let (rx, ry) = geometry.relative(*dx, *dy);
                pixel_close(image, x + rx, y + ry, *color, tolerance)
            });
            if all {
                return Some((x, y));
            }
        }
    }
    None
}

fn compare(
    image: &RgbImage,
    geometry: &FrameGeometry,
    pattern: &[Probe],
    similarity: f32,
    anchor: LayoutAnchor,
) -> bool {
    let tolerance = tolerance(similarity);
    pattern.iter().all(|&(x, y, color)| {
        let (x, y) = geometry.point(x, y, anchor);
        pixel_close(image, x, y, color, tolerance)
    })
}

// ---------------------------------------------------------------------------
// 具体规则（顺序与 catalog.lua 一致）
// ---------------------------------------------------------------------------

fn navigation_back(image: &RgbImage, geometry: &FrameGeometry) -> bool {
    compare(
        image,
        geometry,
        &[
            (29.0, 32.0, rgb(0xffffff)),
            (45.0, 20.0, rgb(0xffffff)),
            (45.0, 44.0, rgb(0xffffff)),
        ],
        0.99,
        LayoutAnchor::Left,
    ) && find(
        image,
        geometry,
        [45.0, 28.0, 60.0, 36.0],
        rgb(0xffffff),
        &[],
        0.99,
        LayoutAnchor::Left,
    )
    .is_none()
        && find(
            image,
            geometry,
            [80.0, 21.0, 115.0, 44.0],
            rgb(0xffffff),
            &[],
            1.0,
            LayoutAnchor::Left,
        )
        .is_some()
}

fn shop_screen(image: &RgbImage, geometry: &FrameGeometry) -> bool {
    navigation_back(image, geometry)
        && find(
            image,
            geometry,
            [140.0, 479.0, 283.0, 502.0],
            rgb(0xffffff),
            &[],
            1.0,
            LayoutAnchor::Center,
        )
        .is_some()
        && compare(
            image,
            geometry,
            &[(198.0, 552.0, rgb(0x926d3e)), (226.0, 552.0, rgb(0x926d3e))],
            0.95,
            LayoutAnchor::Center,
        )
}

fn shop_obtained(image: &RgbImage, geometry: &FrameGeometry) -> bool {
    find(
        image,
        geometry,
        [650.0, 104.0, 690.0, 124.0],
        rgb(0xffffff),
        &[],
        0.9,
        LayoutAnchor::Center,
    )
    .is_some()
}

pub(crate) fn shop_row_anchor(image: &RgbImage, geometry: &FrameGeometry) -> bool {
    find(
        image,
        geometry,
        [1095.0, 85.0, 1110.0, 180.0],
        rgb(0xffdc4e),
        &[],
        0.95,
        LayoutAnchor::Center,
    )
    .is_some()
        || find(
            image,
            geometry,
            [1095.0, 85.0, 1110.0, 180.0],
            rgb(0x81742a),
            &[],
            0.9,
            LayoutAnchor::Center,
        )
        .is_some()
}

// 售罄时整行变暗，名称、价格金币和 0/1 计数仍在原位。不可仅凭缺少绿色按钮推断。
fn sold_row(image: &RgbImage, geometry: &FrameGeometry, y: f32) -> bool {
    let has = |left, top, right, bottom, color| {
        find(
            image,
            geometry,
            [left, y + top, right, y + bottom],
            rgb(color),
            &[],
            0.94,
            LayoutAnchor::Center,
        )
        .is_some()
    };
    has(690., 0., 800., 25., 0x777777)
        && has(1050., -35., 1110., -2., 0x503312)
        && has(1080., 24., 1150., 58., 0x78672f)
        && !has(1080., 24., 1150., 58., 0xffdc4e)
}

fn ready_offset(image: &RgbImage, geometry: &FrameGeometry) -> Option<f32> {
    // 下半屏的四行整体错开半行，不能拼接两套坐标判断动画中间帧。
    // 每行要么是未售罄的亮白商品名，要么具备完整的四重售罄特征（支持四行全售罄）。
    [0.0, 73.0].into_iter().find(|&offset| {
        [125.0, 270.0, 415.0, 560.0].into_iter().all(|base_y| {
            let y = base_y + offset;
            find(
                image,
                geometry,
                [690., y, 800., y + 25.],
                rgb(0xffffff),
                &[],
                0.95,
                LayoutAnchor::Center,
            )
            .is_some()
                || sold_row(image, geometry, y)
        })
    })
}

fn shop_rows_ready(image: &RgbImage, geometry: &FrameGeometry) -> bool {
    ready_offset(image, geometry).is_some()
}

fn candidate_rows(image: &RgbImage, geometry: &FrameGeometry) -> ([f32; 8], usize) {
    if let Some(offset) = ready_offset(image, geometry) {
        (
            [
                125. + offset,
                270. + offset,
                415. + offset,
                560. + offset,
                0.,
                0.,
                0.,
                0.,
            ],
            4,
        )
    } else {
        ([125., 198., 270., 343., 415., 488., 560., 633.], 8)
    }
}

pub(crate) fn sold_at(image: &RgbImage, button_y: u32) -> bool {
    let Some(g) = geometry_for(image) else {
        return false;
    };
    let (rows, len) = candidate_rows(image, &g);
    let tolerance = g.relative(0., 32.).1.unsigned_abs();
    rows[..len].iter().copied().any(|y| {
        let (_, center) = g.point(1110., y + 40., LayoutAnchor::Center);
        center.abs_diff(button_y as i32) <= tolerance && sold_row(image, &g, y)
    })
}

/// 按图标包围盒中心判断该行是否已售罄（用于识别启动前或滚动后已存在的灰色售罄行）。
pub(crate) fn sold_for_icon(image: &RgbImage, icon_y: u32, icon_height: u32) -> bool {
    let Some(g) = geometry_for(image) else {
        return false;
    };
    let icon_center = icon_y.saturating_add(icon_height / 2) as i32;
    let (rows, len) = candidate_rows(image, &g);
    let tolerance = g.relative(0., 34.).1.unsigned_abs();
    rows[..len].iter().copied().any(|y| {
        let (_, expected) = g.point(600., y + 18., LayoutAnchor::Center);
        expected.abs_diff(icon_center) <= tolerance && sold_row(image, &g, y)
    })
}

pub(crate) fn shelf_ready(image: &RgbImage) -> bool {
    let Some(geometry) = geometry_for(image) else {
        return false;
    };
    gold_bands(image, &geometry)
}

fn gold_bands(image: &RgbImage, geometry: &FrameGeometry) -> bool {
    let mut bands = 0;
    let mut previous = false;
    for row in (80..710).step_by(4) {
        let gold = (1050..1120).step_by(4).any(|column| {
            let (left, top) = geometry.point(column as f32, row as f32, LayoutAnchor::Center);
            image
                .get_pixel_checked(left as u32, top as u32)
                .is_some_and(|pixel| {
                    let [red, green, blue] = pixel.0;
                    red > 200 && green > 125 && blue < 110 && red > green
                })
        });
        if gold && !previous {
            bands += 1;
        }
        previous = gold;
    }
    bands >= 3
}

fn shop_bottom(image: &RgbImage, geometry: &FrameGeometry) -> bool {
    [rgb(0xffdc4e), rgb(0x83752b), rgb(0xe3d387)]
        .into_iter()
        .any(|color| {
            find(
                image,
                geometry,
                [1108.0, 657.0, 1128.0, 685.0],
                color,
                &[],
                0.9,
                LayoutAnchor::Center,
            )
            .is_some()
        })
}

fn diamonds_insufficient(image: &RgbImage, geometry: &FrameGeometry) -> bool {
    const OFFSETS: &[Probe] = &[
        (-2.0, 4.0, rgb(0xffffff)),
        (-4.0, 6.0, rgb(0xffffff)),
        (1.0, 10.0, rgb(0xffffff)),
        (-2.0, 20.0, rgb(0x0145d6)),
    ];
    if find(
        image,
        geometry,
        [988.0, 10.0, 1030.0, 20.0],
        rgb(0xffffff),
        &[],
        0.95,
        LayoutAnchor::Right,
    )
    .is_some()
    {
        find(
            image,
            geometry,
            [935.0, 18.0, 944.0, 48.0],
            rgb(0x0d1c3f),
            OFFSETS,
            0.95,
            LayoutAnchor::Right,
        )
        .is_some()
            && find(
                image,
                geometry,
                [960.0, 24.0, 970.0, 42.0],
                rgb(0xffffff),
                &[],
                0.95,
                LayoutAnchor::Right,
            )
            .is_some()
            && find(
                image,
                geometry,
                [950.0, 24.0, 956.0, 42.0],
                rgb(0xffffff),
                &[],
                0.95,
                LayoutAnchor::Right,
            )
            .is_none()
    } else {
        find(
            image,
            geometry,
            [995.0, 18.0, 1004.0, 48.0],
            rgb(0x0d1c3f),
            OFFSETS,
            0.95,
            LayoutAnchor::Right,
        )
        .is_some()
            && find(
                image,
                geometry,
                [1020.0, 24.0, 1030.0, 42.0],
                rgb(0xffffff),
                &[],
                0.95,
                LayoutAnchor::Right,
            )
            .is_some()
            && find(
                image,
                geometry,
                [1010.0, 24.0, 1016.0, 42.0],
                rgb(0xffffff),
                &[],
                0.95,
                LayoutAnchor::Right,
            )
            .is_none()
    }
}

// ---------------------------------------------------------------------------
// 商品行颜色规则（shop.holy / shop.mystery）——颜色快路径
// ---------------------------------------------------------------------------

/// 一行里商品背景的绿色（购买按钮/行底板）。
const ROW_GREEN: [u8; 3] = rgb(0x478531);
const FRIENDSHIP_OFFSETS: &[Probe] = &[
    (-75.0, -79.0, rgb(0xbc3e00)),
    (-565.0, -48.0, rgb(0xc7eb63)),
    (-559.0, -55.0, rgb(0xb7eb65)),
    (-547.0, -50.0, rgb(0xffffff)),
    (-538.0, -45.0, rgb(0xa6e05e)),
];

pub(crate) fn friendship_icon(image: &RgbImage) -> bool {
    let Some(geometry) = geometry_for(image) else {
        return false;
    };
    find(
        image,
        &geometry,
        [473.0, 310.0, 627.0, 432.0],
        rgb(0xc7eb63),
        &[
            (6.0, -7.0, rgb(0xb7eb65)),
            (18.0, -2.0, rgb(0xffffff)),
            (27.0, 3.0, rgb(0xa6e05e)),
        ],
        0.95,
        LayoutAnchor::Center,
    )
    .is_some()
}
/// 行内偏移签名：神秘奖牌（`shop.mystery`）。
const MYSTERY_OFFSETS: &[Probe] = &[
    (-75.0, -80.0, rgb(0xbc3e00)),
    (-566.0, -52.0, rgb(0xf8421e)),
    (-556.0, -60.0, rgb(0xfa4116)),
    (-554.0, -62.0, rgb(0xf93d15)),
    (-549.0, -53.0, rgb(0xfc511d)),
    (-547.0, -55.0, rgb(0xfc4d1b)),
    (-560.0, -44.0, rgb(0xfd5a27)),
];
/// 行内偏移签名：圣约书签（`shop.holy`）。
const HOLY_OFFSETS: &[Probe] = &[
    (-75.0, -79.0, rgb(0xbc3e00)),
    (-577.0, -36.0, rgb(0x4b8da6)),
    (-572.0, -31.0, rgb(0x559fad)),
    (-562.0, -37.0, rgb(0xfff1b5)),
    (-561.0, -39.0, rgb(0xfff1b5)),
    (-559.0, -45.0, rgb(0xfec44d)),
    (-560.0, -45.0, rgb(0xfec44d)),
    (-515.0, -10.0, rgb(0x363d45)),
];

/// 一条颜色规则命中的商品行。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowHit {
    /// 行号（0 = 列表最上面一行）。
    pub row: u32,
    pub kind: ItemKind,
    /// 规则的目标点（Android 版里就是 `result.target`：行内角标的命中位置）。
    pub point: (i32, i32),
    /// 命中的规则名，进证据/日志。
    pub rule: &'static str,
}

/// 四条商品行 × 三种物品。
///
/// 搜索顺序与 `shop.holy` 的 `Any(All(...), All(...))` 一致：
/// 先试行内偏移 0 的那组，再试整体下移 73 逻辑像素的那组。
/// 为了省时间，**先扫便宜的角标矩形**（36x40 设计像素），命中再校验整行绿色——
/// `All` 的匹配结果与顺序无关，只有 `target` 取最后一个探针，而这里要的正是角标点。
pub fn detect_rows(image: &RgbImage, geometry: &FrameGeometry) -> Vec<RowHit> {
    row_hits(image, geometry).collect()
}

pub(crate) fn row_hits<'a>(
    image: &'a RgbImage,
    geometry: &'a FrameGeometry,
) -> impl Iterator<Item = RowHit> + 'a {
    (0..4u32).filter_map(move |row| {
        // 三种物品共用两个角标区域。先按物品再按偏移找，保留原来的同排优先级。
        let badges = [0.0, 73.0].map(|shift| {
            let y = 85.0 + 145.0 * row as f32 + shift;
            let badge = find(
                image,
                geometry,
                [692.0, y, 728.0, y + 40.0],
                rgb(0xa6ccd2),
                &[],
                0.95,
                LayoutAnchor::Center,
            );
            (y, badge)
        });
        for (kind, offsets, rule, left, similarity) in [
            (
                ItemKind::CovenantBookmark,
                HOLY_OFFSETS,
                "shop.holy",
                570.0,
                0.9,
            ),
            (
                ItemKind::MysticMedal,
                MYSTERY_OFFSETS,
                "shop.mystery",
                580.0,
                0.9,
            ),
            (
                ItemKind::FriendshipBookmark,
                FRIENDSHIP_OFFSETS,
                "shop.friendship",
                584.0,
                0.95,
            ),
        ] {
            for (y, badge) in badges {
                if let Some(point) = badge
                    && find(
                        image,
                        geometry,
                        [left, y, 1152.0, y + 115.0],
                        ROW_GREEN,
                        offsets,
                        similarity,
                        LayoutAnchor::Center,
                    )
                    .is_some()
                {
                    return Some(RowHit {
                        row,
                        kind,
                        point,
                        rule,
                    });
                }
            }
        }
        None
    })
}

/// 计算一帧的页面级正向信号。
pub fn detect(image: &RgbImage) -> PageSignals {
    geometry_for(image)
        .as_ref()
        .map(|g| page_signals(image, g))
        .unwrap_or_default()
}

fn page_signals(image: &RgbImage, geometry: &FrameGeometry) -> PageSignals {
    PageSignals {
        screen: shop_screen(image, geometry).then_some(true),
        obtained: shop_obtained(image, geometry).then_some(true),
        anchor: shop_row_anchor(image, geometry).then_some(true),
        bottom: shop_bottom(image, geometry).then_some(true),
        rows_ready: shop_rows_ready(image, geometry).then_some(true),
        diamonds_insufficient: diamonds_insufficient(image, geometry).then_some(true),
    }
}

/// 一帧的完整观测：页面信号 + 商品行颜色命中 + 该帧的几何。
#[derive(Debug, Clone)]
pub struct FrameObservation {
    pub signals: PageSignals,
    pub rows: Vec<RowHit>,
    pub content: Option<ContentRect>,
    pub geometry: Option<FrameGeometry>,
    /// 顶部绿条的横向跨度（诊断用：说明内容区是怎么推出来的）。
    pub green_span: Option<(u32, u32)>,
}

/// 一次扫描把页面信号和行颜色都算出来，**共用同一个几何**。
pub fn observe(image: &RgbImage) -> FrameObservation {
    let geometry = geometry_for(image);
    let content = geometry.map(|g| g.content);
    let rows = geometry
        .as_ref()
        .map(|geometry| detect_rows(image, geometry))
        .unwrap_or_default();
    let signals = geometry
        .as_ref()
        .map(|geometry| page_signals(image, geometry))
        .unwrap_or_default();
    FrameObservation {
        signals,
        rows,
        content,
        geometry,
        green_span: green_strip_span(image),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn canvas() -> RgbImage {
        RgbImage::from_pixel(1280, 720, Rgb([0, 0, 0]))
    }

    fn paint(image: &mut RgbImage, x1: u32, y1: u32, x2: u32, y2: u32, color: [u8; 3]) {
        for y in y1..y2 {
            for x in x1..x2 {
                image.put_pixel(x, y, Rgb(color));
            }
        }
    }

    fn geometry(image: &RgbImage) -> FrameGeometry {
        geometry_for(image).expect("1280x720 应有几何")
    }

    #[test]
    fn blank_image_has_only_positive_evidence_absent() {
        let image = canvas();
        let signals = detect(&image);
        assert_eq!(signals.screen, None);
        assert_eq!(signals.obtained, None);
        assert_eq!(signals.anchor, None);
        assert_eq!(signals.bottom, None);
        assert_eq!(signals.rows_ready, None);
        assert_eq!(signals.diamonds_insufficient, None);
    }

    #[test]
    fn obtained_patch_is_detected() {
        let mut image = canvas();
        paint(&mut image, 650, 104, 690, 124, [255, 255, 255]);
        assert_eq!(detect(&image).obtained, Some(true));
    }

    #[test]
    fn bottom_patch_is_detected() {
        let mut image = canvas();
        paint(&mut image, 1108, 657, 1128, 685, [0xff, 0xdc, 0x4e]);
        assert_eq!(detect(&image).bottom, Some(true));
    }

    #[test]
    fn four_ready_rows_require_all_four_probes() {
        let mut image = canvas();
        for (y1, y2) in [(125, 150), (270, 295), (415, 440), (560, 585)] {
            paint(&mut image, 690, y1, 800, y2, [255, 255, 255]);
        }
        assert_eq!(detect(&image).rows_ready, Some(true));

        // 抹掉最后一行后不应再命中。
        paint(&mut image, 690, 560, 800, 585, [0, 0, 0]);
        assert_eq!(detect(&image).rows_ready, None);
    }

    #[test]
    fn ready_rows_must_share_the_same_offset() {
        let mut image = canvas();
        for y in [198, 343, 488, 560] {
            paint(&mut image, 690, y, 800, y + 25, [255; 3]);
        }
        assert_eq!(detect(&image).rows_ready, None);
        paint(&mut image, 690, 633, 800, 658, [255; 3]);
        assert_eq!(detect(&image).rows_ready, Some(true));
    }

    #[test]
    fn color_tolerance_matches_lua_formula() {
        assert_eq!(tolerance(1.0), 0);
        assert_eq!(tolerance(0.95), 12);
        assert_eq!(tolerance(0.9), 25);
        assert_eq!(tolerance(0.92), 20);
    }

    #[test]
    fn friendship_requires_badge_and_full_color_signature() {
        for shift in [0, 73] {
            let mut image = canvas();
            let geometry = geometry_for(&image).unwrap();
            let base_y = 180 + shift;
            image.put_pixel(1150, base_y, image::Rgb([0x47, 0x85, 0x31]));
            for &(dx, dy, color) in FRIENDSHIP_OFFSETS {
                image.put_pixel(
                    (1150.0 + dx) as u32,
                    (base_y as f32 + dy) as u32,
                    image::Rgb(color),
                );
            }
            assert!(detect_rows(&image, &geometry).is_empty());
            image.put_pixel(700, 100 + shift, image::Rgb([0xa6, 0xcc, 0xd2]));
            assert_eq!(
                detect_rows(&image, &geometry)[0].kind,
                ItemKind::FriendshipBookmark
            );
        }
    }

    #[test]
    fn friendship_modal_requires_all_four_icon_colors() {
        let mut image = canvas();
        for &(dx, dy, color) in &[
            (0.0, 0.0, rgb(0xc7eb63)),
            (6.0, -7.0, rgb(0xb7eb65)),
            (18.0, -2.0, rgb(0xffffff)),
            (27.0, 3.0, rgb(0xa6e05e)),
        ] {
            assert!(!friendship_icon(&image));
            image.put_pixel((530.0 + dx) as u32, (360.0 + dy) as u32, image::Rgb(color));
        }
        assert!(friendship_icon(&image));
    }

    #[test]
    fn color_probes_use_rgb_channel_order() {
        assert_eq!(HOLY_OFFSETS.len(), 8);
        assert_eq!(HOLY_OFFSETS[0], (-75.0, -79.0, [0xbc, 0x3e, 0x00]));
    }

    /// 按 catalog.lua 的 shop.holy 造一条命中行：绿色底板 + 角标 + 全部偏移色。
    ///
    /// 基准绿点必须落在 `findArgs` 收缩后的搜索区里（行右端 x 1147..1152、
    /// y 165..200），否则规则再怎么画也命中不了。
    fn paint_holy_row(image: &mut RgbImage, row: u32, shift: u32) {
        let base = 145 * row + shift;
        // 绿色底板（整行）。
        paint(image, 570, 85 + base, 1152, 200 + base, [0x47, 0x85, 0x31]);
        // 角标。
        paint(image, 692, 85 + base, 728, 125 + base, [0xa6, 0xcc, 0xd2]);
        // 偏移色：基准点取行右端的绿色像素。
        let (bx, by) = (1150i32, 180 + base as i32);
        for &(dx, dy, color) in HOLY_OFFSETS {
            let x = bx + dx as i32;
            let y = by + dy as i32;
            if x < 0 || y < 0 {
                continue;
            }
            paint(image, x as u32, y as u32, x as u32 + 2, y as u32 + 2, color);
        }
    }

    #[test]
    fn holy_row_is_detected_by_color_rule() {
        let mut image = canvas();
        paint_holy_row(&mut image, 0, 0);
        let geometry = geometry(&image);
        let hits = detect_rows(&image, &geometry);
        assert_eq!(hits.len(), 1, "应只命中一行: {hits:?}");
        assert_eq!(hits[0].kind, ItemKind::CovenantBookmark);
        assert_eq!(hits[0].rule, "shop.holy");
        // 目标点落在角标矩形里。
        let (x, y) = hits[0].point;
        assert!(
            (692..=728).contains(&x) && (85..=125).contains(&y),
            "{x},{y}"
        );
    }

    #[test]
    fn row_hit_follows_content_offset() {
        // 内容区被黑边居中后，颜色命中点必须跟着偏移，否则点击会错位。
        let mut inner = RgbImage::from_pixel(1280, 720, Rgb([30, 40, 60]));
        paint_holy_row(&mut inner, 0, 0);
        let mut frame = RgbImage::from_pixel(1400, 900, Rgb([0, 0, 0]));
        for y in 0..720 {
            for x in 0..1280 {
                frame.put_pixel(x + 60, y + 90, *inner.get_pixel(x, y));
            }
        }
        let geometry = geometry_for(&frame).expect("应能推断出内容区");
        assert_eq!(geometry.content.x, 60);
        assert_eq!(geometry.content.y, 90);
        let hits = detect_rows(&frame, &geometry);
        assert_eq!(hits.len(), 1);
        let (x, y) = hits[0].point;
        assert!((692 + 60..=728 + 60).contains(&x), "{x}");
        assert!((85 + 90..=125 + 90).contains(&y), "{y}");
    }

    #[test]
    fn observe_reports_rows_and_geometry_together() {
        let mut image = canvas();
        paint_holy_row(&mut image, 1, 0);
        let observation = observe(&image);
        assert_eq!(observation.rows.len(), 1);
        assert_eq!(observation.rows[0].row, 1);
        assert!(observation.geometry.is_some());
    }
}
