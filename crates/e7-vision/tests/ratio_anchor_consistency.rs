//! 比例锚点与真实截图的**一致性**测试。
//!
//! 背景：动作坐标的兜底值来自 Solunium 的 ADB 版（游戏内 1920x1080 比例）。
//! 这里用仓库里的真实截图验证「比例算出来的点确实落在按钮上」，
//! 而不是只在算术上自洽。
//!
//! 这套断言是**双向契约**：
//! - 改 `e7-core/src/layout.rs` 的比例常量，必须重新验证；
//! - 改 `e7-vision` 里识别 ROI 的边界，也必须重新验证。
//!
//! 两边任何一侧漂移，这些用例都会失败。

use std::path::PathBuf;

use e7_core::layout::{AspectMode, ContentRect, PURCHASE_CONFIRM, REFRESH, REFRESH_CONFIRM};
use e7_core::ports::Detector;

#[test]
fn desktop_shelves_are_distinct_and_dialogs_are_not_shops() {
    let detector = e7_vision::ScannerDetector::embedded().unwrap();
    let mut shelves = Vec::new();
    for name in [
        "shop_with_covenant.png",
        "shop_with_mystic.png",
        "shop_empty.png",
        "shop_empty_with_dialogue.png",
    ] {
        let frame = load(name);
        assert_eq!(detector.page_signals(&frame).screen, Some(true), "{name}");
        shelves.push(detector.shelf(&frame).unwrap());
    }
    assert_ne!(shelves[0], shelves[1]);
    for name in ["purchase_dialog_wrong_item.png", "refresh_dialog.png"] {
        assert_eq!(
            detector.page_signals(&load(name)).screen,
            Some(false),
            "{name}"
        );
    }
    assert_eq!(
        detector
            .page_signals(&image::RgbImage::new(1280, 720))
            .screen,
        Some(false)
    );
}

fn load(name: &str) -> image::RgbImage {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/shop")
        .join(name);
    image::open(&path)
        .unwrap_or_else(|e| panic!("无法读取夹具 {}: {e}", path.display()))
        .to_rgb8()
}

/// 实测按钮的包围盒（原图坐标），用于回答「点得中吗」而不是「差几个像素」。
#[derive(Debug, Clone, Copy)]
struct Box {
    x1: i32,
    x2: i32,
    y1: i32,
    y2: i32,
}

impl Box {
    fn contains(&self, point: (i32, i32)) -> bool {
        (self.x1..=self.x2).contains(&point.0) && (self.y1..=self.y2).contains(&point.1)
    }

    fn center(&self) -> (i32, i32) {
        ((self.x1 + self.x2) / 2, (self.y1 + self.y2) / 2)
    }
}

/// 在给定区域里找某个颜色谓词的像素包围盒（原图坐标）。
fn color_box(
    image: &image::RgbImage,
    x_range: (f32, f32),
    y_range: (f32, f32),
    predicate: impl Fn(u8, u8, u8) -> bool,
) -> Option<Box> {
    let (w, h) = image.dimensions();
    let x1 = (w as f32 * x_range.0) as u32;
    let x2 = (w as f32 * x_range.1) as u32;
    let y1 = (h as f32 * y_range.0) as u32;
    let y2 = (h as f32 * y_range.1) as u32;
    let (mut bx1, mut bx2, mut by1, mut by2) = (u32::MAX, 0u32, u32::MAX, 0u32);
    for y in y1..y2 {
        for x in x1..x2 {
            let pixel = image.get_pixel(x, y);
            if predicate(pixel[0], pixel[1], pixel[2]) {
                bx1 = bx1.min(x);
                bx2 = bx2.max(x);
                by1 = by1.min(y);
                by2 = by2.max(y);
            }
        }
    }
    (bx1 != u32::MAX).then_some(Box {
        x1: bx1 as i32,
        x2: bx2 as i32,
        y1: by1 as i32,
        y2: by2 as i32,
    })
}

fn hue(r: u8, g: u8, b: u8) -> Option<f32> {
    let (r, g, b) = (r as f32, g as f32, b as f32);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if max < 60.0 || delta < max * 0.18 {
        return None;
    }
    Some(if g == max {
        60.0 * (2.0 + (b - r) / delta)
    } else if b == max {
        60.0 * (4.0 + (r - g) / delta)
    } else {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    })
}

fn green(r: u8, g: u8, b: u8) -> bool {
    hue(r, g, b).is_some_and(|h| (70.0..=190.0).contains(&h))
}

fn blue(r: u8, g: u8, b: u8) -> bool {
    let (r, g, b) = (r as i32, g as i32, b as i32);
    b >= 65 && b > r + 12 && b > g && g > r
}

/// 探针：把预测点与实测点都打出来，便于人工核对。
///
/// 跑法：`cargo test -p e7-vision --test ratio_anchor_consistency -- --nocapture`
#[test]
fn probe_ratio_predictions_against_real_screenshots() {
    for name in [
        "shop_with_mystic.png",
        "shop_with_covenant.png",
        "shop_empty.png",
    ] {
        let image = load(name);
        let (w, h) = image.dimensions();
        let stretch = ContentRect::fit(w, h, AspectMode::Stretch).unwrap();
        let letterbox = ContentRect::fit(w, h, AspectMode::Letterbox).unwrap();
        eprintln!(
            "{name} {w}x{h}\n  实测刷新按钮={:?}\n  stretch 预测={:?}\n  letterbox 预测={:?} (内容区 {}x{} @ {},{})",
            e7_vision::find_shop_refresh_button(&image),
            stretch.point(REFRESH),
            letterbox.point(REFRESH),
            letterbox.width,
            letterbox.height,
            letterbox.x,
            letterbox.y,
        );
    }
    for name in ["purchase_dialog_wrong_item.png", "refresh_dialog.png"] {
        let image = load(name);
        let (w, h) = image.dimensions();
        let stretch = ContentRect::fit(w, h, AspectMode::Stretch).unwrap();
        eprintln!(
            "{name} {w}x{h}\n  实测购买确认={:?}\n  实测刷新确认={:?}\n  stretch 购买确认预测={:?} 刷新确认预测={:?}",
            e7_vision::find_purchase_confirm_button(&image),
            e7_vision::find_confirm_button(&image),
            stretch.point(PURCHASE_CONFIRM),
            stretch.point(REFRESH_CONFIRM),
        );
    }
}

/// 商店截图：比例兜底算出的刷新按钮位置，必须**落在按钮内**。
///
/// 判据是「点得中」而不是「差几个像素」——这是兜底路径，实测路径本来就优先。
/// 三张截图的「立即更新」按钮在同一位置（原图中心约 (489, 1561)），
/// 因此实测值也必须彼此一致；`shop_empty.png` 曾被画面上的绿色干扰
/// 从 489 拖到 650，下面那条一致性断言就是防这个回归的。
#[test]
fn refresh_ratio_lands_on_the_real_refresh_button() {
    let mut measured = Vec::new();
    for name in [
        "shop_with_mystic.png",
        "shop_with_covenant.png",
        "shop_empty.png",
    ] {
        let image = load(name);
        let (w, h) = image.dimensions();
        let actual = e7_vision::find_shop_refresh_button(&image)
            .unwrap_or_else(|| panic!("{name}: 应能实测到刷新按钮"));

        // 「立即更新」是深绿色圆角条，纵向约在 0.80..0.96 高度、横向 0..0.35 宽度。
        let button = color_box(&image, (0.0, 0.35), (0.78, 0.98), green)
            .unwrap_or_else(|| panic!("{name}: 找不到绿色刷新按钮的包围盒"));

        let stretch = ContentRect::fit(w, h, AspectMode::Stretch).unwrap();
        let predicted = stretch.point(REFRESH);
        eprintln!(
            "{name}: 预测 {predicted:?} / 实测 {actual:?} / 按钮盒 {:?} 中心 {:?}",
            button,
            button.center()
        );

        assert!(
            button.contains(predicted),
            "{name}: 比例兜底 {predicted:?} 没落在刷新按钮 {:?} 内",
            button
        );
        assert!(
            button.contains((actual.0 as i32, actual.1 as i32)),
            "{name}: 实测点 {actual:?} 没落在刷新按钮 {:?} 内",
            button
        );
        measured.push((name, actual));
    }

    // 三张截图的按钮在同一位置：实测值也必须落在同一个窄带里。
    // 这一条独立于比例锚点——它防的是**定位器本身**被绿色干扰带偏。
    let (_, first) = measured[0];
    for (name, actual) in &measured[1..] {
        assert!(
            (actual.0 as i32 - first.0 as i32).abs() <= 20
                && (actual.1 as i32 - first.1 as i32).abs() <= 20,
            "{name}: 实测 {actual:?} 与 {first:?} 相差过大，定位器可能被绿色干扰带偏"
        );
    }
}

/// 购买弹窗：比例兜底的确认按钮必须落在实测的绿色确认按钮**框内**。
#[test]
fn purchase_confirm_ratio_lands_on_the_real_button() {
    let image = load("purchase_dialog_wrong_item.png");
    let (w, h) = image.dimensions();
    let actual = e7_vision::find_purchase_confirm_button(&image).expect("应能实测到购买确认按钮");
    // 弹窗按钮带：纵向 0.63..0.79 高度，横向 0.44..0.80 宽度。
    let button =
        color_box(&image, (0.44, 0.80), (0.63, 0.80), green).expect("应能找到绿色确认按钮的包围盒");

    let stretch = ContentRect::fit(w, h, AspectMode::Stretch).unwrap();
    let predicted = stretch.point(PURCHASE_CONFIRM);
    eprintln!(
        "购买确认: 预测 {predicted:?} / 实测 {actual:?} / 按钮盒 {:?} 中心 {:?}",
        button,
        button.center()
    );

    assert!(
        button.contains(predicted),
        "购买确认比例兜底 {predicted:?} 没落在按钮 {:?} 内",
        button
    );
    assert!(
        button.contains((actual.0 as i32, actual.1 as i32)),
        "购买确认实测点 {actual:?} 没落在按钮 {:?} 内",
        button
    );
}

/// 刷新弹窗：比例兜底的确认按钮必须落在实测的蓝色确认按钮**框内**。
#[test]
fn refresh_confirm_ratio_lands_on_the_real_button() {
    let image = load("refresh_dialog.png");
    let (w, h) = image.dimensions();
    let actual = e7_vision::find_confirm_button(&image).expect("应能实测到刷新确认按钮");
    let button =
        color_box(&image, (0.44, 0.80), (0.60, 0.80), blue).expect("应能找到蓝色确认按钮的包围盒");

    let stretch = ContentRect::fit(w, h, AspectMode::Stretch).unwrap();
    let predicted = stretch.point(REFRESH_CONFIRM);
    eprintln!(
        "刷新确认: 预测 {predicted:?} / 实测 {actual:?} / 按钮盒 {:?} 中心 {:?}",
        button,
        button.center()
    );

    assert!(
        button.contains(predicted),
        "刷新确认比例兜底 {predicted:?} 没落在按钮 {:?} 内",
        button
    );
    assert!(
        button.contains((actual.0 as i32, actual.1 as i32)),
        "刷新确认实测点 {actual:?} 没落在按钮 {:?} 内",
        button
    );
}

/// 两张弹窗截图上的按钮**互不干扰**：刷新弹窗上没有绿色购买确认按钮，
/// 购买弹窗上也没有蓝色刷新确认按钮。否则「识别 → 比例」这套判据会串台。
#[test]
fn dialogs_do_not_cross_match_confirm_buttons() {
    let purchase = load("purchase_dialog_wrong_item.png");
    assert!(
        e7_vision::find_confirm_button(&purchase).is_none(),
        "购买弹窗被误判出刷新确认按钮"
    );

    let refresh = load("refresh_dialog.png");
    assert!(
        e7_vision::find_purchase_confirm_button(&refresh).is_none(),
        "刷新弹窗被误判出购买确认按钮"
    );
}

/// 取消按钮：由**实测到的**确认按钮横坐标推算，必须落在真正的「取消」按钮上。
///
/// 这条测试守的是一个具体的行为变更：早先取消按钮由**预存的**校准点 ×0.64 推算
/// （校准缺失时直接放弃取消），现在改为跟着当轮实测的确认按钮走，
/// 因此不设坐标也能正确取消。
///
/// 实测数据（2880x1704 的 `purchase_dialog_wrong_item.png`）：
/// 确认按钮实测 (1685, 1207) → 推算取消 x = 1078；
/// 「取消」按钮的暖色像素包围盒是 x 859..1304、y 1142..1277，中心 (1081, 1209)。
/// 推算值与实测中心相差 3px。
#[test]
fn cancel_button_is_derived_from_the_measured_confirm_button() {
    let image = load("purchase_dialog_wrong_item.png");
    let confirm = e7_vision::find_purchase_confirm_button(&image).expect("应能实测到购买确认按钮");
    let cancel = e7_core::layout::cancel_point((confirm.0 as i32, confirm.1 as i32));

    // 「取消」是暖色（棕→金渐变）圆角按钮，背景是冷色深蓝。
    //
    // 注意判据要**宽松**：按钮上半部是深棕、下半部才是金色，
    // 只按「金色」筛会只框住下面那条渐变（实测 y 1224..1277），
    // 于是按钮的真实上沿被漏掉、中心被压低 40px。
    let warm = |r: u8, g: u8, b: u8| {
        let (r, g, b) = (r as i32, g as i32, b as i32);
        r > 35 && r > b + 6 && g >= b - 4
    };
    // 只看弹窗按钮那一行，避开标题栏与背景的暖色装饰。
    let button = color_box(&image, (0.24, 0.47), (0.62, 0.80), warm)
        .expect("应能找到暖色「取消」按钮的包围盒");
    eprintln!(
        "取消按钮: 确认实测 {confirm:?} → 推算 {cancel:?} / 按钮盒 {button:?} 中心 {:?}",
        button.center()
    );

    assert!(
        button.contains(cancel),
        "推算的取消点 {cancel:?} 没落在「取消」按钮 {button:?} 内"
    );
    // 推算值与按钮中心不应差太远（留 60px 余量，按钮半宽约 220px、半高约 68px）。
    let center = button.center();
    assert!(
        (cancel.0 - center.0).abs() <= 60 && (cancel.1 - center.1).abs() <= 60,
        "推算的取消点 {cancel:?} 偏离按钮中心 {center:?} 过多"
    );
    // 取消必须在确认左侧（弹窗里「取消 | 确认」的左右顺序）。
    assert!(cancel.0 < confirm.0 as i32, "取消按钮应在确认按钮左侧");
}
