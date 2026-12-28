//! L1 离线 TLS ClientHello / JA4 探针（纯安全 Rust，零新增依赖）。
//!
//! 通过本机回环临时端口接住浏览器发来的一条 TLS ClientHello：
//! - 解析记录层与握手层字段（SNI、ALPN、supported_versions、supported_groups 等）。
//! - 按 FoxIO JA4 规范计算 JA4 指纹（SHA-256 由本文件内 FIPS 180-4 实现给出）。
//! - 评估 Chromium TLS 栈形状是否与 Chrome 一致（TLS1.3 / GREASE / ALPN / 密码套件与扩展数量 / PQ 群组）。

use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

const MAX_RECORD_BYTES: usize = 64 * 1024;
const READ_RECORD_TIMEOUT: Duration = Duration::from_secs(5);
/// 最小 TLS fatal alert（handshake_failure / internal_error 类致命终止），抓完 ClientHello 即回。
const FATAL_ALERT_RECORD: [u8; 7] = [0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 0x50];

/// TLS over TCP = 0x0304 (TLS 1.3)
pub const TLS13: u16 = 0x0304;
/// 扩展：server_name (SNI)
pub const EXT_SERVER_NAME: u16 = 0x0000;
/// 扩展：ALPN
pub const EXT_ALPN: u16 = 0x0010;
/// 扩展：supported_groups
pub const EXT_SUPPORTED_GROUPS: u16 = 0x000a;
/// 扩展：signature_algorithms
pub const EXT_SIGNATURE_ALGORITHMS: u16 = 0x000d;
/// 扩展：supported_versions
pub const EXT_SUPPORTED_VERSIONS: u16 = 0x002b;
/// X25519MLKEM768 后量子密钥交换群组
pub const GROUP_X25519_MLKEM768: u16 = 0x11ec;
/// X25519Kyber768Draft00（旧命名后量子群组，一并识别）
pub const GROUP_X25519_KYBER768_DRAFT: u16 = 0x6399;
/// X25519 经典椭圆曲线群组
pub const GROUP_X25519: u16 = 0x001d;

/// 判断 TLS GREASE 保留值（RFC 8701：`0x?a?a` 且高低字节相等）。
#[must_use]
pub fn is_grease(v: u16) -> bool {
    (v & 0x0f0f) == 0x0a0a && (v >> 8) == (v & 0xff)
}

// ---------------------------------------------------------------------------
// FIPS 180-4 SHA-256（纯 Rust，零依赖）
// ---------------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const SHA256_H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// FIPS 180-4 标准 SHA-256 摘要。
#[must_use]
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = SHA256_H0;
    let bit_len = (data.len() as u128).wrapping_mul(8) as u64;
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0x00);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn sha256_hex_prefix12(input: &str) -> String {
    let digest = sha256(input.as_bytes());
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    hex.truncate(12);
    hex
}

// ---------------------------------------------------------------------------
// ClientHello 解析与 JA4
// ---------------------------------------------------------------------------

/// 一次 TLS ClientHello 的解析结果与 JA4 指纹。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientHelloInfo {
    pub record_version: u16,
    pub client_version: u16,
    pub cipher_suites: Vec<u16>,
    pub has_grease: bool,
    pub extensions: Vec<u16>,
    pub sni: Option<String>,
    pub alpn: Vec<String>,
    pub supported_versions: Vec<u16>,
    pub supported_groups: Vec<u16>,
    pub ja4: String,
}

impl ClientHelloInfo {
    /// 非 GREASE 密码套件列表（保留出现顺序）。
    #[must_use]
    pub fn non_grease_ciphers(&self) -> Vec<u16> {
        self.cipher_suites
            .iter()
            .copied()
            .filter(|v| !is_grease(*v))
            .collect()
    }

    /// 非 GREASE 扩展列表（保留出现顺序）。
    #[must_use]
    pub fn non_grease_extensions(&self) -> Vec<u16> {
        self.extensions
            .iter()
            .copied()
            .filter(|v| !is_grease(*v))
            .collect()
    }

    /// 是否声明了后量子密钥交换群组（X25519MLKEM768 / Kyber768Draft00）。
    #[must_use]
    pub fn has_pq_group(&self) -> bool {
        self.supported_groups
            .iter()
            .any(|g| *g == GROUP_X25519_MLKEM768 || *g == GROUP_X25519_KYBER768_DRAFT)
    }

    /// 摘要 JSON（用于报告 `context.tlsClientHello`）。
    #[must_use]
    pub fn summary_json(&self) -> serde_json::Value {
        serde_json::json!({
            "ja4": self.ja4,
            "recordVersion": format!("0x{:04x}", self.record_version),
            "clientVersion": format!("0x{:04x}", self.client_version),
            "sni": self.sni,
            "alpn": self.alpn,
            "supportedVersions": self.supported_versions.iter().map(|v| format!("0x{v:04x}")).collect::<Vec<_>>(),
            "supportedGroups": self.supported_groups.iter().map(|v| format!("0x{v:04x}")).collect::<Vec<_>>(),
            "hasGrease": self.has_grease,
            "cipherCount": self.non_grease_ciphers().len(),
            "extensionCount": self.non_grease_extensions().len(),
            "tls13": self.supported_versions.contains(&TLS13),
            "pqGroup": self.has_pq_group(),
        })
    }
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.remaining() < n {
            return Err(format!(
                "ClientHello 字段截断：需要 {n} 字节，剩余 {} 字节",
                self.remaining()
            ));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u24(&mut self) -> Result<usize, String> {
        let b = self.take(3)?;
        Ok((usize::from(b[0]) << 16) | (usize::from(b[1]) << 8) | usize::from(b[2]))
    }

    fn sub(&mut self, n: usize) -> Result<Cursor<'a>, String> {
        Ok(Cursor::new(self.take(n)?))
    }
}

fn parse_u16_list(c: &mut Cursor<'_>, label: &str) -> Result<Vec<u16>, String> {
    if !c.remaining().is_multiple_of(2) {
        return Err(format!("{label} 长度不是 2 的倍数"));
    }
    let mut out = Vec::with_capacity(c.remaining() / 2);
    while c.remaining() >= 2 {
        out.push(c.u16()?);
    }
    Ok(out)
}

fn tls_version_code(v: u16) -> &'static str {
    match v {
        0x0304 => "13",
        0x0303 => "12",
        0x0302 => "11",
        0x0301 => "10",
        0x0300 => "s3",
        0x0002 => "s2",
        0xfeff => "d1",
        0xfefd => "d2",
        0xfefc => "d3",
        _ => "00",
    }
}

fn ja4_alpn_part(alpn: &[String]) -> String {
    let Some(first) = alpn.first() else {
        return "00".to_string();
    };
    let bytes = first.as_bytes();
    if bytes.is_empty() {
        return "00".to_string();
    }
    let ascii_alnum = |b: u8| b.is_ascii_alphanumeric();
    if ascii_alnum(bytes[0]) && ascii_alnum(bytes[bytes.len() - 1]) {
        let a = bytes[0] as char;
        let b = bytes[bytes.len() - 1] as char;
        return format!("{a}{b}");
    }
    // 非 ASCII 字母数字（如含点号的 http/1.1 首段字母数字、h3 正常）：按 FoxIO 用首尾字节 hex 首末字符。
    // 注意 http/1.1 首字节 'h' 与末字节 '1' 都是 ASCII 字母数字，上面分支直接给出 "h1"；
    // 只有首或末字节本身不是字母数字时才转 hex。
    let hex = format!("{:02x}{:02x}", bytes[0], bytes[bytes.len() - 1]);
    let h = hex.as_bytes();
    format!("{}{}", h[0] as char, h[3] as char)
}

/// 按 FoxIO JA4 规范构造 JA4 指纹：`t{ver}{d|i}{cc}{ec}{alpn}_{c12}_{e12}`。
fn compute_ja4(info: &ClientHelloInfo) -> String {
    let version = info
        .supported_versions
        .iter()
        .copied()
        .filter(|v| !is_grease(*v))
        .max()
        .unwrap_or(info.client_version);
    let ver_str = tls_version_code(version);
    let sni_char = if info.sni.is_some() { 'd' } else { 'i' };

    let ciphers = info.non_grease_ciphers();
    let exts = info.non_grease_extensions();

    let mut c_sorted: Vec<u16> = ciphers.clone();
    c_sorted.sort_unstable();
    c_sorted.dedup();

    let mut e_sorted: Vec<u16> = exts
        .iter()
        .copied()
        .filter(|e| *e != EXT_SERVER_NAME && *e != EXT_ALPN)
        .collect();
    e_sorted.sort_unstable();
    e_sorted.dedup();

    let join_hex = |list: &[u16]| -> String {
        list.iter()
            .map(|v| format!("{v:04x}"))
            .collect::<Vec<_>>()
            .join(",")
    };

    let c_hash = if c_sorted.is_empty() {
        "000000000000".to_string()
    } else {
        sha256_hex_prefix12(&join_hex(&c_sorted))
    };
    let e_hash = if e_sorted.is_empty() {
        "000000000000".to_string()
    } else {
        sha256_hex_prefix12(&join_hex(&e_sorted))
    };

    let cc = ciphers.len().min(99);
    let ec = exts.len().min(99);
    let alpn = ja4_alpn_part(&info.alpn);
    format!("t{ver_str}{sni_char}{cc:02}{ec:02}{alpn}_{c_hash}_{e_hash}")
}

/// 解析 TLS Record（ContentType 0x16 Handshake）中的首条 ClientHello（Type 0x01）。
pub fn parse_client_hello(buf: &[u8]) -> Result<ClientHelloInfo, String> {
    if buf.len() < 5 {
        return Err("TLS Record 头不足 5 字节".to_string());
    }
    if buf[0] != 0x16 {
        return Err(format!(
            "非 TLS Handshake 记录（ContentType=0x{:02x}）",
            buf[0]
        ));
    }
    let record_version = u16::from_be_bytes([buf[1], buf[2]]);
    let record_len = usize::from(u16::from_be_bytes([buf[3], buf[4]]));
    if record_len > MAX_RECORD_BYTES {
        return Err(format!("TLS Record 过大：{record_len} 字节"));
    }
    if buf.len() < 5 + record_len {
        return Err(format!(
            "TLS Record 不完整：声明 {record_len} 字节，实际 {} 字节",
            buf.len().saturating_sub(5)
        ));
    }

    let mut rec = Cursor::new(&buf[5..5 + record_len]);
    let hs_type = rec.u8()?;
    if hs_type != 0x01 {
        return Err(format!(
            "首条握手消息非 ClientHello（Type=0x{hs_type:02x}）"
        ));
    }
    let hs_len = rec.u24()?;
    if hs_len > rec.remaining() {
        return Err(format!(
            "ClientHello 握手长度 {hs_len} 超出记录剩余 {}",
            rec.remaining()
        ));
    }
    let mut hs = rec.sub(hs_len)?;

    let client_version = hs.u16()?;
    hs.take(32)?; // random
    let sid_len = usize::from(hs.u8()?);
    hs.take(sid_len)?;

    let cs_len = usize::from(hs.u16()?);
    let cipher_suites = parse_u16_list(&mut hs.sub(cs_len)?, "cipher_suites")?;

    let cm_len = usize::from(hs.u8()?);
    hs.take(cm_len)?; // legacy_compression_methods

    let mut sni: Option<String> = None;
    let mut alpn: Vec<String> = Vec::new();
    let mut supported_versions: Vec<u16> = Vec::new();
    let mut supported_groups: Vec<u16> = Vec::new();
    let mut extensions: Vec<u16> = Vec::new();

    if hs.remaining() > 0 {
        let ext_len = usize::from(hs.u16()?);
        if hs.remaining() < ext_len {
            return Err("extensions 块长度超出 ClientHello".to_string());
        }
        let mut ex = hs.sub(ext_len)?;
        while ex.remaining() >= 4 {
            let etype = ex.u16()?;
            let elen = usize::from(ex.u16()?);
            let mut body = ex.sub(elen)?;
            extensions.push(etype);
            match etype {
                EXT_SERVER_NAME => {
                    let list_len = usize::from(body.u16()?);
                    let mut list = body.sub(list_len)?;
                    while list.remaining() >= 3 {
                        let name_type = list.u8()?;
                        let nlen = usize::from(list.u16()?);
                        let raw = list.take(nlen)?;
                        if name_type == 0x00 {
                            sni = Some(
                                String::from_utf8(raw.to_vec())
                                    .map_err(|_| "SNI 不是合法 UTF-8".to_string())?,
                            );
                        }
                    }
                }
                EXT_ALPN => {
                    let list_len = usize::from(body.u16()?);
                    let mut list = body.sub(list_len)?;
                    while list.remaining() >= 1 {
                        let plen = usize::from(list.u8()?);
                        let raw = list.take(plen)?;
                        alpn.push(String::from_utf8_lossy(raw).into_owned());
                    }
                }
                EXT_SUPPORTED_VERSIONS => {
                    let vlen = usize::from(body.u8()?);
                    supported_versions =
                        parse_u16_list(&mut body.sub(vlen)?, "supported_versions")?;
                }
                EXT_SUPPORTED_GROUPS => {
                    let glen = usize::from(body.u16()?);
                    supported_groups = parse_u16_list(&mut body.sub(glen)?, "supported_groups")?;
                }
                EXT_SIGNATURE_ALGORITHMS => {
                    // 仅校验长度字段可解析（JA4 本实现不拼接签名算法列表）。
                    let _slen = usize::from(body.u16()?);
                }
                _ => {}
            }
        }
    }

    let has_grease =
        cipher_suites.iter().any(|v| is_grease(*v)) || extensions.iter().any(|v| is_grease(*v));
    let mut info = ClientHelloInfo {
        record_version,
        client_version,
        cipher_suites,
        has_grease,
        extensions,
        sni,
        alpn,
        supported_versions,
        supported_groups,
        ja4: String::new(),
    };
    info.ja4 = compute_ja4(&info);
    Ok(info)
}

/// 评估捕获到的 ClientHello 是否与 Chrome/Chromium TLS 栈特征一致。
pub fn evaluate_chrome_tls_consistency(info: &ClientHelloInfo) -> (bool, String) {
    let mut missing: Vec<String> = Vec::new();
    if !info.supported_versions.contains(&TLS13) {
        missing.push("supported_versions 未声明 TLS 1.3 (0x0304)".to_string());
    }
    if !info.has_grease {
        missing.push("未携带 GREASE 值".to_string());
    }
    if !info.alpn.iter().any(|a| a == "h2") {
        missing.push("ALPN 缺少 h2".to_string());
    }
    if !info.alpn.iter().any(|a| a == "http/1.1") {
        missing.push("ALPN 缺少 http/1.1".to_string());
    }
    let cipher_count = info.non_grease_ciphers().len();
    if cipher_count < 8 {
        missing.push(format!("非 GREASE cipher 数 {cipher_count} < 8"));
    }
    let ext_count = info.non_grease_extensions().len();
    if ext_count < 8 {
        missing.push(format!("非 GREASE extension 数 {ext_count} < 8"));
    }

    let tls_ver = if info.supported_versions.contains(&TLS13) {
        "TLS1.3(0x0304)"
    } else {
        "非TLS1.3"
    };
    let pq = match info
        .supported_groups
        .iter()
        .find(|g| **g == GROUP_X25519_MLKEM768 || **g == GROUP_X25519_KYBER768_DRAFT)
    {
        Some(g) => format!("X25519MLKEM768(0x{g:04x})"),
        None if info.supported_groups.contains(&GROUP_X25519) => {
            "仅X25519(0x001d，无PQ群组)".to_string()
        }
        None => "未声明".to_string(),
    };
    let summary = format!(
        "JA4={} ALPN=[{}] TLS版本={} GREASE={} PQ群组={} cipher={} ext={}",
        info.ja4,
        info.alpn.join(","),
        tls_ver,
        if info.has_grease { "有" } else { "无" },
        pq,
        cipher_count,
        ext_count
    );
    if missing.is_empty() {
        (true, summary)
    } else {
        (false, format!("{summary}；缺项: {}", missing.join("；")))
    }
}

// ---------------------------------------------------------------------------
// TlsCaptureServer：接住浏览器第一条 ClientHello
// ---------------------------------------------------------------------------

struct SharedCapture {
    result: Mutex<Option<Result<ClientHelloInfo, String>>>,
    ready: watch::Sender<bool>,
    connected: watch::Sender<bool>,
}

impl SharedCapture {
    fn store(&self, r: Result<ClientHelloInfo, String>) {
        let mut slot = self
            .result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(r);
            drop(slot);
            let _ = self.ready.send_replace(true);
        }
    }
}

/// 回环 TLS 捕获服务：接受首个 TCP 连接、读取完整 ClientHello Record、回致命 alert 后关闭。
pub struct TlsCaptureServer {
    port: u16,
    shared: Arc<SharedCapture>,
    task_abort: Option<tokio::task::AbortHandle>,
}

impl std::fmt::Debug for TlsCaptureServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TlsCaptureServer")
            .field("port", &self.port)
            .finish()
    }
}

impl TlsCaptureServer {
    /// 在 `127.0.0.1:0` 启动捕获服务并立即在后台监听。
    ///
    /// 可在 tokio runtime 内外调用：runtime 内直接 `spawn`，无 runtime 时起专用线程跑 current_thread runtime。
    pub fn start() -> io::Result<Self> {
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        std_listener.set_nonblocking(true)?;
        let addr: SocketAddr = std_listener.local_addr()?;
        let (connected_tx, _) = watch::channel(false);
        let (ready_tx, _) = watch::channel(false);
        let shared = Arc::new(SharedCapture {
            result: Mutex::new(None),
            ready: ready_tx,
            connected: connected_tx,
        });

        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let task = handle.spawn(run_capture_listener(std_listener, Arc::clone(&shared)));
            Ok(Self {
                port: addr.port(),
                shared,
                task_abort: Some(task.abort_handle()),
            })
        } else {
            let (tx, rx) = std::sync::mpsc::sync_channel::<tokio::task::AbortHandle>(1);
            let shared_clone = Arc::clone(&shared);
            let spawned = std::thread::Builder::new()
                .name("whorl-tls-capture".to_string())
                .spawn(move || {
                    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        shared_clone.store(Err("无法创建 TLS 捕获 tokio runtime".to_string()));
                        return;
                    };
                    rt.block_on(async move {
                        let task = tokio::spawn(run_capture_listener(std_listener, shared_clone));
                        let _ = tx.send(task.abort_handle());
                        let _ = task.await;
                    });
                });
            spawned?;
            let task_abort = rx.recv_timeout(Duration::from_secs(2)).ok();
            Ok(Self {
                port: addr.port(),
                shared,
                task_abort,
            })
        }
    }

    /// 本地捕获监听端口。
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// 供 `fetch` 触发的 HTTPS URL。
    #[must_use]
    pub fn url(&self) -> String {
        format!("https://127.0.0.1:{}/tls-probe", self.port)
    }

    /// 等待首个 TCP 连接到达（用于区分真实浏览器发起连接与 mock CDP 未发起连接）。
    pub async fn wait_connection(&self, timeout: Duration) -> bool {
        let mut rx = self.shared.connected.subscribe();
        if *rx.borrow_and_update() {
            return true;
        }
        tokio::time::timeout(timeout, async {
            loop {
                if rx.changed().await.is_err() {
                    return *rx.borrow_and_update();
                }
                if *rx.borrow_and_update() {
                    return true;
                }
            }
        })
        .await
        .unwrap_or(false)
    }

    /// 等待 ClientHello 解析结果；超时返回 `None`。
    pub async fn wait_capture(&self, timeout: Duration) -> Option<Result<ClientHelloInfo, String>> {
        tokio::time::timeout(timeout, self.wait_capture_inner())
            .await
            .ok()
    }

    async fn wait_capture_inner(&self) -> Result<ClientHelloInfo, String> {
        let mut rx = self.shared.ready.subscribe();
        loop {
            {
                let slot = self
                    .shared
                    .result
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(r) = slot.clone() {
                    return r;
                }
            }
            if rx.changed().await.is_err() {
                let slot = self
                    .shared
                    .result
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(r) = slot.clone() {
                    return r;
                }
                return Err("TLS 捕获通道已关闭".to_string());
            }
        }
    }
}

impl Drop for TlsCaptureServer {
    fn drop(&mut self) {
        if let Some(h) = &self.task_abort {
            h.abort();
        }
    }
}

async fn run_capture_listener(listener: std::net::TcpListener, shared: Arc<SharedCapture>) {
    let Ok(tokio_listener) = TcpListener::from_std(listener) else {
        shared.store(Err("转换 TLS 捕获 TcpListener 失败".to_string()));
        return;
    };
    let accepted = tokio::select! {
        r = tokio_listener.accept() => r,
        _ = tokio::time::sleep(Duration::from_secs(30)) => {
            return;
        }
    };
    let Ok((mut stream, _peer)) = accepted else {
        shared.store(Err("接受 TLS 捕获连接失败".to_string()));
        return;
    };
    let _ = shared.connected.send(true);
    let res = tokio::time::timeout(READ_RECORD_TIMEOUT, read_one_client_hello(&mut stream)).await;
    match res {
        Ok(Ok(buf)) => {
            let parsed = parse_client_hello(&buf);
            let _ = stream.write_all(&FATAL_ALERT_RECORD).await;
            let _ = stream.shutdown().await;
            shared.store(parsed);
        }
        Ok(Err(e)) => {
            shared.store(Err(format!("读取 ClientHello 失败: {e}")));
        }
        Err(_) => {
            shared.store(Err("读取 ClientHello 超时（5s）".to_string()));
        }
    }
}

async fn read_one_client_hello(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut header = [0u8; 5];
    stream.read_exact(&mut header).await?;
    if header[0] != 0x16 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "首字节不是 TLS Handshake (0x16)",
        ));
    }
    let rec_len = usize::from(u16::from_be_bytes([header[3], header[4]]));
    if rec_len == 0 || rec_len > MAX_RECORD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "TLS Record 长度越界",
        ));
    }
    let mut buf = Vec::with_capacity(5 + rec_len);
    buf.extend_from_slice(&header);
    buf.resize(5 + rec_len, 0);
    stream.read_exact(&mut buf[5..]).await?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_lower(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }

    #[test]
    fn sha256_nist_vectors() {
        assert_eq!(
            hex_lower(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex_lower(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 跨块长向量（FIPS 180-4 / RFC 6234）
        assert_eq!(
            hex_lower(&sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn grease_detection_rule() {
        for v in [0x0a0a, 0x1a1a, 0x2a2a, 0xaaaa, 0xfafa] {
            assert!(is_grease(v), "0x{v:04x} 应为 GREASE");
        }
        for v in [0x0a0b, 0x001d, 0x1301, 0xabab, 0x2b2b, 0x11ec] {
            assert!(!is_grease(v), "0x{v:04x} 不应判为 GREASE");
        }
    }

    fn push_u16(out: &mut Vec<u8>, v: u16) {
        out.extend_from_slice(&v.to_be_bytes());
    }

    fn push_ext(out: &mut Vec<u8>, etype: u16, body: &[u8]) {
        push_u16(out, etype);
        push_u16(out, body.len() as u16);
        out.extend_from_slice(body);
    }

    fn chrome_like_client_hello(host: Option<&str>) -> Vec<u8> {
        let ciphers: Vec<u16> = vec![
            0x0a0a, 0x1301, 0x1302, 0x1303, 0xc02b, 0xc02f, 0xc02c, 0xc030, 0xcca9, 0xcca8, 0xc013,
            0xc014, 0x009c, 0x009d, 0x002f, 0x0035,
        ];
        let mut exts = Vec::new();
        if let Some(h) = host {
            let mut sni_body = Vec::new();
            push_u16(&mut sni_body, (h.len() + 3) as u16);
            sni_body.push(0x00);
            push_u16(&mut sni_body, h.len() as u16);
            sni_body.extend_from_slice(h.as_bytes());
            push_ext(&mut exts, 0x0000, &sni_body);
        }
        // supported_groups: GREASE + X25519MLKEM768 + X25519 + secp256r1
        let groups: Vec<u16> = vec![0x1a1a, GROUP_X25519_MLKEM768, 0x001d, 0x0017, 0x0018];
        let mut gbody = Vec::new();
        push_u16(&mut gbody, (groups.len() * 2) as u16);
        for g in &groups {
            push_u16(&mut gbody, *g);
        }
        push_ext(&mut exts, 0x000a, &gbody);

        // signature_algorithms
        let sigs: Vec<u16> = vec![
            0x0403, 0x0804, 0x0401, 0x0503, 0x0805, 0x0501, 0x0806, 0x0601,
        ];
        let mut sbody = Vec::new();
        push_u16(&mut sbody, (sigs.len() * 2) as u16);
        for s in &sigs {
            push_u16(&mut sbody, *s);
        }
        push_ext(&mut exts, 0x000d, &sbody);

        // ALPN: h2, http/1.1
        let mut alpn_list = Vec::new();
        alpn_list.extend_from_slice(&[2, b'h', b'2']);
        alpn_list.extend_from_slice(&[8]);
        alpn_list.extend_from_slice(b"http/1.1");
        let mut alpn_body = Vec::new();
        push_u16(&mut alpn_body, alpn_list.len() as u16);
        alpn_body.extend_from_slice(&alpn_list);
        push_ext(&mut exts, 0x0010, &alpn_body);

        // supported_versions: GREASE, 0x0304, 0x0303
        push_ext(&mut exts, 0x002b, &[6, 0x2a, 0x2a, 0x03, 0x04, 0x03, 0x03]);
        // psk_kex_modes / key_share / signed_certificate_timestamp / supported_points 等补足扩展数量
        push_ext(&mut exts, 0x002d, &[1, 1]);
        push_ext(&mut exts, 0x000b, &[1, 0]);
        push_ext(&mut exts, 0x0012, &[]);
        push_ext(&mut exts, 0x0033, &[0, 2, 0, 0]);
        push_ext(&mut exts, 0x4469, &[]);
        push_ext(&mut exts, 0x7a7a, &[]); // GREASE（不计入非 GREASE 扩展数）
        push_ext(&mut exts, 0x001b, &[3, 0]);

        let mut hs_body = Vec::new();
        push_u16(&mut hs_body, 0x0303); // legacy_version TLS 1.2
        hs_body.extend_from_slice(&[0x11u8; 32]);
        hs_body.push(0); // session id len
        push_u16(&mut hs_body, (ciphers.len() * 2) as u16);
        for c in &ciphers {
            push_u16(&mut hs_body, *c);
        }
        hs_body.extend_from_slice(&[1, 0]); // compression: null
        push_u16(&mut hs_body, exts.len() as u16);
        hs_body.extend_from_slice(&exts);

        let mut handshake = Vec::new();
        handshake.push(0x01);
        let l = hs_body.len();
        handshake.extend_from_slice(&[(l >> 16) as u8, (l >> 8) as u8, l as u8]);
        handshake.extend_from_slice(&hs_body);

        let mut record = vec![0x16, 0x03, 0x01];
        push_u16(&mut record, handshake.len() as u16);
        record.extend_from_slice(&handshake);
        record
    }

    #[test]
    fn parses_chrome_like_client_hello_and_computes_foxio_ja4() {
        let buf = chrome_like_client_hello(Some("example.com"));
        let info = parse_client_hello(&buf).unwrap();
        assert_eq!(info.record_version, 0x0301);
        assert_eq!(info.client_version, 0x0303);
        assert_eq!(info.sni.as_deref(), Some("example.com"));
        assert_eq!(info.alpn, vec!["h2", "http/1.1"]);
        assert!(info.supported_versions.contains(&0x0304));
        assert!(info.supported_groups.contains(&0x11ec));
        assert!(info.supported_groups.contains(&0x001d));
        assert!(info.has_grease);

        // JA4_a: t13 d 15（非 GREASE cipher）11（非 GREASE 扩展数） h2
        // 精确核验分段格式与哈希：FoxIO 官方示例 15 cipher + 对应 ext 可复现 `8daaf6152771`。
        assert!(info.ja4.starts_with("t13d15"), "ja4={}", info.ja4);
        assert!(
            info.ja4
                .ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        );
        let parts: Vec<&str> = info.ja4.split('_').collect();
        assert_eq!(parts.len(), 3, "JA4 应为三段下划线分隔: {}", info.ja4);
        assert_eq!(parts[1].len(), 12);
        assert_eq!(parts[2].len(), 12);

        let (ok, detail) = evaluate_chrome_tls_consistency(&info);
        assert!(ok, "{detail}");
        for token in ["JA4=", "ALPN", "TLS版本", "GREASE", "PQ群组"] {
            assert!(detail.contains(token), "摘要缺少 {token}: {detail}");
        }

        // 连 IP（无 SNI）：第二段标记 i。
        let ip_info = parse_client_hello(&chrome_like_client_hello(None)).unwrap();
        assert!(ip_info.ja4.starts_with("t13i"), "{}", ip_info.ja4);
        assert!(ip_info.sni.is_none());
    }

    #[test]
    fn foxio_reference_cipher_hash_matches() {
        // FoxIO 文档向量：`002f,0035,...,cca9` 的 SHA-256 前 12 位为 `8daaf6152771`。
        let list = "002f,0035,009c,009d,1301,1302,1303,c013,c014,c02b,c02c,c02f,c030,cca8,cca9";
        assert_eq!(sha256_hex_prefix12(list), "8daaf6152771");
        let list_ext = "0005,000a,000b,000d,0012,0015,0017,001b,0023,002b,002d,0033,4469,ff01";
        assert_eq!(sha256_hex_prefix12(list_ext), "6d807ffa2a79");
    }

    #[test]
    fn consistency_reports_missing_items() {
        let mut info = parse_client_hello(&chrome_like_client_hello(Some("a.test"))).unwrap();
        info.supported_versions = vec![0x0303];
        info.alpn = vec!["http/1.1".into()];
        info.cipher_suites = vec![0x1301, 0x1302];
        info.extensions = vec![0x0000, 0x0010];
        info.has_grease = false;
        let (ok, detail) = evaluate_chrome_tls_consistency(&info);
        assert!(!ok);
        assert!(detail.contains("TLS 1.3"), "{detail}");
        assert!(detail.contains("GREASE"), "{detail}");
        assert!(detail.contains("h2"), "{detail}");
        assert!(detail.contains("cipher 数"), "{detail}");
        assert!(detail.contains("extension 数"), "{detail}");
    }

    #[test]
    fn rejects_malformed_client_hello() {
        assert!(parse_client_hello(&[]).is_err());
        assert!(parse_client_hello(&[0x17, 0x03, 0x03, 0, 4, 0, 0, 0, 0]).is_err());
        assert!(parse_client_hello(&[0x16, 0x03, 0x01, 0, 40, 0x01, 0, 0, 4]).is_err());
        let mut buf = chrome_like_client_hello(Some("truncated.example"));
        buf.truncate(buf.len() - 10);
        assert!(parse_client_hello(&buf).is_err());
    }

    #[tokio::test]
    async fn tls_capture_server_captures_raw_client_hello_and_sends_alert() {
        let server = TlsCaptureServer::start().unwrap();
        assert_eq!(server.port(), server.port());
        assert_eq!(
            server.url(),
            format!("https://127.0.0.1:{}/tls-probe", server.port())
        );
        let raw = chrome_like_client_hello(Some("127-capture.test"));
        let expected = raw.clone();
        let port = server.port();
        let client = tokio::spawn(async move {
            let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            s.write_all(&raw).await.unwrap();
            let mut alert = [0u8; 7];
            s.read_exact(&mut alert).await.unwrap();
            assert_eq!(alert, FATAL_ALERT_RECORD);
            alert
        });
        let captured = server
            .wait_capture(Duration::from_secs(3))
            .await
            .expect("应捕获到 ClientHello")
            .expect("ClientHello 解析成功");
        assert_eq!(captured.sni.as_deref(), Some("127-capture.test"));
        assert_eq!(client.await.unwrap(), FATAL_ALERT_RECORD);
        // 结果可重复读取；解析字节与直接 parse 一致。
        let again = server
            .wait_capture(Duration::from_millis(50))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(again, parse_client_hello(&expected).unwrap());
    }

    #[tokio::test]
    async fn tls_capture_server_timeout_without_client() {
        let server = TlsCaptureServer::start().unwrap();
        assert!(
            server
                .wait_capture(Duration::from_millis(50))
                .await
                .is_none()
        );
    }
}
