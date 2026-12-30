# Changelog

Tất cả các thay đổi đáng chú ý của **Vela** được ghi lại tại đây theo chuẩn [Semantic Versioning](https://semver.org/).

## [1.0.0] - 2026-12-30

### Phát hành chính thức đầu tiên
- **Floating Dock & Multi-Monitor**: Phóng to kiểu Gaussian mượt mà, kéo-thả sắp xếp các cụm island, 4 preset bố cục (`Floating`, `Win11`, `macOS`, `Dev`), hỗ trợ đa màn hình (`all` / `active` / `primary`), Live Window Previews khi rê chuột, auto-hide thông minh và tự ẩn khi toàn màn hình.
- **Top Dynamic Notch 4 trạng thái**: Thu gọn (`hidden`) → rê chuột xem nhanh (`peek`) → cảnh báo trực tiếp (`alert`: thông báo ứng dụng, mã OTP copy 1 chạm, ảnh chụp màn hình mới) → mở rộng 5 trang (`expanded`: Media SMTC, Phần cứng, Pomodoro Focus, Nhật ký thông báo, Thiết bị & Hạn mức AI).
- **Start Menu tùy chỉnh**: Quét toàn bộ shortcut Windows, tìm kiếm live không phá bộ gõ Telex/VNI, máy tính nhanh, tìm web nhanh (`yt`, `gh`, `wiki`, `g`, `maps`), chặn đơn phím `Win` (giữ nguyên tổ hợp `Win+D/E/L/Shift+S`).
- **Quick Settings kiểu Smooth**: Kính mờ thích ứng hình nền, Wi-Fi (WPA3/WPA2), Bluetooth, chuyển đầu ra âm thanh (`IPolicyConfig`), Per-App Volume Mixer (`IAudioSessionManager2`), độ sáng đa màn hình (`WMI` / `DDC/CI` / `Gamma`), lấy màu pixel màn hình, rút USB an toàn, Dark/Light, Quiet, Night Light.
- **Giám sát phần cứng (TrafficMonitor)**: Tốc độ mạng `↓/↑`, CPU/RAM/Disk, GPU load/nhiệt độ/VRAM (`NVML`), sparkline 60s, nhiệt độ CPU đa nguồn.
- **Device Hub (Thiết bị ngoại vi & Pin)**: Phát hiện chuột/bàn phím/tai nghe/tay cầm qua Bluetooth & 2.4GHz HID (`HID++`, `Compx/Nordic`, `ASUS ROG`, `Corsair`, `BLE GATT`), bật/tắt kết nối Bluetooth, đổi tên & icon tùy chỉnh, cảnh báo pin yếu.
- **AI Quota Limits**: Theo dõi hạn mức cho Claude, Codex, Antigravity, Muse AI và nguồn JSON/HTTP tùy chỉnh với nhiều kiểu hiển thị trên Dock/Panel.
- **Tiện ích Desktop Hub**:
  - Thời tiết (Open-Meteo, dự báo theo giờ & ngày, °C/°F)
  - Hoạt động GitHub (push 7 ngày, sự kiện công khai, thông báo chưa đọc với PAT tùy chọn)
  - Screen Time (theo dõi thời gian dùng app theo ngày & biểu đồ 7 ngày, lưu cục bộ)
  - Lịch sử Clipboard tự động (text, link, code, màu, OTP, ảnh chụp; ghim mục; chặn `Win+V` tùy chọn)
  - Lịch, Âm lịch Việt Nam (UTC+7), To-Do, Stash, đồng bộ Google Calendar (OAuth 2.0 PKCE + Secret ICS URL)
- **Theme Store & Đa ngôn ngữ**: 12+ bộ giao diện tích hợp, trình soạn thảo theme & custom CSS, nhập/xuất JSON & URL catalog; hỗ trợ 8 ngôn ngữ (`vi`, `en`, `zh`, `ko`, `ja`, `es`, `fr`, `ru`).
- **Đóng gói, Biểu tượng & An toàn**:
  - Biểu tượng thương hiệu `assets/vela.ico` đa kích thước (16–256px) và thông tin phiên bản PE nhúng trực tiếp vào `vela.exe`.
  - Trình cập nhật tự động kiểm tra định dạng gói (`.msi` OLE / `.exe` MZ) và cơ chế retry ghi đè an toàn trên Windows.
  - Bổ sung cờ CLI `--version` (`-V`) và `--help` (`-h`).
  - Liên kết nhanh GitHub / Releases / Báo lỗi và đồng bộ phiên bản động trong giao diện Settings.
  - Bổ sung workflow GitHub Actions tự động test, build `vela.exe`, đóng gói `MSI` + `Portable ZIP` + `SHA256SUMS.txt` và phát hành Release.
  - Sửa lỗi không phản hồi sự kiện `ColorPicked` trên flyout.
