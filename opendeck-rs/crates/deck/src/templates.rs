//! Bộ mẫu chuẩn tạo slide mới ngay lập tức (0 token, không cần prompt người dùng).
//! Có thể truyền bảng màu & font từ một Brand Kit `.odkit` đã cài để đồng bộ nhận diện.

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplatePalette {
    pub bg: String,
    pub surface: String,
    pub ink: String,
    pub muted: String,
    pub acc: String,
    pub font: String,
}

impl Default for TemplatePalette {
    fn default() -> Self {
        Self {
            bg: "#f8fafc".into(),
            surface: "#ffffff".into(),
            ink: "#0f172a".into(),
            muted: "#475569".into(),
            acc: "#d35230".into(),
            font: "Be Vietnam Pro".into(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TemplateMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub slide_count: usize,
    pub accent_hex: &'static str,
}

pub const TEMPLATES: &[TemplateMeta] = &[
    TemplateMeta {
        id: "bia-thuyet-trinh",
        name: "Bìa thuyết trình",
        subtitle: "Bìa · Mục lục · 2 cột · Kết luận",
        slide_count: 4,
        accent_hex: "#d35230",
    },
    TemplateMeta {
        id: "bao-cao-kinh-doanh",
        name: "Báo cáo kinh doanh",
        subtitle: "KPI · So sánh · Hành động · Chốt",
        slide_count: 5,
        accent_hex: "#2563eb",
    },
    TemplateMeta {
        id: "bai-giang",
        name: "Bài giảng / Đào tạo",
        subtitle: "Mục tiêu · 3 bước · Ghi nhớ · Q&A",
        slide_count: 5,
        accent_hex: "#059669",
    },
    TemplateMeta {
        id: "pitch-dau-tu",
        name: "Pitch đầu tư",
        subtitle: "Vấn đề · Giải pháp · Lộ trình · Kêu gọi",
        slide_count: 5,
        accent_hex: "#7c3aed",
    },
    TemplateMeta {
        id: "bo-trong",
        name: "Bộ trống",
        subtitle: "1 bìa tối giản + 1 slide trống",
        slide_count: 2,
        accent_hex: "#334155",
    },
];

pub fn palette_from_brand(colors: &[String], fonts: &[String], fallback_acc: &str) -> TemplatePalette {
    let mut p = TemplatePalette { acc: fallback_acc.to_string(), ..Default::default() };
    let clean = |s: &str| {
        let t = s.trim();
        let h = t.strip_prefix('#').unwrap_or(t);
        ((h.len() == 3 || h.len() == 6) && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("#{h}"))
    };
    let valid: Vec<String> = colors.iter().filter_map(|c| clean(c)).collect();
    if let Some(c0) = valid.first() {
        p.ink = c0.clone();
    }
    if let Some(c1) = valid.get(1) {
        p.bg = c1.clone();
    }
    if let Some(c2) = valid.get(2) {
        p.acc = c2.clone();
    } else if valid.len() == 2 {
        p.acc = valid[0].clone();
    }
    if let Some(f) = fonts.first().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        p.font = f.replace('"', "").replace('\'', "");
    }
    p
}

fn page_html(title: &str, pal: &TemplatePalette, body_inner: &str, notes: &str) -> String {
    let ff = format!("\"{}\", -apple-system, BlinkMacSystemFont, \"Segoe UI\", system-ui, sans-serif", pal.font);
    format!(
        r##"<!doctype html>
<html lang="vi">
<head>
<meta charset="utf-8">
<title>{title}</title>
<style>
  :root {{ --bg:{bg}; --surface:{surf}; --ink:{ink}; --muted:{mut}; --acc:{acc}; }}
  * {{ box-sizing: border-box; }}
  html, body {{ margin: 0; width: 1920px; height: 1080px; overflow: hidden; background: var(--bg); color: var(--ink); font-family: {ff}; }}
  .stage {{ position: relative; width: 1920px; height: 1080px; padding: 92px 116px; display: flex; flex-direction: column; justify-content: center; background: var(--bg); }}
  .kicker {{ font-size: 26px; font-weight: 700; letter-spacing: .08em; text-transform: uppercase; color: var(--acc); margin-bottom: 20px; }}
  h1 {{ font-size: 92px; line-height: 1.08; margin: 0 0 28px; font-weight: 800; letter-spacing: -.02em; }}
  h2 {{ font-size: 58px; line-height: 1.15; margin: 0 0 42px; font-weight: 800; letter-spacing: -.015em; }}
  p {{ font-size: 32px; line-height: 1.48; margin: 0; color: var(--muted); }}
  .bar {{ width: 96px; height: 10px; border-radius: 99px; background: var(--acc); margin: 0 0 36px; }}
  .grid2 {{ display: grid; grid-template-columns: 1fr 1fr; gap: 40px; }}
  .grid3 {{ display: grid; grid-template-columns: repeat(3, 1fr); gap: 36px; }}
  .card {{ background: var(--surface); border: 2px solid rgba(15,23,42,.1); border-radius: 26px; padding: 40px; box-shadow: 0 12px 30px rgba(15,23,42,.06); }}
  .card h3 {{ font-size: 34px; margin: 0 0 14px; font-weight: 700; color: var(--ink); }}
  .kpi {{ font-size: 78px; font-weight: 800; color: var(--acc); line-height: 1.05; margin-bottom: 12px; }}
  .step-num {{ display: inline-flex; align-items: center; justify-content: center; width: 64px; height: 64px; border-radius: 18px; background: var(--acc); color: #fff; font-size: 32px; font-weight: 800; margin-bottom: 22px; }}
  ul {{ margin: 0; padding-left: 34px; font-size: 30px; line-height: 1.65; color: var(--muted); }}
  aside.notes {{ display: none; }}
</style>
</head>
<body>
<section class="stage">
{body_inner}
</section>
<aside class="notes">{notes}</aside>
</body>
</html>
"##,
        bg = pal.bg,
        surf = pal.surface,
        ink = pal.ink,
        mut = pal.muted,
        acc = pal.acc,
    )
}

struct SlideDef {
    file: &'static str,
    title: &'static str,
    notes: &'static str,
    body: String,
}

fn build_slides(template_id: &str) -> (&'static str, Vec<SlideDef>) {
    match template_id {
        "bao-cao-kinh-doanh" => (
            "Báo cáo kinh doanh",
            vec![
                SlideDef {
                    file: "slides/01-bia.html",
                    title: "Trang bìa",
                    notes: "Mở đầu báo cáo: nêu rõ giai đoạn đánh giá và 1 kết luận quan trọng nhất.",
                    body: r#"<div class="bar"></div><div class="kicker">Báo cáo định kỳ · Q4</div><h1>Tổng kết Kết quả Kinh doanh</h1><p>Người trình bày · Phòng ban · Tháng / Năm</p>"#.into(),
                },
                SlideDef {
                    file: "slides/02-kpi.html",
                    title: "Chỉ số chính (KPI)",
                    notes: "Điểm qua 3 con số nổi bật nhất, tránh đọc từng dòng bảng Excel.",
                    body: r#"<div class="kicker">Hiệu suất chính</div><h2>3 chỉ số nổi bật trong kỳ</h2><div class="grid3"><div class="card"><div class="kpi">+24%</div><h3>Tăng trưởng doanh thu</h3><p>So với cùng kỳ năm trước</p></div><div class="card"><div class="kpi">94%</div><h3>Tỷ lệ giữ chân khách</h3><p>Khách hàng gia hạn hợp đồng</p></div><div class="card"><div class="kpi">1.2k</div><h3>Khách hàng mới</h3><p>Vượt 18% so với mục tiêu quý</p></div></div>"#.into(),
                },
                SlideDef {
                    file: "slides/03-so-sanh.html",
                    title: "So sánh Trước / Sau",
                    notes: "Làm rõ điều gì đã thay đổi và nguyên nhân cốt lõi.",
                    body: r#"<div class="kicker">Phân tích</div><h2>Chuyển dịch trước và sau tối ưu</h2><div class="grid2"><div class="card"><h3>Trước đây</h3><ul><li>Quy trình xử lý thủ công 3 ngày</li><li>Báo cáo phân tán nhiều file</li><li>Tỷ lệ chuyển đổi 12%</li></ul></div><div class="card"><h3>Hiện tại</h3><ul><li>Tự động hoá hoàn tất trong 4 giờ</li><li>Dữ liệu tập trung thời gian thực</li><li>Tỷ lệ chuyển đổi đạt 21%</li></ul></div></div>"#.into(),
                },
                SlideDef {
                    file: "slides/04-ke-hoach.html",
                    title: "Kế hoạch hành động",
                    notes: "Gắn rõ người phụ trách và thời hạn cho từng bước.",
                    body: r#"<div class="kicker">Hành động tiếp theo</div><h2>3 ưu tiên cho quý tới</h2><div class="grid3"><div class="card"><div class="step-num">1</div><h3>Mở rộng kênh</h3><p>Triển khai đối tác khu vực phía Nam</p></div><div class="card"><div class="step-num">2</div><h3>Tối ưu chi phí</h3><p>Chuẩn hoá quy trình vận hành lõi</p></div><div class="card"><div class="step-num">3</div><h3>Đào tạo đội ngũ</h3><p>Nâng chuẩn tư vấn & chăm sóc khách</p></div></div>"#.into(),
                },
                SlideDef {
                    file: "slides/05-ket-luan.html",
                    title: "Kết luận",
                    notes: "Chốt lại thông điệp chính và mở phần thảo luận.",
                    body: r#"<div class="bar"></div><div class="kicker">Tổng kết</div><h1>Cảm ơn &amp; Thảo luận</h1><p>Hãy đặt câu hỏi hoặc góp ý trực tiếp cho phần kế hoạch quý tới.</p>"#.into(),
                },
            ],
        ),
        "bai-giang" => (
            "Bài giảng / Đào tạo",
            vec![
                SlideDef {
                    file: "slides/01-bia.html",
                    title: "Trang bìa",
                    notes: "Chào mừng học viên và giới thiệu ngắn nội dung buổi học.",
                    body: r#"<div class="bar"></div><div class="kicker">Khoá đào tạo · Module 01</div><h1>Tên chuyên đề bài giảng</h1><p>Giảng viên · Thời lượng 45 phút</p>"#.into(),
                },
                SlideDef {
                    file: "slides/02-muc-tieu.html",
                    title: "Mục tiêu học tập",
                    notes: "Nêu rõ 3 kỹ năng học viên làm được ngay sau buổi học.",
                    body: r#"<div class="kicker">Mục tiêu</div><h2>Sau buổi học, bạn có thể</h2><div class="card"><ul><li>Hiểu rõ nguyên lý nền tảng và bối cảnh ứng dụng</li><li>Thực hành áp dụng quy trình chuẩn vào công việc</li><li>Tự đánh giá và cải thiện kết quả sau từng lần làm</li></ul></div>"#.into(),
                },
                SlideDef {
                    file: "slides/03-quy-trinh.html",
                    title: "Quy trình 3 bước",
                    notes: "Đi từ bước 1 đến bước 3 kèm một ví dụ đời thực.",
                    body: r#"<div class="kicker">Nội dung trọng tâm</div><h2>Quy trình thực hiện 3 bước</h2><div class="grid3"><div class="card"><div class="step-num">1</div><h3>Chuẩn bị</h3><p>Xác định mục tiêu và dữ liệu đầu vào rõ ràng</p></div><div class="card"><div class="step-num">2</div><h3>Thực thi</h3><p>Triển khai theo từng phần nhỏ, dễ kiểm soát</p></div><div class="card"><div class="step-num">3</div><h3>Rà soát</h3><p>Kiểm chứng chất lượng và rút kinh nghiệm</p></div></div>"#.into(),
                },
                SlideDef {
                    file: "slides/04-ghi-nho.html",
                    title: "Điểm nhấn ghi nhớ",
                    notes: "Dừng lại 5 giây để học viên ghi chép câu chốt.",
                    body: r#"<div class="kicker">Ghi nhớ nhanh</div><h1>“Đơn giản hoá bước đầu giúp tăng gấp đôi tốc độ hoàn thành.”</h1><p>Áp dụng ngay cho bài tập thực hành cuối buổi.</p>"#.into(),
                },
                SlideDef {
                    file: "slides/05-qa.html",
                    title: "Tổng kết & Q&A",
                    notes: "Mời học viên quét mã QR để gửi câu hỏi.",
                    body: r#"<div class="bar"></div><div class="kicker">Trao đổi</div><h1>Hỏi đáp &amp; Bài tập</h1><p>Quét mã QR hoặc giơ tay để trao đổi trực tiếp.</p>"#.into(),
                },
            ],
        ),
        "pitch-dau-tu" => (
            "Pitch đầu tư",
            vec![
                SlideDef {
                    file: "slides/01-bia.html",
                    title: "Trang bìa",
                    notes: "Giới thiệu 1 câu định vị sắc gọn về startup / dự án.",
                    body: r#"<div class="bar"></div><div class="kicker">Investor Pitch Deck</div><h1>Tên sản phẩm / Dự án</h1><p>Một câu ngắn gọn nói rõ giá trị cốt lõi cho khách hàng</p>"#.into(),
                },
                SlideDef {
                    file: "slides/02-van-de.html",
                    title: "Vấn đề",
                    notes: "Kể 1 tình huống đau nhất mà khách hàng gặp mỗi ngày.",
                    body: r#"<div class="kicker">Bài toán thị trường</div><h2>Khách hàng đang gặp khó khăn gì?</h2><div class="grid2"><div class="card"><h3>Tốn thời gian</h3><p>Phải thao tác lặp lại nhiều giờ qua công cụ rời rạc.</p></div><div class="card"><h3>Chi phí cao</h3><p>Sai sót khó kiểm soát dẫn tới lãng phí nguồn lực.</p></div></div>"#.into(),
                },
                SlideDef {
                    file: "slides/03-giai-phap.html",
                    title: "Giải pháp",
                    notes: "Trình diễn ngắn lợi ích nổi bật nhất thay vì liệt kê tính năng.",
                    body: r#"<div class="kicker">Giải pháp của chúng tôi</div><h2>Nhanh hơn, gọn hơn, chuẩn xác hơn</h2><div class="card"><ul><li>Tập trung toàn bộ quy trình trong 1 công cụ duy nhất</li><li>Tự động hoá thao tác lặp lại với chi phí thấp</li><li>Dễ triển khai cho đội nhóm mà không cần đào tạo phức tạp</li></ul></div>"#.into(),
                },
                SlideDef {
                    file: "slides/04-lo-trinh.html",
                    title: "Lộ trình & Tăng trưởng",
                    notes: "Trình bày các cột mốc thực tế đã đạt và kế hoạch 12 tháng.",
                    body: r#"<div class="kicker">Lộ trình</div><h2>Các cột mốc chính</h2><div class="grid3"><div class="card"><div class="step-num">Q1</div><h3>Ra mắt MVP</h3><p>Thử nghiệm với nhóm khách hàng tiên phong</p></div><div class="card"><div class="step-num">Q2</div><h3>Tăng trưởng</h3><p>Hoàn thiện sản phẩm và kênh bán hàng</p></div><div class="card"><div class="step-num">Q4</div><h3>Mở rộng</h3><p>Đưa giải pháp tới thị trường khu vực</p></div></div>"#.into(),
                },
                SlideDef {
                    file: "slides/05-keu-goi.html",
                    title: "Kêu gọi hợp tác",
                    notes: "Nêu rõ số vốn, mục đích sử dụng và thông tin liên hệ.",
                    body: r#"<div class="bar"></div><div class="kicker">Đồng hành cùng chúng tôi</div><h1>Cảm ơn Quý nhà đầu tư</h1><p>Email: contact@congty.vn · Website: congty.vn</p>"#.into(),
                },
            ],
        ),
        "bo-trong" => (
            "Bộ slide mới",
            vec![
                SlideDef {
                    file: "slides/01-bia.html",
                    title: "Trang bìa",
                    notes: "Bấm Chỉnh sửa để thay tiêu đề hoặc kéo thả thêm thành phần mới.",
                    body: r#"<div class="bar"></div><h1>Tiêu đề bài trình bày</h1><p>Phụ đề hoặc tên người trình bày</p>"#.into(),
                },
                SlideDef {
                    file: "slides/02-noi-dung.html",
                    title: "Slide nội dung",
                    notes: "Slide trống để bạn tự thêm chữ, ảnh hoặc tài sản từ Kho.",
                    body: r#"<h2>Tiêu đề slide</h2><p>Thêm nội dung, hình ảnh hoặc kéo thành phần từ cột trái vào đây.</p>"#.into(),
                },
            ],
        ),
        _ => (
            "Bìa thuyết trình",
            vec![
                SlideDef {
                    file: "slides/01-bia.html",
                    title: "Trang bìa",
                    notes: "Mở đầu bằng câu chào ngắn và lý do khán giả nên quan tâm.",
                    body: r#"<div class="bar"></div><div class="kicker">Chào mừng</div><h1>Tiêu đề bài trình bày</h1><p>Người trình bày · Ngày tháng</p>"#.into(),
                },
                SlideDef {
                    file: "slides/02-muc-luc.html",
                    title: "Mục lục",
                    notes: "Giới thiệu nhanh 3 phần để khán giả dễ theo dõi.",
                    body: r#"<div class="kicker">Nội dung</div><h2>3 phần chính hôm nay</h2><div class="grid3"><div class="card"><div class="step-num">1</div><h3>Bối cảnh</h3><p>Vì sao chủ đề này quan trọng</p></div><div class="card"><div class="step-num">2</div><h3>Giải pháp</h3><p>Cách triển khai thực tế</p></div><div class="card"><div class="step-num">3</div><h3>Kết luận</h3><p>Bước hành động tiếp theo</p></div></div>"#.into(),
                },
                SlideDef {
                    file: "slides/03-noi-dung.html",
                    title: "Nội dung 2 cột",
                    notes: "Nhấn mạnh ý chính bên trái và ví dụ bên phải.",
                    body: r#"<div class="kicker">Điểm chính</div><h2>Trình bày rõ ràng, dễ hiểu</h2><div class="grid2"><div class="card"><h3>Ý tưởng trọng tâm</h3><p>Giữ tối đa 1–2 câu súc tích cho mỗi khối nội dung.</p></div><div class="card"><h3>Ví dụ minh hoạ</h3><p>Thêm ảnh, biểu đồ hoặc tài sản SVG từ Kho tài sản.</p></div></div>"#.into(),
                },
                SlideDef {
                    file: "slides/04-ket-luan.html",
                    title: "Cảm ơn",
                    notes: "Cảm ơn khán giả và mời đặt câu hỏi.",
                    body: r#"<div class="bar"></div><div class="kicker">Kết thúc</div><h1>Cảm ơn bạn đã lắng nghe</h1><p>Liên hệ &amp; Hỏi đáp trực tiếp</p>"#.into(),
                },
            ],
        ),
    }
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in s.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let c = out.trim_matches('-').chars().take(40).collect::<String>();
    if c.is_empty() { "slide-moi".into() } else { c }
}

/// Tạo thư mục bộ slide hoàn chỉnh từ mẫu chuẩn (`deck.json` + `slides/*.html`), trả đường dẫn thư mục vừa tạo.
pub fn create_deck_from_template(
    decks_dir: &Path,
    template_id: &str,
    custom_title: Option<&str>,
    palette: Option<TemplatePalette>,
) -> Result<PathBuf, String> {
    let (default_title, defs) = build_slides(template_id);
    let title = custom_title.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(default_title);
    let fallback_acc = TEMPLATES.iter().find(|t| t.id == template_id).map(|t| t.accent_hex).unwrap_or("#d35230");
    let pal = palette.unwrap_or_else(|| TemplatePalette { acc: fallback_acc.to_string(), ..Default::default() });

    std::fs::create_dir_all(decks_dir).map_err(|e| format!("Không tạo được thư mục slides: {e}"))?;
    let base_slug = slugify(template_id);
    let mut dir = decks_dir.join(&base_slug);
    let mut n = 2usize;
    while dir.exists() {
        dir = decks_dir.join(format!("{base_slug}-{n}"));
        n += 1;
    }
    std::fs::create_dir_all(dir.join("slides")).map_err(|e| format!("Không tạo được thư mục con slides/: {e}"))?;

    let mut slide_entries = Vec::with_capacity(defs.len());
    for sd in &defs {
        let html = page_html(sd.title, &pal, &sd.body, sd.notes);
        std::fs::write(dir.join(sd.file), html).map_err(|e| format!("Không ghi được {}: {e}", sd.file))?;
        slide_entries.push(json!({
            "file": sd.file,
            "title": sd.title,
            "notes": sd.notes,
        }));
    }
    let deck_json = json!({
        "title": title,
        "size": [1920, 1080],
        "slides": slide_entries,
    });
    std::fs::write(dir.join("deck.json"), serde_json::to_vec_pretty(&deck_json).map_err(|e| e.to_string())?)
        .map_err(|e| format!("Không ghi được deck.json: {e}"))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TmpDir(PathBuf);
    impl TmpDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("opendeck-tpl-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path { &self.0 }
    }
    impl Drop for TmpDir {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn tao_du_5_mau_chuan_va_nap_lai_qua_deck_load() {
        let tmp = TmpDir::new("all");
        for meta in TEMPLATES {
            let dir = create_deck_from_template(tmp.path(), meta.id, None, None).unwrap();
            let loaded = crate::load(&dir).unwrap();
            assert_eq!(loaded.slides.len(), meta.slide_count, "template {}", meta.id);
            assert_eq!(loaded.size, (1920, 1080));
            assert!(!loaded.slides[0].notes.is_empty());
        }
    }

    #[test]
    fn ap_dung_mau_brand_kit_vao_mau_slide() {
        let tmp = TmpDir::new("brand");
        let pal = palette_from_brand(&["#064e3b".into(), "#ecfdf5".into(), "#10b981".into()], &["Space Grotesk".into()], "#d35230");
        let dir = create_deck_from_template(tmp.path(), "bo-trong", Some("Bài kiểm thử"), Some(pal)).unwrap();
        let loaded = crate::load(&dir).unwrap();
        assert_eq!(loaded.title, "Bài kiểm thử");
        let html = std::fs::read_to_string(dir.join("slides/01-bia.html")).unwrap();
        assert!(html.contains("#10b981"));
        assert!(html.contains("Space Grotesk"));
    }
}
