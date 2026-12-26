//! 失败工件记录：把失败瞬间的截图 + 元数据落盘，便于事后复盘。
//!
//! 对应 Python 版 `utils/failure_recorder.py`。每份工件是一对文件：
//! `<时间戳>_<序号>_<原因>.png` 与同名 `.json`。
//!
//! 关键约定：**记录失败绝不能影响主流程**。所有 IO 错误只写日志、不外抛，
//! 出错时还会清掉已写了一半的文件，避免留下「有 png 没 json」的残缺工件。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use image::RgbImage;
use serde_json::{Map, Value};

/// 失败工件记录器。`output_dir` 在首次写入时才按需创建。
///
/// `max_artifacts` 是磁盘配额：保留最近 N 张截图（连同同名 .json 一起删），
/// 超限时按文件名时间戳顺序删最旧。`0` 表示不限制。
pub struct FailureRecorder {
    output_dir: PathBuf,
    counter: u64,
    max_artifacts: usize,
}

impl FailureRecorder {
    pub fn new(output_dir: impl Into<PathBuf>) -> Self {
        Self::with_quota(output_dir, 0)
    }

    /// 带磁盘配额的构造。`max_artifacts == 0` 表示不限制。
    pub fn with_quota(output_dir: impl Into<PathBuf>, max_artifacts: usize) -> Self {
        Self {
            output_dir: output_dir.into(),
            counter: 0,
            max_artifacts,
        }
    }

    pub fn output_dir(&self) -> &Path {
        &self.output_dir
    }

    /// 已记录（本次进程内）的工件数量。
    pub fn recorded_count(&self) -> u64 {
        self.counter
    }

    /// 记录一次失败，返回落盘的截图路径。
    ///
    /// `metadata` 的键值会**平铺到顶层**，与 Python 版 `record_failure` 的
    /// `metadata.update(failure_metadata)` 行为一致——工件 JSON 是一层扁平对象，
    /// 不是嵌套的 `context`。
    ///
    /// 仅在 png 与 json 都写成功后才返回路径；任一步失败都返回 `None`。
    pub fn record(
        &mut self,
        image: &RgbImage,
        reason: &str,
        metadata: Map<String, Value>,
    ) -> Option<PathBuf> {
        let sequence = self.counter.saturating_add(1);
        let stamp = timestamp_now();
        let safe_reason = sanitize_reason(reason);
        let base_name = format!("{stamp}_{sequence:04}_{safe_reason}");

        if let Err(error) = fs::create_dir_all(&self.output_dir) {
            log::warn!(
                "失败记录器：创建目录 {} 失败: {error}",
                self.output_dir.display()
            );
            return None;
        }

        let image_path = self.output_dir.join(format!("{base_name}.png"));
        if let Err(error) = image.save(&image_path) {
            log::warn!("失败记录器：保存截图失败: {error}");
            // image::save 可能已经创建了文件（写一半才失败，如磁盘满），
            // 与元数据失败分支一样清掉，避免留下「有 png 没 json」的残缺工件。
            remove_partial(&[&image_path]);
            return None;
        }

        // 基础字段的字段名与 Python 版保持兼容（ImageShape 用 numpy 的 (高, 宽, 通道) 顺序）。
        let (width, height) = image.dimensions();
        let mut fields = Map::new();
        fields.insert("timestamp".into(), Value::String(stamp));
        fields.insert("sequence".into(), Value::from(sequence));
        fields.insert("reason".into(), Value::String(reason.to_string()));
        fields.insert(
            "image_shape".into(),
            Value::Array(vec![
                Value::from(height),
                Value::from(width),
                Value::from(3u32),
            ]),
        );
        fields.insert("context".into(), Value::Object(Map::new()));
        fields.extend(metadata);

        let metadata_path = self.output_dir.join(format!("{base_name}.json"));
        match serde_json::to_string_pretty(&Value::Object(fields)) {
            Ok(text) => {
                if let Err(error) = fs::write(&metadata_path, text) {
                    log::warn!("失败记录器：保存元数据失败: {error}");
                    remove_partial(&[&image_path, &metadata_path]);
                    return None;
                }
            }
            Err(error) => {
                log::warn!("失败记录器：序列化元数据失败: {error}");
                remove_partial(&[&image_path]);
                return None;
            }
        }

        // 只有 png + json 都写成功才算记录过，recorded_count() 不虚高。
        self.counter = sequence;
        log::warn!("失败记录已保存: {base_name}");
        self.prune_oldest();
        Some(image_path)
    }

    /// 配额修剪：当目录里的 `.png` 超过 `max_artifacts` 时，按文件名
    /// （`YYYYMMDD_HHMMSS_序号` 前缀天然按时间排序）删最旧的一组，
    /// 连同同名 `.json` 一起清。`max_artifacts == 0` 时不做任何事。
    ///
    /// 与记录本身一样，修剪失败只记日志、不影响主流程。
    fn prune_oldest(&self) {
        if self.max_artifacts == 0 {
            return;
        }
        let entries = match fs::read_dir(&self.output_dir) {
            Ok(entries) => entries,
            Err(_) => return,
        };
        let mut pngs: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
            .collect();
        if pngs.len() <= self.max_artifacts {
            return;
        }
        // 按实际修改时间排序：文件名时间戳会因系统时钟回拨 / 序号超过 4 位
        // 而失真，字典序会删掉刚写的新工件。同名时再用文件名兜底。
        pngs.sort_by_cached_key(|path| {
            (
                fs::metadata(path).and_then(|m| m.modified()).ok(),
                path.clone(),
            )
        });
        let excess = pngs.len() - self.max_artifacts;
        for image_path in pngs.into_iter().take(excess) {
            let json_path = image_path.with_extension("json");
            for path in [&image_path, &json_path] {
                if let Err(error) = fs::remove_file(path) {
                    if error.kind() != std::io::ErrorKind::NotFound {
                        log::warn!("失败记录器：配额清理 {} 失败: {error}", path.display());
                    }
                }
            }
        }
        log::debug!(
            "失败记录器：按配额清理 {excess} 张最旧截图（上限 {}）",
            self.max_artifacts
        );
    }
}

fn sanitize_reason(reason: &str) -> String {
    let sanitized: String = reason
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    let trimmed = sanitized.trim_matches('_');
    if trimmed.is_empty() {
        "unknown".to_string()
    } else {
        trimmed.to_string()
    }
}

fn remove_partial(paths: &[&Path]) {
    for path in paths {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => log::warn!("失败记录器：清理残留文件 {} 失败: {error}", path.display()),
        }
    }
}

/// 本地时间 `YYYYMMDD_HHMMSS`。
///
/// 不引入 `chrono`/`time`：这里只需要一个可排序的时间戳，用 Unix 秒加上
/// 时区偏移自行换算即可，省掉一个依赖和一次平台分支。
fn timestamp_now() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0);
    format_timestamp(seconds + local_utc_offset_seconds())
}

fn format_timestamp(local_seconds: i64) -> String {
    let days = local_seconds.div_euclid(86_400);
    let seconds_of_day = local_seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3600;
    let minute = (seconds_of_day % 3600) / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}{month:02}{day:02}_{hour:02}{minute:02}{second:02}")
}

/// 本机时区相对 UTC 的偏移（秒）。
///
/// `std` 不提供时区信息，而这里一旦引入 `chrono` 就要多带一个不小的时间库。
/// 折中方案：优先认 `E7_SHOP_BOT_UTC_OFFSET_MINUTES`，其次认 `TZ` 里的固定偏移，
/// 都没有时在 Windows 上默认东八区（本工具的用户与游戏服务器都在这条时区线上）。
/// 唯一后果是工件文件名上的时间可能偏，不影响任何判定逻辑。
fn local_utc_offset_seconds() -> i64 {
    if let Some(minutes) = std::env::var("E7_SHOP_BOT_UTC_OFFSET_MINUTES")
        .ok()
        .and_then(|value| value.trim().parse::<i64>().ok())
    {
        return minutes * 60;
    }
    if let Some(offset) = std::env::var("TZ").ok().and_then(|tz| parse_tz_offset(&tz)) {
        return offset;
    }
    if cfg!(windows) {
        8 * 3600
    } else {
        0
    }
}

/// 解析 `TZ` 里 `+08:00` / `-0500` 形式的固定偏移；其余形式（如 `Asia/Shanghai`）返回 `None`。
fn parse_tz_offset(tz: &str) -> Option<i64> {
    let tz = tz.trim();
    let (sign, rest) = match tz.chars().next()? {
        '+' => (1, &tz[1..]),
        '-' => (-1, &tz[1..]),
        _ => return None,
    };
    let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 2 {
        return None;
    }
    let hours: i64 = digits[0..2].parse().ok()?;
    let minutes: i64 = if digits.len() >= 4 {
        digits[2..4].parse().ok()?
    } else {
        0
    };
    Some(sign * (hours * 3600 + minutes * 60))
}

/// Howard Hinnant 的 `civil_from_days`：把「1970-01-01 起的天数」换算成公历日期。
fn civil_from_days(days_since_epoch: i64) -> (i32, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year as i32, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        // 闰日：2024-02-29 是 1970 起的第 19782 天。
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    }

    #[test]
    fn tz_offset_accepts_colon_and_bare_forms() {
        assert_eq!(parse_tz_offset("+08:00"), Some(8 * 3600));
        assert_eq!(parse_tz_offset("-0530"), Some(-(5 * 3600 + 1800)));
        assert_eq!(parse_tz_offset("Asia/Shanghai"), None);
    }

    #[test]
    fn timestamp_has_expected_shape() {
        let stamp = timestamp_now();
        assert_eq!(stamp.len(), 15, "期望 YYYYMMDD_HHMMSS，实际 {stamp}");
        assert!(stamp.chars().all(|c| c.is_ascii_digit() || c == '_'));
        assert_eq!(&stamp[8..9], "_");
    }

    /// `format_timestamp` 接收的是**已经加过时区偏移的本地秒数**，
    /// 偏移是在调用方 `timestamp_now()` 里加的。
    ///
    /// 这条测试原先写成"传入 UTC 秒数却期望本地时间"，是测试自身的错误：
    /// 它断言 `format_timestamp(1_759_708_800) == "20251006_080000"`，
    /// 而按当前（正确的）实现，同一个输入应当得到 `20251006_000000`。
    #[test]
    fn format_timestamp_formats_local_seconds() {
        // 1759708800 = 2025-10-06T00:00:00Z
        assert_eq!(format_timestamp(1_759_708_800), "20251006_000000");
        // 同一时刻在东八区（+8h）即 08:00
        assert_eq!(
            format_timestamp(1_759_708_800 + 8 * 3600),
            "20251006_080000"
        );
    }

    /// `timestamp_now()` 必须把本机时区偏移算进去，否则失败工件的时间戳整体偏移。
    #[test]
    fn timestamp_now_includes_local_offset() {
        let utc = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("系统时间早于 UNIX 纪元")
            .as_secs() as i64;
        let offset = local_utc_offset_seconds();
        let produced = timestamp_now();
        // 允许跨越秒边界，因此接受相邻两秒的结果。
        let expected = [
            format_timestamp(utc + offset),
            format_timestamp(utc + 1 + offset),
        ];
        assert!(
            expected.contains(&produced),
            "timestamp_now() = {produced}，期望 {expected:?}"
        );
    }

    #[test]
    fn record_writes_matching_png_and_json() {
        let dir =
            crate::testing::temp_root().join(format!("e7-failure-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut recorder = FailureRecorder::new(&dir);
        let image = RgbImage::from_pixel(8, 6, image::Rgb([1, 2, 3]));
        let mut metadata = Map::new();
        metadata.insert("state".into(), Value::String("purchasing".into()));

        let path = recorder.record(&image, "purchase_attempt_failed", metadata);
        let path = path.expect("记录应当成功");
        assert!(path.exists());
        let metadata_path = path.with_extension("json");
        assert!(metadata_path.exists());
        assert_eq!(recorder.recorded_count(), 1);

        let text = fs::read_to_string(&metadata_path).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["reason"], "purchase_attempt_failed");
        // 调用方传入的字段平铺在顶层，而不是嵌在 context 里。
        assert_eq!(value["state"], "purchasing");
        assert_eq!(value["context"], serde_json::json!({}));
        assert_eq!(value["sequence"], 1);
        // Python 版用 numpy 的 (高, 宽, 通道) 顺序，这里保持一致。
        assert_eq!(value["image_shape"], serde_json::json!([6, 8, 3]));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quota_prunes_oldest_artifacts() {
        let dir = crate::testing::temp_root().join(format!("e7-quota-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // 配额 2：写第 3 张后应只剩 2 张。
        let mut recorder = FailureRecorder::with_quota(&dir, 2);
        let image = RgbImage::from_pixel(4, 4, image::Rgb([7, 7, 7]));

        for _ in 0..3 {
            recorder
                .record(&image, "test_reason", Map::new())
                .expect("记录应成功");
        }

        let pngs: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "png"))
            .collect();
        let jsons: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        assert_eq!(pngs.len(), 2, "超配后应只剩 2 张截图");
        assert_eq!(jsons.len(), 2, "json 应随截图一起被配额清理");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unlimited_quota_keeps_everything() {
        let dir =
            crate::testing::temp_root().join(format!("e7-quota0-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut recorder = FailureRecorder::with_quota(&dir, 0);
        let image = RgbImage::from_pixel(4, 4, image::Rgb([7, 7, 7]));
        for _ in 0..3 {
            recorder
                .record(&image, "r", Map::new())
                .expect("记录应成功");
        }
        let count = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "png"))
            .count();
        assert_eq!(count, 3, "配额为 0（不限）应全部保留");
        let _ = fs::remove_dir_all(&dir);
    }
}
