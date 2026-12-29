//! 离线商店。真实货架和识别器，输入只改变下一次截图，绝不接触游戏窗口。
use e7_core::{
    Actions, AutomationRunner, BotConfig, Capture, CaptureError, Detector, ItemKind, RunnerEvent,
};
use e7_vision::ScannerDetector;
use image::{RgbImage, imageops};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Offer,
    Dialog,
    Sold,
    Bottom,
    Refresh,
}
#[derive(Clone)]
struct Shop(Arc<Mutex<Page>>);
struct Frames {
    shop: Shop,
    offer: RgbImage,
    sold: RgbImage,
    bottom: RgbImage,
    refresh: RgbImage,
    transition: RgbImage,
    waiting: u32,
}
impl Capture for Frames {
    fn grab(&mut self) -> Result<RgbImage, CaptureError> {
        self.grab_reusing(&mut None)
    }
    fn grab_reusing(&mut self, previous: &mut Option<RgbImage>) -> Result<RgbImage, CaptureError> {
        let source = match *self.shop.0.lock().unwrap() {
            Page::Offer | Page::Dialog => &self.offer,
            Page::Sold => &self.sold,
            Page::Bottom => {
                self.waiting = 0;
                &self.bottom
            }
            Page::Refresh => {
                self.waiting += 1;
                // 模拟入口点击后前两帧遮罩已出现但文字还未绘制。
                if self.waiting <= 2 {
                    &self.transition
                } else {
                    &self.refresh
                }
            }
        };
        let mut frame = previous.take().unwrap_or_default();
        frame.clone_from(source);
        Ok(frame)
    }
}
impl Actions for Shop {
    fn activate_window(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn window_size(&self) -> Option<(u32, u32)> {
        Some((1280, 757))
    }
    fn sleep_ms(&mut self, _: u64) {}
    fn click(&mut self, x: i32, y: i32) -> Result<(), String> {
        let mut page = self.0.lock().unwrap();
        *page = match *page {
            Page::Offer if (1050..1220).contains(&x) && (160..230).contains(&y) => Page::Dialog,
            Page::Dialog if (x, y) == (600, 500) => Page::Sold,
            Page::Bottom if (x, y) == (120, 650) => Page::Refresh,
            Page::Refresh if (x, y) == (700, 500) => Page::Offer,
            _ => panic!("意外点击 {page:?} ({x},{y})"),
        };
        Ok(())
    }
    fn drag(&mut self, _: (i32, i32), _: (i32, i32), _: u32) -> Result<(), String> {
        let mut page = self.0.lock().unwrap();
        assert_eq!(*page, Page::Sold);
        *page = Page::Bottom;
        Ok(())
    }
    fn refresh_point(&self) -> Option<(i32, i32)> {
        Some((120, 650))
    }
    fn refresh_confirm_point(&self) -> Option<(i32, i32)> {
        Some((700, 500))
    }
    fn purchase_confirm_point(&self) -> Option<(i32, i32)> {
        Some((600, 500))
    }
    fn scroll_start(&self) -> Option<(i32, i32)> {
        Some((800, 600))
    }
    fn scroll_end(&self) -> Option<(i32, i32)> {
        Some((800, 100))
    }
    fn purchase_dialog_open(&self, _: &RgbImage) -> bool {
        *self.0.lock().unwrap() == Page::Dialog
    }
    fn refresh_dialog_open(&self, image: &RgbImage) -> bool {
        e7_vision::find_confirm_button(image).is_some()
    }
    fn refresh_dialog_ready(&self, image: &RgbImage) -> bool {
        static VERIFIER: std::sync::OnceLock<e7_vision::RefreshVerifier> =
            std::sync::OnceLock::new();
        VERIFIER
            .get_or_init(|| e7_vision::RefreshVerifier::embedded().unwrap())
            .verify(image)
            .status
            == e7_vision::MatchState::Match
    }
    fn purchase_dialog_matches(&self, _: &RgbImage, kind: ItemKind) -> Option<bool> {
        Some(kind == ItemKind::CovenantBookmark)
    }
    fn purchase_completed(&self, _: &RgbImage) -> bool {
        *self.0.lock().unwrap() == Page::Sold
    }
    fn refresh_completed(&self, _: &RgbImage) -> bool {
        *self.0.lock().unwrap() == Page::Offer
    }
}
fn frame(name: &str) -> RgbImage {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/shop")
        .join(name);
    imageops::resize(
        &image::open(path).unwrap().to_rgb8(),
        1280,
        757,
        imageops::FilterType::Triangle,
    )
}
#[test]
fn purchase_then_scroll_with_residual_icon() {
    let detector = ScannerDetector::embedded().unwrap();
    let offer = frame("shop_with_covenant.png");
    let mut sold = offer.clone();
    for y in 75..223 {
        for x in 422..1250 {
            let pixel = sold.get_pixel_mut(x, y);
            for c in &mut pixel.0 {
                *c /= 2;
            }
        }
    }
    assert!(!detector.sold_at(&offer, 193));
    assert!(
        detector.sold_at(&sold, 193),
        "{:?}",
        detector.page_signals(&sold)
    );
    let scan = detector.scan(&sold);
    assert!(
        scan.detections
            .iter()
            .any(|hit| hit.item_kind == ItemKind::CovenantBookmark && hit.buy_point().is_none()),
        "{scan:?}"
    );
    let shop = Shop(Arc::new(Mutex::new(Page::Offer)));
    let refresh = match std::env::var_os("E7_REFRESH_FRAME") {
        Some(path) => image::open(path).unwrap().into_rgb8(),
        None => frame("refresh_dialog.png"),
    };
    let mut transition = refresh.clone();
    for y in transition.height() * 38 / 100..transition.height() * 55 / 100 {
        for x in 0..transition.width() {
            transition.put_pixel(x, y, image::Rgb([10, 22, 35]));
        }
    }
    let frames = Frames {
        refresh,
        transition,
        waiting: 0,
        shop: shop.clone(),
        offer,
        sold,
        bottom: frame("shop_empty.png"),
    };
    let mut config = BotConfig {
        fake_mode: false,
        enable_failure_recorder: false,
        ..Default::default()
    };
    // 每轮购买、刷新各消耗一个工作流周期，最后一轮不刷新。
    let rounds = std::env::var("E7_SHOP_TEST_ROUNDS")
        .ok()
        .map(|value| value.parse::<u32>().unwrap())
        .unwrap_or(3);
    assert!((1..=500).contains(&rounds));
    config.advanced_timing.max_duration_ms = 0;
    config.stop_conditions.covenant_target_purchases = Some(rounds + 1);
    config.stop_conditions.max_refreshes = Some(rounds - 1);
    let mut runner = AutomationRunner::new(
        config,
        Box::new(frames),
        Box::new(detector),
        Box::new(shop.clone()),
    );
    for _ in 0..60 * rounds {
        runner.ctx.advance_clock_ms(250);
        if let RunnerEvent::Stopped { reason } = runner.tick() {
            assert_eq!(reason, "max_refreshes", "{}", runner.action_audit_json());
            assert_eq!(*shop.0.lock().unwrap(), Page::Bottom);
            assert_eq!(runner.stats().covenant_purchases, rounds);
            assert_eq!(runner.stats().refreshes, rounds - 1);
            return;
        }
    }
    panic!(
        "{:?} {}",
        runner.current_state(),
        runner.action_audit_json()
    );
}

#[test]
fn starts_on_pre_sold_grey_row_without_stalling() {
    let detector = ScannerDetector::embedded().unwrap();
    let offer = frame("shop_with_covenant.png");
    let mut sold = offer.clone();
    for y in 75..223 {
        for x in 422..1250 {
            let pixel = sold.get_pixel_mut(x, y);
            for c in &mut pixel.0 {
                *c /= 2;
            }
        }
    }
    let scan = detector.scan(&sold);
    let hit = scan
        .detections
        .iter()
        .find(|hit| hit.item_kind == ItemKind::CovenantBookmark && hit.buy_point().is_none())
        .expect("预售罄行应产生无按钮图标候选");
    assert!(
        detector.sold_icon(&sold, hit.y, hit.height),
        "预售罄灰色行应通过图标中心匹配到售罄状态: {hit:?}"
    );

    // 直接从已售罄的首屏开始运行（本轮从未购买过该行），验证不会卡在候选未确认重扫。
    let shop = Shop(Arc::new(Mutex::new(Page::Sold)));
    let refresh = frame("refresh_dialog.png");
    let mut transition = refresh.clone();
    for y in transition.height() * 38 / 100..transition.height() * 55 / 100 {
        for x in 0..transition.width() {
            transition.put_pixel(x, y, image::Rgb([10, 22, 35]));
        }
    }
    let frames = Frames {
        refresh,
        transition,
        waiting: 0,
        shop: shop.clone(),
        offer,
        sold,
        bottom: frame("shop_empty.png"),
    };
    let mut config = BotConfig {
        fake_mode: false,
        enable_failure_recorder: false,
        ..Default::default()
    };
    config.advanced_timing.max_duration_ms = 0;
    config.stop_conditions.max_refreshes = Some(1);
    config.stop_conditions.covenant_target_purchases = Some(5);
    let mut runner =
        AutomationRunner::new(config, Box::new(frames), Box::new(detector), Box::new(shop));
    for _ in 0..120 {
        runner.ctx.advance_clock_ms(250);
        if let RunnerEvent::Stopped { reason } = runner.tick() {
            assert_eq!(reason, "max_refreshes", "{}", runner.action_audit_json());
            assert_eq!(runner.stats().refreshes, 1);
            assert_eq!(runner.stats().covenant_purchases, 1);
            return;
        }
    }
    panic!(
        "{:?} {}",
        runner.current_state(),
        runner.action_audit_json()
    );
}

#[test]
fn all_four_rows_sold_is_still_ready() {
    let detector = ScannerDetector::embedded().unwrap();
    let mut sold_all = frame("shop_with_covenant.png");
    for y in 75..sold_all.height().min(660) {
        for x in 422..1250 {
            let pixel = sold_all.get_pixel_mut(x, y);
            for c in &mut pixel.0 {
                *c /= 2;
            }
        }
    }
    let signals = detector.page_signals(&sold_all);
    assert_eq!(signals.rows_ready, Some(true), "{signals:?}");
}

// 复查用户录像：依次传入购买前、获得提示中、提示退场后的同一货架截图。
#[test]
#[ignore = "需要外部录像抽帧"]
fn recorded_mystic_purchase() {
    let dir = std::path::PathBuf::from(std::env::var_os("E7_SHOP_VIDEO_FRAMES").unwrap());
    let detector = ScannerDetector::embedded().unwrap();
    for name in ["before", "reward", "after"] {
        let image = image::open(dir.join(format!("{name}.png")))
            .unwrap()
            .into_rgb8();
        let signals = detector.page_signals(&image);
        let scan = detector.scan(&image);
        eprintln!("{name}: {signals:?}");
        if name == "reward" {
            assert_eq!(signals.obtained, Some(true));
            continue;
        }
        assert_eq!(signals.screen, Some(true));
        assert_eq!(signals.rows_ready, Some(true));
        let hit = scan
            .detections
            .iter()
            .find(|d| d.item_kind == ItemKind::MysticMedal && d.y > image.height() / 2)
            .unwrap();
        assert_eq!(hit.buy_point().is_some(), name == "before");
        assert_eq!(
            detector.sold_at(&image, image.height() * 3 / 4),
            name == "after"
        );
    }
}

#[test]
#[ignore = "需要外部录像抽帧"]
fn recorded_scrolled_sold_row() {
    let dir = std::path::PathBuf::from(std::env::var_os("E7_SHOP_VIDEO_FRAMES").unwrap());
    let detector = ScannerDetector::embedded().unwrap();
    let image = image::open(dir.join("scrolled.png")).unwrap().into_rgb8();
    let signals = detector.page_signals(&image);
    assert_eq!(signals.screen, Some(true), "{signals:?}");
    assert_eq!(signals.rows_ready, Some(true));
    assert_eq!(signals.bottom, Some(true));
    let hit = detector
        .scan(&image)
        .detections
        .into_iter()
        .find(|hit| hit.item_kind == ItemKind::CovenantBookmark)
        .unwrap();
    assert!(hit.buy_point().is_none() && detector.sold_at(&image, hit.y + hit.height));
}
