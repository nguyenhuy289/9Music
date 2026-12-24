#![windows_subsystem = "windows"]
//! 9Music: tìm nhạc ngay trên trang kết quả của YouTube, phát trong khung Brave nhỏ bám liền app.

mod api;
mod art;
mod finder;
mod gfx;
mod player;
mod setup;
mod store;
mod text;
mod thumbs;
mod util;

use finder::{Cmd, Ev, Finder};
use gfx::{round_rect, Canvas, Rect, Rgb};
use player::{Browser, Kind, Look, Remote, Report};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use store::{Item, Store};
use text::{Face, TextEngine};
use thumbs::Thumb;
use tiny_skia::PathBuilder;
use util::{clock, log, open_url, wide};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_REPORT: u32 = WM_APP + 1;
const WM_FOUND: u32 = WM_APP + 2;
const WM_FINDER: u32 = WM_APP + 6;
const WM_ENTER: u32 = WM_APP + 3;
const WM_THUMB: u32 = WM_APP + 4;
const WM_SETUP: u32 = WM_APP + 5;
const WM_MOUSELEAVE: u32 = 0x02A3;
const T_EMBED: usize = 1;
const T_WATCH: usize = 2;

const BG: Rgb = [13, 13, 15];
const CARD: Rgb = [24, 24, 27];
const FIELD: Rgb = [40, 40, 45];
const HOVER: Rgb = [38, 38, 42];
const TRACK: Rgb = [66, 66, 72];
const WHITE: Rgb = [255, 255, 255];
const SOFT: Rgb = [214, 214, 219];
const MUTED: Rgb = [163, 163, 171];
/// Bề rộng cột phải.
const SIDE: f32 = 380.0;

const LENGTHS: [(u32, &str); 5] = [(0, "Mọi độ dài"), (30, "Từ 30 phút"), (60, "Từ 1 giờ"), (120, "Từ 2 giờ"), (180, "Từ 3 giờ")];
/// Hướng dẫn trong Cài đặt.
const KEY_HELP: [&str; 3] = [
    "Để trống thì app tìm thẳng trên trang YouTube, không giới hạn lượt. Có khoá thì kết quả hiện thành danh sách gọn trong app, nhẹ máy hơn; hết lượt trong ngày thì app tự chuyển sang tìm trên trang YouTube.",
    "Lấy khoá miễn phí: bấm Lấy khoá, đăng nhập Google, tạo một project rồi bấm Enable ở YouTube Data API v3.",
    "Vào Credentials, chọn Create credentials, API key, sao chép khoá rồi dán vào đây. Khoá chỉ nằm trên máy này.",
];
/// Gợi ý: nhãn, câu tìm, mã bìa.
const MOODS: [(&str, &str, u32); 6] = [
    ("Trữ tình", "nhạc trữ tình chọn lọc", 0x5128),
    ("Bolero", "nhạc bolero chọn lọc", 0x93B3),
    ("Acoustic", "nhạc acoustic nhẹ nhàng quán cà phê", 0x2D41),
    ("Lofi", "nhạc lofi chill làm việc", 0x77A2),
    ("Jazz", "nhạc jazz quán cà phê", 0xC3FF),
    ("Không lời", "nhạc không lời thư giãn", 0x1E9C),
];
const TABS: [&str; 4] = ["Tìm kiếm", "Yêu thích", "Gần đây", "Cài đặt"];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Tab(usize),
    Len(u32),
    /// Bật tắt chỉ tìm bài dài.
    Long,
    /// Quay lại trang trước trong khung tìm kiếm.
    Back,
    Row(usize),
    Fav(usize),
    FavNow,
    Search,
    Mood(usize),
    /// Thẻ ảnh Nghe gần đây ở trang đầu.
    Again(usize),
    /// Bài trong mục Tiếp theo, theo vị trí ở danh sách đang nghe.
    Queue(usize),
    Prev,
    Play,
    Next,
    Seek,
    Volume,
    GetKey,
    SaveKey,
    GetBrave,
    WebBrave,
    UseEdge,
}

/// Tiến độ cài Brave.
enum Setup {
    Idle,
    /// Lúc bắt đầu; lúc winget báo xong mà chưa thấy Brave thì chờ thêm một lát.
    Run(u64, Option<u64>),
    Failed(String),
}

enum Pic {
    Wait,
    /// Lúc tải hỏng, để ít lâu sau thử lại.
    Fail(u64),
    /// Ảnh và lượt vẽ gần nhất có dùng tới.
    Ok(Thumb, u64),
}

struct App {
    hwnd: HWND,
    edit: HWND,
    key_edit: HWND,
    te: TextEngine,
    cv: Canvas,
    s: f32,
    store: Store,
    tab: usize,
    /// Kết quả tìm bằng khoá.
    found: Vec<Item>,
    query: String,
    searching: bool,
    /// Đánh số lượt tìm bằng khoá, để bỏ kết quả về trễ.
    ask: u32,
    /// Lời nhắn thay cho câu gợi ý ở trang đầu.
    msg: String,
    /// Địa chỉ kết quả đang chờ Brave mở xong.
    pending: Option<String>,
    finder: Option<Finder>,
    /// Đánh số để bỏ tin của khung tìm kiếm đã đóng.
    turn: u32,
    /// Lúc mở khung tìm kiếm, và lúc chọn bài gần nhất.
    asked: u64,
    picked: Option<u64>,
    scroll: i32,
    max_scroll: i32,
    hits: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    drag: Option<Hit>,
    seek_at: u32,
    remote: Option<Remote>,
    /// Brave phát nhạc.
    browser: Option<Browser>,
    /// Brave tìm kiếm, chỉ chạy lúc cần.
    web_view: Option<Browser>,
    /// Lúc ra lệnh phát mà chưa thấy nhạc chạy, và đã thử mở lại chưa.
    waiting: Option<u64>,
    retried: bool,
    /// Trạng thái gần nhất chính trình phát báo về.
    heard: i32,
    edge_ok: bool,
    need_brave: bool,
    setup: Setup,
    /// Số giây liên tiếp thấy Brave vừa được cài, để chắc bộ cài đã chép xong.
    ready: u32,
    now: Option<Item>,
    queue: Vec<Item>,
    st: i32,
    t: u32,
    d: u32,
    /// Lỗi phát, hiện dưới tên bài.
    err: Option<String>,
    saved_at: u32,
    font: HFONT,
    covers: HashMap<(u32, i32, i32), Canvas>,
    back: Canvas,
    back_key: (i32, i32, Rgb),
    want: std::sync::mpsc::Sender<String>,
    thumbs: HashMap<String, Pic>,
    /// Thumbnail đã thu theo cỡ cần vẽ.
    pics: HashMap<(u32, i32, i32), Canvas>,
    frame: u64,
    /// Khổ trang phát đã yêu cầu khi trình duyệt không thu đúng khung.
    boxed: Option<(i32, i32)>,
    /// Số giây liên tiếp khung phát trơn một màu; None là đã thấy hình.
    blank: Option<u32>,
    brave: Option<std::path::PathBuf>,
}

/// Nền ô nhập; để riêng vì Windows có thể hỏi màu ngay khi app đang bận sắp xếp.
static BRUSH: AtomicIsize = AtomicIsize::new(0);

thread_local!(static APP: RefCell<Option<Box<App>>> = const { RefCell::new(None) });

fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_deref_mut().map(f)))
}

fn main() {
    unsafe {
        let cls = wide("9MusicMain");
        let _m = CreateMutexW(null(), 1, wide("Local\\9MusicSingle").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let h = FindWindowW(cls.as_ptr(), null());
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
            return;
        }
        let inst = GetModuleHandleW(null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = inst;
        wc.lpszClassName = cls.as_ptr();
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.hIcon = LoadIconW(inst, 1 as _);
        RegisterClassW(&wc);
        let s = GetDpiForSystem() as f32 / 96.0;
        let title = wide("9Music");
        let h = CreateWindowExW(
            0, cls.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, CW_USEDEFAULT, CW_USEDEFAULT,
            (1180.0 * s) as i32, (780.0 * s) as i32, null_mut(), null_mut(), inst, null(),
        );
        let dark: BOOL_ = 1;
        DwmSetWindowAttribute(h, 20, &dark as *const _ as _, 4);
        // Windows 11: thanh tiêu đề cùng tông tối với app.
        let (cap, ink) = (0x000F_0D0Du32, 0x00FF_FFFFu32);
        DwmSetWindowAttribute(h, 35, &cap as *const _ as _, 4);
        DwmSetWindowAttribute(h, 36, &ink as *const _ as _, 4);
        let child = |c: &[u16], st: u32| CreateWindowExW(0, c.as_ptr(), null(), WS_CHILD | st, 0, 0, 10, 10, h, null_mut(), inst, null());
        let ec = wide("EDIT");
        let edit = child(&ec, WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32);
        let key_edit = child(&ec, WS_TABSTOP | ES_AUTOHSCROLL as u32);
        for e in [edit, key_edit] {
            SetWindowSubclass(e, Some(edit_proc), 1, 0);
        }
        SendMessageW(key_edit, 0x1501, 1, wide("Dán khoá API vào đây").as_ptr() as LPARAM);
        SendMessageW(edit, 0x1501, 1, wide("Gõ tên nhạc rồi nhấn Enter, hoặc dán link YouTube").as_ptr() as LPARAM); // EM_SETCUEBANNER
        BRUSH.store(CreateSolidBrush(0x002D_2828) as isize, Ordering::Relaxed);
        text::load_fonts();
        let store = Store::load();
        SetWindowTextW(key_edit, wide(&store.api_key).as_ptr());
        let at = h as isize;
        let remote = Remote::start(move |r| {
            let p = Box::into_raw(Box::new(r));
            if PostMessageW(at as HWND, WM_REPORT, 0, p as LPARAM) == 0 {
                drop(Box::from_raw(p));
            }
        })
        .ok();
        let want = thumbs::start(move |id, t| {
            let p = Box::into_raw(Box::new((id, t)));
            if PostMessageW(at as HWND, WM_THUMB, 0, p as LPARAM) == 0 {
                drop(Box::from_raw(p));
            }
        });
        let brave = player::find_brave(&store.browser);
        let app = Box::new(App {
            hwnd: h, edit, key_edit, te: TextEngine::new(), cv: Canvas::new(1, 1), s, store, tab: 0,
            found: vec![], query: String::new(), searching: false, ask: 0, msg: String::new(), pending: None, finder: None, turn: 0, asked: 0, picked: None, scroll: 0, max_scroll: 0,
            hits: vec![], hover: None, drag: None, seek_at: 0, remote, browser: None, web_view: None, waiting: None, retried: false, heard: -9, edge_ok: false, need_brave: brave.is_none(), setup: Setup::Idle, ready: 0,
            now: None, queue: vec![], st: -1, t: 0, d: 0, err: None, saved_at: 0, font: null_mut(), covers: HashMap::new(), back: Canvas::new(1, 1), back_key: (0, 0, BG), brave,
            want, thumbs: HashMap::new(), pics: HashMap::new(), frame: 0, boxed: None, blank: Some(0),
        });
        APP.with(|a| *a.borrow_mut() = Some(app));
        with(|a| a.set_scale(s));
        // Mở kèm link: 9Music.exe https://youtu.be/...
        if let Some(l) = std::env::args().nth(1).filter(|l| api::video_id(l).is_some()) {
            SetWindowTextW(edit, wide(&l).as_ptr());
            with(|a| a.act(Hit::Search));
        }
        SetTimer(h, T_WATCH, 1000, None);
        ShowWindow(h, SW_SHOW);
        SetFocus(edit);
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

#[allow(non_camel_case_types)]
type BOOL_ = i32;

unsafe extern "system" fn edit_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    if m == WM_CHAR && w == 13 {
        PostMessageW(GetParent(h), WM_ENTER, h as WPARAM, 0);
        return 0;
    }
    if m == WM_CHAR && w == 1 {
        SendMessageW(h, 0xB1, 0, -1); // Ctrl+A: EM_SETSEL
        return 0;
    }
    DefSubclassProc(h, m, w, l)
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let pos = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32);
    match m {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            with(|a| a.paint(dc));
            EndPaint(h, &ps);
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_MOVE | WM_ACTIVATE => {
            with(|a| a.follow());
            return DefWindowProcW(h, m, w, l);
        }
        WM_SIZE => {
            with(|a| a.place());
            InvalidateRect(h, null(), 0);
        }
        WM_GETMINMAXINFO => {
            let s = GetDpiForWindow(h).max(96) as f32 / 96.0;
            let i = &mut *(l as *mut MINMAXINFO);
            i.ptMinTrackSize = POINT { x: (1000.0 * s) as i32, y: (660.0 * s) as i32 };
        }
        WM_DPICHANGED => {
            let r = &*(l as *const RECT);
            with(|a| a.set_scale((w & 0xFFFF) as f32 / 96.0));
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        WM_CTLCOLOREDIT => {
            let dc = w as HDC;
            SetTextColor(dc, 0x00FF_FFFF);
            SetBkColor(dc, 0x002D_2828);
            return BRUSH.load(Ordering::Relaxed) as LRESULT;
        }
        WM_MOUSEMOVE => {
            with(|a| a.mouse(pos));
            let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
        }
        WM_MOUSELEAVE => {
            with(|a| a.set_hover(None));
        }
        WM_LBUTTONDOWN => {
            SetFocus(h);
            SetCapture(h);
            with(|a| a.down(pos));
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            with(|a| a.up());
        }
        WM_MOUSEWHEEL => {
            let d = ((w >> 16) & 0xFFFF) as i16 as i32;
            with(|a| a.wheel(d));
        }
        WM_KEYDOWN if w as u16 == VK_SPACE => {
            with(|a| a.act(Hit::Play));
        }
        WM_ENTER => {
            with(|a| if w as HWND == a.key_edit { a.act(Hit::SaveKey) } else { a.act(Hit::Search) });
        }
        WM_REPORT => {
            let r = Box::from_raw(l as *mut Report);
            with(|a| a.report(*r));
        }
        WM_FOUND => {
            let r = Box::from_raw(l as *mut Result<Vec<Item>, api::Fail>);
            with(|a| a.found(w as u32, *r));
        }
        WM_FINDER => {
            let e = Box::from_raw(l as *mut Ev);
            with(|a| a.finder_said(w as u32, *e));
        }
        WM_THUMB => {
            let (id, t) = *Box::from_raw(l as *mut (String, Option<Thumb>));
            with(|a| a.got_thumb(id, t));
        }
        WM_SETUP => {
            with(|a| a.installed(w != 0, l as u32));
        }
        WM_TIMER => {
            with(|a| a.timer(w));
        }
        WM_CLOSE => {
            // Tắt trình phát đàng hoàng trước để nó kịp lưu hồ sơ.
            ShowWindow(h, SW_HIDE);
            let b = with(|a| {
                a.save_progress();
                (a.web_view.take(), a.browser.take())
            });
            if let Some((w, b)) = b {
                w.into_iter().for_each(|w| w.close(1000));
                b.into_iter().for_each(|b| b.close(2000));
            }
            DestroyWindow(h);
        }
        WM_DESTROY => {
            let app = APP.with(|a| a.borrow_mut().take());
            if let Some(mut a) = app {
                a.save_progress();
                if let Some(b) = a.browser.take() {
                    b.close(2000);
                }
            }
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    0
}

/// Font chữ hệ thống không vẽ được emoji màu nên bỏ khỏi tên bài cho gọn.
fn clean(s: &str) -> String {
    let t: String = s
        .chars()
        .filter(|c| !matches!(*c as u32, 0x2190..=0x2BFF | 0xFE00..=0xFE0F | 0x200D | 0x20E3 | 0x1F000..=0x1FFFF | 0xE0000..=0xE007F))
        .collect();
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn views(n: u64) -> String {
    let f = |v: f64, u: &str| {
        let s = if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
        format!("{} {u}", s.trim_end_matches(".0").replace('.', ","))
    };
    match n {
        0..=999 => n.to_string(),
        1000..=999_999 => f(n as f64 / 1e3, "N"),
        1_000_000..=999_999_999 => f(n as f64 / 1e6, "Tr"),
        _ => f(n as f64 / 1e9, "T"),
    }
}

impl App {
    fn px(&self, v: f32) -> i32 {
        (v * self.s).round() as i32
    }

    fn set_scale(&mut self, s: f32) {
        self.s = s;
        unsafe {
            let old = self.font;
            self.font = CreateFontW(-self.px(15.0), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as _, 0, 0, CLEARTYPE_QUALITY as _, 0, wide("NineMusic Text").as_ptr());
            for e in [self.edit, self.key_edit] {
                SendMessageW(e, WM_SETFONT, self.font as WPARAM, 1);
            }
            if !old.is_null() {
                DeleteObject(old as _);
            }
        }
        self.place();
    }

    fn size(&self) -> (i32, i32) {
        let mut r: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(self.hwnd, &mut r) };
        (r.right, r.bottom)
    }

    fn redraw(&self) {
        unsafe { InvalidateRect(self.hwnd, null(), 0) };
    }

    // ---------- Bố cục ----------

    /// Khung nội dung chính bên trái (gồm lề trong).
    fn main_x(&self) -> (i32, i32) {
        (self.px(32.0), self.side().x0 - self.px(28.0))
    }
    fn dock(&self) -> Rect {
        let (w, h) = self.size();
        let m = self.px(12.0);
        Rect::new(m, h - m - self.px(88.0), w - m, h - m)
    }
    fn side(&self) -> Rect {
        let (w, m) = (self.size().0, self.px(12.0));
        Rect::new(w - m - self.px(SIDE), m, w - m, self.dock().y0 - m)
    }
    fn search_box(&self) -> Rect {
        let (x0, x1) = self.main_x();
        Rect::new(x0, self.px(22.0), x1, self.px(70.0))
    }
    fn video(&self) -> Rect {
        // YouTube yêu cầu khung phát tối thiểu 200x200; 16:9 để không có viền đen.
        let s = self.side();
        Rect::size(s.x0 + self.px(12.0), s.y0 + self.px(12.0), self.px(356.0), self.px(200.0))
    }
    fn list(&self) -> Rect {
        let s = self.side();
        Rect::new(self.px(12.0), self.px(if self.lengths() { 184.0 } else { 142.0 }), s.x0 - self.px(12.0), s.y1)
    }
    fn has_key(&self) -> bool {
        !self.store.api_key.is_empty()
    }
    /// Hàng chọn thời lượng chỉ có nghĩa khi tìm bằng khoá.
    fn lengths(&self) -> bool {
        self.tab == 0 && self.has_key() && !self.finding()
    }
    fn row_h(&self) -> i32 {
        self.px(74.0)
    }
    fn key_box(&self) -> Rect {
        // Nằm ngay dưới phần hướng dẫn, dài ngắn tuỳ bề rộng cửa sổ.
        let (x, right) = self.main_x();
        let n: usize = KEY_HELP.iter().map(|t| self.wrap(t, self.px(14.0), Face::Text, right - x, 12).len()).sum();
        let y = self.list().y0 + self.px(56.0) + n as i32 * self.te.line_height(self.px(14.0), Face::Text) + KEY_HELP.len() as i32 * self.px(4.0);
        Rect::size(x, y, (right - x - self.px(200.0)).min(self.px(480.0)), self.px(44.0))
    }
    /// Khung hiện trang kết quả YouTube.
    fn web(&self) -> Rect {
        let (x0, x1) = self.main_x();
        Rect::new(x0, self.px(142.0), x1, self.side().y1)
    }
    fn on_screen(&self, r: Rect) -> RECT {
        let mut p = POINT { x: r.x0, y: r.y0 };
        unsafe { ClientToScreen(self.hwnd, &mut p) };
        RECT { left: p.x, top: p.y, right: p.x + r.w(), bottom: p.y + r.h() }
    }
    /// Đang mở khung tìm kiếm (kể cả lúc còn chờ tải).
    fn finding(&self) -> bool {
        self.pending.is_some() || self.web_view.is_some()
    }
    /// Đưa trình phát theo đúng khung khi cửa sổ dời hoặc đổi cỡ.
    fn follow(&mut self) {
        if unsafe { IsIconic(self.hwnd) } != 0 {
            return;
        }
        let (v, w) = (self.on_screen(self.video()), self.on_screen(self.web()));
        let (d, e) = (self.px(24.0), self.px(28.0));
        if let Some(b) = &mut self.browser {
            b.pane.place(v, d);
        }
        if let Some(b) = &mut self.web_view {
            b.pane.place(w, e);
        }
    }

    fn place(&mut self) {
        if unsafe { IsIconic(self.hwnd) } != 0 {
            return;
        }
        let lh = self.te.line_height(self.px(15.0), Face::Text);
        let put = |e: HWND, r: Rect, left: f32| unsafe {
            let (a, b) = (self.px(left), self.px(18.0));
            SetWindowPos(e, null_mut(), r.x0 + a, r.y0 + (r.h() - lh) / 2, r.w() - a - b, lh, SWP_NOZORDER | SWP_NOACTIVATE);
        };
        put(self.edit, self.search_box(), 50.0);
        put(self.key_edit, self.key_box(), 18.0);
        unsafe { ShowWindow(self.key_edit, if self.tab == 3 { SW_SHOWNA } else { SW_HIDE }) };
        self.follow();
        self.redraw();
    }

    fn items(&self) -> &[Item] {
        match self.tab {
            0 => &self.found,
            1 => &self.store.fav,
            2 => &self.store.recent,
            _ => &[],
        }
    }

    // ---------- Chuột ----------

    fn hit(&self, p: (i32, i32)) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| r.contains(p)).map(|h| h.1)
    }

    fn set_hover(&mut self, h: Option<Hit>) {
        if self.hover != h {
            self.hover = h;
            self.redraw();
        }
    }

    fn slide(&mut self, h: Hit, x: i32) {
        let Some(r) = self.hits.iter().find(|i| i.1 == h).map(|i| i.0) else { return };
        let f = ((x - r.x0) as f32 / r.w().max(1) as f32).clamp(0.0, 1.0);
        if h == Hit::Seek {
            self.seek_at = (f * self.d as f32) as u32;
        } else {
            self.store.volume = (f * 100.0).round() as u32;
            self.send(format!("{{\"volume\":{}}}", self.store.volume));
        }
        self.redraw();
    }

    fn mouse(&mut self, p: (i32, i32)) {
        match self.drag {
            Some(h) => self.slide(h, p.0),
            None => {
                let h = self.hit(p);
                self.set_hover(h);
                unsafe { SetCursor(LoadCursorW(null_mut(), if h.is_some() { IDC_HAND } else { IDC_ARROW })) };
            }
        }
    }

    fn down(&mut self, p: (i32, i32)) {
        match self.hit(p) {
            Some(h @ (Hit::Seek | Hit::Volume)) => {
                self.drag = Some(h);
                self.slide(h, p.0);
            }
            Some(h) => self.act(h),
            None => {}
        }
    }

    fn up(&mut self) {
        match self.drag.take() {
            Some(Hit::Seek) => {
                self.t = self.seek_at;
                self.send(format!("{{\"op\":\"seek\",\"t\":{}}}", self.t));
            }
            Some(_) => self.store.save(),
            None => {}
        }
        self.redraw();
    }

    fn wheel(&mut self, d: i32) {
        self.scroll = (self.scroll - d * self.row_h() * 2 / 120).clamp(0, self.max_scroll);
        self.redraw();
    }

    // ---------- Hành động ----------

    fn send(&self, m: String) {
        if let Some(r) = &self.remote {
            r.send(m);
        }
    }

    fn text_of(e: HWND) -> String {
        let mut b = [0u16; 1024];
        let n = unsafe { GetWindowTextW(e, b.as_mut_ptr(), 1024) }.max(0) as usize;
        String::from_utf16_lossy(&b[..n]).trim().to_string()
    }

    fn act(&mut self, h: Hit) {
        match h {
            Hit::Mood(i) => {
                self.query = MOODS[i].1.into();
                unsafe { SetWindowTextW(self.edit, wide(MOODS[i].1).as_ptr()) };
                self.search();
            }
            Hit::Tab(i) => {
                // Rời trang kết quả là đóng luôn cho nhẹ máy; bấm lại Tìm kiếm thì về trang đầu.
                self.close_find();
                if i == 3 {
                    self.brave = player::find_brave(&self.store.browser);
                }
                self.tab = i;
                self.scroll = 0;
                self.msg.clear();
                self.place();
            }
            Hit::Len(m) => {
                if self.store.min_minutes != m {
                    self.store.min_minutes = m;
                    self.store.save();
                    if !self.query.is_empty() {
                        self.search();
                    }
                }
            }
            Hit::Long => {
                self.store.long = !self.store.long;
                self.store.save();
                if self.finding() {
                    self.search_web();
                }
            }
            Hit::Back => {
                if let Some(f) = &self.finder {
                    f.send(Cmd::Back);
                }
            }
            Hit::Search => {
                let q = Self::text_of(self.edit);
                if let Some(id) = api::video_id(&q) {
                    self.play_id(id, String::new(), String::new());
                } else if !q.is_empty() {
                    self.query = q;
                    self.search();
                }
            }
            Hit::Again(i) => {
                if let Some(it) = self.store.recent.get(i).cloned() {
                    self.queue = self.store.recent.clone();
                    self.play(it);
                }
            }
            Hit::Row(i) => {
                if let Some(it) = self.items().get(i).cloned() {
                    self.queue = self.items().to_vec();
                    self.play(it);
                }
            }
            Hit::Queue(i) => {
                if self.now.is_none() {
                    self.queue = self.store.recent.clone();
                }
                if let Some(it) = self.queue.get(i).cloned() {
                    self.play(it);
                }
            }
            Hit::Fav(i) => {
                if let Some(it) = self.items().get(i).cloned() {
                    self.store.toggle_fav(&it);
                    self.store.save();
                }
            }
            Hit::FavNow => {
                if let Some(it) = &self.now {
                    self.store.toggle_fav(it);
                    self.store.save();
                }
            }
            Hit::Play => match (&self.now, self.st) {
                (Some(_), 1 | 3) => {
                    self.waiting = None;
                    self.send("{\"op\":\"pause\"}".into());
                }
                (Some(it), _) if self.browser.is_none() => self.play(it.clone()),
                (Some(_), _) => {
                    self.waiting = Some(unsafe { GetTickCount64() });
                    self.send("{\"op\":\"play\"}".into());
                }
                (None, _) => {
                    // Chưa chọn gì thì nghe tiếp bài gần nhất.
                    if let Some(it) = self.store.recent.first().cloned() {
                        self.queue = self.store.recent.clone();
                        self.play(it);
                    }
                }
            },
            Hit::Prev => self.step(-1),
            Hit::Next => self.step(1),
            Hit::GetKey => open_url("https://console.cloud.google.com/apis/library/youtube.googleapis.com"),
            Hit::SaveKey => {
                self.store.api_key = Self::text_of(self.key_edit);
                self.store.save();
                self.act(Hit::Tab(0));
                self.msg = if self.has_key() { "Đã lưu khoá. Gõ tên nhạc rồi nhấn Enter." } else { "Đã bỏ khoá. App sẽ tìm thẳng trên trang YouTube." }.into();
                self.found.clear();
                unsafe { SetFocus(self.edit) };
            }
            Hit::GetBrave => self.install(),
            Hit::WebBrave => open_url("https://brave.com/download/"),
            Hit::UseEdge => {
                self.edge_ok = true;
                self.need_brave = false;
                if let Some(it) = self.now.clone() {
                    self.play(it);
                }
                self.open_pending();
            }
            Hit::Seek | Hit::Volume => {}
        }
        self.redraw();
    }

    // ---------- Tìm kiếm ----------

    /// Có khoá thì tìm bằng khoá, không có thì mở trang kết quả của YouTube.
    fn search(&mut self) {
        (self.tab, self.scroll) = (0, 0);
        self.msg.clear();
        self.found.clear();
        self.ask += 1;
        if !self.has_key() {
            return self.search_web();
        }
        self.close_find();
        self.searching = true;
        self.place();
        let (q, min, key, ask, h) = (self.query.clone(), self.store.min_minutes, self.store.api_key.clone(), self.ask, self.hwnd as isize);
        std::thread::spawn(move || {
            let p = Box::into_raw(Box::new(api::search(&q, min, &key)));
            unsafe {
                if PostMessageW(h as HWND, WM_FOUND, ask as WPARAM, p as LPARAM) == 0 {
                    drop(Box::from_raw(p));
                }
            }
        });
    }

    fn found(&mut self, ask: u32, r: Result<Vec<Item>, api::Fail>) {
        if ask != self.ask {
            return;
        }
        self.searching = false;
        match r {
            Ok(l) => {
                if l.is_empty() {
                    self.msg = format!("Không có video nào đủ dài cho “{}”. Thử chọn mức thời lượng ngắn hơn.", self.query);
                }
                self.found = l;
            }
            // Hết lượt thì không bắt người dùng chờ tới mai: tìm tiếp trên trang YouTube.
            Err(e) if e.quota => {
                log("Khoá hết lượt, chuyển sang tìm trên trang YouTube");
                if self.tab == 0 {
                    return self.search_web();
                }
            }
            Err(e) => self.msg = e.text,
        }
        self.redraw();
    }

    fn search_web(&mut self) {
        let url = finder::url(&self.query, self.store.long);
        match &self.finder {
            Some(f) if self.web_view.as_ref().is_some_and(|w| w.alive()) => {
                f.send(Cmd::Go(url));
                self.picked = None;
            }
            _ => {
                self.close_find();
                self.pending = Some(url);
                self.open_pending();
            }
        }
        self.place();
    }

    /// Mở Brave tìm kiếm cho kết quả đang chờ. Máy chưa có Brave thì cứ để chờ, cài xong mở sau.
    fn open_pending(&mut self) {
        let Some(url) = self.pending.clone() else { return };
        let Some(exe) = self.exe() else {
            self.need_brave = true;
            return;
        };
        self.asked = unsafe { GetTickCount64() };
        self.pending = None;
        let frame = (self.on_screen(self.web()), self.px(28.0));
        match Browser::launch(&exe, &url, self.hwnd, Kind::Find, self.store.soft, frame) {
            Ok(b) => self.web_view = Some(b),
            Err(e) => {
                self.msg = e;
                return;
            }
        }
        self.turn += 1;
        let (turn, h) = (self.turn, self.hwnd as isize);
        self.finder = Some(finder::start(player::profile(Kind::Find), move |e| {
            let p = Box::into_raw(Box::new(e));
            unsafe {
                if PostMessageW(h as HWND, WM_FINDER, turn as WPARAM, p as LPARAM) == 0 {
                    drop(Box::from_raw(p));
                }
            }
        }));
        unsafe { SetTimer(self.hwnd, T_EMBED, 100, None) };
    }

    fn close_find(&mut self) {
        (self.finder, self.pending, self.picked) = (None, None, None);
        if let Some(w) = self.web_view.take() {
            // Không chờ: bỏ đối tượng này là cả nhóm tiến trình tìm kiếm tắt ngay.
            w.close(0);
        }
    }

    fn finder_said(&mut self, turn: u32, e: Ev) {
        if turn != self.turn || self.finder.is_none() {
            return;
        }
        match e {
            Ev::Size(w, h, dpr) => {
                let Some(f) = self.web_view.as_mut().map(|w| &mut w.pane) else { return };
                let was = f.shown();
                f.calibrate((w, h, dpr), "");
                if was || !f.shown() {
                    return;
                }
            }
            Ev::Pick(id, title, channel) => {
                self.picked = Some(unsafe { GetTickCount64() });
                self.play_id(id, title, channel);
            }
            Ev::Gone => self.close_find(),
        }
        self.redraw();
    }

    /// Phát một mã video vừa chọn hoặc vừa dán.
    fn play_id(&mut self, id: String, title: String, channel: String) {
        let known = self.store.recent.iter().chain(&self.store.fav).find(|i| i.id == id).cloned();
        let title = if title.is_empty() { id.clone() } else { title };
        self.play(known.unwrap_or(Item { title, channel, id, ..Default::default() }));
        // Nối tiếp bằng các bài đã nghe, để nút chuyển bài vẫn dùng được.
        self.queue = self.store.recent.clone();
    }

    fn step(&mut self, d: i32) {
        let Some(n) = &self.now else { return };
        let Some(i) = self.queue.iter().position(|q| q.id == n.id) else { return };
        let l = self.queue.len() as i32;
        let it = self.queue[(i as i32 + d).rem_euclid(l) as usize].clone();
        self.play(it);
    }

    fn play(&mut self, it: Item) {
        self.save_progress();
        let at = self.store.touch(&it);
        self.store.save();
        self.err = None;
        (self.t, self.d, self.st, self.saved_at) = (at, it.secs, 3, at);
        if let Some(r) = &self.remote {
            r.load(&it.id, at, self.store.volume);
        }
        self.now = Some(it);
        (self.waiting, self.retried, self.heard) = (Some(unsafe { GetTickCount64() }), false, -9);
        if self.browser.as_ref().is_some_and(|b| b.alive()) {
            return;
        }
        if !self.start_browser() {
            self.st = -1;
        }
    }

    /// Trình duyệt sẽ dùng: Brave, hoặc Edge nếu người dùng đã chọn.
    fn exe(&self) -> Option<std::path::PathBuf> {
        // Đang cài dở thì chưa dùng, kẻo mở phải bản chưa chép xong.
        let busy = matches!(self.setup, Setup::Run(..));
        player::find_brave(&self.store.browser).filter(|_| !busy).or_else(|| if self.edge_ok { player::find_edge() } else { None })
    }

    /// Mở Brave với trang phát của app. Trả về false nếu chưa mở được.
    fn start_browser(&mut self) -> bool {
        self.browser = None;
        self.need_brave = false;
        let frame = (self.on_screen(self.video()), self.px(24.0));
        let (Some(exe), Some(r)) = (self.exe(), &self.remote) else {
            self.need_brave = true;
            return false;
        };
        match Browser::launch(&exe, &r.url, self.hwnd, Kind::Play, self.store.soft, frame) {
            Ok(b) => {
                self.browser = Some(b);
                (self.boxed, self.blank) = (None, Some(0));
                unsafe { SetTimer(self.hwnd, T_EMBED, 100, None) };
                true
            }
            Err(e) => {
                self.err = Some(e);
                false
            }
        }
    }

    // ---------- Cài Brave ----------

    fn install(&mut self) {
        if matches!(self.setup, Setup::Run(..)) {
            return;
        }
        self.setup = Setup::Run(unsafe { GetTickCount64() }, None);
        let h = self.hwnd as isize;
        std::thread::spawn(move || {
            let (found, code) = match setup::run() {
                setup::Done::Code(c) => (1, c),
                setup::Done::Missing => (0, 0),
            };
            unsafe { PostMessageW(h as HWND, WM_SETUP, found, code as LPARAM) };
        });
    }

    /// winget chạy xong. Mã lỗi vẫn có thể đi kèm Brave dùng được (đã cài sẵn từ trước) nên luôn nhìn file thật.
    fn installed(&mut self, winget: bool, code: u32) {
        let Setup::Run(at, _) = self.setup else { return };
        if !winget {
            self.setup = Setup::Failed("Máy này không có winget nên không tự cài được. App đã mở trang tải của Brave, cài xong nhạc tự phát.".into());
            open_url("https://brave.com/download/");
        } else if code == 0 || player::find_brave(&self.store.browser).is_some() {
            self.setup = Setup::Run(at, Some(unsafe { GetTickCount64() }));
            self.watch_brave();
        } else {
            self.setup = Setup::Failed(format!("Chưa cài được Brave (mã {code:#x}). Kiểm tra mạng rồi thử lại, hoặc tải trên web."));
        }
        self.redraw();
    }

    /// Chạy mỗi giây khi máy chưa có Brave: cài bằng app hay tự cài ngoài đều được nhận ra.
    fn watch_brave(&mut self) {
        let seen = player::find_brave(&self.store.browser);
        let ok = match self.setup {
            Setup::Run(_, None) => return self.redraw(),
            Setup::Run(at, Some(end)) => {
                if seen.is_none() && (unsafe { GetTickCount64() }) > end + 180_000 {
                    self.setup = Setup::Failed("winget báo đã cài nhưng chưa thấy Brave trên máy. Thử lại hoặc tải trên web.".into());
                    return self.redraw();
                }
                self.setup = Setup::Run(at, Some(end));
                seen.is_some()
            }
            _ => {
                self.ready = if seen.is_some() { self.ready + 1 } else { 0 };
                self.ready >= 4
            }
        };
        if !ok {
            return self.redraw();
        }
        (self.brave, self.setup, self.ready) = (seen, Setup::Idle, 0);
        // Đang nghe tạm bằng Edge thì để yên, lần mở sau mới dùng Brave.
        if std::mem::take(&mut self.need_brave) {
            if let Some(it) = self.now.clone() {
                self.play(it);
            }
            self.open_pending();
        }
        self.redraw();
    }

    /// Lời nhắn và nút cài Brave ở cột phải.
    fn draw_brave(&mut self, x: i32, y: i32, w: i32) {
        let mut go: Vec<(&str, Hit, bool)> = vec![];
        let y = match &self.setup {
            Setup::Idle => {
                go.push(("Cài Brave", Hit::GetBrave, true));
                go.push(("Dùng Edge", Hit::UseEdge, false));
                let t = "Cần Brave để phát nhạc. Bấm Cài Brave, app tự tải và cài, xong là dùng luôn. Bấm cài tức là đồng ý điều khoản của Brave.";
                let y = self.para(x, y, w, t, 13.0, SOFT);
                self.para(x, y + self.px(4.0), w, "Edge phát được ngay nhưng không chặn quảng cáo.", 13.0, MUTED)
            }
            Setup::Run(at, _) => {
                let s = ((unsafe { GetTickCount64() }) - at) / 1000;
                go.push(("Nghe tạm bằng Edge", Hit::UseEdge, false));
                let t = format!("Đang tải và cài Brave, đã {}. Cứ để app mở, xong là dùng được ngay.", clock(s as u32));
                let y = self.para(x, y, w, &t, 13.0, SOFT) + self.px(10.0);
                // Không biết trước dung lượng nên vạch chỉ chạy qua lại để thấy app còn làm việc.
                let (bar, h) = (w.min(self.px(344.0)), self.px(4.0));
                self.pill(Rect::size(x, y, bar, h), TRACK);
                let k = (s % 12) as i32;
                let c = self.front_tone().0;
                self.pill(Rect::size(x + (bar - bar / 4) * (6 - (k - 6).abs()) / 6, y, bar / 4, h), c);
                y + self.px(6.0)
            }
            Setup::Failed(e) => {
                let e = e.clone();
                go.push(("Thử lại", Hit::GetBrave, true));
                go.push(("Tải trên web", Hit::WebBrave, false));
                go.push(("Dùng Edge", Hit::UseEdge, false));
                self.para(x, y, w, &e, 13.0, [255, 170, 160])
            }
        };
        let (mut bx, mut by) = (x, y + self.px(12.0));
        for (t, h, main) in go {
            if bx > x && bx + self.te.width(t, self.px(14.0), Face::Semi) + self.px(36.0) > x + w {
                (bx, by) = (x, by + self.px(48.0));
            }
            bx = self.button(bx, by, t, h, main);
        }
    }

    fn timer(&mut self, id: usize) {
        if id == T_WATCH && (self.need_brave || matches!(self.setup, Setup::Run(..))) {
            self.watch_brave();
        }
        if id == T_EMBED {
            let mut left = false;
            let mut new = false;
            for b in [&mut self.browser, &mut self.web_view].into_iter().flatten() {
                new |= b.try_adopt();
                left |= b.pane.hwnd.is_null();
            }
            if new {
                // Trình duyệt vừa mở giành tiêu điểm; trả lại cho app.
                unsafe { SetForegroundWindow(self.hwnd) };
            }
            if !left {
                unsafe { KillTimer(self.hwnd, T_EMBED) };
            }
            return;
        }
        if self.web_view.as_ref().is_some_and(|w| !w.alive()) {
            self.close_find();
            self.redraw();
        }
        if self.browser.as_ref().is_some_and(|b| !b.alive()) {
            log("Trình phát đã tắt");
            self.browser = None;
            self.st = if self.now.is_some() { 2 } else { -1 };
            self.redraw();
        } else {
            self.follow();
            self.check_picture();
            self.check_sound();
        }
        for b in [&mut self.browser, &mut self.web_view].into_iter().flatten() {
            b.only_pane();
        }
        self.check_find();
    }

    /// Bấm phát 15 giây mà trình phát vẫn đứng im thì mở lại nó một lần; vẫn không được thì nói cho người dùng biết.
    fn check_sound(&mut self) {
        let Some(at) = self.waiting else { return };
        if (unsafe { GetTickCount64() }) < at + 15_000 {
            return;
        }
        log(&format!("Bấm phát 15 giây chưa có nhạc, trạng thái {}, đã thử mở lại: {}", self.heard, self.retried));
        self.waiting = None;
        // 3 là đang tải: mạng chậm, mở lại chỉ lâu thêm.
        if self.retried || self.heard == 3 {
            self.err = Some("YouTube chưa phát được bài này. Kiểm tra mạng, bấm phát lại hoặc chọn bài khác.".into());
            return self.redraw();
        }
        let (Some(it), at) = (self.now.clone(), self.t) else { return };
        if let Some(b) = self.browser.take() {
            b.close(1000);
        }
        self.play(it);
        self.retried = true;
        self.resume_at(at);
    }

    /// Mở lại trình phát thì nghe tiếp đúng chỗ cũ.
    fn resume_at(&mut self, at: u32) {
        self.t = at;
        if let (Some(r), Some(n)) = (&self.remote, &self.now) {
            r.load(&n.id, at, self.store.volume);
        }
    }

    /// Trang kết quả mở mãi không xong thì báo; chọn bài xong mà để đó 5 phút thì đóng cho nhẹ máy.
    fn check_find(&mut self) {
        let now = unsafe { GetTickCount64() };
        if self.picked.is_some_and(|p| now > p + 300_000) {
            self.close_find();
            return self.redraw();
        }
        let waiting = self.finding() && !self.need_brave && !self.web_view.as_ref().is_some_and(|w| w.pane.shown());
        if waiting && now > self.asked + 30_000 {
            log("Khung tìm kiếm không mở được sau 30 giây");
            self.close_find();
            self.msg = "Chưa mở được trang tìm kiếm của YouTube. Kiểm tra mạng rồi thử lại, hoặc dán link bài hát vào ô trên.".into();
            self.redraw();
        }
    }

    /// Đang phát mà khung hình trơn một màu là card màn hình không vẽ được: mở lại, không dùng card.
    fn check_picture(&mut self) {
        let (Some(n), Some(b), 1) = (self.blank, &self.browser, self.st) else { return };
        match b.pane.blank() {
            None => {}
            Some(Look::Black) if n < 10 => self.blank = Some(n + 1),
            Some(Look::Black) => {
                log("Đang phát nhưng khung phát đen phẳng");
                self.blank = None;
            }
            Some(Look::Picture) => {
                let [a, c] = b.pane.around();
                log(&format!("Khung phát đã lên hình; màu sát khung {a:06x} {c:06x}, đúng ra là 1b1818"));
                self.blank = None;
            }
            Some(Look::Flat) if n < 4 => self.blank = Some(n + 1),
            Some(Look::Flat) if self.store.soft => {
                log("Khung phát vẫn trơn dù đã tắt tăng tốc phần cứng");
                self.blank = None;
            }
            Some(Look::Flat) => {
                log("Khung phát trơn, mở lại không dùng tăng tốc phần cứng");
                self.store.soft = true;
                self.save_progress();
                let at = self.t;
                if let Some(b) = self.browser.take() {
                    b.close(1000);
                }
                if let Some(it) = self.now.clone() {
                    self.play(it);
                    self.resume_at(at);
                }
            }
        }
    }

    fn save_progress(&mut self) {
        if let Some(n) = &self.now {
            self.store.progress(n, self.d, self.t);
            self.store.save();
            self.saved_at = self.t;
        }
    }

    fn report(&mut self, r: Report) {
        if let Some(b) = &mut self.browser {
            let was = b.pane.shown();
            let want = b.pane.calibrate((r.iw, r.ih, r.dpr), &format!("{} {} hình/giây", r.vis, r.fps));
            let now = b.pane.shown();
            if want != self.boxed {
                let (w, h) = want.unwrap_or((0, 0));
                self.boxed = want;
                self.send(format!("{{\"w\":{w},\"h\":{h}}}"));
            }
            if now && !was {
                self.redraw();
            }
        }
        match r.ev.as_str() {
            "net" => self.err = Some("Không tải được YouTube, đang thử lại. Kiểm tra mạng Internet.".into()),
            "error" => {
                self.st = -1;
                self.waiting = None;
                log(&format!("YouTube báo lỗi {} ở bài {}", r.code, r.id));
                self.err = Some(match r.code {
                    101 | 150 => "YouTube không cho phát bài này trong app. Lý do hiện ở khung video phía trên; thường thì chọn bài khác là nghe được.".into(),
                    100 => "Video đã bị xoá hoặc để riêng tư.".into(),
                    c => format!("YouTube không phát được video này (mã {c})."),
                });
            }
            "open" | "size" => {}
            _ => {
                let Some(n) = &mut self.now else { return };
                if r.id != n.id || r.st < -1 {
                    return;
                }
                if !r.title.is_empty() {
                    n.title = r.title;
                }
                if !r.channel.is_empty() {
                    n.channel = r.channel;
                }
                let was = self.st;
                if self.heard != r.st {
                    log(&format!("Bài {}: trạng thái {} → {}, giây {}", r.id, self.heard, r.st, r.t));
                    self.heard = r.st;
                }
                if r.st == 1 {
                    self.waiting = None;
                }
                // Đang báo lỗi thì chỉ tin sự kiện đổi trạng thái thật, bỏ qua nhịp báo định kỳ.
                if self.err.is_some() && r.ev == "tick" {
                    return;
                }
                self.st = r.st;
                if r.st == 1 {
                    self.err = None;
                }
                if r.d > 0 {
                    self.d = r.d;
                    n.secs = r.d;
                }
                if r.st == 1 || r.st == 2 {
                    self.t = r.t;
                }
                if self.t.abs_diff(self.saved_at) >= 15 || (was == 1 && r.st == 2) {
                    self.save_progress();
                }
                if r.ev == "end" {
                    self.t = self.d;
                    self.save_progress();
                    // Hết bài thì phát bài kế trong danh sách; danh sách một bài thì lặp lại.
                    if self.queue.len() > 1 {
                        self.step(1);
                    } else {
                        self.t = 0;
                        self.send("{\"op\":\"seek\",\"t\":0}".into());
                        self.send("{\"op\":\"play\"}".into());
                    }
                }
            }
        }
        self.redraw();
    }

    // ---------- Vẽ ----------

    fn fit(&self, t: &str, size: i32, face: Face, w: i32) -> String {
        if self.te.width(t, size, face) <= w {
            return t.into();
        }
        let c: Vec<char> = t.chars().collect();
        let (mut a, mut b) = (0, c.len());
        while a < b {
            let m = (a + b).div_ceil(2);
            let s: String = c[..m].iter().collect::<String>() + "…";
            if self.te.width(&s, size, face) <= w { a = m } else { b = m - 1 }
        }
        c[..a].iter().collect::<String>().trim_end().trim_end_matches(',').to_string() + "…"
    }

    fn txt(&mut self, x: i32, y: i32, t: &str, size: f32, face: Face, c: Rgb) -> i32 {
        if t.is_empty() {
            return 0;
        }
        let m = self.te.render(t, self.px(size), face);
        self.cv.blend_mask(x, y, &m, c);
        m.w
    }

    /// Ngắt dòng theo từ, tối đa `max` dòng; dòng cuối thừa thì thêm dấu ba chấm.
    fn wrap(&self, t: &str, size: i32, face: Face, w: i32, max: usize) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        let mut line = String::new();
        let mut words = t.split(' ').peekable();
        while let Some(word) = words.next() {
            let n = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if line.is_empty() || self.te.width(&n, size, face) <= w {
                line = n;
                continue;
            }
            if out.len() + 1 == max {
                let rest: String = words.fold(n, |a, w| a + " " + w);
                out.push(self.fit(&rest, size, face, w));
                return out;
            }
            out.push(std::mem::replace(&mut line, word.into()));
        }
        out.push(self.fit(&line, size, face, w));
        out
    }

    fn para(&mut self, x: i32, mut y: i32, w: i32, t: &str, size: f32, c: Rgb) -> i32 {
        let f = self.px(size);
        let lh = self.te.line_height(f, Face::Text);
        for l in self.wrap(t, f, Face::Text, w, 12) {
            self.txt(x, y, &l, size, Face::Text, c);
            y += lh;
        }
        y
    }

    fn pill(&mut self, r: Rect, c: Rgb) {
        self.cv.fill_path(&round_rect(r, r.h() as f32 / 2.0), c, 255);
    }

    fn card(&mut self, r: Rect, rad: f32, c: Rgb) {
        self.cv.fill_path(&round_rect(r, rad * self.s), c, 255);
    }

    /// Nút viên thuốc; trả về x của nút kế tiếp.
    fn button(&mut self, x: i32, y: i32, t: &str, h: Hit, main: bool) -> i32 {
        let w = self.te.width(t, self.px(14.0), Face::Semi) + self.px(36.0);
        let r = Rect::size(x, y, w, self.px(40.0));
        let hot = self.hover == Some(h);
        self.pill(r, match (main, hot) { (true, false) => WHITE, (true, true) => SOFT, (false, false) => FIELD, (false, true) => TRACK });
        let lh = self.te.line_height(self.px(14.0), Face::Semi);
        self.txt(x + self.px(18.0), y + (r.h() - lh) / 2, t, 14.0, Face::Semi, if main { BG } else { WHITE });
        self.hits.push((r, h));
        x + w + self.px(8.0)
    }

    fn poly(&mut self, p: &[(f32, f32)], c: Rgb) {
        let mut b = PathBuilder::new();
        b.move_to(p[0].0, p[0].1);
        p[1..].iter().for_each(|q| b.line_to(q.0, q.1));
        b.close();
        if let Some(p) = b.finish() {
            self.cv.fill_path(&p, c, 255);
        }
    }

    fn heart(&mut self, cx: f32, cy: f32, on: bool, full: Rgb, line: Rgb) {
        let k = self.s * 0.78;
        let mut b = PathBuilder::new();
        let q = |x: f32, y: f32| (cx + x * k, cy + y * k);
        let c = |b: &mut PathBuilder, p: [(f32, f32); 3]| {
            let p = p.map(|p| q(p.0, p.1));
            b.cubic_to(p[0].0, p[0].1, p[1].0, p[1].1, p[2].0, p[2].1);
        };
        let s = q(0.0, 9.5);
        b.move_to(s.0, s.1);
        c(&mut b, [(-4.0, 6.0), (-10.5, 1.5), (-10.5, -3.5)]);
        c(&mut b, [(-10.5, -7.0), (-8.0, -9.0), (-5.3, -9.0)]);
        c(&mut b, [(-3.0, -9.0), (-1.0, -7.8), (0.0, -5.6)]);
        c(&mut b, [(1.0, -7.8), (3.0, -9.0), (5.3, -9.0)]);
        c(&mut b, [(8.0, -9.0), (10.5, -7.0), (10.5, -3.5)]);
        c(&mut b, [(10.5, 1.5), (4.0, 6.0), (0.0, 9.5)]);
        b.close();
        let Some(p) = b.finish() else { return };
        if on {
            self.cv.fill_path(&p, full, 255);
        } else {
            let st = tiny_skia::Stroke { width: 1.6 * self.s, ..Default::default() };
            self.cv.stroke_path(&p, line, &st, tiny_skia::BlendMode::SourceOver);
        }
    }

    fn cover(&mut self, seed: u32, r: Rect, rad: f32, clip: &Rect) {
        let k = (seed, r.w(), r.h());
        if self.covers.len() > 200 {
            self.covers.clear();
        }
        let c = self.covers.entry(k).or_insert_with(|| art::cover(seed, r.w(), r.h()));
        self.cv.blit_round(c, r.x0, r.y0, rad * self.s, clip);
    }

    /// Bài hiện ở cột phải: đang phát, hoặc bài gần nhất để nghe tiếp.
    fn front(&self) -> Option<Item> {
        self.now.clone().or_else(|| self.store.recent.first().cloned())
    }

    /// Màu nổi và ánh nền của một bài, lấy từ thumbnail nếu đã có.
    fn tone(&self, id: &str) -> (Rgb, Rgb) {
        match self.thumbs.get(id) {
            Some(Pic::Ok(t, _)) => (t.hot, t.glow),
            _ => (art::hot(art::seed(id)), art::glow(art::seed(id))),
        }
    }

    /// Tên tạm của link vừa dán, trước khi trình phát báo tên thật.
    fn untitled(&self) -> &'static str {
        if self.need_brave { "Bài từ link vừa dán" } else if self.err.is_some() { "Bài vừa chọn" } else { "Đang mở…" }
    }

    fn front_tone(&self) -> (Rgb, Rgb) {
        self.front().map_or((art::hot(MOODS[3].2), art::glow(MOODS[3].2)), |i| self.tone(&i.id))
    }

    fn got_thumb(&mut self, id: String, t: Option<Thumb>) {
        let now = unsafe { GetTickCount64() };
        self.thumbs.insert(id, t.map_or(Pic::Fail(now), |t| Pic::Ok(t, self.frame)));
        // Máy yếu: chỉ giữ khoảng 60 ảnh gần dùng nhất trong bộ nhớ, còn lại nằm trên đĩa.
        while self.thumbs.len() > 60 {
            let old = self.thumbs.iter().filter_map(|(k, v)| match v { Pic::Ok(_, f) => Some((*f, k)), Pic::Fail(_) => Some((0, k)), Pic::Wait => None }).min();
            let Some(k) = old.map(|o| o.1.clone()) else { break };
            self.thumbs.remove(&k);
        }
        self.redraw();
    }

    /// Thumbnail của bài; chưa tải xong thì tạm dùng bìa chuyển màu.
    fn picture(&mut self, id: &str, r: Rect, rad: f32, clip: &Rect) {
        let seed = art::seed(id);
        let k = (seed, r.w(), r.h());
        let retry = match self.thumbs.get_mut(id) {
            Some(Pic::Ok(t, used)) => {
                *used = self.frame;
                if self.pics.len() > 160 {
                    self.pics.clear();
                }
                let c = self.pics.entry(k).or_insert_with(|| thumbs::fill(&t.img, r.w(), r.h()));
                return self.cv.blit_round(c, r.x0, r.y0, rad * self.s, clip);
            }
            Some(Pic::Wait) => false,
            Some(Pic::Fail(at)) => (unsafe { GetTickCount64() }) > *at + 30_000,
            None => true,
        };
        if retry && self.want.send(id.to_string()).is_ok() {
            self.thumbs.insert(id.into(), Pic::Wait);
        }
        self.cover(seed, r, rad, clip);
    }

    fn paint(&mut self, dc: HDC) {
        let (w, h) = self.size();
        if w <= 0 || h <= 0 {
            return;
        }
        if (self.cv.w, self.cv.h) != (w, h) {
            self.cv = Canvas::new(w, h);
        }
        self.frame += 1;
        let k = (w, h, self.front_tone().1);
        if self.back_key != k {
            self.back = art::backdrop(w, h, k.2, BG, 460.0 * self.s);
            self.back_key = k;
        }
        self.hits.clear();
        self.cv.px.copy_from_slice(&self.back.px);
        // Danh sách vẽ trước, phần đầu và thanh phát vẽ đè lên để che hàng cuộn dở.
        if self.tab == 3 { self.draw_settings() } else if self.finding() { self.draw_web() } else { self.draw_list() }
        self.draw_head();
        self.draw_side();
        self.draw_dock();
        let bi = util::dib_header(w, h);
        unsafe { SetDIBitsToDevice(dc, 0, 0, w as u32, h as u32, 0, 0, 0, h as u32, self.cv.px.as_ptr() as _, &bi, DIB_RGB_COLORS) };
    }

    /// Trả lại nền ánh màu cho một vùng, để che phần danh sách cuộn lố.
    fn wipe(&mut self, r: Rect) {
        let r = r.intersect(&self.cv.bounds());
        self.cv.copy_from(&self.back, r);
    }

    // ---------- Nội dung chính ----------

    fn draw_head(&mut self) {
        let l = self.list();
        self.hits.iter_mut().for_each(|(r, _)| r.y0 = r.y0.max(l.y0));
        self.wipe(Rect::new(0, 0, l.x1, l.y0));
        self.wipe(Rect::new(0, l.y1, l.x1, self.size().1));
        let b = self.search_box();
        self.pill(b, FIELD);
        let s = self.s;
        let (cx, cy) = (b.x0 as f32 + 27.0 * s, (b.y0 + b.y1) as f32 / 2.0);
        if let Some(p) = PathBuilder::from_circle(cx - 1.5 * s, cy - 1.5 * s, 6.0 * s) {
            let st = tiny_skia::Stroke { width: 1.9 * s, ..Default::default() };
            self.cv.stroke_path(&p, MUTED, &st, tiny_skia::BlendMode::SourceOver);
        }
        self.poly(&[(cx + 2.1 * s, cy + 3.4 * s), (cx + 3.4 * s, cy + 2.1 * s), (cx + 8.2 * s, cy + 6.9 * s), (cx + 6.9 * s, cy + 8.2 * s)], MUTED);
        self.hits.push((Rect::size(b.x0, b.y0, self.px(48.0), b.h()), Hit::Search));

        let (mut x, y) = (self.main_x().0, self.px(88.0));
        for (i, t) in TABS.iter().enumerate() {
            let on = self.tab == i;
            let r = Rect::size(x, y, self.te.width(t, self.px(14.0), Face::Semi) + self.px(32.0), self.px(38.0));
            if on || self.hover == Some(Hit::Tab(i)) {
                self.pill(r, if on { WHITE } else { FIELD });
            }
            let lh = self.te.line_height(self.px(14.0), Face::Semi);
            self.txt(x + self.px(16.0), y + (r.h() - lh) / 2, t, 14.0, Face::Semi, if on { BG } else { SOFT });
            self.hits.push((r, Hit::Tab(i)));
            x += r.w() + self.px(4.0);
        }
        if self.tab != 0 {
            return;
        }
        if self.lengths() {
            let (mut x, y) = (self.main_x().0 + self.px(4.0), self.px(142.0));
            for (m, t) in LENGTHS {
                let on = self.store.min_minutes == m;
                let c = if on { self.front_tone().0 } else if self.hover == Some(Hit::Len(m)) { WHITE } else { MUTED };
                let tw = self.te.width(t, self.px(13.0), Face::Semi);
                self.txt(x, y, t, 13.0, Face::Semi, c);
                self.hits.push((Rect::size(x - self.px(8.0), y - self.px(6.0), tw + self.px(16.0), self.px(34.0)), Hit::Len(m)));
                x += tw + self.px(22.0);
            }
            return;
        }
        // Tìm trên trang YouTube: công tắc chỉ tìm bài dài, và nút quay lại của khung kết quả.
        let roomy = self.main_x().1 - x > self.px(200.0);
        let t = if roomy { "Chỉ bài dài" } else { "Bài dài" };
        let on = self.store.long;
        let tw = self.te.width(t, self.px(13.0), Face::Semi);
        let r = Rect::new(self.main_x().1 - tw - self.px(60.0), y, self.main_x().1, y + self.px(38.0));
        let lh = self.te.line_height(self.px(13.0), Face::Semi);
        let hot = self.hover == Some(Hit::Long);
        self.txt(r.x0 + self.px(8.0), y + (r.h() - lh) / 2, t, 13.0, Face::Semi, if on || hot { WHITE } else { MUTED });
        let k = Rect::size(r.x1 - self.px(38.0), y + self.px(9.0), self.px(36.0), self.px(20.0));
        let c = if on { self.front_tone().0 } else { TRACK };
        self.pill(k, c);
        let cx = if on { k.x1 - self.px(10.0) } else { k.x0 + self.px(10.0) };
        if let Some(p) = PathBuilder::from_circle(cx as f32, (k.y0 + k.y1) as f32 / 2.0, 7.0 * s) {
            self.cv.fill_path(&p, if on { BG } else { SOFT }, 255);
        }
        self.hits.push((r, Hit::Long));
        if self.finder.is_some() {
            let b = Rect::size(r.x0 - self.px(46.0), y, self.px(38.0), self.px(38.0));
            if self.hover == Some(Hit::Back) {
                self.pill(b, FIELD);
            }
            let (cx, cy) = ((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
            let mut p = PathBuilder::new();
            p.move_to(cx + 3.0 * s, cy - 6.0 * s);
            p.line_to(cx - 3.0 * s, cy);
            p.line_to(cx + 3.0 * s, cy + 6.0 * s);
            if let Some(p) = p.finish() {
                let st = tiny_skia::Stroke { width: 2.0 * s, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
                self.cv.stroke_path(&p, SOFT, &st, tiny_skia::BlendMode::SourceOver);
            }
            self.hits.push((b, Hit::Back));
        }
    }

    /// Chỗ đặt trang kết quả; phần này chỉ thấy được lúc trang còn đang mở.
    fn draw_web(&mut self) {
        self.max_scroll = 0;
        let r = self.web();
        self.card(r, 14.0, CARD);
        let t = if self.need_brave { "Cài Brave xong sẽ hiện kết quả ở đây" } else { "Đang mở kết quả trên YouTube…" };
        let (w, lh) = (self.te.width(t, self.px(16.0), Face::Semi), self.te.line_height(self.px(16.0), Face::Semi));
        self.txt((r.x0 + r.x1 - w) / 2, (r.y0 + r.y1 - lh) / 2, t, 16.0, Face::Semi, SOFT);
    }

    /// Một hàng bài hát; `small` là cỡ dùng ở cột phải.
    fn row(&mut self, r: Rect, it: &Item, h: Hit, clip: &Rect, small: bool) {
        let hot = self.tone(&it.id).0;
        let cur = self.now.as_ref().is_some_and(|n| n.id == it.id);
        let (a, ah) = if small { (self.px(71.0), self.px(40.0)) } else { (self.px(103.0), self.px(58.0)) };
        let p = self.px(8.0);
        self.picture(&it.id, Rect::size(r.x0 + p, r.y0 + (r.h() - ah) / 2, a, ah), if small { 7.0 } else { 8.0 }, clip);
        let x = r.x0 + p + a + self.px(if small { 12.0 } else { 16.0 });
        let dur = if it.secs > 0 { clock(it.secs) } else { "–".into() };
        let end = r.x1 - self.px(if small { 10.0 } else { 58.0 });
        let dw = self.te.width(&dur, self.px(13.0), Face::Text);
        let lh = self.te.line_height(self.px(13.0), Face::Text);
        if !small {
            self.txt(end - dw, r.y0 + (r.h() - lh) / 2, &dur, 13.0, Face::Text, MUTED);
        }
        let tw = end - x - if small { 0 } else { dw + self.px(20.0) };
        let (fs, ft) = if small { (13.0, 12.0) } else { (15.0, 13.0) };
        let (h1, h2) = (self.te.line_height(self.px(fs), Face::Semi), self.te.line_height(self.px(ft), Face::Text));
        let y = r.y0 + (r.h() - h1 - h2) / 2;
        let title = clean(&it.title);
        let title = self.fit(if title.is_empty() { &it.id } else { &title }, self.px(fs), Face::Semi, tw);
        self.txt(x, y, &title, fs, Face::Semi, if cur { hot } else { WHITE });
        let mut q = vec![];
        if small {
            q.push(dur);
        }
        q.push(clean(&it.channel));
        if it.pos > 0 {
            q.push(format!("nghe tiếp từ {}", clock(it.pos)));
        } else if it.views > 0 && !small {
            q.push(format!("{} lượt xem", views(it.views)));
        }
        q.retain(|s| !s.is_empty());
        let sub = self.fit(&q.join("  ·  "), self.px(ft), Face::Text, tw);
        self.txt(x, y + h1, &sub, ft, Face::Text, MUTED);
        self.hits.push((r, h));
    }

    fn draw_list(&mut self) {
        let l = self.list();
        let n = self.items().len();
        if n == 0 {
            return self.draw_empty(l);
        }
        let rh = self.row_h();
        self.max_scroll = (rh * n as i32 + self.px(12.0) - l.h()).max(0);
        self.scroll = self.scroll.min(self.max_scroll);
        for i in (self.scroll / rh) as usize..n {
            let y = l.y0 + rh * i as i32 - self.scroll;
            if y >= l.y1 {
                break;
            }
            let it = self.items()[i].clone();
            let r = Rect::new(l.x0 + self.px(10.0), y, l.x1 - self.px(10.0), y + rh);
            let cur = self.now.as_ref().is_some_and(|n| n.id == it.id);
            if cur || matches!(self.hover, Some(Hit::Row(k) | Hit::Fav(k)) if k == i) {
                self.card(Rect::new(r.x0, r.y0 + self.px(1.0), r.x1, r.y1 - self.px(1.0)), 12.0, if cur { FIELD } else { HOVER });
            }
            self.row(r, &it, Hit::Row(i), &l, false);
            let on = self.store.is_fav(&it.id);
            self.heart((r.x1 - self.px(26.0)) as f32, (y + rh / 2) as f32, on, WHITE, MUTED);
            self.hits.push((Rect::new(r.x1 - self.px(48.0), y, r.x1, y + rh), Hit::Fav(i)));
        }
        if self.max_scroll > 0 {
            let h = (l.h() as i64 * l.h() as i64 / (self.max_scroll + l.h()) as i64) as i32;
            let y = l.y0 + ((l.h() - h) as i64 * self.scroll as i64 / self.max_scroll as i64) as i32;
            self.pill_v(Rect::size(l.x1 - self.px(5.0), y, self.px(4.0), h), TRACK);
        }
    }

    fn pill_v(&mut self, r: Rect, c: Rgb) {
        self.cv.fill_path(&round_rect(r, r.w() as f32 / 2.0), c, 255);
    }

    fn draw_empty(&mut self, l: Rect) {
        self.max_scroll = 0;
        let (x, right) = self.main_x();
        let w = right - x;
        let y = l.y0 + self.px(10.0);
        if self.tab != 0 || self.searching {
            let (big, small) = match self.tab {
                0 => ("Đang tìm…", ""),
                1 => ("Chưa có bài yêu thích", "Bấm trái tim ở bài bất kỳ để lưu vào đây."),
                _ => ("Chưa nghe bài nào", "Bài đã mở sẽ hiện ở đây, kèm chỗ đang nghe dở."),
            };
            self.txt(x, y + self.px(8.0), big, 26.0, Face::Display, WHITE);
            self.para(x, y + self.px(52.0), w, small, 14.0, MUTED);
            return;
        }
        self.txt(x, y, util::greeting(), 30.0, Face::Display, WHITE);
        let t = if !self.msg.is_empty() {
            self.msg.clone()
        } else {
            "Hôm nay nghe gì? Gõ tên nhạc hoặc chọn nhanh bên dưới.".into()
        };
        let mut y = self.para(x, y + self.px(46.0), w, &t, 14.0, if self.msg.is_empty() { SOFT } else { WHITE }) + self.px(18.0);
        let g = self.px(12.0);
        let cw = (w - 2 * g) / 3;
        // Bài đã nghe hiện bằng ảnh lớn; bài đang phát đã có ở cột phải nên bỏ qua.
        let cur = self.now.as_ref().map(|n| n.id.clone()).unwrap_or_default();
        let again: Vec<(usize, Item)> = self.store.recent.iter().cloned().enumerate().filter(|i| i.1.id != cur).take(3).collect();
        let bottom = l.y1 - self.px(8.0);
        if !again.is_empty() {
            let th = cw * 9 / 16;
            let (h1, h2) = (self.te.line_height(self.px(14.0), Face::Semi), self.te.line_height(self.px(12.0), Face::Text));
            for (n, (i, it)) in again.iter().enumerate() {
                let r = Rect::size(x + n as i32 * (cw + g), y, cw, th);
                self.picture(&it.id, r, 12.0, &l);
                let on = self.hover == Some(Hit::Again(*i));
                if it.pos > 0 && it.secs > 0 {
                    // Vạch cho biết đã nghe tới đâu.
                    let b = Rect::new(r.x0 + self.px(10.0), r.y1 - self.px(12.0), r.x1 - self.px(10.0), r.y1 - self.px(8.0));
                    self.pill(b, [70, 70, 74]);
                    let m = (b.w() as f32 * it.pos as f32 / it.secs as f32) as i32;
                    self.pill(Rect { x1: b.x0 + m.clamp(b.h(), b.w()), ..b }, WHITE);
                }
                if on {
                    self.play_dot((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0, 22.0, false, WHITE);
                }
                let ty = r.y1 + self.px(9.0);
                let t = clean(&it.title);
                let t = self.fit(if t.is_empty() { &it.id } else { &t }, self.px(14.0), Face::Semi, cw);
                self.txt(r.x0, ty, &t, 14.0, Face::Semi, WHITE);
                let c = self.fit(&clean(&it.channel), self.px(12.0), Face::Text, cw);
                self.txt(r.x0, ty + h1, &c, 12.0, Face::Text, MUTED);
                self.hits.push((Rect { y1: ty + h1 + h2, ..r }, Hit::Again(*i)));
            }
            y += th + self.px(9.0) + h1 + h2 + self.px(18.0);
        }
        // Đủ chỗ thì hai hàng ba ô, chật thì dồn một hàng sáu ô.
        let left = bottom - y;
        let cols = if left >= 2 * self.px(42.0) + g { 3 } else { 6 };
        let rows = 6 / cols;
        let cw = (w - (cols - 1) * g) / cols;
        let ch = ((left - (rows - 1) * g) / rows).min(self.px(172.0));
        if ch < self.px(36.0) {
            return;
        }
        let big = cols == 3 && ch >= self.px(100.0);
        let (fs, face) = if big { (20.0, Face::Display) } else if cols == 3 { (16.0, Face::Semi) } else { (13.0, Face::Semi) };
        for (i, (name, _, seed)) in MOODS.iter().enumerate() {
            let i = i as i32;
            let r = Rect::size(x + (i % cols) * (cw + g), y + (i / cols) * (ch + g), cw, ch);
            self.cover(*seed, r, if big { 16.0 } else { 12.0 }, &l);
            let lh = self.te.line_height(self.px(fs), face);
            let (px, py) = if big { (self.px(16.0), ch - lh - self.px(12.0)) } else { (self.px(if cols == 3 { 16.0 } else { 10.0 }), (ch - lh) / 2) };
            self.txt(r.x0 + px, r.y0 + py, name, fs, face, WHITE);
            if self.hover == Some(Hit::Mood(i as usize)) && cols == 3 {
                let m = self.px(if big { 32.0 } else { 28.0 }).min(ch / 2);
                self.play_dot((r.x1 - m) as f32, (r.y1 - m) as f32, if big { 19.0 } else { 15.0 }, false, WHITE);
            }
            self.hits.push((r, Hit::Mood(i as usize)));
        }
    }

    fn draw_settings(&mut self) {
        self.max_scroll = 0;
        let l = self.list();
        let (x, right) = self.main_x();
        let w = right - x;
        let y = l.y0 + self.px(6.0);
        self.txt(x, y, "Khoá YouTube, không bắt buộc", 22.0, Face::Display, WHITE);
        let mut y = y + self.px(40.0);
        for t in KEY_HELP {
            y = self.para(x, y, w, t, 14.0, SOFT) + self.px(4.0);
        }
        let b = self.key_box();
        self.pill(b, FIELD);
        let bx = self.button(b.x1 + self.px(8.0), b.y0 + self.px(2.0), "Lưu", Hit::SaveKey, true);
        self.button(bx, b.y0 + self.px(2.0), "Lấy khoá", Hit::GetKey, false);
        let y = b.y1 + self.px(28.0);
        self.txt(x, y, "Trình phát", 22.0, Face::Display, WHITE);
        let t = if self.brave.is_some() { "Đã tìm thấy Brave trên máy này." } else { "Máy này chưa có Brave. Bấm Cài Brave ở khung bên phải." };
        self.para(x, y + self.px(38.0), w, t, 14.0, SOFT);
    }

    // ---------- Cột phải: đang phát và bài kế ----------

    fn draw_side(&mut self) {
        let s = self.side();
        let v = self.video();
        // Chưa có gì để phát thì thẻ chỉ cao vừa nội dung.
        let more = if self.now.is_some() { self.queue.len() } else { self.store.recent.len() } > 1;
        let foot = if self.need_brave || self.front().is_some() && (more || self.err.is_some()) { s.y1 } else { v.y1 + self.px(118.0) };
        self.card(Rect { y1: foot, ..s }, 18.0, CARD);
        // Trình phát đã phủ lên thì lót đen, kẻo màu thumbnail lộ ra ở bốn góc bo.
        let covered = self.browser.as_ref().is_some_and(|b| b.pane.shown());
        match self.front() {
            Some(_) if covered => self.card(v, 12.0, [0, 0, 0]),
            Some(i) => self.picture(&i.id, v, 12.0, &s),
            None => self.cover(MOODS[3].2, v, 12.0, &s),
        }
        let (x, right) = (s.x0 + self.px(18.0), s.x1 - self.px(18.0));
        let w = right - x;
        let mut y = v.y1 + self.px(16.0);
        let Some(it) = self.front() else {
            self.txt(x, y, "Chưa phát bài nào", 20.0, Face::Display, WHITE);
            if self.need_brave {
                return self.draw_brave(x, y + self.px(34.0), w);
            }
            self.para(x, y + self.px(34.0), w, "Chọn một mix, nhạc sẽ phát ngay tại khung này.", 14.0, MUTED);
            return;
        };
        let title = clean(&it.title);
        let title = if title.is_empty() || title == it.id { self.untitled().to_string() } else { title };
        let lh = self.te.line_height(self.px(19.0), Face::Display);
        for l in self.wrap(&title, self.px(19.0), Face::Display, w, 2) {
            self.txt(x, y, &l, 19.0, Face::Display, WHITE);
            y += lh;
        }
        y += self.px(2.0);
        if self.need_brave {
            return self.draw_brave(x, y, w);
        }
        if let Some(e) = self.err.clone() {
            y = self.para(x, y, w, &e, 13.0, [255, 170, 160]) + self.px(10.0);
        } else {
            let ch = self.fit(&clean(&it.channel), self.px(14.0), Face::Text, w);
            self.txt(x, y, &ch, 14.0, Face::Text, MUTED);
            y += self.px(24.0);
        }
        // Bài kế trong danh sách đang nghe, hiện vừa đủ chỗ trống.
        let q = if self.now.is_some() { &self.queue } else { &self.store.recent };
        let at = q.iter().position(|i| i.id == it.id).unwrap_or(0);
        let next: Vec<(usize, Item)> = (1..q.len()).map(|d| (at + d) % q.len()).map(|i| (i, q[i].clone())).collect();
        y += self.px(16.0);
        let rh = self.px(54.0);
        let fit = ((s.y1 - self.px(10.0) - y - self.px(28.0)) / rh).max(0) as usize;
        if next.is_empty() || fit == 0 {
            return;
        }
        self.txt(x, y, "Tiếp theo", 14.0, Face::Semi, SOFT);
        y += self.px(28.0);
        for (i, it) in next.into_iter().take(fit) {
            let r = Rect::size(s.x0 + self.px(10.0), y, s.w() - self.px(20.0), rh);
            if self.hover == Some(Hit::Queue(i)) {
                self.card(r, 10.0, HOVER);
            }
            self.row(r, &it, Hit::Queue(i), &s, true);
            y += rh;
        }
    }

    // ---------- Thanh phát ----------

    fn play_dot(&mut self, cx: f32, cy: f32, r: f32, playing: bool, c: Rgb) {
        let s = self.s;
        if let Some(p) = PathBuilder::from_circle(cx, cy, r * s) {
            self.cv.fill_path(&p, c, 255);
        }
        let k = r / 22.0 * s;
        if playing {
            for d in [-4.6, 4.6] {
                let (x, w) = (cx + d * k, 2.3 * k);
                let p = gfx::round_rect_f(x - w, cy - 7.5 * k, x + w, cy + 7.5 * k, 1.2 * k);
                self.cv.fill_path(&p, BG, 255);
            }
        } else {
            self.poly(&[(cx - 5.2 * k, cy - 8.5 * k), (cx + 9.2 * k, cy), (cx - 5.2 * k, cy + 8.5 * k)], BG);
        }
    }

    fn slider(&mut self, r: Rect, f: f32, h: Hit, c: Rgb) {
        let on = self.hover == Some(h) || self.drag == Some(h);
        let y = (r.y0 + r.y1) / 2;
        let t = self.px(if on { 6.0 } else { 4.0 });
        let bar = |x1: i32| Rect::new(r.x0, y - t / 2, x1, y - t / 2 + t);
        self.pill(bar(r.x1), TRACK);
        let x = r.x0 + (r.w() as f32 * f.clamp(0.0, 1.0)) as i32;
        if x - r.x0 >= t {
            self.pill(bar(x), c);
        }
        if on {
            if let Some(p) = PathBuilder::from_circle(x as f32, y as f32, 7.0 * self.s) {
                self.cv.fill_path(&p, WHITE, 255);
            }
        }
        self.hits.push((r, h));
    }

    fn draw_dock(&mut self) {
        let d = self.dock();
        self.card(d, 18.0, CARD);
        let s = self.s;
        let it = self.front();
        let hot = self.front_tone().0;
        let (cw, mid) = ((d.w() as f32 * 0.38) as i32, (d.x0 + d.x1) / 2);
        let (l, r) = (mid - cw / 2, mid + cw / 2);
        // Trái: bìa, tên bài, trái tim.
        if let Some(it) = &it {
            let (a, ah) = (self.px(100.0), self.px(56.0));
            self.picture(&it.id, Rect::size(d.x0 + self.px(16.0), d.y0 + (d.h() - ah) / 2, a, ah), 9.0, &d);
            let x = d.x0 + self.px(130.0);
            let w = l - self.px(52.0) - x;
            let title = clean(&it.title);
            let title = self.fit(if title == it.id { self.untitled() } else { &title }, self.px(14.0), Face::Semi, w);
            self.txt(x, d.y0 + self.px(24.0), &title, 14.0, Face::Semi, WHITE);
            let ch = self.fit(&clean(&it.channel), self.px(12.0), Face::Text, w);
            self.txt(x, d.y0 + self.px(45.0), &ch, 12.0, Face::Text, MUTED);
            let on = self.store.is_fav(&it.id);
            self.heart((l - self.px(28.0)) as f32, (d.y0 + d.y1) as f32 / 2.0, on, WHITE, MUTED);
            self.hits.push((Rect::new(l - self.px(48.0), d.y0, l - self.px(8.0), d.y1), Hit::FavNow));
        }
        // Giữa: nút và thanh tua.
        let cy = d.y0 as f32 + 32.0 * s;
        let cx = mid as f32;
        let on = self.hover == Some(Hit::Play);
        self.play_dot(cx, cy, if on { 23.0 } else { 22.0 }, self.st == 1 || self.st == 3, if it.is_some() { WHITE } else { TRACK });
        self.hits.push((Rect::size(mid - self.px(24.0), d.y0 + self.px(8.0), self.px(48.0), self.px(48.0)), Hit::Play));
        for (h, dir) in [(Hit::Prev, -1.0f32), (Hit::Next, 1.0)] {
            let x = cx + dir * 54.0 * s;
            let c = if self.hover == Some(h) { WHITE } else { SOFT };
            self.poly(&[(x - 6.0 * s * dir, cy - 7.5 * s), (x + 5.0 * s * dir, cy), (x - 6.0 * s * dir, cy + 7.5 * s)], c);
            let b = x + 6.6 * s * dir;
            self.poly(&[(b - 1.2 * s, cy - 7.5 * s), (b + 1.2 * s, cy - 7.5 * s), (b + 1.2 * s, cy + 7.5 * s), (b - 1.2 * s, cy + 7.5 * s)], c);
            self.hits.push((Rect::size(x as i32 - self.px(20.0), d.y0 + self.px(12.0), self.px(40.0), self.px(40.0)), h));
        }
        let (pos, dur) = match &it {
            _ if self.now.is_some() => (self.t, self.d),
            Some(i) => (i.pos, i.secs),
            None => (0, 0),
        };
        let pos = if self.drag == Some(Hit::Seek) { self.seek_at } else { pos };
        let y = d.y0 + self.px(58.0);
        let tw = self.px(56.0);
        let (a, b) = (clock(pos), clock(dur));
        let aw = self.te.width(&a, self.px(12.0), Face::Text);
        self.txt(l + tw - self.px(12.0) - aw, y + self.px(1.0), &a, 12.0, Face::Text, MUTED);
        self.txt(r - tw + self.px(12.0), y + self.px(1.0), &b, 12.0, Face::Text, MUTED);
        self.slider(Rect::new(l + tw, y, r - tw, y + self.px(20.0)), if dur > 0 { pos as f32 / dur as f32 } else { 0.0 }, Hit::Seek, hot);
        if self.now.is_none() || dur == 0 {
            self.hits.pop();
        }
        // Phải: âm lượng.
        let vx = d.x1 - self.px(148.0);
        let my = (d.y0 + d.y1) as f32 / 2.0;
        let ix = vx as f32 - 24.0 * s;
        self.poly(&[(ix - 8.0 * s, my - 3.0 * s), (ix - 4.5 * s, my - 3.0 * s), (ix + 0.5 * s, my - 7.5 * s), (ix + 0.5 * s, my + 7.5 * s), (ix - 4.5 * s, my + 3.0 * s), (ix - 8.0 * s, my + 3.0 * s)], SOFT);
        let v = self.store.volume;
        for (k, on) in [(4.0f32, v > 0), (8.0, v > 50)] {
            if on {
                let mut p = PathBuilder::new();
                p.move_to(ix + 3.0 * s + (k - 4.0) * 0.4 * s, my - k * s);
                p.quad_to(ix + (3.0 + k) * s, my, ix + 3.0 * s + (k - 4.0) * 0.4 * s, my + k * s);
                if let Some(p) = p.finish() {
                    let st = tiny_skia::Stroke { width: 1.7 * s, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
                    self.cv.stroke_path(&p, SOFT, &st, tiny_skia::BlendMode::SourceOver);
                }
            }
        }
        self.slider(Rect::new(vx, my as i32 - self.px(12.0), d.x1 - self.px(24.0), my as i32 + self.px(12.0)), v as f32 / 100.0, Hit::Volume, WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ten_bai_va_luot_xem() {
        assert_eq!(clean("🎵 Nhạc Trữ Tình ❤️  Hay Nhất ✅ 2026"), "Nhạc Trữ Tình Hay Nhất 2026");
        assert_eq!([views(950), views(12_345), views(3_210_000)], ["950", "12 N", "3,2 Tr"]);
    }
}
