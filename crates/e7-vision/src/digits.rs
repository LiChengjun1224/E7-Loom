//! 纯模板数字识别：不依赖 OCR 读取金币价格。
//!
//! **为什么不用 OCR**：PP-OCRv4 的 det + rec 两个模型内嵌进二进制是 15 MB，
//! 把 exe 从 4 MB 顶到 18 MB。而游戏 UI 的字体是固定的一套，
//! 读价格这种"识别固定字体数字"的任务用模板匹配就够，且只要几 KB。
//!
//! 模板由 `scripts/extract_digit_templates.py` 离线生成
//! （那条流水线里用 OCR 充当一次性标注器，运行时完全不依赖它）。
//!
//! # 识别流程
//!
//! 二值化 → 列投影切分(空隙容忍 1 列) → **宽高比过滤** → **边缘截断检查**
//! → 中位高度过滤逗号 → 保宽高比缩放到统一画布 → 与 0-9 模板做零均值归一化相关。
//!
//! # 两个必须做对、否则识别率归零的细节
//!
//! 1. **价格必须用暖色墨迹模式**。购买弹窗里的价格是**金色**，但它所在的
//!    绿色按钮整体亮度也高于 Otsu 阈值——用亮度二值化会把"金币图标 + 价格 +
//!    购买按钮高光"粘成一个 605px 宽的连通块，根本无法分离文字。
//!    改用「亮度 + 偏红」判据（`R - B` 足够大）即可把金色文字从绿色按钮和
//!    白色「购买」里干净地摘出来。
//! 2. **必须按宽高比过滤**。金色元素不止数字：金币图标接近正方形（宽高比 ≈ 1.0）、
//!    弹窗边框是横长条（≈ 3.1）。数字是窄高形（0.43~0.66），一刀切干净。

use image::imageops::{FilterType, resize};
use image::{GrayImage, Luma, RgbImage};

/// 内嵌的 0-9 模板（画布尺寸一致，均为 28 高）。
const TEMPLATE_SOURCES: &[(char, &[u8])] = &[
    ('0', include_bytes!("../assets/digits/0.png")),
    ('1', include_bytes!("../assets/digits/1.png")),
    ('2', include_bytes!("../assets/digits/2.png")),
    ('3', include_bytes!("../assets/digits/3.png")),
    ('4', include_bytes!("../assets/digits/4.png")),
    ('5', include_bytes!("../assets/digits/5.png")),
    ('6', include_bytes!("../assets/digits/6.png")),
    ('7', include_bytes!("../assets/digits/7.png")),
    ('8', include_bytes!("../assets/digits/8.png")),
    ('9', include_bytes!("../assets/digits/9.png")),
];

/// 逗号判定：高度小于中位字形高度的该比例即视为分隔符。
///
/// 用**中位**而不是最大高度：某些行左侧带货币图标（比数字高），
/// 用最大值当基准会把数字也当成"矮字形"过滤掉。
/// 取 0.5 而非更小值：逗号高度约为数字的 35%，阈值太贴近会卡在边界上。
const SEPARATOR_HEIGHT_RATIO: f32 = 0.5;

/// 字形宽高比的合理区间（宽/高）。数字落在 0.43~0.66；
/// 金币图标 ≈1.0、横长条 ≈3.1 都会被排除。
const MIN_GLYPH_ASPECT: f32 = 0.15;
const MAX_GLYPH_ASPECT: f32 = 0.85;

/// 暖色墨迹模式的最低亮度（0-255）。
const WARM_MIN_LUMINANCE: f32 = 100.0;
/// 暖色墨迹模式的最低 `R - B`。实测金色文字 ≈120，绿色按钮 ≈18，白色文字 ≈0。
const WARM_MIN_RED_MINUS_BLUE: i32 = 60;

/// 墨迹判据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InkMode {
    /// 亮色文字压在暗色底上（商店货架行的白字价格）。用 Otsu 自适应阈值。
    Bright,
    /// **金色**文字（购买弹窗里的价格）。在亮度之外再加"偏红"判据，
    /// 否则会把绿色按钮整块当成文字。
    Warm,
}

/// 单次读取的结果。
#[derive(Debug, Clone, PartialEq)]
pub struct DigitReading {
    pub value: u64,
    /// 逐位匹配置信度的均值。
    pub confidence: f32,
    /// 识别出的数字串（保留前导零，便于排查）。
    pub digits: String,
}

pub struct DigitReader {
    templates: Vec<(char, GrayImage)>,
    canvas_width: u32,
    canvas_height: u32,
    /// 单个数位低于该置信度就整串作废——宁可说"读不出来"，也不要读出一个错的价格。
    pub min_digit_confidence: f32,
}

impl DigitReader {
    /// 加载内嵌模板。画布尺寸直接从模板 PNG 推导（生成脚本保证所有模板同尺寸）。
    pub fn embedded() -> Result<Self, String> {
        let mut templates = Vec::with_capacity(TEMPLATE_SOURCES.len());
        for (digit, bytes) in TEMPLATE_SOURCES {
            let image = image::load_from_memory(bytes)
                .map_err(|error| format!("加载数字模板 {digit} 失败: {error}"))?
                .to_luma8();
            templates.push((*digit, image));
        }
        let first = templates
            .first()
            .ok_or_else(|| "数字模板为空".to_string())?
            .1
            .dimensions();
        // 所有模板都应是同一块画布，否则比对无意义。
        for (digit, template) in &templates {
            if template.dimensions() != first {
                return Err(format!(
                    "数字模板 {digit} 尺寸 {:?} 与首个模板 {:?} 不一致",
                    template.dimensions(),
                    first
                ));
            }
        }
        Ok(Self {
            templates,
            canvas_width: first.0,
            canvas_height: first.1,
            min_digit_confidence: 0.75,
        })
    }

    pub fn canvas(&self) -> (u32, u32) {
        (self.canvas_width, self.canvas_height)
    }

    pub fn read_fraction(&self, region: &RgbImage) -> Option<(u32, u32)> {
        let mask = binarize(region, InkMode::Bright);
        let runs = segments(&mask);
        for &(left, right) in runs.iter().skip(1).take(runs.len().saturating_sub(2)) {
            let (top, bottom) = vertical_extent(&mask, left, right)?;
            let height = bottom - top + 1;
            if height < 12 || right <= left + 3 {
                continue;
            }
            let mut matching = 0;
            for row in top..=bottom {
                let middle = left + (right - left) * (bottom - row) / (height - 1);
                if (left..=right)
                    .any(|column| column.abs_diff(middle) <= 2 && mask.get(column, row))
                    && !(left..=right)
                        .any(|column| column.abs_diff(middle) > 4 && mask.get(column, row))
                {
                    matching += 1;
                }
            }
            if matching * 10 < height * 9 {
                continue;
            }
            let number = |start: u32, width: u32, pad_left: u32, pad_right: u32| {
                if width == 0 {
                    return None;
                }
                let raw =
                    image::imageops::crop_imm(region, start, 0, width, region.height()).to_image();
                let mut padded = RgbImage::new(
                    width.saturating_add(pad_left).saturating_add(pad_right),
                    region.height(),
                );
                image::imageops::overlay(&mut padded, &raw, i64::from(pad_left), 0);
                let reading = self.read_number(&padded, InkMode::Bright)?;
                (reading.confidence >= 0.80 && reading.value <= 9999)
                    .then_some(reading.value as u32)
            };
            // 斜杠侧补 3px 暗边，避免 1px 字距触发 read_number 的边缘截断误判，同时保留原图外边界检查。
            let (Some(current), Some(capacity)) = (
                number(0, left, 0, 3),
                number(right + 1, region.width().saturating_sub(right + 1), 3, 0),
            ) else {
                continue;
            };
            if current <= capacity && capacity > 0 {
                return Some((current, capacity));
            }
        }
        None
    }

    /// 从一块区域里读出一个数字。
    ///
    /// 读不出（无字形、字形被裁剪截断、某一位置信度不足）时返回 `None`——
    /// 绝不猜。
    pub fn read_number(&self, region: &RgbImage, mode: InkMode) -> Option<DigitReading> {
        if region.width() < 8 || region.height() < 6 {
            return None;
        }
        let mask = binarize(region, mode);
        let runs = segments(&mask);
        if runs.is_empty() {
            return None;
        }

        let mut boxes: Vec<(u32, u32, u32, u32)> = runs
            .iter()
            .filter_map(|(x1, x2)| {
                vertical_extent(&mask, *x1, *x2).map(|(y1, y2)| (*x1, *x2, y1, y2))
            })
            .collect();
        if boxes.is_empty() {
            return None;
        }

        // 先按宽高比筛掉非数字的金色元素（金币、边框），
        // 之后的"边缘截断检查"才不会被这些元素干扰。
        boxes.retain(|b| {
            let width = (b.1 - b.0 + 1) as f32;
            let height = (b.3 - b.2 + 1) as f32;
            if height <= 0.0 {
                return false;
            }
            let aspect = width / height;
            (MIN_GLYPH_ASPECT..=MAX_GLYPH_ASPECT).contains(&aspect)
        });
        if boxes.is_empty() {
            return None;
        }

        // 贴着裁剪边界的字形说明被截断了，读出来的位不可信——整串作废，
        // 否则可能把 `18,000` 读成 `1,800` 这种危险的结果。
        let mask_width = mask.width;
        if boxes[0].0 <= 1 || boxes[boxes.len() - 1].1 >= mask_width.saturating_sub(2) {
            log::debug!("[数字] 字形贴边，判定为截断，放弃读取");
            return None;
        }

        // 去掉逗号等矮字形。
        let mut heights: Vec<u32> = boxes.iter().map(|b| b.3 - b.2 + 1).collect();
        heights.sort_unstable();
        let median_height = heights[heights.len() / 2] as f32;
        boxes.retain(|b| (b.3 - b.2 + 1) as f32 >= median_height * SEPARATOR_HEIGHT_RATIO);
        if boxes.is_empty() {
            return None;
        }

        let mut digits = String::with_capacity(boxes.len());
        let mut total = 0f32;
        for (x1, x2, y1, y2) in &boxes {
            let glyph = self.normalize(&mask, *x1, *x2, *y1, *y2);
            let mut best: Option<(f32, char)> = None;
            for (digit, template) in &self.templates {
                let score = correlation(&glyph, template);
                if best.is_none_or(|(best_score, _)| score > best_score) {
                    best = Some((score, *digit));
                }
            }
            let (score, digit) = best?;
            if score < self.min_digit_confidence {
                log::debug!("[数字] 某一位置信度不足 {score:.3}，整串作废");
                return None;
            }
            digits.push(digit);
            total += score;
        }

        let value: u64 = digits.parse().ok()?;
        Some(DigitReading {
            value,
            confidence: total / boxes.len() as f32,
            digits,
        })
    }

    /// 把字形缩放到统一高度（保持宽高比）后居中贴到固定画布。
    ///
    /// **不能**直接拉伸到目标宽度——那会毁掉宽高比，实测 `0` 会被读成 `6`。
    fn normalize(&self, mask: &Mask, x1: u32, x2: u32, y1: u32, y2: u32) -> GrayImage {
        let width = x2 - x1 + 1;
        let height = y2 - y1 + 1;
        let mut glyph = GrayImage::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let value = if mask.get(x1 + x, y1 + y) { 255 } else { 0 };
                glyph.put_pixel(x, y, Luma([value]));
            }
        }

        let scaled_width = ((width as f32 * self.canvas_height as f32 / height as f32).round()
            as u32)
            .clamp(1, self.canvas_width);
        let scaled = if scaled_width == width && self.canvas_height == height {
            glyph
        } else {
            resize(
                &glyph,
                scaled_width,
                self.canvas_height,
                FilterType::Lanczos3,
            )
        };

        let mut canvas = GrayImage::new(self.canvas_width, self.canvas_height);
        let left = (self.canvas_width - scaled_width) / 2;
        for y in 0..self.canvas_height {
            for x in 0..scaled_width {
                canvas.put_pixel(left + x, y, *scaled.get_pixel(x, y));
            }
        }
        canvas
    }
}

/// 二值掩膜。
struct Mask {
    pixels: Vec<bool>,
    width: u32,
    height: u32,
}

impl Mask {
    fn get(&self, x: u32, y: u32) -> bool {
        self.pixels[(y * self.width + x) as usize]
    }
}

/// Rec.601 亮度；`Warm` 模式再叠加"偏红"判据。
fn binarize(region: &RgbImage, mode: InkMode) -> Mask {
    let (width, height) = region.dimensions();
    let mut histogram = [0u32; 256];
    let mut luminance = vec![0u8; (width * height) as usize];
    for (index, pixel) in region.pixels().enumerate() {
        let value = (0.299 * pixel[0] as f32 + 0.587 * pixel[1] as f32 + 0.114 * pixel[2] as f32)
            .round()
            .clamp(0.0, 255.0) as u8;
        luminance[index] = value;
        histogram[value as usize] += 1;
    }

    let pixels = match mode {
        InkMode::Bright => {
            let threshold = otsu(&histogram, width * height);
            luminance.iter().map(|value| *value > threshold).collect()
        }
        InkMode::Warm => region
            .pixels()
            .zip(luminance.iter())
            .map(|(pixel, value)| {
                *value as f32 > WARM_MIN_LUMINANCE
                    && (pixel[0] as i32 - pixel[2] as i32) > WARM_MIN_RED_MINUS_BLUE
            })
            .collect(),
    };

    Mask {
        pixels,
        width,
        height,
    }
}

fn otsu(histogram: &[u32; 256], total: u32) -> u8 {
    if total == 0 {
        return 128;
    }
    let total = total as f64;
    let sum_all: f64 = histogram
        .iter()
        .enumerate()
        .map(|(value, count)| value as f64 * *count as f64)
        .sum();
    let mut weight_background = 0f64;
    let mut sum_background = 0f64;
    let mut best_threshold = 0u8;
    let mut best_variance = -1f64;
    for threshold in 0..256u32 {
        weight_background += histogram[threshold as usize] as f64;
        if weight_background == 0.0 {
            continue;
        }
        let weight_foreground = total - weight_background;
        if weight_foreground == 0.0 {
            break;
        }
        sum_background += threshold as f64 * histogram[threshold as usize] as f64;
        let mean_background = sum_background / weight_background;
        let mean_foreground = (sum_all - sum_background) / weight_foreground;
        let between =
            weight_background * weight_foreground * (mean_background - mean_foreground).powi(2);
        if between > best_variance {
            best_variance = between;
            best_threshold = threshold as u8;
        }
    }
    best_threshold
}

/// 按列投影切分字形；空隙容忍 1 列（相邻 `0` 之间往往只隔 1~2 个零列）。
fn segments(mask: &Mask) -> Vec<(u32, u32)> {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut start: Option<u32> = None;
    let mut last_hit: i64 = -10;
    for x in 0..mask.width {
        let mut count = 0u32;
        for y in 0..mask.height {
            if mask.get(x, y) {
                count += 1;
            }
        }
        if count == 0 {
            continue;
        }
        match start {
            None => start = Some(x),
            Some(_) if x as i64 - last_hit > 1 => {
                runs.push((start.expect("start checked"), last_hit as u32));
                start = Some(x);
            }
            _ => {}
        }
        last_hit = x as i64;
    }
    if let Some(from) = start {
        runs.push((from, last_hit as u32));
    }
    runs
}

fn vertical_extent(mask: &Mask, x1: u32, x2: u32) -> Option<(u32, u32)> {
    let mut top: Option<u32> = None;
    let mut bottom = 0u32;
    for y in 0..mask.height {
        for x in x1..=x2 {
            if mask.get(x, y) {
                if top.is_none() {
                    top = Some(y);
                }
                bottom = y;
                break;
            }
        }
    }
    top.map(|top| (top, bottom))
}

/// 零均值归一化相关。与模板生成脚本用的是同一套判据。
fn correlation(a: &GrayImage, b: &GrayImage) -> f32 {
    if a.dimensions() != b.dimensions() {
        return 0.0;
    }
    let count = (a.width() * a.height()) as f64;
    if count == 0.0 {
        return 0.0;
    }
    let (mut sum_a, mut sum_b, mut sum_aa, mut sum_bb, mut sum_ab) = (0f64, 0f64, 0f64, 0f64, 0f64);
    for (left, right) in a.pixels().zip(b.pixels()) {
        let x = left[0] as f64;
        let y = right[0] as f64;
        sum_a += x;
        sum_b += y;
        sum_aa += x * x;
        sum_bb += y * y;
        sum_ab += x * y;
    }
    let denominator = ((sum_aa - sum_a * sum_a / count) * (sum_bb - sum_b * sum_b / count)).sqrt();
    if denominator < 1e-9 {
        return 0.0;
    }
    ((sum_ab - sum_a * sum_b / count) / denominator) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn embedded_templates_share_one_canvas() {
        let reader = DigitReader::embedded().expect("加载模板");
        let (width, height) = reader.canvas();
        assert!(width >= 8, "画布宽度异常: {width}");
        assert_eq!(height, 28, "画布高度应为生成脚本设定的 28");
        assert_eq!(reader.templates.len(), 10, "应有 0-9 共 10 个模板");
    }

    #[test]
    fn otsu_separates_bright_text_from_dark_background() {
        let mut histogram = [0u32; 256];
        histogram[20] = 10;
        histogram[220] = 10;
        let threshold = otsu(&histogram, 20);
        assert!(
            (20..220).contains(&threshold),
            "阈值应在 20..220 之间，实际 {threshold}"
        );
    }

    #[test]
    fn flat_region_yields_no_digits() {
        let reader = DigitReader::embedded().unwrap();
        let flat = RgbImage::from_pixel(80, 40, Rgb([30, 30, 30]));
        assert!(
            reader.read_number(&flat, InkMode::Bright).is_none(),
            "纯色区域不应读出数字"
        );
    }

    #[test]
    fn warm_mode_ignores_green_button_background() {
        // 绿色按钮底（亮但不偏红）在暖色模式下必须被判为背景。
        let green = RgbImage::from_pixel(80, 40, Rgb([68, 127, 49]));
        let mask = binarize(&green, InkMode::Warm);
        assert!(
            mask.pixels.iter().all(|on| !on),
            "绿色按钮底不应被当成金色文字"
        );
    }
}
