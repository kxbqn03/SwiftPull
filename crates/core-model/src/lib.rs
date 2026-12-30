use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use thiserror::Error;
use uuid::Uuid;

pub type TaskId = String;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MAX_THREADS: u8 = 128;

pub fn new_task_id() -> TaskId {
    Uuid::new_v4().simple().to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    #[default]
    Native,
    Aria2,
    Motrix,
    Gopeed,
    Idm,
}

impl BackendKind {
    pub const ALL: [BackendKind; 5] = [
        BackendKind::Native,
        BackendKind::Aria2,
        BackendKind::Motrix,
        BackendKind::Gopeed,
        BackendKind::Idm,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BackendKind::Native => "Native Rust",
            BackendKind::Aria2 => "Aria2",
            BackendKind::Motrix => "Motrix",
            BackendKind::Gopeed => "Gopeed",
            BackendKind::Idm => "IDM",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            BackendKind::Native => "Rust",
            BackendKind::Aria2 => "Aria2",
            BackendKind::Motrix => "Motrix",
            BackendKind::Gopeed => "Gopeed",
            BackendKind::Idm => "IDM",
        }
    }

    pub fn is_external(self) -> bool {
        !matches!(self, BackendKind::Native)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    Probing,
    Downloading,
    Paused,
    Verifying,
    Completed,
    Failed,
    DispatchedExternal,
}

impl TaskStatus {
    pub fn label(self) -> &'static str {
        match self {
            TaskStatus::Queued => "排队中",
            TaskStatus::Probing => "探测中",
            TaskStatus::Downloading => "下载中",
            TaskStatus::Paused => "已暂停",
            TaskStatus::Verifying => "校验中",
            TaskStatus::Completed => "已完成",
            TaskStatus::Failed => "失败",
            TaskStatus::DispatchedExternal => "已推送外部",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            TaskStatus::Queued
                | TaskStatus::Probing
                | TaskStatus::Downloading
                | TaskStatus::Verifying
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SourceOrigin {
    #[default]
    Manual,
    LinkSwiftAria2,
    LinkSwiftGopeed,
    LinkSwiftIdm,
    QuarkParser,
    BaiduParser,
    GitHubParser,
    BitTorrent,
    Metalink,
    FtpSftp,
}

impl SourceOrigin {
    pub fn label(self) -> &'static str {
        match self {
            SourceOrigin::Manual => "手动",
            SourceOrigin::LinkSwiftAria2 => "LinkSwift/Aria2",
            SourceOrigin::LinkSwiftGopeed => "LinkSwift/Gopeed",
            SourceOrigin::LinkSwiftIdm => "LinkSwift/IDM",
            SourceOrigin::QuarkParser => "夸克网盘",
            SourceOrigin::BaiduParser => "百度网盘",
            SourceOrigin::GitHubParser => "GitHub 加速",
            SourceOrigin::BitTorrent => "BT / 磁力",
            SourceOrigin::Metalink => "Metalink",
            SourceOrigin::FtpSftp => "FTP / SFTP",
        }
    }
}

pub fn is_magnet_url(input: &str) -> bool {
    let t = input.trim().to_ascii_lowercase();
    t.starts_with("magnet:?") || t.starts_with("magnet:")
}

/// Extracts a 40-char lowercase hex BitTorrent InfoHash from a `magnet:` URI.
/// Supports both 40-char hex and 32-char Base32 (`RFC 4648`) `urn:btih:` encodings.
pub fn extract_magnet_info_hash(magnet: &str) -> Option<String> {
    let lower = magnet.trim().to_ascii_lowercase();
    let idx = lower.find("urn:btih:")?;
    let rest = &lower[idx + "urn:btih:".len()..];
    let token = rest
        .split(['&', '#', ' ', '\t', '\r', '\n'])
        .next()?
        .trim();
    if token.len() == 40 && token.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(token.to_string());
    }
    if token.len() == 32 {
        let bytes = decode_base32_nopad(token)?;
        if bytes.len() == 20 {
            let mut hex = String::with_capacity(40);
            for b in bytes {
                use std::fmt::Write as _;
                let _ = write!(&mut hex, "{b:02x}");
            }
            return Some(hex);
        }
    }
    None
}

fn decode_base32_nopad(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() * 5) / 8);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for ch in input.bytes() {
        let val: u8 = match ch {
            b'a'..=b'z' => ch - b'a',
            b'A'..=b'Z' => ch - b'A',
            b'2'..=b'7' => ch - b'2' + 26,
            _ => return None,
        };
        buf = (buf << 5) | (val as u32);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

pub fn is_torrent_target(input: &str) -> bool {
    let t = input.trim();
    let lower = t.to_ascii_lowercase();
    let no_query = lower
        .split('#')
        .next()
        .unwrap_or(&lower)
        .split('?')
        .next()
        .unwrap_or(&lower);
    no_query.ends_with(".torrent")
}

pub fn is_metalink_target(input: &str) -> bool {
    let t = input.trim();
    let lower = t.to_ascii_lowercase();
    let no_query = lower
        .split('#')
        .next()
        .unwrap_or(&lower)
        .split('?')
        .next()
        .unwrap_or(&lower);
    no_query.ends_with(".metalink") || no_query.ends_with(".meta4")
}

pub fn is_ftp_or_sftp_url(input: &str) -> bool {
    let lower = input.trim().to_ascii_lowercase();
    lower.starts_with("ftp://") || lower.starts_with("sftp://")
}

pub fn requires_aria2_compatible_backend(input: &str) -> bool {
    is_magnet_url(input)
        || is_torrent_target(input)
        || is_metalink_target(input)
        || is_ftp_or_sftp_url(input)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "algo", content = "value", rename_all = "snake_case")]
pub enum HashSpec {
    Sha256(String),
    Sha512Base64(String),
}

impl HashSpec {
    pub fn display_label(&self) -> String {
        match self {
            HashSpec::Sha256(v) => format!("SHA-256: {v}"),
            HashSpec::Sha512Base64(v) => format!("SHA-512(b64): {v}"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub url: String,
    #[serde(default)]
    pub mirror_urls: Vec<String>,
    pub filename: Option<String>,
    pub save_dir: PathBuf,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default = "default_threads")]
    pub threads: u8,
    #[serde(default)]
    pub backend: BackendKind,
    pub proxy: Option<String>,
    pub expected_hash: Option<HashSpec>,
    #[serde(default)]
    pub origin: SourceOrigin,
}

fn default_threads() -> u8 {
    16
}

impl DownloadRequest {
    pub fn new(url: impl Into<String>, save_dir: PathBuf) -> Self {
        Self {
            url: url.into(),
            mirror_urls: Vec::new(),
            filename: None,
            save_dir,
            headers: HashMap::new(),
            threads: default_threads(),
            backend: BackendKind::Native,
            proxy: None,
            expected_hash: None,
            origin: SourceOrigin::Manual,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SegmentStatus {
    Pending,
    Active,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentState {
    pub index: u32,
    pub start: u64,
    pub end: u64,
    pub downloaded: u64,
    pub status: SegmentStatus,
}

impl SegmentState {
    pub fn total_len(&self) -> u64 {
        if self.end >= self.start {
            self.end - self.start + 1
        } else {
            0
        }
    }

    pub fn progress(&self) -> f32 {
        let len = self.total_len();
        if len == 0 {
            return if self.status == SegmentStatus::Done {
                1.0
            } else {
                0.0
            };
        }
        (self.downloaded as f32 / len as f32).clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadTask {
    pub id: TaskId,
    pub url: String,
    #[serde(default)]
    pub mirror_urls: Vec<String>,
    pub filename: String,
    pub save_dir: PathBuf,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    pub threads: u8,
    pub backend: BackendKind,
    pub origin: SourceOrigin,
    pub proxy: Option<String>,
    pub expected_hash: Option<HashSpec>,
    pub status: TaskStatus,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub eta_secs: Option<u64>,
    pub active_threads: u8,
    #[serde(default)]
    pub segments: Vec<SegmentState>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub range_supported: bool,
    pub external_gid: Option<String>,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl DownloadTask {
    pub fn from_request(id: TaskId, req: DownloadRequest) -> Self {
        let now = Utc::now();
        let filename = req
            .filename
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| infer_filename_from_url(&req.url));
        Self {
            id,
            url: req.url,
            mirror_urls: req.mirror_urls,
            filename,
            save_dir: req.save_dir,
            headers: req.headers,
            threads: req.threads.clamp(1, MAX_THREADS),
            backend: req.backend,
            origin: req.origin,
            proxy: req.proxy,
            expected_hash: req.expected_hash,
            status: TaskStatus::Queued,
            total_bytes: None,
            downloaded_bytes: 0,
            speed_bps: 0,
            eta_secs: None,
            active_threads: 0,
            segments: Vec::new(),
            etag: None,
            last_modified: None,
            range_supported: false,
            external_gid: None,
            error: None,
            created_at: now,
            updated_at: now,
        }
    }

    pub fn progress_ratio(&self) -> f32 {
        match self.total_bytes {
            Some(total) if total > 0 => (self.downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0),
            _ if self.status == TaskStatus::Completed => 1.0,
            _ => 0.0,
        }
    }

    pub fn final_path(&self) -> PathBuf {
        self.save_dir.join(&self.filename)
    }

    pub fn part_path(&self) -> PathBuf {
        self.save_dir.join(format!("{}.swp", self.filename))
    }

    pub fn to_request(&self) -> DownloadRequest {
        DownloadRequest {
            url: self.url.clone(),
            mirror_urls: self.mirror_urls.clone(),
            filename: Some(self.filename.clone()),
            save_dir: self.save_dir.clone(),
            headers: self.headers.clone(),
            threads: self.threads,
            backend: self.backend,
            proxy: self.proxy.clone(),
            expected_hash: self.expected_hash.clone(),
            origin: self.origin,
        }
    }
}

pub fn infer_filename_from_url(url: &str) -> String {
    if is_magnet_url(url) {
        return format!("magnet_{}", &new_task_id()[..8]);
    }
    let without_query = url.split('#').next().unwrap_or(url);
    let without_query = without_query.split('?').next().unwrap_or(without_query);
    let candidate = without_query
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();
    let decoded = percent_decode_simple(candidate);
    let sanitized = sanitize_filename(&decoded);
    if sanitized.is_empty() {
        format!("download_{}.bin", &new_task_id()[..8])
    } else {
        sanitized
    }
}

pub fn sanitize_filename(name: &str) -> String {
    let trimmed = name.trim().trim_matches('"').trim_matches('\'');
    let mut out = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control() {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    out.trim_matches('.').trim().to_string()
}

fn percent_decode_simple(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcEndpointConfig {
    pub url: String,
    #[serde(default)]
    pub secret: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_start_managed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GopeedEndpointConfig {
    pub base_url: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_start_managed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdmConfig {
    pub exe_path: Option<PathBuf>,
    pub ef2_export_dir: Option<PathBuf>,
    pub bridge_port: Option<u16>,
    #[serde(default = "default_true")]
    pub prefer_ef2_with_headers: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GlassMaterial {
    #[default]
    LiquidGlass,
    Mica,
    Opaque,
}

impl GlassMaterial {
    pub const ALL: [GlassMaterial; 3] = [Self::LiquidGlass, Self::Mica, Self::Opaque];

    pub fn label(self) -> &'static str {
        match self {
            GlassMaterial::LiquidGlass => "液态玻璃",
            GlassMaterial::Mica => "云母 Mica",
            GlassMaterial::Opaque => "纯色实底",
        }
    }

    pub fn next(self) -> Self {
        match self {
            GlassMaterial::LiquidGlass => GlassMaterial::Mica,
            GlassMaterial::Mica => GlassMaterial::Opaque,
            GlassMaterial::Opaque => GlassMaterial::LiquidGlass,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub default_save_dir: PathBuf,
    pub default_threads: u8,
    pub max_concurrent_tasks: usize,
    pub default_backend: BackendKind,
    pub proxy_url: Option<String>,
    pub speed_limit_kbps: u64,
    pub rpc_host: String,
    pub rpc_port: u16,
    pub rpc_secret: String,
    pub rpc_enabled: bool,
    pub dark_mode: bool,
    #[serde(default)]
    pub glass_material: GlassMaterial,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default = "default_github_mirrors")]
    pub github_mirrors: Vec<String>,
    pub aria2: RpcEndpointConfig,
    pub motrix: RpcEndpointConfig,
    pub gopeed: GopeedEndpointConfig,
    pub idm: IdmConfig,
}

fn default_github_mirrors() -> Vec<String> {
    vec!["https://ghproxy.net/".to_string()]
}

impl Default for AppConfig {
    fn default() -> Self {
        let default_save_dir = std::env::var_os("USERPROFILE")
            .map(|p| PathBuf::from(p).join("Downloads"))
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            default_save_dir,
            default_threads: 16,
            max_concurrent_tasks: 3,
            default_backend: BackendKind::Native,
            proxy_url: None,
            speed_limit_kbps: 0,
            rpc_host: "127.0.0.1".to_string(),
            rpc_port: 16888,
            rpc_secret: String::new(),
            rpc_enabled: true,
            dark_mode: true,
            glass_material: GlassMaterial::LiquidGlass,
            auto_check_updates: true,
            github_mirrors: default_github_mirrors(),
            aria2: RpcEndpointConfig {
                url: "http://127.0.0.1:6800/jsonrpc".to_string(),
                secret: String::new(),
                enabled: true,
                auto_start_managed: true,
            },
            motrix: RpcEndpointConfig {
                url: "http://127.0.0.1:16800/jsonrpc".to_string(),
                secret: String::new(),
                enabled: true,
                auto_start_managed: true,
            },
            gopeed: GopeedEndpointConfig {
                base_url: "http://127.0.0.1:9999".to_string(),
                token: String::new(),
                enabled: true,
                auto_start_managed: true,
            },
            idm: IdmConfig {
                exe_path: None,
                ef2_export_dir: None,
                bridge_port: None,
                prefer_ef2_with_headers: true,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedFile {
    pub url: String,
    #[serde(default)]
    pub mirror_urls: Vec<String>,
    pub filename: String,
    pub size: Option<u64>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    pub expected_hash: Option<HashSpec>,
    pub range_supported: Option<bool>,
    pub origin: SourceOrigin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetdiskEntry {
    pub id: String,
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShareProvider {
    Pan123,
    Quark,
    Tianyi,
    Baidu,
    Lanzou,
}

impl ShareProvider {
    pub fn label(self) -> &'static str {
        match self {
            ShareProvider::Pan123 => "123云盘",
            ShareProvider::Quark => "夸克网盘",
            ShareProvider::Tianyi => "天翼云盘",
            ShareProvider::Baidu => "百度网盘",
            ShareProvider::Lanzou => "蓝奏云",
        }
    }

    pub fn to_origin(self) -> SourceOrigin {
        match self {
            ShareProvider::Quark => SourceOrigin::QuarkParser,
            ShareProvider::Baidu => SourceOrigin::BaiduParser,
            ShareProvider::Pan123 | ShareProvider::Tianyi | ShareProvider::Lanzou => {
                SourceOrigin::Manual
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareFileItem {
    pub provider: ShareProvider,
    pub file_id: String,
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    pub direct_url: Option<String>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub meta: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareParseResult {
    pub provider: ShareProvider,
    pub share_url: String,
    pub passcode: Option<String>,
    pub title: Option<String>,
    pub note: Option<String>,
    pub items: Vec<ShareFileItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncomingPushLog {
    pub id: String,
    pub protocol: String,
    pub origin: SourceOrigin,
    pub filename: String,
    pub url: String,
    pub task_id: Option<TaskId>,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendHealth {
    pub backend: BackendKind,
    pub online: bool,
    pub version: Option<String>,
    pub message: String,
    pub checked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedEngineStatus {
    pub backend: BackendKind,
    pub installed: bool,
    pub running: bool,
    pub binary_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub version: String,
    pub tag_name: String,
    pub release_url: String,
    pub notes: String,
    pub published_at: Option<String>,
    pub asset_name: String,
    pub download_url: String,
    pub asset_size: Option<u64>,
    pub sha256_url: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate {
        current_version: String,
    },
    Available(UpdateInfo),
    Downloading {
        version: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Applying {
        version: String,
    },
    Error(String),
}

#[derive(Debug, Clone, Error)]
pub enum SwiftPullError {
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("io error: {0}")]
    Io(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("backend error ({backend}): {message}")]
    Backend { backend: String, message: String },
    #[error("parser error ({parser}): {message}")]
    Parser { parser: String, message: String },
    #[error("hash mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
    #[error("cancelled")]
    Cancelled,
    #[error("not found: {0}")]
    NotFound(String),
}

pub type AppResult<T> = Result<T, SwiftPullError>;

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_speed(bps: u64) -> String {
    if bps == 0 {
        "0 B/s".to_string()
    } else {
        format!("{}/s", format_bytes(bps))
    }
}

pub fn format_eta(secs: Option<u64>) -> String {
    match secs {
        None => "--".to_string(),
        Some(s) if s < 60 => format!("{s}s"),
        Some(s) if s < 3600 => format!("{}m {:02}s", s / 60, s % 60),
        Some(s) => format!("{}h {:02}m", s / 3600, (s % 3600) / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infer_and_sanitize_filename() {
        assert_eq!(
            infer_filename_from_url("https://example.com/a/b/file%20name.exe?token=123#frag"),
            "file name.exe"
        );
        assert_eq!(sanitize_filename("a:b*c?.zip"), "a_b_c_.zip");
    }

    #[test]
    fn segment_and_task_progress() {
        let seg = SegmentState {
            index: 0,
            start: 0,
            end: 99,
            downloaded: 50,
            status: SegmentStatus::Active,
        };
        assert_eq!(seg.total_len(), 100);
        assert!((seg.progress() - 0.5).abs() < 1e-6);

        let mut task = DownloadTask::from_request(
            "t1".into(),
            DownloadRequest::new("https://example.com/a.bin", PathBuf::from(".")),
        );
        task.total_bytes = Some(200);
        task.downloaded_bytes = 100;
        assert!((task.progress_ratio() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn format_helpers() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.00 MB");
        assert_eq!(format_eta(Some(125)), "2m 05s");
    }

    #[test]
    fn glass_material_default_and_serde_roundtrip() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.glass_material, GlassMaterial::LiquidGlass);
        for mat in GlassMaterial::ALL {
            let json = serde_json::to_string(&mat).unwrap();
            let back: GlassMaterial = serde_json::from_str(&json).unwrap();
            assert_eq!(back, mat);
        }
        assert_eq!(GlassMaterial::LiquidGlass.next(), GlassMaterial::Mica);
        assert_eq!(GlassMaterial::Mica.next(), GlassMaterial::Opaque);
        assert_eq!(GlassMaterial::Opaque.next(), GlassMaterial::LiquidGlass);
    }

    #[test]
    fn extracts_magnet_info_hash_hex_and_base32() {
        let hex_mag = "magnet:?xt=urn:btih:D05FEDE5D825A395BE3D4FA5AD27D4E5D9DD2A8D&dn=Test";
        assert_eq!(
            extract_magnet_info_hash(hex_mag).as_deref(),
            Some("d05fede5d825a395be3d4fa5ad27d4e5d9dd2a8d")
        );
        // Base32 encoding of "0123456789abcdef0123456789abcdef01234567" (20 bytes)
        let b32_mag = "magnet:?xt=urn:btih:AEBAGBAFAYDQQCIKBMGA2DQPCAIREEYU";
        assert_eq!(
            extract_magnet_info_hash(b32_mag).as_deref(),
            Some("0102030405060708090a0b0c0d0e0f1011121314")
        );
        assert_eq!(extract_magnet_info_hash("https://example.com/a.zip"), None);
    }
}
