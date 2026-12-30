use crate::{QUARK_PC_UA, extract_set_cookies, merge_cookie_header};
use core_model::{AppResult, SwiftPullError};
use qrcode::{Color, QrCode};
use serde_json::Value;
use std::time::Duration;
use uuid::Uuid;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrProvider {
    Quark,
    Baidu,
}

impl QrProvider {
    pub fn label(self) -> &'static str {
        match self {
            QrProvider::Quark => "夸克网盘",
            QrProvider::Baidu => "百度网盘",
        }
    }
}

#[derive(Debug, Clone)]
pub struct QrSession {
    pub provider: QrProvider,
    pub token_or_sign: String,
    pub request_id: String,
    pub qr_matrix: Option<Vec<Vec<bool>>>,
    pub qr_png: Option<Vec<u8>>,
    pub hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrPollState {
    Waiting,
    Scanned,
    Expired,
    Confirmed {
        cookie: String,
        account_name: Option<String>,
    },
}

fn qr_client(proxy_url: Option<&str>) -> AppResult<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::limited(10));
    if let Some(p) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let proxy = reqwest::Proxy::all(p).map_err(|e| SwiftPullError::InvalidInput(e.to_string()))?;
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|e| SwiftPullError::Network(e.to_string()))
}

pub fn encode_qr_matrix(content: &str) -> AppResult<Vec<Vec<bool>>> {
    let code = QrCode::new(content.as_bytes()).map_err(|e| SwiftPullError::Parser {
        parser: "QR".to_string(),
        message: format!("生成二维码失败: {e}"),
    })?;
    let width = code.width();
    let colors = code.into_colors();
    let mut rows = Vec::with_capacity(width);
    for y in 0..width {
        let mut row = Vec::with_capacity(width);
        for x in 0..width {
            row.push(colors[y * width + x] == Color::Dark);
        }
        rows.push(row);
    }
    Ok(rows)
}

// =========================================================================
// 夸克网盘官方扫码登录（uop.quark.cn CAS）
// =========================================================================

pub async fn quark_qr_create(proxy_url: Option<&str>) -> AppResult<QrSession> {
    let client = qr_client(proxy_url)?;
    let request_id = Uuid::new_v4().to_string();
    let url = format!(
        "https://uop.quark.cn/cas/ajax/getTokenForQrcodeLogin?client_id=532&v=1.2&request_id={request_id}"
    );
    let val: Value = client
        .get(&url)
        .header("User-Agent", QUARK_PC_UA)
        .header("Referer", "https://pan.quark.cn/")
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "QuarkQR".to_string(),
            message: e.to_string(),
        })?
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "QuarkQR".to_string(),
            message: e.to_string(),
        })?;

    let token = val
        .pointer("/data/members/token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "QuarkQR".to_string(),
            message: format!("获取夸克登录二维码 token 失败: {val}"),
        })?
        .to_string();

    let qr_url = format!(
        "https://su.quark.cn/4_eMHBJ?token={token}&client_id=532&ssb=weblogin&uc_param_str=&uc_biz_str=S%3Acustom%7COPT%3ASAREA%400%7COPT%3AIMMERSIVE%401%7COPT%3ABACK_BTN_STYLE%400"
    );
    let matrix = encode_qr_matrix(&qr_url)?;

    Ok(QrSession {
        provider: QrProvider::Quark,
        token_or_sign: token,
        request_id,
        qr_matrix: Some(matrix),
        qr_png: None,
        hint: "请使用手机「夸克 APP」扫描上方二维码确认登录".to_string(),
    })
}

pub enum QuarkPollRaw {
    Waiting,
    Scanned,
    Expired,
    Ticket(String),
}

pub fn parse_quark_qr_poll_json(val: &Value) -> QuarkPollRaw {
    let status = val.get("status").and_then(Value::as_i64).unwrap_or(0);
    match status {
        2000000 => {
            if let Some(st) = val
                .pointer("/data/members/service_ticket")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                QuarkPollRaw::Ticket(st.to_string())
            } else {
                QuarkPollRaw::Waiting
            }
        }
        50004002 => QuarkPollRaw::Expired,
        50004001 => QuarkPollRaw::Waiting,
        50004003 => QuarkPollRaw::Scanned,
        _ => {
            let msg = val.get("message").and_then(Value::as_str).unwrap_or("");
            if msg.contains("expired") {
                QuarkPollRaw::Expired
            } else {
                QuarkPollRaw::Waiting
            }
        }
    }
}

pub async fn quark_qr_poll(
    token: &str,
    request_id: &str,
    proxy_url: Option<&str>,
) -> AppResult<QrPollState> {
    let client = qr_client(proxy_url)?;
    let poll_url = format!(
        "https://uop.quark.cn/cas/ajax/getServiceTicketByQrcodeToken?client_id=532&v=1.2&token={token}&request_id={request_id}"
    );
    let val: Value = client
        .get(&poll_url)
        .header("User-Agent", QUARK_PC_UA)
        .header("Referer", "https://pan.quark.cn/")
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "QuarkQR".to_string(),
            message: e.to_string(),
        })?
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "QuarkQR".to_string(),
            message: e.to_string(),
        })?;

    let ticket = match parse_quark_qr_poll_json(&val) {
        QuarkPollRaw::Waiting => return Ok(QrPollState::Waiting),
        QuarkPollRaw::Scanned => return Ok(QrPollState::Scanned),
        QuarkPollRaw::Expired => return Ok(QrPollState::Expired),
        QuarkPollRaw::Ticket(st) => st,
    };

    // Exchange service_ticket -> pan.quark.cn session cookie (__puus, etc.)
    let encoded_st = url::form_urlencoded::byte_serialize(ticket.as_bytes()).collect::<String>();
    let info_resp = client
        .get(format!("https://pan.quark.cn/account/info?st={encoded_st}&lw=scan"))
        .header("User-Agent", QUARK_PC_UA)
        .header("Referer", "https://pan.quark.cn/")
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "QuarkQR".to_string(),
            message: e.to_string(),
        })?;
    let mut cookie = merge_cookie_header("", &extract_set_cookies(info_resp.headers()));
    let info_json: Value = info_resp.json().await.unwrap_or(Value::Null);
    let account_name = info_json
        .pointer("/data/nickname")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    // Hit drive-pc endpoints to capture refreshed __pus / __puus cookies if issued.
    for ep in [
        "https://drive-pc.quark.cn/1/clouddrive/config?pr=ucpro&fr=pc",
        "https://drive-pc.quark.cn/1/clouddrive/file/sort?pr=ucpro&fr=pc&pdir_fid=0&_page=1&_size=1",
        "https://drive-pc.quark.cn/1/clouddrive/member?pr=ucpro&fr=pc",
    ] {
        if let Ok(resp) = client
            .get(ep)
            .header("User-Agent", QUARK_PC_UA)
            .header("Referer", "https://pan.quark.cn/")
            .header("Cookie", &cookie)
            .send()
            .await
        {
            cookie = merge_cookie_header(&cookie, &extract_set_cookies(resp.headers()));
        }
    }

    if cookie.trim().is_empty() {
        return Err(SwiftPullError::Parser {
            parser: "QuarkQR".to_string(),
            message: "扫码已确认，但未收到夸克 Set-Cookie，请重试".to_string(),
        });
    }

    Ok(QrPollState::Confirmed {
        cookie,
        account_name,
    })
}

// =========================================================================
// 百度网盘官方扫码登录（passport.baidu.com）
// =========================================================================

pub async fn baidu_qr_create(proxy_url: Option<&str>) -> AppResult<QrSession> {
    let client = qr_client(proxy_url)?;
    let tt = chrono_ms();
    let url = format!(
        "https://passport.baidu.com/v2/api/getqrcode?lp=pc&qrloginfrom=pc&apiver=v3&tpl=netdisk&tt={tt}"
    );
    let val: Value = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "BaiduQR".to_string(),
            message: e.to_string(),
        })?
        .json()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "BaiduQR".to_string(),
            message: e.to_string(),
        })?;

    let sign = val
        .get("sign")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "BaiduQR".to_string(),
            message: format!("获取百度二维码 sign 失败: {val}"),
        })?
        .to_string();
    let raw_img = val
        .get("imgurl")
        .and_then(Value::as_str)
        .ok_or_else(|| SwiftPullError::Parser {
            parser: "BaiduQR".to_string(),
            message: "缺少 imgurl 字段".to_string(),
        })?;
    let img_url = if raw_img.starts_with("http://") || raw_img.starts_with("https://") {
        raw_img.to_string()
    } else {
        format!("https://{raw_img}")
    };

    let png_bytes = client
        .get(&img_url)
        .header("User-Agent", BROWSER_UA)
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "BaiduQR".to_string(),
            message: e.to_string(),
        })?
        .bytes()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "BaiduQR".to_string(),
            message: e.to_string(),
        })?
        .to_vec();

    Ok(QrSession {
        provider: QrProvider::Baidu,
        token_or_sign: sign,
        request_id: String::new(),
        qr_matrix: None,
        qr_png: Some(png_bytes),
        hint: "请使用手机「百度网盘 / 百度 APP」扫描上方二维码确认登录".to_string(),
    })
}

pub enum BaiduPollRaw {
    Waiting,
    Scanned,
    Expired,
    BdussD(String),
}

pub fn parse_baidu_unicast_text(text: &str) -> BaiduPollRaw {
    let trimmed = text.trim();
    let json_slice = if let (Some(l), Some(r)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if r >= l { &trimmed[l..=r] } else { trimmed }
    } else {
        trimmed
    };
    let Ok(val) = serde_json::from_str::<Value>(json_slice) else {
        return BaiduPollRaw::Waiting;
    };
    let errno = val.get("errno").and_then(Value::as_i64).unwrap_or(-1);
    if errno == 1 {
        return BaiduPollRaw::Waiting;
    }
    if errno == 2 {
        return BaiduPollRaw::Expired;
    }
    if errno != 0 {
        return BaiduPollRaw::Waiting;
    }
    let Some(cv_str) = val.get("channel_v").and_then(Value::as_str) else {
        return BaiduPollRaw::Waiting;
    };
    let Ok(cv) = serde_json::from_str::<Value>(cv_str) else {
        return BaiduPollRaw::Waiting;
    };
    let status = cv.get("status").and_then(Value::as_i64).unwrap_or(-1);
    match status {
        0 => {
            if let Some(v) = cv.get("v").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                BaiduPollRaw::BdussD(v.to_string())
            } else {
                BaiduPollRaw::Waiting
            }
        }
        1 => BaiduPollRaw::Scanned,
        2 => BaiduPollRaw::Expired,
        _ => BaiduPollRaw::Waiting,
    }
}

pub async fn baidu_qr_poll(sign: &str, proxy_url: Option<&str>) -> AppResult<QrPollState> {
    let client = qr_client(proxy_url)?;
    let tt = chrono_ms();
    let poll_url = format!(
        "https://passport.baidu.com/channel/unicast?channel_id={sign}&tpl=netdisk&apiver=v3&tt={tt}"
    );
    let text = client
        .get(&poll_url)
        .header("User-Agent", BROWSER_UA)
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "BaiduQR".to_string(),
            message: e.to_string(),
        })?
        .text()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "BaiduQR".to_string(),
            message: e.to_string(),
        })?;

    let bduss_d = match parse_baidu_unicast_text(&text) {
        BaiduPollRaw::Waiting => return Ok(QrPollState::Waiting),
        BaiduPollRaw::Scanned => return Ok(QrPollState::Scanned),
        BaiduPollRaw::Expired => return Ok(QrPollState::Expired),
        BaiduPollRaw::BdussD(v) => v,
    };

    let ts = chrono_ms();
    let login_url = format!(
        "https://passport.baidu.com/v3/login/main/qrbdusslogin?v={ts}&bduss={bduss_d}&u=https%3A%2F%2Fpan.baidu.com%2Fdisk%2Fmain&loginVersion=v4&qrcode=1&tpl=netdisk&apiver=v3&tt={ts}"
    );
    let login_resp = client
        .get(&login_url)
        .header("User-Agent", BROWSER_UA)
        .send()
        .await
        .map_err(|e| SwiftPullError::Parser {
            parser: "BaiduQR".to_string(),
            message: e.to_string(),
        })?;
    let mut cookie = merge_cookie_header("", &extract_set_cookies(login_resp.headers()));
    let login_text = login_resp.text().await.unwrap_or_default();
    let mut account_name = None;
    if let Ok(val) = serde_json::from_str::<Value>(login_text.trim()) {
        if let Some(bduss) = val
            .pointer("/data/session/bduss")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            cookie = merge_cookie_header(&cookie, &[format!("BDUSS={bduss}")]);
        }
        if let Some(stoken) = val
            .pointer("/data/session/stokenList")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            if let Ok(st_json) = serde_json::from_str::<Value>(stoken) {
                if let Some(nd) = st_json.get("netdisk").and_then(Value::as_str) {
                    cookie = merge_cookie_header(&cookie, &[format!("STOKEN={nd}")]);
                }
            }
        }
        account_name = val
            .pointer("/data/user/displayName")
            .and_then(Value::as_str)
            .or_else(|| val.pointer("/data/user/username").and_then(Value::as_str))
            .map(ToOwned::to_owned);
    }

    if let Ok(main_resp) = client
        .get("https://pan.baidu.com/disk/main")
        .header("User-Agent", BROWSER_UA)
        .header("Cookie", &cookie)
        .send()
        .await
    {
        cookie = merge_cookie_header(&cookie, &extract_set_cookies(main_resp.headers()));
    }

    if cookie.trim().is_empty() {
        return Err(SwiftPullError::Parser {
            parser: "BaiduQR".to_string(),
            message: "扫码已确认，但未收到百度登录 Cookie，请重试".to_string(),
        });
    }

    Ok(QrPollState::Confirmed {
        cookie,
        account_name,
    })
}

fn chrono_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn encodes_qr_matrix_cleanly() {
        let m = encode_qr_matrix("https://su.quark.cn/4_eMHBJ?token=abc").unwrap();
        assert!(m.len() >= 21);
        assert_eq!(m.len(), m[0].len());
        assert!(m[0][0]); // top-left finder module is dark
    }

    #[test]
    fn parses_quark_qr_poll_states() {
        assert!(matches!(
            parse_quark_qr_poll_json(&json!({"status": 50004001})),
            QuarkPollRaw::Waiting
        ));
        assert!(matches!(
            parse_quark_qr_poll_json(&json!({"status": 50004002})),
            QuarkPollRaw::Expired
        ));
        match parse_quark_qr_poll_json(&json!({
            "status": 2000000,
            "data": { "members": { "service_ticket": "ST-123" } }
        })) {
            QuarkPollRaw::Ticket(t) => assert_eq!(t, "ST-123"),
            _ => panic!("expected ticket"),
        }
    }

    #[test]
    fn parses_baidu_unicast_states() {
        assert!(matches!(
            parse_baidu_unicast_text(r#"{"errno":1}"#),
            BaiduPollRaw::Waiting
        ));
        assert!(matches!(
            parse_baidu_unicast_text(r#"{"errno":0,"channel_v":"{\"status\":1}"}"#),
            BaiduPollRaw::Scanned
        ));
        assert!(matches!(
            parse_baidu_unicast_text(r#"{"errno":0,"channel_v":"{\"status\":2}"}"#),
            BaiduPollRaw::Expired
        ));
        match parse_baidu_unicast_text(r#"cb({"errno":0,"channel_v":"{\"status\":0,\"v\":\"bduss_token\"}"})"#) {
            BaiduPollRaw::BdussD(v) => assert_eq!(v, "bduss_token"),
            _ => panic!("expected bduss_token"),
        }
    }
}
