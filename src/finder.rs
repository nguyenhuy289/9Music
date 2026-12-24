//! Khung tìm kiếm: trang kết quả thật của YouTube, chạy trong Brave của app.
//! App chỉ đọc địa chỉ trang đang mở, qua cổng DevTools trong máy, để biết người dùng vừa bấm bài nào.
use crate::api;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender, TryRecvError};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq)]
pub enum Ev {
    /// Khổ trong của trang và tỉ lệ điểm ảnh, để app cắt đúng thanh tiêu đề.
    Size(f64, f64, f64),
    /// Người dùng bấm một video: mã, tên bài, tên kênh (tên có thể rỗng).
    Pick(String, String, String),
    /// Khung tìm kiếm đã đóng.
    Gone,
}

pub enum Cmd {
    Go(String),
    Back,
}

/// Bỏ đối tượng này là luồng theo dõi tự dừng.
pub struct Finder {
    tx: Sender<Cmd>,
}

impl Finder {
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
}

/// Địa chỉ trang kết quả. `long`: chỉ video trên 20 phút (bộ lọc có sẵn của YouTube).
pub fn url(q: &str, long: bool) -> String {
    let sp = if long { "&sp=EgIYAg%253D%253D" } else { "" };
    format!("https://www.youtube.com/results?search_query={}{sp}", api::enc(q))
}

/// Chạy trong trang danh sách: bấm một video thì ghi lại mã thay vì mở trang xem, nên danh sách đứng yên,
/// không tốn thêm một trang nặng và không phát chồng tiếng. Mục quảng cáo thì để nguyên cho YouTube xử lý.
/// Trả về khổ trang và mã vừa bấm.
const WATCH: &str = r#"(()=>{if(!window.__m9){window.__m9=1;window.__pick=null;addEventListener('click',e=>{
if(e.button||e.ctrlKey||e.shiftKey||e.metaKey)return;const p=e.composedPath().filter(n=>n.tagName),has=t=>p.find(n=>t.includes(n.tagName));
if(has(['YTD-AD-SLOT-RENDERER','YTD-MENU-RENDERER','BUTTON','INPUT']))return;
const r=has(['YTD-VIDEO-RENDERER']),t=q=>(r?.querySelector(q)?.textContent||'').trim();const a=has(['A'])||r?.querySelector('a#thumbnail');if(!a||!a.href)return;const u=new URL(a.href);
const m=/(^|\.)youtube\.com$/.test(u.hostname)&&(u.pathname=='/watch'?u.searchParams.get('v'):(u.pathname.match(/^\/shorts\/([\w-]{11})/)||[])[1]);
if(m){e.preventDefault();e.stopImmediatePropagation();window.__pick=[m,t('#video-title'),t('ytd-channel-name a')]}},true)}
const k=window.__pick||[];window.__pick=null;return [innerWidth,innerHeight,devicePixelRatio,...k]})()"#;

pub fn start(profile: PathBuf, on: impl Fn(Ev) + Send + 'static) -> Finder {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let (mut id, mut lost, mut tick) = (String::new(), 0, 0u32);
        let mut held: Option<(String, Instant)> = None;
        // Trang danh sách gần nhất.
        let mut home = String::new();
        let mut next: Option<Cmd> = None;
        loop {
            match rx.try_recv() {
                Ok(c) => next = Some(c),
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {}
            }
            tick += 1;
            let found = pages(&profile);
            if found.is_err() && !id.is_empty() {
                lost += 1;
                if lost >= 6 {
                    return on(Ev::Gone);
                }
            }
            if let Ok((port, l)) = found {
                let hit = l.iter().find(|p| if id.is_empty() { is_search(&p.1) } else { p.0 == id });
                if let Some((t, u)) = hit {
                    (id, lost) = (t.clone(), 0);
                    let ws = |m: &str, p: Value| call(port, t, m, p);
                    match next.take() {
                        Some(Cmd::Go(u)) => drop(ws("Page.navigate", json!({ "url": u }))),
                        Some(Cmd::Back) => drop(ws("Runtime.evaluate", json!({ "expression": "history.back()" }))),
                        None => match api::video_id(u) {
                            None => {
                                held = None;
                                if home != *u {
                                    home = u.clone();
                                }
                                let r = ws("Runtime.evaluate", json!({ "expression": WATCH, "returnByValue": true }));
                                if let Ok(Some(a)) = r.map(|r| r["result"]["value"].as_array().cloned()) {
                                    let f = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(0.0);
                                    // Khổ trang chỉ cần báo dày lúc mới mở, sau đó thưa ra.
                                    if tick < 40 || tick % 5 == 0 {
                                        on(Ev::Size(f(0), f(1), f(2)));
                                    }
                                    let s = |i: usize| a.get(i).and_then(Value::as_str).unwrap_or("").to_string();
                                    if api::valid(&s(3)) {
                                        on(Ev::Pick(s(3), s(4), s(5)));
                                    }
                                }
                            }
                            // Vẫn lọt vào trang xem (bấm quảng cáo, phím tắt…): nhận bài rồi mở lại danh sách.
                            Some(v) => {
                                let fresh = held.as_ref().is_none_or(|h| h.0 != v);
                                if fresh || held.as_ref().is_some_and(|h| h.1.elapsed() > Duration::from_secs(6)) {
                                    if !home.is_empty() {
                                        let _ = ws("Page.navigate", json!({ "url": home }));
                                    }
                                    held = Some((v.clone(), Instant::now()));
                                    if fresh {
                                        on(Ev::Pick(v, String::new(), String::new()));
                                    }
                                }
                            }
                        },
                    }
                } else if !id.is_empty() {
                    lost += 1;
                    if lost >= 3 {
                        return on(Ev::Gone);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });
    Finder { tx }
}

fn is_search(u: &str) -> bool {
    u.starts_with("https://") && u.split('/').nth(2).is_some_and(|h| h == "youtube.com" || h.ends_with(".youtube.com")) && api::video_id(u).is_none()
}

fn bad(s: &str) -> Error {
    Error::new(ErrorKind::InvalidData, s)
}

fn open(port: u16) -> Result<TcpStream> {
    let s = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(1))?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    s.set_nodelay(true)?;
    Ok(s)
}

/// Đọc phần đầu phản hồi HTTP; trả về dòng đầu và độ dài thân.
fn head(r: &mut impl BufRead) -> Result<(String, usize)> {
    let (mut first, mut len) = (String::new(), 0);
    r.read_line(&mut first)?;
    loop {
        let mut l = String::new();
        if r.read_line(&mut l)? == 0 || l == "\r\n" {
            return Ok((first, len));
        }
        if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().map_err(|_| bad("độ dài"))?;
            }
        }
    }
}

/// Các trang đang mở: (mã, địa chỉ).
fn pages(profile: &std::path::Path) -> Result<(u16, Vec<(String, String)>)> {
    let f = std::fs::read_to_string(profile.join("DevToolsActivePort"))?;
    let port = f.lines().next().and_then(|l| l.trim().parse().ok()).ok_or_else(|| bad("cổng"))?;
    let mut s = open(port)?;
    write!(s, "GET /json/list HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")?;
    let mut r = BufReader::new(s);
    let (_, len) = head(&mut r)?;
    let mut b = vec![0; len.min(4 << 20)];
    r.read_exact(&mut b)?;
    let v: Value = serde_json::from_slice(&b).map_err(|_| bad("json"))?;
    let l = v.as_array().into_iter().flatten().filter(|p| p["type"] == "page");
    Ok((port, l.filter_map(|p| Some((p["id"].as_str()?.to_string(), p["url"].as_str()?.to_string()))).collect()))
}

/// Gọi một lệnh DevTools trên trang `id` qua WebSocket, chờ trả lời.
fn call(port: u16, id: &str, method: &str, params: Value) -> Result<Value> {
    let mut s = open(port)?;
    write!(s, "GET /devtools/page/{id} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: OU11c2ljOU11c2ljOU0xMg==\r\n\r\n")?;
    let mut r = BufReader::new(s.try_clone()?);
    if !head(&mut r)?.0.contains("101") {
        return Err(bad("bắt tay"));
    }
    s.write_all(&frame(json!({ "id": 1, "method": method, "params": params }).to_string().as_bytes()))?;
    let mut msg = vec![];
    for _ in 0..200 {
        let (fin, op) = read_frame(&mut r, &mut msg)?;
        if op == 8 {
            break;
        }
        if !fin {
            continue;
        }
        let v: Value = serde_json::from_slice(&msg).unwrap_or(Value::Null);
        msg.clear();
        if v["id"] == 1 {
            return Ok(v["result"].clone());
        }
    }
    Err(bad("không trả lời"))
}

/// Khung chữ có mặt nạ, như chuẩn WebSocket bắt buộc phía máy khách.
fn frame(b: &[u8]) -> Vec<u8> {
    let mask = [0x39u8, 0x4d, 0x75, 0x73];
    let mut o = vec![0x81];
    match b.len() {
        n if n < 126 => o.push(0x80 | n as u8),
        n if n < 65536 => {
            o.push(0x80 | 126);
            o.extend((n as u16).to_be_bytes());
        }
        n => {
            o.push(0x80 | 127);
            o.extend((n as u64).to_be_bytes());
        }
    }
    o.extend(mask);
    o.extend(b.iter().enumerate().map(|(i, c)| c ^ mask[i % 4]));
    o
}

fn read_frame(r: &mut impl Read, out: &mut Vec<u8>) -> Result<(bool, u8)> {
    let mut h = [0u8; 2];
    r.read_exact(&mut h)?;
    let n = match h[1] & 127 {
        126 => {
            let mut b = [0; 2];
            r.read_exact(&mut b)?;
            u16::from_be_bytes(b) as u64
        }
        127 => {
            let mut b = [0; 8];
            r.read_exact(&mut b)?;
            u64::from_be_bytes(b)
        }
        n => n as u64,
    };
    if n > 8 << 20 {
        return Err(bad("khung quá dài"));
    }
    let mut b = vec![0; n as usize];
    r.read_exact(&mut b)?;
    let op = h[0] & 15;
    // 0 nối tiếp, 1 chữ; các khung điều khiển thì bỏ qua nội dung.
    if op <= 1 {
        out.extend(b);
    }
    Ok((h[0] & 128 != 0 && op <= 1, op))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn khung_websocket() {
        for n in [5usize, 200, 70_000] {
            let b = vec![b'a'; n];
            let mut f = frame(&b);
            // Gỡ mặt nạ như máy chủ rồi đọc lại.
            let k = f.len() - n;
            let m: Vec<u8> = f[k - 4..k].to_vec();
            f.iter_mut().skip(k).enumerate().for_each(|(i, c)| *c ^= m[i % 4]);
            f.drain(k - 4..k);
            f[1] &= 127;
            let mut o = vec![];
            assert_eq!(read_frame(&mut &f[..], &mut o).unwrap(), (true, 1));
            assert_eq!(o, b);
        }
    }
    #[test]
    fn nhan_dung_trang_tim() {
        assert!(is_search(&url("nhạc bolero", true)));
        assert!(!is_search("https://www.youtube.com/watch?v=abcdefghijk&pp=x"));
        assert!(!is_search("http://127.0.0.1:5/x/") && !is_search("https://evil.com/youtube.com/"));
        assert!(url("a&b c", false).ends_with("search_query=a%26b%20c"));
    }
}
