use super::*;
use std::collections::{HashSet, VecDeque};
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

// ---------------------------------------------------------------------------
// 本机抓包（Npcap 动态加载，无编译期 SDK 依赖；写入 LINKTYPE_RAW pcap）
// ---------------------------------------------------------------------------

pub(super) fn write_pcap_header(writer: &mut impl Write) -> std::io::Result<()> {
    writer.write_all(&0xa1b2c3d4u32.to_le_bytes())?;
    writer.write_all(&2u16.to_le_bytes())?;
    writer.write_all(&4u16.to_le_bytes())?;
    writer.write_all(&0i32.to_le_bytes())?;
    writer.write_all(&0u32.to_le_bytes())?;
    writer.write_all(&SNAPLEN.to_le_bytes())?;
    writer.write_all(&101u32.to_le_bytes()) // LINKTYPE_RAW：裸 IP 包
}

pub fn write_pcap_record(
    writer: &mut impl Write,
    sec: u32,
    usec: u32,
    packet: &[u8],
) -> std::io::Result<()> {
    writer.write_all(&sec.to_le_bytes())?;
    writer.write_all(&usec.to_le_bytes())?;
    writer.write_all(&(packet.len() as u32).to_le_bytes())?;
    writer.write_all(&(packet.len() as u32).to_le_bytes())?;
    writer.write_all(packet)
}

/// 去掉链路层头，校验为 IPv4/TCP；若 `ports` 命中源或目的端口则返回裸 IP 包。
fn strip_link_ports<'a>(datalink: i32, packet: &'a [u8], ports: &[u16]) -> Option<&'a [u8]> {
    let ip = match datalink {
        1 => {
            // Ethernet（支持单层/多层 VLAN）
            let mut offset = 14usize;
            let ether_type = |at: usize| -> Option<u16> {
                packet
                    .get(at..at + 2)
                    .map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]))
            };
            let mut kind = ether_type(12)?;
            while kind == 0x8100 || kind == 0x88a8 {
                offset += 4;
                kind = ether_type(offset - 2)?;
            }
            if kind != 0x0800 {
                return None;
            }
            packet.get(offset..)?
        }
        0 | 108 => packet.get(4..)?, // BSD loopback / LINKTYPE_LOOPBACK
        113 => {
            // Linux cooked capture v1
            if u16::from_be_bytes([*packet.get(14)?, *packet.get(15)?]) != 0x0800 {
                return None;
            }
            packet.get(16..)?
        }
        12 | 101 | 228 => packet, // raw IP（含 Clash/v2rayN/Wintun TUN 虚拟网卡）
        _ => return None,
    };
    let version = *ip.first()? >> 4;
    if version != 4 {
        return None;
    }
    let header_len = ((*ip.first()? & 0x0f) as usize) * 4;
    if header_len < 20 || ip.len() < header_len + 20 || ip[9] != 6 {
        return None;
    }
    let total = u16::from_be_bytes([ip[2], ip[3]]) as usize;
    let ip = if total >= header_len + 20 && total <= ip.len() {
        &ip[..total]
    } else if total > 0 && total < header_len + 20 {
        return None;
    } else {
        ip
    };
    let src = u16::from_be_bytes([ip[header_len], ip[header_len + 1]]);
    let dst = u16::from_be_bytes([ip[header_len + 2], ip[header_len + 3]]);
    (ports.contains(&src) || ports.contains(&dst)).then_some(ip)
}

/// 去掉链路层头，并校验为 IPv4/TCP 且端口命中游戏端口。返回裸 IP 包。
pub(super) fn strip_link(datalink: i32, packet: &[u8]) -> Option<&[u8]> {
    strip_link_ports(datalink, packet, &GAME_PORTS)
}

pub(super) fn parse_port_from_proxy_spec(spec: &str) -> Vec<u16> {
    let mut out = Vec::new();
    for part in spec.split([';', ',']) {
        let part = part.trim();
        let part = part.split_once('=').map_or(part, |(_, rhs)| rhs.trim());
        let part = part
            .split_once("://")
            .map_or(part, |(_, rhs)| rhs)
            .split('/')
            .next()
            .unwrap_or_default();
        let part = part.rsplit_once('@').map_or(part, |(_, rhs)| rhs);
        if let Some((host, port_str)) = part.rsplit_once(':')
            && matches!(host, "127.0.0.1" | "localhost" | "[::1]")
            && let Ok(port) = port_str.parse::<u16>()
            && port > 0
            && !GAME_PORTS.contains(&port)
            && !out.contains(&port)
        {
            out.push(port);
        }
    }
    out
}

fn detect_local_proxy_ports() -> Vec<u16> {
    let mut ports = Vec::new();
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(val) = std::env::var(key) {
            for port in parse_port_from_proxy_spec(&val) {
                if !ports.contains(&port) {
                    ports.push(port);
                }
            }
        }
    }
    #[cfg(windows)]
    {
        // 读取 Windows Internet Settings 里的本地代理端口（即便 ProxyEnable=0 也常被软件读取）。
        let mut reg = std::process::Command::new("reg");
        std::os::windows::process::CommandExt::creation_flags(&mut reg, 0x08000000);
        if let Ok(output) = reg
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
                "/v",
                "ProxyServer",
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .output()
            && output.status.success()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                if let Some(rest) = line.split("REG_SZ").nth(1) {
                    for port in parse_port_from_proxy_spec(rest) {
                        if !ports.contains(&port) {
                            ports.push(port);
                        }
                    }
                }
            }
        }
    }
    for port in COMMON_PROXY_PORTS {
        if !ports.contains(&port) {
            ports.push(port);
        }
    }
    ports
}

pub(super) fn internet_checksum(mut sum: u32, data: &[u8]) -> u16 {
    let (chunks, remainder) = data.as_chunks::<2>();
    for &chunk in chunks {
        sum += u32::from(u16::from_be_bytes(chunk));
    }
    if let Some(&last) = remainder.first() {
        sum += u32::from(last) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

pub(super) struct Ipv4TcpHeader {
    pub(super) src_ip: [u8; 4],
    pub(super) dst_ip: [u8; 4],
    pub(super) src_port: u16,
    pub(super) dst_port: u16,
    pub(super) seq: u32,
    pub(super) ack: u32,
    pub(super) flags: u8,
    pub(super) window: u16,
}

pub(super) fn build_raw_ipv4_tcp(header: Ipv4TcpHeader, payload: &[u8]) -> Vec<u8> {
    let Ipv4TcpHeader {
        src_ip,
        dst_ip,
        src_port,
        dst_port,
        seq,
        ack,
        flags,
        window,
    } = header;
    let total_len = (40 + payload.len()).min(u16::MAX as usize);
    let payload = &payload[..total_len - 40];
    let mut pkt = vec![0u8; total_len];
    // IPv4 header (20 bytes)
    pkt[0] = 0x45;
    pkt[2..4].copy_from_slice(&(total_len as u16).to_be_bytes());
    pkt[6] = 0x40; // DF
    pkt[8] = 64; // TTL
    pkt[9] = 6; // TCP
    pkt[12..16].copy_from_slice(&src_ip);
    pkt[16..20].copy_from_slice(&dst_ip);
    let ip_cksum = internet_checksum(0, &pkt[..20]);
    pkt[10..12].copy_from_slice(&ip_cksum.to_be_bytes());

    // TCP header (20 bytes)
    pkt[20..22].copy_from_slice(&src_port.to_be_bytes());
    pkt[22..24].copy_from_slice(&dst_port.to_be_bytes());
    pkt[24..28].copy_from_slice(&seq.to_be_bytes());
    pkt[28..32].copy_from_slice(&ack.to_be_bytes());
    pkt[32] = 0x50; // data offset = 20 bytes
    pkt[33] = flags;
    pkt[34..36].copy_from_slice(&window.to_be_bytes());
    pkt[40..].copy_from_slice(payload);

    let tcp_len = (20 + payload.len()) as u32;
    let mut pseudo = 0u32;
    pseudo += u32::from(u16::from_be_bytes([src_ip[0], src_ip[1]]));
    pseudo += u32::from(u16::from_be_bytes([src_ip[2], src_ip[3]]));
    pseudo += u32::from(u16::from_be_bytes([dst_ip[0], dst_ip[1]]));
    pseudo += u32::from(u16::from_be_bytes([dst_ip[2], dst_ip[3]]));
    pseudo += 6 + tcp_len;
    let tcp_cksum = internet_checksum(pseudo, &pkt[20..]);
    pkt[36..38].copy_from_slice(&tcp_cksum.to_be_bytes());
    pkt
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TunnelProto {
    HttpConnect,
    Socks5,
}

#[derive(Debug)]
enum TunnelState {
    Probing {
        c2s_buf: Vec<u8>,
        c2s_base_seq: Option<u32>,
    },
    Handshaking {
        proto: TunnelProto,
        target_port: u16,
        c2s_skip: u32,
        c2s_base_seq: u32,
        s2c_buf: Vec<u8>,
        s2c_base_seq: Option<u32>,
    },
    Active {
        target_port: u16,
        c2s_skip: u32,
        s2c_skip: u32,
        handshake_emitted: bool,
        c2s_init_seq: u32,
        s2c_init_seq: u32,
    },
    Ignored,
}

/// 本机回环代理隧道解包器（支持 HTTP CONNECT 与 SOCKS5）。
/// 仅提取目标端口命中游戏端口（5222/5333/3333）的隧道流量，其余代理流量全部丢弃。
pub(super) struct ProxyUnwrapper {
    proxy_ports: Vec<u16>,
    streams: HashMap<(u16, u16), TunnelState>,
    order: VecDeque<(u16, u16)>,
}

impl ProxyUnwrapper {
    const MAX_STREAMS: usize = 512;
    const CLIENT_IP: [u8; 4] = [10, 200, 0, 2];
    const SERVER_IP: [u8; 4] = [10, 200, 0, 1];

    pub(super) fn new(proxy_ports: Vec<u16>) -> Self {
        Self {
            proxy_ports,
            streams: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn parse_http_connect(buf: &[u8]) -> Option<Result<(u16, usize), ()>> {
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = std::str::from_utf8(&buf[..end]).ok()?;
        let line = head.lines().next()?;
        let mut parts = line.split_whitespace();
        if parts.next()? != "CONNECT" {
            return Some(Err(()));
        }
        let authority = parts.next()?;
        let port = authority.rsplit_once(':')?.1.parse::<u16>().ok()?;
        if GAME_PORTS.contains(&port) {
            Some(Ok((port, end + 4)))
        } else {
            Some(Err(()))
        }
    }

    fn parse_socks5_c2s(buf: &[u8]) -> Option<Result<(u16, usize), ()>> {
        if buf.len() < 2 {
            return None;
        }
        if buf[0] != 5 {
            return Some(Err(()));
        }
        let nmethods = buf[1] as usize;
        let req_off = 2 + nmethods;
        if buf.len() < req_off + 4 {
            return None;
        }
        let req = &buf[req_off..];
        if req[0] != 5 || req[1] != 1 || req[2] != 0 {
            return Some(Err(()));
        }
        let (port_off, req_len) = match req[3] {
            1 => (8, 10),
            3 => {
                if req.len() < 5 {
                    return None;
                }
                let dlen = req[4] as usize;
                (5 + dlen, 5 + dlen + 2)
            }
            4 => (20, 22),
            _ => return Some(Err(())),
        };
        if req.len() < req_len {
            return None;
        }
        let port = u16::from_be_bytes([req[port_off], req[port_off + 1]]);
        if GAME_PORTS.contains(&port) {
            Some(Ok((port, req_off + req_len)))
        } else {
            Some(Err(()))
        }
    }

    fn parse_http_resp(buf: &[u8]) -> Option<Result<usize, ()>> {
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = std::str::from_utf8(&buf[..end]).ok()?;
        let status = head.lines().next()?.split_whitespace().nth(1)?;
        if status == "200" {
            Some(Ok(end + 4))
        } else {
            Some(Err(()))
        }
    }

    fn parse_socks5_s2c(buf: &[u8]) -> Option<Result<usize, ()>> {
        if buf.len() < 6 {
            return None;
        }
        if buf[0] != 5 || buf[1] != 0 || buf[2] != 5 || buf[3] != 0 || buf[4] != 0 {
            return Some(Err(()));
        }
        let reply = &buf[2..];
        let reply_len = match reply[3] {
            1 => 10,
            3 => {
                if reply.len() < 5 {
                    return None;
                }
                5 + reply[4] as usize + 2
            }
            4 => 22,
            _ => return Some(Err(())),
        };
        if reply.len() < reply_len {
            return None;
        }
        Some(Ok(2 + reply_len))
    }

    fn ensure_stream(&mut self, key: (u16, u16)) -> &mut TunnelState {
        if !self.streams.contains_key(&key) {
            if self.order.len() >= Self::MAX_STREAMS
                && let Some(oldest) = self.order.pop_front()
            {
                self.streams.remove(&oldest);
            }
            self.order.push_back(key);
            self.streams.insert(
                key,
                TunnelState::Probing {
                    c2s_buf: Vec::new(),
                    c2s_base_seq: None,
                },
            );
        }
        self.streams.get_mut(&key).unwrap()
    }

    /// 输入一条回环 IPv4/TCP 包，若是已识别的游戏代理隧道则返回还原后的标准游戏裸 IP 包列表。
    pub(super) fn process(&mut self, ip: &[u8]) -> Vec<Vec<u8>> {
        if ip.len() < 40 || (ip[0] >> 4) != 4 || ip[9] != 6 {
            return Vec::new();
        }
        let ihl = ((ip[0] & 0x0f) as usize) * 4;
        if ihl < 20 || ip.len() < ihl + 20 {
            return Vec::new();
        }
        let thl = ((ip[ihl + 12] >> 4) as usize) * 4;
        if thl < 20 || ip.len() < ihl + thl {
            return Vec::new();
        }
        let sport = u16::from_be_bytes([ip[ihl], ip[ihl + 1]]);
        let dport = u16::from_be_bytes([ip[ihl + 2], ip[ihl + 3]]);
        let (client_port, proxy_port, c2s) = if self.proxy_ports.contains(&dport) {
            (sport, dport, true)
        } else if self.proxy_ports.contains(&sport) {
            (dport, sport, false)
        } else {
            return Vec::new();
        };
        let seq = u32::from_be_bytes(ip[ihl + 4..ihl + 8].try_into().unwrap());
        let ack = u32::from_be_bytes(ip[ihl + 8..ihl + 12].try_into().unwrap());
        let flags = ip[ihl + 13];
        let window = u16::from_be_bytes([ip[ihl + 14], ip[ihl + 15]]);
        let payload = &ip[ihl + thl..];
        let key = (client_port, proxy_port);

        if flags & 0x04 != 0 {
            // RST 关闭流
            self.streams.remove(&key);
            return Vec::new();
        }
        if flags & 0x02 != 0 && c2s {
            // 新 SYN 重置可能复用的端口状态
            self.streams.remove(&key);
            return Vec::new();
        }

        let state = self.ensure_stream(key);
        match state {
            TunnelState::Ignored => Vec::new(),
            TunnelState::Probing {
                c2s_buf,
                c2s_base_seq,
            } => {
                if !c2s || payload.is_empty() {
                    return Vec::new();
                }
                if c2s_base_seq.is_none() {
                    *c2s_base_seq = Some(seq);
                }
                if c2s_buf.len() + payload.len() > 2048 {
                    *state = TunnelState::Ignored;
                    return Vec::new();
                }
                c2s_buf.extend_from_slice(payload);
                let parsed = if c2s_buf.starts_with(b"CONNECT ") {
                    Self::parse_http_connect(c2s_buf)
                        .map(|r| r.map(|(p, n)| (TunnelProto::HttpConnect, p, n)))
                } else if c2s_buf[0] == 5 {
                    Self::parse_socks5_c2s(c2s_buf)
                        .map(|r| r.map(|(p, n)| (TunnelProto::Socks5, p, n)))
                } else if c2s_buf.len() >= 8 {
                    Some(Err(()))
                } else {
                    None
                };
                match parsed {
                    Some(Ok((proto, target_port, skip))) => {
                        let base = c2s_base_seq.unwrap();
                        *state = TunnelState::Handshaking {
                            proto,
                            target_port,
                            c2s_skip: skip as u32,
                            c2s_base_seq: base,
                            s2c_buf: Vec::new(),
                            s2c_base_seq: None,
                        };
                    }
                    Some(Err(())) => {
                        *state = TunnelState::Ignored;
                    }
                    None => {}
                }
                Vec::new()
            }
            TunnelState::Handshaking {
                proto,
                target_port,
                c2s_skip,
                c2s_base_seq,
                s2c_buf,
                s2c_base_seq,
            } => {
                if c2s || payload.is_empty() {
                    return Vec::new();
                }
                if s2c_base_seq.is_none() {
                    *s2c_base_seq = Some(seq);
                }
                if s2c_buf.len() + payload.len() > 2048 {
                    *state = TunnelState::Ignored;
                    return Vec::new();
                }
                s2c_buf.extend_from_slice(payload);
                let parsed = match proto {
                    TunnelProto::HttpConnect => Self::parse_http_resp(s2c_buf),
                    TunnelProto::Socks5 => Self::parse_socks5_s2c(s2c_buf),
                };
                match parsed {
                    Some(Ok(s2c_skip)) => {
                        let tp = *target_port;
                        let c_skip = *c2s_skip;
                        let c_init = *c2s_base_seq;
                        let s_init = s2c_base_seq.unwrap();
                        let trailing = s2c_buf[s2c_skip..].to_vec();
                        *state = TunnelState::Active {
                            target_port: tp,
                            c2s_skip: c_skip,
                            s2c_skip: s2c_skip as u32,
                            handshake_emitted: true,
                            c2s_init_seq: c_init,
                            s2c_init_seq: s_init,
                        };
                        let mut out = Self::synthetic_handshake(client_port, tp, c_init, s_init);
                        if !trailing.is_empty() {
                            out.push(build_raw_ipv4_tcp(
                                Ipv4TcpHeader {
                                    src_ip: Self::SERVER_IP,
                                    dst_ip: Self::CLIENT_IP,
                                    src_port: tp,
                                    dst_port: client_port,
                                    seq: s_init,
                                    ack: c_init,
                                    flags: 0x18,
                                    window,
                                },
                                &trailing,
                            ));
                        }
                        out
                    }
                    Some(Err(())) => {
                        *state = TunnelState::Ignored;
                        Vec::new()
                    }
                    None => Vec::new(),
                }
            }
            TunnelState::Active {
                target_port,
                c2s_skip,
                s2c_skip,
                handshake_emitted,
                c2s_init_seq,
                s2c_init_seq,
            } => {
                let mut out = Vec::new();
                if !*handshake_emitted {
                    out.extend(Self::synthetic_handshake(
                        client_port,
                        *target_port,
                        *c2s_init_seq,
                        *s2c_init_seq,
                    ));
                    *handshake_emitted = true;
                }
                let (src_ip, dst_ip, sp, dp, new_seq, new_ack) = if c2s {
                    (
                        Self::CLIENT_IP,
                        Self::SERVER_IP,
                        client_port,
                        *target_port,
                        seq.wrapping_sub(*c2s_skip),
                        ack.wrapping_sub(*s2c_skip),
                    )
                } else {
                    (
                        Self::SERVER_IP,
                        Self::CLIENT_IP,
                        *target_port,
                        client_port,
                        seq.wrapping_sub(*s2c_skip),
                        ack.wrapping_sub(*c2s_skip),
                    )
                };
                out.push(build_raw_ipv4_tcp(
                    Ipv4TcpHeader {
                        src_ip,
                        dst_ip,
                        src_port: sp,
                        dst_port: dp,
                        seq: new_seq,
                        ack: new_ack,
                        flags,
                        window,
                    },
                    payload,
                ));
                out
            }
        }
    }

    fn synthetic_handshake(
        client_port: u16,
        target_port: u16,
        c_init: u32,
        s_init: u32,
    ) -> Vec<Vec<u8>> {
        vec![
            build_raw_ipv4_tcp(
                Ipv4TcpHeader {
                    src_ip: Self::CLIENT_IP,
                    dst_ip: Self::SERVER_IP,
                    src_port: client_port,
                    dst_port: target_port,
                    seq: c_init.wrapping_sub(1),
                    ack: 0,
                    flags: 0x02,
                    window: 65535,
                },
                &[],
            ),
            build_raw_ipv4_tcp(
                Ipv4TcpHeader {
                    src_ip: Self::SERVER_IP,
                    dst_ip: Self::CLIENT_IP,
                    src_port: target_port,
                    dst_port: client_port,
                    seq: s_init.wrapping_sub(1),
                    ack: c_init,
                    flags: 0x12,
                    window: 65535,
                },
                &[],
            ),
            build_raw_ipv4_tcp(
                Ipv4TcpHeader {
                    src_ip: Self::CLIENT_IP,
                    dst_ip: Self::SERVER_IP,
                    src_port: client_port,
                    dst_port: target_port,
                    seq: c_init,
                    ack: s_init,
                    flags: 0x10,
                    window: 65535,
                },
                &[],
            ),
        ]
    }
}

/// 解析裸 IPv4/TCP 包的有效载荷长度（不含 IP/TCP 头）。
pub fn tcp_payload_len(ip: &[u8]) -> usize {
    if ip.len() < 40 || (ip[0] >> 4) != 4 || ip[9] != 6 {
        return 0;
    }
    let ip_hdr = ((ip[0] & 0x0f) as usize) * 4;
    if ip_hdr < 20 || ip.len() < ip_hdr + 20 {
        return 0;
    }
    let tcp_hdr = ((ip[ip_hdr + 12] >> 4) as usize) * 4;
    if tcp_hdr < 20 || ip.len() < ip_hdr + tcp_hdr {
        return 0;
    }
    ip.len() - ip_hdr - tcp_hdr
}

/// 跨网卡/网桥滑窗包去重：避免同一 TCP 分段在物理网卡与虚拟网桥上重复落盘。
pub(super) struct PacketDeduper {
    seen: HashSet<[u8; 31]>,
    order: VecDeque<[u8; 31]>,
}

impl PacketDeduper {
    pub(super) fn new() -> Self {
        Self {
            seen: HashSet::with_capacity(DEDUP_WINDOW),
            order: VecDeque::with_capacity(DEDUP_WINDOW),
        }
    }

    fn fingerprint(ip: &[u8]) -> Option<[u8; 31]> {
        if ip.len() < 40 || (ip[0] >> 4) != 4 || ip[9] != 6 {
            return None;
        }
        let ip_hdr = ((ip[0] & 0x0f) as usize) * 4;
        if ip_hdr < 20 || ip.len() < ip_hdr + 20 {
            return None;
        }
        let tcp_hdr = ((ip[ip_hdr + 12] >> 4) as usize) * 4;
        if tcp_hdr < 20 || ip.len() < ip_hdr + tcp_hdr {
            return None;
        }
        let payload = &ip[ip_hdr + tcp_hdr..];
        // 64-bit FNV-1a 载荷摘要
        let mut hash: u64 = 0xcbf29ce484222325;
        for &b in payload {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        let mut key = [0u8; 31];
        key[0..8].copy_from_slice(&ip[12..20]); // src_ip + dst_ip
        key[8..12].copy_from_slice(&ip[ip_hdr..ip_hdr + 4]); // src_port + dst_port
        key[12..20].copy_from_slice(&ip[ip_hdr + 4..ip_hdr + 12]); // seq + ack
        key[20] = ip[ip_hdr + 13]; // tcp flags
        key[21..23].copy_from_slice(&(payload.len().min(u16::MAX as usize) as u16).to_be_bytes());
        key[23..31].copy_from_slice(&hash.to_le_bytes());
        Some(key)
    }

    /// 返回 `true` 表示首次见到（应保留），`false` 表示重复帧（跳过）。
    pub(super) fn accept(&mut self, ip: &[u8]) -> bool {
        let Some(key) = Self::fingerprint(ip) else {
            return true;
        };
        if !self.seen.insert(key) {
            return false;
        }
        if self.order.len() >= DEDUP_WINDOW
            && let Some(oldest) = self.order.pop_front()
        {
            self.seen.remove(&oldest);
        }
        self.order.push_back(key);
        true
    }
}

#[cfg(windows)]
mod npcap {
    use super::*;
    use std::ffi::{CStr, c_char, c_void};
    use std::os::raw::c_int;
    use std::ptr;
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
        LoadLibraryExW,
    };

    #[repr(C)]
    struct PcapIf {
        next: *mut PcapIf,
        name: *mut c_char,
        description: *mut c_char,
        addresses: *mut c_void,
        flags: u32,
    }

    #[repr(C)]
    struct Pkthdr {
        sec: i32,
        usec: i32,
        caplen: u32,
        len: u32,
    }

    #[repr(C)]
    struct BpfProgram {
        len: u32,
        insns: *mut c_void,
    }

    #[repr(C)]
    #[derive(Default)]
    struct PcapStat {
        ps_recv: u32,
        ps_drop: u32,
        ps_ifdrop: u32,
        _pad: [u32; 5],
    }

    type FindAllDevs = unsafe extern "C" fn(*mut *mut PcapIf, *mut c_char) -> c_int;
    type FreeAllDevs = unsafe extern "C" fn(*mut PcapIf);
    type Create = unsafe extern "C" fn(*const c_char, *mut c_char) -> *mut c_void;
    type SetInt = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
    type Activate = unsafe extern "C" fn(*mut c_void) -> c_int;
    type OpenLive =
        unsafe extern "C" fn(*const c_char, c_int, c_int, c_int, *mut c_char) -> *mut c_void;
    type Compile =
        unsafe extern "C" fn(*mut c_void, *mut BpfProgram, *const c_char, c_int, u32) -> c_int;
    type SetFilter = unsafe extern "C" fn(*mut c_void, *mut BpfProgram) -> c_int;
    type FreeCode = unsafe extern "C" fn(*mut BpfProgram);
    type SetNonBlock = unsafe extern "C" fn(*mut c_void, c_int, *mut c_char) -> c_int;
    type NextEx = unsafe extern "C" fn(*mut c_void, *mut *const Pkthdr, *mut *const u8) -> c_int;
    type Datalink = unsafe extern "C" fn(*mut c_void) -> c_int;
    type Stats = unsafe extern "C" fn(*mut c_void, *mut PcapStat) -> c_int;
    type Close = unsafe extern "C" fn(*mut c_void);

    struct CreateApi {
        create: Create,
        set_snaplen: SetInt,
        set_promisc: SetInt,
        set_timeout: SetInt,
        set_buffer_size: SetInt,
        set_immediate_mode: Option<SetInt>,
        activate: Activate,
    }

    struct Lib {
        _module: *mut c_void,
        findalldevs: FindAllDevs,
        freealldevs: FreeAllDevs,
        create_api: Option<CreateApi>,
        open_live: OpenLive,
        compile: Compile,
        setfilter: SetFilter,
        freecode: FreeCode,
        setnonblock: Option<SetNonBlock>,
        next_ex: NextEx,
        datalink: Datalink,
        stats: Option<Stats>,
        close: Close,
    }

    fn load() -> Result<Lib, String> {
        let sys_root = PathBuf::from(std::env::var_os("SystemRoot").ok_or("系统目录不可用")?);
        let candidates = [
            sys_root.join("System32").join("Npcap").join("wpcap.dll"),
            sys_root.join("System32").join("wpcap.dll"),
        ];
        let mut module: *mut c_void = ptr::null_mut();
        for candidate in &candidates {
            if !candidate.is_file() {
                continue;
            }
            let wide: Vec<u16> = candidate
                .as_os_str()
                .to_string_lossy()
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let loaded = unsafe {
                LoadLibraryExW(
                    wide.as_ptr(),
                    ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            };
            if !loaded.is_null() {
                module = loaded;
                break;
            }
        }
        if module.is_null() {
            return Err("Npcap 未安装或不可用：请安装 Npcap（允许非管理员捕获）后重试".into());
        }
        let symbol = |name: &str| -> Result<usize, String> {
            let cname = std::ffi::CString::new(name).unwrap();
            let proc = unsafe { GetProcAddress(module, cname.as_ptr() as *const u8) };
            proc.map(|p| p as usize)
                .filter(|p| *p != 0)
                .ok_or_else(|| format!("Npcap 缺少符号 {name}"))
        };
        let setnonblock = symbol("pcap_setnonblock")
            .ok()
            .map(|p| unsafe { std::mem::transmute::<usize, SetNonBlock>(p) });
        let stats = symbol("pcap_stats")
            .ok()
            .map(|p| unsafe { std::mem::transmute::<usize, Stats>(p) });
        let create_api = (|| -> Result<CreateApi, String> {
            Ok(CreateApi {
                create: unsafe { std::mem::transmute::<usize, Create>(symbol("pcap_create")?) },
                set_snaplen: unsafe {
                    std::mem::transmute::<usize, SetInt>(symbol("pcap_set_snaplen")?)
                },
                set_promisc: unsafe {
                    std::mem::transmute::<usize, SetInt>(symbol("pcap_set_promisc")?)
                },
                set_timeout: unsafe {
                    std::mem::transmute::<usize, SetInt>(symbol("pcap_set_timeout")?)
                },
                set_buffer_size: unsafe {
                    std::mem::transmute::<usize, SetInt>(symbol("pcap_set_buffer_size")?)
                },
                set_immediate_mode: symbol("pcap_set_immediate_mode")
                    .ok()
                    .map(|p| unsafe { std::mem::transmute::<usize, SetInt>(p) }),
                activate: unsafe {
                    std::mem::transmute::<usize, Activate>(symbol("pcap_activate")?)
                },
            })
        })()
        .ok();
        Ok(Lib {
            _module: module,
            findalldevs: unsafe {
                std::mem::transmute::<usize, FindAllDevs>(symbol("pcap_findalldevs")?)
            },
            freealldevs: unsafe {
                std::mem::transmute::<usize, FreeAllDevs>(symbol("pcap_freealldevs")?)
            },
            create_api,
            open_live: unsafe { std::mem::transmute::<usize, OpenLive>(symbol("pcap_open_live")?) },
            compile: unsafe { std::mem::transmute::<usize, Compile>(symbol("pcap_compile")?) },
            setfilter: unsafe {
                std::mem::transmute::<usize, SetFilter>(symbol("pcap_setfilter")?)
            },
            freecode: unsafe { std::mem::transmute::<usize, FreeCode>(symbol("pcap_freecode")?) },
            setnonblock,
            next_ex: unsafe { std::mem::transmute::<usize, NextEx>(symbol("pcap_next_ex")?) },
            datalink: unsafe { std::mem::transmute::<usize, Datalink>(symbol("pcap_datalink")?) },
            stats,
            close: unsafe { std::mem::transmute::<usize, Close>(symbol("pcap_close")?) },
        })
    }

    fn open_adapter(
        lib: &Lib,
        cname: &std::ffi::CString,
        promisc: c_int,
        errbuf: &mut [i8; 256],
    ) -> *mut c_void {
        if let Some(api) = &lib.create_api {
            let handle = unsafe { (api.create)(cname.as_ptr(), errbuf.as_mut_ptr()) };
            if !handle.is_null() {
                unsafe {
                    let _ = (api.set_snaplen)(handle, SNAPLEN as c_int);
                    let _ = (api.set_promisc)(handle, promisc);
                    let _ = (api.set_timeout)(handle, 50);
                    let _ = (api.set_buffer_size)(handle, KERNEL_BUFFER_BYTES);
                    if let Some(immediate) = api.set_immediate_mode {
                        let _ = immediate(handle, 1);
                    }
                    if (api.activate)(handle) >= 0 {
                        return handle;
                    }
                    (lib.close)(handle);
                }
            }
        }
        unsafe {
            (lib.open_live)(
                cname.as_ptr(),
                SNAPLEN as c_int,
                promisc,
                50,
                errbuf.as_mut_ptr(),
            )
        }
    }

    struct AdapterHandle {
        handle: *mut c_void,
        link: c_int,
        is_loopback: bool,
    }

    pub struct Runner {
        lib: Lib,
        handles: Vec<AdapterHandle>,
        opened_names: HashSet<String>,
        proxy_ports: Vec<u16>,
        unwrapper: ProxyUnwrapper,
    }

    fn loopback_filter_expr(proxy_ports: &[u16]) -> String {
        let mut clauses: Vec<String> = GAME_PORTS.iter().map(|p| format!("port {p}")).collect();
        for port in proxy_ports {
            clauses.push(format!("port {port}"));
        }
        format!("tcp and ({})", clauses.join(" or "))
    }

    impl Runner {
        pub fn open() -> Result<Self, String> {
            let lib = load()?;
            let proxy_ports = detect_local_proxy_ports();
            let mut runner = Self {
                lib,
                handles: Vec::new(),
                opened_names: HashSet::new(),
                unwrapper: ProxyUnwrapper::new(proxy_ports.clone()),
                proxy_ports,
            };
            runner.refresh_adapters(true)?;
            if runner.handles.is_empty() {
                return Err("没有可用的抓包网卡：请确认已安装 Npcap 且当前用户允许捕获".into());
            }
            Ok(runner)
        }

        /// 热检测新上线网卡（如抓包中途新开启的 Clash/v2rayN TUN 虚拟网卡）并自动挂载。
        pub fn refresh_adapters(&mut self, strict: bool) -> Result<(), String> {
            let mut errbuf = [0i8; 256];
            let mut head: *mut PcapIf = ptr::null_mut();
            if unsafe { (self.lib.findalldevs)(&mut head, errbuf.as_mut_ptr()) } != 0 {
                return if strict {
                    Err("枚举网卡失败".into())
                } else {
                    Ok(())
                };
            }
            let mut names = Vec::new();
            let mut current = head;
            while !current.is_null() {
                let entry = unsafe { &*current };
                if !entry.name.is_null() {
                    names.push(
                        unsafe { CStr::from_ptr(entry.name) }
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
                current = entry.next;
            }
            unsafe { (self.lib.freealldevs)(head) };

            let game_filter = std::ffi::CString::new(FILTER).unwrap();
            let loop_filter =
                std::ffi::CString::new(loopback_filter_expr(&self.proxy_ports)).unwrap();

            for name in names {
                if !self.opened_names.insert(name.clone()) {
                    continue;
                }
                let Ok(cname) = std::ffi::CString::new(name.clone()) else {
                    continue;
                };
                let is_loop_name = name.to_ascii_lowercase().contains("loopback");
                let mut handle = if is_loop_name {
                    open_adapter(&self.lib, &cname, 0, &mut errbuf)
                } else {
                    let h = open_adapter(&self.lib, &cname, 1, &mut errbuf);
                    if h.is_null() {
                        // 混杂模式被拒绝（多见于虚拟网卡）时回退普通模式。
                        open_adapter(&self.lib, &cname, 0, &mut errbuf)
                    } else {
                        h
                    }
                };
                if handle.is_null() {
                    self.opened_names.remove(&name);
                    continue;
                }
                let link = unsafe { (self.lib.datalink)(handle) };
                let is_loopback = is_loop_name || matches!(link, 0 | 108);
                let active_filter = if is_loopback && !self.proxy_ports.is_empty() {
                    &loop_filter
                } else {
                    &game_filter
                };
                let mut program = BpfProgram {
                    len: 0,
                    insns: ptr::null_mut(),
                };
                if unsafe { (self.lib.compile)(handle, &mut program, active_filter.as_ptr(), 1, 0) }
                    != 0
                {
                    unsafe { (self.lib.close)(handle) };
                    self.opened_names.remove(&name);
                    continue;
                }
                let applied = unsafe { (self.lib.setfilter)(handle, &mut program) } == 0;
                unsafe { (self.lib.freecode)(&mut program) };
                if applied {
                    if let Some(setnonblock) = self.lib.setnonblock {
                        let _ = unsafe { setnonblock(handle, 1, errbuf.as_mut_ptr()) };
                    }
                    self.handles.push(AdapterHandle {
                        handle,
                        link,
                        is_loopback,
                    });
                } else {
                    unsafe { (self.lib.close)(handle) };
                    self.opened_names.remove(&name);
                }
                let _ = &mut handle;
            }
            Ok(())
        }

        pub fn poll(&mut self) -> (Vec<(u32, u32, Vec<u8>)>, usize) {
            const MAX_PER_HANDLE: usize = 4096;
            let mut found = Vec::new();
            let mut truncated = 0usize;
            for adapter in &self.handles {
                for _ in 0..MAX_PER_HANDLE {
                    let mut header: *const Pkthdr = ptr::null();
                    let mut data: *const u8 = ptr::null();
                    if unsafe { (self.lib.next_ex)(adapter.handle, &mut header, &mut data) } != 1
                        || header.is_null()
                        || data.is_null()
                    {
                        break;
                    }
                    let (sec, usec, caplen, origlen) = unsafe {
                        let header = &*header;
                        (
                            header.sec.max(0) as u32,
                            header.usec.max(0) as u32,
                            header.caplen as usize,
                            header.len as usize,
                        )
                    };
                    let raw = unsafe { std::slice::from_raw_parts(data, caplen) };
                    if let Some(ip) = strip_link(adapter.link, raw) {
                        if caplen < origlen {
                            truncated += 1;
                        }
                        found.push((sec, usec, ip.to_vec()));
                    } else if adapter.is_loopback
                        && let Some(ip) = strip_link_ports(adapter.link, raw, &self.proxy_ports)
                    {
                        for unwrapped in self.unwrapper.process(ip) {
                            found.push((sec, usec, unwrapped));
                        }
                    }
                }
            }
            (found, truncated)
        }

        pub fn drops(&self) -> u64 {
            let Some(stats_fn) = self.lib.stats else {
                return 0;
            };
            let mut total = 0u64;
            for adapter in &self.handles {
                let mut stat = PcapStat::default();
                if unsafe { stats_fn(adapter.handle, &mut stat) } == 0 {
                    total = total
                        .saturating_add(u64::from(stat.ps_drop))
                        .saturating_add(u64::from(stat.ps_ifdrop));
                }
            }
            total
        }
    }

    impl Drop for Runner {
        fn drop(&mut self) {
            for adapter in &self.handles {
                unsafe { (self.lib.close)(adapter.handle) };
            }
            // wpcap.dll 句柄不卸载：进程内可能再次抓包，常驻加载更稳妥。
        }
    }
}

pub struct SniffOutcome {
    pub path: PathBuf,
    pub packets: usize,
    pub payload_bytes: u64,
    pub dropped: u64,
}

pub struct Sniffer {
    pub(super) stop: Arc<AtomicBool>,
    pub(super) packets: Arc<AtomicUsize>,
    pub(super) payload_bytes: Arc<AtomicU64>,
    pub(super) thread: std::thread::JoinHandle<Result<(PathBuf, u64), String>>,
}

impl Sniffer {
    pub fn packets(&self) -> usize {
        self.packets.load(Ordering::Relaxed)
    }

    pub fn payload_bytes(&self) -> u64 {
        self.payload_bytes.load(Ordering::Relaxed)
    }

    #[cfg(windows)]
    pub fn start() -> Result<Self, String> {
        fs::create_dir_all(capture_dir()).map_err(|_| "无法创建采集目录")?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |delta| delta.as_nanos());
        let path = capture_dir().join(format!("windows-{stamp}.pcap"));
        let stop = Arc::new(AtomicBool::new(false));
        let packets = Arc::new(AtomicUsize::new(0));
        let payload_bytes = Arc::new(AtomicU64::new(0));
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let thread_stop = stop.clone();
        let thread_packets = packets.clone();
        let thread_payload = payload_bytes.clone();
        let thread_path = path;
        let thread = std::thread::spawn(move || {
            let mut runner = npcap::Runner::open()?;
            let mut deduper = PacketDeduper::new();
            let file = fs::File::create_new(&thread_path).map_err(|_| "无法创建抓包文件")?;
            let mut writer = std::io::BufWriter::with_capacity(256 * 1024, file);
            if write_pcap_header(&mut writer)
                .and_then(|_| writer.flush())
                .is_err()
            {
                drop(writer);
                let _ = fs::remove_file(&thread_path);
                return Err("无法写入抓包文件头".into());
            }
            let mut written_bytes: u64 = 24;
            let mut truncated: u64 = 0;
            let mut last_refresh = std::time::Instant::now();
            let _ = ready_tx.send(());
            while !thread_stop.load(Ordering::Relaxed) {
                if last_refresh.elapsed() >= std::time::Duration::from_millis(1500) {
                    let _ = runner.refresh_adapters(false);
                    last_refresh = std::time::Instant::now();
                }
                let (batch, trunc) = runner.poll();
                truncated = truncated.saturating_add(trunc as u64);
                if batch.is_empty() {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                }
                for (sec, usec, packet) in &batch {
                    if !deduper.accept(packet) {
                        continue;
                    }
                    let record_size = 16u64.saturating_add(packet.len() as u64);
                    if written_bytes.saturating_add(record_size) > MAX_PCAP_BYTES {
                        drop(writer);
                        let _ = fs::remove_file(&thread_path);
                        return Err(format!(
                            "抓包文件超过 {} MiB，请缩短采集时间",
                            MAX_PCAP_BYTES / 1024 / 1024
                        ));
                    }
                    if write_pcap_record(&mut writer, *sec, *usec, packet).is_err() {
                        drop(writer);
                        let _ = fs::remove_file(&thread_path);
                        return Err("写入抓包文件失败".into());
                    }
                    written_bytes += record_size;
                    thread_packets.fetch_add(1, Ordering::Relaxed);
                    let payload = tcp_payload_len(packet) as u64;
                    if payload > 0 {
                        thread_payload.fetch_add(payload, Ordering::Relaxed);
                    }
                }
            }
            // 退出前再排空一次内核缓冲，减少刚点停止时遗漏尾包的概率。
            let (tail, trunc) = runner.poll();
            truncated = truncated.saturating_add(trunc as u64);
            for (sec, usec, packet) in &tail {
                if !deduper.accept(packet) {
                    continue;
                }
                let record_size = 16u64.saturating_add(packet.len() as u64);
                if written_bytes.saturating_add(record_size) <= MAX_PCAP_BYTES
                    && write_pcap_record(&mut writer, *sec, *usec, packet).is_ok()
                {
                    written_bytes += record_size;
                    thread_packets.fetch_add(1, Ordering::Relaxed);
                    let payload = tcp_payload_len(packet) as u64;
                    if payload > 0 {
                        thread_payload.fetch_add(payload, Ordering::Relaxed);
                    }
                }
            }
            if writer.flush().is_err() {
                drop(writer);
                let _ = fs::remove_file(&thread_path);
                return Err("写入抓包文件失败".into());
            }
            let dropped = runner.drops().saturating_add(truncated);
            Ok((thread_path, dropped))
        });
        match ready_rx.recv() {
            Ok(()) => Ok(Self {
                stop,
                packets,
                payload_bytes,
                thread,
            }),
            Err(_) => Err(thread
                .join()
                .ok()
                .and_then(Result::err)
                .unwrap_or_else(|| "抓包线程异常退出".into())),
        }
    }

    #[cfg(not(windows))]
    pub fn start() -> Result<Self, String> {
        Err("本机抓包仅支持 Windows；可改用手机百里抓包后拉取或导入 pcap 文件".into())
    }

    pub fn finish(self) -> Result<SniffOutcome, String> {
        self.stop.store(true, Ordering::Relaxed);
        let (path, dropped) = self.thread.join().map_err(|_| "抓包线程异常")??;
        Ok(SniffOutcome {
            path,
            packets: self.packets.load(Ordering::Relaxed),
            payload_bytes: self.payload_bytes.load(Ordering::Relaxed),
            dropped,
        })
    }
}

/// 停止抓包并解析：无有效载荷时直接报错，避免向云端发送空文件。
pub fn finish_sniff(sniffer: Sniffer) -> Result<Report, String> {
    let outcome = sniffer.finish()?;
    if outcome.packets == 0 {
        let _ = fs::remove_file(&outcome.path);
        return Err(
            "未捕获到游戏流量：请先开始采集再登录游戏进入大厅；若游戏走了加速器虚拟网卡，\
             可改用手机热点或云同步"
                .into(),
        );
    }
    if outcome.payload_bytes == 0 {
        let _ = fs::remove_file(&outcome.path);
        return Err(
            "仅捕获到握手空包（无游戏数据载荷）：请在进入游戏大厅后再点停止，或改用云同步".into(),
        );
    }
    let mut report = match finish_capture(&outcome.path, "windows-npcap") {
        Ok(report) => report,
        Err(err) if outcome.dropped > 0 => {
            return Err(format!(
                "{err}（抓包期间内核丢包 {} 个，建议重新采集）",
                outcome.dropped
            ));
        }
        Err(err) => return Err(err),
    };
    if outcome.dropped > 0 {
        report.notes.push(format!(
            "抓包期间内核丢包 {} 个，如数据不全请重新采集",
            outcome.dropped
        ));
    }
    // 原始包含账号数据，成功解析后删除；解析失败时保留文件以便重新导入。
    let _ = fs::remove_file(&outcome.path);
    Ok(report)
}
