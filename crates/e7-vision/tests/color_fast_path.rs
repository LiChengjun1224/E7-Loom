//! 颜色快路径的**真实截图**回归：`shop.holy` / `shop.mystery` 行颜色规则
//! 必须先于模板搜索命中，并且给出的购买入口真的落在按钮上。
//!
//! 素材是仓库里的 2880x1704 截图（`tests/fixtures/shop/*.png`），
//! 与 `ratio_anchor_consistency` 用同一批夹具。

use std::path::PathBuf;

use e7_core::detection::{Decision, EvidenceKind};
use e7_core::item::ItemKind;
use e7_core::ports::Detector;

fn load(name: &str) -> image::RgbImage {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/shop")
        .join(name);
    image::open(&path)
        .unwrap_or_else(|e| panic!("无法读取夹具 {}: {e}", path.display()))
        .to_rgb8()
}

/// 买按钮的绿色包围盒（实测，行号按截图里从下往上数）。
fn buy_button_box(name: &str) -> (i32, i32, i32, i32) {
    match name {
        // 神秘奖牌在最下面一行。
        "shop_with_mystic.png" => (2390, 2719, 1518, 1637),
        _ => panic!("未标定 {name} 的按钮盒"),
    }
}

#[test]
fn color_rule_fast_path_finds_the_mystic_medal() {
    let image = load("shop_with_mystic.png");
    let detector = e7_vision::vision::ScannerDetector::embedded().expect("模板应能加载");
    let outcome = detector.scan(&image);

    assert_eq!(
        outcome.detections.len(),
        1,
        "颜色快路径应只给出一件商品: {:?}",
        outcome.detections
    );
    let detection = &outcome.detections[0];
    assert_eq!(detection.item_kind, ItemKind::MysticMedal);
    assert_eq!(detection.decision, Decision::Confirmed);
    assert!(
        detection
            .evidences
            .iter()
            .any(|evidence| evidence.kind == EvidenceKind::RowColorRule),
        "这条候选必须来自颜色规则而不是模板: {:?}",
        detection.evidences
    );

    let (x1, x2, y1, y2) = buy_button_box("shop_with_mystic.png");
    let (bx, by) = detection.buy_point().expect("快路径必须给出购买入口");
    assert!(
        (x1..=x2).contains(&(bx as i32)) && (y1..=y2).contains(&(by as i32)),
        "购买入口 ({bx},{by}) 没落在按钮盒 ({x1}..{x2}, {y1}..{y2}) 内"
    );
}

#[test]
fn shared_frames_keep_evidence_immutable_and_never_reuse_stale_detections() {
    let mystic = load("shop_with_mystic.png");
    let empty = load("shop_empty.png");
    let covenant = load("shop_with_covenant.png");
    let mut detector = e7_vision::ScannerDetector::embedded().unwrap();
    let held = detector.scan_shared(&mystic);
    let original = held.detections.clone();
    assert!(std::sync::Arc::ptr_eq(
        &held,
        &detector.scan_shared(&mystic)
    ));
    for image in [&empty, &covenant, &mystic, &empty, &mystic] {
        let result = detector.scan_shared(image);
        let fresh = e7_vision::ScannerDetector::embedded()
            .unwrap()
            .diagnose_frame(image)
            .1;
        assert_eq!(result.detections, fresh.detections);
        assert_eq!(result.best_score.to_bits(), fresh.best_score.to_bits());
        assert_eq!(result.reliable_empty, fresh.reliable_empty);
        assert_eq!(result.frame_decision, fresh.frame_decision);
        assert_eq!(held.detections, original);
    }
    assert_eq!(detector.cache_stats(), (1, 6));
}

#[test]
fn color_rule_fast_path_is_skipped_on_an_empty_page() {
    let image = load("shop_empty.png");
    let detector = e7_vision::vision::ScannerDetector::embedded().expect("模板应能加载");
    let outcome = detector.scan(&image);
    assert!(
        outcome.detections.is_empty(),
        "空页不该有候选（快路径也不该误命中）: {:?}",
        outcome.detections
    );
}

/// 不变量：模板路径与颜色快路径必须指向**同一个按钮**。
///
/// 守的是坐标系一致性。模板路径的检测框是 **ROI 内坐标**，而按钮带的
/// y 原点是**内容区顶部**，两者相差 ROI 起点 `y1`（= `content_top + 2%*高度`）。
/// 早先这里漏加 `y1`，购买入口整体偏了约 `y1`；而 `find_buy_button` 的容差
/// 是 `0.045*高度`（≈30 工作像素），恰好把这条偏移蒙住了——
/// 所以单路径断言（“落在按钮盒里”）能过，只有跨路径一致性才能把它暴露。
#[test]
fn both_paths_point_at_the_same_buy_button() {
    let image = load("shop_with_mystic.png");
    let fast = e7_vision::vision::ScannerDetector::embedded()
        .expect("模板应能加载")
        .scan(&image);
    let template = e7_vision::vision::IconScanner::embedded()
        .expect("模板应能加载")
        .scan(&image);

    let fast_point = fast
        .detections
        .first()
        .and_then(|detection| detection.buy_point())
        .expect("颜色快路径应给出购买入口");
    let template_point = template
        .detections
        .iter()
        .find(|detection| detection.decision.is_confirmed())
        .and_then(|detection| detection.buy_point())
        .expect("模板路径应给出购买入口");

    let dx = fast_point.0 as i32 - template_point.0 as i32;
    let dy = fast_point.1 as i32 - template_point.1 as i32;
    // 两条路径的 ROI/按钮带取整方式不同，允许十几像素的差异；
    // 但绝不能是「漏掉 ROI 起点」那种系统性偏移（约 65 原图像素）。
    assert!(
        dx.abs() <= 24 && dy.abs() <= 24,
        "两条路径的购买入口不一致: 快路径 {fast_point:?} vs 模板 {template_point:?}（差 {dx},{dy}）"
    );
}

/// 模板路径不能因为快路径存在而被削弱：同一帧上两条路径给出的结论应一致。
#[test]
fn template_path_still_finds_the_same_item() {
    let image = load("shop_with_mystic.png");
    let scanner = e7_vision::vision::IconScanner::embedded().expect("模板应能加载");
    let scan = scanner.scan(&image);
    let confirmed: Vec<_> = scan
        .detections
        .iter()
        .filter(|detection| detection.decision.is_confirmed())
        .collect();
    assert_eq!(confirmed.len(), 1, "模板路径应仍能定位奖牌: {confirmed:?}");
    assert_eq!(confirmed[0].item_kind, ItemKind::MysticMedal);
    let (bx, by) = confirmed[0].buy_point().expect("模板路径应定位购买按钮");
    assert!((2390..=2719).contains(&(bx as i32)) && (1518..=1637).contains(&(by as i32)));
}

#[test]
fn both_shop_positions_have_four_ready_rows() {
    let detector = e7_vision::vision::ScannerDetector::embedded().unwrap();
    for name in [
        "shop_empty.png",
        "shop_empty_with_dialogue.png",
        "shop_with_covenant.png",
        "shop_with_mystic.png",
    ] {
        let image = load(name);
        assert_eq!(
            detector.page_signals(&image).rows_ready,
            Some(true),
            "{name}"
        );
    }
    assert_eq!(
        detector
            .page_signals(&load("refresh_dialog.png"))
            .rows_ready,
        Some(false)
    );
}

#[test]
fn recheck_can_recover_a_different_kind_from_templates() {
    let detector = e7_vision::vision::ScannerDetector::embedded().unwrap();
    let mut scan = detector.scan(&load("shop_with_covenant.png"));
    assert_eq!(scan.detections[0].item_kind, ItemKind::CovenantBookmark);
    // 模拟快路径只交回已禁用的圣约，让模板从真实图里补出神秘。
    detector.complete_scan(&load("shop_with_mystic.png"), &mut scan);
    assert!(
        scan.confirmed()
            .any(|hit| hit.item_kind == ItemKind::MysticMedal)
    );
}
