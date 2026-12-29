# Vela

Thanh taskbar nổi (Floating Dock), Top Dynamic Notch tự động ẩn 3 trạng thái, Start Menu tùy chỉnh, ứng dụng chạy ngầm (`^`), chế độ ngôn ngữ gõ phím (`VIE`/`ENG`), giám sát phần cứng kiểu TrafficMonitor, Quick Settings mượt mà kiểu Smooth, và Lịch (Âm lịch Việt Nam + Windows Calendar + Google Calendar) — viết bằng **Rust** thuần cho Windows 11, chỉ một file thực thi duy nhất (~4.9 MB).

## Tính năng nổi bật

- **Top Dynamic Notch 3 trạng thái**: Thu gọn thành vạch mảnh cạnh trên → rê chuột hiện thanh nhỏ (`↓/↑`, CPU, GPU temp, pin, giờ) → giữ chuột `550ms` hoặc bấm mở bảng lớn 3 trang (Media SMTC + cache thumbnail, Phần cứng, Pomodoro Focus).
- **Floating Dock**: Phóng to mượt kiểu Gaussian khi rê chuột, tự lấy app ghim thật từ Windows (`User Pinned\TaskBar\*.lnk`), badge đếm số cửa sổ, cuộn chuột trên cụm âm lượng chỉnh ±4%, nút **Show Desktop (`Win+D`)** cạnh phải, menu chuột phải (Mở mới / Ghim / Đóng).
- **Start Menu riêng (`620×620`)**: Quét toàn bộ shortcut Start Menu, tìm kiếm live không phá bộ gõ Telex/VNI, tab `Đã ghim | Tất cả (A–Z)`, thanh nhảy chữ cái, ghim thẳng lên Dock, lối tắt hệ thống & menu nguồn.
- **Ứng dụng chạy ngầm (`^ N`)**: Xem dạng lưới/danh sách kèm icon PNG & RAM, bấm để mở/focus, chuột phải để Ghim / Mở thư mục / Thoát tiến trình.
- **Ngôn ngữ gõ phím (`VIE`/`ENG`)**: Đọc layout bàn phím của cửa sổ đang focus, tự phát hiện bộ gõ Tiếng Việt (EVKey / UniKey / OpenKey), bấm trái chọn layout hoặc chuột phải đổi nhanh.
- **TrafficMonitor độc lập taskbar gốc**: Mạng `↓/↑` (`GetIfTable2`), CPU/RAM/Disk (`sysinfo`), GPU load/nhiệt độ/VRAM (`nvml.dll`), biểu đồ sparkline 60 giây, đọc nhiệt độ CPU đa nguồn (LibreHardwareMonitor / OpenHardwareMonitor / Lenovo GameZone WMI / ACPI).
- **Quick Settings kiểu Smooth**: Màu kính thích ứng hình nền, Wi-Fi (WPA3/WPA2 + kiểm tra mật khẩu), Bluetooth, đổi đầu ra âm thanh (`IPolicyConfig`), Per-App Volume Mixer (`IAudioSessionManager2`), độ sáng màn hình chính/phụ (`WmiMonitorBrightnessMethods` + DDC/CI + Gamma), lấy màu pixel, rút USB an toàn, Dark/Light, Quiet, Night Light.
- **Lịch, To-Do & Stash**: Âm lịch Việt Nam (UTC+7), nút nhảy nhanh **Hôm nay**, Google Calendar OAuth 2.0 PKCE (có `state` CSRF & timeout 120s) + ICS URL (quy đổi chuẩn UTC → Local), xuất `.ics` sang Lịch Windows.
- **Tối ưu & An toàn**:
  - Single-instance mutex chống mở trùng.
  - Crash-recovery `--watchdog` tự khôi phục taskbar gốc Windows.
  - Tự động ẩn Dock & Notch khi chơi game / xem video toàn màn hình.
  - Smart Eco Mode giảm tần suất poll khi dùng pin (`2s`).
  - Targeted IPC routing (chỉ gửi dữ liệu tới cửa sổ/panel đang mở) + deduplicate sự kiện 1Hz + coalesced slider worker + cache ảnh nền/powercfg/thumbnail/IME.

## Phím tắt toàn cục

| Phím tắt | Chức năng |
|---|---|
| `Alt+Shift+S` | Mở Start Menu Vela |
| `Alt+Shift+A` | Mở Cài đặt nhanh (Quick Settings) |
| `Alt+Shift+C` | Mở Lịch, To-Do & Stash |
| `Alt+Shift+H` | Mở Giám sát phần cứng |
| `Alt+Shift+T` | Mở Ứng dụng chạy ngầm |
| Cuộn chuột trên cụm Wi-Fi/Loa/Pin | Tăng/giảm âm lượng ±4% |

## Cách chạy

```powershell
# Chạy theo cấu hình (mặc định không ẩn taskbar gốc)
.\target\release\vela.exe

# Chạy thử an toàn cạnh taskbar gốc
.\target\release\vela.exe --try

# Thay thế hoàn toàn taskbar gốc (tự bật watchdog)
.\target\release\vela.exe --replace

# Khôi phục khẩn cấp taskbar gốc bất kỳ lúc nào
.\target\release\vela.exe --restore

# Kiểm tra trực tiếp cảm biến & API hệ thống (JSON)
.\target\release\vela.exe --diagnostics
```

## Build & kiểm thử

```powershell
cargo test
cargo build --release
```
