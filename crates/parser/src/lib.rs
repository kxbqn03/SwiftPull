pub mod extras;
pub mod qr_login;
pub mod share;

use base64::Engine as _;
use core_model::{
    AppResult, HashSpec, NetdiskEntry, ResolvedFile, SourceOrigin, SwiftPullError,
    infer_filename_from_url, is_ftp_or_sftp_url, is_magnet_url, is_metalink_target,
    is_torrent_target, sanitize_filename,
};
use engine_native::{
    build_header_map, build_http_client, build_routes, detect_configured_windows_proxy,
    is_domestic_direct_host, probe_routes, probe_url,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Parses a LinkSwift-copied `curl ...` or `aria2c ...` command snippet into a ResolvedFile.
pub fn parse_linkswift_snippet(input: &str) -> Option<ResolvedFile> {
    let trimmed = input.trim();
    if !(trimmed.starts_with("curl ") || trimmed.starts_with("aria2c ")) {
        return None;
    }
    let tokens = tokenize_shell_command(trimmed);
    if tokens.is_empty() {
        return None;
    }
    let mut url: Option<String> = None;
    let mut filename: Option<String> = None;
    let mut headers = HashMap::new();
    let mut i = 1;
    while i < tokens.len() {
        let tok = tokens[i].as_str();
        match tok {
            "-H" | "--header" => {
                if let Some(h) = tokens.get(i + 1) {
                    if let Some((k, v)) = h.split_once(':') {
                        headers.insert(k.trim().to_string(), v.trim().to_string());
                    }
                    i += 2;
                    continue;
                }
            }
            "-A" | "--user-agent" => {
                if let Some(ua) = tokens.get(i + 1) {
                    headers.insert("User-Agent".to_string(), ua.clone());
                    i += 2;
                    continue;
                }
            }
            "-e" | "--referer" => {
                if let Some(rf) = tokens.get(i + 1) {
                    headers.insert("Referer".to_string(), rf.clone());
                    i += 2;
                    continue;
                }
            }
            "-b" | "--cookie" => {
                if let Some(ck) = tokens.get(i + 1) {
                    headers.insert("Cookie".to_string(), ck.clone());
                    i += 2;
                    continue;
                }
            }
            "-o" | "--out" | "--output" => {
                if let Some(out) = tokens.get(i + 1) {
                    filename = Some(out.clone());
                    i += 2;
                    continue;
                }
            }
            _ => {
                if let Some(rest) = tok.strip_prefix("--header=") {
                    if let Some((k, v)) = rest.split_once(':') {
                        headers.insert(k.trim().to_string(), v.trim().to_string());
                    }
                } else if let Some(rest) = tok.strip_prefix("--out=") {
                    filename = Some(rest.to_string());
                } else if tok.starts_with("http://") || tok.starts_with("https://") {
                    url = Some(tok.to_string());
                }
            }
        }
        i += 1;
    }

    let url = url?;
    let fname = filename.unwrap_or_else(|| infer_filename_from_url(&url));
    Some(ResolvedFile {
        url,
        mirror_urls: Vec::new(),
        filename: fname,
        size: None,
        headers,
        expected_hash: None,
        range_supported: None,
        origin: SourceOrigin::LinkSwiftAria2,
    })
}

fn tokenize_shell_command(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && !in_single {
            if let Some(&next) = chars.peek() {
                if next == '\r' || next == '\n' {
                    chars.next();
                    continue;
                }
                if next == '"' || next == '\\' || next == '\'' {
                    cur.push(chars.next().unwrap());
                    continue;
                }
            }
        }
        if c == '\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if c == '"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if c.is_whitespace() && !in_single && !in_double {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn split_batch_inputs(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("curl ") || lower.starts_with("aria2c ") {
        return vec![trimmed.to_string()];
    }

    let mut items = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        let ll = l.to_ascii_lowercase();
        let is_direct_proto = ll.starts_with("http://")
            || ll.starts_with("https://")
            || ll.starts_with("magnet:")
            || ll.starts_with("ftp://")
            || ll.starts_with("sftp://")
            || ll.starts_with("thunder://")
            || ll.starts_with("file:///");
        let is_local_bt = (is_torrent_target(l) || is_metalink_target(l))
            && ((l.len() >= 3
                && l.as_bytes()[0].is_ascii_alphabetic()
                && l.as_bytes()[1] == b':'
                && matches!(l.as_bytes()[2], b'\\' | b'/'))
                || l.starts_with('/'));
        if is_direct_proto || is_local_bt {
            items.push(l.to_string());
        } else {
            // Pull embedded URLs from mixed lines (e.g. copied text lists)
            for tok in l.split_whitespace() {
                let t = tok.trim_matches(|c: char| matches!(c, ',' | ';' | '"' | '\'' | '<' | '>' | '(' | ')'));
                let tl = t.to_ascii_lowercase();
                if tl.starts_with("http://")
                    || tl.starts_with("https://")
                    || tl.starts_with("magnet:")
                    || tl.starts_with("ftp://")
                    || tl.starts_with("sftp://")
                    || tl.starts_with("thunder://")
                {
                    items.push(t.to_string());
                }
            }
        }
    }

    // Preserve single netdisk share blurbs intact so passcode extraction works!
    if share::is_netdisk_share_url(trimmed) && items.len() <= 1 {
        return vec![trimmed.to_string()];
    }
    if items.is_empty() {
        vec![trimmed.to_string()]
    } else {
        items
    }
}

pub fn decode_thunder_url(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let rest = trimmed
        .strip_prefix("thunder://")
        .or_else(|| trimmed.strip_prefix("THUNDER://"))
        .or_else(|| {
            if trimmed.len() > 10 && trimmed[..10].eq_ignore_ascii_case("thunder://") {
                Some(&trimmed[10..])
            } else {
                None
            }
        })?;
    let b64 = rest.trim().trim_end_matches('/');
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(b64))
        .ok()?;
    let decoded = String::from_utf8(bytes).ok()?;
    let unwrapped = decoded
        .strip_prefix("AA")
        .and_then(|s| s.strip_suffix("ZZ"))?
        .trim();
    if unwrapped.is_empty() {
        None
    } else {
        Some(unwrapped.to_string())
    }
}

pub fn extract_magnet_display_name(magnet: &str) -> String {
    if let Ok(parsed) = url::Url::parse(magnet.trim()) {
        for (k, v) in parsed.query_pairs() {
            if k.eq_ignore_ascii_case("dn") {
                let clean = sanitize_filename(&v);
                if !clean.is_empty() {
                    return clean;
                }
            }
        }
        for (k, v) in parsed.query_pairs() {
            if k.eq_ignore_ascii_case("xt") {
                if let Some(hash) = v.rsplit(':').next() {
                    let h = hash.trim();
                    if h.len() >= 8 {
                        return format!("magnet_{}", &h[..8.min(h.len())]);
                    }
                }
            }
        }
    }
    infer_filename_from_url(magnet)
}

pub fn is_github_release_url(url: &str) -> bool {
    url.starts_with("https://github.com/") && url.contains("/releases/download/")
}

pub fn build_github_mirrors(url: &str, mirrors: &[String]) -> Vec<String> {
    if !is_github_release_url(url) {
        return Vec::new();
    }
    mirrors
        .iter()
        .map(|m| m.trim())
        .filter(|m| !m.is_empty())
        .map(|m| {
            let prefix = if m.ends_with('/') {
                m.to_string()
            } else {
                format!("{m}/")
            };
            format!("{prefix}{url}")
        })
        .collect()
}

pub async fn smart_resolve(
    input: &str,
    extra_headers: &HashMap<String, String>,
    proxy_url: Option<&str>,
    github_mirrors: &[String],
) -> AppResult<ResolvedFile> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(SwiftPullError::InvalidInput("请输入下载链接或命令".to_string()));
    }

    let decoded_thunder = decode_thunder_url(trimmed);
    let trimmed = decoded_thunder.as_deref().unwrap_or(trimmed).trim();

    if is_magnet_url(trimmed) {
        return Ok(ResolvedFile {
            url: trimmed.to_string(),
            mirror_urls: Vec::new(),
            filename: extract_magnet_display_name(trimmed),
            size: None,
            headers: HashMap::new(),
            expected_hash: None,
            range_supported: None,
            origin: SourceOrigin::BitTorrent,
        });
    }

    let is_local_or_file_uri = trimmed.to_ascii_lowercase().starts_with("file:///")
        || (trimmed.len() >= 3
            && trimmed.as_bytes()[0].is_ascii_alphabetic()
            && trimmed.as_bytes()[1] == b':'
            && matches!(trimmed.as_bytes()[2], b'\\' | b'/'));

    if is_local_or_file_uri && (is_torrent_target(trimmed) || is_metalink_target(trimmed)) {
        let origin = if is_torrent_target(trimmed) {
            SourceOrigin::BitTorrent
        } else {
            SourceOrigin::Metalink
        };
        return Ok(ResolvedFile {
            url: trimmed.to_string(),
            mirror_urls: Vec::new(),
            filename: infer_filename_from_url(trimmed),
            size: None,
            headers: HashMap::new(),
            expected_hash: None,
            range_supported: None,
            origin,
        });
    }

    if is_ftp_or_sftp_url(trimmed) {
        return Ok(ResolvedFile {
            url: trimmed.to_string(),
            mirror_urls: Vec::new(),
            filename: infer_filename_from_url(trimmed),
            size: None,
            headers: HashMap::new(),
            expected_hash: None,
            range_supported: None,
            origin: SourceOrigin::FtpSftp,
        });
    }

    if let Some(mut snippet) = parse_linkswift_snippet(trimmed) {
        for (k, v) in extra_headers {
            snippet.headers.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let eff_proxy = proxy_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                if is_domestic_direct_host(&snippet.url) {
                    None
                } else {
                    detect_configured_windows_proxy()
                }
            });
        if let Ok(client) = build_http_client(eff_proxy.as_deref()) {
            let cancel = CancellationToken::new();
            let hmap = build_header_map(&snippet.headers);
            if let Ok(probe) = probe_url(&client, &snippet.url, &hmap, &cancel).await {
                snippet.size = probe.total_bytes;
                snippet.range_supported = Some(probe.range_supported);
                if snippet.filename.starts_with("download_") {
                    if let Some(name) = probe.filename {
                        snippet.filename = name;
                    }
                }
            }
        }
        return Ok(snippet);
    }

    let parsed_url = url::Url::parse(trimmed)
        .map_err(|e| SwiftPullError::InvalidInput(format!("无效 URL: {e}")))?;
    if !matches!(parsed_url.scheme(), "http" | "https") {
        return Err(SwiftPullError::InvalidInput("仅支持 HTTP/HTTPS 协议".to_string()));
    }

    let mut headers = extra_headers.clone();
    if !headers.contains_key("User-Agent") {
        headers.insert(
            "User-Agent".to_string(),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) SwiftPull/0.1".to_string(),
        );
    }

    let is_gh = is_github_release_url(trimmed);
    let mirror_urls = if is_gh {
        build_github_mirrors(trimmed, github_mirrors)
    } else if core_model::is_huggingface_url(trimmed) {
        extras::build_huggingface_mirrors(trimmed)
    } else {
        Vec::new()
    };

    let effective_proxy = proxy_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            if is_domestic_direct_host(trimmed) {
                None
            } else {
                detect_configured_windows_proxy()
            }
        });

    let hmap = build_header_map(&headers);
    let cancel = CancellationToken::new();

    let mut filename = infer_filename_from_url(trimmed);
    let mut size = None;
    let mut range_supported = None;

    let probe_res = match build_routes(trimmed, &mirror_urls, effective_proxy.as_deref()) {
        Ok(routes) => probe_routes(&routes, &hmap, &cancel)
            .await
            .map(|(_, p)| p),
        Err(e) => Err(e),
    };
    let final_probe = match probe_res {
        Ok(p) => Ok(p),
        Err(_) => {
            let client = build_http_client(effective_proxy.as_deref())?;
            probe_url(&client, trimmed, &hmap, &cancel).await
        }
    };
    if let Ok(probe) = final_probe {
        size = probe.total_bytes;
        range_supported = Some(probe.range_supported);
        if let Some(name) = probe.filename {
            filename = name;
        }
    }

    let mut expected_hash = None;
    if is_gh {
        expected_hash =
            try_fetch_github_latest_yml_sha512(trimmed, &filename, effective_proxy.as_deref())
                .await;
    }

    let origin = if is_torrent_target(trimmed) {
        SourceOrigin::BitTorrent
    } else if is_metalink_target(trimmed) {
        SourceOrigin::Metalink
    } else if is_gh {
        SourceOrigin::GitHubParser
    } else {
        SourceOrigin::Manual
    };

    Ok(ResolvedFile {
        url: trimmed.to_string(),
        mirror_urls,
        filename,
        size,
        headers,
        expected_hash,
        range_supported,
        origin,
    })
}

async fn try_fetch_github_latest_yml_sha512(
    asset_url: &str,
    asset_filename: &str,
    proxy_url: Option<&str>,
) -> Option<HashSpec> {
    let base = asset_url.rsplit_once('/')?.0;
    let yml_url = format!("{base}/latest.yml");
    let client = build_http_client(proxy_url).ok()?;
    let resp = tokio::time::timeout(Duration::from_secs(6), client.get(&yml_url).send())
        .await
        .ok()?
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let text = resp.text().await.ok()?;
    parse_latest_yml_sha512(&text, asset_filename)
}

pub fn parse_latest_yml_sha512(yml: &str, asset_filename: &str) -> Option<HashSpec> {
    let mut path_match = false;
    let mut top_sha512 = None;
    let mut in_matching_file = false;
    for line in yml.lines() {
        let t = line.trim();
        if let Some(p) = t.strip_prefix("path:") {
            path_match = p.trim().trim_matches('\'').trim_matches('"') == asset_filename;
        } else if let Some(s) = t.strip_prefix("sha512:") {
            let val = s.trim().trim_matches('\'').trim_matches('"').to_string();
            if in_matching_file && !val.is_empty() {
                return Some(HashSpec::Sha512Base64(val));
            }
            if !line.starts_with(' ') && !val.is_empty() {
                top_sha512 = Some(val);
            }
        } else if let Some(u) = t.strip_prefix("- url:") {
            let name = u.trim().trim_matches('\'').trim_matches('"');
            in_matching_file = name == asset_filename;
        }
    }
    if path_match {
        top_sha512.map(HashSpec::Sha512Base64)
    } else {
        None
    }
}

pub const QUARK_PC_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) quark-cloud-drive/3.20.0 Chrome/112.0.5615.165 Electron/24.1.3.8 Safari/537.36 Channel/pckk_other_ch";

pub(crate) fn extract_set_cookies(headers: &reqwest::header::HeaderMap) -> Vec<String> {
    headers
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(ToOwned::to_owned)
        .collect()
}

pub fn merge_cookie_header(base: &str, set_cookies: &[String]) -> String {
    let mut order: Vec<String> = Vec::new();
    let mut map: std::collections::HashMap<String, String> = std::collections::HashMap::new();

    for part in base.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            let key = k.trim();
            if !key.is_empty() {
                if !map.contains_key(key) {
                    order.push(key.to_string());
                }
                map.insert(key.to_string(), v.trim().to_string());
            }
        }
    }
    for sc in set_cookies {
        let pair = sc.split(';').next().unwrap_or(sc).trim();
        if let Some((k, v)) = pair.split_once('=') {
            let key = k.trim();
            if !key.is_empty() {
                if !map.contains_key(key) {
                    order.push(key.to_string());
                }
                map.insert(key.to_string(), v.trim().to_string());
            }
        }
    }

    order
        .into_iter()
        .filter_map(|k| map.get(&k).map(|v| format!("{k}={v}")))
        .collect::<Vec<_>>()
        .join("; ")
}

pub async fn quark_list_files(
    cookie: &str,
    pdir_fid: &str,
    proxy_url: Option<&str>,
) -> AppResult<Vec<NetdiskEntry>> {
    if cookie.trim().is_empty() {
        return Err(SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: "请先配置夸克网盘 Cookie".to_string(),
        });
    }
    let client = build_http_client(proxy_url)?;
    let url = format!(
        "https://drive-pc.quark.cn/1/clouddrive/file/sort?pr=ucpro&fr=pc&uc_param_str=&pdir_fid={pdir_fid}&_page=1&_size=100&_fetch_total=1&_fetch_sub_dirs=0&_sort=file_type:asc,updated_at:desc"
    );
    let resp = client
        .get(&url)
        .header("Cookie", cookie.trim())
        .header("Referer", "https://pan.quark.cn/")
        .header("User-Agent", QUARK_PC_UA)
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: e.to_string(),
        })?;
    let val: Value = resp.json().await.map_err(|e| SwiftPullError::Parser {
        parser: "Quark".to_string(),
        message: e.to_string(),
    })?;
    parse_quark_list_response(&val)
}

pub fn parse_quark_list_response(val: &Value) -> AppResult<Vec<NetdiskEntry>> {
    let status = val.get("status").and_then(Value::as_i64).unwrap_or(0);
    let code = val.get("code").and_then(Value::as_i64).unwrap_or(0);
    if status >= 400 || code != 0 {
        let msg = val
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("夸克接口返回异常");
        return Err(SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: msg.to_string(),
        });
    }
    let list = val
        .pointer("/data/list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let fid = item
            .get("fid")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let name = item
            .get("file_name")
            .and_then(Value::as_str)
            .unwrap_or("unnamed")
            .to_string();
        let is_dir = item.get("dir").and_then(Value::as_bool).unwrap_or(false)
            || item.get("file_type").and_then(Value::as_i64) == Some(0);
        let size = item.get("size").and_then(Value::as_u64).unwrap_or(0);
        let updated_at = item
            .get("updated_at")
            .and_then(Value::as_i64)
            .map(|t| t.to_string());
        out.push(NetdiskEntry {
            id: fid.clone(),
            name,
            path: fid,
            is_dir,
            size,
            updated_at,
        });
    }
    Ok(out)
}

pub async fn quark_resolve_download(
    cookie: &str,
    fid: &str,
    proxy_url: Option<&str>,
) -> AppResult<ResolvedFile> {
    if cookie.trim().is_empty() {
        return Err(SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: "请先配置夸克网盘 Cookie".to_string(),
        });
    }
    let client = build_http_client(proxy_url)?;
    let resp = client
        .post("https://drive-pc.quark.cn/1/clouddrive/file/download?entry=ft&fr=pc&pr=ucpro")
        .header("Cookie", cookie.trim())
        .header("Referer", "https://pan.quark.cn/")
        .header("User-Agent", QUARK_PC_UA)
        .json(&json!({ "fids": [fid] }))
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: e.to_string(),
        })?;
    let set_cookies = extract_set_cookies(resp.headers());
    let val: Value = resp.json().await.map_err(|e| SwiftPullError::Parser {
        parser: "Quark".to_string(),
        message: e.to_string(),
    })?;
    let merged_cookie = merge_cookie_header(cookie, &set_cookies);
    parse_quark_download_response(&val, &merged_cookie)
}

pub fn parse_quark_download_response(val: &Value, cookie: &str) -> AppResult<ResolvedFile> {
    let code = val.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        let msg = val
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("夸克直链获取失败");
        return Err(SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: msg.to_string(),
        });
    }
    let item = val
        .get("data")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: "返回数据为空".to_string(),
        })?;
    let url = item
        .get("download_url")
        .and_then(Value::as_str)
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: "缺少 download_url 字段".to_string(),
        })?
        .to_string();
    let filename = item
        .get("file_name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| infer_filename_from_url(&url));
    let size = item.get("size").and_then(Value::as_u64);

    let mut headers = HashMap::new();
    headers.insert("Cookie".to_string(), cookie.trim().to_string());
    headers.insert("Referer".to_string(), "https://pan.quark.cn/".to_string());
    headers.insert("User-Agent".to_string(), QUARK_PC_UA.to_string());

    Ok(ResolvedFile {
        url,
        mirror_urls: Vec::new(),
        filename,
        size,
        headers,
        expected_hash: None,
        range_supported: Some(true),
        origin: SourceOrigin::QuarkParser,
    })
}

pub const BAIDU_UA: &str = "pan.baidu.com";

pub async fn baidu_list_files(
    cookie: &str,
    dir: &str,
    proxy_url: Option<&str>,
) -> AppResult<Vec<NetdiskEntry>> {
    if cookie.trim().is_empty() {
        return Err(SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: "请先配置百度网盘 Cookie".to_string(),
        });
    }
    let encoded_dir = url::form_urlencoded::byte_serialize(dir.as_bytes()).collect::<String>();
    let url = format!(
        "https://pan.baidu.com/rest/2.0/xpan/file?method=list&showempty=1&dir={encoded_dir}&limit=100"
    );
    let client = build_http_client(proxy_url)?;
    let resp = client
        .get(&url)
        .header("Cookie", cookie.trim())
        .header("User-Agent", BAIDU_UA)
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: e.to_string(),
        })?;
    let val: Value = resp.json().await.map_err(|e| SwiftPullError::Parser {
        parser: "Baidu".to_string(),
        message: e.to_string(),
    })?;
    parse_baidu_list_response(&val)
}

pub fn parse_baidu_list_response(val: &Value) -> AppResult<Vec<NetdiskEntry>> {
    let errno = val.get("errno").and_then(Value::as_i64).unwrap_or(0);
    if errno != 0 {
        return Err(SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: format!("百度接口返回 errno={errno}（请检查 Cookie 是否有效）"),
        });
    }
    let list = val
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let fs_id = item
            .get("fs_id")
            .map(|v| match v {
                Value::Number(n) => n.to_string(),
                Value::String(s) => s.clone(),
                _ => String::new(),
            })
            .unwrap_or_default();
        let name = item
            .get("server_filename")
            .and_then(Value::as_str)
            .unwrap_or("unnamed")
            .to_string();
        let path = item
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("/")
            .to_string();
        let is_dir = item.get("isdir").and_then(Value::as_i64).unwrap_or(0) != 0;
        let size = item.get("size").and_then(Value::as_u64).unwrap_or(0);
        let updated_at = item
            .get("server_mtime")
            .and_then(Value::as_i64)
            .map(|t| t.to_string());
        out.push(NetdiskEntry {
            id: fs_id,
            name,
            path,
            is_dir,
            size,
            updated_at,
        });
    }
    Ok(out)
}

pub async fn baidu_resolve_download(
    cookie: &str,
    fs_id: &str,
    proxy_url: Option<&str>,
) -> AppResult<ResolvedFile> {
    if cookie.trim().is_empty() {
        return Err(SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: "请先配置百度网盘 Cookie".to_string(),
        });
    }
    let url = format!(
        "https://pan.baidu.com/rest/2.0/xpan/multimedia?method=filemetas&dlink=1&fsids=[{fs_id}]"
    );
    let client = build_http_client(proxy_url)?;
    let resp = client
        .get(&url)
        .header("Cookie", cookie.trim())
        .header("User-Agent", BAIDU_UA)
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: e.to_string(),
        })?;
    let val: Value = resp.json().await.map_err(|e| SwiftPullError::Parser {
        parser: "Baidu".to_string(),
        message: e.to_string(),
    })?;
    parse_baidu_download_response(&val, cookie)
}

pub fn parse_baidu_download_response(val: &Value, cookie: &str) -> AppResult<ResolvedFile> {
    let errno = val.get("errno").and_then(Value::as_i64).unwrap_or(-1);
    if errno != 0 {
        return Err(SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: format!("百度直链接口返回 errno={errno}"),
        });
    }
    let item = val
        .get("list")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: "未找到文件元信息".to_string(),
        })?;
    let dlink = item
        .get("dlink")
        .and_then(Value::as_str)
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: "缺少 dlink 字段".to_string(),
        })?
        .to_string();
    let filename = item
        .get("filename")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| infer_filename_from_url(&dlink));
    let size = item.get("size").and_then(Value::as_u64);

    let mut headers = HashMap::new();
    headers.insert("Cookie".to_string(), cookie.trim().to_string());
    headers.insert("User-Agent".to_string(), BAIDU_UA.to_string());

    Ok(ResolvedFile {
        url: dlink,
        mirror_urls: Vec::new(),
        filename,
        size,
        headers,
        expected_hash: None,
        range_supported: Some(true),
        origin: SourceOrigin::BaiduParser,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linkswift_curl_and_aria2c_snippets() {
        let curl = r#"curl -H "Cookie: a=1; b=2" -H "Referer: https://pan.quark.cn/" -o "demo.zip" "https://dl.quark.cn/file/demo.zip?t=1""#;
        let rf = parse_linkswift_snippet(curl).unwrap();
        assert_eq!(rf.url, "https://dl.quark.cn/file/demo.zip?t=1");
        assert_eq!(rf.filename, "demo.zip");
        assert_eq!(rf.headers.get("Cookie").map(String::as_str), Some("a=1; b=2"));
        assert_eq!(rf.headers.get("Referer").map(String::as_str), Some("https://pan.quark.cn/"));

        let aria2 = r#"aria2c "https://pcs.baidu.com/x.bin" --out="baidu.bin" --header="User-Agent: pan.baidu.com""#;
        let rf2 = parse_linkswift_snippet(aria2).unwrap();
        assert_eq!(rf2.filename, "baidu.bin");
        assert_eq!(rf2.headers.get("User-Agent").map(String::as_str), Some("pan.baidu.com"));
    }

    #[test]
    fn github_mirrors_and_latest_yml_sha512() {
        let url = "https://github.com/stablyai/orca/releases/download/v1.4.327/orca-windows-setup.exe";
        let mirrors = build_github_mirrors(url, &["https://ghproxy.net".to_string()]);
        assert_eq!(
            mirrors,
            vec!["https://ghproxy.net/https://github.com/stablyai/orca/releases/download/v1.4.327/orca-windows-setup.exe"]
        );

        let yml = "version: 1.4.327\nfiles:\n  - url: orca-windows-setup.exe\n    sha512: ABC123==\npath: orca-windows-setup.exe\nsha512: ABC123==\n";
        assert_eq!(
            parse_latest_yml_sha512(yml, "orca-windows-setup.exe"),
            Some(HashSpec::Sha512Base64("ABC123==".into()))
        );
    }

    #[test]
    fn quark_and_baidu_response_parsers() {
        let quark_list = json!({
            "code": 0,
            "status": 200,
            "data": {
                "list": [
                    { "fid": "f1", "file_name": "docs", "dir": true, "size": 0 },
                    { "fid": "f2", "file_name": "a.zip", "dir": false, "size": 4096 }
                ]
            }
        });
        let entries = parse_quark_list_response(&quark_list).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries[0].is_dir);
        assert_eq!(entries[1].size, 4096);

        let quark_dl = json!({
            "code": 0,
            "data": [{ "download_url": "https://dl.quark.cn/a.zip", "file_name": "a.zip", "size": 4096 }]
        });
        let rf = parse_quark_download_response(&quark_dl, "qk=1").unwrap();
        assert_eq!(rf.origin, SourceOrigin::QuarkParser);
        assert_eq!(rf.headers.get("Cookie").map(String::as_str), Some("qk=1"));

        let baidu_dl = json!({
            "errno": 0,
            "list": [{ "dlink": "https://d.pcs.baidu.com/f", "filename": "b.iso", "size": 8192 }]
        });
        let bf = parse_baidu_download_response(&baidu_dl, "BDUSS=xyz").unwrap();
        assert_eq!(bf.origin, SourceOrigin::BaiduParser);
        assert_eq!(bf.headers.get("User-Agent").map(String::as_str), Some("pan.baidu.com"));
    }

    #[tokio::test]
    async fn parses_magnet_torrent_ftp_and_thunder_links() {
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Ubuntu%2024.04.iso";
        let m = smart_resolve(magnet, &HashMap::new(), None, &[]).await.unwrap();
        assert_eq!(m.origin, SourceOrigin::BitTorrent);
        assert_eq!(m.filename, "Ubuntu 24.04.iso");

        let magnet_no_dn = "magnet:?xt=urn:btih:abcdef1234567890";
        assert_eq!(extract_magnet_display_name(magnet_no_dn), "magnet_abcdef12");

        let local_torrent = r"D:\Downloads\debian-12.torrent";
        let t = smart_resolve(local_torrent, &HashMap::new(), None, &[]).await.unwrap();
        assert_eq!(t.origin, SourceOrigin::BitTorrent);
        assert_eq!(t.filename, "debian-12.torrent");

        let local_meta = "file:///D:/Downloads/archive.meta4";
        let ml = smart_resolve(local_meta, &HashMap::new(), None, &[]).await.unwrap();
        assert_eq!(ml.origin, SourceOrigin::Metalink);
        assert_eq!(ml.filename, "archive.meta4");

        let ftp = "ftp://ftp.example.com/pub/release.tar.gz";
        let f = smart_resolve(ftp, &HashMap::new(), None, &[]).await.unwrap();
        assert_eq!(f.origin, SourceOrigin::FtpSftp);
        assert_eq!(f.filename, "release.tar.gz");

        let inner = "ftp://ftp.example.com/pub/tool.zip";
        let encoded = base64::engine::general_purpose::STANDARD.encode(format!("AA{inner}ZZ"));
        let thunder = format!("thunder://{encoded}");
        assert_eq!(decode_thunder_url(&thunder).as_deref(), Some(inner));
        let th = smart_resolve(&thunder, &HashMap::new(), None, &[]).await.unwrap();
        assert_eq!(th.url, inner);
        assert_eq!(th.origin, SourceOrigin::FtpSftp);
    }

    #[test]
    fn splits_batch_links_while_preserving_share_blurbs_and_curl() {
        let batch = "https://example.com/a.zip\nmagnet:?xt=urn:btih:d05fede5d825a395be3d4fa5ad27d4e5d9dd2a8d\n  \nftp://ftp.example.com/b.iso";
        let split = split_batch_inputs(batch);
        assert_eq!(split.len(), 3);
        assert!(split[1].starts_with("magnet:"));

        let curl = "curl -H \"Cookie: a=1\"\n https://example.com/x.zip";
        assert_eq!(split_batch_inputs(curl).len(), 1);

        let share_blurb = "我用夸克网盘分享了文件\n链接：https://pan.quark.cn/s/abcdef123456\n提取码：Ab12";
        let preserved = split_batch_inputs(share_blurb);
        assert_eq!(preserved.len(), 1);
        assert!(preserved[0].contains("提取码"));
    }
}
