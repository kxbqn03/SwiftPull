pub mod os_win;
pub mod updater;

use chrono::{Timelike, Utc};
use core_model::{
    AppConfig, AppResult, BackendHealth, BackendKind, BtFileItem, BtPeerInfo, DownloadRequest,
    DownloadStats, DownloadTask, IncomingPushLog, ManagedEngineStatus, MediaProbeResult,
    NetdiskEntry, ResolvedFile, ShareFileItem, ShareParseResult, ShareProvider, SiteProxyMode,
    SniffedResource, TaskCategory, TaskId, TaskStatus, TorrentSearchResult, UpdateState,
    new_task_id,
};
use engine_adapters::{
    Aria2Adapter, GopeedAdapter, ManagedEngineKind, SidecarManager, check_all_health,
    dispatch_external,
};
use engine_native::NativeEngine;
use parking_lot::RwLock;
use rpc_server::{RpcHost, RpcServerHandle, start_rpc_server};
use std::collections::HashMap;
use std::fs;
use std::sync::Arc;
use storage::{
    ConfigStore, SECRET_BAIDU_COOKIE, SECRET_QUARK_COOKIE, SecretStore, Storage,
    default_app_data_dir,
};
use tokio::runtime::{Builder, Runtime};

#[derive(Debug, Clone)]
pub struct AppSnapshot {
    pub tasks: Vec<DownloadTask>,
    pub push_logs: Vec<IncomingPushLog>,
    pub health: Vec<BackendHealth>,
    pub managed_engines: Vec<ManagedEngineStatus>,
    pub rpc_online: bool,
    pub rpc_addr: String,
    pub rpc_error: Option<String>,
    pub update_state: UpdateState,
    pub speed_history: Vec<u64>,
    pub game_mode_active: bool,
    pub stats: DownloadStats,
    pub remote_drop_url: Option<String>,
    pub incoming_wake_seq: u64,
    pub last_incoming_filename: Option<String>,
    pub config: AppConfig,
    pub version: u64,
}

impl AppSnapshot {
    pub fn total_speed_bps(&self) -> u64 {
        self.tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Downloading)
            .map(|t| t.speed_bps)
            .sum()
    }

    pub fn active_count(&self) -> usize {
        self.tasks.iter().filter(|t| t.status.is_active()).count()
    }

    pub fn running_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|t| {
                matches!(
                    t.status,
                    TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::Verifying
                )
            })
            .count()
    }

    pub fn queued_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Queued)
            .count()
    }
}

struct ControllerState {
    tasks: HashMap<TaskId, DownloadTask>,
    pending_status: HashMap<TaskId, (TaskStatus, std::time::Instant)>,
    push_logs: Vec<IncomingPushLog>,
    health: Vec<BackendHealth>,
    managed_engines: Vec<ManagedEngineStatus>,
    config: AppConfig,
    rpc_online: bool,
    rpc_addr: String,
    rpc_error: Option<String>,
    update_state: UpdateState,
    speed_history: Vec<u64>,
    game_mode_active: bool,
    manual_game_mode: bool,
    wake_lock_active: bool,
    incoming_wake_seq: u64,
    last_incoming_filename: Option<String>,
    version: u64,
}

#[derive(Clone)]
pub struct AppController {
    rt: Arc<Runtime>,
    storage: Storage,
    config_store: Arc<ConfigStore>,
    secrets: SecretStore,
    cookie_cache: Arc<RwLock<HashMap<String, String>>>,
    engine: NativeEngine,
    sidecars: SidecarManager,
    state: Arc<RwLock<ControllerState>>,
    rpc_handle: Arc<RwLock<Option<RpcServerHandle>>>,
    poll_stop_tx: tokio::sync::watch::Sender<bool>,
    queue_notify: Arc<tokio::sync::Notify>,
    media_cancels: Arc<parking_lot::Mutex<HashMap<TaskId, tokio_util::sync::CancellationToken>>>,
}

impl AppController {
    pub fn new_default() -> AppResult<Self> {
        let data_dir = default_app_data_dir();
        let db_path = data_dir.join("swiftpull.db");
        let cfg_store = ConfigStore::new(data_dir.join("config.toml"));
        let secrets = SecretStore::default_store();
        let storage = Storage::open(&db_path)?;
        let mut config = cfg_store.load().unwrap_or_default();
        if let Ok(Some(env_port)) = std::env::var("SWIFTPULL_RPC_PORT").map(|s| s.parse::<u16>().ok()) {
            config.rpc_port = env_port;
        }
        Self::new_with_deps(storage, cfg_store, secrets, config)
    }

    pub fn new_with_deps(
        storage: Storage,
        config_store: ConfigStore,
        secrets: SecretStore,
        config: AppConfig,
    ) -> AppResult<Self> {
        let rt = Arc::new(
            Builder::new_multi_thread()
                .enable_all()
                .thread_name("swiftpull-tokio")
                .build()
                .map_err(|e| core_model::SwiftPullError::Io(e.to_string()))?,
        );

        let mut loaded_tasks = storage.list_tasks().unwrap_or_default();
        let target_threads = config.default_threads.clamp(1, core_model::MAX_THREADS);
        // Reset interrupted active tasks to Paused and adapt unfinished Native tasks to current config.
        for t in &mut loaded_tasks {
            let mut dirty = false;
            if t.status.is_active() {
                t.status = TaskStatus::Paused;
                t.speed_bps = 0;
                t.active_threads = 0;
                t.eta_secs = None;
                dirty = true;
            }
            if t.backend == BackendKind::Native
                && !matches!(
                    t.status,
                    TaskStatus::Completed | TaskStatus::DispatchedExternal
                )
            {
                if t.threads != target_threads {
                    t.threads = target_threads;
                    dirty = true;
                }
                if t.proxy != config.proxy_url {
                    t.proxy = config.proxy_url.clone();
                    dirty = true;
                }
            }
            if dirty {
                let _ = storage.upsert_task(t);
            }
        }
        let mut task_map = HashMap::new();
        for t in loaded_tasks {
            task_map.insert(t.id.clone(), t);
        }
        let push_logs = storage.list_push_logs(100).unwrap_or_default();

        let sidecars = SidecarManager::new(default_app_data_dir().join("engines"));
        let managed_engines = sidecars.statuses();

        let state = Arc::new(RwLock::new(ControllerState {
            tasks: task_map,
            pending_status: HashMap::new(),
            push_logs,
            health: vec![BackendHealth {
                backend: BackendKind::Native,
                online: true,
                version: Some("0.1.0".to_string()),
                message: "内置动态分片多线程引擎就绪".to_string(),
                checked_at: Utc::now(),
            }],
            managed_engines,
            config: config.clone(),
            rpc_online: false,
            rpc_addr: format!("{}:{}", config.rpc_host, config.rpc_port),
            rpc_error: None,
            update_state: UpdateState::Idle,
            speed_history: vec![0; 24],
            game_mode_active: false,
            manual_game_mode: false,
            wake_lock_active: false,
            incoming_wake_seq: 0,
            last_incoming_filename: None,
            version: 1,
        }));

        let queue_notify = Arc::new(tokio::sync::Notify::new());
        let state_for_cb = state.clone();
        let notify_for_cb = queue_notify.clone();
        let on_update = Arc::new(move |task: &DownloadTask| {
            let terminal_or_paused = {
                let mut st = state_for_cb.write();
                let now_inst = std::time::Instant::now();
                if let Some(&(expected, until)) = st.pending_status.get(&task.id) {
                    if now_inst < until
                        && expected == TaskStatus::Paused
                        && matches!(task.status, TaskStatus::Downloading | TaskStatus::Probing)
                    {
                        return;
                    }
                    if task.status == expected || now_inst >= until {
                        st.pending_status.remove(&task.id);
                    }
                }
                let prev = st.tasks.get(&task.id);
                let prev_status = prev.map(|t| t.status);
                let mut merged = task.clone();
                if let Some(old) = prev {
                    merged.net_history = old.net_history.clone();
                    merged.disk_history = old.disk_history.clone();
                    merged.peak_speed_bps = merged.peak_speed_bps.max(old.peak_speed_bps);
                }
                st.tasks.insert(merged.id.clone(), merged);
                st.version = st.version.wrapping_add(1);
                matches!(
                    task.status,
                    TaskStatus::Completed | TaskStatus::Failed | TaskStatus::Paused
                ) && prev_status != Some(task.status)
            };
            if terminal_or_paused {
                notify_for_cb.notify_one();
            }
        });
        let engine = NativeEngine::new(storage.clone(), on_update);
        engine.set_speed_limit_kbps(config.speed_limit_kbps);
        engine.set_staging_dir(config.staging_dir.clone());
        engine.set_bind_interface(config.bind_interface.clone());

        let mut initial_cookies = HashMap::new();
        if let Ok(Some(qk)) = secrets.get(SECRET_QUARK_COOKIE) {
            initial_cookies.insert(SECRET_QUARK_COOKIE.to_string(), qk);
        }
        if let Ok(Some(bd)) = secrets.get(SECRET_BAIDU_COOKIE) {
            initial_cookies.insert(SECRET_BAIDU_COOKIE.to_string(), bd);
        }

        let (poll_stop_tx, poll_stop_rx) = tokio::sync::watch::channel(false);
        let queue_stop_rx = poll_stop_rx.clone();
        let controller = Self {
            rt,
            storage,
            config_store: Arc::new(config_store),
            secrets,
            cookie_cache: Arc::new(RwLock::new(initial_cookies)),
            engine,
            sidecars,
            state,
            rpc_handle: Arc::new(RwLock::new(None)),
            poll_stop_tx,
            queue_notify,
            media_cancels: Arc::new(parking_lot::Mutex::new(HashMap::new())),
        };

        if config.rpc_enabled {
            controller.restart_rpc_server();
        }
        controller.auto_start_installed_sidecars();
        controller.start_external_progress_poller(poll_stop_rx);
        controller.start_queue_pump_worker(queue_stop_rx);
        controller.refresh_health_async();
        if config.auto_check_updates
            && config.rpc_enabled
            && std::env::var("SWIFTPULL_DISABLE_UPDATE_CHECK").is_err()
        {
            let ctrl_upd = controller.clone();
            controller.rt.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                ctrl_upd.check_updates_async(true).await;
            });
        }

        Ok(controller)
    }

    pub fn runtime(&self) -> Arc<Runtime> {
        self.rt.clone()
    }

    pub fn snapshot(&self) -> AppSnapshot {
        let st = self.state.read();
        let mut tasks: Vec<DownloadTask> = st.tasks.values().cloned().collect();
        tasks.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        let stats = compute_stats(&tasks);
        let remote_drop_url = os_win::detect_lan_ipv4().map(|ip| {
            format!("http://{ip}:{}/drop", st.config.rpc_port)
        });
        AppSnapshot {
            tasks,
            push_logs: st.push_logs.clone(),
            health: st.health.clone(),
            managed_engines: st.managed_engines.clone(),
            rpc_online: st.rpc_online,
            rpc_addr: st.rpc_addr.clone(),
            rpc_error: st.rpc_error.clone(),
            update_state: st.update_state.clone(),
            speed_history: st.speed_history.clone(),
            game_mode_active: st.game_mode_active,
            stats,
            remote_drop_url,
            incoming_wake_seq: st.incoming_wake_seq,
            last_incoming_filename: st.last_incoming_filename.clone(),
            config: st.config.clone(),
            version: st.version,
        }
    }

    pub fn snapshot_version(&self) -> u64 {
        self.state.read().version
    }

    pub fn config(&self) -> AppConfig {
        self.state.read().config.clone()
    }

    pub fn save_config(&self, mut cfg: AppConfig) -> AppResult<()> {
        cfg.default_threads = cfg.default_threads.clamp(1, core_model::MAX_THREADS);
        let (rpc_changed, speed_changed, threads_changed, proxy_changed, mirrors_changed, autolaunch_changed) = {
            let st = self.state.read();
            let rpc_diff = st.config.rpc_host != cfg.rpc_host
                || st.config.rpc_port != cfg.rpc_port
                || st.config.rpc_enabled != cfg.rpc_enabled
                || st.config.rpc_secret != cfg.rpc_secret
                || st.config.remote_drop_enabled != cfg.remote_drop_enabled;
            let speed_diff = st.config.speed_limit_kbps != cfg.speed_limit_kbps;
            let threads_diff = st.config.default_threads != cfg.default_threads;
            let proxy_diff = st.config.proxy_url != cfg.proxy_url;
            let mirrors_diff = st.config.github_mirrors != cfg.github_mirrors;
            let autolaunch_diff = st.config.auto_launch != cfg.auto_launch;
            (rpc_diff, speed_diff, threads_diff, proxy_diff, mirrors_diff, autolaunch_diff)
        };
        self.engine.set_staging_dir(cfg.staging_dir.clone());
        self.engine.set_bind_interface(cfg.bind_interface.clone());
        if autolaunch_changed {
            let _ = os_win::set_windows_autolaunch(cfg.auto_launch);
        }
        self.config_store.save(&cfg)?;
        let mut active_reloads: Vec<(TaskId, Option<Vec<String>>)> = Vec::new();
        {
            let mut st = self.state.write();
            st.config = cfg.clone();
            if threads_changed || proxy_changed || mirrors_changed {
                let now = Utc::now();
                let mut updated_inactive = Vec::new();
                for t in st.tasks.values_mut() {
                    if t.backend != BackendKind::Native
                        || matches!(
                            t.status,
                            TaskStatus::Completed | TaskStatus::DispatchedExternal
                        )
                    {
                        continue;
                    }
                    let new_mirrors = if parser::is_github_release_url(&t.url) {
                        Some(parser::build_github_mirrors(&t.url, &cfg.github_mirrors))
                    } else {
                        None
                    };
                    if matches!(t.status, TaskStatus::Downloading | TaskStatus::Probing) {
                        active_reloads.push((t.id.clone(), new_mirrors));
                    } else {
                        t.threads = cfg.default_threads;
                        t.proxy = cfg.proxy_url.clone();
                        if let Some(mirrors) = new_mirrors {
                            t.mirror_urls = mirrors;
                            if t.origin == core_model::SourceOrigin::Manual {
                                t.origin = core_model::SourceOrigin::GitHubParser;
                            }
                        }
                        t.updated_at = now;
                        updated_inactive.push(t.clone());
                    }
                }
                for t in updated_inactive {
                    let _ = self.storage.upsert_task(&t);
                }
            }
            st.version = st.version.wrapping_add(1);
        }
        if !active_reloads.is_empty() {
            let engine = self.engine.clone();
            let threads = cfg.default_threads;
            let proxy = cfg.proxy_url.clone();
            for (task_id, new_mirrors) in active_reloads {
                let eng = engine.clone();
                let prx = proxy.clone();
                self.rt.spawn(async move {
                    let _ = eng.reload_task(&task_id, threads, prx, new_mirrors).await;
                });
            }
        }
        if speed_changed {
            self.engine.set_speed_limit_kbps(cfg.speed_limit_kbps);
        }
        if rpc_changed {
            self.restart_rpc_server();
        }
        self.pump_queue();
        self.refresh_health_async();
        Ok(())
    }

    pub fn set_max_concurrent(&self, max_concurrent: usize) -> AppResult<()> {
        let mut cfg = self.config();
        cfg.max_concurrent_tasks = max_concurrent.clamp(1, 16);
        self.save_config(cfg)
    }

    pub fn set_smart_flags(
        &self,
        smart_routing: bool,
        auto_categorize: bool,
        auto_failover: bool,
    ) -> AppResult<()> {
        let mut cfg = self.config();
        cfg.smart_routing = smart_routing;
        cfg.auto_categorize = auto_categorize;
        cfg.auto_failover = auto_failover;
        self.save_config(cfg)
    }

    pub fn restart_rpc_server(&self) {
        if let Some(old) = self.rpc_handle.write().take() {
            old.stop();
        }
        let cfg = self.config();
        if !cfg.rpc_enabled {
            let mut st = self.state.write();
            st.rpc_online = false;
            st.rpc_error = None;
            st.version = st.version.wrapping_add(1);
            return;
        }
        let host_arc: Arc<dyn RpcHost> = Arc::new(self.clone());
        let state = self.state.clone();
        let rpc_handle_slot = self.rpc_handle.clone();
        self.rt.spawn(async move {
            match start_rpc_server(&cfg.rpc_host, cfg.rpc_port, cfg.rpc_secret, host_arc).await {
                Ok(handle) => {
                    let addr = handle.bound_addr.to_string();
                    *rpc_handle_slot.write() = Some(handle);
                    let mut st = state.write();
                    st.rpc_online = true;
                    st.rpc_addr = addr;
                    st.rpc_error = None;
                    st.version = st.version.wrapping_add(1);
                }
                Err(err) => {
                    let mut st = state.write();
                    st.rpc_online = false;
                    st.rpc_error = Some(err);
                    st.version = st.version.wrapping_add(1);
                }
            }
        });
    }

    pub fn submit_task(&self, mut req: DownloadRequest) -> AppResult<TaskId> {
        let cfg = self.config();
        let trimmed_in = req.url.trim().to_string();
        if !trimmed_in.starts_with("http://")
            && !trimmed_in.starts_with("https://")
            && !core_model::is_magnet_url(&trimmed_in)
            && !core_model::is_torrent_target(&trimmed_in)
            && !core_model::is_metalink_target(&trimmed_in)
            && !core_model::is_ftp_or_sftp_url(&trimmed_in)
            && !trimmed_in.to_ascii_lowercase().starts_with("thunder://")
        {
            if let Some(extracted) = core_model::extract_first_http_url(&trimmed_in) {
                req.url = extracted;
            }
        }
        if let Some(decoded) = parser::decode_thunder_url(&req.url) {
            req.url = decoded;
        }
        // Automatically route video-site URLs (from browser extension, Remote Drop, MCP, or Omni-Bar)
        // to our cookie-free Douyin resolver or H.264+AAC yt-dlp streaming worker!
        if core_model::is_video_site_url(&req.url) && !core_model::is_m3u8_url(&req.url) {
            let clean_url = core_model::extract_first_http_url(&req.url)
                .unwrap_or_else(|| req.url.trim().to_string());
            let audio_only = req
                .headers
                .get("x-swiftpull-media-mode")
                .is_some_and(|v| v.eq_ignore_ascii_case("audio"));
            let title_hint = req
                .filename
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "在线视频".to_string());

            if core_model::is_douyin_url(&clean_url) {
                let save_dir = cfg.default_save_dir.join("视频影音");
                let task_id = new_task_id();
                let mut init_req = DownloadRequest::new(clean_url.clone(), save_dir);
                init_req.filename = Some(format!("{}.mp4", core_model::sanitize_filename(&title_hint)));
                init_req.backend = BackendKind::Native;
                init_req.manual_backend = true;
                init_req.origin = core_model::SourceOrigin::MediaYtDlp;
                let mut task = DownloadTask::from_request(task_id.clone(), init_req);
                task.category = TaskCategory::Video;
                task.status = TaskStatus::Probing;
                task.route_reason = Some("抖音免 Cookie 无水印直链解析".to_string());
                task.error = Some("正在解析抖音 1080P 无水印直链...".to_string());
                self.storage.upsert_task(&task)?;
                {
                    let mut st = self.state.write();
                    st.tasks.insert(task.id.clone(), task);
                    st.version = st.version.wrapping_add(1);
                }
                let ctrl = self.clone();
                let tid_bg = task_id.clone();
                self.rt.spawn(async move {
                    match engine_adapters::media::probe_douyin_no_watermark(&clean_url).await {
                        Ok(probed) => {
                            let best = probed.formats.into_iter().find(|f| f.direct_url.is_some());
                            if let Some(fmt) = best {
                                let dl_url = fmt.direct_url.unwrap_or_default();
                                let cur_cfg = ctrl.config();
                                let to_run = {
                                    let mut st = ctrl.state.write();
                                    if let Some(t) = st.tasks.get_mut(&tid_bg) {
                                        let base = core_model::sanitize_filename(probed.title.trim());
                                        let fname = if base.to_ascii_lowercase().ends_with(&format!(".{}", fmt.ext)) {
                                            base
                                        } else {
                                            format!("{base}.{}", fmt.ext)
                                        };
                                        t.url = dl_url;
                                        t.filename = core_model::unique_filename_in_dir(&t.save_dir, &fname);
                                        t.total_bytes = fmt.filesize;
                                        t.threads = cur_cfg.default_threads.clamp(16, 64);
                                        t.headers.insert(
                                            "User-Agent".into(),
                                            engine_adapters::media::DOUYIN_MOBILE_UA.to_string(),
                                        );
                                        t.proxy = None;
                                        t.route_reason = Some(format!("抖音无水印直链 · {}", fmt.resolution));
                                        t.status = TaskStatus::Queued;
                                        t.error = None;
                                        t.updated_at = Utc::now();
                                        let cloned = t.clone();
                                        st.version = st.version.wrapping_add(1);
                                        Some(cloned)
                                    } else {
                                        None
                                    }
                                };
                                if let Some(t) = to_run {
                                    let _ = ctrl.storage.upsert_task(&t);
                                    ctrl.pump_queue();
                                }
                            } else {
                                let mut st = ctrl.state.write();
                                if let Some(t) = st.tasks.get_mut(&tid_bg) {
                                    t.status = TaskStatus::Failed;
                                    t.error = Some("未找到可下载的抖音视频直链".to_string());
                                    let _ = ctrl.storage.upsert_task(t);
                                    st.version = st.version.wrapping_add(1);
                                }
                            }
                        }
                        Err(e) => {
                            let mut st = ctrl.state.write();
                            if let Some(t) = st.tasks.get_mut(&tid_bg) {
                                t.status = TaskStatus::Failed;
                                t.error = Some(format!("抖音解析失败: {e}"));
                                let _ = ctrl.storage.upsert_task(t);
                                st.version = st.version.wrapping_add(1);
                            }
                        }
                    }
                });
                return Ok(task_id);
            }

            let (fmt_id, fmt_label, ext, sub_dir) = if audio_only {
                (
                    "bestaudio/best".to_string(),
                    "仅音频 (MP3)".to_string(),
                    "mp3".to_string(),
                    "音频音乐",
                )
            } else {
                (
                    "bestvideo[vcodec^=avc1]+bestaudio[acodec^=mp4a]/bestvideo[ext=mp4][vcodec!^=av01][vcodec!^=hev1][vcodec!^=hvc1]+bestaudio[ext=m4a]/bestvideo+bestaudio/best".to_string(),
                    "最高画质 (通用 H.264)".to_string(),
                    "mp4".to_string(),
                    "视频影音",
                )
            };
            let save_dir = cfg.default_save_dir.join(sub_dir);
            return self.submit_media_download_task(
                clean_url,
                title_hint,
                fmt_id,
                fmt_label,
                ext,
                true,
                save_dir,
                None,
            );
        }
        if core_model::requires_aria2_compatible_backend(&req.url) {
            if req.origin == core_model::SourceOrigin::Manual {
                req.origin = if core_model::is_magnet_url(&req.url)
                    || core_model::is_torrent_target(&req.url)
                {
                    core_model::SourceOrigin::BitTorrent
                } else if core_model::is_metalink_target(&req.url) {
                    core_model::SourceOrigin::Metalink
                } else {
                    core_model::SourceOrigin::FtpSftp
                };
            }
            if core_model::is_magnet_url(&req.url)
                && req.filename.as_deref().is_none_or(|s| s.trim().is_empty())
            {
                req.filename = Some(parser::extract_magnet_display_name(&req.url));
            }
        }
        let plan = core_model::decide_smart_plan(&req, &cfg);
        req.backend = plan.backend;
        req.threads = plan.threads;
        req.save_dir = plan.save_dir;
        req.proxy = plan.proxy.or_else(|| {
            if core_model::is_magnet_url(&req.url)
                || core_model::is_torrent_target(&req.url)
                || core_model::is_metalink_target(&req.url)
                || engine_native::is_domestic_direct_host(&req.url)
            {
                None
            } else {
                engine_native::detect_configured_windows_proxy()
            }
        });
        let mut route_reason = plan.route_reason;
        // Apply user-defined Site Rules
        if let Some(rule) = core_model::match_site_rule(&req.url, &cfg.site_rules) {
            if let Some(b) = rule.backend {
                req.backend = b;
            }
            if let Some(th) = rule.threads {
                req.threads = th.clamp(1, core_model::MAX_THREADS);
            }
            if let Some(sd) = &rule.save_dir {
                req.save_dir = sd.clone();
            }
            match rule.proxy_mode {
                SiteProxyMode::Direct => req.proxy = None,
                SiteProxyMode::ForceProxy => {
                    if req.proxy.is_none() {
                        req.proxy = cfg
                            .proxy_url
                            .clone()
                            .or_else(engine_native::detect_configured_windows_proxy);
                    }
                }
                SiteProxyMode::Auto => {}
            }
            for (k, v) in &rule.headers {
                req.headers.entry(k.clone()).or_insert_with(|| v.clone());
            }
            route_reason = format!("站点规则 · {} → {}", rule.domain_pattern, req.backend.short_label());
        }
        // Apply optional JSON parser plugins from data_dir/plugins
        let plugins_dir = default_app_data_dir().join("plugins");
        let plugins = parser::extras::load_parser_plugins(&plugins_dir);
        if !plugins.is_empty() {
            let force_direct = parser::extras::apply_parser_plugins(
                &req.url,
                &mut req.headers,
                &mut req.mirror_urls,
                &plugins,
            );
            if force_direct {
                req.proxy = None;
            }
        }
        if req.mirror_urls.is_empty() && parser::is_github_release_url(&req.url) {
            req.mirror_urls = parser::build_github_mirrors(&req.url, &cfg.github_mirrors);
            if req.origin == core_model::SourceOrigin::Manual {
                req.origin = core_model::SourceOrigin::GitHubParser;
            }
        } else if req.mirror_urls.is_empty() && core_model::is_huggingface_url(&req.url) {
            req.mirror_urls = parser::extras::build_huggingface_mirrors(&req.url);
            route_reason = "智能路由 · HuggingFace 模型镜像双路加速".to_string();
        }
        let is_bt_or_meta = core_model::is_magnet_url(&req.url)
            || core_model::is_torrent_target(&req.url)
            || core_model::is_metalink_target(&req.url);
        let task_id = new_task_id();
        let mut task = DownloadTask::from_request(task_id.clone(), req);
        task.category = plan.category;
        task.route_reason = Some(route_reason);
        if !is_bt_or_meta {
            task.filename = core_model::unique_filename_in_dir(&task.save_dir, &task.filename);
        }
        task.status = TaskStatus::Queued;
        self.storage.upsert_task(&task)?;
        {
            let mut st = self.state.write();
            st.tasks.insert(task.id.clone(), task);
            st.version = st.version.wrapping_add(1);
        }

        self.pump_queue();
        Ok(task_id)
    }

    pub fn prioritize_task(&self, id: &TaskId) -> AppResult<()> {
        let updated = {
            let mut st = self.state.write();
            let max_pri = st.tasks.values().map(|t| t.priority).max().unwrap_or(0);
            if let Some(t) = st.tasks.get_mut(id) {
                t.priority = max_pri.saturating_add(1);
                if matches!(t.status, TaskStatus::Paused | TaskStatus::Failed) {
                    t.status = TaskStatus::Queued;
                    t.error = None;
                }
                t.updated_at = Utc::now();
                let cloned = t.clone();
                st.version = st.version.wrapping_add(1);
                Some(cloned)
            } else {
                None
            }
        };
        if let Some(t) = updated {
            let _ = self.storage.upsert_task(&t);
            self.pump_queue();
        }
        Ok(())
    }

    pub fn force_start_task(&self, id: &TaskId) -> AppResult<()> {
        let cfg = self.config();
        let to_launch = {
            let mut st = self.state.write();
            if let Some(t) = st.tasks.get_mut(id) {
                if matches!(t.status, TaskStatus::Queued | TaskStatus::Paused | TaskStatus::Failed) {
                    t.status = TaskStatus::Probing;
                    t.error = None;
                    t.updated_at = Utc::now();
                    let cloned = t.clone();
                    st.version = st.version.wrapping_add(1);
                    Some(cloned)
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(t) = to_launch {
            let _ = self.storage.upsert_task(&t);
            self.launch_task_now(t, cfg);
        }
        Ok(())
    }

    fn start_queue_pump_worker(&self, mut stop_rx: tokio::sync::watch::Receiver<bool>) {
        let ctrl = self.clone();
        self.rt.spawn(async move {
            loop {
                tokio::select! {
                    _ = stop_rx.changed() => {
                        if *stop_rx.borrow() {
                            return;
                        }
                    }
                    _ = ctrl.queue_notify.notified() => {
                        ctrl.handle_native_failures_for_failover();
                        ctrl.pump_queue();
                    }
                }
            }
        });
    }

    fn handle_native_failures_for_failover(&self) {
        let failed_ids: Vec<(TaskId, String)> = {
            let st = self.state.read();
            if !st.config.auto_failover {
                return;
            }
            st.tasks
                .values()
                .filter(|t| {
                    t.backend == BackendKind::Native
                        && t.status == TaskStatus::Failed
                        && t.auto_failover_count == 0
                })
                .map(|t| (t.id.clone(), t.error.clone().unwrap_or_default()))
                .collect()
        };
        for (id, err) in failed_ids {
            let _ = self.try_auto_failover(&id, &err);
        }
    }

    pub fn pump_queue(&self) {
        let (cfg, to_launch): (AppConfig, Vec<DownloadTask>) = {
            let mut st = self.state.write();
            let cfg = st.config.clone();
            let max_conc = cfg.max_concurrent_tasks.max(1);
            let mut running = st
                .tasks
                .values()
                .filter(|t| {
                    matches!(
                        t.status,
                        TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::Verifying
                    )
                })
                .count();
            let mut launched = Vec::new();
            let cur_hour = chrono::Local::now().hour() as u8;
            while running < max_conc {
                let next_id = st
                    .tasks
                    .values()
                    .filter(|t| {
                        if t.status != TaskStatus::Queued {
                            return false;
                        }
                        if let Some(q) = cfg.queues.iter().find(|q| q.id == t.queue_id) {
                            if !q.enabled {
                                return false;
                            }
                            if !core_model::is_within_schedule(
                                q.schedule_start_hour,
                                q.schedule_end_hour,
                                cur_hour,
                            ) {
                                return false;
                            }
                        }
                        true
                    })
                    .max_by(|a, b| a.priority.cmp(&b.priority).then_with(|| b.created_at.cmp(&a.created_at)))
                    .map(|t| t.id.clone());
                let Some(id) = next_id else {
                    break;
                };
                if let Some(t) = st.tasks.get_mut(&id) {
                    t.status = TaskStatus::Probing;
                    t.updated_at = Utc::now();
                    launched.push(t.clone());
                    running += 1;
                }
            }
            if !launched.is_empty() {
                st.version = st.version.wrapping_add(1);
            }
            (cfg, launched)
        };
        for t in to_launch {
            let _ = self.storage.upsert_task(&t);
            self.launch_task_now(t, cfg.clone());
        }
    }

    fn try_auto_failover(&self, task_id: &TaskId, err_msg: &str) -> bool {
        let next = {
            let mut st = self.state.write();
            if !st.config.auto_failover {
                return false;
            }
            let Some(t) = st.tasks.get_mut(task_id) else {
                return false;
            };
            if t.origin == core_model::SourceOrigin::MediaYtDlp {
                return false;
            }
            if t.auto_failover_count > 0 {
                return false;
            }
            let is_bt_or_ftp = core_model::requires_aria2_compatible_backend(&t.url);
            let target_backend = match t.backend {
                BackendKind::Native if !is_bt_or_ftp => BackendKind::Aria2,
                BackendKind::Gopeed if is_bt_or_ftp => BackendKind::Aria2,
                BackendKind::Aria2 | BackendKind::Motrix | BackendKind::Gopeed if !is_bt_or_ftp => {
                    BackendKind::Native
                }
                _ => return false,
            };
            let prev_label = t.backend.short_label();
            t.backend = target_backend;
            t.auto_failover_count = t.auto_failover_count.saturating_add(1);
            t.external_gid = None;
            t.status = TaskStatus::Queued;
            t.route_reason = Some(format!(
                "故障自愈 · {prev_label} → {}",
                target_backend.short_label()
            ));
            t.error = Some(format!(
                "已自动切换至 {} 重试（原错误: {}）",
                target_backend.label(),
                err_msg.chars().take(60).collect::<String>()
            ));
            t.updated_at = Utc::now();
            let cloned = t.clone();
            st.version = st.version.wrapping_add(1);
            cloned
        };
        let _ = self.storage.upsert_task(&next);
        true
    }

    fn launch_task_now(&self, mut task: DownloadTask, cfg: AppConfig) {
        if task.origin == core_model::SourceOrigin::MediaYtDlp
            && task.headers.contains_key("x-swiftpull-ytdlp-format")
        {
            self.spawn_media_ytdlp_worker(task, cfg);
            return;
        }
        if task.backend == BackendKind::Native {
            let engine = self.engine.clone();
            let _guard = self.rt.enter();
            if let Err(e) = engine.start_or_resume(task.clone()) {
                task.status = TaskStatus::Failed;
                task.error = Some(e.to_string());
                task.updated_at = Utc::now();
                let _ = self.storage.upsert_task(&task);
                {
                    let mut st = self.state.write();
                    st.tasks.insert(task.id.clone(), task);
                    st.version = st.version.wrapping_add(1);
                }
                self.queue_notify.notify_one();
            }
            return;
        }
        let req = task.to_request();
        let state = self.state.clone();
        let storage = self.storage.clone();
        let sidecars = self.sidecars.clone();
        let ctrl_for_failover = self.clone();
        self.rt.spawn(async move {
            if let Some(kind) = ManagedEngineKind::from_backend(req.backend) {
                let port = engine_adapters::sidecar::endpoint_port(kind, &cfg);
                if !engine_adapters::sidecar::is_local_port_open(port) {
                    if let Err(e) = sidecars.install_and_start(kind, &cfg).await {
                        let err_str = format!("内置 {} 启动失败: {e}", kind.label());
                        if !ctrl_for_failover.try_auto_failover(&task.id, &err_str) {
                            task.status = TaskStatus::Failed;
                            task.error = Some(err_str);
                            task.updated_at = Utc::now();
                            let _ = storage.upsert_task(&task);
                            let mut st = state.write();
                            st.tasks.insert(task.id.clone(), task);
                            st.version = st.version.wrapping_add(1);
                        }
                        ctrl_for_failover.queue_notify.notify_one();
                        return;
                    }
                }
            }
            match dispatch_external(&cfg, &req).await {
                Ok(res) => {
                    task.status = if matches!(
                        task.backend,
                        BackendKind::Aria2 | BackendKind::Motrix | BackendKind::Gopeed
                    ) {
                        TaskStatus::Downloading
                    } else {
                        TaskStatus::DispatchedExternal
                    };
                    task.external_gid = Some(res.external_gid);
                    task.error = Some(res.message);
                    task.updated_at = Utc::now();
                    let _ = storage.upsert_task(&task);
                    let mut st = state.write();
                    st.tasks.insert(task.id.clone(), task);
                    st.version = st.version.wrapping_add(1);
                    if st
                        .tasks
                        .values()
                        .any(|t| t.status == TaskStatus::Queued)
                    {
                        drop(st);
                        ctrl_for_failover.queue_notify.notify_one();
                    }
                }
                Err(e) => {
                    let err_str = e.to_string();
                    if !ctrl_for_failover.try_auto_failover(&task.id, &err_str) {
                        task.status = TaskStatus::Failed;
                        task.error = Some(err_str);
                        task.updated_at = Utc::now();
                        let _ = storage.upsert_task(&task);
                        let mut st = state.write();
                        st.tasks.insert(task.id.clone(), task);
                        st.version = st.version.wrapping_add(1);
                    }
                    ctrl_for_failover.queue_notify.notify_one();
                }
            }
        });
    }

    pub fn pause_task(&self, id: &TaskId) -> AppResult<()> {
        let task_opt = self.state.read().tasks.get(id).cloned();
        let Some(mut task) = task_opt else {
            return Ok(());
        };
        if task.status == TaskStatus::Queued {
            task.status = TaskStatus::Paused;
            task.speed_bps = 0;
            task.disk_write_bps = 0;
            task.eta_secs = None;
            task.updated_at = Utc::now();
            let _ = self.storage.upsert_task(&task);
            let mut st = self.state.write();
            st.pending_status.remove(id);
            st.tasks.insert(task.id.clone(), task);
            st.version = st.version.wrapping_add(1);
            return Ok(());
        }
        let guard_until = std::time::Instant::now() + std::time::Duration::from_secs(6);
        task.status = TaskStatus::Paused;
        task.speed_bps = 0;
        task.disk_write_bps = 0;
        task.active_threads = 0;
        task.eta_secs = None;
        task.updated_at = Utc::now();
        {
            let mut st = self.state.write();
            st.pending_status
                .insert(id.clone(), (TaskStatus::Paused, guard_until));
            st.tasks.insert(task.id.clone(), task.clone());
            st.version = st.version.wrapping_add(1);
        }
        let _ = self.storage.upsert_task(&task);

        if task.origin == core_model::SourceOrigin::MediaYtDlp
            && task.headers.contains_key("x-swiftpull-ytdlp-format")
        {
            if let Some(tok) = self.media_cancels.lock().remove(id) {
                tok.cancel();
            }
            self.queue_notify.notify_one();
            self.pump_queue();
            return Ok(());
        }
        if task.backend == BackendKind::Native {
            let res = self.engine.pause(id);
            self.queue_notify.notify_one();
            self.pump_queue();
            return res;
        }
        if let Some(gid) = task.external_gid.clone() {
            let cfg = self.config();
            let backend = task.backend;
            let notify = self.queue_notify.clone();
            self.rt.spawn(async move {
                match backend {
                    BackendKind::Aria2 => {
                        let _ = Aria2Adapter::aria2(cfg.aria2).pause(&gid).await;
                    }
                    BackendKind::Motrix => {
                        let _ = Aria2Adapter::motrix(cfg.motrix).pause(&gid).await;
                    }
                    BackendKind::Gopeed => {
                        let _ = GopeedAdapter::new(cfg.gopeed).pause(&gid).await;
                    }
                    _ => {}
                }
                notify.notify_one();
            });
        }
        self.pump_queue();
        Ok(())
    }

    pub fn resume_task(&self, id: &TaskId) -> AppResult<()> {
        let task_opt = self.state.read().tasks.get(id).cloned();
        let Some(mut task) = task_opt else {
            return Ok(());
        };
        let prev_status = task.status;
        let cfg = self.config();
        if parser::is_github_release_url(&task.url) {
            task.mirror_urls = parser::build_github_mirrors(&task.url, &cfg.github_mirrors);
            if task.origin == core_model::SourceOrigin::Manual {
                task.origin = core_model::SourceOrigin::GitHubParser;
            }
        }
        task.proxy = cfg.proxy_url.clone().or_else(|| {
            if engine_native::is_domestic_direct_host(&task.url) {
                None
            } else {
                engine_native::detect_configured_windows_proxy()
            }
        });
        if task.backend == BackendKind::Native {
            task.threads = cfg.default_threads.clamp(1, core_model::MAX_THREADS);
            task.status = TaskStatus::Queued;
            task.error = None;
            task.updated_at = Utc::now();
            let _ = self.storage.upsert_task(&task);
            {
                let mut st = self.state.write();
                st.pending_status.remove(id);
                st.tasks.insert(task.id.clone(), task);
                st.version = st.version.wrapping_add(1);
            }
            self.pump_queue();
            return Ok(());
        }
        let guard_until = std::time::Instant::now() + std::time::Duration::from_secs(6);
        let req = task.to_request();
        task.status = TaskStatus::Downloading;
        task.error = None;
        task.updated_at = Utc::now();
        {
            let mut st = self.state.write();
            st.pending_status
                .insert(id.clone(), (TaskStatus::Downloading, guard_until));
            st.tasks.insert(task.id.clone(), task.clone());
            st.version = st.version.wrapping_add(1);
        }
        let state = self.state.clone();
        let storage = self.storage.clone();
        let sidecars = self.sidecars.clone();
        self.rt.spawn(async move {
            if let Some(kind) = ManagedEngineKind::from_backend(req.backend) {
                let port = engine_adapters::sidecar::endpoint_port(kind, &cfg);
                if !engine_adapters::sidecar::is_local_port_open(port) {
                    if let Err(e) = sidecars.install_and_start(kind, &cfg).await {
                        task.status = TaskStatus::Failed;
                        task.speed_bps = 0;
                        task.disk_write_bps = 0;
                        task.error = Some(format!("内置 {} 启动失败: {e}", kind.label()));
                        task.updated_at = Utc::now();
                        let _ = storage.upsert_task(&task);
                        let mut st = state.write();
                        st.pending_status.remove(&task.id);
                        st.tasks.insert(task.id.clone(), task);
                        st.version = st.version.wrapping_add(1);
                        return;
                    }
                }
            }
            if prev_status != TaskStatus::Failed {
                if let Some(gid) = task.external_gid.clone() {
                    let res = match task.backend {
                        BackendKind::Aria2 => Aria2Adapter::aria2(cfg.aria2.clone()).unpause(&gid).await,
                        BackendKind::Motrix => Aria2Adapter::motrix(cfg.motrix.clone()).unpause(&gid).await,
                        BackendKind::Gopeed => GopeedAdapter::new(cfg.gopeed.clone()).unpause(&gid).await,
                        _ => Err(core_model::SwiftPullError::InvalidInput("manual".into())),
                    };
                    if res.is_ok() {
                        task.status = TaskStatus::Downloading;
                        task.error = None;
                        task.updated_at = Utc::now();
                        let _ = storage.upsert_task(&task);
                        let mut st = state.write();
                        if !st
                            .pending_status
                            .get(&task.id)
                            .is_some_and(|(expected, _)| *expected == TaskStatus::Paused)
                        {
                            st.tasks.insert(task.id.clone(), task);
                            st.version = st.version.wrapping_add(1);
                        }
                        return;
                    }
                }
            }
            match dispatch_external(&cfg, &req).await {
                Ok(res) => {
                    task.status = if matches!(
                        task.backend,
                        BackendKind::Aria2 | BackendKind::Motrix | BackendKind::Gopeed
                    ) {
                        TaskStatus::Downloading
                    } else {
                        TaskStatus::DispatchedExternal
                    };
                    task.external_gid = Some(res.external_gid);
                    task.error = Some(res.message);
                }
                Err(e) => {
                    task.status = TaskStatus::Failed;
                    task.speed_bps = 0;
                    task.disk_write_bps = 0;
                    task.error = Some(e.to_string());
                }
            }
            task.updated_at = Utc::now();
            let _ = storage.upsert_task(&task);
            let mut st = state.write();
            if task.status == TaskStatus::Failed {
                st.pending_status.remove(&task.id);
            }
            if !st
                .pending_status
                .get(&task.id)
                .is_some_and(|(expected, _)| *expected == TaskStatus::Paused)
            {
                st.tasks.insert(task.id.clone(), task);
                st.version = st.version.wrapping_add(1);
            }
        });
        Ok(())
    }

    pub fn remove_task(&self, id: &TaskId, delete_files: bool) -> AppResult<()> {
        let task_opt = self.state.write().tasks.remove(id);
        if let Some(task) = task_opt {
            if let Some(tok) = self.media_cancels.lock().remove(id) {
                tok.cancel();
            }
            if task.backend == BackendKind::Native {
                let _ = self.engine.cancel(id, delete_files);
            } else if let Some(gid) = task.external_gid.clone() {
                let cfg = self.config();
                let backend = task.backend;
                self.rt.spawn(async move {
                    match backend {
                        BackendKind::Aria2 => {
                            Aria2Adapter::aria2(cfg.aria2).force_remove_and_purge(&gid).await;
                        }
                        BackendKind::Motrix => {
                            Aria2Adapter::motrix(cfg.motrix).force_remove_and_purge(&gid).await;
                        }
                        BackendKind::Gopeed => {
                            let _ = GopeedAdapter::new(cfg.gopeed).remove(&gid).await;
                        }
                        _ => {}
                    }
                });
            }
            if delete_files {
                let part = task.part_path();
                let final_p = task.final_path();
                let aria2_ctrl = std::path::PathBuf::from(format!("{}.aria2", final_p.to_string_lossy()));
                let ytdlp_part = std::path::PathBuf::from(format!("{}.part", final_p.to_string_lossy()));
                let remove_path = |p: &std::path::Path| {
                    if p.is_dir() {
                        let _ = fs::remove_dir_all(p);
                    } else if p.exists() {
                        let _ = fs::remove_file(p);
                    }
                };
                remove_path(&part);
                remove_path(&final_p);
                remove_path(&aria2_ctrl);
                remove_path(&ytdlp_part);
                // Retry once after 250ms in case an active engine handle was still releasing on Windows
                if part.exists() || final_p.exists() || aria2_ctrl.exists() || ytdlp_part.exists() {
                    self.rt.spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                        for p in [part, final_p, aria2_ctrl, ytdlp_part] {
                            if p.is_dir() {
                                let _ = fs::remove_dir_all(&p);
                            } else if p.exists() {
                                let _ = fs::remove_file(&p);
                            }
                        }
                    });
                }
            }
        }
        let _ = self.storage.delete_task(id);
        {
            let mut st = self.state.write();
            st.version = st.version.wrapping_add(1);
        }
        self.pump_queue();
        Ok(())
    }

    pub fn pause_all(&self) {
        let ids: Vec<TaskId> = self
            .state
            .read()
            .tasks
            .values()
            .filter(|t| t.status.is_active())
            .map(|t| t.id.clone())
            .collect();
        for id in ids {
            let _ = self.pause_task(&id);
        }
    }

    pub fn resume_all(&self) {
        let ids: Vec<TaskId> = self
            .state
            .read()
            .tasks
            .values()
            .filter(|t| matches!(t.status, TaskStatus::Paused | TaskStatus::Failed))
            .map(|t| t.id.clone())
            .collect();
        for id in ids {
            let _ = self.resume_task(&id);
        }
    }

    pub fn refresh_health_async(&self) {
        let cfg = self.config();
        let state = self.state.clone();
        let sidecars = self.sidecars.clone();
        self.rt.spawn(async move {
            let list = check_all_health(&cfg).await;
            let managed = sidecars.statuses();
            let mut st = state.write();
            st.health = list;
            st.managed_engines = managed;
            st.version = st.version.wrapping_add(1);
        });
    }

    fn auto_start_installed_sidecars(&self) {
        let cfg = self.config();
        let sidecars = self.sidecars.clone();
        let state = self.state.clone();
        self.rt.spawn(async move {
            let mut started_any = false;
            for kind in ManagedEngineKind::ALL {
                let want = match kind {
                    ManagedEngineKind::Aria2 => cfg.aria2.auto_start_managed,
                    ManagedEngineKind::Motrix => cfg.motrix.auto_start_managed,
                    ManagedEngineKind::Gopeed => cfg.gopeed.auto_start_managed,
                };
                if want && sidecars.is_installed(kind) {
                    if sidecars.start_installed(kind, &cfg).await.is_ok() {
                        started_any = true;
                    }
                }
            }
            if started_any {
                let list = check_all_health(&cfg).await;
                let managed = sidecars.statuses();
                let mut st = state.write();
                st.health = list;
                st.managed_engines = managed;
                st.version = st.version.wrapping_add(1);
            }
        });
    }

    pub async fn install_and_start_managed_engine(
        &self,
        backend: BackendKind,
    ) -> AppResult<String> {
        let Some(kind) = ManagedEngineKind::from_backend(backend) else {
            return Err(core_model::SwiftPullError::InvalidInput(format!(
                "{} 不支持内置托管",
                backend.label()
            )));
        };
        let mut cfg = self.config();
        let msg = self.sidecars.install_and_start(kind, &cfg).await?;
        match kind {
            ManagedEngineKind::Aria2 => cfg.aria2.auto_start_managed = true,
            ManagedEngineKind::Motrix => cfg.motrix.auto_start_managed = true,
            ManagedEngineKind::Gopeed => cfg.gopeed.auto_start_managed = true,
        }
        let _ = self.config_store.save(&cfg);
        let health = check_all_health(&cfg).await;
        let managed = self.sidecars.statuses();
        {
            let mut st = self.state.write();
            st.config = cfg;
            st.health = health;
            st.managed_engines = managed;
            st.version = st.version.wrapping_add(1);
        }
        Ok(msg)
    }

    pub fn stop_managed_engine(&self, backend: BackendKind) -> AppResult<()> {
        let Some(kind) = ManagedEngineKind::from_backend(backend) else {
            return Ok(());
        };
        self.sidecars.stop(kind);
        let mut cfg = self.config();
        match kind {
            ManagedEngineKind::Aria2 => cfg.aria2.auto_start_managed = false,
            ManagedEngineKind::Motrix => cfg.motrix.auto_start_managed = false,
            ManagedEngineKind::Gopeed => cfg.gopeed.auto_start_managed = false,
        }
        let _ = self.config_store.save(&cfg);
        {
            let mut st = self.state.write();
            st.config = cfg;
            st.managed_engines = self.sidecars.statuses();
            st.version = st.version.wrapping_add(1);
        }
        self.refresh_health_async();
        Ok(())
    }

    pub async fn install_and_start_all_managed_engines(&self) -> AppResult<String> {
        let mut cfg = self.config();
        let mut ok_labels = Vec::new();
        let mut errs = Vec::new();
        for kind in ManagedEngineKind::ALL {
            match self.sidecars.install_and_start(kind, &cfg).await {
                Ok(_) => {
                    ok_labels.push(kind.label());
                    match kind {
                        ManagedEngineKind::Aria2 => cfg.aria2.auto_start_managed = true,
                        ManagedEngineKind::Motrix => cfg.motrix.auto_start_managed = true,
                        ManagedEngineKind::Gopeed => cfg.gopeed.auto_start_managed = true,
                    }
                }
                Err(e) => errs.push(format!("{}: {e}", kind.label())),
            }
        }
        let _ = self.config_store.save(&cfg);
        let health = check_all_health(&cfg).await;
        let managed = self.sidecars.statuses();
        {
            let mut st = self.state.write();
            st.config = cfg;
            st.health = health;
            st.managed_engines = managed;
            st.version = st.version.wrapping_add(1);
        }
        if errs.is_empty() {
            Ok(format!("已全部启动: {}", ok_labels.join("、")))
        } else if ok_labels.is_empty() {
            Err(core_model::SwiftPullError::Backend {
                backend: "Managed".to_string(),
                message: errs.join(" | "),
            })
        } else {
            Ok(format!(
                "已启动: {}；失败: {}",
                ok_labels.join("、"),
                errs.join(" | ")
            ))
        }
    }

    pub async fn smart_resolve_async(
        &self,
        input: String,
        extra_headers: HashMap<String, String>,
    ) -> AppResult<ResolvedFile> {
        if core_model::is_douyin_url(&input) {
            let probed = engine_adapters::media::probe_douyin_no_watermark(&input).await?;
            let best = probed
                .formats
                .iter()
                .find(|f| f.direct_url.is_some())
                .ok_or_else(|| core_model::SwiftPullError::Parser {
                    parser: "douyin".into(),
                    message: "未获取到抖音无水印直链".into(),
                })?;
            let mut headers = extra_headers;
            headers
                .entry("User-Agent".to_string())
                .or_insert_with(|| engine_adapters::media::DOUYIN_MOBILE_UA.to_string());
            let base = core_model::sanitize_filename(probed.title.trim());
            let filename = if base.to_ascii_lowercase().ends_with(&format!(".{}", best.ext)) {
                base
            } else {
                format!("{base}.{}", best.ext)
            };
            return Ok(ResolvedFile {
                url: best.direct_url.clone().unwrap_or_default(),
                mirror_urls: Vec::new(),
                filename,
                size: best.filesize,
                range_supported: Some(true),
                headers,
                expected_hash: None,
                origin: core_model::SourceOrigin::MediaYtDlp,
            });
        }
        let cfg = self.config();
        parser::smart_resolve(
            &input,
            &extra_headers,
            cfg.proxy_url.as_deref(),
            &cfg.github_mirrors,
        )
        .await
    }

    pub fn save_quark_cookie(&self, cookie: &str) -> AppResult<()> {
        let trimmed = cookie.trim().to_string();
        if trimmed.is_empty() {
            self.cookie_cache.write().remove(SECRET_QUARK_COOKIE);
        } else {
            self.cookie_cache
                .write()
                .insert(SECRET_QUARK_COOKIE.to_string(), trimmed.clone());
        }
        self.secrets.set(SECRET_QUARK_COOKIE, &trimmed)
    }

    pub fn load_quark_cookie(&self) -> String {
        if let Some(v) = self.cookie_cache.read().get(SECRET_QUARK_COOKIE) {
            if !v.trim().is_empty() {
                return v.clone();
            }
        }
        let loaded = self
            .secrets
            .get(SECRET_QUARK_COOKIE)
            .ok()
            .flatten()
            .unwrap_or_default();
        if !loaded.trim().is_empty() {
            self.cookie_cache
                .write()
                .insert(SECRET_QUARK_COOKIE.to_string(), loaded.clone());
        }
        loaded
    }

    pub fn save_baidu_cookie(&self, cookie: &str) -> AppResult<()> {
        let trimmed = cookie.trim().to_string();
        if trimmed.is_empty() {
            self.cookie_cache.write().remove(SECRET_BAIDU_COOKIE);
        } else {
            self.cookie_cache
                .write()
                .insert(SECRET_BAIDU_COOKIE.to_string(), trimmed.clone());
        }
        self.secrets.set(SECRET_BAIDU_COOKIE, &trimmed)
    }

    pub fn load_baidu_cookie(&self) -> String {
        if let Some(v) = self.cookie_cache.read().get(SECRET_BAIDU_COOKIE) {
            if !v.trim().is_empty() {
                return v.clone();
            }
        }
        let loaded = self
            .secrets
            .get(SECRET_BAIDU_COOKIE)
            .ok()
            .flatten()
            .unwrap_or_default();
        if !loaded.trim().is_empty() {
            self.cookie_cache
                .write()
                .insert(SECRET_BAIDU_COOKIE.to_string(), loaded.clone());
        }
        loaded
    }

    pub async fn quark_list(&self, pdir_fid: String) -> AppResult<Vec<NetdiskEntry>> {
        let cookie = self.load_quark_cookie();
        let proxy = self.config().proxy_url;
        parser::quark_list_files(&cookie, &pdir_fid, proxy.as_deref()).await
    }

    pub async fn quark_resolve(&self, fid: String) -> AppResult<ResolvedFile> {
        let cookie = self.load_quark_cookie();
        let proxy = self.config().proxy_url;
        parser::quark_resolve_download(&cookie, &fid, proxy.as_deref()).await
    }

    pub async fn baidu_list(&self, dir: String) -> AppResult<Vec<NetdiskEntry>> {
        let cookie = self.load_baidu_cookie();
        let proxy = self.config().proxy_url;
        parser::baidu_list_files(&cookie, &dir, proxy.as_deref()).await
    }

    pub async fn baidu_resolve(&self, fs_id: String) -> AppResult<ResolvedFile> {
        let cookie = self.load_baidu_cookie();
        let proxy = self.config().proxy_url;
        parser::baidu_resolve_download(&cookie, &fs_id, proxy.as_deref()).await
    }

    pub async fn parse_share_link_async(
        &self,
        raw_text: String,
        passcode: Option<String>,
    ) -> AppResult<ShareParseResult> {
        let optional_cookie = match parser::share::extract_share_url_and_pwd(&raw_text, passcode.as_deref()) {
            Some((ShareProvider::Quark, _, _)) => {
                let ck = self.load_quark_cookie();
                if ck.is_empty() { None } else { Some(ck) }
            }
            Some((ShareProvider::Baidu, _, _)) => {
                let ck = self.load_baidu_cookie();
                if ck.is_empty() { None } else { Some(ck) }
            }
            _ => None,
        };
        let proxy = self.config().proxy_url;
        parser::share::parse_share_link(
            &raw_text,
            passcode.as_deref(),
            optional_cookie.as_deref(),
            proxy.as_deref(),
        )
        .await
    }

    pub fn has_quark_cookie(&self) -> bool {
        !self.load_quark_cookie().trim().is_empty()
    }

    pub fn has_baidu_cookie(&self) -> bool {
        !self.load_baidu_cookie().trim().is_empty()
    }

    pub async fn qr_create_async(
        &self,
        provider: parser::qr_login::QrProvider,
    ) -> AppResult<parser::qr_login::QrSession> {
        let proxy = self.config().proxy_url;
        match provider {
            parser::qr_login::QrProvider::Quark => {
                parser::qr_login::quark_qr_create(proxy.as_deref()).await
            }
            parser::qr_login::QrProvider::Baidu => {
                parser::qr_login::baidu_qr_create(proxy.as_deref()).await
            }
        }
    }

    pub async fn qr_poll_async(
        &self,
        session: parser::qr_login::QrSession,
    ) -> AppResult<parser::qr_login::QrPollState> {
        let proxy = self.config().proxy_url;
        let state = match session.provider {
            parser::qr_login::QrProvider::Quark => {
                parser::qr_login::quark_qr_poll(
                    &session.token_or_sign,
                    &session.request_id,
                    proxy.as_deref(),
                )
                .await?
            }
            parser::qr_login::QrProvider::Baidu => {
                parser::qr_login::baidu_qr_poll(&session.token_or_sign, proxy.as_deref()).await?
            }
        };
        if let parser::qr_login::QrPollState::Confirmed { ref cookie, .. } = state {
            match session.provider {
                parser::qr_login::QrProvider::Quark => {
                    let _ = self.save_quark_cookie(cookie);
                }
                parser::qr_login::QrProvider::Baidu => {
                    let _ = self.save_baidu_cookie(cookie);
                }
            }
        }
        Ok(state)
    }

    pub async fn resolve_share_item_async(&self, item: ShareFileItem) -> AppResult<ResolvedFile> {
        let optional_cookie = match item.provider {
            ShareProvider::Quark => {
                let ck = self.load_quark_cookie();
                if ck.is_empty() { None } else { Some(ck) }
            }
            ShareProvider::Baidu => {
                let ck = self.load_baidu_cookie();
                if ck.is_empty() { None } else { Some(ck) }
            }
            _ => None,
        };
        let proxy = self.config().proxy_url;
        parser::share::resolve_share_item(&item, optional_cookie.as_deref(), proxy.as_deref()).await
    }

    fn start_external_progress_poller(&self, mut stop_rx: tokio::sync::watch::Receiver<bool>) {
        let state = self.state.clone();
        let storage = self.storage.clone();
        let queue_notify = self.queue_notify.clone();
        let engine = self.engine.clone();
        let ctrl_hooks = self.clone();
        self.rt.spawn(async move {
            let mut miss_counts: std::collections::HashMap<TaskId, u32> =
                std::collections::HashMap::new();
            let mut last_ext_completed: std::collections::HashMap<TaskId, (u64, std::time::Instant)> =
                std::collections::HashMap::new();
            let mut meta_started: std::collections::HashMap<TaskId, std::time::Instant> =
                std::collections::HashMap::new();
            let mut tick_count: u64 = 0;
            loop {
                tokio::select! {
                    _ = stop_rx.changed() => {
                        if *stop_rx.borrow() {
                            os_win::set_sleep_prevention(false);
                            return;
                        }
                    }
                    _ = tokio::time::sleep(std::time::Duration::from_secs(1)) => {}
                }
                tick_count = tick_count.wrapping_add(1);

                // Sample rolling 24-point global + per-task Steam telemetry + WakeLock + GameMode
                let (want_wake_lock, prev_wake_lock, check_game_mode, manual_game, game_limit, base_limit, waiting_net_ids) = {
                    let mut st = state.write();
                    let now_inst = std::time::Instant::now();
                    st.pending_status.retain(|_, (_, until)| *until > now_inst);

                    let mut cur_speed: u64 = 0;
                    let mut has_active = false;
                    let mut waiting_net = Vec::new();
                    for t in st.tasks.values_mut() {
                        if t.waiting_network && t.status == TaskStatus::Failed {
                            waiting_net.push(t.id.clone());
                        }
                        if matches!(
                            t.status,
                            TaskStatus::Downloading | TaskStatus::Probing | TaskStatus::Verifying
                        ) {
                            has_active = true;
                            if t.status == TaskStatus::Downloading {
                                cur_speed = cur_speed.saturating_add(t.speed_bps);
                            }
                            t.net_history.push(t.speed_bps);
                            if t.net_history.len() > 24 {
                                let excess = t.net_history.len() - 24;
                                t.net_history.drain(0..excess);
                            }
                            t.disk_history.push(t.disk_write_bps);
                            if t.disk_history.len() > 24 {
                                let excess = t.disk_history.len() - 24;
                                t.disk_history.drain(0..excess);
                            }
                        }
                    }
                    let prev_speed = st.speed_history.last().copied().unwrap_or(0);
                    st.speed_history.push(cur_speed);
                    if st.speed_history.len() > 24 {
                        let excess = st.speed_history.len() - 24;
                        st.speed_history.drain(0..excess);
                    }
                    if has_active || cur_speed != prev_speed || cur_speed > 0 {
                        st.version = st.version.wrapping_add(1);
                    }
                    let want_wl = has_active && st.config.prevent_sleep;
                    let prev_wl = st.wake_lock_active;
                    st.wake_lock_active = want_wl;
                    (
                        want_wl,
                        prev_wl,
                        st.config.auto_game_mode && !st.manual_game_mode && tick_count % 3 == 0,
                        st.manual_game_mode,
                        st.config.game_mode_limit_kbps,
                        st.config.speed_limit_kbps,
                        waiting_net,
                    )
                };

                if want_wake_lock != prev_wake_lock {
                    os_win::set_sleep_prevention(want_wake_lock);
                }
                if check_game_mode && !manual_game {
                    let in_game = os_win::is_fullscreen_game_active();
                    let prev_game = state.read().game_mode_active;
                    if in_game != prev_game {
                        engine.set_speed_limit_kbps(if in_game { game_limit } else { base_limit });
                        let mut st = state.write();
                        st.game_mode_active = in_game;
                        st.version = st.version.wrapping_add(1);
                    }
                }
                if !waiting_net_ids.is_empty() && tick_count % 5 == 0 && os_win::is_network_likely_online() {
                    for wid in waiting_net_ids {
                        {
                            let mut st = state.write();
                            if let Some(t) = st.tasks.get_mut(&wid) {
                                t.waiting_network = false;
                            }
                        }
                        let _ = ctrl_hooks.resume_task(&wid);
                    }
                }

                let (cfg, targets): (AppConfig, Vec<(TaskId, BackendKind, String, TaskStatus)>) = {
                    let st = state.read();
                    let now_inst = std::time::Instant::now();
                    let list = st
                        .tasks
                        .values()
                        .filter(|t| {
                            let pause_pending = st
                                .pending_status
                                .get(&t.id)
                                .is_some_and(|&(exp, until)| {
                                    exp == TaskStatus::Paused && until > now_inst
                                });
                            matches!(
                                t.backend,
                                BackendKind::Aria2 | BackendKind::Motrix | BackendKind::Gopeed
                            ) && !matches!(
                                t.status,
                                TaskStatus::Completed | TaskStatus::Failed | TaskStatus::Paused
                            ) && !pause_pending
                                && t.external_gid.is_some()
                        })
                        .filter_map(|t| {
                            t.external_gid
                                .clone()
                                .map(|gid| (t.id.clone(), t.backend, gid, t.status))
                        })
                        .collect();
                    (st.config.clone(), list)
                };

                if targets.is_empty() {
                    miss_counts.clear();
                    last_ext_completed.clear();
                    continue;
                }

                let active_ids: std::collections::HashSet<TaskId> =
                    targets.iter().map(|(id, _, _, _)| id.clone()).collect();
                miss_counts.retain(|id, _| active_ids.contains(id));
                last_ext_completed.retain(|id, _| active_ids.contains(id));

                let mut updates = Vec::new();
                let mut errors: Vec<(TaskId, u32, String)> = Vec::new();
                for (task_id, backend, gid, cur_status) in targets {
                    let prog_res = match backend {
                        BackendKind::Aria2 => {
                            Aria2Adapter::aria2(cfg.aria2.clone()).tell_status(&gid).await
                        }
                        BackendKind::Motrix => {
                            Aria2Adapter::motrix(cfg.motrix.clone()).tell_status(&gid).await
                        }
                        BackendKind::Gopeed => {
                            GopeedAdapter::new(cfg.gopeed.clone()).get_task(&gid).await
                        }
                        _ => continue,
                    };
                    match prog_res {
                        Ok(prog) => {
                            miss_counts.remove(&task_id);
                            updates.push((task_id, prog));
                        }
                        Err(e) => {
                            if cur_status == TaskStatus::Paused {
                                miss_counts.remove(&task_id);
                                continue;
                            }
                            let count = miss_counts.entry(task_id.clone()).or_insert(0);
                            *count = count.saturating_add(1);
                            errors.push((task_id, *count, e.to_string()));
                        }
                    }
                }

                if updates.is_empty() && errors.is_empty() {
                    continue;
                }

                let mut persist_list = Vec::new();
                let mut changed = false;
                let mut wake_queue = false;
                {
                    let mut st = state.write();
                    let now = Utc::now();
                    let now_inst = std::time::Instant::now();
                    for (task_id, prog) in updates {
                        if let Some(&(expected, until)) = st.pending_status.get(&task_id) {
                            if now_inst < until {
                                if expected == TaskStatus::Paused
                                    && prog.status != TaskStatus::Paused
                                {
                                    continue;
                                }
                                if expected == TaskStatus::Downloading
                                    && prog.status == TaskStatus::Paused
                                {
                                    continue;
                                }
                            }
                            if prog.status == expected || now_inst >= until {
                                st.pending_status.remove(&task_id);
                            }
                        }
                        if let Some(t) = st.tasks.get_mut(&task_id) {
                            if t.status == TaskStatus::Paused {
                                continue;
                            }
                            let prev_status = t.status;
                            if let Some(bt_name) = prog.bittorrent_name.as_deref() {
                                let cur_lower = t.filename.to_ascii_lowercase();
                                let is_placeholder = cur_lower.starts_with("magnet")
                                    || cur_lower.starts_with("download_")
                                    || cur_lower.ends_with(".torrent");
                                if is_placeholder {
                                    let sanitized = core_model::sanitize_filename(bt_name);
                                    if !sanitized.is_empty() {
                                        t.filename = sanitized;
                                    }
                                }
                            }
                            if let Some(next_gid) = prog.followed_by {
                                t.external_gid = Some(next_gid);
                                t.status = TaskStatus::Downloading;
                                t.error = Some("已获取 BT 元数据，正在下载文件...".to_string());
                                t.updated_at = now;
                                last_ext_completed.remove(&task_id);
                                persist_list.push(t.clone());
                                changed = true;
                                continue;
                            }
                            t.status = prog.status;
                            if matches!(
                                t.status,
                                TaskStatus::Completed | TaskStatus::Failed | TaskStatus::Paused
                            ) && prev_status != t.status
                            {
                                wake_queue = true;
                            }
                            if prog.total_bytes.is_some() {
                                t.total_bytes = prog.total_bytes;
                            }
                            let disk_bps = if prog.status == TaskStatus::Downloading {
                                match last_ext_completed.insert(
                                    task_id.clone(),
                                    (prog.downloaded_bytes, now_inst),
                                ) {
                                    Some((prev_dl, prev_at)) => {
                                        let dt = now_inst
                                            .saturating_duration_since(prev_at)
                                            .as_secs_f64()
                                            .max(0.2);
                                        let delta = prog.downloaded_bytes.saturating_sub(prev_dl);
                                        (delta as f64 / dt) as u64
                                    }
                                    None => 0,
                                }
                            } else {
                                last_ext_completed.remove(&task_id);
                                0
                            };
                            t.downloaded_bytes = prog.downloaded_bytes;
                            t.speed_bps = prog.speed_bps;
                            t.disk_write_bps = disk_bps;
                            t.peak_speed_bps = t.peak_speed_bps.max(prog.speed_bps);
                            t.active_threads = prog.active_threads;
                            t.eta_secs = match (prog.speed_bps, t.total_bytes) {
                                (s, Some(total)) if s > 0 && total > t.downloaded_bytes => {
                                    Some((total - t.downloaded_bytes) / s)
                                }
                                _ if prog.status == TaskStatus::Completed => Some(0),
                                _ => None,
                            };
                            if prog.status == TaskStatus::Failed {
                                t.error = prog.error;
                                t.is_dead_magnet = false;
                                meta_started.remove(&task_id);
                            } else if prog.is_metadata {
                                let started_at = *meta_started.entry(task_id.clone()).or_insert(now_inst);
                                let stalled_60s = prog.active_threads == 0
                                    && prog.num_seeders == 0
                                    && started_at.elapsed().as_secs() >= 60;
                                t.is_dead_magnet = stalled_60s;
                                t.error = Some(if stalled_60s {
                                    "已探测超 60 秒仍 0 连接（疑似冷门/断种，建议切换有源链接或同步 100+ Tracker）".to_string()
                                } else if t.backend == BackendKind::Gopeed {
                                    "Gopeed 正在通过 DHT / Tracker 获取磁力元数据（若长期无响应，建议改用智能路由 / Aria2）...".to_string()
                                } else if prog.active_threads == 0 && prog.num_seeders == 0 {
                                    "正在通过 DHT / 公共 Tracker 寻找做种节点（当前 0 连接）...".to_string()
                                } else {
                                    format!(
                                        "正在连接 DHT / Tracker 获取磁力元数据（连接 {} / 做种 {}）...",
                                        prog.active_threads, prog.num_seeders
                                    )
                                });
                            } else {
                                t.is_dead_magnet = false;
                                meta_started.remove(&task_id);
                                if t.error.as_deref().is_some_and(|e| {
                                    e.starts_with("已推送到 ")
                                        || e.starts_with("已获取 BT 元数据")
                                        || e.starts_with("正在连接 DHT")
                                        || e.starts_with("正在通过 DHT")
                                        || e.starts_with("已探测超 60 秒")
                                        || e.starts_with("Gopeed 正在通过 DHT")
                                        || e.starts_with("正在重连外部引擎")
                                }) {
                                    t.error = None;
                                }
                            }
                            if t.status == TaskStatus::Completed && prev_status != TaskStatus::Completed {
                                ctrl_hooks.trigger_post_completion_hooks(t.clone());
                            }
                            t.updated_at = now;
                            persist_list.push(t.clone());
                            changed = true;
                        }
                    }
                    for (task_id, count, err_msg) in errors {
                        let pause_guarded = st
                            .pending_status
                            .get(&task_id)
                            .is_some_and(|&(exp, until)| {
                                exp == TaskStatus::Paused && until > now_inst
                            });
                        if pause_guarded {
                            continue;
                        }
                        if let Some(t) = st.tasks.get_mut(&task_id) {
                            if t.status == TaskStatus::Paused {
                                continue;
                            }
                            let lower = err_msg.to_ascii_lowercase();
                            let missing = lower.contains("not found")
                                || lower.contains("gid")
                                || lower.contains("404");
                            if missing || count >= 5 {
                                t.status = TaskStatus::Failed;
                                t.speed_bps = 0;
                                t.disk_write_bps = 0;
                                t.active_threads = 0;
                                t.error = Some(format!(
                                    "外部引擎中未找到该任务或引擎已重启（{err_msg}），请点击重试"
                                ));
                                t.updated_at = now;
                                miss_counts.remove(&task_id);
                                last_ext_completed.remove(&task_id);
                                persist_list.push(t.clone());
                                changed = true;
                                wake_queue = true;
                            } else if count >= 2 {
                                t.error = Some(format!("正在重连外部引擎状态 ({count}/5)..."));
                                t.updated_at = now;
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        st.version = st.version.wrapping_add(1);
                    }
                }
                for t in persist_list {
                    let _ = storage.upsert_task(&t);
                }
                if wake_queue {
                    queue_notify.notify_one();
                }
            }
        });
    }

    pub async fn check_updates_async(&self, silent: bool) {
        if !silent {
            let mut st = self.state.write();
            st.update_state = UpdateState::Checking;
            st.version = st.version.wrapping_add(1);
        }
        let cfg = self.config();
        let next_state = match updater::check_for_updates(&cfg).await {
            Ok(Some(info)) => UpdateState::Available(info),
            Ok(None) => {
                if silent {
                    UpdateState::Idle
                } else {
                    UpdateState::UpToDate {
                        current_version: core_model::APP_VERSION.to_string(),
                    }
                }
            }
            Err(e) => {
                if silent {
                    tracing::debug!("silent update check failed: {e}");
                    UpdateState::Idle
                } else {
                    UpdateState::Error(e.to_string())
                }
            }
        };
        let mut st = self.state.write();
        st.update_state = next_state;
        st.version = st.version.wrapping_add(1);
    }

    pub async fn download_and_apply_update_async(&self) -> AppResult<()> {
        let info = match self.state.read().update_state.clone() {
            UpdateState::Available(info) => info,
            _ => {
                return Err(core_model::SwiftPullError::InvalidInput(
                    "当前没有可应用的更新".to_string(),
                ));
            }
        };
        let cfg = self.config();
        let version = info.version.clone();
        {
            let mut st = self.state.write();
            st.update_state = UpdateState::Downloading {
                version: version.clone(),
                downloaded_bytes: 0,
                total_bytes: info.asset_size,
            };
            st.version = st.version.wrapping_add(1);
        }
        let state_cb = self.state.clone();
        let ver_cb = version.clone();
        let last_emit = std::sync::atomic::AtomicU64::new(0);
        let stage_res = updater::download_and_stage_update(&info, &cfg, move |dl, total| {
            let prev = last_emit.load(std::sync::atomic::Ordering::Relaxed);
            if dl.saturating_sub(prev) >= 256 * 1024 || total.is_some_and(|t| dl >= t) {
                last_emit.store(dl, std::sync::atomic::Ordering::Relaxed);
                let mut st = state_cb.write();
                st.update_state = UpdateState::Downloading {
                    version: ver_cb.clone(),
                    downloaded_bytes: dl,
                    total_bytes: total,
                };
                st.version = st.version.wrapping_add(1);
            }
        })
        .await;

        let staged_dir = match stage_res {
            Ok(p) => p,
            Err(e) => {
                let mut st = self.state.write();
                st.update_state = UpdateState::Error(e.to_string());
                st.version = st.version.wrapping_add(1);
                return Err(e);
            }
        };

        {
            let mut st = self.state.write();
            st.update_state = UpdateState::Applying {
                version: version.clone(),
            };
            st.version = st.version.wrapping_add(1);
        }
        if let Err(e) = updater::spawn_windows_self_updater(&staged_dir) {
            let mut st = self.state.write();
            st.update_state = UpdateState::Error(e.to_string());
            st.version = st.version.wrapping_add(1);
            return Err(e);
        }
        self.shutdown();
        std::process::exit(0);
    }

    pub fn shutdown(&self) {
        os_win::set_sleep_prevention(false);
        let _ = self.poll_stop_tx.send(true);
        for (_, tok) in self.media_cancels.lock().drain() {
            tok.cancel();
        }
        self.pause_all();
        self.sidecars.stop_all();
        if let Some(h) = self.rpc_handle.write().take() {
            h.stop();
        }
    }

    /// Replaces an expired direct download URL (and optional headers) while keeping local `.swp` & segments intact.
    pub fn replace_task_url(
        &self,
        id: &TaskId,
        new_url: String,
        new_headers: Option<HashMap<String, String>>,
    ) -> AppResult<()> {
        let trimmed = new_url.trim().to_string();
        if trimmed.is_empty() {
            return Err(core_model::SwiftPullError::InvalidInput("新链接不能为空".into()));
        }
        let updated = {
            let mut st = self.state.write();
            let Some(t) = st.tasks.get_mut(id) else {
                return Err(core_model::SwiftPullError::NotFound(id.clone()));
            };
            t.url = trimmed;
            if let Some(h) = new_headers {
                for (k, v) in h {
                    t.headers.insert(k, v);
                }
            }
            t.etag = None;
            t.last_modified = None;
            t.error = Some("已替换新直链，保留已有分片进度续传".to_string());
            t.status = TaskStatus::Paused;
            t.updated_at = Utc::now();
            let cloned = t.clone();
            st.pending_status.remove(id);
            st.version = st.version.wrapping_add(1);
            cloned
        };
        self.storage.upsert_task(&updated)?;
        self.resume_task(id)
    }

    pub fn change_task_save_dir(&self, id: &TaskId, new_dir: std::path::PathBuf) -> AppResult<()> {
        let updated = {
            let mut st = self.state.write();
            let Some(t) = st.tasks.get_mut(id) else {
                return Ok(());
            };
            t.save_dir = new_dir;
            t.updated_at = Utc::now();
            let cloned = t.clone();
            st.version = st.version.wrapping_add(1);
            cloned
        };
        self.storage.upsert_task(&updated)
    }

    pub fn set_task_queue(&self, id: &TaskId, queue_id: String) -> AppResult<()> {
        let updated = {
            let mut st = self.state.write();
            let Some(t) = st.tasks.get_mut(id) else {
                return Ok(());
            };
            t.queue_id = queue_id;
            t.updated_at = Utc::now();
            let cloned = t.clone();
            st.version = st.version.wrapping_add(1);
            cloned
        };
        self.storage.upsert_task(&updated)?;
        self.pump_queue();
        Ok(())
    }

    pub fn compute_task_sha256(&self, id: &TaskId) -> AppResult<String> {
        let task = self
            .state
            .read()
            .tasks
            .get(id)
            .cloned()
            .ok_or_else(|| core_model::SwiftPullError::NotFound(id.clone()))?;
        let path = if task.final_path().exists() {
            task.final_path()
        } else if task.part_path().exists() {
            task.part_path()
        } else {
            return Err(core_model::SwiftPullError::Io("本地文件尚未生成".into()));
        };
        engine_native::compute_local_file_sha256(&path)
    }

    pub fn set_speed_limit_quick(&self, kbps: u64, manual_game_mode: bool) -> AppResult<()> {
        let mut cfg = self.config();
        if manual_game_mode {
            let limit = if kbps > 0 { kbps } else { cfg.game_mode_limit_kbps };
            self.engine.set_speed_limit_kbps(limit);
            let mut st = self.state.write();
            st.manual_game_mode = true;
            st.game_mode_active = true;
            st.version = st.version.wrapping_add(1);
            return Ok(());
        }
        cfg.speed_limit_kbps = kbps;
        {
            let mut st = self.state.write();
            st.manual_game_mode = false;
            st.game_mode_active = false;
        }
        self.save_config(cfg)
    }

    pub async fn sync_trackers_async(&self) -> AppResult<usize> {
        let cfg = self.config();
        let proxy = cfg
            .proxy_url
            .clone()
            .or_else(engine_native::detect_configured_windows_proxy);
        let trackers = engine_adapters::media::fetch_live_trackers(proxy.as_deref()).await?;
        let count = trackers.len();
        let _ = Aria2Adapter::aria2(cfg.aria2.clone())
            .apply_global_trackers(&trackers)
            .await;
        let _ = Aria2Adapter::motrix(cfg.motrix.clone())
            .apply_global_trackers(&trackers)
            .await;
        let mut next_cfg = self.config();
        next_cfg.cached_trackers = trackers;
        let _ = self.save_config(next_cfg);
        Ok(count)
    }

    pub async fn get_bt_files_async(&self, id: &TaskId) -> AppResult<Vec<BtFileItem>> {
        let (cfg, backend, gid) = {
            let st = self.state.read();
            let t = st
                .tasks
                .get(id)
                .ok_or_else(|| core_model::SwiftPullError::NotFound(id.clone()))?;
            (
                st.config.clone(),
                t.backend,
                t.external_gid.clone().unwrap_or_default(),
            )
        };
        if gid.is_empty() {
            return Ok(Vec::new());
        }
        match backend {
            BackendKind::Aria2 => Aria2Adapter::aria2(cfg.aria2).get_files(&gid).await,
            BackendKind::Motrix => Aria2Adapter::motrix(cfg.motrix).get_files(&gid).await,
            _ => Ok(Vec::new()),
        }
    }

    pub async fn get_bt_peers_async(&self, id: &TaskId) -> AppResult<Vec<BtPeerInfo>> {
        let (cfg, backend, gid) = {
            let st = self.state.read();
            let t = st
                .tasks
                .get(id)
                .ok_or_else(|| core_model::SwiftPullError::NotFound(id.clone()))?;
            (
                st.config.clone(),
                t.backend,
                t.external_gid.clone().unwrap_or_default(),
            )
        };
        if gid.is_empty() {
            return Ok(Vec::new());
        }
        match backend {
            BackendKind::Aria2 => Aria2Adapter::aria2(cfg.aria2).get_peers(&gid).await,
            BackendKind::Motrix => Aria2Adapter::motrix(cfg.motrix).get_peers(&gid).await,
            _ => Ok(Vec::new()),
        }
    }

    pub async fn update_bt_options_async(
        &self,
        id: &TaskId,
        selected_files: Option<String>,
        sequential: bool,
    ) -> AppResult<()> {
        let (cfg, backend, gid) = {
            let mut st = self.state.write();
            let (backend, gid) = {
                let t = st
                    .tasks
                    .get_mut(id)
                    .ok_or_else(|| core_model::SwiftPullError::NotFound(id.clone()))?;
                t.bt_selected_files = selected_files.clone();
                t.bt_sequential = sequential;
                t.updated_at = Utc::now();
                let _ = self.storage.upsert_task(t);
                (t.backend, t.external_gid.clone().unwrap_or_default())
            };
            st.version = st.version.wrapping_add(1);
            (st.config.clone(), backend, gid)
        };
        if gid.is_empty() {
            return Ok(());
        }
        let mut opts = serde_json::Map::new();
        if let Some(sel) = selected_files.filter(|s| !s.trim().is_empty()) {
            opts.insert("select-file".into(), serde_json::Value::String(sel));
        }
        if sequential {
            opts.insert(
                "bt-prioritize-piece".into(),
                serde_json::Value::String("head,tail".into()),
            );
        }
        if opts.is_empty() {
            return Ok(());
        }
        match backend {
            BackendKind::Aria2 => Aria2Adapter::aria2(cfg.aria2).change_option(&gid, opts).await,
            BackendKind::Motrix => Aria2Adapter::motrix(cfg.motrix).change_option(&gid, opts).await,
            _ => Ok(()),
        }
    }

    pub async fn probe_media_async(&self, url: String) -> AppResult<MediaProbeResult> {
        let clean_url = core_model::extract_first_http_url(&url).unwrap_or_else(|| url.trim().to_string());
        if core_model::is_douyin_url(&clean_url) {
            return engine_adapters::media::probe_douyin_no_watermark(&clean_url).await;
        }
        let cfg = self.config();
        let ytdlp = self.sidecars.ensure_ytdlp_exe(&cfg).await?;
        let proxy = cfg.proxy_url.clone().or_else(|| {
            if engine_native::is_domestic_direct_host(&clean_url) {
                None
            } else {
                engine_native::detect_configured_windows_proxy()
            }
        });
        engine_adapters::media::probe_media_with_ytdlp(&ytdlp, &clean_url, proxy.as_deref()).await
    }

    pub async fn fetch_media_thumbnail_async(
        &self,
        thumb_url: String,
        page_url: String,
    ) -> AppResult<Vec<u8>> {
        let cfg = self.config();
        let proxy = cfg
            .proxy_url
            .clone()
            .or_else(|| {
                if engine_native::is_domestic_direct_host(&thumb_url) {
                    None
                } else {
                    engine_native::detect_configured_windows_proxy()
                }
            });
        engine_adapters::media::fetch_thumbnail_bytes(&thumb_url, Some(&page_url), proxy.as_deref())
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub fn submit_media_download_task(
        &self,
        url: String,
        title: String,
        format_id: String,
        format_label: String,
        ext: String,
        embed_subs: bool,
        save_dir: std::path::PathBuf,
        direct_url: Option<String>,
    ) -> AppResult<TaskId> {
        let trimmed_url = direct_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                core_model::extract_first_http_url(&url).unwrap_or_else(|| url.trim().to_string())
            });
        let is_direct = direct_url.as_deref().is_some_and(|s| !s.trim().is_empty());
        if trimmed_url.is_empty() {
            return Err(core_model::SwiftPullError::InvalidInput(
                "媒体链接不能为空".into(),
            ));
        }
        let clean_ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        let final_ext = if clean_ext.is_empty() {
            "mp4".to_string()
        } else {
            clean_ext
        };
        let base_name = core_model::sanitize_filename(title.trim());
        let base_name = if base_name.is_empty() {
            "media_video".to_string()
        } else {
            base_name
        };
        let full_filename = if base_name
            .to_ascii_lowercase()
            .ends_with(&format!(".{final_ext}"))
        {
            base_name
        } else {
            format!("{base_name}.{final_ext}")
        };

        let cfg = self.config();
        let mut req = DownloadRequest::new(trimmed_url.clone(), save_dir);
        req.filename = Some(full_filename);
        req.backend = BackendKind::Native;
        req.manual_backend = true;
        req.origin = core_model::SourceOrigin::MediaYtDlp;

        if is_direct {
            req.threads = cfg.default_threads.clamp(16, 64);
            req.headers.insert(
                "User-Agent".into(),
                engine_adapters::media::DOUYIN_MOBILE_UA.to_string(),
            );
            req.proxy = if engine_native::is_domestic_direct_host(&trimmed_url) {
                None
            } else {
                cfg.proxy_url.clone()
            };
        } else {
            req.threads = 1;
            req.headers
                .insert("x-swiftpull-ytdlp-format".into(), format_id);
            req.headers.insert(
                "x-swiftpull-ytdlp-subs".into(),
                if embed_subs { "1" } else { "0" }.into(),
            );
        }

        let task_id = new_task_id();
        let mut task = DownloadTask::from_request(task_id.clone(), req);
        task.category = if matches!(final_ext.as_str(), "mp3" | "m4a" | "flac" | "wav" | "opus") {
            TaskCategory::Audio
        } else {
            TaskCategory::Video
        };
        task.filename = core_model::unique_filename_in_dir(&task.save_dir, &task.filename);
        task.route_reason = Some(if is_direct {
            format!("抖音无水印直链 · {format_label}")
        } else {
            format!("yt-dlp · {format_label}")
        });
        task.status = TaskStatus::Queued;
        task.error = if is_direct {
            None
        } else {
            Some("已加入下载队列，等待内置 yt-dlp 拉取...".to_string())
        };
        self.storage.upsert_task(&task)?;
        {
            let mut st = self.state.write();
            st.tasks.insert(task.id.clone(), task);
            st.version = st.version.wrapping_add(1);
        }
        self.pump_queue();
        Ok(task_id)
    }

    fn spawn_media_ytdlp_worker(&self, mut task: DownloadTask, cfg: AppConfig) {
        let task_id = task.id.clone();
        let format_id = task
            .headers
            .get("x-swiftpull-ytdlp-format")
            .cloned()
            .unwrap_or_else(|| "bestvideo+bestaudio/best".to_string());
        let embed_subs = task
            .headers
            .get("x-swiftpull-ytdlp-subs")
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let cancel = tokio_util::sync::CancellationToken::new();
        if let Some(prev) = self.media_cancels.lock().insert(task_id.clone(), cancel.clone()) {
            prev.cancel();
        }

        let state = self.state.clone();
        let storage = self.storage.clone();
        let sidecars = self.sidecars.clone();
        let media_cancels = self.media_cancels.clone();
        let queue_notify = self.queue_notify.clone();
        let ctrl = self.clone();

        self.rt.spawn(async move {
            let set_stage = |msg: &str, status: TaskStatus| {
                let mut st = state.write();
                if let Some(t) = st.tasks.get_mut(&task_id) {
                    if t.status == TaskStatus::Paused {
                        return;
                    }
                    t.status = status;
                    t.error = Some(msg.to_string());
                    t.updated_at = Utc::now();
                    st.version = st.version.wrapping_add(1);
                }
            };

            set_stage("正在准备内置 yt-dlp 组件...", TaskStatus::Probing);
            let ytdlp = match sidecars.ensure_ytdlp_exe(&cfg).await {
                Ok(p) => p,
                Err(e) => {
                    media_cancels.lock().remove(&task_id);
                    task.status = TaskStatus::Failed;
                    task.speed_bps = 0;
                    task.disk_write_bps = 0;
                    task.error = Some(format!("内置 yt-dlp 准备失败: {e}"));
                    task.updated_at = Utc::now();
                    let _ = storage.upsert_task(&task);
                    let mut st = state.write();
                    st.tasks.insert(task_id.clone(), task);
                    st.version = st.version.wrapping_add(1);
                    drop(st);
                    queue_notify.notify_one();
                    return;
                }
            };

            let needs_ffmpeg =
                format_id.contains('+') || format_id == "bestaudio/best" || embed_subs;
            let ffmpeg_dir = if let Some(dir) = sidecars.locate_ffmpeg_dir() {
                Some(dir)
            } else if needs_ffmpeg {
                set_stage(
                    "首次合并音视频/转码，正在静默拉取内置 FFmpeg（仅首次）...",
                    TaskStatus::Probing,
                );
                match sidecars.ensure_ffmpeg_dir(&cfg).await {
                    Ok(dir) => Some(dir),
                    Err(e) => {
                        media_cancels.lock().remove(&task_id);
                        task.status = TaskStatus::Failed;
                        task.speed_bps = 0;
                        task.disk_write_bps = 0;
                        task.error = Some(format!(
                            "合并音视频需要 FFmpeg，但自动拉取失败（请检查网络或代理后重试）: {e}"
                        ));
                        task.updated_at = Utc::now();
                        let _ = storage.upsert_task(&task);
                        let mut st = state.write();
                        st.tasks.insert(task_id.clone(), task);
                        st.version = st.version.wrapping_add(1);
                        drop(st);
                        queue_notify.notify_one();
                        return;
                    }
                }
            } else {
                None
            };

            let proxy = cfg.proxy_url.clone().or_else(|| {
                if engine_native::is_domestic_direct_host(&task.url) {
                    None
                } else {
                    engine_native::detect_configured_windows_proxy()
                }
            });

            if cancel.is_cancelled() {
                media_cancels.lock().remove(&task_id);
                queue_notify.notify_one();
                return;
            }

            set_stage("正在连接媒体源拉取音视频流...", TaskStatus::Downloading);
            let state_cb = state.clone();
            let tid_cb = task_id.clone();
            let mut last_bytes: u64 = 0;
            let mut last_tick = std::time::Instant::now();

            let res = engine_adapters::media::download_media_with_ytdlp_streaming(
                &ytdlp,
                ffmpeg_dir.as_deref(),
                &task.url,
                &format_id,
                embed_subs,
                &task.save_dir,
                proxy.as_deref(),
                cancel.clone(),
                move |prog| {
                    let now_inst = std::time::Instant::now();
                    let mut st = state_cb.write();
                    let Some(t) = st.tasks.get_mut(&tid_cb) else {
                        return;
                    };
                    if t.status == TaskStatus::Paused {
                        return;
                    }
                    t.status = TaskStatus::Downloading;
                    t.active_threads = 1;
                    if let Some(fp) = prog.final_path {
                        if let Some(fname) = fp.file_name().and_then(|n| n.to_str()) {
                            if !fname.trim().is_empty() {
                                t.filename = fname.to_string();
                            }
                        }
                    }
                    if prog.downloaded_bytes > 0 || prog.total_bytes.is_some() {
                        let dt = now_inst
                            .saturating_duration_since(last_tick)
                            .as_secs_f64()
                            .max(0.2);
                        let delta = prog.downloaded_bytes.saturating_sub(last_bytes);
                        if delta > 0 {
                            t.disk_write_bps = (delta as f64 / dt) as u64;
                            last_bytes = prog.downloaded_bytes;
                            last_tick = now_inst;
                        } else if prog.speed_bps > 0 {
                            t.disk_write_bps = prog.speed_bps;
                        }
                        t.downloaded_bytes = prog.downloaded_bytes;
                        if prog.total_bytes.is_some() {
                            t.total_bytes = prog.total_bytes;
                        }
                        t.speed_bps = prog.speed_bps;
                        t.peak_speed_bps = t.peak_speed_bps.max(prog.speed_bps);
                        t.eta_secs = prog.eta_secs;
                    }
                    if let Some(msg) = prog.stage_msg {
                        t.error = Some(msg);
                    } else if prog.downloaded_bytes > 0 {
                        t.error = None;
                    }
                    t.updated_at = Utc::now();
                    st.version = st.version.wrapping_add(1);
                },
            )
            .await;

            media_cancels.lock().remove(&task_id);
            let completed_task = {
                let mut st = state.write();
                let Some(t) = st.tasks.get_mut(&task_id) else {
                    return;
                };
                match res {
                    Ok(final_path) => {
                        if let Some(fp) = final_path {
                            if let Some(fname) = fp.file_name().and_then(|n| n.to_str()) {
                                if !fname.trim().is_empty() {
                                    t.filename = fname.to_string();
                                }
                            }
                            if let Ok(meta) = fs::metadata(&fp) {
                                let len = meta.len();
                                if len > 0 {
                                    t.total_bytes = Some(len);
                                    t.downloaded_bytes = len;
                                }
                            }
                        } else if let Some(tot) = t.total_bytes {
                            t.downloaded_bytes = tot;
                        }
                        t.status = TaskStatus::Completed;
                        t.speed_bps = 0;
                        t.disk_write_bps = 0;
                        t.active_threads = 0;
                        t.eta_secs = Some(0);
                        t.error = None;
                        t.updated_at = Utc::now();
                        let cloned = t.clone();
                        let _ = storage.upsert_task(&cloned);
                        st.version = st.version.wrapping_add(1);
                        Some(cloned)
                    }
                    Err(core_model::SwiftPullError::Cancelled) => {
                        t.status = TaskStatus::Paused;
                        t.speed_bps = 0;
                        t.disk_write_bps = 0;
                        t.active_threads = 0;
                        t.eta_secs = None;
                        t.updated_at = Utc::now();
                        let _ = storage.upsert_task(t);
                        st.version = st.version.wrapping_add(1);
                        None
                    }
                    Err(e) => {
                        t.status = TaskStatus::Failed;
                        t.speed_bps = 0;
                        t.disk_write_bps = 0;
                        t.active_threads = 0;
                        t.eta_secs = None;
                        t.error = Some(e.to_string());
                        t.updated_at = Utc::now();
                        let _ = storage.upsert_task(t);
                        st.version = st.version.wrapping_add(1);
                        None
                    }
                }
            };
            if let Some(done_task) = completed_task {
                ctrl.trigger_post_completion_hooks(done_task);
            }
            queue_notify.notify_one();
        });
    }

    pub async fn download_media_async(
        &self,
        url: String,
        format_id: String,
        embed_subs: bool,
        save_dir: std::path::PathBuf,
    ) -> AppResult<String> {
        let cfg = self.config();
        let ytdlp = self.sidecars.ensure_ytdlp_exe(&cfg).await?;
        let ffmpeg = self.sidecars.locate_ffmpeg_dir();
        let proxy = cfg
            .proxy_url
            .clone()
            .or_else(engine_native::detect_configured_windows_proxy);
        engine_adapters::media::download_media_with_ytdlp(
            &ytdlp,
            ffmpeg.as_deref(),
            &url,
            &format_id,
            embed_subs,
            &save_dir,
            proxy.as_deref(),
        )
        .await
    }

    pub async fn sniff_page_async(&self, url: String) -> AppResult<Vec<SniffedResource>> {
        let cfg = self.config();
        let proxy = cfg
            .proxy_url
            .clone()
            .or_else(engine_native::detect_configured_windows_proxy);
        parser::extras::sniff_page_links(&url, proxy.as_deref()).await
    }

    pub async fn search_torrents_async(&self, query: String) -> AppResult<Vec<TorrentSearchResult>> {
        let cfg = self.config();
        let proxy = cfg
            .proxy_url
            .clone()
            .or_else(engine_native::detect_configured_windows_proxy);
        parser::extras::search_public_torrents(&query, proxy.as_deref()).await
    }

    pub async fn check_rss_feeds_async(&self) -> AppResult<usize> {
        let cfg = self.config();
        let proxy = cfg
            .proxy_url
            .clone()
            .or_else(engine_native::detect_configured_windows_proxy);
        let existing_urls: std::collections::HashSet<String> = self
            .state
            .read()
            .tasks
            .values()
            .map(|t| t.url.clone())
            .collect();
        let mut added = 0usize;
        for feed in cfg.rss_feeds.iter().filter(|f| f.enabled) {
            if let Ok(entries) = parser::extras::fetch_and_match_rss(feed, proxy.as_deref()).await {
                for entry in entries.into_iter().take(10) {
                    if existing_urls.contains(&entry.url) {
                        continue;
                    }
                    let dir = feed
                        .save_dir
                        .clone()
                        .unwrap_or_else(|| cfg.default_save_dir.clone());
                    let mut req = DownloadRequest::new(entry.url, dir);
                    if !entry.title.trim().is_empty() {
                        req.filename = Some(core_model::sanitize_filename(&entry.title));
                    }
                    req.threads = cfg.default_threads;
                    req.backend = cfg.default_backend;
                    if self.submit_task(req).is_ok() {
                        added += 1;
                    }
                }
            }
        }
        Ok(added)
    }

    pub fn trigger_post_completion_hooks(&self, task: DownloadTask) {
        let cfg = self.config();
        let all_idle = {
            let st = self.state.read();
            st.tasks.values().all(|t| {
                !matches!(
                    t.status,
                    TaskStatus::Queued | TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::Verifying
                )
            })
        };
        let rt = self.rt.clone();
        rt.spawn(async move {
            let final_path = task.final_path();
            if cfg.post_queue_action != core_model::PostQueueAction::None {
                os_win::show_windows_toast(
                    "SwiftPull 下载完成",
                    &format!("{} 已下载完成", task.filename),
                );
            }
            if cfg.auto_extract_archives
                && final_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
                && final_path.exists()
            {
                let del = cfg.delete_archive_after_extract;
                let fp = final_path.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = engine_adapters::media::extract_zip_archive(&fp, del);
                })
                .await;
            }
            if cfg.webdav.enabled && final_path.exists() {
                let _ = engine_adapters::media::upload_to_webdav(&cfg.webdav, &final_path).await;
            }
            if let Some(cmd) = cfg.post_download_cmd.as_deref() {
                os_win::run_post_download_cmd(cmd, &final_path);
            }
            if let Some(wh) = cfg.webhook_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if let Ok(client) = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(8))
                    .build()
                {
                    let _ = client
                        .post(wh)
                        .json(&serde_json::json!({
                            "event": "download_completed",
                            "task_id": task.id,
                            "filename": task.filename,
                            "bytes": task.downloaded_bytes,
                            "path": final_path.to_string_lossy(),
                        }))
                        .send()
                        .await;
                }
            }
            if all_idle {
                os_win::execute_post_queue_action(cfg.post_queue_action, &task.save_dir);
            }
        });
    }
}

fn compute_stats(tasks: &[DownloadTask]) -> DownloadStats {
    let mut stats = DownloadStats::default();
    let mut backend_map: HashMap<BackendKind, (usize, u64)> = HashMap::new();
    let mut cat_map: HashMap<TaskCategory, (usize, u64)> = HashMap::new();
    for t in tasks {
        stats.total_downloaded_bytes = stats
            .total_downloaded_bytes
            .saturating_add(t.downloaded_bytes);
        stats.peak_speed_bps = stats.peak_speed_bps.max(t.peak_speed_bps).max(t.speed_bps);
        match t.status {
            TaskStatus::Completed | TaskStatus::DispatchedExternal => stats.completed_count += 1,
            TaskStatus::Failed => stats.failed_count += 1,
            TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::Verifying => {
                stats.active_count += 1;
            }
            _ => {}
        }
        let b = backend_map.entry(t.backend).or_insert((0, 0));
        b.0 += 1;
        b.1 = b.1.saturating_add(t.downloaded_bytes);
        let c = cat_map.entry(t.category).or_insert((0, 0));
        c.0 += 1;
        c.1 = c.1.saturating_add(t.downloaded_bytes);
    }
    let mut by_backend: Vec<_> = backend_map
        .into_iter()
        .map(|(k, (cnt, bytes))| (k, cnt, bytes))
        .collect();
    by_backend.sort_by(|a, b| b.2.cmp(&a.2));
    let mut by_category: Vec<_> = cat_map
        .into_iter()
        .map(|(k, (cnt, bytes))| (k, cnt, bytes))
        .collect();
    by_category.sort_by(|a, b| b.2.cmp(&a.2));
    stats.by_backend = by_backend;
    stats.by_category = by_category;
    stats
}

impl RpcHost for AppController {
    fn submit_request(&self, req: DownloadRequest) -> Result<TaskId, String> {
        self.submit_task(req).map_err(|e| e.to_string())
    }

    fn list_tasks(&self) -> Vec<DownloadTask> {
        self.snapshot().tasks
    }

    fn pause_task(&self, id: &TaskId) -> Result<(), String> {
        self.pause_task(id).map_err(|e| e.to_string())
    }

    fn resume_task(&self, id: &TaskId) -> Result<(), String> {
        self.resume_task(id).map_err(|e| e.to_string())
    }

    fn remove_task(&self, id: &TaskId) -> Result<(), String> {
        let del_files = self.config().delete_files_on_remove;
        self.remove_task(id, del_files).map_err(|e| e.to_string())
    }

    fn remove_task_with_files(&self, id: &TaskId, delete_files: Option<bool>) -> Result<(), String> {
        let del_files = delete_files.unwrap_or_else(|| self.config().delete_files_on_remove);
        self.remove_task(id, del_files).map_err(|e| e.to_string())
    }

    fn record_push_log(&self, entry: IncomingPushLog) {
        let _ = self.storage.append_push_log(&entry);
        let mut st = self.state.write();
        st.last_incoming_filename = Some(entry.filename.clone());
        st.incoming_wake_seq = st.incoming_wake_seq.wrapping_add(1);
        st.push_logs.insert(0, entry);
        if st.push_logs.len() > 100 {
            st.push_logs.truncate(100);
        }
        st.version = st.version.wrapping_add(1);
    }

    fn default_save_dir(&self) -> std::path::PathBuf {
        self.config().default_save_dir
    }

    fn default_threads(&self) -> u8 {
        self.config().default_threads
    }

    fn default_backend(&self) -> BackendKind {
        self.config().default_backend
    }

    fn remote_drop_pin(&self) -> String {
        self.config().remote_drop_pin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_config_adapts_existing_paused_tasks() {
        let dir = std::env::temp_dir().join(format!("swp_app_cfg_{}", new_task_id()));
        let cfg_store = ConfigStore::new(dir.join("config.toml"));
        let secrets = SecretStore::new(
            format!("SwiftPullTestApp-{}", new_task_id()),
            dir.join("secrets.bin"),
        );
        let storage = Storage::open_in_memory().unwrap();

        let mut cfg = AppConfig::default();
        cfg.rpc_enabled = false;
        cfg.default_threads = 16;
        cfg.proxy_url = Some("http://127.0.0.1:1".to_string());

        let gh_url = "https://github.com/stablyai/orca/releases/download/v1.0.0/orca.exe";
        let mut req = DownloadRequest::new(gh_url, dir.clone());
        req.threads = 16;
        req.proxy = Some("http://127.0.0.1:1".to_string());
        let mut old_task = DownloadTask::from_request("old-gh-1".into(), req);
        old_task.status = TaskStatus::Paused;
        storage.upsert_task(&old_task).unwrap();

        let ctrl = AppController::new_with_deps(storage.clone(), cfg_store, secrets, cfg.clone())
            .unwrap();

        cfg.default_threads = 128;
        cfg.proxy_url = None;
        cfg.github_mirrors = vec!["https://mirror.example/".to_string()];
        ctrl.save_config(cfg).unwrap();

        let snap_task = ctrl
            .snapshot()
            .tasks
            .into_iter()
            .find(|t| t.id == "old-gh-1")
            .unwrap();
        assert_eq!(snap_task.threads, 128);
        assert_eq!(snap_task.proxy, None);
        assert_eq!(
            snap_task.mirror_urls,
            vec![format!("https://mirror.example/{gh_url}")]
        );

        let db_task = storage.get_task(&"old-gh-1".to_string()).unwrap().unwrap();
        assert_eq!(db_task.threads, 128);
        assert_eq!(db_task.proxy, None);
        assert_eq!(
            db_task.mirror_urls,
            vec![format!("https://mirror.example/{gh_url}")]
        );

        ctrl.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn queue_enforces_max_concurrent_and_respects_priority() {
        let dir = std::env::temp_dir().join(format!("swp_queue_{}", new_task_id()));
        let cfg_store = ConfigStore::new(dir.join("config.toml"));
        let secrets = SecretStore::new(
            format!("SwiftPullTestQ-{}", new_task_id()),
            dir.join("secrets.bin"),
        );
        let storage = Storage::open_in_memory().unwrap();
        let mut cfg = AppConfig::default();
        cfg.rpc_enabled = false;
        cfg.auto_check_updates = false;
        cfg.max_concurrent_tasks = 1;
        cfg.default_save_dir = dir.clone();

        let ctrl = AppController::new_with_deps(storage, cfg_store, secrets, cfg).unwrap();

        let t1 = DownloadTask::from_request(
            "q-active".into(),
            DownloadRequest::new("https://example.com/1.bin", dir.clone()),
        );
        let mut t1_run = t1;
        t1_run.status = TaskStatus::Downloading;

        let mut t2 = DownloadTask::from_request(
            "q-low".into(),
            DownloadRequest::new("https://example.com/2.bin", dir.clone()),
        );
        t2.status = TaskStatus::Queued;
        t2.priority = 0;

        let mut t3 = DownloadTask::from_request(
            "q-high".into(),
            DownloadRequest::new("https://example.com/3.bin", dir.clone()),
        );
        t3.status = TaskStatus::Queued;
        t3.priority = 5;

        {
            let mut st = ctrl.state.write();
            st.tasks.insert(t1_run.id.clone(), t1_run);
            st.tasks.insert(t2.id.clone(), t2);
            st.tasks.insert(t3.id.clone(), t3);
        }

        // At max_concurrent=1 with t1 Downloading, neither queued task launches
        ctrl.pump_queue();
        let snap = ctrl.snapshot();
        assert_eq!(snap.running_count(), 1);
        assert_eq!(snap.queued_count(), 2);

        // Increase concurrency to 2 -> highest priority (q-high) is promoted to Probing first
        ctrl.set_max_concurrent(2).unwrap();
        let snap2 = ctrl.snapshot();
        let high = snap2.tasks.iter().find(|t| t.id == "q-high").unwrap();
        let low = snap2.tasks.iter().find(|t| t.id == "q-low").unwrap();
        assert_eq!(high.status, TaskStatus::Probing);
        assert_eq!(low.status, TaskStatus::Queued);

        ctrl.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn auto_failover_switches_engine_on_failure() {
        let dir = std::env::temp_dir().join(format!("swp_fo_{}", new_task_id()));
        let cfg_store = ConfigStore::new(dir.join("config.toml"));
        let secrets = SecretStore::new(
            format!("SwiftPullTestFO-{}", new_task_id()),
            dir.join("secrets.bin"),
        );
        let storage = Storage::open_in_memory().unwrap();
        let mut cfg = AppConfig::default();
        cfg.rpc_enabled = false;
        cfg.auto_check_updates = false;
        cfg.auto_failover = true;

        let ctrl = AppController::new_with_deps(storage, cfg_store, secrets, cfg).unwrap();

        let mut task = DownloadTask::from_request(
            "fo-1".into(),
            DownloadRequest::new("https://example.com/file.zip", dir.clone()),
        );
        task.backend = BackendKind::Native;
        task.status = TaskStatus::Failed;
        task.error = Some("HTTP 403".into());
        {
            let mut st = ctrl.state.write();
            st.tasks.insert(task.id.clone(), task);
        }

        let switched = ctrl.try_auto_failover(&"fo-1".to_string(), "HTTP 403");
        assert!(switched);
        let after = ctrl
            .snapshot()
            .tasks
            .into_iter()
            .find(|t| t.id == "fo-1")
            .unwrap();
        assert_eq!(after.backend, BackendKind::Aria2);
        assert_eq!(after.status, TaskStatus::Queued);
        assert_eq!(after.auto_failover_count, 1);
        assert!(after.route_reason.unwrap_or_default().contains("故障自愈"));

        // Second failover is blocked (prevents infinite loops)
        assert!(!ctrl.try_auto_failover(&"fo-1".to_string(), "failed again"));

        ctrl.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn pause_guard_blocks_stale_downloading_update() {
        let dir = std::env::temp_dir().join(format!("swp_pg_{}", new_task_id()));
        let cfg_store = ConfigStore::new(dir.join("config.toml"));
        let secrets = SecretStore::new(
            format!("SwiftPullTestPG-{}", new_task_id()),
            dir.join("secrets.bin"),
        );
        let storage = Storage::open_in_memory().unwrap();
        let mut cfg = AppConfig::default();
        cfg.rpc_enabled = false;
        cfg.auto_check_updates = false;

        let ctrl = AppController::new_with_deps(storage, cfg_store, secrets, cfg).unwrap();

        let mut task = DownloadTask::from_request(
            "pg-1".into(),
            DownloadRequest::new("https://example.com/big.iso", dir.clone()),
        );
        task.backend = BackendKind::Aria2;
        task.status = TaskStatus::Downloading;
        task.speed_bps = 10_000_000;
        task.disk_write_bps = 9_500_000;
        task.external_gid = Some("fake-gid".into());
        {
            let mut st = ctrl.state.write();
            st.tasks.insert(task.id.clone(), task);
        }

        ctrl.pause_task(&"pg-1".to_string()).unwrap();

        {
            let st = ctrl.state.read();
            let t = st.tasks.get("pg-1").unwrap();
            assert_eq!(t.status, TaskStatus::Paused);
            assert_eq!(t.speed_bps, 0);
            assert_eq!(t.disk_write_bps, 0);
            assert!(st
                .pending_status
                .get("pg-1")
                .is_some_and(|(s, _)| *s == TaskStatus::Paused));
        }

        ctrl.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn replace_task_url_preserves_segments_and_computes_stats() {
        let dir = std::env::temp_dir().join(format!("swp_rep_{}", new_task_id()));
        let cfg_store = ConfigStore::new(dir.join("config.toml"));
        let secrets = SecretStore::new(
            format!("SwiftPullTestRep-{}", new_task_id()),
            dir.join("secrets.bin"),
        );
        let storage = Storage::open_in_memory().unwrap();
        let mut cfg = AppConfig::default();
        cfg.rpc_enabled = false;
        cfg.auto_check_updates = false;

        let ctrl = AppController::new_with_deps(storage, cfg_store, secrets, cfg).unwrap();

        let mut task = DownloadTask::from_request(
            "rep-1".into(),
            DownloadRequest::new("https://expired.example.com/old.bin", dir.clone()),
        );
        task.status = TaskStatus::Failed;
        task.downloaded_bytes = 512_000;
        task.total_bytes = Some(1_024_000);
        task.peak_speed_bps = 8_000_000;
        task.segments = vec![core_model::SegmentState {
            index: 0,
            start: 0,
            end: 511_999,
            downloaded: 512_000,
            status: core_model::SegmentStatus::Done,
        }];
        {
            let mut st = ctrl.state.write();
            st.tasks.insert(task.id.clone(), task);
        }

        let snap = ctrl.snapshot();
        assert_eq!(snap.stats.total_downloaded_bytes, 512_000);
        assert_eq!(snap.stats.peak_speed_bps, 8_000_000);

        ctrl.replace_task_url(
            &"rep-1".to_string(),
            "https://fresh.example.com/new.bin".into(),
            None,
        )
        .unwrap();
        let after = ctrl.snapshot().tasks.into_iter().find(|t| t.id == "rep-1").unwrap();
        assert_eq!(after.url, "https://fresh.example.com/new.bin");
        assert_eq!(after.segments.len(), 1);
        assert_eq!(after.downloaded_bytes, 512_000);

        ctrl.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn submit_media_download_task_creates_visible_task_in_snapshot() {
        let dir = std::env::temp_dir().join(format!("swp_med_{}", new_task_id()));
        let cfg_store = ConfigStore::new(dir.join("config.toml"));
        let secrets = SecretStore::new(
            format!("SwiftPullTestMed-{}", new_task_id()),
            dir.join("secrets.bin"),
        );
        let storage = Storage::open_in_memory().unwrap();
        let mut cfg = AppConfig::default();
        cfg.rpc_enabled = false;
        cfg.auto_check_updates = false;
        cfg.max_concurrent_tasks = 1;

        let ctrl = AppController::new_with_deps(storage, cfg_store, secrets, cfg).unwrap();
        let tid = ctrl
            .submit_media_download_task(
                "https://www.bilibili.com/video/BV1test".into(),
                "测试视频: 画质飞跃".into(),
                "bestvideo+bestaudio/best".into(),
                "最高画质 (自动合并)".into(),
                "mp4".into(),
                true,
                dir.clone(),
                None,
            )
            .unwrap();
        let snap = ctrl.snapshot();
        let t = snap.tasks.iter().find(|x| x.id == tid).expect("media task must be visible in snapshot");
        assert_eq!(t.origin, core_model::SourceOrigin::MediaYtDlp);
        assert_eq!(t.category, TaskCategory::Video);
        assert!(t.filename.ends_with(".mp4"));
        assert_eq!(
            t.headers.get("x-swiftpull-ytdlp-format").map(String::as_str),
            Some("bestvideo+bestaudio/best")
        );
        ctrl.pause_task(&tid).unwrap();
        assert_eq!(
            ctrl.snapshot().tasks.iter().find(|x| x.id == tid).unwrap().status,
            TaskStatus::Paused
        );

        ctrl.shutdown();
        let _ = fs::remove_dir_all(dir);
    }
}
