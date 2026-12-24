//! Cấu hình, danh sách yêu thích và lịch sử nghe trong %APPDATA%\9Music\data.json
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub channel: String,
    /// Giây; 0 là chưa biết.
    pub secs: u32,
    pub views: u64,
    /// Chỗ đang nghe dở, tính bằng giây.
    pub pos: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    /// Khoá YouTube Data API; để trống thì tìm thẳng trên trang YouTube.
    pub api_key: String,
    /// Đường dẫn trình duyệt chọn tay; rỗng là tự tìm Brave.
    pub browser: String,
    /// Thời lượng tối thiểu khi tìm bằng khoá.
    pub min_minutes: u32,
    /// Khi tìm trên trang YouTube: chỉ hiện video trên 20 phút.
    pub long: bool,
    pub volume: u32,
    /// Vẽ khung phát không qua card màn hình; app tự bật khi thấy khung không lên hình.
    pub soft: bool,
    pub fav: Vec<Item>,
    pub recent: Vec<Item>,
}

impl Default for Store {
    fn default() -> Self {
        Store { api_key: String::new(), browser: String::new(), min_minutes: 60, long: true, volume: 70, soft: false, fav: vec![], recent: vec![] }
    }
}

pub fn dir() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("9Music")
}

impl Store {
    pub fn load() -> Store {
        let p = dir().join("data.json");
        match std::fs::read(&p) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|_| {
                // Giữ lại file hỏng để còn cứu được danh sách yêu thích.
                let _ = std::fs::rename(&p, dir().join("data.hong.json"));
                Store::default()
            }),
            Err(_) => Store::default(),
        }
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(dir());
        let (tmp, p) = (dir().join("data.tmp"), dir().join("data.json"));
        // Ghi file tạm rồi đổi tên: mất điện giữa chừng cũng không hỏng dữ liệu.
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }

    pub fn is_fav(&self, id: &str) -> bool {
        self.fav.iter().any(|i| i.id == id)
    }

    pub fn toggle_fav(&mut self, it: &Item) {
        if self.is_fav(&it.id) {
            self.fav.retain(|i| i.id != it.id);
        } else {
            self.fav.insert(0, it.clone());
        }
    }

    /// Đưa lên đầu lịch sử. Trả về giây nên nghe tiếp.
    pub fn touch(&mut self, it: &Item) -> u32 {
        let old = self.recent.iter().position(|i| i.id == it.id).map(|i| self.recent.remove(i));
        let pos = old.as_ref().map_or(0, |o| o.pos);
        let mut new = Item { pos, ..it.clone() };
        // Mở lại bằng link thì chưa có tên; dùng tên đã biết.
        if let Some(o) = old.filter(|_| new.title.is_empty() || new.title == new.id) {
            new = o;
        }
        self.recent.insert(0, new);
        self.recent.truncate(100);
        pos
    }

    /// Ghi nhận tên, thời lượng và chỗ đang nghe do trình phát báo về.
    pub fn progress(&mut self, now: &Item, secs: u32, pos: u32) {
        // Nghe gần hết thì lần sau phát lại từ đầu; mới nghe chút xíu thì cũng vậy.
        let keep = if pos < 60 || (secs > 0 && pos + 60 > secs) { 0 } else { pos };
        for i in self.recent.iter_mut().chain(self.fav.iter_mut()).filter(|i| i.id == now.id) {
            if i.channel.is_empty() {
                i.channel = now.channel.clone();
            }
            if i.title.is_empty() || i.title == i.id {
                i.title = now.title.clone();
            }
            if secs > 0 {
                i.secs = secs;
            }
            i.pos = keep;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn it(id: &str) -> Item {
        Item { id: id.into(), title: id.into(), secs: 7200, ..Default::default() }
    }
    #[test]
    fn nghe_tiep_cho_cu() {
        let mut s = Store::default();
        assert_eq!(s.touch(&it("a")), 0);
        s.progress(&Item { title: "Mix".into(), channel: "Kênh".into(), ..it("a") }, 7200, 1800);
        s.touch(&it("b"));
        assert_eq!(s.touch(&it("a")), 1800);
        assert_eq!((s.recent[0].title.as_str(), s.recent[0].channel.as_str()), ("Mix", "Kênh"), "giữ tên đã biết");
        assert_eq!(s.recent.len(), 2);
        s.progress(&it("a"), 7200, 7190);
        assert_eq!(s.touch(&it("a")), 0);
    }
    #[test]
    fn file_thieu_truong_van_doc_duoc() {
        let s: Store = serde_json::from_str(r#"{"api_key":"k","fav":[{"id":"x"}]}"#).unwrap();
        assert_eq!((s.min_minutes, s.long, s.volume, s.fav.len()), (60, true, 70, 1));
    }
}
