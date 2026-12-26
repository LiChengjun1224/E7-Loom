//! 离线/模拟模式的假实现。
//!
//! 与 Python 版 `ui/runner_bridge_fake.py` 对应，供无游戏窗口的
//! 端到端验证（CLI `run --fake` 与集成测试）使用。

use std::cell::Cell;

use e7_core::config::Point;
use e7_core::detection::{Decision, Detection, Evidence, EvidenceKind};
use e7_core::item::ItemKind;
use e7_core::ports::{ActionOutcome, Actions, Capture, CaptureError, Detector, ScanOutcome};
use image::RgbImage;

/// 按顺序回放预置帧；帧用尽后重复最后一帧。
pub struct ImageCapture {
    frames: Vec<RgbImage>,
    index: usize,
}

impl ImageCapture {
    pub fn new(frames: Vec<RgbImage>) -> Self {
        Self { frames, index: 0 }
    }

    /// 生成 `count` 帧纯色图（尺寸 200x100，够小、够快）。
    pub fn solid_frames(count: usize, shade: u8) -> Self {
        let frame = RgbImage::from_pixel(200, 100, image::Rgb([shade, shade, shade]));
        Self::new(vec![frame; count.max(1)])
    }
}

impl Capture for ImageCapture {
    fn grab(&mut self) -> Result<RgbImage, CaptureError> {
        self.grab_reusing(&mut None)
    }

    fn grab_reusing(&mut self, previous: &mut Option<RgbImage>) -> Result<RgbImage, CaptureError> {
        if self.index + 1 < self.frames.len() {
            let frame = std::mem::take(&mut self.frames[self.index]);
            self.index += 1;
            return Ok(frame);
        }
        let last = self
            .frames
            .last()
            .ok_or_else(|| CaptureError::Other("fake capture has no frames".into()))?;
        let Some(mut image) = previous.take().filter(|img| {
            img.dimensions() == last.dimensions() && img.as_raw().len() == last.as_raw().len()
        }) else {
            return Ok(last.clone());
        };
        image.as_mut().copy_from_slice(last.as_raw());
        Ok(image)
    }
}

/// 交替输出两种灰度的截图源：用于让「列表指纹发生变化」的判定成立。
pub struct AlternatingCapture {
    dark: RgbImage,
    bright: RgbImage,
    tick: Cell<u64>,
    /// 前 N 次 grab 保持同一画面（模拟刷新动画尚未开始）。
    hold_frames: u64,
}

impl AlternatingCapture {
    pub fn new(hold_frames: u64) -> Self {
        Self {
            dark: RgbImage::from_pixel(200, 100, image::Rgb([20, 20, 20])),
            bright: RgbImage::from_pixel(200, 100, image::Rgb([210, 210, 210])),
            tick: Cell::new(0),
            hold_frames,
        }
    }
}

impl Capture for AlternatingCapture {
    fn grab(&mut self) -> Result<RgbImage, CaptureError> {
        let tick = self.tick.get();
        self.tick.set(tick + 1);
        Ok(if tick < self.hold_frames {
            self.dark.clone()
        } else {
            self.bright.clone()
        })
    }
}

/// 目录帧回放截图源：按文件名排序逐帧喂入，帧用尽后重复最后一帧。
///
/// 用于「离线回放验证」——把一段真实截图序列喂给状态机，复现并审计
/// 当时的决策，不需要游戏窗口。
pub type DirFrameCapture = ImageCapture;

impl ImageCapture {
    /// 从目录加载所有 `.png`（按文件名排序）。目录无 png 时返回错误。
    pub fn load(dir: impl AsRef<std::path::Path>) -> Result<Self, String> {
        let dir = dir.as_ref();
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(dir)
            .map_err(|e| format!("读取回放目录失败 {}: {e}", dir.display()))?
        {
            let path = entry
                .map_err(|e| format!("读取回放目录失败 {}: {e}", dir.display()))?
                .path();
            if path.extension().is_some_and(|x| x == "png") {
                paths.push(path);
            }
        }
        paths.sort();
        if paths.is_empty() {
            return Err(format!("回放目录没有 png 帧: {}", dir.display()));
        }
        let mut frames = Vec::with_capacity(paths.len());
        for path in &paths {
            let image = image::open(path)
                .map_err(|e| format!("解码回放帧失败 {}: {e}", path.display()))?
                .into_rgb8();
            frames.push(image);
        }
        Ok(Self::new(frames))
    }

    /// 本次回放的帧数。
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }
}

/// 固定报错的截图源（用于验证窗口不可用的处理路径）。
pub struct FailingCapture {
    pub error: CaptureError,
}

impl Capture for FailingCapture {
    fn grab(&mut self) -> Result<RgbImage, CaptureError> {
        Err(self.error.clone())
    }
}

/// 脚本化产生目标的检测器，供无窗口的端到端测试使用。
///
/// 旧实现按「每 7/11 次扫描」出目标，但新工作流在滚动/刷新期间不会每 tick
/// 扫描，导致测试里目标永远等不到。这里改成固定的前几次扫描：
/// 第 1 次神秘奖牌、第 3 次圣约书签，之后保持为空——既能覆盖两类购买，
/// 又能在两轮后稳定走到滚动/刷新分支。
pub struct FakeDetector {
    scan_index: Cell<u64>,
    buy_point: Point,
    /// `Some(n)`：每 n 次扫描产出一个目标（**模拟运行**用——让界面上的数字一直长）。
    /// `None`：脚本化（第 1、3 次扫描各一个目标后就保持空），测试用。
    repeat_every: Option<u64>,
}

impl Default for FakeDetector {
    fn default() -> Self {
        Self {
            scan_index: Cell::new(0),
            buy_point: (640, 420),
            repeat_every: None,
        }
    }
}

impl FakeDetector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_buy_point(mut self, point: Point) -> Self {
        self.buy_point = point;
        self
    }

    /// 周期性产出目标：模拟运行用。
    ///
    /// 脚本化版本（默认）只在前两次扫描给目标，之后就一直是空列表——
    /// 界面上的「购买」数字永远停在 1/1，看起来像卡住了（用户的原话：
    /// 「模拟运行长时间不增长」）。这里改成每 `period` 次扫描给一个目标，
    /// 两类交替，冲刷/滚动分支照旧被覆盖。
    pub fn repeating(period: u32) -> Self {
        Self {
            repeat_every: Some(period.max(2) as u64),
            ..Self::default()
        }
    }
}

impl Detector for FakeDetector {
    fn scan(&self, _image: &RgbImage) -> ScanOutcome {
        let index = self.scan_index.get() + 1;
        self.scan_index.set(index);

        // 前两次扫描按脚本产出两类目标，之后：模拟运行按周期继续给，
        // 测试用保持为空（让滚动/刷新分支稳定可测）。
        let kind = match self.repeat_every {
            Some(period) => {
                if index == 1 {
                    Some(ItemKind::MysticMedal)
                } else if index == 3 {
                    Some(ItemKind::CovenantBookmark)
                } else if index.is_multiple_of(period) {
                    // 两类交替，免得只刷神秘奖牌、圣约书签永远不动。
                    let round = index / period;
                    Some(if round.is_multiple_of(2) {
                        ItemKind::MysticMedal
                    } else {
                        ItemKind::CovenantBookmark
                    })
                } else {
                    None
                }
            }
            None => match index {
                1 => Some(ItemKind::MysticMedal),
                3 => Some(ItemKind::CovenantBookmark),
                _ => None,
            },
        };

        match kind {
            Some(kind) => ScanOutcome {
                detections: vec![detection_for(kind, self.buy_point)],
                reliable_empty: false,
                best_score: 0.99,
                frame_decision: Decision::Confirmed,
            },
            None => ScanOutcome {
                detections: Vec::new(),
                reliable_empty: true,
                best_score: 0.0,
                frame_decision: Decision::Unknown,
            },
        }
    }

    fn icon_confidence(&self) -> f32 {
        0.9
    }
}

/// 记录调用并返回可配置结果的假动作实现。
pub struct FakeActions {
    pub clicks: Vec<Point>,
    pub drags: Vec<(Point, Point, u32)>,
    pub current_size: Option<(u32, u32)>,
    /// `purchase` 的返回值。
    pub purchase_result: ActionOutcome,
    pub confirm_purchase_result: ActionOutcome,
    pub purchase_completed_result: bool,
    pub refresh_shop_result: ActionOutcome,
    pub confirm_refresh_result: ActionOutcome,
    /// `purchase_dialog_matches` 的返回值。
    pub dialog_matches: Option<bool>,
    /// 弹窗是否「就绪」（`purchase_dialog_open` / `refresh_dialog_open`）。
    pub dialog_open: bool,
    pub invalidated: Vec<&'static str>,
}

impl Default for FakeActions {
    fn default() -> Self {
        Self {
            clicks: Vec::new(),
            drags: Vec::new(),
            current_size: Some((1280, 720)),
            purchase_result: ActionOutcome::Succeeded,
            confirm_purchase_result: ActionOutcome::Succeeded,
            purchase_completed_result: true,
            refresh_shop_result: ActionOutcome::Succeeded,
            confirm_refresh_result: ActionOutcome::Succeeded,
            dialog_matches: Some(true),
            dialog_open: true,
            invalidated: Vec::new(),
        }
    }
}

impl Actions for FakeActions {
    fn activate_window(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn window_size(&self) -> Option<(u32, u32)> {
        self.current_size
    }
    fn click(&mut self, x: i32, y: i32) -> Result<(), String> {
        self.clicks.push((x, y));
        Ok(())
    }
    fn drag(&mut self, from: Point, to: Point, duration_ms: u32) -> Result<(), String> {
        self.drags.push((from, to, duration_ms));
        Ok(())
    }
    fn sleep_ms(&mut self, _ms: u64) {}
    fn refresh_point(&self) -> Option<Point> {
        Some((100, 100))
    }
    fn refresh_confirm_point(&self) -> Option<Point> {
        Some((200, 200))
    }
    fn purchase_confirm_point(&self) -> Option<Point> {
        Some((300, 300))
    }
    fn scroll_start(&self) -> Option<Point> {
        Some((400, 400))
    }
    fn scroll_end(&self) -> Option<Point> {
        Some((400, 100))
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

pub fn detection_for(kind: ItemKind, buy_point: Point) -> Detection {
    Detection::new(kind, 0, 0, 1, 1, 1.0)
        .with_buy_position(buy_point.0 as u32, buy_point.1 as u32)
        .with_decision(
            Decision::Confirmed,
            vec![
                Evidence {
                    kind: EvidenceKind::IconTemplate,
                    score: 1.0,
                    reason: "假检测器：直接确认".into(),
                },
                Evidence {
                    kind: EvidenceKind::BuyButtonLocated,
                    score: 1.0,
                    reason: "假检测器：按钮已绑定".into(),
                },
            ],
        )
}
