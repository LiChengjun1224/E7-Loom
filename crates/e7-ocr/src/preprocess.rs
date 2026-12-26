//! 图像预处理：缩放 + 归一化，输出 ONNX 需要的 NCHW `f32` 张量。
//!
//! PP-OCR 的 det / rec 两个模型都用同一套归一化：`(v/255 - 0.5) / 0.5`，
//! 通道顺序 RGB。

use image::RgbImage;
use image::imageops::{FilterType, resize};

/// 把图像缩放到 `width × height`，并归一化成 NCHW `f32`（RGB）。
pub fn resize_normalized(image: &RgbImage, width: u32, height: u32) -> Vec<f32> {
    let (width, height) = (width.max(1), height.max(1));
    let resized = if image.width() == width && image.height() == height {
        image.clone()
    } else {
        resize(image, width, height, FilterType::Triangle)
    };

    let plane = (width as usize) * (height as usize);
    let mut out = vec![0.0f32; plane * 3];
    for (index, pixel) in resized.pixels().enumerate() {
        for channel in 0..3 {
            out[channel * plane + index] = (pixel[channel] as f32 / 255.0 - 0.5) / 0.5;
        }
    }
    out
}

/// 等比缩放到指定高度，宽度按比例取整（用于 rec 的单行输入）。
pub fn resize_to_height(image: &RgbImage, height: u32, max_width: u32) -> (Vec<f32>, u32) {
    let (width, src_height) = image.dimensions();
    let target_width = if src_height == 0 {
        max_width
    } else {
        ((height as f32 * width as f32 / src_height as f32).round() as u32)
            .clamp(16, max_width.max(16))
    };
    (resize_normalized(image, target_width, height), target_width)
}

/// 按比例裁剪（左上角为原点，坐标为像素）。
pub fn crop(image: &RgbImage, x: u32, y: u32, width: u32, height: u32) -> RgbImage {
    let (image_width, image_height) = image.dimensions();
    if image_width == 0 || image_height == 0 {
        return RgbImage::new(1, 1);
    }
    let x = x.min(image_width.saturating_sub(1));
    let y = y.min(image_height.saturating_sub(1));
    let width = width.min(image_width - x).max(1);
    let height = height.min(image_height - y).max(1);
    image::imageops::crop_imm(image, x, y, width, height).to_image()
}

/// 按相对比例裁剪（与 Python 版 `full_ratio_crop` 语义一致）。
pub fn crop_ratio(image: &RgbImage, x_range: (f32, f32), y_range: (f32, f32)) -> RgbImage {
    let (width, height) = image.dimensions();
    let x1 = (width as f32 * x_range.0) as u32;
    let x2 = ((width as f32 * x_range.1) as u32).min(width);
    let y1 = (height as f32 * y_range.0) as u32;
    let y2 = ((height as f32 * y_range.1) as u32).min(height);
    if x2 <= x1 || y2 <= y1 {
        return RgbImage::new(1, 1);
    }
    crop(image, x1, y1, x2 - x1, y2 - y1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn normalized_values_are_in_expected_range() {
        let image = RgbImage::from_pixel(2, 2, Rgb([0, 128, 255]));
        let data = resize_normalized(&image, 2, 2);
        assert_eq!(data.len(), 2 * 2 * 3);
        // 0 -> -1, 128 -> ~0, 255 -> 1
        assert!((data[0] + 1.0).abs() < 1e-6);
        assert!(data[4].abs() < 0.01);
        assert!((data[8] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn resize_to_height_keeps_aspect_ratio() {
        let image = RgbImage::from_pixel(200, 100, Rgb([10, 20, 30]));
        let (data, width) = resize_to_height(&image, 48, 320);
        // 200x100 -> 高 48 时宽应为 96
        assert_eq!(width, 96);
        assert_eq!(data.len(), 3 * 96 * 48);
    }

    #[test]
    fn ratio_crop_is_clamped_inside_image() {
        let image = RgbImage::from_pixel(100, 50, Rgb([1, 2, 3]));
        let out = crop_ratio(&image, (0.42, 0.72), (0.62, 0.80));
        assert_eq!(out.dimensions(), (30, 9));
    }
}
