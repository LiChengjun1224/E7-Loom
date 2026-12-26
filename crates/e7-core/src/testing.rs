//! e7-core 单元测试用的最小桩实现。
//!
//! 只在本 crate 的 `#[cfg(test)]` 下编译；跨 crate 的假数据见 `e7-vision::fake`。

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;

use image::RgbImage;

/// 测试临时文件根目录（workspace 的 `target/test-tmp/`）。
///
/// 不用 `std::env::temp_dir()`：部分 Windows 策略会拒绝本进程写系统临时目录
/// （`AccessDenied`），让配置、失败工件、诊断导出这几组测试整片失败。
/// 构建产物目录必然可写，且已被 `.gitignore` 忽略。
pub fn temp_root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-tmp");
    std::fs::create_dir_all(&root).expect("创建测试临时目录失败");
    root
}

use crate::config::Point;
use crate::detection::Detection;
use crate::item::ItemKind;
use crate::ports::{ActionOutcome, Actions, Capture, CaptureError, Detector, ScanOutcome};

/// 返回固定图像的截图源。
pub struct StubCapture {
    image: RgbImage,
    error: Option<CaptureError>,
}

impl StubCapture {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            image: RgbImage::from_pixel(width, height, image::Rgb([30, 30, 30])),
            error: None,
        }
    }
}

impl Capture for StubCapture {
    fn grab(&mut self) -> Result<RgbImage, CaptureError> {
        match &self.error {
            Some(error) => Err(error.clone()),
            None => Ok(self.image.clone()),
        }
    }
}

/// 按队列依次返回扫描结果的检测器；队列耗尽后返回可靠空。
///
/// `Detector::scan` 只拿 `&self`，用 `RefCell` 做内部可变性以便逐帧出队。
pub struct StubDetector {
    queue: RefCell<VecDeque<ScanOutcome>>,
    fallback: ScanOutcome,
    confidence: f32,
}

impl StubDetector {
    pub fn new(outcomes: Vec<ScanOutcome>) -> Self {
        Self {
            queue: RefCell::new(outcomes.into()),
            fallback: empty_outcome(),
            confidence: 0.8,
        }
    }

    pub fn empty() -> Self {
        Self::new(Vec::new())
    }
}

impl Detector for StubDetector {
    fn scan(&self, _image: &RgbImage) -> ScanOutcome {
        self.queue
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| self.fallback.clone())
    }

    fn icon_confidence(&self) -> f32 {
        self.confidence
    }
}

/// 记录调用并返回可配置结果的动作桩。
#[derive(Default)]
pub struct StubActions {
    pub clicks: Vec<Point>,
    pub drags: Vec<(Point, Point, u32)>,
    pub drag_error: Option<String>,
    pub dry_run: bool,
    pub purchase_result: ActionOutcome,
    pub confirm_purchase_result: ActionOutcome,
    pub purchase_completed_result: bool,
    pub refresh_shop_result: ActionOutcome,
    pub confirm_refresh_result: ActionOutcome,
    pub dialog_matches: Option<bool>,
    pub dialog_open: bool,
    pub invalidated: Vec<&'static str>,
}

impl Actions for StubActions {
    fn is_dry_run(&self) -> bool {
        self.dry_run
    }
    fn activate_window(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn window_size(&self) -> Option<(u32, u32)> {
        Some((1280, 720))
    }
    fn click(&mut self, x: i32, y: i32) -> Result<(), String> {
        self.clicks.push((x, y));
        Ok(())
    }
    fn drag(&mut self, from: Point, to: Point, duration_ms: u32) -> Result<(), String> {
        self.drags.push((from, to, duration_ms));
        self.drag_error.clone().map_or(Ok(()), Err)
    }
    fn sleep_ms(&mut self, _ms: u64) {}
    fn refresh_point(&self) -> Option<Point> {
        Some((10, 10))
    }
    fn refresh_confirm_point(&self) -> Option<Point> {
        Some((20, 20))
    }
    fn purchase_confirm_point(&self) -> Option<Point> {
        Some((30, 30))
    }
    fn scroll_start(&self) -> Option<Point> {
        Some((40, 40))
    }
    fn scroll_end(&self) -> Option<Point> {
        Some((40, 0))
    }
    fn purchase_dialog_open(&self, _image: &RgbImage) -> bool {
        self.dialog_open
    }
    fn refresh_dialog_open(&self, _image: &RgbImage) -> bool {
        self.dialog_open
    }
    fn purchase_dialog_matches(&self, _image: &RgbImage, _expected: ItemKind) -> Option<bool> {
        self.dialog_matches
    }
    fn purchase_completed(&self, _image: &RgbImage) -> bool {
        self.purchase_completed_result
    }
    fn refresh_completed(&self, _image: &RgbImage) -> bool {
        true
    }
    fn purchase(&mut self, point: Point) -> ActionOutcome {
        self.clicks.push(point);
        self.purchase_result
    }
    fn confirm_purchase(&mut self, _image: &RgbImage) -> ActionOutcome {
        self.confirm_purchase_result
    }
    fn refresh_shop(&mut self, _image: Option<&RgbImage>) -> ActionOutcome {
        self.refresh_shop_result
    }
    fn confirm_refresh(&mut self, _image: &RgbImage) -> ActionOutcome {
        self.confirm_refresh_result
    }
    fn invalidate_purchase_point(&mut self) {
        self.invalidated.push("invalidate_purchase_point");
    }
    fn invalidate_purchase_confirm_point(&mut self) {
        self.invalidated.push("invalidate_purchase_confirm_point");
    }
    fn invalidate_refresh_point(&mut self) {
        self.invalidated.push("invalidate_refresh_point");
    }
    fn invalidate_refresh_confirm_point(&mut self) {
        self.invalidated.push("invalidate_refresh_confirm_point");
    }
}

/// 构造一个带购买坐标的检测结果。
pub fn detection_with_buy(kind: ItemKind, x: u32, y: u32) -> Detection {
    Detection::new(kind, x, y, 40, 40, 0.9).with_buy_position(x + 200, y)
}

/// 一帧「有目标」的扫描结果。候选统一标 Confirmed（桩默认走可执行路径）。
pub fn outcome_with(detections: Vec<Detection>) -> ScanOutcome {
    let detections = detections
        .into_iter()
        .map(|detection| {
            if detection.decision.is_confirmed() {
                detection
            } else {
                let score = detection.confidence;
                detection.with_decision(
                    crate::detection::Decision::Confirmed,
                    vec![crate::detection::Evidence {
                        kind: crate::detection::EvidenceKind::IconTemplate,
                        score,
                        reason: "测试桩：直接确认".into(),
                    }],
                )
            }
        })
        .collect();
    ScanOutcome {
        detections,
        reliable_empty: false,
        best_score: 0.9,
        frame_decision: crate::detection::Decision::Confirmed,
    }
}

/// 一帧「可靠空」的扫描结果。
pub fn empty_outcome() -> ScanOutcome {
    ScanOutcome {
        detections: Vec::new(),
        reliable_empty: true,
        best_score: 0.0,
        frame_decision: crate::detection::Decision::Unknown,
    }
}
