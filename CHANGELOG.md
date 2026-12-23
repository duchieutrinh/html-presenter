# Nhật ký thay đổi (Changelog)

Mọi thay đổi đáng chú ý của **OpenDeck (HTML Presenter)** được ghi lại tại đây theo định dạng [Keep a Changelog](https://keepachangelog.com/vi/1.1.0/).

> Ghi chú nhánh: Nhánh `rust-rewrite` phát triển bản **OpenDeck Rust (`opendeck-rs/`)** song song với bản Electron `v1.4.0` tham chiếu. Các mục dưới đây phản ánh chính xác toàn bộ thay đổi đã hợp nhất từ **PR #1 đến PR #11** cùng các nhánh xếp chồng hiện tại **PR #12** và **PR #13**.

---

## [2.0.0-rust (Unreleased)] - 2026-12-23

Bản viết lại hoàn chỉnh bằng **Rust (`opendeck-rs/`, 11 crates: `deck`, `present`, `bridge`, `remote`, `gamma`, `capture`, `export`, `edit`, `ai`, `relay`, `opendeck`)**, giao diện gốc **Iced**, webview hệ điều hành (**wry / WebView2 / WebKitGTK**) và nhân chỉnh sửa/trình chiếu biên dịch **Rust → WebAssembly (`crates/bridge`)**.

### Cộng tác trực tiếp trên trình sửa (`Co-Space-Design` v2) — PR #13 (`feat/rs-collab-editor`)
- **WebSocket thời gian thực phía desktop (`remote::collab`, `collabctl.rs`):** bổ sung `CollabWsStatus`, `CollabWsEvent`, `CollabWsHandle`, `spawn_collab_ws` (tự nối lại theo backoff `1s → 15s`, ping mỗi `20s`, dừng hẳn khi HTTP `403`/`404` hoặc đóng app), hàm thuần `apply_event(&mut CollabSnapshot, &SlideEvent)` và ưu tiên WS kèm fallback HTTP tự động.
- **Huy hiệu khoá slide & góp ý trên ảnh thu nhỏ (`ui/editview.rs`, `ui/deckview.rs`, `ui/collab.rs`):** gắn huy hiệu góc dưới-trái (`Bạn` xanh lá, `<tên ≤10>` vàng hổ phách, số góp ý đang mở `N` xanh dương) không đè lên dấu chọn nhiều `✓` hay nút rê chuột. Thêm nút **Ghim góp ý** trên `edit_header()` khi đang kết nối và thanh cảnh báo không chặn kèm nút 1 chạm **Xin mở khoá** gọn trong thanh trạng thái cố định `EDIT_STATUS` (`26px`, không xô lệch vùng WebView2 `layout::edit_view`).
- **Lớp ghim góp ý trực tiếp trên canvas (`edit.html`, `crates/bridge/src/editor/pins.rs`):** thêm `#pinLayer` và `#pinModeLayer` (`#pinModeHint`, `#pinComposer`) tỉ lệ theo `--k`, tự lật thẻ bình luận trái/lên khi sát mép, hỗ trợ lệnh `setPins` / `beginPinMode` / `cancelPinMode` / `focusPin`, IPC `collab-pin-add` / `collab-pin-resolve`, và nhấp toạ độ `(x, y)` trong hộp thoại Cộng tác để nhảy thẳng tới ghim.
- **Tự đồng bộ `<ghi-nho>` & `AiTurnSummary` hai chiều (`crates/ai/src/service.rs`, `collabctl.rs`, `app.rs`, `ui/collab.rs`):** thêm `AiService::set_brief_from_shared(upd, emit)` (tránh vòng lặp phản xạ WS), bộ chuyển đổi hai chiều `format_local_brief` ↔ `parse_shared_brief_markdown`, công tắc **Tự đồng bộ `<ghi-nho>` & lượt AI**, và **sửa lỗi `LoadLastAiTurn`** (`crates/ai` lưu lượt AI với `role == "ai"` và chữ trong `parts[t=="text"]`, không phải `role == "assistant"`).

### Đa ngôn ngữ slide không phá huỷ & ổn định Windows / Fullscreen — PR #12 (`feat/rs-i18n-slides`)
- **File dịch sidecar `i18n/<lang>.json` (`edit::i18n`, `ai::i18n`, `web.rs`, `i18nctl.rs`, `ui/i18n.rs`):** tạo khung dịch 0 token giữ nguyên 100% file HTML gốc, hỗ trợ dịch bằng AI theo từng ngôn ngữ (`en`, `ja`, `ko`, `zh`...), trình sửa bản dịch song ngữ ngay trong ứng dụng (không tự mở trình soạn thảo JSON bên ngoài).
- **Đa ngôn ngữ xuyên suốt màn Sửa, Diễn giả và Khán giả QR (`remote` `SlideTranslator`, `watch.html`, `presenter.html`, `PPop::I18n`):** diễn giả bật/tắt quyền tự chọn ngôn ngữ và chọn từng ngôn ngữ mở cho khán giả; từng điện thoại khán giả tự chọn ngôn ngữ xem độc lập.
- **Tối ưu hiệu năng & bố cục:** đệm `ACTIVE_TRANS` trong RAM, làm mới chỉ `iframe` (`f.src = f.src`), thu gọn `presenter.rs::bar()`, giữ nút **Ngôn ngữ** xuyên suốt trong `edit_header()` và cố định dải cảnh báo ngôn ngữ đang xem.
- **Log chẩn đoán liên tục `crates/app/src/diag.rs`:** ghi flush từng dòng ra `<dataDir>\logs\opendeck.log` (tự xoay ở 5 MB, gắn panic hook, bắt `JSERR`/`HTTP >= 400`/`ERR`, tắt bằng `OPENDECK_LOG=0`), kèm nút **Mở log** trong header ứng dụng.
- **Khôi phục renderer & màn chiếu mặc định:** gỡ mặc định `ICED_BACKEND=tiny-skia` (do lỗi `iced_tiny_skia 0.14.1` làm mất `clip_mask` với bóng đổ), khôi phục cửa sổ `OpenDeck — Màn chiếu` không viền + `Mode::Fullscreen` mặc định (cả 1 màn hình và 2 màn hình; `Tab` thu nhỏ/phục hồi trên 1 màn hình) và bỏ qua `Msg::Resized` khi kích thước `< 1.0`.

### Co-Space-Design: cộng tác phòng slide — PR #11 (`feat/rs-collab-rooms`)
- **GĐ 3b Co-Space-Design (`crates/remote/src/collab.rs`, `crates/relay/src/collab.rs`, `crates/app/src/collabctl.rs`, `crates/app/src/ui/collab.rs`):** bổ sung `SyncEngine`, cơ chế khoá/nhường khoá theo slide (kèm xin mở khoá), góp ý ghim theo toạ độ `(x, y)` trên slide, chia sẻ `<ghi-nho>` (`SharedBrief`) và tóm tắt lượt AI (`AiTurnSummary`) qua `opendeck-relay` (`/api/rooms/{id}/collab/ws`).

### 5 mẫu slide chuẩn, đặt trực tiếp `(x, y)` & Cài đặt Theme — PR #10 (`feat/rs-templates-dnd`)
- **Tạo slide từ 5 mẫu chuẩn (0 token):** chọn mẫu nhanh ngay trên Trang chủ không cần prompt hay API key, áp dụng được bảng màu Brand Kit đang chọn.
- **Đặt thành phần trực tiếp `(x, y)` trên canvas (`crates/bridge/src/editor/place.rs`):** kéo hoặc chọn thành phần rồi chấm đặt trực tiếp đúng toạ độ mong muốn trên slide.
- **Gom Theme vào Cài đặt (`ui/shell.rs`, `ui/settings.rs`):** chuyển bộ chọn 5 theme giao diện vào hộp thoại **Cài đặt** cùng tuỳ chọn vị trí thanh rail.

### Thanh rail co dãn, trang Kho & Brand Kit, AI Brand Kit Studio — PR #9 (`feat/rs-kit-studio-rail`)
- **Thanh rail kéo co dãn Trái/Phải + nút Cài đặt:** người dùng tự kéo độ rộng (tự hiện nhãn khi mở rộng) và chọn đặt rail cạnh trái hoặc phải ngay trong **Cài đặt**.
- **Trang Kho & Brand Kit (`ui/vault.rs`):** lối tắt mở kho lưu trữ tài liệu, khối HTML/SVG và Team Brand Kit nằm ngay dưới mục **Videos của tôi** trên thanh rail.
- **AI Brand Kit Studio:** hỗ trợ xây dựng gói Brand Kit `.odkit` mới cùng trợ lý AI.

### Team Brand Kits (`.odkit`) — PR #8 (`feat/rs-brand-kits`)
- **GĐ 3a Team Brand Kits:** hỗ trợ định dạng gói thương hiệu `.odkit` trên app, tích hợp Kho tài sản và endpoint `/api/kits` trên `opendeck-relay`.

### AI Co-pilot diễn giả, sửa lỗi 403 QR khán giả & đồng bộ 2 chiều — PR #7 (`feat/rs-presenter-copilot`)
- **GĐ 2c AI Co-pilot gợi ý Q&A thủ công trên màn diễn giả:** gợi ý câu trả lời dựa trên ngữ cảnh slide mà khán giả đang nhìn khi gửi câu hỏi (hoạt động hoàn toàn sau cánh gà).
- **Sửa lỗi 403 màn đen trên QR khán giả:** khắc phục kiểm tra mã truy cập cho tài nguyên slide trong đường dẫn khán giả.
- **Đồng bộ 2 chiều máy tính ↔ điện thoại diễn giả:** diễn giả di chuyển xa máy tính vẫn điều khiển slide, chọn AI gợi ý trả lời câu hỏi và duyệt/chiếu câu hỏi Q&A lên màn chiếu.

### Skill Hub trên `opendeck-relay` — PR #6 (`feat/rs-relay-skill-hub`)
- **GĐ 2b Skill Hub:** xây dựng kho kỹ năng cộng đồng trên `opendeck-relay` với SQLite WAL/FTS5, khoá UUIDv7, 3 trait lưu trữ và trang kiểm duyệt `/admin`.

### Hybrid Smart Routing & đồng hồ token offline — PR #5 (`feat/rs-smart-router`)
- **GĐ 2a Hybrid Smart Routing:** định tuyến AI lai với 2 slot model, bộ đếm token offline và modal xác nhận trước khi gửi lượt tốn phí.

### Skill Sandbox/Eval & Kho tài sản offline (Asset Vault) — PR #4 (`feat/rs-sandbox-vault`)
- **GĐ 1c Skill Sandbox/Eval trong RAM & Asset Vault offline:** chạy thử/đánh giá kỹ năng an toàn trong bộ nhớ, quản lý kho tài sản offline và tự động đề xuất các khối HTML/SVG đẹp từ slide đang mở hoặc lượt AI để lưu vào kho (0 token).

### GĐ 1a + 1b (24 skill), nhập PPTX v2, tương tác slide/video 2 màn hình — PR #3 (`feat/rs-spell-review`)
- **Rà soát chính tả & bố cục (GĐ 1a)** kèm thư viện **24 skill chuyên sâu (GĐ 1b)** và sửa lỗi focus trên Windows.
- **Sửa AI `deck.json`, nâng cấp nhập PowerPoint (`.pptx` v2)** và đồng bộ tương tác slide/video giữa hai màn hình.
- **Sửa lỗi màn đen WebAssembly (`RefCell`)** khi nạp slide trong trình sửa.

### Multi-AI REST API & 5 theme Sáng/Tối động — PR #2 (`feat/rs-multi-ai-themes`)
- Chuyển đổi toàn bộ tính năng v1.4.0 sang Rust: kết nối trực tiếp API OpenAI / Gemini / Claude / Ollama và 5 bảng màu giao diện Sáng/Tối động.

### Nền tảng Windows WebView2 & `opendeck-relay` — PR #1 (`opendeck-dev`)
- **Hỗ trợ Windows chính thức:** WebView2, quản lý đa màn hình Win32 + bù DPI, chạy CLI nền không chớp cửa sổ, sửa tooltip màn diễn giả và thêm CI (cài `poppler-utils` / `poppler` cho `pdftotext`).
- **Máy chủ phòng `opendeck-relay` (`crates/relay`):** tạo/quản lý phòng, QR do máy chủ cấp, mở/khoá/hạn dùng, trang `/admin`, chuyển tiếp điện thoại tới app qua WebSocket, trang xem cài được (PWA).
- **Trình sửa slide Rust (`crates/bridge/src/editor`), khung sửa, xuất PDF/PPTX/HTML, tạo video và thanh tiêu đề tuỳ biến:** hoàn thiện parity với bản Electron, thêm nút cửa sổ trong header, QR bo tròn mức sửa lỗi M, và tự động lưu/cập nhật thẻ Video.

---

## [1.4.0] - 2026-12-11

Bản nâng cấp lớn **Trợ lý AI Thế hệ mới (Đa nền tảng, Dễ dùng 1-chạm, Offline-first)** qua 4 cột mốc:

### Mốc 1 — Đa AI qua API trực tiếp & Trình cài đặt 3 bước dễ dùng
- **Hỗ trợ API trực tiếp không cần cài CLI (`src/ai/api-runner.js`, `src/ai/accounts.js`):** Kết nối **Google Gemini** (`gemini-2.5-flash` / `gemini-2.5-pro`), **Anthropic Claude API**, **OpenAI / OpenRouter / DeepSeek** và AI chạy cục bộ offline miễn phí **Ollama / LM Studio** bằng `fetch()` thuần (không thêm dependency).
- **Trình cài đặt AI thống nhất 3 tab (`src/ui/ai-settings.js`):** Chọn nhanh *API Key (Gemini / ChatGPT / Claude)*, *AI Offline (Ollama / tuỳ chỉnh)* hoặc *CLI trên máy*, kèm nút **Kiểm tra kết nối** và **Tải danh sách model**.
- **Bảo mật tương thích Electron 45+ (`src/ai/secret.js`):** Mã hoá API key bất đồng bộ bằng `safeStorage.*Async`, không còn cảnh báo deprecation khi khởi động.

### Mốc 2 — Cầu nối Web AI 0 đồng & 16 bố cục chuẩn offline
- **Bộ dựng slide an toàn 16 bố cục (`src/ai/render16.js`):** Sinh slide từ JSON gọn hoặc Markdown (tự động chống XSS, tương thích hoàn toàn `checkSlide` và `loadDeck`).
- **Dùng Web AI miễn phí (`src/ai/webprompt.js`, `src/ui/web-ai.js`):** Tạo câu lệnh chuẩn theo phong cách & file đính kèm để dán vào ChatGPT / Gemini / Claude bản web miễn phí, rồi dán kết quả về app để dựng bài ngay lập tức.
- **Tạo mẫu offline 1 chạm (`createStyledTemplate`):** Mở ngay bộ slide 5 trang theo 6 phong cách cài sẵn mà không cần internet hay API key.

### Mốc 3 — Duyệt dàn ý trước khi vẽ, Hiệu ứng `data-step` & Rà soát cả bài
- **Xem trước & chỉnh sửa dàn ý (`src/ai/outline.js`, `src/ui/outline-dlg.js`):** Công tắc **Duyệt dàn ý** ngay trang chủ cho phép thêm, xoá, đổi thứ tự và chọn **⚡ Dựng nhanh 1 giây** hoặc **✨ Dựng chi tiết bằng AI**.
- **Thao tác nhanh trong trình sửa (`src/ui/ai.js`, `src/ai/service.js`):** Thêm nút **Mở từng bước** (gắn `data-step` mở dần theo nhịp nói) và **Rà soát cả bài** (quét tràn chữ, chồng lấn, thiếu ghi chú với 0 token AI rồi mới gửi AI sửa đúng trang lỗi).

### Mốc 4 — Vẽ hình minh hoạ AI, Chuẩn bị Live Poll / Q&A & Màn người trình bày 1 chạm
- **Vẽ ảnh minh hoạ AI offline (`src/ai/imagegen.js`, `generate_image`):** Tự động mượn khoá Gemini (`gemini-2.5-flash-image`) hoặc OpenAI (`gpt-image-1`) đang có sẵn để tạo ảnh lưu vào `assets/img/` (hoàn tác được cả lượt); tự động chuyển sang vẽ SVG nội tuyến theo bảng màu slide nếu chưa có khoá vẽ ảnh.
- **Chuẩn bị tương tác khán giả & Canh giờ nói (`src/lib/engage.js`, `engage.json`, `save_polls`, `save_qa_prep`):** Thêm các nút **Vẽ ảnh minh hoạ**, **Tạo Poll & Q&A**, **Canh giờ nói** trong Editor. Khi trình chiếu (`src/ui/presenter.js`), diễn giả thấy **Bình chọn đã chuẩn bị sẵn (1 chạm mở ngay)**, **Gợi ý trả lời Q&A theo slide**, và **Đồng hồ đếm ngược theo kịch bản AI**.

### Giao diện & Trải nghiệm (UI/UX)
- **Bố cục Trang chủ gọn gàng chống rớt dòng & 5 Theme Sáng/Tối (`src/ui/theme.js`, `src/ui/home.html`, `src/ui/editor.html`, `src/ui/app.css`):** Chia thanh công cụ prompt 2 cụm thẳng hàng (`white-space: nowrap`), nền dải sáng hiện đại kèm nút **Giao diện** chuyển tức thì 5 bảng màu (*Sáng ấm*, *Biển xanh*, *Rừng xanh*, *Đêm sâu*, *Hoàng hôn*) đồng bộ giữa Trang chủ và Trình sửa.

---

## [1.3.0] - 2026-12-11

Đồng bộ toàn diện nhánh `upstream/bo-phong-cach` từ tác giả gốc (`antcoai/html-presenter`) kết hợp đầy đủ các tính năng cộng đồng **v1.1–v1.2.1**.

### Điểm mới từ tác giả gốc (`upstream/bo-phong-cach`)
- **Thương hiệu & Giao diện OpenDeck (`src/ui/app.css`, `src/ui/logo.svg`, `LICENSE.md`):** giao diện sáng hiện đại với màn hình tạo bài bằng AI ngay trang chủ, thẻ ảnh bìa cho danh sách bài gần đây (`/bia/`), giữ nguyên thư mục dữ liệu người dùng cũ (`HTML Presenter` → `OpenDeck`).
- **6 phong cách slide & Kiểm tra thẩm mỹ AI (`src/ai/skills/`, `src/ai/measure.js`):** 6 bộ phong cách kèm font tiếng Việt offline, 16 bố cục chuẩn, chuyển động lò xo và kiểm tra bố cục tự động.
- **23 kỹ năng chuyên sâu cho Trợ lý AI (`src/ai/library/`, `src/ui/kynang.js`):** hỗ trợ gõ `/` chọn nhanh, tự viết hoặc nhập skill `.md`/`.zip` và đọc skill Claude/Codex trên máy.
- **Tối ưu hiệu năng & Trình sửa slide (`src/lib/thumbs.js`, `src/ui/slideview.js`, `src/ui/shrink.js`, `src/ui/editor.js`, `web/`):** cache thumbnail ra đĩa, chuyển slide mượt không nháy, ô *Tiếp theo* dùng ảnh tĩnh (`#nextImg`), tự thu nhỏ ảnh lớn khi dán/thả, thanh công cụ nổi (`qbar`), đường gióng (`#gx`/`#gy`), bản web chuyển sang WebSocket.

### Tính năng cộng đồng được giữ trọn vẹn
- Đóng gói Windows **NSIS + Portable** và liên kết file `.hpdeck` (`package.json`, `.github/workflows/build.yml`).
- Menu `⋯` ở Trang chủ & Editor để truy cập **Xuất PDF**, **Tạo mới (Starter Deck)**, **Chọn màn chiếu**, **Xem hiệu ứng**, **Lưu `.zip`**, cùng nút chuyển đổi song ngữ **VI / EN**.
- Trình chiếu nâng cao: **Dual-QR** (Khán giả `/watch` & Điều khiển), **Cloudflare Quick Tunnel**, **Q&A**, **Cảm xúc bay**, **Live Poll**, **Bút laser/vẽ**, **Đếm ngược**, **`data-step`** và chỉnh **`z-index`** trong Editor.

---

## [1.2.1] - 2026-12-11

Phiên bản vá lỗi thực chiến cho **trải nghiệm khán giả `/watch`** và **Cloudflare Quick Tunnel**, đồng thời đồng bộ thêm **Trợ lý AI & giao diện gọn** từ bản gốc (`upstream/main`).

### Sửa lỗi & Cải thiện (Fixed & Improved)

- **Sửa lỗi màn hình đen trên thiết bị khán giả (`/watch`):**
  - Nhúng mã truy cập ngay trong đường dẫn tài nguyên `/watch/<code>/deck/<deckId>/<rel>` để mọi tệp CSS/JS/ảnh/font tương đối bên trong slide (`deck.css`, `deck.js`, hình ảnh…) không còn bị HTTP `403`.
  - Bổ sung truy cập trạng thái khởi tạo tức thì `GET /watch/state`, bọc `try/catch` quanh `localStorage` cho chế độ ẩn danh, sửa căn giữa `.stage` với `translate(-50%, -50%) scale(...)`, và hỗ trợ biến thể emoji `'❤'`.
- **Đồng bộ chuyển slide & nét vẽ thời gian thực qua Internet (`HTTP Long-Polling` + `SSE`):**
  - Cloudflare Quick Tunnel (`*.trycloudflare.com`) giữ bộ đệm các chunk SSE (`/watch/events`), khiến máy khán giả không tự chuyển slide theo diễn giả. Đã bổ sung bộ đếm phiên bản (`rev`), hàng đợi nét vẽ/laser (`drawSeq`), bộ đếm thiết bị đang xem và các endpoint `GET /watch/poll`, `GET /poll`, `GET /state`.
  - Giao diện di động tự động dùng Long-Polling khi chạy qua `*.trycloudflare.com`, tự chuyển từ SSE sang Long-Polling ở mạng LAN nếu SSE không phản hồi sau `1.5s` hoặc im lặng quá `10s`, và đồng bộ lại ngay khi người dùng bật sáng lại màn hình (`visibilitychange` / `online`).
- **Kiểm tra sẵn sàng Cloudflare Quick Tunnel (`src/lib/tunnel.js`):**
  - Thêm `GET /health` trả về `200 ok`; `TunnelManager` chuyển sang `--protocol http2`, chờ `Registered tunnel connection`, kiểm tra DNS qua `1.1.1.1`/`8.8.8.8` và thăm dò HTTPS `/health` trả `200` trước khi bật mã QR công khai, kèm hiển thị trạng thái chờ chi tiết ngay trên nút bấm.
- **Hiển thị tương tác khán giả trực tiếp trên Màn người trình bày (`src/ui/presenter.*`):**
  - Bổ sung lớp cảm xúc bay (`#pReactLayer`) và thông báo câu hỏi Q&A mới (`#pToast`) kèm nút bấm 1-chạm **"Chiếu lên màn"**.
- **Đồng bộ Trợ lý AI & giao diện header gọn từ bản gốc (`antcoai/html-presenter`):** giữ trọn vẹn Trợ lý AI tích hợp sẵn trong khi vẫn bảo toàn **Tạo mới**, **Xuất PDF**, nút chuyển ngôn ngữ **VI/EN** và **Smart Guides**.

---

## [1.2.0] - 2026-12-11

Phiên bản cộng đồng lớn biến **HTML Presenter** thành nền tảng trình chiếu tương tác đa phương thức (cả tại hội trường qua Wi-Fi LAN lẫn họp online qua Internet):

### Tính năng mới (Added)

- **Hai luồng QR tách biệt: Khán giả xem trực tiếp (`/watch`) & Diễn giả điều khiển (`/?t=`)**
  - Khán giả quét mã QR trên màn chiếu để xem trực tiếp slide đang chiếu, đồng bộ từng bước `data-step` và nét vẽ/laser của diễn giả.
  - Máy chủ tự động **lọc sạch ghi chú người nói** (`notes` và `<aside class="notes">`) ở cấp server, không bao giờ lộ ra màn hình khán giả.
  - Khán giả có thể **lướt xem lại các slide đã chiếu qua** (không xem trước slide sắp tới) kèm nút **"↺ Về trực tiếp"**.
- **Nút QR nổi (Floating QR Widget) trên Màn chiếu**
  - Có 3 trạng thái: **Ẩn hoàn toàn** ↔ **Nút mờ lịch sự** (`opacity ~0.28`, kéo thả tự do tới bất kỳ vị trí nào trên màn chiếu và tự nhớ vị trí) ↔ **Thẻ mã QR mở rộng**.
  - Điều khiển đồng bộ từ **Màn chiếu** (nhấp nút hoặc phím `Q`), **Màn người trình bày**, và **Điện thoại điều khiển của diễn giả**.
- **Tương tác khán giả thời gian thực: Q&A, Cảm xúc bay & Bình chọn trực tiếp (Live Poll)**
  - **Q&A:** Khán giả gửi câu hỏi kèm tên hoặc ẩn danh (có chống spam); diễn giả **bật/tắt quyền đặt câu hỏi theo từng thời điểm**, đánh dấu *Đã trả lời*, bấm **Chiếu câu hỏi lên màn chiếu**, và **Xuất danh sách Q&A ra file Markdown (`.md`)**.
  - **Cảm xúc bay (`👍 👏 ❤️ 💡 ❓`):** Bay nhẹ ở góc màn chiếu kèm công tắc bật/tắt tức thì.
  - **Bình chọn nhanh (Live Poll):** Diễn giả tạo nhanh poll 2–4 lựa chọn, khán giả bỏ phiếu (1 phiếu/thiết bị), biểu đồ phần trăm cập nhật trực tiếp lên Màn chiếu và Màn người trình bày.
- **Chia sẻ qua Internet cho họp Online / Hybrid (`src/lib/tunnel.js`):**
  - Tích hợp **Cloudflare Quick Tunnel (`cloudflared`)** không cần tài khoản: tự phát hiện trên máy hoặc bấm 1 nút để tải tự động về thư mục dữ liệu app (~35 MB), tự động đổi cả 2 mã QR sang link `https://*.trycloudflare.com`.
  - Hỗ trợ nhập **URL công khai tùy chỉnh** (`ngrok` / `Tailscale` / VPS).
- **Tạo bộ slide mới 1-nhấp (`src/lib/starter.js`):**
  - Nút **Tạo mới** ngay trên màn hình chính sinh sẵn bộ slide mẫu chuẩn `1920×1080` đầy đủ `deck.json`, `deck.css`, `deck.js` (`DECK_RUNTIME = 2`, `data-a`, `data-step`, nhảy số) và mở thẳng vào Editor.
- **Đa ngôn ngữ Việt / Anh (`VI / EN`) (`src/ui/i18n.js`):**
  - Nút chuyển đổi ngôn ngữ tức thì ngay trên màn hình chính, áp dụng cho toàn bộ giao diện desktop, menu hệ thống và giao diện di động.

---

## [1.1.1] - 2026-12-11

### Sửa lỗi (Fixed)

- **Sửa lỗi mã QR điều khiển LAN bị trắng/mờ (`src/ui/presenter.css`, `src/lib/qrcode.js`):** quy tắc CSS toàn cục `svg { stroke: currentColor; stroke-width: 1.9 }` trong giao diện màn người trình bày đã vô tình vẽ viền xám đè lên từng ô vuông nhỏ 1×1 của mã QR. Đã đặt `stroke: none; stroke-width: 0` cả trên `.qrBox svg` lẫn inline trong `qrSvg()` và tăng vùng đệm (quiet zone) lên chuẩn 4 ô để điện thoại quét mượt ngay.
- **Sửa lỗi workflow GitHub Actions (`.github/workflows/build.yml`):** bổ sung `-- --publish never` cho `electron-builder` khi build theo tag `v*`, tránh lỗi thiếu `GH_TOKEN` trước bước upload Release.

---

## [1.1.0] - 2026-12-11

Phiên bản nâng cấp lớn bổ sung **hỗ trợ hoàn chỉnh cho Windows x64**, loạt tính năng trình chiếu chuyên nghiệp (Xuất PDF, Đếm ngược, Mở từng ý `data-step`, Bút Laser & Vẽ chú thích, Điều khiển điện thoại qua mạng LAN/QR), nâng cấp trình chỉnh sửa kiểu Canva và quy trình build tự động đa nền tảng.

### Tính năng mới (Added)

- **Hỗ trợ & đóng gói chính thức cho Windows x64 (`dist:win`)**
  - Cấu hình `electron-builder` xuất đồng thời **bộ cài đặt NSIS** (`HTML Presenter Setup 1.1.0.exe`, cho phép chọn thư mục cài đặt, tạo shortcut Desktop & Start Menu) và **bản Portable chạy ngay** (`HTML Presenter-1.1.0-portable.exe`).
  - Hỗ trợ gói slide đuôi `.hpdeck` (bản chất là file `.zip`): đăng ký `fileAssociations` với hệ điều hành để nhấp đúp file `.hpdeck` là mở thẳng ứng dụng, kèm khóa đơn thực thể (`requestSingleInstanceLock` + `second-instance`) để không mở trùng cửa sổ.
  - Tách riêng lệnh mở thư mục gói (`Ctrl+O`) và mở file `.zip` / `.hpdeck` / `deck.json` (`Ctrl+Shift+O` và liên kết trực tiếp ở màn hình chính) phù hợp hành vi hộp thoại Windows.

- **Xuất PDF trực tiếp từ ứng dụng (`src/lib/pdfexport.js`)**
  - Nút **Xuất PDF** trên màn hình chính và menu `Tệp → Xuất PDF… (Ctrl+Shift+P)`.
  - Tự động kết xuất từng slide qua cửa sổ ẩn (kích hoạt trạng thái cuối `body.go` và toàn bộ bước `data-step`), đóng gói chuẩn PDF 1.4 (`1920×1080` → `1440×810 pt`, giữ nguyên font/hiệu ứng/độ sắc nét, không phụ thuộc thư viện ngoài), hiển thị tiến độ theo từng slide.

- **Đồng hồ đếm ngược (Countdown) trên màn người trình bày**
  - Nút cài đặt đồng hồ trên thanh trên cùng của màn người trình bày cho phép chọn **Đếm xuôi (mặc định)**, các mốc đặt sẵn (5, 10, 15, 20, 30, 45 phút) hoặc nhập số phút tùy chỉnh.
  - Tự động đổi màu vàng cảnh báo khi còn ≤ 20% (hoặc ≤ 2 phút) và màu đỏ kèm dấu âm khi quá giờ.

- **Mở từng ý trong cùng 1 slide (`data-step`)**
  - Giao thức `SlideView` (`src/ui/slideview.js`) nhận tổng số bước qua `{ deck: 'ready', steps }` và đồng bộ `{ deck: 'step', step }` mỗi lần bấm Next/Prev.
  - Màn người trình bày hiển thị chỉ số `Bước X/Y` ngay cạnh số trang; trình sửa hỗ trợ đặt trực tiếp thuộc tính `Bước hiện (data-step)` và luôn hiện rõ các phần tử khi đang thiết kế.

- **Bút Laser & Vẽ chú thích trực tiếp trên màn chiếu**
  - Thêm lớp `<canvas>` phủ riêng và điểm laser đỏ đồng bộ thời gian thực giữa **màn người trình bày** và **màn chiếu** mà **không ghi sửa vào file HTML gốc của slide**.
  - Phím tắt nhanh: `L` (Bút laser), `D` (Bút vẽ với 3 màu Đỏ / Vàng / Xanh lá), `C` (Xoá toàn bộ nét vẽ), `Esc` (tắt chế độ bút trước khi thoát chiếu). Tự xoá nét vẽ khi chuyển sang slide khác.

- **Điều khiển trình chiếu từ điện thoại qua mạng LAN kèm mã QR (`src/lib/qrcode.js`, `src/lib/remote.js`)**
  - Bộ sinh mã QR thuần Node.js (ISO/IEC 18004, Byte mode, ECC-L) và máy chủ HTTP/SSE nội bộ bảo vệ bằng token ngẫu nhiên theo phiên.
  - Nút **Điện thoại** trên màn người trình bày bật/tắt điều khiển LAN, hiện mã QR và số thiết bị đang kết nối; giao diện di động hỗ trợ vuốt/chạm chuyển slide & bước, xem ghi chú, đồng hồ đếm ngược/đếm xuôi, bật màn đen/trắng và chạy lại hiệu ứng.

- **Nâng cấp trình chỉnh sửa kiểu Canva (`src/ui/editor.*`)**
  - **Căn gióng thông minh (Smart Guides):** tự hút cạnh/tâm với khung slide và các phần tử xung quanh trong bán kính `8px` kèm đường gióng trực quan (giữ `Alt` để kéo tự do không hút).
  - **Quản lý thứ tự lớp (Z-index):** thêm nút `▲ Lên` / `▼ Xuống` và ô nhập `z-index` trong bảng thuộc tính (tự bổ sung `position: relative` khi phần tử đang là `static`).
  - **Ô chỉnh `data-step`:** đặt thứ tự xuất hiện theo từng bước bấm cho mọi phần tử ngay trong bảng thuộc tính.

- **CI/CD GitHub Actions (`.github/workflows/build.yml`)**
  - Tự động chạy `npm test` trên `ubuntu-latest` và `windows-latest` cho mọi push/PR vào `main`.
  - Tự động build gói cài đặt đa nền tảng (`windows-latest`, `macos-latest`, `ubuntu-latest`) khi tạo tag `v*` hoặc kích hoạt thủ công (`workflow_dispatch`), đồng thời phát hành lên GitHub Releases.

### Cải thiện & Sửa lỗi (Changed & Fixed)

- **Xuất `.zip` đa nền tảng dạng streaming (`src/lib/deckedit.js`):** thay thế `execFileSync('zip', ...)` (vốn chỉ có trên macOS/Linux) bằng bộ ghi PKZIP thuần Node.js hỗ trợ tên tệp tiếng Việt UTF-8 (cờ `0x0800`), loại trừ `.hp-backup` và `.DS_Store`, ghi trực tiếp từng file ra đĩa (`fs.writeSync`) để không ngốn RAM với gói slide có video dung lượng lớn.
- **Sửa lỗi đa màn hình & phóng to cửa sổ trên Windows (`src/main.js`):** tự động `unmaximize()` trước khi `setBounds()` khi mở hoặc hoán đổi màn hình chiếu ↔ người trình bày; gọi `setBounds()` hai lần trên `win32` để khắc phục sai lệch tỉ lệ DPI giữa các màn hình khác nhau; ẩn hoàn toàn thanh menu trên cửa sổ màn chiếu (`autoHideMenuBar: true`, `setMenu(null)`).
- **Cập nhật thông báo & phím tắt theo hệ điều hành (`src/ui/home.js`, `src/ui/presenter.js`):** hiển thị `Ctrl+Shift+Enter / F5`, `Ctrl+Enter` và gợi ý `Win+P → Mở rộng (Extend)` trên Windows mà vẫn giữ nguyên `⌘` và hướng dẫn macOS khi chạy trên Mac.
- **Tương thích ngược macOS, Linux & bản Web:** mọi nhánh xử lý dành riêng cho Windows được tách theo `process.platform`; bổ sung fallback an toàn trong `web/hp-web.js` cho chế độ chạy trình duyệt (`npm run web`).

### Kiểm thử (Testing)

- Cập nhật `test/lib.test.js` dùng `path.resolve(...)` để chạy đúng cả dấu phân cách `\` trên Windows lẫn `/` trên macOS/Linux.
- Bổ sung kiểm thử `exportZip` tên tệp tiếng Việt UTF-8 và loại trừ `.hp-backup` trong `test/deckedit.test.js`.
- Thêm bộ test `test/features.test.js` kiểm tra: sinh PDF 1.4 (`buildPdfFromJpegs`), ma trận & SVG mã QR (`qrMatrix`, `qrSvg`), ánh xạ phím `L`/`D`/`C` (`keyAction`), và xác thực token + điều khiển HTTP/SSE của `RemoteServer`.
- Kiểm tra toàn bộ giao diện qua chế độ chụp ảnh offscreen `HP_SHOT` trên file `.exe` đã đóng gói.

---

## [1.0.0] - 2026-12-11

Phiên bản phát hành đầu tiên của **HTML Presenter**:
- Trình chiếu slide HTML `1920×1080` hai màn hình (Màn chiếu toàn màn hình & Màn người trình bày có slide hiện tại, slide kế tiếp, ghi chú, đồng hồ bấm giờ, dải ảnh nhỏ và lưới chọn slide).
- Đọc gói slide theo chuẩn `deck.json` và tương thích ngược `assets/config.js` (`window.SLIDES`).
- Trình chỉnh sửa slide trực quan kiểu Canva lưu trực tiếp vào HTML gốc (với `parse5`), hoàn tác/làm lại, sao lưu `.hp-backup/`, thư viện component và chế độ chạy web qua `localhost` (`web/server.js`).
