<div align="center">
  <img src="assets/vela.png" alt="Vela Logo" width="96" height="96" />
  <h1>Vela</h1>
  <p><strong>Windows 11 Floating Dock, Dynamic Top Notch, Hardware Telemetry, Quick Settings &amp; Desktop Hub</strong></p>
  <p>Viết bằng <strong>Rust</strong> thuần cho Windows 11 — nhẹ, nhanh, riêng tư, một file thực thi duy nhất.</p>
</div>

---

## Tính năng nổi bật

- **Floating Dock đa màn hình**: Phóng to kiểu Gaussian mượt mà, kéo-thả sắp xếp các cụm island, 4 preset bố cục (`Floating`, `Win11`, `macOS`, `Dev`), auto-hide thông minh, tự ẩn khi toàn màn hình (game/video), badge đếm cửa sổ, **Live Window Previews**, cuộn chuột chỉnh âm lượng ±4%, nút **Show Desktop**, menu chuột phải.
- **Top Dynamic Notch 4 trạng thái**: Thu gọn cạnh trên → rê chuột xem nhanh (`↓/↑`, CPU, GPU temp, pin, giờ) → **Pill Live Alerts** (thông báo ứng dụng, tự nhận diện mã **OTP** copy 1 chạm, ảnh chụp màn hình mới) → mở rộng **5 trang** (Media SMTC + thumbnail cache, Phần cứng, Pomodoro Focus, Nhật ký thông báo, Thiết bị & Hạn mức AI).
- **Start Menu tùy chỉnh**: Quét toàn bộ shortcut Windows, tìm kiếm live không phá bộ gõ **Telex/VNI**, máy tính nhanh, tìm web nhanh (`yt`, `gh`, `wiki`, `g`, `maps`), tab `Đã ghim | Tất cả (A–Z)`, chặn đơn phím `Win` (giữ nguyên `Win+D/E/L/Shift+S`).
- **Quick Settings kiểu Smooth**: Kính mờ thích ứng hình nền, Wi-Fi (WPA3/WPA2), Bluetooth, đổi đầu ra âm thanh (`IPolicyConfig`), **Per-App Volume Mixer** (`IAudioSessionManager2`), độ sáng đa màn hình (`WMI` + `DDC/CI` + `Gamma`), lấy màu pixel màn hình, rút USB an toàn, Dark/Light, Quiet, Night Light.
- **Giám sát phần cứng (TrafficMonitor)**: Mạng `↓/↑` (`GetIfTable2`), CPU/RAM/Disk (`sysinfo`), GPU load/nhiệt độ/VRAM (`nvml.dll`), biểu đồ sparkline 60s, nhiệt độ CPU đa nguồn (LibreHardwareMonitor / OpenHardwareMonitor / Lenovo GameZone WMI / ACPI).
- **Device Hub (Thiết bị ngoại vi & Pin)**: Đọc pin & trạng thái chuột/bàn phím/tai nghe/tay cầm qua Bluetooth & 2.4GHz HID (`HID++`, `Compx/Nordic`, `ASUS ROG`, `Corsair`, `BLE GATT`), bật/tắt kết nối nhanh, đổi tên & icon tùy chỉnh, cảnh báo pin yếu.
- **AI Quota Limits**: Theo dõi hạn mức AI cho Claude, Codex, Antigravity, Muse AI và nguồn JSON/HTTP tùy chỉnh với nhiều kiểu hiển thị trên Dock & Panel.
- **Tiện ích tích hợp**:
  - **Thời tiết** (Open-Meteo, dự báo theo giờ & ngày, °C/°F)
  - **Hoạt động GitHub** (push 7 ngày, sự kiện gần đây, thông báo chưa đọc với PAT tùy chọn)
  - **Screen Time** (thời gian dùng app theo ngày & 7 ngày, hoàn toàn cục bộ)
  - **Lịch sử Clipboard tự động** (text, link, code, màu, OTP, ảnh chụp; ghim mục; tùy chọn thay thế `Win+V`)
  - **Ứng dụng chạy ngầm (`^ N`)** & **Ngôn ngữ gõ phím (`VIE`/`ENG`)** tự nhận diện EVKey / UniKey / OpenKey
  - **Lịch, To-Do & Stash**: Âm lịch Việt Nam (UTC+7), Google Calendar OAuth 2.0 PKCE + Secret ICS URL, xuất `.ics` sang Windows Calendar
- **Theme Store & 8 Ngôn ngữ**: 12+ bộ giao diện tích hợp, tạo/chỉnh sửa theme & CSS tùy chỉnh, nhập/xuất JSON & URL catalog; đầy đủ **8 ngôn ngữ** (`Tiếng Việt`, `English`, `中文`, `한국어`, `日本語`, `Español`, `Français`, `Русский`).
- **Tự động cập nhật & An toàn hệ thống**:
  - Single-instance mutex chống chạy trùng.
  - Crash-recovery `--watchdog` & panic hook tự động khôi phục taskbar gốc Windows.
  - Smart Eco Mode giảm tần suất poll khi dùng pin.
  - Targeted IPC routing (chỉ gửi dữ liệu tới cửa sổ/panel đang mở).
  - Auto-updater kiểm tra chữ ký định dạng gói (`.msi` OLE / `.exe` MZ) và retry an toàn trên Windows.

## Phím tắt toàn cục

| Phím tắt | Chức năng |
|---|---|
| `Win` (bấm đơn) | Mở Start Menu Vela *(khi bật tùy chọn chặn phím Windows)* |
| `Alt+Shift+S` | Mở Start Menu Vela |
| `Alt+Shift+A` | Mở Cài đặt nhanh (Quick Settings) |
| `Alt+Shift+C` | Mở Lịch, To-Do & Stash |
| `Alt+Shift+H` | Mở Giám sát phần cứng |
| `Alt+Shift+T` | Mở Ứng dụng chạy ngầm (System Tray) |
| `Alt+Shift+V` | Mở Lịch sử Clipboard tự động |
| `Alt+Shift+P` | Mở Thiết bị ngoại vi & Pin (Device Hub) |
| `Alt+Shift+Q` | Mở Hạn mức AI (AI Quota Limits) |
| `Win+V` | Mở Clipboard Vela *(khi bật tùy chọn chặn Win+V)* |
| Cuộn chuột trên cụm Wi-Fi/Loa/Pin | Tăng/giảm âm lượng hệ thống ±4% |
| `Esc` | Đóng bảng / cửa sổ nổi |

## Cài đặt & Sử dụng

### Tải bản phát hành (Khuyên dùng)
Tải bản cài đặt mới nhất tại mục [Releases](https://github.com/CAZRALO/Vela/releases):
- **`Vela-1.0.0-x64.msi`** — Trình cài đặt chuẩn Windows (cài theo user tại `%LOCALAPPDATA%\Programs\Vela`, tạo shortcut Start Menu, tự khôi phục taskbar khi gỡ cài đặt).
- **`Vela-1.0.0-windows-x64.zip`** — Bản Portable (giải nén và chạy `vela.exe`).

Kiểm tra toàn vẹn file bằng `SHA256SUMS.txt`.

### Tùy chọn dòng lệnh (CLI)

```powershell
# Chạy theo cấu hình (mặc định giữ nguyên taskbar gốc của Windows)
.\vela.exe

# Chạy thử an toàn cạnh taskbar gốc
.\vela.exe --try

# Thay thế hoàn toàn taskbar gốc (tự bật watchdog khôi phục)
.\vela.exe --replace

# Khôi phục khẩn cấp taskbar gốc Windows bất kỳ lúc nào
.\vela.exe --restore

# Xuất báo cáo chẩn đoán cảm biến & API hệ thống (JSON)
.\vela.exe --diagnostics

# Xem phiên bản / hướng dẫn
.\vela.exe --version
.\vela.exe --help
```

## Build từ mã nguồn & Kiểm thử

Yêu cầu: **Windows 10/11**, **Rust stable (MSVC toolchain)**, **WebView2 Runtime** (có sẵn trên Windows 11).

```powershell
# Chạy toàn bộ unit tests
cargo test

# Build bản release tối ưu
cargo build --release

# Đóng gói bản cài đặt MSI & Portable ZIP + SHA256SUMS.txt (cần WiX v4 để xuất MSI)
pwsh .\installer\build-msi.ps1 -Portable
```

## Quyền riêng tư

- Vela **không có tài khoản**, **không telemetry**, **không gửi dữ liệu cá nhân đi đâu**.
- Toàn bộ cấu hình, lịch, To-Do, Stash, Screen Time và lịch sử Clipboard được lưu cục bộ trong `%APPDATA%\Vela` và `%LOCALAPPDATA%\Vela`.
- Các kết nối mạng chỉ xảy ra khi bạn chủ động dùng tính năng tương ứng (Open-Meteo Weather, GitHub Activity, Google Calendar, Theme Catalog URL, Auto-Updater).

## Giấy phép

Phát hành theo giấy phép [MIT](LICENSE).
