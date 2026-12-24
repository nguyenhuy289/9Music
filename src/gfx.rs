//! Hình chữ nhật, vùng ảnh và các phép vẽ cơ bản. Điểm ảnh lưu dạng 0xAARRGGBB (BGRA trong bộ nhớ).
#![allow(dead_code)]
use tiny_skia::{BlendMode, FillRule, Paint, Path, PixmapMut, Stroke, Transform};

pub type Rgb = [u8; 3];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub const EMPTY: Rect = Rect { x0: 0, y0: 0, x1: 0, y1: 0 };
    pub fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Rect { x0, y0, x1, y1 }
    }
    pub fn size(x: i32, y: i32, w: i32, h: i32) -> Self {
        Rect { x0: x, y0: y, x1: x + w, y1: y + h }
    }
    /// Chuẩn hoá từ hai góc bất kỳ, tính cả điểm cuối.
    pub fn corners(a: (i32, i32), b: (i32, i32)) -> Self {
        Rect { x0: a.0.min(b.0), y0: a.1.min(b.1), x1: a.0.max(b.0) + 1, y1: a.1.max(b.1) + 1 }
    }
    pub fn w(&self) -> i32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> i32 {
        self.y1 - self.y0
    }
    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    pub fn contains(&self, p: (i32, i32)) -> bool {
        p.0 >= self.x0 && p.0 < self.x1 && p.1 >= self.y0 && p.1 < self.y1
    }
    pub fn inflate(&self, d: i32) -> Rect {
        if self.is_empty() {
            return *self;
        }
        Rect { x0: self.x0 - d, y0: self.y0 - d, x1: self.x1 + d, y1: self.y1 + d }
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let r = Rect {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        };
        if r.is_empty() {
            Rect::EMPTY
        } else {
            r
        }
    }
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        Rect {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }
    pub fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect { x0: self.x0 + dx, y0: self.y0 + dy, x1: self.x1 + dx, y1: self.y1 + dy }
    }
    /// Dời (không đổi kích thước) để nằm trong `area`.
    pub fn clamp_into(&self, area: &Rect) -> Rect {
        // Nếu to hơn `area` thì ưu tiên giữ mép trái/trên.
        let dx = self.x0.min(area.x1 - self.w()).max(area.x0) - self.x0;
        let dy = self.y0.min(area.y1 - self.h()).max(area.y0) - self.y0;
        self.offset(dx, dy)
    }
}

/// Mặt nạ độ phủ của một dòng chữ.
pub struct Mask {
    pub w: i32,
    pub h: i32,
    pub a: Vec<u8>,
}

#[derive(Clone)]
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Self {
        Canvas { w, h, px: vec![0xFF00_0000; (w * h) as usize] }
    }
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }
    pub fn get(&self, x: i32, y: i32) -> u32 {
        self.px[(y * self.w + x) as usize]
    }
    fn row(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u32] {
        let o = y * self.w;
        &mut self.px[(o + x0) as usize..(o + x1) as usize]
    }
    pub fn copy_from(&mut self, src: &Canvas, r: Rect) {
        let r = r.intersect(&self.bounds());
        for y in r.y0..r.y1 {
            let a = (y * self.w + r.x0) as usize;
            let b = a + r.w() as usize;
            self.px[a..b].copy_from_slice(&src.px[a..b]);
        }
    }
    /// Dán ảnh khác vào vị trí (x, y).
    pub fn blit(&mut self, src: &Canvas, x: i32, y: i32, clip: &Rect) {
        let r = Rect::size(x, y, src.w, src.h).intersect(&self.bounds()).intersect(clip);
        for yy in r.y0..r.y1 {
            let s = ((yy - y) * src.w + (r.x0 - x)) as usize;
            let n = r.w() as usize;
            self.row(yy, r.x0, r.x1).copy_from_slice(&src.px[s..s + n]);
        }
    }
    /// Dán ảnh bo góc, mép mịn.
    pub fn blit_round(&mut self, src: &Canvas, x: i32, y: i32, rad: f32, clip: &Rect) {
        let r = Rect::size(x, y, src.w, src.h).intersect(&self.bounds()).intersect(clip);
        for yy in r.y0..r.y1 {
            for xx in r.x0..r.x1 {
                let (sx, sy) = (xx - x, yy - y);
                let p = src.px[(sy * src.w + sx) as usize];
                let (fx, fy) = (sx as f32 + 0.5, sy as f32 + 0.5);
                let dx = (rad - fx).max(fx - (src.w as f32 - rad)).max(0.0);
                let dy = (rad - fy).max(fy - (src.h as f32 - rad)).max(0.0);
                let a = if dx > 0.0 && dy > 0.0 { (rad - dx.hypot(dy) + 0.5).clamp(0.0, 1.0) } else { 1.0 };
                let i = (yy * self.w + xx) as usize;
                self.px[i] = if a >= 1.0 { p } else { mix(self.px[i], [(p >> 16) as u8, (p >> 8) as u8, p as u8], (a * 255.0) as u32) };
            }
        }
    }
    pub fn crop(&self, r: Rect) -> Canvas {
        let r = r.intersect(&self.bounds());
        let mut px = Vec::with_capacity((r.w() * r.h()) as usize);
        for y in r.y0..r.y1 {
            let a = (y * self.w + r.x0) as usize;
            px.extend_from_slice(&self.px[a..a + r.w() as usize]);
        }
        Canvas { w: r.w(), h: r.h(), px }
    }
    /// Làm tối còn khoảng một nửa.
    pub fn dim(&mut self, r: Rect) {
        let r = r.intersect(&self.bounds());
        for y in r.y0..r.y1 {
            for p in self.row(y, r.x0, r.x1) {
                *p = ((*p >> 1) & 0x007F_7F7F) | 0xFF00_0000;
            }
        }
    }
    pub fn fill(&mut self, r: Rect, clip: &Rect, c: Rgb) {
        let r = r.intersect(&self.bounds()).intersect(clip);
        let v = pack(c);
        for y in r.y0..r.y1 {
            self.row(y, r.x0, r.x1).fill(v);
        }
    }
    /// Khung viền nằm trong `r`, dày `t`.
    pub fn frame(&mut self, r: Rect, t: i32, clip: &Rect, c: Rgb) {
        self.fill(Rect::new(r.x0, r.y0, r.x1, r.y0 + t), clip, c);
        self.fill(Rect::new(r.x0, r.y1 - t, r.x1, r.y1), clip, c);
        self.fill(Rect::new(r.x0, r.y0, r.x0 + t, r.y1), clip, c);
        self.fill(Rect::new(r.x1 - t, r.y0, r.x1, r.y1), clip, c);
    }
    /// Khung nét đứt trắng đen, nhìn rõ trên mọi nền.
    pub fn dashed(&mut self, r: Rect, clip: &Rect) {
        let b = self.bounds().intersect(clip);
        let mut dot = |x: i32, y: i32| {
            if b.contains((x, y)) {
                let i = (y * self.w + x) as usize;
                self.px[i] = if ((x + y) / 4) & 1 == 0 { 0xFFFF_FFFF } else { 0xFF20_2020 };
            }
        };
        for x in r.x0..r.x1 {
            dot(x, r.y0);
            dot(x, r.y1 - 1);
        }
        for y in r.y0..r.y1 {
            dot(r.x0, y);
            dot(r.x1 - 1, y);
        }
    }
    pub fn blend_mask(&mut self, x: i32, y: i32, m: &Mask, c: Rgb) {
        let r = Rect::size(x, y, m.w, m.h).intersect(&self.bounds());
        for yy in r.y0..r.y1 {
            let mo = ((yy - y) * m.w + (r.x0 - x)) as usize;
            let mr = &m.a[mo..mo + r.w() as usize];
            for (p, &a) in self.row(yy, r.x0, r.x1).iter_mut().zip(mr) {
                if a != 0 {
                    *p = mix(*p, c, a as u32);
                }
            }
        }
    }
    pub fn pixmap(&mut self) -> PixmapMut<'_> {
        let (w, h) = (self.w as u32, self.h as u32);
        // SAFETY: Vec<u32> luôn đủ và thẳng hàng cho [u8] dài gấp 4.
        let bytes =
            unsafe { std::slice::from_raw_parts_mut(self.px.as_mut_ptr() as *mut u8, self.px.len() * 4) };
        PixmapMut::from_bytes(bytes, w, h).expect("kích thước ảnh hợp lệ")
    }
    pub fn fill_path(&mut self, p: &Path, c: Rgb, alpha: u8) {
        let paint = paint(c, alpha, BlendMode::SourceOver);
        self.pixmap().fill_path(p, &paint, FillRule::Winding, Transform::identity(), None);
    }
    pub fn stroke_path(&mut self, p: &Path, c: Rgb, s: &Stroke, mode: BlendMode) {
        let paint = paint(c, 255, mode);
        self.pixmap().stroke_path(p, &paint, s, Transform::identity(), None);
    }
    /// Che nội dung bằng ô vuông màu trung bình.
    pub fn mosaic(&mut self, r: Rect, block: i32) {
        let full = r;
        let r = r.intersect(&self.bounds());
        let block = block.max(2);
        let mut by = full.y0;
        while by < r.y1 {
            let mut bx = full.x0;
            while bx < r.x1 {
                let b = Rect::size(bx, by, block, block).intersect(&r);
                if !b.is_empty() {
                    let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
                    for y in b.y0..b.y1 {
                        for &p in self.row(y, b.x0, b.x1).iter() {
                            sr += (p >> 16) & 255;
                            sg += (p >> 8) & 255;
                            sb += p & 255;
                        }
                    }
                    let n = (b.w() * b.h()) as u32;
                    let v = pack([(sr / n) as u8, (sg / n) as u8, (sb / n) as u8]);
                    for y in b.y0..b.y1 {
                        self.row(y, b.x0, b.x1).fill(v);
                    }
                }
                bx += block;
            }
            by += block;
        }
    }
    pub fn to_rgb(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.px.len() * 3);
        for &p in &self.px {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        out
    }
}

pub fn pack(c: Rgb) -> u32 {
    0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32
}

fn mix(p: u32, c: Rgb, a: u32) -> u32 {
    let f = |s: u32, d: u8| (s * (255 - a) + d as u32 * a + 127) / 255;
    0xFF00_0000 | f((p >> 16) & 255, c[0]) << 16 | f((p >> 8) & 255, c[1]) << 8 | f(p & 255, c[2])
}

fn paint(c: Rgb, alpha: u8, mode: BlendMode) -> Paint<'static> {
    let mut p = Paint::default();
    // Bộ nhớ là BGRA còn tiny-skia hiểu là RGBA nên đảo R và B.
    p.set_color_rgba8(c[2], c[1], c[0], alpha);
    p.anti_alias = true;
    p.blend_mode = mode;
    p
}

pub fn round_rect(r: Rect, rad: f32) -> Path {
    round_rect_f(r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32, rad)
}

pub fn round_rect_f(x0: f32, y0: f32, x1: f32, y1: f32, rad: f32) -> Path {
    let rad = rad.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
    let k = rad * 0.5523;
    let mut b = tiny_skia::PathBuilder::new();
    b.move_to(x0 + rad, y0);
    b.line_to(x1 - rad, y0);
    b.cubic_to(x1 - rad + k, y0, x1, y0 + rad - k, x1, y0 + rad);
    b.line_to(x1, y1 - rad);
    b.cubic_to(x1, y1 - rad + k, x1 - rad + k, y1, x1 - rad, y1);
    b.line_to(x0 + rad, y1);
    b.cubic_to(x0 + rad - k, y1, x0, y1 - rad + k, x0, y1 - rad);
    b.line_to(x0, y0 + rad);
    b.cubic_to(x0, y0 + rad - k, x0 + rad - k, y0, x0 + rad, y0);
    b.close();
    b.finish().expect("đường bo góc hợp lệ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_giu_kich_thuoc() {
        let a = Rect::new(0, 0, 100, 100);
        assert_eq!(Rect::size(90, -5, 20, 20).clamp_into(&a), Rect::size(80, 0, 20, 20));
        assert_eq!(Rect::size(10, 10, 20, 20).clamp_into(&a), Rect::size(10, 10, 20, 20));
        assert_eq!(Rect::size(50, 0, 300, 20).clamp_into(&a), Rect::size(0, 0, 300, 20));
    }
    #[test]
    fn mosaic_ra_ngoai_bien_khong_loi() {
        let mut c = Canvas::new(20, 20);
        c.fill(Rect::new(0, 0, 10, 20), &Rect::new(0, 0, 20, 20), [200, 100, 50]);
        c.mosaic(Rect::new(-15, -3, 50, 40), 8);
        assert_eq!(c.px.len(), 400);
        assert_eq!(c.get(0, 0), pack([200, 100, 50]));
    }
    #[test]
    fn mau_dung_thu_tu_kenh() {
        let mut c = Canvas::new(20, 20);
        c.fill_path(&round_rect(Rect::new(0, 0, 20, 20), 0.0), [250, 20, 30], 255);
        assert_eq!(c.get(10, 10), pack([250, 20, 30]));
    }
}
