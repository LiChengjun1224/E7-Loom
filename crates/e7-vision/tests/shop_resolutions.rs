//! 将四张真实商店截图缩放后居中贴到黑底上，独立校验原帧购买坐标。
use std::path::Path;

use e7_core::{item::ItemKind, ports::Detector};
use e7_vision::ScannerDetector;
use image::{RgbImage, imageops};

#[test]
fn shop_recognition_across_resolutions() {
    let detector = ScannerDetector::embedded().unwrap();
    let mut failures = Vec::new();
    // 原图中目标行绿色购买按钮的上下边界，左右边界均为 2390..=2719。
    for (name, expected) in [
        ("shop_empty.png", None),
        ("shop_empty_with_dialogue.png", None),
        (
            "shop_with_covenant.png",
            Some((ItemKind::CovenantBookmark, 375, 494)),
        ),
        (
            "shop_with_mystic.png",
            Some((ItemKind::MysticMedal, 1518, 1637)),
        ),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/shop")
            .join(name);
        let source = image::open(path).unwrap().to_rgb8();
        assert_eq!(source.dimensions(), (2880, 1704));
        // 内容宽高、左右各留白、上下各留白。宽屏同时测试铺满和左右黑边。
        for (w, h, left, top) in [
            (960, 540, 0, 0),
            (1024, 768, 0, 0),
            (1366, 768, 0, 0),
            (3440, 1440, 0, 0),
            (1280, 720, 0, 0),
            (1920, 1080, 0, 0),
            (2560, 1440, 0, 0),
            (3840, 2160, 0, 0),
            (2400, 1080, 0, 0),
            (1920, 1080, 240, 0),
            (1280, 720, 0, 40),
            (1280, 720, 160, 90),
        ] {
            let content = imageops::resize(&source, w, h, imageops::FilterType::Triangle);
            let mut frame = RgbImage::new(w + 2 * left, h + 2 * top);
            imageops::replace(&mut frame, &content, left.into(), top.into());
            let case = format!("{name} {w}x{h} +({left},{top})");
            let signals = detector.page_signals(&frame);
            if signals.screen != Some(true) || signals.rows_ready != Some(true) {
                failures.push(format!(
                    "{case} screen={:?} rows_ready={:?}",
                    signals.screen, signals.rows_ready
                ));
            }
            let scan = detector.scan(&frame);
            match (expected, scan.detections.as_slice()) {
                (None, []) => {}
                (Some((kind, y1, y2)), [hit])
                    if hit.item_kind == kind && hit.decision.is_confirmed() =>
                {
                    let xs = left + 2390 * w / 2880..=left + 2719 * w / 2880;
                    let ys = top + y1 * h / 1704..=top + y2 * h / 1704;
                    let point = hit.buy_point();
                    if !point.is_some_and(|(x, y)| xs.contains(&x) && ys.contains(&y)) {
                        failures.push(format!("{case} buy={point:?} expected {xs:?} × {ys:?}"));
                    }
                }
                (_, hits) => {
                    let actual: Vec<_> = hits
                        .iter()
                        .map(|hit| (hit.item_kind, hit.decision))
                        .collect();
                    failures.push(format!("{case} expected={expected:?} actual={actual:?}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
