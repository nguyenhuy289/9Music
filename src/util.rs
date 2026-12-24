use std::ptr::null;
use windows_sys::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, BI_RGB};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Header ảnh 32 bit, dòng trên cùng nằm trước.
pub fn dib_header(w: i32, h: i32) -> BITMAPINFO {
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB as _,
        ..unsafe { std::mem::zeroed() }
    };
    bi
}

/// Nhật ký ngắn trong %APPDATA%\9Music\nhatky.txt để tìm nguyên nhân khi trình phát trục trặc.
pub fn log(s: &str) {
    use std::io::Write;
    let p = crate::store::dir().join("nhatky.txt");
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > 200_000) {
        let _ = std::fs::remove_file(&p);
    }
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{:04}-{:02}-{:02} {:02}:{:02}:{:02}  {s}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    }
}

pub fn open_url(u: &str) {
    unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(u).as_ptr(), null(), null(), SW_SHOWNORMAL) };
}

/// 3:12:40 hoặc 4:05
pub fn clock(s: u32) -> String {
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

pub fn greeting() -> &'static str {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    match t.wHour {
        4..=10 => "Chào buổi sáng",
        11..=13 => "Chào buổi trưa",
        14..=17 => "Chào buổi chiều",
        _ => "Chào buổi tối",
    }
}
