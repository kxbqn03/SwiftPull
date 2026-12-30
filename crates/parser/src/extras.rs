use core_model::{
    AppResult, ParserPluginRule, RssFeedConfig, SniffedResource, SwiftPullError, TaskCategory,
    TorrentSearchResult, detect_category, infer_filename_from_url,
};
use regex::Regex;
use reqwest::{Client, Proxy};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

pub fn build_huggingface_mirrors(url: &str) -> Vec<String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("huggingface.co/") {
        let replaced = trimmed
            .replacen("https://huggingface.co/", "https://hf-mirror.com/", 1)
            .replacen("http://huggingface.co/", "https://hf-mirror.com/", 1);
        return vec![replaced];
    }
    if lower.contains("hf.co/") {
        let replaced = trimmed
            .replacen("https://hf.co/", "https://hf-mirror.com/", 1)
            .replacen("http://hf.co/", "https://hf-mirror.com/", 1);
        return vec![replaced];
    }
    Vec::new()
}

pub fn extract_links_from_html(base_url: &str, html: &str) -> Vec<SniffedResource> {
    let re = Regex::new(r#"(?i)(?:href|src)\s*=\s*["']([^"'#\s]+)["']"#).unwrap();
    let mag_re = Regex::new(r#"(?i)magnet:\?xt=urn:btih:[a-z0-9]{32,40}[^"'<>\s]*"#).unwrap();
    let exts = [
        "zip", "rar", "7z", "tar", "gz", "xz", "bz2", "zst", "exe", "msi", "dmg", "deb", "rpm",
        "apk", "iso", "img", "mp4", "mkv", "avi", "mov", "webm", "m3u8", "mp3", "flac", "wav",
        "pdf", "epub", "docx", "xlsx", "pptx", "torrent", "metalink", "meta4", "safetensors",
        "gguf", "onnx", "bin", "pt", "pth",
    ];
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for m in mag_re.find_iter(html) {
        let raw = m.as_str().replace("&amp;", "&");
        if seen.insert(raw.clone()) {
            let name = crate::extract_magnet_display_name(&raw);
            out.push(SniffedResource {
                url: raw,
                filename: name,
                category: TaskCategory::Torrent,
            });
        }
    }

    for cap in re.captures_iter(html) {
        let raw = cap[1].trim().replace("&amp;", "&");
        if raw.starts_with("javascript:") || raw.starts_with("mailto:") || raw.starts_with("data:")
        {
            continue;
        }
        let abs = engine_native::hls::resolve_relative_url(base_url, &raw);
        let no_query = abs.split('?').next().unwrap_or(&abs).to_ascii_lowercase();
        let has_dl_ext = no_query
            .rsplit('.')
            .next()
            .is_some_and(|e| exts.contains(&e));
        if !has_dl_ext {
            continue;
        }
        if seen.insert(abs.clone()) {
            let filename = infer_filename_from_url(&abs);
            let category = detect_category(&abs, &filename);
            out.push(SniffedResource {
                url: abs,
                filename,
                category,
            });
        }
        if out.len() >= 150 {
            break;
        }
    }
    out
}

pub async fn sniff_page_links(
    url: &str,
    proxy_url: Option<&str>,
) -> AppResult<Vec<SniffedResource>> {
    let client = build_client(proxy_url, 15)?;
    let resp = client
        .get(url)
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
        )
        .send()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(SwiftPullError::Network(format!("HTTP {}", resp.status())));
    }
    let html = resp
        .text()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    Ok(extract_links_from_html(url, &html))
}

#[derive(Debug, Clone)]
pub struct RssMatchedEntry {
    pub title: String,
    pub url: String,
}

pub fn parse_rss_items(xml: &str, keyword_filter: &str) -> Vec<RssMatchedEntry> {
    let item_re = Regex::new(r"(?is)<(?:item|entry)\b[^>]*>(.*?)</(?:item|entry)>").unwrap();
    let title_re = Regex::new(r"(?is)<title[^>]*>(?:<!\[CDATA\[)?(.*?)(?:\]\]>)?</title>").unwrap();
    let enc_re = Regex::new(r#"(?i)<enclosure[^>]+url\s*=\s*["']([^"']+)["']"#).unwrap();
    let link_re = Regex::new(r"(?is)<link[^>]*>(?:<!\[CDATA\[)?(https?://[^<\s]+|magnet:[^<\s]+)(?:\]\]>)?</link>").unwrap();
    let atom_link_re = Regex::new(r#"(?i)<link[^>]+href\s*=\s*["']([^"']+)["']"#).unwrap();
    let mag_re = Regex::new(r#"(?i)magnet:\?xt=urn:btih:[a-z0-9]{32,40}[^"'<>\s]*"#).unwrap();

    let kw_re = if keyword_filter.trim().is_empty() {
        None
    } else {
        Regex::new(&format!("(?i){}", keyword_filter.trim())).ok()
    };
    let kw_lower = keyword_filter.trim().to_ascii_lowercase();

    let mut out = Vec::new();
    for cap in item_re.captures_iter(xml) {
        let block = &cap[1];
        let title = title_re
            .captures(block)
            .map(|c| c[1].trim().to_string())
            .unwrap_or_default();
        if !kw_lower.is_empty() {
            let matched = match &kw_re {
                Some(re) => re.is_match(&title),
                None => title.to_ascii_lowercase().contains(&kw_lower),
            };
            if !matched {
                continue;
            }
        }
        let target = enc_re
            .captures(block)
            .map(|c| c[1].replace("&amp;", "&"))
            .or_else(|| mag_re.find(block).map(|m| m.as_str().replace("&amp;", "&")))
            .or_else(|| link_re.captures(block).map(|c| c[1].replace("&amp;", "&")))
            .or_else(|| atom_link_re.captures(block).map(|c| c[1].replace("&amp;", "&")));
        if let Some(url) = target {
            if !url.is_empty() {
                out.push(RssMatchedEntry { title, url });
            }
        }
    }
    out
}

pub async fn fetch_and_match_rss(
    feed: &RssFeedConfig,
    proxy_url: Option<&str>,
) -> AppResult<Vec<RssMatchedEntry>> {
    let client = build_client(proxy_url, 15)?;
    let resp = client
        .get(&feed.url)
        .send()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(SwiftPullError::Network(format!("HTTP {}", resp.status())));
    }
    let xml = resp
        .text()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    Ok(parse_rss_items(&xml, &feed.keyword_filter))
}

pub fn parse_apibay_search_json(json_str: &str) -> Vec<TorrentSearchResult> {
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(json_str) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let hash = item
            .get("info_hash")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let name = item.get("name").and_then(Value::as_str).unwrap_or("").trim();
        if hash.len() != 40 || hash.chars().all(|c| c == '0') || name.is_empty() {
            continue;
        }
        let size_bytes = item
            .get("size")
            .and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64()))
            .unwrap_or(0);
        let seeders = item
            .get("seeders")
            .and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64()))
            .unwrap_or(0) as u32;
        let leechers = item
            .get("leechers")
            .and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64()))
            .unwrap_or(0) as u32;
        let dn = url::form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>();
        out.push(TorrentSearchResult {
            title: name.to_string(),
            magnet: format!("magnet:?xt=urn:btih:{hash}&dn={dn}"),
            size_bytes,
            seeders,
            leechers,
            source: "PublicIndex".to_string(),
        });
    }
    out.sort_by(|a, b| b.seeders.cmp(&a.seeders));
    out
}

pub async fn search_public_torrents(
    query: &str,
    proxy_url: Option<&str>,
) -> AppResult<Vec<TorrentSearchResult>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let client = build_client(proxy_url, 12)?;
    let encoded: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
    let api_url = format!("https://apibay.org/q.php?q={encoded}");
    let resp = client
        .get(&api_url)
        .header(reqwest::header::USER_AGENT, "SwiftPull/0.3")
        .send()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(SwiftPullError::Network(format!("HTTP {}", resp.status())));
    }
    let text = resp
        .text()
        .await
        .map_err(|e| SwiftPullError::Network(e.to_string()))?;
    Ok(parse_apibay_search_json(&text))
}

pub fn load_parser_plugins(plugins_dir: &Path) -> Vec<ParserPluginRule> {
    let mut rules = Vec::new();
    let Ok(entries) = fs::read_dir(plugins_dir) else {
        return rules;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(list) = serde_json::from_str::<Vec<ParserPluginRule>>(&raw) {
                rules.extend(list);
            } else if let Ok(one) = serde_json::from_str::<ParserPluginRule>(&raw) {
                rules.push(one);
            }
        }
    }
    rules
}

pub fn apply_parser_plugins(
    url: &str,
    headers: &mut HashMap<String, String>,
    mirrors: &mut Vec<String>,
    plugins: &[ParserPluginRule],
) -> bool {
    let lower = url.to_ascii_lowercase();
    let mut force_direct = false;
    for p in plugins {
        let pat = p.domain_pattern.trim().to_ascii_lowercase();
        if pat.is_empty() {
            continue;
        }
        let clean = pat.trim_start_matches("*.");
        if lower.contains(clean) {
            if let Some(prefix) = &p.mirror_prefix {
                let candidate = format!("{}{}", prefix.trim_end_matches('/'), format!("/{url}"));
                if !mirrors.contains(&candidate) {
                    mirrors.push(candidate);
                }
            }
            for (k, v) in &p.headers {
                headers.entry(k.clone()).or_insert_with(|| v.clone());
            }
            if p.force_direct {
                force_direct = true;
            }
        }
    }
    force_direct
}

fn build_client(proxy_url: Option<&str>, timeout_secs: u64) -> AppResult<Client> {
    let mut builder = Client::builder().timeout(Duration::from_secs(timeout_secs));
    if let Some(p) = proxy_url.filter(|s| !s.trim().is_empty()) {
        if let Ok(px) = Proxy::all(p.trim()) {
            builder = builder.proxy(px);
        }
    }
    builder
        .build()
        .map_err(|e| SwiftPullError::Network(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_huggingface_mirrors_and_sniffs_html_links() {
        let mirrors = build_huggingface_mirrors(
            "https://huggingface.co/Qwen/Qwen2.5-7B/resolve/main/model.safetensors",
        );
        assert_eq!(
            mirrors,
            vec!["https://hf-mirror.com/Qwen/Qwen2.5-7B/resolve/main/model.safetensors"]
        );

        let html = r#"
            <a href="/releases/app-v1.0.exe">Win</a>
            <a href="https://cdn.example.com/model.gguf">Model</a>
            <a href="magnet:?xt=urn:btih:183b68f910ff6d73eaac7e06d65042324b09c413&amp;dn=Arch">Mag</a>
            <a href="/about.html">Ignored</a>
        "#;
        let items = extract_links_from_html("https://example.com/dl/", html);
        assert_eq!(items.len(), 3);
        assert!(items.iter().any(|i| i.filename == "app-v1.0.exe"));
        assert!(items.iter().any(|i| i.category == TaskCategory::Torrent));
    }

    #[test]
    fn parses_rss_items_with_regex_filter_and_apibay_json() {
        let xml = r#"
        <rss><channel>
            <item><title>[Sub] Show EP01 1080p</title><enclosure url="https://dl.example.com/ep01.torrent"/></item>
            <item><title>[Sub] Show EP02 720p</title><link>magnet:?xt=urn:btih:183b68f910ff6d73eaac7e06d65042324b09c413</link></item>
        </channel></rss>"#;
        let hits = parse_rss_items(xml, "1080p");
        assert_eq!(hits.len(), 1);
        assert!(hits[0].url.ends_with("ep01.torrent"));

        let apibay = r#"[{"name":"Ubuntu 24.04","info_hash":"183b68f910ff6d73eaac7e06d65042324b09c413","size":"2048","seeders":"99","leechers":"5"}]"#;
        let res = parse_apibay_search_json(apibay);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].seeders, 99);
        assert!(res[0].magnet.contains("183b68f910ff6d73eaac7e06d65042324b09c413"));
    }

    #[test]
    fn loads_and_applies_parser_plugins() {
        let dir = std::env::temp_dir().join(format!("swp_plug_{}", core_model::new_task_id()));
        fs::create_dir_all(&dir).unwrap();
        let plugin = ParserPluginRule {
            name: "CustomMirror".into(),
            domain_pattern: "*.example.org".into(),
            mirror_prefix: Some("https://mirror.fast.cn".into()),
            force_direct: true,
            headers: HashMap::from([("X-Custom".into(), "1".into())]),
        };
        fs::write(dir.join("custom.json"), serde_json::to_string(&plugin).unwrap()).unwrap();
        let loaded = load_parser_plugins(&dir);
        assert_eq!(loaded.len(), 1);

        let mut hdrs = HashMap::new();
        let mut mirrors = Vec::new();
        let direct = apply_parser_plugins("https://dl.example.org/a.zip", &mut hdrs, &mut mirrors, &loaded);
        assert!(direct);
        assert_eq!(hdrs.get("X-Custom").map(String::as_str), Some("1"));
        assert_eq!(mirrors.len(), 1);
        let _ = fs::remove_dir_all(dir);
    }
}
