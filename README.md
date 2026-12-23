# HTML Presenter

> **Nhánh `rust-rewrite` — OpenDeck bản Rust (`opendeck-rs/`):** Hướng dẫn dựng, cấu trúc 11 crates, log chẩn đoán và bảng phím tắt mới nhất nằm tại [`opendeck-rs/README.md`](opendeck-rs/README.md). Nhật ký thay đổi đầy đủ từ v1.0.0 đến v2.0.0-rust (PR #1–#12) nằm tại [`CHANGELOG.md`](CHANGELOG.md).

App trình chiếu slide HTML trên Đa hệ điều hành (Windows, Mac, Linux), có **màn người trình bày** giống PowerPoint:
- **Màn chiếu** (máy chiếu/TV): chỉ hiện slide, toàn màn hình, ẩn con trỏ.
- **Màn laptop**: slide hiện tại, slide tiếp theo, ghi chú, đồng hồ bấm giờ, giờ hiện tại, dải ảnh nhỏ của mọi slide.

## Cài đặt
Tải ở trang [Releases](https://github.com/antcoai/html-presenter/releases/latest):

| Máy | File |
|---|---|
| Mac chip Apple (M1 trở lên) | `HTML-Presenter-mac-arm64.dmg` |
| Mac chip Intel | `HTML-Presenter-mac-x64.dmg` |
| Windows 10/11 | `HTML-Presenter-win-x64.exe` |
| Linux | `HTML-Presenter-linux-x86_64.AppImage` (Ubuntu mới cần `sudo apt install libfuse2t64`) |

App chưa có chữ ký số nên lần đầu mở máy sẽ cảnh báo:
- **Mac:** kéo app vào **Applications**, mở một lần, rồi vào *Cài đặt hệ thống → Quyền riêng tư & Bảo mật → Vẫn mở*. Nếu báo *"bị hỏng"*, chạy `xattr -cr "/Applications/HTML Presenter.app"` trong Terminal.
- **Windows:** ở bảng SmartScreen bấm **More info → Run anyway**.

## Trình chiếu
1. **Mở gói** (⌘O) hoặc kéo thả thư mục / file .zip vào cửa sổ.
2. Cắm máy chiếu. Trong *Cài đặt hệ thống → Màn hình*, chọn **Mở rộng** (không chọn *Phản chiếu/Mirror*).
3. Bấm **Trình chiếu từ đầu** (⌘⇧↵ hoặc F5), hoặc **Từ slide này** (⌘↵, nhấp đúp vào slide).
   Slide tự lên màn ngoài, màn người trình bày nằm ở laptop. Muốn chọn màn khác thì bấm **Màn chiếu ▾**.

| Phím | Việc |
|---|---|
| → ↓ Space PageDown Enter N, nhấp chuột | Slide sau |
| ← ↑ PageUp Backspace P, nhấp chuột phải | Slide trước |
| Gõ số + Enter | Tới slide đó |
| Home / End | Slide đầu / cuối |
| B hoặc `.` | Màn đen (bấm lại để tiếp tục) |
| W hoặc `,` | Màn trắng |
| R | Chạy lại hiệu ứng slide |
| G | Xem tất cả slide |
| Tab | Chỉ có 1 màn hình: đổi qua lại giữa màn chiếu và màn người trình bày. Có 2 màn: hoán đổi hai màn |
| Esc | Kết thúc trình chiếu |

Bút trình chiếu (Logitech, Kensington…) gửi PageDown/PageUp/B/Esc nên dùng được ngay.
Âm thanh/video chỉ phát ở màn chiếu, màn người trình bày tắt tiếng.
Cắm hay rút máy chiếu khi đang chiếu: app tự chuyển màn, giữ nguyên slide đang chiếu.

## Chỉnh sửa slide (kiểu Canva)

Mở gói → bấm **Chỉnh sửa** (hoặc ⌘E). Mọi thay đổi ghi thẳng vào file HTML của slide (chỉ sửa đúng đoạn bị đổi), bản gốc được sao lưu trong `.hp-backup/`.

| Thao tác | Cách làm |
|---|---|
| Chọn khối | Nhấp; nhấp tiếp để vào khối bên trong; ⌘/Ctrl+nhấp chọn thẳng phần tử sâu nhất; Esc lên khối cha |
| Sửa chữ | Nhấp đúp (hoặc Enter); Enter xuống dòng; Esc/nhấp ra ngoài để xong |
| Di chuyển / đổi cỡ | Kéo khối (Shift: đi thẳng hàng), mũi tên dịch 1px (Shift 10px); kéo tay nắm ở góc/cạnh |
| Xoá / nhân bản | Delete · ⌘/Ctrl+D |
| Hoàn tác / làm lại | ⌘/Ctrl+Z · ⌘/Ctrl+⇧Z |
| Thuộc tính | Bảng bên phải: vị trí, cỡ, chữ, màu theo bảng màu của bộ slide, nền, bo góc, độ mờ, ảnh, số đếm |
| Xuất hiện | Kiểu (`data-a`), thứ tự (`--d`), bắt đầu sau (giây), thời lượng, kiểu chuyển động (mượt, đều, nảy, lò xo…), nút **Xem thử**. Thanh tiến độ (`.bar-fill`) và nét vẽ (`.draw`) chỉnh được thời gian như vậy |
| Nhảy số | Giá trị, số lẻ, thời gian chạy, bắt đầu sau, chữ đứng trước/sau, dấu ngăn hàng nghìn (cần `deck.js` mới — xem dưới) |
| Chuyển động lặp | Phóng chậm, nhấp nhô, nhịp sáng, xoay chậm (chỉ hiện các kiểu bộ slide có) + thời gian một vòng |
| Chuyển slide | Không chọn khối → bảng Slide: tiêu đề, ghi chú, hiệu ứng chuyển (mờ dần / trượt / phóng to / không) và thời lượng, nền tối, chân trang |
| Header / footer dùng chung | Chọn khối nằm trực tiếp trên slide → **⇆ Dùng chung cho mọi slide**: khối được chép sang mọi slide (gắn `data-shared`). Sửa chữ, màu, vị trí… ở một slide thì các slide khác đổi theo; ⌘/Ctrl+Z hoàn tác cả nhóm. Slide không cần (bìa, cảm ơn): **Gỡ liên kết ở slide này** hoặc Delete. Bản đã bị sửa riêng ở nơi khác thì không bị đè, bấm **Đồng bộ lại mọi slide** để ghi đè. Khối giống hệt nhau sẵn có ở nhiều slide được gợi ý **Liên kết** ở bảng Slide. Số trang trong khối: `<b data-page></b>` / `<span data-pages></span>` |
| Chữ chung của bộ slide | Tên bài ở chân trang và chữ `data-cfg` sửa thẳng trong bảng thuộc tính, ghi vào `assets/config.js` (`DECK`), mọi slide đổi theo. Nhấp vào chân trang tự tạo để tới ô **Tên bài** |
| Component | Tab **Thành phần**: chèn khối có sẵn; chọn một khối → **Lưu khối này thành component** để dùng lại ở slide/bộ khác |
| Quản lý slide | Cột trái: thêm, nhân bản, xoá, kéo thả đổi thứ tự (ghi vào `deck.json` hoặc `assets/config.js`) |

**An toàn khi sửa:**
- Chữ do script của slide tạo ra lúc chạy (gõ chữ, chữ đổi theo ảnh…) bị khoá, không ghi đè vào file.
- Nếu file slide bị sửa ở nơi khác (tab/cửa sổ khác, VS Code), thao tác cũ bị từ chối và trình sửa tự tải lại; hoàn tác cũng không đè lên thay đổi bên ngoài.
- Ô "Class"/"CSS inline" hiện giá trị trong file, không phải giá trị script đã đổi khi chạy.

**deck.js đời 2** (`window.DECK_RUNTIME = 2`): nhảy số hiểu thêm `data-dur`, `data-start` (giây), `data-prefix`, `data-suffix`, `data-group="0"`. Bộ slide cũ vẫn chạy; chép `assets/deck.js` từ mẫu trong skill để dùng các cài đặt này.

**Trình chiếu mượt:** slide kế tiếp được tải sẵn nên bấm next hiện ngay; ô "slide tiếp theo" và ảnh nhỏ (bản web) tự đóng băng sau khi hiện; app Mac tạm dừng chụp ảnh thu nhỏ trong lúc trình chiếu. Trường `transitionDuration` (giây) trong `deck.json`/`SLIDES` đặt thời lượng chuyển slide.

Gói mở từ `.zip` được sửa trên bản giải nén tạm: bấm **Lưu .zip** để giữ lại. Bản localhost cũng có trình sửa (nút **Chỉnh sửa** ở trang chính); **Lưu .zip** ở đó ghi `<tên>.zip` cạnh thư mục gói.

## Trợ lý AI (Claude, ChatGPT)

Trong trình sửa, khung **Trợ lý AI** nằm ở cột phải (tab cạnh **Thuộc tính**), kèm thanh chat dưới slide: gõ yêu cầu ở đó, trang đang mở tự đính kèm. Ở màn chính có ô **Tạo bài trình bày bằng AI**. Trợ lý tạo slide theo chuẩn trong `src/ai/chuan/`, tự chụp ảnh xem lại, và sửa thẳng vào bộ slide.

- **Kết nối:** cần cài Claude CLI (`npm install -g @anthropic-ai/claude-code`) hoặc Codex CLI cho ChatGPT (`npm install -g @openai/codex`). Bấm ⚙ để đăng nhập bằng gói Claude/ChatGPT, thêm nhiều tài khoản, hoặc nhập khoá API. Tài khoản hết lượt thì tự chuyển sang tài khoản khác đang đăng nhập.
- **Đính kèm:** ảnh, PDF, Word, PowerPoint, Excel, văn bản (tối đa 40 MB). PDF dạng ảnh quét không đọc được chữ.
- **Hoàn tác lượt này:** trả mọi slide về trước lượt đó (dùng được tới khi tắt app). Ctrl/⌘Z vẫn hoàn tác từng slide.
- **An toàn:** trợ lý chỉ có bộ công cụ làm slide và tìm web, không chạy lệnh, không đọc file máy; không thêm được script, iframe hay tài nguyên Internet vào slide; không đè lên chỗ người dùng vừa sửa tay. Nội dung slide và file đính kèm mà trợ lý đọc được gửi tới Anthropic/OpenAI.
- Bộ mới nằm ở `Documents/HTML Presenter/` (app) hoặc `<thư mục gốc>/bo-slide-ai/` (bản web). Trò chuyện và khoá API lưu trên máy, quyền chỉ chủ máy đọc.

Mã nguồn: `src/ai/` (`service.js` điều phối, `tools.js` bộ công cụ, `run.js` chạy CLI, `guard.js` kiểm nội dung), giao diện `src/ui/ai.js`.

## Tạo video từ slide

Mở bộ slide → **Tạo video**. Lời đọc lấy sẵn từ ghi chú từng slide, sửa được ngay tại chỗ hoặc bấm **Viết lời bằng AI**; chọn giọng, nghe thử, rồi bấm **Tạo video**. Kết quả là MP4 1080p, 30 khung/giây, giữ nguyên hiệu ứng và chuyển slide, có phụ đề (tắt được). Âm thanh của video nhúng trong slide không được đưa vào.

- **Giọng đọc:** Blaze TTS. Khoá lấy từ biến `BLAZE_TTS_KEY`, khoá nhập trong app, hoặc `~/.config/blaze-tts.key`. Lời đọc được gửi tới Blaze. Đoạn đã đọc được nhớ lại nên làm lại video không tốn thêm lượt.
- **Cần ffmpeg.** Bản cài tự kèm theo; chạy từ mã nguồn thì cài ffmpeg trên máy (Mac: `brew install ffmpeg`). Bản web cần thêm Chrome/Edge.
- Lúc quay, slide không tải được tài nguyên từ Internet. Mỗi lúc làm một video, các video sau xếp hàng.

**Trang cá nhân** (bấm logo ▶) có hai mục **Slides** và **Videos**: xem, tải về, đổi tên, sửa lời, làm lại, xoá.

Mã nguồn: `src/video/` (`service.js` điều phối, `blaze.js` giọng đọc, `plan.js` thời lượng và phụ đề, `render.js` + `clock.js` quay slide).

## Xuất ra PDF, PowerPoint, HTML

Bấm **Xuất** trên thanh trên cùng:

| Kiểu | Dùng khi | Lưu ý |
|---|---|---|
| PDF | in, gửi qua mail | hình y như slide, tìm và sao chép được chữ; không có hiệu ứng |
| PowerPoint | cần sửa chữ trong PowerPoint | hình nền là ảnh, chữ là ô chữ sửa được, có ghi chú người nói. Chữ tô dải màu, chữ xoay vẫn là ảnh. Máy mở file cần cài font của bộ slide, không thì chữ rộng hẹp hơi khác |
| Một file HTML | mở trên máy bất kỳ | giữ nguyên hiệu ứng và video, không cần mạng; phím ← →, F toàn màn hình |

## Đăng nhập (bản web)

Lần đầu mở http://localhost:4100 sẽ tạo **tài khoản quản trị** (chỉ tạo được ngay trên máy chạy app). Quản trị viên bấm vào tên mình để thêm người, đặt lại mật khẩu, hoặc cho phép tự đăng ký (mặc định tắt).

- Mỗi người có slide, video và bộ đang mở riêng (`<root>/nguoi-dung/<mã>/`). Quản trị viên mở được mọi gói trên máy; thành viên chỉ dùng slide của mình (tải lên .zip).
- Tài khoản lưu ở `~/.config/html-presenter/` (mật khẩu băm scrypt). Quên mật khẩu quản trị: xoá `users.json` ở đó rồi tạo lại; slide và video của quản trị viên vẫn còn.
- Cho máy khác dùng: `npm run web -- --host 0.0.0.0`, và nên đặt sau HTTPS. Trợ lý AI chỉ dùng được trên chính máy chạy app.
- App trên Mac/Linux dùng riêng cho người đang dùng máy nên không cần đăng nhập.

## Bản chạy trên trình duyệt (localhost)
Không cần cài app, chạy được trên Linux, Mac và Windows (cần Node.js):
```
npm install
npm run web -- ../cho-so/cho-so-mong-cai      # hoặc: node web/server.js <gói> --port 4100 --root <thư mục tìm gói>
```
Mở **http://localhost:4100** bằng **Chrome hoặc Edge**. Bấm **Trình chiếu**: tab hiện tại chuyển thành màn người trình bày, đồng thời một cửa sổ màn chiếu bật lên.
- Cho phép **cửa sổ bật lên (popup)** với localhost.
- Bấm **Màn chiếu ▾** để Chrome xin quyền *quản lý cửa sổ trên nhiều màn hình*. Khi được cấp quyền, cửa sổ màn chiếu tự mở trên máy chiếu. Nếu không, hãy kéo cửa sổ sang máy chiếu.
- Trong cửa sổ màn chiếu, bấm một lần (hoặc phím **F**) để chiếu toàn màn hình.
- Nút ⇄ / phím Tab trên màn người trình bày mở lại cửa sổ màn chiếu nếu lỡ đóng.
- **Mở gói…**: gõ đường dẫn, hoặc chọn từ danh sách gói tìm thấy trong thư mục `--root` (mặc định là thư mục cha của `html-presenter`).

## Chuẩn gói slide
Một **thư mục** (hoặc **.zip** của thư mục đó) có `deck.json` ở gốc. Xem ví dụ trong `goi-mau/`.

```json
{
  "title": "Tên bài trình bày",
  "size": [1920, 1080],
  "slides": [
    { "file": "slides/01-bia.html", "title": "Trang bìa", "notes": "Ghi chú người nói" },
    "slides/02-noi-dung.html"
  ]
}
```
- Mỗi slide là **một file HTML** có kích thước `size` (mặc định 1920×1080). App tự co giãn cho vừa màn và thêm viền đen nếu khác tỉ lệ.
- `title`, `notes` không bắt buộc. Nếu thiếu `title`, app lấy từ thẻ `<title>` của slide.
- Có thể viết ghi chú ngay trong slide: `<aside class="notes">…</aside>`. Phần này không hiện trên màn chiếu.
- Mọi file (ảnh, font, video) phải nằm trong thư mục gói và dùng đường dẫn tương đối. App chạy được khi không có mạng.
- **Tương thích:** gói không có `deck.json` nhưng có `assets/config.js` khai báo `window.SLIDES` (kiểu `cho-so-mong-cai`) vẫn mở được.

**Hiệu ứng vào slide (tuỳ chọn).** App tải ngầm slide kế tiếp rồi chuyển mờ dần, nên không bị nháy trắng. Muốn hiệu ứng chạy đúng lúc slide hiện ra:
```js
// trong slide
parent.postMessage({ deck: 'ready' }, '*');            // khi đã tải xong (sau document.fonts.ready)
addEventListener('message', e => { if (e.data?.deck === 'play') chayHieuUng(); });
parent.postMessage({ deck: 'nav', delta: 1 }, '*');    // (tuỳ chọn) slide tự yêu cầu sang trang
```
Slide không làm theo giao thức này vẫn chiếu bình thường.

## Phát triển
```
npm install
npm start                # trên Linux (Ubuntu) dùng: npx electron . --no-sandbox
npm test                 # test phần đọc gói, chọn màn hình, phím tắt
npm run dist:mac         # build .zip cho Mac (arm64 + x64), chạy được trên Linux
```
Tự kiểm tra không cần màn hình (vẽ ngoài màn hình, chụp ảnh các màn):
`HP_SHOT=/tmp/shots npx electron . --no-sandbox ../cho-so/cho-so-mong-cai`

Mã nguồn: `src/main.js` (cửa sổ, màn hình, phím, giao thức `deck://`), `src/lib/` (đọc gói, chọn màn, phím), `src/ui/` (home, audience, presenter).
