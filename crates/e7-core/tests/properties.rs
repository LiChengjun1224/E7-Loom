//! 属性测试：把「修过的 bug」和「隐式不变量」钉成随机化断言。
//!
//! 没有引入 proptest：只用一个确定性 xorshift64* 生成器，种子固定，
//! 失败可复现（失败信息里打印种子与参数）。这样 CI 上不会因为随机种子漂移
//! 而变成偶发失败，也不必为测试加依赖。
//!
//! 每条属性上方都注明它守的是哪个历史 bug 或哪条隐式不变量。

use e7_core::layout::{
    AspectMode, ContentRect, FrameGeometry, LayoutAnchor, Ratio, GAME_HEIGHT, GAME_WIDTH,
};
use e7_core::shop_flow::{same_row, ShopFlow, ROW_TOLERANCE_PX};

// ---------------------------------------------------------------------------
// 确定性 PRNG
// ---------------------------------------------------------------------------

/// xorshift64*：够用、无依赖、跨平台结果一致。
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
        debug_assert!(high >= low);
        low + (self.next_u64() % (u64::from(high - low) + 1)) as u32
    }
}

const ROUNDS: usize = 10_000;

// ---------------------------------------------------------------------------
// 不变量：内容区必须是客户区的子集
// ---------------------------------------------------------------------------

/// 不变量：`ContentRect::fit` 推断出的内容区永远落在客户区内部。
///
/// 违反后果：所有坐标映射整体偏移，而且"看起来正常"——这是最难查的一类 bug。
#[test]
fn content_rect_is_always_inside_the_client_area() {
    let mut rng = Rng::new(0x5eed_0001);
    for round in 0..ROUNDS {
        let width = rng.range(16, 4096);
        let height = rng.range(16, 2400);
        for mode in [AspectMode::Auto, AspectMode::Stretch, AspectMode::Letterbox] {
            let Some(content) = ContentRect::fit(width, height, mode) else {
                continue;
            };
            assert!(
                content.x + content.width <= width,
                "round={round} {width}x{height} {mode:?}: 内容区右边界 {} 超出客户区 {width}",
                content.x + content.width
            );
            assert!(
                content.y + content.height <= height,
                "round={round} {width}x{height} {mode:?}: 内容区下边界 {} 超出客户区 {height}",
                content.y + content.height
            );
            assert!(content.width > 0 && content.height > 0);
        }
    }
}

/// 不变量：`ContentRect::fit` 在宽高比合法时不能返回 `None`。
///
/// 这条守的是「猜错一次就整体错位」：返回 `None` 会让调用方回退到
/// 出厂比例锚点，而那正是旧版在带黑边窗口上偏移几十像素的根因。
#[test]
fn content_rect_fit_is_total_for_legal_sizes() {
    let mut rng = Rng::new(0x5eed_0002);
    for round in 0..ROUNDS {
        let width = rng.range(16, 4096);
        let height = rng.range(16, 2400);
        for mode in [AspectMode::Auto, AspectMode::Stretch, AspectMode::Letterbox] {
            assert!(
                ContentRect::fit(width, height, mode).is_some(),
                "round={round} {width}x{height} {mode:?} 应能推断出内容区"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// 不变量：坐标映射单调、有界
// ---------------------------------------------------------------------------

/// 不变量：`FrameGeometry` 的比例映射必须单调不减，且落在内容区内。
///
/// 单调性被破坏的典型症状：两个相邻商品行的点击点顺序颠倒，导致
/// "买了上面那行"——日志里看起来完全正常。
#[test]
fn point_mapping_is_monotonic_and_bounded() {
    let mut rng = Rng::new(0x5eed_0003);
    for round in 0..ROUNDS {
        let width = rng.range(320, 4096);
        let height = rng.range(240, 2400);
        let Some(geometry) = FrameGeometry::for_client(width, height, AspectMode::Letterbox) else {
            continue;
        };
        let content = geometry.content;
        assert!(
            geometry.scale().is_finite() && geometry.scale() > 0.0,
            "round={round} {width}x{height}: scale={} 必须为正有限值",
            geometry.scale()
        );

        let (ax, ay) = (rng.range(0, 1280), rng.range(0, 720));
        let (bx, by) = (rng.range(0, 1280), rng.range(0, 720));
        let (lo_x, hi_x) = if ax <= bx { (ax, bx) } else { (bx, ax) };
        let (lo_y, hi_y) = if ay <= by { (ay, by) } else { (by, ay) };

        for anchor in [
            LayoutAnchor::Left,
            LayoutAnchor::Center,
            LayoutAnchor::Right,
        ] {
            let a = geometry.point(lo_x as f32, lo_y as f32, anchor);
            let b = geometry.point(hi_x as f32, hi_y as f32, anchor);
            assert!(
                a.0 <= b.0,
                "round={round} {width}x{height} {anchor:?}: x 映射非单调 {lo_x}->{a:?} {hi_x}->{b:?}"
            );
            assert!(
                a.1 <= b.1,
                "round={round} {width}x{height} {anchor:?}: y 映射非单调 {lo_y}->{a:?} {hi_y}->{b:?}"
            );

            // 逻辑坐标 [0,1280]x[0,720] 必须映射进内容区（留 1px 取整余量）。
            for (px, py) in [a, b] {
                let (px, py) = (px as f32, py as f32);
                assert!(
                    px + 1.0 >= content.x as f32 && px <= (content.x + content.width) as f32 + 1.0,
                    "round={round} {width}x{height} {anchor:?}: x={px} 越出内容区 {content:?}"
                );
                assert!(
                    py + 1.0 >= content.y as f32 && py <= (content.y + content.height) as f32 + 1.0,
                    "round={round} {width}x{height} {anchor:?}: y={py} 越出内容区 {content:?}"
                );
            }
        }
    }
}

/// 不变量：逻辑坐标的两个端点必须映射到内容区的两个端点。
///
/// 守的是「比例锚点与识别 ROI 必须用同一个 `FrameGeometry`」这条约定
/// （旧版颜色规则走内接几何、点击走铺满比例，带黑边时两边差几十像素）。
#[test]
fn logical_endpoints_map_to_content_edges() {
    let mut rng = Rng::new(0x5eed_0004);
    for _ in 0..ROUNDS {
        let width = rng.range(320, 4096);
        let height = rng.range(240, 2400);
        let Some(geometry) = FrameGeometry::for_client(width, height, AspectMode::Letterbox) else {
            continue;
        };
        let content = geometry.content;
        let left = geometry.point(0.0, 0.0, LayoutAnchor::Left);
        let right = geometry.point(GAME_WIDTH, GAME_HEIGHT, LayoutAnchor::Right);
        assert!(
            (left.0 as f32 - content.x as f32).abs() <= 1.0,
            "左端点 {left:?} 应贴内容区左边"
        );
        assert!(
            (right.0 as f32 - (content.x + content.width) as f32).abs() <= 1.0,
            "右端点 {right:?} 应贴内容区右边"
        );
    }
}

/// 不变量：`Ratio` 越界时被夹到 [0,1]，不会把点映射出内容区。
#[test]
fn ratio_points_are_clamped_into_the_content() {
    let mut rng = Rng::new(0x5eed_0005);
    for _ in 0..ROUNDS {
        let width = rng.range(320, 4096);
        let height = rng.range(240, 2400);
        let Some(content) = ContentRect::fit(width, height, AspectMode::Stretch) else {
            continue;
        };
        let rx = (rng.range(0, 400) as f32 - 200.0) / 100.0;
        let ry = (rng.range(0, 400) as f32 - 200.0) / 100.0;
        let point = content.point(Ratio { x: rx, y: ry });
        let (px, py) = (point.0 as f32, point.1 as f32);
        assert!(px >= content.x as f32 - 1.0);
        assert!(px <= (content.x + content.width) as f32 + 1.0);
        assert!(py >= content.y as f32 - 1.0);
        assert!(py <= (content.y + content.height) as f32 + 1.0);
    }
}

// ---------------------------------------------------------------------------
// 已修 bug：商品行容差判定
// ---------------------------------------------------------------------------

/// 已修 bug → 属性：`same_row` 必须对称，且等价于「差值不超过容差」。
///
/// 历史：行容差写成单向比较（`b - a <= tol`）时，倒序输入会把不同行判成同一行，
/// 购买意图落到上一行。对称性是最便宜的守门人。
#[test]
fn same_row_is_symmetric_and_matches_tolerance() {
    let mut rng = Rng::new(0x5eed_0006);
    for round in 0..ROUNDS {
        let a = rng.range(0, 2400);
        let b = rng.range(0, 2400);
        assert_eq!(
            same_row(a, b),
            same_row(b, a),
            "round={round}: same_row({a},{b}) 必须对称"
        );
        assert_eq!(
            same_row(a, b),
            a.abs_diff(b) <= ROW_TOLERANCE_PX,
            "round={round}: same_row({a},{b}) 与容差 {ROW_TOLERANCE_PX} 不一致"
        );
    }
}

// ---------------------------------------------------------------------------
// 已修 bug：购买/刷新预算
// ---------------------------------------------------------------------------

/// 已修 bug → 属性：预算谓词必须与计数严格对应，且「按谓词派发」不会超预算。
///
/// 历史（`34fbe86 Fix purchase retry safeguards` / `eaa5143 Stabilize shop
/// automation flow`）：重试路径上没有重新查询预算，同一件商品被重复计数，
/// 实际购买量超过用户设定上限。
///
/// 注意：`ShopFlow` **不自动扣预算**——它只提供 `can_buy`/`*_cap_reached`
/// 这些**查询**，真正的约束是「状态机在派发前必须先问」。
/// 所以这里同时钉两件事：谓词语义 + 「按谓词派发」的可达状态不会越界。
#[test]
fn budget_predicates_match_the_counters() {
    let mut rng = Rng::new(0x5eed_0007);
    for round in 0..40 {
        let mut config = e7_core::BotConfig::default();
        config.stop_conditions.covenant_target_purchases = Some(rng.range(1, 6));
        config.stop_conditions.mystic_target_purchases = Some(rng.range(1, 6));
        config.stop_conditions.max_refreshes = Some(rng.range(1, 6));
        let flow = ShopFlow::new(&config);
        let (max_holy, max_mystery, max_refreshes) =
            (flow.max_holy, flow.max_mystery, flow.max_refreshes);
        assert!(max_holy >= 1 && max_mystery >= 1 && max_refreshes >= 1);

        let mut stats = e7_core::RunStats::default();
        // 模拟状态机：每次先问 `can_buy`，为真才计入一次购买。
        for _ in 0..rng.range(1, 30) {
            for kind in [
                e7_core::ItemKind::CovenantBookmark,
                e7_core::ItemKind::MysticMedal,
            ] {
                if flow.can_buy(kind, &stats) {
                    match kind {
                        e7_core::ItemKind::CovenantBookmark => stats.covenant_purchases += 1,
                        _ => stats.mystic_purchases += 1,
                    }
                }
            }
            if !flow.refresh_cap_reached(&stats) {
                stats.refreshes += 1;
            }
        }

        assert!(
            stats.covenant_purchases <= max_holy,
            "round={round}: 圣约计数 {} 超过预算 {max_holy}",
            stats.covenant_purchases
        );
        assert!(
            stats.mystic_purchases <= max_mystery,
            "round={round}: 神秘计数 {} 超过预算 {max_mystery}",
            stats.mystic_purchases
        );
        assert!(
            stats.refreshes <= max_refreshes,
            "round={round}: 刷新计数 {} 超过预算 {max_refreshes}",
            stats.refreshes
        );
        // 谓词与计数必须严格互推，否则「何时停」会漂移一格。
        assert_eq!(
            flow.can_buy(e7_core::ItemKind::CovenantBookmark, &stats),
            stats.covenant_purchases < max_holy
        );
        assert_eq!(
            flow.can_buy(e7_core::ItemKind::MysticMedal, &stats),
            stats.mystic_purchases < max_mystery
        );
        assert_eq!(
            flow.item_caps_reached(&stats),
            stats.covenant_purchases >= max_holy && stats.mystic_purchases >= max_mystery
        );
        assert_eq!(
            flow.refresh_cap_reached(&stats),
            stats.refreshes >= max_refreshes
        );
        // 非目标商品永远不该被买（Android 版只买这两类）。
        assert!(!flow.can_buy(e7_core::ItemKind::EpicGear, &stats));
        assert!(!flow.can_buy(e7_core::ItemKind::MolaSeed, &stats));
    }
}

/// 不变量：`on_purchase_verified` 必须清空 pending 意图与重试计数。
///
/// 违反后果：下一次购买会继承上一轮的意图，跳过确认弹窗——这是
/// `754b507 Record purchase failure artifacts` 里记录的那类"买错东西"。
#[test]
fn verified_purchase_clears_pending_state() {
    let mut rng = Rng::new(0x5eed_0008);
    for _ in 0..ROUNDS {
        let config = e7_core::BotConfig::default();
        let mut flow = ShopFlow::new(&config);
        flow.pending_purchase = Some(e7_core::PendingPurchase {
            item_kind: e7_core::ItemKind::MysticMedal,
            entry_x: rng.range(0, 2000),
            entry_y: rng.range(0, 1200),
            entry_width: 64,
            entry_height: 64,
            buy_x: Some(rng.range(0, 2000)),
            buy_y: Some(rng.range(0, 1200)),
            confirmed: rng.range(0, 1) == 1,
            failure_recorded: false,
        });
        flow.purchase_entry_attempts = rng.range(1, 8);
        flow.purchase_verify_deadline_ms = rng.range(1, 10_000) as u64;
        flow.on_purchase_verified();
        assert!(flow.pending_purchase.is_none());
        assert_eq!(flow.purchase_entry_attempts, 0);
        assert_eq!(flow.purchase_verify_deadline_ms, 0);
    }
}

#[test]
fn boundary_numbers_never_wrap_to_another_bucket_or_zero_purchases() {
    use e7_core::{state_machine::context::bucket_coordinate, ItemKind, RunStats};
    let mut rng = Rng::new(0x5c43_6bf1);
    assert_eq!(bucket_coordinate(i32::MAX, 2), 1_073_741_824);
    assert_eq!(bucket_coordinate(0, 0), -1);
    for case in 0..ROUNDS {
        let x = rng.next_u64() as i32;
        let size = rng.next_u64() as i32;
        let expected = if x < 0 || size <= 0 {
            -1
        } else {
            ((2 * i64::from(x) + i64::from(size)) / (2 * i64::from(size))) as i32
        };
        assert_eq!(
            bucket_coordinate(x, size),
            expected,
            "seed=0x5c436bf1 case={case}"
        );
        let mut stats = RunStats {
            mystic_purchases: u32::MAX,
            covenant_purchases: rng.range(0, u32::MAX),
            ..Default::default()
        };
        stats.record_purchase(ItemKind::MysticMedal);
        assert_eq!(stats.mystic_purchases, u32::MAX);
        assert_eq!(stats.total_purchases(), u32::MAX);
    }
}
