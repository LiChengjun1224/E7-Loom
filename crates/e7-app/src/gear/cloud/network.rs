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
                // 同时清除子进程继承的代理环境变量，避免畸形变量在 libcurl 初始化时触发 curl 43。
                for key in [
                    "http_proxy",
                    "https_proxy",
                    "all_proxy",
                    "HTTP_PROXY",
                    "HTTPS_PROXY",
                    "ALL_PROXY",
                ] {
                    command.env_remove(key);
                }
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
pub(crate) const TRAILER: &str =
    "\n%{http_code} %{size_request} %{time_appconnect} %{time_connect}";

pub(super) struct Transfer<'a> {
    pub body: &'a str,
    pub status: u16,
    pub exit: Option<i32>,
    unsent: bool,
    tcp_connected: bool,
    empty_output: bool,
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
            empty_output: stdout.is_empty(),
        }
    }

    pub(super) fn can_switch(&self) -> bool {
        self.unsent && matches!(self.exit, Some(6 | 7 | 28 | 35 | 56 | 60 | 77))
    }

    /// TCP 已连通但 TLS 握手阶段仍失败/超时（常见于 Schannel 在线 CRL 被黑洞或校验失败）时，
    /// 尚未发送任何 HTTP 请求，可安全降级为 --ssl-no-revoke 重试一次。
    pub(super) fn can_retry_without_revoke(&self) -> bool {
        self.unsent && (self.exit == Some(35) || (self.exit == Some(28) && self.tcp_connected))
    }

    /// 系统 curl 自身异常（初始化失败/特性缺失/curl 43 参数异常/未知选项）且尚未收到响应数据时，
    /// 可安全回退到原生 WinHTTP 通道，不会造成重复发包。
    pub(super) fn can_fallback_transport(&self) -> bool {
        matches!(self.exit, Some(2 | 4 | 43 | 48)) && (self.unsent || self.empty_output)
    }

    /// 即使降级吊销检查后，curl 仍因 TLS/证书链错误在发包前失败（例如外部 CA 路径污染或 Schannel 异常），
    /// 也可回退一次系统原生 WinHTTP（保持严格证书校验）。
    pub(super) fn can_fallback_after_tls_failure(&self) -> bool {
        self.unsent && matches!(self.exit, Some(35 | 60 | 77))
    }

    pub(super) fn error(&self, path: &str, route: &Route) -> Failure {
        let base = describe_curl_error(self.exit, route, self.unsent, "百里云端");
        if path == "/auth/send-code"
            && !self.unsent
            && matches!(self.exit, Some(18 | 28 | 52 | 55 | 56))
        {
            Failure::local(format!("验证码可能已发送，请先查收邮箱；{base}"))
        } else {
            Failure::local(base)
        }
    }
}

/// 将 curl 退出码与当前线路转换为面向用户的中文诊断与可执行建议。
pub(crate) fn describe_curl_error(
    exit: Option<i32>,
    route: &Route,
    unsent: bool,
    service: &str,
) -> String {
    let via_proxy = !matches!(route, Route::Direct);
    let advice = match exit {
        Some(2 | 4 | 43 | 48) => {
            "系统 curl 组件异常或版本不兼容，建议更新 Windows 系统补丁，或检查环境变量 PATH 中是否存在旧版/冲突的 curl"
        }
        Some(3) => {
            if via_proxy {
                "代理地址格式无效，请检查 Windows 系统代理或环境变量中的代理配置"
            } else {
                "请求地址格式异常，请稍后重试"
            }
        }
        Some(5) => "无法解析代理地址，请检查代理软件配置或关闭 Windows 系统代理后重试",
        Some(6) => {
            if via_proxy {
                "无法解析域名，请检查代理软件是否正常运行、节点是否可用，或尝试关闭代理直连"
            } else {
                "无法解析域名，请检查网络是否断开、尝试更换 DNS（如 223.5.5.5），或检查代理分流规则"
            }
        }
        Some(7) => {
            if via_proxy {
                "无法连接本地代理，请确认代理软件（如 Clash/v2rayN）已启动，或在 Windows 设置中关闭残留的系统代理"
            } else {
                "连接服务器失败，请检查网络连接、防火墙是否拦截本程序，或开启/切换代理后重试"
            }
        }
        Some(22) => "服务器拒绝了本次请求或接口暂不可用，请稍后重试",
        Some(23) => "本地磁盘写入失败，请检查磁盘空间或关闭杀毒软件拦截后重试",
        Some(28) if unsent => {
            if via_proxy {
                "通过代理连接超时，请更换代理节点、确认代理软件正常运行，或尝试关闭代理直连"
            } else {
                "连接服务器超时，请检查网络状况、关闭异常 TUN/加速器分流，或开启代理后重试"
            }
        }
        Some(28) => "等待服务器响应超时（网络延迟较高或服务端繁忙），请稍后重试",
        Some(35) => {
            "TLS 加密握手失败，请切换网络或代理节点；若开启了杀毒软件的 HTTPS 流量扫描，可尝试临时关闭后重试"
        }
        Some(58 | 60 | 77 | 83 | 90 | 91) => {
            "安全证书验证失败（常见于系统时间不准、校园网/公共 Wi-Fi 未认证或杀毒软件 HTTPS 拦截），请先核对系统时间并在浏览器打开网页确认网络正常"
        }
        Some(18 | 52 | 55 | 56) => {
            if via_proxy {
                "代理连接中途断开，请更换稳定节点或切换直连后重试"
            } else {
                "网络连接中途断开，常见于网络波动、运营商干扰或安全软件拦截，请稍后重试或切换代理"
            }
        }
        Some(63) => "服务器返回的数据体积超过安全上限，已中止接收",
        Some(97) => "代理握手失败，请检查代理协议（HTTP/SOCKS）配置是否正确，或重启代理软件后重试",
        _ => "网络请求失败，请检查网络连接或代理设置后重试",
    };
    format!(
        "连接{service}失败：{advice}（{}，curl {}）",
        route.label(),
        exit.unwrap_or(-1)
    )
}

// 只保留最近 16 次请求的摘要，随用户主动导出的诊断包写出。
static RECENT: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

fn operation_label(path: &str) -> &'static str {
    match path.split('?').next().unwrap_or_default() {
        "/auth/send-code" => "验证码",
        "/auth/login-email" => "登录",
        "/auth/logout" => "退出",
        "/auth/refresh" => "续期",
        "/sync/account" => "帐号",
        "/sync/snapshot" => "快照",
        _ => "其他",
    }
}

fn push_recent(entry: String) {
    if let Ok(mut recent) = RECENT.lock() {
        if recent.len() >= 16 {
            recent.pop_front();
        }
        recent.push_back(entry);
    }
}

pub(super) fn record(
    path: &str,
    route: &Route,
    elapsed: std::time::Duration,
    reply: &Transfer<'_>,
) {
    // 诊断包只保留结构化状态，curl 的原始错误可能包含本机路径和代理地址。
    let operation = operation_label(path);
    let entry = format!(
        "{operation} {} {}ms curl={} HTTP={}",
        route.label(),
        elapsed.as_millis(),
        reply.exit.unwrap_or(-1),
        reply.status
    );
    push_recent(entry);
}

#[cfg(windows)]
pub(super) fn record_winhttp(
    path: &str,
    route: &Route,
    elapsed: std::time::Duration,
    status: u16,
    error_code: u32,
) {
    let operation = operation_label(path);
    let entry = format!(
        "{operation} WinHTTP{} {}ms err={} HTTP={}",
        route.label(),
        elapsed.as_millis(),
        error_code,
        status
    );
    push_recent(entry);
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
    fn sent_or_ambiguous_metadata_never_replays_post() {
        for raw in [
            "\n000 180 0.120000 0.030000",
            "\n000 0 0.12 0.03",
            "\n000",
            "partial\n000 0 0 0",
        ] {
            for code in [2, 4, 43, 48, 56, 28, 35] {
                let reply = Transfer::parse(raw, Some(code));
                assert!(
                    !reply.can_fallback_transport()
                        && !reply.can_switch()
                        && !reply.can_retry_without_revoke()
                );
            }
        }
    }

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
        for exit in [0, 18, 22, 52] {
            assert!(!Transfer::parse("\n000 0 0.000000 0.000000", Some(exit)).can_switch());
        }
        for exit in [6, 7, 28, 35, 56, 60, 77] {
            assert!(Transfer::parse("\n000 0 0.000000 0.000000", Some(exit)).can_switch());
        }
        for exit in [2, 4, 43, 48] {
            assert!(Transfer::parse("", Some(exit)).can_fallback_transport());
        }
        assert!(
            Transfer::parse("\n000 0 0.000000 0.030000", Some(35)).can_fallback_after_tls_failure()
        );
        assert!(
            Transfer::parse("\n000 0 0.000000 0.030000", Some(60)).can_fallback_after_tls_failure()
        );
        assert!(
            describe_curl_error(
                Some(7),
                &Route::Windows("127.0.0.1:7890".into()),
                true,
                "百里云端"
            )
            .contains("残留的系统代理")
        );
        assert!(
            describe_curl_error(Some(60), &Route::Direct, true, "百里云端").contains("系统时间")
        );
        assert!(Transfer::parse("\n000 0 0.000000 0.030000", Some(35)).can_retry_without_revoke());
        assert!(Transfer::parse("\n000 0 0.000000 0.030000", Some(28)).can_retry_without_revoke());
        assert!(!Transfer::parse("\n000 0 0.000000 0.000000", Some(28)).can_retry_without_revoke());
        assert!(!Transfer::parse("\n000 0 0.150000 0.030000", Some(28)).can_retry_without_revoke());
        assert!(!Transfer::parse("\n000 0 0.000000 0.030000", Some(7)).can_retry_without_revoke());
        assert!(Transfer::parse("", Some(43)).can_fallback_transport());
        assert!(Transfer::parse("\n000 0 0.000000 0.000000", Some(43)).can_fallback_transport());
        assert!(
            !Transfer::parse("body\n200 10 0.100000 0.030000", Some(43)).can_fallback_transport()
        );
        assert!(!Transfer::parse("", Some(7)).can_fallback_transport());
        assert!(
            Transfer::parse("", Some(43))
                .error("/auth/send-code", &Route::Direct)
                .render()
                .contains("curl 43")
        );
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
