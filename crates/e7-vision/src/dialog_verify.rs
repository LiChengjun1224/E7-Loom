//! 购买弹窗的内容校验：**图标 → 价格**（纯模板，不含 OCR）。
//!
//! 与 Python 版 `vision/purchase_dialog.py` 的判定优先级一致，但**价格用模板读数字**
//! 而非 OCR（`crate::digits::DigitReader`）。
//!
//! # 与 Python 版的能力差异（有意为之，已在 README 记录）
//!
//! 去掉了「物品**名称**文本」这一道校验。原实现读的是弹窗里的中文物品名
//! （"神秘奖牌"/"圣约书签"），这必须靠 OCR。去掉后：
//! - 主判据仍是**图标模板匹配**（实测置信度 0.87~0.94，远高于 0.78 阈值）；
//! - 价格仍可读（数字模板），用于"买错物品"的二次确认；
//! - 代价是当图标模板失效（例如游戏大改 UI）时，少了一层中文名兜底。
//!
//! 刷新弹窗的文案校验（"消耗 + 天空石/立即更新"）同样依赖 OCR，已移除；
//! 该弹窗的判定改用现成的 `RefreshVerifier` 模板 + 绿色确认按钮检测。

use e7_core::item::ItemKind;
use image::RgbImage;

use crate::dialog::{DialogVerifier, MatchState};
use crate::digits::{DigitReader, DigitReading, InkMode};

/// 购买弹窗在整图中的 ROI 比例（对应 `PURCHASE_DIALOG_ROI_RATIOS`）。
const DIALOG_ROI_RATIOS: (f32, f32, f32, f32) = (0.26, 0.38, 0.80, 0.86);

/// 价格文字在整图中的比例范围。
///
/// **比 Python 版的 (0.42, 0.72) × (0.62, 0.80) 更紧**，原因：
/// Python 用 OCR，其检测器能自己在宽区域里找到文字；我们靠投影切分，
/// 区域一旦放宽就会把**绿色购买按钮的整体高光**也纳入（按钮亮度同样高于 Otsu 阈值），
/// 导致文字与背景粘成一个连通块。实测收紧到下述范围后，
/// 区域内的金色元素只剩「金币图标 + 价格数字」，可用宽高比一刀分开。
const PRICE_ROI_X: (f32, f32) = (0.42, 0.72);
const PRICE_ROI_Y: (f32, f32) = (0.68, 0.74);

/// 一次弹窗校验的结果。
#[derive(Debug, Clone, PartialEq)]
pub struct PurchaseDialogVerification {
    pub status: MatchState,
    /// 得出结论所依据的方法：`icon` / `price` / `none`。
    pub method: &'static str,
}

/// 弹窗 ROI：把整图比例坐标映射到裁剪后的区域。
#[derive(Debug, Clone)]
pub struct DialogRegion {
    pub crop: RgbImage,
    pub x1: u32,
    pub y1: u32,
    pub scale: f32,
    pub full_width: u32,
    pub full_height: u32,
}

impl DialogRegion {
    /// 在 ROI 内按「整图比例」再裁一次（对应 Python 的 `full_ratio_crop`）。
    pub fn full_ratio_crop(&self, x_range: (f32, f32), y_range: (f32, f32)) -> RgbImage {
        let (crop_width, crop_height) = self.crop.dimensions();
        let coord = |full: f32, origin: u32| -> u32 {
            let value = (full - origin as f32) * self.scale;
            if value < 0.0 { 0 } else { value as u32 }
        };
        let x1 = coord(self.full_width as f32 * x_range.0, self.x1).min(crop_width);
        let x2 = coord(self.full_width as f32 * x_range.1, self.x1).min(crop_width);
        let y1 = coord(self.full_height as f32 * y_range.0, self.y1).min(crop_height);
        let y2 = coord(self.full_height as f32 * y_range.1, self.y1).min(crop_height);
        if x2 <= x1 || y2 <= y1 {
            return RgbImage::new(1, 1);
        }
        crop(&self.crop, x1, y1, x2 - x1, y2 - y1)
    }
}

/// 按像素裁剪并夹紧到图像范围内。
fn crop(image: &RgbImage, x: u32, y: u32, width: u32, height: u32) -> RgbImage {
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

/// 提取购买弹窗 ROI；`work_height` 为 `Some` 时把 ROI 归一化到该高度。
pub fn purchase_dialog_region(image: &RgbImage, work_height: Option<f32>) -> Option<DialogRegion> {
    if image.width() == 0 || image.height() == 0 {
        return None;
    }
    let content = crate::shop_signals::geometry_for(image)
        .map(|g| g.content)
        .unwrap_or_else(|| e7_core::layout::ContentRect::full(image.width(), image.height()));
    let (width, height) = (content.width, content.height);
    if width == 0 || height == 0 {
        return None;
    }
    let (rx1, ry1, rx2, ry2) = DIALOG_ROI_RATIOS;
    let x1 = (width as f32 * rx1) as u32;
    let x2 = (width as f32 * rx2) as u32;
    let y1 = (height as f32 * ry1) as u32;
    let y2 = (height as f32 * ry2) as u32;
    if x2 <= x1 || y2 <= y1 {
        return None;
    }
    let mut region = crop(image, content.x + x1, content.y + y1, x2 - x1, y2 - y1);

    let mut scale = 1.0f32;
    if let Some(work_height) = work_height {
        scale = work_height / height as f32;
        if !(0.95..=1.05).contains(&scale) {
            let (crop_width, crop_height) = region.dimensions();
            let target_width = ((crop_width as f32 * scale).round() as u32).max(1);
            let target_height = ((crop_height as f32 * scale).round() as u32).max(1);
            region = image::imageops::resize(
                &region,
                target_width,
                target_height,
                image::imageops::FilterType::Triangle,
            );
        } else {
            scale = 1.0;
        }
    }

    Some(DialogRegion {
        crop: region,
        x1,
        y1,
        scale,
        full_width: width,
        full_height: height,
    })
}

/// 购买弹窗校验器：图标模板 + 数字模板价格。
pub struct DialogVerify {
    digits: DigitReader,
}

impl DialogVerify {
    pub fn embedded() -> Result<Self, String> {
        Ok(Self {
            digits: DigitReader::embedded()?,
        })
    }

    /// 数字模板的画布尺寸（诊断用）。
    pub fn digit_canvas(&self) -> (u32, u32) {
        self.digits.canvas()
    }

    /// 读出弹窗上显示的金币价格（诊断用）。
    pub fn read_price(&self, image: &RgbImage) -> Option<DigitReading> {
        let region = purchase_dialog_region(image, None)?;
        let crop = region.full_ratio_crop(PRICE_ROI_X, PRICE_ROI_Y);
        self.digits.read_number(&crop, InkMode::Warm)
    }

    /// 按 **图标 → 价格** 短路判定。
    pub fn verify_purchase_dialog(
        &self,
        verifier: &DialogVerifier,
        image: &RgbImage,
        item_kind: ItemKind,
        price_check_enabled: bool,
    ) -> PurchaseDialogVerification {
        let icon_state = verifier.verify(image, item_kind).status;
        if icon_state == MatchState::Match {
            return PurchaseDialogVerification {
                status: MatchState::Match,
                method: "icon",
            };
        }
        let negative_method = if icon_state == MatchState::Mismatch {
            "icon"
        } else {
            ""
        };

        if price_check_enabled {
            match self.price_match_state(image, item_kind) {
                MatchState::Match => {
                    return PurchaseDialogVerification {
                        status: MatchState::Match,
                        method: "price",
                    };
                }
                MatchState::Mismatch => {
                    return PurchaseDialogVerification {
                        status: MatchState::Mismatch,
                        method: "price",
                    };
                }
                MatchState::Unknown => {}
            }
        }

        if !negative_method.is_empty() {
            return PurchaseDialogVerification {
                status: MatchState::Mismatch,
                method: negative_method,
            };
        }
        PurchaseDialogVerification {
            status: MatchState::Unknown,
            method: "none",
        }
    }

    /// 弹窗价格是否与目标物品的金币价格一致。
    ///
    /// 三种结果与 Python 版语义一致：
    /// - 读出价格且等于期望值 → `Match`
    /// - 读出价格但不等于期望值 → `Mismatch`（这正是"要买错物品"的信号）
    /// - 读不出价格 → `Unknown`（不猜）
    pub fn price_match_state(&self, image: &RgbImage, item_kind: ItemKind) -> MatchState {
        let Some(expected_cost) = item_kind.gold_cost() else {
            return MatchState::Unknown;
        };
        let Some(reading) = self.read_price(image) else {
            return MatchState::Unknown;
        };
        if reading.value == expected_cost as u64 {
            MatchState::Match
        } else {
            log::debug!(
                "[数字] 价格不匹配: 期望 {expected_cost}，识别到 {} (置信度 {:.3})",
                reading.digits,
                reading.confidence
            );
            MatchState::Mismatch
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_region_requires_a_usable_image() {
        assert!(purchase_dialog_region(&RgbImage::new(1, 1), None).is_none());
    }

    #[test]
    fn embedded_verifier_loads_digit_templates() {
        let verify = DialogVerify::embedded().expect("内置数字模板应能加载");
        let (width, height) = verify.digits.canvas();
        assert!(width >= 8 && height >= 8);
    }
}
