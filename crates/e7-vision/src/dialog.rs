use crate::vision::{COVENANT_PNG, CorrelationStats, MYSTIC_PNG, correlation_with_stats};
use e7_core::item::ItemKind;
use image::imageops::{FilterType, crop_imm, resize};
use image::{Rgb, RgbImage};
use serde::Serialize;

const WORK_HEIGHT: u32 = 720;
const ICON_SCALES: [f32; 4] = [0.95, 1.05, 1.10, 1.15];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchState {
    Match,
    Mismatch,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DialogVerification {
    pub status: MatchState,
    pub method: &'static str,
    pub expected_score: f32,
    pub other_score: f32,
    pub purchase_button: Option<(u32, u32)>,
}

pub struct DialogVerifier {
    templates: [(ItemKind, [MatchTemplate; ICON_SCALES.len()]); 2],
}

impl DialogVerifier {
    pub fn embedded() -> Result<Self, image::ImageError> {
        Ok(Self {
            templates: [
                (
                    ItemKind::MysticMedal,
                    scaled_templates(MYSTIC_PNG, WORK_HEIGHT as f32 / 1704.0, ICON_SCALES)?,
                ),
                (
                    ItemKind::CovenantBookmark,
                    scaled_templates(COVENANT_PNG, WORK_HEIGHT as f32 / 1704.0, ICON_SCALES)?,
                ),
            ],
        })
    }

    pub fn verify(&self, image: &RgbImage, expected: ItemKind) -> DialogVerification {
        let unknown = || DialogVerification {
            status: MatchState::Unknown,
            method: "none",
            expected_score: 0.0,
            other_score: 0.0,
            purchase_button: None,
        };
        if image.width() < 320 || image.height() < 240 {
            return unknown();
        }
        let content = crate::shop_signals::geometry_for(image)
            .map(|g| g.content)
            .unwrap_or_else(|| e7_core::layout::ContentRect::full(image.width(), image.height()));
        if content.width < 320 || content.height < 240 {
            return unknown();
        }
        let scale = WORK_HEIGHT as f32 / content.height as f32;
        let cropped = crop_imm(image, content.x, content.y, content.width, content.height);
        let work = resize(
            &*cropped,
            ((content.width as f32 * scale).round() as u32).max(1),
            WORK_HEIGHT,
            FilterType::Triangle,
        );
        let (width, height) = work.dimensions();
        let green = button_region(&work, (0.46, 0.72, 0.64, 0.79), 0.13, green_pixel);
        let gold = button_region(&work, (0.28, 0.47, 0.64, 0.79), 0.10, gold_pixel);
        let (Some(green), Some(gold)) = (green, gold) else {
            return unknown();
        };
        if green.1.abs_diff(gold.1) > height / 28 || green.0 <= gold.0 {
            return unknown();
        }
        let x1 = (width as f32 * 0.37) as u32;
        let x2 = (width as f32 * 0.49) as u32;
        let y1 = (height as f32 * 0.43) as u32;
        let y2 = (height as f32 * 0.60) as u32;
        let crop = crop_imm(&work, x1, y1, x2 - x1, y2 - y1).to_image();
        let mut expected_score = 0.0f32;
        let mut other_score = 0.0f32;
        let region = MatchRegion::new(&crop);
        for (kind, templates) in &self.templates {
            let mut best = 0.0f32;
            for template in templates {
                best = best.max(region.locate(template).0);
            }
            if *kind == expected {
                expected_score = best;
            } else {
                other_score = other_score.max(best);
            }
        }
        if expected == ItemKind::FriendshipBookmark
            && other_score < 0.80
            && crate::shop_signals::friendship_icon(image)
        {
            expected_score = 1.0;
        }
        let status = if expected_score >= 0.80 && expected_score >= other_score + 0.12 {
            MatchState::Match
        } else if other_score >= 0.80 && other_score >= expected_score + 0.12 {
            MatchState::Mismatch
        } else {
            MatchState::Unknown
        };
        DialogVerification {
            status,
            method: "modal_icon",
            expected_score,
            other_score,
            purchase_button: (status == MatchState::Match).then_some((
                content.x + (green.0 as f32 / scale).round() as u32,
                content.y + (green.1 as f32 / scale).round() as u32,
            )),
        }
    }
}

/// 在购买弹窗中定位「确认购买」按钮（绿色按钮，且与左侧金币价格按钮同一行）。
///
/// 与 `DialogVerifier::verify` 用的是同一套颜色/几何判据，只是不依赖期望物品，
/// 因此可以单独用来回答「购买弹窗是否已经就绪」。
/// 返回原图坐标系下的按钮中心点。
pub fn find_purchase_confirm_button(image: &RgbImage) -> Option<(u32, u32)> {
    if image.width() < 320 || image.height() < 240 {
        return None;
    }
    let content = crate::shop_signals::geometry_for(image)
        .map(|g| g.content)
        .unwrap_or_else(|| e7_core::layout::ContentRect::full(image.width(), image.height()));
    if content.width < 320 || content.height < 240 {
        return None;
    }
    let scale = WORK_HEIGHT as f32 / content.height as f32;
    let cropped = crop_imm(image, content.x, content.y, content.width, content.height);
    let work = resize(
        &*cropped,
        ((content.width as f32 * scale).round() as u32).max(1),
        WORK_HEIGHT,
        FilterType::Triangle,
    );
    let (_width, height) = work.dimensions();
    let green = button_region(&work, (0.46, 0.72, 0.64, 0.79), 0.13, green_pixel)?;
    let gold = button_region(&work, (0.28, 0.47, 0.64, 0.79), 0.10, gold_pixel)?;
    // 绿按钮必须位于金币按钮右侧、且大致同一行，否则可能是别的弹窗。
    if green.1.abs_diff(gold.1) > height / 28 || green.0 <= gold.0 {
        return None;
    }
    Some((
        content.x + (green.0 as f32 / scale).round() as u32,
        content.y + (green.1 as f32 / scale).round() as u32,
    ))
}

/// 取左下角最大绿色连通域，不能合并商人名牌，也不能让文字空洞切断按钮。
pub fn find_shop_refresh_button(image: &RgbImage) -> Option<(u32, u32)> {
    RefreshSearch::default().locate(image)
}

#[derive(Default)]
pub(crate) struct RefreshSearch {
    scaler: crate::vision::Resampler,
    mask: Vec<bool>,
    stack: Vec<usize>,
}

impl RefreshSearch {
    pub(crate) fn locate(&mut self, image: &RgbImage) -> Option<(u32, u32)> {
        if image.width() < 320 || image.height() < 240 {
            return None;
        }
        // 先裁左下角，再缩放到工作尺寸，避免每次检查商店都重采样整帧。
        let content = crate::shop_signals::geometry_for(image)?.content;
        let height = WORK_HEIGHT;
        let scale = height as f32 / content.height as f32;
        let width = (content.width as f32 * scale).round() as u32;
        let roi_x2 = (width as f32 * 0.40) as u32;
        let roi_y1 = (height as f32 * 0.72) as u32;
        let roi_y2 = (height as f32 * 0.98) as u32;
        let start = (roi_y1 as f32 / scale).round() as u32;
        let end = ((roi_y2 as f32 / scale).round() as u32).min(content.height);
        let right = ((roi_x2 as f32 / scale).round() as u32).min(content.width);
        if end <= start || right == 0 || roi_x2 == 0 {
            return None;
        }
        let rows = roi_y2 - roi_y1;
        let roi = self.scaler.rows(
            image,
            [content.x, content.y + start, right, end - start],
            [roi_x2, rows],
            0..rows,
        );
        let (rw, rh) = (roi_x2 as usize, rows as usize);
        let min_width = (width as f32 * 0.10) as usize;
        let min_height = (height as f32 * 0.035) as usize;
        let mut best: Option<GreenComponent> = None;
        let mask = &mut self.mask;
        mask.clear();
        mask.extend(roi.pixels().map(green_pixel));
        let stack = &mut self.stack;
        stack.clear();
        for start in 0..rw * rh {
            // 入栈即清位：每个绿色像素至多访问一次，不需要第二张标签图。
            if !std::mem::take(&mut mask[start]) {
                continue;
            }
            let mut component = GreenComponent::default();
            stack.push(start);
            while let Some(i) = stack.pop() {
                let (x, y) = (i % rw, i / rw);
                component.push(x, y);
                let mut visit = |n: usize| {
                    if std::mem::take(&mut mask[n]) {
                        stack.push(n);
                    }
                };
                if x > 0 {
                    visit(i - 1);
                }
                if x + 1 < rw {
                    visit(i + 1);
                }
                if y > 0 {
                    visit(i - rw);
                }
                if y + 1 < rh {
                    visit(i + rw);
                }
            }
            // max_by_key 同分时取靠后的连通域。
            if component.width() >= min_width
                && component.height() >= min_height
                && component.fill_ratio() >= 0.25
                && best.as_ref().is_none_or(|b| b.count <= component.count)
            {
                best = Some(component);
            }
        }
        let (center_x, center_y) = best?.center();
        // ROI 是从 `roi_y1` 裁出来的，y 要加回去再换算到原图。
        Some((
            content.x + (center_x / scale).round() as u32,
            content.y + ((roi_y1 as f32 + center_y) / scale).round() as u32,
        ))
    }
}

/// 一个绿色连通域的统计量。
#[derive(Default)]
struct GreenComponent {
    count: usize,
    x1: usize,
    y1: usize,
    x2: usize,
    y2: usize,
}

impl GreenComponent {
    fn push(&mut self, x: usize, y: usize) {
        if self.count == 0 {
            self.x1 = x;
            self.y1 = y;
        }
        self.x1 = self.x1.min(x);
        self.y1 = self.y1.min(y);
        self.x2 = self.x2.max(x);
        self.y2 = self.y2.max(y);
        self.count += 1;
    }

    fn width(&self) -> usize {
        self.x2.saturating_sub(self.x1) + 1
    }

    fn height(&self) -> usize {
        self.y2.saturating_sub(self.y1) + 1
    }

    /// 像素数 / 包围盒面积。实心按钮接近 1，细线描边远小于 1。
    fn fill_ratio(&self) -> f32 {
        let area = self.width() * self.height();
        if area == 0 {
            return 0.0;
        }
        self.count as f32 / area as f32
    }

    /// 包围盒中心（工作图坐标）。
    fn center(&self) -> (f32, f32) {
        (
            (self.x1 + self.x2) as f32 / 2.0,
            (self.y1 + self.y2) as f32 / 2.0,
        )
    }
}

pub(crate) struct MatchTemplate {
    pub image: RgbImage,
    small: RgbImage,
    stats: CorrelationStats,
    small_stats: CorrelationStats,
}

pub(crate) fn scaled_templates<const COUNT: usize>(
    bytes: &[u8],
    scale: f32,
    multipliers: [f32; COUNT],
) -> Result<[MatchTemplate; COUNT], image::ImageError> {
    let original = image::load_from_memory(bytes)?.into_rgb8();
    Ok(multipliers.map(|multiplier| {
        let factor = scale * multiplier;
        MatchTemplate::new(resize(
            &original,
            ((original.width() as f32 * factor).round() as u32).max(1),
            ((original.height() as f32 * factor).round() as u32).max(1),
            FilterType::Triangle,
        ))
    }))
}

const DOWNSAMPLE: u32 = 4;

fn downsample(image: &RgbImage) -> RgbImage {
    resize(
        image,
        (image.width() / DOWNSAMPLE).max(1),
        (image.height() / DOWNSAMPLE).max(1),
        FilterType::Triangle,
    )
}

impl MatchTemplate {
    pub fn new(image: RgbImage) -> Self {
        let small = downsample(&image);
        Self {
            stats: CorrelationStats::new(&image, 2),
            small_stats: CorrelationStats::new(&small, 1),
            image,
            small,
        }
    }
}

pub(crate) struct MatchRegion<'frame> {
    image: &'frame RgbImage,
    small: RgbImage,
}

impl<'frame> MatchRegion<'frame> {
    pub fn new(image: &'frame RgbImage) -> Self {
        Self {
            image,
            small: downsample(image),
        }
    }

    pub fn locate(&self, prepared: &MatchTemplate) -> (f32, u32, u32) {
        let image = self.image;
        let template = &prepared.image;
        if template.width() > image.width() || template.height() > image.height() {
            return (0.0, 0, 0);
        }
        let factor = DOWNSAMPLE;
        let small = &self.small;
        let small_template = &prepared.small;
        let mut candidates = Vec::new();
        for y in 0..=small.height() - small_template.height() {
            for x in 0..=small.width() - small_template.width() {
                let score =
                    correlation_with_stats(small, small_template, x, y, &prepared.small_stats, 1);
                if score > 0.35 {
                    candidates.push((score, x, y));
                }
            }
        }
        candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut location = (0, 0);
        let mut best = 0.0f32;
        for (_, x, y) in candidates.into_iter().take(8) {
            let x = x * factor;
            let y = y * factor;
            for yy in
                y.saturating_sub(factor)..=(y + factor).min(image.height() - template.height())
            {
                for xx in
                    x.saturating_sub(factor)..=(x + factor).min(image.width() - template.width())
                {
                    let score = correlation_with_stats(image, template, xx, yy, &prepared.stats, 2);
                    if score > best {
                        best = score;
                        location = (xx, yy);
                    }
                }
            }
        }
        (best, location.0, location.1)
    }
}

pub(crate) fn button_region(
    image: &RgbImage,
    ratio: (f32, f32, f32, f32),
    min_width: f32,
    color: fn(&Rgb<u8>) -> bool,
) -> Option<(u32, u32)> {
    let (width, height) = image.dimensions();
    let (x1, x2, y1, y2) = (
        (width as f32 * ratio.0) as u32,
        (width as f32 * ratio.1) as u32,
        (height as f32 * ratio.2) as u32,
        (height as f32 * ratio.3) as u32,
    );
    let mut matching_rows = 0;
    let mut left = x2;
    let mut right = x1;
    let mut top = y2;
    let mut bottom = y1;
    let mut total = 0u32;
    for y in y1..y2 {
        let mut best = None;
        let mut start = None;
        let mut last = x1;
        let mut count = 0u32;
        for x in x1..x2 {
            if color(image.get_pixel(x, y)) {
                if start.is_none() {
                    start = Some(x);
                    count = 0;
                }
                last = last.max(x);
                count += 1;
            } else if let Some(first) = start
                && x.saturating_sub(last) > 3
            {
                if best.is_none_or(|(old_first, old_last, _): (u32, u32, u32)| {
                    last - first > old_last - old_first
                }) {
                    best = Some((first, last, count));
                }
                start = None;
            }
        }
        if let Some(first) = start
            && best.is_none_or(|(old_first, old_last, _): (u32, u32, u32)| {
                last - first > old_last - old_first
            })
        {
            best = Some((first, last, count));
        }
        if let Some((first, last, count)) = best
            && last > first
            && last - first >= (width as f32 * min_width) as u32
            && count >= (width as f32 * min_width * 0.18) as u32
        {
            matching_rows += 1;
            total += count;
            left = left.min(first);
            right = right.max(last);
            top = top.min(y);
            bottom = bottom.max(y);
        }
    }
    if matching_rows < height / 60
        || bottom.saturating_sub(top) < height / 40
        || total < width * height / 1100
    {
        return None;
    }
    Some(((left + right) / 2, (top + bottom) / 2))
}

fn hue(pixel: &Rgb<u8>) -> Option<f32> {
    let [r, g, b] = pixel.0;
    let max = r.max(g).max(b) as f32;
    let min = r.min(g).min(b) as f32;
    let delta = max - min;
    if max < 60.0 || delta < max * 0.18 {
        return None;
    }
    Some(if g as f32 == max {
        60.0 * (2.0 + (b as f32 - r as f32) / delta)
    } else if b as f32 == max {
        60.0 * (4.0 + (r as f32 - g as f32) / delta)
    } else {
        60.0 * ((g as f32 - b as f32) / delta).rem_euclid(6.0)
    })
}

pub(crate) fn green_pixel(pixel: &Rgb<u8>) -> bool {
    hue(pixel).is_some_and(|hue| (70.0..=190.0).contains(&hue))
}

pub(crate) fn gold_pixel(pixel: &Rgb<u8>) -> bool {
    hue(pixel).is_some_and(|hue| (20.0..=70.0).contains(&hue))
}
