use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

const REPO_PREFIX: &str = "https://github.com/LiChengjun1224/E7-Loom/";
const RELEASES_PAGE: &str = "https://github.com/LiChengjun1224/E7-Loom/releases/latest";
const TAG_URL_PREFIX: &str = "https://github.com/LiChengjun1224/E7-Loom/releases/tag/";
const DOWNLOAD_URL_PREFIX: &str = "https://github.com/LiChengjun1224/E7-Loom/releases/download/";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 可选的直连镜像源根地址（构建时通过 `E7_UPDATE_MIRROR_BASE` 注入，需托管
/// `<base>/<tag>/<filename>` 与对应的 `.sha256` 文件；未配置时仅直连 GitHub）。
const MIRROR_BASE: Option<&str> = option_env!("E7_UPDATE_MIRROR_BASE");

const MAX_HEADER_BYTES: u64 = 64 * 1024;
const MAX_SHA_BYTES: u64 = 16 * 1024;
const MAX_INSTALLER_BYTES: u64 = 128 * 1024 * 1024;
const LOW_SPEED_LIMIT_BYTES: &str = "10240";
const LOW_SPEED_TIME_SECS: &str = "15";

const PHASE_CONNECTING: u8 = 0;
const PHASE_DOWNLOADING: u8 = 1;
const PHASE_VERIFYING: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    Installed,
    Portable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Connecting,
    Downloading,
    Verifying,
}

#[derive(Debug)]
pub struct DownloadProgress {
    phase: AtomicU8,
    downloaded: AtomicU64,
    total: AtomicU64,
    speed_bps: AtomicU64,
    cancel: AtomicBool,
}

impl Default for DownloadProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl DownloadProgress {
    pub fn new() -> Self {
        Self {
            phase: AtomicU8::new(PHASE_CONNECTING),
            downloaded: AtomicU64::new(0),
            total: AtomicU64::new(0),
            speed_bps: AtomicU64::new(0),
            cancel: AtomicBool::new(false),
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub fn phase(&self) -> Phase {
        match self.phase.load(Ordering::Acquire) {
            PHASE_DOWNLOADING => Phase::Downloading,
            PHASE_VERIFYING => Phase::Verifying,
            _ => Phase::Connecting,
        }
    }

    pub fn label(&self) -> String {
        match self.phase() {
            Phase::Connecting => "连接中…".to_owned(),
            Phase::Verifying => "校验中…".to_owned(),
            Phase::Downloading => {
                let done = self.downloaded.load(Ordering::Relaxed);
                let total = self.total.load(Ordering::Relaxed);
                let speed = self.speed_bps.load(Ordering::Relaxed);
                if let Some(pct) = done.saturating_mul(100).checked_div(total) {
                    let pct = pct.min(100);
                    if speed > 0 {
                        format!("{pct}% · {}", format_rate(speed))
                    } else {
                        format!("下载 {pct}%")
                    }
                } else if speed > 0 {
                    format!("{} · {}", format_bytes(done), format_rate(speed))
                } else {
                    format!("下载 {}", format_bytes(done))
                }
            }
        }
    }

    fn set_phase(&self, phase: u8) {
        self.phase.store(phase, Ordering::Release);
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{bytes} B")
    }
}

fn format_rate(bps: u64) -> String {
    if bps >= 1024 * 1024 {
        format!("{:.1} MB/s", bps as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB/s", (bps / 1024).max(1))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadError {
    Cancelled,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallerAssets {
    pub name: String,
    pub exe_url: String,
    pub sha_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag: String,
    pub html_url: String,
    pub installer: Option<InstallerAssets>,
}

impl ReleaseInfo {
    pub fn can_self_update(&self) -> bool {
        install_kind() == InstallKind::Installed && self.installer.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<String>,
}

impl Version {
    fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let body = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        let core_and_pre = body.split('+').next()?;
        let (core, pre) = match core_and_pre.split_once('-') {
            Some((c, p)) => {
                if p.is_empty() {
                    return None;
                }
                (c, Some(p.to_owned()))
            }
            None => (core_and_pre, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    fn is_newer_than(&self, current: &Self) -> bool {
        match (self.major, self.minor, self.patch).cmp(&(
            current.major,
            current.minor,
            current.patch,
        )) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => match (&self.pre, &current.pre) {
                (None, Some(_)) => true,
                (Some(_), None) | (None, None) => false,
                (Some(a), Some(b)) => compare_prerelease(a, b) == std::cmp::Ordering::Greater,
            },
        }
    }
}

fn compare_prerelease(a: &str, b: &str) -> std::cmp::Ordering {
    let mut left = a.split('.');
    let mut right = b.split('.');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x == y => continue,
            (Some(x), Some(y)) => {
                let xn = x.parse::<u64>().ok();
                let yn = y.parse::<u64>().ok();
                return match (xn, yn) {
                    (Some(a), Some(b)) => a.cmp(&b),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => x.cmp(y),
                };
            }
        }
    }
}

pub fn is_newer_tag(candidate: &str, current: &str) -> bool {
    match (Version::parse(candidate), Version::parse(current)) {
        (Some(next), Some(curr)) => next.is_newer_than(&curr),
        _ => false,
    }
}

pub fn install_kind() -> InstallKind {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(detect_install_kind_in))
        .unwrap_or(InstallKind::Portable)
}

fn is_uninstaller_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("unins") else {
        return false;
    };
    let Some(digits) = rest.strip_suffix(".exe") else {
        return false;
    };
    digits.len() == 3 && digits.bytes().all(|b| b.is_ascii_digit())
}

fn detect_install_kind_in(dir: &Path) -> InstallKind {
    let Ok(entries) = fs::read_dir(dir) else {
        return InstallKind::Portable;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if is_uninstaller_name(name_str) {
            let dat = dir.join(format!("{}.dat", &name_str[..name_str.len() - 4]));
            if entry.path().is_file() && dat.is_file() {
                return InstallKind::Installed;
            }
        }
    }
    InstallKind::Portable
}

fn curl_command() -> Result<Command, String> {
    crate::gear::capture::curl_command()
}

fn curl_command_no_revoke() -> Result<Command, String> {
    crate::gear::capture::curl_command_no_revoke()
}

fn user_agent() -> String {
    format!("E7-Loom/{CURRENT_VERSION}")
}

fn allowed_mirror_base() -> Option<&'static str> {
    MIRROR_BASE
        .map(str::trim)
        .filter(|base| !base.is_empty() && base.starts_with("https://"))
        .map(|base| base.trim_end_matches('/'))
}

fn allowed_download_url(url: &str) -> bool {
    if url.starts_with(DOWNLOAD_URL_PREFIX)
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
    {
        return true;
    }
    allowed_mirror_base().is_some_and(|base| {
        url.strip_prefix(base)
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn download_candidates(release: &ReleaseInfo, assets: &InstallerAssets) -> Vec<String> {
    let mut urls = Vec::with_capacity(2);
    if let Some(base) = allowed_mirror_base() {
        urls.push(format!("{base}/{}/{}", release.tag, assets.name));
    }
    urls.push(assets.exe_url.clone());
    urls
}

fn sha_candidates(release: &ReleaseInfo, assets: &InstallerAssets) -> Vec<String> {
    let mut urls = Vec::with_capacity(2);
    // 校验文件优先官方源，镜像源仅在官方不可达时兜底。
    urls.push(assets.sha_url.clone());
    if let Some(base) = allowed_mirror_base() {
        urls.push(format!("{base}/{}/{}.sha256", release.tag, assets.name));
    }
    urls
}

fn safe_installer_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.contains("..")
        && name.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
        && name.ends_with("-windows-x64-setup.exe")
}

fn release_from_tag(tag: &str) -> Option<ReleaseInfo> {
    let tag = tag.trim();
    Version::parse(tag)?;
    let html_url = format!("{TAG_URL_PREFIX}{tag}");
    let name = format!("E7-Loom-{tag}-windows-x64-setup.exe");
    let installer = safe_installer_filename(&name).then(|| {
        let exe_url = format!("{DOWNLOAD_URL_PREFIX}{tag}/{name}");
        let sha_url = format!("{exe_url}.sha256");
        InstallerAssets {
            name,
            exe_url,
            sha_url,
        }
    });
    Some(ReleaseInfo {
        tag: tag.to_owned(),
        html_url,
        installer,
    })
}

fn parse_latest_tag_from_headers(headers: &str) -> Option<String> {
    for line in headers.lines() {
        let line = line.trim_end_matches('\r');
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if !name.eq_ignore_ascii_case("location") {
            continue;
        }
        let value = value.trim();
        let Some(rest) = value.strip_prefix(TAG_URL_PREFIX) else {
            continue;
        };
        let tag = rest
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default()
            .trim();
        if Version::parse(tag).is_some() {
            return Some(tag.to_owned());
        }
    }
    None
}

fn parse_total_bytes_from_headers(headers: &str) -> Option<u64> {
    let mut content_length = None;
    let mut content_range_total = None;
    for line in headers.lines() {
        let line = line.trim_end_matches('\r');
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-range")
            && let Some((_, total)) = value.rsplit_once('/')
            && let Ok(n) = total.trim().parse::<u64>()
            && n > 0
        {
            content_range_total = Some(n);
        } else if name.eq_ignore_ascii_case("content-length")
            && let Ok(n) = value.parse::<u64>()
            && n > 0
        {
            content_length = Some(n);
        }
    }
    content_range_total.or(content_length)
}

fn gitee_latest_api_url(mirror_base: &str) -> Option<String> {
    let base = mirror_base.trim().trim_end_matches('/');
    let rest = base.strip_prefix("https://gitee.com/")?;
    let slug = rest.strip_suffix("/releases/download")?;
    let (owner, repo) = slug.split_once('/')?;
    if owner.is_empty() || repo.is_empty() || repo.contains('/') {
        return None;
    }
    Some(format!(
        "https://gitee.com/api/v5/repos/{owner}/{repo}/releases/latest"
    ))
}

fn parse_gitee_latest_tag(bytes: &[u8]) -> Option<String> {
    let doc: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    if doc["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let tag = doc["tag_name"].as_str()?.trim();
    Version::parse(tag)?;
    Some(tag.to_owned())
}

fn fetch_latest_tag() -> Result<String, String> {
    // 走网页端 /releases/latest 的 302 跳转，避开 GitHub REST API 的匿名 60 次/小时 IP 限流。
    let ua = user_agent();
    let mut route = crate::gear::cloud::Route::Direct;
    let mut skip_revoke = false;
    loop {
        let mut command = if skip_revoke {
            curl_command_no_revoke()?
        } else {
            curl_command()?
        };
        route.configure(&mut command);
        let mut child = match command
            .args([
                "-sS",
                "-I",
                "--proto",
                "=https",
                "--connect-timeout",
                "6",
                "--max-time",
                "15",
                "-H",
                &format!("User-Agent: {ua}"),
                "--",
                RELEASES_PAGE,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => {
                #[cfg(windows)]
                {
                    let location = crate::gear::cloud::winhttp::head_location(
                        RELEASES_PAGE,
                        15,
                        &ua,
                        "GitHub 更新源",
                    )?;
                    return location
                        .as_deref()
                        .and_then(|loc| {
                            parse_latest_tag_from_headers(&format!("location: {loc}\r\n"))
                        })
                        .ok_or_else(|| "暂未查询到已发布的版本".into());
                }
                #[cfg(not(windows))]
                return Err("系统 curl 不可用，请前往发布页手动更新".into());
            }
        };
        let mut bytes = Vec::new();
        if let Some(out) = child.stdout.take() {
            out.take(MAX_HEADER_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| "读取网络响应失败")?;
        }
        let status = child.wait().map_err(|_| "检查更新超时或网络不可用")?;
        if !status.success() {
            let code = status.code();
            #[cfg(windows)]
            if matches!(code, Some(2 | 4 | 43 | 48)) {
                let location = crate::gear::cloud::winhttp::head_location(
                    RELEASES_PAGE,
                    15,
                    &ua,
                    "GitHub 更新源",
                )?;
                return location
                    .as_deref()
                    .and_then(|loc| parse_latest_tag_from_headers(&format!("location: {loc}\r\n")))
                    .ok_or_else(|| "暂未查询到已发布的版本".into());
            }
            if !skip_revoke
                && matches!(code, Some(35 | 43 | 48))
                && crate::gear::capture::can_retry_without_revoke()
            {
                skip_revoke = true;
                continue;
            }
            if matches!(route, crate::gear::cloud::Route::Direct)
                && matches!(code, Some(6 | 7 | 28 | 35 | 56 | 60 | 77))
                && let Some(proxy) = crate::gear::cloud::proxy_for_url(RELEASES_PAGE)
            {
                route = proxy;
                skip_revoke = false;
                continue;
            }
            #[cfg(windows)]
            if matches!(code, Some(35 | 60 | 77)) {
                let location = crate::gear::cloud::winhttp::head_location(
                    RELEASES_PAGE,
                    15,
                    &ua,
                    "GitHub 更新源",
                )?;
                return location
                    .as_deref()
                    .and_then(|loc| parse_latest_tag_from_headers(&format!("location: {loc}\r\n")))
                    .ok_or_else(|| "暂未查询到已发布的版本".into());
            }
            if !skip_revoke && code == Some(28) && crate::gear::capture::can_retry_without_revoke()
            {
                skip_revoke = true;
                continue;
            }
            return Err(crate::gear::cloud::describe_curl_error(
                code,
                &route,
                bytes.is_empty(),
                "GitHub 更新源",
            ));
        }
        if bytes.len() as u64 > MAX_HEADER_BYTES {
            return Err("响应头体积超过安全上限".into());
        }
        let headers = String::from_utf8_lossy(&bytes);
        return parse_latest_tag_from_headers(&headers)
            .ok_or_else(|| "暂未查询到已发布的版本".into());
    }
}

fn fetch_latest_tag_with_mirror() -> Result<String, String> {
    match fetch_latest_tag() {
        Ok(tag) => Ok(tag),
        Err(github_err) => {
            let Some(api_url) = allowed_mirror_base().and_then(gitee_latest_api_url) else {
                return Err(github_err);
            };
            let bytes = fetch_bytes(&api_url, 128 * 1024, 15).map_err(|_| github_err.clone())?;
            parse_gitee_latest_tag(&bytes).ok_or(github_err)
        }
    }
}

fn fetch_bytes(url: &str, max_bytes: u64, timeout_secs: u64) -> Result<Vec<u8>, String> {
    let timeout = timeout_secs.to_string();
    let max_size = max_bytes.to_string();
    let ua = user_agent();
    let mut route = crate::gear::cloud::Route::Direct;
    let mut skip_revoke = false;
    loop {
        let mut command = if skip_revoke {
            curl_command_no_revoke()?
        } else {
            curl_command()?
        };
        route.configure(&mut command);
        let mut child = match command
            .args([
                "-fsSL",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--connect-timeout",
                "6",
                "--retry",
                "2",
                "--retry-delay",
                "1",
                "--max-time",
                &timeout,
                "--max-filesize",
                &max_size,
                "-H",
                &format!("User-Agent: {ua}"),
                "--",
                url,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => {
                #[cfg(windows)]
                {
                    return crate::gear::cloud::winhttp::fetch_get(
                        url,
                        max_bytes,
                        timeout_secs,
                        &ua,
                        true,
                        "更新服务器",
                    );
                }
                #[cfg(not(windows))]
                return Err("系统 curl 不可用，请前往发布页手动下载".into());
            }
        };
        let mut bytes = Vec::new();
        if let Some(out) = child.stdout.take() {
            out.take(max_bytes + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| "读取网络响应失败")?;
        }
        let status = child.wait().map_err(|_| "请求超时或网络不可用")?;
        if !status.success() {
            let code = status.code();
            #[cfg(windows)]
            if matches!(code, Some(2 | 4 | 43 | 48)) {
                return crate::gear::cloud::winhttp::fetch_get(
                    url,
                    max_bytes,
                    timeout_secs,
                    &ua,
                    true,
                    "更新服务器",
                );
            }
            if !skip_revoke
                && matches!(code, Some(35 | 43 | 48))
                && crate::gear::capture::can_retry_without_revoke()
            {
                skip_revoke = true;
                continue;
            }
            if matches!(route, crate::gear::cloud::Route::Direct)
                && matches!(code, Some(6 | 7 | 28 | 35 | 56 | 60 | 77))
                && let Some(proxy) = crate::gear::cloud::proxy_for_url(url)
            {
                route = proxy;
                skip_revoke = false;
                continue;
            }
            #[cfg(windows)]
            if matches!(code, Some(35 | 60 | 77)) {
                return crate::gear::cloud::winhttp::fetch_get(
                    url,
                    max_bytes,
                    timeout_secs,
                    &ua,
                    true,
                    "更新服务器",
                );
            }
            if !skip_revoke && code == Some(28) && crate::gear::capture::can_retry_without_revoke()
            {
                skip_revoke = true;
                continue;
            }
            return Err(crate::gear::cloud::describe_curl_error(
                code,
                &route,
                bytes.is_empty(),
                "更新服务器",
            ));
        }
        if bytes.len() as u64 > max_bytes {
            return Err("响应体积超过安全上限".into());
        }
        return Ok(bytes);
    }
}

enum AttemptOutcome {
    Done,
    RangeError,
    Cancelled,
    Failed(String),
}

#[cfg(windows)]
fn download_via_winhttp(
    url: &str,
    part: &Path,
    progress: &Arc<DownloadProgress>,
) -> AttemptOutcome {
    let ua = user_agent();
    let mut last_bytes = 0u64;
    let mut last_tick = Instant::now();
    let mut smoothed_bps: f64 = 0.0;
    progress.set_phase(PHASE_CONNECTING);
    match crate::gear::cloud::winhttp::download_to_file(
        url,
        part,
        MAX_INSTALLER_BYTES,
        600,
        &ua,
        "更新安装包",
        |downloaded, total| {
            if progress.is_cancelled() {
                return false;
            }
            if total > 0 {
                progress.total.store(total, Ordering::Relaxed);
            }
            if downloaded > 0 {
                progress.set_phase(PHASE_DOWNLOADING);
            }
            let elapsed = last_tick.elapsed().as_secs_f64();
            if elapsed >= 0.45 {
                let instant = downloaded.saturating_sub(last_bytes) as f64 / elapsed;
                smoothed_bps = if smoothed_bps <= 0.0 {
                    instant
                } else {
                    smoothed_bps * 0.65 + instant * 0.35
                };
                progress
                    .speed_bps
                    .store(smoothed_bps.round() as u64, Ordering::Relaxed);
                last_bytes = downloaded;
                last_tick = Instant::now();
            }
            progress.downloaded.store(downloaded, Ordering::Relaxed);
            true
        },
    ) {
        _ if progress.is_cancelled() => AttemptOutcome::Cancelled,
        Ok(crate::gear::cloud::winhttp::StreamOutcome::RangeError) => AttemptOutcome::RangeError,
        Ok(crate::gear::cloud::winhttp::StreamOutcome::Done) => AttemptOutcome::Done,
        Ok(crate::gear::cloud::winhttp::StreamOutcome::Cancelled) => AttemptOutcome::Cancelled,
        Err(err) => AttemptOutcome::Failed(err),
    }
}

fn download_attempt(
    url: &str,
    part: &Path,
    headers_path: &Path,
    resume: bool,
    progress: &Arc<DownloadProgress>,
) -> AttemptOutcome {
    let mut route = crate::gear::cloud::Route::Direct;
    let mut skip_revoke = false;
    loop {
        match download_attempt_once(
            url,
            part,
            headers_path,
            resume,
            progress,
            &route,
            skip_revoke,
        ) {
            Ok(outcome) => return outcome,
            Err(code) => {
                #[cfg(windows)]
                if matches!(code, Some(2 | 4 | 43 | 48)) {
                    return download_via_winhttp(url, part, progress);
                }
                if !skip_revoke
                    && matches!(code, Some(35 | 43 | 48))
                    && crate::gear::capture::can_retry_without_revoke()
                {
                    skip_revoke = true;
                    continue;
                }
                if matches!(route, crate::gear::cloud::Route::Direct)
                    && matches!(code, Some(6 | 7 | 28 | 35 | 56 | 60 | 77))
                    && let Some(proxy) = crate::gear::cloud::proxy_for_url(url)
                {
                    route = proxy;
                    skip_revoke = false;
                    continue;
                }
                #[cfg(windows)]
                if matches!(code, Some(35 | 60 | 77)) {
                    return download_via_winhttp(url, part, progress);
                }
                if !skip_revoke
                    && code == Some(28)
                    && crate::gear::capture::can_retry_without_revoke()
                {
                    skip_revoke = true;
                    continue;
                }
                return AttemptOutcome::Failed(crate::gear::cloud::describe_curl_error(
                    code,
                    &route,
                    false,
                    "更新安装包",
                ));
            }
        }
    }
}

fn download_attempt_once(
    url: &str,
    part: &Path,
    headers_path: &Path,
    resume: bool,
    progress: &Arc<DownloadProgress>,
    route: &crate::gear::cloud::Route,
    skip_revoke: bool,
) -> Result<AttemptOutcome, Option<i32>> {
    if progress.is_cancelled() {
        return Ok(AttemptOutcome::Cancelled);
    }
    let initial_size = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    let _ = fs::remove_file(headers_path);
    let mut command = match if skip_revoke {
        curl_command_no_revoke()
    } else {
        curl_command()
    } {
        Ok(cmd) => cmd,
        Err(err) => return Ok(AttemptOutcome::Failed(err)),
    };
    route.configure(&mut command);
    let ua = user_agent();
    let Some(dest_str) = part.to_str() else {
        return Ok(AttemptOutcome::Failed("临时文件路径无效".into()));
    };
    let Some(hdr_str) = headers_path.to_str() else {
        return Ok(AttemptOutcome::Failed("临时头文件路径无效".into()));
    };
    let max_size = MAX_INSTALLER_BYTES.to_string();
    command.args([
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "6",
        "--retry",
        "2",
        "--retry-delay",
        "2",
        "--retry-connrefused",
        "--speed-limit",
        LOW_SPEED_LIMIT_BYTES,
        "--speed-time",
        LOW_SPEED_TIME_SECS,
        "--max-time",
        "600",
        "--max-filesize",
        &max_size,
        "-D",
        hdr_str,
        "-H",
        &format!("User-Agent: {ua}"),
    ]);
    if resume {
        command.args(["-C", "-"]);
    }
    let Ok(mut child) = command
        .args(["-o", dest_str, "--", url])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        #[cfg(windows)]
        return Ok(download_via_winhttp(url, part, progress));
        #[cfg(not(windows))]
        return Ok(AttemptOutcome::Failed("系统 curl 不可用".into()));
    };

    let mut last_bytes = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    let mut last_tick = Instant::now();
    let mut smoothed_bps: f64 = 0.0;
    let mut total_known = progress.total.load(Ordering::Relaxed);
    progress.downloaded.store(last_bytes, Ordering::Relaxed);
    if last_bytes > 0 {
        progress.set_phase(PHASE_DOWNLOADING);
    } else {
        progress.set_phase(PHASE_CONNECTING);
    }

    let status = loop {
        if progress.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(AttemptOutcome::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                std::thread::sleep(Duration::from_millis(180));
                if total_known == 0
                    && let Ok(bytes) = fs::read(headers_path)
                    && let Some(total) =
                        parse_total_bytes_from_headers(&String::from_utf8_lossy(&bytes))
                {
                    total_known = total;
                    progress.total.store(total, Ordering::Relaxed);
                }
                let current = fs::metadata(part).map(|m| m.len()).unwrap_or(last_bytes);
                let elapsed = last_tick.elapsed().as_secs_f64();
                if current > last_bytes {
                    progress.set_phase(PHASE_DOWNLOADING);
                }
                if elapsed >= 0.45 {
                    let delta = current.saturating_sub(last_bytes);
                    let instant_bps = delta as f64 / elapsed;
                    smoothed_bps = if smoothed_bps <= 0.0 {
                        instant_bps
                    } else {
                        smoothed_bps * 0.65 + instant_bps * 0.35
                    };
                    progress.downloaded.store(current, Ordering::Relaxed);
                    progress
                        .speed_bps
                        .store(smoothed_bps.round() as u64, Ordering::Relaxed);
                    last_bytes = current;
                    last_tick = Instant::now();
                } else {
                    progress.downloaded.store(current, Ordering::Relaxed);
                }
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(AttemptOutcome::Failed("下载进程异常中断".into()));
            }
        }
    };

    if total_known == 0
        && let Ok(bytes) = fs::read(headers_path)
        && let Some(total) = parse_total_bytes_from_headers(&String::from_utf8_lossy(&bytes))
    {
        progress.total.store(total, Ordering::Relaxed);
    }
    let final_size = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    progress.downloaded.store(final_size, Ordering::Relaxed);

    if status.success() {
        Ok(AttemptOutcome::Done)
    } else if status.code() == Some(33) {
        Ok(AttemptOutcome::RangeError)
    } else if final_size == initial_size {
        // 无下载进度时统一交由 download_attempt 决定是否切换线路或传输方式。
        Err(status.code())
    } else if status.code() == Some(28) {
        Ok(AttemptOutcome::Failed(
            "连接超时或下载速度过低（已中断）".into(),
        ))
    } else {
        Ok(AttemptOutcome::Failed("直连下载失败或连接中断".into()))
    }
}

fn parse_sha256(bytes: &[u8], expected_filename: &str) -> Result<String, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "校验文件编码异常")?
        .trim_start_matches('\u{feff}')
        .trim();
    let mut parts = text.split_whitespace();
    let hash = parts.next().ok_or("校验文件为空")?.to_ascii_lowercase();
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("校验和格式异常".into());
    }
    if let Some(filename) = parts.next()
        && filename.trim_start_matches('*') != expected_filename
    {
        return Err("校验文件与安装包不匹配".into());
    }
    Ok(hash)
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|err| format!("读取安装包失败：{err}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|err| format!("读取安装包失败：{err}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn cleanup_stale_parts(dir: &Path, keep_name: &str) {
    let keep_part = format!("{keep_name}.part");
    let keep_hdr = format!("{keep_name}.headers");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if (name_str.ends_with(".part") || name_str.ends_with(".headers"))
            && name_str != keep_part
            && name_str != keep_hdr
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

pub fn check_latest() -> Result<Option<ReleaseInfo>, String> {
    let tag = fetch_latest_tag_with_mirror()?;
    if !is_newer_tag(&tag, CURRENT_VERSION) {
        return Ok(None);
    }
    let mut release = release_from_tag(&tag).ok_or("GitHub 版本号格式异常")?;
    // 安装版提前确认校验文件已发布，避免刚打 tag 时 CI 尚未上传完安装包。
    if install_kind() == InstallKind::Installed
        && let Some(assets) = &release.installer
    {
        let valid_sha = sha_candidates(&release, assets)
            .into_iter()
            .filter(|url| allowed_download_url(url))
            .any(|url| {
                fetch_bytes(&url, MAX_SHA_BYTES, 12)
                    .ok()
                    .and_then(|bytes| parse_sha256(&bytes, &assets.name).ok())
                    .is_some()
            });
        if !valid_sha {
            release.installer = None;
        }
    }
    Ok(Some(release))
}

pub fn download_and_verify(
    release: &ReleaseInfo,
    progress: Arc<DownloadProgress>,
) -> Result<PathBuf, DownloadError> {
    if install_kind() != InstallKind::Installed {
        return Err(DownloadError::Failed(
            "当前为便携版，请前往 GitHub 下载最新版本".into(),
        ));
    }
    let assets = release.installer.as_ref().ok_or_else(|| {
        DownloadError::Failed("该版本缺少安装包或校验文件，请前往 GitHub 下载".into())
    })?;
    if !safe_installer_filename(&assets.name)
        || !allowed_download_url(&assets.exe_url)
        || !allowed_download_url(&assets.sha_url)
    {
        return Err(DownloadError::Failed("安装包下载地址校验失败".into()));
    }

    let expected_hash = sha_candidates(release, assets)
        .into_iter()
        .filter(|url| allowed_download_url(url))
        .find_map(|url| {
            fetch_bytes(&url, MAX_SHA_BYTES, 15)
                .ok()
                .and_then(|bytes| parse_sha256(&bytes, &assets.name).ok())
        })
        .ok_or_else(|| DownloadError::Failed("获取校验文件失败，请稍后重试".into()))?;

    if progress.is_cancelled() {
        return Err(DownloadError::Cancelled);
    }

    let dir = std::env::temp_dir().join("E7-Loom-update");
    fs::create_dir_all(&dir)
        .map_err(|err| DownloadError::Failed(format!("创建临时目录失败：{err}")))?;
    cleanup_stale_parts(&dir, &assets.name);

    let part = dir.join(format!("{}.part", assets.name));
    let headers_path = dir.join(format!("{}.headers", assets.name));
    let final_path = dir.join(&assets.name);

    // 若上次已完整下载且校验通过，直接复用，避免重复下载。
    if part.is_file() && sha256_file(&part).is_ok_and(|hash| hash == expected_hash) {
        if progress.is_cancelled() {
            return Err(DownloadError::Cancelled);
        }
        let _ = fs::remove_file(&headers_path);
        if final_path.exists() {
            let _ = fs::remove_file(&final_path);
        }
        fs::rename(&part, &final_path)
            .map_err(|err| DownloadError::Failed(format!("准备安装包失败：{err}")))?;
        return Ok(final_path);
    }

    let mut last_error = String::from("直连下载失败");
    let mut succeeded = false;
    for url in download_candidates(release, assets) {
        if !allowed_download_url(&url) {
            continue;
        }
        let resume = fs::metadata(&part).is_ok_and(|m| m.len() > 0);
        match download_attempt(&url, &part, &headers_path, resume, &progress) {
            AttemptOutcome::Done => {
                succeeded = true;
                break;
            }
            AttemptOutcome::Cancelled => {
                let _ = fs::remove_file(&headers_path);
                return Err(DownloadError::Cancelled);
            }
            AttemptOutcome::RangeError => {
                // 续传偏移异常：若已有文件正好完整则直接通过，否则清空后从头重下。
                if sha256_file(&part).is_ok_and(|hash| hash == expected_hash) {
                    succeeded = true;
                    break;
                }
                let _ = fs::remove_file(&part);
                progress.downloaded.store(0, Ordering::Relaxed);
                progress.total.store(0, Ordering::Relaxed);
                match download_attempt(&url, &part, &headers_path, false, &progress) {
                    AttemptOutcome::Done => {
                        succeeded = true;
                        break;
                    }
                    AttemptOutcome::Cancelled => {
                        let _ = fs::remove_file(&headers_path);
                        return Err(DownloadError::Cancelled);
                    }
                    AttemptOutcome::RangeError => {
                        last_error = "服务器不支持续传且下载未完成".into();
                    }
                    AttemptOutcome::Failed(err) => {
                        last_error = err;
                    }
                }
            }
            AttemptOutcome::Failed(err) => {
                last_error = err;
            }
        }
    }
    let _ = fs::remove_file(&headers_path);
    if progress.is_cancelled() {
        return Err(DownloadError::Cancelled);
    }
    if !succeeded {
        return Err(DownloadError::Failed(format!(
            "{last_error}（已保留进度，再点一次可续传）"
        )));
    }

    progress.set_phase(PHASE_VERIFYING);
    let size = fs::metadata(&part)
        .map_err(|_| DownloadError::Failed("无法读取已下载的安装包".into()))?
        .len();
    if size == 0 {
        let _ = fs::remove_file(&part);
        return Err(DownloadError::Failed("安装包为空，已放弃更新".into()));
    }

    let actual_hash = sha256_file(&part).map_err(|err| {
        let _ = fs::remove_file(&part);
        DownloadError::Failed(err)
    })?;
    if progress.is_cancelled() {
        return Err(DownloadError::Cancelled);
    }
    if actual_hash != expected_hash {
        let _ = fs::remove_file(&part);
        return Err(DownloadError::Failed(
            "安装包 SHA-256 校验失败，已清理损坏缓存，请重新下载".into(),
        ));
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part, &final_path).map_err(|err| {
        let _ = fs::remove_file(&part);
        DownloadError::Failed(format!("准备安装包失败：{err}"))
    })?;
    Ok(final_path)
}

#[cfg(windows)]
pub fn open_releases_page(url: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let target = if url.starts_with(REPO_PREFIX) {
        url
    } else {
        RELEASES_PAGE
    };
    let wide: Vec<u16> = target.encode_utf16().chain([0]).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            windows_sys::w!("open"),
            wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result > 32 {
        Ok(())
    } else {
        Err(format!("无法打开浏览器（Windows 错误 {result}）"))
    }
}

#[cfg(not(windows))]
pub fn open_releases_page(url: &str) -> Result<(), String> {
    let target = if url.starts_with(REPO_PREFIX) {
        url
    } else {
        RELEASES_PAGE
    };
    Command::new("xdg-open")
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("无法打开浏览器：{err}"))
}

#[cfg(windows)]
pub fn launch_installer(installer: &Path) -> Result<(), String> {
    if !installer.is_file() {
        return Err("安装包不存在，请重试下载".into());
    }
    let exe = std::env::current_exe().map_err(|err| format!("读取程序路径失败：{err}"))?;
    let app_dir = exe.parent().ok_or("无法确定安装目录")?;
    if detect_install_kind_in(app_dir) != InstallKind::Installed {
        return Err("当前为便携版，不支持应用内安装".into());
    }
    let mut dir_str = app_dir.to_string_lossy().into_owned();
    if dir_str.len() > 3 && dir_str.ends_with('\\') {
        dir_str.pop();
    }
    let root = std::env::var_os("SystemRoot").ok_or("系统目录不可用")?;
    let ps = PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    const SCRIPT: &str = "Wait-Process -Id ([int]$env:E7_UPD_PID) -ErrorAction SilentlyContinue; \
$a = @('/SILENT','/CLOSEAPPLICATIONS','/SUPPRESSMSGBOXES','/NORESTART',('/DIR=\"' + $env:E7_UPD_DIR + '\"')); \
$p = Start-Process -FilePath $env:E7_UPD_SETUP -ArgumentList $a -Wait -PassThru; \
if ($p.ExitCode -eq 0) { \
$launch = if (Test-Path -LiteralPath $env:E7_UPD_EXE) { $env:E7_UPD_EXE } else { Join-Path $env:E7_UPD_DIR 'E7-Loom.exe' }; \
if (Test-Path -LiteralPath $launch) { \
Remove-Item -LiteralPath $env:E7_UPD_SETUP -Force -ErrorAction SilentlyContinue; \
Start-Process -FilePath $launch } }";

    let mut command = Command::new(ps);
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            SCRIPT,
        ])
        .env("E7_UPD_PID", std::process::id().to_string())
        .env("E7_UPD_SETUP", installer)
        .env("E7_UPD_DIR", dir_str)
        .env("E7_UPD_EXE", exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("启动安装程序失败：{err}"))?;
    Ok(())
}

#[cfg(not(windows))]
pub fn launch_installer(_installer: &Path) -> Result<(), String> {
    Err("应用内安装仅支持 Windows 安装版".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn version_comparison_handles_numeric_and_prerelease() {
        assert!(is_newer_tag("v0.1.4", "0.1.3"));
        assert!(is_newer_tag("v0.1.10", "0.1.9"));
        assert!(is_newer_tag("v1.0.0", "0.9.9"));
        assert!(!is_newer_tag("v0.1.3", "0.1.3"));
        assert!(!is_newer_tag("v0.1.2", "0.1.3"));
        assert!(is_newer_tag("v0.1.4", "0.1.4-beta.1"));
        assert!(!is_newer_tag("v0.1.4-beta.1", "0.1.4"));
        assert!(is_newer_tag("v0.1.4-beta.10", "0.1.4-beta.2"));
        assert!(!is_newer_tag("not-a-version", "0.1.3"));
    }

    #[test]
    fn parse_latest_tag_reads_proxy_and_redirect_headers() {
        let headers = "\
HTTP/1.1 200 Connection established\r\n\
\r\n\
HTTP/1.1 302 Found\r\n\
location: https://github.com/LiChengjun1224/E7-Loom/releases/tag/v0.1.4\r\n\
Cache-Control: no-cache\r\n";
        assert_eq!(
            parse_latest_tag_from_headers(headers).as_deref(),
            Some("v0.1.4")
        );

        let evil = "Location: https://evil.example/releases/tag/v9.9.9\r\n";
        assert_eq!(parse_latest_tag_from_headers(evil), None);

        let bad_tag = "Location: https://github.com/LiChengjun1224/E7-Loom/releases/tag/latest\r\n";
        assert_eq!(parse_latest_tag_from_headers(bad_tag), None);
    }

    #[test]
    fn parse_total_bytes_handles_redirect_and_range_headers() {
        let normal = "\
HTTP/1.1 302 Found\r\n\
Content-Length: 0\r\n\
\r\n\
HTTP/1.1 200 OK\r\n\
Content-Length: 26180550\r\n";
        assert_eq!(parse_total_bytes_from_headers(normal), Some(26_180_550));

        let resumed = "\
HTTP/1.1 206 Partial Content\r\n\
Content-Range: bytes 1000000-26180549/26180550\r\n\
Content-Length: 25180550\r\n";
        assert_eq!(parse_total_bytes_from_headers(resumed), Some(26_180_550));
    }

    #[test]
    fn progress_label_formats_connecting_downloading_and_verifying() {
        let progress = DownloadProgress::new();
        assert_eq!(progress.label(), "连接中…");

        progress.set_phase(PHASE_DOWNLOADING);
        progress
            .downloaded
            .store(10 * 1024 * 1024, Ordering::Relaxed);
        progress.total.store(20 * 1024 * 1024, Ordering::Relaxed);
        progress.speed_bps.store(1_572_864, Ordering::Relaxed);
        assert_eq!(progress.label(), "50% · 1.5 MB/s");

        progress.set_phase(PHASE_VERIFYING);
        assert_eq!(progress.label(), "校验中…");
    }

    #[test]
    fn release_from_tag_builds_expected_asset_urls() {
        let info = release_from_tag("v0.1.4").unwrap();
        assert_eq!(info.tag, "v0.1.4");
        assert_eq!(
            info.html_url,
            "https://github.com/LiChengjun1224/E7-Loom/releases/tag/v0.1.4"
        );
        let assets = info.installer.unwrap();
        assert_eq!(assets.name, "E7-Loom-v0.1.4-windows-x64-setup.exe");
        assert_eq!(
            assets.exe_url,
            "https://github.com/LiChengjun1224/E7-Loom/releases/download/v0.1.4/E7-Loom-v0.1.4-windows-x64-setup.exe"
        );
        assert!(assets.sha_url.ends_with(".exe.sha256"));
        assert!(allowed_download_url(&assets.exe_url));
        assert!(allowed_download_url(&assets.sha_url));
    }

    #[test]
    fn parse_sha256_validates_hash_and_filename() {
        let hash = "a".repeat(64);
        let ok = format!("\u{feff}{hash}  E7-Loom-v0.1.4-windows-x64-setup.exe\n");
        assert_eq!(
            parse_sha256(ok.as_bytes(), "E7-Loom-v0.1.4-windows-x64-setup.exe").unwrap(),
            hash
        );
        let wrong_name = format!("{hash}  other.exe");
        assert!(
            parse_sha256(
                wrong_name.as_bytes(),
                "E7-Loom-v0.1.4-windows-x64-setup.exe"
            )
            .is_err()
        );
        assert!(parse_sha256(b"not-a-hash", "E7-Loom-v0.1.4-windows-x64-setup.exe").is_err());
    }

    #[test]
    fn detect_install_kind_distinguishes_inno_setup_dir() {
        let base = std::env::temp_dir().join(format!("e7-update-test-{}", std::process::id()));
        let portable = base.join("portable");
        let installed = base.join("installed");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&portable).unwrap();
        fs::create_dir_all(&installed).unwrap();

        fs::write(portable.join("E7-Loom.exe"), b"").unwrap();
        assert_eq!(detect_install_kind_in(&portable), InstallKind::Portable);

        fs::write(installed.join("E7-Loom.exe"), b"").unwrap();
        fs::write(installed.join("unins000.exe"), b"").unwrap();
        assert_eq!(detect_install_kind_in(&installed), InstallKind::Portable);
        fs::write(installed.join("unins000.dat"), b"").unwrap();
        assert_eq!(detect_install_kind_in(&installed), InstallKind::Installed);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn safe_filename_rejects_traversal() {
        assert!(safe_installer_filename(
            "E7-Loom-v0.1.4-windows-x64-setup.exe"
        ));
        assert!(!safe_installer_filename(
            "../E7-Loom-v0.1.4-windows-x64-setup.exe"
        ));
        assert!(!safe_installer_filename("E7-Loom-v0.1.4-windows-x64.zip"));
    }

    #[test]
    fn gitee_mirror_derives_latest_api_and_parses_tag() {
        assert_eq!(
            gitee_latest_api_url("https://gitee.com/demo/E7-Loom/releases/download").as_deref(),
            Some("https://gitee.com/api/v5/repos/demo/E7-Loom/releases/latest")
        );
        assert_eq!(gitee_latest_api_url("https://example.com/mirror"), None);
        assert_eq!(
            parse_gitee_latest_tag(br#"{"tag_name":"v0.1.5","prerelease":false}"#).as_deref(),
            Some("v0.1.5")
        );
        assert_eq!(
            parse_gitee_latest_tag(br#"{"tag_name":"v0.1.5-beta.1","prerelease":true}"#),
            None
        );
    }

    #[test]
    fn sha256_file_matches_known_digest() {
        let path = std::env::temp_dir().join(format!("e7-sha-test-{}.bin", std::process::id()));
        let mut file = File::create(&path).unwrap();
        file.write_all(b"abc").unwrap();
        drop(file);
        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = fs::remove_file(&path);
    }
}
