use std::path::Path;

use e7_core::config::StopConditions;
use e7_core::runner::{AutomationRunner, RunnerEvent, StatsDelta};
use e7_core::stats::RunStats;

const USAGE: &str = "\
用法: e7-shop-bot <命令> [选项]

命令:
  gear           heroes | update [APK] | capture <pcap>|pull | cloud sync | solve <gear.txt> <英雄ID> [目标JSON]
  run            运行自动化流程
  scan <png>     对单张截图做图标识别
  diagnose <png> 对单张截图做完整诊断（识别 + 弹窗校验）
  capture <句柄> <out.png> [--backend screen_share|print_window]
                         抓取真实窗口画面（只读，不点击；默认屏幕共享，不抢前台）
  price <png>    读取购买弹窗里的金币价格（数字模板，诊断用）
  verify <png>   跑完整弹窗校验（图标→价格）并输出各阶段耗时
  doctor [--forge] [--window 句柄]  只读检查窗口、截图及任务画面
  calibrate      可选：抓取窗口截图并预览/探测坐标（不设坐标也能跑）
  export-failures <dir>  导出失败工件到 <dir>（复制 + 生成 manifest.json）
  replay <dir>     离线回放：按文件名排序逐帧喂给状态机，输出决策与审计轨迹
  list-windows   列出可见窗口
  version        打印版本

run 选项:
  --fake                 模拟运行（不需要游戏窗口）
  --dry-run              空跑：真实模式只识别不点击（默认，安全验证用）
  --live                 显式启用真实点击（必须主动确认）
  --window <句柄>        手选模拟器或游戏窗口，省略时自动选唯一 STOVE 客户端
  --interval-ms <N>      真实模式每次 tick 的间隔（默认 140）
  --capture-backend <screen_share|print_window>
                         采集方式：screen_share=屏幕共享（默认，目标窗口不在前台/被遮挡
                         时也能采集，用户在其他窗口的操作不受影响）；print_window=原截图方式。
                         不传时读 profile.json 的 capture.backend
  --max-ticks <N>        最多推进 N 个 tick（默认 600）
  --max-refreshes <N>    最多刷新次数，0 仅扫当前货架
  --max-skystones <N>    最多消耗天空石
  --mystic <N>           神秘奖牌目标购买数
  --covenant <N>         圣约书签目标购买数
  --friendship           额外购买友情书签（默认关闭）
  --foreground           前台兼容模式，真实运行时占用鼠标
  --json                 以 JSON 输出最终统计
";

pub fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(|s| s.as_str()) {
        Some("gear") => crate::gear::cli(&args[1..]),
        Some("run") => cmd_run(&args[1..]),
        Some("scan") => cmd_scan(args),
        Some("capture") => cmd_capture(args),
        Some("price") => cmd_price(args),
        Some("verify") => cmd_verify(args),
        Some("doctor") => cmd_doctor(&args[1..]),
        Some("calibrate") => cmd_calibrate(args),
        Some("list-windows") => cmd_list_windows(&args[1..]),
        Some("diagnose") => cmd_diagnose(args),
        Some("export-failures") => cmd_export_failures(args),
        Some("replay") => cmd_replay(args),
        Some("help") | Some("--help") | Some("-h") => {
            println!("{USAGE}");
            Ok(())
        }
        Some("version") | Some("--version") | Some("-V") => {
            println!("e7-shop-bot {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(cmd) => Err(format!("未知命令: {cmd}\n{USAGE}")),
        None => Err(format!("未提供命令\n{USAGE}")),
    }
}

// ---------------------------------------------------------------------------
// run
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct RunArgs {
    friendship: bool,
    foreground: bool,
    fake: bool,
    dry_run: bool,
    live: bool,
    window: Option<u64>,
    capture_backend: Option<e7_vision::CaptureMode>,
    interval_ms: u64,
    max_ticks: usize,
    json: bool,
    stop: StopConditions,
}

impl Default for RunArgs {
    fn default() -> Self {
        Self {
            fake: false,
            friendship: false,
            foreground: false,
            // 安全默认：真实模式只读，必须显式传入 --live。
            dry_run: true,
            live: false,
            window: None,
            capture_backend: None,
            // 与 Python 版 worker 的 interval_ms 保持一致。
            interval_ms: 140,
            max_ticks: 600,
            json: false,
            stop: StopConditions::default(),
        }
    }
}

fn parse_run_args(args: &[String]) -> Result<RunArgs, String> {
    let mut parsed = RunArgs::default();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--fake" => parsed.fake = true,
            "--dry-run" => {
                parsed.dry_run = true;
                parsed.live = false;
            }
            "--live" => {
                parsed.live = true;
                parsed.dry_run = false;
            }
            "--json" => parsed.json = true,
            "--window" => {
                parsed.window = Some(
                    take_value(args, &mut index, arg)?
                        .parse()
                        .map_err(|e| format!("--window 需要窗口句柄（十进制）：{e}"))?,
                );
            }
            "--capture-backend" => {
                let value = take_value(args, &mut index, arg)?;
                parsed.capture_backend =
                    Some(e7_vision::CaptureMode::from_name(value).ok_or_else(|| {
                        format!("--capture-backend 只接受 screen_share 或 print_window: {value}")
                    })?);
            }
            "--interval-ms" => {
                parsed.interval_ms = take_value(args, &mut index, arg)?
                    .parse()
                    .map_err(|e| format!("--interval-ms 需要正整数: {e}"))?;
            }
            "--max-ticks" => {
                parsed.max_ticks = take_value(args, &mut index, arg)?
                    .parse()
                    .map_err(|e| format!("--max-ticks 需要正整数: {e}"))?;
                if parsed.max_ticks == 0 {
                    return Err("--max-ticks 需要正整数（至少为 1）".into());
                }
            }
            "--max-refreshes" => {
                parsed.stop.max_refreshes = Some(
                    take_value(args, &mut index, arg)?
                        .parse()
                        .map_err(|e| format!("--max-refreshes 需要非负整数: {e}"))?,
                );
            }
            "--max-skystones" => {
                parsed.stop.max_skystones = Some(
                    take_value(args, &mut index, arg)?
                        .parse()
                        .map_err(|e| format!("--max-skystones 需要正整数: {e}"))?,
                );
            }
            "--friendship" => parsed.friendship = true,
            "--foreground" => parsed.foreground = true,
            "--mystic" => {
                parsed.stop.mystic_target_purchases = Some(
                    take_value(args, &mut index, arg)?
                        .parse()
                        .map_err(|e| format!("--mystic 需要正整数: {e}"))?,
                );
            }
            "--covenant" => {
                parsed.stop.covenant_target_purchases = Some(
                    take_value(args, &mut index, arg)?
                        .parse()
                        .map_err(|e| format!("--covenant 需要正整数: {e}"))?,
                );
            }
            other => return Err(format!("未知选项: {other}\n{USAGE}")),
        }
        index += 1;
    }

    parsed.stop.validate()?;
    Ok(parsed)
}

fn take_value<'a>(args: &'a [String], index: &mut usize, flag: &str) -> Result<&'a String, String> {
    *index += 1;
    args.get(*index).ok_or_else(|| format!("{flag} 缺少取值"))
}

fn cmd_run(args: &[String]) -> Result<(), String> {
    let parsed = parse_run_args(args)?;

    let mode_label = if parsed.fake {
        "模拟运行"
    } else {
        "真实模式"
    };
    let mut runner = build_runner(&parsed)?;

    if !parsed.json {
        // 模拟模式不依赖真实耗时（时钟由脚本推进），报间隔会误导。
        if parsed.fake {
            println!("{mode_label}开始（最多 {} 个 tick）", parsed.max_ticks);
        } else {
            println!(
                "{mode_label}开始（最多 {} 个 tick，间隔 {}ms）",
                parsed.max_ticks, parsed.interval_ms
            );
        }
    }

    let mut last_stats = RunStats::default();
    let mut final_event = RunnerEvent::Tick;

    for tick in 0..parsed.max_ticks {
        if parsed.fake {
            // 模拟模式没有真实耗时，人为推进时钟让最小等待/停滞计时可推进。
            runner.ctx.advance_clock_ms(200);
        } else if parsed.interval_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(parsed.interval_ms));
        }

        let event = runner.tick();

        if !parsed.json {
            let delta = StatsDelta::between(&last_stats, runner.stats());
            for message in delta.messages() {
                println!("  [{:>4}] {message}", tick + 1);
            }
            last_stats.clone_from(runner.stats());
        }

        let terminal = event.is_terminal();
        if let RunnerEvent::WindowUnavailable { message } = &event
            && !parsed.json
        {
            println!("  [{:>4}] {message}", tick + 1);
        }
        final_event = event;
        if terminal {
            break;
        }
    }

    let stats = runner.stats();
    if parsed.json {
        let payload = serde_json::json!({
            "event": final_event,
            "stats": stats,
            "report": stats.generate_report(),
            "action_audit": runner.ctx.action_audit,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
        );
        return match final_event {
            RunnerEvent::Error { reason } => Err(format!("运行出错：{reason}")),
            RunnerEvent::WindowUnavailable { message } => Err(format!("窗口不可用：{message}")),
            _ => Ok(()),
        };
    }

    match &final_event {
        RunnerEvent::Stopped { reason } => {
            println!("已停止：{}", runner.stop_description(reason));
        }
        RunnerEvent::Error { reason } => println!("运行出错：{reason}"),
        RunnerEvent::WindowUnavailable { message } => println!("窗口不可用：{message}"),
        RunnerEvent::Tick => println!("达到 tick 上限，运行结束。"),
    }
    println!();
    println!("{}", stats.generate_report());
    match final_event {
        RunnerEvent::Error { reason } => Err(format!("运行出错：{reason}")),
        RunnerEvent::WindowUnavailable { message } => Err(format!("窗口不可用：{message}")),
        _ => Ok(()),
    }
}

/// 按参数装配 runner：模拟模式用假数据，真实模式接 Win32 截图 + 模板识别 + 原生输入。
fn build_runner(parsed: &RunArgs) -> Result<AutomationRunner, String> {
    // 统一从 profile 加载配置（含可选的校准坐标与 layout 策略）。
    let mut config = crate::app::load_config();
    config.stop_conditions = parsed.stop.clone();
    config.fake_mode = parsed.fake;
    config.profile.buy_friendship = parsed.friendship;
    config.window.foreground_input = parsed.foreground;

    if parsed.fake {
        return Ok(AutomationRunner::new(
            config,
            Box::new(e7_vision::fake::ImageCapture::solid_frames(4, 40)),
            // 和 GUI 模拟模式一致：周期性出货，数字才会一直涨。
            Box::new(e7_vision::fake::FakeDetector::repeating(9)),
            Box::new(e7_vision::fake::FakeActions::default()),
        ));
    }

    let handle = match parsed.window {
        Some(handle) => handle,
        None => {
            e7_vision::windows::unique_stove(&e7_vision::windows::list_windows()?)
                .ok_or("未找到唯一的 STOVE 游戏窗口，请用 list-windows 查询并指定 --window <句柄>")?
                .handle
        }
    };

    let detector = e7_vision::ScannerDetector::embedded().map_err(|e| e.to_string())?;
    let actions = e7_vision::WindowActions::new(&config, handle)?.with_dry_run(parsed.dry_run);
    // 把每个动作点「当前会落到哪一级」打出来。用户据此判断坐标是量的还是猜的——
    // 这正是「不设坐标也能跑」的可见性保障，不打印的话出问题时无从判断。
    //
    // `--json` 时 stdout 必须是**纯 JSON**，因此这些行改走 stderr，
    // 否则管道下游的 jq / 脚本会解析失败。
    let report = actions.resolution_report();
    if parsed.json {
        for (name, point, source) in &report {
            match point {
                Some(point) => eprintln!("[动作点] {name}：{point:?}（{source}）"),
                None => eprintln!("[动作点] {name}：不可用（{source}）"),
            }
        }
    } else {
        println!("动作点解析（启动时快照，运行期会随识别结果变化）：");
        for (name, point, source) in report {
            match point {
                Some(point) => println!("  · {name}：{point:?}（{source}）"),
                None => println!("  · {name}：不可用（{source}）"),
            }
        }
    }
    if parsed.dry_run {
        // 空跑本来就不需要 --live；--json 的输出要干净，提示只走非 json 路径。
        if !parsed.json {
            println!(
                "[空跑模式] 只做识别与决策，不会向窗口发送任何输入。若确认要点击，请显式传入 --live。"
            );
        }
    } else if !parsed.live {
        return Err("真实点击必须显式传入 --live；默认是 --dry-run".into());
    }

    actions.prepare_input()?;
    // 采集方式：命令行显式指定优先，否则读配置。两种方式共存，识别/点击逻辑不变；
    // 屏幕共享不可用时视觉层会自动回退原截图方式（日志里有提示）。
    let capture = match parsed.capture_backend {
        Some(mode) => e7_vision::WindowCapture::with_mode(handle, mode),
        None => e7_vision::WindowCapture::from_config(&config, handle),
    };
    if parsed.json {
        eprintln!("[采集] 方式={}", capture.mode().as_str());
    } else {
        println!(
            "采集方式：{}（screen_share=屏幕共享，不抢前台；print_window=原截图）",
            capture.mode().as_str()
        );
    }

    Ok(AutomationRunner::new(
        config,
        Box::new(capture),
        Box::new(detector),
        Box::new(actions),
    ))
}

// ---------------------------------------------------------------------------
// 单图工具
// ---------------------------------------------------------------------------

fn load_image(path: &str) -> Result<image::RgbImage, String> {
    let path = Path::new(path);
    Ok(image::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .into_rgb8())
}

fn cmd_scan(args: &[String]) -> Result<(), String> {
    if args.len() != 2 {
        return Err("用法: e7-shop-bot scan <png路径>".into());
    }
    let image = load_image(&args[1])?;

    let detector = e7_vision::ScannerDetector::embedded().map_err(|e| e.to_string())?;
    let (result, engine, template_ms, engine_ms) = detector.diagnose_frame(&image);
    // 同一帧的坐标变换与页面证据：回答「颜色命中的位置和点击位置会不会错开」。
    let observe_started = std::time::Instant::now();
    let observation = e7_vision::shop_signals::observe(&image);
    let observe_ms = observe_started.elapsed().as_secs_f64() * 1000.0;
    let frame = observation.geometry.map(|geometry| {
        let content = geometry.content;
        serde_json::json!({
            "content": {
                "x": content.x, "y": content.y,
                "width": content.width, "height": content.height
            },
            "scale": geometry.scale(),
            "view_width": geometry.view_width(),
            "fills_client": content.fills_client(image.width(), image.height()),
        })
    });
    let payload = serde_json::json!({
        "image": args[1],
        "timing_ms": {
            "template_scan": template_ms,
            "engine_scan": engine_ms,
            "observe": observe_ms,
        },
        "frame": frame,
        "green_span": observation.green_span,
        "page_signals": {
            "screen": observation.signals.screen,
            "obtained": observation.signals.obtained,
            "anchor": observation.signals.anchor,
            "bottom": observation.signals.bottom,
            "rows_ready": observation.signals.rows_ready,
            "diamonds_insufficient": observation.signals.diamonds_insufficient,
        },
        "color_rows": observation.rows.iter().map(|hit| serde_json::json!({
            "row": hit.row, "rule": hit.rule, "kind": hit.kind, "point": [hit.point.0, hit.point.1],
        })).collect::<Vec<_>>(),
        "scan": result,
        "engine_scan": {
            "frame_decision": engine.frame_decision,
            "reliable_empty": engine.reliable_empty,
            "best_score": engine.best_score,
            "detections": engine.detections,
        },
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
    );
    Ok(())
}

/// 按指定采集方式抓取真实窗口画面并落盘。
///
/// 这是**只读**操作，不发送任何输入，因此可以在真实游戏窗口上安全地先验证
/// 采集链路是否可用，再决定要不要跑 `run`。`--backend screen_share`（默认）
/// 用的就是运行时的屏幕共享会话方式：目标窗口非前台/被遮挡时同样可用，
/// 且不会把它激活到前台；`--backend print_window` 走原截图方式对照。
fn cmd_capture(args: &[String]) -> Result<(), String> {
    if !(3..=5).contains(&args.len()) {
        return Err(
            "用法: e7-shop-bot capture <句柄> <out.png> [--backend screen_share|print_window]"
                .into(),
        );
    }
    let handle: u64 = args[1]
        .parse()
        .map_err(|e| format!("窗口句柄需要十进制数字: {e}"))?;
    let out_path = Path::new(&args[2]);
    let mut mode = e7_vision::CaptureMode::ScreenShare;
    if args.len() == 5 {
        if args[3] != "--backend" {
            return Err(format!(
                "未知选项: {}\n用法: capture <句柄> <out.png> [--backend screen_share|print_window]",
                args[3]
            ));
        }
        mode = e7_vision::CaptureMode::from_name(&args[4])
            .ok_or_else(|| format!("--backend 只接受 screen_share 或 print_window: {}", args[4]))?;
    } else if args.len() == 4 {
        return Err(
            "用法: e7-shop-bot capture <句柄> <out.png> [--backend screen_share|print_window]"
                .into(),
        );
    }

    let mut capture = e7_vision::WindowCapture::with_mode(handle, mode);
    let image = e7_core::Capture::grab(&mut capture).map_err(|e| e.to_string())?;
    image
        .save(out_path)
        .map_err(|e| format!("{}: {e}", out_path.display()))?;

    let (width, height) = image.dimensions();
    println!(
        "已保存 {} ({}x{})，采集方式={}，实际后端={:?}",
        out_path.display(),
        width,
        height,
        mode.as_str(),
        capture.backend()
    );
    Ok(())
}

/// 读取单张截图上购买弹窗里的金币价格（诊断用）。
///
/// 价格由**内嵌数字模板**读取，不需要 onnxruntime 或任何外部运行时。
/// 读不出来时 `price` 为 `null` —— 本工具宁可说"读不出来"，也不会猜一个价格。
fn cmd_price(args: &[String]) -> Result<(), String> {
    if args.len() != 2 {
        return Err("用法: e7-shop-bot price <png路径>".into());
    }
    let image = load_image(&args[1])?;
    let verify = e7_vision::DialogVerify::embedded()?;

    let started = std::time::Instant::now();
    let reading = verify.read_price(&image);
    let elapsed_ms = started.elapsed().as_millis();

    let payload = serde_json::json!({
        "image": args[1],
        "price": reading.as_ref().map(|reading| reading.value),
        "digits": reading.as_ref().map(|reading| reading.digits.clone()),
        "confidence": reading.as_ref().map(|reading| reading.confidence),
        "elapsed_ms": elapsed_ms,
        "note": "价格由内嵌数字模板读取，无需 onnxruntime。",
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
    );
    Ok(())
}

/// 跑完整弹窗校验并输出各阶段耗时。
///
/// 既是用户自查「识别在本机分辨率上到底对不对」的诊断命令，
/// 也是性能基准——校验链是真实运行里的热路径。
fn cmd_verify(args: &[String]) -> Result<(), String> {
    if args.len() != 2 {
        return Err("用法: e7-shop-bot verify <png路径>".into());
    }
    let image = load_image(&args[1])?;

    let started = std::time::Instant::now();
    let verifier = e7_vision::DialogVerifier::embedded().map_err(|e| e.to_string())?;
    let icon_template_load_ms = started.elapsed().as_millis();

    let started = std::time::Instant::now();
    let verify = e7_vision::DialogVerify::embedded()?;
    let digit_template_load_ms = started.elapsed().as_millis();

    let mut results = Vec::new();
    for kind in [
        e7_core::ItemKind::MysticMedal,
        e7_core::ItemKind::CovenantBookmark,
    ] {
        let icon_started = std::time::Instant::now();
        let icon = verifier.verify(&image, kind).status;
        let icon_ms = icon_started.elapsed().as_millis();

        let price_started = std::time::Instant::now();
        let price = verify.price_match_state(&image, kind);
        let price_ms = price_started.elapsed().as_millis();

        let total_started = std::time::Instant::now();
        let result = verify.verify_purchase_dialog(&verifier, &image, kind, true);
        let total_ms = total_started.elapsed().as_millis();

        results.push(serde_json::json!({
            "item_kind": kind,
            "status": result.status,
            "method": result.method,
            "total_ms": total_ms,
            "stages": {
                "icon_ms": icon_ms, "icon": icon,
                "price_ms": price_ms, "price": price,
            },
        }));
    }

    let price_started = std::time::Instant::now();
    let price_reading = verify.read_price(&image);
    let price_read_ms = price_started.elapsed().as_millis();

    let payload = serde_json::json!({
        "image": args[1],
        "timing_ms": {
            "icon_template_load": icon_template_load_ms,
            "digit_template_load": digit_template_load_ms,
        },
        "purchase_dialog": results,
        "price_reading": price_reading.map(|reading| serde_json::json!({
            "value": reading.value,
            "digits": reading.digits,
            "confidence": reading.confidence,
        })),
        "price_read_ms": price_read_ms,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
    );
    Ok(())
}

/// 运行前自检：把「跑不起来」的原因在启动前一次性说清楚。
fn cmd_doctor(args: &[String]) -> Result<(), String> {
    let mut handle = None;
    let mut forge = false;
    let mut arguments = args.iter();
    while let Some(flag) = arguments.next() {
        match flag.as_str() {
            "--forge" => forge = true,
            "--window" => {
                handle = Some(
                    arguments
                        .next()
                        .ok_or("缺少窗口句柄")?
                        .parse::<u64>()
                        .map_err(|_| "窗口句柄无效")?,
                )
            }
            _ => return Err(format!("未知选项：{flag}")),
        }
    }
    if handle.is_none() {
        handle = e7_vision::windows::unique_stove(&e7_vision::windows::list_windows()?)
            .map(|window| window.handle);
    }
    let (report, _) = crate::diagnostics::inspect(&crate::app::load_config(), handle, forge);
    for check in report.checks {
        println!("{}：{}", check.name, check.detail);
    }
    if report.failed > 0 {
        return Err(report.conclusion);
    }
    println!("{} · {} ms", report.conclusion, report.elapsed_ms);
    Ok(())
}

/// 抓取窗口截图并自动探测可识别的校准坐标。
///
/// **校准现在是可选的**：运行期每个动作点都走「实时识别 → 本轮学到 → 用户校准
/// → 比例兜底」，这个子命令的作用从「不做就启动不了」变成「想固定坐标时用」。
/// 默认只打印建议值，加 `--write` 才写入配置文件。
fn cmd_calibrate(args: &[String]) -> Result<(), String> {
    let mut handle: Option<u64> = None;
    let mut write = false;
    // 注意：分发时传的是完整 args（含子命令名），因此从下标 1 开始解析。
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--window" => {
                index += 1;
                handle = Some(
                    args.get(index)
                        .ok_or("--window 缺少取值")?
                        .parse()
                        .map_err(|e| format!("--window 需要十进制句柄: {e}"))?,
                );
            }
            "--write" => write = true,
            other => return Err(format!("未知选项: {other}")),
        }
        index += 1;
    }

    let mut config = crate::app::load_config();
    let handle = match handle.or(config.window.handle) {
        Some(handle) => handle,
        None => {
            return Err(
                "需要窗口句柄：`e7-shop-bot calibrate --window <句柄>`（先用 list-windows 查询）"
                    .into(),
            );
        }
    };

    let (width, height) = e7_vision::client_size(handle)
        .ok_or_else(|| format!("无法获取窗口客户区尺寸（句柄={handle}）"))?;
    let mut capture = e7_vision::WindowCapture::from_config(&config, handle);
    let image = e7_core::Capture::grab(&mut capture).map_err(|e| e.to_string())?;

    println!("窗口客户区: {width}x{height}");
    println!("截图尺寸  : {}x{}", image.width(), image.height());
    println!("映射方式  : {}", config.layout.aspect().as_str());
    println!();

    // 截图尺寸与客户区尺寸一致，因此探测到的坐标可直接当校准值用。
    let detected = e7_vision::find_shop_refresh_button(&image);
    match detected {
        Some((x, y)) => {
            println!("  ✅ 商店「立即更新」按钮：({x}, {y})");
            if write {
                config.calibration.refresh_point = Some((x as i32, y as i32));
                config.calibration.source_width = width;
                config.calibration.source_height = height;
                config.calibration.refresh_point_trusted = true;
            }
        }
        None => {
            println!("  ⚠️  未能在截图中找到商店「立即更新」按钮。");
            println!("     请确认截图时游戏正停在**秘密商店**界面（而不是其他页面或弹窗）。");
            println!("     （这不影响运行：届时会回退到比例兜底坐标。）");
        }
    }

    // 其余四项在弹窗没打开时无法实测，但比例兜底值可以直接算出来给用户看。
    let content = e7_core::layout::ContentRect::fit(width, height, config.layout.aspect())
        .ok_or_else(|| format!("窗口客户区太小（{width}x{height}），无法建立坐标系"))?;
    println!();
    println!("其余动作点（弹窗未打开时无法实测，以下是比例兜底值）：");
    for (name, anchor) in [
        ("刷新确认", e7_core::layout::Anchor::RefreshConfirm),
        ("购买确认", e7_core::layout::Anchor::PurchaseConfirm),
    ] {
        let point = content.point(anchor.ratio());
        println!("  · {name}：{point:?}（比例兜底）");
    }
    for (name, ratio) in [
        ("上滑起点", e7_core::layout::SCROLL_START),
        ("上滑终点", e7_core::layout::SCROLL_END),
    ] {
        let point = content.point(ratio);
        println!("  · {name}：{point:?}（比例兜底）");
    }
    println!();
    println!("这些点在运行期会优先用实时识别，识别不到才用上面的兜底值——");
    println!("因此**不填写也能跑**。想让坐标固定下来，可在「设置」页手工填写（格式 `x,y`）。");

    if write {
        if detected.is_none() {
            println!();
            println!("未探测到任何坐标，未写入配置。");
            return Ok(());
        }
        let path = crate::app::default_profile_path();
        e7_core::config::save_profile(&path, &config)?;
        println!();
        println!("已写入校准到 {}", path.display());
    } else {
        println!();
        println!("（当前为预览模式，未写入配置。加 --write 才会保存。）");
    }
    Ok(())
}

/// 一键导出失败工件：把 `failures/` 整包复制到目标目录，并生成
/// `manifest.json` 索引——每条列出 png/json 文件名与解析出的关键元数据，
/// 便于把整个排障包发给他人或归档，不必逐个翻 `.json`。
fn cmd_export_failures(args: &[String]) -> Result<(), String> {
    if !(2..=3).contains(&args.len()) {
        return Err(
            "用法: e7-shop-bot export-failures <输出目录> [failures源目录]\n\
                    （源目录缺省为 E7_FAILURE_DIR 或 ./failures）"
                .into(),
        );
    }
    let out_dir = std::path::PathBuf::from(&args[1]);
    // 优先级：第三个参数 > E7_FAILURE_DIR > 默认 ./failures。
    let src_dir = std::path::PathBuf::from(match args.get(2) {
        Some(path) => path.clone(),
        None => std::env::var("E7_FAILURE_DIR").unwrap_or_else(|_| "failures".into()),
    });
    if !src_dir.is_dir() {
        return Err(format!("失败工件目录不存在: {}", src_dir.display()));
    }

    std::fs::create_dir_all(&out_dir)
        .map_err(|e| format!("创建导出目录失败 {}: {e}", out_dir.display()))?;
    let src_canon =
        std::fs::canonicalize(&src_dir).map_err(|e| format!("无法定位源失败目录: {e}"))?;
    let out_canon =
        std::fs::canonicalize(&out_dir).map_err(|e| format!("无法定位导出目录: {e}"))?;
    if src_canon == out_canon {
        return Err("导出目录不能与源失败目录相同".into());
    }
    export_failures(&src_dir, &out_dir, std::time::SystemTime::now())
}

fn export_failures(
    src_dir: &Path,
    out_dir: &Path,
    now: std::time::SystemTime,
) -> Result<(), String> {
    let mut manifest = serde_json::Map::new();
    manifest.insert(
        "exported_from".into(),
        serde_json::Value::String(src_dir.display().to_string()),
    );
    manifest.insert(
        "exported_at_unix".into(),
        serde_json::Value::from(
            now.duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        ),
    );

    let mut items = Vec::new();
    let mut copied = 0usize;
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(src_dir).map_err(|e| format!("读取失败目录失败: {e}"))? {
        let entry = entry.map_err(|e| format!("读取工件条目失败: {e}"))?;
        if entry.file_type().map_err(|e| e.to_string())?.is_file() {
            entries.push(entry.path());
        }
    }
    entries.sort();
    for path in entries {
        let is_png = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
        let is_json = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
        if !is_png && !is_json {
            continue;
        }
        let file_name = match path.file_name() {
            Some(name) => name.to_string_lossy().to_string(),
            None => continue,
        };
        let dest = out_dir.join(&file_name);
        e7_core::storage::copy_replace(&path, &dest)
            .map_err(|e| format!("导出失败工件 {} 失败: {e}", path.display()))?;
        copied += 1;

        if is_json {
            // 把每份元数据的关键字段抽进 manifest，方便一眼看出失败原因。
            let bytes = std::fs::read(&dest).map_err(|e| format!("读取导出元数据失败: {e}"))?;
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                let mut item = serde_json::Map::new();
                item.insert("json".into(), file_name.clone().into());
                let png_path = path.with_extension("png");
                if png_path.is_file()
                    && let Some(png_name) = png_path.file_name()
                {
                    item.insert("png".into(), png_name.to_string_lossy().into_owned().into());
                }
                for key in [
                    "reason",
                    "failure_reason",
                    "state",
                    "operation_id",
                    "timestamp",
                    "item_kind",
                ] {
                    if let Some(v) = value.get(key) {
                        item.insert(key.into(), v.clone());
                    }
                }
                items.push(serde_json::Value::Object(item));
            }
        }
    }

    manifest.insert("count".into(), serde_json::Value::from(items.len()));
    manifest.insert("files_copied".into(), serde_json::Value::from(copied));
    manifest.insert("items".into(), serde_json::Value::Array(items));

    let manifest_path = out_dir.join("manifest.json");
    let manifest = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    e7_core::storage::replace(&manifest_path, &manifest)
        .map_err(|e| format!("写 manifest 失败: {e}"))?;

    println!("已导出 {copied} 个文件到 {}", out_dir.display());
    println!("索引: {}", manifest_path.display());
    Ok(())
}

/// 离线回放：把目录里按文件名排序的 png 逐帧喂给状态机，
/// 用真实识别器但假动作（不点击真实窗口），输出每帧的状态与决策，
/// 末尾给出完整动作审计——复现并复盘「这段画面当时会做什么」。
fn cmd_replay(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("用法: e7-shop-bot replay <帧目录> [--max-ticks N] [--json]".into());
    }
    let dir = &args[1];
    let mut max_ticks = 400usize;
    let mut json = false;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--max-ticks" => {
                i += 1;
                max_ticks = args
                    .get(i)
                    .ok_or("--max-ticks 缺值")?
                    .parse()
                    .map_err(|e| format!("--max-ticks 需正整数: {e}"))?;
                if max_ticks == 0 {
                    return Err("--max-ticks 需正整数（至少为 1）".into());
                }
            }
            "--json" => json = true,
            other => return Err(format!("未知 replay 选项: {other}")),
        }
        i += 1;
    }

    let capture = e7_vision::fake::DirFrameCapture::load(dir)?;
    let frames = capture.frame_count();
    let detector = e7_vision::vision::ScannerDetector::embedded().map_err(|e| e.to_string())?;
    let config = e7_core::config::BotConfig {
        fake_mode: true,
        ..Default::default()
    };
    let mut runner = AutomationRunner::new(
        config,
        Box::new(capture),
        Box::new(detector),
        Box::new(e7_vision::fake::FakeActions::default()),
    );

    let mut trace = Vec::new();
    for _ in 0..max_ticks {
        runner.ctx.advance_clock_ms(200);
        let event = runner.tick();
        let state = runner.current_state().unwrap_or("<none>");
        let terminal = event.is_terminal();
        trace.push(serde_json::json!({
            "tick": runner.ctx.tick_count,
            "state": state,
            "event": format!("{event:?}"),
        }));
        if terminal {
            break;
        }
    }

    let report = serde_json::json!({
        "frames": frames,
        "ticks": runner.ctx.tick_count,
        "final_state": runner.current_state().unwrap_or("<none>"),
        "stats": {
            "mystic": runner.stats().mystic_purchases,
            "covenant": runner.stats().covenant_purchases,
            "refreshes": runner.stats().refreshes,
        },
        "trace": trace,
        "action_audit": runner.ctx.action_audit,
    });

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "回放 {frames} 帧 / {} tick，最终状态 {}",
            runner.ctx.tick_count,
            runner.current_state().unwrap_or("<none>")
        );
        for step in trace {
            println!(
                "  tick={} state={} event={}",
                step["tick"], step["state"], step["event"]
            );
        }
        println!("--- 动作审计 ---\n{}", runner.action_audit_json());
    }
    Ok(())
}

fn cmd_list_windows(args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return Err(format!("list-windows 不接受额外参数: {}", args.join(" ")));
    }
    let windows = e7_vision::windows::list_windows()?;
    println!(
        "{}",
        serde_json::to_string_pretty(&windows).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn cmd_diagnose(args: &[String]) -> Result<(), String> {
    if args.len() != 2 {
        return Err("用法: e7-shop-bot diagnose <png路径>".into());
    }
    let image = load_image(&args[1])?;

    let scanner = e7_vision::vision::IconScanner::embedded().map_err(|e| e.to_string())?;
    let result = scanner.scan_once(&image);

    let dialog_verifier =
        e7_vision::dialog::DialogVerifier::embedded().map_err(|e| e.to_string())?;
    let refresh_verifier =
        e7_vision::refresh::RefreshVerifier::embedded().map_err(|e| e.to_string())?;

    let mut diagnostics = serde_json::Map::new();
    diagnostics.insert(
        "scan".into(),
        serde_json::to_value(&result).unwrap_or_default(),
    );

    let mut dialog_results = Vec::new();
    for detection in &result.detections {
        let verify = dialog_verifier.verify(&image, detection.item_kind);
        dialog_results.push(serde_json::to_value(&verify).unwrap_or_default());
    }
    diagnostics.insert(
        "dialog_verifications".into(),
        serde_json::Value::Array(dialog_results),
    );

    let refresh = refresh_verifier.verify(&image);
    diagnostics.insert(
        "refresh_verification".into(),
        serde_json::to_value(&refresh).unwrap_or_default(),
    );

    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::Value::Object(diagnostics))
            .map_err(|e| e.to_string())?
    );
    Ok(())
}

#[test]
fn failed_export_never_reports_partial_success_or_replaces_the_index() {
    use std::fs;
    let dir = std::env::temp_dir().join(format!("e7-failures-check-{}", std::process::id()));
    let from = dir.join("src");
    let to = dir.join("out");
    fs::create_dir(&dir).unwrap();
    fs::create_dir(&from).unwrap();
    fs::create_dir(&to).unwrap();
    let now = std::time::UNIX_EPOCH + std::time::Duration::from_secs(17);
    let manifest = to.join("manifest.json");
    fs::write(&manifest, b"old").unwrap();
    fs::write(from.join("a.json"), br#"{"reason":"test"}"#).unwrap();
    fs::write(from.join("a.png"), b"pixels").unwrap();
    fs::create_dir(to.join("a.png")).unwrap();
    assert!(export_failures(&from, &to, now).is_err());
    assert_eq!(fs::read(&manifest).unwrap(), b"old");
    fs::remove_dir(to.join("a.png")).unwrap();
    export_failures(&from, &to, now).unwrap();
    let first = fs::read(&manifest).unwrap();
    let parsed: serde_json::Value = serde_json::from_slice(&first).unwrap();
    assert_eq!(parsed["exported_at_unix"], 17);
    assert_eq!(parsed["files_copied"], 2);
    assert_eq!(parsed["items"][0]["png"], "a.png");
    export_failures(&from, &to, now).unwrap();
    assert_eq!(fs::read(manifest).unwrap(), first);
    fs::remove_dir_all(dir).unwrap();
}
