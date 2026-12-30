use core_model::{AppResult, MediaFormatItem, MediaProbeResult, SwiftPullError, WebDavConfig};
use reqwest::{Client, Proxy};
use serde_json::Value;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub const TRACKER_SOURCES: &[&str] = &[
    "https://raw.githubusercontent.com/XIU2/TrackersListCollection/master/best.txt",
    "https://raw.githubusercontent.com/ngosang/trackerslist/master/trackers_best.txt",
    "https://cf.trackerslist.com/best.txt",
];

pub async fn fetch_live_trackers(proxy_url: Option<&str>) -> AppResult<Vec<String>> {
    let mut builder = Client::builder().timeout(Duration::from_secs(10));
    if let Some(p) = proxy_url.filter(|s| !s.trim().is_empty()) {
        if let Ok(px) = Proxy::all(p.trim()) {
            builder = builder.proxy(px);
        }
    }
    let client = builder
        .build()
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for &src in TRACKER_SOURCES {
        if let Ok(resp) = client.get(src).send().await {
            if resp.status().is_success() {
                if let Ok(text) = resp.text().await {
                    for line in text.lines() {
                        let t = line.trim();
                        if (t.starts_with("udp://")
                            || t.starts_with("http://")
                            || t.starts_with("https://"))
                            && seen.insert(t.to_string())
                        {
                            out.push(t.to_string());
                        }
                    }
                }
            }
        }
        if out.len() >= 100 {
            break;
        }
    }
    if out.is_empty() {
        return Err(SwiftPullError::Network(
            "无法拉取公共 Tracker 列表，请检查网络或代理设置".to_string(),
        ));
    }
    out.truncate(120);
    Ok(out)
}

pub fn parse_ytdlp_probe_json(url: &str, json_str: &str) -> AppResult<MediaProbeResult> {
    let v: Value = serde_json::from_str(json_str).map_err(|e| SwiftPullError::Parser {
        parser: "yt-dlp".into(),
        message: e.to_string(),
    })?;
    let title = v
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("未命名媒体")
        .to_string();
    let uploader = v
        .get("uploader")
        .or_else(|| v.get("channel"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let duration_secs = v.get("duration").and_then(Value::as_f64).map(|d| d as u64);
    let thumbnail = v
        .get("thumbnail")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let mut formats = vec![
        MediaFormatItem {
            format_id: "bestvideo+bestaudio/best".to_string(),
            ext: "mp4".to_string(),
            resolution: "最高画质 (自动合并)".to_string(),
            filesize: None,
            vcodec: "auto".to_string(),
            acodec: "auto".to_string(),
            note: "推荐".to_string(),
        },
        MediaFormatItem {
            format_id: "bestvideo[height<=1080]+bestaudio/best[height<=1080]".to_string(),
            ext: "mp4".to_string(),
            resolution: "1080P 全高清".to_string(),
            filesize: None,
            vcodec: "auto".to_string(),
            acodec: "auto".to_string(),
            note: "均衡".to_string(),
        },
        MediaFormatItem {
            format_id: "bestaudio/best".to_string(),
            ext: "mp3".to_string(),
            resolution: "仅音频 (MP3)".to_string(),
            filesize: None,
            vcodec: "none".to_string(),
            acodec: "mp3".to_string(),
            note: "纯音频".to_string(),
        },
    ];

    if let Some(arr) = v.get("formats").and_then(Value::as_array) {
        let mut seen = std::collections::HashSet::new();
        for f in arr.iter().rev() {
            let fid = f
                .get("format_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if fid.is_empty() || !seen.insert(fid.clone()) {
                continue;
            }
            let ext = f
                .get("ext")
                .and_then(Value::as_str)
                .unwrap_or("mp4")
                .to_string();
            let vcodec = f
                .get("vcodec")
                .and_then(Value::as_str)
                .unwrap_or("none")
                .to_string();
            let acodec = f
                .get("acodec")
                .and_then(Value::as_str)
                .unwrap_or("none")
                .to_string();
            let height = f.get("height").and_then(Value::as_u64);
            let resolution = f
                .get("resolution")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .or_else(|| height.map(|h| format!("{h}p")))
                .unwrap_or_else(|| "audio".to_string());
            let filesize = f
                .get("filesize")
                .or_else(|| f.get("filesize_approx"))
                .and_then(Value::as_u64);
            let note = f
                .get("format_note")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if vcodec == "none" && acodec == "none" {
                continue;
            }
            formats.push(MediaFormatItem {
                format_id: fid,
                ext,
                resolution,
                filesize,
                vcodec,
                acodec,
                note,
            });
            if formats.len() >= 18 {
                break;
            }
        }
    }

    Ok(MediaProbeResult {
        url: url.to_string(),
        title,
        uploader,
        duration_secs,
        thumbnail,
        formats,
    })
}

pub async fn probe_media_with_ytdlp(
    ytdlp_exe: &Path,
    url: &str,
    proxy_url: Option<&str>,
) -> AppResult<MediaProbeResult> {
    let exe = ytdlp_exe.to_path_buf();
    let target_url = url.to_string();
    let proxy = proxy_url.map(ToOwned::to_owned);
    tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new(&exe);
        cmd.arg("--dump-single-json")
            .arg("--no-playlist")
            .arg("--no-warnings")
            .arg(&target_url)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(p) = proxy.filter(|s| !s.trim().is_empty()) {
            cmd.arg("--proxy").arg(p);
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd
            .output()
            .map_err(|e| SwiftPullError::Backend {
                backend: "yt-dlp".into(),
                message: e.to_string(),
            })?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(SwiftPullError::Backend {
                backend: "yt-dlp".into(),
                message: if err.is_empty() {
                    format!("exit code {:?}", out.status.code())
                } else {
                    err
                },
            });
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        parse_ytdlp_probe_json(&target_url, &stdout)
    })
    .await
    .map_err(|e| SwiftPullError::Backend {
        backend: "yt-dlp".into(),
        message: e.to_string(),
    })?
}

pub async fn download_media_with_ytdlp(
    ytdlp_exe: &Path,
    ffmpeg_dir: Option<&Path>,
    url: &str,
    format_id: &str,
    embed_subs: bool,
    save_dir: &Path,
    proxy_url: Option<&str>,
) -> AppResult<String> {
    let exe = ytdlp_exe.to_path_buf();
    let ffmpeg = ffmpeg_dir.map(Path::to_path_buf);
    let target_url = url.to_string();
    let fmt = format_id.to_string();
    let dir = save_dir.to_path_buf();
    let proxy = proxy_url.map(ToOwned::to_owned);
    tokio::task::spawn_blocking(move || {
        fs::create_dir_all(&dir).map_err(|e| SwiftPullError::Io(e.to_string()))?;
        let mut cmd = Command::new(&exe);
        cmd.arg("-f")
            .arg(&fmt)
            .arg("--no-playlist")
            .arg("--newline")
            .arg("-P")
            .arg(&dir)
            .arg("-o")
            .arg("%(title)s.%(ext)s")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if fmt == "bestaudio/best" {
            cmd.arg("-x").arg("--audio-format").arg("mp3");
        } else {
            cmd.arg("--merge-output-format").arg("mp4");
        }
        if embed_subs {
            cmd.arg("--write-subs")
                .arg("--write-auto-subs")
                .arg("--embed-subs")
                .arg("--sub-langs")
                .arg("zh.*,en.*");
        }
        if let Some(ff) = ffmpeg {
            if ff.exists() {
                cmd.arg("--ffmpeg-location").arg(ff);
            }
        }
        if let Some(p) = proxy.filter(|s| !s.trim().is_empty()) {
            cmd.arg("--proxy").arg(p);
        }
        cmd.arg(&target_url);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd.output().map_err(|e| SwiftPullError::Backend {
            backend: "yt-dlp".into(),
            message: e.to_string(),
        })?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(SwiftPullError::Backend {
                backend: "yt-dlp".into(),
                message: err,
            });
        }
        Ok(format!("媒体下载完成，已保存至 {}", dir.to_string_lossy()))
    })
    .await
    .map_err(|e| SwiftPullError::Backend {
        backend: "yt-dlp".into(),
        message: e.to_string(),
    })?
}

/// Extracts a `.zip` archive into a sibling directory named after the archive stem.
pub fn extract_zip_archive(zip_path: &Path, delete_source: bool) -> AppResult<PathBuf> {
    let stem = zip_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "extracted".to_string());
    let parent = zip_path.parent().unwrap_or_else(|| Path::new("."));
    let target_dir = parent.join(stem);
    fs::create_dir_all(&target_dir).map_err(|e| SwiftPullError::Io(e.to_string()))?;

    let file = File::open(zip_path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| SwiftPullError::Io(format!("ZIP 读取失败: {e}")))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| SwiftPullError::Io(e.to_string()))?;
        let Some(rel_path) = entry.enclosed_name() else {
            continue;
        };
        let out_path = target_dir.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
        } else {
            if let Some(p) = out_path.parent() {
                fs::create_dir_all(p).map_err(|e| SwiftPullError::Io(e.to_string()))?;
            }
            let mut out_file =
                File::create(&out_path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
            io::copy(&mut entry, &mut out_file).map_err(|e| SwiftPullError::Io(e.to_string()))?;
        }
    }
    drop(archive);
    if delete_source {
        let _ = fs::remove_file(zip_path);
    }
    Ok(target_dir)
}

/// Uploads a local completed file to a WebDAV endpoint via HTTP PUT.
pub async fn upload_to_webdav(cfg: &WebDavConfig, local_file: &Path) -> AppResult<String> {
    if !cfg.enabled || cfg.base_url.trim().is_empty() {
        return Err(SwiftPullError::InvalidInput("WebDAV 未启用或地址为空".into()));
    }
    let filename = local_file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file.bin".to_string());
    let base = cfg.base_url.trim().trim_end_matches('/');
    let url = format!("{base}/{filename}");
    let bytes = tokio::fs::read(local_file)
        .await
        .map_err(|e| SwiftPullError::Io(e.to_string()))?;
    let client = Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    let mut req = client.put(&url).body(bytes);
    if !cfg.username.trim().is_empty() {
        req = req.basic_auth(cfg.username.trim(), Some(cfg.password.as_str()));
    }
    let resp = req
        .send()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(SwiftPullError::Network(format!(
            "WebDAV 上传失败: HTTP {}",
            resp.status()
        )));
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn extracts_zip_archive_safely_and_optionally_deletes_source() {
        let dir = std::env::temp_dir().join(format!("swp_unzip_{}", core_model::new_task_id()));
        fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("bundle.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("hello/world.txt", opts).unwrap();
            zw.write_all(b"swiftpull-ok").unwrap();
            zw.finish().unwrap();
        }
        let out_dir = extract_zip_archive(&zip_path, true).unwrap();
        assert!(!zip_path.exists());
        assert_eq!(
            fs::read_to_string(out_dir.join("hello").join("world.txt")).unwrap(),
            "swiftpull-ok"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn parses_ytdlp_json_formats() {
        let sample = r#"{
            "title": "Rust GPUI Demo",
            "uploader": "SwiftPull",
            "duration": 125.4,
            "formats": [
                { "format_id": "137", "ext": "mp4", "height": 1080, "vcodec": "avc1", "acodec": "none", "filesize": 12345678, "format_note": "1080p" },
                { "format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a", "filesize": 2345678, "format_note": "medium" }
            ]
        }"#;
        let res = parse_ytdlp_probe_json("https://youtube.com/watch?v=demo", sample).unwrap();
        assert_eq!(res.title, "Rust GPUI Demo");
        assert_eq!(res.duration_secs, Some(125));
        assert!(res.formats.len() >= 5);
        assert!(res.formats.iter().any(|f| f.format_id == "137"));
    }
}
