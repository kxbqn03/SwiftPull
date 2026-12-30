use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use core_model::{
    BackendKind, DownloadRequest, DownloadTask, IncomingPushLog, SourceOrigin, TaskId, TaskStatus,
    infer_filename_from_url, new_task_id,
};
use parking_lot::RwLock;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tower_http::cors::CorsLayer;

const MCP_PROTOCOL_LATEST: &str = "2025-03-26";
const MCP_SUPPORTED_PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const MCP_SESSION_HEADER: &str = "mcp-session-id";

pub trait RpcHost: Send + Sync + 'static {
    fn submit_request(&self, req: DownloadRequest) -> Result<TaskId, String>;
    fn list_tasks(&self) -> Vec<DownloadTask>;
    fn pause_task(&self, id: &TaskId) -> Result<(), String>;
    fn resume_task(&self, id: &TaskId) -> Result<(), String>;
    fn remove_task(&self, id: &TaskId) -> Result<(), String>;
    fn remove_task_with_files(&self, id: &TaskId, _delete_files: Option<bool>) -> Result<(), String> {
        self.remove_task(id)
    }
    fn record_push_log(&self, entry: IncomingPushLog);
    fn default_save_dir(&self) -> PathBuf;
    fn default_threads(&self) -> u8;
    fn default_backend(&self) -> BackendKind;
    fn remote_drop_pin(&self) -> String {
        "2026".to_string()
    }
}

#[derive(Clone)]
struct ServerState {
    host: Arc<dyn RpcHost>,
    secret: Arc<RwLock<String>>,
}

pub struct RpcServerHandle {
    pub bound_addr: SocketAddr,
    cancel: CancellationToken,
    secret: Arc<RwLock<String>>,
}

impl RpcServerHandle {
    pub fn update_secret(&self, new_secret: String) {
        *self.secret.write() = new_secret;
    }

    pub fn stop(&self) {
        self.cancel.cancel();
    }
}

pub async fn start_rpc_server(
    host_addr: &str,
    port: u16,
    initial_secret: String,
    host: Arc<dyn RpcHost>,
) -> Result<RpcServerHandle, String> {
    let bind_addr = format!("{host_addr}:{port}");
    let listener = TcpListener::bind(&bind_addr)
        .await
        .map_err(|e| format!("failed to bind {bind_addr}: {e}"))?;
    let bound_addr = listener.local_addr().map_err(|e| e.to_string())?;
    let secret = Arc::new(RwLock::new(initial_secret));
    let cancel = CancellationToken::new();

    let state = ServerState {
        host,
        secret: secret.clone(),
    };

    let app = Router::new()
        .route("/health", get(health_handler))
        .route("/jsonrpc", post(aria2_jsonrpc_handler))
        .route("/api/v1/info", get(gopeed_info_handler))
        .route("/api/v1/tasks", post(gopeed_create_task_handler).get(gopeed_list_tasks_handler))
        .route("/client/{id}", post(linkswift_idm_handler))
        .route(
            "/mcp",
            post(mcp_post_handler)
                .get(mcp_get_handler)
                .delete(mcp_delete_handler),
        )
        .route("/drop", get(remote_drop_page_handler))
        .route("/api/v1/drop", post(remote_drop_submit_handler))
        .layer(CorsLayer::permissive())
        .with_state(state);

    let cancel_clone = cancel.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                cancel_clone.cancelled().await;
            })
            .await;
    });

    Ok(RpcServerHandle {
        bound_addr,
        cancel,
        secret,
    })
}

async fn health_handler() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "SwiftPull RPC Bridge",
        "protocols": {
            "aria2_jsonrpc": "/jsonrpc",
            "gopeed_rest": "/api/v1/tasks",
            "linkswift_idm": "/client/{id}",
            "mcp": "/mcp",
            "remote_drop": "/drop"
        }
    }))
}

async fn aria2_jsonrpc_handler(
    State(state): State<ServerState>,
    Json(payload): Json<Value>,
) -> Response {
    if let Value::Array(batch) = payload {
        let mut results = Vec::with_capacity(batch.len());
        for item in batch {
            results.push(handle_single_jsonrpc(&state, item));
        }
        return (StatusCode::OK, Json(Value::Array(results))).into_response();
    }
    let res = handle_single_jsonrpc(&state, payload);
    (StatusCode::OK, Json(res)).into_response()
}

fn handle_single_jsonrpc(state: &ServerState, item: Value) -> Value {
    let id = item.get("id").cloned().unwrap_or(Value::Null);
    let method = item.get("method").and_then(Value::as_str).unwrap_or("");
    let raw_params = item
        .get("params")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let expected_secret = state.secret.read().clone();
    let params = match strip_and_verify_token(&expected_secret, &raw_params) {
        Ok(p) => p,
        Err(msg) => {
            return json!({
                "id": id,
                "jsonrpc": "2.0",
                "error": { "code": 1, "message": msg }
            });
        }
    };

    match method {
        "aria2.getVersion" => json!({
            "id": id,
            "jsonrpc": "2.0",
            "result": {
                "version": "1.37.0-swiftpull",
                "enabledFeatures": ["HTTPS", "Async DNS", "GZip", "BitTorrent-Compat"]
            }
        }),
        "aria2.getGlobalStat" => {
            let tasks = state.host.list_tasks();
            let active = tasks.iter().filter(|t| t.status.is_active()).count();
            let waiting = tasks.iter().filter(|t| t.status == TaskStatus::Queued).count();
            let stopped = tasks
                .iter()
                .filter(|t| matches!(t.status, TaskStatus::Completed | TaskStatus::Failed | TaskStatus::Paused))
                .count();
            let dl_speed: u64 = tasks.iter().map(|t| t.speed_bps).sum();
            json!({
                "id": id,
                "jsonrpc": "2.0",
                "result": {
                    "downloadSpeed": dl_speed.to_string(),
                    "uploadSpeed": "0",
                    "numActive": active.to_string(),
                    "numWaiting": waiting.to_string(),
                    "numStopped": stopped.to_string(),
                    "numStoppedTotal": stopped.to_string()
                }
            })
        }
        "aria2.addUri" => {
            let Some(uris_val) = params.first() else {
                return rpc_err(id, -32602, "missing uris param");
            };
            let uris: Vec<String> = match uris_val {
                Value::Array(arr) => arr
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect(),
                Value::String(s) => vec![s.clone()],
                _ => Vec::new(),
            };
            let Some(primary_url) = uris.first().cloned() else {
                return rpc_err(id, -32602, "empty uris array");
            };
            let mirrors = uris.into_iter().skip(1).collect();
            let opts = params.get(1).and_then(Value::as_object);

            let mut headers = HashMap::new();
            let mut save_dir = state.host.default_save_dir();
            let mut filename: Option<String> = None;
            let mut threads = state.host.default_threads();

            if let Some(map) = opts {
                if let Some(dir) = map.get("dir").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    save_dir = PathBuf::from(dir);
                }
                if let Some(out) = map.get("out").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    filename = Some(out.to_string());
                }
                if let Some(split) = map.get("split").and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                }) {
                    threads = split.clamp(1, core_model::MAX_THREADS as u64) as u8;
                }
                if let Some(ua) = map.get("user-agent").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    headers.insert("User-Agent".to_string(), ua.to_string());
                }
                if let Some(rf) = map.get("referer").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    headers.insert("Referer".to_string(), rf.to_string());
                }
                if let Some(h_val) = map.get("header") {
                    parse_aria2_headers(h_val, &mut headers);
                }
            }

            let display_name = filename
                .clone()
                .unwrap_or_else(|| infer_filename_from_url(&primary_url));

            let mut req = DownloadRequest::new(primary_url.clone(), save_dir);
            req.mirror_urls = mirrors;
            req.filename = filename;
            req.headers = headers;
            req.threads = threads;
            req.backend = state.host.default_backend();
            req.origin = SourceOrigin::LinkSwiftAria2;

            match state.host.submit_request(req) {
                Ok(task_id) => {
                    state.host.record_push_log(IncomingPushLog {
                        id: new_task_id(),
                        protocol: "Aria2 JSON-RPC".to_string(),
                        origin: SourceOrigin::LinkSwiftAria2,
                        filename: display_name,
                        url: primary_url,
                        task_id: Some(task_id.clone()),
                        status: "已接收".to_string(),
                        created_at: Utc::now(),
                    });
                    json!({ "id": id, "jsonrpc": "2.0", "result": task_id })
                }
                Err(e) => rpc_err(id, -32000, &e),
            }
        }
        "aria2.tellActive" => {
            let list: Vec<Value> = state
                .host
                .list_tasks()
                .into_iter()
                .filter(|t| t.status.is_active())
                .map(task_to_aria2_status)
                .collect();
            json!({ "id": id, "jsonrpc": "2.0", "result": list })
        }
        "aria2.tellWaiting" => {
            let list: Vec<Value> = state
                .host
                .list_tasks()
                .into_iter()
                .filter(|t| matches!(t.status, TaskStatus::Queued | TaskStatus::Paused))
                .map(task_to_aria2_status)
                .collect();
            json!({ "id": id, "jsonrpc": "2.0", "result": list })
        }
        "aria2.tellStopped" => {
            let list: Vec<Value> = state
                .host
                .list_tasks()
                .into_iter()
                .filter(|t| matches!(t.status, TaskStatus::Completed | TaskStatus::Failed))
                .map(task_to_aria2_status)
                .collect();
            json!({ "id": id, "jsonrpc": "2.0", "result": list })
        }
        "aria2.pause" => {
            let Some(gid) = params.first().and_then(Value::as_str) else {
                return rpc_err(id, -32602, "missing gid");
            };
            match state.host.pause_task(&gid.to_string()) {
                Ok(()) => json!({ "id": id, "jsonrpc": "2.0", "result": gid }),
                Err(e) => rpc_err(id, -32000, &e),
            }
        }
        "aria2.unpause" => {
            let Some(gid) = params.first().and_then(Value::as_str) else {
                return rpc_err(id, -32602, "missing gid");
            };
            match state.host.resume_task(&gid.to_string()) {
                Ok(()) => json!({ "id": id, "jsonrpc": "2.0", "result": gid }),
                Err(e) => rpc_err(id, -32000, &e),
            }
        }
        "aria2.remove" | "aria2.forceRemove" => {
            let Some(gid) = params.first().and_then(Value::as_str) else {
                return rpc_err(id, -32602, "missing gid");
            };
            match state.host.remove_task(&gid.to_string()) {
                Ok(()) => json!({ "id": id, "jsonrpc": "2.0", "result": gid }),
                Err(e) => rpc_err(id, -32000, &e),
            }
        }
        _ => rpc_err(id, -32601, &format!("unsupported method: {method}")),
    }
}

fn rpc_err(id: Value, code: i64, message: &str) -> Value {
    json!({
        "id": id,
        "jsonrpc": "2.0",
        "error": { "code": code, "message": message }
    })
}

fn strip_and_verify_token<'a>(expected: &str, params: &'a [Value]) -> Result<&'a [Value], &'static str> {
    if let Some(first) = params.first().and_then(Value::as_str) {
        if let Some(tok) = first.strip_prefix("token:") {
            if !expected.is_empty() && tok != expected {
                return Err("Unauthorized");
            }
            return Ok(&params[1..]);
        }
    }
    if !expected.is_empty() {
        return Err("Unauthorized: missing token");
    }
    Ok(params)
}

pub fn parse_aria2_headers(val: &Value, out: &mut HashMap<String, String>) {
    match val {
        Value::Array(arr) => {
            for item in arr {
                if let Some(line) = item.as_str() {
                    if let Some((k, v)) = line.split_once(':') {
                        let k = k.trim();
                        if !k.is_empty() {
                            out.insert(k.to_string(), v.trim().to_string());
                        }
                    }
                }
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                if let Some(vs) = v.as_str() {
                    out.insert(k.trim().to_string(), vs.trim().to_string());
                }
            }
        }
        Value::String(s) => {
            for line in s.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    let k = k.trim();
                    if !k.is_empty() {
                        out.insert(k.to_string(), v.trim().to_string());
                    }
                }
            }
        }
        _ => {}
    }
}

fn task_to_aria2_status(task: DownloadTask) -> Value {
    let status = match task.status {
        TaskStatus::Queued => "waiting",
        TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::Verifying => "active",
        TaskStatus::Paused => "paused",
        TaskStatus::Completed | TaskStatus::DispatchedExternal => "complete",
        TaskStatus::Failed => "error",
    };
    json!({
        "gid": task.id,
        "status": status,
        "totalLength": task.total_bytes.unwrap_or(0).to_string(),
        "completedLength": task.downloaded_bytes.to_string(),
        "downloadSpeed": task.speed_bps.to_string(),
        "dir": task.save_dir.to_string_lossy(),
        "files": [{
            "path": task.final_path().to_string_lossy(),
            "length": task.total_bytes.unwrap_or(0).to_string(),
            "completedLength": task.downloaded_bytes.to_string(),
            "uris": [{ "uri": task.url }]
        }]
    })
}

async fn gopeed_info_handler() -> Json<Value> {
    Json(json!({
        "code": 0,
        "msg": "",
        "data": { "version": "1.6.0-swiftpull" }
    }))
}

async fn gopeed_list_tasks_handler(State(state): State<ServerState>) -> Json<Value> {
    let tasks: Vec<Value> = state
        .host
        .list_tasks()
        .into_iter()
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.filename,
                "status": t.status.label(),
                "progress": {
                    "downloaded": t.downloaded_bytes,
                    "speed": t.speed_bps
                },
                "meta": {
                    "res": { "size": t.total_bytes.unwrap_or(0) }
                }
            })
        })
        .collect();
    Json(json!({ "code": 0, "msg": "", "data": tasks }))
}

async fn gopeed_create_task_handler(
    State(state): State<ServerState>,
    Json(payload): Json<Value>,
) -> Json<Value> {
    let Some(url) = payload.pointer("/req/url").and_then(Value::as_str) else {
        return Json(json!({ "code": 400, "msg": "missing req.url" }));
    };
    let mut headers = HashMap::new();
    if let Some(h_val) = payload.pointer("/req/extra/header") {
        parse_aria2_headers(h_val, &mut headers);
    }
    let filename = payload
        .pointer("/opt/name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned);
    let save_dir = payload
        .pointer("/opt/path")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| state.host.default_save_dir());

    let display_name = filename
        .clone()
        .unwrap_or_else(|| infer_filename_from_url(url));

    let mut req = DownloadRequest::new(url, save_dir);
    req.filename = filename;
    req.headers = headers;
    req.threads = state.host.default_threads();
    req.backend = state.host.default_backend();
    req.origin = SourceOrigin::LinkSwiftGopeed;

    match state.host.submit_request(req) {
        Ok(task_id) => {
            state.host.record_push_log(IncomingPushLog {
                id: new_task_id(),
                protocol: "Gopeed REST".to_string(),
                origin: SourceOrigin::LinkSwiftGopeed,
                filename: display_name,
                url: url.to_string(),
                task_id: Some(task_id.clone()),
                status: "已接收".to_string(),
                created_at: Utc::now(),
            });
            Json(json!({ "code": 0, "msg": "", "data": task_id }))
        }
        Err(e) => Json(json!({ "code": 500, "msg": e })),
    }
}

async fn linkswift_idm_handler(
    State(state): State<ServerState>,
    Path(_client_id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    let seq = query
        .get("seq")
        .cloned()
        .or_else(|| extract_msg_seq(&body))
        .unwrap_or_else(|| "1".to_string());

    match parse_linkswift_idm_payload(&body) {
        Ok(parsed) => {
            let mut req = DownloadRequest::new(parsed.url.clone(), state.host.default_save_dir());
            req.filename = parsed.filename.clone();
            req.headers = parsed.headers;
            req.threads = state.host.default_threads();
            req.backend = state.host.default_backend();
            req.origin = SourceOrigin::LinkSwiftIdm;

            let display_name = parsed
                .filename
                .unwrap_or_else(|| infer_filename_from_url(&parsed.url));

            match state.host.submit_request(req) {
                Ok(task_id) => {
                    state.host.record_push_log(IncomingPushLog {
                        id: new_task_id(),
                        protocol: "LinkSwift IDM".to_string(),
                        origin: SourceOrigin::LinkSwiftIdm,
                        filename: display_name,
                        url: parsed.url,
                        task_id: Some(task_id),
                        status: "已接收".to_string(),
                        created_at: Utc::now(),
                    });
                    (StatusCode::OK, format!("OK:{seq}:3;")).into_response()
                }
                Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("ERR:{seq}:{e};")).into_response(),
            }
        }
        Err(e) => (StatusCode::BAD_REQUEST, format!("ERR:{seq}:{e};")).into_response(),
    }
}

pub struct ParsedIdmMessage {
    pub url: String,
    pub filename: Option<String>,
    pub headers: HashMap<String, String>,
}

fn extract_msg_seq(body: &str) -> Option<String> {
    let rest = body.strip_prefix("MSG#")?;
    let seq = rest.split('#').next()?;
    if seq.is_empty() {
        None
    } else {
        Some(seq.to_string())
    }
}

/// Parses LinkSwift's length-prefixed IDM bridge payload:
/// `MSG#{seq}#13#1#...,4=<len>:<ext>,6=<len>:<url>,7=<len>:<origin>,11=<len>:<headers>,100=<len>:<filename>;`
pub fn parse_linkswift_idm_payload(body: &str) -> Result<ParsedIdmMessage, String> {
    let trimmed = body.trim().trim_end_matches(';');
    let comma_idx = trimmed
        .find(',')
        .ok_or_else(|| "missing field section in MSG payload".to_string())?;
    let bytes = trimmed[comma_idx + 1..].as_bytes();
    let mut pos = 0usize;
    let mut fields: HashMap<u32, String> = HashMap::new();

    while pos < bytes.len() {
        // skip leading comma
        if bytes[pos] == b',' {
            pos += 1;
            continue;
        }
        // parse numeric key up to '='
        let eq_rel = bytes[pos..]
            .iter()
            .position(|&b| b == b'=')
            .ok_or_else(|| "malformed field key".to_string())?;
        let key_str = std::str::from_utf8(&bytes[pos..pos + eq_rel]).map_err(|e| e.to_string())?;
        let key: u32 = key_str.trim().parse().map_err(|_| format!("invalid key: {key_str}"))?;
        pos += eq_rel + 1;

        // parse byte length up to ':'
        let colon_rel = bytes[pos..]
            .iter()
            .position(|&b| b == b':')
            .ok_or_else(|| format!("malformed length for key {key}"))?;
        let len_str =
            std::str::from_utf8(&bytes[pos..pos + colon_rel]).map_err(|e| e.to_string())?;
        let val_len: usize = len_str
            .trim()
            .parse()
            .map_err(|_| format!("invalid length '{len_str}' for key {key}"))?;
        pos += colon_rel + 1;

        if pos + val_len > bytes.len() {
            return Err(format!("field {key} length {val_len} exceeds remaining payload"));
        }
        let val = String::from_utf8_lossy(&bytes[pos..pos + val_len]).into_owned();
        pos += val_len;
        fields.insert(key, val);
    }

    let url = fields
        .get(&6)
        .filter(|s| !s.trim().is_empty())
        .cloned()
        .ok_or_else(|| "missing URL field (key=6)".to_string())?;

    let filename = fields
        .get(&100)
        .filter(|s| !s.trim().is_empty())
        .cloned();

    let mut headers = HashMap::new();
    if let Some(raw_headers) = fields.get(&11) {
        for line in raw_headers.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let k = k.trim();
                if !k.is_empty() {
                    headers.insert(k.to_string(), v.trim().to_string());
                }
            }
        }
    }
    if let Some(origin) = fields.get(&7).filter(|s| !s.trim().is_empty()) {
        headers
            .entry("Referer".to_string())
            .or_insert_with(|| origin.clone());
    }

    Ok(ParsedIdmMessage {
        url,
        filename,
        headers,
    })
}

async fn mcp_get_handler() -> Response {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, "POST, DELETE, OPTIONS")],
        "SwiftPull Streamable HTTP MCP endpoint: send JSON-RPC 2.0 requests via HTTP POST.",
    )
        .into_response()
}

async fn mcp_delete_handler() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

async fn mcp_post_handler(
    State(state): State<ServerState>,
    req_headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    let session_id = req_headers
        .get(MCP_SESSION_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| "swiftpull-mcp-public".to_string());

    let response_body: Option<Value> = match payload {
        Value::Array(batch) => {
            let mut responses = Vec::with_capacity(batch.len());
            for item in batch {
                if let Some(resp) = handle_mcp_message(&state, item).await {
                    responses.push(resp);
                }
            }
            if responses.is_empty() {
                None
            } else {
                Some(Value::Array(responses))
            }
        }
        single => handle_mcp_message(&state, single).await,
    };

    let mut resp = match response_body {
        None => StatusCode::ACCEPTED.into_response(),
        Some(body) => (StatusCode::OK, Json(body)).into_response(),
    };
    if let Ok(val) = HeaderValue::from_str(&session_id) {
        resp.headers_mut().insert(MCP_SESSION_HEADER, val);
    }
    resp
}

fn task_status_code(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Queued => "queued",
        TaskStatus::Probing => "probing",
        TaskStatus::Downloading => "downloading",
        TaskStatus::Verifying => "verifying",
        TaskStatus::Paused => "paused",
        TaskStatus::Completed => "completed",
        TaskStatus::Failed => "failed",
        TaskStatus::DispatchedExternal => "dispatched_external",
    }
}

fn task_to_mcp_json(t: &DownloadTask) -> Value {
    let eta_secs = match t.total_bytes {
        Some(tot) if t.speed_bps > 0 && tot > t.downloaded_bytes => {
            Some((tot - t.downloaded_bytes) / t.speed_bps)
        }
        _ => None,
    };
    json!({
        "id": t.id,
        "filename": t.filename,
        "url": t.url,
        "status": t.status.label(),
        "status_code": task_status_code(t.status),
        "backend": t.backend.short_label(),
        "category": t.category.label(),
        "save_dir": t.save_dir.to_string_lossy(),
        "final_path": t.final_path().to_string_lossy(),
        "progress_pct": (t.progress_ratio() * 100.0 * 10.0).round() / 10.0,
        "speed_bps": t.speed_bps,
        "disk_write_bps": t.disk_write_bps,
        "downloaded_bytes": t.downloaded_bytes,
        "total_bytes": t.total_bytes,
        "active_threads": t.active_threads,
        "eta_secs": eta_secs,
        "route_reason": t.route_reason,
        "error": t.error
    })
}

fn parse_mcp_backend(raw: Option<&str>) -> Option<BackendKind> {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("native") => Some(BackendKind::Native),
        Some("aria2") => Some(BackendKind::Aria2),
        Some("motrix") => Some(BackendKind::Motrix),
        Some("gopeed") => Some(BackendKind::Gopeed),
        _ => None,
    }
}

async fn wait_for_mcp_task(host: &Arc<dyn RpcHost>, task_id: &str, timeout_secs: u64) -> Value {
    let deadline = Instant::now() + Duration::from_secs(timeout_secs.clamp(1, 300));
    loop {
        if let Some(task) = host.list_tasks().into_iter().find(|t| t.id == task_id) {
            let terminal = matches!(task.status, TaskStatus::Completed | TaskStatus::Failed);
            if terminal || Instant::now() >= deadline {
                return json!({
                    "task_id": task_id,
                    "completed": task.status == TaskStatus::Completed,
                    "failed": task.status == TaskStatus::Failed,
                    "timed_out": !terminal,
                    "task": task_to_mcp_json(&task)
                });
            }
        } else if Instant::now() >= deadline {
            return json!({
                "task_id": task_id,
                "completed": false,
                "failed": false,
                "timed_out": true,
                "error": "task not found"
            });
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

fn mcp_tools_manifest() -> Value {
    json!([
        {
            "name": "swiftpull_add_download",
            "description": "Download any file, installer, GitHub Release, HuggingFace model, Bilibili/YouTube/Douyin video (or Chinese share blurb), magnet link, .torrent, .m3u8, thunder://, or netdisk direct URL via SwiftPull's multi-threaded engine. Supports optional wait_secs to block until completion and return the exact saved file path.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "Target download URL, magnet link, .torrent path, or raw share text containing a URL" },
                    "filename": { "type": "string", "description": "Optional custom output filename" },
                    "save_dir": { "type": "string", "description": "Optional destination directory (defaults to SwiftPull's configured download directory)" },
                    "threads": { "type": "integer", "minimum": 1, "maximum": 128, "description": "Optional thread count (1-128)" },
                    "backend": { "type": "string", "enum": ["auto", "native", "aria2", "motrix", "gopeed"], "description": "Optional download engine override; default 'auto' uses smart routing" },
                    "headers": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Optional HTTP headers (e.g. Cookie, Referer, User-Agent, Authorization)" },
                    "wait_secs": { "type": "integer", "minimum": 0, "maximum": 300, "description": "If > 0, wait up to N seconds for the download to finish and return final_path" }
                },
                "required": ["url"]
            }
        },
        {
            "name": "swiftpull_batch_download",
            "description": "Submit multiple download URLs/magnets in one call to SwiftPull's parallel smart queue.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "urls": { "type": "array", "items": { "type": "string" }, "description": "List of URLs or magnet links to download" },
                    "save_dir": { "type": "string", "description": "Optional shared save directory for all items" },
                    "threads": { "type": "integer", "minimum": 1, "maximum": 128 },
                    "backend": { "type": "string", "enum": ["auto", "native", "aria2", "motrix", "gopeed"] }
                },
                "required": ["urls"]
            }
        },
        {
            "name": "swiftpull_get_task",
            "description": "Get full real-time status, progress percentage, speed, disk write speed, ETA, error, and exact saved final_path of a single download task.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task_id": { "type": "string", "description": "Task ID returned by swiftpull_add_download or swiftpull_list_tasks" }
                },
                "required": ["task_id"]
            }
        },
        {
            "name": "swiftpull_wait_task",
            "description": "Wait until a download task completes or fails (up to timeout_secs), returning its final status and exact local saved file path.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task_id": { "type": "string" },
                    "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 300, "default": 60 }
                },
                "required": ["task_id"]
            }
        },
        {
            "name": "swiftpull_list_tasks",
            "description": "List SwiftPull download tasks with live speed, progress, and local file paths, optionally filtered by status.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "status": { "type": "string", "enum": ["all", "active", "queued", "paused", "completed", "failed"], "default": "all" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 30 }
                }
            }
        },
        {
            "name": "swiftpull_pause_task",
            "description": "Pause an active or queued download task by task_id.",
            "inputSchema": {
                "type": "object",
                "properties": { "task_id": { "type": "string" } },
                "required": ["task_id"]
            }
        },
        {
            "name": "swiftpull_resume_task",
            "description": "Resume a paused task or retry a failed download task by task_id.",
            "inputSchema": {
                "type": "object",
                "properties": { "task_id": { "type": "string" } },
                "required": ["task_id"]
            }
        },
        {
            "name": "swiftpull_remove_task",
            "description": "Remove a download task by task_id; optionally specify delete_files (defaults to user setting).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task_id": { "type": "string" },
                    "delete_files": { "type": "boolean", "description": "Whether to also delete downloaded local files (optional)" }
                },
                "required": ["task_id"]
            }
        },
        {
            "name": "swiftpull_get_stats",
            "description": "Get SwiftPull overall live download speed, active/queued/paused/completed/failed counts, and default download directory.",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ])
}

async fn handle_mcp_message(state: &ServerState, payload: Value) -> Option<Value> {
    let has_id = payload.get("id").is_some();
    let id = payload.get("id").cloned().unwrap_or(Value::Null);
    let method = payload.get("method").and_then(Value::as_str).unwrap_or("");
    let params = payload.get("params").cloned().unwrap_or(Value::Null);

    // Streamable HTTP MCP 2025-03-26: notifications have no id and MUST receive 202 Accepted with empty body.
    if !has_id || method.starts_with("notifications/") {
        return None;
    }

    let resp = match method {
        "initialize" => {
            let client_ver = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(MCP_PROTOCOL_LATEST);
            let negotiated = if MCP_SUPPORTED_PROTOCOLS.contains(&client_ver) {
                client_ver
            } else {
                MCP_PROTOCOL_LATEST
            };
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": negotiated,
                    "serverInfo": {
                        "name": "swiftpull-mcp",
                        "version": core_model::APP_VERSION
                    },
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false },
                        "prompts": { "listChanged": false }
                    },
                    "instructions": "SwiftPull is the local high-speed multi-threaded downloader at http://127.0.0.1:16888/mcp. Prefer swiftpull_add_download (with optional wait_secs) or swiftpull_batch_download for downloading installers, archives, GitHub Releases, HuggingFace models, videos (Bilibili/YouTube/Douyin), magnet/BT torrents, m3u8 streams, or netdisk links instead of slow single-threaded curl."
                }
            })
        }
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "resources/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "resources": [] }
        }),
        "prompts/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "prompts": [] }
        }),
        "logging/setLevel" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": mcp_tools_manifest()
            }
        }),
        "tools/call" => {
            let tool = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);
            let out: Result<Value, String> = match tool {
                "swiftpull_add_download" => {
                    let url = args
                        .get("url")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if url.is_empty() {
                        Err("missing url".into())
                    } else {
                        let save_dir = args
                            .get("save_dir")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .map(PathBuf::from)
                            .unwrap_or_else(|| state.host.default_save_dir());
                        let mut req = DownloadRequest::new(url.clone(), save_dir.clone());
                        req.filename = args
                            .get("filename")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .map(ToOwned::to_owned);
                        if let Some(t) = args.get("threads").and_then(Value::as_u64) {
                            req.threads = t.clamp(1, core_model::MAX_THREADS as u64) as u8;
                        } else {
                            req.threads = state.host.default_threads();
                        }
                        if let Some(b) = parse_mcp_backend(args.get("backend").and_then(Value::as_str)) {
                            req.backend = b;
                            req.manual_backend = true;
                        } else {
                            req.backend = state.host.default_backend();
                            req.manual_backend = false;
                        }
                        if let Some(h_val) = args.get("headers") {
                            parse_aria2_headers(h_val, &mut req.headers);
                        }
                        let display_name = req
                            .filename
                            .clone()
                            .unwrap_or_else(|| infer_filename_from_url(&url));
                        let wait_secs = args.get("wait_secs").and_then(Value::as_u64).unwrap_or(0);

                        match state.host.submit_request(req) {
                            Ok(tid) => {
                                state.host.record_push_log(IncomingPushLog {
                                    id: new_task_id(),
                                    protocol: "MCP AI Agent".to_string(),
                                    origin: SourceOrigin::Manual,
                                    filename: display_name.clone(),
                                    url: url.clone(),
                                    task_id: Some(tid.clone()),
                                    status: "已接收".to_string(),
                                    created_at: Utc::now(),
                                });
                                if wait_secs > 0 {
                                    Ok(wait_for_mcp_task(&state.host, &tid, wait_secs).await)
                                } else if let Some(task) =
                                    state.host.list_tasks().into_iter().find(|t| t.id == tid)
                                {
                                    Ok(json!({
                                        "task_id": tid,
                                        "task": task_to_mcp_json(&task)
                                    }))
                                } else {
                                    Ok(json!({
                                        "task_id": tid,
                                        "filename": display_name,
                                        "save_dir": save_dir.to_string_lossy()
                                    }))
                                }
                            }
                            Err(e) => Err(e),
                        }
                    }
                }
                "swiftpull_batch_download" => {
                    let urls: Vec<String> = args
                        .get("urls")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect()
                        })
                        .unwrap_or_default();
                    if urls.is_empty() {
                        Err("urls array is empty".into())
                    } else {
                        let save_dir = args
                            .get("save_dir")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .map(PathBuf::from)
                            .unwrap_or_else(|| state.host.default_save_dir());
                        let threads = args
                            .get("threads")
                            .and_then(Value::as_u64)
                            .map(|t| t.clamp(1, core_model::MAX_THREADS as u64) as u8)
                            .unwrap_or_else(|| state.host.default_threads());
                        let explicit_backend =
                            parse_mcp_backend(args.get("backend").and_then(Value::as_str));

                        let mut submitted = Vec::new();
                        let mut errors = Vec::new();
                        for url in urls {
                            let mut req = DownloadRequest::new(url.clone(), save_dir.clone());
                            req.threads = threads;
                            if let Some(b) = explicit_backend {
                                req.backend = b;
                                req.manual_backend = true;
                            } else {
                                req.backend = state.host.default_backend();
                                req.manual_backend = false;
                            }
                            let name = infer_filename_from_url(&url);
                            match state.host.submit_request(req) {
                                Ok(tid) => {
                                    state.host.record_push_log(IncomingPushLog {
                                        id: new_task_id(),
                                        protocol: "MCP Batch".to_string(),
                                        origin: SourceOrigin::Manual,
                                        filename: name.clone(),
                                        url: url.clone(),
                                        task_id: Some(tid.clone()),
                                        status: "已接收".to_string(),
                                        created_at: Utc::now(),
                                    });
                                    submitted.push(json!({
                                        "task_id": tid,
                                        "filename": name,
                                        "url": url
                                    }));
                                }
                                Err(e) => errors.push(json!({ "url": url, "error": e })),
                            }
                        }
                        Ok(json!({
                            "submitted_count": submitted.len(),
                            "error_count": errors.len(),
                            "submitted": submitted,
                            "errors": errors
                        }))
                    }
                }
                "swiftpull_get_task" => {
                    let tid = args.get("task_id").and_then(Value::as_str).unwrap_or("").trim();
                    if tid.is_empty() {
                        Err("missing task_id".into())
                    } else if let Some(task) =
                        state.host.list_tasks().into_iter().find(|t| t.id == tid)
                    {
                        Ok(task_to_mcp_json(&task))
                    } else {
                        Err(format!("task not found: {tid}"))
                    }
                }
                "swiftpull_wait_task" => {
                    let tid = args.get("task_id").and_then(Value::as_str).unwrap_or("").trim();
                    if tid.is_empty() {
                        Err("missing task_id".into())
                    } else {
                        let timeout = args.get("timeout_secs").and_then(Value::as_u64).unwrap_or(60);
                        Ok(wait_for_mcp_task(&state.host, tid, timeout).await)
                    }
                }
                "swiftpull_list_tasks" => {
                    let filter = args
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("all")
                        .trim()
                        .to_ascii_lowercase();
                    let limit = args
                        .get("limit")
                        .and_then(Value::as_u64)
                        .unwrap_or(30)
                        .clamp(1, 200) as usize;
                    let items: Vec<Value> = state
                        .host
                        .list_tasks()
                        .into_iter()
                        .filter(|t| match filter.as_str() {
                            "active" => t.status.is_active(),
                            "queued" => t.status == TaskStatus::Queued,
                            "paused" => t.status == TaskStatus::Paused,
                            "completed" => t.status == TaskStatus::Completed,
                            "failed" => t.status == TaskStatus::Failed,
                            _ => true,
                        })
                        .take(limit)
                        .map(|t| task_to_mcp_json(&t))
                        .collect();
                    Ok(json!({ "count": items.len(), "tasks": items }))
                }
                "swiftpull_pause_task" => {
                    let tid = args.get("task_id").and_then(Value::as_str).unwrap_or("").to_string();
                    state.host.pause_task(&tid).map(|_| json!({ "ok": true, "task_id": tid }))
                }
                "swiftpull_resume_task" => {
                    let tid = args.get("task_id").and_then(Value::as_str).unwrap_or("").to_string();
                    state.host.resume_task(&tid).map(|_| json!({ "ok": true, "task_id": tid }))
                }
                "swiftpull_remove_task" => {
                    let tid = args.get("task_id").and_then(Value::as_str).unwrap_or("").to_string();
                    let delete_files = args.get("delete_files").and_then(Value::as_bool);
                    state
                        .host
                        .remove_task_with_files(&tid, delete_files)
                        .map(|_| json!({ "ok": true, "task_id": tid }))
                }
                "swiftpull_get_stats" => {
                    let tasks = state.host.list_tasks();
                    let active = tasks.iter().filter(|t| t.status.is_active()).count();
                    let queued = tasks.iter().filter(|t| t.status == TaskStatus::Queued).count();
                    let paused = tasks.iter().filter(|t| t.status == TaskStatus::Paused).count();
                    let done = tasks.iter().filter(|t| t.status == TaskStatus::Completed).count();
                    let failed = tasks.iter().filter(|t| t.status == TaskStatus::Failed).count();
                    let speed: u64 = tasks.iter().map(|t| t.speed_bps).sum();
                    Ok(json!({
                        "total_tasks": tasks.len(),
                        "active": active,
                        "queued": queued,
                        "paused": paused,
                        "completed": done,
                        "failed": failed,
                        "total_speed_bps": speed,
                        "default_save_dir": state.host.default_save_dir().to_string_lossy()
                    }))
                }
                _ => Err(format!("unknown tool: {tool}")),
            };
            match out {
                Ok(data) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": data.to_string() }]
                    }
                }),
                Err(msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "isError": true,
                        "content": [{ "type": "text", "text": msg }]
                    }
                }),
            }
        }
        _ => rpc_err(id, -32601, &format!("unsupported mcp method: {method}")),
    };
    Some(resp)
}

async fn remote_drop_page_handler() -> Html<&'static str> {
    Html(r#"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width,initial-scale=1"/>
<title>SwiftPull 手机远程投递</title>
<style>
body{margin:0;padding:20px;font-family:-apple-system,BlinkMacSystemFont,"Microsoft YaHei UI",sans-serif;background:#0b1120;color:#e2e8f0}
.card{max-width:480px;margin:0 auto;padding:20px;border-radius:18px;background:rgba(15,23,42,.88);border:1px solid rgba(255,255,255,.12)}
h2{margin:0 0 8px;color:#38bdf8;font-size:20px}
p{margin:0 0 14px;font-size:13px;color:#94a3b8}
textarea,input{width:100%;box-sizing:border-box;padding:10px 12px;border-radius:10px;border:1px solid #334155;background:#1e293b;color:#f8fafc;font-size:14px;margin-bottom:10px}
button{width:100%;padding:12px;border:0;border-radius:10px;background:linear-gradient(90deg,#0ea5e9,#6366f1);color:#fff;font-weight:600;font-size:15px}
#msg{margin-top:12px;font-size:13px;color:#34d399}
</style>
</head>
<body>
<div class="card">
<h2>SwiftPull 远程投递</h2>
<p>粘贴直链、磁力链接、.torrent 或网盘分享文字，一键发送到电脑下载</p>
<textarea id="url" rows="4" placeholder="粘贴下载链接或磁力链接..."></textarea>
<input id="pin" type="password" placeholder="输入投递 PIN 码"/>
<button onclick="send()">发送到电脑 SwiftPull</button>
<div id="msg"></div>
</div>
<script>
async function send(){
  const url=document.getElementById('url').value.trim();
  const pin=document.getElementById('pin').value.trim();
  if(!url){document.getElementById('msg').textContent='请先粘贴链接';return;}
  const r=await fetch('/api/v1/drop',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({url,pin})});
  const d=await r.json();
  document.getElementById('msg').textContent=d.ok?('已推送任务: '+d.task_id):('失败: '+d.error);
  if(d.ok) document.getElementById('url').value='';
}
</script>
</body>
</html>"#)
}

async fn remote_drop_submit_handler(
    State(state): State<ServerState>,
    Json(payload): Json<Value>,
) -> Json<Value> {
    let pin = payload.get("pin").and_then(Value::as_str).unwrap_or("").trim();
    let expected = state.host.remote_drop_pin();
    if !expected.trim().is_empty() && pin != expected.trim() {
        return Json(json!({ "ok": false, "error": "PIN 码不正确" }));
    }
    let url = payload
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if url.is_empty() {
        return Json(json!({ "ok": false, "error": "链接不能为空" }));
    }
    let mut req = DownloadRequest::new(url.clone(), state.host.default_save_dir());
    req.threads = state.host.default_threads();
    req.backend = state.host.default_backend();
    match state.host.submit_request(req) {
        Ok(tid) => {
            state.host.record_push_log(IncomingPushLog {
                id: new_task_id(),
                protocol: "Remote Drop".to_string(),
                origin: SourceOrigin::Manual,
                filename: infer_filename_from_url(&url),
                url,
                task_id: Some(tid.clone()),
                status: "已接收".to_string(),
                created_at: Utc::now(),
            });
            Json(json!({ "ok": true, "task_id": tid }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;

    struct FakeHost {
        submitted: Mutex<Vec<DownloadRequest>>,
        logs: Mutex<Vec<IncomingPushLog>>,
    }

    impl FakeHost {
        fn new() -> Self {
            Self {
                submitted: Mutex::new(Vec::new()),
                logs: Mutex::new(Vec::new()),
            }
        }
    }

    impl RpcHost for FakeHost {
        fn submit_request(&self, req: DownloadRequest) -> Result<TaskId, String> {
            let id = format!("gid-{}", self.submitted.lock().len() + 1);
            self.submitted.lock().push(req);
            Ok(id)
        }
        fn list_tasks(&self) -> Vec<DownloadTask> {
            Vec::new()
        }
        fn pause_task(&self, _: &TaskId) -> Result<(), String> {
            Ok(())
        }
        fn resume_task(&self, _: &TaskId) -> Result<(), String> {
            Ok(())
        }
        fn remove_task(&self, _: &TaskId) -> Result<(), String> {
            Ok(())
        }
        fn record_push_log(&self, entry: IncomingPushLog) {
            self.logs.lock().push(entry);
        }
        fn default_save_dir(&self) -> PathBuf {
            PathBuf::from("D:\\Downloads")
        }
        fn default_threads(&self) -> u8 {
            16
        }
        fn default_backend(&self) -> BackendKind {
            BackendKind::Native
        }
    }

    fn fmt_idm_field(key: u32, val: &str) -> String {
        format!("{key}={}:{val}", val.len())
    }

    #[tokio::test]
    async fn linkswift_aria2_gopeed_and_idm_integration() {
        let host = Arc::new(FakeHost::new());
        let handle = start_rpc_server("127.0.0.1", 0, String::new(), host.clone())
            .await
            .unwrap();
        let base = format!("http://{}", handle.bound_addr);
        let client = reqwest::Client::new();

        // 1. Health
        let h: Value = client.get(format!("{base}/health")).send().await.unwrap().json().await.unwrap();
        assert_eq!(h["status"], "ok");

        // 2. Aria2 JSON-RPC (object headers form used by LinkSwift)
        let r: Value = client
            .post(format!("{base}/jsonrpc"))
            .json(&json!({
                "id": 1,
                "jsonrpc": "2.0",
                "method": "aria2.addUri",
                "params": ["token:", ["https://pan.example.com/a.zip"], {
                    "out": "测试文件.zip",
                    "header": { "Cookie": "sid=abc", "Referer": "https://pan.quark.cn/" }
                }]
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r["result"], "gid-1");

        // 3. Gopeed REST
        let r2: Value = client
            .post(format!("{base}/api/v1/tasks"))
            .json(&json!({
                "req": {
                    "url": "https://pan.example.com/b.mp4",
                    "extra": { "header": { "User-Agent": "QuarkPC/1.0" } }
                },
                "opt": { "name": "video.mp4" }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r2["code"], 0);
        assert_eq!(r2["data"], "gid-2");

        // 4. LinkSwift IDM bridge length-prefixed UTF-8 payload (with comma inside URL!)
        let url = "https://dl.example.com/file?a=1,2&b=3";
        let filename = "中文资料.pdf";
        let headers_txt = "Cookie: k=v\nUser-Agent: LinkSwift/1.0\n";
        let body = format!(
            "MSG#7#13#1#10241:1007:0:1700000:0:1:2:999:0,{},{},{},{},{};",
            fmt_idm_field(4, "pdf"),
            fmt_idm_field(6, url),
            fmt_idm_field(7, "https://pan.baidu.com"),
            fmt_idm_field(11, headers_txt),
            fmt_idm_field(100, filename),
        );
        let resp_text = client
            .post(format!("{base}/client/swiftpull?seq=7"))
            .body(body)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(resp_text, "OK:7:3;");

        let submitted = host.submitted.lock();
        assert_eq!(submitted.len(), 3);
        assert_eq!(submitted[0].origin, SourceOrigin::LinkSwiftAria2);
        assert_eq!(submitted[0].filename.as_deref(), Some("测试文件.zip"));
        assert_eq!(submitted[0].headers.get("Cookie").map(String::as_str), Some("sid=abc"));
        assert_eq!(submitted[1].origin, SourceOrigin::LinkSwiftGopeed);
        assert_eq!(submitted[1].filename.as_deref(), Some("video.mp4"));
        assert_eq!(submitted[2].origin, SourceOrigin::LinkSwiftIdm);
        assert_eq!(submitted[2].url, url);
        assert_eq!(submitted[2].filename.as_deref(), Some("中文资料.pdf"));
        assert_eq!(submitted[2].headers.get("Cookie").map(String::as_str), Some("k=v"));
        assert_eq!(submitted[2].headers.get("Referer").map(String::as_str), Some("https://pan.baidu.com"));
        drop(submitted);

        // 5. MCP Server Streamable HTTP 2025-03-26 handshake + notifications + 9 tools
        let init_resp = client
            .post(format!("{base}/mcp"))
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "initialize",
                "params": { "protocolVersion": "2025-03-26" }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(init_resp.status(), StatusCode::OK);
        assert!(init_resp.headers().get(MCP_SESSION_HEADER).is_some());
        let mcp_init: Value = init_resp.json().await.unwrap();
        assert_eq!(mcp_init["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(mcp_init["result"]["serverInfo"]["name"], "swiftpull-mcp");

        // Notification must return 202 Accepted with empty body
        let notif_resp = client
            .post(format!("{base}/mcp"))
            .json(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .send()
            .await
            .unwrap();
        assert_eq!(notif_resp.status(), StatusCode::ACCEPTED);

        // GET /mcp -> 405 Method Not Allowed, DELETE /mcp -> 204 No Content
        let get_resp = client.get(format!("{base}/mcp")).send().await.unwrap();
        assert_eq!(get_resp.status(), StatusCode::METHOD_NOT_ALLOWED);
        let del_resp = client.delete(format!("{base}/mcp")).send().await.unwrap();
        assert_eq!(del_resp.status(), StatusCode::NO_CONTENT);

        // ping & tools/list (9 tools)
        let ping_val: Value = client
            .post(format!("{base}/mcp"))
            .json(&json!({ "jsonrpc": "2.0", "id": 101, "method": "ping" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ping_val["result"], json!({}));

        let list_tools: Value = client
            .post(format!("{base}/mcp"))
            .json(&json!({ "jsonrpc": "2.0", "id": 102, "method": "tools/list", "params": {} }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(list_tools["result"]["tools"].as_array().unwrap().len(), 9);

        let mcp_call: Value = client
            .post(format!("{base}/mcp"))
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": {
                    "name": "swiftpull_add_download",
                    "arguments": {
                        "url": "https://example.com/mcp-file.zip",
                        "threads": 32,
                        "headers": { "Referer": "https://example.com/" }
                    }
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(mcp_call["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("gid-4"));

        let batch_call: Value = client
            .post(format!("{base}/mcp"))
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 12,
                "method": "tools/call",
                "params": {
                    "name": "swiftpull_batch_download",
                    "arguments": {
                        "urls": ["https://example.com/a.bin", "https://example.com/b.bin"]
                    }
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(batch_call["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("\"submitted_count\":2"));

        // 6. Remote Drop PIN auth & submit
        let drop_bad: Value = client
            .post(format!("{base}/api/v1/drop"))
            .json(&json!({ "url": "https://example.com/mob.zip", "pin": "0000" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(drop_bad["ok"], false);

        let drop_ok: Value = client
            .post(format!("{base}/api/v1/drop"))
            .json(&json!({ "url": "https://example.com/mob.zip", "pin": "2026" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(drop_ok["ok"], true);
        assert_eq!(drop_ok["task_id"], "gid-7");

        handle.stop();
    }
}
