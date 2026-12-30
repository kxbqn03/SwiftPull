use crate::{BAIDU_UA, QUARK_PC_UA};
use core_model::{
    AppResult, ResolvedFile, ShareFileItem, ShareParseResult, ShareProvider, SourceOrigin,
    SwiftPullError, infer_filename_from_url,
};
use engine_native::build_http_client;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

pub fn is_netdisk_share_url(text: &str) -> bool {
    extract_share_url_and_pwd(text, None).is_some()
}

pub fn extract_share_url_and_pwd(
    raw_text: &str,
    explicit_pwd: Option<&str>,
) -> Option<(ShareProvider, String, Option<String>)> {
    let url = extract_first_http_url(raw_text)?;
    let parsed = url::Url::parse(&url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let path = parsed.path();

    let provider = if (host.ends_with("123pan.com")
        || host.ends_with("123pan.cn")
        || host.ends_with("123684.com")
        || host.ends_with("123865.com")
        || host.ends_with("123912.com")
        || host.ends_with("123952.com"))
        && path.contains("/s/")
    {
        ShareProvider::Pan123
    } else if host == "pan.quark.cn" && path.contains("/s/") {
        ShareProvider::Quark
    } else if host == "cloud.189.cn" && (path.starts_with("/t/") || path.contains("/web/share")) {
        ShareProvider::Tianyi
    } else if host == "pan.baidu.com" && path.contains("/s/") {
        ShareProvider::Baidu
    } else if is_lanzou_host(&host) {
        ShareProvider::Lanzou
    } else {
        return None;
    };

    let pwd = explicit_pwd
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            parsed.query_pairs().find_map(|(k, v)| {
                let kl = k.to_ascii_lowercase();
                if matches!(kl.as_str(), "pwd" | "passcode" | "code" | "accesscode")
                    && !v.trim().is_empty()
                {
                    Some(v.trim().to_string())
                } else {
                    None
                }
            })
        })
        .or_else(|| extract_passcode_from_text(raw_text));

    Some((provider, url, pwd))
}

fn is_lanzou_host(host: &str) -> bool {
    let prefixes = [
        "lanzou", "lanzn", "ilanzou",
    ];
    prefixes.iter().any(|p| host.contains(p))
        && (host.ends_with(".com") || host.ends_with(".cn") || host.ends_with(".net"))
}

fn extract_first_http_url(text: &str) -> Option<String> {
    for marker in ["https://", "http://"] {
        if let Some(pos) = text.find(marker) {
            let tail = &text[pos..];
            let end = tail
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(c, '，' | '。' | '；' | '！' | '）' | ')' | ']' | '>' | '"' | '\'')
                })
                .unwrap_or(tail.len());
            let candidate = tail[..end].trim_end_matches(['.', ',', ';', '/']);
            if !candidate.is_empty() {
                return Some(candidate.to_string());
            }
        }
    }
    None
}

fn extract_passcode_from_text(text: &str) -> Option<String> {
    for keyword in ["提取码", "访问码", "密码", "pwd=", "code="] {
        if let Some(pos) = text.find(keyword) {
            let after = &text[pos + keyword.len()..];
            let trimmed = after
                .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '：' | '=' | '"' | '\''));
            let code: String = trimmed
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if (3..=10).contains(&code.len()) {
                return Some(code);
            }
        }
    }
    None
}

fn extract_last_path_segment(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let seg = parsed.path_segments()?.rfind(|s| !s.is_empty())?;
    Some(seg.to_string())
}

fn client_with_timeout(proxy_url: Option<&str>) -> AppResult<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::limited(10));
    if let Some(p) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let proxy = reqwest::Proxy::all(p).map_err(|e| SwiftPullError::InvalidInput(e.to_string()))?;
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|e| SwiftPullError::Network(e.to_string()))
}

pub async fn parse_share_link(
    raw_text: &str,
    explicit_pwd: Option<&str>,
    optional_cookie: Option<&str>,
    proxy_url: Option<&str>,
) -> AppResult<ShareParseResult> {
    let (provider, share_url, passcode) = extract_share_url_and_pwd(raw_text, explicit_pwd)
        .ok_or_else(|| {
            SwiftPullError::Parser {
                parser: "ShareLink".to_string(),
                message: "未识别出支持的网盘分享链接（支持 123云盘 / 夸克 / 天翼 / 蓝奏云 / 百度）".to_string(),
            }
        })?;

    match provider {
        ShareProvider::Pan123 => parse_123pan_share(&share_url, passcode, proxy_url).await,
        ShareProvider::Quark => parse_quark_share(&share_url, passcode, optional_cookie, proxy_url).await,
        ShareProvider::Tianyi => parse_tianyi_share(&share_url, passcode, optional_cookie, proxy_url).await,
        ShareProvider::Baidu => parse_baidu_share(&share_url, passcode, optional_cookie, proxy_url).await,
        ShareProvider::Lanzou => parse_lanzou_share(&share_url, passcode, proxy_url).await,
    }
}

pub async fn resolve_share_item(
    item: &ShareFileItem,
    optional_cookie: Option<&str>,
    proxy_url: Option<&str>,
) -> AppResult<ResolvedFile> {
    if let Some(direct) = item.direct_url.as_deref().filter(|s| !s.trim().is_empty()) {
        return Ok(ResolvedFile {
            url: direct.to_string(),
            mirror_urls: Vec::new(),
            filename: item.name.clone(),
            size: if item.size > 0 { Some(item.size) } else { None },
            headers: item.headers.clone(),
            expected_hash: None,
            range_supported: None,
            origin: item.provider.to_origin(),
        });
    }

    match item.provider {
        ShareProvider::Pan123 => resolve_123pan_item(item, proxy_url).await,
        ShareProvider::Quark => resolve_quark_item(item, optional_cookie, proxy_url).await,
        ShareProvider::Tianyi => resolve_tianyi_item(item, optional_cookie, proxy_url).await,
        ShareProvider::Baidu => resolve_baidu_item(item, optional_cookie, proxy_url).await,
        ShareProvider::Lanzou => Err(SwiftPullError::Parser {
            parser: "Lanzou".to_string(),
            message: "该蓝奏云条目未包含直链，请重新解析".to_string(),
        }),
    }
}

// =========================================================================
// 1. 123云盘（免登录公开分享解析 + 直链获取）
// =========================================================================

async fn parse_123pan_share(
    share_url: &str,
    passcode: Option<String>,
    proxy_url: Option<&str>,
) -> AppResult<ShareParseResult> {
    let share_key = extract_last_path_segment(share_url).ok_or_else(|| SwiftPullError::Parser {
        parser: "123pan".to_string(),
        message: "无法提取 123 云盘 shareKey".to_string(),
    })?;
    let pwd = passcode.clone().unwrap_or_default();
    let encoded_pwd = url::form_urlencoded::byte_serialize(pwd.as_bytes()).collect::<String>();
    let api_url = format!(
        "https://www.123pan.com/b/api/share/get?limit=100&next=1&orderBy=file_name&orderDirection=asc&shareKey={share_key}&SharePwd={encoded_pwd}&ParentFileId=0"
    );
    let client = client_with_timeout(proxy_url)?;
    let val: Value = client
        .get(&api_url)
        .header("User-Agent", BROWSER_UA)
        .header("Referer", share_url)
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "123pan".to_string(),
            message: e.to_string(),
        })?
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "123pan".to_string(),
            message: e.to_string(),
        })?;

    parse_123pan_share_json(&val, share_url, &share_key, passcode)
}

pub fn parse_123pan_share_json(
    val: &Value,
    share_url: &str,
    share_key: &str,
    passcode: Option<String>,
) -> AppResult<ShareParseResult> {
    let code = val.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        let msg = val
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("123云盘分享解析失败");
        return Err(SwiftPullError::Parser {
            parser: "123pan".to_string(),
            message: msg.to_string(),
        });
    }
    let list = val
        .pointer("/data/InfoList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut items = Vec::with_capacity(list.len());
    for entry in list {
        let file_id = entry
            .get("FileId")
            .map(|v| match v {
                Value::Number(n) => n.to_string(),
                Value::String(s) => s.clone(),
                _ => String::new(),
            })
            .unwrap_or_default();
        let name = entry
            .get("FileName")
            .and_then(Value::as_str)
            .unwrap_or("unnamed")
            .to_string();
        let is_dir = entry.get("Type").and_then(Value::as_i64).unwrap_or(0) == 1;
        let size = entry.get("Size").and_then(Value::as_u64).unwrap_or(0);
        let etag = entry
            .get("Etag")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let s3_key_flag = entry
            .get("S3KeyFlag")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();

        let mut meta = HashMap::new();
        meta.insert("share_key".to_string(), share_key.to_string());
        meta.insert("etag".to_string(), etag);
        meta.insert("s3_key_flag".to_string(), s3_key_flag);
        meta.insert("size".to_string(), size.to_string());

        items.push(ShareFileItem {
            provider: ShareProvider::Pan123,
            file_id,
            name,
            size,
            is_dir,
            direct_url: None,
            headers: HashMap::new(),
            meta,
        });
    }

    Ok(ShareParseResult {
        provider: ShareProvider::Pan123,
        share_url: share_url.to_string(),
        passcode,
        title: Some(format!("123云盘分享 ({share_key})")),
        note: Some("免登录已解析公开分享文件，点击「直接下载」获取直链。".to_string()),
        items,
    })
}

async fn resolve_123pan_item(
    item: &ShareFileItem,
    proxy_url: Option<&str>,
) -> AppResult<ResolvedFile> {
    let share_key = item.meta.get("share_key").cloned().unwrap_or_default();
    let etag = item.meta.get("etag").cloned().unwrap_or_default();
    let s3_key_flag = item.meta.get("s3_key_flag").cloned().unwrap_or_default();
    let file_id_num: i64 = item.file_id.parse().unwrap_or(0);

    let client = client_with_timeout(proxy_url)?;
    let get_url = format!(
        "https://www.123pan.com/b/api/share/download/info?Etag={etag}&FileID={}&S3keyFlag={s3_key_flag}&ShareKey={share_key}&Size={}",
        item.file_id, item.size
    );
    let first = client
        .get(&get_url)
        .header("User-Agent", BROWSER_UA)
        .header("Platform", "web")
        .send()
        .await;

    let val: Value = match first {
        Ok(resp) if resp.status().is_success() => resp.json().await.unwrap_or(Value::Null),
        _ => {
            client
                .post("https://www.123pan.com/api/share/download/info")
                .header("User-Agent", BROWSER_UA)
                .header("Platform", "ios")
                .json(&json!({
                    "ShareKey": share_key,
                    "FileID": file_id_num,
                    "S3keyFlag": s3_key_flag,
                    "Size": item.size,
                    "Etag": etag
                }))
                .send()
                .await
                .map_err(|e| SwiftPullError::Parser {
                    parser: "123pan".to_string(),
                    message: e.to_string(),
                })?
                .json()
                .await
                .map_err(|e| SwiftPullError::Parser {
                    parser: "123pan".to_string(),
                    message: e.to_string(),
                })?
        }
    };

    let dl_url = val
        .pointer("/data/DownloadURL")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            let msg = val
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("123云盘未返回 DownloadURL（可能受官方游客流量限制）");
            SwiftPullError::Parser {
                parser: "123pan".to_string(),
                message: msg.to_string(),
            }
        })?
        .to_string();

    Ok(ResolvedFile {
        url: dl_url,
        mirror_urls: Vec::new(),
        filename: item.name.clone(),
        size: if item.size > 0 { Some(item.size) } else { None },
        headers: HashMap::new(),
        expected_hash: None,
        range_supported: Some(true),
        origin: SourceOrigin::Manual,
    })
}

// =========================================================================
// 2. 夸克网盘（免登录解析分享列表；直链受官方游客大小限制）
// =========================================================================

async fn parse_quark_share(
    share_url: &str,
    passcode: Option<String>,
    optional_cookie: Option<&str>,
    proxy_url: Option<&str>,
) -> AppResult<ShareParseResult> {
    let pwd_id = extract_last_path_segment(share_url).ok_or_else(|| SwiftPullError::Parser {
        parser: "Quark".to_string(),
        message: "无法提取夸克分享 pwd_id".to_string(),
    })?;
    let client = client_with_timeout(proxy_url)?;
    let mut tok_req = client
        .post("https://drive-pc.quark.cn/1/clouddrive/share/sharepage/token?pr=ucpro&fr=pc")
        .header("User-Agent", QUARK_PC_UA)
        .header("Referer", "https://pan.quark.cn/")
        .json(&json!({
            "pwd_id": pwd_id,
            "passcode": passcode.clone().unwrap_or_default()
        }));
    if let Some(ck) = optional_cookie.map(str::trim).filter(|s| !s.is_empty()) {
        tok_req = tok_req.header("Cookie", ck);
    }
    let tok_val: Value = tok_req
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: e.to_string(),
        })?
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: e.to_string(),
        })?;

    let stoken = tok_val
        .pointer("/data/stoken")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            let msg = tok_val
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("夸克分享 token 获取失败（请检查提取码或链接是否有效）");
            SwiftPullError::Parser {
                parser: "Quark".to_string(),
                message: msg.to_string(),
            }
        })?
        .to_string();
    let title = tok_val
        .pointer("/data/title")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let encoded_stoken = url::form_urlencoded::byte_serialize(stoken.as_bytes()).collect::<String>();
    let detail_url = format!(
        "https://drive-pc.quark.cn/1/clouddrive/share/sharepage/detail?pr=ucpro&fr=pc&pwd_id={pwd_id}&stoken={encoded_stoken}&pdir_fid=0&_page=1&_size=100&_fetch_banner=0&_fetch_share=0&_fetch_total=1"
    );
    let mut det_req = client
        .get(&detail_url)
        .header("User-Agent", QUARK_PC_UA)
        .header("Referer", "https://pan.quark.cn/");
    if let Some(ck) = optional_cookie.map(str::trim).filter(|s| !s.is_empty()) {
        det_req = det_req.header("Cookie", ck);
    }
    let det_val: Value = det_req
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: e.to_string(),
        })?
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: e.to_string(),
        })?;

    parse_quark_share_json(&det_val, share_url, &pwd_id, &stoken, passcode, title)
}

pub fn parse_quark_share_json(
    det_val: &Value,
    share_url: &str,
    pwd_id: &str,
    stoken: &str,
    passcode: Option<String>,
    title: Option<String>,
) -> AppResult<ShareParseResult> {
    let code = det_val.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        let msg = det_val
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("夸克分享目录读取失败");
        return Err(SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: msg.to_string(),
        });
    }
    let list = det_val
        .pointer("/data/list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut items = Vec::with_capacity(list.len());
    for entry in list {
        let fid = entry
            .get("fid")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let name = entry
            .get("file_name")
            .and_then(Value::as_str)
            .unwrap_or("unnamed")
            .to_string();
        let is_dir = entry.get("dir").and_then(Value::as_bool).unwrap_or(false)
            || entry.get("file_type").and_then(Value::as_i64) == Some(0);
        let size = entry.get("size").and_then(Value::as_u64).unwrap_or(0);
        let share_fid_token = entry
            .get("share_fid_token")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();

        let mut meta = HashMap::new();
        meta.insert("pwd_id".to_string(), pwd_id.to_string());
        meta.insert("stoken".to_string(), stoken.to_string());
        meta.insert("share_fid_token".to_string(), share_fid_token);

        items.push(ShareFileItem {
            provider: ShareProvider::Quark,
            file_id: fid,
            name,
            size,
            is_dir,
            direct_url: None,
            headers: HashMap::new(),
            meta,
        });
    }

    Ok(ShareParseResult {
        provider: ShareProvider::Quark,
        share_url: share_url.to_string(),
        passcode,
        title,
        note: Some(
            "免登录已解析夸克分享列表；注：夸克服务端对大文件游客直链有限制，若提示超出游客大小请填写本人 Cookie 或用浏览器 LinkSwift 推送。"
                .to_string(),
        ),
        items,
    })
}

async fn resolve_quark_item(
    item: &ShareFileItem,
    optional_cookie: Option<&str>,
    proxy_url: Option<&str>,
) -> AppResult<ResolvedFile> {
    let client = client_with_timeout(proxy_url)?;
    let mut body = serde_json::Map::new();
    body.insert("fids".to_string(), json!([item.file_id]));
    if let Some(tok) = item.meta.get("share_fid_token").filter(|s| !s.trim().is_empty()) {
        body.insert("fids_token".to_string(), json!([tok]));
    }
    if let Some(pwd_id) = item.meta.get("pwd_id").filter(|s| !s.trim().is_empty()) {
        body.insert("pwd_id".to_string(), json!(pwd_id));
    }
    if let Some(stoken) = item.meta.get("stoken").filter(|s| !s.trim().is_empty()) {
        body.insert("stoken".to_string(), json!(stoken));
    }

    let base_cookie = optional_cookie.map(str::trim).unwrap_or("");
    let mut req = client
        .post("https://drive-pc.quark.cn/1/clouddrive/file/download?entry=ft&fr=pc&pr=ucpro")
        .header("User-Agent", QUARK_PC_UA)
        .header("Referer", "https://pan.quark.cn/")
        .json(&Value::Object(body));
    if !base_cookie.is_empty() {
        req = req.header("Cookie", base_cookie);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: e.to_string(),
        })?;
    let set_cookies = crate::extract_set_cookies(resp.headers());
    let val: Value = resp
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: e.to_string(),
        })?;

    if let Some(dl) = val
        .get("data")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|x| x.get("download_url"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        let mut headers = HashMap::new();
        headers.insert("User-Agent".to_string(), QUARK_PC_UA.to_string());
        headers.insert("Referer".to_string(), "https://pan.quark.cn/".to_string());
        let merged = crate::merge_cookie_header(base_cookie, &set_cookies);
        if !merged.is_empty() {
            headers.insert("Cookie".to_string(), merged);
        }
        return Ok(ResolvedFile {
            url: dl.to_string(),
            mirror_urls: Vec::new(),
            filename: item.name.clone(),
            size: if item.size > 0 { Some(item.size) } else { None },
            headers,
            expected_hash: None,
            range_supported: Some(true),
            origin: SourceOrigin::QuarkParser,
        });
    }

    // When logged in with a Cookie and direct share download did not yield download_url,
    // attempt Quark's official save-to-own-drive then download flow automatically
    // (required for large shared archives like 2.63 GB .zip files).
    let code = val.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if !base_cookie.is_empty() {
        let merged = crate::merge_cookie_header(base_cookie, &set_cookies);
        if let Ok(saved_rf) = quark_auto_save_and_download(&client, item, &merged, proxy_url).await {
            return Ok(saved_rf);
        }
    }

    let server_msg = val
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("需要登录账号");
    let message = match code {
        31001 if base_cookie.is_empty() => "夸克官方限制未登录游客仅能下载单张图片（压缩包/视频等文件需登录）。请点击上方「夸克扫码登录」或填入本人 Cookie 后重试".to_string(),
        31001 => "夸克登录态已失效或缺少 __puus（code=31001），请点击上方「夸克已登录（重扫）」重新扫码".to_string(),
        23018 => "超出夸克游客大小限制，请点击上方「夸克扫码登录」或填入本人 Cookie 后重试".to_string(),
        _ => format!("夸克直链获取失败（code={code}: {server_msg}）"),
    };
    Err(SwiftPullError::Parser {
        parser: "Quark".to_string(),
        message,
    })
}

async fn quark_auto_save_and_download(
    client: &reqwest::Client,
    item: &ShareFileItem,
    cookie: &str,
    proxy_url: Option<&str>,
) -> AppResult<ResolvedFile> {
    let pwd_id = item
        .meta
        .get("pwd_id")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: "missing pwd_id for auto-save".to_string(),
        })?;
    let stoken = item
        .meta
        .get("stoken")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: "missing stoken for auto-save".to_string(),
        })?;
    let fid_token = item
        .meta
        .get("share_fid_token")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: "missing share_fid_token for auto-save".to_string(),
        })?;

    let save_resp = client
        .post("https://drive-pc.quark.cn/1/clouddrive/share/sharepage/save?pr=ucpro&fr=pc")
        .header("User-Agent", QUARK_PC_UA)
        .header("Referer", "https://pan.quark.cn/")
        .header("Cookie", cookie)
        .json(&json!({
            "fid_list": [item.file_id],
            "fid_token_list": [fid_token],
            "to_pdir_fid": "0",
            "pwd_id": pwd_id,
            "stoken": stoken,
            "pdir_fid": "0",
            "scene": "link"
        }))
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: e.to_string(),
        })?;
    let mut merged_cookie = crate::merge_cookie_header(cookie, &crate::extract_set_cookies(save_resp.headers()));
    let save_val: Value = save_resp.json().await.map_err(|e| SwiftPullError::Parser {
        parser: "Quark".to_string(),
        message: e.to_string(),
    })?;
    let task_id = save_val
        .pointer("/data/task_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Quark".to_string(),
            message: "auto-save returned no task_id".to_string(),
        })?;

    let mut saved_fid = None;
    for retry in 0..8 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let task_url = format!(
            "https://drive-pc.quark.cn/1/clouddrive/task?pr=ucpro&fr=pc&task_id={task_id}&retry_index={retry}"
        );
        let t_resp = client
            .get(&task_url)
            .header("User-Agent", QUARK_PC_UA)
            .header("Referer", "https://pan.quark.cn/")
            .header("Cookie", &merged_cookie)
            .send()
            .await
            .map_err(|e| SwiftPullError::Parser {
                parser: "Quark".to_string(),
                message: e.to_string(),
            })?;
        merged_cookie = crate::merge_cookie_header(&merged_cookie, &crate::extract_set_cookies(t_resp.headers()));
        let t_val: Value = t_resp.json().await.unwrap_or(Value::Null);
        let status = t_val.pointer("/data/status").and_then(Value::as_i64).unwrap_or(0);
        if status == 2 {
            if let Some(fid) = t_val
                .pointer("/data/save_as/save_as_top_fids/0")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                saved_fid = Some(fid.to_string());
                break;
            }
        }
    }

    let final_fid = saved_fid.ok_or_else(|| SwiftPullError::Parser {
        parser: "Quark".to_string(),
        message: "auto-save task timed out".to_string(),
    })?;
    crate::quark_resolve_download(&merged_cookie, &final_fid, proxy_url).await
}

// =========================================================================
// 3. 天翼云盘（免登录公开分享信息 + 目录读取）
// =========================================================================

async fn parse_tianyi_share(
    share_url: &str,
    passcode: Option<String>,
    optional_cookie: Option<&str>,
    proxy_url: Option<&str>,
) -> AppResult<ShareParseResult> {
    let parsed = url::Url::parse(share_url).map_err(|e| SwiftPullError::Parser {
        parser: "Tianyi".to_string(),
        message: e.to_string(),
    })?;
    let share_code = parsed
        .query_pairs()
        .find(|(k, _)| k.eq_ignore_ascii_case("code"))
        .map(|(_, v)| v.into_owned())
        .or_else(|| extract_last_path_segment(share_url))
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Tianyi".to_string(),
            message: "无法提取天翼云盘 shareCode".to_string(),
        })?;

    let client = client_with_timeout(proxy_url)?;
    let info_url = format!(
        "https://cloud.189.cn/api/open/share/getShareInfoByCodeV2.action?shareCode={share_code}"
    );
    let mut req = client
        .get(&info_url)
        .header("User-Agent", BROWSER_UA)
        .header("Accept", "application/json;charset=UTF-8");
    if let Some(ck) = optional_cookie.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header("Cookie", ck);
    }
    let val: Value = req
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Tianyi".to_string(),
            message: e.to_string(),
        })?
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Tianyi".to_string(),
            message: e.to_string(),
        })?;

    if val.get("needAccessCode").and_then(Value::as_i64) == Some(1) {
        if let Some(pwd) = passcode.as_deref() {
            let check_url = format!(
                "https://cloud.189.cn/api/open/share/checkAccessCode.action?shareCode={share_code}&accessCode={pwd}"
            );
            let _ = client
                .get(&check_url)
                .header("User-Agent", BROWSER_UA)
                .header("Accept", "application/json;charset=UTF-8")
                .send()
                .await;
        }
    }

    parse_tianyi_info_json(&val, share_url, passcode)
}

pub fn parse_tianyi_info_json(
    val: &Value,
    share_url: &str,
    passcode: Option<String>,
) -> AppResult<ShareParseResult> {
    let share_id = val
        .get("shareId")
        .map(|v| match v {
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            _ => String::new(),
        })
        .unwrap_or_default();
    if share_id.is_empty() {
        let msg = val
            .get("res_message")
            .and_then(Value::as_str)
            .unwrap_or("天翼云盘分享解析失败");
        return Err(SwiftPullError::Parser {
            parser: "Tianyi".to_string(),
            message: msg.to_string(),
        });
    }
    let file_id = val
        .get("fileId")
        .map(|v| match v {
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            _ => String::new(),
        })
        .unwrap_or_default();
    let file_name = val
        .get("fileName")
        .and_then(Value::as_str)
        .unwrap_or("天翼云盘文件")
        .to_string();
    let is_folder = val.get("isFolder").and_then(Value::as_bool).unwrap_or(false);
    let file_size = val.get("fileSize").and_then(Value::as_u64).unwrap_or(0);

    let mut meta = HashMap::new();
    meta.insert("share_id".to_string(), share_id);
    if let Some(p) = &passcode {
        meta.insert("pwd".to_string(), p.clone());
    }

    let items = vec![ShareFileItem {
        provider: ShareProvider::Tianyi,
        file_id,
        name: file_name.clone(),
        size: file_size,
        is_dir: is_folder,
        direct_url: None,
        headers: HashMap::new(),
        meta,
    }];

    Ok(ShareParseResult {
        provider: ShareProvider::Tianyi,
        share_url: share_url.to_string(),
        passcode,
        title: Some(file_name),
        note: Some("免登录已解析天翼云盘公开分享信息。".to_string()),
        items,
    })
}

async fn resolve_tianyi_item(
    item: &ShareFileItem,
    optional_cookie: Option<&str>,
    proxy_url: Option<&str>,
) -> AppResult<ResolvedFile> {
    let share_id = item.meta.get("share_id").cloned().unwrap_or_default();
    let url = format!(
        "https://cloud.189.cn/api/open/file/getFileDownloadUrl.action?fileId={}&dt=1&shareId={share_id}",
        item.file_id
    );
    let client = client_with_timeout(proxy_url)?;
    let mut req = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .header("Accept", "application/json;charset=UTF-8");
    if let Some(ck) = optional_cookie.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header("Cookie", ck);
    }
    let val: Value = req
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Tianyi".to_string(),
            message: e.to_string(),
        })?
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Tianyi".to_string(),
            message: e.to_string(),
        })?;
    let dl = val
        .get("fileDownloadUrl")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Tianyi".to_string(),
            message: "天翼云盘未返回 fileDownloadUrl（大文件可能需登录或使用 LinkSwift 推送）".to_string(),
        })?;
    Ok(ResolvedFile {
        url: dl.to_string(),
        mirror_urls: Vec::new(),
        filename: item.name.clone(),
        size: if item.size > 0 { Some(item.size) } else { None },
        headers: HashMap::new(),
        expected_hash: None,
        range_supported: Some(true),
        origin: SourceOrigin::Manual,
    })
}

// =========================================================================
// 4. 百度网盘（免登录读取分享列表；直链需登录 Cookie 或 LinkSwift）
// =========================================================================

async fn parse_baidu_share(
    share_url: &str,
    passcode: Option<String>,
    optional_cookie: Option<&str>,
    proxy_url: Option<&str>,
) -> AppResult<ShareParseResult> {
    let raw_seg = extract_last_path_segment(share_url).ok_or_else(|| SwiftPullError::Parser {
        parser: "Baidu".to_string(),
        message: "无法提取百度分享 shorturl".to_string(),
    })?;
    let surl = raw_seg.strip_prefix('1').unwrap_or(&raw_seg);
    let pwd = passcode.clone().unwrap_or_default();
    let api_url = format!(
        "https://pan.baidu.com/share/wxlist?channel=weixin&version=2.2.2&clienttype=25&web=1&shorturl={surl}&pwd={pwd}&root=1&page=1&num=100"
    );
    let client = client_with_timeout(proxy_url)?;
    let mut req = client
        .get(&api_url)
        .header("User-Agent", "netdisk");
    if let Some(ck) = optional_cookie.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header("Cookie", ck);
    }
    let val: Value = req
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: e.to_string(),
        })?
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: e.to_string(),
        })?;

    parse_baidu_wxlist_json(&val, share_url, surl, passcode)
}

pub fn parse_baidu_wxlist_json(
    val: &Value,
    share_url: &str,
    surl: &str,
    passcode: Option<String>,
) -> AppResult<ShareParseResult> {
    let errno = val.get("errno").and_then(Value::as_i64).unwrap_or(-1);
    if errno != 0 {
        return Err(SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: format!("百度分享列表接口返回 errno={errno}（请确认提取码是否正确）"),
        });
    }
    let list = val
        .pointer("/data/list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let uk = val
        .pointer("/data/uk")
        .map(|v| v.to_string())
        .unwrap_or_default();
    let shareid = val
        .pointer("/data/shareid")
        .map(|v| v.to_string())
        .unwrap_or_default();

    let mut items = Vec::with_capacity(list.len());
    for entry in list {
        let fs_id = entry
            .get("fs_id")
            .map(|v| match v {
                Value::Number(n) => n.to_string(),
                Value::String(s) => s.clone(),
                _ => String::new(),
            })
            .unwrap_or_default();
        let name = entry
            .get("server_filename")
            .and_then(Value::as_str)
            .unwrap_or("unnamed")
            .to_string();
        let is_dir = entry.get("isdir").and_then(Value::as_i64).unwrap_or(0) != 0;
        let size = entry.get("size").and_then(Value::as_u64).unwrap_or(0);

        let mut meta = HashMap::new();
        meta.insert("surl".to_string(), surl.to_string());
        meta.insert("uk".to_string(), uk.clone());
        meta.insert("shareid".to_string(), shareid.clone());

        items.push(ShareFileItem {
            provider: ShareProvider::Baidu,
            file_id: fs_id,
            name,
            size,
            is_dir,
            direct_url: None,
            headers: HashMap::new(),
            meta,
        });
    }

    Ok(ShareParseResult {
        provider: ShareProvider::Baidu,
        share_url: share_url.to_string(),
        passcode,
        title: Some(format!("百度网盘分享 ({surl})")),
        note: Some(
            "免登录已解析百度分享文件列表；注：百度服务端下载直链（dlink）需登录本人 Cookie 或通过浏览器 LinkSwift 推送。"
                .to_string(),
        ),
        items,
    })
}

async fn resolve_baidu_item(
    item: &ShareFileItem,
    optional_cookie: Option<&str>,
    proxy_url: Option<&str>,
) -> AppResult<ResolvedFile> {
    let cookie = optional_cookie
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: "百度服务端要求登录后才能签发下载直链（dlink）。请在「百度网盘」页保存本人 Cookie，或在浏览器打开该分享页用 LinkSwift 一键推送。".to_string(),
        })?;

    let client = build_http_client(proxy_url)?;
    let url = format!(
        "https://pan.baidu.com/rest/2.0/xpan/multimedia?method=filemetas&dlink=1&fsids=[{}]",
        item.file_id
    );
    let val: Value = client
        .get(&url)
        .header("Cookie", cookie)
        .header("User-Agent", BAIDU_UA)
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: e.to_string(),
        })?
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Baidu".to_string(),
            message: e.to_string(),
        })?;

    crate::parse_baidu_download_response(&val, cookie)
}

// =========================================================================
// 5. 蓝奏云（免登录直接解析真实直链）
// =========================================================================

async fn parse_lanzou_share(
    share_url: &str,
    passcode: Option<String>,
    proxy_url: Option<&str>,
) -> AppResult<ShareParseResult> {
    let client = client_with_timeout(proxy_url)?;
    let parsed = url::Url::parse(share_url).map_err(|e| SwiftPullError::Parser {
        parser: "Lanzou".to_string(),
        message: e.to_string(),
    })?;
    let origin = format!(
        "{}://{}",
        parsed.scheme(),
        parsed.host_str().unwrap_or_default()
    );

    let html = client
        .get(share_url)
        .header("User-Agent", BROWSER_UA)
        .header("Referer", &origin)
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Lanzou".to_string(),
            message: e.to_string(),
        })?
        .text()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Lanzou".to_string(),
            message: e.to_string(),
        })?;

    // Locate inner iframe URL (/fn?...)
    let iframe_src = extract_between(&html, "src=\"/fn?", "\"")
        .map(|s| format!("{origin}/fn?{s}"));

    let (ajax_page_url, ajax_html) = if let Some(iframe_url) = iframe_src {
        let inner = client
            .get(&iframe_url)
            .header("User-Agent", BROWSER_UA)
            .header("Referer", share_url)
            .send()
            .await
            .map_err(|e| SwiftPullError::Parser {
                parser: "Lanzou".to_string(),
                message: e.to_string(),
            })?
            .text()
            .await
            .map_err(|e| SwiftPullError::Parser {
                parser: "Lanzou".to_string(),
                message: e.to_string(),
            })?;
        (iframe_url, inner)
    } else {
        (share_url.to_string(), html.clone())
    };

    let sign = extract_lanzou_sign(&ajax_html).ok_or_else(|| SwiftPullError::Parser {
        parser: "Lanzou".to_string(),
        message: "未能提取蓝奏云 sign 参数（可能为文件夹或需验证码）".to_string(),
    })?;
    let pwd = passcode.clone().unwrap_or_default();

    let ajax_resp: Value = client
        .post(format!("{origin}/ajaxm.php"))
        .header("User-Agent", BROWSER_UA)
        .header("Referer", &ajax_page_url)
        .form(&[
            ("action", "downprocess"),
            ("signs", "?ctdf"),
            ("sign", sign.as_str()),
            ("p", pwd.as_str()),
            ("kd", "1"),
        ])
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Lanzou".to_string(),
            message: e.to_string(),
        })?
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "Lanzou".to_string(),
            message: e.to_string(),
        })?;

    let dom = ajax_resp.get("dom").and_then(Value::as_str).unwrap_or("");
    let url_part = ajax_resp.get("url").and_then(Value::as_str).unwrap_or("");
    if dom.is_empty() || url_part.is_empty() {
        let inf = ajax_resp
            .get("inf")
            .and_then(Value::as_str)
            .unwrap_or("蓝奏云直链解析失败");
        return Err(SwiftPullError::Parser {
            parser: "Lanzou".to_string(),
            message: inf.to_string(),
        });
    }

    let direct_url = format!("{dom}/file/{url_part}");
    let title = extract_between(&html, "<title>", "</title>")
        .map(|s| s.replace(" - 蓝奏云", "").trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| infer_filename_from_url(&direct_url));

    let mut headers = HashMap::new();
    headers.insert("Referer".to_string(), format!("{origin}/"));
    headers.insert("User-Agent".to_string(), BROWSER_UA.to_string());

    Ok(ShareParseResult {
        provider: ShareProvider::Lanzou,
        share_url: share_url.to_string(),
        passcode,
        title: Some(title.clone()),
        note: Some("免登录已直出蓝奏云真实下载地址！".to_string()),
        items: vec![ShareFileItem {
            provider: ShareProvider::Lanzou,
            file_id: "0".to_string(),
            name: title,
            size: 0,
            is_dir: false,
            direct_url: Some(direct_url),
            headers,
            meta: HashMap::new(),
        }],
    })
}

fn extract_between<'a>(haystack: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let s = haystack.find(start)? + start.len();
    let e = haystack[s..].find(end)?;
    Some(&haystack[s..s + e])
}

fn extract_lanzou_sign(html: &str) -> Option<String> {
    for marker in ["'sign':'", "\"sign\":\"", "wp_sign = '", "wp_sign='"] {
        if let Some(val) = extract_between(html, marker, if marker.contains('\'') { "'" } else { "\"" }) {
            if !val.trim().is_empty() {
                return Some(val.trim().to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_share_url_and_passcode_for_all_platforms() {
        let q = "链接：https://pan.quark.cn/s/abc123def456 提取码：q1w2";
        let (p, u, pwd) = extract_share_url_and_pwd(q, None).unwrap();
        assert_eq!(p, ShareProvider::Quark);
        assert_eq!(u, "https://pan.quark.cn/s/abc123def456");
        assert_eq!(pwd.as_deref(), Some("q1w2"));

        let b = "https://pan.baidu.com/s/1xyz987?pwd=abcd";
        let (p, _, pwd) = extract_share_url_and_pwd(b, None).unwrap();
        assert_eq!(p, ShareProvider::Baidu);
        assert_eq!(pwd.as_deref(), Some("abcd"));

        let p123 = "https://www.123pan.com/s/9999-xxxx.html 提取码: 1234";
        let (p, _, pwd) = extract_share_url_and_pwd(p123, None).unwrap();
        assert_eq!(p, ShareProvider::Pan123);
        assert_eq!(pwd.as_deref(), Some("1234"));

        let t = "https://cloud.189.cn/t/QweRty123456（访问码：66aa）";
        let (p, _, pwd) = extract_share_url_and_pwd(t, None).unwrap();
        assert_eq!(p, ShareProvider::Tianyi);
        assert_eq!(pwd.as_deref(), Some("66aa"));

        let l = "https://wwi.lanzoux.com/iAbCd1234 密码: 8899";
        let (p, _, pwd) = extract_share_url_and_pwd(l, None).unwrap();
        assert_eq!(p, ShareProvider::Lanzou);
        assert_eq!(pwd.as_deref(), Some("8899"));
    }

    #[test]
    fn extracts_user_multiline_quark_share_and_merges_cookies() {
        let raw = "我用夸克网盘给你分享了「示例压缩包.rar」，点击链接或复制整段内容，打开「夸克APP」即可获取。\n/~a1b2c3d4e5~:/\n链接：https://pan.quark.cn/s/abcdef123456\n提取码：Ab12";
        let (p, u, pwd) = extract_share_url_and_pwd(raw, None).unwrap();
        assert_eq!(p, ShareProvider::Quark);
        assert_eq!(u, "https://pan.quark.cn/s/abcdef123456");
        assert_eq!(pwd.as_deref(), Some("Ab12"));

        let merged = crate::merge_cookie_header(
            "a=1; __puus=old",
            &[
                "__puus=new_token; Path=/; Domain=.quark.cn; HttpOnly".to_string(),
                "__pugs=guest_tok; Max-Age=10800".to_string(),
            ],
        );
        assert_eq!(merged, "a=1; __puus=new_token; __pugs=guest_tok");
    }

    #[test]
    fn parses_123pan_quark_tianyi_and_baidu_share_json() {
        let p123 = json!({
            "code": 0,
            "data": {
                "InfoList": [{
                    "FileId": 12345,
                    "FileName": "tool.zip",
                    "Type": 0,
                    "Size": 2048,
                    "Etag": "abc",
                    "S3KeyFlag": "s3"
                }]
            }
        });
        let r123 = parse_123pan_share_json(&p123, "https://www.123pan.com/s/k", "k", None).unwrap();
        assert_eq!(r123.items.len(), 1);
        assert_eq!(r123.items[0].name, "tool.zip");
        assert_eq!(r123.items[0].size, 2048);

        let q = json!({
            "code": 0,
            "data": {
                "list": [{ "fid": "f1", "file_name": "movie.mp4", "dir": false, "size": 9999, "share_fid_token": "tok" }]
            }
        });
        let rq = parse_quark_share_json(&q, "https://pan.quark.cn/s/p", "p", "st", None, None).unwrap();
        assert_eq!(rq.items.len(), 1);
        assert_eq!(rq.items[0].meta.get("stoken").map(String::as_str), Some("st"));

        let t = json!({ "shareId": 777, "fileId": "888", "fileName": "doc.pdf", "isFolder": false, "fileSize": 1024 });
        let rt = parse_tianyi_info_json(&t, "https://cloud.189.cn/t/x", None).unwrap();
        assert_eq!(rt.items[0].name, "doc.pdf");

        let b = json!({
            "errno": 0,
            "data": {
                "uk": 111,
                "shareid": 222,
                "list": [{ "fs_id": 333, "server_filename": "app.apk", "isdir": 0, "size": 4096 }]
            }
        });
        let rb = parse_baidu_wxlist_json(&b, "https://pan.baidu.com/s/1abc", "abc", None).unwrap();
        assert_eq!(rb.items[0].name, "app.apk");
        assert_eq!(rb.items[0].file_id, "333");
    }
}
