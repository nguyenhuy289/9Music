//! Ảnh thumbnail của YouTube: tải ở luồng nền, giữ trên đĩa để lần sau hiện ngay.
use crate::api;
use crate::gfx::{Canvas, Rgb};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

pub struct Thumb {
    pub img: Canvas,
    /// Màu nổi bật của ảnh, đã làm sáng để đọc được trên nền tối.
    pub hot: Rgb,
    /// Ánh màu hắt lên nền cửa sổ.
    pub glow: Rgb,
}

fn dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("9Music").join("Anh")
}

/// Trả về kênh nhận mã video; `done` được gọi ở luồng nền khi có kết quả.
pub fn start(done: impl Fn(String, Option<Thumb>) + Send + Sync + 'static) -> Sender<String> {
    let (tx, rx) = channel::<String>();
    let (rx, done) = (Arc::new(Mutex::new(rx)), Arc::new(done));
    let _ = std::fs::create_dir_all(dir());
    for _ in 0..4 {
        let (rx, done) = (rx.clone(), done.clone());
        std::thread::spawn(move || loop {
            let id = match rx.lock().map(|r| r.recv()) {
                Ok(Ok(id)) => id,
                _ => return,
            };
            let t = load(&id);
            done(id, t);
        });
    }
    std::thread::spawn(prune);
    tx
}

fn load(id: &str) -> Option<Thumb> {
    // Mã đã được kiểm tra chỉ gồm chữ, số, - và _ nên dùng làm tên file an toàn.
    if !api::valid(id) {
        return None;
    }
    let p = dir().join(format!("{id}.jpg"));
    if let Some(t) = std::fs::read(&p).ok().and_then(|b| decode(&b)) {
        return Some(t);
    }
    let (code, b) = api::get("i.ytimg.com", &format!("/vi/{id}/mqdefault.jpg"), "").ok()?;
    let t = decode(&b).filter(|_| code == 200)?;
    let _ = std::fs::write(p, &b);
    Some(t)
}

/// Giữ khoảng 600 ảnh gần nhất (chừng 10 MB).
fn prune() {
    let Ok(d) = std::fs::read_dir(dir()) else { return };
    let mut l: Vec<_> = d.flatten().filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    l.sort();
    let n = l.len().saturating_sub(600);
    l.into_iter().take(n).for_each(|f| drop(std::fs::remove_file(f.1)));
}

fn decode(b: &[u8]) -> Option<Thumb> {
    use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    let o = DecoderOptions::default().set_max_width(2000).set_max_height(2000).jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(b), o);
    let v = d.decode().ok()?;
    let (w, h) = d.dimensions()?;
    if v.len() < w * h * 3 || w < 2 || h < 2 {
        return None;
    }
    let px = v.chunks_exact(3).map(|c| 0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
    let img = Canvas { w: w as i32, h: h as i32, px };
    let c = vivid(&img);
    Some(Thumb { img, hot: bright(c), glow: c })
}

/// Trung bình màu, ưu tiên điểm ảnh rực và không quá tối.
fn vivid(img: &Canvas) -> Rgb {
    let mut s = [0f64; 4];
    for p in img.px.iter().step_by(7) {
        let c = [(p >> 16 & 255) as f64, (p >> 8 & 255) as f64, (p & 255) as f64];
        let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        let k = ((hi - lo) / 255.0).powi(2) * (hi / 255.0) + 0.002;
        (0..3).for_each(|i| s[i] += c[i] * k);
        s[3] += k;
    }
    std::array::from_fn(|i| (s[i] / s[3]) as u8)
}

fn bright(c: Rgb) -> Rgb {
    let lum = |c: Rgb| c[0] as f32 * 0.3 + c[1] as f32 * 0.59 + c[2] as f32 * 0.11;
    let hi = c[0].max(c[1]).max(c[2]).max(1) as f32;
    let mut o: Rgb = c.map(|v| (v as f32 * 245.0 / hi) as u8);
    for _ in 0..12 {
        if lum(o) >= 158.0 {
            break;
        }
        o = crate::art::mix(o, [255; 3], 0.12);
    }
    o
}

/// Cắt giữa cho vừa khung rồi thu phóng bằng trung bình vùng.
pub fn fill(src: &Canvas, w: i32, h: i32) -> Canvas {
    let (sw, sh) = (src.w as f32, src.h as f32);
    let k = (sw / w as f32).min(sh / h as f32);
    let (ox, oy) = ((sw - w as f32 * k) / 2.0, (sh - h as f32 * k) / 2.0);
    let mut out = Canvas::new(w, h);
    // Lấy 3x3 mẫu nội suy cho mỗi điểm: đủ mịn cho ảnh nhỏ và rất nhanh.
    let at = |x: f32, y: f32, o: &mut [f32; 3]| {
        let (x, y) = ((x - 0.5).clamp(0.0, sw - 1.001), (y - 0.5).clamp(0.0, sh - 1.001));
        let (x0, y0) = (x as i32, y as i32);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        for (dx, dy, f) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
            let p = src.get(x0 + dx, y0 + dy);
            o[0] += (p >> 16 & 255) as f32 * f;
            o[1] += (p >> 8 & 255) as f32 * f;
            o[2] += (p & 255) as f32 * f;
        }
    };
    for y in 0..h {
        for x in 0..w {
            let mut c = [0f32; 3];
            for j in 0..3 {
                for i in 0..3 {
                    at(ox + (x as f32 + (i as f32 + 0.5) / 3.0) * k, oy + (y as f32 + (j as f32 + 0.5) / 3.0) * k, &mut c);
                }
            }
            let v = c.map(|v| (v / 9.0 + 0.5) as u32);
            out.px[(y * w + x) as usize] = 0xFF00_0000 | v[0] << 16 | v[1] << 8 | v[2];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cat_giua_va_mau_noi() {
        let mut c = Canvas::new(32, 18);
        c.px.iter_mut().for_each(|p| *p = 0xFF20_2020);
        for y in 0..18 {
            for x in 12..20 {
                c.px[(y * 32 + x) as usize] = 0xFFE0_1010;
            }
        }
        let o = fill(&c, 8, 8);
        assert!((o.get(4, 4) >> 16 & 255) > 200, "giữa ảnh phải là vùng đỏ");
        let v = vivid(&c);
        assert!(v[0] > 180 && v[1] < 60, "{v:?}");
        assert!(bright([10, 10, 60])[2] > 200);
        assert_eq!(fill(&c, 64, 36).px.len(), 64 * 36);
    }
}
