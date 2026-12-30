use core_model::{AppResult, MediaFormatItem, MediaProbeResult, SwiftPullError, WebDavConfig};
use reqwest::{Client, Proxy};
use serde_json::Value;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio_util::sync::CancellationToken;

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

fn short_codec_label(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "none" {
        return String::new();
    }
    if lower.starts_with("avc1") || lower.starts_with("h264") {
        "H.264".to_string()
    } else if lower.starts_with("hev1") || lower.starts_with("hvc1") || lower.starts_with("hevc") || lower.starts_with("h265") {
        "HEVC".to_string()
    } else if lower.starts_with("av01") || lower == "av1" {
        "AV1".to_string()
    } else if lower.starts_with("vp09") || lower.starts_with("vp9") {
        "VP9".to_string()
    } else if lower.starts_with("mp4a") || lower == "aac" {
        "AAC".to_string()
    } else if lower.starts_with("opus") {
        "Opus".to_string()
    } else {
        raw.split('.').next().unwrap_or(raw).to_string()
    }
}

fn format_upload_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() == 8 && s.chars().all(|c| c.is_ascii_digit()) {
        Some(format!("{}-{}-{}", &s[0..4], &s[4..6], &s[6..8]))
    } else if !s.is_empty() {
        Some(s.to_string())
    } else {
        None
    }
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
    let description = v
        .get("description")
        .and_then(Value::as_str)
        .map(|s| {
            let compact = s
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let truncated: String = compact.chars().take(160).collect();
            if compact.chars().count() > 160 {
                format!("{truncated}...")
            } else {
                truncated
            }
        })
        .filter(|s| !s.is_empty());
    let upload_date = v
        .get("upload_date")
        .and_then(Value::as_str)
        .and_then(format_upload_date);
    let view_count = v.get("view_count").and_then(Value::as_u64);

    let mut formats = vec![
        MediaFormatItem {
            format_id: "bestvideo[vcodec^=avc1]+bestaudio[acodec^=mp4a]/bestvideo[ext=mp4][vcodec!^=av01][vcodec!^=hev1][vcodec!^=hvc1]+bestaudio[ext=m4a]/bestvideo+bestaudio/best".to_string(),
            ext: "mp4".to_string(),
            resolution: "最高画质 (通用 H.264)".to_string(),
            filesize: None,
            vcodec: "avc1".to_string(),
            acodec: "mp4a".to_string(),
            note: "优先 H.264+AAC 自动混流，Windows 自带播放器/手机/微信直接可播".to_string(),
            fps: None,
            tbr_kbps: None,
            stream_kind: "推荐 · 全设备兼容".to_string(),
        },
        MediaFormatItem {
            format_id: "bestvideo[height<=1080][vcodec^=avc1]+bestaudio[acodec^=mp4a]/bestvideo[height<=1080]+bestaudio/best[height<=1080]".to_string(),
            ext: "mp4".to_string(),
            resolution: "1080P 全高清 (H.264)".to_string(),
            filesize: None,
            vcodec: "avc1".to_string(),
            acodec: "mp4a".to_string(),
            note: "均衡画质与体积，H.264+AAC 自动混流 MP4".to_string(),
            fps: None,
            tbr_kbps: None,
            stream_kind: "均衡 · 全设备兼容".to_string(),
        },
        MediaFormatItem {
            format_id: "bestvideo+bestaudio/best".to_string(),
            ext: "mp4".to_string(),
            resolution: "原画极限 (含 AV1/HEVC)".to_string(),
            filesize: None,
            vcodec: "auto".to_string(),
            acodec: "auto".to_string(),
            note: "可能为 AV1/HEVC 编码，适合 PotPlayer / VLC 等专业播放器".to_string(),
            fps: None,
            tbr_kbps: None,
            stream_kind: "高压缩 · 需专业播放器".to_string(),
        },
        MediaFormatItem {
            format_id: "bestaudio/best".to_string(),
            ext: "mp3".to_string(),
            resolution: "仅音频 (MP3)".to_string(),
            filesize: None,
            vcodec: "none".to_string(),
            acodec: "mp3".to_string(),
            note: "提取最高音质音轨并转码 MP3".to_string(),
            fps: None,
            tbr_kbps: None,
            stream_kind: "纯音频".to_string(),
        },
    ];

    if let Some(arr) = v.get("formats").and_then(Value::as_array) {
        let mut seen_id = std::collections::HashSet::new();
        let mut by_sig: std::collections::HashMap<
            (String, String, String, String, u32, String),
            (usize, f64, u64),
        > = std::collections::HashMap::new();
        let mut parsed_formats: Vec<MediaFormatItem> = Vec::new();
        for f in arr.iter().rev() {
            let fid = f
                .get("format_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if fid.is_empty() || !seen_id.insert(fid.clone()) {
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
            if vcodec == "none" && acodec == "none" {
                continue;
            }
            let has_video = vcodec != "none" && !vcodec.is_empty();
            let has_audio = acodec != "none" && !acodec.is_empty();
            let stream_kind = match (has_video, has_audio) {
                (true, true) => "音视频合一".to_string(),
                (true, false) => "仅视频(自动混音)".to_string(),
                (false, true) => "仅音频".to_string(),
                (false, false) => continue,
            };
            let height = f.get("height").and_then(Value::as_u64);
            let resolution = f
                .get("resolution")
                .and_then(Value::as_str)
                .filter(|s| *s != "audio only")
                .map(ToOwned::to_owned)
                .or_else(|| height.map(|h| format!("{h}p")))
                .unwrap_or_else(|| if has_video { "视频".into() } else { "音频轨".into() });
            let filesize = f
                .get("filesize")
                .or_else(|| f.get("filesize_approx"))
                .and_then(Value::as_u64);
            let fps = f.get("fps").and_then(Value::as_f64);
            let tbr_kbps = f
                .get("tbr")
                .or_else(|| f.get("vbr"))
                .or_else(|| f.get("abr"))
                .and_then(Value::as_f64);
            let raw_note = f
                .get("format_note")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();

            let vc_short = short_codec_label(&vcodec);
            let ac_short = short_codec_label(&acodec);
            let fps_bucket = fps.map(|x| x.round() as u32).unwrap_or(0);
            let sig = (
                resolution.clone(),
                ext.clone(),
                vc_short.clone(),
                ac_short.clone(),
                fps_bucket,
                stream_kind.clone(),
            );

            let mut details = Vec::new();
            if !vc_short.is_empty() {
                if vc_short == "AV1" || vc_short == "HEVC" {
                    details.push(format!("{vc_short}(需PotPlayer/VLC)"));
                } else if vc_short == "H.264" {
                    details.push("H.264(通用兼容)".to_string());
                } else {
                    details.push(vc_short);
                }
            }
            if !ac_short.is_empty() {
                details.push(ac_short);
            }
            if let Some(fps_val) = fps.filter(|&x| x >= 1.0) {
                details.push(format!("{}fps", fps_val.round() as u32));
            }
            if let Some(br) = tbr_kbps.filter(|&x| x >= 1.0) {
                details.push(format!("{}kbps", br.round() as u32));
            }
            if !raw_note.is_empty() && !details.iter().any(|d| d.eq_ignore_ascii_case(raw_note)) {
                details.push(raw_note.to_string());
            }
            let effective_fid = if has_video && !has_audio {
                format!("{fid}+bestaudio[acodec^=mp4a]/{fid}+bestaudio/best")
            } else {
                fid
            };
            let item = MediaFormatItem {
                format_id: effective_fid,
                ext,
                resolution,
                filesize,
                vcodec,
                acodec,
                note: details.join(" · "),
                fps,
                tbr_kbps,
                stream_kind,
            };
            let score_tbr = tbr_kbps.unwrap_or(0.0);
            let score_sz = filesize.unwrap_or(0);
            if let Some(&(existing_idx, prev_tbr, prev_sz)) = by_sig.get(&sig) {
                if score_tbr > prev_tbr || (score_tbr == prev_tbr && score_sz > prev_sz) {
                    parsed_formats[existing_idx] = item;
                    by_sig.insert(sig, (existing_idx, score_tbr, score_sz));
                }
            } else {
                let idx = parsed_formats.len();
                parsed_formats.push(item);
                by_sig.insert(sig, (idx, score_tbr, score_sz));
            }
        }
        formats.extend(parsed_formats.into_iter().take(15));
    }

    Ok(MediaProbeResult {
        url: url.to_string(),
        title,
        uploader,
        duration_secs,
        thumbnail,
        description,
        upload_date,
        view_count,
        formats,
    })
}

pub async fn fetch_thumbnail_bytes(
    url: &str,
    referer: Option<&str>,
    proxy_url: Option<&str>,
) -> AppResult<Vec<u8>> {
    let mut cb = Client::builder().timeout(Duration::from_secs(10));
    if let Some(p) = proxy_url.filter(|s| !s.trim().is_empty()) {
        if let Ok(px) = Proxy::all(p.trim()) {
            cb = cb.proxy(px);
        }
    }
    let client = cb
        .build()
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    let mut req = client.get(url).header(
        reqwest::header::USER_AGENT,
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
    );
    let eff_ref = if url.contains("hdslb.com") || referer.is_some_and(|r| r.contains("bilibili.com"))
    {
        Some("https://www.bilibili.com/")
    } else {
        referer
    };
    if let Some(r) = eff_ref.filter(|s| !s.trim().is_empty()) {
        req = req.header(reqwest::header::REFERER, r);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(SwiftPullError::Network(format!("封面拉取失败 HTTP {}", resp.status())));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    if bytes.is_empty() || bytes.len() > 6 * 1024 * 1024 {
        return Err(SwiftPullError::InvalidInput("封面体积异常".into()));
    }
    Ok(bytes.to_vec())
}

#[derive(Debug, Clone, Default)]
pub struct MediaDownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,
    pub eta_secs: Option<u64>,
    pub stage_msg: Option<String>,
    pub final_path: Option<PathBuf>,
}

fn parse_opt_num(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("na") || s.eq_ignore_ascii_case("none") {
        return None;
    }
    s.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).map(|v| v as u64)
}

pub fn parse_ytdlp_progress_line(line: &str) -> Option<MediaDownloadProgress> {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("SWP:") {
        let parts: Vec<&str> = rest.split('|').collect();
        if parts.len() >= 5 {
            let downloaded_bytes = parse_opt_num(parts[0]).unwrap_or(0);
            let total_bytes = parse_opt_num(parts[1]).or_else(|| parse_opt_num(parts[2]));
            let speed_bps = parse_opt_num(parts[3]).unwrap_or(0);
            let eta_secs = parse_opt_num(parts[4]);
            return Some(MediaDownloadProgress {
                downloaded_bytes,
                total_bytes,
                speed_bps,
                eta_secs,
                stage_msg: None,
                final_path: None,
            });
        }
    }
    if let Some(path_str) = trimmed.strip_prefix("SWP_FILE:") {
        let p = path_str.trim();
        if !p.is_empty() {
            return Some(MediaDownloadProgress {
                final_path: Some(PathBuf::from(p)),
                ..Default::default()
            });
        }
    }
    if let Some(rest) = trimmed.strip_prefix("[Merger] Merging formats into \"") {
        let p = rest.trim_end_matches('"');
        return Some(MediaDownloadProgress {
            stage_msg: Some("正在使用 FFmpeg 合并音视频轨...".to_string()),
            final_path: if p.is_empty() { None } else { Some(PathBuf::from(p)) },
            ..Default::default()
        });
    }
    if let Some(rest) = trimmed.strip_prefix("[ExtractAudio] Destination: ") {
        let p = rest.trim();
        return Some(MediaDownloadProgress {
            stage_msg: Some("正在提取并转码 MP3 音频...".to_string()),
            final_path: if p.is_empty() { None } else { Some(PathBuf::from(p)) },
            ..Default::default()
        });
    }
    if let Some(rest) = trimmed.strip_prefix("[download] Destination: ") {
        let p = rest.trim();
        return Some(MediaDownloadProgress {
            stage_msg: Some("正在拉取媒体流...".to_string()),
            final_path: if p.is_empty() { None } else { Some(PathBuf::from(p)) },
            ..Default::default()
        });
    }
    None
}

pub async fn download_media_with_ytdlp_streaming<F>(
    ytdlp_exe: &Path,
    ffmpeg_dir: Option<&Path>,
    url: &str,
    format_id: &str,
    embed_subs: bool,
    save_dir: &Path,
    proxy_url: Option<&str>,
    cancel: CancellationToken,
    mut on_progress: F,
) -> AppResult<Option<PathBuf>>
where
    F: FnMut(MediaDownloadProgress) + Send + 'static,
{
    fs::create_dir_all(save_dir).map_err(|e| SwiftPullError::Io(e.to_string()))?;
    let mut cmd = tokio::process::Command::new(ytdlp_exe);
    cmd.arg("-f")
        .arg(format_id)
        .arg("--no-playlist")
        .arg("--continue")
        .arg("--newline")
        .arg("--progress-template")
        .arg("download:SWP:%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s")
        .arg("--print")
        .arg("after_move:SWP_FILE:%(filepath)s")
        .arg("-P")
        .arg(save_dir)
        .arg("-o")
        .arg("%(title)s.%(ext)s")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if format_id == "bestaudio/best" {
        cmd.arg("-x").arg("--audio-format").arg("mp3");
    } else if ffmpeg_dir.is_some_and(Path::exists) {
        cmd.arg("--merge-output-format").arg("mp4");
    }
    if embed_subs && ffmpeg_dir.is_some_and(Path::exists) {
        cmd.arg("--write-subs")
            .arg("--write-auto-subs")
            .arg("--embed-subs")
            .arg("--sub-langs")
            .arg("zh.*,en.*");
    }
    if let Some(ff) = ffmpeg_dir {
        if ff.exists() {
            cmd.arg("--ffmpeg-location").arg(ff);
        }
    }
    if let Some(p) = proxy_url.filter(|s| !s.trim().is_empty()) {
        cmd.arg("--proxy").arg(p.trim());
    }
    cmd.arg(url);

    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().map_err(|e| SwiftPullError::Backend {
        backend: "yt-dlp".into(),
        message: e.to_string(),
    })?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let mut out_lines = stdout.map(|s| BufReader::new(s).lines());
    let mut err_lines = stderr.map(|s| BufReader::new(s).lines());

    let mut last_final_path: Option<PathBuf> = None;
    let mut stderr_tail: Vec<String> = Vec::new();
    let mut out_done = out_lines.is_none();
    let mut err_done = err_lines.is_none();

    loop {
        if out_done && err_done {
            break;
        }
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(SwiftPullError::Cancelled);
            }
            res = async {
                match out_lines.as_mut() {
                    Some(l) => l.next_line().await,
                    None => std::future::pending().await,
                }
            }, if !out_done => {
                match res {
                    Ok(Some(line)) => {
                        if let Some(prog) = parse_ytdlp_progress_line(&line) {
                            if let Some(fp) = prog.final_path.clone() {
                                last_final_path = Some(fp);
                            }
                            on_progress(prog);
                        }
                    }
                    _ => out_done = true,
                }
            }
            res = async {
                match err_lines.as_mut() {
                    Some(l) => l.next_line().await,
                    None => std::future::pending().await,
                }
            }, if !err_done => {
                match res {
                    Ok(Some(line)) => {
                        let t = line.trim();
                        if !t.is_empty() {
                            if let Some(prog) = parse_ytdlp_progress_line(t) {
                                if let Some(fp) = prog.final_path.clone() {
                                    last_final_path = Some(fp);
                                }
                                on_progress(prog);
                            } else {
                                if stderr_tail.len() >= 12 {
                                    stderr_tail.remove(0);
                                }
                                stderr_tail.push(t.to_string());
                            }
                        }
                    }
                    _ => err_done = true,
                }
            }
        }
    }

    let status = tokio::select! {
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(SwiftPullError::Cancelled);
        }
        st = child.wait() => st.map_err(|e| SwiftPullError::Backend {
            backend: "yt-dlp".into(),
            message: e.to_string(),
        })?,
    };

    if !status.success() {
        let msg = if stderr_tail.is_empty() {
            format!("yt-dlp 退出码 {:?}", status.code())
        } else {
            stderr_tail.join(" | ")
        };
        return Err(SwiftPullError::Backend {
            backend: "yt-dlp".into(),
            message: msg,
        });
    }

    Ok(last_final_path)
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
    fn parses_ytdlp_json_formats_and_progress_lines() {
        let sample = r#"{
            "title": "Rust GPUI Demo",
            "uploader": "SwiftPull",
            "duration": 125.4,
            "upload_date": "20261230",
            "view_count": 54321,
            "description": "Line 1\nLine 2 demo description",
            "formats": [
                { "format_id": "137", "ext": "mp4", "height": 1080, "vcodec": "avc1.640028", "acodec": "none", "fps": 60, "tbr": 4200.5, "filesize": 12345678, "format_note": "1080p" },
                { "format_id": "137-dup", "ext": "mp4", "height": 1080, "vcodec": "avc1.640028", "acodec": "none", "fps": 60, "tbr": 4100.0, "filesize": 12000000 },
                { "format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "filesize": 2345678, "format_note": "medium" }
            ]
        }"#;
        let res = parse_ytdlp_probe_json("https://youtube.com/watch?v=demo", sample).unwrap();
        assert_eq!(res.title, "Rust GPUI Demo");
        assert_eq!(res.duration_secs, Some(125));
        assert_eq!(res.upload_date.as_deref(), Some("2026-12-30"));
        assert_eq!(res.view_count, Some(54321));
        assert!(res.description.as_deref().unwrap_or("").contains("Line 1 Line 2"));
        // Deduplicated 137 + 137-dup -> 4 presets + 1 video + 1 audio = 6
        assert_eq!(res.formats.len(), 6);
        let f137 = res.formats.iter().find(|f| f.format_id.starts_with("137")).unwrap();
        assert_eq!(f137.format_id, "137+bestaudio[acodec^=mp4a]/137+bestaudio/best");
        assert_eq!(f137.stream_kind, "仅视频(自动混音)");
        assert!(f137.note.contains("H.264"));
        assert!(f137.note.contains("60fps"));

        let prog = parse_ytdlp_progress_line("SWP:1048576|10485760|NA|2097152.5|4.2").unwrap();
        assert_eq!(prog.downloaded_bytes, 1_048_576);
        assert_eq!(prog.total_bytes, Some(10_485_760));
        assert_eq!(prog.speed_bps, 2_097_152);
        assert_eq!(prog.eta_secs, Some(4));

        let final_p = parse_ytdlp_progress_line("SWP_FILE:D:\\Downloads\\demo.mp4").unwrap();
        assert_eq!(final_p.final_path, Some(PathBuf::from("D:\\Downloads\\demo.mp4")));
    }
}
