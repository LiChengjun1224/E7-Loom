//! 开发工具：对单张截图跑 OCR，输出每行文本与包围盒（JSON）。
//!
//! **这不是运行时组件**。主程序 `e7-shop-bot` 已经完全不含 OCR，
//! 价格改由内嵌数字模板读取（见 `e7-vision::digits`）。
//!
//! 保留它的唯一原因：`scripts/extract_digit_templates.py` 需要 OCR 充当
//! **一次性标注器**——游戏 UI 改版（换字体/改字号）后要重新生成数字模板，
//! 没有它就得靠人工逐个标注字形。
//!
//! 用法:
//!     cargo run -p e7-ocr --bin ocr_dump -- <png路径>
//!
//! 需要能加载 `onnxruntime.dll`（可用 `E7_ORT_DYLIB` 指定路径）。

use std::process::ExitCode;

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("用法: ocr_dump <png路径>");
        return ExitCode::from(2);
    }

    let image = match image::open(&args[1]) {
        Ok(image) => image.to_rgb8(),
        Err(error) => {
            eprintln!("无法读取 {}: {error}", args[1]);
            return ExitCode::FAILURE;
        }
    };

    let engine = match e7_ocr::OcrEngine::embedded() {
        Ok(engine) => engine,
        Err(error) => {
            eprintln!(
                "{error}\n提示: 可用环境变量 {} 指定 onnxruntime.dll 的路径。",
                e7_ocr::runtime::DYLIB_ENV
            );
            return ExitCode::FAILURE;
        }
    };

    let rows = engine.recognize(&image);
    let mut json = String::from("{\n  \"rows\": [\n");
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            json.push_str(",\n");
        }
        json.push_str(&format!(
            "    {{\"text\": \"{}\", \"confidence\": {:.4}, \"x\": {}, \"y\": {}, \"width\": {}, \"height\": {}}}",
            escape(&row.text),
            row.confidence,
            row.x,
            row.y,
            row.width,
            row.height
        ));
    }
    json.push_str("\n  ],\n  \"numbers_over_1000\": [");
    for (index, value) in engine.numbers(&image, 0.60, 1000).iter().enumerate() {
        if index > 0 {
            json.push_str(", ");
        }
        json.push_str(&value.to_string());
    }
    json.push_str("]\n}");
    println!("{json}");
    ExitCode::SUCCESS
}
