mod resample;
use e7_core::ScanOutcome;
use e7_core::detection::{Decision, Detection, Evidence, EvidenceKind};
use e7_core::item::ItemKind;
use image::imageops::{FilterType, resize};
use image::{Rgb, RgbImage};
pub(crate) use resample::Resampler;
use serde::Serialize;
use std::cmp::Ordering;
use std::sync::{Arc, Mutex};

const WORK_HEIGHT: u32 = 680;
const COARSE: u32 = 6;
const SCALES: [f32; 7] = [0.90, 1.00, 1.06, 1.12, 1.18, 1.32, 1.48];

/// 精搜时在模板上的采样步长（隔点采样，约省一半计算量而几乎不影响峰值定位）。
const REFINE_STEP: u32 = 3;

/// 每个 (模板, 尺度) 组合保留的粗层候选数。
///
/// 两条实测约束：
/// 1. **不能改成"所有组合汇总后全局排序取前 N 个"**——粗层得分在不同尺度上不可比，
///    跨尺度合并会挤掉正确尺度（实测 `shop_with_covenant` 的置信度从 0.935 掉到 0.785）。
///    必须**按组合分层**保留。
/// 2. **不能少于 6**——粗层峰值可能偏离真实位置约 3 个粗格，
///    只保留前 2 名会漏检（实测三张夹具全部识别为空）。
const COARSE_CANDIDATES_PER_COMBINATION: usize = 6;

/// 粗层匹配的采样步长。
///
/// **必须是 1**。粗层模板只有 11x12 像素左右，改成隔点采样后有效采样点只剩 36 个，
/// 得分普遍低于候选阈值，实测会导致整体漏检（三张夹具全部识别为空）。
const COARSE_STEP: u32 = 1;

/// 精搜之后做细步长打磨的候选数（按得分取前几名）。
const POLISH_TOP_K: usize = 3;

/// 精搜半径（像素）。
///
/// **不能收紧到 ±4**：实测粗层峰值可能偏离真实位置约 3 个粗格（19px），
/// 因为粗模板只有 12x13 像素、下采样 6 倍后峰位本就不稳。
/// 收到 ±4 会让精搜窗口盖不住真实位置，直接漏检（三张夹具全部识别为空）。
/// 宁可多搜，也不能漏。
const REFINE_RADIUS: u32 = 6;

pub(crate) const MYSTIC_PNG: &[u8] =
    include_bytes!("../assets/templates/mystic_medal/confirmed_mystic_medal.png");
pub(crate) const COVENANT_PNG: &[u8] =
    include_bytes!("../assets/templates/covenant_bookmark/confirmed_covenant_bookmark.png");

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScanResult {
    pub detections: Vec<Detection>,
    pub reliable_empty: bool,
    /// 是否存在「可疑但未达执行门槛」的目标（分数不足或按钮未定位）。
    /// 这些候选会以 `Decision::Probable` 保留在 `detections` 里供回放/审计，
    /// 但状态机不得对它们执行点击。
    pub target_suspect: bool,
    pub best_score: f32,
    /// 整帧判定等级（InvalidFrame/Unknown/Probable/Confirmed）。
    pub frame_decision: Decision,
}

#[derive(Default)]
struct SearchBuffers {
    #[cfg(windows)]
    scores: Vec<u32>,
    roi: Resampler,
    coarse: Resampler,
    band: Resampler,
    integral: Integral2D,
    phases: [RgbImage; 9],
    peaks: Vec<(f32, u32, u32)>,
    shortlist: Vec<(usize, u32, u32)>,
    raw: Vec<(f32, usize, u32, u32)>,
    kept: Vec<(f32, ItemKind, u32, u32, u32, u32)>,
}

pub struct IconScanner {
    buffers: Mutex<SearchBuffers>,
    profile: bool,
    #[cfg(windows)]
    gpu: crate::gpu::Accelerator,
    templates: [(ItemKind, RgbImage); 2],
    prepared_cache: Mutex<Option<(u32, Arc<[PreparedTemplate]>)>>,
    pub hit_confidence: f32,
    pub suspect_confidence: f32,
}

impl IconScanner {
    pub fn embedded() -> Result<Self, image::ImageError> {
        Ok(Self {
            #[cfg(windows)]
            gpu: Default::default(),
            buffers: Mutex::default(),
            profile: std::env::var_os("E7_PROFILE").is_some(),
            templates: [
                (
                    ItemKind::MysticMedal,
                    image::load_from_memory(MYSTIC_PNG)?.into_rgb8(),
                ),
                (
                    ItemKind::CovenantBookmark,
                    image::load_from_memory(COVENANT_PNG)?.into_rgb8(),
                ),
            ],
            prepared_cache: Mutex::new(None),
            hit_confidence: 0.78,
            suspect_confidence: 0.68,
        })
    }

    fn prepared_for(&self, work_height: u32) -> Arc<[PreparedTemplate]> {
        let mut cache = self.prepared_cache.try_lock().ok();
        if let Some((cached_height, templates)) = cache.as_deref().and_then(Option::as_ref)
            && *cached_height == work_height
        {
            return Arc::clone(templates);
        }
        let height_scale = (work_height as f32 / 1704.0).clamp(0.35, 1.8);
        let mut prepared = Vec::with_capacity(self.templates.len() * SCALES.len());
        for (kind, original) in &self.templates {
            for multiplier in SCALES {
                let factor = height_scale * multiplier;
                let template = resize(
                    original,
                    ((original.width() as f32 * factor).round() as u32).max(1),
                    ((original.height() as f32 * factor).round() as u32).max(1),
                    FilterType::Triangle,
                );
                let coarse_template = resize(
                    &template,
                    (template.width() / COARSE).max(1),
                    (template.height() / COARSE).max(1),
                    FilterType::Triangle,
                );
                prepared.push(PreparedTemplate {
                    kind: *kind,
                    sampled: RgbImage::from_fn(
                        template.width().div_ceil(REFINE_STEP),
                        template.height().div_ceil(REFINE_STEP),
                        |x, y| *template.get_pixel(x * REFINE_STEP, y * REFINE_STEP),
                    ),
                    coarse_stats: CorrelationStats::new(&coarse_template, 1),
                    stats: CorrelationStats::new(&template, REFINE_STEP),
                    fine_stats: CorrelationStats::new(&template, 1),
                    coarse_template,
                    template,
                });
            }
        }
        let templates: Arc<[PreparedTemplate]> = prepared.into();
        if let Some(slot) = cache.as_deref_mut() {
            *slot = Some((work_height, Arc::clone(&templates)));
        }
        templates
    }

    pub fn scan(&self, image: &RgbImage) -> ScanResult {
        self.scan_impl(image, true)
    }

    /// 单图命令无需支付建设 D3D11 设备与编译着色器的成本。
    pub fn scan_once(&self, image: &RgbImage) -> ScanResult {
        self.scan_impl(image, false)
    }

    fn scan_impl(&self, image: &RgbImage, accelerated: bool) -> ScanResult {
        // 共享实例的并行调用各自用临时缓冲，避免持锁等待其他帧。
        if let Ok(mut buffers) = self.buffers.try_lock() {
            self.search(image, accelerated, &mut buffers)
        } else {
            self.search(image, accelerated, &mut SearchBuffers::default())
        }
    }

    fn search(
        &self,
        image: &RgbImage,
        accelerated: bool,
        buffers: &mut SearchBuffers,
    ) -> ScanResult {
        let t_total = std::time::Instant::now();
        let empty = |target_suspect: bool| ScanResult {
            detections: Vec::new(),
            reliable_empty: false,
            target_suspect,
            best_score: 0.0,
            frame_decision: Decision::InvalidFrame,
        };
        if image.width() < 16 || image.height() < 16 {
            return empty(false);
        }

        let Some(geometry) = crate::shop_signals::geometry_for(image) else {
            return empty(false);
        };
        // 内容区：颜色规则、ROI、点击全部以它为准（见 e7-core::layout::FrameGeometry）。
        let content = geometry.content;
        // 工作高度按**内容区**算：带黑边的窗口下用整帧高度会把缩放算错，
        // ROI 与模板尺度会一起漂。`Auto` 模式下没有黑边时 content == 整帧，
        // 与旧行为逐像素一致。
        let scale = if (0.95..=1.05).contains(&(WORK_HEIGHT as f32 / content.height as f32)) {
            1.0
        } else {
            WORK_HEIGHT as f32 / content.height as f32
        };
        // 先按工作坐标取整，再反投影到原图，保留旧版 ROI 边界。
        let work_height = if scale == 1.0 {
            content.height
        } else {
            WORK_HEIGHT
        };
        let scale_x = scale * geometry.scale() / geometry.horizontal_scale();
        let work_width = if scale_x == 1.0 {
            content.width
        } else {
            (content.width as f32 * scale_x).round().max(1.0) as u32
        };

        let content_top = if scale == 1.0 {
            green_header_height(image, content)
        } else {
            // 绿条检测在全分辨率上做，再换算到工作高度。
            ((green_header_height(image, content) as f32) * scale).round() as u32
        };

        let x1 = (work_width as f32 * 0.40).round() as u32;
        let x2 = (work_width as f32 * 0.56).round() as u32;
        let y1 = content_top + ((work_height - content_top) as f32 * 0.02).round() as u32;
        let y2 = content_top + ((work_height - content_top) as f32 * 0.99).round() as u32;
        if x2 <= x1 || y2 <= y1 {
            return empty(false);
        }

        let to_original = |value: u32, limit: u32, scale: f32| -> u32 {
            (((value as f32) / scale).round() as u32).min(limit.saturating_sub(1))
        };
        let ox1 = content.x + to_original(x1, content.width, scale_x);
        let oy1 = content.y + to_original(y1, content.height, scale);
        let ox2 = (content.x + to_original(x2, content.width, scale_x))
            .clamp(ox1 + 1, (content.x + content.width).min(image.width()));
        let oy2 = (content.y + to_original(y2, content.height, scale))
            .clamp(oy1 + 1, (content.y + content.height).min(image.height()));

        let t_pre = std::time::Instant::now();
        let t_crop = t_pre.elapsed();
        let roi = buffers.roi.rows(
            image,
            [ox1, oy1, ox2 - ox1, oy2 - oy1],
            [x2 - x1, y2 - y1],
            0..y2 - y1,
        );
        let t_resize_roi = t_pre.elapsed();
        let cw = (roi.width() / COARSE).max(1);
        let ch = (roi.height() / COARSE).max(1);
        let coarse_roi =
            buffers
                .coarse
                .rows(roi, [0, 0, roi.width(), roi.height()], [cw, ch], 0..ch);
        let t_coarse_roi = t_pre.elapsed();
        let d_pre = t_pre.elapsed();

        // 购买按钮在 x 80%~98.5% 处，与图标列不重叠，单独裁一条带。
        // 这里只算几何；**图像本身等到真有了候选再裁**——空页上这道缩放
        // 是白花的（实测 8~15ms），而空页本来就是常见情况。
        let bx1 = (work_width as f32 * 0.80).round() as u32;
        let bx2 = (work_width as f32 * 0.985).round() as u32;
        let obx1 = content.x + to_original(bx1, content.width, scale_x);
        let obx2 = (content.x + to_original(bx2, content.width, scale_x))
            .clamp(obx1 + 1, (content.x + content.width).min(image.width()));

        let profile = self.profile;
        if profile {
            eprintln!(
                "[profile] 预处理(裁+缩+粗ROI)={d_pre:?} roi={}x{} \
                 [裁={t_crop:?} 缩ROI={:?} 粗ROI={:?}]",
                roi.width(),
                roi.height(),
                t_resize_roi - t_crop,
                t_coarse_roi - t_resize_roi,
            );
        }

        let t_prepare = std::time::Instant::now();
        let all_prepared = self.prepared_for(work_height);
        let mut prepared = [&all_prepared[0]; 2 * SCALES.len()];
        let mut count = 0;
        for entry in all_prepared.iter() {
            if entry.template.width() <= roi.width() && entry.template.height() <= roi.height() {
                prepared[count] = entry;
                count += 1;
            }
        }
        let t_prepare_done = t_prepare.elapsed();
        buffers.integral.fill(coarse_roi);
        #[cfg(windows)]
        let dots = if accelerated {
            let templates = prepared.map(|t| &t.coarse_template);
            self.gpu
                .coarse(coarse_roi, &templates[..count], &mut buffers.scores)
                .map(|()| buffers.scores.as_slice())
        } else {
            None
        };
        #[cfg(not(windows))]
        let dots: Option<&[u32]> = {
            let _ = accelerated;
            None
        };
        let plane = (cw * ch) as usize;
        let shortlist = &mut buffers.shortlist;
        shortlist.clear();
        // 每个模板和尺度独立保留候选。跨尺度的粗分数不可直接比较。
        for (index, entry) in prepared[..count].iter().enumerate() {
            let peaks = &mut buffers.peaks;
            coarse_candidates(
                coarse_roi,
                &entry.coarse_template,
                &entry.coarse_stats,
                &buffers.integral,
                dots.as_ref()
                    .map(|v| &v[index * plane..(index + 1) * plane]),
                peaks,
                profile,
            );
            let start = shortlist.len();
            for &(_, x, y) in peaks.iter() {
                if shortlist[start..].iter().any(|&(_, ox, oy)| {
                    ox.abs_diff(x) <= entry.coarse_template.width() / 2
                        && oy.abs_diff(y) <= entry.coarse_template.height() / 2
                }) {
                    continue;
                }
                shortlist.push((index, x, y));
                if shortlist.len() - start == COARSE_CANDIDATES_PER_COMBINATION {
                    break;
                }
            }
        }
        let t_coarse = t_prepare.elapsed() - t_prepare_done;
        let shortlist_len = shortlist.len();
        // 精搜：只在入围候选的邻域里做全分辨率比对。
        let raw = &mut buffers.raw;
        raw.clear();
        let mut best_score = 0.0f32;
        if !shortlist.is_empty() {
            split_phases(roi, &mut buffers.phases);
        }
        for &(index, cx, cy) in shortlist.iter() {
            let entry = &prepared[index];
            let expected_x = cx * COARSE;
            let expected_y = cy * COARSE;
            let min_x = expected_x.saturating_sub(REFINE_RADIUS);
            let min_y = expected_y.saturating_sub(REFINE_RADIUS);
            let max_x = (expected_x + REFINE_RADIUS).min(roi.width() - entry.template.width());
            let max_y = (expected_y + REFINE_RADIUS).min(roi.height() - entry.template.height());
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    let phase = (y % REFINE_STEP) * REFINE_STEP + x % REFINE_STEP;
                    let score = correlation_with_stats(
                        &buffers.phases[phase as usize],
                        &entry.sampled,
                        x / REFINE_STEP,
                        y / REFINE_STEP,
                        &entry.stats,
                        1,
                    );
                    best_score = best_score.max(score);
                    if score >= self.suspect_confidence {
                        raw.push((score, index, x, y));
                    }
                }
            }
        }
        raw.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
        let t_refine = t_prepare.elapsed() - t_prepare_done - t_coarse;

        // 细步长打磨：精搜为了省时间用了较大的采样步长，会把峰值量化到步长网格上
        // （实测位置差 3px、分数低 0.02）。这里只对得分最高的前几名做一次 step=1 的
        // 局部搜索（±2px），代价约 3ms，却能把位置与分数恢复到与细步长搜索一致。
        for candidate in raw.iter_mut().take(POLISH_TOP_K) {
            let (score, index, x, y) = *candidate;
            let entry = &prepared[index];
            let mut best = (score, x, y);
            for dy in -2i64..=2 {
                for dx in -2i64..=2 {
                    let nx = x as i64 + dx;
                    let ny = y as i64 + dy;
                    if nx < 0 || ny < 0 {
                        continue;
                    }
                    let (nx, ny) = (nx as u32, ny as u32);
                    if nx + entry.template.width() > roi.width()
                        || ny + entry.template.height() > roi.height()
                    {
                        continue;
                    }
                    let polished =
                        correlation_with_stats(roi, &entry.template, nx, ny, &entry.fine_stats, 1);
                    if polished > best.0 {
                        best = (polished, nx, ny);
                    }
                }
            }
            *candidate = (best.0, index, best.1, best.2);
            best_score = best_score.max(best.0);
        }
        let t_polish = t_prepare.elapsed() - t_prepare_done - t_coarse - t_refine;
        raw.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));

        let kept = &mut buffers.kept;
        kept.clear();
        for &(score, index, x, y) in raw.iter() {
            let entry = &prepared[index];
            let height = entry.template.height();
            let wy = y + y1;
            let center = wy + height / 2;
            if kept.iter().any(|existing| {
                (existing.3 + existing.5 / 2).abs_diff(center) <= existing.5.max(height) / 2
            }) {
                continue;
            }
            kept.push((
                score,
                entry.kind,
                x + x1,
                wy,
                entry.template.width(),
                height,
            ));
        }

        let mut detections = Vec::new();
        let mut target_suspect = false;
        // 工作图坐标 → 原图坐标：先除缩放，再加内容区原点。
        let map_back = |x: u32, y: u32| -> (u32, u32) {
            (
                content.x + ((x as f32) / scale_x).round() as u32,
                content.y + ((y as f32) / scale).round() as u32,
            )
        };
        for &(score, item_kind, x, y, width, height) in kept.iter() {
            let buy = find_buy_button(
                &mut buffers.band,
                image,
                [obx1, content.y, obx2 - obx1, content.height],
                [bx2 - bx1, work_height],
                y + height / 2,
                work_width,
            )
            .map(|(buy_x, buy_y)| map_back(buy_x + bx1, buy_y));
            let (x, y) = map_back(x, y);
            let (width, height) = (
                ((width as f32) / scale_x).round() as u32,
                ((height as f32) / scale).round() as u32,
            );
            let icon_evidence = Evidence {
                kind: EvidenceKind::IconTemplate,
                score,
                reason: format!(
                    "图标模板匹配得分 {score:.3}（命中阈值 {}）",
                    self.hit_confidence
                ),
            };
            // 门槛：图标分数达标 **且** 购买按钮定位成功，才算 Confirmed；
            // 任一不满足只标 Probable——保留下来供回放审计，但状态机不点击。
            match (score >= self.hit_confidence, buy) {
                (true, Some((buy_x, buy_y))) => {
                    let detection = Detection::new(item_kind, x, y, width, height, score)
                        .with_buy_position(buy_x, buy_y)
                        .with_decision(
                            Decision::Confirmed,
                            vec![
                                icon_evidence,
                                Evidence {
                                    kind: EvidenceKind::BuyButtonLocated,
                                    score: 1.0,
                                    reason: "购买按钮已定位".into(),
                                },
                            ],
                        );
                    detections.push(detection);
                }
                (ok, maybe_buy) => {
                    target_suspect = true;
                    let mut evidences = vec![icon_evidence];
                    let reason = if !ok {
                        format!("图标分数 {score:.3} 低于命中阈值 {}", self.hit_confidence)
                    } else {
                        "购买按钮未定位".to_string()
                    };
                    evidences.push(Evidence {
                        kind: EvidenceKind::Suspect,
                        score,
                        reason,
                    });
                    if let Some((buy_x, buy_y)) = maybe_buy {
                        detections.push(
                            Detection::new(item_kind, x, y, width, height, score)
                                .with_buy_position(buy_x, buy_y)
                                .with_decision(Decision::Probable, evidences),
                        );
                    } else {
                        detections.push(
                            Detection::new(item_kind, x, y, width, height, score)
                                .with_decision(Decision::Probable, evidences),
                        );
                    }
                }
            }
        }
        detections.sort_by_key(|detection| detection.y);
        let confirmed_count = detections
            .iter()
            .filter(|detection| detection.decision.is_confirmed())
            .count();
        if profile {
            eprintln!(
                "[profile] scan 总耗时={:?} 预处理={d_pre:?} 组合预编译={t_prepare_done:?} \
                 粗层={t_coarse:?}（入围 {shortlist_len}） 精搜={t_refine:?} 打磨={t_polish:?}",
                t_total.elapsed()
            );
        }
        let frame_decision = if confirmed_count > 0 {
            Decision::Confirmed
        } else if target_suspect {
            Decision::Probable
        } else {
            Decision::Unknown
        };
        ScanResult {
            reliable_empty: confirmed_count == 0 && !target_suspect,
            detections,
            target_suspect,
            best_score,
            frame_decision,
        }
    }
}

/// 内容区顶部绿色标题条的高度（像素，0 表示没有）。
///
/// 只扫内容区的前 1/8（最多 120 行）：绿条是游戏自绘的顶栏，
/// 把它算进 ROI 会让行模板整体下移、`rows_ready` 之类按行对齐的规则错位。
fn green_header_height(image: &RgbImage, content: e7_core::layout::ContentRect) -> u32 {
    let top_limit = content.y + (content.height / 8).min(120);
    let mut top = 0;
    for y in content.y..top_limit.min(image.height()) {
        let (mut r, mut g, mut b) = (0u64, 0u64, 0u64);
        for x in content.x..(content.x + content.width).min(image.width()) {
            let pixel = image.get_pixel(x, y);
            r += pixel[0] as u64;
            g += pixel[1] as u64;
            b += pixel[2] as u64;
        }
        let width = (content.x + content.width)
            .min(image.width())
            .saturating_sub(content.x) as u64;
        if width == 0 {
            break;
        }
        if g > 160 * width && g > r + 55 * width && g > b + 55 * width {
            top = y + 1 - content.y;
        } else if top > 0 {
            break;
        }
    }
    top
}

/// 模板的统计量。模板在一轮扫描里是固定的，没必要在每个候选位置上重算。
#[derive(Clone, Copy)]
pub(crate) struct CorrelationStats {
    sum: f64,
    sum_sq: f64,
    count: f64,
}

impl CorrelationStats {
    pub(crate) fn new(template: &RgbImage, step: u32) -> Self {
        let step = step.max(1) as usize;
        let (mut sum, mut sum_sq, mut count) = (0u64, 0u64, 0u64);
        for ty in (0..template.height()).step_by(step) {
            for tx in (0..template.width()).step_by(step) {
                for channel in 0..3 {
                    let value = template.get_pixel(tx, ty)[channel] as u64;
                    sum += value;
                    sum_sq += value * value;
                    count += 1;
                }
            }
        }
        Self {
            sum: sum as f64,
            sum_sq: sum_sq as f64,
            count: count as f64,
        }
    }
}

/// 预编译好的 (模板, 尺度) 组合。
struct PreparedTemplate {
    kind: ItemKind,
    template: RgbImage,
    sampled: RgbImage,
    coarse_template: RgbImage,
    stats: CorrelationStats,
    fine_stats: CorrelationStats,
    coarse_stats: CorrelationStats,
}

/// (x, y) 开始的步长 3 搜索只访问同一余数类。每个像素只进一个平面，
/// 随后的上万次点积都能连续读取 RGB，边缘不足三像素的尾部也保留。
fn split_phases(image: &RgbImage, phases: &mut [RgbImage; 9]) {
    const {
        assert!(REFINE_STEP == 3);
    }
    for (index, phase) in phases.iter_mut().enumerate() {
        let (dx, dy) = (index as u32 % 3, index as u32 / 3);
        let w = image.width().saturating_sub(dx).div_ceil(3);
        let h = image.height().saturating_sub(dy).div_ceil(3);
        if phase.dimensions() != (w, h) {
            *phase = RgbImage::new(w, h);
        }
        for (src, dst) in image
            .rows()
            .skip(dy as usize)
            .step_by(3)
            .zip(phase.rows_mut())
        {
            for (p, q) in src.skip(dx as usize).step_by(3).zip(dst) {
                *q = *p;
            }
        }
    }
}

/// 前缀和按像素索引。每次查询都覆盖完整的 RGB 三通道。
#[derive(Default)]
struct Integral2D {
    stride: usize,
    sum: Vec<u64>,
    sum_sq: Vec<u64>,
}

impl Integral2D {
    fn fill(&mut self, image: &RgbImage) {
        let cols = image.width() as usize + 1;
        self.stride = cols;
        let len = (image.height() as usize + 1) * cols;
        self.sum.resize(len, 0);
        self.sum_sq.resize(len, 0);
        self.sum[..cols].fill(0);
        self.sum_sq[..cols].fill(0);
        for (y, row) in image.rows().enumerate() {
            let (mut a, mut aa) = (0u64, 0u64);
            let cur = (y + 1) * cols;
            self.sum[cur] = 0;
            self.sum_sq[cur] = 0;
            for (x, p) in row.enumerate() {
                for ch in p.0 {
                    let v = u64::from(ch);
                    a += v;
                    aa += v * v;
                }
                let pos = cur + x + 1;
                self.sum[pos] = self.sum[pos - cols] + a;
                self.sum_sq[pos] = self.sum_sq[pos - cols] + aa;
            }
        }
    }

    /// 窗口 `[x, x+w) × [y, y+h)` 的 `(Σs, Σs²)`。
    #[inline]
    fn window(&self, x: usize, y: usize, w: usize, h: usize) -> (u64, u64) {
        let cols = self.stride;
        let (x0, x1) = (x, x + w);
        let (y0, y1) = (y, y + h);
        let sum = (self.sum[y1 * cols + x1] + self.sum[y0 * cols + x0])
            - (self.sum[y0 * cols + x1] + self.sum[y1 * cols + x0]);
        let sum_sq = (self.sum_sq[y1 * cols + x1] + self.sum_sq[y0 * cols + x0])
            - (self.sum_sq[y0 * cols + x1] + self.sum_sq[y1 * cols + x0]);
        (sum, sum_sq)
    }
}

/// 粗层候选的分数下限。低于它的位置连候选表都不进。
const COARSE_SCORE_FLOOR: f32 = 0.35;

/// 在降采样后的 ROI 上找候选位置。
fn coarse_candidates(
    image: &RgbImage,
    template: &RgbImage,
    stats: &CorrelationStats,
    integral: &Integral2D,
    dots: Option<&[u32]>,
    best: &mut Vec<(f32, u32, u32)>,
    profile: bool,
) {
    best.clear();
    if template.width() > image.width() || template.height() > image.height() {
        return;
    }
    let (tw, th) = (template.width() as usize, template.height() as usize);
    let mut total = 0u64;
    for y in 0..=image.height() - template.height() {
        for x in 0..=image.width() - template.width() {
            total += 1;
            let (a, aa) = integral.window(x as usize, y as usize, tw, th);
            // `a`/`aa` 已经由面积表 O(1) 拿到（与逐点累加**完全相等**），
            // 所以点积只需要算 `ab`：省掉一半 u64 乘法。
            let ab = match dots {
                Some(values) => u64::from(values[(y * image.width() + x) as usize]),
                None => match accumulate_ab(image, template, x, y, COARSE_STEP) {
                    Some(value) => value,
                    None => continue,
                },
            };
            let score = ncc_from(a, aa, ab, stats);
            if score > COARSE_SCORE_FLOOR {
                best.push((score, x, y));
            }
        }
    }
    if profile {
        eprintln!(
            "[profile]   粗层组合 {}x{} 位置={total}",
            template.width(),
            template.height(),
        );
    }
    // 同分时显式保留从上到下、从左到右的扫描次序，避免稳定排序的临时分配。
    best.sort_unstable_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| (a.2, a.1).cmp(&(b.2, b.1)))
    });
}

/// 零均值归一化相关（NCC）——单发便捷入口，每次现算模板统计量。
///
/// 批量比对请用 `correlation_with_stats`，把模板统计量提到循环外算一次；
/// 本入口目前由 `vision` 的单元测试覆盖与参考实现的一致性。
#[cfg(test)]
pub(crate) fn correlation(image: &RgbImage, template: &RgbImage, x: u32, y: u32, step: u32) -> f32 {
    let stats = CorrelationStats::new(template, step);
    correlation_with_stats(image, template, x, y, &stats, step)
}

/// 计算窗口内的 `a = Σs`、`aa = Σs²`、`ab = Σst`。
///
/// **为什么不用 `get_pixel`**：逐像素取 `[u8; 3]` 会带上边界检查与三次通道索引，
/// 而粗层扫描是本轮识别的绝对大头（实测占 130ms 里的 121ms，93%）。
/// 改成"按行取字节切片 + 紧循环"之后，编译器有机会把 `a`/`aa`/`ab` 的累加向量化。
fn accumulate(
    image: &RgbImage,
    template: &RgbImage,
    x: u32,
    y: u32,
    step: u32,
) -> Option<(u64, u64, u64)> {
    let image_width = image.width() as usize;
    let template_width = template.width() as usize;
    let template_height = template.height() as usize;
    if x.checked_add(template.width())? > image.width()
        || y.checked_add(template.height())? > image.height()
    {
        return None;
    }
    // 单行有 3w 个通道。w=22018 时全白行的平方和第一次超过 u32::MAX。
    // 常见窄模板仍使用可向量化的 u32 行累加。
    if template_width > (u32::MAX / (3 * 255 * 255)) as usize {
        let mut sums = (0u64, 0u64, 0u64);
        let step = step.max(1) as usize;
        for dy in (0..template.height()).step_by(step) {
            for dx in (0..template.width()).step_by(step) {
                let source = image.get_pixel(x + dx, y + dy);
                let target = template.get_pixel(dx, dy);
                for c in 0..3 {
                    let value = u64::from(source[c]);
                    sums.0 += value;
                    sums.1 += value * value;
                    sums.2 += value * u64::from(target[c]);
                }
            }
        }
        return Some(sums);
    }
    let step = step.max(1) as usize;
    let image_raw = image.as_raw();
    let template_raw = template.as_raw();
    let row_bytes = template_width * 3;

    // 用**整数**累加：像素值都是 u8，采样点数最多约 3 万个，
    // 三项和分别不超过 255*N ≈ 7.7e6、65025*N ≈ 2.0e9、65025*N ≈ 2.0e9，
    // u64 有极大余量。整数累加让编译器能向量化，也省掉了热循环里的 f64 转换——
    // 这是把 `scan` 从 167ms 继续压下去的关键。
    let (mut a, mut aa, mut ab) = (0u64, 0u64, 0u64);
    let mut ty = 0usize;
    while ty < template_height {
        let image_start = ((y as usize + ty) * image_width + x as usize) * 3;
        let template_start = ty * template_width * 3;
        let image_row = &image_raw[image_start..image_start + row_bytes];
        let template_row = &template_raw[template_start..template_start + row_bytes];
        if step == 1 {
            // 连续采样（粗层走这条）：用 zip 让编译器有机会向量化。
            let (mut ra, mut raa, mut rab) = (0u32, 0u32, 0u32);
            for (source, target) in image_row.iter().zip(template_row.iter()) {
                let s = u32::from(*source);
                let t = u32::from(*target);
                ra += s;
                raa += s * s;
                rab += s * t;
            }
            a += u64::from(ra);
            aa += u64::from(raa);
            ab += u64::from(rab);
        } else {
            // 注意 `offset += step * 3` 只是"跳到下一个采样像素"，
            // 因此必须显式遍历该像素的三个通道。
            // 早先这里漏了通道循环，结果只累加了每个像素的 R 通道，
            // 精搜分数虚低（0.869 -> 0.715）导致全面漏检。
            let mut offset = 0usize;
            let (mut ra, mut raa, mut rab) = (0u32, 0u32, 0u32);
            while offset < row_bytes {
                let s0 = u32::from(image_row[offset]);
                let s1 = u32::from(image_row[offset + 1]);
                let s2 = u32::from(image_row[offset + 2]);
                let t0 = u32::from(template_row[offset]);
                let t1 = u32::from(template_row[offset + 1]);
                let t2 = u32::from(template_row[offset + 2]);
                ra += s0 + s1 + s2;
                raa += s0 * s0 + s1 * s1 + s2 * s2;
                rab += s0 * t0 + s1 * t1 + s2 * t2;
                offset += step * 3;
            }
            a += u64::from(ra);
            aa += u64::from(raa);
            ab += u64::from(rab);
        }
        ty += step;
    }
    Some((a, aa, ab))
}

/// 只算 `ab = Σs·t`，`a`/`aa` 交给面积表。
///
/// 为什么拆开：`a = Σs` 与 `aa = Σs²` **与模板无关**，面积表查询实测
/// 2ns/位置，而点积是 222ns/位置。两项都从点积里拿掉等于白付一倍乘法，
/// 拆出去后点积只剩 `ab` 一次乘法/项——**省 50%**，且结果逐位相同。
fn accumulate_ab(image: &RgbImage, template: &RgbImage, x: u32, y: u32, step: u32) -> Option<u64> {
    let (template_width, template_height) = template.dimensions();
    let (image_width, image_height) = image.dimensions();
    if x.checked_add(template_width)? > image_width
        || y.checked_add(template_height)? > image_height
        || template_width == 0
        || template_height == 0
    {
        return None;
    }
    if template_width > u32::MAX / (3 * 255 * 255) {
        return accumulate(image, template, x, y, step).map(|(_, _, ab)| ab);
    }
    let step = step.max(1) as usize;
    let image_raw = image.as_raw();
    let template_raw = template.as_raw();
    let row_bytes = template_width as usize * 3;
    let mut ab = 0u64;
    let mut ty = 0usize;
    while ty < template_height as usize {
        let image_start = ((y as usize + ty) * image_width as usize + x as usize) * 3;
        let template_start = ty * row_bytes;
        let image_row = &image_raw[image_start..image_start + row_bytes];
        let template_row = &template_raw[template_start..template_start + row_bytes];
        if step == 1 {
            let mut rab = 0u32;
            for (source, target) in image_row.iter().zip(template_row.iter()) {
                rab += u32::from(*source) * u32::from(*target);
            }
            ab += u64::from(rab);
        } else {
            // `offset += step * 3` 只是跳到下一个采样像素，
            // 因此必须显式遍历该像素的三个通道（早先漏了通道循环，
            // 只累加了 R 通道，精搜分数虚低导致全面漏检）。
            let mut offset = 0usize;
            let mut rab = 0u32;
            while offset < row_bytes {
                rab += u32::from(image_row[offset]) * u32::from(template_row[offset])
                    + u32::from(image_row[offset + 1]) * u32::from(template_row[offset + 1])
                    + u32::from(image_row[offset + 2]) * u32::from(template_row[offset + 2]);
                offset += step * 3;
            }
            ab += u64::from(rab);
        }
        ty += step;
    }
    Some(ab)
}

pub(crate) fn correlation_with_stats(
    image: &RgbImage,
    template: &RgbImage,
    x: u32,
    y: u32,
    stats: &CorrelationStats,
    step: u32,
) -> f32 {
    let Some((a, aa, ab)) = accumulate(image, template, x, y, step) else {
        return 0.0;
    };
    ncc_from(a, aa, ab, stats)
}

/// 由三项累加和算归一化互相关。
#[inline]
fn ncc_from(a: u64, aa: u64, ab: u64, stats: &CorrelationStats) -> f32 {
    let count = stats.count;
    if count == 0.0 {
        return 0.0;
    }
    let a = a as f64;
    let aa = aa as f64;
    let ab = ab as f64;
    let denominator =
        ((aa - a * a / count) * (stats.sum_sq - stats.sum * stats.sum / count)).sqrt();
    if denominator < 1e-9 {
        return 0.0;
    }
    ((ab - a * stats.sum / count) / denominator) as f32
}

/// 位置、阈值和连通段间隙都必须以整幅工作图为单位。只缩放目标行上下 6% / 9%。
fn find_buy_button(
    scaler: &mut Resampler,
    image: &RgbImage,
    source: [u32; 4],
    [width, height]: [u32; 2],
    row_y: u32,
    full_work_width: u32,
) -> Option<(u32, u32)> {
    let y1 = row_y.saturating_sub((height as f32 * 0.060) as u32);
    let y2 = (row_y + (height as f32 * 0.090) as u32).min(height);
    if y1 >= y2 || width == 0 || source[2] == 0 {
        return None;
    }
    let band = scaler.rows(image, source, [width, height], y1..y2);
    let mut best: Option<(u32, u32)> = None;
    let mut current: Option<(u32, u32, u32, u32)> = None;
    let mut consider = |(start, end, left, right): (u32, u32, u32, u32)| {
        let center = (start + end) / 2;
        if end - start >= (height as f32 * 0.022) as u32
            && center.abs_diff(row_y) <= (height as f32 * 0.045).max(24.0) as u32
            && best.is_none_or(|(old, _)| center.abs_diff(row_y) < old.abs_diff(row_y))
        {
            best = Some((center, (left + right) / 2));
        }
    };
    for (y, pixels) in (y1..y2).zip(band.rows()) {
        let mut first = width;
        let mut last = 0;
        let mut count = 0;
        for (x, pixel) in (0..width).zip(pixels) {
            if is_green(pixel) {
                first = first.min(x);
                last = x;
                count += 1;
            }
        }
        let valid = last > first
            && last - first >= (full_work_width as f32 * 0.055) as u32
            && count * 4 > last - first;
        if valid {
            let (start, _, old_first, old_last) = current.unwrap_or((y, y, first, last));
            current = Some((start, y, old_first.min(first), old_last.max(last)));
        } else if let Some(segment) = current
            && y.saturating_sub(segment.1) > 10
        {
            consider(segment);
            current = None;
        }
    }
    if let Some(segment) = current {
        consider(segment);
    }
    best.map(|(y, x)| (x, y))
}

fn is_green(pixel: &Rgb<u8>) -> bool {
    let [r, g, b] = pixel.0;
    let max = r.max(g).max(b) as f32;
    let min = r.min(g).min(b) as f32;
    if max < 45.0 || max - min < max * 40.0 / 255.0 {
        return false;
    }
    let delta = max - min;
    let hue = if g == max as u8 {
        60.0 * (2.0 + (b as f32 - r as f32) / delta)
    } else if b == max as u8 {
        60.0 * (4.0 + (r as f32 - g as f32) / delta)
    } else {
        60.0 * ((g as f32 - b as f32) / delta).rem_euclid(6.0)
    };
    (70.0..=190.0).contains(&hue)
}

/// 按 64 位字累加的快速内容哈希。
///
/// 逐字节哈希 14 MB 的帧太慢（几十毫秒），按字累加快一个数量级；
/// 不做采样降维——宁可多花时间，也不要因「几乎相同」的帧碰撞而拿到过期检测结果。
///
/// **为什么是 4 条链**：FNV 每一步都依赖上一步的乘法（延迟 3~4 周期），
/// 单链等于把 14 MB 完全串行化，实测 1.70ms。拆成 4 条互不依赖的链，
/// CPU 能同时推进 4 个乘法，实测降到 0.45ms（内存带宽成了新上限）。
fn frame_hash(image: &RgbImage) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let (width, height) = image.dimensions();
    // 同时混入尺寸，避免相同字节流被按另一种布局解释。
    let mut lanes = [
        OFFSET ^ (width as u64).wrapping_mul(PRIME),
        OFFSET ^ (height as u64).wrapping_mul(PRIME),
        OFFSET ^ 0x9e37_79b9_7f4a_7c15,
        OFFSET ^ 0xbf58_476d_1ce4_e5b9,
    ];
    let raw = image.as_raw();
    let (blocks, tail) = raw.as_chunks::<32>();
    for block in blocks {
        for (lane, word) in lanes.iter_mut().zip(block.as_chunks::<8>().0) {
            let value = u64::from_le_bytes(*word);
            *lane ^= value;
            *lane = lane.wrapping_mul(PRIME);
        }
    }
    // 尾部不足 32 字节：继续按 8 字节一轮喂给四条链，最后按字节收尾。
    let mut lane = 0usize;
    let (words, bytes) = tail.as_chunks::<8>();
    for word in words {
        let value = u64::from_le_bytes(*word);
        lanes[lane] ^= value;
        lanes[lane] = lanes[lane].wrapping_mul(PRIME);
        lane = (lane + 1) & 3;
    }
    for byte in bytes {
        lanes[lane] ^= *byte as u64;
        lanes[lane] = lanes[lane].wrapping_mul(PRIME);
        lane = (lane + 1) & 3;
    }
    // 合并四条链，再做一次雪崩混合（splitmix64 尾段），
    // 保证「任何一字节变化都扩散到整个哈希」。
    let mut hash = lanes[0];
    for lane in &lanes[1..] {
        hash ^= lane.rotate_left(17);
        hash = hash.wrapping_mul(PRIME);
    }
    hash ^= hash >> 30;
    hash = hash.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    hash ^= hash >> 27;
    hash = hash.wrapping_mul(0x94d0_49bb_1331_11eb);
    hash ^= hash >> 31;
    hash
}

/// 运行线程独占检测器时经 get_mut 访问。共享调用保留原有线程安全接口。
#[derive(Default)]
struct FrameCache {
    entry: Option<(u64, Arc<ScanOutcome>)>,
    hits: u64,
    misses: u64,
    band: Resampler,
}

pub struct ScannerDetector {
    scanner: IconScanner,
    cache: Mutex<FrameCache>,
    refresh: Mutex<crate::dialog::RefreshSearch>,
}

impl ScannerDetector {
    pub fn embedded() -> Result<Self, image::ImageError> {
        Ok(Self {
            scanner: IconScanner::embedded()?,
            cache: Mutex::default(),
            refresh: Mutex::default(),
        })
    }

    pub fn cache_stats(&self) -> (u64, u64) {
        let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        (cache.hits, cache.misses)
    }

    /// 单图诊断同时需要两路结果，模板只跑一次。颜色和模板的合并与运行时共用。
    pub fn diagnose_frame(&self, image: &RgbImage) -> (ScanResult, ScanOutcome, f64, f64) {
        let start = std::time::Instant::now();
        let template = self.scanner.scan_once(image);
        let template_ms = start.elapsed().as_secs_f64() * 1000.0;
        let start = std::time::Instant::now();
        let mut engine = ScanOutcome::default();
        Self::recognize(image, &mut Resampler::default(), &mut engine, || {
            template.clone()
        });
        (
            template,
            engine,
            template_ms,
            start.elapsed().as_secs_f64() * 1000.0,
        )
    }

    /// 颜色快路径：行颜色命中 → 直接产出 Confirmed 候选。
    ///
    /// 满足两个条件才走这里：
    /// 1. `shop.row_anchor` 命中（商店行锚点，正向证据）；
    /// 2. 至少一条行颜色规则命中。
    ///
    /// 购买入口**仍然是检测优先**：在这一行里重新定位绿色购买按钮；
    /// 只有定位失败时才退回 Android 版口径 `行锚点 + relative(440,55)`。
    fn color_fast_path(image: &RgbImage, band: &mut Resampler, detections: &mut Vec<Detection>) {
        let Some(geometry) = crate::shop_signals::geometry_for(image) else {
            detections.clear();
            return;
        };
        if !crate::shop_signals::shop_row_anchor(image, &geometry) {
            detections.clear();
            return;
        }
        let content = geometry.content;
        let (dx, dy) = geometry.relative(
            e7_core::layout::PURCHASE_ENTRY_OFFSET.0,
            e7_core::layout::PURCHASE_ENTRY_OFFSET.1,
        );
        // 购买按钮带：按与 IconScanner 相同的工作高度缩放，满足 find_buy_button 的工作像素不变量。
        let bx1 = content.x + (content.width as f32 * 0.80).round() as u32;
        let bx2 = (content.x + (content.width as f32 * 0.985).round() as u32)
            .min(image.width())
            .max(bx1 + 1);
        let band_scale = if content.height > WORK_HEIGHT {
            WORK_HEIGHT as f32 / content.height as f32
        } else {
            1.0
        };
        let work_height = ((content.height as f32 * band_scale).round() as u32).max(1);
        let work_width = ((content.width as f32 * band_scale).round() as u32).max(1);
        let band_work_width = (((bx2 - bx1) as f32 * band_scale).round() as u32).max(1);
        let icon = geometry.relative(60.0, 60.0);
        let mut found = 0;
        for hit in crate::shop_signals::row_hits(image, &geometry) {
            let predicted_y = hit.point.1 + dy;
            let row_work_y =
                (((predicted_y - content.y as i32).max(0) as f32) * band_scale).round() as u32;
            let detected = (content.width > 16 && bx2 > bx1)
                .then(|| {
                    find_buy_button(
                        band,
                        image,
                        [bx1, content.y, bx2 - bx1, content.height],
                        [band_work_width, work_height],
                        row_work_y,
                        work_width,
                    )
                })
                .flatten()
                .map(|(x, y)| {
                    (
                        bx1 + ((x as f32) / band_scale).round() as u32,
                        content.y + ((y as f32) / band_scale).round() as u32,
                    )
                });
            let (buy, evidence) = match detected {
                Some(point) => (point, "购买按钮已在行内重新定位（颜色快路径 + 实测按钮）"),
                None => (
                    ((hit.point.0 + dx).max(0) as u32, predicted_y.max(0) as u32),
                    "购买入口 = 行锚点 + relative(440,55)（按钮未定位）",
                ),
            };
            // 推出来的入口必须落在内容区里：越界说明这条命中是误检，宁可不点。
            if !geometry.contains((buy.0 as i32, buy.1 as i32)) {
                continue;
            }
            let (x, y) = (hit.point.0.max(0) as u32, hit.point.1.max(0) as u32);
            // 只复用独占的证据缓冲，已交给购买流程的帧保持只读。
            use std::fmt::Write;
            let mut detection = Detection::new(
                hit.kind,
                x,
                y,
                icon.0.max(1) as u32,
                icon.1.max(1) as u32,
                1.0,
            )
            .with_buy_position(buy.0, buy.1);
            if found < detections.len() {
                detection.evidences = std::mem::take(&mut detections[found].evidences);
            }
            let proofs = &mut detection.evidences;
            proofs.resize_with(2, || Evidence {
                kind: EvidenceKind::RowColorRule,
                score: 1.0,
                reason: String::new(),
            });
            proofs[0].kind = EvidenceKind::RowColorRule;
            proofs[0].score = 1.0;
            proofs[0].reason.clear();
            write!(
                proofs[0].reason,
                "{} 命中第 {} 行（颜色快路径，跳过模板搜索）",
                hit.rule, hit.row
            )
            .unwrap();
            proofs[1].kind = EvidenceKind::BuyButtonLocated;
            proofs[1].score = if detected.is_some() { 1.0 } else { 0.6 };
            proofs[1].reason.clear();
            proofs[1].reason.push_str(evidence);
            detection.decision = Decision::Confirmed;
            if found < detections.len() {
                detections[found] = detection;
            } else {
                detections.push(detection);
            }
            found += 1;
        }
        detections.truncate(found);
        detections.sort_by_key(|d| d.y);
    }
}

impl FrameCache {
    fn lookup(&mut self, key: u64) -> Option<Arc<ScanOutcome>> {
        if let Some((cached, outcome)) = &self.entry
            && *cached == key
        {
            self.hits += 1;
            return Some(Arc::clone(outcome));
        }
        self.misses += 1;
        None
    }
}

impl ScannerDetector {
    fn recognize(
        image: &RgbImage,
        band: &mut Resampler,
        out: &mut ScanOutcome,
        template: impl FnOnce() -> ScanResult,
    ) {
        Self::color_fast_path(image, band, &mut out.detections);
        if out
            .detections
            .iter()
            .any(|d| d.item_kind != ItemKind::FriendshipBookmark)
        {
            out.reliable_empty = false;
            out.frame_decision = Decision::Confirmed;
            out.best_score = 1.0;
            return;
        }
        let mut result = template();
        if !out.detections.is_empty() {
            result.detections.append(&mut out.detections);
            result.detections.sort_by_key(|hit| hit.y);
            result.reliable_empty = false;
            result.frame_decision = Decision::Confirmed;
            result.best_score = 1.0;
        }
        *out = ScanOutcome {
            detections: result.detections,
            reliable_empty: result.reliable_empty,
            best_score: result.best_score,
            frame_decision: result.frame_decision,
        };
    }
}

impl e7_core::ports::Detector for ScannerDetector {
    fn sold_at(&self, image: &RgbImage, button_y: u32) -> bool {
        crate::shop_signals::sold_at(image, button_y)
    }

    fn sold_icon(&self, image: &RgbImage, y: u32, height: u32) -> bool {
        crate::shop_signals::sold_for_icon(image, y, height)
    }

    fn shelf(&self, image: &RgbImage) -> Option<e7_core::ports::ShelfSamples> {
        let geometry = crate::shop_signals::geometry_for(image)?;
        let mut samples = [0; 64 * 24];
        for (row, line) in samples.as_chunks_mut::<24>().0.iter_mut().enumerate() {
            for (column, sample) in line.iter_mut().enumerate() {
                let (left, top) = geometry.point(
                    555.0 + column as f32 * 4.0,
                    105.0 + row as f32 * 9.0,
                    e7_core::layout::LayoutAnchor::Center,
                );
                let [red, green, blue] = image.get_pixel_checked(left as u32, top as u32)?.0;
                *sample = ((u16::from(red) + 2 * u16::from(green) + u16::from(blue)) / 4) as u8;
            }
        }
        Some(samples)
    }

    fn scan(&self, image: &RgbImage) -> ScanOutcome {
        let key = frame_hash(image);
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = cache.lookup(key) {
            return (*hit).clone();
        }
        let mut band = std::mem::take(&mut cache.band);
        drop(cache);
        let mut result = ScanOutcome::default();
        Self::recognize(image, &mut band, &mut result, || self.scanner.scan(image));
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.band = band;
        cache.entry = Some((key, Arc::new(result.clone())));
        result
    }

    fn scan_shared(&mut self, image: &RgbImage) -> Arc<ScanOutcome> {
        let key = frame_hash(image);
        let cache = self.cache.get_mut().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = cache.lookup(key) {
            return hit;
        }
        let mut result = cache.entry.take().map(|(_, out)| out).unwrap_or_default();
        if Arc::get_mut(&mut result).is_none() {
            result = Arc::default();
        }
        Self::recognize(
            image,
            &mut cache.band,
            Arc::get_mut(&mut result).unwrap(),
            || self.scanner.scan(image),
        );
        cache.entry = Some((key, Arc::clone(&result)));
        result
    }

    fn complete_scan(&self, image: &RgbImage, scan: &mut e7_core::ports::ScanOutcome) {
        // 仅圣约或神秘的颜色命中会跳过模板。友情单独命中已经做过模板搜索。
        let fast_hit = scan.detections.iter().any(|hit| {
            hit.item_kind != ItemKind::FriendshipBookmark
                && hit
                    .evidences
                    .iter()
                    .any(|e| e.kind == EvidenceKind::RowColorRule)
        });
        if !fast_hit {
            return;
        }
        let extra = self.scanner.scan(image);
        if extra.frame_decision == Decision::InvalidFrame {
            scan.frame_decision = Decision::InvalidFrame;
            return;
        }
        for hit in extra.detections {
            let duplicate = scan.detections.iter().any(|existing| {
                existing.item_kind == hit.item_kind
                    && e7_core::shop_flow::same_row(existing.y, hit.y)
            });
            if !duplicate {
                scan.detections.push(hit);
            }
        }
        scan.detections.sort_by_key(|hit| hit.y);
    }

    fn page_signals(&self, image: &image::RgbImage) -> e7_core::ports::PageSignals {
        let mut signals = crate::shop_signals::detect(image);
        // 实机货架必须明确看到同一布局的四行，未知信号不可用于翻页。
        signals.rows_ready = Some(signals.rows_ready == Some(true));
        if signals.screen.is_none() {
            signals.screen = Some(
                crate::shop_signals::shelf_ready(image)
                    && match self.refresh.try_lock() {
                        Ok(mut search) => search.locate(image).is_some(),
                        Err(_) => crate::dialog::find_shop_refresh_button(image).is_some(),
                    },
            );
        }
        signals
    }

    fn icon_confidence(&self) -> f32 {
        self.scanner.hit_confidence
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    #[ignore = "验证本机 D3D11 硬件与 CPU 的全流程输出及耗时"]
    fn hardware_matches_cpu_on_shop_frames() {
        let scanner = IconScanner::embedded().unwrap();
        let mut checks = 0;
        for name in [
            "shop_empty",
            "shop_empty_with_dialogue",
            "shop_with_covenant",
            "shop_with_mystic",
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../tests/fixtures/shop/{name}.png"));
            let image = image::open(path).unwrap().to_rgb8();
            let cpu = scanner.scan_impl(&image, false);
            let gpu = scanner.scan(&image);
            assert_eq!(cpu, gpu);
            let mut samples = [Vec::new(), Vec::new()];
            for round in 0..7 {
                for i in [round % 2, 1 - round % 2] {
                    let start = std::time::Instant::now();
                    std::hint::black_box(scanner.scan_impl(&image, i == 1));
                    samples[i].push(start.elapsed().as_micros());
                }
            }
            for sample in &mut samples {
                sample.sort();
            }
            eprintln!("{name} CPU={}us GPU={}us", samples[0][3], samples[1][3]);
            checks += 8;
        }
        assert_eq!(crate::gpu::completed(), checks, "硬件不可用或已回退");
    }

    #[test]
    fn wide_white_rows_do_not_wrap_and_out_of_range_origins_are_rejected() {
        for width in [22017, 22018] {
            let image = RgbImage::from_pixel(width, 1, Rgb([255; 3]));
            let sum = u64::from(width) * 3 * 255;
            assert_eq!(
                accumulate(&image, &image, 0, 0, 1),
                Some((sum, sum * 255, sum * 255))
            );
            assert_eq!(accumulate_ab(&image, &image, 0, 0, 1), Some(sum * 255));
            assert_eq!(accumulate_ab(&image, &image, u32::MAX, 0, 1), None);
        }
    }

    #[test]
    fn phase_packing_preserves_three_channel_sums_and_scores() {
        let mut seed = 0xba13_df21u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let mut phases = Default::default();
        for case in 0..200 {
            let mut rgb = |_, _| Rgb([next() as u8, next() as u8, next() as u8]);
            let image = RgbImage::from_fn(43 + case % 5, 52 + case % 7, &mut rgb);
            let template = RgbImage::from_fn(1 + case % 25, 1 + case % 27, &mut rgb);
            let sampled = RgbImage::from_fn(
                template.width().div_ceil(3),
                template.height().div_ceil(3),
                |x, y| *template.get_pixel(x * 3, y * 3),
            );
            split_phases(&image, &mut phases);
            for _ in 0..100 {
                let x = next() % (image.width() - template.width() + 1);
                let y = next() % (image.height() - template.height() + 1);
                let phase = &phases[((y % 3) * 3 + x % 3) as usize];
                assert_eq!(
                    accumulate(phase, &sampled, x / 3, y / 3, 1),
                    accumulate(&image, &template, x, y, 3),
                    "seed=0xba13df21 case={case} ({x},{y})"
                );
            }
        }
    }

    #[test]
    fn invalid_capture_is_not_reliable_empty() {
        let scanner = IconScanner::embedded().unwrap();
        let result = scanner.scan(&RgbImage::new(0, 0));
        assert!(!result.reliable_empty);
        assert!(result.detections.is_empty());
    }

    #[test]
    fn frame_hash_distinguishes_different_frames() {
        let a = RgbImage::from_pixel(64, 48, Rgb([10, 20, 30]));
        let b = RgbImage::from_pixel(64, 48, Rgb([10, 20, 31]));
        assert_eq!(frame_hash(&a), frame_hash(&a.clone()));
        assert_ne!(frame_hash(&a), frame_hash(&b));
    }

    #[test]
    fn frame_hash_is_stable_across_sizes() {
        let a = RgbImage::from_pixel(64, 48, Rgb([10, 20, 30]));
        let b = RgbImage::from_pixel(48, 64, Rgb([10, 20, 30]));
        assert_ne!(frame_hash(&a), frame_hash(&b), "尺寸不同必须得到不同哈希");
    }

    /// 把「点积乘法」和「循环框架」的成本分开（默认 `#[ignore]`）。
    ///
    /// 跑法：`cargo test --release -p e7-vision --lib perf_micro -- --ignored --nocapture`
    ///
    /// 背景：粗层加 BPC 剪枝后剪掉了 96% 的位置，耗时却没降。
    /// 这说明瓶颈不在乘法吞吐而在别处——先量出来，再决定改什么。
    #[test]
    #[ignore = "微基准，手动运行"]
    fn perf_micro_accumulate_vs_framework() {
        use std::time::Instant;

        let image = RgbImage::from_fn(183, 642, |x, y| {
            Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
        });
        let coarse_template = RgbImage::from_fn(11, 11, |x, y| {
            Rgb([
                (x * 17 % 256) as u8,
                (y * 13 % 256) as u8,
                ((x * y) % 256) as u8,
            ])
        });
        let fine_template = RgbImage::from_fn(67, 72, |x, y| {
            Rgb([
                (x * 7 % 256) as u8,
                (y * 11 % 256) as u8,
                ((x ^ y) % 256) as u8,
            ])
        });

        let coarse_stats = CorrelationStats::new(&coarse_template, 1);
        let fine_stats = CorrelationStats::new(&fine_template, REFINE_STEP);
        let mut integral = Integral2D::default();
        integral.fill(&image);

        fn time<F: FnMut()>(label: &str, rounds: usize, mut body: F) {
            body();
            let start = Instant::now();
            for _ in 0..rounds {
                body();
            }
            println!("{label:<44} {:?}/次", start.elapsed() / rounds as u32);
        }

        // 1) 粗层整轮（3210 个位置）
        time("粗层整轮（全点积）", 20, || {
            let mut sink = 0.0f32;
            for y in 0..=image.height() - 11 {
                for x in 0..=image.width() - 11 {
                    sink +=
                        correlation_with_stats(&image, &coarse_template, x, y, &coarse_stats, 1);
                }
            }
            std::hint::black_box(sink);
        });

        // 2) 粗层整轮（只有面积表查询，无点积）——框架成本的下界
        time("粗层整轮（仅面积表查询）", 20, || {
            let mut sink = 0u64;
            for y in 0..=image.height() - 11 {
                for x in 0..=image.width() - 11 {
                    let (a, aa) = integral.window(x as usize, y as usize, 11, 11);
                    sink = sink.wrapping_add(a).wrapping_add(aa);
                }
            }
            std::hint::black_box(sink);
        });

        let mut peaks = Vec::new();
        time("粗层整轮（面积表与点积）", 20, || {
            coarse_candidates(
                &image,
                &coarse_template,
                &coarse_stats,
                &integral,
                None,
                &mut peaks,
                false,
            );
            std::hint::black_box(&peaks);
        });

        // 3) 精搜单次（step=3，1656 次乘加）
        time("精搜单次 correlation（step=3）", 20000, || {
            std::hint::black_box(correlation_with_stats(
                &image,
                &fine_template,
                10,
                10,
                &fine_stats,
                REFINE_STEP,
            ));
        });

        // 4) 精搜单次，但只算 a/aa（去掉 ab 的那一次乘法）
        time("精搜单次 accumulate 仅 a/aa", 20000, || {
            let raw = image.as_raw();
            let tpl = fine_template.as_raw();
            let row_bytes = fine_template.width() as usize * 3;
            let (mut a, mut aa) = (0u64, 0u64);
            let mut ty = 0usize;
            while ty < fine_template.height() as usize {
                let start = ((10 + ty) * image.width() as usize + 10) * 3;
                let tstart = ty * row_bytes;
                let row = &raw[start..start + row_bytes];
                let _ = &tpl[tstart..tstart + row_bytes];
                let mut offset = 0usize;
                while offset < row_bytes {
                    for channel in 0..3 {
                        let s = row[offset + channel] as u64;
                        a += s;
                        aa += s * s;
                    }
                    offset += REFINE_STEP as usize * 3;
                }
                ty += REFINE_STEP as usize;
            }
            std::hint::black_box((a, aa));
        });
    }

    /// 逐像素参考实现（改造前的写法），用于校验优化后的 `accumulate` 没有算错。
    fn reference_correlation(
        image: &RgbImage,
        template: &RgbImage,
        x: u32,
        y: u32,
        step: u32,
    ) -> f32 {
        let (mut a, mut b, mut aa, mut bb, mut ab) = (0f64, 0f64, 0f64, 0f64, 0f64);
        let mut count = 0f64;
        for ty in (0..template.height()).step_by(step as usize) {
            for tx in (0..template.width()).step_by(step as usize) {
                let source = image.get_pixel(x + tx, y + ty).0;
                let target = template.get_pixel(tx, ty).0;
                for channel in 0..3 {
                    let s = source[channel] as f64;
                    let t = target[channel] as f64;
                    a += s;
                    b += t;
                    aa += s * s;
                    bb += t * t;
                    ab += s * t;
                    count += 1.0;
                }
            }
        }
        let denominator = ((aa - a * a / count) * (bb - b * b / count)).sqrt();
        if denominator < 1e-9 {
            return 0.0;
        }
        ((ab - a * b / count) / denominator) as f32
    }

    /// 优化后的实现必须与逐像素参考实现在**任意位置、任意步长**上一致。
    ///
    /// 这条测试是为了防住一个真实踩过的坑：优化后位置找对了、分数却从 0.869 掉到
    /// 0.715，导致识别为空——只看"能不能检出"是发现不了的。
    #[test]
    fn accumulate_matches_reference_on_realistic_data() {
        // 造一张有结构的图：渐变背景 + 一块高对比区域。
        let mut image = RgbImage::new(160, 120);
        for y in 0..120 {
            for x in 0..160 {
                let base = ((x * 3 + y * 2) % 200) as u8;
                let value = if (40..80).contains(&x) && (30..70).contains(&y) {
                    base.wrapping_add(120)
                } else {
                    base
                };
                image.put_pixel(x, y, Rgb([value, value.wrapping_mul(3), 255 - value]));
            }
        }
        let mut template = RgbImage::new(24, 20);
        for y in 0..20 {
            for x in 0..24 {
                let value = ((x * 11 + y * 7) % 256) as u8;
                template.put_pixel(x, y, Rgb([value, 255 - value, value / 2]));
            }
        }

        for step in [1u32, 2] {
            for (x, y) in [(0u32, 0u32), (7, 5), (40, 30), (136, 100)] {
                let expected = reference_correlation(&image, &template, x, y, step);
                let actual = correlation(&image, &template, x, y, step);
                assert!(
                    (expected - actual).abs() < 1e-4,
                    "step={step} ({x},{y}): 参考 {expected:.6} vs 实现 {actual:.6}"
                );
            }
        }
    }

    #[test]
    fn normalized_correlation_does_not_match_flat_color() {
        let source = RgbImage::from_pixel(12, 12, Rgb([100, 100, 100]));
        let template = RgbImage::from_pixel(4, 4, Rgb([100, 100, 100]));
        assert_eq!(correlation(&source, &template, 0, 0, 1), 0.0);
    }

    // -----------------------------------------------------------------------
    // 属性测试：用确定性 PRNG 跑随机输入（不引入 proptest 依赖）。
    // -----------------------------------------------------------------------

    /// xorshift64*：种子固定，失败可复现。
    struct Rng(u64);

    impl Rng {
        fn new(seed: u64) -> Self {
            Self(seed | 1)
        }

        fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            x.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }

        fn range(&mut self, low: u32, high: u32) -> u32 {
            low + (self.next_u64() % (high - low + 1) as u64) as u32
        }
    }

    fn random_image(rng: &mut Rng, width: u32, height: u32) -> RgbImage {
        let mut image = RgbImage::new(width, height);
        for y in 0..height {
            for x in 0..width {
                image.put_pixel(
                    x,
                    y,
                    Rgb([
                        rng.next_u64() as u8,
                        rng.next_u64() as u8,
                        rng.next_u64() as u8,
                    ]),
                );
            }
        }
        image
    }

    /// 已修 bug → 属性：`accumulate` 在**任意步长**下都必须与逐像素参考实现一致。
    ///
    /// 历史：`offset += step * 3` 只是跳到下一个采样像素，早先漏了通道循环，
    /// 只累加了 R 通道——精搜分数虚低（0.869 → 0.715），三张夹具全部漏检。
    /// 只看「能不能检出」发现不了这种 bug，必须对分数本身做等价断言。
    #[test]
    fn accumulate_matches_reference_for_any_step_and_offset() {
        let mut rng = Rng::new(0xa11c_e001);
        for round in 0..60 {
            let width = rng.range(24, 48);
            let height = rng.range(20, 40);
            let image = random_image(&mut rng, width, height);
            let tw = rng.range(2, 12);
            let th = rng.range(2, 10);
            let template = random_image(&mut rng, tw, th);
            let step = rng.range(1, 4);
            let x = rng.range(0, width - tw);
            let y = rng.range(0, height - th);

            let expected = reference_correlation(&image, &template, x, y, step);
            let actual = correlation(&image, &template, x, y, step);
            assert!(
                (expected - actual).abs() < 1e-4,
                "round={round} step={step} ({x},{y}) {tw}x{th}: 参考 {expected:.6} vs 实现 {actual:.6}"
            );
        }
    }

    /// 不变量：归一化互相关必须落在 [-1, 1]。
    ///
    /// 越界意味着分母用了错误的窗口能量，后续所有阈值比较都失去意义。
    #[test]
    fn normalized_correlation_is_bounded() {
        let mut rng = Rng::new(0xa11c_e002);
        for round in 0..80 {
            let width = rng.range(16, 40);
            let height = rng.range(16, 40);
            let image = random_image(&mut rng, width, height);
            let tw = rng.range(2, 10);
            let th = rng.range(2, 10);
            let template = random_image(&mut rng, tw, th);
            let x = rng.range(0, width - tw);
            let y = rng.range(0, height - th);
            let score = correlation(&image, &template, x, y, 1);
            assert!(
                (-1.0..=1.0).contains(&score),
                "round={round}: 相关系数 {score} 越出 [-1,1]"
            );
        }
    }

    /// 不变量：把模板原样嵌进图像时，自相关必须接近 1。
    ///
    /// 这条守的是「分数口径」：如果分母用了采样点不同的窗口，
    /// 自相关就不会是 1，精搜会在正确位置上给出错误分数。
    #[test]
    fn self_correlation_is_close_to_one() {
        let mut rng = Rng::new(0xa11c_e003);
        for round in 0..40 {
            let tw = rng.range(4, 12);
            let th = rng.range(4, 12);
            let template = random_image(&mut rng, tw, th);
            let mut image = random_image(&mut rng, 40, 40);
            let (px, py) = (rng.range(0, 40 - tw), rng.range(0, 40 - th));
            for y in 0..th {
                for x in 0..tw {
                    image.put_pixel(px + x, py + y, *template.get_pixel(x, y));
                }
            }
            for step in [1u32, 2, 3] {
                let score = correlation(&image, &template, px, py, step);
                assert!(
                    score > 0.99,
                    "round={round} step={step}: 自相关应接近 1，实际 {score}"
                );
            }
        }
    }

    /// 已修 bug → 属性：帧哈希必须对**任意单字节变化**敏感。
    ///
    /// 历史：缓存用帧哈希判定「画面没变」，一旦碰撞就会拿着上一帧的检测结果
    /// 继续点——表现为「点错位置」，而且日志里一切正常。
    /// 注释里明确写了「宁可多花时间，也不要因几乎相同的帧碰撞」。
    #[test]
    fn frame_hash_detects_any_single_byte_change() {
        let mut rng = Rng::new(0xa11c_e004);
        for round in 0..40 {
            let width = rng.range(8, 24);
            let height = rng.range(8, 24);
            let image = random_image(&mut rng, width, height);
            let base = frame_hash(&image);

            // 在随机位置翻一个字节（含首、尾两个边界）。
            let mut mutated = image;
            let (w, h) = mutated.dimensions();
            let x = rng.range(0, w - 1);
            let y = rng.range(0, h - 1);
            let channel = rng.range(0, 2) as usize;
            let mut pixel = mutated.get_pixel(x, y).0;
            pixel[channel] = pixel[channel].wrapping_add(1);
            mutated.put_pixel(x, y, Rgb(pixel));

            assert_ne!(
                base,
                frame_hash(&mutated),
                "round={round}: 改一个字节后哈希不应相同 (改在 {x},{y} 通道 {channel})"
            );
        }
    }

    /// 属性测试（不变量：模板缓存与逐帧重算逐位一致，且跨分辨率切换不串缓存）。
    #[test]
    fn prepared_template_cache_is_exact_across_heights() {
        let scanner = IconScanner::embedded().unwrap();
        for height in [680u32, 720, 680, 900, 680] {
            let first = scanner.prepared_for(height);
            let second = scanner.prepared_for(height);
            assert!(
                Arc::ptr_eq(&first, &second),
                "height={height} should hit cache"
            );
            let fresh = IconScanner::embedded().unwrap().prepared_for(height);
            assert_eq!(first.len(), fresh.len());
            for (a, b) in first.iter().zip(fresh.iter()) {
                assert_eq!(a.kind, b.kind);
                assert_eq!(a.template.dimensions(), b.template.dimensions());
                assert_eq!(a.template.as_raw(), b.template.as_raw());
                assert_eq!(a.coarse_template.as_raw(), b.coarse_template.as_raw());
            }
        }
    }

    /// 不变量：帧哈希对尺寸敏感——像素数据相同但尺寸不同的两帧不能撞。
    #[test]
    fn frame_hash_is_sensitive_to_dimensions() {
        let flat = Rgb([7, 11, 13]);
        assert_ne!(
            frame_hash(&RgbImage::from_pixel(8, 8, flat)),
            frame_hash(&RgbImage::from_pixel(8, 9, flat))
        );
        assert_ne!(
            frame_hash(&RgbImage::from_pixel(8, 8, flat)),
            frame_hash(&RgbImage::from_pixel(9, 8, flat))
        );
    }
}
