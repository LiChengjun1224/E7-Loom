//! 刷新是否真的改变了商店列表的廉价图像证据。
//!
//! 与 Python 版 `automation/refresh_evidence.py` 等价：把列表区域降采样成一个
//! 小灰度指纹，用「指纹变化 + 指纹稳定」两件事判断刷新是否真的发生并结束，
//! 避免只看按钮就重复消耗天空石。

use image::RgbImage;

/// 采样区（相对整帧）：只取商品列表所在的中部区域。
const CROP_TOP: f32 = 0.12;
const CROP_BOTTOM: f32 = 0.88;
const CROP_LEFT: f32 = 0.36;
const CROP_RIGHT: f32 = 0.99;

const SAMPLES_Y: u32 = 32;
const SAMPLES_X: u32 = 48;

/// 指纹「变化」阈值：平均像素差 ≥ 6 视为列表已变。
const CHANGED_THRESHOLD: f32 = 6.0;
/// 指纹「稳定」阈值：平均像素差 ≤ 2 视为列表已静止。
const STABLE_THRESHOLD: f32 = 2.0;

/// 生成列表区域的灰度指纹。
pub fn list_signature(image: &RgbImage) -> Option<Vec<u8>> {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let x1 = (width as f32 * CROP_LEFT) as u32;
    let x2 = ((width as f32 * CROP_RIGHT) as u32).min(width);
    let y1 = (height as f32 * CROP_TOP) as u32;
    let y2 = ((height as f32 * CROP_BOTTOM) as u32).min(height);
    if x2 <= x1 || y2 <= y1 {
        return None;
    }

    let step_x = ((x2 - x1) / SAMPLES_X).max(1);
    let step_y = ((y2 - y1) / SAMPLES_Y).max(1);

    let mut out = Vec::with_capacity((SAMPLES_X * SAMPLES_Y) as usize);
    let mut y = y1;
    while y < y2 {
        let mut x = x1;
        while x < x2 {
            let pixel = image.get_pixel(x, y);
            let mean = (pixel[0] as u32 + pixel[1] as u32 + pixel[2] as u32) / 3;
            out.push(mean as u8);
            x += step_x;
        }
        y += step_y;
    }

    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn mean_abs_diff(previous: &[u8], current: &[u8]) -> Option<f32> {
    if previous.len() != current.len() || previous.is_empty() {
        return None;
    }
    let sum: u64 = previous
        .iter()
        .zip(current.iter())
        .map(|(a, b)| (*a as i32 - *b as i32).unsigned_abs() as u64)
        .sum();
    Some(sum as f32 / previous.len() as f32)
}

/// 列表是否已经变化（尺寸不同一律视为已变化）。
pub fn changed(previous: &[u8], current: &[u8]) -> bool {
    match mean_abs_diff(previous, current) {
        Some(diff) => diff >= CHANGED_THRESHOLD,
        None => true,
    }
}

/// 列表是否已经静止（尺寸不同一律视为不稳定）。
pub fn stable(previous: &[u8], current: &[u8]) -> bool {
    match mean_abs_diff(previous, current) {
        Some(diff) => diff <= STABLE_THRESHOLD,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(fill: u8) -> RgbImage {
        RgbImage::from_pixel(200, 100, image::Rgb([fill, fill, fill]))
    }

    #[test]
    fn identical_frames_are_stable_and_unchanged() {
        let signature = list_signature(&frame(80)).unwrap();
        assert!(!changed(&signature, &signature));
        assert!(stable(&signature, &signature));
    }

    #[test]
    fn clearly_different_frames_are_changed_and_unstable() {
        let before = list_signature(&frame(20)).unwrap();
        let after = list_signature(&frame(200)).unwrap();
        assert!(changed(&before, &after));
        assert!(!stable(&before, &after));
    }

    #[test]
    fn mismatched_sizes_are_treated_as_changed() {
        assert!(changed(&[1, 2, 3], &[1, 2]));
        assert!(!stable(&[1, 2, 3], &[1, 2]));
    }
}
