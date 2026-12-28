//! 百里帐号云同步：邮箱验证码登录 → 拉取云端帐号快照 → 复用抓包转换链路。
//!
//! 接口与百里助手 1.8+ 相同：登录/续期在 `/api/client/auth/*`，快照在
//! `/api/client/sync/account` 与 `/api/client/sync/snapshot`。云端快照里的
//! `accountData` 与抓包得到的 `account_data` 同构，直接交给
//! [`capture::convert_account_data`] 转成 Fribbels 导出并写入 `cloud.json`，
//! 云端和采集快照独立保存。只读云端数据，不上传。

mod network;
pub(crate) use network::{Route, proxy_for_url, recent_requests};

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
            "INVALID_CODE" => "验证码无效或已过期",
            "INVALID_EMAIL" => "邮箱格式不正确",
            "INVALID_CREDENTIALS" => "百里帐号凭证无效，请重新登录",
            "ACCESS_EXPIRED" => "百里帐号登录已过期，请重新登录",
            "SESSION_EXPIRED" | "SESSION_REVOKED" => "百里帐号登录已失效，请重新登录",
            "USER_DISABLED" => "百里帐号已被停用",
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

fn api_at(base: &str, path: &str, request: Request<'_>) -> Result<Value, Failure> {
    let mut route = network::Route::Direct;
    let mut skip_revoke = false;
    loop {
        let started = std::time::Instant::now();
        let (output, exit) = transfer(base, path, &request, &route, skip_revoke)?;
        let reply = network::Transfer::parse(&output, exit);
        network::record(path, &route, started.elapsed(), &reply);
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
    const MAX_API_BYTES: u64 = 32 * 1024 * 1024;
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

fn decode_response(status: u16, payload: &str) -> Result<Value, Failure> {
    if status == 429 {
        return Err(Failure::local("请求过于频繁，请稍后再试（HTTP 429）"));
    }
    if status >= 500 {
        return Err(Failure::local(format!("云端暂时不可用（HTTP {status}）")));
    }
    if status == 204 {
        return Ok(Value::Null);
    }
    let json: Value = serde_json::from_str(payload)
        .map_err(|_| Failure::local(format!("云端返回无法识别（HTTP {status}）")))?;
    if !(200..300).contains(&status) {
        let error = json.get("error");
        return Err(Failure {
            code: error
                .and_then(|error| error.get("code"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            message: error
                .and_then(|error| error.get("message"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        });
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
        assert_eq!(failure.render(), "验证码无效或已过期");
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
}
