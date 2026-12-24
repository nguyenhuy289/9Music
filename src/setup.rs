//! Cài Brave bằng winget (có sẵn trên Windows 10 mới và Windows 11). winget tự đối chiếu mã SHA-256 của bộ cài.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Kết quả chạy winget.
pub enum Done {
    /// winget đã chạy xong với mã này; 0 là thành công.
    Code(u32),
    /// Máy không có winget.
    Missing,
}

/// Chạy đến khi winget xong nên phải gọi ở luồng nền.
pub fn run() -> Done {
    let _ = std::fs::create_dir_all(crate::store::dir());
    let out = crate::store::dir().join("caibrave.txt");
    let alias = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Microsoft\\WindowsApps\\winget.exe"));
    for exe in alias.into_iter().chain([PathBuf::from("winget")]) {
        // Ghi ra file chứ không đọc qua ống: tiến trình con của bộ cài có thể giữ ống mở mãi.
        let Ok(f) = std::fs::File::create(&out) else { return Done::Code(1) };
        let r = Command::new(&exe)
            // scope user: cài cho tài khoản đang dùng, không cần quyền quản trị.
            .args(["install", "--id", "Brave.Brave", "-e", "--source", "winget", "--scope", "user", "--silent"])
            .args(["--accept-source-agreements", "--accept-package-agreements", "--disable-interactivity"])
            .stdin(Stdio::null())
            .stderr(f.try_clone().map_or_else(|_| Stdio::null(), Stdio::from))
            .stdout(f)
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .status();
        let Ok(s) = r else { continue };
        let code = s.code().unwrap_or(1) as u32;
        let text = std::fs::read(&out).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        crate::log(&format!("Cài Brave: winget trả mã {code:#x}. {}", tail(&text)));
        return Done::Code(code);
    }
    crate::log("Cài Brave: máy không có winget");
    Done::Missing
}

/// Vài dòng có chữ cuối cùng, bỏ các khung thanh tiến độ.
fn tail(s: &str) -> String {
    let l: Vec<&str> = s.split(['\r', '\n']).map(str::trim).filter(|l| l.chars().any(char::is_alphabetic) && !l.contains(['█', '▒'])).collect();
    l[l.len().saturating_sub(4)..].join(" | ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn lay_dong_cuoi() {
        assert_eq!(super::tail("Found Brave\r\n  ██▒▒ 3 MB / 9 MB\r  - \r\nDownloading\r\nFailed: 0x1\r\n"), "Found Brave | Downloading | Failed: 0x1");
        assert_eq!(super::tail(""), "");
    }
}
