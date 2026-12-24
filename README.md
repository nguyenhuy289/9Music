# 9Music

Nghe nhạc trên YouTube bằng một app Windows nhỏ. Gõ tên nhạc, kết quả hiện ngay trong app, bấm bài là nghe. Không bắt buộc có khoá API.

## Dùng

1. Chạy `9Music.exe`. Máy chưa có Brave thì bấm **Cài Brave**, app tự tải và cài qua winget cho tài khoản Windows đang dùng, không cần quyền quản trị. Máy không có winget thì app mở [trang tải của Brave](https://brave.com/download/).
2. Gõ tên nhạc rồi nhấn Enter, hoặc bấm một ô gợi ý (Trữ tình, Bolero, Lofi…). Dán link YouTube cũng được.
3. Bấm bài thích trong kết quả, nhạc phát ở khung nhỏ bên phải. Danh sách kết quả vẫn còn đó để chọn bài khác.

- Bấm trái tim để lưu bài yêu thích. App nhớ chỗ đang nghe dở.
- Hết bài tự sang bài kế.
- `Space` để phát/dừng.

## Hai cách tìm

| | Không có khoá | Có khoá YouTube Data API v3 |
|---|---|---|
| Kết quả | Trang kết quả thật của YouTube trong app | Danh sách gọn của app, nhẹ máy hơn |
| Lọc độ dài | Công tắc **Chỉ bài dài** (trên 20 phút) | Từ 30 phút, 1, 2 hoặc 3 giờ |
| Giới hạn | Không | Mặc định 100 lượt tìm mỗi ngày; hết lượt thì app tự chuyển sang cách bên trái |

Nhập khoá ở **Cài đặt**, trong đó có các bước lấy khoá miễn phí. Xoá trống ô khoá rồi bấm Lưu là quay về cách không cần khoá.

## Cách hoạt động

App mở hai Brave tách hẳn nhau, mỗi cái một hồ sơ riêng trong `%LOCALAPPDATA%\9Music` (`TrinhPhat`, `TimKiem`), không đụng Brave người dùng đang xài, và giữ các cửa sổ đó bám đúng khung của app:

- **Khung phát**: trình phát nhúng chính thức của YouTube.
- **Khung tìm kiếm**: trang kết quả thật của YouTube, chỉ mở lúc tìm. Rời trang tìm kiếm, hoặc chọn bài xong 5 phút, thì đóng lại cho nhẹ máy. App đọc địa chỉ trang đang mở qua cổng DevTools trong máy để biết người dùng bấm bài nào.

Hai Brave phải tách nhau: cổng DevTools và danh sách tên miền chỉ bật ở khung tìm kiếm. Bản đầu dùng chung một Brave thì YouTube không chịu phát nhạc.

Trên máy bán hàng, app không thành lối vào web khác: khung tìm kiếm chỉ mở được YouTube (danh sách tên miền ở `ONLY` trong `src/player.rs`), còn khung phát mà mở thêm cửa sổ trình duyệt thì app đóng sau vài giây, chỉ chừa trang đăng nhập Google.

Bấm phát 15 giây chưa có nhạc thì app tự mở lại khung phát một lần, vẫn không được thì báo trên màn hình. Từng bước YouTube trả lời đều ghi vào nhật ký.

App không đụng tới quảng cáo. Việc chặn là do Brave tự làm; Brave không chặn được hoặc dùng Edge thì quảng cáo vẫn hiện.

Đang phát mà khung hình trơn một màu quá 5 giây thì app tự mở lại Brave không dùng card màn hình và nhớ lựa chọn đó (`soft` trong `data.json`).

## Dữ liệu

- `%APPDATA%\9Music\data.json`: khoá API nếu có, yêu thích, lịch sử, âm lượng. Muốn dùng trình duyệt nhân Chromium khác thì điền đường dẫn vào `browser`.
- `%APPDATA%\9Music\nhatky.txt`: nhật ký, gửi kèm khi báo lỗi.
- `%LOCALAPPDATA%\9Music\Anh`: thumbnail đã tải, tối đa khoảng 600 ảnh.

## Giới hạn

- Video chủ kênh không cho nhúng thì không phát trong app được, app báo để chọn bài khác.
- YouTube đôi khi bắt đăng nhập để xác nhận không phải robot, hay gặp ở mạng dùng chung hoặc máy chủ. Lúc đó bấm Đăng nhập ngay trong khung video.

## Build

Chạy `build.bat`, thiếu Rust hoặc Visual Studio Build Tools thì nó hỏi rồi tự cài. Đẩy lên GitHub thì Actions tự build, rồi chạy thử với Brave và YouTube thật (`.github/thu.ps1`); ảnh chụp từng bước nằm trong artifact `man-hinh`.

Font kèm theo: Be Vietnam Pro (giấy phép SIL OFL, xem `assets/fonts`).
