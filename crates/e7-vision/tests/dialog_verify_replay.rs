//! 购买/刷新弹窗校验的回放测试：验证「图标 → 价格」判定与 Python 版一致。
//!
//! 与旧版的区别：价格改用**数字模板**读取（不再依赖 `onnxruntime.dll`），
//! 因此这些用例**没有"跳过"分支**——模板全部内嵌，任何环境都必须真跑。
//!
//! 已移除的三类用例（对应的能力随 OCR 一起去掉，见 `dialog_verify` 模块文档）：
//! - 刷新弹窗文案识别（"消耗 + 天空石/立即更新"）
//! - 刷新弹窗「确认/确定」文字中心定位
//! - 购买弹窗「物品名称」文本校验

use std::path::PathBuf;

use e7_core::item::ItemKind;
use e7_vision::dialog::DialogVerifier;
use e7_vision::dialog_verify::DialogVerify;
use e7_vision::refresh::RefreshVerifier;

fn load(name: &str) -> image::RgbImage {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/shop")
        .join(name);
    image::open(&path)
        .unwrap_or_else(|e| panic!("无法读取夹具 {}: {e}", path.display()))
        .to_rgb8()
}

fn verify() -> DialogVerify {
    DialogVerify::embedded().expect("内置数字模板应能加载")
}

/// Python 版对这张夹具的判定是 mystic/covenant 双双 MISMATCH。
///
/// 本实现走的是同一条结论、不同路径：图标模板判不出来（UNKNOWN），
/// 由**价格**给出否定结论——弹窗上写的是 18,000，
/// 而神秘奖牌 280,000、圣约书签 184,000，两个都不是。
#[test]
fn purchase_dialog_wrong_item_is_mismatch_for_both_kinds() {
    let verify = verify();
    let verifier = DialogVerifier::embedded().expect("内置模板应能加载");
    let image = load("purchase_dialog_wrong_item.png");

    for kind in [ItemKind::MysticMedal, ItemKind::CovenantBookmark] {
        let result = verify.verify_purchase_dialog(&verifier, &image, kind, true);
        eprintln!("{kind:?} -> {:?} (method={})", result.status, result.method);
        assert_eq!(
            result.status,
            e7_vision::MatchState::Mismatch,
            "{kind:?} 应为 MISMATCH，实际 {:?}",
            result.status
        );
    }
}

/// 关掉价格校验后，纯图标判定在无法确认时应返回 UNKNOWN 而不是硬判 MISMATCH。
#[test]
fn disabling_price_check_falls_back_to_icon_only() {
    let verify = verify();
    let verifier = DialogVerifier::embedded().expect("内置模板应能加载");
    let image = load("purchase_dialog_wrong_item.png");

    let with_price = verify.verify_purchase_dialog(&verifier, &image, ItemKind::MysticMedal, true);
    let without_price =
        verify.verify_purchase_dialog(&verifier, &image, ItemKind::MysticMedal, false);

    eprintln!("with_price={with_price:?} without_price={without_price:?}");
    // 关闭价格校验后，判定依据不应该再是 price。
    assert_ne!(without_price.method, "price");
    // 本夹具图标模板判不出来，因此关掉价格后只能给 UNKNOWN。
    assert_eq!(
        without_price.status,
        e7_vision::MatchState::Unknown,
        "关掉价格校验且图标判不出来时应为 UNKNOWN"
    );
}

/// 弹窗上的价格必须被数字模板读成 18,000（金色字 + 绿色按钮背景）。
#[test]
fn dialog_price_is_read_by_digit_templates() {
    let verify = verify();
    let image = load("purchase_dialog_wrong_item.png");

    let reading = verify.read_price(&image);
    eprintln!("弹窗价格读取: {reading:?}");
    let reading = reading.expect("应能读出弹窗价格");
    assert_eq!(reading.value, 18_000, "实际读到 {}", reading.digits);
}

/// 价格既不等于神秘奖牌也不等于圣约书签，两者都必须判 MISMATCH。
#[test]
fn price_mismatch_for_both_target_items() {
    let verify = verify();
    let image = load("purchase_dialog_wrong_item.png");

    for kind in [ItemKind::MysticMedal, ItemKind::CovenantBookmark] {
        assert_eq!(
            verify.price_match_state(&image, kind),
            e7_vision::MatchState::Mismatch,
            "{kind:?} 的价格判定应为 MISMATCH"
        );
    }
}

/// 刷新校验器（模板）在购买弹窗上不应误判为刷新弹窗。
#[test]
fn refresh_verifier_rejects_purchase_dialog() {
    let verifier = RefreshVerifier::embedded().expect("内置模板应能加载");
    let image = load("purchase_dialog_wrong_item.png");
    assert_ne!(
        verifier.verify(&image).status,
        e7_vision::MatchState::Match,
        "购买弹窗被误判为刷新弹窗"
    );
}

/// 商店左下角的绿色「立即更新」按钮应能被定位，且落点必须在按钮范围内。
///
/// 断言的是**功能要求**，不是与 Python 算法逐像素对齐：
/// Python 用连通域质心（参考值约 (490, 1499)），本实现用「绿色像素最多的连续行段」
/// 的中心，两者在同一按钮上会得到不同的质心，但都落在按钮内——只要点得中，
/// 校准就是有效的。按钮在 1704 高的原图里纵向覆盖约 1453..1626。
#[test]
fn shop_refresh_button_is_located_on_the_button() {
    let image = load("shop_with_mystic.png");
    let point = e7_vision::find_shop_refresh_button(&image);
    eprintln!("商店刷新按钮: {point:?}（Python 参考质心约 (490, 1499)）");
    let (x, y) = point.expect("应能在商店截图上找到刷新按钮");

    assert!(
        (x as i32 - 490).abs() < 30,
        "x 应接近按钮中心 490，实际 {x}"
    );
    assert!(
        (1450..=1630).contains(&(y as i32)),
        "y 应落在按钮纵向范围 1450..1630 内，实际 {y}"
    );
}

/// 购买弹窗上没有商店刷新按钮，不应误报。
#[test]
fn shop_refresh_button_is_not_reported_on_dialogs() {
    let image = load("purchase_dialog_wrong_item.png");
    let point = e7_vision::find_shop_refresh_button(&image);
    eprintln!("购买弹窗上的探测结果: {point:?}");
    assert!(
        point.is_none(),
        "购买弹窗不应被识别出商店刷新按钮，实际 {point:?}"
    );
}
