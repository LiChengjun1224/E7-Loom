//! 百里网络策略。仅直连尚未发出 HTTP 请求时允许切换一次线路。
use super::Failure;
use std::process::Command;

pub(crate) enum Route {
    Direct,
    Environment,
    Windows(String),
}

impl Route {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Direct => "直连",
            Self::Environment => "环境代理",
            Self::Windows(_) => "系统代理",
        }
    }

    pub(crate) fn configure(&self, command: &mut Command) {
        match self {
            Self::Direct => {
                command.args(["--noproxy", "*"]);
            }
            Self::Environment => {} // 由 curl 读取代理，含密码的地址不写入命令行。
            Self::Windows(address) => {
                command.arg("--proxy").arg(address);
            }
        }
    }
}

pub(super) fn proxy() -> Option<Route> {
    proxy_for_url(super::API_BASE)
}

/// 按目标 URL 解析可用代理（优先环境变量，其次 Windows 系统代理），自动跳过回环与排除列表。
pub(crate) fn proxy_for_url(url: &str) -> Option<Route> {
    let env = |key: &str| std::env::var(key).unwrap_or_default();
    let authority = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?
        .split(['/', '?', '#'])
        .next()?;
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    }
    .to_ascii_lowercase();
    if host.is_empty() || matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1") {
        return None;
    }
    if bypass(&host, &env("no_proxy")) || bypass(&host, &env("NO_PROXY")) {
        return None;
    }
    if ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"]
        .iter()
        .any(|key| !env(key).trim().is_empty())
    {
        return Some(Route::Environment);
    }
    #[cfg(windows)]
    {
        if setting("ProxyEnable")?.as_str() != "0x1"
            || bypass(&host, &setting("ProxyOverride").unwrap_or_default())
        {
            return None;
        }
        https_proxy(&setting("ProxyServer")?).map(Route::Windows)
    }
    #[cfg(not(windows))]
    None
}

fn bypass(host: &str, rules: &str) -> bool {
    rules.split([',', ';']).any(|rule| {
        let rule = rule.trim().to_ascii_lowercase();
        if rule.is_empty() {
            return false;
        }
        if rule == "<local>" {
            return !host.contains('.');
        }
        let suffix = rule.trim_start_matches("*.").trim_start_matches('.');
        rule == "*"
            || host == suffix
            || host
                .strip_suffix(suffix)
                .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

#[cfg(windows)]
fn setting(key: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let reg = std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/reg.exe");
    let result = Command::new(reg)
        .creation_flags(0x08000000)
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            "/v",
            key,
        ])
        .output()
        .ok()?;
    if !result.status.success() {
        return None;
    }
    String::from_utf8_lossy(&result.stdout)
        .lines()
        .find_map(|line| {
            let mut fields = line.split_whitespace();
            if !fields.next()?.eq_ignore_ascii_case(key) {
                return None;
            }
            fields.next()?;
            Some(fields.collect::<Vec<_>>().join(" "))
        })
}

#[cfg(any(windows, test))]
fn https_proxy(spec: &str) -> Option<String> {
    let (address, is_socks) = if spec.contains('=') {
        let mut https = None;
        let mut socks = None;
        for (protocol, value) in spec.split(';').filter_map(|pair| pair.split_once('=')) {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            if protocol.trim().eq_ignore_ascii_case("https") {
                https = Some(value);
            } else if protocol.trim().eq_ignore_ascii_case("socks") {
                socks = Some(value);
            }
        }
        if let Some(addr) = https {
            (addr, false)
        } else {
            (socks?, true)
        }
    } else {
        (spec.trim(), false)
    };
    if address.is_empty()
        || address.contains(['@', ';', '?', '#'])
        || address.chars().any(char::is_whitespace)
    {
        return None;
    }
    if is_socks && !address.contains("://") {
        Some(format!("socks5h://{address}"))
    } else {
        Some(address.to_owned())
    }
}

pub(super) fn timeout(path: &str) -> &'static str {
    match path.split('?').next().unwrap_or_default() {
        "/auth/send-code" => "20",
        "/auth/login-email" => "25",
        "/sync/snapshot" => "60",
        _ => "30",
    }
}

// 只有最后一行是 curl 元数据，响应正文不能决定是否重发。
pub(super) const TRAILER: &str =
    "\n%{http_code} %{size_request} %{time_appconnect} %{time_connect}";

pub(super) struct Transfer<'a> {
    pub body: &'a str,
    pub status: u16,
    pub exit: Option<i32>,
    unsent: bool,
    tcp_connected: bool,
}

impl<'a> Transfer<'a> {
    pub(super) fn parse(stdout: &'a str, exit: Option<i32>) -> Self {
        let (body, trailer) = stdout.rsplit_once('\n').unwrap_or((stdout, ""));
        let mut fields = trailer.split_whitespace();
        let http = fields.next();
        let sent = fields.next();
        let appconnect = fields.next().and_then(|v| v.parse::<f64>().ok());
        let connect = fields.next().and_then(|v| v.parse::<f64>().ok());
        let valid_tail = fields.next().is_none();
        let unsent = body.is_empty()
            && http == Some("000")
            && sent == Some("0")
            && appconnect == Some(0.0)
            && valid_tail;
        let tcp_connected = connect.is_some_and(|v| v > 0.0);
        Self {
            body,
            status: http.and_then(|v| v.parse().ok()).unwrap_or(0),
            exit,
            unsent,
            tcp_connected,
        }
    }

    pub(super) fn can_switch(&self) -> bool {
        self.unsent && matches!(self.exit, Some(6 | 7 | 28 | 35))
    }

    /// TCP 已连通但 TLS 握手阶段仍失败/超时（常见于 Schannel 在线 CRL 被黑洞或校验失败）时，
    /// 尚未发送任何 HTTP 请求，可安全降级为 --ssl-no-revoke 重试一次。
    pub(super) fn can_retry_without_revoke(&self) -> bool {
        self.unsent && (self.exit == Some(35) || (self.exit == Some(28) && self.tcp_connected))
    }

    pub(super) fn error(&self, path: &str, route: &Route) -> Failure {
        let reason = match self.exit {
            Some(5) => "无法解析代理地址，请检查代理设置",
            Some(6) => "无法解析百里域名，请检查 DNS",
            Some(7) => "连接失败，请检查网络或代理设置",
            Some(28) if self.unsent => "建立连接超时，请检查网络或代理设置",
            Some(28) => "等待百里响应超时",
            Some(35) => "TLS 握手失败，请检查网络或代理设置",
            Some(58 | 60 | 77 | 83 | 90 | 91) => "证书验证失败，请检查系统时间和证书",
            Some(18 | 52 | 55 | 56) => "连接中断，未收到完整响应",
            Some(97) => "代理握手失败，请检查代理设置",
            _ => "网络请求失败",
        };
        let hint = if path == "/auth/send-code"
            && !self.unsent
            && matches!(self.exit, Some(18 | 28 | 52 | 55 | 56))
        {
            "，验证码可能已发送，请先查收邮箱"
        } else {
            ""
        };
        Failure::local(format!(
            "{reason}{hint}（{}，curl {}）",
            route.label(),
            self.exit.unwrap_or(-1)
        ))
    }
}

// 只保留最近 16 次请求的摘要，随用户主动导出的诊断包写出。
static RECENT: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

pub(super) fn record(
    path: &str,
    route: &Route,
    elapsed: std::time::Duration,
    reply: &Transfer<'_>,
) {
    let operation = match path.split('?').next().unwrap_or_default() {
        "/auth/send-code" => "验证码",
        "/auth/login-email" => "登录",
        "/auth/logout" => "退出",
        "/auth/refresh" => "续期",
        "/sync/account" => "帐号",
        "/sync/snapshot" => "快照",
        _ => "其他",
    };
    let entry = format!(
        "{operation} {} {}ms curl={} HTTP={}",
        route.label(),
        elapsed.as_millis(),
        reply.exit.unwrap_or(-1),
        reply.status
    );
    if let Ok(mut recent) = RECENT.lock() {
        if recent.len() >= 16 {
            recent.pop_front();
        }
        recent.push_back(entry);
    }
}

pub(crate) fn recent_requests() -> Vec<String> {
    RECENT
        .lock()
        .map(|recent| recent.iter().cloned().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_switch_before_tls_and_request() {
        for exit in [6, 7, 28, 35] {
            assert!(Transfer::parse("\n000 0 0.000000", Some(exit)).can_switch());
        }
        for data in [
            "",
            "\n000",
            "\n000 0 0.1",
            "\n000 125 0.000000",
            "\n429 0 0.000000",
            "partial\n000 0 0.000000",
        ] {
            assert!(!Transfer::parse(data, Some(28)).can_switch());
        }
        for exit in [0, 18, 56, 60, 77] {
            assert!(!Transfer::parse("\n000 0 0.000000", Some(exit)).can_switch());
        }
        assert!(Transfer::parse("\n000 0 0.000000 0.030000", Some(35)).can_retry_without_revoke());
        assert!(Transfer::parse("\n000 0 0.000000 0.030000", Some(28)).can_retry_without_revoke());
        assert!(!Transfer::parse("\n000 0 0.000000 0.000000", Some(28)).can_retry_without_revoke());
        assert!(!Transfer::parse("\n000 0 0.150000 0.030000", Some(28)).can_retry_without_revoke());
        assert!(!Transfer::parse("\n000 0 0.000000 0.030000", Some(7)).can_retry_without_revoke());
    }

    #[test]
    fn proxy_selection_and_exclusions() {
        assert_eq!(
            https_proxy("http=a:80;https=b:8080").as_deref(),
            Some("b:8080")
        );
        assert_eq!(
            https_proxy("127.0.0.1:7890").as_deref(),
            Some("127.0.0.1:7890")
        );
        assert!(https_proxy("http=a:80").is_none());
        assert_eq!(
            https_proxy("socks=127.0.0.1:10808").as_deref(),
            Some("socks5h://127.0.0.1:10808")
        );
        assert_eq!(
            https_proxy("http=a:80;socks=127.0.0.1:10808").as_deref(),
            Some("socks5h://127.0.0.1:10808")
        );
        assert!(https_proxy("http://user:password@localhost:80").is_none());
        assert!(bypass("e7bot.top", "<local>;*.e7bot.top"));
        assert!(bypass("intranet", "<local>"));
        assert!(!bypass("e7bot.top", "<local>"));
        assert!(proxy_for_url("http://127.0.0.1:8080/test").is_none());
        assert!(proxy_for_url("https://localhost:8443/test").is_none());
        assert!(bypass("e7bot.top", "localhost,.E7BOT.TOP"));
        assert!(!bypass("e7bot.top", "not-e7bot.top;localhost"));
    }

    #[test]
    fn post_timeout_warns_without_exposing_body_or_proxy() {
        let transfer = Transfer::parse("private\n000 121 0.1", Some(28));
        let message = transfer
            .error("/auth/send-code", &Route::Windows("private".into()))
            .render();
        assert!(message.contains("请先查收邮箱"));
        assert!(!message.contains("private"));
        assert_eq!(timeout("/sync/snapshot?syncGeneration=123"), "60");
    }
}
