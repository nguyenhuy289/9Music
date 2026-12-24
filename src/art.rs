//! Bìa chuyển màu mềm, tính từ mã video nên mỗi bài luôn giữ một bìa mà không cần tải ảnh.
use crate::gfx::{Canvas, Rgb};

/// Màu chính, màu sáng, màu nền sâu.
const SETS: [[Rgb; 3]; 8] = [
    [[255, 107, 94], [255, 190, 120], [110, 26, 66]],
    [[18, 178, 160], [178, 240, 160], [6, 52, 70]],
    [[52, 146, 250], [150, 228, 255], [10, 36, 96]],
    [[255, 170, 50], [255, 100, 116], [90, 18, 46]],
    [[44, 184, 110], [250, 222, 138], [8, 62, 46]],
    [[244, 112, 168], [255, 196, 156], [116, 24, 74]],
    [[130, 158, 196], [226, 236, 246], [30, 46, 72]],
    [[246, 66, 48], [255, 156, 66], [62, 12, 20]],
];

pub fn seed(id: &str) -> u32 {
    let h = id.bytes().fold(0x811C_9DC5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    h ^ (h >> 15)
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

/// Màu nổi của bìa, dùng cho thanh tua và chữ bài đang phát.
pub fn hot(seed: u32) -> Rgb {
    let s = SETS[(seed % 8) as usize];
    mix(s[0], s[1], 0.35)
}

/// Màu ánh sáng hắt lên nền cửa sổ.
pub fn glow(seed: u32) -> Rgb {
    let s = SETS[(seed % 8) as usize];
    mix(s[2], s[0], 0.42)
}

/// Nhiễu nhẹ để dải màu tối không bị lộ sọc.
fn grain(x: i32, y: i32) -> f32 {
    let h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    ((h ^ (h >> 13)).wrapping_mul(0xC2B2_AE35) >> 24) as f32 / 255.0 - 0.5
}

fn put(v: [f32; 3], g: f32) -> u32 {
    let c = v.map(|v| (v + g).clamp(0.0, 255.0) as u32);
    0xFF00_0000 | c[0] << 16 | c[1] << 8 | c[2]
}

pub fn cover(seed: u32, w: i32, h: i32) -> Canvas {
    let s = SETS[(seed % 8) as usize].map(|c| c.map(|v| v as f32));
    let r = |i: u32| (seed.rotate_left(i * 7 + 3) & 255) as f32 / 255.0;
    // Ba quầng sáng ở vị trí riêng của từng bài: (x, y, bán kính, màu).
    let blobs = [
        (0.1 + 0.8 * r(1), 0.05 + 0.4 * r(2), 0.62, s[0]),
        (0.1 + 0.8 * r(3), 0.0 + 0.45 * r(4), 0.36, s[1]),
        (0.2 + 0.8 * r(5), 0.55 + 0.45 * r(6), 0.46, s[0]),
    ];
    // Ô dẹt thì quầng sáng rộng ra theo, kẻo thành mấy đốm tròn rời rạc.
    let n = (w.min(h) as f32).max(w.max(h) as f32 * 0.55).max(1.0);
    let (aw, ah) = (w as f32 / n, h as f32 / n);
    let mut c = Canvas::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / n, y as f32 / n);
            let mut v = s[2];
            for (bx, by, br, col) in blobs {
                let d = ((fx - bx * aw).powi(2) + (fy - by * ah).powi(2)) / (br * br);
                let k = (-d * 1.6).exp();
                for i in 0..3 {
                    v[i] += (col[i] - v[i]) * k;
                }
            }
            c.px[(y * w + x) as usize] = put(v, grain(x, y) * 5.0);
        }
    }
    c
}

/// Nền cửa sổ: ánh màu của bài đang phát hắt từ trên xuống rồi tan vào màu tối.
pub fn backdrop(w: i32, h: i32, glow: Rgb, base: Rgb, reach: f32) -> Canvas {
    let mut c = Canvas::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / reach);
            let d = ((fx - 0.28) * 1.1).powi(2) + (fy * 0.95).powi(2);
            let k = (-d * 1.9).exp() * 0.5;
            let v = std::array::from_fn(|i| base[i] as f32 + (glow[i] as f32 - base[i] as f32) * k);
            c.px[(y * w + x) as usize] = put(v, 0.5 + grain(x, y) * 1.6);
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bia_on_dinh_moi_co() {
        for m in 0..8 {
            assert_eq!(cover(m, 46, 46).px, cover(m, 46, 46).px);
            assert_eq!(cover(m, 1, 1).px.len(), 1);
        }
        assert_ne!(cover(1, 20, 20).px, cover(9, 20, 20).px);
    }
}
