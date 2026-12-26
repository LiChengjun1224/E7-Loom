//! ONNX Runtime 初始化与模型加载。
//!
//! 走 `load-dynamic` 模式：不在链接期绑定 onnxruntime，而是在运行时加载
//! `onnxruntime.dll`。这样构建不需要联网下载二进制，也便于把 DLL 一起打包分发。

use std::path::Path;
use std::sync::OnceLock;

use ort::environment::Environment;
use ort::session::Session;

static INIT: OnceLock<Result<(), String>> = OnceLock::new();

/// 让 ort 环境活到进程结束，避免退出时调用 `ReleaseEnv` 崩溃。
///
/// `ort` 在 Windows 上注册了一个 `.CRT$XLB` TLS 回调，进程退出时会执行
/// `G_ENV.lock().take()`，把全局持有的 `Arc<Environment>` 丢掉；引用计数归零
/// 就会调用 ONNX Runtime 的 `ReleaseEnv`。这一步在 DLL 已经开始卸载之后运行，
/// 实测会触发 `__fastfail(FAST_FAIL_...)`，进程以 `0xc0000409`
/// （STATUS_STACK_BUFFER_OVERRUN）退出——所有测试都已经打印 `ok` 之后才崩，
/// 所以表现为「测试全过、进程却非零退出」。
///
/// 这里故意泄漏一份 `Arc`：退出回调仍会取走 `G_ENV` 里的那一份，但引用计数
/// 停在 1，`ReleaseEnv` 不会被调用，崩溃随之消失。泄漏的是进程级单例环境，
/// 生命周期本来就等于进程，代价可以忽略。
fn keep_environment_alive() {
    if let Ok(environment) = Environment::current() {
        std::mem::forget(environment);
    }
}

/// 供外部指定 `onnxruntime.dll` 路径的环境变量（优先级最高）。
pub const DYLIB_ENV: &str = "E7_ORT_DYLIB";

/// 确保 onnxruntime 已加载。可重复调用，只有第一次真正生效。
pub fn ensure_initialized() -> Result<(), String> {
    INIT.get_or_init(do_init).clone()
}

fn do_init() -> Result<(), String> {
    // 1) 显式环境变量
    if let Ok(path) = std::env::var(DYLIB_ENV)
        && !path.trim().is_empty()
    {
        return init_from(Path::new(path.trim()));
    }
    // 2) 与可执行文件同目录（打包分发的默认布局）
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        let candidate = exe_dir.join(DYLIB_NAME);
        if candidate.exists() {
            return init_from(&candidate);
        }
    }
    // 3) 交给 ort 自己按 ORT_DYLIB_PATH / 系统搜索路径找
    // `commit()` 返回的是「本次是否为首次初始化」的 bool，不是 Result。
    if !ort::init().commit() {
        log::warn!("[OCR] ort 环境此前已初始化；若加载失败请设置 {DYLIB_ENV} 指向 {DYLIB_NAME}");
    }
    Ok(())
}

fn init_from(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("{DYLIB_ENV} 指向的文件不存在: {}", path.display()));
    }
    ort::init_from(path)
        .map_err(|e| format!("加载 onnxruntime 失败 ({}): {e}", path.display()))?
        .commit();
    Ok(())
}

#[cfg(windows)]
pub const DYLIB_NAME: &str = "onnxruntime.dll";
#[cfg(not(windows))]
pub const DYLIB_NAME: &str = "libonnxruntime.so";

/// 从内嵌字节加载一个 ONNX 会话。
///
/// 模型通过 `include_bytes!` 编进二进制，因此运行时不依赖任何外部模型文件。
pub fn session_from_embedded(bytes: &[u8]) -> Result<Session, String> {
    ensure_initialized()?;
    // `Session::builder()` 内部会调用 `Environment::current()`，即在这一步创建
    // ort 的全局环境。创建之后立刻固定住它，避免进程退出时 `ReleaseEnv` 崩溃
    // （原因见 `keep_environment_alive`）。
    let mut builder = Session::builder().map_err(|e| format!("创建会话构建器失败: {e}"))?;
    keep_environment_alive();
    builder
        .commit_from_memory(bytes)
        .map_err(|e| format!("加载内嵌模型失败: {e}"))
}
