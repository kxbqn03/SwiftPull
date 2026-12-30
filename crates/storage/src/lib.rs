use base64::Engine as _;
use chrono::{DateTime, Utc};
use core_model::{
    AppConfig, AppResult, BackendKind, DownloadTask, HashSpec, IncomingPushLog, SegmentState,
    SegmentStatus, SourceOrigin, SwiftPullError, TaskCategory, TaskId, TaskStatus,
};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn default_app_data_dir() -> PathBuf {
    if let Some(proj) = directories::ProjectDirs::from("com", "swiftpull", "SwiftPull") {
        return proj.config_dir().to_path_buf();
    }
    std::env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join("SwiftPull"))
        .unwrap_or_else(|| PathBuf::from(".swiftpull"))
}

#[derive(Clone)]
pub struct Storage {
    conn: Arc<Mutex<Connection>>,
}

impl Storage {
    pub fn open(db_path: &Path) -> AppResult<Self> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        }
        let conn =
            Connection::open(db_path).map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let storage = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        storage.init_schema()?;
        Ok(storage)
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let conn =
            Connection::open_in_memory().map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let storage = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        storage.init_schema()?;
        Ok(storage)
    }

    fn init_schema(&self) -> AppResult<()> {
        let conn = self.conn.lock();
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS tasks (
                id TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                mirror_urls_json TEXT NOT NULL DEFAULT '[]',
                filename TEXT NOT NULL,
                save_dir TEXT NOT NULL,
                headers_json TEXT NOT NULL DEFAULT '{}',
                threads INTEGER NOT NULL DEFAULT 16,
                backend TEXT NOT NULL,
                origin TEXT NOT NULL,
                proxy TEXT,
                expected_hash_json TEXT,
                status TEXT NOT NULL,
                total_bytes INTEGER,
                downloaded_bytes INTEGER NOT NULL DEFAULT 0,
                speed_bps INTEGER NOT NULL DEFAULT 0,
                eta_secs INTEGER,
                active_threads INTEGER NOT NULL DEFAULT 0,
                etag TEXT,
                last_modified TEXT,
                range_supported INTEGER NOT NULL DEFAULT 0,
                external_gid TEXT,
                error TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                category TEXT NOT NULL DEFAULT 'other',
                priority INTEGER NOT NULL DEFAULT 0,
                route_reason TEXT,
                auto_failover_count INTEGER NOT NULL DEFAULT 0,
                queue_id TEXT NOT NULL DEFAULT 'default',
                bt_selected_files TEXT,
                bt_sequential INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS segments (
                task_id TEXT NOT NULL,
                seg_index INTEGER NOT NULL,
                start_offset INTEGER NOT NULL,
                end_offset INTEGER NOT NULL,
                downloaded INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL,
                PRIMARY KEY (task_id, seg_index),
                FOREIGN KEY (task_id) REFERENCES tasks(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS push_logs (
                id TEXT PRIMARY KEY,
                protocol TEXT NOT NULL,
                origin TEXT NOT NULL,
                filename TEXT NOT NULL,
                url TEXT NOT NULL,
                task_id TEXT,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            ",
        )
        .map_err(|e| SwiftPullError::Storage(e.to_string()))?;

        // Idempotent column migrations for existing v0.1.x databases
        let mut existing_cols = std::collections::HashSet::new();
        {
            let mut stmt = conn
                .prepare("PRAGMA table_info(tasks)")
                .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(1))
                .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
            for r in rows {
                if let Ok(name) = r {
                    existing_cols.insert(name);
                }
            }
        }
        let migrations = [
            ("category", "ALTER TABLE tasks ADD COLUMN category TEXT NOT NULL DEFAULT 'other'"),
            ("priority", "ALTER TABLE tasks ADD COLUMN priority INTEGER NOT NULL DEFAULT 0"),
            ("route_reason", "ALTER TABLE tasks ADD COLUMN route_reason TEXT"),
            ("auto_failover_count", "ALTER TABLE tasks ADD COLUMN auto_failover_count INTEGER NOT NULL DEFAULT 0"),
            ("queue_id", "ALTER TABLE tasks ADD COLUMN queue_id TEXT NOT NULL DEFAULT 'default'"),
            ("bt_selected_files", "ALTER TABLE tasks ADD COLUMN bt_selected_files TEXT"),
            ("bt_sequential", "ALTER TABLE tasks ADD COLUMN bt_sequential INTEGER NOT NULL DEFAULT 0"),
        ];
        for (col, sql) in migrations {
            if !existing_cols.contains(col) {
                conn.execute(sql, [])
                    .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
            }
        }
        Ok(())
    }

    pub fn upsert_task(&self, task: &DownloadTask) -> AppResult<()> {
        let conn = self.conn.lock();
        let mirror_urls_json = serde_json::to_string(&task.mirror_urls)
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let headers_json = serde_json::to_string(&task.headers)
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let expected_hash_json = task
            .expected_hash
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let backend_str = enum_to_string(&task.backend)?;
        let origin_str = enum_to_string(&task.origin)?;
        let status_str = enum_to_string(&task.status)?;
        let category_str = enum_to_string(&task.category)?;

        conn.execute(
            "
            INSERT INTO tasks (
                id, url, mirror_urls_json, filename, save_dir, headers_json, threads,
                backend, origin, proxy, expected_hash_json, status, total_bytes,
                downloaded_bytes, speed_bps, eta_secs, active_threads, etag,
                last_modified, range_supported, external_gid, error, created_at, updated_at,
                category, priority, route_reason, auto_failover_count,
                queue_id, bt_selected_files, bt_sequential
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31)
            ON CONFLICT(id) DO UPDATE SET
                url = excluded.url,
                mirror_urls_json = excluded.mirror_urls_json,
                filename = excluded.filename,
                save_dir = excluded.save_dir,
                headers_json = excluded.headers_json,
                threads = excluded.threads,
                backend = excluded.backend,
                origin = excluded.origin,
                proxy = excluded.proxy,
                expected_hash_json = excluded.expected_hash_json,
                status = excluded.status,
                total_bytes = excluded.total_bytes,
                downloaded_bytes = excluded.downloaded_bytes,
                speed_bps = excluded.speed_bps,
                eta_secs = excluded.eta_secs,
                active_threads = excluded.active_threads,
                etag = excluded.etag,
                last_modified = excluded.last_modified,
                range_supported = excluded.range_supported,
                external_gid = excluded.external_gid,
                error = excluded.error,
                updated_at = excluded.updated_at,
                category = excluded.category,
                priority = excluded.priority,
                route_reason = excluded.route_reason,
                auto_failover_count = excluded.auto_failover_count,
                queue_id = excluded.queue_id,
                bt_selected_files = excluded.bt_selected_files,
                bt_sequential = excluded.bt_sequential
            ",
            params![
                task.id,
                task.url,
                mirror_urls_json,
                task.filename,
                task.save_dir.to_string_lossy().to_string(),
                headers_json,
                task.threads as i64,
                backend_str,
                origin_str,
                task.proxy,
                expected_hash_json,
                status_str,
                task.total_bytes.map(|v| v as i64),
                task.downloaded_bytes as i64,
                task.speed_bps as i64,
                task.eta_secs.map(|v| v as i64),
                task.active_threads as i64,
                task.etag,
                task.last_modified,
                if task.range_supported { 1i64 } else { 0i64 },
                task.external_gid,
                task.error,
                task.created_at.to_rfc3339(),
                task.updated_at.to_rfc3339(),
                category_str,
                task.priority as i64,
                task.route_reason,
                task.auto_failover_count as i64,
                task.queue_id,
                task.bt_selected_files,
                if task.bt_sequential { 1i64 } else { 0i64 },
            ],
        )
        .map_err(|e| SwiftPullError::Storage(e.to_string()))?;

        Ok(())
    }

    pub fn replace_segments(&self, task_id: &TaskId, segments: &[SegmentState]) -> AppResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn
            .transaction()
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        tx.execute("DELETE FROM segments WHERE task_id = ?1", params![task_id])
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO segments (task_id, seg_index, start_offset, end_offset, downloaded, status)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )
                .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
            for seg in segments {
                let status_str = enum_to_string(&seg.status)?;
                stmt.execute(params![
                    task_id,
                    seg.index as i64,
                    seg.start as i64,
                    seg.end as i64,
                    seg.downloaded as i64,
                    status_str,
                ])
                .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
            }
        }
        tx.commit()
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;

        Ok(())
    }

    pub fn load_segments(&self, task_id: &TaskId) -> AppResult<Vec<SegmentState>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT seg_index, start_offset, end_offset, downloaded, status
                 FROM segments WHERE task_id = ?1 ORDER BY seg_index ASC",
            )
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![task_id], |row| {
                let status_str: String = row.get(4)?;
                let status: SegmentStatus =
                    string_to_enum(&status_str).unwrap_or(SegmentStatus::Pending);
                Ok(SegmentState {
                    index: row.get::<_, i64>(0)? as u32,
                    start: row.get::<_, i64>(1)? as u64,
                    end: row.get::<_, i64>(2)? as u64,
                    downloaded: row.get::<_, i64>(3)? as u64,
                    status,
                })
            })
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| SwiftPullError::Storage(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn get_task(&self, task_id: &TaskId) -> AppResult<Option<DownloadTask>> {
        let task = {
            let conn = self.conn.lock();
            let mut stmt = conn
                .prepare(
                    "SELECT id, url, mirror_urls_json, filename, save_dir, headers_json, threads,
                            backend, origin, proxy, expected_hash_json, status, total_bytes,
                            downloaded_bytes, speed_bps, eta_secs, active_threads, etag,
                            last_modified, range_supported, external_gid, error, created_at, updated_at,
                            category, priority, route_reason, auto_failover_count,
                            queue_id, bt_selected_files, bt_sequential
                     FROM tasks WHERE id = ?1",
                )
                .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
            stmt.query_row(params![task_id], row_to_task)
                .optional()
                .map_err(|e| SwiftPullError::Storage(e.to_string()))?
        };
        if let Some(mut t) = task {
            t.segments = self.load_segments(&t.id)?;
            Ok(Some(t))
        } else {
            Ok(None)
        }
    }

    pub fn list_tasks(&self) -> AppResult<Vec<DownloadTask>> {
        let mut tasks = {
            let conn = self.conn.lock();
            let mut stmt = conn
                .prepare(
                    "SELECT id, url, mirror_urls_json, filename, save_dir, headers_json, threads,
                            backend, origin, proxy, expected_hash_json, status, total_bytes,
                            downloaded_bytes, speed_bps, eta_secs, active_threads, etag,
                            last_modified, range_supported, external_gid, error, created_at, updated_at,
                            category, priority, route_reason, auto_failover_count,
                            queue_id, bt_selected_files, bt_sequential
                     FROM tasks ORDER BY created_at DESC",
                )
                .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], row_to_task)
                .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
            let mut list = Vec::new();
            for r in rows {
                list.push(r.map_err(|e| SwiftPullError::Storage(e.to_string()))?);
            }
            list
        };
        for task in &mut tasks {
            task.segments = self.load_segments(&task.id)?;
        }
        Ok(tasks)
    }

    pub fn delete_task(&self, task_id: &TaskId) -> AppResult<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM tasks WHERE id = ?1", params![task_id])
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;

        Ok(())
    }

    pub fn append_push_log(&self, entry: &IncomingPushLog) -> AppResult<()> {
        let conn = self.conn.lock();
        let origin_str = enum_to_string(&entry.origin)?;
        conn.execute(
            "INSERT INTO push_logs (id, protocol, origin, filename, url, task_id, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                entry.id,
                entry.protocol,
                origin_str,
                entry.filename,
                entry.url,
                entry.task_id,
                entry.status,
                entry.created_at.to_rfc3339(),
            ],
        )
        .map_err(|e| SwiftPullError::Storage(e.to_string()))?;

        Ok(())
    }

    pub fn list_push_logs(&self, limit: usize) -> AppResult<Vec<IncomingPushLog>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT id, protocol, origin, filename, url, task_id, status, created_at
                 FROM push_logs ORDER BY created_at DESC LIMIT ?1",
            )
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                let origin_str: String = row.get(2)?;
                let created_str: String = row.get(7)?;
                Ok(IncomingPushLog {
                    id: row.get(0)?,
                    protocol: row.get(1)?,
                    origin: string_to_enum(&origin_str).unwrap_or(SourceOrigin::Manual),
                    filename: row.get(3)?,
                    url: row.get(4)?,
                    task_id: row.get(5)?,
                    status: row.get(6)?,
                    created_at: DateTime::parse_from_rfc3339(&created_str)
                        .map(|d| d.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now()),
                })
            })
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| SwiftPullError::Storage(e.to_string()))?);
        }
        Ok(out)
    }
}

fn row_to_task(row: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadTask> {
    let mirror_urls_json: String = row.get(2)?;
    let headers_json: String = row.get(5)?;
    let backend_str: String = row.get(7)?;
    let origin_str: String = row.get(8)?;
    let expected_hash_json: Option<String> = row.get(10)?;
    let status_str: String = row.get(11)?;
    let created_str: String = row.get(22)?;
    let updated_str: String = row.get(23)?;

    let mirror_urls: Vec<String> = serde_json::from_str(&mirror_urls_json).unwrap_or_default();
    let headers: HashMap<String, String> = serde_json::from_str(&headers_json).unwrap_or_default();
    let backend: BackendKind = string_to_enum(&backend_str).unwrap_or(BackendKind::Native);
    let origin: SourceOrigin = string_to_enum(&origin_str).unwrap_or(SourceOrigin::Manual);
    let expected_hash: Option<HashSpec> =
        expected_hash_json.and_then(|s| serde_json::from_str(&s).ok());
    let status: TaskStatus = string_to_enum(&status_str).unwrap_or(TaskStatus::Paused);
    let category_str: String = row.get(24)?;
    let category: TaskCategory = string_to_enum(&category_str).unwrap_or(TaskCategory::Other);
    let priority: i32 = row.get::<_, i64>(25)? as i32;
    let route_reason: Option<String> = row.get(26)?;
    let auto_failover_count: u8 = row.get::<_, i64>(27)? as u8;
    let queue_id: String = row.get::<_, String>(28).unwrap_or_else(|_| "default".to_string());
    let bt_selected_files: Option<String> = row.get(29).ok().flatten();
    let bt_sequential: bool = row.get::<_, i64>(30).unwrap_or(0) != 0;

    Ok(DownloadTask {
        id: row.get(0)?,
        url: row.get(1)?,
        mirror_urls,
        filename: row.get(3)?,
        save_dir: PathBuf::from(row.get::<_, String>(4)?),
        headers,
        threads: row.get::<_, i64>(6)? as u8,
        backend,
        origin,
        category,
        priority,
        route_reason,
        auto_failover_count,
        queue_id,
        bt_selected_files,
        bt_sequential,
        is_dead_magnet: false,
        waiting_network: false,
        proxy: row.get(9)?,
        expected_hash,
        status,
        total_bytes: row.get::<_, Option<i64>>(12)?.map(|v| v as u64),
        downloaded_bytes: row.get::<_, i64>(13)? as u64,
        speed_bps: row.get::<_, i64>(14)? as u64,
        disk_write_bps: 0,
        peak_speed_bps: 0,
        net_history: Vec::new(),
        disk_history: Vec::new(),
        eta_secs: row.get::<_, Option<i64>>(15)?.map(|v| v as u64),
        active_threads: row.get::<_, i64>(16)? as u8,
        segments: Vec::new(),
        etag: row.get(17)?,
        last_modified: row.get(18)?,
        range_supported: row.get::<_, i64>(19)? != 0,
        external_gid: row.get(20)?,
        error: row.get(21)?,
        created_at: DateTime::parse_from_rfc3339(&created_str)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
        updated_at: DateTime::parse_from_rfc3339(&updated_str)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
    })
}

fn enum_to_string<T: serde::Serialize>(val: &T) -> AppResult<String> {
    let v = serde_json::to_value(val).map_err(|e| SwiftPullError::Storage(e.to_string()))?;
    Ok(v.as_str().unwrap_or_default().to_string())
}

fn string_to_enum<T: serde::de::DeserializeOwned>(s: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(s.to_string())).ok()
}

pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn default_store() -> Self {
        Self {
            path: default_app_data_dir().join("config.toml"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> AppResult<AppConfig> {
        if !self.path.exists() {
            return Ok(AppConfig::default());
        }
        let text =
            fs::read_to_string(&self.path).map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        toml::from_str(&text).map_err(|e| SwiftPullError::Storage(e.to_string()))
    }

    pub fn save(&self, config: &AppConfig) -> AppResult<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        }
        let text =
            toml::to_string_pretty(config).map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        fs::write(&self.path, text).map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        Ok(())
    }
}

pub const SECRET_QUARK_COOKIE: &str = "quark_cookie";
pub const SECRET_BAIDU_COOKIE: &str = "baidu_cookie";
pub const SECRET_RPC_TOKEN: &str = "rpc_token";

#[derive(Clone)]
pub struct SecretStore {
    service: String,
    fallback_path: PathBuf,
}

impl SecretStore {
    pub fn new(service: impl Into<String>, fallback_path: PathBuf) -> Self {
        Self {
            service: service.into(),
            fallback_path,
        }
    }

    pub fn default_store() -> Self {
        Self::new("SwiftPull", default_app_data_dir().join("secrets.bin"))
    }

    pub fn set(&self, key: &str, value: &str) -> AppResult<()> {
        if value.is_empty() {
            if let Ok(entry) = keyring::Entry::new(&self.service, key) {
                let _ = entry.delete_credential();
            }
            return self.remove_fallback(key);
        }
        // Windows CredWrite has a strict blob size limit (~2560 bytes UTF-16), so store
        // short secrets in Credential Manager (with read-back check) and longer cookies
        // in the app-local fallback file.
        if value.len() <= 1024 {
            if let Ok(entry) = keyring::Entry::new(&self.service, key) {
                if entry.set_password(value).is_ok()
                    && entry.get_password().ok().as_deref() == Some(value)
                {
                    let _ = self.remove_fallback(key);
                    return Ok(());
                }
            }
        } else if let Ok(entry) = keyring::Entry::new(&self.service, key) {
            let _ = entry.delete_credential();
        }
        self.set_fallback(key, value)
    }

    pub fn get(&self, key: &str) -> AppResult<Option<String>> {
        if let Ok(entry) = keyring::Entry::new(&self.service, key) {
            if let Ok(v) = entry.get_password() {
                if !v.is_empty() {
                    return Ok(Some(v));
                }
            }
        }
        self.get_fallback(key)
    }

    fn load_fallback_map(&self) -> AppResult<HashMap<String, String>> {
        if !self.fallback_path.exists() {
            return Ok(HashMap::new());
        }
        let raw = fs::read_to_string(&self.fallback_path)
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(raw.trim())
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let xored: Vec<u8> = decoded
            .into_iter()
            .enumerate()
            .map(|(i, b)| b ^ fallback_key_byte(i))
            .collect();
        serde_json::from_slice(&xored).map_err(|e| SwiftPullError::Storage(e.to_string()))
    }

    fn save_fallback_map(&self, map: &HashMap<String, String>) -> AppResult<()> {
        if let Some(parent) = self.fallback_path.parent() {
            fs::create_dir_all(parent).map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        }
        let json = serde_json::to_vec(map).map_err(|e| SwiftPullError::Storage(e.to_string()))?;
        let xored: Vec<u8> = json
            .into_iter()
            .enumerate()
            .map(|(i, b)| b ^ fallback_key_byte(i))
            .collect();
        let encoded = base64::engine::general_purpose::STANDARD.encode(xored);
        fs::write(&self.fallback_path, encoded)
            .map_err(|e| SwiftPullError::Storage(e.to_string()))?;

        Ok(())
    }

    fn set_fallback(&self, key: &str, value: &str) -> AppResult<()> {
        let mut map = self.load_fallback_map().unwrap_or_default();
        if value.is_empty() {
            map.remove(key);
        } else {
            map.insert(key.to_string(), value.to_string());
        }
        self.save_fallback_map(&map)
    }

    fn remove_fallback(&self, key: &str) -> AppResult<()> {
        let mut map = self.load_fallback_map().unwrap_or_default();
        if map.remove(key).is_some() {
            self.save_fallback_map(&map)?;
        }
        Ok(())
    }

    fn get_fallback(&self, key: &str) -> AppResult<Option<String>> {
        let map = self.load_fallback_map().unwrap_or_default();
        Ok(map.get(key).cloned())
    }
}

fn fallback_key_byte(index: usize) -> u8 {
    const MASK: &[u8] = b"SwiftPullLocalKey-v1";
    MASK[index % MASK.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_model::DownloadRequest;

    #[test]
    fn sqlite_task_and_segment_roundtrip() {
        let storage = Storage::open_in_memory().unwrap();
        let mut req = DownloadRequest::new("https://example.com/pkg.zip", PathBuf::from("C:\\DL"));
        req.filename = Some("pkg.zip".into());
        req.headers.insert("Cookie".into(), "a=1".into());
        req.origin = SourceOrigin::QuarkParser;
        let mut task = DownloadTask::from_request("task-1".into(), req);
        task.total_bytes = Some(1024);
        task.downloaded_bytes = 256;
        task.status = TaskStatus::Paused;
        task.range_supported = true;

        storage.upsert_task(&task).unwrap();
        storage
            .replace_segments(
                &task.id,
                &[
                    SegmentState {
                        index: 0,
                        start: 0,
                        end: 511,
                        downloaded: 256,
                        status: SegmentStatus::Active,
                    },
                    SegmentState {
                        index: 1,
                        start: 512,
                        end: 1023,
                        downloaded: 0,
                        status: SegmentStatus::Pending,
                    },
                ],
            )
            .unwrap();

        let loaded = storage.get_task(&task.id).unwrap().unwrap();
        assert_eq!(loaded.filename, "pkg.zip");
        assert_eq!(loaded.origin, SourceOrigin::QuarkParser);
        assert_eq!(loaded.headers.get("Cookie").map(String::as_str), Some("a=1"));
        assert_eq!(loaded.segments.len(), 2);
        assert_eq!(loaded.segments[0].downloaded, 256);

        let all = storage.list_tasks().unwrap();
        assert_eq!(all.len(), 1);
        storage.delete_task(&task.id).unwrap();
        assert!(storage.get_task(&task.id).unwrap().is_none());
    }

    #[test]
    fn config_roundtrip() {
        let dir = std::env::temp_dir().join(format!("swiftpull_cfg_{}", uuid_suffix()));
        let store = ConfigStore::new(dir.join("config.toml"));
        let mut cfg = AppConfig::default();
        cfg.rpc_port = 19999;
        cfg.default_threads = 24;
        store.save(&cfg).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.rpc_port, 19999);
        assert_eq!(loaded.default_threads, 24);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn secret_store_persists_across_instances() {
        let dir = std::env::temp_dir().join(format!("swiftpull_sec_{}", uuid_suffix()));
        let fb = dir.join("secrets.bin");
        let svc = format!("SwiftPullTest-{}", uuid_suffix());
        let s1 = SecretStore::new(&svc, fb.clone());
        let s2 = SecretStore::new(&svc, fb.clone());

        s1.set("short_key", "hello=world").unwrap();
        assert_eq!(s2.get("short_key").unwrap().as_deref(), Some("hello=world"));

        let long_cookie = format!("__pus={}; __puus={}", "a".repeat(900), "b".repeat(1100));
        s1.set("long_key", &long_cookie).unwrap();
        assert_eq!(s2.get("long_key").unwrap().as_deref(), Some(long_cookie.as_str()));

        // Clean up test credentials and temp dir
        s1.set("short_key", "").unwrap();
        s1.set("long_key", "").unwrap();
        assert_eq!(s2.get("short_key").unwrap(), None);
        assert_eq!(s2.get("long_key").unwrap(), None);
        let _ = fs::remove_dir_all(dir);
    }

    fn uuid_suffix() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }
}
