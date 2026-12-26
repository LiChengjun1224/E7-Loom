//! OCR 回放测试：在真实截图夹具上验证 det + rec 链路。
//!
//! 夹具位于仓库的 `tests/fixtures/shop/`（由 `CARGO_MANIFEST_DIR` 相对定位）。
//! 需要运行环境能加载 `onnxruntime.dll`：默认找可执行文件同目录，
//! 也可用 `E7_ORT_DYLIB` 指定。

use std::path::PathBuf;

use e7_ocr::{OcrEngine, numbers_from_text};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/shop")
        .join(name)
}

fn load(name: &str) -> image::RgbImage {
    let path = fixture(name);
    image::open(&path)
        .unwrap_or_else(|e| panic!("无法读取夹具 {}: {e}", path.display()))
        .to_rgb8()
}

/// 环境没有 onnxruntime 时返回 `None`，让用例明确跳过而不是误报失败。
fn engine() -> Option<OcrEngine> {
    match OcrEngine::embedded() {
        Ok(engine) => Some(engine),
        Err(error) => {
            eprintln!("跳过 OCR 回放测试：{error}");
            None
        }
    }
}

#[test]
fn reads_gold_price_from_purchase_dialog_fixture() {
    let Some(engine) = engine() else { return };
    let image = load("purchase_dialog_wrong_item.png");

    let rows = engine.recognize(&image);
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    eprintln!("识别结果: {texts:?}");

    // 该夹具的购买按钮上写着 18,000 金币。
    let numbers = engine.numbers(&image, 0.60, 1000);
    assert!(
        numbers.contains(&18000),
        "未识别出价格 18000，实际识别到: {numbers:?}；文本行: {texts:?}"
    );
    // 中文按钮文字也要能读出来。
    assert!(
        texts.iter().any(|text| text.contains("购买")),
        "未识别出「购买」按钮；文本行: {texts:?}"
    );
}

#[test]
fn reads_refresh_confirm_prompt_from_fixture() {
    let Some(engine) = engine() else { return };
    let image = load("refresh_dialog.png");

    let rows = engine.recognize(&image);
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    eprintln!("识别结果: {texts:?}");

    // 注意：游戏用的是「立即更新」而不是「刷新」，别按字面猜关键词。
    assert!(
        texts.iter().any(|text| text.contains("更新")),
        "未识别出「更新」；文本行: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("消耗")),
        "未识别出「消耗」；文本行: {texts:?}"
    );
}

#[test]
fn reads_shop_rows_with_prices() {
    let Some(engine) = engine() else { return };
    let image = load("shop_empty.png");

    let rows = engine.recognize(&image);
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    eprintln!("识别结果: {texts:?}");

    // 「空商店」指没有目标物品，但货架上仍然有商品与价格。
    assert!(
        texts.iter().any(|text| text.contains("购买")),
        "未识别出商品行的「购买」按钮；文本行: {texts:?}"
    );
    let numbers = engine.numbers(&image, 0.60, 1000);
    assert!(
        !numbers.is_empty(),
        "商店货架应能识别出金币价格；文本行: {texts:?}"
    );
    // 该夹具里出现的价格之一。
    assert!(
        numbers.contains(&29000),
        "未识别出 29,000；实际: {numbers:?}"
    );
}

#[test]
fn numbers_from_text_matches_python_reference_rules() {
    // 与 Python `_numbers_from_text` 的等价性（不依赖模型）。
    assert_eq!(numbers_from_text("18,000"), vec![18000]);
    assert_eq!(numbers_from_text("28,0 00"), vec![28000]);
    assert_eq!(numbers_from_text("18.000"), vec![18000]);
    assert_eq!(numbers_from_text("购买 50"), vec![50]);
}
