//! Trình phát: máy chủ nhỏ trong máy phục vụ trang nhúng chính thức của YouTube,
//! và các cửa sổ Brave bám theo khung của app (khung phát, khung tìm kiếm).
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::util::wide;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Report {
    pub ev: String,
    pub id: String,
    pub title: String,
    pub channel: String,
    /// Trạng thái của YouTube: 1 đang phát, 2 tạm dừng, 3 đang tải, 0 hết bài.
    pub st: i32,
    pub t: u32,
    pub d: u32,
    pub code: i32,
    pub iw: f64,
    pub ih: f64,
    pub dpr: f64,
    /// Trang có đang được trình duyệt coi là nhìn thấy không, và số khung hình mỗi giây.
    pub vis: String,
    pub fps: u32,
}

#[derive(Default)]
struct Link {
    tx: Option<Sender<String>>,
    /// Lệnh mở bài gần nhất, gửi lại khi trang phát kết nối.
    load: Option<String>,
}

pub struct Remote {
    link: Arc<Mutex<Link>>,
    pub url: String,
}

impl Remote {
    /// `on` được gọi ở luồng nền mỗi khi trang phát báo tình trạng.
    pub fn start(on: impl Fn(Report) + Send + Sync + 'static) -> std::io::Result<Remote> {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = l.local_addr()?.port();
        // Mã ngẫu nhiên để trang web khác trong máy không điều khiển được app.
        let mut r = [0u64; 2];
        for x in &mut r {
            use std::hash::{BuildHasher, Hasher};
            *x = std::collections::hash_map::RandomState::new().build_hasher().finish();
        }
        let token = format!("/{:016x}{:016x}", r[0], r[1]);
        let link = Arc::new(Mutex::new(Link::default()));
        let url = format!("http://127.0.0.1:{port}{token}/");
        let (k, on) = (link.clone(), Arc::new(on));
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (k, on, t) = (k.clone(), on.clone(), token.clone());
                std::thread::spawn(move || {
                    let _ = serve(c, &t, &k, &*on);
                });
            }
        });
        Ok(Remote { link, url })
    }

    pub fn load(&self, id: &str, at: u32, volume: u32) {
        let m = format!("{{\"id\":\"{id}\",\"t\":{at},\"volume\":{volume}}}");
        if let Ok(mut l) = self.link.lock() {
            l.load = Some(m.clone());
        }
        self.send(m);
    }

    pub fn send(&self, m: String) {
        if let Ok(mut l) = self.link.lock() {
            if l.tx.as_ref().is_some_and(|t| t.send(m).is_err()) {
                l.tx = None;
            }
        }
    }
}

fn reply(c: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    write!(c, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len())?;
    c.write_all(body)
}

fn serve(mut c: TcpStream, token: &str, link: &Mutex<Link>, on: &dyn Fn(Report)) -> std::io::Result<()> {
    c.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut r = BufReader::new(c.try_clone()?).take(64 * 1024);
    let mut first = String::new();
    r.read_line(&mut first)?;
    let mut len = 0usize;
    loop {
        let mut l = String::new();
        if r.read_line(&mut l)? == 0 || l == "\r\n" {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut it = first.split(' ');
    let (method, path) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
    let Some(path) = path.strip_prefix(token) else { return reply(&mut c, "404 Not Found", "text/plain", b"") };
    match (method, path) {
        ("GET", "/") => reply(&mut c, "200 OK", "text/html; charset=utf-8", include_bytes!("../assets/player.html")),
        ("POST", "/state") if len <= 16 * 1024 => {
            let mut b = vec![0; len];
            r.read_exact(&mut b)?;
            reply(&mut c, "204 No Content", "text/plain", b"")?;
            if let Ok(v) = serde_json::from_slice(&b) {
                on(v);
            }
            Ok(())
        }
        ("GET", "/events") => {
            write!(c, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\n\r\n")?;
            let (tx, rx) = channel::<String>();
            if let Ok(mut l) = link.lock() {
                if let Some(m) = &l.load {
                    let _ = tx.send(m.clone());
                }
                l.tx = Some(tx);
            }
            loop {
                match rx.recv_timeout(Duration::from_secs(15)) {
                    Ok(m) => write!(c, "data: {m}\n\n")?,
                    Err(RecvTimeoutError::Timeout) => c.write_all(b": .\n\n")?,
                    Err(_) => return Ok(()),
                }
                c.flush()?;
            }
        }
        _ => reply(&mut c, "404 Not Found", "text/plain", b""),
    }
}

/// Tìm Brave ở các chỗ cài thường gặp.
pub fn find_brave(custom: &str) -> Option<PathBuf> {
    if !custom.is_empty() && std::path::Path::new(custom).exists() {
        return Some(PathBuf::from(custom));
    }
    ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|d| PathBuf::from(d).join("BraveSoftware\\Brave-Browser\\Application\\brave.exe"))
        .find(|p| p.exists())
}

/// Edge có sẵn trên Windows, dùng tạm khi chưa cài Brave.
pub fn find_edge() -> Option<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|d| PathBuf::from(d).join("Microsoft\\Edge\\Application\\msedge.exe"))
        .find(|p| p.exists())
}

/// Một cửa sổ Brave nằm gọn trong một khung của app.
pub struct Pane {
    pub hwnd: HWND,
    owner: HWND,
    name: &'static str,
    /// Tắt thì cửa sổ nằm chờ ngoài màn hình.
    pub on: bool,
    /// Viền và thanh tiêu đề do trình duyệt tự vẽ, bị cắt bỏ khỏi phần nhìn thấy.
    inset: Option<(i32, i32)>,
    /// Khung trên màn hình và độ bo góc.
    frame: (RECT, i32),
    shaped: (i32, i32, i32, i32),
    /// Khổ cửa sổ và khổ trang ở lần báo trước.
    last: (i32, i32, i32, i32),
    /// Khổ trang mong muốn khi trình duyệt không thu đúng khung.
    want: Option<(i32, i32)>,
}

/// Một Brave chạy riêng, có một cửa sổ. Phát nhạc và tìm kiếm dùng hai Brave tách hẳn nhau.
pub struct Browser {
    job: HANDLE,
    process: HANDLE,
    pid: u32,
    pub pane: Pane,
    /// Đã thấy cửa sổ lạ mấy giây liền.
    stray: u8,
}

/// Khung phát đang trông thế nào trên màn hình.
pub enum Look {
    Picture,
    /// Đen phẳng: có thể là video nền đen thật nên không tính là lỗi.
    Black,
    /// Phẳng một màu khác đen: trình duyệt không vẽ được video.
    Flat,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// Khung phát. Giữ đúng các cờ đã chạy tốt trên máy thật, không thêm gì cho việc khác:
    /// bật cổng DevTools hay chặn tên miền ở đây từng làm YouTube không chịu phát.
    Play,
    /// Khung tìm kiếm: mở cổng DevTools trong máy để biết người dùng bấm bài nào, và chỉ vào được YouTube.
    Find,
}

struct Find {
    pid: u32,
    hwnd: HWND,
}

unsafe extern "system" fn on_window(h: HWND, p: LPARAM) -> BOOL {
    let f = &mut *(p as *mut Find);
    let mut pid = 0;
    GetWindowThreadProcessId(h, &mut pid);
    // Cửa sổ thật có thanh tiêu đề; khung gợi ý và thực đơn của trình duyệt thì không.
    let cap = GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_CAPTION as u32 == WS_CAPTION as u32;
    if pid != f.pid || !cap || IsWindowVisible(h) == 0 {
        return 1;
    }
    let mut c = [0u16; 64];
    let n = GetClassNameW(h, c.as_mut_ptr(), 64).max(0) as usize;
    if !String::from_utf16_lossy(&c[..n]).starts_with("Chrome_WidgetWin_") {
        return 1;
    }
    f.hwnd = h;
    0
}

/// Hồ sơ riêng của app, tách khỏi Brave người dùng đang xài.
pub fn profile(kind: Kind) -> PathBuf {
    let d = if kind == Kind::Play { "TrinhPhat" } else { "TimKiem" };
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("9Music").join(d)
}

/// Chỉ những tên miền YouTube cần dùng (và Brave cập nhật bộ lọc) là mở được; còn lại coi như không tồn tại.
/// Nhờ vậy khung tìm kiếm không thành lối vào web khác trên máy bán hàng.
/// Tên miền quảng cáo của Google cũng được mở: chặn hay không là việc của trình duyệt, app không can thiệp.
const ONLY: &str = "MAP * ~NOTFOUND, EXCLUDE 127.0.0.1, EXCLUDE *.youtube.com, EXCLUDE youtube.com, EXCLUDE youtu.be, EXCLUDE *.youtube-nocookie.com, \
    EXCLUDE *.ytimg.com, EXCLUDE *.googlevideo.com, EXCLUDE *.ggpht.com, EXCLUDE *.googleusercontent.com, EXCLUDE *.gstatic.com, \
    EXCLUDE *.googleapis.com, EXCLUDE accounts.google.com, EXCLUDE accounts.youtube.com, EXCLUDE www.google.com, \
    EXCLUDE *.doubleclick.net, EXCLUDE *.googlesyndication.com, EXCLUDE *.googleadservices.com, EXCLUDE adservice.google.com, EXCLUDE *.2mdn.net, \
    EXCLUDE *.brave.com, EXCLUDE *.bravesoftware.com";

/// Tên cửa sổ là trang đăng nhập của Google. Đăng nhập cho YouTube thì trang đó chỉ mang tên "YouTube",
/// còn trang xem video mang tên "Tên bài - YouTube".
fn sign_in(title: &str) -> bool {
    title == "YouTube" || title.starts_with("YouTube - ") || ["Google Accounts", "Tài khoản Google"].iter().any(|t| title.contains(t))
}

impl Browser {
    /// Mở `url` thành một cửa sổ, đặt vào khung `frame` (toạ độ màn hình, độ bo góc) khi nhận được.
    pub fn launch(exe: &std::path::Path, url: &str, owner: HWND, kind: Kind, soft: bool, frame: (RECT, i32)) -> Result<Browser, String> {
        let dir = profile(kind);
        // Số cổng của lần chạy trước không còn đúng.
        let _ = std::fs::remove_file(dir.join("DevToolsActivePort"));
        // RemoveRedirectionBitmap: từ Windows 11 22H2, Chromium lót một lớp nền xám của hệ thống dưới cả
        // cửa sổ. Lớp đó không theo vùng cắt nên lộ thành mảng xám quanh khung; tắt đi.
        // Translate: bong bóng hỏi dịch trang nổi đè lên app.
        let (name, size, more) = match kind {
            Kind::Play => ("phát", (520, 340), String::new()),
            Kind::Find => {
                let r = frame.0;
                let more = format!(" --force-dark-mode --lang=vi --process-per-site --remote-debugging-port=0 --host-resolver-rules=\"{ONLY}\"");
                ("tìm", (r.right - r.left + 16, r.bottom - r.top + 48), more)
            }
        };
        let gpu = if soft { " --disable-gpu" } else { "" };
        // Mở ngoài màn hình rồi mới đưa vào khung để không chớp cửa sổ lạ.
        let cmd = format!(
            "\"{}\" --app=\"{url}\" --user-data-dir=\"{}\" --window-position=-32000,-32000 --window-size={},{} \
             --no-first-run --no-default-browser-check --disable-sync --hide-crash-restore-bubble \
             --autoplay-policy=no-user-gesture-required --disable-features=CalculateNativeWinOcclusion,RemoveRedirectionBitmap,Translate \
             --disable-backgrounding-occluded-windows{more}{gpu}",
            exe.display(), dir.display(), size.0, size.1
        );
        let mut cmd = wide(&cmd);
        unsafe {
            // Nhóm tiến trình: app tắt kiểu gì thì Brave cũng tắt theo.
            let job = CreateJobObjectW(null(), null());
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as _, std::mem::size_of_val(&info) as u32);
            let mut si: STARTUPINFOW = std::mem::zeroed();
            si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
            if CreateProcessW(wide(&exe.to_string_lossy()).as_ptr(), cmd.as_mut_ptr(), null(), null(), 0, CREATE_SUSPENDED, null(), null(), &si, &mut pi) == 0 {
                CloseHandle(job);
                return Err(format!("Không mở được {}", exe.display()));
            }
            AssignProcessToJobObject(job, pi.hProcess);
            ResumeThread(pi.hThread);
            CloseHandle(pi.hThread);
            let mut pane = Pane::new(owner, name);
            (pane.on, pane.frame) = (true, frame);
            Ok(Browser { job, process: pi.hProcess, pid: pi.dwProcessId, pane, stray: 0 })
        }
    }

    pub fn alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.process, 0) == WAIT_TIMEOUT }
    }

    /// Gọi định kỳ cho tới khi cửa sổ xuất hiện. Trả về true lúc vừa nhận được.
    pub fn try_adopt(&mut self) -> bool {
        self.pane.try_adopt(self.pid)
    }

    /// Đóng cửa sổ trình duyệt thường mà Brave của app mở thêm (ví dụ bấm "Xem trên YouTube" trong khung phát),
    /// để trên máy bán hàng nó không thành lối vào web khác. Gọi mỗi giây một lần.
    ///
    /// Chừa lại trang đăng nhập Google: YouTube có lúc đòi đăng nhập mới cho phát.
    pub fn only_pane(&mut self) {
        if self.pane.hwnd.is_null() {
            return;
        }
        // Cửa sổ của khung đã bị gỡ thanh tiêu đề nên không lọt vào lượt tìm này.
        let mut f = Find { pid: self.pid, hwnd: null_mut() };
        unsafe {
            EnumWindows(Some(on_window), &mut f as *mut _ as LPARAM);
            if f.hwnd.is_null() || f.hwnd == self.pane.hwnd || GetWindowLongPtrW(f.hwnd, GWL_STYLE) as u32 & WS_MAXIMIZEBOX as u32 == 0 {
                self.stray = 0;
                return;
            }
            let mut t = [0u16; 256];
            let n = GetWindowTextW(f.hwnd, t.as_mut_ptr(), 256).max(0) as usize;
            let title = String::from_utf16_lossy(&t[..n]);
            if sign_in(&title) {
                self.stray = 0;
                return;
            }
            // Đợi vài giây cho trang kịp hiện tên.
            self.stray += 1;
            if self.stray > 3 {
                self.stray = 0;
                PostMessageW(f.hwnd, WM_CLOSE, 0, 0);
                crate::log(&format!("Đóng cửa sổ trình duyệt mở thêm: {title}"));
            }
        }
    }

    /// Đóng đàng hoàng để Brave kịp lưu hồ sơ; `wait` là chờ tối đa bao nhiêu mili giây.
    pub fn close(self, wait: u32) {
        self.pane.close();
        if !self.pane.hwnd.is_null() {
            unsafe { WaitForSingleObject(self.process, wait) };
        }
    }
}

impl Pane {
    fn new(owner: HWND, name: &'static str) -> Pane {
        Pane { hwnd: null_mut(), owner, name, on: false, inset: None, frame: (unsafe { std::mem::zeroed() }, 0), shaped: (0, 0, 0, 0), last: (0, 0, 0, 0), want: None }
    }

    /// Nhận cửa sổ của tiến trình `pid`. Trả về true lúc vừa nhận được.
    ///
    /// Cửa sổ vẫn là cửa sổ cấp cao nhất như Brave bình thường (Chromium không vẽ ổn định khi bị
    /// biến thành cửa sổ con của ứng dụng khác), chỉ thuộc quyền app, bám theo khung và bị cắt vừa khung.
    fn try_adopt(&mut self, pid: u32) -> bool {
        if !self.hwnd.is_null() {
            return false;
        }
        unsafe {
            let mut f = Find { pid, hwnd: null_mut() };
            EnumWindows(Some(on_window), &mut f as *mut _ as LPARAM);
            if f.hwnd.is_null() {
                return false;
            }
            self.hwnd = f.hwnd;
            let st = GetWindowLongPtrW(f.hwnd, GWL_STYLE) as u32;
            let off = (WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX) as u32;
            SetWindowLongPtrW(f.hwnd, GWL_STYLE, ((st & !off) | WS_POPUP as u32) as i32 as isize);
            // Không hiện riêng trên thanh tác vụ và Alt+Tab.
            let ex = GetWindowLongPtrW(f.hwnd, GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(f.hwnd, GWL_EXSTYLE, ((ex & !(WS_EX_APPWINDOW as u32)) | WS_EX_TOOLWINDOW as u32) as i32 as isize);
            SetWindowLongPtrW(f.hwnd, GWLP_HWNDPARENT, self.owner as isize);
            // Phòng khi trình duyệt bỏ qua cờ ở trên: tự gỡ lớp nền hệ thống, viền và bo góc của Windows 11.
            // 38 loại nền = không, 34 màu viền = không, 33 góc = vuông. Windows cũ hơn thì các lệnh này bị bỏ qua.
            let set = |k: u32, v: u32| DwmSetWindowAttribute(f.hwnd, k as _, &v as *const _ as _, 4);
            let hr = [set(38, 1), set(34, 0xFFFF_FFFE), set(33, 1)];
            crate::log(&format!("Nhận cửa sổ {}, kiểu mở rộng {ex:#x}, gỡ nền {:#x} {:#x} {:#x}", self.name, hr[0], hr[1], hr[2]));
            let r = &self.frame.0;
            SetWindowPos(f.hwnd, null_mut(), -32000, -32000, (r.right - r.left).max(200), (r.bottom - r.top).max(200) + 40, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            true
        }
    }

    /// Đã nằm đúng khung và nhìn thấy được.
    pub fn shown(&self) -> bool {
        self.on && !self.hwnd.is_null() && self.inset.is_some()
    }

    /// Trình phát đang xếp trên cửa sổ app.
    fn above(&self) -> bool {
        let mut h = self.owner;
        for _ in 0..2000 {
            h = unsafe { GetWindow(h, GW_HWNDPREV) };
            if h.is_null() || h == self.hwnd {
                break;
            }
        }
        h == self.hwnd
    }

    /// Đưa trình phát về đúng khung `r` (toạ độ màn hình).
    pub fn place(&mut self, r: RECT, round: i32) {
        self.frame = (r, round);
        let Some((x, y)) = self.inset.filter(|_| self.on && !self.hwnd.is_null()) else { return };
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        unsafe {
            let mut f = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
            // Nằm dưới app thì xếp lên ngay trên app, không chen lên trước ứng dụng khác.
            let mut over = null_mut();
            if !self.above() {
                over = GetWindow(self.owner, GW_HWNDPREV);
            } else {
                f |= SWP_NOZORDER;
            }
            SetWindowPos(self.hwnd, over, r.left - x, r.top - y, w + 2 * x, h + y + x, f);
            let mut has: RECT = std::mem::zeroed();
            // Trình duyệt có thể tự xoá vùng cắt khi đổi khổ nên phải kiểm tra lại.
            if self.shaped != (x, y, w, h) || GetWindowRgnBox(self.hwnd, &mut has) == 0 {
                SetWindowRgn(self.hwnd, CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, round, round), 1);
                self.shaped = (x, y, w, h);
            }
        }
    }

    /// So khổ cửa sổ với khổ trang bên trong để biết phần cần cắt.
    /// Trả về khổ trang mong muốn (điểm CSS) nếu trình duyệt không chịu thu nhỏ đúng khung.
    pub fn calibrate(&mut self, (iw, ih, dpr): (f64, f64, f64), note: &str) -> Option<(i32, i32)> {
        if self.hwnd.is_null() || ih <= 0.0 || dpr <= 0.0 {
            return None;
        }
        let mut w: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(self.hwnd, &mut w) };
        let (iw, ih) = ((iw * dpr).round() as i32, (ih * dpr).round() as i32);
        // Báo cáo có thể gửi đi trước khi trang kịp đổi khổ; chỉ tin khi hai lần liền giống nhau.
        let now = (w.right - w.left, w.bottom - w.top, iw, ih);
        if std::mem::replace(&mut self.last, now) != now {
            return self.want;
        }
        let x = (((w.right - w.left) - iw) / 2).clamp(0, 24);
        let n = (x, ((w.bottom - w.top) - ih - x).clamp(0, 240));
        if self.inset.is_none_or(|o| (o.0 - n.0).abs() > 1 || (o.1 - n.1).abs() > 1) {
            crate::log(&format!("Khung {}: cửa sổ {}x{}, trang {iw}x{ih}, tỉ lệ {dpr}, cắt {n:?} {note}", self.name, w.right - w.left, w.bottom - w.top));
            self.inset = Some(n);
        }
        let (f, d) = self.frame;
        self.place(f, d);
        let (fw, fh) = (f.right - f.left, f.bottom - f.top);
        self.want = ((iw - fw).abs() > 2 || (ih - fh).abs() > 2).then(|| ((fw as f64 / dpr) as i32, (fh as f64 / dpr) as i32));
        self.want
    }

    /// Khung phát có đang là một mảng màu trơn không. None: bị cửa sổ khác che, không kết luận được.
    pub fn blank(&self) -> Option<Look> {
        let r = self.frame.0;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if !self.shown() || w < 40 || h < 40 {
            return None;
        }
        unsafe {
            for (a, b) in [(1, 1), (1, 3), (3, 1), (3, 3)] {
                let p = POINT { x: r.left + w * a / 4, y: r.top + h * b / 4 };
                if GetAncestor(WindowFromPoint(p), GA_ROOT) != self.hwnd {
                    return None;
                }
            }
            let screen = GetDC(null_mut());
            let dc = CreateCompatibleDC(screen);
            let bi = crate::util::dib_header(w, h);
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let mut out = None;
            if !bmp.is_null() {
                let old = SelectObject(dc, bmp as _);
                if BitBlt(dc, 0, 0, w, h, screen, r.left, r.top, SRCCOPY) != 0 {
                    GdiFlush();
                    let px = std::slice::from_raw_parts(bits as *const u32, (w * h) as usize);
                    let at = |x: i32, y: i32| px[(y * w + x) as usize] & 0xFF_FFFF;
                    let first = at(w / 2, h / 2);
                    let near = |a: u32, b: u32| (0..3).all(|i| ((a >> (8 * i) & 255) as i32 - (b >> (8 * i) & 255) as i32).abs() <= 3);
                    let flat = (1..24).all(|i| (1..16).all(|j| near(at(w * i / 24, h * j / 16), first)));
                    out = Some(match (flat, near(first, 0)) {
                        (false, _) => Look::Picture,
                        (true, true) => Look::Black,
                        (true, false) => Look::Flat,
                    });
                }
                SelectObject(dc, old);
                DeleteObject(bmp as _);
            }
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
            out
        }
    }

    /// Màu trên màn hình ngay ngoài mép trái và mép trên của khung phát, trong phạm vi cửa sổ Brave.
    pub fn around(&self) -> [u32; 2] {
        let r = self.frame.0;
        unsafe {
            let dc = GetDC(null_mut());
            let c = [(r.left - 3, (r.top + r.bottom) / 2), ((r.left + r.right) / 2, r.top - 5)].map(|p| GetPixel(dc, p.0, p.1));
            ReleaseDC(null_mut(), dc);
            c
        }
    }

    pub fn close(&self) {
        unsafe {
            if !self.hwnd.is_null() {
                ShowWindow(self.hwnd, SW_HIDE);
                // Trả tự do trước, kẻo app đóng thì cửa sổ bị huỷ ngang.
                SetWindowLongPtrW(self.hwnd, GWLP_HWNDPARENT, 0);
                PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
            }
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.process);
            CloseHandle(self.job);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn chi_chua_trang_dang_nhap() {
        for t in ["YouTube - Brave", "YouTube", "Sign in - Google Accounts - Brave", "Đăng nhập - Tài khoản Google - Brave"] {
            assert!(super::sign_in(t), "{t}");
        }
        for t in ["Nhạc xưa - YouTube - Brave", "Example Domain - Brave", "nhac - Google Search - Brave", ""] {
            assert!(!super::sign_in(t), "{t}");
        }
    }
}
