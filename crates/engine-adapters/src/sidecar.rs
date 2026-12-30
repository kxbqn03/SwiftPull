use core_model::{AppConfig, AppResult, BackendKind, ManagedEngineStatus, SwiftPullError};
use parking_lot::Mutex;
use reqwest::{Client, Proxy};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const ARIA2_WIN64_ZIP_URL: &str =
    "https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0-win-64bit-build1.zip";
pub const GOPEED_WEB_WIN64_ZIP_URL: &str =
    "https://github.com/GopeedLab/gopeed/releases/download/v2.0.0/gopeed-web-v2.0.0-windows-amd64.zip";

pub const DEFAULT_BT_TRACKERS: &str = concat!(
    "http://tracker.opentrackr.org:1337/announce,",
    "udp://tracker.opentrackr.org:1337/announce,",
    "http://tracker.mywaifu.best:6969/announce,",
    "udp://open.stealth.si:80/announce,",
    "udp://tracker.torrent.eu.org:451/announce,",
    "udp://exodus.desync.com:6969/announce,",
    "udp://open.demonii.com:1337/announce,",
    "udp://tracker.moeking.me:6969/announce,",
    "udp://explodie.org:6969/announce,",
    "http://tracker.openbittorrent.com:80/announce,",
    "http://t.nyaatracker.com:80/announce,",
    "https://tracker.moeblog.cn:443/announce"
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ManagedEngineKind {
    Aria2,
    Motrix,
    Gopeed,
}

impl ManagedEngineKind {
    pub const ALL: [ManagedEngineKind; 3] = [
        ManagedEngineKind::Aria2,
        ManagedEngineKind::Motrix,
        ManagedEngineKind::Gopeed,
    ];

    pub fn from_backend(backend: BackendKind) -> Option<Self> {
        match backend {
            BackendKind::Aria2 => Some(Self::Aria2),
            BackendKind::Motrix => Some(Self::Motrix),
            BackendKind::Gopeed => Some(Self::Gopeed),
            BackendKind::Native | BackendKind::Idm => None,
        }
    }

    pub fn to_backend(self) -> BackendKind {
        match self {
            Self::Aria2 => BackendKind::Aria2,
            Self::Motrix => BackendKind::Motrix,
            Self::Gopeed => BackendKind::Gopeed,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Aria2 => "Aria2",
            Self::Motrix => "Motrix (Aria2 兼容)",
            Self::Gopeed => "Gopeed",
        }
    }

    pub fn bin_name(self) -> &'static str {
        match self {
            Self::Aria2 | Self::Motrix => "aria2c.exe",
            Self::Gopeed => "gopeed-web.exe",
        }
    }

    pub fn download_url(self) -> &'static str {
        match self {
            Self::Aria2 | Self::Motrix => ARIA2_WIN64_ZIP_URL,
            Self::Gopeed => GOPEED_WEB_WIN64_ZIP_URL,
        }
    }

    pub fn zip_cache_stem(self) -> &'static str {
        match self {
            Self::Aria2 | Self::Motrix => "aria2",
            Self::Gopeed => "gopeed-web",
        }
    }

    fn matches_zip_entry(self, entry_name: &str) -> bool {
        let lower = entry_name.replace('\\', "/").to_ascii_lowercase();
        let file_name = lower.rsplit('/').next().unwrap_or(&lower);
        match self {
            Self::Aria2 | Self::Motrix => file_name == "aria2c.exe",
            Self::Gopeed => file_name.ends_with(".exe") && file_name.contains("gopeed"),
        }
    }
}

struct SidecarInner {
    engines_dir: PathBuf,
    children: Mutex<HashMap<ManagedEngineKind, Child>>,
}

impl SidecarInner {
    fn stop_all(&self) {
        let mut map = self.children.lock();
        for (_, mut child) in map.drain() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for SidecarInner {
    fn drop(&mut self) {
        self.stop_all();
    }
}

#[derive(Clone)]
pub struct SidecarManager {
    inner: Arc<SidecarInner>,
}

impl SidecarManager {
    pub fn new(engines_dir: PathBuf) -> Self {
        Self {
            inner: Arc::new(SidecarInner {
                engines_dir,
                children: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn engines_dir(&self) -> &Path {
        &self.inner.engines_dir
    }

    pub fn find_binary(&self, kind: ManagedEngineKind) -> Option<PathBuf> {
        let bin_name = kind.bin_name();
        if let Ok(exe_path) = std::env::current_exe() {
            if let Some(dir) = exe_path.parent() {
                let portable = dir.join("engines").join(bin_name);
                if portable.is_file() {
                    return Some(portable);
                }
            }
        }
        let managed = self.inner.engines_dir.join(bin_name);
        if managed.is_file() {
            return Some(managed);
        }
        None
    }

    pub fn is_installed(&self, kind: ManagedEngineKind) -> bool {
        self.find_binary(kind).is_some()
    }

    pub fn is_running(&self, kind: ManagedEngineKind) -> bool {
        let mut map = self.inner.children.lock();
        if let Some(child) = map.get_mut(&kind) {
            match child.try_wait() {
                Ok(None) => return true,
                _ => {
                    map.remove(&kind);
                }
            }
        }
        false
    }

    pub fn statuses(&self) -> Vec<ManagedEngineStatus> {
        ManagedEngineKind::ALL
            .into_iter()
            .map(|kind| {
                let binary_path = self.find_binary(kind);
                ManagedEngineStatus {
                    backend: kind.to_backend(),
                    installed: binary_path.is_some(),
                    running: self.is_running(kind),
                    binary_path,
                }
            })
            .collect()
    }

    pub async fn ensure_binary(&self, kind: ManagedEngineKind, cfg: &AppConfig) -> AppResult<PathBuf> {
        if let Some(existing) = self.find_binary(kind) {
            return Ok(existing);
        }
        fs::create_dir_all(&self.inner.engines_dir)
            .map_err(|e| SwiftPullError::Io(format!("创建内置引擎目录失败: {e}")))?;

        let official_url = kind.download_url();
        let proxy = cfg
            .proxy_url
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(detect_local_proxy);

        let mut candidates: Vec<(String, Option<String>, &'static str)> = Vec::new();
        if let Some(p) = proxy.clone() {
            candidates.push((official_url.to_string(), Some(p), "proxy-official"));
        }
        for mirror in &cfg.github_mirrors {
            let m = mirror.trim();
            if !m.is_empty() {
                let prefix = if m.ends_with('/') {
                    m.to_string()
                } else {
                    format!("{m}/")
                };
                candidates.push((format!("{prefix}{official_url}"), None, "mirror-direct"));
            }
        }
        candidates.push((official_url.to_string(), None, "official-direct"));

        let zip_tmp = self
            .inner
            .engines_dir
            .join(format!("{}.zip.tmp", kind.zip_cache_stem()));
        let mut errors = Vec::new();
        let mut downloaded_ok = false;

        for (url, proxy_opt, label) in candidates {
            let client = match build_download_client(proxy_opt.as_deref()) {
                Ok(c) => c,
                Err(e) => {
                    errors.push(format!("{label}: {e}"));
                    continue;
                }
            };
            match download_to_file(&client, &url, &zip_tmp).await {
                Ok(()) => {
                    downloaded_ok = true;
                    break;
                }
                Err(e) => {
                    errors.push(format!("{label}: {e}"));
                    let _ = fs::remove_file(&zip_tmp);
                }
            }
        }

        if !downloaded_ok {
            return Err(SwiftPullError::Backend {
                backend: kind.label().to_string(),
                message: format!("下载内置引擎失败: {}", errors.join(" | ")),
            });
        }

        let target_path = self.inner.engines_dir.join(kind.bin_name());
        let zip_bytes = fs::read(&zip_tmp).map_err(|e| SwiftPullError::Io(e.to_string()))?;
        let _ = fs::remove_file(&zip_tmp);

        let extracted = extract_exe_from_zip_bytes(&zip_bytes, kind)?;
        let tmp_exe = self
            .inner
            .engines_dir
            .join(format!("{}.tmp", kind.bin_name()));
        fs::write(&tmp_exe, &extracted).map_err(|e| SwiftPullError::Io(e.to_string()))?;
        if target_path.exists() {
            let _ = fs::remove_file(&target_path);
        }
        fs::rename(&tmp_exe, &target_path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
        Ok(target_path)
    }

    pub async fn install_and_start(
        &self,
        kind: ManagedEngineKind,
        cfg: &AppConfig,
    ) -> AppResult<String> {
        let port = endpoint_port(kind, cfg);
        if self.is_running(kind) {
            return Ok(format!("{} 内置引擎已在运行 (127.0.0.1:{port})", kind.label()));
        }
        if is_local_port_open(port) {
            return Ok(format!("端口 {port} 已有服务运行，已直接复用"));
        }
        let bin_path = self.ensure_binary(kind, cfg).await?;
        self.spawn_and_wait(kind, &bin_path, cfg, port).await
    }

    pub async fn start_installed(
        &self,
        kind: ManagedEngineKind,
        cfg: &AppConfig,
    ) -> AppResult<String> {
        let port = endpoint_port(kind, cfg);
        if self.is_running(kind) {
            return Ok(format!("{} 内置引擎已在运行 (127.0.0.1:{port})", kind.label()));
        }
        if is_local_port_open(port) {
            return Ok(format!("端口 {port} 已有服务运行，已直接复用"));
        }
        let Some(bin_path) = self.find_binary(kind) else {
            return Err(SwiftPullError::NotFound(format!(
                "{} 内置引擎尚未安装",
                kind.label()
            )));
        };
        self.spawn_and_wait(kind, &bin_path, cfg, port).await
    }

    async fn spawn_and_wait(
        &self,
        kind: ManagedEngineKind,
        bin_path: &Path,
        cfg: &AppConfig,
        port: u16,
    ) -> AppResult<String> {
        let mut cmd = Command::new(bin_path);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        match kind {
            ManagedEngineKind::Aria2 | ManagedEngineKind::Motrix => {
                let secret = match kind {
                    ManagedEngineKind::Aria2 => cfg.aria2.secret.trim(),
                    ManagedEngineKind::Motrix => cfg.motrix.secret.trim(),
                    ManagedEngineKind::Gopeed => "",
                };
                if !cfg.default_save_dir.as_os_str().is_empty() {
                    let _ = fs::create_dir_all(&cfg.default_save_dir);
                }
                let _ = fs::create_dir_all(&self.inner.engines_dir);
                let dht_file = self.inner.engines_dir.join("dht.dat");
                cmd.arg("--enable-rpc=true")
                    .arg("--rpc-listen-all=false")
                    .arg(format!("--rpc-listen-port={port}"))
                    .arg("--rpc-allow-origin-all=true")
                    .arg("--continue=true")
                    .arg("--max-connection-per-server=16")
                    .arg("--split=64")
                    .arg("--min-split-size=1M")
                    .arg("--enable-dht=true")
                    .arg("--dht-entry-point=dht.transmissionbt.com:6881")
                    .arg(format!("--dht-file-path={}", dht_file.to_string_lossy()))
                    .arg("--bt-enable-lpd=true")
                    .arg("--enable-peer-exchange=true")
                    .arg("--bt-save-metadata=true")
                    .arg("--bt-load-saved-metadata=true")
                    .arg("--follow-torrent=true")
                    .arg("--follow-metalink=true")
                    .arg("--seed-time=0")
                    .arg("--bt-max-peers=64")
                    .arg(format!("--bt-tracker={DEFAULT_BT_TRACKERS}"))
                    .arg(format!(
                        "--dir={}",
                        cfg.default_save_dir.to_string_lossy()
                    ));
                if !secret.is_empty() {
                    cmd.arg(format!("--rpc-secret={secret}"));
                }
            }
            ManagedEngineKind::Gopeed => {
                let data_dir = self.inner.engines_dir.join("gopeed-data");
                fs::create_dir_all(&data_dir).map_err(|e| SwiftPullError::Io(e.to_string()))?;
                cmd.current_dir(&data_dir)
                    .arg("-A")
                    .arg("127.0.0.1")
                    .arg("-P")
                    .arg(port.to_string())
                    .arg("-d")
                    .arg(&data_dir);
                let token = cfg.gopeed.token.trim();
                if !token.is_empty() {
                    cmd.arg("-T").arg(token);
                }
            }
        }

        let child = cmd.spawn().map_err(|e| SwiftPullError::Backend {
            backend: kind.label().to_string(),
            message: format!("启动内置引擎失败 ({}): {e}", bin_path.display()),
        })?;
        self.inner.children.lock().insert(kind, child);

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if is_local_port_open(port) {
                return Ok(format!(
                    "{} 内置引擎已静默启动 (127.0.0.1:{port})",
                    kind.label()
                ));
            }
            {
                let mut map = self.inner.children.lock();
                if let Some(ch) = map.get_mut(&kind) {
                    if let Ok(Some(status)) = ch.try_wait() {
                        map.remove(&kind);
                        return Err(SwiftPullError::Backend {
                            backend: kind.label().to_string(),
                            message: format!("内置引擎进程提前退出 ({status})"),
                        });
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }

        if is_local_port_open(port) {
            Ok(format!(
                "{} 内置引擎已静默启动 (127.0.0.1:{port})",
                kind.label()
            ))
        } else {
            self.stop(kind);
            Err(SwiftPullError::Backend {
                backend: kind.label().to_string(),
                message: format!("等待端口 127.0.0.1:{port} 就绪超时"),
            })
        }
    }

    pub fn stop(&self, kind: ManagedEngineKind) {
        if let Some(mut child) = self.inner.children.lock().remove(&kind) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn stop_all(&self) {
        self.inner.stop_all();
    }

    pub fn locate_ytdlp_exe(&self) -> Option<PathBuf> {
        let c1 = self.inner.engines_dir.join("yt-dlp.exe");
        if c1.exists() {
            return Some(c1);
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let c2 = dir.join("engines").join("yt-dlp.exe");
                if c2.exists() {
                    return Some(c2);
                }
            }
        }
        None
    }

    pub fn locate_ffmpeg_dir(&self) -> Option<PathBuf> {
        if self.inner.engines_dir.join("ffmpeg.exe").exists() {
            return Some(self.inner.engines_dir.clone());
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let eng = dir.join("engines");
                if eng.join("ffmpeg.exe").exists() {
                    return Some(eng);
                }
            }
        }
        if let Some(path_env) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_env) {
                if dir.join("ffmpeg.exe").is_file() {
                    return Some(dir);
                }
            }
        }
        None
    }

    pub async fn ensure_ffmpeg_dir(&self, cfg: &AppConfig) -> AppResult<PathBuf> {
        if let Some(dir) = self.locate_ffmpeg_dir() {
            return Ok(dir);
        }
        fs::create_dir_all(&self.inner.engines_dir)
            .map_err(|e| SwiftPullError::Io(e.to_string()))?;
        let zip_tmp = self.inner.engines_dir.join("ffmpeg.zip.tmp");
        let url = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";
        let proxy = cfg
            .proxy_url
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(detect_local_proxy);
        let mut candidates: Vec<(String, Option<String>)> = Vec::new();
        if let Some(p) = proxy {
            candidates.push((url.to_string(), Some(p)));
        }
        for m in &cfg.github_mirrors {
            let trimmed = m.trim().trim_end_matches('/');
            if !trimmed.is_empty() {
                candidates.push((format!("{trimmed}/{url}"), None));
            }
        }
        candidates.push((url.to_string(), None));

        let mut downloaded = false;
        let mut last_err = String::new();
        for (cand_url, cand_proxy) in candidates {
            let mut cb = Client::builder()
                .connect_timeout(Duration::from_secs(12))
                .timeout(Duration::from_secs(300));
            if let Some(p) = cand_proxy.as_deref() {
                if let Ok(px) = Proxy::all(p) {
                    cb = cb.proxy(px);
                }
            }
            let Ok(client) = cb.build() else {
                continue;
            };
            match download_to_file(&client, &cand_url, &zip_tmp).await {
                Ok(()) => {
                    downloaded = true;
                    break;
                }
                Err(e) => {
                    let _ = fs::remove_file(&zip_tmp);
                    last_err = e.to_string();
                }
            }
        }
        if !downloaded {
            return Err(SwiftPullError::Backend {
                backend: "ffmpeg".into(),
                message: format!("自动下载 ffmpeg 失败: {last_err}"),
            });
        }

        let engines_dir = self.inner.engines_dir.clone();
        let zip_path = zip_tmp.clone();
        tokio::task::spawn_blocking(move || -> AppResult<PathBuf> {
            let file = File::open(&zip_path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
            let mut archive = zip::ZipArchive::new(file).map_err(|e| SwiftPullError::Backend {
                backend: "ffmpeg".into(),
                message: format!("解压 ffmpeg 压缩包失败: {e}"),
            })?;
            let mut found_ffmpeg = false;
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i).map_err(|e| SwiftPullError::Io(e.to_string()))?;
                if entry.is_dir() {
                    continue;
                }
                let lower = entry.name().replace('\\', "/").to_ascii_lowercase();
                let fname = lower.rsplit('/').next().unwrap_or(&lower);
                if fname == "ffmpeg.exe" || fname == "ffprobe.exe" {
                    let target = engines_dir.join(fname);
                    let tmp = engines_dir.join(format!("{fname}.tmp"));
                    let mut out = File::create(&tmp).map_err(|e| SwiftPullError::Io(e.to_string()))?;
                    std::io::copy(&mut entry, &mut out).map_err(|e| SwiftPullError::Io(e.to_string()))?;
                    out.flush().map_err(|e| SwiftPullError::Io(e.to_string()))?;
                    drop(out);
                    if target.exists() {
                        let _ = fs::remove_file(&target);
                    }
                    fs::rename(&tmp, &target).map_err(|e| SwiftPullError::Io(e.to_string()))?;
                    if fname == "ffmpeg.exe" {
                        found_ffmpeg = true;
                    }
                }
            }
            let _ = fs::remove_file(&zip_path);
            if !found_ffmpeg {
                return Err(SwiftPullError::NotFound("压缩包内未找到 ffmpeg.exe".into()));
            }
            Ok(engines_dir)
        })
        .await
        .map_err(|e| SwiftPullError::Io(e.to_string()))?
    }

    pub async fn ensure_ytdlp_exe(&self, cfg: &AppConfig) -> AppResult<PathBuf> {
        if let Some(p) = self.locate_ytdlp_exe() {
            return Ok(p);
        }
        fs::create_dir_all(&self.inner.engines_dir)
            .map_err(|e| SwiftPullError::Io(e.to_string()))?;
        let target = self.inner.engines_dir.join("yt-dlp.exe");
        let tmp = target.with_extension("exe.tmp");
        let url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
        let proxy = cfg
            .proxy_url
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(detect_local_proxy);
        let mut candidates: Vec<(String, Option<String>)> = Vec::new();
        if let Some(p) = proxy {
            candidates.push((url.to_string(), Some(p)));
        }
        for m in &cfg.github_mirrors {
            let trimmed = m.trim().trim_end_matches('/');
            if !trimmed.is_empty() {
                candidates.push((format!("{trimmed}/{url}"), None));
            }
        }
        candidates.push((url.to_string(), None));

        let mut last_err = String::new();
        for (cand_url, cand_proxy) in candidates {
            let mut cb = Client::builder().timeout(Duration::from_secs(120));
            if let Some(p) = cand_proxy.as_deref() {
                if let Ok(px) = Proxy::all(p) {
                    cb = cb.proxy(px);
                }
            }
            let Ok(client) = cb.build() else {
                continue;
            };
            match download_to_file(&client, &cand_url, &tmp).await {
                Ok(()) => {
                    fs::rename(&tmp, &target).map_err(|e| SwiftPullError::Io(e.to_string()))?;
                    return Ok(target);
                }
                Err(e) => {
                    let _ = fs::remove_file(&tmp);
                    last_err = e.to_string();
                }
            }
        }
        Err(SwiftPullError::Backend {
            backend: "yt-dlp".into(),
            message: format!("自动下载 yt-dlp.exe 失败: {last_err}"),
        })
    }
}

pub fn endpoint_port(kind: ManagedEngineKind, cfg: &AppConfig) -> u16 {
    match kind {
        ManagedEngineKind::Aria2 => parse_port_from_url(&cfg.aria2.url, 6800),
        ManagedEngineKind::Motrix => parse_port_from_url(&cfg.motrix.url, 16800),
        ManagedEngineKind::Gopeed => parse_port_from_url(&cfg.gopeed.base_url, 9999),
    }
}

pub fn parse_port_from_url(raw: &str, default_port: u16) -> u16 {
    url::Url::parse(raw.trim())
        .ok()
        .and_then(|u| u.port_or_known_default())
        .unwrap_or(default_port)
}

pub fn is_local_port_open(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
}

pub fn extract_exe_from_zip_bytes(zip_bytes: &[u8], kind: ManagedEngineKind) -> AppResult<Vec<u8>> {
    let cursor = Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| SwiftPullError::Backend {
        backend: kind.label().to_string(),
        message: format!("解析引擎压缩包失败: {e}"),
    })?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| SwiftPullError::Backend {
            backend: kind.label().to_string(),
            message: format!("读取压缩包条目失败: {e}"),
        })?;
        if entry.is_dir() {
            continue;
        }
        if kind.matches_zip_entry(entry.name()) {
            let mut out = Vec::with_capacity(entry.size() as usize);
            entry
                .read_to_end(&mut out)
                .map_err(|e| SwiftPullError::Io(e.to_string()))?;
            return Ok(out);
        }
    }
    Err(SwiftPullError::NotFound(format!(
        "压缩包内未找到匹配的 {} 可执行文件",
        kind.bin_name()
    )))
}

fn build_download_client(proxy_url: Option<&str>) -> AppResult<Client> {
    let mut builder = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(120))
        .redirect(reqwest::redirect::Policy::limited(10));
    if let Some(p) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let proxy = Proxy::all(p).map_err(|e| SwiftPullError::InvalidInput(e.to_string()))?;
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|e| SwiftPullError::Network(e.to_string()))
}

async fn download_to_file(client: &Client, url: &str, dest: &Path) -> AppResult<()> {
    let mut resp = client
        .get(url)
        .header("User-Agent", "SwiftPull/0.1")
        .send()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(SwiftPullError::Network(format!("HTTP {}", resp.status())));
    }
    let mut file = File::create(dest).map_err(|e| SwiftPullError::Io(e.to_string()))?;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?
    {
        file.write_all(&chunk)
            .map_err(|e| SwiftPullError::Io(e.to_string()))?;
    }
    file.flush().map_err(|e| SwiftPullError::Io(e.to_string()))?;
    Ok(())
}

fn detect_local_proxy() -> Option<String> {
    for var in [
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "ALL_PROXY",
        "https_proxy",
        "http_proxy",
    ] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() && is_proxy_reachable(trimmed) {
                return Some(trimmed.to_string());
            }
        }
    }
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;
        if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
        {
            if let Ok(server) = key.get_value::<String, _>("ProxyServer") {
                let s = server.trim();
                if !s.is_empty() {
                    let candidate = if s.contains("://") {
                        s.to_string()
                    } else if let Some(first) = s.split(';').next() {
                        let hp = first.split('=').last().unwrap_or(first).trim();
                        if hp.is_empty() {
                            return None;
                        }
                        format!("http://{hp}")
                    } else {
                        format!("http://{s}")
                    };
                    if is_proxy_reachable(&candidate) {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    None
}

fn is_proxy_reachable(proxy_url: &str) -> bool {
    let stripped = proxy_url
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(proxy_url);
    let host_port = stripped.split('/').next().unwrap_or(stripped).trim();
    let Ok(addrs) = std::net::ToSocketAddrs::to_socket_addrs(&host_port) else {
        return false;
    };
    for addr in addrs {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok() {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    #[test]
    fn parses_endpoint_ports_with_fallbacks() {
        assert_eq!(parse_port_from_url("http://127.0.0.1:6800/jsonrpc", 6800), 6800);
        assert_eq!(
            parse_port_from_url("http://127.0.0.1:16800/jsonrpc", 16800),
            16800
        );
        assert_eq!(parse_port_from_url("http://127.0.0.1:9999", 9999), 9999);
        assert_eq!(parse_port_from_url("http://127.0.0.1:12345/api", 9999), 12345);
        assert_eq!(parse_port_from_url("not-a-url", 6800), 6800);
    }

    #[test]
    fn extracts_matching_exe_from_zip_bytes() {
        let mut buf = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default();
            writer
                .start_file("aria2-1.37.0-win-64bit-build1/README.txt", opts)
                .unwrap();
            writer.write_all(b"readme").unwrap();
            writer
                .start_file("aria2-1.37.0-win-64bit-build1/aria2c.exe", opts)
                .unwrap();
            writer.write_all(b"MZ-ARIA2").unwrap();
            writer.start_file("gopeed-web-v2.0.0/gopeed-web.exe", opts).unwrap();
            writer.write_all(b"MZ-GOPEED").unwrap();
            writer.finish().unwrap();
        }
        assert_eq!(
            extract_exe_from_zip_bytes(&buf, ManagedEngineKind::Aria2).unwrap(),
            b"MZ-ARIA2"
        );
        assert_eq!(
            extract_exe_from_zip_bytes(&buf, ManagedEngineKind::Motrix).unwrap(),
            b"MZ-ARIA2"
        );
        assert_eq!(
            extract_exe_from_zip_bytes(&buf, ManagedEngineKind::Gopeed).unwrap(),
            b"MZ-GOPEED"
        );
    }
}
