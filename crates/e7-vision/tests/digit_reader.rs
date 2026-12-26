//! 纯模板数字识别的回放测试：在真实夹具上验证价格读得对。
//!
//! 这些用例是"去掉 OCR"之后的价格校验能力的守门人——
//! 只要它们全绿，就说明模板匹配读价格这件事在本项目的真实画面上是可靠的。

use std::path::PathBuf;

use e7_vision::dialog_verify::purchase_dialog_region;
use e7_vision::digits::{DigitReader, InkMode};
use image::RgbImage;
use image::imageops::crop_imm;

fn load(name: &str) -> RgbImage {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/shop")
        .join(name);
    image::open(&path)
        .unwrap_or_else(|e| panic!("无法读取夹具 {}: {e}", path.display()))
        .to_rgb8()
}

/// 购买弹窗里的价格：夹具上是 `18,000`（**金色**字，压在绿色按钮上）。
///
/// 这里必须用 `InkMode::Warm`：绿色按钮整体亮度也高于 Otsu 阈值，
/// 用亮度二值化会把"金币图标 + 价格 + 按钮高光"粘成一个连通块。
#[test]
fn reads_price_from_purchase_dialog() {
    let reader = DigitReader::embedded().expect("内置数字模板应能加载");
    let image = load("purchase_dialog_wrong_item.png");

    let region = purchase_dialog_region(&image, None).expect("应能取到弹窗 ROI");
    let crop = region.full_ratio_crop((0.42, 0.72), (0.68, 0.74));
    let reading = reader.read_number(&crop, InkMode::Warm);
    eprintln!("购买弹窗价格区域读取结果: {reading:?}");

    let reading = reading.expect("应能读出价格");
    assert_eq!(
        reading.value, 18_000,
        "价格应为 18,000，实际 {}",
        reading.digits
    );
    assert!(
        reading.confidence > 0.85,
        "逐位置信度应较高，实际 {:.3}",
        reading.confidence
    );
}

/// 商店货架行里的价格：夹具上是 `29,000`（白色字，黑色底）。
/// 同一套模板要能同时应付两种配色，这正是"二值化后只比形状"的意义。
#[test]
fn reads_price_from_shop_row() {
    let reader = DigitReader::embedded().expect("内置数字模板应能加载");
    let image = load("shop_empty.png");

    // 该价格在整图上的位置约为 (2636, 452) 起、124x42 大小，这里留出余量。
    let crop = crop_imm(&image, 2600, 425, 220, 90).to_image();
    let reading = reader.read_number(&crop, InkMode::Bright);
    eprintln!("商店行价格读取结果: {reading:?}");

    let reading = reading.expect("应能读出价格");
    assert_eq!(
        reading.value, 29_000,
        "价格应为 29,000，实际 {}",
        reading.digits
    );
}

/// 另一张夹具上的 `240,000`，验证千分位逗号被正确跳过而不是当成一位数字。
#[test]
fn comma_is_skipped_not_read_as_digit() {
    let reader = DigitReader::embedded().expect("内置数字模板应能加载");
    let image = load("shop_empty.png");

    let crop = crop_imm(&image, 2580, 750, 230, 90).to_image();
    let reading = reader.read_number(&crop, InkMode::Bright);
    eprintln!("含逗号价格读取结果: {reading:?}");

    let reading = reading.expect("应能读出价格");
    assert_eq!(
        reading.value, 240_000,
        "应读出 240000（逗号跳过），实际 {}",
        reading.digits
    );
}

/// 没有数字的区域必须返回 `None`，不能瞎猜一个价格出来。
#[test]
fn non_numeric_region_yields_none() {
    let reader = DigitReader::embedded().expect("内置数字模板应能加载");
    let image = load("shop_empty.png");

    // 商店列表左侧的图标区，没有文字。
    let crop = crop_imm(&image, 1200, 700, 200, 120).to_image();
    assert!(
        reader.read_number(&crop, InkMode::Bright).is_none(),
        "无文字区域不应读出数字"
    );
}
