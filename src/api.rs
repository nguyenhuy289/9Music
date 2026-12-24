//! Tìm video bằng khoá YouTube Data API v3 và tải ảnh (WinHTTP của Windows, không cần thư viện TLS riêng).
use crate::store::Item;
use crate::util::wide;
use serde_json::Value;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Networking::WinHttp::*;

struct H(*mut core::ffi::c_void);
impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// Tải một địa chỉ https; `key` rỗng thì không gửi khoá.
pub fn get(host: &str, path: &str, key: &str) -> Result<(u32, Vec<u8>), String> {
    // Biến môi trường chỉ dùng khi kiểm thử với máy chủ giả.
    let test = std::env::var("NINEMUSIC_API").ok().and_then(|s| s.parse::<u16>().ok());
    let (host, port, flags) = match test {
        Some(p) => ("127.0.0.1", p, 0),
        None => (host, 443, WINHTTP_FLAG_SECURE),
    };
    let net = || "Không kết nối được YouTube. Kiểm tra mạng Internet.".to_string();
    unsafe {
        let s = H(WinHttpOpen(wide("9Music").as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY as _, null(), null(), 0));
        if s.0.is_null() {
            return Err(net());
        }
        WinHttpSetTimeouts(s.0, 8000, 8000, 10000, 15000);
        let c = H(WinHttpConnect(s.0, wide(host).as_ptr(), port, 0));
        if c.0.is_null() {
            return Err(net());
        }
        let r = H(WinHttpOpenRequest(c.0, wide("GET").as_ptr(), wide(path).as_ptr(), null(), null(), null(), flags as _));
        // Khoá đi trong header để không lọt vào nhật ký địa chỉ của proxy.
        let head = wide(&if key.is_empty() { String::new() } else { format!("X-Goog-Api-Key: {key}") });
        let hp = if key.is_empty() { null() } else { head.as_ptr() };
        if r.0.is_null()
            || WinHttpSendRequest(r.0, hp, if key.is_empty() { 0 } else { u32::MAX }, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(r.0, null_mut()) == 0
        {
            return Err(net());
        }
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, (WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER) as _, null(), &mut code as *mut _ as _, &mut n, null_mut());
        let mut out = vec![];
        let mut buf = vec![0u8; 32768];
        loop {
            let mut got = 0;
            if WinHttpReadData(r.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut got) == 0 {
                return Err(net());
            }
            if got == 0 || out.len() > 8 << 20 {
                return Ok((code, out));
            }
            out.extend_from_slice(&buf[..got as usize]);
        }
    }
}

pub fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// PT3H12M40S, P1DT2H → giây.
pub fn iso_secs(s: &str) -> u32 {
    let (mut n, mut t) = (0u32, 0u32);
    for c in s.chars() {
        match c {
            '0'..='9' => n = n.saturating_mul(10).saturating_add(c as u32 - 48),
            'D' | 'H' | 'M' | 'S' => {
                t = t.saturating_add(n.saturating_mul(match c { 'D' => 86400, 'H' => 3600, 'M' => 60, _ => 1 }));
                n = 0;
            }
            _ => n = 0,
        }
    }
    t
}

/// Lỗi tìm kiếm. `quota`: khoá hết lượt trong ngày.
pub struct Fail {
    pub quota: bool,
    pub text: String,
}

fn call(path: &str, key: &str) -> Result<Value, Fail> {
    let (code, body) = get("www.googleapis.com", path, key).map_err(|text| Fail { quota: false, text })?;
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if code == 200 {
        return Ok(v);
    }
    let reason = v["error"]["errors"][0]["reason"].as_str().unwrap_or("");
    let msg = v["error"]["message"].as_str().unwrap_or("");
    let quota = code == 429 || matches!(reason, "quotaExceeded" | "dailyLimitExceeded" | "rateLimitExceeded");
    let text = match reason {
        _ if quota => "Khoá đã hết lượt tìm hôm nay.".into(),
        "keyInvalid" => "Khoá API không đúng. Vào Cài đặt để dán lại.".into(),
        "accessNotConfigured" => "Khoá đúng nhưng chưa bật YouTube Data API v3 trong Google Cloud.".into(),
        _ if msg.contains("API key not valid") => "Khoá API không đúng. Vào Cài đặt để dán lại.".into(),
        _ => format!("YouTube từ chối (mã {code}). {}", msg.chars().take(120).collect::<String>()),
    };
    Err(Fail { quota, text })
}

/// Tìm video, chỉ giữ bài dài từ `min` phút.
pub fn search(q: &str, min: u32, key: &str) -> Result<Vec<Item>, Fail> {
    // Mức "long" của YouTube bắt đầu từ 20 phút; lọc kỹ hơn ở dưới.
    let len = if min > 20 { "long" } else { "any" };
    let v = call(&format!("/youtube/v3/search?part=id&type=video&videoEmbeddable=true&videoDuration={len}&maxResults=50&relevanceLanguage=vi&q={}", enc(q)), key)?;
    let ids: Vec<&str> = v["items"].as_array().into_iter().flatten().filter_map(|i| i["id"]["videoId"].as_str()).filter(|i| valid(i)).collect();
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let d = call(&format!("/youtube/v3/videos?part=snippet,contentDetails,statistics&maxResults=50&id={}", ids.join(",")), key)?;
    Ok(details(&d, &ids, min))
}

fn details(d: &Value, order: &[&str], min: u32) -> Vec<Item> {
    let mut l: Vec<Item> = d["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| Item {
            id: i["id"].as_str().unwrap_or("").into(),
            title: i["snippet"]["title"].as_str().unwrap_or("").trim().into(),
            channel: i["snippet"]["channelTitle"].as_str().unwrap_or("").into(),
            secs: iso_secs(i["contentDetails"]["duration"].as_str().unwrap_or("")),
            views: i["statistics"]["viewCount"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
            pos: 0,
        })
        .filter(|i| valid(&i.id) && i.secs >= min * 60)
        .collect();
    // Giữ đúng thứ tự phù hợp của kết quả tìm.
    l.sort_by_key(|i| order.iter().position(|o| *o == i.id));
    l
}

pub fn valid(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Lấy mã video từ link YouTube người dùng dán vào.
pub fn video_id(s: &str) -> Option<String> {
    let s = s.trim();
    let r = s.strip_prefix("https://").or(s.strip_prefix("http://")).unwrap_or(s);
    let r = ["www.", "m.", "music."].iter().find_map(|p| r.strip_prefix(p)).unwrap_or(r);
    let rest = if let Some(x) = r.strip_prefix("youtu.be/") {
        x
    } else {
        let x = r.strip_prefix("youtube.com/")?;
        match ["live/", "embed/", "shorts/"].iter().find_map(|p| x.strip_prefix(p)) {
            Some(x) => x,
            None => x.split_once('?')?.1.split('&').find_map(|p| p.strip_prefix("v="))?,
        }
    };
    let id = rest.split(['?', '&', '/', '#']).next()?;
    valid(id).then(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thoi_luong() {
        assert_eq!(iso_secs("PT3H12M40S"), 11560);
        assert_eq!(iso_secs("P1DT2H"), 93600);
        assert_eq!(iso_secs("PT45M"), 2700);
        assert_eq!(iso_secs("P0D"), 0);
    }
    #[test]
    fn doc_link() {
        for l in ["https://www.youtube.com/watch?v=abcDEF_12-3&t=5s", "https://youtu.be/abcDEF_12-3?si=x", "youtube.com/live/abcDEF_12-3", "https://m.youtube.com/watch?list=a&v=abcDEF_12-3", " https://music.youtube.com/watch?v=abcDEF_12-3 "] {
            assert_eq!(video_id(l).as_deref(), Some("abcDEF_12-3"), "{l}");
        }
        for l in ["nhạc trữ tình", "https://evil.com/watch?v=abcDEF_12-3", "https://youtube.com/watch?v=ngan", "https://youtube.com/"] {
            assert_eq!(video_id(l), None, "{l}");
        }
    }
    #[test]
    fn loc_va_giu_thu_tu() {
        let d: Value = serde_json::from_str(r#"{"items":[
          {"id":"aaaaaaaaaaa","snippet":{"title":"A","channelTitle":"c"},"contentDetails":{"duration":"PT2H"},"statistics":{"viewCount":"12"}},
          {"id":"bbbbbbbbbbb","snippet":{"title":"B"},"contentDetails":{"duration":"PT30M"},"statistics":{}},
          {"id":"ccccccccccc","snippet":{"title":"C"},"contentDetails":{"duration":"PT1H"}}]}"#).unwrap();
        let l = details(&d, &["ccccccccccc", "bbbbbbbbbbb", "aaaaaaaaaaa"], 60);
        assert_eq!(l.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["C", "A"]);
        assert_eq!(l[1].views, 12);
    }
}
