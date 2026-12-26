//! ONNX 中文 OCR（PaddleOCR PP-OCRv4 det + rec）。
//!
//! # 模型
//!
//! `assets/models/` 下的两个 ONNX 模型来自 PaddleOCR PP-OCRv4（Apache-2.0），
//! 通过 `include_bytes!` 编进二进制，因此运行时不依赖外部模型文件。
//! 字符表直接读自 rec 模型的 metadata，无需额外字典。
//!
//! # 与 Python 版（rapidocr-onnxruntime）的差异
//!
//! - **不做方向分类**（`cls` 模型）：游戏 UI 文字永远是正立的，
//!   省掉一个 572 KB 模型和一次推理；
//! - **检测后处理简化**：用行/列投影替代 `findContours` + 最小外接矩形 + unclip，
//!   详见 [`det`] 模块文档。

pub mod det;
pub mod preprocess;
pub mod rec;
pub mod runtime;

use image::RgbImage;

use det::DetModel;
use rec::RecModel;

/// 内嵌的检测模型（PP-OCRv4 det，约 4.6 MB）。
pub const DET_MODEL: &[u8] = include_bytes!("../assets/models/ch_PP-OCRv4_det_infer.onnx");
/// 内嵌的识别模型（PP-OCRv4 rec，约 11 MB）。
pub const REC_MODEL: &[u8] = include_bytes!("../assets/models/ch_PP-OCRv4_rec_infer.onnx");

/// 一行识别结果（原图坐标系）。
#[derive(Debug, Clone, PartialEq)]
pub struct OcrRow {
    pub text: String,
    pub confidence: f32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// det + rec 组合引擎。
pub struct OcrEngine {
    det: DetModel,
    rec: RecModel,
}

impl OcrEngine {
    /// 加载内嵌模型。需要运行环境能加载 `onnxruntime.dll`
    /// （见 [`runtime::ensure_initialized`]）。
    pub fn embedded() -> Result<Self, String> {
        Ok(Self {
            det: DetModel::embedded()?,
            rec: RecModel::embedded()?,
        })
    }

    /// 运行环境是否具备 OCR 能力（用于启动前判断，避免直接 panic）。
    ///
    /// 对整张图做「检测 + 识别」，返回按阅读顺序排列的文本行。
    pub fn recognize(&self, image: &RgbImage) -> Vec<OcrRow> {
        let boxes = self.det.detect(image);
        let mut rows = Vec::with_capacity(boxes.len());
        for text_box in boxes {
            // 外扩 2px：DB 输出的框常常贴得比较紧，不扩容易切掉笔画边缘。
            let padded = text_box.padded(image, 2);
            let piece = preprocess::crop(image, padded.x, padded.y, padded.width, padded.height);
            let Some((text, confidence)) = self.rec.read_line(&piece) else {
                continue;
            };
            if text.is_empty() {
                continue;
            }
            rows.push(OcrRow {
                text,
                confidence,
                x: padded.x,
                y: padded.y,
                width: padded.width,
                height: padded.height,
            });
        }
        rows
    }

    /// 识别图中所有「不小于 `min_value`」的数字。
    ///
    /// 与 Python 版 `_numbers_from_text` 语义一致：先按
    /// `\d[\d,.\s]*` 抠出候选片段，再剥掉非数字字符转成整数。
    pub fn numbers(&self, image: &RgbImage, min_confidence: f32, min_value: u64) -> Vec<u64> {
        let mut values = Vec::new();
        for row in self.recognize(image) {
            if row.confidence < min_confidence {
                continue;
            }
            for value in numbers_from_text(&row.text) {
                if value >= min_value {
                    values.push(value);
                }
            }
        }
        values
    }

    /// 图中是否存在包含 `needle` 的文本（忽略空白字符）。
    pub fn contains(&self, image: &RgbImage, needle: &str, min_confidence: f32) -> bool {
        let needle: String = needle.chars().filter(|c| !c.is_whitespace()).collect();
        if needle.is_empty() {
            return false;
        }
        self.recognize(image)
            .iter()
            .any(|row| row.confidence >= min_confidence && compact(&row.text).contains(&needle))
    }
}

/// 去掉所有空白字符（与 Python 版 `_compact_text` 一致）。
pub fn compact(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// 从一段文本里抽出所有整数（与 Python 版 `_numbers_from_text` 一致）。
///
/// 规则：候选片段以数字开头，随后可以跟着数字、逗号、句点或空白；
/// 例如 `"18,000"` / `"18.000"` / `"18 000"` 都会被解析成 `18000`。
pub fn numbers_from_text(text: &str) -> Vec<u64> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if !chars[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        while index < chars.len()
            && (chars[index].is_ascii_digit()
                || chars[index] == ','
                || chars[index] == '.'
                || chars[index].is_whitespace())
        {
            index += 1;
        }
        let digits: String = chars[start..index]
            .iter()
            .filter(|c| c.is_ascii_digit())
            .collect();
        if digits.is_empty() {
            continue;
        }
        if let Ok(value) = digits.parse::<u64>() {
            out.push(value);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numbers_like_python_reference() {
        assert_eq!(numbers_from_text("18,000"), vec![18000]);
        assert_eq!(numbers_from_text("18.000"), vec![18000]);
        assert_eq!(numbers_from_text("18 000"), vec![18000]);
        assert_eq!(numbers_from_text("280,000 金币"), vec![280000]);
        assert_eq!(numbers_from_text("购买"), Vec::<u64>::new());
        assert_eq!(numbers_from_text("价格: 1,112,000"), vec![1112000]);
    }

    #[test]
    fn compact_strips_whitespace() {
        assert_eq!(compact("神秘 奖牌"), "神秘奖牌");
        assert_eq!(compact(" 誓约书签 "), "誓约书签");
    }
}
