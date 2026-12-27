//! 渲染后端在**编译期**定好：wgpu（GPU）优先，tiny-skia（CPU）兜底。
//!
//! 历史：0.13 那版 wgpu 每个窗口不管有没有变化都重画一帧，空闲实测
//! 99.4% 单核 / 296 MiB，所以当时把它整个去掉、只留软渲染。
//! 0.14 改成「有变化才重绘」（`unconditional-rendering` 变成 opt-in）后该问题不复现：
//! 同一份界面 GPU 下整页滑动 120 fps、空放 20 秒 CPU 时间 0.0 ms；
//! 而软渲染整页动画被单帧光栅化（内容区 62 ms）锁在 ~16 fps，所以默认走 GPU。
//!
//! 两个特性同时开 = `iced_renderer::fallback::Compositor<wgpu, tiny-skia>`：
//! GPU 初始化失败（老显卡 / 远程桌面 / 无驱动）时自动退回 CPU 画，而不是启动就崩。
//! 下面那条测试守的是真正会回归的东西：**不要重新打开无条件重绘**。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod app_update;
mod cli;
mod diagnostics;
mod gear;
mod ui;

use std::env;

fn main() {
    pin_wgpu_backend();
    // 必须在任何窗口查询之前声明：否则 `GetClientRect`（逻辑像素）与
    // `PrintWindow` 位图（物理像素）会不同源，坐标整体差一个 DPI 缩放。
    if let Err(error) = e7_vision::enable_per_monitor_dpi() {
        eprintln!("警告: {error}");
    }
    let args: Vec<String> = env::args().collect();

    // 仅单独传 `--overlay` 时表示「启动图形界面并直接打开悬浮统计窗」，避免吞掉 CLI 子命令参数。
    let open_overlay = matches!(&args[1..], [flag] if flag == "--overlay");

    let restart = match &args[1..] {
        [flag, settings] if flag == app::REOPEN_GUI => Some(settings.as_str()),
        _ => None,
    };
    if args.len() > 1 && !open_overlay && restart.is_none() && app::gear_file().is_none() {
        #[cfg(windows)]
        attach_parent_console();
        if let Err(e) = cli::run(&args[1..]) {
            eprintln!("错误: {e}");
            std::process::exit(1);
        }
    } else if let Err(e) = app::launch_gui(open_overlay, restart) {
        eprintln!("启动失败: {e}");
        #[cfg(windows)]
        show_error_dialog(&e);
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn pin_wgpu_backend() {
    // **必须固定成 DX12。** wgpu 在 Windows 上默认会把 Vulkan 排在 DX12 前面，
    // 而 iced 0.14 的 `daemon` 入口（本程序用的就是这个：多窗口、主窗口后开）
    // 在 Vulkan 呈现路径上会空转：窗口画完两帧后事件循环不再收到任何事件，
    // 但有一个线程持续烧满一个核。
    //
    // 实测（本机、release、主窗口可见、静置 8 秒的进程级 CPU 时间）：
    //   默认（选中 Vulkan）   8 000 ms = 100% 单核 / 296 MiB   ← 老症状原样复现
    //   WGPU_BACKEND=dx12       0 ms = 0.0% 单核 / 189 MiB     ← 现在
    //   WGPU_BACKEND=gl         0 ms = 0.0% 单核 / 312 MiB
    // 同一份代码用 `application` 入口时 Vulkan 不空转，所以这是 daemon 与
    // Vulkan 的交互问题，不是「GPU 不能用于常驻工具」。
    //
    // 用环境变量而不是改 iced：`WGPU_BACKEND` 是 wgpu 自己读的后端过滤器，
    // 在创建实例之前写入即可生效，不需要 fork 依赖。
    let backend = std::env::var("E7_WGPU_BACKEND").unwrap_or_else(|_| "dx12".to_owned());
    // SAFETY: 启动阶段、单线程，iced/wgpu 的任何线程都还没创建。
    unsafe { std::env::set_var("WGPU_BACKEND", &backend) };
}

#[cfg(not(windows))]
fn pin_wgpu_backend() {}

#[cfg(windows)]
fn attach_parent_console() {
    use std::ffi::c_void;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const STD_INPUT_HANDLE: u32 = (-10i32) as u32;
    const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
    const STD_ERROR_HANDLE: u32 = (-12i32) as u32;
    const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
        fn GetStdHandle(std_handle: u32) -> *mut c_void;
        fn SetStdHandle(std_handle: u32, handle: *mut c_void) -> i32;
    }
    let valid = |h: *mut c_void| !h.is_null() && h != INVALID_HANDLE_VALUE;
    unsafe {
        let stdin = GetStdHandle(STD_INPUT_HANDLE);
        let stdout = GetStdHandle(STD_OUTPUT_HANDLE);
        let stderr = GetStdHandle(STD_ERROR_HANDLE);
        if valid(stdin) && valid(stdout) && valid(stderr) {
            return;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS) != 0 {
            // 保留调用方已经重定向的管道/文件句柄，只让未绑定的标准流接入父控制台。
            if valid(stdin) {
                let _ = SetStdHandle(STD_INPUT_HANDLE, stdin);
            }
            if valid(stdout) {
                let _ = SetStdHandle(STD_OUTPUT_HANDLE, stdout);
            }
            if valid(stderr) {
                let _ = SetStdHandle(STD_ERROR_HANDLE, stderr);
            }
        }
    }
}

#[cfg(windows)]
fn show_error_dialog(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let text: Vec<u16> = format!("{message}\0").encode_utf16().collect();
    let title: Vec<u16> = "启动失败\0".encode_utf16().collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(test)]
mod tests {
    /// 默认后端必须是 DX12，且用户可覆盖。
    ///
    /// 这条测试守的是「空闲烧满一个核」这个最贵的回归：wgpu 默认会选 Vulkan，
    /// 而 iced 0.14 的 daemon 入口在 Vulkan 下空闲 100% 单核。它不是功能错误，
    /// 界面看起来完全正常，只有量 CPU 时间才露馅。
    #[cfg(windows)]
    #[test]
    fn wgpu_backend_is_pinned_to_dx12() {
        let previous_override = std::env::var("E7_WGPU_BACKEND").ok();
        let previous_backend = std::env::var("WGPU_BACKEND").ok();

        unsafe { std::env::remove_var("E7_WGPU_BACKEND") };
        super::pin_wgpu_backend();
        assert_eq!(
            std::env::var("WGPU_BACKEND").as_deref(),
            Ok("dx12"),
            "默认必须固定成 DX12：Vulkan 下 daemon 空闲会烧满一个核"
        );

        unsafe { std::env::set_var("E7_WGPU_BACKEND", "gl") };
        super::pin_wgpu_backend();
        assert_eq!(
            std::env::var("WGPU_BACKEND").as_deref(),
            Ok("gl"),
            "E7_WGPU_BACKEND 应当能覆盖默认后端"
        );

        unsafe {
            match previous_override {
                Some(value) => std::env::set_var("E7_WGPU_BACKEND", value),
                None => std::env::remove_var("E7_WGPU_BACKEND"),
            }
            match previous_backend {
                Some(value) => std::env::set_var("WGPU_BACKEND", value),
                None => std::env::remove_var("WGPU_BACKEND"),
            }
        }
    }

    /// 渲染后端：GPU 优先、CPU 兜底，且**必须保持响应式渲染**。
    ///
    /// 这条测试守的是一个踩过两次的坑：0.13 的 wgpu 每帧无条件重绘，空闲吃满一个核，
    /// 于是整个后端被去掉、只剩软渲染——连带把整页动画锁在 ~16 fps。
    /// 0.14 默认响应式渲染后 GPU 才可用，所以「不要重新打开 `unconditional-rendering`」
    /// 是这次迁移里唯一会静默回归的东西（界面照常好看，只有 CPU 时间会露馅）。
    ///
    /// 判断依据是**源码文本**：这两个后端都只能通过 iced 的特性开关引入。
    #[test]
    fn gpu_backend_is_default_and_stays_reactive() {
        let cargo_toml = include_str!("../Cargo.toml");
        let iced_block = cargo_toml
            .split("iced = {")
            .nth(1)
            .expect("Cargo.toml 里应有 iced 依赖声明");
        let features = iced_block
            .split(']')
            .next()
            .expect("iced 依赖应有 features 列表");

        assert!(
            features.contains("\"wgpu\""),
            "必须启用 wgpu：整页动画在软渲染下只有 ~16 fps。features 实际为: {features}"
        );
        assert!(
            features.contains("\"tiny-skia\""),
            "保留 tiny-skia 兜底：GPU 初始化失败时不能直接崩。features 实际为: {features}"
        );
        assert!(
            !features.contains("unconditional-rendering"),
            "不要打开无条件重绘：空闲会每帧重画，实测 99% 单核。features 实际为: {features}"
        );
    }
}
