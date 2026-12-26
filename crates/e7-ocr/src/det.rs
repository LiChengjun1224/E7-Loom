//! PP-OCRv4 文本检测（DB 算法）。
//!
//! 与原版 RapidOCR 的差异（有意简化，已用 Python 参考实现逐帧核对）：
//! - 不做 `unclip`（多边形外扩）与最小外接旋转矩形，直接使用轴对齐包围盒 ——
//!   游戏 UI 的文字都是水平排布的；
//! - 不做轮廓查找（`findContours`），改用「行投影 + 列投影」切分文本行与词块 ——
//!   在 DB 输出的连通区域上等价，且不需要引入图像处理库。

use std::sync::Mutex;

use image::RgbImage;
use ort::session::Session;
use ort::value::Tensor;

use crate::preprocess::resize_normalized;
use crate::runtime::session_from_embedded;

/// 短边不小于该值（对应 RapidOCR `limit_side_len=736, limit_type=min`）。
const LIMIT_SIDE_LEN: u32 = 736;
/// 长边上限。
///
/// 与 RapidOCR 的 `limit_type=min` 不同：它只保证短边不小于 736，**不对大图降采样**，
/// 于是 2880×1704 的整图会让 det 在 2880×1728 上推理（实测单次 3.4s）。
/// 游戏 UI 的文字相对画面很大，长边降到 1600 仍能稳定检出，
/// 而 det 的像素量降到约 1/3。
const MAX_SIDE_LEN: u32 = 1600;
/// 二值化阈值（对应 `thresh`）。
const THRESH_DEFAULT: f32 = 0.3;
/// 文本框平均置信度下限（对应 `box_thresh`）。
const BOX_THRESH_DEFAULT: f32 = 0.5;
/// 列投影合并间距：小于该像素数的空隙视为同一个词块。
const COL_GAP_MERGE: u32 = 6;
/// 行投影合并间距。
const ROW_GAP_MERGE: u32 = 4;

/// 轴对齐文本框（原图坐标系）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextBox {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub score: f32,
}

impl TextBox {
    /// 适当外扩，避免识别时把文字边缘裁掉。
    pub fn padded(self, image: &RgbImage, pad: u32) -> TextBox {
        let (image_width, image_height) = image.dimensions();
        let x = self.x.saturating_sub(pad);
        let y = self.y.saturating_sub(pad);
        let right = (self.x + self.width + pad).min(image_width);
        let bottom = (self.y + self.height + pad).min(image_height);
        TextBox {
            x,
            y,
            width: right.saturating_sub(x).max(1),
            height: bottom.saturating_sub(y).max(1),
            score: self.score,
        }
    }
}

pub struct DetModel {
    session: Mutex<Session>,
    thresh: f32,
    box_thresh: f32,
}

impl DetModel {
    pub fn embedded() -> Result<Self, String> {
        Ok(Self {
            session: Mutex::new(session_from_embedded(crate::DET_MODEL)?),
            thresh: THRESH_DEFAULT,
            box_thresh: BOX_THRESH_DEFAULT,
        })
    }

    /// 检测文本框，返回原图坐标系的轴对齐包围盒。
    pub fn detect(&self, image: &RgbImage) -> Vec<TextBox> {
        let (image_width, image_height) = image.dimensions();
        if image_width < 8 || image_height < 8 {
            return Vec::new();
        }

        let (work_width, work_height, scale_x, scale_y) = work_shape(image_width, image_height);
        let input = resize_normalized(image, work_width, work_height);
        let tensor = match Tensor::from_array((
            [1_usize, 3, work_height as usize, work_width as usize],
            input,
        )) {
            Ok(tensor) => tensor,
            Err(error) => {
                log::error!("[OCR] 检测输入张量构造失败: {error}");
                return Vec::new();
            }
        };

        let mut session = match self.session.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let outputs = match session.run(ort::inputs!["x" => tensor]) {
            Ok(outputs) => outputs,
            Err(error) => {
                log::error!("[OCR] 检测推理失败: {error}");
                return Vec::new();
            }
        };
        let (shape, data) = match outputs[0].try_extract_tensor::<f32>() {
            Ok(extracted) => extracted,
            Err(error) => {
                log::error!("[OCR] 检测输出解析失败: {error}");
                return Vec::new();
            }
        };
        if shape.len() != 4 {
            log::error!("[OCR] 检测输出维度异常: {shape:?}");
            return Vec::new();
        }
        let (Ok(map_height), Ok(map_width)) = (u32::try_from(shape[2]), u32::try_from(shape[3]))
        else {
            return Vec::new();
        };
        let Some(total) = (map_height as usize).checked_mul(map_width as usize) else {
            return Vec::new();
        };
        if map_height == 0 || map_width == 0 || data.len() < total {
            return Vec::new();
        }

        let binary: Vec<bool> = data[..total]
            .iter()
            .map(|value| *value > self.thresh)
            .collect();

        let rows = project_bands(&binary, map_width, map_height, true, ROW_GAP_MERGE);
        let mut boxes = Vec::new();
        for (y1, y2) in rows {
            let cols = project_bands_in_row(&binary, map_width, y1, y2, COL_GAP_MERGE);
            for (x1, x2) in cols {
                if x2 - x1 < 3 || y2 - y1 < 3 {
                    continue;
                }
                let score = mean_score(&binary, data, map_width, x1, y1, x2, y2);
                if score < self.box_thresh {
                    continue;
                }
                // 概率图坐标 -> 原图坐标
                let box_x = (x1 as f32 / scale_x) as u32;
                let box_y = (y1 as f32 / scale_y) as u32;
                let right = ((x2 as f32 / scale_x).ceil() as u32).min(image_width);
                let bottom = ((y2 as f32 / scale_y).ceil() as u32).min(image_height);
                boxes.push(TextBox {
                    x: box_x.min(image_width.saturating_sub(1)),
                    y: box_y.min(image_height.saturating_sub(1)),
                    width: right.saturating_sub(box_x).max(1),
                    height: bottom.saturating_sub(box_y).max(1),
                    score,
                });
            }
        }

        // 从上到下、从左到右，便于调用方按阅读顺序处理。
        boxes.sort_by(|a, b| a.y.cmp(&b.y).then(a.x.cmp(&b.x)));
        boxes
    }
}

/// 计算检测时的工作尺寸。
///
/// 两条约束：短边不小于 `LIMIT_SIDE_LEN`（保证小图里的文字够大能被检出），
/// 长边不超过 `MAX_SIDE_LEN`（避免大图上做无谓的全分辨率推理）；
/// 最终各边取 32 的倍数（det 网络要求）。
fn work_shape(width: u32, height: u32) -> (u32, u32, f32, f32) {
    let short_side = width.min(height);
    let long_side = width.max(height);
    let mut scale = if short_side < LIMIT_SIDE_LEN {
        LIMIT_SIDE_LEN as f32 / short_side as f32
    } else {
        1.0
    };
    if long_side as f32 * scale > MAX_SIDE_LEN as f32 {
        scale = MAX_SIDE_LEN as f32 / long_side as f32;
    }
    let target_width = round_up_32((width as f32 * scale).round() as u32).max(32);
    let target_height = round_up_32((height as f32 * scale).round() as u32).max(32);
    (
        target_width,
        target_height,
        target_width as f32 / width as f32,
        target_height as f32 / height as f32,
    )
}

fn round_up_32(value: u32) -> u32 {
    value.div_ceil(32) * 32
}

/// 在整张二值图上按行（`vertical=true`）或列投影切分区间。
fn project_bands(
    binary: &[bool],
    width: u32,
    height: u32,
    vertical: bool,
    gap_merge: u32,
) -> Vec<(u32, u32)> {
    let length = if vertical { height } else { width };
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut start: Option<u32> = None;
    for index in 0..length {
        let hit = if vertical {
            (0..width).any(|x| binary[(index * width + x) as usize])
        } else {
            (0..height).any(|y| binary[(y * width + index) as usize])
        };
        match (hit, start) {
            (true, None) => start = Some(index),
            (false, Some(from)) => {
                runs.push((from, index));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        runs.push((from, length));
    }
    merge_runs(runs, gap_merge)
}

/// 在指定行区间内按列投影切分词块。
fn project_bands_in_row(
    binary: &[bool],
    width: u32,
    y1: u32,
    y2: u32,
    gap_merge: u32,
) -> Vec<(u32, u32)> {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut start: Option<u32> = None;
    for x in 0..width {
        let hit = (y1..y2).any(|y| binary[(y * width + x) as usize]);
        match (hit, start) {
            (true, None) => start = Some(x),
            (false, Some(from)) => {
                runs.push((from, x));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        runs.push((from, width));
    }
    merge_runs(runs, gap_merge)
}

/// 合并间距很小的相邻区间（字符之间的空隙不该把同一个词切开）。
fn merge_runs(runs: Vec<(u32, u32)>, gap_merge: u32) -> Vec<(u32, u32)> {
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(runs.len());
    for (from, to) in runs {
        match merged.last_mut() {
            Some(last) if from.saturating_sub(last.1) <= gap_merge => last.1 = to,
            _ => merged.push((from, to)),
        }
    }
    merged
}

fn mean_score(
    binary: &[bool],
    probabilities: &[f32],
    width: u32,
    x1: u32,
    y1: u32,
    x2: u32,
    y2: u32,
) -> f32 {
    let mut sum = 0.0f32;
    let mut count = 0u32;
    for y in y1..y2 {
        for x in x1..x2 {
            let index = (y * width + x) as usize;
            if binary[index] {
                sum += probabilities[index];
                count += 1;
            }
        }
    }
    if count == 0 { 0.0 } else { sum / count as f32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_images_are_capped_on_the_long_side() {
        // 2880x1704 的整图：短边已达标，但长边要封顶到 1600。
        let (width, height, sx, _sy) = work_shape(2880, 1704);
        assert_eq!(width, 1600);
        assert!(height <= 1024, "长边封顶后短边应显著变小，实际 {height}");
        assert!(sx < 1.0, "应发生降采样");
    }

    #[test]
    fn small_crops_are_upscaled_so_short_side_reaches_the_limit() {
        // 365x129 的价格裁剪区：短边不足 736，需要放大（但受长边上限约束）。
        let (width, height, _, _) = work_shape(365, 129);
        assert!(width >= height);
        assert_eq!(width, 1600, "受长边上限约束后宽度应为 1600");
    }

    #[test]
    fn dimensions_are_multiples_of_32() {
        for (width, height) in [(2880, 1704), (365, 129), (100, 100), (1920, 1080)] {
            let (work_width, work_height, _, _) = work_shape(width, height);
            assert_eq!(work_width % 32, 0, "{width}x{height} -> {work_width}");
            assert_eq!(work_height % 32, 0, "{width}x{height} -> {work_height}");
        }
    }
}
