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
    MediaYtDlp,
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
            SourceOrigin::MediaYtDlp => "媒体解析",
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TaskCategory {
    Software,
    Video,
    Audio,
    Archive,
    Document,
    Image,
    DiskImage,
    Torrent,
    #[default]
    Other,
}

impl TaskCategory {
    pub fn label(self) -> &'static str {
        match self {
            TaskCategory::Software => "软件",
            TaskCategory::Video => "视频",
            TaskCategory::Audio => "音频",
            TaskCategory::Archive => "压缩包",
            TaskCategory::Document => "文档",
            TaskCategory::Image => "图片",
            TaskCategory::DiskImage => "镜像",
            TaskCategory::Torrent => "BT",
            TaskCategory::Other => "其他",
        }
    }

    pub fn subfolder_name(self) -> &'static str {
        match self {
            TaskCategory::Software => "软件安装",
            TaskCategory::Video => "视频影音",
            TaskCategory::Audio => "音频音乐",
            TaskCategory::Archive => "压缩归档",
            TaskCategory::Document => "文档资料",
            TaskCategory::Image => "图片素材",
            TaskCategory::DiskImage => "系统镜像",
            TaskCategory::Torrent => "BT种子",
            TaskCategory::Other => "其他下载",
        }
    }
}

pub fn detect_category(url: &str, filename: &str) -> TaskCategory {
    if is_magnet_url(url) || is_torrent_target(url) || is_torrent_target(filename) {
        return TaskCategory::Torrent;
    }
    let candidate = if !filename.trim().is_empty() {
        filename
    } else {
        url
    };
    let clean = candidate
        .split('#')
        .next()
        .unwrap_or(candidate)
        .split('?')
        .next()
        .unwrap_or(candidate);
    let ext = clean
        .rsplit('.')
        .next()
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "exe" | "msi" | "msix" | "appx" | "dmg" | "pkg" | "deb" | "rpm" | "apk" | "appimage" => {
            TaskCategory::Software
        }
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "ts" => {
            TaskCategory::Video
        }
        "mp3" | "flac" | "wav" | "aac" | "m4a" | "ogg" | "opus" | "wma" => TaskCategory::Audio,
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "bz2" | "zst" | "cab" => TaskCategory::Archive,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "epub" | "csv" => {
            TaskCategory::Document
        }
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "tiff" | "psd" | "ico" => {
            TaskCategory::Image
        }
        "iso" | "img" | "vhd" | "vhdx" | "vmdk" | "ova" | "wim" => TaskCategory::DiskImage,
        "torrent" | "metalink" | "meta4" => TaskCategory::Torrent,
        _ => TaskCategory::Other,
    }
}

pub fn unique_filename_in_dir(save_dir: &std::path::Path, filename: &str) -> String {
    let sanitized = sanitize_filename(filename);
    let base_name = if sanitized.is_empty() {
        filename.trim().to_string()
    } else {
        sanitized
    };
    if !save_dir.join(&base_name).exists() {
        return base_name;
    }
    let (stem, ext) = match base_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() && e.len() <= 10 => {
            (s.to_string(), format!(".{e}"))
        }
        _ => (base_name.clone(), String::new()),
    };
    for i in 1..1000u32 {
        let candidate = format!("{stem} ({i}){ext}");
        if !save_dir.join(&candidate).exists() {
            return candidate;
        }
    }
    format!("{stem}_{}{ext}", &new_task_id()[..6])
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartPlan {
    pub backend: BackendKind,
    pub threads: u8,
    pub category: TaskCategory,
    pub save_dir: PathBuf,
    pub proxy: Option<String>,
    pub route_reason: String,
}

fn is_netdisk_host_or_origin(req: &DownloadRequest) -> bool {
    if matches!(req.origin, SourceOrigin::QuarkParser | SourceOrigin::BaiduParser) {
        return true;
    }
    let lower = req.url.to_ascii_lowercase();
    [
        "quark.cn",
        "baidupcs.com",
        "pan.baidu.com",
        "123pan.com",
        "123pan.cn",
        "123684.com",
        "123865.com",
        "lanzou",
        "ctfile",
        "cloud.189.cn",
    ]
    .iter()
    .any(|h| lower.contains(h))
}

fn is_github_release_like(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("github.com/") && lower.contains("/releases/download/")
}

pub fn decide_smart_plan(req: &DownloadRequest, cfg: &AppConfig) -> SmartPlan {
    let guessed_name = req
        .filename
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| infer_filename_from_url(&req.url));
    let category = detect_category(&req.url, &guessed_name);

    let base_dir = if req.save_dir.as_os_str().is_empty() {
        cfg.default_save_dir.clone()
    } else {
        req.save_dir.clone()
    };
    let save_dir = if cfg.auto_categorize
        && (req.save_dir.as_os_str().is_empty() || base_dir == cfg.default_save_dir)
    {
        base_dir.join(category.subfolder_name())
    } else {
        base_dir
    };

    let (backend, threads, proxy, route_reason) = if requires_aria2_compatible_backend(&req.url) {
        let chosen = if req.backend == BackendKind::Motrix {
            BackendKind::Motrix
        } else {
            BackendKind::Aria2
        };
        let is_bt = is_magnet_url(&req.url) || is_torrent_target(&req.url);
        let is_meta = is_metalink_target(&req.url);
        let prx = if is_bt || is_meta {
            None
        } else {
            req.proxy.clone().or_else(|| cfg.proxy_url.clone())
        };
        let reason = if is_bt {
            format!("智能路由 · BT/磁力 → {} DHT", chosen.short_label())
        } else if is_meta {
            format!("智能路由 · Metalink → {}", chosen.short_label())
        } else {
            format!("智能路由 · FTP/SFTP → {}", chosen.short_label())
        };
        (chosen, 16u8, prx, reason)
    } else if req.manual_backend || !cfg.smart_routing {
        (
            req.backend,
            req.threads.clamp(1, MAX_THREADS),
            req.proxy.clone().or_else(|| cfg.proxy_url.clone()),
            format!("手动指定 · {}", req.backend.short_label()),
        )
    } else if is_netdisk_host_or_origin(req) {
        let t = cfg.default_threads.max(64).min(MAX_THREADS);
        (
            BackendKind::Native,
            t,
            None,
            format!("智能路由 · 网盘直连 {t}T + AIMD"),
        )
    } else if is_github_release_like(&req.url) {
        let t = cfg.default_threads.clamp(16, 32);
        (
            BackendKind::Native,
            t,
            req.proxy.clone().or_else(|| cfg.proxy_url.clone()),
            format!("智能路由 · GitHub 双路竞速 {t}T"),
        )
    } else {
        let t = cfg.default_threads.clamp(8, MAX_THREADS);
        (
            BackendKind::Native,
            t,
            req.proxy.clone().or_else(|| cfg.proxy_url.clone()),
            format!("智能路由 · HTTP {t}T 动态分片"),
        )
    };

    SmartPlan {
        backend,
        threads,
        category,
        save_dir,
        proxy,
        route_reason,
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
    #[serde(default)]
    pub manual_backend: bool,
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
            manual_backend: false,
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
    #[serde(default)]
    pub category: TaskCategory,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub route_reason: Option<String>,
    #[serde(default)]
    pub auto_failover_count: u8,
    #[serde(default = "default_queue_id")]
    pub queue_id: String,
    #[serde(default)]
    pub bt_selected_files: Option<String>,
    #[serde(default)]
    pub bt_sequential: bool,
    #[serde(skip)]
    pub is_dead_magnet: bool,
    #[serde(skip)]
    pub waiting_network: bool,
    pub proxy: Option<String>,
    pub expected_hash: Option<HashSpec>,
    pub status: TaskStatus,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    #[serde(default)]
    pub disk_write_bps: u64,
    #[serde(default)]
    pub peak_speed_bps: u64,
    #[serde(skip)]
    pub net_history: Vec<u64>,
    #[serde(skip)]
    pub disk_history: Vec<u64>,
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
        let category = detect_category(&req.url, &filename);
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
            category,
            priority: 0,
            route_reason: None,
            auto_failover_count: 0,
            queue_id: default_queue_id(),
            bt_selected_files: None,
            bt_sequential: false,
            is_dead_magnet: false,
            waiting_network: false,
            proxy: req.proxy,
            expected_hash: req.expected_hash,
            status: TaskStatus::Queued,
            total_bytes: None,
            downloaded_bytes: 0,
            speed_bps: 0,
            disk_write_bps: 0,
            peak_speed_bps: 0,
            net_history: Vec::new(),
            disk_history: Vec::new(),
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
            manual_backend: true,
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

fn default_queue_id() -> String {
    "default".to_string()
}

fn default_game_limit_kbps() -> u64 {
    2048
}

fn default_remote_drop_pin() -> String {
    "2026".to_string()
}

fn default_mini_hide_secs() -> u64 {
    5
}

fn default_queues() -> Vec<DownloadQueueConfig> {
    vec![
        DownloadQueueConfig {
            id: "default".to_string(),
            name: "默认队列".to_string(),
            max_concurrent: 3,
            speed_limit_kbps: 0,
            schedule_start_hour: None,
            schedule_end_hour: None,
            enabled: true,
        },
        DownloadQueueConfig {
            id: "night".to_string(),
            name: "夜间队列 (01-07点)".to_string(),
            max_concurrent: 5,
            speed_limit_kbps: 0,
            schedule_start_hour: Some(1),
            schedule_end_hour: Some(7),
            enabled: true,
        },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PostQueueAction {
    #[default]
    NotifyOnly,
    None,
    OpenFolder,
    SleepPc,
    ShutdownPc,
}

impl PostQueueAction {
    pub const ALL: [PostQueueAction; 5] = [
        Self::NotifyOnly,
        Self::None,
        Self::OpenFolder,
        Self::SleepPc,
        Self::ShutdownPc,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PostQueueAction::NotifyOnly => "系统通知",
            PostQueueAction::None => "无动作",
            PostQueueAction::OpenFolder => "打开目录",
            PostQueueAction::SleepPc => "完成后休眠",
            PostQueueAction::ShutdownPc => "完成后关机",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SiteProxyMode {
    #[default]
    Auto,
    Direct,
    ForceProxy,
}

impl SiteProxyMode {
    pub fn label(self) -> &'static str {
        match self {
            SiteProxyMode::Auto => "自动",
            SiteProxyMode::Direct => "强制直连",
            SiteProxyMode::ForceProxy => "强制代理",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteRule {
    pub id: String,
    pub domain_pattern: String,
    pub backend: Option<BackendKind>,
    pub threads: Option<u8>,
    #[serde(default)]
    pub proxy_mode: SiteProxyMode,
    pub save_dir: Option<PathBuf>,
    #[serde(default)]
    pub speed_limit_kbps: u64,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadQueueConfig {
    pub id: String,
    pub name: String,
    pub max_concurrent: usize,
    #[serde(default)]
    pub speed_limit_kbps: u64,
    pub schedule_start_hour: Option<u8>,
    pub schedule_end_hour: Option<u8>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RssFeedConfig {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub keyword_filter: String,
    pub save_dir: Option<PathBuf>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParserPluginRule {
    pub name: String,
    pub domain_pattern: String,
    pub mirror_prefix: Option<String>,
    #[serde(default)]
    pub force_direct: bool,
    #[serde(default)]
    pub headers: HashMap<String, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DownloadStats {
    pub total_downloaded_bytes: u64,
    pub completed_count: usize,
    pub failed_count: usize,
    pub active_count: usize,
    pub peak_speed_bps: u64,
    pub by_backend: Vec<(BackendKind, usize, u64)>,
    pub by_category: Vec<(TaskCategory, usize, u64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtFileItem {
    pub index: u32,
    pub path: String,
    pub length: u64,
    pub completed_length: u64,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BtPeerInfo {
    pub ip: String,
    pub port: u16,
    pub download_speed: u64,
    pub upload_speed: u64,
    pub seeder: bool,
    pub peer_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaFormatItem {
    pub format_id: String,
    pub ext: String,
    pub resolution: String,
    pub filesize: Option<u64>,
    pub vcodec: String,
    pub acodec: String,
    pub note: String,
    #[serde(default)]
    pub fps: Option<f64>,
    #[serde(default)]
    pub tbr_kbps: Option<f64>,
    #[serde(default)]
    pub stream_kind: String,
    #[serde(default)]
    pub direct_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaProbeResult {
    pub url: String,
    pub title: String,
    pub uploader: Option<String>,
    pub duration_secs: Option<u64>,
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub upload_date: Option<String>,
    #[serde(default)]
    pub view_count: Option<u64>,
    pub formats: Vec<MediaFormatItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SniffedResource {
    pub url: String,
    pub filename: String,
    pub category: TaskCategory,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TorrentSearchResult {
    pub title: String,
    pub magnet: String,
    pub size_bytes: u64,
    pub seeders: u32,
    pub leechers: u32,
    pub source: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub info_hash: String,
    #[serde(default)]
    pub page_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WebDavConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

pub fn is_m3u8_url(input: &str) -> bool {
    let lower = input.trim().to_ascii_lowercase();
    let base = lower.split('?').next().unwrap_or(&lower);
    (lower.starts_with("http://") || lower.starts_with("https://")) && base.ends_with(".m3u8")
}

pub fn is_huggingface_url(input: &str) -> bool {
    let lower = input.trim().to_ascii_lowercase();
    lower.contains("huggingface.co/") || lower.contains("hf.co/")
}

/// Extracts the first HTTP/HTTPS URL embedded anywhere inside a share blurb
/// (e.g. Douyin / Bilibili mobile copy-paste text) and trims trailing punctuation.
pub fn extract_first_http_url(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let start = lower
        .find("https://")
        .or_else(|| lower.find("http://"))?;
    let rest = &trimmed[start..];
    let end = rest
        .find(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '"' | '\'' | '<' | '>' | '`' | '，' | '。' | '！' | '？' | '；' | '】' | '》' | '）' | '」' | '』'
                )
        })
        .unwrap_or(rest.len());
    let candidate = rest[..end].trim_end_matches(|c: char| matches!(c, ',' | ';' | ')' | ']' | '}'));
    if candidate.len() > 10 {
        Some(candidate.to_string())
    } else {
        None
    }
}

pub fn is_douyin_url(input: &str) -> bool {
    let target = extract_first_http_url(input).unwrap_or_else(|| input.trim().to_string());
    let lower = target.to_ascii_lowercase();
    lower.contains("v.douyin.com/")
        || lower.contains("douyin.com/video/")
        || lower.contains("douyin.com/note/")
        || lower.contains("douyin.com/slides/")
        || lower.contains("iesdouyin.com/share/video/")
        || lower.contains("iesdouyin.com/share/note/")
        || lower.contains("iesdouyin.com/share/slides/")
}

pub fn is_video_site_url(input: &str) -> bool {
    let target = extract_first_http_url(input).unwrap_or_else(|| input.trim().to_string());
    let lower = target.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    let hosts = [
        "youtube.com/",
        "youtu.be/",
        "bilibili.com/video/",
        "b23.tv/",
        "vimeo.com/",
        "twitch.tv/",
        "douyin.com/",
        "iesdouyin.com/",
        "tiktok.com/",
        "x.com/",
        "twitter.com/",
    ];
    hosts.iter().any(|h| lower.contains(h))
}

pub fn match_site_rule<'a>(url: &str, rules: &'a [SiteRule]) -> Option<&'a SiteRule> {
    let lower = url.to_ascii_lowercase();
    let host = lower
        .split("://")
        .nth(1)
        .unwrap_or(&lower)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    if host.is_empty() {
        return None;
    }
    rules.iter().find(|r| {
        if !r.enabled {
            return false;
        }
        let pat = r.domain_pattern.trim().to_ascii_lowercase();
        if pat.is_empty() {
            return false;
        }
        if let Some(suffix) = pat.strip_prefix("*.") {
            host == suffix || host.ends_with(&format!(".{suffix}"))
        } else {
            host == pat || host.ends_with(&format!(".{pat}")) || lower.contains(&pat)
        }
    })
}

pub fn is_within_schedule(start_hour: Option<u8>, end_hour: Option<u8>, cur_hour: u8) -> bool {
    match (start_hour, end_hour) {
        (Some(s), Some(e)) => {
            let s = s % 24;
            let e = e % 24;
            let c = cur_hour % 24;
            if s <= e {
                c >= s && c < e
            } else {
                c >= s || c < e
            }
        }
        _ => true,
    }
}

/// Returns available free bytes on the volume containing `path` (Windows native Win32 API).
pub fn check_disk_free_bytes(path: &std::path::Path) -> Option<u64> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(
                lpDirectoryName: *const u16,
                lpFreeBytesAvailableToCaller: *mut u64,
                lpTotalNumberOfBytes: *mut u64,
                lpTotalNumberOfFreeBytes: *mut u64,
            ) -> i32;
        }
        let mut target = path.to_path_buf();
        while !target.exists() {
            if !target.pop() {
                break;
            }
        }
        if target.as_os_str().is_empty() {
            return None;
        }
        let wide: Vec<u16> = target
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut avail: u64 = 0;
        let mut total: u64 = 0;
        let mut total_free: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut total_free)
        };
        if ok != 0 {
            Some(avail)
        } else {
            None
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        None
    }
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
    #[serde(default = "default_true")]
    pub smart_routing: bool,
    #[serde(default = "default_true")]
    pub auto_categorize: bool,
    #[serde(default = "default_true")]
    pub auto_failover: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default)]
    pub start_minimized_to_tray: bool,
    #[serde(default = "default_true")]
    pub popup_mini_on_incoming: bool,
    #[serde(default = "default_true")]
    pub mini_auto_hide_on_idle: bool,
    #[serde(default = "default_mini_hide_secs")]
    pub mini_auto_hide_secs: u64,
    #[serde(default = "default_true")]
    pub delete_files_on_remove: bool,
    #[serde(default)]
    pub auto_launch: bool,
    #[serde(default = "default_true")]
    pub prevent_sleep: bool,
    #[serde(default)]
    pub clipboard_monitor: bool,
    #[serde(default = "default_true")]
    pub auto_game_mode: bool,
    #[serde(default = "default_game_limit_kbps")]
    pub game_mode_limit_kbps: u64,
    #[serde(default)]
    pub staging_dir: Option<PathBuf>,
    #[serde(default)]
    pub auto_extract_archives: bool,
    #[serde(default)]
    pub delete_archive_after_extract: bool,
    #[serde(default)]
    pub post_queue_action: PostQueueAction,
    #[serde(default)]
    pub webhook_url: Option<String>,
    #[serde(default)]
    pub post_download_cmd: Option<String>,
    #[serde(default)]
    pub bind_interface: Option<String>,
    #[serde(default = "default_true")]
    pub tracker_sync_enabled: bool,
    #[serde(default)]
    pub cached_trackers: Vec<String>,
    #[serde(default)]
    pub remote_drop_enabled: bool,
    #[serde(default = "default_remote_drop_pin")]
    pub remote_drop_pin: String,
    #[serde(default)]
    pub site_rules: Vec<SiteRule>,
    #[serde(default = "default_queues")]
    pub queues: Vec<DownloadQueueConfig>,
    #[serde(default)]
    pub rss_feeds: Vec<RssFeedConfig>,
    #[serde(default)]
    pub webdav: WebDavConfig,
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
            smart_routing: true,
            auto_categorize: true,
            auto_failover: true,
            minimize_to_tray: true,
            start_minimized_to_tray: false,
            popup_mini_on_incoming: true,
            mini_auto_hide_on_idle: true,
            mini_auto_hide_secs: 5,
            delete_files_on_remove: true,
            auto_launch: false,
            prevent_sleep: true,
            clipboard_monitor: false,
            auto_game_mode: true,
            game_mode_limit_kbps: default_game_limit_kbps(),
            staging_dir: None,
            auto_extract_archives: false,
            delete_archive_after_extract: false,
            post_queue_action: PostQueueAction::NotifyOnly,
            webhook_url: None,
            post_download_cmd: None,
            bind_interface: None,
            tracker_sync_enabled: true,
            cached_trackers: Vec::new(),
            remote_drop_enabled: false,
            remote_drop_pin: default_remote_drop_pin(),
            site_rules: Vec::new(),
            queues: default_queues(),
            rss_feeds: Vec::new(),
            webdav: WebDavConfig::default(),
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

pub fn format_duration_hms(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn format_count_cn(n: u64) -> String {
    if n >= 100_000_000 {
        format!("{:.2}亿", n as f64 / 100_000_000.0)
    } else if n >= 10_000 {
        format!("{:.1}万", n as f64 / 10_000.0)
    } else {
        n.to_string()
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

    #[test]
    fn detects_task_categories_and_smart_routes() {
        let mut cfg = AppConfig::default();
        cfg.default_save_dir = PathBuf::from("D:\\DL");
        cfg.default_threads = 32;

        // Magnet -> Aria2 + BT种子
        let r_mag = DownloadRequest::new("magnet:?xt=urn:btih:d05fede5d825a395be3d4fa5ad27d4e5d9dd2a8d", PathBuf::from("D:\\DL"));
        let p_mag = decide_smart_plan(&r_mag, &cfg);
        assert_eq!(p_mag.backend, BackendKind::Aria2);
        assert_eq!(p_mag.category, TaskCategory::Torrent);
        assert_eq!(p_mag.save_dir, PathBuf::from("D:\\DL\\BT种子"));
        assert_eq!(p_mag.proxy, None);

        // Quark netdisk -> Native >= 64T + direct (proxy=None)
        let mut r_qk = DownloadRequest::new("https://dl-pc-zb.pds.quark.cn/file/demo.mp4", PathBuf::from("D:\\DL"));
        r_qk.origin = SourceOrigin::QuarkParser;
        r_qk.proxy = Some("http://127.0.0.1:7890".into());
        let p_qk = decide_smart_plan(&r_qk, &cfg);
        assert_eq!(p_qk.backend, BackendKind::Native);
        assert_eq!(p_qk.threads, 64);
        assert_eq!(p_qk.proxy, None);
        assert_eq!(p_qk.category, TaskCategory::Video);
        assert_eq!(p_qk.save_dir, PathBuf::from("D:\\DL\\视频影音"));

        // GitHub Release -> Native 16..32T + 软件安装
        let r_gh = DownloadRequest::new("https://github.com/stablyai/orca/releases/download/v1.0/setup.exe", PathBuf::from("D:\\DL"));
        let p_gh = decide_smart_plan(&r_gh, &cfg);
        assert_eq!(p_gh.backend, BackendKind::Native);
        assert_eq!(p_gh.threads, 32);
        assert_eq!(p_gh.category, TaskCategory::Software);
        assert_eq!(p_gh.save_dir, PathBuf::from("D:\\DL\\软件安装"));

        // Manual override honored for HTTP
        let mut r_man = DownloadRequest::new("https://example.com/archive.zip", PathBuf::from("D:\\Custom"));
        r_man.backend = BackendKind::Gopeed;
        r_man.manual_backend = true;
        let p_man = decide_smart_plan(&r_man, &cfg);
        assert_eq!(p_man.backend, BackendKind::Gopeed);
        assert_eq!(p_man.save_dir, PathBuf::from("D:\\Custom"));
        assert_eq!(p_man.category, TaskCategory::Archive);
    }

    #[test]
    fn generates_collision_safe_unique_filename() {
        let dir = std::env::temp_dir().join(format!("swp_uniq_{}", new_task_id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_filename_in_dir(&dir, "setup.exe"), "setup.exe");
        std::fs::write(dir.join("setup.exe"), b"1").unwrap();
        assert_eq!(unique_filename_in_dir(&dir, "setup.exe"), "setup (1).exe");
        std::fs::write(dir.join("setup (1).exe"), b"2").unwrap();
        assert_eq!(unique_filename_in_dir(&dir, "setup.exe"), "setup (2).exe");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn matches_site_rules_schedules_and_disk_space() {
        let rules = vec![SiteRule {
            id: "r1".into(),
            domain_pattern: "*.quark.cn".into(),
            backend: Some(BackendKind::Native),
            threads: Some(128),
            proxy_mode: SiteProxyMode::Direct,
            save_dir: Some(PathBuf::from("D:\\Quark")),
            speed_limit_kbps: 0,
            headers: HashMap::new(),
            enabled: true,
        }];
        assert!(match_site_rule("https://dl-pc.pds.quark.cn/file.zip", &rules).is_some());
        assert!(match_site_rule("https://github.com/a/b", &rules).is_none());

        assert!(is_within_schedule(Some(1), Some(7), 3));
        assert!(!is_within_schedule(Some(1), Some(7), 14));
        assert!(is_within_schedule(Some(22), Some(6), 23));
        assert!(is_within_schedule(Some(22), Some(6), 2));
        assert!(!is_within_schedule(Some(22), Some(6), 12));

        assert!(is_m3u8_url("https://cdn.example.com/live/index.m3u8?token=abc"));
        assert!(is_huggingface_url("https://huggingface.co/meta-llama/Llama-3/resolve/main/model.safetensors"));
        assert!(is_video_site_url("https://www.bilibili.com/video/BV1xx411c7mD"));

        let dy_blurb = "7.92 复制打开抖音，看看【示例作品】测试视频 https://v.douyin.com/AbCdEf12345/ 07/02 uFh:/ h@b.AT :1pm";
        assert_eq!(
            extract_first_http_url(dy_blurb).as_deref(),
            Some("https://v.douyin.com/AbCdEf12345/")
        );
        assert!(is_douyin_url(dy_blurb));
        assert!(is_video_site_url(dy_blurb));

        let free = check_disk_free_bytes(&std::env::temp_dir());
        assert!(free.unwrap_or(0) > 0);
    }
}
