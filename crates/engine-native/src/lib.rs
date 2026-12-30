pub mod hls;

use base64::Engine as _;
use chrono::Utc;
use core_model::{
    AppResult, DownloadTask, HashSpec, SegmentState, SegmentStatus, SwiftPullError, TaskId,
    TaskStatus, sanitize_filename,
};
use futures_util::StreamExt;
use parking_lot::Mutex;
use reqwest::header::{
    ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, ETAG, HeaderMap,
    HeaderName, HeaderValue, LAST_MODIFIED, RANGE,
};
use reqwest::{Client, Proxy, StatusCode};
use sha2::{Digest, Sha256, Sha512};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::FileExt;
#[cfg(windows)]
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use storage::Storage;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

pub type TaskUpdateCallback = Arc<dyn Fn(&DownloadTask) + Send + Sync>;

struct ActiveTaskHandle {
    cancel: CancellationToken,
    paused_flag: Arc<AtomicBool>,
    done_rx: tokio::sync::watch::Receiver<bool>,
}

struct RateLimiter {
    limit_bps: Arc<AtomicU64>,
    state: tokio::sync::Mutex<(f64, Instant)>,
}

impl RateLimiter {
    fn new(limit_bps: Arc<AtomicU64>) -> Self {
        Self {
            limit_bps,
            state: tokio::sync::Mutex::new((0.0, Instant::now())),
        }
    }

    async fn acquire(&self, bytes: usize) {
        loop {
            let limit = self.limit_bps.load(Ordering::Relaxed);
            if limit == 0 {
                return;
            }
            let wait_dur = {
                let mut guard = self.state.lock().await;
                let now = Instant::now();
                let elapsed = now.duration_since(guard.1).as_secs_f64();
                guard.1 = now;
                let cap = (limit as f64).max(65536.0);
                guard.0 = (guard.0 + elapsed * limit as f64).min(cap);
                if guard.0 >= bytes as f64 {
                    guard.0 -= bytes as f64;
                    None
                } else {
                    let deficit = bytes as f64 - guard.0;
                    let secs = (deficit / limit as f64).min(1.0);
                    guard.0 = 0.0;
                    Some(Duration::from_secs_f64(secs))
                }
            };
            match wait_dur {
                None => return,
                Some(d) => tokio::time::sleep(d).await,
            }
        }
    }
}

struct SegmentRuntime {
    state: SegmentState,
    retries: u32,
}

struct SchedulerState {
    segments: Vec<SegmentRuntime>,
    pending_queue: VecDeque<usize>,
    active_count: usize,
    fatal_error: Option<String>,
    total_downloaded: u64,
    total_disk_written: u64,
    route_fails: Vec<u32>,
    winning_idx: usize,
    allow_parallel_routes: bool,
    configured_concurrency: usize,
    max_concurrency: usize,
    min_concurrency: usize,
    throttle_until: Option<Instant>,
    last_throttle_at: Option<Instant>,
    last_recovery_at: Instant,
    rate_limit_hits: u32,
    consecutive_rate_limits: u32,
}

enum SegmentError {
    Cancelled,
    RateLimited {
        status: StatusCode,
        retry_after_ms: u64,
    },
    Transient(String),
}

fn parse_retry_after_ms(headers: &HeaderMap) -> u64 {
    let parsed_ms = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|secs| secs.saturating_mul(1000));
    parsed_ms.unwrap_or(1500).clamp(200, 15_000)
}

#[derive(Clone)]
pub struct NativeEngine {
    storage: Storage,
    on_update: TaskUpdateCallback,
    global_limit_bps: Arc<AtomicU64>,
    limiter: Arc<RateLimiter>,
    staging_dir: Arc<Mutex<Option<PathBuf>>>,
    bind_interface: Arc<Mutex<Option<String>>>,
    handles: Arc<Mutex<HashMap<TaskId, ActiveTaskHandle>>>,
}

impl NativeEngine {
    pub fn new(storage: Storage, on_update: TaskUpdateCallback) -> Self {
        let global_limit_bps = Arc::new(AtomicU64::new(0));
        let limiter = Arc::new(RateLimiter::new(global_limit_bps.clone()));
        Self {
            storage,
            on_update,
            global_limit_bps,
            limiter,
            staging_dir: Arc::new(Mutex::new(None)),
            bind_interface: Arc::new(Mutex::new(None)),
            handles: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn set_speed_limit_kbps(&self, kbps: u64) {
        self.global_limit_bps
            .store(kbps.saturating_mul(1024), Ordering::Relaxed);
    }

    pub fn set_staging_dir(&self, dir: Option<PathBuf>) {
        *self.staging_dir.lock() = dir.filter(|p| !p.as_os_str().is_empty());
    }

    pub fn set_bind_interface(&self, iface: Option<String>) {
        *self.bind_interface.lock() = iface.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    }

    pub fn is_running(&self, task_id: &TaskId) -> bool {
        self.handles.lock().contains_key(task_id)
    }

    pub fn start_or_resume(&self, mut task: DownloadTask) -> AppResult<()> {
        let task_id = task.id.clone();
        {
            let handles = self.handles.lock();
            if handles.contains_key(&task_id) {
                return Ok(());
            }
        }

        let cancel = CancellationToken::new();
        let paused_flag = Arc::new(AtomicBool::new(false));
        let (done_tx, done_rx) = tokio::sync::watch::channel(false);
        self.handles.lock().insert(
            task_id.clone(),
            ActiveTaskHandle {
                cancel: cancel.clone(),
                paused_flag: paused_flag.clone(),
                done_rx,
            },
        );

        task.status = TaskStatus::Probing;
        task.error = None;
        task.updated_at = Utc::now();
        let _ = self.storage.upsert_task(&task);
        (self.on_update)(&task);

        let engine = self.clone();
        tokio::spawn(async move {
            let result = engine.run_task(&mut task, cancel, paused_flag.clone()).await;
            match result {
                Ok(()) => {
                    task.status = TaskStatus::Completed;
                    task.speed_bps = 0;
                    task.eta_secs = Some(0);
                    task.active_threads = 0;
                    task.disk_write_bps = 0;
                    task.error = None;
                    if let Some(total) = task.total_bytes {
                        task.downloaded_bytes = total;
                    }
                }
                Err(SwiftPullError::Cancelled) => {
                    task.status = TaskStatus::Paused;
                    task.speed_bps = 0;
                    task.disk_write_bps = 0;
                    task.eta_secs = None;
                    task.active_threads = 0;
                }
                Err(e) => {
                    task.status = TaskStatus::Failed;
                    task.speed_bps = 0;
                    task.disk_write_bps = 0;
                    task.eta_secs = None;
                    task.active_threads = 0;
                    task.error = Some(e.to_string());
                }
            }
            task.updated_at = Utc::now();
            let _ = engine.storage.upsert_task(&task);
            if !task.segments.is_empty() {
                let _ = engine.storage.replace_segments(&task.id, &task.segments);
            }
            (engine.on_update)(&task);
            engine.handles.lock().remove(&task.id);
            let _ = done_tx.send(true);
        });

        Ok(())
    }

    pub async fn reload_task(
        &self,
        task_id: &TaskId,
        threads: u8,
        proxy: Option<String>,
        mirror_urls: Option<Vec<String>>,
    ) -> AppResult<()> {
        let active_wait = {
            self.handles
                .lock()
                .get(task_id)
                .map(|h| (h.cancel.clone(), h.done_rx.clone()))
        };
        if let Some((cancel, mut done_rx)) = active_wait {
            cancel.cancel();
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                done_rx.wait_for(|&finished| finished),
            )
            .await;
        }

        let Some(mut task) = self.storage.get_task(task_id)? else {
            return Ok(());
        };
        if matches!(
            task.status,
            TaskStatus::Completed | TaskStatus::DispatchedExternal
        ) {
            return Ok(());
        }
        task.threads = threads.clamp(1, core_model::MAX_THREADS);
        task.proxy = proxy;
        if let Some(mirrors) = mirror_urls {
            task.mirror_urls = mirrors;
        }
        task.status = TaskStatus::Queued;
        task.error = None;
        task.updated_at = Utc::now();
        self.storage.upsert_task(&task)?;
        self.start_or_resume(task)
    }

    pub fn pause(&self, task_id: &TaskId) -> AppResult<()> {
        if let Some(h) = self.handles.lock().get(task_id) {
            h.paused_flag.store(true, Ordering::SeqCst);
            h.cancel.cancel();
            return Ok(());
        }
        if let Some(mut task) = self.storage.get_task(task_id)? {
            if task.status.is_active() {
                task.status = TaskStatus::Paused;
                task.speed_bps = 0;
                task.eta_secs = None;
                task.active_threads = 0;
                task.updated_at = Utc::now();
                self.storage.upsert_task(&task)?;
                (self.on_update)(&task);
            }
        }
        Ok(())
    }

    pub fn cancel(&self, task_id: &TaskId, remove_files: bool) -> AppResult<()> {
        if let Some(h) = self.handles.lock().get(task_id) {
            h.cancel.cancel();
        }
        if remove_files {
            if let Some(task) = self.storage.get_task(task_id)? {
                let _ = fs::remove_file(task.part_path());
            }
        }
        Ok(())
    }

    async fn run_task(
        &self,
        task: &mut DownloadTask,
        cancel: CancellationToken,
        _paused_flag: Arc<AtomicBool>,
    ) -> AppResult<()> {
        let header_map = build_header_map(&task.headers);
        let effective_proxy = task
            .proxy
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                if is_domestic_direct_host(&task.url) {
                    None
                } else {
                    detect_configured_windows_proxy()
                }
            });
        let bind_ip = self.bind_interface.lock().clone();
        let routes = build_routes_with_bind(
            &task.url,
            &task.mirror_urls,
            effective_proxy.as_deref(),
            bind_ip.as_deref(),
        )?;

        if core_model::is_m3u8_url(&task.url) {
            fs::create_dir_all(&task.save_dir).map_err(|e| SwiftPullError::Io(e.to_string()))?;
            let mut out_name = task.filename.clone();
            if out_name.to_ascii_lowercase().ends_with(".m3u8") {
                out_name = format!("{}.ts", &out_name[..out_name.len() - 5]);
                task.filename = out_name.clone();
            }
            let staging_opt = self.staging_dir.lock().clone();
            let work_path = match &staging_opt {
                Some(sd) => {
                    fs::create_dir_all(sd).map_err(|e| SwiftPullError::Io(e.to_string()))?;
                    sd.join(format!("{}.m3u8.swp", task.id))
                }
                None => task.part_path(),
            };
            task.status = TaskStatus::Downloading;
            task.updated_at = Utc::now();
            (self.on_update)(task);
            let on_upd = self.on_update.clone();
            let snapshot_task = Arc::new(Mutex::new(task.clone()));
            let client = routes[0].client.clone();
            let total_written = hls::download_m3u8_stream(
                &client,
                &task.url,
                &header_map,
                &work_path,
                task.threads.clamp(1, 32) as usize,
                &cancel,
                move |bytes, done, total, speed| {
                    let mut st = snapshot_task.lock();
                    st.downloaded_bytes = bytes;
                    st.speed_bps = speed;
                    st.disk_write_bps = speed;
                    st.peak_speed_bps = st.peak_speed_bps.max(speed);
                    st.error = Some(format!("HLS 分片合并进度: {done}/{total}"));
                    st.updated_at = Utc::now();
                    (on_upd)(&st);
                },
            )
            .await?;
            task.downloaded_bytes = total_written;
            task.total_bytes = Some(total_written);
            task.error = None;
            let final_path = deduplicate_path(task.save_dir.join(&task.filename));
            if let Some(name) = final_path.file_name() {
                task.filename = name.to_string_lossy().into_owned();
            }
            move_file_cross_volume(&work_path, &final_path)?;
            return Ok(());
        }

        let (winning_idx, probe) = probe_routes(&routes, &header_map, &cancel).await?;

        let staging_opt = self.staging_dir.lock().clone();
        let part_path = match &staging_opt {
            Some(sd) => {
                fs::create_dir_all(sd).map_err(|e| SwiftPullError::Io(e.to_string()))?;
                let staged = sd.join(format!("{}.swp", task.id));
                if task.part_path().exists() && !staged.exists() {
                    task.part_path()
                } else {
                    staged
                }
            }
            None => task.part_path(),
        };

        let had_part = part_path.exists();
        if let Some(cd_name) = probe.filename {
            if !had_part && (task.filename.is_empty() || task.filename.starts_with("download_")) {
                task.filename = cd_name;
            }
        }

        fs::create_dir_all(&task.save_dir).map_err(|e| SwiftPullError::Io(e.to_string()))?;

        // Disk space pre-check before allocating a brand new file
        if !had_part {
            if let Some(need) = probe.total_bytes {
                if let Some(free) = core_model::check_disk_free_bytes(&task.save_dir) {
                    if need.saturating_add(32 * 1024 * 1024) > free {
                        return Err(SwiftPullError::Io(format!(
                            "目标磁盘剩余空间不足（需要 {}，当前可用 {}），请更换保存目录",
                            core_model::format_bytes(need),
                            core_model::format_bytes(free)
                        )));
                    }
                }
            }
        }

        let can_resume = had_part
            && probe.range_supported
            && probe.total_bytes.is_some()
            && !task.segments.is_empty()
            && fs::metadata(&part_path)
                .map(|m| m.len() == probe.total_bytes.unwrap_or(0))
                .unwrap_or(false)
            && match (&task.etag, &probe.etag) {
                (Some(old), Some(new)) => old == new,
                _ => true,
            }
            && match (&task.last_modified, &probe.last_modified) {
                (Some(old), Some(new)) => old == new,
                _ => true,
            };

        task.total_bytes = probe.total_bytes;
        task.range_supported = probe.range_supported;
        task.etag = probe.etag;
        task.last_modified = probe.last_modified;
        task.status = TaskStatus::Downloading;
        task.updated_at = Utc::now();
        let _ = self.storage.upsert_task(task);
        (self.on_update)(task);

        if probe.range_supported {
            if let Some(total_bytes) = probe.total_bytes {
                if total_bytes == 0 {
                    File::create(&part_path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
                    task.downloaded_bytes = 0;
                    task.segments.clear();
                } else {
                    if !can_resume {
                        let chunk_size = choose_chunk_size(total_bytes, task.threads);
                        task.segments = build_initial_segments(total_bytes, chunk_size);
                        task.downloaded_bytes = 0;
                        let f = File::create(&part_path)
                            .map_err(|e| SwiftPullError::Io(e.to_string()))?;
                        f.set_len(total_bytes)
                            .map_err(|e| SwiftPullError::Io(e.to_string()))?;
                        drop(f);
                        let _ = self.storage.replace_segments(&task.id, &task.segments);
                    } else {
                        for seg in &mut task.segments {
                            if seg.downloaded >= seg.total_len() {
                                seg.status = SegmentStatus::Done;
                            } else {
                                seg.status = SegmentStatus::Pending;
                            }
                        }
                        task.downloaded_bytes = task.segments.iter().map(|s| s.downloaded).sum();
                    }

                    self.download_ranged(task, routes, winning_idx, &header_map, &part_path, &cancel)
                        .await?;
                }
            } else {
                let win = &routes[winning_idx];
                self.download_single_stream(task, win, &header_map, &part_path, &cancel)
                    .await?;
            }
        } else {
            task.segments.clear();
            task.downloaded_bytes = 0;
            let win = &routes[winning_idx];
            self.download_single_stream(task, win, &header_map, &part_path, &cancel)
                .await?;
        }

        if cancel.is_cancelled() {
            return Err(SwiftPullError::Cancelled);
        }

        task.status = TaskStatus::Verifying;
        task.speed_bps = 0;
        task.disk_write_bps = 0;
        task.active_threads = 0;
        task.updated_at = Utc::now();
        let _ = self.storage.upsert_task(task);
        (self.on_update)(task);

        verify_file(&part_path, task.total_bytes, task.expected_hash.as_ref())?;

        let final_path = deduplicate_path(task.save_dir.join(&task.filename));
        if let Some(name) = final_path.file_name() {
            task.filename = name.to_string_lossy().into_owned();
        }
        move_file_cross_volume(&part_path, &final_path)?;
        Ok(())
    }

    async fn download_ranged(
        &self,
        task: &mut DownloadTask,
        routes: Vec<RouteEndpoint>,
        initial_route_idx: usize,
        headers: &HeaderMap,
        part_path: &Path,
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        let route_count = routes.len();
        let routes = Arc::new(routes);
        let file = Arc::new(
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(part_path)
                .map_err(|e| SwiftPullError::Io(e.to_string()))?,
        );

        let total_bytes = task.total_bytes.unwrap_or(0);
        let initial_downloaded: u64 = task.segments.iter().map(|s| s.downloaded).sum();
        let mut pending_queue = VecDeque::new();
        let mut runtimes = Vec::with_capacity(task.segments.len());
        for (i, seg) in task.segments.iter().enumerate() {
            if seg.status != SegmentStatus::Done && seg.downloaded < seg.total_len() {
                pending_queue.push_back(i);
            }
            runtimes.push(SegmentRuntime {
                state: seg.clone(),
                retries: 0,
            });
        }

        if pending_queue.is_empty() {
            return Ok(());
        }

        let min_steal = if total_bytes > 10 * 1024 * 1024 {
            512 * 1024
        } else {
            128 * 1024
        };
        let remaining_bytes: u64 = task
            .segments
            .iter()
            .filter(|s| s.status != SegmentStatus::Done)
            .map(|s| s.total_len().saturating_sub(s.downloaded))
            .sum();
        let basis_bytes = if remaining_bytes > 0 {
            remaining_bytes
        } else {
            total_bytes
        };
        let max_stealable =
            (basis_bytes / min_steal.max(1)).clamp(1, core_model::MAX_THREADS as u64) as usize;
        let worker_count = (task.threads as usize)
            .clamp(1, core_model::MAX_THREADS as usize)
            .min(pending_queue.len().max(max_stealable));
        let min_concurrency = (worker_count / 8).clamp(4, 16).min(worker_count).max(1);
        let sched = Arc::new(Mutex::new(SchedulerState {
            segments: runtimes,
            pending_queue,
            active_count: 0,
            fatal_error: None,
            total_downloaded: initial_downloaded,
            total_disk_written: 0,
            route_fails: vec![0; route_count],
            winning_idx: initial_route_idx,
            allow_parallel_routes: total_bytes > 2 * 1024 * 1024,
            configured_concurrency: worker_count,
            max_concurrency: worker_count,
            min_concurrency,
            throttle_until: None,
            last_throttle_at: None,
            last_recovery_at: Instant::now(),
            rate_limit_hits: 0,
            consecutive_rate_limits: 0,
        }));
        let route_rr = Arc::new(AtomicUsize::new(initial_route_idx));
        let done_notify = Arc::new(Notify::new());

        enum ClaimDecision {
            Claimed(usize, u64, u64),
            Sleep(Duration),
            Exit,
        }

        let mut joins = Vec::with_capacity(worker_count);
        for worker_id in 0..worker_count {
            let sched = sched.clone();
            let routes = routes.clone();
            let headers = headers.clone();
            let file = file.clone();
            let cancel = cancel.clone();
            let limiter = self.limiter.clone();
            let route_rr = route_rr.clone();
            let done_notify = done_notify.clone();

            joins.push(tokio::spawn(async move {
                // Ramp up extra connections smoothly to avoid a sudden TLS burst spike.
                if worker_id >= 16 {
                    let ramp_ms = ((worker_id - 16) as u64 * 20).min(2400);
                    tokio::select! {
                        _ = cancel.cancelled() => return,
                        _ = tokio::time::sleep(Duration::from_millis(ramp_ms)) => {}
                    }
                }
                loop {
                    if cancel.is_cancelled() {
                        return;
                    }

                    let decision = {
                        let mut st = sched.lock();
                        if st.fatal_error.is_some() {
                            ClaimDecision::Exit
                        } else if st.pending_queue.is_empty() && st.active_count == 0 {
                            done_notify.notify_waiters();
                            ClaimDecision::Exit
                        } else if let Some(until) = st.throttle_until.filter(|&u| u > Instant::now()) {
                            ClaimDecision::Sleep(until.saturating_duration_since(Instant::now()))
                        } else if st.active_count >= st.max_concurrency {
                            ClaimDecision::Sleep(Duration::from_millis(120))
                        } else if let Some(idx) = st.pending_queue.pop_front() {
                            st.segments[idx].state.status = SegmentStatus::Active;
                            st.active_count += 1;
                            let seg = &st.segments[idx].state;
                            ClaimDecision::Claimed(idx, seg.start + seg.downloaded, seg.end)
                        } else if let Some((idx, start, end)) = try_steal_segment(&mut st, min_steal) {
                            st.active_count += 1;
                            ClaimDecision::Claimed(idx, start, end)
                        } else if st.active_count == 0 {
                            done_notify.notify_waiters();
                            ClaimDecision::Exit
                        } else {
                            ClaimDecision::Sleep(Duration::from_millis(80))
                        }
                    };

                    let (seg_idx, range_start, _initial_end) = match decision {
                        ClaimDecision::Exit => return,
                        ClaimDecision::Sleep(dur) => {
                            tokio::select! {
                                _ = cancel.cancelled() => return,
                                _ = tokio::time::sleep(dur) => continue,
                            }
                        }
                        ClaimDecision::Claimed(idx, start, end) => (idx, start, end),
                    };

                    let url_idx = pick_route(&sched, &route_rr, routes.len());
                    let route = &routes[url_idx];

                    let current_end = {
                        let st = sched.lock();
                        st.segments[seg_idx].state.end
                    };

                    if range_start > current_end {
                        let mut st = sched.lock();
                        st.segments[seg_idx].state.status = SegmentStatus::Done;
                        st.active_count = st.active_count.saturating_sub(1);
                        continue;
                    }

                    let res = download_segment_range(
                        &route.client,
                        &route.url,
                        &headers,
                        range_start,
                        seg_idx,
                        &sched,
                        &file,
                        &limiter,
                        &cancel,
                    )
                    .await;

                    match res {
                        Ok(()) => {
                            let mut st = sched.lock();
                            let seg = &mut st.segments[seg_idx].state;
                            if seg.downloaded >= seg.total_len() {
                                seg.status = SegmentStatus::Done;
                            } else {
                                seg.status = SegmentStatus::Pending;
                                st.pending_queue.push_back(seg_idx);
                            }
                            st.active_count = st.active_count.saturating_sub(1);
                            if st.route_fails[url_idx] > 0 {
                                st.route_fails[url_idx] -= 1;
                            }
                            st.consecutive_rate_limits = 0;
                            if st.max_concurrency < st.configured_concurrency
                                && st
                                    .last_throttle_at
                                    .map(|t| t.elapsed() >= Duration::from_secs(20))
                                    .unwrap_or(true)
                                && st.last_recovery_at.elapsed() >= Duration::from_secs(10)
                            {
                                st.max_concurrency =
                                    (st.max_concurrency + 4).min(st.configured_concurrency);
                                st.last_recovery_at = Instant::now();
                            }
                        }
                        Err(SegmentError::Cancelled) => {
                            let mut st = sched.lock();
                            st.segments[seg_idx].state.status = SegmentStatus::Pending;
                            st.active_count = st.active_count.saturating_sub(1);
                            return;
                        }
                        Err(SegmentError::RateLimited {
                            status,
                            retry_after_ms,
                        }) => {
                            let backoff_ms = {
                                let mut st = sched.lock();
                                let now = Instant::now();
                                st.active_count = st.active_count.saturating_sub(1);
                                st.rate_limit_hits = st.rate_limit_hits.saturating_add(1);
                                st.consecutive_rate_limits =
                                    st.consecutive_rate_limits.saturating_add(1);
                                if st
                                    .last_throttle_at
                                    .map(|t| t.elapsed() >= Duration::from_millis(1500))
                                    .unwrap_or(true)
                                {
                                    st.max_concurrency =
                                        ((st.max_concurrency * 3) / 4).max(st.min_concurrency);
                                    st.last_throttle_at = Some(now);
                                }
                                let clamped_ms = retry_after_ms.clamp(200, 15_000);
                                st.throttle_until =
                                    Some(now + Duration::from_millis(clamped_ms));
                                if st.max_concurrency <= st.min_concurrency
                                    && st.consecutive_rate_limits > 64
                                {
                                    st.segments[seg_idx].state.status = SegmentStatus::Failed;
                                    if st.fatal_error.is_none() {
                                        st.fatal_error = Some(format!(
                                            "server persistently rate-limited ({status})"
                                        ));
                                    }
                                    done_notify.notify_waiters();
                                    None
                                } else {
                                    st.segments[seg_idx].state.status = SegmentStatus::Pending;
                                    st.pending_queue.push_back(seg_idx);
                                    Some(clamped_ms + ((worker_id as u64 % 8) * 120))
                                }
                            };
                            let Some(delay_ms) = backoff_ms else {
                                return;
                            };
                            tokio::select! {
                                _ = cancel.cancelled() => return,
                                _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
                            }
                        }
                        Err(SegmentError::Transient(err)) => {
                            let retry_delay = {
                                let mut st = sched.lock();
                                st.active_count = st.active_count.saturating_sub(1);
                                st.route_fails[url_idx] = st.route_fails[url_idx].saturating_add(1);
                                st.segments[seg_idx].retries += 1;
                                if st.segments[seg_idx].retries > 6 {
                                    st.segments[seg_idx].state.status = SegmentStatus::Failed;
                                    if st.fatal_error.is_none() {
                                        st.fatal_error = Some(err);
                                    }
                                    done_notify.notify_waiters();
                                    None
                                } else {
                                    st.segments[seg_idx].state.status = SegmentStatus::Pending;
                                    st.pending_queue.push_back(seg_idx);
                                    Some((st.segments[seg_idx].retries as u64 * 250).min(2000))
                                }
                            };
                            let Some(delay_ms) = retry_delay else {
                                return;
                            };
                            tokio::select! {
                                _ = cancel.cancelled() => return,
                                _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
                            }
                        }
                    }
                }
            }));
        }

        // Telemetry loop until all workers finish or cancel is triggered.
        let mut last_bytes = initial_downloaded;
        let mut last_disk = 0u64;
        let mut last_tick = Instant::now();
        let mut last_persist = Instant::now();

        loop {
            tokio::select! {
                _ = done_notify.notified() => {},
                _ = tokio::time::sleep(Duration::from_millis(250)) => {},
            }

            let (done_all, active, downloaded, disk_written, segments_snap, fatal_err, max_conc, cfg_conc, rl_hits) = {
                let st = sched.lock();
                let all_done = st.pending_queue.is_empty() && st.active_count == 0;
                let segs: Vec<SegmentState> = st.segments.iter().map(|s| s.state.clone()).collect();
                (
                    all_done,
                    st.active_count,
                    st.total_downloaded,
                    st.total_disk_written,
                    segs,
                    st.fatal_error.clone(),
                    st.max_concurrency,
                    st.configured_concurrency,
                    st.rate_limit_hits,
                )
            };

            let elapsed = last_tick.elapsed().as_secs_f64().max(0.001);
            let delta = downloaded.saturating_sub(last_bytes);
            let disk_delta = disk_written.saturating_sub(last_disk);
            let speed = (delta as f64 / elapsed) as u64;
            let disk_bps = (disk_delta as f64 / elapsed) as u64;
            last_bytes = downloaded;
            last_disk = disk_written;
            last_tick = Instant::now();

            task.downloaded_bytes = downloaded;
            task.speed_bps = speed;
            task.disk_write_bps = disk_bps;
            task.peak_speed_bps = task.peak_speed_bps.max(speed);
            task.active_threads = active as u8;
            task.eta_secs = if speed > 0 && total_bytes > downloaded {
                Some((total_bytes - downloaded) / speed)
            } else {
                None
            };
            if max_conc < cfg_conc {
                task.error = Some(format!(
                    "限流保护: 自动降至 {max_conc}/{cfg_conc} 线程 (429/503 x{rl_hits})"
                ));
            } else if task
                .error
                .as_deref()
                .is_some_and(|s| s.starts_with("限流保护:"))
            {
                task.error = None;
            }
            task.segments = segments_snap;
            task.updated_at = Utc::now();

            if cancel.is_cancelled() {
                let _ = self.storage.upsert_task(task);
                let _ = self.storage.replace_segments(&task.id, &task.segments);
                break;
            }

            (self.on_update)(task);

            if last_persist.elapsed() >= Duration::from_millis(750) || done_all {
                let _ = self.storage.upsert_task(task);
                let _ = self.storage.replace_segments(&task.id, &task.segments);
                last_persist = Instant::now();
            }

            if done_all || fatal_err.is_some() {
                break;
            }
        }

        for j in joins {
            let _ = j.await;
        }

        let _ = file.sync_data();

        let (fatal, segments_final, total_dl) = {
            let st = sched.lock();
            (
                st.fatal_error.clone(),
                st.segments.iter().map(|s| s.state.clone()).collect::<Vec<_>>(),
                st.total_downloaded,
            )
        };
        task.segments = segments_final;
        task.downloaded_bytes = total_dl;

        if cancel.is_cancelled() {
            return Err(SwiftPullError::Cancelled);
        }
        if let Some(err) = fatal {
            return Err(SwiftPullError::Network(err));
        }
        if task
            .segments
            .iter()
            .any(|s| s.status != SegmentStatus::Done && s.downloaded < s.total_len())
        {
            return Err(SwiftPullError::Network(
                "one or more segments did not finish".to_string(),
            ));
        }

        Ok(())
    }

    async fn download_single_stream(
        &self,
        task: &mut DownloadTask,
        route: &RouteEndpoint,
        headers: &HeaderMap,
        part_path: &Path,
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(SwiftPullError::Cancelled),
            r = tokio::time::timeout(
                Duration::from_secs(15),
                route.client.get(&route.url).headers(headers.clone()).send(),
            ) => {
                r.map_err(|_| SwiftPullError::Network(format!("{} request timeout", route.label)))?
                    .map_err(|e| SwiftPullError::Network(e.to_string()))?
            }
        };
        if !resp.status().is_success() {
            return Err(SwiftPullError::Network(format!("HTTP {}", resp.status())));
        }
        if task.total_bytes.is_none() {
            task.total_bytes = resp.content_length();
        }
        let mut file = File::create(part_path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
        let mut stream = resp.bytes_stream();
        let mut downloaded = 0u64;
        let mut last_bytes = 0u64;
        let mut last_tick = Instant::now();

        loop {
            let next = tokio::select! {
                _ = cancel.cancelled() => return Err(SwiftPullError::Cancelled),
                chunk = stream.next() => chunk,
            };
            let Some(chunk_res) = next else {
                break;
            };
            let chunk = chunk_res.map_err(|e| SwiftPullError::Network(e.to_string()))?;
            self.limiter.acquire(chunk.len()).await;
            file.write_all(&chunk)
                .map_err(|e| SwiftPullError::Io(e.to_string()))?;
            downloaded += chunk.len() as u64;

            if last_tick.elapsed() >= Duration::from_millis(250) {
                if cancel.is_cancelled() {
                    return Err(SwiftPullError::Cancelled);
                }
                let elapsed = last_tick.elapsed().as_secs_f64().max(0.001);
                let speed = ((downloaded - last_bytes) as f64 / elapsed) as u64;
                last_bytes = downloaded;
                last_tick = Instant::now();
                task.downloaded_bytes = downloaded;
                task.speed_bps = speed;
                task.disk_write_bps = speed;
                task.peak_speed_bps = task.peak_speed_bps.max(speed);
                task.active_threads = 1;
                task.eta_secs = task.total_bytes.and_then(|t| {
                    if speed > 0 && t > downloaded {
                        Some((t - downloaded) / speed)
                    } else {
                        None
                    }
                });
                task.updated_at = Utc::now();
                (self.on_update)(task);
            }
        }
        file.flush().map_err(|e| SwiftPullError::Io(e.to_string()))?;
        task.downloaded_bytes = downloaded;
        Ok(())
    }
}

fn try_steal_segment(st: &mut SchedulerState, min_steal: u64) -> Option<(usize, u64, u64)> {
    let mut best: Option<(usize, u64)> = None;
    for (i, rt) in st.segments.iter().enumerate() {
        if rt.state.status != SegmentStatus::Active {
            continue;
        }
        let remaining = rt.state.total_len().saturating_sub(rt.state.downloaded);
        if remaining >= min_steal * 2 {
            match best {
                None => best = Some((i, remaining)),
                Some((_, best_rem)) if remaining > best_rem => best = Some((i, remaining)),
                _ => {}
            }
        }
    }
    let (victim_idx, remaining) = best?;
    let split_len = remaining / 2;
    let victim = &mut st.segments[victim_idx].state;
    let new_end = victim.end;
    let victim_new_end = victim.end - split_len;
    let new_start = victim_new_end + 1;
    victim.end = victim_new_end;

    let new_index = st.segments.len() as u32;
    st.segments.push(SegmentRuntime {
        state: SegmentState {
            index: new_index,
            start: new_start,
            end: new_end,
            downloaded: 0,
            status: SegmentStatus::Active,
        },
        retries: 0,
    });
    let idx = st.segments.len() - 1;
    Some((idx, new_start, new_end))
}

fn pick_route(sched: &Mutex<SchedulerState>, rr: &AtomicUsize, len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let st = sched.lock();
    if !st.allow_parallel_routes && st.route_fails[st.winning_idx] == 0 {
        return st.winning_idx;
    }
    let base = rr.fetch_add(1, Ordering::Relaxed) % len;
    let mut best = base;
    let mut best_fails = st.route_fails[base];
    for offset in 1..len {
        let idx = (base + offset) % len;
        if st.route_fails[idx] < best_fails {
            best = idx;
            best_fails = st.route_fails[idx];
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
async fn download_segment_range(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
    start_offset: u64,
    seg_idx: usize,
    sched: &Arc<Mutex<SchedulerState>>,
    file: &Arc<File>,
    limiter: &Arc<RateLimiter>,
    cancel: &CancellationToken,
) -> Result<(), SegmentError> {
    let target_end = {
        let st = sched.lock();
        st.segments[seg_idx].state.end
    };
    if start_offset > target_end {
        return Ok(());
    }

    let range_header = format!("bytes={start_offset}-{target_end}");
    let mut req_headers = headers.clone();
    req_headers.insert(
        RANGE,
        HeaderValue::from_str(&range_header)
            .map_err(|e| SegmentError::Transient(e.to_string()))?,
    );

    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(SegmentError::Cancelled),
        r = tokio::time::timeout(
            Duration::from_secs(10),
            client.get(url).headers(req_headers).send(),
        ) => {
            r.map_err(|_| SegmentError::Transient("segment connect/header timeout".to_string()))?
                .map_err(|e| SegmentError::Transient(e.to_string()))?
        }
    };
    if matches!(
        resp.status(),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) {
        return Err(SegmentError::RateLimited {
            status: resp.status(),
            retry_after_ms: parse_retry_after_ms(resp.headers()),
        });
    }
    if resp.status() != StatusCode::PARTIAL_CONTENT && resp.status() != StatusCode::OK {
        return Err(SegmentError::Transient(format!(
            "unexpected HTTP {} for range {}",
            resp.status(),
            range_header
        )));
    }

    let mut pos = start_offset;
    let mut stream = resp.bytes_stream();
    let mut window_start = Instant::now();
    let mut window_bytes: u64 = 0;
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => return Err(SegmentError::Cancelled),
            c = tokio::time::timeout(Duration::from_secs(12), stream.next()) => {
                c.map_err(|_| SegmentError::Transient("segment read timeout".to_string()))?
            }
        };
        let Some(chunk_res) = next else {
            break;
        };
        let chunk = chunk_res.map_err(|e| SegmentError::Transient(e.to_string()))?;
        if chunk.is_empty() {
            continue;
        }

        // Check current end dynamically in case another worker stole the tail.
        let current_end = {
            let st = sched.lock();
            st.segments[seg_idx].state.end
        };
        if pos > current_end {
            break;
        }
        let max_keep = (current_end - pos + 1) as usize;
        let write_slice = if chunk.len() > max_keep {
            &chunk[..max_keep]
        } else {
            &chunk[..]
        };

        limiter.acquire(write_slice.len()).await;
        write_at_offset(file, write_slice, pos)
            .map_err(|e| SegmentError::Transient(e.to_string()))?;
        let written = write_slice.len() as u64;
        pos += written;
        window_bytes += written;

        {
            let mut st = sched.lock();
            let seg = &mut st.segments[seg_idx].state;
            let new_dl = (pos - seg.start).min(seg.total_len());
            let delta = new_dl.saturating_sub(seg.downloaded);
            seg.downloaded = new_dl;
            st.total_downloaded = st.total_downloaded.saturating_add(delta);
            st.total_disk_written = st.total_disk_written.saturating_add(written);
        }

        if pos > current_end {
            break;
        }

        if window_start.elapsed() >= Duration::from_secs(12) {
            if window_bytes < 8 * 1024 {
                return Err(SegmentError::Transient(format!(
                    "segment {seg_idx} too slow ({window_bytes} bytes in 12s)"
                )));
            }
            window_start = Instant::now();
            window_bytes = 0;
        }
    }

    let remaining = {
        let st = sched.lock();
        let seg = &st.segments[seg_idx].state;
        seg.total_len().saturating_sub(seg.downloaded)
    };
    if remaining > 0 {
        return Err(SegmentError::Transient(format!(
            "short read on segment {seg_idx}: {remaining} bytes left"
        )));
    }
    Ok(())
}

#[cfg(windows)]
fn write_at_offset(file: &File, data: &[u8], mut offset: u64) -> std::io::Result<()> {
    let mut written_total = 0;
    while written_total < data.len() {
        let n = file.seek_write(&data[written_total..], offset)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "seek_write returned 0 bytes",
            ));
        }
        written_total += n;
        offset += n as u64;
    }
    Ok(())
}

#[cfg(unix)]
fn write_at_offset(file: &File, data: &[u8], mut offset: u64) -> std::io::Result<()> {
    let mut written_total = 0;
    while written_total < data.len() {
        let n = file.write_at(&data[written_total..], offset)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "write_at returned 0 bytes",
            ));
        }
        written_total += n;
        offset += n as u64;
    }
    Ok(())
}

#[derive(Clone)]
pub struct RouteEndpoint {
    pub url: String,
    pub client: Client,
    pub label: &'static str,
}

pub fn is_domestic_direct_host(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let Some(after_scheme) = lower.split_once("://").map(|(_, r)| r) else {
        return false;
    };
    let host = after_scheme
        .split(['/', '?', '#', ':'])
        .next()
        .unwrap_or("");
    const DOMESTIC_SUFFIXES: &[&str] = &[
        "quark.cn",
        "uc.cn",
        "baidu.com",
        "baidupcs.com",
        "123pan.com",
        "123pan.cn",
        "123684.com",
        "123865.com",
        "123912.com",
        "123952.com",
        "189.cn",
        "ctyunxs.cn",
        "alipan.com",
        "aliyundrive.com",
        "aliyundrive.net",
        "139.com",
        "mcloud.139.com",
        "douyin.com",
        "iesdouyin.com",
        "douyinvod.com",
        "douyinpic.com",
        "snssdk.com",
        "zjcdn.com",
        "byteimg.com",
        "bilibili.com",
        "b23.tv",
        "hdslb.com",
        "bilivideo.com",
        "bilivideo.cn",
    ];
    if host.contains("lanzou") {
        return true;
    }
    DOMESTIC_SUFFIXES
        .iter()
        .any(|sfx| host == *sfx || host.ends_with(&format!(".{sfx}")))
}

pub fn build_routes(
    primary_url: &str,
    mirror_urls: &[String],
    proxy_url: Option<&str>,
) -> AppResult<Vec<RouteEndpoint>> {
    build_routes_with_bind(primary_url, mirror_urls, proxy_url, None)
}

pub fn build_routes_with_bind(
    primary_url: &str,
    mirror_urls: &[String],
    proxy_url: Option<&str>,
    bind_ip: Option<&str>,
) -> AppResult<Vec<RouteEndpoint>> {
    let direct_client = build_range_http_client_with_bind(None, bind_ip)?;
    let is_loopback = primary_url.contains("://127.0.0.1")
        || primary_url.contains("://localhost")
        || primary_url.contains("://[::1]");
    let proxy_clean = if is_loopback {
        None
    } else {
        proxy_url.map(str::trim).filter(|s| !s.is_empty())
    };
    let mut routes = Vec::new();

    if let Some(p) = proxy_clean {
        let proxy_client = build_range_http_client_with_bind(Some(p), bind_ip)?;
        routes.push(RouteEndpoint {
            url: primary_url.to_string(),
            client: proxy_client,
            label: "primary-proxy",
        });
        if mirror_urls.is_empty() {
            routes.push(RouteEndpoint {
                url: primary_url.to_string(),
                client: direct_client.clone(),
                label: "primary-direct",
            });
        }
    } else {
        routes.push(RouteEndpoint {
            url: primary_url.to_string(),
            client: direct_client.clone(),
            label: "primary-direct",
        });
    }

    for m in mirror_urls {
        let trimmed = m.trim();
        if !trimmed.is_empty() && !routes.iter().any(|r| r.url == trimmed && r.label == "mirror-direct") {
            routes.push(RouteEndpoint {
                url: trimmed.to_string(),
                client: direct_client.clone(),
                label: "mirror-direct",
            });
        }
    }

    Ok(routes)
}

pub fn detect_configured_windows_proxy() -> Option<String> {
    for var in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy"] {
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
        if std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok() {
            return true;
        }
    }
    false
}

pub async fn probe_routes(
    routes: &[RouteEndpoint],
    headers: &HeaderMap,
    cancel: &CancellationToken,
) -> AppResult<(usize, ProbeResult)> {
    if routes.is_empty() {
        return Err(SwiftPullError::InvalidInput("no routes configured".to_string()));
    }
    let mut join_set = tokio::task::JoinSet::new();
    for (idx, route) in routes.iter().cloned().enumerate() {
        let headers = headers.clone();
        let cancel = cancel.clone();
        join_set.spawn(async move {
            let res = probe_url(&route.client, &route.url, &headers, &cancel).await;
            (idx, route.label, res)
        });
    }

    let mut errors = Vec::new();
    while let Some(joined) = join_set.join_next().await {
        match joined {
            Ok((idx, _label, Ok(probe))) => {
                join_set.abort_all();
                return Ok((idx, probe));
            }
            Ok((_idx, _label, Err(SwiftPullError::Cancelled))) => {
                join_set.abort_all();
                return Err(SwiftPullError::Cancelled);
            }
            Ok((_idx, label, Err(e))) => {
                errors.push(format!("{label}: {e}"));
            }
            Err(e) => errors.push(format!("probe task error: {e}")),
        }
    }

    Err(SwiftPullError::Network(format!(
        "all routes failed: {}",
        errors.join(" | ")
    )))
}

pub struct ProbeResult {
    pub total_bytes: Option<u64>,
    pub range_supported: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub filename: Option<String>,
}

pub fn build_http_client(proxy_url: Option<&str>) -> AppResult<Client> {
    build_client_inner(proxy_url, false, None)
}

pub fn build_range_http_client(proxy_url: Option<&str>) -> AppResult<Client> {
    build_client_inner(proxy_url, true, None)
}

pub fn build_range_http_client_with_bind(
    proxy_url: Option<&str>,
    bind_ip: Option<&str>,
) -> AppResult<Client> {
    build_client_inner(proxy_url, true, bind_ip)
}

fn build_client_inner(
    proxy_url: Option<&str>,
    http1_only: bool,
    bind_ip: Option<&str>,
) -> AppResult<Client> {
    let mut builder = Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::limited(10))
        .pool_max_idle_per_host(core_model::MAX_THREADS as usize);
    if http1_only {
        // Force HTTP/1.1 so concurrent Range workers open independent TCP sockets
        // instead of multiplexing onto a single HTTP/2 connection.
        builder = builder.http1_only();
    }
    if let Some(ip_str) = bind_ip.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
            builder = builder.local_address(ip);
        }
    }
    if let Some(p) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let proxy = Proxy::all(p).map_err(|e| SwiftPullError::InvalidInput(e.to_string()))?;
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|e| SwiftPullError::Network(e.to_string()))
}

pub fn build_header_map(headers: &HashMap<String, String>) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (k, v) in headers {
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.trim().as_bytes()),
            HeaderValue::from_str(v.trim()),
        ) {
            map.insert(name, val);
        }
    }
    map
}

pub async fn probe_url(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
    cancel: &CancellationToken,
) -> AppResult<ProbeResult> {
    let head_attempt = tokio::select! {
        _ = cancel.cancelled() => return Err(SwiftPullError::Cancelled),
        r = tokio::time::timeout(
            Duration::from_secs(8),
            client.head(url).headers(headers.clone()).send(),
        ) => r.ok(),
    };

    if let Some(Ok(resp)) = head_attempt {
        if resp.status().is_success() {
            let total_bytes = resp
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
            let range_supported = resp
                .headers()
                .get(ACCEPT_RANGES)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.eq_ignore_ascii_case("bytes"))
                .unwrap_or(false);
            let etag = resp
                .headers()
                .get(ETAG)
                .and_then(|v| v.to_str().ok())
                .map(ToOwned::to_owned);
            let last_modified = resp
                .headers()
                .get(LAST_MODIFIED)
                .and_then(|v| v.to_str().ok())
                .map(ToOwned::to_owned);
            let filename = resp
                .headers()
                .get(CONTENT_DISPOSITION)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_disposition_filename);

            if total_bytes.is_some() && range_supported {
                return Ok(ProbeResult {
                    total_bytes,
                    range_supported,
                    etag,
                    last_modified,
                    filename,
                });
            }
        }
    }

    // Fallback: GET with Range: bytes=0-0
    let mut range_headers = headers.clone();
    range_headers.insert(RANGE, HeaderValue::from_static("bytes=0-0"));
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(SwiftPullError::Cancelled),
        r = tokio::time::timeout(
            Duration::from_secs(8),
            client.get(url).headers(range_headers).send(),
        ) => {
            r.map_err(|_| SwiftPullError::Network("probe timeout (8s)".to_string()))?
                .map_err(|e| SwiftPullError::Network(e.to_string()))?
        }
    };

    if !resp.status().is_success() {
        return Err(SwiftPullError::Network(format!(
            "probe failed with HTTP {}",
            resp.status()
        )));
    }

    let status = resp.status();
    let etag = resp
        .headers()
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let last_modified = resp
        .headers()
        .get(LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let filename = resp
        .headers()
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_disposition_filename);

    if status == StatusCode::PARTIAL_CONTENT {
        let total_bytes = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_total);
        return Ok(ProbeResult {
            total_bytes,
            range_supported: true,
            etag,
            last_modified,
            filename,
        });
    }

    let total_bytes = resp
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());
    Ok(ProbeResult {
        total_bytes,
        range_supported: false,
        etag,
        last_modified,
        filename,
    })
}

fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let slash = header_val.rfind('/')?;
    let total_str = header_val[slash + 1..].trim();
    if total_str == "*" {
        return None;
    }
    total_str.parse::<u64>().ok()
}

pub fn parse_content_disposition_filename(header_val: &str) -> Option<String> {
    for part in header_val.split(';') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("filename*=") {
            let value = rest.trim().trim_matches('"');
            let encoded = value
                .split_once("''")
                .map(|(_, e)| e)
                .unwrap_or(value);
            let decoded = percent_decode(encoded);
            let clean = sanitize_filename(&decoded);
            if !clean.is_empty() {
                return Some(clean);
            }
        }
    }
    for part in header_val.split(';') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("filename=") {
            let clean = sanitize_filename(rest.trim().trim_matches('"'));
            if !clean.is_empty() {
                return Some(clean);
            }
        }
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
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

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn choose_chunk_size(total_bytes: u64, threads: u8) -> u64 {
    let t = (threads as u64).max(1);
    if total_bytes < 64 * 1024 {
        total_bytes
    } else if total_bytes <= 8 * 1024 * 1024 {
        (total_bytes / t).max(64 * 1024)
    } else {
        (total_bytes / (t * 2)).clamp(1024 * 1024, 8 * 1024 * 1024)
    }
}

fn build_initial_segments(total_bytes: u64, chunk_size: u64) -> Vec<SegmentState> {
    let mut out = Vec::new();
    let mut start = 0u64;
    let mut index = 0u32;
    while start < total_bytes {
        let end = (start + chunk_size - 1).min(total_bytes - 1);
        out.push(SegmentState {
            index,
            start,
            end,
            downloaded: 0,
            status: SegmentStatus::Pending,
        });
        start = end + 1;
        index += 1;
    }
    out
}

fn verify_file(
    path: &Path,
    expected_size: Option<u64>,
    expected_hash: Option<&HashSpec>,
) -> AppResult<()> {
    let meta = fs::metadata(path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
    if let Some(size) = expected_size {
        if meta.len() != size {
            return Err(SwiftPullError::Io(format!(
                "size mismatch: expected {size}, got {}",
                meta.len()
            )));
        }
    }
    let Some(spec) = expected_hash else {
        return Ok(());
    };
    let mut file = File::open(path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
    let mut buf = vec![0u8; 4 * 1024 * 1024];
    match spec {
        HashSpec::Sha256(expected) => {
            let mut hasher = Sha256::new();
            loop {
                let n = file.read(&mut buf).map_err(|e| SwiftPullError::Io(e.to_string()))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
            let actual = hex::encode(hasher.finalize());
            let exp_norm = expected.trim().to_ascii_lowercase();
            if actual != exp_norm {
                return Err(SwiftPullError::HashMismatch {
                    expected: exp_norm,
                    actual,
                });
            }
        }
        HashSpec::Sha512Base64(expected) => {
            let mut hasher = Sha512::new();
            loop {
                let n = file.read(&mut buf).map_err(|e| SwiftPullError::Io(e.to_string()))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
            let actual = base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
            let exp_norm = expected.trim();
            if actual != exp_norm {
                return Err(SwiftPullError::HashMismatch {
                    expected: exp_norm.to_string(),
                    actual,
                });
            }
        }
    }
    Ok(())
}

fn move_file_cross_volume(src: &Path, dst: &Path) -> AppResult<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| SwiftPullError::Io(e.to_string()))?;
    }
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(src, dst).map_err(|e| SwiftPullError::Io(e.to_string()))?;
            let _ = fs::remove_file(src);
            Ok(())
        }
    }
}

pub fn compute_local_file_sha256(path: &Path) -> AppResult<String> {
    let mut file = File::open(path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
    let mut buf = vec![0u8; 4 * 1024 * 1024];
    let mut hasher = Sha256::new();
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| SwiftPullError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn deduplicate_path(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for i in 1..10000 {
        let candidate = parent.join(format!("{stem} ({i}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::extract::State;
    use axum::http::{HeaderMap as AxumHeaders, StatusCode as AxumStatus};
    use axum::response::Response;
    use axum::routing::get;
    use core_model::DownloadRequest;
    use std::sync::atomic::AtomicBool;
    use tokio::net::TcpListener;

    #[derive(Clone)]
    struct MockState {
        data: Arc<Vec<u8>>,
        require_auth: bool,
        allow_range: bool,
        range_hits: Arc<AtomicUsize>,
    }

    async fn serve_file(State(st): State<MockState>, headers: AxumHeaders) -> Response {
        if st.require_auth {
            let cookie = headers.get("cookie").and_then(|v| v.to_str().ok()).unwrap_or("");
            let referer = headers.get("referer").and_then(|v| v.to_str().ok()).unwrap_or("");
            let ua = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("");
            if !cookie.contains("session=ok") || !referer.contains("pan.quark.cn") || !ua.contains("SwiftPullTest") {
                return Response::builder()
                    .status(AxumStatus::FORBIDDEN)
                    .body(Body::from("missing headers"))
                    .unwrap();
            }
        }
        let total = st.data.len();
        if st.allow_range {
            if let Some(range_val) = headers.get("range").and_then(|v| v.to_str().ok()) {
                if let Some(spec) = range_val.strip_prefix("bytes=") {
                    let parts: Vec<&str> = spec.split('-').collect();
                    if parts.len() == 2 {
                        let start = parts[0].parse::<usize>().unwrap_or(0);
                        let end = if parts[1].is_empty() {
                            total - 1
                        } else {
                            parts[1].parse::<usize>().unwrap_or(total - 1).min(total - 1)
                        };
                        if start <= end && end < total {
                            st.range_hits.fetch_add(1, Ordering::Relaxed);
                            let slice = st.data[start..=end].to_vec();
                            return Response::builder()
                                .status(AxumStatus::PARTIAL_CONTENT)
                                .header("accept-ranges", "bytes")
                                .header("content-range", format!("bytes {start}-{end}/{total}"))
                                .header("content-length", slice.len().to_string())
                                .header("etag", "\"mock-etag-1\"")
                                .body(Body::from(slice))
                                .unwrap();
                        }
                    }
                }
            }
        }
        Response::builder()
            .status(AxumStatus::OK)
            .header("content-length", total.to_string())
            .header(
                "accept-ranges",
                if st.allow_range { "bytes" } else { "none" },
            )
            .header("etag", "\"mock-etag-1\"")
            .body(Body::from((*st.data).clone()))
            .unwrap()
    }

    async fn spawn_mock_server(state: MockState) -> String {
        let app = Router::new()
            .route("/file.bin", get(serve_file).head(serve_file))
            .with_state(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}/file.bin")
    }

    async fn wait_for_status(storage: &Storage, id: &TaskId, target: TaskStatus) -> DownloadTask {
        for _ in 0..200 {
            if let Some(t) = storage.get_task(id).unwrap() {
                if t.status == target {
                    return t;
                }
                if t.status == TaskStatus::Failed && target != TaskStatus::Failed {
                    panic!("task failed unexpectedly: {:?}", t.error);
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("timeout waiting for task status {target:?}");
    }

    fn make_payload(len: usize) -> Vec<u8> {
        (0..len).map(|i| ((i * 31 + 17) % 256) as u8).collect()
    }

    #[tokio::test]
    async fn multithreaded_range_download_with_headers_and_sha256() {
        let payload = Arc::new(make_payload(1024 * 1024 + 333));
        let expected_sha = hex::encode(Sha256::digest(&*payload));
        let hits = Arc::new(AtomicUsize::new(0));
        let url = spawn_mock_server(MockState {
            data: payload.clone(),
            require_auth: true,
            allow_range: true,
            range_hits: hits.clone(),
        })
        .await;

        let dir = std::env::temp_dir().join(format!("swp_test_mt_{}", core_model::new_task_id()));
        fs::create_dir_all(&dir).unwrap();
        let storage = Storage::open_in_memory().unwrap();
        let engine = NativeEngine::new(storage.clone(), Arc::new(|_| {}));

        let mut req = DownloadRequest::new(url, dir.clone());
        req.filename = Some("verified.bin".into());
        req.threads = 8;
        req.headers.insert("Cookie".into(), "session=ok".into());
        req.headers.insert("Referer".into(), "https://pan.quark.cn/".into());
        req.headers.insert("User-Agent".into(), "SwiftPullTest/1.0".into());
        req.expected_hash = Some(HashSpec::Sha256(expected_sha));

        let task = DownloadTask::from_request("t-mt".into(), req);
        storage.upsert_task(&task).unwrap();
        engine.start_or_resume(task).unwrap();

        let done = wait_for_status(&storage, &"t-mt".to_string(), TaskStatus::Completed).await;
        assert_eq!(done.downloaded_bytes, payload.len() as u64);
        assert!(hits.load(Ordering::Relaxed) >= 4);
        let written = fs::read(dir.join("verified.bin")).unwrap();
        assert_eq!(written, *payload);
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn non_range_fallback_downloads_cleanly() {
        let payload = Arc::new(make_payload(120_000));
        let url = spawn_mock_server(MockState {
            data: payload.clone(),
            require_auth: false,
            allow_range: false,
            range_hits: Arc::new(AtomicUsize::new(0)),
        })
        .await;

        let dir = std::env::temp_dir().join(format!("swp_test_nr_{}", core_model::new_task_id()));
        fs::create_dir_all(&dir).unwrap();
        let storage = Storage::open_in_memory().unwrap();
        let engine = NativeEngine::new(storage.clone(), Arc::new(|_| {}));

        let mut req = DownloadRequest::new(url, dir.clone());
        req.filename = Some("single.bin".into());
        req.threads = 4;
        let task = DownloadTask::from_request("t-nr".into(), req);
        storage.upsert_task(&task).unwrap();
        engine.start_or_resume(task).unwrap();

        let done = wait_for_status(&storage, &"t-nr".to_string(), TaskStatus::Completed).await;
        assert!(!done.range_supported);
        assert_eq!(fs::read(dir.join("single.bin")).unwrap(), *payload);
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn dual_mirror_download_and_resume_segments() {
        let payload = Arc::new(make_payload(768 * 1024));
        let url1 = spawn_mock_server(MockState {
            data: payload.clone(),
            require_auth: false,
            allow_range: true,
            range_hits: Arc::new(AtomicUsize::new(0)),
        })
        .await;
        let url2 = spawn_mock_server(MockState {
            data: payload.clone(),
            require_auth: false,
            allow_range: true,
            range_hits: Arc::new(AtomicUsize::new(0)),
        })
        .await;

        let dir = std::env::temp_dir().join(format!("swp_test_res_{}", core_model::new_task_id()));
        fs::create_dir_all(&dir).unwrap();
        let storage = Storage::open_in_memory().unwrap();
        let engine = NativeEngine::new(storage.clone(), Arc::new(|_| {}));

        let mut req = DownloadRequest::new(url1, dir.clone());
        req.mirror_urls = vec![url2];
        req.filename = Some("resume.bin".into());
        req.threads = 4;
        let mut task = DownloadTask::from_request("t-res".into(), req);
        // Simulate partial prior download (first half already persisted in .swp)
        let part_path = task.part_path();
        let half = payload.len() / 2;
        let f = File::create(&part_path).unwrap();
        f.set_len(payload.len() as u64).unwrap();
        write_at_offset(&f, &payload[..half], 0).unwrap();
        drop(f);
        task.total_bytes = Some(payload.len() as u64);
        task.downloaded_bytes = half as u64;
        task.range_supported = true;
        task.etag = Some("\"mock-etag-1\"".into());
        task.status = TaskStatus::Paused;
        task.segments = vec![
            SegmentState {
                index: 0,
                start: 0,
                end: (half - 1) as u64,
                downloaded: half as u64,
                status: SegmentStatus::Done,
            },
            SegmentState {
                index: 1,
                start: half as u64,
                end: (payload.len() - 1) as u64,
                downloaded: 0,
                status: SegmentStatus::Pending,
            },
        ];
        storage.upsert_task(&task).unwrap();
        storage.replace_segments(&task.id, &task.segments).unwrap();

        engine.start_or_resume(task).unwrap();
        let done = wait_for_status(&storage, &"t-res".to_string(), TaskStatus::Completed).await;
        assert_eq!(done.downloaded_bytes, payload.len() as u64);
        assert_eq!(fs::read(dir.join("resume.bin")).unwrap(), *payload);
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn probe_falls_back_to_fast_mirror_when_primary_stalls() {
        let payload = Arc::new(make_payload(256 * 1024));
        let fast_url = spawn_mock_server(MockState {
            data: payload.clone(),
            require_auth: false,
            allow_range: true,
            range_hits: Arc::new(AtomicUsize::new(0)),
        })
        .await;

        let stall_app = Router::new().route(
            "/stall.bin",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(30)).await;
                "too late"
            })
            .head(|| async {
                tokio::time::sleep(Duration::from_secs(30)).await;
                "too late"
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stall_addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, stall_app).await;
        });
        let stall_url = format!("http://{stall_addr}/stall.bin");

        let dir = std::env::temp_dir().join(format!("swp_test_stall_{}", core_model::new_task_id()));
        fs::create_dir_all(&dir).unwrap();
        let storage = Storage::open_in_memory().unwrap();
        let engine = NativeEngine::new(storage.clone(), Arc::new(|_| {}));

        let mut req = DownloadRequest::new(stall_url, dir.clone());
        req.mirror_urls = vec![fast_url];
        req.filename = Some("fast_fallback.bin".into());
        req.threads = 4;
        let task = DownloadTask::from_request("t-stall".into(), req);
        storage.upsert_task(&task).unwrap();

        let started = Instant::now();
        engine.start_or_resume(task).unwrap();
        let done = wait_for_status(&storage, &"t-stall".to_string(), TaskStatus::Completed).await;
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "fallback took too long: {:?}",
            started.elapsed()
        );
        assert_eq!(done.downloaded_bytes, payload.len() as u64);
        assert_eq!(fs::read(dir.join("fast_fallback.bin")).unwrap(), *payload);
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn rate_limit_429_triggers_adaptive_backoff_and_completes() {
        let payload = Arc::new(make_payload(512 * 1024));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let rl_hits = Arc::new(AtomicUsize::new(0));

        #[derive(Clone)]
        struct RateLimitState {
            data: Arc<Vec<u8>>,
            in_flight: Arc<AtomicUsize>,
            rl_hits: Arc<AtomicUsize>,
        }

        async fn serve_limited(State(st): State<RateLimitState>, headers: AxumHeaders) -> Response {
            let total = st.data.len();
            let Some(range_val) = headers.get("range").and_then(|v| v.to_str().ok()) else {
                return Response::builder()
                    .status(AxumStatus::OK)
                    .header("accept-ranges", "bytes")
                    .header("content-length", total.to_string())
                    .header("etag", "\"rl-etag-1\"")
                    .body(Body::from((*st.data).clone()))
                    .unwrap();
            };

            let cur = st.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            if cur > 4 {
                st.in_flight.fetch_sub(1, Ordering::SeqCst);
                st.rl_hits.fetch_add(1, Ordering::SeqCst);
                return Response::builder()
                    .status(AxumStatus::TOO_MANY_REQUESTS)
                    .header("retry-after", "0")
                    .body(Body::from("rate limited"))
                    .unwrap();
            }

            tokio::time::sleep(Duration::from_millis(25)).await;
            let resp = if let Some(spec) = range_val.strip_prefix("bytes=") {
                let parts: Vec<&str> = spec.split('-').collect();
                if parts.len() == 2 {
                    let start = parts[0].parse::<usize>().unwrap_or(0);
                    let end = if parts[1].is_empty() {
                        total - 1
                    } else {
                        parts[1].parse::<usize>().unwrap_or(total - 1).min(total - 1)
                    };
                    if start <= end && end < total {
                        let slice = st.data[start..=end].to_vec();
                        Response::builder()
                            .status(AxumStatus::PARTIAL_CONTENT)
                            .header("accept-ranges", "bytes")
                            .header("content-range", format!("bytes {start}-{end}/{total}"))
                            .header("content-length", slice.len().to_string())
                            .header("etag", "\"rl-etag-1\"")
                            .body(Body::from(slice))
                            .unwrap()
                    } else {
                        Response::builder()
                            .status(AxumStatus::RANGE_NOT_SATISFIABLE)
                            .body(Body::empty())
                            .unwrap()
                    }
                } else {
                    Response::builder()
                        .status(AxumStatus::BAD_REQUEST)
                        .body(Body::empty())
                        .unwrap()
                }
            } else {
                Response::builder()
                    .status(AxumStatus::OK)
                    .header("content-length", total.to_string())
                    .body(Body::from((*st.data).clone()))
                    .unwrap()
            };
            st.in_flight.fetch_sub(1, Ordering::SeqCst);
            resp
        }

        let app = Router::new()
            .route("/limited.bin", get(serve_limited).head(serve_limited))
            .with_state(RateLimitState {
                data: payload.clone(),
                in_flight,
                rl_hits: rl_hits.clone(),
            });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let url = format!("http://{addr}/limited.bin");

        let dir = std::env::temp_dir().join(format!("swp_test_rl_{}", core_model::new_task_id()));
        fs::create_dir_all(&dir).unwrap();
        let storage = Storage::open_in_memory().unwrap();
        let engine = NativeEngine::new(storage.clone(), Arc::new(|_| {}));

        let mut req = DownloadRequest::new(url, dir.clone());
        req.filename = Some("limited.bin".into());
        req.threads = 16;
        let task = DownloadTask::from_request("t-rl".into(), req);
        storage.upsert_task(&task).unwrap();
        engine.start_or_resume(task).unwrap();

        let done = wait_for_status(&storage, &"t-rl".to_string(), TaskStatus::Completed).await;
        assert_eq!(done.downloaded_bytes, payload.len() as u64);
        assert!(
            rl_hits.load(Ordering::SeqCst) > 0,
            "expected server 429 hits to exercise AIMD backoff"
        );
        assert_eq!(fs::read(dir.join("limited.bin")).unwrap(), *payload);
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn hot_reload_adapts_running_task_to_new_threads_without_losing_progress() {
        let payload = Arc::new(make_payload(1024 * 1024));

        #[derive(Clone)]
        struct SlowRangeState {
            data: Arc<Vec<u8>>,
        }

        async fn serve_slow(State(st): State<SlowRangeState>, headers: AxumHeaders) -> Response {
            let total = st.data.len();
            if let Some(range_val) = headers.get("range").and_then(|v| v.to_str().ok()) {
                tokio::time::sleep(Duration::from_millis(25)).await;
                if let Some(spec) = range_val.strip_prefix("bytes=") {
                    let parts: Vec<&str> = spec.split('-').collect();
                    if parts.len() == 2 {
                        let start = parts[0].parse::<usize>().unwrap_or(0);
                        let end = if parts[1].is_empty() {
                            total - 1
                        } else {
                            parts[1].parse::<usize>().unwrap_or(total - 1).min(total - 1)
                        };
                        if start <= end && end < total {
                            let slice = st.data[start..=end].to_vec();
                            return Response::builder()
                                .status(AxumStatus::PARTIAL_CONTENT)
                                .header("accept-ranges", "bytes")
                                .header("content-range", format!("bytes {start}-{end}/{total}"))
                                .header("content-length", slice.len().to_string())
                                .header("etag", "\"reload-etag-1\"")
                                .body(Body::from(slice))
                                .unwrap();
                        }
                    }
                }
            }
            Response::builder()
                .status(AxumStatus::OK)
                .header("accept-ranges", "bytes")
                .header("content-length", total.to_string())
                .header("etag", "\"reload-etag-1\"")
                .body(Body::from((*st.data).clone()))
                .unwrap()
        }

        let app = Router::new()
            .route("/reload.bin", get(serve_slow).head(serve_slow))
            .with_state(SlowRangeState {
                data: payload.clone(),
            });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let url = format!("http://{addr}/reload.bin");

        let dir = std::env::temp_dir().join(format!("swp_test_reload_{}", core_model::new_task_id()));
        fs::create_dir_all(&dir).unwrap();
        let storage = Storage::open_in_memory().unwrap();
        let engine = NativeEngine::new(storage.clone(), Arc::new(|_| {}));

        let mut req = DownloadRequest::new(url, dir.clone());
        req.filename = Some("reload.bin".into());
        req.threads = 4;
        let task = DownloadTask::from_request("t-reload".into(), req);
        storage.upsert_task(&task).unwrap();
        engine.start_or_resume(task).unwrap();

        let mut saw_progress = false;
        for _ in 0..80 {
            if let Some(t) = storage.get_task(&"t-reload".to_string()).unwrap() {
                if t.status == TaskStatus::Downloading && t.downloaded_bytes > 0 {
                    saw_progress = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let _ = saw_progress;

        engine
            .reload_task(&"t-reload".to_string(), 16, None, None)
            .await
            .unwrap();

        let done = wait_for_status(&storage, &"t-reload".to_string(), TaskStatus::Completed).await;
        assert_eq!(done.threads, 16);
        assert_eq!(done.downloaded_bytes, payload.len() as u64);
        assert_eq!(fs::read(dir.join("reload.bin")).unwrap(), *payload);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn domestic_host_bypasses_auto_proxy() {
        assert!(is_domestic_direct_host("https://dl-pc-zb.pds.quark.cn/1/abc.zip?token=1"));
        assert!(is_domestic_direct_host("https://d.pcs.baidu.com/file/xyz"));
        assert!(is_domestic_direct_host("https://www.123pan.com/s/test"));
        assert!(is_domestic_direct_host("https://wwi.lanzoux.com/abc"));
        assert!(!is_domestic_direct_host("https://github.com/stablyai/orca/releases/download/v1.0/a.exe"));
    }

    #[test]
    fn content_disposition_parsing() {
        assert_eq!(
            parse_content_disposition_filename("attachment; filename*=UTF-8''%E6%B5%8B%E8%AF%95.zip"),
            Some("测试.zip".to_string())
        );
        assert_eq!(
            parse_content_disposition_filename("attachment; filename=\"orca-setup.exe\""),
            Some("orca-setup.exe".to_string())
        );
        let _ = AtomicBool::new(false);
    }
}
