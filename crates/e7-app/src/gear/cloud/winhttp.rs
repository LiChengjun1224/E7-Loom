//! Windows 原生 WinHTTP 兜底通道。
//!
//! 仅在系统 `curl.exe` 不可用或因版本回归/参数不兼容返回 `curl 43`
//! (`CURLE_BAD_FUNCTION_ARGUMENT`) 时启用，直接通过系统 `winhttp.dll` 完成
//! HTTPS/HTTP 请求，不依赖外部 `curl.exe` 或 `libcurl.dll`。
use super::{Failure, MAX_API_BYTES, Request, network};
use std::ffi::c_void;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, u32> {
        if raw.is_null() {
            Err(unsafe { GetLastError() })
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

struct ParsedUrl<'a> {
    secure: bool,
    host: &'a str,
    port: u16,
    target: String,
}

fn parse_url<'a>(base: &'a str, path: &'a str) -> Result<ParsedUrl<'a>, Failure> {
    let (secure, rest) = if let Some(rest) = base.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = base.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err(Failure::local("不支持的请求协议"));
    };
    let (authority, base_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let Some((host, tail)) = after_bracket.split_once(']') else {
            return Err(Failure::local("请求地址格式无效"));
        };
        let port = match tail.strip_prefix(':') {
            Some(p) => p
                .parse::<u16>()
                .map_err(|_| Failure::local("请求端口格式无效"))?,
            None if tail.is_empty() => {
                if secure {
                    443
                } else {
                    80
                }
            }
            None => return Err(Failure::local("请求地址格式无效")),
        };
        (host, port)
    } else if let Some((host, p)) = authority.rsplit_once(':') {
        let port = p
            .parse::<u16>()
            .map_err(|_| Failure::local("请求端口格式无效"))?;
        (host, port)
    } else {
        (authority, if secure { 443 } else { 80 })
    };
    if host.is_empty() {
        return Err(Failure::local("请求主机名为空"));
    }
    let target = format!("{base_path}{path}");
    let target = if target.is_empty() {
        "/".to_owned()
    } else {
        target
    };
    Ok(ParsedUrl {
        secure,
        host,
        port,
        target,
    })
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(super) fn winhttp_proxy_for_route(route: &network::Route) -> Result<Option<String>, ()> {
    match route {
        network::Route::Direct => Ok(None),
        network::Route::Windows(address) => normalize_winhttp_proxy(address).map(Some).ok_or(()),
        network::Route::Environment => {
            for key in ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"] {
                if let Ok(value) = std::env::var(key) {
                    let trimmed = value.trim();
                    if !trimmed.is_empty() {
                        return normalize_winhttp_proxy(trimmed).map(Some).ok_or(());
                    }
                }
            }
            Ok(None)
        }
    }
}

fn normalize_winhttp_proxy(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.contains(['@', ';', '?', '#']) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    // WinHTTP 裸地址只表示明文 HTTP 代理，不能去掉 HTTPS 的传输层。
    let stripped = if lower.starts_with("http://") {
        &trimmed[7..]
    } else {
        trimmed
    };
    if stripped.is_empty() || stripped.contains('/') || stripped.chars().any(char::is_whitespace) {
        return None;
    }
    Some(stripped.to_owned())
}

pub(super) struct WinHttpReply {
    pub status: u16,
    pub body: String,
}

pub(super) struct WinHttpError {
    pub code: u32,
    pub unsent: bool,
    pub message: Option<String>,
}

fn secure_request(req: &Handle) -> Result<(), WinHttpError> {
    let disable_flags: u32 = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES;
    if unsafe {
        WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&disable_flags as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    } == 0
    {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: true,
            message: Some("无法禁用自动重定向，已停止请求".into()),
        });
    }
    Ok(())
}

impl WinHttpError {
    fn send_failed(code: u32) -> Self {
        // 发送超时无法证明对端没收到 POST；只允许解析、建连及证书验证失败切线路。
        Self {
            code,
            unsent: matches!(
                code,
                12007 | 12029 | 12037 | 12038 | 12045 | 12057 | 12169 | 12175 | 12179
            ),
            message: None,
        }
    }

    pub(super) fn can_switch(&self) -> bool {
        // WinHTTP 连接建立前常见错误：超时(12002)、DNS(12007)、连不上(12029)、TLS/证书失败。
        self.unsent
            && matches!(
                self.code,
                12002 | 12007 | 12029 | 12037 | 12038 | 12045 | 12057 | 12169 | 12175 | 12179
            )
    }

    pub(super) fn into_failure(self, path: &str, route: &network::Route) -> Failure {
        if let Some(message) = self.message {
            return Failure::local(message);
        }
        let base = describe_winhttp_error(self.code, route, self.unsent, "百里云端");
        if path == "/auth/send-code"
            && !self.unsent
            && matches!(self.code, 12002 | 12030 | 12031 | 12152)
        {
            Failure::local(format!("验证码可能已发送，请先查收邮箱；{base}"))
        } else {
            Failure::local(base)
        }
    }
}

pub(crate) fn describe_winhttp_error(
    code: u32,
    route: &network::Route,
    unsent: bool,
    service: &str,
) -> String {
    let via_proxy = !matches!(route, network::Route::Direct);
    let advice = match code {
        12007 => {
            if via_proxy {
                "无法解析域名，请检查代理软件是否正常运行或尝试关闭代理直连"
            } else {
                "无法解析域名，请检查网络是否断开、尝试更换 DNS（如 223.5.5.5），或检查代理分流规则"
            }
        }
        12029 => {
            if via_proxy {
                "无法连接本地代理，请确认代理软件（如 Clash/v2rayN）已启动，或在 Windows 设置中关闭残留的系统代理"
            } else {
                "无法连接服务器，请检查网络连接、防火墙是否拦截本程序，或开启/切换代理后重试"
            }
        }
        12002 if unsent => {
            if via_proxy {
                "通过代理连接超时，请更换代理节点或尝试关闭代理直连"
            } else {
                "连接服务器超时，请检查网络状况或开启代理后重试"
            }
        }
        12002 => "等待服务器响应超时（网络延迟较高或服务端繁忙），请稍后重试",
        12015 => "代理需要身份认证，请关闭代理认证或切换为本地免认证代理",
        12037 => "安全证书已过期或尚未生效，请检查电脑系统日期与时间是否准确",
        12038 | 12045 | 12169 => {
            "安全证书不受信任（常见于校园网/公共 Wi-Fi 认证页拦截、代理或杀软 HTTPS 扫描），请先在浏览器打开网页完成认证并检查安全软件设置"
        }
        12057 => "证书吊销状态校验失败，请检查网络连接或切换代理节点后重试",
        12175 | 12179 => {
            "TLS 加密握手失败，请检查网络、切换代理节点，或在系统 Internet 选项中确认已启用 TLS 1.2"
        }
        12030 | 12031 | 12152 => {
            if via_proxy {
                "代理连接中途断开或响应异常，请更换稳定节点或切换直连后重试"
            } else {
                "网络连接中途断开或响应异常，常见于网络波动或安全软件拦截，请稍后重试"
            }
        }
        _ => "网络请求失败，请检查网络连接或代理设置后重试",
    };
    format!(
        "连接{service}失败：{advice}（WinHTTP {}，错误 {code}）",
        route.label()
    )
}

pub(super) fn send(
    base: &str,
    path: &str,
    request: &Request<'_>,
    route: &network::Route,
) -> Result<WinHttpReply, WinHttpError> {
    let parsed = parse_url(base, path).map_err(|f| WinHttpError {
        code: 0,
        unsent: true,
        message: Some(f.render()),
    })?;
    let proxy = winhttp_proxy_for_route(route).map_err(|()| WinHttpError {
        code: 0,
        unsent: true,
        message: Some(
            "原生通道不支持当前代理格式（包括 HTTPS、SOCKS 代理），请检查系统 curl 或切换代理"
                .into(),
        ),
    })?;

    let agent = wide("E7-Loom/0.2");
    let proxy_wide = proxy.as_deref().map(wide);
    let (access_type, proxy_ptr) = match &proxy_wide {
        Some(value) => (WINHTTP_ACCESS_TYPE_NAMED_PROXY, value.as_ptr()),
        None => (WINHTTP_ACCESS_TYPE_NO_PROXY, std::ptr::null()),
    };

    let session = Handle::new(unsafe {
        WinHttpOpen(agent.as_ptr(), access_type, proxy_ptr, std::ptr::null(), 0)
    })
    .map_err(|code| WinHttpError {
        code,
        unsent: true,
        message: None,
    })?;

    let timeout_ms = network::timeout(path).parse::<i32>().unwrap_or(30) * 1000;
    unsafe {
        WinHttpSetTimeouts(session.0, 6_000, 6_000, timeout_ms, timeout_ms);
    }

    let host_wide = wide(parsed.host);
    let connection =
        Handle::new(unsafe { WinHttpConnect(session.0, host_wide.as_ptr(), parsed.port, 0) })
            .map_err(|code| WinHttpError {
                code,
                unsent: true,
                message: None,
            })?;

    let (verb, headers_str, body_bytes) = match request {
        Request::Get(token) => {
            if !super::valid_token(token) {
                return Err(WinHttpError {
                    code: 0,
                    unsent: true,
                    message: Some("本地登录令牌无效，请重新登录".into()),
                });
            }
            (
                "GET",
                format!("Accept: application/json\r\nAuthorization: Bearer {token}\r\n"),
                Vec::new(),
            )
        }
        Request::Post(body) => (
            "POST",
            "Accept: application/json\r\nContent-Type: application/json; charset=utf-8\r\n"
                .to_owned(),
            body.to_string().into_bytes(),
        ),
    };

    let verb_wide = wide(verb);
    let target_wide = wide(&parsed.target);
    let flags = if parsed.secure {
        WINHTTP_FLAG_SECURE
    } else {
        0
    };
    let req = Handle::new(unsafe {
        WinHttpOpenRequest(
            connection.0,
            verb_wide.as_ptr(),
            target_wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
        )
    })
    .map_err(|code| WinHttpError {
        code,
        unsent: true,
        message: None,
    })?;

    // 禁止自动重定向与 Cookie，避免跨站重定向泄露 Bearer 令牌。
    secure_request(&req)?;

    let headers_wide = wide(&headers_str);
    let headers_len = headers_wide.len().saturating_sub(1) as u32;
    let body_len = u32::try_from(body_bytes.len()).map_err(|_| WinHttpError {
        code: 0,
        unsent: true,
        message: Some("请求体过大".into()),
    })?;
    let body_ptr = if body_bytes.is_empty() {
        std::ptr::null()
    } else {
        body_bytes.as_ptr().cast()
    };

    let sent_ok = unsafe {
        WinHttpSendRequest(
            req.0,
            headers_wide.as_ptr(),
            headers_len,
            body_ptr,
            body_len,
            body_len,
            0,
        )
    };
    if sent_ok == 0 {
        return Err(WinHttpError::send_failed(unsafe { GetLastError() }));
    }

    let received_ok = unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) };
    if received_ok == 0 {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: false,
            message: None,
        });
    }

    let mut status_code: u32 = 0;
    let mut status_size = std::mem::size_of::<u32>() as u32;
    let status_ok = unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut status_code as *mut u32).cast(),
            &mut status_size,
            std::ptr::null_mut(),
        )
    };
    if status_ok == 0 {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: false,
            message: None,
        });
    }

    let mut expected_len: u64 = 0;
    let mut expected_len_size = std::mem::size_of::<u64>() as u32;
    let has_content_length = unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
            std::ptr::null(),
            (&mut expected_len as *mut u64).cast(),
            &mut expected_len_size,
            std::ptr::null_mut(),
        )
    } != 0;
    if has_content_length && expected_len > MAX_API_BYTES {
        return Err(WinHttpError {
            code: 0,
            unsent: false,
            message: Some("云端响应内容过大，已中止读取".into()),
        });
    }

    let mut body = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let mut available: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(req.0, &mut available) } == 0 {
            return Err(WinHttpError {
                code: unsafe { GetLastError() },
                unsent: false,
                message: None,
            });
        }
        if available == 0 {
            break;
        }
        let to_read = (available as usize).min(chunk.len()) as u32;
        let mut read: u32 = 0;
        if unsafe { WinHttpReadData(req.0, chunk.as_mut_ptr().cast(), to_read, &mut read) } == 0 {
            return Err(WinHttpError {
                code: unsafe { GetLastError() },
                unsent: false,
                message: None,
            });
        }
        if read == 0 {
            break;
        }
        if (body.len() as u64).saturating_add(u64::from(read)) > MAX_API_BYTES {
            return Err(WinHttpError {
                code: 0,
                unsent: false,
                message: Some("云端响应内容过大，已中止读取".into()),
            });
        }
        body.extend_from_slice(&chunk[..read as usize]);
    }

    if has_content_length && status_code != 204 && body.len() as u64 != expected_len {
        return Err(WinHttpError {
            code: 12030,
            unsent: false,
            message: None,
        });
    }

    let body = String::from_utf8(body).map_err(|_| WinHttpError {
        code: 0,
        unsent: false,
        message: Some("云端响应编码无效".into()),
    })?;

    Ok(WinHttpReply {
        status: status_code as u16,
        body,
    })
}

fn query_header(req: *mut c_void, header: u32) -> Option<String> {
    let mut bytes_len: u32 = 0;
    unsafe {
        WinHttpQueryHeaders(
            req,
            header,
            std::ptr::null(),
            std::ptr::null_mut(),
            &mut bytes_len,
            std::ptr::null_mut(),
        );
    }
    if bytes_len == 0 || bytes_len > 16 * 1024 {
        return None;
    }
    let mut buf = vec![0u16; (bytes_len as usize).div_ceil(2)];
    let ok = unsafe {
        WinHttpQueryHeaders(
            req,
            header,
            std::ptr::null(),
            buf.as_mut_ptr().cast(),
            &mut bytes_len,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let location = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
    (!location.is_empty()).then_some(location)
}

fn send_raw(
    url: &str,
    verb: &str,
    max_bytes: u64,
    timeout_secs: u64,
    user_agent: &str,
    route: &network::Route,
) -> Result<(u16, Option<String>, Vec<u8>), WinHttpError> {
    let parsed = parse_url(url, "").map_err(|f| WinHttpError {
        code: 0,
        unsent: true,
        message: Some(f.render()),
    })?;
    let proxy = winhttp_proxy_for_route(route).map_err(|()| WinHttpError {
        code: 0,
        unsent: true,
        message: Some(
            "原生通道不支持当前代理格式（包括 HTTPS、SOCKS 代理），请检查系统 curl 或切换代理"
                .into(),
        ),
    })?;

    let agent = wide(user_agent);
    let proxy_wide = proxy.as_deref().map(wide);
    let (access_type, proxy_ptr) = match &proxy_wide {
        Some(value) => (WINHTTP_ACCESS_TYPE_NAMED_PROXY, value.as_ptr()),
        None => (WINHTTP_ACCESS_TYPE_NO_PROXY, std::ptr::null()),
    };
    let session = Handle::new(unsafe {
        WinHttpOpen(agent.as_ptr(), access_type, proxy_ptr, std::ptr::null(), 0)
    })
    .map_err(|code| WinHttpError {
        code,
        unsent: true,
        message: None,
    })?;
    let timeout_ms = (timeout_secs.min(600) as i32) * 1000;
    unsafe {
        WinHttpSetTimeouts(session.0, 6_000, 6_000, timeout_ms, timeout_ms);
    }
    let host_wide = wide(parsed.host);
    let connection =
        Handle::new(unsafe { WinHttpConnect(session.0, host_wide.as_ptr(), parsed.port, 0) })
            .map_err(|code| WinHttpError {
                code,
                unsent: true,
                message: None,
            })?;
    let verb_wide = wide(verb);
    let target_wide = wide(&parsed.target);
    let flags = if parsed.secure {
        WINHTTP_FLAG_SECURE
    } else {
        0
    };
    let req = Handle::new(unsafe {
        WinHttpOpenRequest(
            connection.0,
            verb_wide.as_ptr(),
            target_wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
        )
    })
    .map_err(|code| WinHttpError {
        code,
        unsent: true,
        message: None,
    })?;
    secure_request(&req)?;
    if unsafe { WinHttpSendRequest(req.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) } == 0 {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: true,
            message: None,
        });
    }
    if unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) } == 0 {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: false,
            message: None,
        });
    }
    let mut status_code: u32 = 0;
    let mut status_size = std::mem::size_of::<u32>() as u32;
    if unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut status_code as *mut u32).cast(),
            &mut status_size,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: false,
            message: None,
        });
    }
    let location = query_header(req.0, WINHTTP_QUERY_LOCATION);
    if verb == "HEAD" {
        return Ok((status_code as u16, location, Vec::new()));
    }
    let mut expected_len: u64 = 0;
    let mut expected_len_size = std::mem::size_of::<u64>() as u32;
    let has_content_length = unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
            std::ptr::null(),
            (&mut expected_len as *mut u64).cast(),
            &mut expected_len_size,
            std::ptr::null_mut(),
        )
    } != 0;
    if has_content_length && expected_len > max_bytes {
        return Err(WinHttpError {
            code: 0,
            unsent: false,
            message: Some("响应体积超过安全上限".into()),
        });
    }
    let mut body = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let mut available: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(req.0, &mut available) } == 0 {
            return Err(WinHttpError {
                code: unsafe { GetLastError() },
                unsent: false,
                message: None,
            });
        }
        if available == 0 {
            break;
        }
        let to_read = (available as usize).min(chunk.len()) as u32;
        let mut read: u32 = 0;
        if unsafe { WinHttpReadData(req.0, chunk.as_mut_ptr().cast(), to_read, &mut read) } == 0 {
            return Err(WinHttpError {
                code: unsafe { GetLastError() },
                unsent: false,
                message: None,
            });
        }
        if read == 0 {
            break;
        }
        if (body.len() as u64).saturating_add(u64::from(read)) > max_bytes {
            return Err(WinHttpError {
                code: 0,
                unsent: false,
                message: Some("响应体积超过安全上限".into()),
            });
        }
        body.extend_from_slice(&chunk[..read as usize]);
    }
    if has_content_length && status_code != 204 && body.len() as u64 != expected_len {
        return Err(WinHttpError {
            code: 12030,
            unsent: false,
            message: None,
        });
    }
    Ok((status_code as u16, location, body))
}

fn with_proxy_fallback<T>(
    url: &str,
    service: &str,
    initial: network::Route,
    mut f: impl FnMut(&network::Route) -> Result<T, WinHttpError>,
) -> Result<T, String> {
    let mut route = initial;
    loop {
        match f(&route) {
            Ok(value) => return Ok(value),
            Err(err) => {
                if matches!(route, network::Route::Direct)
                    && err.can_switch()
                    && let Some(proxy) = network::proxy_for_url(url)
                {
                    route = proxy;
                    continue;
                }
                if let Some(message) = err.message {
                    return Err(message);
                }
                return Err(describe_winhttp_error(
                    err.code, &route, err.unsent, service,
                ));
            }
        }
    }
}

/// 供图鉴下载与软件更新校验复用的原生 GET（支持受控 HTTPS 跳转与代理自动回退）。
pub(crate) fn fetch_get(
    url: &str,
    max_bytes: u64,
    timeout_secs: u64,
    user_agent: &str,
    allow_https_redirects: bool,
    service: &str,
) -> Result<Vec<u8>, String> {
    let mut current = url.to_owned();
    for _ in 0..=5 {
        let target = current.clone();
        let (status, location, body) =
            with_proxy_fallback(&target, service, network::Route::Direct, |route| {
                send_raw(&target, "GET", max_bytes, timeout_secs, user_agent, route)
            })?;
        if allow_https_redirects
            && matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some(next) = location
        {
            if !next.starts_with("https://") {
                return Err(format!("连接{service}失败：拒绝不安全的非 HTTPS 跳转"));
            }
            current = next;
            continue;
        }
        if (200..300).contains(&status) {
            return Ok(body);
        }
        return Err(match status {
            403 => {
                format!("连接{service}失败：访问被拒绝（HTTP 403），请切换直连或更换代理节点后重试")
            }
            404 => format!("连接{service}失败：目标资源不存在或暂未发布（HTTP 404）"),
            407 => format!(
                "连接{service}失败：当前代理需要身份认证（HTTP 407），请关闭代理认证或切换本地代理"
            ),
            429 => format!("连接{service}失败：请求过于频繁（HTTP 429），请稍后再试"),
            500..=599 => {
                format!("连接{service}失败：远端服务暂时繁忙（HTTP {status}），请稍后重试")
            }
            _ => format!("连接{service}失败：服务端返回异常状态（HTTP {status}）"),
        });
    }
    Err(format!("连接{service}失败：重定向次数过多"))
}

/// 供软件更新检查复用的原生 HEAD（仅提取 `Location` 响应头，不跟随跳转）。
pub(crate) fn head_location(
    url: &str,
    timeout_secs: u64,
    user_agent: &str,
    service: &str,
) -> Result<Option<String>, String> {
    let (_, location, _) = with_proxy_fallback(url, service, network::Route::Direct, |route| {
        send_raw(url, "HEAD", 0, timeout_secs, user_agent, route)
    })?;
    Ok(location)
}

fn send_post_bytes(
    url: &str,
    content_type: &str,
    payload: &[u8],
    max_response_bytes: u64,
    timeout_secs: u64,
    route: &network::Route,
) -> Result<(u16, Vec<u8>), WinHttpError> {
    let parsed = parse_url(url, "").map_err(|f| WinHttpError {
        code: 0,
        unsent: true,
        message: Some(f.render()),
    })?;
    let proxy = winhttp_proxy_for_route(route).map_err(|()| WinHttpError {
        code: 0,
        unsent: true,
        message: Some(
            "原生通道不支持当前代理格式（包括 HTTPS、SOCKS 代理），请检查系统 curl 或切换代理"
                .into(),
        ),
    })?;

    let agent = wide("E7-Loom/0.2");
    let proxy_wide = proxy.as_deref().map(wide);
    let (access_type, proxy_ptr) = match &proxy_wide {
        Some(value) => (WINHTTP_ACCESS_TYPE_NAMED_PROXY, value.as_ptr()),
        None => (WINHTTP_ACCESS_TYPE_NO_PROXY, std::ptr::null()),
    };
    let session = Handle::new(unsafe {
        WinHttpOpen(agent.as_ptr(), access_type, proxy_ptr, std::ptr::null(), 0)
    })
    .map_err(|code| WinHttpError {
        code,
        unsent: true,
        message: None,
    })?;
    let timeout_ms = (timeout_secs.min(600) as i32) * 1000;
    unsafe {
        WinHttpSetTimeouts(session.0, 10_000, 10_000, timeout_ms, timeout_ms);
    }
    let host_wide = wide(parsed.host);
    let connection =
        Handle::new(unsafe { WinHttpConnect(session.0, host_wide.as_ptr(), parsed.port, 0) })
            .map_err(|code| WinHttpError {
                code,
                unsent: true,
                message: None,
            })?;
    let verb_wide = wide("POST");
    let target_wide = wide(&parsed.target);
    let flags = if parsed.secure {
        WINHTTP_FLAG_SECURE
    } else {
        0
    };
    let req = Handle::new(unsafe {
        WinHttpOpenRequest(
            connection.0,
            verb_wide.as_ptr(),
            target_wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
        )
    })
    .map_err(|code| WinHttpError {
        code,
        unsent: true,
        message: None,
    })?;
    secure_request(&req)?;
    let headers = wide(&format!(
        "Accept: application/json\r\nContent-Type: {content_type}\r\n"
    ));
    let headers_len = headers.len().saturating_sub(1) as u32;
    let body_len = u32::try_from(payload.len()).map_err(|_| WinHttpError {
        code: 0,
        unsent: true,
        message: Some("上传文件过大".into()),
    })?;
    let body_ptr = if payload.is_empty() {
        std::ptr::null()
    } else {
        payload.as_ptr().cast()
    };
    if unsafe {
        WinHttpSendRequest(
            req.0,
            headers.as_ptr(),
            headers_len,
            body_ptr,
            body_len,
            body_len,
            0,
        )
    } == 0
    {
        return Err(WinHttpError::send_failed(unsafe { GetLastError() }));
    }
    if unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) } == 0 {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: false,
            message: None,
        });
    }
    let mut status_code: u32 = 0;
    let mut status_size = std::mem::size_of::<u32>() as u32;
    if unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut status_code as *mut u32).cast(),
            &mut status_size,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: false,
            message: None,
        });
    }
    let mut expected_len: u64 = 0;
    let mut expected_len_size = std::mem::size_of::<u64>() as u32;
    let has_content_length = unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
            std::ptr::null(),
            (&mut expected_len as *mut u64).cast(),
            &mut expected_len_size,
            std::ptr::null_mut(),
        )
    } != 0;
    if has_content_length && expected_len > max_response_bytes {
        return Err(WinHttpError {
            code: 0,
            unsent: false,
            message: Some("云端返回内容过大，已中止解析".into()),
        });
    }
    let mut body = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let mut available: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(req.0, &mut available) } == 0 {
            return Err(WinHttpError {
                code: unsafe { GetLastError() },
                unsent: false,
                message: None,
            });
        }
        if available == 0 {
            break;
        }
        let to_read = (available as usize).min(chunk.len()) as u32;
        let mut read: u32 = 0;
        if unsafe { WinHttpReadData(req.0, chunk.as_mut_ptr().cast(), to_read, &mut read) } == 0 {
            return Err(WinHttpError {
                code: unsafe { GetLastError() },
                unsent: false,
                message: None,
            });
        }
        if read == 0 {
            break;
        }
        if (body.len() as u64).saturating_add(u64::from(read)) > max_response_bytes {
            return Err(WinHttpError {
                code: 0,
                unsent: false,
                message: Some("云端返回内容过大，已中止解析".into()),
            });
        }
        body.extend_from_slice(&chunk[..read as usize]);
    }
    if has_content_length && status_code != 204 && body.len() as u64 != expected_len {
        return Err(WinHttpError {
            code: 12030,
            unsent: false,
            message: None,
        });
    }
    Ok((status_code as u16, body))
}

/// 供抓包上传解析复用的原生 `multipart/form-data` 上传。
#[allow(clippy::too_many_arguments)]
pub(crate) fn post_multipart(
    url: &str,
    fields: &[(&str, String)],
    file_field: &str,
    file_name: &str,
    file_content_type: &str,
    file_bytes: &[u8],
    max_response_bytes: u64,
    timeout_secs: u64,
    service: &str,
) -> Result<Vec<u8>, String> {
    let boundary = format!("----E7LoomBoundary{:x}", std::process::id());
    let mut body = Vec::with_capacity(file_bytes.len() + 2048);
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    let safe_name = file_name.replace(['"', '\r', '\n'], "_");
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"{file_field}\"; filename=\"{safe_name}\"\r\n\
             Content-Type: {file_content_type}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(file_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let content_type = format!("multipart/form-data; boundary={boundary}");
    let (status, resp) = with_proxy_fallback(url, service, network::Route::Direct, |route| {
        send_post_bytes(
            url,
            &content_type,
            &body,
            max_response_bytes,
            timeout_secs,
            route,
        )
    })?;
    if (200..300).contains(&status) {
        return Ok(resp);
    }
    Err(match status {
        403 => format!("连接{service}失败：请求被拒绝（HTTP 403），请切换直连或更换代理节点后重试"),
        407 => format!(
            "连接{service}失败：当前代理需要身份认证（HTTP 407），请关闭代理认证或切换本地代理"
        ),
        413 => format!(
            "连接{service}失败：上传抓包体积超出服务端限制（HTTP 413），请缩短抓包时长后重试"
        ),
        429 => format!("连接{service}失败：上传过于频繁（HTTP 429），请稍后再试"),
        500..=599 => format!("连接{service}失败：解析服务暂时繁忙（HTTP {status}），请稍后重试"),
        _ => format!("连接{service}失败：服务端返回异常状态（HTTP {status}）"),
    })
}

pub(crate) enum StreamOutcome {
    Done,
    Cancelled,
    RangeError,
}

// 请求的是开放区间 bytes=N-，响应必须从 N 连续返回到文件末尾。
fn resumed_total(range: &str, offset: u64, length: Option<u64>) -> Option<u64> {
    let (span, total) = range.strip_prefix("bytes ")?.split_once('/')?;
    let (start, end) = span.split_once('-')?;
    let total = total.parse::<u64>().ok()?;
    (offset > 0
        && start.parse::<u64>().ok()? == offset
        && total > offset
        && end.parse::<u64>().ok()? == total - 1
        && length.is_none_or(|n| n == total - offset))
    .then_some(total)
}

fn stream_once(
    url: &str,
    dest: &std::path::Path,
    max_bytes: u64,
    deadline: std::time::Instant,
    user_agent: &str,
    route: &network::Route,
    on_progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(u16, Option<String>, StreamOutcome), WinHttpError> {
    use std::io::Write;
    let parsed = parse_url(url, "").map_err(|f| WinHttpError {
        code: 0,
        unsent: true,
        message: Some(f.render()),
    })?;
    let proxy = winhttp_proxy_for_route(route).map_err(|()| WinHttpError {
        code: 0,
        unsent: true,
        message: Some(
            "原生通道不支持当前代理格式（包括 HTTPS、SOCKS 代理），请检查系统 curl 或切换代理"
                .into(),
        ),
    })?;
    let agent = wide(user_agent);
    let proxy_wide = proxy.as_deref().map(wide);
    let (access_type, proxy_ptr) = match &proxy_wide {
        Some(value) => (WINHTTP_ACCESS_TYPE_NAMED_PROXY, value.as_ptr()),
        None => (WINHTTP_ACCESS_TYPE_NO_PROXY, std::ptr::null()),
    };
    let session = Handle::new(unsafe {
        WinHttpOpen(agent.as_ptr(), access_type, proxy_ptr, std::ptr::null(), 0)
    })
    .map_err(|code| WinHttpError {
        code,
        unsent: true,
        message: None,
    })?;
    // 同步 API 各阶段限制阻塞时间，整体期限跨跳转和代理共用。
    if unsafe { WinHttpSetTimeouts(session.0, 3000, 3000, 3000, 3000) } == 0 {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: true,
            message: None,
        });
    }
    let host_wide = wide(parsed.host);
    let connection =
        Handle::new(unsafe { WinHttpConnect(session.0, host_wide.as_ptr(), parsed.port, 0) })
            .map_err(|code| WinHttpError {
                code,
                unsent: true,
                message: None,
            })?;
    let verb_wide = wide("GET");
    let target_wide = wide(&parsed.target);
    let flags = if parsed.secure {
        WINHTTP_FLAG_SECURE
    } else {
        0
    };
    let req = Handle::new(unsafe {
        WinHttpOpenRequest(
            connection.0,
            verb_wide.as_ptr(),
            target_wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
        )
    })
    .map_err(|code| WinHttpError {
        code,
        unsent: true,
        message: None,
    })?;
    secure_request(&req)?;
    let offset = dest.metadata().map(|m| m.len()).unwrap_or(0);
    if !on_progress(offset, 0) {
        return Ok((0, None, StreamOutcome::Cancelled));
    }
    let range = (offset > 0).then(|| wide(&format!("Range: bytes={offset}-\r\n")));
    let (headers, len) = range.as_ref().map_or((std::ptr::null(), 0), |v| {
        (v.as_ptr(), (v.len() - 1) as u32)
    });
    if unsafe { WinHttpSendRequest(req.0, headers, len, std::ptr::null(), 0, 0, 0) } == 0 {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: true,
            message: None,
        });
    }
    if !on_progress(offset, 0) {
        return Ok((0, None, StreamOutcome::Cancelled));
    }
    if unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) } == 0 {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: false,
            message: None,
        });
    }
    let mut status_code: u32 = 0;
    let mut status_size = std::mem::size_of::<u32>() as u32;
    if unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut status_code as *mut u32).cast(),
            &mut status_size,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(WinHttpError {
            code: unsafe { GetLastError() },
            unsent: false,
            message: None,
        });
    }
    let location = query_header(req.0, WINHTTP_QUERY_LOCATION);
    if status_code == 416 && offset > 0 {
        return Ok((416, None, StreamOutcome::RangeError));
    }
    if !(200..300).contains(&status_code) {
        return Ok((status_code as u16, location, StreamOutcome::Done));
    }
    let mut total: u64 = 0;
    let mut total_size = std::mem::size_of::<u64>() as u32;
    let has_len = unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
            std::ptr::null(),
            (&mut total as *mut u64).cast(),
            &mut total_size,
            std::ptr::null_mut(),
        )
    } != 0;
    let append = status_code == 206;
    if append {
        total = query_header(req.0, WINHTTP_QUERY_CONTENT_RANGE)
            .and_then(|v| resumed_total(&v, offset, has_len.then_some(total)))
            .ok_or_else(|| WinHttpError {
                code: 0,
                unsent: false,
                message: Some("续传响应区间不匹配，已保留原进度".into()),
            })?;
    } else if status_code != 200 {
        return Err(WinHttpError {
            code: 0,
            unsent: false,
            message: Some("安装包响应状态异常".into()),
        });
    }
    let has_len = has_len || append;
    if has_len && total > max_bytes {
        return Err(WinHttpError {
            code: 0,
            unsent: false,
            message: Some("安装包体积超过安全上限".into()),
        });
    }
    let mut downloaded = if append { offset } else { 0 };
    if !on_progress(downloaded, total) {
        return Ok((status_code as u16, None, StreamOutcome::Cancelled));
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .append(append)
        .create(!append)
        .truncate(!append)
        .open(dest)
        .map_err(|_| WinHttpError {
            code: 0,
            unsent: false,
            message: Some("无法创建临时下载文件，请检查磁盘权限或杀毒软件拦截".into()),
        })?;
    if append && !file.metadata().is_ok_and(|m| m.len() == offset) {
        return Err(WinHttpError {
            code: 0,
            unsent: false,
            message: Some("下载缓存已变化，请重试".into()),
        });
    }
    let mut checkpoint = (std::time::Instant::now(), downloaded);
    let mut chunk = [0u8; 64 * 1024];
    loop {
        if !on_progress(downloaded, if has_len { total } else { 0 }) {
            return Ok((status_code as u16, location, StreamOutcome::Cancelled));
        }
        let elapsed = checkpoint.0.elapsed();
        if std::time::Instant::now() >= deadline
            || (elapsed.as_secs() >= 15 && downloaded - checkpoint.1 < 10240 * elapsed.as_secs())
        {
            return Err(WinHttpError {
                code: 12002,
                unsent: false,
                message: None,
            });
        }
        if elapsed.as_secs() >= 15 {
            checkpoint = (std::time::Instant::now(), downloaded);
        }
        let to_read = chunk.len() as u32;
        let mut read: u32 = 0;
        if unsafe { WinHttpReadData(req.0, chunk.as_mut_ptr().cast(), to_read, &mut read) } == 0 {
            return Err(WinHttpError {
                code: unsafe { GetLastError() },
                unsent: false,
                message: None,
            });
        }
        if read == 0 {
            break;
        }
        downloaded = downloaded.saturating_add(u64::from(read));
        if downloaded > max_bytes || (has_len && downloaded > total) {
            return Err(WinHttpError {
                code: 0,
                unsent: false,
                message: Some("安装包体积超过安全上限".into()),
            });
        }
        file.write_all(&chunk[..read as usize])
            .map_err(|_| WinHttpError {
                code: 0,
                unsent: false,
                message: Some("写入下载文件失败，请检查磁盘剩余空间".into()),
            })?;
    }
    if has_len && downloaded != total {
        return Err(WinHttpError {
            code: 12030,
            unsent: false,
            message: None,
        });
    }
    if !on_progress(downloaded, if has_len { total } else { downloaded }) {
        return Ok((status_code as u16, location, StreamOutcome::Cancelled));
    }
    Ok((status_code as u16, location, StreamOutcome::Done))
}

/// 供软件更新安装包下载复用的流式原生下载（支持严格 HTTPS 跳转、代理回退、进度回调与取消）。
pub(crate) fn download_to_file(
    url: &str,
    dest: &std::path::Path,
    max_bytes: u64,
    timeout_secs: u64,
    user_agent: &str,
    service: &str,
    mut on_progress: impl FnMut(u64, u64) -> bool,
) -> Result<StreamOutcome, String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    let mut current = url.to_owned();
    for _ in 0..=5 {
        let target = current.clone();
        let (status, location, outcome) =
            with_proxy_fallback(&target, service, network::Route::Direct, |route| {
                stream_once(
                    &target,
                    dest,
                    max_bytes,
                    deadline,
                    user_agent,
                    route,
                    &mut on_progress,
                )
            })?;
        if !matches!(outcome, StreamOutcome::Done) {
            return Ok(outcome);
        }
        if matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some(next) = location
        {
            if !next.starts_with("https://") {
                return Err(format!("连接{service}失败：拒绝不安全的非 HTTPS 跳转"));
            }
            current = next;
            continue;
        }
        if (200..300).contains(&status) {
            return Ok(StreamOutcome::Done);
        }
        return Err(match status {
            403 => format!("连接{service}失败：下载被拒绝（HTTP 403），请切换直连或更换代理节点"),
            404 => format!("连接{service}失败：安装包暂不可用（HTTP 404），请稍后再试"),
            407 => format!(
                "连接{service}失败：当前代理需要身份认证（HTTP 407），请关闭代理认证或切换本地代理"
            ),
            429 => format!("连接{service}失败：下载请求过于频繁（HTTP 429），请稍后再试"),
            500..=599 => {
                format!("连接{service}失败：下载服务器暂时繁忙（HTTP {status}），请稍后重试")
            }
            _ => format!("连接{service}失败：服务端返回异常状态（HTTP {status}）"),
        });
    }
    Err(format!("连接{service}失败：重定向次数过多"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_proxy_and_post_retries() {
        assert_eq!(
            normalize_winhttp_proxy("http://localhost:8080/").as_deref(),
            Some("localhost:8080")
        );
        for url in ["https://localhost:443", "socks5h://localhost:1080"] {
            assert!(normalize_winhttp_proxy(url).is_none());
        }
        assert!(!WinHttpError::send_failed(12002).can_switch());
        assert!(WinHttpError::send_failed(12007).can_switch());
    }
    #[test]
    fn only_append_matching_range() {
        assert_eq!(resumed_total("bytes 30-99/100", 30, Some(70)), Some(100));
        for r in [
            "bytes 0-99/100",
            "bytes 30-98/100",
            "bytes 30-99/*",
            "bytes 30-99/0",
        ] {
            assert_eq!(resumed_total(r, 30, None), None);
        }
        assert_eq!(resumed_total("bytes 30-99/100", 30, Some(69)), None);
    }
}
