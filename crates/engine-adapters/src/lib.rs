pub mod media;
pub mod sidecar;
pub use sidecar::{ManagedEngineKind, SidecarManager};

use base64::Engine as _;
use chrono::Utc;
use core_model::{
    AppConfig, AppResult, BackendHealth, BackendKind, BtFileItem, BtPeerInfo, DownloadRequest,
    GopeedEndpointConfig, IdmConfig, RpcEndpointConfig, SwiftPullError, TaskStatus,
    extract_magnet_info_hash, is_magnet_url, is_metalink_target, is_torrent_target,
};
use reqwest::Client;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct DispatchResult {
    pub backend: BackendKind,
    pub external_gid: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ExternalTaskProgress {
    pub status: TaskStatus,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub active_threads: u8,
    pub error: Option<String>,
    pub followed_by: Option<String>,
    pub bittorrent_name: Option<String>,
    pub is_metadata: bool,
    pub num_seeders: u32,
}

fn http_client() -> AppResult<Client> {
    Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| SwiftPullError::Network(e.to_string()))
}

#[derive(Clone)]
pub struct Aria2Adapter {
    backend: BackendKind,
    endpoint: RpcEndpointConfig,
}

impl Aria2Adapter {
    pub fn aria2(endpoint: RpcEndpointConfig) -> Self {
        Self {
            backend: BackendKind::Aria2,
            endpoint,
        }
    }

    pub fn motrix(endpoint: RpcEndpointConfig) -> Self {
        Self {
            backend: BackendKind::Motrix,
            endpoint,
        }
    }

    fn token_param(&self) -> Option<Value> {
        let s = self.endpoint.secret.trim();
        if s.is_empty() {
            None
        } else {
            Some(Value::String(format!("token:{s}")))
        }
    }

    pub async fn call_rpc(&self, method: &str, mut params: Vec<Value>) -> AppResult<Value> {
        if let Some(tok) = self.token_param() {
            params.insert(0, tok);
        }
        let body = json!({
            "jsonrpc": "2.0",
            "id": format!("swiftpull-{}", Utc::now().timestamp_millis()),
            "method": method,
            "params": params,
        });
        let client = http_client()?;
        let resp = client
            .post(&self.endpoint.url)
            .json(&body)
            .send()
            .await
            .map_err(|e| SwiftPullError::Backend {
                backend: self.backend.label().to_string(),
                message: e.to_string(),
            })?;
        let val: Value = resp.json().await.map_err(|e| SwiftPullError::Backend {
            backend: self.backend.label().to_string(),
            message: e.to_string(),
        })?;
        if let Some(err) = val.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown rpc error");
            return Err(SwiftPullError::Backend {
                backend: self.backend.label().to_string(),
                message: msg.to_string(),
            });
        }
        Ok(val.get("result").cloned().unwrap_or(Value::Null))
    }

    pub async fn health(&self) -> BackendHealth {
        match self.call_rpc("aria2.getVersion", vec![]).await {
            Ok(res) => {
                let version = res
                    .get("version")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                BackendHealth {
                    backend: self.backend,
                    online: true,
                    version: version.clone(),
                    message: format!(
                        "在线 ({})",
                        version.unwrap_or_else(|| "unknown".to_string())
                    ),
                    checked_at: Utc::now(),
                }
            }
            Err(e) => BackendHealth {
                backend: self.backend,
                online: false,
                version: None,
                message: e.to_string(),
                checked_at: Utc::now(),
            },
        }
    }

    pub async fn dispatch(&self, req: &DownloadRequest) -> AppResult<DispatchResult> {
        let mut opts = serde_json::Map::new();
        opts.insert(
            "dir".to_string(),
            Value::String(req.save_dir.to_string_lossy().into_owned()),
        );
        let is_bt_or_meta = is_magnet_url(&req.url)
            || is_torrent_target(&req.url)
            || is_metalink_target(&req.url);
        if !is_bt_or_meta {
            if let Some(name) = req.filename.as_deref().filter(|s| !s.trim().is_empty()) {
                opts.insert("out".to_string(), Value::String(name.to_string()));
            }
        }
        opts.insert(
            "split".to_string(),
            Value::String(req.threads.clamp(1, core_model::MAX_THREADS).to_string()),
        );
        opts.insert(
            "max-connection-per-server".to_string(),
            Value::String("16".to_string()),
        );
        opts.insert("allow-overwrite".to_string(), Value::String("true".to_string()));
        if !req.headers.is_empty() {
            let header_lines: Vec<Value> = req
                .headers
                .iter()
                .map(|(k, v)| Value::String(format!("{k}: {v}")))
                .collect();
            opts.insert("header".to_string(), Value::Array(header_lines));
        }
        let has_proxy = req
            .proxy
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_some();
        if let Some(proxy) = req.proxy.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            opts.insert("all-proxy".to_string(), Value::String(proxy.to_string()));
        }

        if is_magnet_url(&req.url) {
            if let Some(info_hash) = extract_magnet_info_hash(&req.url) {
                self.purge_matching_info_hash(&info_hash).await;
            }
            opts.insert(
                "bt-tracker".to_string(),
                Value::String(sidecar::DEFAULT_BT_TRACKERS.to_string()),
            );
        }

        let res = if let Some(local_path) = resolve_local_file_path(&req.url) {
            if is_torrent_target(&req.url) {
                let raw = fs::read(&local_path).map_err(|e| {
                    SwiftPullError::Io(format!("读取种子文件失败 ({}): {e}", local_path.display()))
                })?;
                let b64 = base64::engine::general_purpose::STANDARD.encode(raw);
                let first_try = self
                    .call_rpc(
                        "aria2.addTorrent",
                        vec![Value::String(b64.clone()), json!([]), Value::Object(opts.clone())],
                    )
                    .await;
                match first_try {
                    Ok(v) => v,
                    Err(e) => {
                        let msg = e.to_string();
                        if msg.to_ascii_lowercase().contains("already registered") {
                            if let Some(hash) = extract_40_hex_hash(&msg) {
                                self.purge_matching_info_hash(&hash).await;
                                self.call_rpc(
                                    "aria2.addTorrent",
                                    vec![Value::String(b64), json!([]), Value::Object(opts)],
                                )
                                .await?
                            } else {
                                return Err(e);
                            }
                        } else {
                            return Err(e);
                        }
                    }
                }
            } else if is_metalink_target(&req.url) {
                let raw = fs::read(&local_path).map_err(|e| {
                    SwiftPullError::Io(format!(
                        "读取 Metalink 文件失败 ({}): {e}",
                        local_path.display()
                    ))
                })?;
                let b64 = base64::engine::general_purpose::STANDARD.encode(raw);
                self.call_rpc("aria2.addMetalink", vec![Value::String(b64), Value::Object(opts)])
                    .await?
            } else {
                let mut uris = vec![req.url.clone()];
                if !has_proxy {
                    for m in &req.mirror_urls {
                        let t = m.trim();
                        if !t.is_empty() && !uris.iter().any(|u| u == t) {
                            uris.push(t.to_string());
                        }
                    }
                }
                self.call_rpc("aria2.addUri", vec![json!(uris), Value::Object(opts)])
                    .await?
            }
        } else {
            let mut uris = vec![req.url.clone()];
            if !has_proxy {
                for m in &req.mirror_urls {
                    let t = m.trim();
                    if !t.is_empty() && !uris.iter().any(|u| u == t) {
                        uris.push(t.to_string());
                    }
                }
            }
            self.call_rpc("aria2.addUri", vec![json!(uris), Value::Object(opts)])
                .await?
        };
        let gid = res
            .as_str()
            .or_else(|| res.as_array().and_then(|a| a.first()).and_then(Value::as_str))
            .ok_or_else(|| SwiftPullError::Backend {
                backend: self.backend.label().to_string(),
                message: format!("missing gid in response: {res}"),
            })?
            .to_string();
        Ok(DispatchResult {
            backend: self.backend,
            external_gid: gid.clone(),
            message: format!("已推送到 {} (GID: {gid})", self.backend.label()),
        })
    }

    pub async fn tell_status(&self, gid: &str) -> AppResult<ExternalTaskProgress> {
        let res = self.call_rpc("aria2.tellStatus", vec![json!(gid)]).await?;
        Ok(parse_aria2_status(&res))
    }

    pub async fn pause(&self, gid: &str) -> AppResult<()> {
        let _ = self.call_rpc("aria2.pause", vec![json!(gid)]).await?;
        Ok(())
    }

    pub async fn unpause(&self, gid: &str) -> AppResult<()> {
        let _ = self.call_rpc("aria2.unpause", vec![json!(gid)]).await?;
        Ok(())
    }

    pub async fn remove(&self, gid: &str) -> AppResult<()> {
        let _ = self.call_rpc("aria2.remove", vec![json!(gid)]).await?;
        Ok(())
    }

    pub async fn force_remove_and_purge(&self, gid: &str) {
        let _ = self.call_rpc("aria2.forceRemove", vec![json!(gid)]).await;
        let _ = self
            .call_rpc("aria2.removeDownloadResult", vec![json!(gid)])
            .await;
    }

    pub async fn purge_matching_info_hash(&self, info_hash: &str) {
        let target = info_hash.trim().to_ascii_lowercase();
        if target.is_empty() {
            return;
        }
        let keys = json!(["gid", "infoHash"]);
        let mut gids_to_purge = Vec::new();
        let queries = [
            ("aria2.tellActive", vec![keys.clone()]),
            ("aria2.tellWaiting", vec![json!(0), json!(100), keys.clone()]),
            ("aria2.tellStopped", vec![json!(0), json!(100), keys]),
        ];
        for (method, params) in queries {
            if let Ok(Value::Array(items)) = self.call_rpc(method, params).await {
                for item in items {
                    let matched = item
                        .get("infoHash")
                        .and_then(Value::as_str)
                        .is_some_and(|h| h.eq_ignore_ascii_case(&target));
                    if matched {
                        if let Some(gid) = item.get("gid").and_then(Value::as_str) {
                            gids_to_purge.push(gid.to_string());
                        }
                    }
                }
            }
        }
        for gid in gids_to_purge {
            self.force_remove_and_purge(&gid).await;
        }
    }

    pub async fn get_files(&self, gid: &str) -> AppResult<Vec<BtFileItem>> {
        let res = self.call_rpc("aria2.getFiles", vec![json!(gid)]).await?;
        let mut out = Vec::new();
        if let Some(arr) = res.as_array() {
            for item in arr {
                let index = item
                    .get("index")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let path = item
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let length = item
                    .get("length")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let completed_length = item
                    .get("completedLength")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let selected = item
                    .get("selected")
                    .and_then(Value::as_str)
                    .map(|s| s == "true")
                    .unwrap_or(true);
                out.push(BtFileItem {
                    index,
                    path,
                    length,
                    completed_length,
                    selected,
                });
            }
        }
        Ok(out)
    }

    pub async fn get_peers(&self, gid: &str) -> AppResult<Vec<BtPeerInfo>> {
        let res = self.call_rpc("aria2.getPeers", vec![json!(gid)]).await?;
        let mut out = Vec::new();
        if let Some(arr) = res.as_array() {
            for item in arr {
                let ip = item
                    .get("ip")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let port = item
                    .get("port")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let download_speed = item
                    .get("downloadSpeed")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let upload_speed = item
                    .get("uploadSpeed")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let seeder = item
                    .get("seeder")
                    .and_then(Value::as_str)
                    .map(|s| s == "true")
                    .unwrap_or(false);
                let peer_id = item
                    .get("peerId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                out.push(BtPeerInfo {
                    ip,
                    port,
                    download_speed,
                    upload_speed,
                    seeder,
                    peer_id,
                });
            }
        }
        Ok(out)
    }

    pub async fn change_option(
        &self,
        gid: &str,
        options: serde_json::Map<String, Value>,
    ) -> AppResult<()> {
        let _ = self
            .call_rpc("aria2.changeOption", vec![json!(gid), Value::Object(options)])
            .await?;
        Ok(())
    }

    pub async fn apply_global_trackers(&self, trackers: &[String]) -> AppResult<()> {
        if trackers.is_empty() {
            return Ok(());
        }
        let mut opts = serde_json::Map::new();
        opts.insert("bt-tracker".to_string(), Value::String(trackers.join(",")));
        let _ = self
            .call_rpc("aria2.changeGlobalOption", vec![Value::Object(opts)])
            .await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct GopeedAdapter {
    endpoint: GopeedEndpointConfig,
}

impl GopeedAdapter {
    pub fn new(endpoint: GopeedEndpointConfig) -> Self {
        Self { endpoint }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.endpoint.base_url.trim_end_matches('/'), path)
    }

    fn apply_auth(&self, rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let token = self.endpoint.token.trim();
        if token.is_empty() {
            rb
        } else {
            rb.header("X-Api-Token", token)
        }
    }

    pub async fn health(&self) -> BackendHealth {
        let client = match http_client() {
            Ok(c) => c,
            Err(e) => {
                return BackendHealth {
                    backend: BackendKind::Gopeed,
                    online: false,
                    version: None,
                    message: e.to_string(),
                    checked_at: Utc::now(),
                };
            }
        };
        match self.apply_auth(client.get(self.url("/api/v1/info"))).send().await {
            Ok(resp) if resp.status().is_success() => {
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                let version = body
                    .pointer("/data/version")
                    .and_then(Value::as_str)
                    .or_else(|| body.get("version").and_then(Value::as_str))
                    .map(ToOwned::to_owned);
                BackendHealth {
                    backend: BackendKind::Gopeed,
                    online: true,
                    version: version.clone(),
                    message: format!(
                        "在线 ({})",
                        version.unwrap_or_else(|| "Gopeed".to_string())
                    ),
                    checked_at: Utc::now(),
                }
            }
            Ok(resp) => BackendHealth {
                backend: BackendKind::Gopeed,
                online: false,
                version: None,
                message: format!("HTTP {}", resp.status()),
                checked_at: Utc::now(),
            },
            Err(e) => BackendHealth {
                backend: BackendKind::Gopeed,
                online: false,
                version: None,
                message: e.to_string(),
                checked_at: Utc::now(),
            },
        }
    }

    pub async fn dispatch(&self, req: &DownloadRequest) -> AppResult<DispatchResult> {
        let client = http_client()?;
        let is_bt =
            core_model::is_magnet_url(&req.url) || core_model::is_torrent_target(&req.url);
        let req_extra = if is_bt {
            let trackers: Vec<&str> = sidecar::DEFAULT_BT_TRACKERS.split(',').collect();
            json!({ "trackers": trackers })
        } else {
            json!({ "header": req.headers })
        };
        let opt_extra = if is_bt {
            json!({})
        } else {
            json!({
                "connections": req.threads.clamp(1, core_model::MAX_THREADS),
            })
        };
        let payload = json!({
            "req": {
                "url": req.url,
                "extra": req_extra,
            },
            "opt": {
                "name": req.filename.clone().unwrap_or_default(),
                "path": req.save_dir.to_string_lossy().into_owned(),
                "extra": opt_extra,
            }
        });
        let resp = self
            .apply_auth(client.post(self.url("/api/v1/tasks")).json(&payload))
            .send()
            .await
            .map_err(|e| SwiftPullError::Backend {
                backend: "Gopeed".to_string(),
                message: e.to_string(),
            })?;
        let val: Value = resp.json().await.map_err(|e| SwiftPullError::Backend {
            backend: "Gopeed".to_string(),
            message: e.to_string(),
        })?;
        let code = val.get("code").and_then(Value::as_i64).unwrap_or(-1);
        if code != 0 {
            let msg = val
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or("gopeed api error");
            return Err(SwiftPullError::Backend {
                backend: "Gopeed".to_string(),
                message: msg.to_string(),
            });
        }
        let id = val
            .get("data")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        Ok(DispatchResult {
            backend: BackendKind::Gopeed,
            external_gid: id.clone(),
            message: format!("已推送到 Gopeed (ID: {id})"),
        })
    }

    pub async fn get_task(&self, id: &str) -> AppResult<ExternalTaskProgress> {
        let client = http_client()?;
        let resp = self
            .apply_auth(client.get(self.url(&format!("/api/v1/tasks/{id}"))))
            .send()
            .await
            .map_err(|e| SwiftPullError::Backend {
                backend: "Gopeed".to_string(),
                message: e.to_string(),
            })?;
        let val: Value = resp.json().await.map_err(|e| SwiftPullError::Backend {
            backend: "Gopeed".to_string(),
            message: e.to_string(),
        })?;
        if val.get("code").and_then(Value::as_i64).unwrap_or(-1) != 0 {
            let msg = val
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or("gopeed get_task failed");
            return Err(SwiftPullError::Backend {
                backend: "Gopeed".to_string(),
                message: msg.to_string(),
            });
        }
        let data = val.get("data").unwrap_or(&Value::Null);
        Ok(parse_gopeed_task(data))
    }

    pub async fn pause(&self, id: &str) -> AppResult<()> {
        let client = http_client()?;
        let _ = self
            .apply_auth(client.put(self.url(&format!("/api/v1/tasks/{id}/pause"))))
            .send()
            .await
            .map_err(|e| SwiftPullError::Backend {
                backend: "Gopeed".to_string(),
                message: e.to_string(),
            })?;
        Ok(())
    }

    pub async fn unpause(&self, id: &str) -> AppResult<()> {
        let client = http_client()?;
        let _ = self
            .apply_auth(client.put(self.url(&format!("/api/v1/tasks/{id}/continue"))))
            .send()
            .await
            .map_err(|e| SwiftPullError::Backend {
                backend: "Gopeed".to_string(),
                message: e.to_string(),
            })?;
        Ok(())
    }

    pub async fn remove(&self, id: &str) -> AppResult<()> {
        let client = http_client()?;
        let _ = self
            .apply_auth(client.delete(self.url(&format!("/api/v1/tasks/{id}"))))
            .send()
            .await
            .map_err(|e| SwiftPullError::Backend {
                backend: "Gopeed".to_string(),
                message: e.to_string(),
            })?;
        Ok(())
    }
}

pub fn parse_gopeed_task(data: &Value) -> ExternalTaskProgress {
    let protocol = data.get("protocol").and_then(Value::as_str).unwrap_or("");
    let is_bt = protocol.eq_ignore_ascii_case("bt");
    let needs_prep = data
        .get("needsPreparation")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let status = match data.get("status").and_then(Value::as_str).unwrap_or("") {
        "running" => TaskStatus::Downloading,
        "ready" | "wait" => TaskStatus::Queued,
        "pause" => TaskStatus::Paused,
        "done" => TaskStatus::Completed,
        "error" => TaskStatus::Failed,
        _ => TaskStatus::Downloading,
    };
    let total_bytes = data
        .pointer("/meta/res/size")
        .and_then(Value::as_u64)
        .filter(|&n| n > 0)
        .or_else(|| {
            data.pointer("/meta/res/files")
                .and_then(Value::as_array)
                .map(|files| {
                    files
                        .iter()
                        .filter_map(|f| f.get("size").and_then(Value::as_u64))
                        .sum::<u64>()
                })
                .filter(|&sum| sum > 0)
        });
    let downloaded_bytes = data
        .pointer("/progress/downloaded")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let speed_bps = data
        .pointer("/progress/speed")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let is_metadata = is_bt && (needs_prep || total_bytes.is_none());
    let bittorrent_name = data
        .pointer("/meta/res/name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            data.get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| {
                    !s.is_empty()
                        && !(s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit()))
                })
                .map(ToOwned::to_owned)
        });
    let error = if status == TaskStatus::Failed {
        data.get("err")
            .or_else(|| data.get("error"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
    } else {
        None
    };
    ExternalTaskProgress {
        status,
        total_bytes,
        downloaded_bytes,
        speed_bps,
        active_threads: if is_bt {
            0
        } else if status == TaskStatus::Downloading {
            1
        } else {
            0
        },
        error,
        followed_by: None,
        bittorrent_name,
        is_metadata,
        num_seeders: 0,
    }
}

#[derive(Clone)]
pub struct IdmAdapter {
    cfg: IdmConfig,
}

impl IdmAdapter {
    pub fn new(cfg: IdmConfig) -> Self {
        Self { cfg }
    }

    pub fn locate_exe(&self) -> Option<PathBuf> {
        if let Some(p) = &self.cfg.exe_path {
            if p.exists() {
                return Some(p.clone());
            }
        }
        discover_idm_exe()
    }

    pub fn health(&self) -> BackendHealth {
        match self.locate_exe() {
            Some(path) => BackendHealth {
                backend: BackendKind::Idm,
                online: true,
                version: Some("已检测".to_string()),
                message: format!("已定位: {}", path.to_string_lossy()),
                checked_at: Utc::now(),
            },
            None => BackendHealth {
                backend: BackendKind::Idm,
                online: false,
                version: None,
                message: "未检测到 IDMan.exe（仍可导出 .ef2 文件）".to_string(),
                checked_at: Utc::now(),
            },
        }
    }

    pub fn build_ef2_content(req: &DownloadRequest) -> String {
        let mut lines = Vec::new();
        lines.push("<".to_string());
        lines.push(req.url.clone());
        for (k, v) in &req.headers {
            let lower = k.to_ascii_lowercase();
            match lower.as_str() {
                "cookie" => lines.push(format!("cookie: {v}")),
                "referer" => lines.push(format!("referer: {v}")),
                "user-agent" => lines.push(format!("User-Agent: {v}")),
                _ => lines.push(format!("{k}: {v}")),
            }
        }
        lines.push(">".to_string());
        let mut out = lines.join("\r\n");
        out.push_str("\r\n");
        out
    }

    pub fn export_ef2(&self, req: &DownloadRequest) -> AppResult<PathBuf> {
        let dir = self
            .cfg
            .ef2_export_dir
            .clone()
            .unwrap_or_else(|| req.save_dir.clone());
        fs::create_dir_all(&dir).map_err(|e| SwiftPullError::Io(e.to_string()))?;
        let base_name = req
            .filename
            .clone()
            .unwrap_or_else(|| "swiftpull_task".to_string());
        let ef2_path = dir.join(format!("{base_name}.ef2"));
        fs::write(&ef2_path, Self::build_ef2_content(req))
            .map_err(|e| SwiftPullError::Io(e.to_string()))?;
        Ok(ef2_path)
    }

    pub fn dispatch(&self, req: &DownloadRequest) -> AppResult<DispatchResult> {
        if self.cfg.prefer_ef2_with_headers && !req.headers.is_empty() {
            let ef2 = self.export_ef2(req)?;
            return Ok(DispatchResult {
                backend: BackendKind::Idm,
                external_gid: ef2.to_string_lossy().into_owned(),
                message: format!(
                    "任务含自定义请求头，已导出 IDM .ef2: {}",
                    ef2.to_string_lossy()
                ),
            });
        }
        let exe = self.locate_exe().ok_or_else(|| SwiftPullError::Backend {
            backend: "IDM".to_string(),
            message: "未找到 IDMan.exe，请在引擎设置中指定路径".to_string(),
        })?;
        let mut cmd = Command::new(&exe);
        cmd.arg("/d").arg(&req.url);
        cmd.arg("/p").arg(&req.save_dir);
        if let Some(name) = req.filename.as_deref().filter(|s| !s.trim().is_empty()) {
            cmd.arg("/f").arg(name);
        }
        cmd.arg("/n").arg("/a");
        cmd.spawn().map_err(|e| SwiftPullError::Backend {
            backend: "IDM".to_string(),
            message: e.to_string(),
        })?;
        Ok(DispatchResult {
            backend: BackendKind::Idm,
            external_gid: format!("idm-{}", Utc::now().timestamp_millis()),
            message: format!("已调用 IDMan.exe 添加队列任务: {}", exe.to_string_lossy()),
        })
    }
}

pub fn discover_idm_exe() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(key) = hkcu.open_subkey("Software\\DownloadManager") {
            if let Ok(val) = key.get_value::<String, _>("ExePath") {
                let p = PathBuf::from(val);
                if p.exists() {
                    return Some(p);
                }
            }
        }
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        for sub in [
            "SOFTWARE\\WOW6432Node\\Internet Download Manager",
            "SOFTWARE\\Internet Download Manager",
        ] {
            if let Ok(key) = hklm.open_subkey(sub) {
                if let Ok(val) = key.get_value::<String, _>("ExePath") {
                    let p = PathBuf::from(val);
                    if p.exists() {
                        return Some(p);
                    }
                }
            }
        }
    }
    for candidate in [
        r"C:\Program Files (x86)\Internet Download Manager\IDMan.exe",
        r"C:\Program Files\Internet Download Manager\IDMan.exe",
    ] {
        let p = Path::new(candidate);
        if p.exists() {
            return Some(p.to_path_buf());
        }
    }
    None
}

pub async fn dispatch_external(cfg: &AppConfig, req: &DownloadRequest) -> AppResult<DispatchResult> {
    match req.backend {
        BackendKind::Aria2 => Aria2Adapter::aria2(cfg.aria2.clone()).dispatch(req).await,
        BackendKind::Motrix => Aria2Adapter::motrix(cfg.motrix.clone()).dispatch(req).await,
        BackendKind::Gopeed => GopeedAdapter::new(cfg.gopeed.clone()).dispatch(req).await,
        BackendKind::Idm => IdmAdapter::new(cfg.idm.clone()).dispatch(req),
        BackendKind::Native => Err(SwiftPullError::InvalidInput(
            "Native backend is handled by engine-native".to_string(),
        )),
    }
}

pub fn resolve_local_file_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.to_ascii_lowercase().starts_with("file://") {
        let parsed = url::Url::parse(trimmed).ok()?;
        return parsed.to_file_path().ok();
    }
    let bytes = trimmed.as_bytes();
    let is_windows_abs =
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/');
    if is_windows_abs || trimmed.starts_with('/') || trimmed.starts_with("\\\\") {
        let p = PathBuf::from(trimmed);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn extract_40_hex_hash(text: &str) -> Option<String> {
    for tok in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        if tok.len() == 40 && tok.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(tok.to_ascii_lowercase());
        }
    }
    None
}

fn parse_u64_field(val: &Value, key: &str) -> u64 {
    val.get(key)
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        })
        .unwrap_or(0)
}

pub fn parse_aria2_status(val: &Value) -> ExternalTaskProgress {
    let status = match val.get("status").and_then(Value::as_str).unwrap_or("") {
        "active" => TaskStatus::Downloading,
        "waiting" => TaskStatus::Queued,
        "paused" | "removed" => TaskStatus::Paused,
        "complete" => TaskStatus::Completed,
        "error" => TaskStatus::Failed,
        _ => TaskStatus::Downloading,
    };
    let total_raw = parse_u64_field(val, "totalLength");
    let total_bytes = (total_raw > 0).then_some(total_raw);
    let downloaded_bytes = parse_u64_field(val, "completedLength");
    let speed_bps = parse_u64_field(val, "downloadSpeed");
    let active_threads = parse_u64_field(val, "connections").min(u8::MAX as u64) as u8;
    let error = if status == TaskStatus::Failed {
        val.get("errorMessage")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(ToOwned::to_owned)
    } else {
        None
    };
    let followed_by = val
        .get("followedBy")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned);
    let bittorrent_name = val
        .pointer("/bittorrent/info/name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned);
    let first_file_is_metadata = val
        .pointer("/files/0/path")
        .and_then(Value::as_str)
        .is_some_and(|p| p.starts_with("[METADATA]"));
    let is_metadata =
        first_file_is_metadata || (val.get("bittorrent").is_some() && total_bytes.is_none());
    let num_seeders = parse_u64_field(val, "numSeeders").min(u32::MAX as u64) as u32;
    ExternalTaskProgress {
        status,
        total_bytes,
        downloaded_bytes,
        speed_bps,
        active_threads,
        error,
        followed_by,
        bittorrent_name,
        is_metadata,
        num_seeders,
    }
}

pub async fn check_all_health(cfg: &AppConfig) -> Vec<BackendHealth> {
    let aria2 = Aria2Adapter::aria2(cfg.aria2.clone());
    let motrix = Aria2Adapter::motrix(cfg.motrix.clone());
    let gopeed = GopeedAdapter::new(cfg.gopeed.clone());
    let idm = IdmAdapter::new(cfg.idm.clone());

    let (h_aria2, h_motrix, h_gopeed) = tokio::join!(aria2.health(), motrix.health(), gopeed.health());
    let h_idm = idm.health();

    let h_native = BackendHealth {
        backend: BackendKind::Native,
        online: true,
        version: Some("0.1.0".to_string()),
        message: "内置动态分片多线程引擎就绪".to_string(),
        checked_at: Utc::now(),
    };

    vec![h_native, h_aria2, h_motrix, h_gopeed, h_idm]
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use parking_lot::Mutex;
    use std::sync::Arc;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn aria2_and_motrix_jsonrpc_dispatch_payload() {
        let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
        let cap_clone = captured.clone();
        let app = Router::new()
            .route(
                "/jsonrpc",
                post(move |Json(body): Json<Value>| {
                    let cap = cap_clone.clone();
                    async move {
                        let method = body.get("method").and_then(Value::as_str).unwrap_or("");
                        cap.lock().push(body.clone());
                        if method == "aria2.getVersion" {
                            Json(json!({"id":"1","jsonrpc":"2.0","result":{"version":"1.37.0"}}))
                        } else {
                            Json(json!({"id":"1","jsonrpc":"2.0","result":"gid-abc-123"}))
                        }
                    }
                }),
            );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let adapter = Aria2Adapter::aria2(RpcEndpointConfig {
            url: format!("http://{addr}/jsonrpc"),
            secret: "mysecret".into(),
            enabled: true,
            auto_start_managed: true,
        });
        let health = adapter.health().await;
        assert!(health.online);
        assert_eq!(health.version.as_deref(), Some("1.37.0"));

        let mut req = DownloadRequest::new("https://example.com/a.zip", PathBuf::from("D:\\DL"));
        req.filename = Some("a.zip".into());
        req.headers.insert("Cookie".into(), "k=v".into());
        let res = adapter.dispatch(&req).await.unwrap();
        assert_eq!(res.external_gid, "gid-abc-123");

        let sent = captured.lock();
        let add = &sent[1];
        assert_eq!(add["method"], "aria2.addUri");
        assert_eq!(add["params"][0], "token:mysecret");
        assert_eq!(add["params"][2]["out"], "a.zip");
        assert_eq!(add["params"][2]["header"][0], "Cookie: k=v");
    }

    #[tokio::test]
    async fn gopeed_rest_dispatch_payload() {
        let captured = Arc::new(Mutex::new(None::<Value>));
        let cap_clone = captured.clone();
        let app = Router::new()
            .route(
                "/api/v1/info",
                get(|| async { Json(json!({"code":0,"data":{"version":"1.6.0"}})) }),
            )
            .route(
                "/api/v1/tasks",
                post(move |Json(body): Json<Value>| {
                    let cap = cap_clone.clone();
                    async move {
                        *cap.lock() = Some(body);
                        Json(json!({"code":0,"data":"gopeed-task-99"}))
                    }
                }),
            )
            .with_state(());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let adapter = GopeedAdapter::new(GopeedEndpointConfig {
            base_url: format!("http://{addr}"),
            token: "tok".into(),
            enabled: true,
            auto_start_managed: true,
        });
        let h = adapter.health().await;
        assert!(h.online);
        let mut req = DownloadRequest::new("https://example.com/b.iso", PathBuf::from("D:\\DL"));
        req.filename = Some("b.iso".into());
        req.headers.insert("Referer".into(), "https://pan.quark.cn/".into());
        let res = adapter.dispatch(&req).await.unwrap();
        assert_eq!(res.external_gid, "gopeed-task-99");

        let sent = captured.lock().clone().unwrap();
        assert_eq!(sent["req"]["url"], "https://example.com/b.iso");
        assert_eq!(sent["req"]["extra"]["header"]["Referer"], "https://pan.quark.cn/");
        assert_eq!(sent["opt"]["name"], "b.iso");
    }

    #[test]
    fn idm_ef2_export_contains_headers() {
        let dir = std::env::temp_dir().join(format!("swp_ef2_{}", core_model::new_task_id()));
        let mut req = DownloadRequest::new("https://cdn.example.com/f.bin", dir.clone());
        req.filename = Some("f.bin".into());
        req.headers.insert("Cookie".into(), "sid=123".into());
        req.headers.insert("Referer".into(), "https://pan.quark.cn/".into());
        req.headers.insert("User-Agent".into(), "Mozilla/5.0".into());

        let adapter = IdmAdapter::new(IdmConfig {
            exe_path: None,
            ef2_export_dir: Some(dir.clone()),
            bridge_port: None,
            prefer_ef2_with_headers: true,
        });
        let ef2 = adapter.export_ef2(&req).unwrap();
        let text = fs::read_to_string(&ef2).unwrap();
        assert!(text.starts_with("<\r\nhttps://cdn.example.com/f.bin\r\n"));
        assert!(text.contains("cookie: sid=123\r\n"));
        assert!(text.contains("referer: https://pan.quark.cn/\r\n"));
        assert!(text.contains("User-Agent: Mozilla/5.0\r\n"));
        assert_eq!(text.ends_with(">\r\n"), true);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn aria2_tell_status_parses_live_progress() {
        let active_val = json!({
            "status": "active",
            "totalLength": "269259760",
            "completedLength": "134629880",
            "downloadSpeed": "5242880",
            "connections": "16"
        });
        let p = parse_aria2_status(&active_val);
        assert_eq!(p.status, TaskStatus::Downloading);
        assert_eq!(p.total_bytes, Some(269259760));
        assert_eq!(p.downloaded_bytes, 134629880);
        assert_eq!(p.speed_bps, 5242880);
        assert_eq!(p.active_threads, 16);
        assert_eq!(p.error, None);

        let err_val = json!({
            "status": "error",
            "totalLength": "0",
            "completedLength": "0",
            "downloadSpeed": "0",
            "connections": "0",
            "errorMessage": "timeout"
        });
        let pe = parse_aria2_status(&err_val);
        assert_eq!(pe.status, TaskStatus::Failed);
        assert_eq!(pe.total_bytes, None);
        assert_eq!(pe.error.as_deref(), Some("timeout"));

        let done_val = json!({
            "status": "complete",
            "totalLength": "100",
            "completedLength": "100",
            "downloadSpeed": "0",
            "connections": "0"
        });
        assert_eq!(parse_aria2_status(&done_val).status, TaskStatus::Completed);
    }

    #[tokio::test]
    async fn aria2_add_torrent_and_followed_by_magnet_handoff() {
        let dir = std::env::temp_dir().join(format!("swp_bt_{}", core_model::new_task_id()));
        fs::create_dir_all(&dir).unwrap();
        let torrent_path = dir.join("ubuntu.torrent");
        let torrent_bytes = b"d8:announce21:http://tracker/ann4:infod4:name6:ubuntu6:lengthi1024eee";
        fs::write(&torrent_path, torrent_bytes).unwrap();

        let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
        let cap_clone = captured.clone();
        let app = Router::new().route(
            "/jsonrpc",
            post(move |Json(body): Json<Value>| {
                let cap = cap_clone.clone();
                async move {
                    cap.lock().push(body);
                    Json(json!({"id":"1","jsonrpc":"2.0","result":"bt-gid-1"}))
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let adapter = Aria2Adapter::aria2(RpcEndpointConfig {
            url: format!("http://{addr}/jsonrpc"),
            secret: String::new(),
            enabled: true,
            auto_start_managed: true,
        });
        let mut req = DownloadRequest::new(torrent_path.to_string_lossy().into_owned(), dir.clone());
        req.filename = Some("ubuntu.torrent".into());
        let res = adapter.dispatch(&req).await.unwrap();
        assert_eq!(res.external_gid, "bt-gid-1");

        let sent = captured.lock().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["method"], "aria2.addTorrent");
        let expected_b64 = base64::engine::general_purpose::STANDARD.encode(torrent_bytes);
        assert_eq!(sent[0]["params"][0], expected_b64);
        assert!(sent[0]["params"][2].get("out").is_none());

        let meta_done = json!({
            "status": "complete",
            "totalLength": "0",
            "completedLength": "0",
            "downloadSpeed": "0",
            "connections": "0",
            "followedBy": ["bt-real-gid-2"],
            "bittorrent": { "info": { "name": "Ubuntu-24.04.iso" } }
        });
        let p = parse_aria2_status(&meta_done);
        assert_eq!(p.followed_by.as_deref(), Some("bt-real-gid-2"));
        assert_eq!(p.bittorrent_name.as_deref(), Some("Ubuntu-24.04.iso"));

        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn aria2_magnet_deduplicates_existing_info_hash_and_parses_metadata_state() {
        let methods = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
        let m_clone = methods.clone();
        let target_hash = "d05fede5d825a395be3d4fa5ad27d4e5d9dd2a8d";
        let app = Router::new().route(
            "/jsonrpc",
            post(move |Json(body): Json<Value>| {
                let cap = m_clone.clone();
                async move {
                    let method = body
                        .get("method")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    cap.lock()
                        .push((method.clone(), body.get("params").cloned().unwrap_or(Value::Null)));
                    match method.as_str() {
                        "aria2.tellActive" => Json(json!({
                            "id": "1",
                            "jsonrpc": "2.0",
                            "result": [{ "gid": "stale-gid-1", "infoHash": target_hash }]
                        })),
                        "aria2.tellWaiting" => Json(json!({
                            "id": "1",
                            "jsonrpc": "2.0",
                            "result": []
                        })),
                        "aria2.tellStopped" => Json(json!({
                            "id": "1",
                            "jsonrpc": "2.0",
                            "result": [{ "gid": "stale-gid-2", "infoHash": target_hash }]
                        })),
                        "aria2.forceRemove" | "aria2.removeDownloadResult" => {
                            Json(json!({ "id": "1", "jsonrpc": "2.0", "result": "OK" }))
                        }
                        "aria2.addUri" => {
                            Json(json!({ "id": "1", "jsonrpc": "2.0", "result": "fresh-gid-9" }))
                        }
                        _ => Json(json!({ "id": "1", "jsonrpc": "2.0", "result": null })),
                    }
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let adapter = Aria2Adapter::aria2(RpcEndpointConfig {
            url: format!("http://{addr}/jsonrpc"),
            secret: String::new(),
            enabled: true,
            auto_start_managed: true,
        });
        let req = DownloadRequest::new(
            format!("magnet:?xt=urn:btih:{target_hash}"),
            PathBuf::from("D:\\DL"),
        );
        let res = adapter.dispatch(&req).await.unwrap();
        assert_eq!(res.external_gid, "fresh-gid-9");

        let recorded = methods.lock().clone();
        assert!(recorded
            .iter()
            .any(|(m, p)| m == "aria2.forceRemove" && p[0] == "stale-gid-1"));
        assert!(recorded
            .iter()
            .any(|(m, p)| m == "aria2.removeDownloadResult" && p[0] == "stale-gid-2"));
        let add_call = recorded.iter().find(|(m, _)| m == "aria2.addUri").unwrap();
        assert!(add_call.1[1]["bt-tracker"]
            .as_str()
            .unwrap()
            .contains("tracker.opentrackr.org"));

        let meta_active = json!({
            "status": "active",
            "totalLength": "0",
            "completedLength": "0",
            "downloadSpeed": "0",
            "connections": "3",
            "numSeeders": "2",
            "bittorrent": {},
            "files": [{ "path": format!("[METADATA]{target_hash}") }]
        });
        let prog = parse_aria2_status(&meta_active);
        assert!(prog.is_metadata);
        assert_eq!(prog.active_threads, 3);
        assert_eq!(prog.num_seeders, 2);
    }

    #[test]
    fn gopeed_bt_metadata_and_progress_parsing() {
        let preparing = json!({
            "id": "sNFGlZUDNr4LMIdYf_Gh1",
            "protocol": "bt",
            "meta": {
                "req": { "url": "magnet:?xt=urn:btih:d05fede5d825a395be3d4fa5ad27d4e5d9dd2a8d", "extra": { "header": {} } },
                "res": null,
                "opts": { "name": "", "path": "D:\\DL", "selectFiles": [], "extra": null }
            },
            "status": "running",
            "progress": { "used": 0, "speed": 0, "downloaded": 0, "uploadSpeed": 0, "uploaded": 0 },
            "needsPreparation": true,
            "name": "d05fede5d825a395be3d4fa5ad27d4e5d9dd2a8d"
        });
        let p1 = parse_gopeed_task(&preparing);
        assert_eq!(p1.status, TaskStatus::Downloading);
        assert!(p1.is_metadata);
        assert_eq!(p1.total_bytes, None);
        assert_eq!(p1.active_threads, 0);
        assert_eq!(p1.bittorrent_name, None);

        let resolved = json!({
            "id": "sNFGlZUDNr4LMIdYf_Gh1",
            "protocol": "bt",
            "meta": {
                "res": {
                    "name": "Ubuntu-24.04-ISO",
                    "files": [
                        { "name": "ubuntu.iso", "size": 2000 },
                        { "name": "SHA256SUMS", "size": 500 }
                    ]
                }
            },
            "status": "running",
            "progress": { "speed": 1024, "downloaded": 500 },
            "needsPreparation": false,
            "name": "d05fede5d825a395be3d4fa5ad27d4e5d9dd2a8d"
        });
        let p2 = parse_gopeed_task(&resolved);
        assert_eq!(p2.status, TaskStatus::Downloading);
        assert!(!p2.is_metadata);
        assert_eq!(p2.total_bytes, Some(2500));
        assert_eq!(p2.downloaded_bytes, 500);
        assert_eq!(p2.speed_bps, 1024);
        assert_eq!(p2.active_threads, 0);
        assert_eq!(p2.bittorrent_name.as_deref(), Some("Ubuntu-24.04-ISO"));
    }
}
