use core_model::{AppResult, SwiftPullError};
use reqwest::header::HeaderMap;
use reqwest::Client;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct ParsedM3u8 {
    pub is_master: bool,
    pub variant_urls: Vec<(u64, String)>,
    pub segment_urls: Vec<String>,
    pub encrypted: bool,
}

pub fn resolve_relative_url(base_url: &str, entry: &str) -> String {
    let trimmed = entry.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_string();
    }
    if trimmed.starts_with("//") {
        let scheme = base_url.split("://").next().unwrap_or("https");
        return format!("{scheme}:{trimmed}");
    }
    if let Some((scheme_host, _)) = split_origin(base_url) {
        if trimmed.starts_with('/') {
            return format!("{scheme_host}{trimmed}");
        }
    }
    let without_query = base_url.split('?').next().unwrap_or(base_url);
    let base_dir = match without_query.rfind('/') {
        Some(idx) => &without_query[..=idx],
        None => without_query,
    };
    format!("{base_dir}{trimmed}")
}

fn split_origin(url: &str) -> Option<(&str, &str)> {
    let after_scheme = url.find("://")? + 3;
    let rest = &url[after_scheme..];
    match rest.find('/') {
        Some(slash) => Some((&url[..after_scheme + slash], &rest[slash..])),
        None => Some((url, "/")),
    }
}

pub fn parse_m3u8_playlist(base_url: &str, text: &str) -> ParsedM3u8 {
    let mut is_master = false;
    let mut variant_urls = Vec::new();
    let mut segment_urls = Vec::new();
    let mut encrypted = false;
    let mut pending_bandwidth: Option<u64> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            is_master = true;
            pending_bandwidth = attrs
                .split(',')
                .find_map(|kv| {
                    let (k, v) = kv.trim().split_once('=')?;
                    if k.eq_ignore_ascii_case("BANDWIDTH") {
                        v.trim().parse::<u64>().ok()
                    } else {
                        None
                    }
                })
                .or(Some(0));
            continue;
        }
        if line.starts_with("#EXT-X-KEY:") && !line.contains("METHOD=NONE") {
            encrypted = true;
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let resolved = resolve_relative_url(base_url, line);
        if let Some(bw) = pending_bandwidth.take() {
            variant_urls.push((bw, resolved));
        } else {
            segment_urls.push(resolved);
        }
    }

    variant_urls.sort_by(|a, b| b.0.cmp(&a.0));
    ParsedM3u8 {
        is_master,
        variant_urls,
        segment_urls,
        encrypted,
    }
}

pub async fn download_m3u8_stream<F>(
    client: &Client,
    playlist_url: &str,
    headers: &HeaderMap,
    output_path: &Path,
    concurrency: usize,
    cancel: &CancellationToken,
    on_progress: F,
) -> AppResult<u64>
where
    F: Fn(u64, usize, usize, u64) + Send + Sync + 'static,
{
    let mut current_url = playlist_url.to_string();
    let mut parsed = {
        let text = fetch_text(client, &current_url, headers, cancel).await?;
        parse_m3u8_playlist(&current_url, &text)
    };
    if parsed.is_master {
        if let Some((_, best_variant)) = parsed.variant_urls.first() {
            current_url = best_variant.clone();
            let text = fetch_text(client, &current_url, headers, cancel).await?;
            parsed = parse_m3u8_playlist(&current_url, &text);
        }
    }
    if parsed.encrypted {
        return Err(SwiftPullError::InvalidInput(
            "该 m3u8 流使用加密分片（EXT-X-KEY），建议使用内置 yt-dlp / ffmpeg 媒体引擎下载".to_string(),
        ));
    }
    if parsed.segment_urls.is_empty() {
        return Err(SwiftPullError::InvalidInput(
            "m3u8 播放列表中未解析到有效媒体分片".to_string(),
        ));
    }

    let total_segs = parsed.segment_urls.len();
    let tmp_dir = output_path.with_extension("m3u8_parts");
    fs::create_dir_all(&tmp_dir).map_err(|e| SwiftPullError::Io(e.to_string()))?;

    let sem = Arc::new(Semaphore::new(concurrency.clamp(1, 32)));
    let on_progress = Arc::new(on_progress);
    let done_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let total_bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let started = std::time::Instant::now();

    let mut handles = Vec::with_capacity(total_segs);
    for (idx, seg_url) in parsed.segment_urls.into_iter().enumerate() {
        let permit = sem
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| SwiftPullError::Cancelled)?;
        if cancel.is_cancelled() {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(SwiftPullError::Cancelled);
        }
        let client = client.clone();
        let headers = headers.clone();
        let cancel = cancel.clone();
        let seg_path = tmp_dir.join(format!("{idx:06}.ts"));
        let done_count = done_count.clone();
        let total_bytes = total_bytes.clone();
        let on_progress = on_progress.clone();

        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let mut last_err = None;
            for _ in 0..3 {
                if cancel.is_cancelled() {
                    return Err(SwiftPullError::Cancelled);
                }
                match client.get(&seg_url).headers(headers.clone()).send().await {
                    Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                        Ok(bytes) => {
                            let len = bytes.len() as u64;
                            fs::write(&seg_path, &bytes)
                                .map_err(|e| SwiftPullError::Io(e.to_string()))?;
                            let d = done_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                            let b =
                                total_bytes.fetch_add(len, std::sync::atomic::Ordering::Relaxed) + len;
                            let elapsed = started.elapsed().as_secs_f64().max(0.1);
                            on_progress(b, d, total_segs, (b as f64 / elapsed) as u64);
                            return Ok(());
                        }
                        Err(e) => last_err = Some(e.to_string()),
                    },
                    Ok(resp) => last_err = Some(format!("HTTP {}", resp.status())),
                    Err(e) => last_err = Some(e.to_string()),
                }
            }
            Err(SwiftPullError::Network(format!(
                "m3u8 分片 #{idx} 下载失败: {}",
                last_err.unwrap_or_default()
            )))
        }));
    }

    for h in handles {
        match h.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                let _ = fs::remove_dir_all(&tmp_dir);
                return Err(e);
            }
            Err(e) => {
                let _ = fs::remove_dir_all(&tmp_dir);
                return Err(SwiftPullError::Network(e.to_string()));
            }
        }
    }

    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent).map_err(|e| SwiftPullError::Io(e.to_string()))?;
    }
    let mut out_file = File::create(output_path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
    let mut merged_bytes = 0u64;
    for idx in 0..total_segs {
        let seg_path = tmp_dir.join(format!("{idx:06}.ts"));
        let data = fs::read(&seg_path).map_err(|e| SwiftPullError::Io(e.to_string()))?;
        out_file
            .write_all(&data)
            .map_err(|e| SwiftPullError::Io(e.to_string()))?;
        merged_bytes += data.len() as u64;
    }
    out_file.flush().map_err(|e| SwiftPullError::Io(e.to_string()))?;
    let _ = fs::remove_dir_all(&tmp_dir);
    Ok(merged_bytes)
}

async fn fetch_text(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
    cancel: &CancellationToken,
) -> AppResult<String> {
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(SwiftPullError::Cancelled),
        r = client.get(url).headers(headers.clone()).send() => {
            r.map_err(|e| SwiftPullError::Network(e.to_string()))?
        }
    };
    if !resp.status().is_success() {
        return Err(SwiftPullError::Network(format!("HTTP {}", resp.status())));
    }
    resp.text()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_master_and_media_m3u8_playlists() {
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000\nlow/index.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2500000\nhigh/index.m3u8\n";
        let pm = parse_m3u8_playlist("https://cdn.example.com/video/master.m3u8", master);
        assert!(pm.is_master);
        assert_eq!(pm.variant_urls.len(), 2);
        assert_eq!(
            pm.variant_urls[0].1,
            "https://cdn.example.com/video/high/index.m3u8"
        );

        let media = "#EXTM3U\n#EXTINF:4.0,\nseg0.ts\n#EXTINF:4.0,\n/abs/seg1.ts\n#EXT-X-ENDLIST\n";
        let p = parse_m3u8_playlist("https://cdn.example.com/video/high/index.m3u8", media);
        assert!(!p.is_master);
        assert!(!p.encrypted);
        assert_eq!(
            p.segment_urls,
            vec![
                "https://cdn.example.com/video/high/seg0.ts".to_string(),
                "https://cdn.example.com/abs/seg1.ts".to_string(),
            ]
        );
    }
}
