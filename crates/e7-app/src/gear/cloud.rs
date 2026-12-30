//! 百里帐号云同步：邮箱验证码登录 → 拉取云端帐号快照 → 复用抓包转换链路。
//!
//! 接口与百里助手 1.8+ 相同：登录/续期在 `/api/client/auth/*`，快照在
//! `/api/client/sync/account` 与 `/api/client/sync/snapshot`。云端快照里的
//! `accountData` 与抓包得到的 `account_data` 同构，直接交给
//! [`capture::convert_account_data`] 转成 Fribbels 导出并写入 `cloud.json`，
//! 云端和采集快照独立保存。只读云端数据，不上传。

mod network;
pub(super) use network::TRAILER;

// curl -f 对 3xx 仍返回成功，上传不能把重定向正文当成解析结果。
pub(super) fn upload_response(stdout: &str) -> Result<&str, String> {
    let reply = network::Transfer::parse(stdout, Some(0));
    match reply.status {
        200..=299 => Ok(reply.body),
        0 => Err("抓包上传响应缺少 HTTP 状态码".into()),
        status => Err(format!("抓包上传失败（HTTP {status}）")),
    }
}

pub(super) fn upload_can_retry(stdout: &str, code: Option<i32>) -> bool {
    let reply = network::Transfer::parse(stdout, code);
    reply.can_switch() || reply.can_fallback_transport()
}
#[cfg(windows)]
pub(crate) mod winhttp;
pub(crate) use network::{Route, describe_curl_error, proxy_for_url, recent_requests};

use super::*;
use capture::Report;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

const API_BASE: &str = "https://e7bot.top/api/client";

#[derive(Serialize, Deserialize)]
struct Session {
    signed_in_at: Option<SystemTime>,
    email: String,
    user_id: String,
    access_token: String,
    refresh_token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginPayload {
    user: LoginUser,
    access_token: String,
    refresh_token: String,
}

#[derive(Deserialize)]
struct LoginUser {
    id: String,
}

#[derive(Debug)]
struct Failure {
    code: String,
    message: String,
}

impl Failure {
    fn local(message: impl Into<String>) -> Self {
        Self {
            code: String::new(),
            message: message.into(),
        }
    }

    fn render(&self) -> String {
        let mapped = match self.code.as_str() {
            "INVALID_CODE" => "验证码无效或已过期，请核对后重试或重新获取",
            "CODE_EXPIRED" => "验证码已过期，请重新获取验证码",
            "INVALID_EMAIL" => "邮箱格式不正确，请检查是否有多余空格或拼写错误",
            "RATE_LIMITED" | "TOO_MANY_REQUESTS" => "操作过于频繁，请等待 1 分钟后再试",
            "EMAIL_SEND_FAILED" => "百里邮件服务发送失败，请检查邮箱地址是否正确或稍后重试",
            "INVALID_CREDENTIALS" => "百里帐号凭证无效，请重新登录",
            "ACCESS_EXPIRED" => "百里帐号登录已过期，请重新登录",
            "SESSION_EXPIRED" | "SESSION_REVOKED" => "百里帐号登录已失效，请重新登录",
            "USER_DISABLED" => "百里帐号已被停用，请联系百里支持",
            "SYNC_GENERATION_CHANGED" => "云端快照已更新，请重试",
            _ => "",
        };
        if !mapped.is_empty() {
            return mapped.to_owned();
        }
        if !self.message.is_empty() {
            return self.message.clone();
        }
        if self.code.is_empty() {
            "云端请求失败".into()
        } else {
            format!("云端请求失败（{}）", self.code)
        }
    }
}

fn session_path() -> PathBuf {
    crate::app::default_profile_path().with_file_name("cloud-session.json")
}

fn device_path() -> PathBuf {
    crate::app::default_profile_path().with_file_name("cloud-device.json")
}

pub fn account() -> Option<(String, Option<sync::Stamp>)> {
    let login = session()?;
    // cloud.json 由各帐号共用；新登录还没同步成功时不展示上一帐号的快照。
    let stamp = sync::Stamp::read(&output_path())
        .filter(|stamp| login.signed_in_at.is_none_or(|at| stamp.modified >= at));
    Some((login.email, stamp))
}

fn session() -> Option<Session> {
    serde_json::from_slice(&sync::read_limited(&session_path(), 64 * 1024)?).ok()
}

// 仅串行化同一账号文件的变更，避免晚到的旧响应覆盖新登录或注销后的状态。
fn session_guard() -> Result<fs::File, String> {
    e7_core::storage::lock_writer(&session_path().with_added_extension("lock"))
        .map_err(|e| format!("登录状态无法锁定：{e}"))
}

fn clear_session_at(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("无法清除本地登录信息：{error}")),
    }
}

/// 发送邮箱验证码（与百里助手同一登录入口，首次登录即注册）。
pub fn send_code(email: &str) -> Result<(), String> {
    let email = email.trim();
    if email.is_empty() {
        return Err("请填写百里帐号邮箱".into());
    }
    api_at(
        API_BASE,
        "/auth/send-code",
        Request::Post(json!({ "email": email })),
    )
    .and_then(confirm_code_sent)
    .map_err(|failure| failure.render())
}

// 兼容无正文的 204。即使 HTTP 成功，也不能把明确的业务失败当作发送成功。
fn confirm_code_sent(reply: Value) -> Result<(), Failure> {
    if reply == false
        || ["ok", "success", "sent"]
            .iter()
            .any(|key| reply.get(*key).and_then(Value::as_bool) == Some(false))
        || reply
            .get("error")
            .is_some_and(|error| error.is_object() || error.as_str().is_some_and(|v| !v.is_empty()))
    {
        return Err(Failure::local(
            "百里未确认验证码发送成功，请检查邮箱地址或稍后重试",
        ));
    }
    Ok(())
}

/// 验证码登录，成功后把会话写入配置目录。
pub fn login(email: &str, code: &str) -> Result<String, String> {
    let email = email.trim();
    let code = code.trim();
    if email.is_empty() {
        return Err("请填写百里帐号邮箱".into());
    }
    if code.is_empty() {
        return Err("请填写邮箱验证码".into());
    }
    let _guard = session_guard()?;
    let response = api_at(
        API_BASE,
        "/auth/login-email",
        Request::Post(json!({
            "email": email,
            "code": code,
            "deviceId": device_id()?,
            "deviceName": device_name(),
        })),
    )
    .map_err(|failure| failure.render())?;
    let session = session_from_payload(&response, email)?;
    save_json(&session_path(), &session)?;
    Ok(session.email)
}

/// 退出登录：尽量通知云端吊销，本地会话无论成败都清除。
pub fn logout() -> Result<(), String> {
    let guard = session_guard()?;
    let current = session();
    clear_session_at(&session_path())?;
    let removed = fs::remove_file(output_path());
    drop(guard);
    if let Some(session) = current {
        let _ = api_at(
            API_BASE,
            "/auth/logout",
            Request::Post(json!({ "refreshToken": session.refresh_token })),
        );
    }
    if let Err(err) = removed
        && err.kind() != std::io::ErrorKind::NotFound
    {
        return Err(format!("已退出登录，但本地云端快照清除失败：{err}"));
    }
    Ok(())
}

pub fn output_path() -> PathBuf {
    capture::capture_dir().join("cloud.json")
}

/// 在会话锁内完成下载、校验和入库，避免登录切换时写入其他帐号的快照。
pub fn sync_inventory(
    previous: Option<&vault::Snapshot>,
    catalog: &Catalog,
) -> Result<(Report, vault::CloudSyncResult), String> {
    let _guard = session_guard()?;
    let mut session = session().ok_or("请先登录百里帐号")?;
    let (mut doc, mut report) = capture::prepare_export(&download(&mut session)?)?;
    doc["cloudAccount"] = json!(format!("{:x}", Sha256::digest(session.user_id.as_bytes())));
    report.path = output_path();
    let synced = vault::commit_cloud(&doc, &report.path, previous, catalog)?;
    Ok((report, synced))
}

fn download(session: &mut Session) -> Result<Value, String> {
    fetch_snapshot(session)
        .or_else(|failure| {
            if failure.code == "SYNC_GENERATION_CHANGED" {
                return fetch_snapshot(session);
            }
            Err(failure)
        })
        .map_err(|failure| failure.render())
}

fn fetch_snapshot(session: &mut Session) -> Result<Value, Failure> {
    let account = authorized(session, "/sync/account")?;
    let generation = generation_from_account(&account)?;
    let path = format!(
        "/sync/snapshot?syncGeneration={}",
        encode_component(generation)
    );
    snapshot_from_response(authorized(session, &path)?, generation)
}

fn generation_from_account(response: &Value) -> Result<&str, Failure> {
    let account = match response.get("account") {
        Some(Value::Object(account)) => account,
        Some(Value::Null) => {
            return Err(Failure::local(
                "百里帐号云端还没有同步数据，请先在百里助手中开启帐号云同步并同步一次",
            ));
        }
        _ => return Err(Failure::local("百里云端帐号响应格式异常")),
    };
    let generation = account
        .get("syncGeneration")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if generation.is_empty() {
        return Err(Failure::local(
            "百里云端快照未就绪，请稍后在百里助手中重新同步",
        ));
    }
    Ok(generation)
}

fn snapshot_from_response(mut response: Value, generation: &str) -> Result<Value, Failure> {
    let version = response["syncGeneration"]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Failure::local("云端快照缺少同步版本"))?;
    if version != generation {
        return Err(Failure {
            code: "SYNC_GENERATION_CHANGED".into(),
            message: String::new(),
        });
    }
    let snapshot = response
        .get_mut("snapshot")
        .ok_or_else(|| Failure::local("云端快照格式异常"))?;
    if snapshot.get("complete").and_then(Value::as_bool) != Some(true) {
        return Err(Failure::local(
            "云端快照不完整，请在百里助手中重新采集并同步",
        ));
    }
    snapshot
        .get_mut("accountData")
        .filter(|data| data.is_object())
        .map(Value::take)
        .ok_or_else(|| Failure::local("云端快照缺少账号数据"))
}

fn authorized(session: &mut Session, path: &str) -> Result<Value, Failure> {
    authorized_at(API_BASE, &session_path(), session, path)
}

/// 访问令牌过期或失效时用持久化的 refresh token 续期一次并重试请求。
/// 续期成功后若重试仍失败，不清理刚保存的新会话，避免一次异常响应把登录态丢掉。
fn authorized_at(
    base: &str,
    session_file: &Path,
    session: &mut Session,
    path: &str,
) -> Result<Value, Failure> {
    let mut result = api_at(base, path, Request::Get(&session.access_token));
    if matches!(&result, Err(failure) if matches!(failure.code.as_str(), "ACCESS_EXPIRED" | "INVALID_CREDENTIALS"))
    {
        let next = match refresh_at(base, session_file, session) {
            Ok(next) => next,
            Err(failure) => {
                if matches!(
                    failure.code.as_str(),
                    "SESSION_EXPIRED" | "SESSION_REVOKED" | "USER_DISABLED" | "INVALID_CREDENTIALS"
                ) {
                    clear_session_at(session_file).map_err(Failure::local)?;
                }
                return Err(failure);
            }
        };
        *session = next;
        result = api_at(base, path, Request::Get(&session.access_token));
    }
    if let Err(failure) = &result
        && matches!(
            failure.code.as_str(),
            "SESSION_EXPIRED" | "SESSION_REVOKED" | "USER_DISABLED"
        )
    {
        clear_session_at(session_file).map_err(Failure::local)?;
    }
    result
}

fn refresh_at(base: &str, session_file: &Path, session: &Session) -> Result<Session, Failure> {
    let response = api_at(
        base,
        "/auth/refresh",
        Request::Post(json!({ "refreshToken": session.refresh_token })),
    )?;
    let mut next = session_from_payload(&response, &session.email).map_err(Failure::local)?;
    if next.user_id != session.user_id {
        return Err(Failure::local("续期返回的帐号与登录帐号不一致"));
    }
    next.signed_in_at = session.signed_in_at;
    save_json(session_file, &next).map_err(Failure::local)?;
    Ok(next)
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && !token.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0))
}

fn session_from_payload(payload: &Value, email: &str) -> Result<Session, String> {
    let parsed: LoginPayload = LoginPayload::deserialize(payload)
        .map_err(|_| "百里云端返回的登录信息不完整".to_string())?;
    if parsed.user.id.is_empty()
        || !valid_token(&parsed.access_token)
        || !valid_token(&parsed.refresh_token)
    {
        return Err("百里云端返回的登录信息不完整".into());
    }
    Ok(Session {
        signed_in_at: Some(SystemTime::now()),
        email: email.to_owned(),
        user_id: parsed.user.id,
        access_token: parsed.access_token,
        refresh_token: parsed.refresh_token,
    })
}

enum Request<'a> {
    Get(&'a str),
    Post(Value),
}

const MAX_API_BYTES: u64 = 32 * 1024 * 1024;

#[cfg(windows)]
fn api_via_winhttp(
    base: &str,
    path: &str,
    request: &Request<'_>,
    initial_route: network::Route,
) -> Result<Value, Failure> {
    let mut route = initial_route;
    loop {
        let started = std::time::Instant::now();
        // 不将 HTTPS 代理降级成明文；由 curl 保留代理协议和业务错误码。
        if winhttp::winhttp_proxy_for_route(&route).is_err() {
            return transfer_compat_without_write_out(base, path, request, &route);
        }
        match winhttp::send(base, path, request, &route) {
            Ok(reply) => {
                network::record_winhttp(path, &route, started.elapsed(), reply.status, 0);
                return decode_response(reply.status, &reply.body);
            }
            Err(error) => {
                network::record_winhttp(path, &route, started.elapsed(), 0, error.code);
                if base == API_BASE
                    && matches!(route, network::Route::Direct)
                    && error.can_switch()
                    && let Some(proxy) = network::proxy()
                {
                    route = proxy;
                    continue;
                }
                return Err(error.into_failure(path, &route));
            }
        }
    }
}

/// 精简兼容通道：不传 `-w` 与 `--ssl-revoke-best-effort`，改用 `-i` 解析状态行与正文。
/// 用于在非 Windows 平台或 Windows 纯 SOCKS 代理下绕开 `curl 8.8.0` 的 `-w` 回归（curl 43）。
fn parse_http_response_with_headers(raw: &str) -> Option<(u16, &str)> {
    let mut rest = raw;
    loop {
        let (head, body) = rest
            .split_once("\r\n\r\n")
            .or_else(|| rest.split_once("\n\n"))?;
        let status_line = head.lines().next()?.strip_prefix("HTTP/")?;
        let status = status_line.split_whitespace().nth(1)?.parse::<u16>().ok()?;
        // CONNECT 成功的原因短语不固定。JSON 正文不会以 HTTP 状态行开头。
        if (100..200).contains(&status) || (status == 200 && body.starts_with("HTTP/")) {
            rest = body;
            continue;
        }
        return Some((status, body));
    }
}

fn transfer_compat_without_write_out(
    base: &str,
    path: &str,
    request: &Request<'_>,
    route: &network::Route,
) -> Result<Value, Failure> {
    use std::io::Read;
    let mut command = capture::curl_command_no_revoke().map_err(Failure::local)?;
    command.args([
        "-sS",
        "-i",
        "--connect-timeout",
        "6",
        "--max-time",
        network::timeout(path),
        "-H",
        "Accept: application/json",
    ]);
    route.configure(&mut command);
    if base.starts_with("https://") {
        command.args(["--proto", "=https"]);
    }
    let input = match request {
        Request::Get(token) => {
            if !valid_token(token) {
                return Err(Failure::local("本地登录令牌无效，请重新登录"));
            }
            command.args(["-H", "@-"]);
            format!("Authorization: Bearer {token}\n")
        }
        Request::Post(body) => {
            command.args([
                "-H",
                "Content-Type: application/json; charset=utf-8",
                "--data-binary",
                "@-",
            ]);
            body.to_string()
        }
    };
    let mut child = command
        .args(["--", &format!("{base}{path}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Failure::local("系统 curl 不可用"))?;
    let written = child
        .stdin
        .take()
        .expect("已配置管道")
        .write_all(input.as_bytes());
    let mut stdout_bytes = Vec::new();
    let read_res = child
        .stdout
        .take()
        .expect("已配置管道")
        .take(MAX_API_BYTES + 1)
        .read_to_end(&mut stdout_bytes);
    let status_exit = child.wait().map_err(|_| Failure::local("请求失败"))?;
    if !status_exit.success() {
        return Err(Failure::local(network::describe_curl_error(
            status_exit.code(),
            route,
            stdout_bytes.is_empty(),
            "百里云端",
        )));
    }
    written.map_err(|_| Failure::local("请求数据写入失败"))?;
    read_res.map_err(|_| Failure::local("读取响应失败"))?;
    if stdout_bytes.len() as u64 > MAX_API_BYTES {
        return Err(Failure::local("云端响应内容过大，已中止读取"));
    }
    let stdout = String::from_utf8(stdout_bytes).map_err(|_| Failure::local("云端响应编码无效"))?;
    let (status, body) = parse_http_response_with_headers(&stdout)
        .ok_or_else(|| Failure::local("云端响应格式异常，请稍后重试"))?;
    decode_response(status, body)
}

fn api_at(base: &str, path: &str, request: Request<'_>) -> Result<Value, Failure> {
    let mut route = network::Route::Direct;
    let mut skip_revoke = false;
    loop {
        let started = std::time::Instant::now();
        let (output, exit) = match transfer(base, path, &request, &route, skip_revoke) {
            Ok(result) => result,
            Err(failure) => {
                #[cfg(windows)]
                if failure.message == "系统 curl 不可用" {
                    return api_via_winhttp(base, path, &request, route);
                }
                return Err(failure);
            }
        };
        let reply = network::Transfer::parse(&output, exit);
        network::record(path, &route, started.elapsed(), &reply);
        #[cfg(windows)]
        if reply.can_fallback_transport() {
            return api_via_winhttp(base, path, &request, route);
        }
        #[cfg(not(windows))]
        if reply.can_fallback_transport() {
            return transfer_compat_without_write_out(base, path, &request, &route);
        }
        if !skip_revoke
            && base.starts_with("https://")
            && capture::can_retry_without_revoke()
            && reply.can_retry_without_revoke()
        {
            skip_revoke = true;
            continue;
        }
        if base == API_BASE
            && matches!(route, network::Route::Direct)
            && reply.can_switch()
            && let Some(proxy) = network::proxy()
        {
            route = proxy;
            skip_revoke = false;
            continue;
        }
        #[cfg(windows)]
        if reply.can_fallback_after_tls_failure() {
            return api_via_winhttp(base, path, &request, route);
        }
        if exit != Some(0) || reply.status == 0 {
            return Err(reply.error(path, &route));
        }
        return decode_response(reply.status, reply.body);
    }
}

fn transfer(
    base: &str,
    path: &str,
    request: &Request<'_>,
    route: &network::Route,
    skip_revoke: bool,
) -> Result<(String, Option<i32>), Failure> {
    use std::io::Read;
    let mut command = if skip_revoke {
        capture::curl_command_no_revoke()
    } else {
        capture::curl_command()
    }
    .map_err(Failure::local)?;
    command.args([
        "-sS",
        "--connect-timeout",
        "6",
        "--max-time",
        network::timeout(path),
        "-H",
        "Accept: application/json",
        "-w",
        network::TRAILER,
    ]);
    route.configure(&mut command);
    if base.starts_with("https://") {
        command.args(["--proto", "=https"]);
    }
    // 令牌和验证码通过标准输入传递，避免出现在进程命令行中。
    let input = match request {
        Request::Get(token) => {
            if !valid_token(token) {
                return Err(Failure::local("本地登录令牌无效，请重新登录"));
            }
            command.args(["-H", "@-"]);
            format!("Authorization: Bearer {token}\n")
        }
        Request::Post(body) => {
            command.args([
                "-H",
                "Content-Type: application/json; charset=utf-8",
                "--data-binary",
                "@-",
            ]);
            body.to_string()
        }
    };
    let mut child = command
        .args(["--", &format!("{base}{path}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Failure::local("系统 curl 不可用"))?;
    let written = child
        .stdin
        .take()
        .expect("已配置管道")
        .write_all(input.as_bytes());
    let mut stdout_bytes = Vec::new();
    let read_res = child
        .stdout
        .take()
        .expect("已配置管道")
        .take(MAX_API_BYTES + 1)
        .read_to_end(&mut stdout_bytes);
    let status_exit = child.wait().map_err(|_| Failure::local("请求失败"))?;
    // 若 curl 在读完 stdin 前已异常退出（如 TLS/连接失败导致 BrokenPipe），保留真实 curl 退出码供重试与切代理判断。
    if status_exit.success() {
        written.map_err(|_| Failure::local("请求数据写入失败"))?;
    }
    read_res.map_err(|_| Failure::local("读取响应失败"))?;
    if stdout_bytes.len() as u64 > MAX_API_BYTES {
        return Err(Failure::local("云端响应内容过大，已中止读取"));
    }
    let stdout = String::from_utf8(stdout_bytes).map_err(|_| Failure::local("云端响应编码无效"))?;
    Ok((stdout, status_exit.code()))
}

fn looks_like_html(payload: &str) -> bool {
    let head = payload.trim_start();
    head.len() >= 5
        && (head
            .get(..15)
            .is_some_and(|prefix| prefix.to_ascii_lowercase().starts_with("<!doctype html"))
            || head
                .get(..5)
                .is_some_and(|prefix| prefix.to_ascii_lowercase().starts_with("<html"))
            || head
                .get(..6)
                .is_some_and(|prefix| prefix.to_ascii_lowercase().starts_with("<head>")))
}

fn decode_response(status: u16, payload: &str) -> Result<Value, Failure> {
    if status == 407 {
        return Err(Failure::local(
            "当前代理需要身份认证（HTTP 407），请关闭代理认证或切换为本地免认证代理",
        ));
    }
    if status == 429 {
        return Err(Failure::local(
            "请求过于频繁，请等待 1 分钟后再试（HTTP 429）",
        ));
    }
    if matches!(status, 502..=504) {
        return Err(Failure::local(format!(
            "百里云端服务暂时繁忙或维护中（HTTP {status}），请稍后几分钟再试"
        )));
    }
    if status >= 500 {
        return Err(Failure::local(format!(
            "百里云端服务异常（HTTP {status}），请稍后重试"
        )));
    }
    if status == 204 {
        return Ok(Value::Null);
    }
    let json: Value = serde_json::from_str(payload).map_err(|_| {
        if looks_like_html(payload) {
            Failure::local(format!(
                "收到网页而非百里接口数据（HTTP {status}），可能处于校园网/公共 Wi-Fi 认证页或被代理/安全软件拦截，请先在浏览器确认网络正常后重试"
            ))
        } else if status == 403 {
            Failure::local(
                "请求被服务器拒绝（HTTP 403），可能触发节点风控拦截，请切换直连或更换代理节点后重试",
            )
        } else if status == 404 {
            Failure::local("百里云端接口不可用（HTTP 404），请检查 E7-Loom 是否为最新版本")
        } else {
            Failure::local(format!(
                "云端返回无法识别（HTTP {status}），请检查网络或代理设置后重试"
            ))
        }
    })?;
    if !(200..300).contains(&status) {
        let error = json.get("error");
        let code = error
            .and_then(|error| error.get("code"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let message = error
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if code.is_empty() && message.is_empty() {
            let hint = match status {
                400 => "请求参数有误，请检查邮箱或验证码格式后重试（HTTP 400）",
                401 => "百里帐号登录已失效，请重新获取验证码登录（HTTP 401）",
                403 => "请求被服务器拒绝（HTTP 403），请切换直连或更换代理节点后重试",
                404 => "百里云端接口不可用（HTTP 404），请检查是否为最新版本",
                _ => "云端请求失败，请稍后重试",
            };
            return Err(Failure::local(hint));
        }
        return Err(Failure { code, message });
    }
    Ok(json)
}

fn device_id() -> Result<String, String> {
    let path = device_path();
    if let Some(bytes) = sync::read_limited(&path, 4096)
        && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
        && let Some(id) = value["id"].as_str().filter(|id| !id.is_empty())
    {
        return Ok(id.to_owned());
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "系统时间异常")?
        .as_nanos();
    let digest = Sha256::digest(format!("{nanos}-{}", std::process::id()).as_bytes());
    let hex: String = digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let id = format!(
        "{}-{}-4{}-8{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[13..16],
        &hex[17..20],
        &hex[20..32]
    );
    save_json(&path, &json!({ "id": id }))?;
    Ok(id)
}

fn device_name() -> String {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_default();
    if host.is_empty() {
        "Windows PC".into()
    } else {
        format!("Windows · {host}")
    }
}

fn encode_component(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_code_rejects_rate_limits_and_negative_acknowledgements() {
        assert!(
            decode_response(429, "")
                .unwrap_err()
                .render()
                .contains("429")
        );
        assert!(confirm_code_sent(decode_response(204, "").unwrap()).is_ok());
        assert!(confirm_code_sent(json!({"success":true})).is_ok());
        for reply in [
            json!(false),
            json!({"ok":false}),
            json!({"sent":false}),
            json!({"error":{"code":"INVALID_EMAIL"}}),
        ] {
            assert!(confirm_code_sent(reply).is_err());
        }
    }

    fn sample_account_data() -> Value {
        json!({
            "sources": {
                "units": [{
                    "code": "c1002", "id": "hero-1", "g": 6, "z": 3,
                    "d": 4, "opt": "000000100"
                }],
                "stored_units": [],
                "gacha_temp_inventory": [],
                "equips": {
                    "inst-weapon": {
                        "code": "e1j6w", "p": "hero-1", "g": 5, "sk": 0, "f": "set_speed",
                        "e": 99999999,
                        "op": [["att", "103"], ["speed", "4"], ["cri", "0.08"]]
                    }
                },
                "equip_storage": {}
            }
        })
    }

    #[test]
    fn login_payload_builds_session() {
        let payload = json!({
            "user": {"id": "user-1", "email": "a@b.c"},
            "accessToken": "access",
            "refreshToken": "refresh",
            "accessExpiresAt": "2026-12-17T12:00:00.000Z"
        });
        let session = session_from_payload(&payload, "a@b.c").unwrap();
        assert_eq!(session.user_id, "user-1");
        assert_eq!(session.access_token, "access");
        assert_eq!(session.refresh_token, "refresh");
        assert_eq!(session.email, "a@b.c");
    }

    #[test]
    fn login_payload_requires_tokens() {
        let payload = json!({"user": {"id": "user-1"}, "accessToken": "access"});
        assert!(session_from_payload(&payload, "a@b.c").is_err());
    }

    #[test]
    fn account_without_snapshot_reports_not_ready() {
        let failure = generation_from_account(&json!({"account": null}))
            .err()
            .unwrap();
        assert!(failure.render().contains("还没有同步数据"));
        let failure = generation_from_account(&json!({"account": {"syncGeneration": ""}}))
            .err()
            .unwrap();
        assert!(failure.render().contains("未就绪"));
    }

    #[test]
    fn incomplete_and_out_of_order_responses_never_replace_a_valid_snapshot() {
        let mut seed = 0xb20d_ae15u32;
        for case in 0..20_000 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let generation = (seed >> 3).to_string();
            let received = if seed & 1 == 0 {
                generation.clone()
            } else {
                format!("{generation}-old")
            };
            let data = if seed & 4 == 0 {
                json!({"case":case})
            } else {
                Value::Null
            };
            let response = json!({"syncGeneration":received, "snapshot":{"complete":seed & 2 == 0,"accountData":data}});
            let accepted = snapshot_from_response(response, &generation);
            assert_eq!(
                accepted.is_ok(),
                seed & 7 == 0,
                "seed=0xb20dae15 case={case}"
            );
            if let Ok(value) = accepted {
                assert_eq!(value, data);
            }
        }
    }

    #[test]
    fn interrupted_and_malformed_utf8_responses_are_rejected() {
        for response in [
            "HTTP/1.1 200 OK\r\nContent-Length: 120\r\nConnection: close\r\n\r\n{}".as_bytes(),
            b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"name\":\"\xff\"}",
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let server = std::thread::spawn(move || {
                use std::io::Read;
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0; 4096];
                assert!(stream.read(&mut request).unwrap() > 0);
                stream.write_all(response).unwrap();
            });
            assert!(api_at(&base, "/sync/account", Request::Get("test")).is_err());
            server.join().unwrap();
        }
    }

    #[test]
    fn refresh_for_another_account_keeps_existing_session() {
        let base = serve_sequence(
            vec![(
                200,
                json!({"user":{"id":"other"}, "accessToken":"new", "refreshToken":"new"}),
            )],
            Default::default(),
        );
        let file = temp_session_file();
        let original = Session {
            signed_in_at: None,
            email: "test".into(),
            user_id: "one".into(),
            access_token: "old".into(),
            refresh_token: "old".into(),
        };
        save_json(&file, &original).unwrap();
        let before = fs::read(&file).unwrap();
        assert!(refresh_at(&base, &file, &original).is_err());
        assert_eq!(fs::read(&file).unwrap(), before);
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn snapshot_generation_mismatch_asks_for_retry() {
        let response = json!({
            "syncGeneration": "new",
            "snapshot": {"accountData": sample_account_data()}
        });
        let failure = snapshot_from_response(response, "old").err().unwrap();
        assert_eq!(failure.code, "SYNC_GENERATION_CHANGED");
        assert_eq!(failure.render(), "云端快照已更新，请重试");
    }

    #[test]
    fn snapshot_account_data_converts_to_fribbels_document() {
        let response = json!({
            "syncGeneration": "gen-1",
            "snapshot": {"complete": true, "accountData": sample_account_data()}
        });
        let account_data = snapshot_from_response(response, "gen-1").unwrap();
        let (doc, skipped) = capture::convert_account_data(&account_data).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(doc["heroes"].as_array().unwrap().len(), 1);
        assert_eq!(doc["items"].as_array().unwrap().len(), 1);
        assert_eq!(doc["heroes"][0]["id"], "hero-1");
    }

    #[test]
    fn incomplete_snapshot_is_rejected() {
        let response = json!({
            "syncGeneration": "gen-1",
            "snapshot": {"complete": false, "accountData": sample_account_data()}
        });
        let failure = snapshot_from_response(response, "gen-1").err().unwrap();
        assert!(failure.render().contains("不完整"));
    }

    #[test]
    fn error_codes_render_in_chinese() {
        let failure = Failure {
            code: "SESSION_EXPIRED".into(),
            message: "This device session expired.".into(),
        };
        assert_eq!(failure.render(), "百里帐号登录已失效，请重新登录");
        let failure = Failure {
            code: "INVALID_CODE".into(),
            message: "The code is invalid or expired.".into(),
        };
        assert!(failure.render().contains("验证码无效或已过期"));
    }

    #[test]
    fn upload_requires_successful_http_status_even_when_curl_succeeds() {
        assert_eq!(upload_response("{}\n\n200 123 0.2 0.1").unwrap(), "{}\n");
        assert!(
            upload_response("{}\n307 123 0.2 0.1")
                .unwrap_err()
                .contains("307")
        );
        assert!(upload_response("{}").is_err());
    }

    #[test]
    fn decode_response_explains_html_captive_portal_and_http_statuses() {
        let html = decode_response(200, "<!DOCTYPE html><html><body>Campus Login</body></html>")
            .unwrap_err()
            .render();
        assert!(
            html.contains("收到网页") && html.contains("校园网"),
            "{html}"
        );

        let proxy_auth = decode_response(407, "").unwrap_err().render();
        assert!(proxy_auth.contains("代理需要身份认证"), "{proxy_auth}");

        let forbidden = decode_response(403, "Forbidden").unwrap_err().render();
        assert!(
            forbidden.contains("403") && forbidden.contains("节点"),
            "{forbidden}"
        );

        let gateway = decode_response(502, "Bad Gateway").unwrap_err().render();
        assert!(
            gateway.contains("502") && gateway.contains("繁忙或维护"),
            "{gateway}"
        );

        let raw = "HTTP/1.1 200 Connection established\r\n\r\nHTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"ok\":true}";
        assert_eq!(
            parse_http_response_with_headers(raw),
            Some((200, "{\"ok\":true}"))
        );
        let raw = "HTTP/1.1 200 OK\r\n\r\nHTTP/2 401\r\n\r\n{}";
        assert_eq!(parse_http_response_with_headers(raw), Some((401, "{}")));
    }

    #[test]
    fn sync_generation_is_url_encoded() {
        assert_eq!(encode_component("gen-1_a.b~"), "gen-1_a.b~");
        assert_eq!(encode_component("a b/c"), "a%20b%2Fc");
    }

    fn serve_once(response: String, seen: std::sync::Arc<std::sync::Mutex<String>>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let read = std::io::Read::read(&mut stream, &mut chunk).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&request);
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .lines()
                        .find_map(|line| {
                            let lower = line.to_ascii_lowercase();
                            lower
                                .strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if body.len() >= length {
                        break;
                    }
                }
            }
            *seen.lock().unwrap() = String::from_utf8_lossy(&request).into_owned();
            std::io::Write::write_all(&mut stream, response.as_bytes()).unwrap();
        });
        format!("http://{address}")
    }

    #[test]
    fn malformed_snapshot_is_not_a_version_change() {
        let error = snapshot_from_response(json!({"snapshot":{}}), "g").unwrap_err();
        assert_ne!(error.code, "SYNC_GENERATION_CHANGED");
        assert!(
            generation_from_account(&json!({"account":false}))
                .unwrap_err()
                .render()
                .contains("格式异常")
        );
    }

    #[test]
    fn missing_completion_flag_is_not_complete() {
        let response =
            json!({"syncGeneration":"g", "snapshot":{"accountData":sample_account_data()}});
        assert!(
            snapshot_from_response(response, "g")
                .unwrap_err()
                .render()
                .contains("不完整")
        );
    }

    #[test]
    fn empty_login_token_is_rejected() {
        let response = json!({"user":{"id":"u"},"accessToken":"", "refreshToken":"refresh"});
        assert!(session_from_payload(&response, "a@b.c").is_err());
    }

    #[test]
    fn api_posts_login_json() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let base = serve_once(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}".into(),
            seen.clone(),
        );
        let value = api_at(
            &base,
            "/auth/login-email",
            Request::Post(json!({"email": "a@b.c"})),
        )
        .unwrap();
        assert_eq!(value, json!({"ok": true}));
        let request = seen.lock().unwrap().clone();
        assert!(request.starts_with("POST /auth/login-email "), "{request}");
        assert!(!request.contains("Authorization:"));
        assert!(request.contains("\"email\":\"a@b.c\""), "{request}");
    }

    #[test]
    fn api_maps_json_error_from_http_status() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let body = r#"{"error":{"code":"INVALID_CREDENTIALS","message":"A client bearer token is required."}}"#;
        let base = serve_once(
            format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
            seen.clone(),
        );
        let failure = api_at(&base, "/sync/account", Request::Get("bad-token")).unwrap_err();
        assert_eq!(failure.code, "INVALID_CREDENTIALS");
        assert_eq!(failure.render(), "百里帐号凭证无效，请重新登录");
        let request = seen.lock().unwrap().clone();
        assert!(request.starts_with("GET /sync/account "), "{request}");
        assert!(
            request.contains("Authorization: Bearer bad-token"),
            "{request}"
        );
    }

    fn serve_sequence(
        responses: Vec<(u16, Value)>,
        seen: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    ) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for (status, value) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let read = std::io::Read::read(&mut stream, &mut chunk).unwrap();
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&request);
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|line| {
                                let lower = line.to_ascii_lowercase();
                                lower
                                    .strip_prefix("content-length:")
                                    .and_then(|value| value.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if body.len() >= length {
                            break;
                        }
                    }
                }
                seen.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&request).into_owned());
                let body = value.to_string();
                let reason = match status {
                    200 => "OK",
                    401 => "Unauthorized",
                    _ => "Error",
                };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                std::io::Write::write_all(&mut stream, response.as_bytes()).unwrap();
            }
        });
        format!("http://{address}")
    }

    fn temp_session_file() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "e7-cloud-refresh-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ))
    }

    #[test]
    fn authorized_refreshes_expired_access_token_and_persists_session() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let base = serve_sequence(
            vec![
                (
                    401,
                    json!({"error":{"code":"ACCESS_EXPIRED","message":"The access token expired."}}),
                ),
                (
                    200,
                    json!({
                        "user": {"id": "user-1", "email": "a@b.c"},
                        "accessToken": "access-2",
                        "refreshToken": "refresh-2",
                        "accessExpiresAt": "2026-12-18T00:00:00.000Z",
                        "refreshExpiresAt": "2027-01-17T00:00:00.000Z"
                    }),
                ),
                (200, json!({"account": {"syncGeneration": "g-1"}})),
            ],
            seen.clone(),
        );
        let file = temp_session_file();
        let mut session = Session {
            signed_in_at: None,
            email: "a@b.c".into(),
            user_id: "user-1".into(),
            access_token: "access-1".into(),
            refresh_token: "refresh-1".into(),
        };
        let value = authorized_at(&base, &file, &mut session, "/sync/account").unwrap();
        assert_eq!(value["account"]["syncGeneration"], "g-1");
        assert_eq!(session.access_token, "access-2");
        assert_eq!(session.refresh_token, "refresh-2");
        let saved: Session = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved.access_token, "access-2");
        assert_eq!(saved.refresh_token, "refresh-2");
        assert_eq!(saved.user_id, "user-1");
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 3);
        assert!(
            requests[0].starts_with("GET /sync/account ")
                && requests[0].contains("Authorization: Bearer access-1"),
            "{}",
            requests[0]
        );
        assert!(
            requests[1].starts_with("POST /auth/refresh ")
                && requests[1].contains("\"refreshToken\":\"refresh-1\""),
            "{}",
            requests[1]
        );
        assert!(
            requests[2].starts_with("GET /sync/account ")
                && requests[2].contains("Authorization: Bearer access-2"),
            "{}",
            requests[2]
        );
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn revoked_refresh_token_clears_session() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let base = serve_sequence(
            vec![
                (
                    401,
                    json!({"error":{"code":"ACCESS_EXPIRED","message":"expired"}}),
                ),
                (
                    401,
                    json!({"error":{"code":"SESSION_EXPIRED","message":"This device session expired."}}),
                ),
            ],
            seen,
        );
        let file = temp_session_file();
        std::fs::write(
            &file,
            br#"{"email":"a@b.c","user_id":"u","access_token":"a","refresh_token":"r"}"#,
        )
        .unwrap();
        let mut session = Session {
            signed_in_at: None,
            email: "a@b.c".into(),
            user_id: "u".into(),
            access_token: "a".into(),
            refresh_token: "r".into(),
        };
        let failure = authorized_at(&base, &file, &mut session, "/sync/account").unwrap_err();
        assert_eq!(failure.code, "SESSION_EXPIRED");
        assert!(!file.exists());
    }

    #[test]
    fn refreshed_session_survives_retry_failure() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let base = serve_sequence(
            vec![
                (
                    401,
                    json!({"error":{"code":"ACCESS_EXPIRED","message":"expired"}}),
                ),
                (
                    200,
                    json!({"user":{"id":"u"},"accessToken":"access-2","refreshToken":"refresh-2"}),
                ),
                (
                    401,
                    json!({"error":{"code":"ACCESS_EXPIRED","message":"expired"}}),
                ),
            ],
            seen,
        );
        let file = temp_session_file();
        let mut session = Session {
            signed_in_at: None,
            email: "a@b.c".into(),
            user_id: "u".into(),
            access_token: "access-1".into(),
            refresh_token: "refresh-1".into(),
        };
        let failure = authorized_at(&base, &file, &mut session, "/sync/account").unwrap_err();
        assert_eq!(failure.code, "ACCESS_EXPIRED");
        let saved: Session = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved.refresh_token, "refresh-2");
        let _ = std::fs::remove_file(&file);
    }

    #[cfg(windows)]
    #[test]
    fn native_download_validates_resume_and_final_cancellation() {
        use winhttp::StreamOutcome;
        let path = temp_session_file();
        for (range, cancel) in [
            ("bytes 1-4/5", false),
            ("bytes 2-4/5", false),
            ("bytes 2-4/5", true),
        ] {
            std::fs::write(&path, b"he").unwrap();
            let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
            let base = serve_once(
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: {range}\r\nContent-Length: 3\r\nConnection: close\r\n\r\nllo"
                ),
                seen.clone(),
            );
            let mut completed = false;
            let outcome = winhttp::download_to_file(
                &format!("{base}/data"),
                &path,
                1024,
                10,
                "test",
                "测试",
                |n, total| {
                    if n == 5 && total == 5 {
                        if completed && cancel {
                            return false;
                        }
                        completed = true;
                    }
                    true
                },
            );
            assert!(
                seen.lock()
                    .unwrap()
                    .to_lowercase()
                    .contains("range: bytes=2-")
            );
            if range.starts_with("bytes 1") {
                assert!(outcome.is_err());
                assert_eq!(std::fs::read(&path).unwrap(), b"he");
            } else {
                assert!(completed);
                assert!(matches!(
                    (cancel, outcome.unwrap()),
                    (false, StreamOutcome::Done) | (true, StreamOutcome::Cancelled)
                ));
                assert_eq!(std::fs::read(&path).unwrap(), b"hello");
            }
        }
        std::fs::remove_file(path).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn winhttp_fallback_handles_post_get_errors_redirects_and_truncation() {
        // 1. POST /auth/send-code -> 204 No Content
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let base = serve_once(
            "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            seen.clone(),
        );
        let reply = api_via_winhttp(
            &base,
            "/auth/send-code",
            &Request::Post(json!({"email": "a@b.c"})),
            network::Route::Direct,
        )
        .unwrap();
        assert!(confirm_code_sent(reply).is_ok());
        let request = seen.lock().unwrap().clone();
        assert!(request.starts_with("POST /auth/send-code "), "{request}");
        assert!(request.contains("\"email\":\"a@b.c\""), "{request}");

        // 2. GET + Bearer token -> 401 错误码映射
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let body = r#"{"error":{"code":"INVALID_CREDENTIALS","message":"bad"}}"#;
        let base = serve_once(
            format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
            seen.clone(),
        );
        let failure = api_via_winhttp(
            &base,
            "/sync/account",
            &Request::Get("secret-token"),
            network::Route::Direct,
        )
        .unwrap_err();
        assert_eq!(failure.code, "INVALID_CREDENTIALS");
        let request = seen.lock().unwrap().clone();
        assert!(
            request.contains("Authorization: Bearer secret-token"),
            "{request}"
        );

        // 3. 302 重定向不得自动跟随（避免跨站泄露令牌）
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let base = serve_once(
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/leak\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            seen,
        );
        assert!(
            api_via_winhttp(
                &base,
                "/sync/account",
                &Request::Get("secret-token"),
                network::Route::Direct,
            )
            .is_err()
        );

        // 4. 截断响应必须被拒绝
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            use std::io::Read;
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            assert!(stream.read(&mut request).unwrap() > 0);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 120\r\nConnection: close\r\n\r\n{}")
                .unwrap();
        });
        assert!(
            api_via_winhttp(
                &base,
                "/sync/account",
                &Request::Get("test"),
                network::Route::Direct,
            )
            .is_err()
        );
        server.join().unwrap();

        // 5. WinHTTP 原生 GET、HEAD、multipart 上传与流式文件下载端到端验证
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let base = serve_once(
            "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello".into(),
            seen,
        );
        let got = winhttp::fetch_get(
            &format!("{base}/data"),
            1024,
            10,
            "E7-Loom/test",
            false,
            "测试",
        )
        .unwrap();
        assert_eq!(got, b"hello");

        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let base = serve_once(
            "HTTP/1.1 302 Found\r\nLocation: https://github.com/demo/releases/tag/v0.2.2\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            seen,
        );
        let loc =
            winhttp::head_location(&format!("{base}/latest"), 10, "E7-Loom/test", "测试").unwrap();
        assert_eq!(
            loc.as_deref(),
            Some("https://github.com/demo/releases/tag/v0.2.2")
        );

        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let base = serve_once(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}".into(),
            seen.clone(),
        );
        let uploaded = winhttp::post_multipart(
            &format!("{base}/upload"),
            &[("client_version", "0.2.1".into())],
            "file",
            "capture.pcap",
            "application/vnd.tcpdump.pcap",
            b"PCAPDATA",
            1024,
            10,
            "测试解析",
        )
        .unwrap();
        assert_eq!(uploaded, br#"{"ok":true}"#);
        let req = seen.lock().unwrap().clone();
        assert!(req.contains("multipart/form-data; boundary="), "{req}");
        assert!(req.contains("PCAPDATA"), "{req}");

        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let base = serve_once(
            "HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\nINSTALLER".into(),
            seen,
        );
        let dest = temp_session_file();
        let mut last_seen = (0u64, 0u64);
        let stream = winhttp::download_to_file(
            &format!("{base}/setup.exe"),
            &dest,
            1024,
            10,
            "E7-Loom/test",
            "测试下载",
            |done, total| {
                last_seen = (done, total);
                true
            },
        )
        .unwrap();
        assert!(matches!(stream, winhttp::StreamOutcome::Done));
        assert_eq!(std::fs::read(&dest).unwrap(), b"INSTALLER");
        assert_eq!(last_seen, (9, 9));
        let _ = std::fs::remove_file(&dest);

        // 6. 复杂 WinHTTP 错误建议覆盖
        assert!(
            winhttp::describe_winhttp_error(12037, &network::Route::Direct, true, "百里云端")
                .contains("系统日期与时间")
        );
        assert!(
            winhttp::describe_winhttp_error(
                12029,
                &network::Route::Windows("127.0.0.1:7890".into()),
                true,
                "百里云端"
            )
            .contains("代理软件")
        );
        assert!(
            winhttp::describe_winhttp_error(12015, &network::Route::Environment, true, "百里云端")
                .contains("代理需要身份认证")
        );
    }
}
