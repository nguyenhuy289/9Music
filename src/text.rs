//! Dựng chữ bằng GDI với font kèm trong exe: Be Vietnam Pro.
use crate::gfx::Mask;
use crate::util::wide;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::rc::Rc;
use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Face {
    Text,
    Semi,
    Display,
    /// Font hệ thống, cho tên bài có chữ Hàn, Trung, Nhật…
    Other,
}

/// Font kèm theo chỉ có chữ Latin và tiếng Việt.
fn pick(s: &str, f: Face) -> Face {
    let ok = |c: char| matches!(c as u32, 0..=0x24F | 0x300..=0x323 | 0x1EA0..=0x1EF9 | 0x2010..=0x2026 | 0x20AB | 0x20AC | 0x2122 | 0x2212);
    if s.chars().all(ok) { f } else { Face::Other }
}

/// Nạp font từ trong file exe, chỉ app này dùng được.
pub fn load_fonts() {
    for f in [&include_bytes!("../assets/fonts/bold.ttf")[..], include_bytes!("../assets/fonts/text.ttf"), include_bytes!("../assets/fonts/semi.ttf")] {
        let mut n = 0;
        unsafe { AddFontMemResourceEx(f.as_ptr() as _, f.len() as u32, null_mut(), &mut n) };
    }
}

#[derive(Default)]
struct Cache {
    fonts: HashMap<(i32, Face), (HFONT, i32)>,
    masks: HashMap<(String, i32, Face), Rc<Mask>>,
}

pub struct TextEngine {
    dc: HDC,
    c: RefCell<Cache>,
}

fn w16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

impl TextEngine {
    pub fn new() -> Self {
        TextEngine { dc: unsafe { CreateCompatibleDC(null_mut()) }, c: RefCell::default() }
    }

    fn select(&self, size: i32, face: Face) -> i32 {
        let mut c = self.c.borrow_mut();
        let dc = self.dc;
        let (f, lh) = *c.fonts.entry((size, face)).or_insert_with(|| unsafe {
            let (name, weight) = match face {
                Face::Text => ("NineMusic Text", 400),
                Face::Semi => ("NineMusic Semi", 400),
                Face::Display => ("NineMusic Bold", 400),
                Face::Other => ("Segoe UI", 600),
            };
            let face = wide(name);
            let f = CreateFontW(
                -size.max(6), 0, 0, 0, weight, 0, 0, 0,
                DEFAULT_CHARSET as _, OUT_DEFAULT_PRECIS as _, CLIP_DEFAULT_PRECIS as _,
                ANTIALIASED_QUALITY as _, 0, face.as_ptr(),
            );
            SelectObject(dc, f as _);
            let mut tm: TEXTMETRICW = std::mem::zeroed();
            GetTextMetricsW(dc, &mut tm);
            (f, tm.tmHeight)
        });
        unsafe {
            SelectObject(dc, f as _);
            // Chữ lớn khít lại một chút cho gọn.
            SetTextCharacterExtra(dc, if face == Face::Display && size >= 20 { -(size / 45).max(0) } else { 0 });
        }
        lh
    }

    pub fn line_height(&self, size: i32, face: Face) -> i32 {
        self.select(size, face)
    }

    pub fn width(&self, s: &str, size: i32, face: Face) -> i32 {
        if s.is_empty() {
            return 0;
        }
        self.select(size, pick(s, face));
        let t = w16(s);
        let mut sz = SIZE { cx: 0, cy: 0 };
        unsafe { GetTextExtentPoint32W(self.dc, t.as_ptr(), t.len() as i32, &mut sz) };
        sz.cx
    }

    pub fn render(&self, s: &str, size: i32, face: Face) -> Rc<Mask> {
        let face = pick(s, face);
        let key = (s.to_string(), size, face);
        if let Some(m) = self.c.borrow().masks.get(&key) {
            return m.clone();
        }
        let h = self.select(size, face).max(1);
        let w = (self.width(s, size, face) + size / 4 + 2).max(1);
        let t = w16(s);
        let mut a = vec![0u8; (w * h) as usize];
        unsafe {
            let bi = crate::util::dib_header(w, h);
            let mut bits = null_mut();
            let bmp = CreateDIBSection(self.dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if !bmp.is_null() {
                let old = SelectObject(self.dc, bmp as _);
                std::ptr::write_bytes(bits as *mut u32, 0, (w * h) as usize);
                SetBkMode(self.dc, TRANSPARENT as _);
                SetTextColor(self.dc, 0x00FF_FFFF);
                ExtTextOutW(self.dc, 0, 0, 0, null(), t.as_ptr(), t.len() as u32, null());
                GdiFlush();
                let src = std::slice::from_raw_parts(bits as *const u32, (w * h) as usize);
                for (d, s) in a.iter_mut().zip(src) {
                    *d = (s >> 8) as u8;
                }
                SelectObject(self.dc, old);
                DeleteObject(bmp as _);
            }
        }
        // Khung viết tràn sang phải (nghiêng, dấu) vẫn nằm trong ảnh nhờ phần đệm ở trên;
        // phần đệm trong suốt nên không ảnh hưởng canh giữa đáng kể, nhưng vẫn cắt cho chuẩn.
        let used = (0..w).rev().find(|&x| (0..h).any(|y| a[(y * w + x) as usize] != 0)).map_or(1, |x| x + 1);
        let mut t = Vec::with_capacity((used * h) as usize);
        for y in 0..h {
            t.extend_from_slice(&a[(y * w) as usize..(y * w + used) as usize]);
        }
        let m = Rc::new(Mask { w: used, h, a: t });
        let mut c = self.c.borrow_mut();
        if c.masks.len() > 300 {
            c.masks.clear();
        }
        c.masks.insert(key, m.clone());
        m
    }
}

impl Drop for TextEngine {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            for (f, _) in self.c.borrow().fonts.values() {
                DeleteObject(*f as _);
            }
        }
    }
}
