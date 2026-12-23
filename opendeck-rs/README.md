# OpenDeck (bản Rust — `opendeck-rs`)

Bản viết lại hoàn chỉnh của **OpenDeck (HTML Presenter)** bằng Rust: mở, chỉnh sửa kiểu Canva, dịch đa ngôn ngữ, cộng tác phòng slide, tạo video, tích hợp Trợ lý AI và trình chiếu hai màn hình tương tác thời gian thực.

- **Giao diện gốc:** Iced (`wgpu`).
- **Hiển thị slide:** webview của hệ điều hành (`wry`; **WebView2** trên Windows 10/11, **WebKitGTK** trên Linux).
- **Nhân chạy trong slide:** Rust biên dịch ra WebAssembly (`crates/bridge`).
- **Nhật ký thay đổi đầy đủ:** xem [`../CHANGELOG.md`](../CHANGELOG.md).

## Cấu trúc (11 crates)

| Crate | Việc |
|---|---|
| `crates/deck` | Đọc gói slide, giải nén `.zip` / `.hpdeck` an toàn, 5 mẫu slide chuẩn (0 token), danh sách mở gần đây |
| `crates/present` | Trạng thái buổi chiếu: chuyển slide, `data-step`, màn đen/trắng, đồng hồ đếm xuôi/đếm ngược, bút laser/vẽ, phím tắt |
| `crates/bridge` | Rust → WASM chạy trong slide: chuyển phím/chuột, đồng bộ video 2 màn hình, trình sửa kiểu Canva, đặt `(x, y)` |
| `crates/edit` | Sửa HTML gốc an toàn, sao lưu `.hp-backup/`, nhập `.pptx` v2, rà soát chính tả/bố cục, sidecar đa ngôn ngữ `i18n/<lang>.json` |
| `crates/ai` | Multi-AI (CLI Claude/Codex + API OpenAI/Gemini/Claude/Ollama), Hybrid Smart Routing, 24 skill, Skill Sandbox/Eval, Asset Vault, `.odkit`, AI Co-pilot Q&A & dịch slide |
| `crates/remote` | Điều khiển điện thoại & khán giả QR (`/watch`), lọc ghi chú, Q&A/Poll/Cảm xúc, dịch theo từng khán giả (`SlideTranslator`), client cộng tác (`collab`) |
| `crates/relay` | Máy chủ phòng `opendeck-relay`: phòng QR, WebSocket chuyển tiếp, Skill Hub (`/admin`), Team Brand Kits (`/api/kits`), phòng cộng tác (`/api/rooms/{id}/collab/ws`) |
| `crates/capture` | Kết xuất slide thành ảnh / khung hình phục vụ xuất PDF/PPTX, thumbnail và video |
| `crates/export` | Xuất PDF, PowerPoint (`.pptx`), HTML đơn file, gói `.zip` |
| `crates/gamma` | Dựng bộ slide nhanh theo bố cục và bảng màu |
| `crates/app` | Ứng dụng `opendeck`: giao diện Iced, WebView2/WebKitGTK, thanh rail co dãn, Kho & Brand Kit, Cài đặt (5 theme), log chẩn đoán `diag.rs` |

## Tính năng nổi bật

- **Trình chiếu 2 màn hình + QR tương tác:** màn chiếu `OpenDeck — Màn chiếu` không viền, **toàn màn hình mặc định** (1 hoặc 2 màn hình); màn diễn giả có ghi chú, đếm giờ, bút laser/vẽ, QR khán giả & điều khiển từ điện thoại đồng bộ 2 chiều kèm **AI Co-pilot** gợi ý Q&A hậu trường.
- **Đa ngôn ngữ slide không phá huỷ (`i18n/<lang>.json`):** tạo khung dịch 0 token, trình sửa song ngữ ngay trong app, bật/tắt ngôn ngữ mở cho từng khán giả trên trang `/watch`.
- **Trình sửa slide & Tạo nhanh 0 token:** 5 mẫu slide chuẩn, kéo/đặt thành phần trực tiếp `(x, y)` trên canvas, tự đề xuất khối HTML đẹp/SVG từ slide hoặc AI vào **Kho tài sản offline**.
- **Team Brand Kits (`.odkit`) & AI Brand Kit Studio:** quản lý kho tài liệu và bộ nhận diện thương hiệu ngay trên thanh rail co dãn Trái/Phải.
- **Co-Space-Design:** cộng tác phòng slide thời gian thực qua WebSocket (`opendeck-relay`, tự nối lại + fallback HTTP) với khoá theo slide (kèm huy hiệu trên ảnh thu nhỏ & thanh **Xin mở khoá**), chấm ghim góp ý trực tiếp `(x, y)` trên canvas (`#pinLayer` / `#pinModeLayer`), tự đồng bộ `<ghi-nho>` chung và `AiTurnSummary` hai chiều.

## Dựng trên Windows 10/11

Yêu cầu: Visual Studio Build Tools (C++ workload + Windows SDK), Rust stable, target `wasm32-unknown-unknown` và `wasm-bindgen-cli` cùng phiên bản `wasm-bindgen` trong `Cargo.lock`, WebView2 Runtime.

Mở PowerShell, nạp `vcvars64.bat` (kèm `um\x64` trong `$env:LIB` và `um;shared` trong `$env:INCLUDE`), sau đó:

```powershell
.\scripts\build-bridge.ps1               # dựng WASM (bắt buộc sau khi sửa crates/bridge)
cargo test --workspace -j 2
cargo build -p opendeck -j 2             # bản debug
cargo build --release -p opendeck -j 2   # bản release (target\release\opendeck.exe)
```

## Dựng trên Linux

Cần các gói dev: `sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev poppler-utils`. Cần Rust stable, target `wasm32-unknown-unknown` và `wasm-bindgen-cli` cùng phiên bản `wasm-bindgen` trong `Cargo.lock`.

```bash
scripts/build-bridge.sh                  # dựng WASM, được nhúng vào file chạy
cargo run --release -p opendeck -- <thư mục gói | file.zip>
cargo deb -p opendeck                    # tạo target/debian/opendeck_*.deb (cần cargo-deb)
cargo test --workspace
```

Tự kiểm tra có chụp màn hình: `scripts/selftest-app.sh target/release/opendeck <gói> <thư mục ảnh>`. Nên chạy trên màn hình ảo (`Xvfb`) để không đè lên màn hình thật.

## Log chẩn đoán (`opendeck.log`)

Ứng dụng tự động ghi log chẩn đoán liên tục (flush mỗi dòng, tự xoay ở 5 MB thành `opendeck.log.1`, bắt panic, `JSERR`, `HTTP >= 400`, `ERR`) tại:

- **Windows:** `<dataDir>\logs\opendeck.log` (hoặc `%OPENDECK_HOME%\logs\opendeck.log` khi chạy cô lập)
- **Linux / macOS:** `<dataDir>/logs/opendeck.log`

Có thể mở nhanh bằng nút **Mở log** trên thanh tiêu đề ứng dụng, theo dõi trực tiếp bằng PowerShell: `Get-Content "<dataDir>\logs\opendeck.log" -Wait -Tail 50`, hoặc tắt bằng biến môi trường `OPENDECK_LOG=0`.

## Phím tắt khi trình chiếu

| Phím | Việc |
|---|---|
| `→` `↓` `PageDown` `Space` `Enter` `N` | Slide sau (hoặc bước `data-step` tiếp theo) |
| `←` `↑` `PageUp` `Backspace` `P` | Slide trước (hoặc lùi bước `data-step`) |
| `Home` / `End` | Slide đầu / cuối |
| Số rồi `Enter` | Nhảy tới slide |
| `B` / `.` | Màn đen (bấm lại để tiếp tục) |
| `W` / `,` | Màn trắng |
| `R` | Chạy lại hiệu ứng slide |
| `T` | Dừng / chạy đồng hồ |
| `G` / `-` | Mở/đóng lưới tất cả slide |
| `Q` | Chuyển trạng thái thẻ QR nổi trên màn chiếu |
| `I` | Bật/tắt chế độ tương tác trực tiếp trong slide (bấm nút/video/link) |
| `L` | Bật/tắt bút laser |
| `D` | Bật/tắt bút vẽ chú thích |
| `C` | Xoá toàn bộ nét vẽ |
| `Tab` | Đổi màn chiếu ↔ màn người trình bày (1 màn: thu nhỏ/phục hồi màn chiếu fullscreen; 2 màn: hoán đổi) |
| `Esc` | Đóng hộp thoại/popup đang mở hoặc kết thúc trình chiếu |

Khi không chiếu (ở trang bộ slide): `↑`/`↓`/`→`/`←` chọn slide, `Enter` chiếu từ slide đang chọn, `F5` bắt đầu chiếu từ đầu.
