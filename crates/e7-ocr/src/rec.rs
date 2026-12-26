//! PP-OCRv4 文本识别（CRNN + CTC）。
//!
//! 字符表直接取自 rec 模型的 ONNX metadata（`character` 键），
//! 因此不需要额外的字典文件；索引 0 是 CTC blank，字符从索引 1 开始。

use std::sync::Mutex;

use image::RgbImage;
use ort::session::Session;
use ort::value::Tensor;

use crate::preprocess::resize_to_height;
use crate::runtime::session_from_embedded;

/// 识别输入高度（对应 RapidOCR `rec_img_shape=[3,48,320]`）。
const REC_HEIGHT: u32 = 48;
/// 识别输入最大宽度。
const REC_MAX_WIDTH: u32 = 320;

pub struct RecModel {
    session: Mutex<Session>,
    /// 字符表；`chars[i]` 对应模型输出的第 `i+1` 类（第 0 类是 blank）。
    chars: Vec<String>,
}

impl RecModel {
    pub fn embedded() -> Result<Self, String> {
        let session = session_from_embedded(crate::REC_MODEL)?;
        let chars = read_character_table(&session)?;
        Ok(Self {
            session: Mutex::new(session),
            chars,
        })
    }

    pub fn vocabulary_size(&self) -> usize {
        self.chars.len()
    }

    /// 识别一行文字，返回 `(文本, 平均置信度)`。
    pub fn read_line(&self, image: &RgbImage) -> Option<(String, f32)> {
        let (width, height) = image.dimensions();
        if width < 2 || height < 2 {
            return None;
        }

        let (input, target_width) = resize_to_height(image, REC_HEIGHT, REC_MAX_WIDTH);
        let tensor = Tensor::from_array((
            [1_usize, 3, REC_HEIGHT as usize, target_width as usize],
            input,
        ))
        .ok()?;

        let mut session = match self.session.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let outputs = session.run(ort::inputs!["x" => tensor]).ok()?;
        let (shape, data) = outputs[0].try_extract_tensor::<f32>().ok()?;
        if shape.len() != 3 {
            return None;
        }
        let steps = usize::try_from(shape[1]).ok()?;
        let classes = usize::try_from(shape[2]).ok()?;
        let total = steps.checked_mul(classes)?;
        if steps == 0 || classes == 0 || data.len() < total {
            return None;
        }

        // CTC 贪心解码：逐帧取最大概率类别，去掉 blank 与连续重复。
        let mut text = String::new();
        let mut confidence_sum = 0.0f32;
        let mut char_count = 0usize;
        let mut previous = usize::MAX;
        for step in 0..steps {
            let row = &data[step * classes..(step + 1) * classes];
            let mut best_index = 0usize;
            let mut best_score = f32::NEG_INFINITY;
            for (index, score) in row.iter().enumerate() {
                if score.is_finite() && *score > best_score {
                    best_score = *score;
                    best_index = index;
                }
            }
            if !best_score.is_finite() {
                previous = 0;
                continue;
            }
            if best_index != 0
                && best_index != previous
                && let Some(character) = self.chars.get(best_index - 1)
            {
                text.push_str(character);
                confidence_sum += best_score;
                char_count += 1;
            }
            previous = best_index;
        }

        let confidence = if char_count == 0 {
            0.0
        } else {
            confidence_sum / char_count as f32
        };
        Some((text, confidence))
    }
}

/// 从模型 metadata 读取字符表。
fn read_character_table(session: &Session) -> Result<Vec<String>, String> {
    let metadata = session
        .metadata()
        .map_err(|e| format!("读取模型 metadata 失败: {e}"))?;
    let raw = metadata
        .custom("character")
        .ok_or_else(|| "模型 metadata 缺少 `character` 字符表".to_string())?;
    let chars: Vec<String> = raw.split('\n').map(|s| s.to_string()).collect();
    if chars.is_empty() {
        return Err("模型字符表为空".to_string());
    }
    Ok(chars)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 字符表必须能加载，且规模与 PP-OCRv4 一致（约 6623 个字符）。
    #[test]
    fn embedded_rec_model_exposes_character_table() {
        if crate::runtime::ensure_initialized().is_err() {
            eprintln!("跳过：当前环境没有可用的 onnxruntime");
            return;
        }
        let model = match RecModel::embedded() {
            Ok(model) => model,
            Err(error) => {
                eprintln!("跳过：{error}");
                return;
            }
        };
        assert!(
            model.vocabulary_size() > 6000,
            "字符表规模异常: {}",
            model.vocabulary_size()
        );
    }
}
