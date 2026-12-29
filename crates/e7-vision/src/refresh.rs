use crate::dialog::{
    MatchRegion, MatchState, MatchTemplate, button_region, gold_pixel, green_pixel,
    scaled_templates,
};
use image::imageops::{FilterType, crop_imm, resize};
use image::{Rgb, RgbImage};
use serde::Serialize;

const WORK_HEIGHT: u32 = 720;
const REFERENCE_HEIGHT: f32 = 1704.0;
const PROMPT_PNG: &[u8] = include_bytes!("../assets/refresh_prompt.png");

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RefreshVerification {
    pub status: MatchState,
    pub prompt_score: f32,
    pub confirm_button: Option<(u32, u32)>,
}

pub struct RefreshVerifier {
    prompts: [MatchTemplate; 3],
    stove: [MatchTemplate; 3],
}

impl RefreshVerifier {
    pub fn embedded() -> Result<Self, image::ImageError> {
        Ok(Self {
            // STOVE 的 16:9 弹窗字号和原模板不同，单独匹配完整提示语。
            stove: scaled_templates(
                include_bytes!("../assets/refresh_prompt_stove.png"),
                WORK_HEIGHT as f32 / 457.,
                [1., 0.99, 1.01],
            )?,
            prompts: scaled_templates(
                PROMPT_PNG,
                WORK_HEIGHT as f32 / REFERENCE_HEIGHT,
                [0.96, 1.0, 1.04],
            )?,
        })
    }

    pub fn verify(&self, image: &RgbImage) -> RefreshVerification {
        let unknown = |prompt_score| RefreshVerification {
            status: MatchState::Unknown,
            prompt_score,
            confirm_button: None,
        };
        if image.width() < 320 || image.height() < 240 {
            return unknown(0.0);
        }
        let content = crate::shop_signals::geometry_for(image)
            .map(|g| g.content)
            .unwrap_or_else(|| e7_core::layout::ContentRect::full(image.width(), image.height()));
        if content.width < 320 || content.height < 240 {
            return unknown(0.0);
        }
        let scale = WORK_HEIGHT as f32 / content.height as f32;
        let cropped = crop_imm(image, content.x, content.y, content.width, content.height);
        let work = resize(
            &*cropped,
            ((content.width as f32 * scale).round() as u32).max(1),
            WORK_HEIGHT,
            FilterType::Triangle,
        );
        let blue = button_region(&work, (0.49, 0.72, 0.63, 0.79), 0.10, blue_pixel);
        let gold = button_region(&work, (0.28, 0.49, 0.63, 0.79), 0.10, gold_pixel);
        let (Some(blue), Some(gold)) = (blue, gold) else {
            return unknown(0.0);
        };
        if blue.0 <= gold.0
            || blue.1.abs_diff(gold.1) > WORK_HEIGHT / 28
            || button_region(&work, (0.48, 0.75, 0.63, 0.79), 0.13, green_pixel).is_some()
        {
            return unknown(0.0);
        }

        let x1 = (work.width() as f32 * 0.35) as u32;
        let x2 = (work.width() as f32 * 0.66) as u32;
        let y1 = (WORK_HEIGHT as f32 * 0.39) as u32;
        let y2 = (WORK_HEIGHT as f32 * 0.53) as u32;
        let region = crop_imm(&work, x1, y1, x2 - x1, y2 - y1).to_image();
        let mut prompt_score = 0.0f32;
        let region = MatchRegion::new(&region);
        for template in self.prompts.iter().chain(&self.stove) {
            prompt_score = prompt_score.max(region.locate(template).0);
            if prompt_score >= 0.80 {
                break;
            }
        }
        if prompt_score < 0.80 {
            return unknown(prompt_score);
        }
        RefreshVerification {
            status: MatchState::Match,
            prompt_score,
            confirm_button: Some((
                content.x + (blue.0 as f32 / scale).round() as u32,
                content.y + (blue.1 as f32 / scale).round() as u32,
            )),
        }
    }
}

/// 在刷新弹窗中定位「确认刷新」按钮（蓝色按钮，且与左侧金币按钮同一行）。
///
/// 关键判别：购买弹窗用的是**绿色**确认按钮，因此这里额外要求
/// 绿色按钮区域为空 —— 否则会把购买弹窗误判成刷新弹窗。
/// 返回原图坐标系下的按钮中心点。
pub fn find_confirm_button(image: &RgbImage) -> Option<(u32, u32)> {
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
    let blue = button_region(&work, (0.49, 0.72, 0.63, 0.79), 0.10, blue_pixel)?;
    let gold = button_region(&work, (0.28, 0.49, 0.63, 0.79), 0.10, gold_pixel)?;
    if blue.0 <= gold.0 || blue.1.abs_diff(gold.1) > WORK_HEIGHT / 28 {
        return None;
    }
    // 出现绿色确认按钮说明这是购买弹窗，不是刷新弹窗。
    if button_region(&work, (0.48, 0.75, 0.63, 0.79), 0.13, green_pixel).is_some() {
        return None;
    }
    Some((
        content.x + (blue.0 as f32 / scale).round() as u32,
        content.y + (blue.1 as f32 / scale).round() as u32,
    ))
}

fn blue_pixel(pixel: &Rgb<u8>) -> bool {
    let [r, g, b] = pixel.0;
    b >= 65 && b > r.saturating_add(12) && b > g && g > r
}
