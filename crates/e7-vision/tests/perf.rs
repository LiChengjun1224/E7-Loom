//! `cargo test --locked --release -p e7-vision --test perf -- --ignored --nocapture --test-threads=1`
//! 计时不设机器相关阈值。每组预热一次，分配次数只统计当前线程的 Rust 分配器调用。

use e7_core::Detector;
use e7_vision::{IconScanner, ScannerDetector, shop_signals};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::time::Instant;

struct CountAlloc;
thread_local! { static ALLOCS: Cell<usize> = const { Cell::new(0) }; }

// SAFETY: 所有指针和布局原样交给 System。计数只更新无析构、无分配的线程局部整数。
unsafe impl GlobalAlloc for CountAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.set(ALLOCS.get().wrapping_add(1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCS.set(ALLOCS.get().wrapping_add(1));
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCS.set(ALLOCS.get().wrapping_add(1));
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountAlloc = CountAlloc;

fn bench<T>(label: &str, rounds: usize, mut body: impl FnMut() -> T) -> usize {
    black_box(body());
    let mut samples = Vec::with_capacity(rounds);
    let before = ALLOCS.get();
    for _ in 0..rounds {
        let start = Instant::now();
        black_box(body());
        samples.push(start.elapsed());
    }
    let allocations = ALLOCS.get() - before;
    samples.sort_unstable();
    println!(
        "{label:<25} p50={:?} p95={:?} 分配/次={:.1}",
        samples[rounds / 2],
        samples[rounds * 95 / 100],
        allocations as f64 / rounds as f64
    );
    allocations
}

#[test]
#[ignore = "离线截图性能基线"]
fn perf_breakdown_on_real_screenshots() {
    for name in ["shop_with_mystic.png", "shop_empty.png"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/shop")
            .join(name);
        let mut image = image::open(path).unwrap().into_rgb8();
        println!("\n{name} {:?}", image.dimensions());
        let geometry = shop_signals::geometry_for(&image).unwrap();
        bench("ContentRect", 51, || {
            e7_core::ContentRect::for_frame(&image, e7_core::AspectMode::Auto)
        });
        bench("observe", 51, || shop_signals::observe(&image));
        bench("detect", 51, || shop_signals::detect(&image));
        bench("detect_rows", 51, || {
            shop_signals::detect_rows(&image, &geometry)
        });
        let scanner = IconScanner::embedded().unwrap();
        bench("IconScanner", 21, || scanner.scan(&image));
        let mut detector = ScannerDetector::embedded().unwrap();
        // 翻转左上角一个最低位，强制缓存未命中，保留相同的场景和几何。
        bench("ScannerDetector miss", 21, || {
            image.as_mut()[0] ^= 1;
            detector.scan(&image)
        });
        assert_eq!(detector.cache_stats(), (0, 22));
        bench("ScannerDetector hit", 51, || detector.scan(&image));
        assert_eq!(detector.cache_stats(), (52, 22));
        let allocations = bench("scan_shared hit", 51, || detector.scan_shared(&image));
        assert_eq!(allocations, 0, "命中时应只增加共享计数");
        let misses = bench("scan_shared miss", 21, || {
            image.as_mut()[0] ^= 1;
            detector.scan_shared(&image)
        });
        assert_eq!(misses, 0, "固定尺寸下独占复用缓存不应分配");
        assert_eq!(bench("shelf", 21, || detector.shelf(&image)), 0);
        let signals = bench("page_signals", 21, || detector.page_signals(&image));
        assert_eq!(signals, 0, "页面证据查询不得重建连通域缓冲");
    }
}
