//! Blocking diagnostics services used by the GUI and CLI.
//!
//! The UI only schedules these functions on a worker thread.  All filesystem and
//! Win32 probing stays here so rendering and runner control remain responsive.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use e7_core::config::BotConfig;
use e7_core::forge::Scene;
use e7_core::{Capture, Detector};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorCheck {
    pub name: String,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DoctorReport {
    pub elapsed_ms: u128,
    pub checks: Vec<DoctorCheck>,
    pub passed: usize,
    pub warnings: usize,
    pub failed: usize,
    pub conclusion: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ExportReport {
    pub output_dir: String,
    pub files_copied: usize,
    pub artifacts: usize,
}

fn check(name: &str, status: &str, detail: impl Into<String>) -> DoctorCheck {
    DoctorCheck {
        name: name.to_string(),
        status: status.to_string(),
        detail: detail.into(),
    }
}

pub fn inspect(
    config: &BotConfig,
    handle: Option<u64>,
    forge: bool,
) -> (DoctorReport, Option<image::RgbImage>) {
    let started = Instant::now();
    let mut report = DoctorReport::default();
    let mut picture = None;
    let mut stage = "游戏窗口";
    let result = (|| -> Result<(), String> {
        let handle = handle.ok_or("尚未绑定游戏窗口")?;
        let identity = e7_vision::windows::window_identity(handle)?;
        report.checks.push(check(
            stage,
            "pass",
            format!("{} × {}", identity.client_width, identity.client_height),
        ));
        // 输入权限单列，不能妨碍只读预览或盖掉最后一项任务识别结果。
        use e7_vision::windows::{ELEVATION_HINT, InputAccess};
        report
            .checks
            .push(match InputAccess::for_process(identity.pid) {
                InputAccess::Compatible => check("输入权限", "pass", "未发现权限冲突，未发送输入"),
                InputAccess::ElevationRequired => check("输入权限", "warning", ELEVATION_HINT),
                InputAccess::Unknown => {
                    check("输入权限", "warning", "无法读取进程权限，未发送输入")
                }
            });
        stage = "画面采集";
        let mut capture = e7_vision::WindowCapture::from_config(config, handle);
        let frame = capture.grab().map_err(|error| error.to_string())?;
        if frame.dimensions() != (identity.client_width, identity.client_height) {
            return Err("窗口尺寸变化，请重新检查".into());
        }
        let backend_label = match capture.backend().ok_or("截图后端不可用")? {
            e7_vision::capture::CaptureBackend::GraphicsCapture => "屏幕共享",
            e7_vision::capture::CaptureBackend::PrintWindow => "窗口截图",
            e7_vision::capture::CaptureBackend::Screen => "前台屏幕截图",
        };
        report.checks.push(check(stage, "pass", backend_label));
        let image = picture.insert(frame);
        stage = "任务识别";
        let label = if forge {
            let scene = e7_vision::forge::ForgeVision::embedded()?
                .observe(image)?
                .0
                .scene;
            if !matches!(scene, Scene::Main | Scene::Lobby | Scene::LevelUp) {
                return Err("未识别到铁匠铺或活动入口".into());
            }
            scene.label().to_string()
        } else {
            let detector =
                e7_vision::ScannerDetector::embedded().map_err(|error| error.to_string())?;
            if detector.page_signals(image).screen != Some(true) {
                return Err("未识别到秘密商店货架".into());
            }
            let scan = detector.scan(image);
            if scan.is_invalid_frame() {
                return Err("画面无效，请检查遮挡或最小化状态".into());
            }
            format!("秘密商店 · {} 个候选", scan.confirmed().count())
        };
        report.checks.push(check(stage, "pass", label));
        Ok(())
    })();
    if let Err(error) = result {
        report.checks.push(check(stage, "fail", error));
    }
    (finish_doctor(report, started), picture)
}

fn finish_doctor(mut report: DoctorReport, started: Instant) -> DoctorReport {
    report.passed = report.checks.iter().filter(|c| c.status == "pass").count();
    report.warnings = report
        .checks
        .iter()
        .filter(|c| c.status == "warning")
        .count();
    report.failed = report.checks.iter().filter(|c| c.status == "fail").count();
    report.conclusion = report
        .checks
        .iter()
        .find(|item| item.status == "fail")
        .map(|item| item.detail.clone())
        .unwrap_or_else(|| {
            if report.warnings > 0 {
                "画面识别通过，请检查输入权限".into()
            } else {
                "画面识别通过".into()
            }
        });
    report.elapsed_ms = started.elapsed().as_millis();
    report
}

pub fn export_diagnostics(
    source: impl AsRef<Path>,
    destination: impl AsRef<Path>,
    doctor_json: &str,
    report_text: &str,
    action_audit_json: &str,
    run_snapshot_json: &str,
) -> Result<ExportReport, String> {
    let source = source.as_ref();
    let destination = destination.as_ref();
    fs::create_dir_all(destination).map_err(|e| format!("创建诊断目录失败：{e}"))?;
    if source.is_dir()
        && let (Ok(src_canon), Ok(dst_canon)) =
            (fs::canonicalize(source), fs::canonicalize(destination))
        && src_canon == dst_canon
    {
        return Err("诊断导出目录不能与失败源目录相同".into());
    }
    let mut files_copied = 0;
    let mut artifacts = 0;
    let mut items = Vec::new();
    if source.is_dir() {
        let mut entries: Vec<PathBuf> = fs::read_dir(source)
            .map_err(|e| format!("读取失败目录失败：{e}"))?
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();
        for path in entries {
            if !path.is_file() {
                continue;
            }
            let ext = path.extension().and_then(|x| x.to_str());
            let is_png = ext.is_some_and(|e| e.eq_ignore_ascii_case("png"));
            let is_json = ext.is_some_and(|e| e.eq_ignore_ascii_case("json"));
            if !is_png && !is_json {
                continue;
            }
            let Some(name) = path.file_name() else {
                continue;
            };
            fs::copy(&path, destination.join(name))
                .map_err(|e| format!("复制 {} 失败：{e}", path.display()))?;
            files_copied += 1;
            if is_json {
                artifacts += 1;
                let mut item = Map::new();
                item.insert(
                    "json".into(),
                    Value::String(name.to_string_lossy().into_owned()),
                );
                let png_path = path.with_extension("png");
                if png_path.is_file()
                    && let Some(png_name) = png_path.file_name()
                {
                    item.insert(
                        "png".into(),
                        Value::String(png_name.to_string_lossy().into_owned()),
                    );
                }
                if let Ok(text) = fs::read_to_string(&path)
                    && let Ok(value) = serde_json::from_str::<Value>(&text)
                {
                    for key in [
                        "reason",
                        "failure_reason",
                        "state",
                        "operation_id",
                        "timestamp",
                        "item_kind",
                    ] {
                        if let Some(value) = value.get(key) {
                            item.insert(key.to_string(), value.clone());
                        }
                    }
                }
                items.push(Value::Object(item));
            }
        }
    }
    let manifest = serde_json::json!({"exported_from": source.display().to_string(), "files_copied": files_copied, "count": artifacts, "items": items});
    write_text(
        destination.join("manifest.json"),
        &serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
    )?;
    write_text(destination.join("doctor.json"), doctor_json)?;
    write_text(destination.join("report.txt"), report_text)?;
    write_text(destination.join("action_audit.json"), action_audit_json)?;
    write_text(destination.join("run_snapshot.json"), run_snapshot_json)?;
    Ok(ExportReport {
        output_dir: destination.display().to_string(),
        files_copied,
        artifacts,
    })
}

fn write_text(path: PathBuf, text: &str) -> Result<(), String> {
    fs::write(&path, text).map_err(|e| format!("写入 {} 失败：{e}", path.display()))
}

pub fn default_diagnostics_dir() -> PathBuf {
    // 放在配置目录下（可写），避免程序工作目录位于 Program Files 等只读路径时导出失败；
    // 毫秒 + pid：同一秒内连续导出不能互相覆盖 manifest/doctor/report。
    crate::app::default_profile_path()
        .with_file_name("diagnostics")
        .join(format!(
            "diag_{}_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            std::process::id()
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn input_warning_keeps_preview_available_and_does_not_hide_a_scene_failure() {
        let mut report = DoctorReport::default();
        report.checks.push(check(
            "输入权限",
            "warning",
            e7_vision::windows::ELEVATION_HINT,
        ));
        report.checks.push(check("任务识别", "pass", "秘密商店"));
        let mut report = finish_doctor(report, Instant::now());
        assert_eq!((report.passed, report.warnings, report.failed), (1, 1, 0));
        assert!(report.conclusion.contains("输入权限"));
        report
            .checks
            .push(check("任务识别", "fail", "未识别到货架"));
        assert_eq!(
            finish_doctor(report, Instant::now()).conclusion,
            "未识别到货架"
        );
    }

    #[test]
    fn export_writes_manifest_and_runtime_files() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("e7-diag-{}", std::process::id()));
        let source = root.join("failures");
        let destination = root.join("out");
        fs::create_dir_all(&source).unwrap();
        RgbImage::from_pixel(2, 2, Rgb([1, 2, 3]))
            .save(source.join("a.png"))
            .unwrap();
        fs::write(
            source.join("a.json"),
            r#"{"failure_reason":"timeout","state":"refreshing"}"#,
        )
        .unwrap();
        let result = export_diagnostics(&source, &destination, "{}", "report", "[]", "{}").unwrap();
        assert_eq!(result.artifacts, 1);
        assert!(destination.join("manifest.json").is_file());
        assert!(destination.join("action_audit.json").is_file());
        let _ = fs::remove_dir_all(root);
    }
}
