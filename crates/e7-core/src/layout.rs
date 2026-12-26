//! 动作坐标解析：**实时识别 → 本轮学到 → 用户校准 → 比例兜底**。
//!
//! 比例锚点迁移自 Solunium/Epic-Seven-E7-Secret-Shop-Refresh 的 ADB 实现
//! （游戏内 1920x1080 坐标系）。原实现的点击位置全部是窗口尺寸的固定比例，
//! 因此**不需要用户预设坐标**。
//!
//! 只搬「点哪里」，不搬「怎么点」：本项目的输入层仍然走窗口消息
//! （`PostMessage`），不抢前台、不移动用户鼠标；原实现的 `pyautogui` 前台
//! 真实鼠标、双击、以及 `random_offset` 随机抖动（反检测规避用途）都没有移植。
//!
//! 比例锚点与识别 ROI 的一致性由 `e7-vision/tests/ratio_anchor_consistency.rs`
//! 守着——两边任何一侧被改动而不再重合，测试就会失败。

use crate::config::Point;

/// 参考分辨率：原实现 ADB 版的游戏内坐标系。
pub const REFERENCE_WIDTH: f32 = 1920.0;
pub const REFERENCE_HEIGHT: f32 = 1080.0;

/// 游戏 UI 的设计坐标系（Android 版 `recognition/geometry.lua`：1280x720）。
///
/// **这是全项目唯一的逻辑坐标系**：颜色规则、比例锚点、点击兜底全部以它为单位，
/// 再由 [`FrameGeometry`] 一次性换算成截图/客户区像素。
pub const GAME_WIDTH: f32 = 1280.0;
pub const GAME_HEIGHT: f32 = 720.0;

/// 超宽视口上限（`geometry.lua` 的 `MAX_VIEW_WIDTH`）。
///
/// 屏宽比 16:9 更宽时，游戏把额外的横向空间加进"视野"，`right` 锚点因此右移；
/// 超过 1580 逻辑像素后不再继续外扩。
pub const MAX_VIEW_WIDTH: f32 = 1580.0;

/// 参考宽高比（16:9）。游戏画面按此比例渲染。
pub const REFERENCE_ASPECT: f32 = REFERENCE_WIDTH / REFERENCE_HEIGHT;

/// 一个比例锚点（相对游戏内容区，取值 0~1）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ratio {
    pub x: f32,
    pub y: f32,
}

impl Ratio {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// 商店左下角「立即更新」按钮。原实现 `clickRefresh`。
///
/// 实测校准（`tests/fixtures/shop/*.png`，2880x1704）：按钮中心 x=489，
/// `0.1698 * 2880 = 489.0` 完全吻合。
pub const REFRESH: Ratio = Ratio::new(0.1698, 0.9138);
/// 刷新确认弹窗的确认按钮。原实现 `clickRefresh` 的确认步骤。
pub const REFRESH_CONFIRM: Ratio = Ratio::new(0.5828, 0.6411);
/// 购买弹窗的确认按钮。原实现 `clickBuy` 的确认步骤。
///
/// 实测校准（`purchase_dialog_wrong_item.png`）：绿色按钮横跨 x 1358..2012，
/// 中心 x=1685 → `0.5851`；纵向中心 y=1209 → `0.7095`。原实现的
/// (0.5677, 0.7037) 落在按钮内（x 偏左约 50px），保留原值以维持与上游可对照。
pub const PURCHASE_CONFIRM: Ratio = Ratio::new(0.5677, 0.7037);
/// 上滑起点（列表区域中部）。原实现 `input swipe` 的起点。
pub const SCROLL_START: Ratio = Ratio::new(0.6250, 0.7481);
/// 上滑终点。原实现 `input swipe` 的终点。
pub const SCROLL_END: Ratio = Ratio::new(0.6250, 0.3629);

/// 取消购买按钮相对确认按钮的横向比例。
///
/// 沿用 Python 版的推算方式（取消在确认左侧），没有独立的比例锚点：
/// 原实现根本没有「取消购买」这一步，它不做弹窗内容校验，也就没有取消的需求。
pub const CANCEL_X_FACTOR: f32 = 0.64;

/// 坐标来源。用于日志与诊断——**必须能看出这个点是猜的还是量的**。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointSource {
    /// 当前帧里实测到的（最可信）。
    Detected,
    /// 本轮早先实测到并缓存下来的。
    Learned,
    /// 用户在设置页填写或 `calibrate` 探测并保存的。
    Calibrated,
    /// Android 版 `geometry.lua` 的逻辑点（1280x720 设计坐标）经几何换算得到。
    Design,
    /// 比例兜底（不需要任何预设，但精度取决于窗口与游戏布局是否吻合）。
    Ratio,
}

impl PointSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Detected => "实时识别",
            Self::Learned => "本轮学到",
            Self::Calibrated => "用户校准",
            Self::Design => "安卓坐标",
            Self::Ratio => "比例兜底",
        }
    }

    /// 是否来自实际像素（而不是配置或估算）。
    pub fn is_measured(self) -> bool {
        matches!(self, Self::Detected | Self::Learned)
    }
}

/// 解析结果：坐标 + 来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedPoint {
    pub point: Point,
    pub source: PointSource,
}

/// 游戏画面在窗口客户区里实际占据的矩形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// 客户区与游戏画面宽高比不一致时的映射方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AspectMode {
    /// 按截图像素推断内容区（默认）。
    ///
    /// 有截图时走黑边/绿条推断（[`ContentRect::infer_from_image`]），
    /// 没有截图时退化成"宽高比明显不是 16:9 就按内接算"。
    ///
    /// **为什么不再默认铺满**：模拟器/客户端是否铺满窗口无法从窗口尺寸推断——
    /// 同一个 2880x1704 的客户区，可以画成铺满（1.69:1），
    /// 也可以是 16:9 居中加黑边。只有像素能回答。猜错一次，
    /// 颜色命中的位置和点击位置就会整体错开几十像素，而且错得"看起来正常"。
    #[default]
    Auto,
    /// 按比例铺满整个客户区。
    ///
    /// 仓库里的真实截图（2880x1704，1.69:1）就是这一档：刷新按钮实测 y=1561，
    /// `0.9138 * 1704 = 1557` 吻合；若按 16:9 内接会凭空加 42px 上黑边，
    /// 把 y 顶到 1522——偏 39px。
    Stretch,
    /// 按 16:9 等比内接，多出来的部分当作黑边。
    ///
    /// 模拟器里选了「保持宽高比 / 原始比例」时用这个。宽高比本来就是 16:9 时，
    /// 它与 `Stretch` **完全等价**。
    Letterbox,
}

impl AspectMode {
    pub fn parse(value: &str) -> Self {
        match value {
            "stretch" => Self::Stretch,
            "letterbox" => Self::Letterbox,
            _ => Self::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Stretch => "stretch",
            Self::Letterbox => "letterbox",
        }
    }

    /// 是否允许用截图推断内容区（只有 `Auto` 会）。
    pub fn wants_image_inference(self) -> bool {
        self == Self::Auto
    }
}

impl ContentRect {
    /// 铺满整幅客户区的内容矩形。
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    /// 按客户区尺寸与映射方式算出游戏内容区。
    ///
    /// 尺寸过小（拿不到有意义的布局）时返回 `None`——宁可让调用方报错，
    /// 也不要用一个除零或零尺寸的矩形去算坐标。
    ///
    /// `Auto` 在**没有截图**时只能按"游戏铺满客户区"处理：凭空加一圈黑边
    /// 比不加更糟（每个坐标都会整体偏移）。有截图时请用
    /// [`Self::infer_from_image`]，那才看得见黑边。
    pub fn fit(client_width: u32, client_height: u32, mode: AspectMode) -> Option<Self> {
        if client_width < 16 || client_height < 16 {
            return None;
        }
        if mode != AspectMode::Letterbox {
            return Some(Self {
                x: 0,
                y: 0,
                width: client_width,
                height: client_height,
            });
        }

        let client_aspect = client_width as f32 / client_height as f32;
        if client_aspect > REFERENCE_ASPECT {
            // 客户区更宽：以高度为准，左右留黑边。
            let width = (client_height as f32 * REFERENCE_ASPECT).round() as u32;
            let width = width.clamp(1, client_width);
            Some(Self {
                x: (client_width - width) / 2,
                y: 0,
                width,
                height: client_height,
            })
        } else {
            // 客户区更高（或正好）：以宽度为准，上下留黑边。
            let height = (client_width as f32 / REFERENCE_ASPECT).round() as u32;
            let height = height.clamp(1, client_height);
            Some(Self {
                x: 0,
                y: (client_height - height) / 2,
                width: client_width,
                height,
            })
        }
    }

    /// 从**截图**推断游戏内容区（`AspectMode` 为 `Auto` 时使用）。
    ///
    /// 两个判据：
    /// 1. 四边的近黑边框（模拟器/客户端加的黑边就是纯黑）——**直接证据**，
    ///    判到就采信；
    /// 2. 顶部绿条的横向跨度（游戏自绘的绿条只覆盖内容区，不覆盖黑边）——
    ///    用来把内容区左右端再收紧一点。
    ///
    /// 没有任何黑边时返回整帧：那就是"游戏铺满窗口"，同样是从像素读出来的结论，
    /// **不能**再按 16:9 内接去猜，否则会凭空加一圈黑边、把所有坐标推偏。
    /// 推断失败（尺寸太小 / 整幅全黑）时回落到 [`Self::fit`] 的宽高比判定。
    pub fn infer_from_image(image: &image::RgbImage) -> Option<Self> {
        let (width, height) = image.dimensions();
        let fallback = || Self::fit(width, height, AspectMode::Auto);
        let Some(mut rect) = border_rect(image) else {
            return fallback();
        };
        // 黑边最多吃掉一半——再多说明这不是黑边，而是深色 UI。
        if rect.width < width / 2 || rect.height < height / 2 {
            return fallback();
        }
        // 至少要缩掉 1% 才算"看到黑边"：1px 的深色描边不是黑边。
        let bars = rect.width + width / 100 < width || rect.height + height / 100 < height;
        if !bars {
            return Some(ContentRect {
                x: 0,
                y: 0,
                width,
                height,
            });
        }
        // 黑边是**居中**的：左右（上下）留白必须对称，容差 2%。
        //
        // 这一条挡的是"大面积深色 UI 被当成黑边"：一张几乎全黑的截图
        // 会让四边扫描一路吃进画面中间，得到一个又小又偏的矩形——
        // 它不对称，所以在这里被拒绝，回到宽高比兜底。
        let left_gap = rect.x;
        let right_gap = width - (rect.x + rect.width);
        let top_gap = rect.y;
        let bottom_gap = height - (rect.y + rect.height);
        let tol_x = ((width as f32) * 0.02).max(2.0) as u32;
        let tol_y = ((height as f32) * 0.02).max(2.0) as u32;
        if left_gap.abs_diff(right_gap) > tol_x || top_gap.abs_diff(bottom_gap) > tol_y {
            return fallback();
        }
        // 绿条比黑边更贴近真相：它的左右端就是内容区的左右端。
        if let Some((green_left, green_right)) = green_strip_span(image) {
            let left = rect.x.max(green_left);
            let right = (rect.x + rect.width).min(green_right.saturating_add(1));
            if right > left && right - left >= width / 2 {
                rect.x = left;
                rect.width = right - left;
            }
        }
        Some(rect)
    }

    /// 按当前模式解析一帧截图的内容区（`Auto` 才做像素推断）。
    pub fn for_frame(image: &image::RgbImage, mode: AspectMode) -> Option<Self> {
        if mode.wants_image_inference() {
            Self::infer_from_image(image)
        } else {
            Self::fit(image.width(), image.height(), mode)
        }
    }

    /// 把比例锚点映射到客户区坐标。
    pub fn point(&self, ratio: Ratio) -> Point {
        let x = self.x as f32 + self.width as f32 * ratio.x.clamp(0.0, 1.0);
        let y = self.y as f32 + self.height as f32 * ratio.y.clamp(0.0, 1.0);
        (x.round() as i32, y.round() as i32)
    }

    /// 把一个实测的客户区坐标**归一化**成比例。
    ///
    /// 这是「自适应」的关键：学到的东西存成比例而不是像素，
    /// 窗口尺寸一变（换分辨率、改窗口大小）它就跟着缩放，不需要重新校准。
    pub fn ratio_of(&self, point: Point) -> Option<Ratio> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        let x = (point.0 as f32 - self.x as f32) / self.width as f32;
        let y = (point.1 as f32 - self.y as f32) / self.height as f32;
        // 落在内容区之外的实测点没有参考价值，宁可丢掉也不要污染比例。
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return None;
        }
        Some(Ratio::new(x, y))
    }

    /// 内容区是否与整个客户区重合（即没有黑边）。
    pub fn fills_client(&self, client_width: u32, client_height: u32) -> bool {
        self.x == 0 && self.y == 0 && self.width == client_width && self.height == client_height
    }
}

/// 近黑判定：模拟器/客户端加的黑边是纯黑（±少量压缩噪声）。
fn is_near_black(pixel: &image::Rgb<u8>) -> bool {
    let [r, g, b] = pixel.0;
    r.max(g).max(b) <= 20
}

/// 从四边剥掉近黑边框，返回剩下的矩形（`None` 表示整幅都是黑的）。
fn border_rect(image: &image::RgbImage) -> Option<ContentRect> {
    let (width, height) = image.dimensions();
    if width < 16 || height < 16 {
        return None;
    }
    // 一行/一列里 ≥97% 是近黑才算黑边：游戏 UI 里也有大面积深色，
    // 但不会同时满足"整行整列"和"贴着窗口边缘"。
    let row_is_bar = |y: u32| -> bool {
        let mut dark = 0u32;
        for x in 0..width {
            if is_near_black(image.get_pixel(x, y)) {
                dark += 1;
            }
        }
        dark * 100 >= width * 97
    };
    let column_is_bar = |x: u32| -> bool {
        let mut dark = 0u32;
        for y in 0..height {
            if is_near_black(image.get_pixel(x, y)) {
                dark += 1;
            }
        }
        dark * 100 >= height * 97
    };

    let mut top = 0;
    while top < height / 2 && row_is_bar(top) {
        top += 1;
    }
    let mut bottom = height;
    while bottom > top + height / 2 && row_is_bar(bottom - 1) {
        bottom -= 1;
    }
    let mut left = 0;
    while left < width / 2 && column_is_bar(left) {
        left += 1;
    }
    let mut right = width;
    while right > left + width / 2 && column_is_bar(right - 1) {
        right -= 1;
    }
    if right <= left || bottom <= top {
        return None;
    }
    Some(ContentRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

/// 顶部绿条的横向跨度（`x` 左端, `x` 右端），判不出来返回 `None`。
///
/// 游戏自绘的绿条铺满内容区、不铺黑边，所以它的两端就是内容区的两端——
/// 比"按宽高比猜"更接近真相。只扫描顶部 1/8（最多 120 行）。
pub fn green_strip_span(image: &image::RgbImage) -> Option<(u32, u32)> {
    let (width, height) = image.dimensions();
    if width < 16 || height < 16 {
        return None;
    }
    let mut span: Option<(u32, u32)> = None;
    for y in 0..(height / 8).min(120) {
        let mut left = width;
        let mut right = 0u32;
        let mut green = 0u32;
        for x in 0..width {
            let pixel = image.get_pixel(x, y);
            let [r, g, b] = pixel.0.map(u32::from);
            if g > 160 && g > r + 55 && g > b + 55 {
                green += 1;
                left = left.min(x);
                right = right.max(x);
            }
        }
        // 至少 40% 宽度是绿，才算"绿条行"。
        if green * 100 >= width * 40 && right > left {
            span = Some((left, right));
            break;
        }
    }
    span
}

/// 逻辑锚点（对应 `geometry.lua` 的 `anchor` 参数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayoutAnchor {
    /// 以内容区左边为基准（返回按钮这类贴左的元素）。
    Left,
    /// 以内容区中心为基准（默认）。
    #[default]
    Center,
    /// 以内容区右边为基准（货币、角标这类贴右的元素）。
    Right,
}

/// 设计坐标系里的一个点（单位：1280x720 逻辑像素）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesignPoint {
    pub x: f32,
    pub y: f32,
    pub anchor: LayoutAnchor,
}

impl DesignPoint {
    pub const fn new(x: f32, y: f32, anchor: LayoutAnchor) -> Self {
        Self { x, y, anchor }
    }
}

// ---------------------------------------------------------------------------
// Android 逻辑点（catalog.lua / workflows 的原始坐标，1280x720）
// ---------------------------------------------------------------------------

/// 商店左下角「立即更新」按钮（`skills/refresh.lua`：`point(214,655)`）。
pub const REFRESH_ENTRY: DesignPoint = DesignPoint::new(214.0, 655.0, LayoutAnchor::Center);
/// 上滑起点（`skills/scroll.lua`：`point(850,600)`）。
pub const SCROLL_FROM: DesignPoint = DesignPoint::new(850.0, 600.0, LayoutAnchor::Center);
/// 上滑终点（`skills/scroll.lua`：`point(850,200)`）。
pub const SCROLL_TO: DesignPoint = DesignPoint::new(850.0, 200.0, LayoutAnchor::Center);
/// 购买入口相对商品行锚点的偏移（`skills/purchase.lua`：`relative(440,55)`）。
pub const PURCHASE_ENTRY_OFFSET: (f32, f32) = (440.0, 55.0);

/// 一帧的统一坐标变换。
///
/// 这是 `recognition/geometry.lua` 的 Rust 版：**颜色规则和点击共用同一个实例**，
/// 因此"颜色在画面上命中的位置"和"点击落下的位置"永远是同一套换算。
///
/// 换算关系（与 Lua 逐项对应）：
/// - `scale = min(宽/1280, 高/720)`，等比缩放；
/// - `content` 之内再居中：`ox/oy` 是内容区里的黑边偏移；
/// - `viewWidth = clamp(宽*720/高, 1280, MAX_VIEW_WIDTH)` 决定左右锚点的额外外扩。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameGeometry {
    /// 内容区（截图/客户区坐标）。
    pub content: ContentRect,
    scale: f32,
    horizontal: f32,
    ox: f32,
    oy: f32,
    view_width: f32,
    left_offset: f32,
    center_offset: f32,
    right_offset: f32,
}

impl FrameGeometry {
    /// 由内容区构造。尺寸非法时返回 `None`（调用方不该猜坐标）。
    pub fn from_content(content: ContentRect) -> Option<Self> {
        if content.width < 16 || content.height < 16 {
            return None;
        }
        let width = content.width as f32;
        let height = content.height as f32;
        let scale = (width / GAME_WIDTH).min(height / GAME_HEIGHT);
        if !(scale.is_finite() && scale > 0.0) {
            return None;
        }
        let ox = content.x as f32 + (width - GAME_WIDTH * scale) / 2.0;
        let oy = content.y as f32 + (height - GAME_HEIGHT * scale) / 2.0;
        // 对应 geometry.lua 的 viewWidth / viewBaseLeft / viewBaseRight。
        let view_width = (width * GAME_HEIGHT / height)
            .floor()
            .clamp(GAME_WIDTH, MAX_VIEW_WIDTH);
        let view_base_left = -((view_width - GAME_WIDTH) / 2.0).max(0.0);
        let view_base_right = view_width + view_base_left;
        Some(Self {
            content,
            scale,
            horizontal: scale,
            ox,
            oy,
            view_width,
            left_offset: ox + view_base_left * scale,
            center_offset: ox,
            right_offset: ox + (view_base_right - GAME_WIDTH) * scale,
        })
    }

    /// 由一帧截图构造：`Auto` 会先从像素里推断内容区。
    pub fn for_frame(image: &image::RgbImage, mode: AspectMode) -> Option<Self> {
        Self::from_content(ContentRect::for_frame(image, mode)?)
    }

    /// 由客户区尺寸构造（没有截图时用；`Auto` 只按宽高比判断）。
    pub fn for_client(width: u32, height: u32, mode: AspectMode) -> Option<Self> {
        Self::from_content(ContentRect::fit(width, height, mode)?)
    }

    /// 仅供已由像素证据确认的非等比拉伸画面使用。
    pub fn stretched(content: ContentRect) -> Option<Self> {
        let mut g = Self::from_content(content)?;
        g.scale = content.height as f32 / GAME_HEIGHT;
        g.horizontal = content.width as f32 / GAME_WIDTH;
        g.ox = content.x as f32;
        g.oy = content.y as f32;
        g.left_offset = g.ox;
        g.center_offset = g.ox;
        g.right_offset = g.ox;
        g.view_width = GAME_WIDTH;
        Some(g)
    }

    pub fn horizontal_scale(&self) -> f32 {
        self.horizontal
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn view_width(&self) -> f32 {
        self.view_width
    }

    fn offset(&self, anchor: LayoutAnchor) -> f32 {
        match anchor {
            LayoutAnchor::Left => self.left_offset,
            LayoutAnchor::Center => self.center_offset,
            LayoutAnchor::Right => self.right_offset,
        }
    }

    /// 逻辑点 → 截图/客户区像素（与 `geometry.lua` 的 `g.point` 一致）。
    pub fn point(&self, x: f32, y: f32, anchor: LayoutAnchor) -> Point {
        (
            (x * self.horizontal + self.offset(anchor)).round() as i32,
            (y * self.scale + self.oy).round() as i32,
        )
    }

    /// 逻辑偏移 → 像素偏移（`g.relative`）。
    ///
    /// 只缩放、不加偏移：用于"在已实测的点旁边再挪 440 逻辑像素"这种场景。
    pub fn relative(&self, dx: f32, dy: f32) -> Point {
        (
            (dx * self.horizontal).round() as i32,
            (dy * self.scale).round() as i32,
        )
    }

    /// 设计锚点 → 像素。
    pub fn design(&self, point: DesignPoint) -> Point {
        self.point(point.x, point.y, point.anchor)
    }

    /// 像素 → 逻辑点（`g.logical`）：实测点回到设计坐标系，便于审计与学习。
    pub fn logical(&self, x: f32, y: f32, anchor: LayoutAnchor) -> (f32, f32) {
        (
            (x - self.offset(anchor)) / self.horizontal,
            (y - self.oy) / self.scale,
        )
    }

    /// 像素点是否落在内容区里（点击兜底前必须过这一关）。
    pub fn contains(&self, point: Point) -> bool {
        let (x, y) = point;
        x >= self.content.x as i32
            && y >= self.content.y as i32
            && x < (self.content.x + self.content.width) as i32
            && y < (self.content.y + self.content.height) as i32
    }
}

/// 可以在运行期「学到」的锚点。
///
/// 只收那些**能在画面上实测到**的按钮。`Refresh` 虽然每次都实时定位，
/// 但仍然可以被记住——识别偶发失败时，「本轮学到」比出厂比例更贴近真实布局。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Anchor {
    Refresh,
    RefreshConfirm,
    PurchaseConfirm,
}

impl Anchor {
    pub fn label(self) -> &'static str {
        match self {
            Self::Refresh => "刷新按钮",
            Self::RefreshConfirm => "刷新确认",
            Self::PurchaseConfirm => "购买确认",
        }
    }

    /// 该锚点的出厂比例兜底值。
    pub fn ratio(self) -> Ratio {
        match self {
            Self::Refresh => REFRESH,
            Self::RefreshConfirm => REFRESH_CONFIRM,
            Self::PurchaseConfirm => PURCHASE_CONFIRM,
        }
    }

    /// 该锚点在 Android 设计坐标系里的逻辑点（没有对应点时为 `None`）。
    ///
    /// 弹窗内的确认按钮没有固定设计点：它由弹窗规则在当前帧里量出来，
    /// 量不到时才轮到实测比例兜底——所以这里只给按钮类锚点。
    pub fn design(self) -> Option<DesignPoint> {
        match self {
            Self::Refresh => Some(REFRESH_ENTRY),
            Self::RefreshConfirm | Self::PurchaseConfirm => None,
        }
    }
}

/// 本轮从画面上实测到的锚点比例。
///
/// 存的是**比例**不是像素，因此窗口尺寸变化后仍然有效——这就是「自适应」的实现。
#[derive(Debug, Clone, Default)]
pub struct LearnedAnchors {
    refresh: Option<Ratio>,
    refresh_confirm: Option<Ratio>,
    purchase_confirm: Option<Ratio>,
}

impl LearnedAnchors {
    pub fn get(&self, anchor: Anchor) -> Option<Ratio> {
        match anchor {
            Anchor::Refresh => self.refresh,
            Anchor::RefreshConfirm => self.refresh_confirm,
            Anchor::PurchaseConfirm => self.purchase_confirm,
        }
    }

    /// 记录一次实测。实测点落在内容区之外时忽略（那是误检，不该被记住）。
    pub fn record(&mut self, anchor: Anchor, point: Point, content: &ContentRect) {
        let Some(ratio) = content.ratio_of(point) else {
            return;
        };
        let slot = match anchor {
            Anchor::Refresh => &mut self.refresh,
            Anchor::RefreshConfirm => &mut self.refresh_confirm,
            Anchor::PurchaseConfirm => &mut self.purchase_confirm,
        };
        *slot = Some(ratio);
    }

    /// 实测值无效时清掉，避免一直用错误的缓存。
    pub fn clear(&mut self, anchor: Anchor) {
        match anchor {
            Anchor::Refresh => self.refresh = None,
            Anchor::RefreshConfirm => self.refresh_confirm = None,
            Anchor::PurchaseConfirm => self.purchase_confirm = None,
        }
    }

    pub fn clear_all(&mut self) {
        self.refresh = None;
        self.refresh_confirm = None;
        self.purchase_confirm = None;
    }

    pub fn is_empty(&self) -> bool {
        self.refresh.is_none() && self.refresh_confirm.is_none() && self.purchase_confirm.is_none()
    }

    /// 把学到的比例映射回**当前**客户区坐标。
    ///
    /// 这就是「自适应」的落点：记录时是比例，读取时按当下尺寸换算，
    /// 因此中途改窗口大小/换分辨率不会让学到的坐标失效。
    pub fn point(&self, anchor: Anchor, content: &ContentRect) -> Option<Point> {
        self.get(anchor).map(|ratio| content.point(ratio))
    }
}

/// 把「可能为 `(0,0)` 的占位值」归一成 `None`。
///
/// 配置里缺省的坐标被序列化成 `(0,0)`，但 `(0,0)` 是客户区左上角，
/// 不是一个合法按钮位置——必须当成「没填」。
pub fn normalize(point: Option<Point>) -> Option<Point> {
    match point {
        Some((0, 0)) | None => None,
        other => other,
    }
}

/// 五级解析链。
///
/// 顺序是**有意**的：
/// 1. `detected`——当前帧实测，永远优先；
/// 2. `learned`——本轮早先从同一窗口实测到的（存的是比例，窗口变了也有效）；
/// 3. `calibrated`——用户显式保存过的；
/// 4. `design`——Android 版 `geometry.lua` 的逻辑点经同一套几何换算得到；
/// 5. `ratio`——谁都没给的时候的出厂兜底，保证"不设坐标也能跑"。
///
/// 第 4 级是「统一坐标变换」的落点：它和颜色规则走同一个 [`FrameGeometry`]，
/// 因此窗口不是 16:9、画面带黑边时也不会把点算到黑边上去。
///
/// 代价写在 README 的「已知风险」里：`learned` 如果来自一次误检，
/// 会在本轮内一直压住用户校准值；它的安全网是状态机的停滞保护与失败记录器。
pub fn resolve_point(
    detected: Option<Point>,
    learned: &LearnedAnchors,
    anchor: Anchor,
    calibrated: Option<Point>,
    content: &ContentRect,
) -> ResolvedPoint {
    if let Some(point) = detected {
        return ResolvedPoint {
            point,
            source: PointSource::Detected,
        };
    }
    if let Some(point) = learned.point(anchor, content) {
        return ResolvedPoint {
            point,
            source: PointSource::Learned,
        };
    }
    if let Some(point) = normalize(calibrated) {
        return ResolvedPoint {
            point,
            source: PointSource::Calibrated,
        };
    }
    if let Some(design) = anchor.design() {
        if let Some(geometry) = FrameGeometry::from_content(*content) {
            let point = geometry.design(design);
            if geometry.contains(point) {
                return ResolvedPoint {
                    point,
                    source: PointSource::Design,
                };
            }
        }
    }
    ResolvedPoint {
        point: content.point(anchor.ratio()),
        source: PointSource::Ratio,
    }
}

/// 取消购买按钮：确认按钮的横坐标按比例左移。
pub fn cancel_point(confirm: Point) -> Point {
    (
        ((confirm.0 as f32) * CANCEL_X_FACTOR).round() as i32,
        confirm.1,
    )
}

/// 在内容区坐标内推算取消购买按钮位置（兼容带左右黑边的超宽/4:3窗口）。
pub fn cancel_point_in_content(confirm: Point, content: &ContentRect) -> Point {
    let rel_x = (confirm.0 - content.x as i32).max(0) as f32;
    (
        content.x as i32 + (rel_x * CANCEL_X_FACTOR).round() as i32,
        confirm.1,
    )
}

/// 定位策略：把四级链与两个开关绑在一起。
///
/// 单独抽出来是为了**能在没有窗口的环境里测试**——`WindowActions` 需要真实句柄，
/// 而「缺校准时会退到哪一级」「关掉兜底时会不会拒绝点击」这类判断
/// 恰恰是最需要回归测试的部分。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointPolicy {
    /// 识别不到时是否允许用出厂比例兜底。
    pub allow_ratio_fallback: bool,
    /// 是否把运行期实测到的位置记成本轮锚点。
    pub learn_from_detection: bool,
}

impl Default for PointPolicy {
    fn default() -> Self {
        Self {
            allow_ratio_fallback: true,
            learn_from_detection: true,
        }
    }
}

impl PointPolicy {
    /// 解析一个「可被识别」的锚点。返回 `None` 表示宁可不点，也不猜。
    pub fn resolve(
        &self,
        detected: Option<Point>,
        learned: &LearnedAnchors,
        anchor: Anchor,
        calibrated: Option<Point>,
        content: &ContentRect,
    ) -> Option<ResolvedPoint> {
        let resolved = resolve_point(detected, learned, anchor, calibrated, content);
        if !self.allow_ratio_fallback
            && matches!(resolved.source, PointSource::Design | PointSource::Ratio)
        {
            return None;
        }
        Some(resolved)
    }

    /// 解析一个**只能靠校准或兜底**的点（上滑起止点：画面上没有稳定的可识别特征）。
    ///
    /// 兜底走 Android 逻辑点（`850,600 → 850,200`），与颜色规则同一套几何换算；
    /// 这样即使窗口带黑边，滑动手势也仍然落在列表区域里。
    pub fn resolve_plain(
        &self,
        calibrated: Option<Point>,
        design: DesignPoint,
        content: &ContentRect,
    ) -> Option<ResolvedPoint> {
        if let Some(point) = normalize(calibrated) {
            return Some(ResolvedPoint {
                point,
                source: PointSource::Calibrated,
            });
        }
        if !self.allow_ratio_fallback {
            return None;
        }
        let geometry = FrameGeometry::from_content(*content)?;
        Some(ResolvedPoint {
            point: geometry.design(design),
            source: PointSource::Design,
        })
    }

    /// 这次解析结果是否该被记成本轮锚点。只有真正量到的才记。
    pub fn should_learn(&self, source: PointSource) -> bool {
        self.learn_from_detection && source == PointSource::Detected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(w: u32, h: u32) -> ContentRect {
        ContentRect::fit(w, h, AspectMode::Stretch).unwrap()
    }

    #[test]
    fn stretch_maps_like_plain_fractions() {
        // 默认模式：内容区等于整个客户区，坐标就是「直接乘宽高」（四舍五入）。
        let content = rect(1280, 720);
        assert!(content.fills_client(1280, 720));
        assert_eq!(
            content.point(REFRESH),
            (
                (1280.0 * 0.1698f32).round() as i32,
                (720.0 * 0.9138f32).round() as i32
            )
        );
    }

    /// 真实夹具 2880x1704 上验证过的数值（见 e7-vision 的比例一致性测试）。
    #[test]
    fn real_fixture_resolution_matches_measured_button() {
        let content = rect(2880, 1704);
        assert_eq!(content.point(REFRESH), (489, 1557));
    }

    #[test]
    fn letterbox_mode_leaves_side_bars_when_wider() {
        let content = ContentRect::fit(2560, 1080, AspectMode::Letterbox).unwrap();
        assert_eq!((content.width, content.height), (1920, 1080));
        assert_eq!(content.x, 320);
        assert!(content.point(REFRESH).0 >= 320, "x 落到左黑边上了");
    }

    #[test]
    fn letterbox_mode_leaves_top_and_bottom_bars_when_taller() {
        let content = ContentRect::fit(1600, 1200, AspectMode::Letterbox).unwrap();
        assert_eq!((content.width, content.height), (1600, 900));
        assert_eq!(content.y, 150);
        assert!(content.point(REFRESH).1 >= 150, "y 落到上黑边上了");
    }

    #[test]
    fn letterbox_equals_stretch_at_reference_aspect() {
        let stretch = rect(1920, 1080);
        let letterbox = ContentRect::fit(1920, 1080, AspectMode::Letterbox).unwrap();
        assert_eq!(stretch.point(REFRESH), letterbox.point(REFRESH));
    }

    #[test]
    fn tiny_client_is_rejected() {
        assert!(ContentRect::fit(8, 8, AspectMode::Stretch).is_none());
        assert!(ContentRect::fit(0, 720, AspectMode::Stretch).is_none());
    }

    // ------------------------------------------------------------------
    // 四级解析链
    // ------------------------------------------------------------------

    #[test]
    fn resolution_prefers_measured_over_stored() {
        let content = rect(1920, 1080);
        let mut learned = LearnedAnchors::default();

        let detected = resolve_point(
            Some((11, 22)),
            &learned,
            Anchor::Refresh,
            Some((55, 66)),
            &content,
        );
        assert_eq!(
            (detected.point, detected.source),
            ((11, 22), PointSource::Detected)
        );

        learned.record(Anchor::Refresh, (33, 44), &content);
        let learned_hit = resolve_point(None, &learned, Anchor::Refresh, Some((55, 66)), &content);
        assert_eq!(
            (learned_hit.point, learned_hit.source),
            ((33, 44), PointSource::Learned)
        );

        let calibrated = resolve_point(
            None,
            &learned,
            Anchor::RefreshConfirm,
            Some((55, 66)),
            &content,
        );
        assert_eq!(
            (calibrated.point, calibrated.source),
            ((55, 66), PointSource::Calibrated)
        );
    }

    #[test]
    fn ratio_is_the_last_resort_and_needs_no_configuration() {
        // 刷新按钮有 Android 逻辑点（设计坐标 214,655），所以它先拿到 `Design`；
        // 弹窗确认按钮没有固定设计点，才轮到实测比例。
        let content = rect(1920, 1080);
        let refresh = resolve_point(
            None,
            &LearnedAnchors::default(),
            Anchor::Refresh,
            None,
            &content,
        );
        assert_eq!(refresh.source, PointSource::Design);
        assert_eq!(refresh.point, (321, 983));

        let confirm = resolve_point(
            None,
            &LearnedAnchors::default(),
            Anchor::RefreshConfirm,
            None,
            &content,
        );
        assert_eq!(confirm.source, PointSource::Ratio);
        assert!(!confirm.source.is_measured());
    }

    /// Android 逻辑点必须经**同一个** `FrameGeometry` 换算，而不是简单乘宽高：
    /// 带黑边时内容区原点不是 (0,0)，比例兜底会把点算到黑边上。
    #[test]
    fn design_anchor_follows_letterbox_offset() {
        let content = ContentRect::fit(2560, 1080, AspectMode::Letterbox).unwrap();
        let resolved = resolve_point(
            None,
            &LearnedAnchors::default(),
            Anchor::Refresh,
            None,
            &content,
        );
        assert_eq!(resolved.source, PointSource::Design);
        let geometry = FrameGeometry::from_content(content).unwrap();
        assert_eq!(resolved.point, geometry.design(REFRESH_ENTRY));
        assert!(
            resolved.point.0 >= content.x as i32,
            "点落到了左黑边上: {:?}",
            resolved.point
        );
    }

    /// 设计点换算后必须真的落在内容区里——越界时解析链会整条跳过去。
    #[test]
    fn design_anchor_is_always_inside_its_content() {
        for (w, h) in [(1920u32, 1080u32), (2880, 1704), (1600, 1200), (2560, 1080)] {
            let content = ContentRect::fit(w, h, AspectMode::Letterbox).unwrap();
            assert!(FrameGeometry::from_content(content).is_some());
            for mode in [AspectMode::Letterbox, AspectMode::Stretch] {
                let content = ContentRect::fit(w, h, mode).unwrap();
                let resolved = resolve_point(
                    None,
                    &LearnedAnchors::default(),
                    Anchor::Refresh,
                    None,
                    &content,
                );
                let geometry = FrameGeometry::from_content(content).unwrap();
                assert!(
                    geometry.contains(resolved.point),
                    "{w}x{h} {mode:?}: 解析点 {:?} 落在内容区外",
                    resolved.point
                );
            }
        }
    }

    #[test]
    fn zero_placeholder_is_treated_as_missing() {
        // 配置里没填的坐标会序列化成 (0,0)，不能当成"点左上角"。
        assert_eq!(normalize(Some((0, 0))), None);
        assert_eq!(normalize(Some((1, 0))), Some((1, 0)));
        let content = rect(1920, 1080);
        let resolved = resolve_point(
            None,
            &LearnedAnchors::default(),
            Anchor::RefreshConfirm,
            Some((0, 0)),
            &content,
        );
        assert_eq!(resolved.source, PointSource::Ratio);
    }

    // ------------------------------------------------------------------
    // 自适应：学到的是比例，不是像素
    // ------------------------------------------------------------------

    #[test]
    fn learned_anchor_survives_window_resize() {
        let recorded_at = rect(1920, 1080);
        let mut learned = LearnedAnchors::default();
        // 在 1920x1080 下实测到按钮，存成比例。
        learned.record(Anchor::Refresh, (326, 987), &recorded_at);
        let ratio = learned.get(Anchor::Refresh).unwrap();
        assert!((ratio.x - 0.1698).abs() < 1e-4, "比例应约等于 0.1698");

        // 窗口换成 2880x1704，学到的点应自动跟着缩放。
        let resized = rect(2880, 1704);
        let point = learned.point(Anchor::Refresh, &resized).unwrap();
        assert_eq!(point, (489, 1557));
    }

    #[test]
    fn learned_anchor_follows_letterbox_content_offset() {
        let mut learned = LearnedAnchors::default();
        // 在 1920x1080 的内容区里学到按钮。
        learned.record(Anchor::Refresh, (326, 987), &rect(1920, 1080));

        // 换成 2560x1080 且开启 letterbox：内容区被居中到 x=320 起。
        let content = ContentRect::fit(2560, 1080, AspectMode::Letterbox).unwrap();
        let point = learned.point(Anchor::Refresh, &content).unwrap();
        assert_eq!(point, (320 + 326, 987));
    }

    #[test]
    fn out_of_content_points_are_not_learned() {
        let content = rect(1920, 1080);
        let mut learned = LearnedAnchors::default();
        // 负坐标或越界坐标是误检，不该被记住。
        learned.record(Anchor::Refresh, (-5, 100), &content);
        assert!(learned.get(Anchor::Refresh).is_none());
        learned.record(Anchor::Refresh, (5000, 100), &content);
        assert!(learned.get(Anchor::Refresh).is_none());
        assert!(learned.is_empty());
    }

    #[test]
    fn clear_drops_only_the_requested_anchor() {
        let content = rect(1920, 1080);
        let mut learned = LearnedAnchors::default();
        learned.record(Anchor::Refresh, (100, 100), &content);
        learned.record(Anchor::RefreshConfirm, (200, 200), &content);
        learned.clear(Anchor::Refresh);
        assert!(learned.get(Anchor::Refresh).is_none());
        assert!(learned.get(Anchor::RefreshConfirm).is_some());
        learned.clear_all();
        assert!(learned.is_empty());
    }

    #[test]
    fn cancel_sits_left_of_confirm_on_the_same_row() {
        let cancel = cancel_point((1090, 760));
        assert_eq!(cancel.1, 760);
        assert!(cancel.0 < 1090);
    }

    #[test]
    fn aspect_mode_round_trips_through_config_strings() {
        assert_eq!(AspectMode::parse("letterbox"), AspectMode::Letterbox);
        assert_eq!(AspectMode::parse("stretch"), AspectMode::Stretch);
        // 未知取值一律回落到默认（从截图推断），不因为一个拼写错误就改变映射方式。
        assert_eq!(AspectMode::parse("whatever"), AspectMode::Auto);
        assert_eq!(AspectMode::parse("auto"), AspectMode::Auto);
        assert_eq!(AspectMode::default(), AspectMode::Auto);
        assert_eq!(AspectMode::Auto.as_str(), "auto");
        assert_eq!(AspectMode::Stretch.as_str(), "stretch");
    }

    // ------------------------------------------------------------------
    // 定位策略（PointPolicy）：这是「不用预设坐标」的核心承诺
    // ------------------------------------------------------------------

    #[test]
    fn policy_without_any_calibration_still_yields_points() {
        // 模拟全新用户：校准全空、还没学到任何东西。
        let content = rect(1920, 1080);
        let learned = LearnedAnchors::default();
        let policy = PointPolicy::default();

        for anchor in [
            Anchor::Refresh,
            Anchor::RefreshConfirm,
            Anchor::PurchaseConfirm,
        ] {
            let resolved = policy
                .resolve(None, &learned, anchor, None, &content)
                .unwrap_or_else(|| panic!("{} 不该在没有校准时无解", anchor.label()));
            let expected = if anchor.design().is_some() {
                PointSource::Design
            } else {
                PointSource::Ratio
            };
            assert_eq!(resolved.source, expected, "{} 的来源不对", anchor.label());
            // 兜底点必须落在客户区内，否则点出去就是别的控件。
            assert!((0..1920).contains(&resolved.point.0));
            assert!((0..1080).contains(&resolved.point.1));
        }

        for (name, design) in [("上滑起点", SCROLL_FROM), ("上滑终点", SCROLL_TO)] {
            let resolved = policy.resolve_plain(None, design, &content).unwrap();
            assert_eq!(resolved.source, PointSource::Design, "{name} 应走安卓坐标");
        }
    }

    #[test]
    fn disabling_ratio_fallback_refuses_to_guess() {
        let content = rect(1920, 1080);
        let learned = LearnedAnchors::default();
        let policy = PointPolicy {
            allow_ratio_fallback: false,
            ..PointPolicy::default()
        };

        assert!(
            policy
                .resolve(None, &learned, Anchor::Refresh, None, &content)
                .is_none(),
            "关掉兜底后没有来源就必须返回 None（宁可不点）"
        );
        assert!(policy.resolve_plain(None, SCROLL_FROM, &content).is_none());
        // 但只要有校准值，关掉兜底也不影响。
        assert_eq!(
            policy
                .resolve(None, &learned, Anchor::Refresh, Some((10, 20)), &content)
                .map(|r| r.point),
            Some((10, 20))
        );
    }

    #[test]
    fn disabling_learning_keeps_measured_points_but_stops_caching() {
        let policy = PointPolicy {
            learn_from_detection: false,
            ..PointPolicy::default()
        };
        assert!(!policy.should_learn(PointSource::Detected));
        assert!(!policy.should_learn(PointSource::Ratio));
        assert!(PointPolicy::default().should_learn(PointSource::Detected));
        // 非实测来源永远不进缓存。
        assert!(!PointPolicy::default().should_learn(PointSource::Calibrated));
        assert!(!PointPolicy::default().should_learn(PointSource::Ratio));
    }

    /// 端到端语义：第一次实测之后，即使识别再失败，也能用学到的高精度点
    /// 而不是粗粒度的出厂比例。
    #[test]
    fn learned_anchor_beats_ratio_fallback_after_one_detection() {
        let content = rect(2880, 1704);
        let policy = PointPolicy::default();
        let mut learned = LearnedAnchors::default();

        // 第一次：识别命中，实测到真实按钮中心。
        let first = policy
            .resolve(Some((489, 1561)), &learned, Anchor::Refresh, None, &content)
            .unwrap();
        assert_eq!(first.source, PointSource::Detected);
        assert!(policy.should_learn(first.source));
        learned.record(Anchor::Refresh, first.point, &content);

        // 第二次：识别失败，应回落到「本轮学到」而不是「比例兜底」。
        let second = policy
            .resolve(None, &learned, Anchor::Refresh, None, &content)
            .unwrap();
        assert_eq!(second.source, PointSource::Learned);
        assert_eq!(second.point, (489, 1561));

        // 出厂比例也在同一处附近，但精度差一点（这正是学到的价值）。
        let ratio_point = content.point(REFRESH);
        assert_eq!(ratio_point, (489, 1557));
        assert_ne!(second.point, ratio_point);
    }

    /// 「本轮学到」优先于「用户校准」是有代价的：一次误检学到的错误位置
    /// 会在本轮内压住正确的校准值。状态机的停滞保护因此必须能清掉它——
    /// 这个测试固定住「清掉之后校准值重新生效」这条恢复路径。
    #[test]
    fn clearing_learned_anchor_restores_calibrated_value() {
        let content = rect(2880, 1704);
        let policy = PointPolicy::default();
        let mut learned = LearnedAnchors::default();
        let calibrated = Some((100, 200));

        // 一次误检：把别处的绿色 UI 当成了刷新按钮。
        learned.record(Anchor::Refresh, (1500, 400), &content);
        let poisoned = policy
            .resolve(None, &learned, Anchor::Refresh, calibrated, &content)
            .unwrap();
        assert_eq!(poisoned.source, PointSource::Learned);
        assert_eq!(poisoned.point, (1500, 400), "误检值此刻压住了校准值");

        // 停滞保护调用 invalidate_refresh_point → 清掉本轮学到的比例。
        learned.clear(Anchor::Refresh);
        let recovered = policy
            .resolve(None, &learned, Anchor::Refresh, calibrated, &content)
            .unwrap();
        assert_eq!(recovered.source, PointSource::Calibrated);
        assert_eq!(recovered.point, (100, 200), "校准值应重新生效");

        // 再退一步：连校准值都没有时，回到安卓逻辑点。
        learned.clear(Anchor::Refresh);
        let fallback = policy
            .resolve(None, &learned, Anchor::Refresh, None, &content)
            .unwrap();
        assert_eq!(fallback.source, PointSource::Design);
    }

    // ------------------------------------------------------------------
    // 统一坐标变换：一帧截图 → 一个 FrameGeometry
    // ------------------------------------------------------------------

    #[test]
    fn geometry_matches_lua_reference_at_16_9() {
        // geometry.lua: scale = min(w/1280, h/720)，16:9 时两者相等。
        let geometry = FrameGeometry::for_client(1280, 720, AspectMode::Stretch).unwrap();
        assert_eq!(geometry.scale(), 1.0);
        assert_eq!(
            geometry.point(214.0, 655.0, LayoutAnchor::Center),
            (214, 655)
        );
        // left/right 锚点在 16:9 上都不外扩。
        assert_eq!(geometry.point(40.0, 32.0, LayoutAnchor::Left), (40, 32));
        assert_eq!(
            geometry.point(1280.0, 720.0, LayoutAnchor::Right),
            (1280, 720)
        );
        // relative 不带偏移。
        assert_eq!(geometry.relative(440.0, 55.0), (440, 55));
    }

    #[test]
    fn geometry_letterboxes_tall_content() {
        // 2880x1704 按 16:9 内接：1620 高，上下各 42。
        let geometry = FrameGeometry::for_client(2880, 1704, AspectMode::Letterbox).unwrap();
        assert_eq!(geometry.scale(), 2.25);
        assert_eq!(geometry.point(0.0, 0.0, LayoutAnchor::Center), (0, 42));
        assert_eq!(
            geometry.point(214.0, 655.0, LayoutAnchor::Center),
            (482, 1516)
        );
        assert_eq!(geometry.relative(440.0, 55.0), (990, 124));
    }

    #[test]
    fn geometry_expands_right_anchor_on_ultrawide() {
        // 21:9 宽屏：viewWidth 会被撑到 1580 逻辑像素，right 锚点因此左移。
        let geometry = FrameGeometry::for_client(2560, 1080, AspectMode::Stretch).unwrap();
        assert!((geometry.view_width() - 1580.0).abs() < 0.5);
        assert!(geometry.point(0.0, 0.0, LayoutAnchor::Right).0 < 2560);
        assert!(geometry.point(0.0, 0.0, LayoutAnchor::Left).0 < 100);
    }

    #[test]
    fn logical_round_trips_through_point() {
        let geometry = FrameGeometry::for_client(1920, 1080, AspectMode::Stretch).unwrap();
        let (x, y) = geometry.point(850.0, 600.0, LayoutAnchor::Left);
        let (lx, ly) = geometry.logical(x as f32, y as f32, LayoutAnchor::Left);
        assert!((lx - 850.0).abs() <= 1.0, "x 回代偏差 {lx}");
        assert!((ly - 600.0).abs() <= 1.0, "y 回代偏差 {ly}");
    }

    #[test]
    fn black_bars_are_inferred_from_the_screenshot() {
        // 1920x1080 里画一块 1440x810 的内容，四边各留 240/135 的纯黑。
        let mut image = image::RgbImage::from_pixel(1920, 1080, image::Rgb([0, 0, 0]));
        for y in 135..945 {
            for x in 240..1680 {
                image.put_pixel(x, y, image::Rgb([40, 60, 30]));
            }
        }
        let content = ContentRect::infer_from_image(&image).expect("应能推断出内容区");
        assert_eq!((content.x, content.y), (240, 135));
        assert_eq!((content.width, content.height), (1440, 810));
    }

    #[test]
    fn stretched_frame_is_not_letterboxed_by_mistake() {
        // 整幅都是 UI（没有黑边）：内容区必须等于整帧，否则每个坐标都会偏。
        let mut image = image::RgbImage::from_pixel(2880, 1704, image::Rgb([30, 40, 50]));
        for y in 0..8 {
            for x in 0..2880 {
                image.put_pixel(x, y, image::Rgb([40, 200, 40]));
            }
        }
        let content = ContentRect::infer_from_image(&image).unwrap();
        assert!(
            content.fills_client(2880, 1704),
            "不应凭空加黑边: {content:?}"
        );
    }

    #[test]
    fn green_strip_narrows_pillarboxed_content() {
        // 左右各 200 的黑边 + 顶部绿条只铺在内容区上。
        let mut image = image::RgbImage::from_pixel(1600, 900, image::Rgb([0, 0, 0]));
        for y in 20..900 {
            for x in 200..1400 {
                image.put_pixel(x, y, image::Rgb([35, 45, 60]));
            }
        }
        for y in 0..20 {
            for x in 200..1400 {
                image.put_pixel(x, y, image::Rgb([40, 200, 40]));
            }
        }
        let content = ContentRect::infer_from_image(&image).unwrap();
        assert_eq!(content.x, 200);
        assert_eq!(content.width, 1200);
    }
}
