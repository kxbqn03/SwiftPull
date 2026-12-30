use core_model::{AppConfig, AppResult, SwiftPullError, UpdateInfo};
use engine_native::detect_configured_windows_proxy;
use reqwest::{Client, Proxy};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const GITHUB_REPO: &str = "kxbqn03/SwiftPull";
pub const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/kxbqn03/SwiftPull/releases/latest";

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let core = cleaned.split(['-', '+']).next()?.trim();
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

pub fn parse_github_release(val: &Value) -> AppResult<UpdateInfo> {
    let tag_name = val
        .get("tag_name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Updater".to_string(),
            message: "GitHub Release 缺少 tag_name".to_string(),
        })?
        .trim()
        .to_string();
    let version = tag_name.trim_start_matches(['v', 'V']).to_string();
    let release_url = val
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("https://github.com/kxbqn03/SwiftPull/releases/latest")
        .to_string();
    let notes = val
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let published_at = val
        .get("published_at")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let assets = val
        .get("assets")
        .and_then(Value::as_array)
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Updater".to_string(),
            message: "GitHub Release 未包含附件列表".to_string(),
        })?;

    let mut win_asset = None;
    let mut sha_url = None;
    for a in assets {
        let name = a.get("name").and_then(Value::as_str).unwrap_or("");
        let url = a
            .get("browser_download_url")
            .and_then(Value::as_str)
            .unwrap_or("");
        let lower = name.to_ascii_lowercase();
        if lower.ends_with("-windows-x64.zip") && !url.is_empty() {
            win_asset = Some((
                name.to_string(),
                url.to_string(),
                a.get("size").and_then(Value::as_u64),
            ));
        } else if lower.ends_with("-windows-x64.zip.sha256") && !url.is_empty() {
            sha_url = Some(url.to_string());
        }
    }
    let (asset_name, download_url, asset_size) = win_asset.ok_or_else(|| {
        SwiftPullError::NotFound("Release 中未找到 Windows x64 便携包 (*-windows-x64.zip)".to_string())
    })?;

    Ok(UpdateInfo {
        version,
        tag_name,
        release_url,
        notes,
        published_at,
        asset_name,
        download_url,
        asset_size,
        sha256_url: sha_url,
    })
}

fn build_client(proxy_url: Option<&str>, timeout_secs: u64) -> AppResult<Client> {
    let mut builder = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout_secs))
        .redirect(reqwest::redirect::Policy::limited(10));
    if let Some(p) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let proxy = Proxy::all(p).map_err(|e| SwiftPullError::InvalidInput(e.to_string()))?;
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|e| SwiftPullError::Network(e.to_string()))
}

fn resolve_proxy_candidates(cfg: &AppConfig) -> Vec<Option<String>> {
    let mut out = Vec::new();
    if let Some(p) = cfg
        .proxy_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        out.push(Some(p.to_string()));
    } else if let Some(auto) = detect_configured_windows_proxy() {
        out.push(Some(auto));
    }
    out.push(None);
    out
}

pub async fn check_for_updates(cfg: &AppConfig) -> AppResult<Option<UpdateInfo>> {
    let ua = format!("SwiftPull/{}", core_model::APP_VERSION);
    let mut last_err = None;
    for proxy in resolve_proxy_candidates(cfg) {
        let client = match build_client(proxy.as_deref(), 15) {
            Ok(c) => c,
            Err(e) => {
                last_err = Some(e);
                continue;
            }
        };
        let resp = client
            .get(GITHUB_LATEST_RELEASE_API)
            .header("User-Agent", &ua)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => {
                let val: Value = r.json().await.map_err(|e| SwiftPullError::Parser {
                    parser: "Updater".to_string(),
                    message: e.to_string(),
                })?;
                let info = parse_github_release(&val)?;
                if is_newer_version(core_model::APP_VERSION, &info.version) {
                    return Ok(Some(info));
                }
                return Ok(None);
            }
            Ok(r) => {
                last_err = Some(SwiftPullError::Network(format!(
                    "GitHub API 返回 HTTP {}",
                    r.status()
                )));
            }
            Err(e) => {
                last_err = Some(SwiftPullError::Network(e.to_string()));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| SwiftPullError::Network("检查更新失败".to_string())))
}

pub async fn download_and_stage_update<F>(
    info: &UpdateInfo,
    cfg: &AppConfig,
    mut on_progress: F,
) -> AppResult<PathBuf>
where
    F: FnMut(u64, Option<u64>),
{
    let work_dir = std::env::temp_dir().join(format!("swiftpull-update-{}", info.version));
    let stage_dir = work_dir.join("stage");
    let _ = fs::remove_dir_all(&work_dir);
    fs::create_dir_all(&stage_dir).map_err(|e| SwiftPullError::Io(e.to_string()))?;

    let mut candidates: Vec<(String, Option<String>, &'static str)> = Vec::new();
    let explicit_or_auto = cfg
        .proxy_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(detect_configured_windows_proxy);
    if let Some(p) = explicit_or_auto.clone() {
        candidates.push((info.download_url.clone(), Some(p), "proxy-official"));
    }
    for m in &cfg.github_mirrors {
        let trimmed = m.trim();
        if !trimmed.is_empty() {
            let prefix = if trimmed.ends_with('/') {
                trimmed.to_string()
            } else {
                format!("{trimmed}/")
            };
            candidates.push((
                format!("{prefix}{}", info.download_url),
                None,
                "mirror-direct",
            ));
        }
    }
    candidates.push((info.download_url.clone(), None, "official-direct"));

    let zip_path = work_dir.join(&info.asset_name);
    let mut errors = Vec::new();
    let mut downloaded_ok = false;

    for (url, proxy, label) in candidates {
        let client = match build_client(proxy.as_deref(), 180) {
            Ok(c) => c,
            Err(e) => {
                errors.push(format!("{label}: {e}"));
                continue;
            }
        };
        match download_stream(&client, &url, &zip_path, info.asset_size, &mut on_progress).await {
            Ok(()) => {
                downloaded_ok = true;
                break;
            }
            Err(e) => {
                errors.push(format!("{label}: {e}"));
                let _ = fs::remove_file(&zip_path);
            }
        }
    }

    if !downloaded_ok {
        return Err(SwiftPullError::Network(format!(
            "下载更新包失败: {}",
            errors.join(" | ")
        )));
    }

    let zip_bytes = fs::read(&zip_path).map_err(|e| SwiftPullError::Io(e.to_string()))?;

    if let Some(sha_url) = &info.sha256_url {
        if let Some(expected_sha) = fetch_expected_sha256(sha_url, cfg).await {
            let actual_sha = hex::encode(Sha256::digest(&zip_bytes));
            if !actual_sha.eq_ignore_ascii_case(&expected_sha) {
                return Err(SwiftPullError::HashMismatch {
                    expected: expected_sha,
                    actual: actual_sha,
                });
            }
        }
    }

    extract_update_files(&zip_bytes, &stage_dir)?;
    let _ = fs::remove_file(&zip_path);
    Ok(stage_dir)
}

async fn download_stream<F>(
    client: &Client,
    url: &str,
    dest: &Path,
    expected_size: Option<u64>,
    on_progress: &mut F,
) -> AppResult<()>
where
    F: FnMut(u64, Option<u64>),
{
    let mut resp = client
        .get(url)
        .header("User-Agent", format!("SwiftPull/{}", core_model::APP_VERSION))
        .send()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(SwiftPullError::Network(format!("HTTP {}", resp.status())));
    }
    let total = resp.content_length().or(expected_size);
    let mut file = File::create(dest).map_err(|e| SwiftPullError::Io(e.to_string()))?;
    let mut downloaded = 0u64;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?
    {
        file.write_all(&chunk)
            .map_err(|e| SwiftPullError::Io(e.to_string()))?;
        downloaded += chunk.len() as u64;
        on_progress(downloaded, total);
    }
    file.flush().map_err(|e| SwiftPullError::Io(e.to_string()))?;
    Ok(())
}

async fn fetch_expected_sha256(sha_url: &str, cfg: &AppConfig) -> Option<String> {
    let mut urls: Vec<(String, Option<String>)> = Vec::new();
    let proxy = cfg
        .proxy_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(detect_configured_windows_proxy);
    if let Some(p) = proxy {
        urls.push((sha_url.to_string(), Some(p)));
    }
    for m in &cfg.github_mirrors {
        let t = m.trim();
        if !t.is_empty() {
            let prefix = if t.ends_with('/') {
                t.to_string()
            } else {
                format!("{t}/")
            };
            urls.push((format!("{prefix}{sha_url}"), None));
        }
    }
    urls.push((sha_url.to_string(), None));

    for (u, p) in urls {
        if let Ok(client) = build_client(p.as_deref(), 15) {
            if let Ok(resp) = client
                .get(&u)
                .header("User-Agent", format!("SwiftPull/{}", core_model::APP_VERSION))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(text) = resp.text().await {
                        if let Some(tok) = text
                            .split_whitespace()
                            .find(|w| w.len() == 64 && w.chars().all(|c| c.is_ascii_hexdigit()))
                        {
                            return Some(tok.to_ascii_lowercase());
                        }
                    }
                }
            }
        }
    }
    None
}

fn extract_update_files(zip_bytes: &[u8], stage_dir: &Path) -> AppResult<()> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| {
        SwiftPullError::Parser {
            parser: "Updater".to_string(),
            message: format!("解压更新包失败: {e}"),
        }
    })?;
    let mut found_exe = false;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| SwiftPullError::Parser {
            parser: "Updater".to_string(),
            message: e.to_string(),
        })?;
        if entry.is_dir() {
            continue;
        }
        let norm = entry.name().replace('\\', "/").to_ascii_lowercase();
        let file_name = norm.rsplit('/').next().unwrap_or(&norm);
        if file_name == "swiftpull-app.exe" || file_name == "swiftpull.exe" {
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry
                .read_to_end(&mut buf)
                .map_err(|e| SwiftPullError::Io(e.to_string()))?;
            fs::write(stage_dir.join("swiftpull-app.exe"), &buf)
                .map_err(|e| SwiftPullError::Io(e.to_string()))?;
            found_exe = true;
        } else if file_name == "aria2c.exe" {
            let engines_dir = stage_dir.join("engines");
            fs::create_dir_all(&engines_dir).map_err(|e| SwiftPullError::Io(e.to_string()))?;
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry
                .read_to_end(&mut buf)
                .map_err(|e| SwiftPullError::Io(e.to_string()))?;
            fs::write(engines_dir.join("aria2c.exe"), &buf)
                .map_err(|e| SwiftPullError::Io(e.to_string()))?;
        }
    }
    if !found_exe {
        return Err(SwiftPullError::NotFound(
            "更新包内未找到 swiftpull-app.exe".to_string(),
        ));
    }
    Ok(())
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub fn spawn_windows_self_updater(staged_dir: &Path) -> AppResult<()> {
    let current_exe = std::env::current_exe().map_err(|e| SwiftPullError::Io(e.to_string()))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| SwiftPullError::Io("无法获取当前程序目录".to_string()))?;
    let pid = std::process::id();
    let script_path = staged_dir
        .parent()
        .unwrap_or(staged_dir)
        .join("apply_update.ps1");
    let new_exe = staged_dir.join("swiftpull-app.exe");
    let new_aria2 = staged_dir.join("engines").join("aria2c.exe");
    let target_engines = exe_dir.join("engines");
    let cleanup_dir = staged_dir.parent().unwrap_or(staged_dir);

    let script = format!(
        r#"$ErrorActionPreference = 'SilentlyContinue'
$pidToWait = {pid}
for ($i = 0; $i -lt 60; $i++) {{
    if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{ break }}
    Start-Sleep -Milliseconds 250
}}
Start-Sleep -Milliseconds 400
Copy-Item -Path {new_exe} -Destination {current_exe} -Force
if ((Test-Path {new_aria2}) -and (Test-Path {target_engines})) {{
    Copy-Item -Path {new_aria2} -Destination {dst_aria2} -Force
}}
Start-Process -FilePath {current_exe} -WorkingDirectory {exe_dir}
Start-Sleep -Seconds 2
Remove-Item -Path {cleanup_dir} -Recurse -Force -ErrorAction SilentlyContinue
"#,
        pid = pid,
        new_exe = ps_quote(&new_exe.to_string_lossy()),
        current_exe = ps_quote(&current_exe.to_string_lossy()),
        new_aria2 = ps_quote(&new_aria2.to_string_lossy()),
        target_engines = ps_quote(&target_engines.to_string_lossy()),
        dst_aria2 = ps_quote(&target_engines.join("aria2c.exe").to_string_lossy()),
        exe_dir = ps_quote(&exe_dir.to_string_lossy()),
        cleanup_dir = ps_quote(&cleanup_dir.to_string_lossy()),
    );
    fs::write(&script_path, script.as_bytes()).map_err(|e| SwiftPullError::Io(e.to_string()))?;

    let mut cmd = Command::new("powershell.exe");
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .arg("-NoProfile")
        .arg("-ExecutionPolicy")
        .arg("Bypass")
        .arg("-WindowStyle")
        .arg("Hidden")
        .arg("-File")
        .arg(&script_path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
        .map_err(|e| SwiftPullError::Io(format!("启动更新器失败: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn semver_comparison_handles_v_prefix_and_ordering() {
        assert_eq!(parse_semver("v0.1.1"), Some((0, 1, 1)));
        assert_eq!(parse_semver("1.2.3-beta.1"), Some((1, 2, 3)));
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.9", "0.2.0"));
        assert!(!is_newer_version("0.1.1", "v0.1.1"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
    }

    #[test]
    fn parses_github_release_json_and_picks_windows_zip() {
        let payload = json!({
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/kxbqn03/SwiftPull/releases/tag/v0.2.0",
            "body": "Bug fixes and faster updates",
            "published_at": "2026-12-30T10:00:00Z",
            "assets": [
                {
                    "name": "SwiftPull-v0.2.0-windows-x64.zip",
                    "browser_download_url": "https://github.com/kxbqn03/SwiftPull/releases/download/v0.2.0/SwiftPull-v0.2.0-windows-x64.zip",
                    "size": 16000000
                },
                {
                    "name": "SwiftPull-v0.2.0-windows-x64.zip.sha256",
                    "browser_download_url": "https://github.com/kxbqn03/SwiftPull/releases/download/v0.2.0/SwiftPull-v0.2.0-windows-x64.zip.sha256",
                    "size": 100
                }
            ]
        });
        let info = parse_github_release(&payload).unwrap();
        assert_eq!(info.version, "0.2.0");
        assert_eq!(info.tag_name, "v0.2.0");
        assert_eq!(info.asset_name, "SwiftPull-v0.2.0-windows-x64.zip");
        assert_eq!(info.asset_size, Some(16000000));
        assert!(info.sha256_url.is_some());
    }
}
