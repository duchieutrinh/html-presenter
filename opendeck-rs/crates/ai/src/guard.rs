//! Kiểm nội dung AI viết trước khi ghi vào slide: không thêm script, sự kiện on…, iframe hay tài nguyên Internet.
//! Thứ đã có sẵn trong slide từ trước thì được giữ. Chuyển từ src/ai/guard.js (parse5 → html5ever).

use crate::util::{head, posix_dirname, posix_join, safe_resolve};
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use regex::Regex;
use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;

static EXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(?:[a-z][a-z0-9+.-]*:)?//").unwrap());
static BAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(?:javascript|vbscript|file):").unwrap());

/// url(...) và @import trong CSS (giữ thứ tự như matchAll của JS: hết url rồi tới @import).
fn css_refs(css: &str) -> Vec<String> {
    static URL: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        [
            Regex::new(r#"(?i)url\(\s*'([^)'"]+)'\s*\)"#).unwrap(),
            Regex::new(r#"(?i)url\(\s*"([^)'"]+)"\s*\)"#).unwrap(),
            Regex::new(r#"(?i)url\(\s*([^)'"]+)\s*\)"#).unwrap(),
        ]
    });
    static IMPORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)@import\s+['"]([^'"]+)['"]"#).unwrap());
    let mut urls: Vec<(usize, String)> = URL.iter().flat_map(|re| re.captures_iter(css).map(|c| (c.get(0).unwrap().start(), c[1].trim().to_string()))).collect();
    urls.sort_by_key(|x| x.0);
    urls.into_iter().map(|x| x.1).chain(IMPORT.captures_iter(css).map(|c| c[1].trim().to_string())).collect()
}

/// Kết quả soi một trang HTML.
#[derive(Debug, Default, Clone)]
pub struct Scan {
    /// thứ "động" hoặc tải từ ngoài (script, on…=, iframe, URL Internet…)
    pub active: Vec<String>,
    /// đường dẫn file trong bộ slide được nhắc tới
    pub refs: Vec<String>,
    /// có <… class="stage">
    pub stage: bool,
    pub text: String,
}

impl Scan {
    fn r#ref(&mut self, u: &str) {
        static SKIP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(#|data:|about:)").unwrap());
        if u.is_empty() || SKIP.is_match(u.trim()) {
            return;
        }
        if EXT.is_match(u) || BAD.is_match(u) {
            self.active.push(format!("tài nguyên ngoài: {}", head(u, 120)));
        } else {
            self.refs.push(u.to_string());
        }
    }

    fn walk(&mut self, n: &Handle) {
        let mut tag = String::new();
        match &n.data {
            NodeData::Text { contents } => {
                self.text.push_str(&contents.borrow());
                self.text.push(' ');
            }
            NodeData::Element { name, attrs, template_contents, .. } => {
                tag = name.local.to_string();
                let t = tag.as_str();
                // giống Object.fromEntries: tên chữ thường, trùng thì giữ chỗ đầu, giá trị sau cùng
                let mut at: Vec<(String, String)> = Vec::new();
                for a in attrs.borrow().iter() {
                    let k = a.name.local.to_lowercase();
                    match at.iter_mut().find(|x| x.0 == k) {
                        Some(x) => x.1 = a.value.to_string(),
                        None => at.push((k, a.value.to_string())),
                    }
                }
                let get = |k: &str| at.iter().find(|x| x.0 == k).map(|x| x.1.as_str());
                if get("class").unwrap_or("").split_whitespace().any(|c| c == "stage") {
                    self.stage = true;
                }
                let child_text = || n.children.borrow().iter().map(|c| if let NodeData::Text { contents } = &c.data { contents.borrow().to_string() } else { String::new() }).collect::<String>();
                if t == "script" {
                    if let Some(src) = get("src") {
                        self.active.push(format!("script {src}"));
                        self.refs.push(src.to_string());
                    } else {
                        self.active.push(format!("script: {}", child_text().trim()));
                    }
                }
                if ["iframe", "object", "embed", "base", "applet", "frame"].contains(&t) {
                    let what = get("src").or(get("data")).or(get("href")).or(get("srcdoc")).filter(|s| !s.is_empty()).unwrap_or("");
                    self.active.push(format!("<{t}> {what}"));
                }
                if t == "meta" && get("http-equiv").is_some_and(|v| v.to_lowercase().contains("refresh")) {
                    self.active.push("meta refresh".into());
                }
                for (k, v) in &at {
                    let k = k.as_str();
                    if k.starts_with("on") {
                        self.active.push(format!("{k}={v}"));
                    } else if k == "srcdoc" {
                        self.active.push("srcdoc".into());
                    } else if k == "style" {
                        for u in css_refs(v) {
                            self.r#ref(&u);
                        }
                    } else if k == "href" && t == "a" {
                        if BAD.is_match(v) {
                            self.active.push(format!("link {v}"));
                        }
                    } else if ["src", "href", "xlink:href", "poster", "data-src", "action", "formaction"].contains(&k) && t != "script" {
                        self.r#ref(v);
                    } else if k == "srcset" {
                        for p in v.split(',') {
                            self.r#ref(p.trim().split_whitespace().next().unwrap_or(""));
                        }
                    } else if BAD.is_match(v) && k != "alt" && k != "title" {
                        self.active.push(format!("{k}={v}"));
                    }
                }
                if t == "style" {
                    for u in css_refs(&child_text()) {
                        self.r#ref(&u);
                    }
                }
                if let Some(c) = template_contents.borrow().as_ref() {
                    self.walk(c);
                }
            }
            _ => {}
        }
        if tag != "style" && tag != "script" {
            for c in n.children.borrow().iter() {
                self.walk(c);
            }
        }
    }
}

/// Soi HTML (cả nội dung <template>).
pub fn scan(html: &str) -> Scan {
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(html);
    let mut s = Scan::default();
    s.walk(&dom.document);
    s
}

/// Lỗi nếu bản mới có thứ bị cấm; trả về các cảnh báo. root/rel để kiểm file tồn tại.
pub fn check_slide(html: &str, old: &str, root: &Path, rel: &str) -> Result<Vec<String>, String> {
    static OWN_JS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(^|/)assets/[\w./-]+\.js$").unwrap());
    static PH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]\n]{3,60}\]").unwrap());
    let now = scan(html);
    let had: HashSet<String> = if old.is_empty() { HashSet::new() } else { scan(old).active.into_iter().collect() };
    let base = posix_dirname(rel);
    let exists = |u: &str| safe_resolve(root, &posix_join(&base, u.split(['?', '#']).next().unwrap_or(""))).is_some_and(|p| p.exists());
    let bad: Vec<&String> = now
        .active
        .iter()
        .filter(|a| {
            if had.contains(*a) {
                return false;
            }
            // script nạp file .js có sẵn trong assets/ của bộ slide thì được
            let own = a.strip_prefix("script ").is_some_and(|src| !src.contains(':') && !EXT.is_match(src) && OWN_JS.is_match(src) && exists(src));
            !own
        })
        .collect();
    if !bad.is_empty() {
        let list = bad.iter().take(4).map(|s| s.as_str()).collect::<Vec<_>>().join("; ");
        return Err(format!("Không được thêm vào slide: {}. Chỉ dùng HTML/CSS tĩnh, hiệu ứng data-a, icon data-i, file có sẵn trong assets/.", head(&list, 300)));
    }
    let mut warn = Vec::new();
    if root.join("assets").join("deck.css").exists() {
        if !now.stage {
            return Err("Slide thiếu <section class=\"stage\"> (khung 1920×1080).".into());
        }
        for f in ["assets/deck.js", "assets/config.js"] {
            if root.join(f).exists() && !html.contains(f) {
                return Err(format!("Slide phải nạp ../{f} (số trang, icon, hiệu ứng)."));
            }
        }
        if !html.contains("assets/deck.css") {
            return Err("Slide phải nạp ../assets/deck.css.".into());
        }
    }
    let mut seen = HashSet::new();
    let miss: Vec<&str> = now.refs.iter().filter(|u| seen.insert(u.as_str())).filter(|u| !exists(u)).map(|s| s.as_str()).collect();
    if !miss.is_empty() {
        warn.push(format!("Thiếu file: {}", miss.iter().take(6).copied().collect::<Vec<_>>().join(", ")));
    }
    let mut seen = HashSet::new();
    let ph: Vec<&str> = PH.find_iter(&now.text).map(|m| m.as_str()).filter(|p| seen.insert(*p)).collect();
    if !ph.is_empty() {
        warn.push(format!("Còn chữ mẫu chưa thay: {}", ph.iter().take(5).copied().collect::<Vec<_>>().join(" ")));
    }
    Ok(warn)
}

/// Kiểm tra đoạn SVG hoặc block HTML trước khi lưu vào hoặc chèn từ Kho tài sản offline (Asset Vault).
/// Tái sử dụng trực tiếp bộ quét `html5ever` của `guard::scan()` để chặn tuyệt đối script, sự kiện `on*`,
/// iframe, `<foreignObject>`, URL ngoài và giao thức `javascript:`/`vbscript:`/`file:`.
pub fn check_vault_fragment(kind: &str, content: &str) -> Result<(), String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err("Nội dung SVG/HTML đang trống.".into());
    }
    let lo = trimmed.to_ascii_lowercase();
    if kind.eq_ignore_ascii_case("svg") && !lo.contains("<svg") {
        return Err("File SVG phải chứa thẻ <svg> hợp lệ.".into());
    }
    if lo.contains("<foreignobject") {
        return Err("Không cho phép <foreignObject> trong tài sản Kho offline.".into());
    }
    let s = scan(trimmed);
    if !s.active.is_empty() {
        let list = s.active.iter().take(4).map(String::as_str).collect::<Vec<_>>().join("; ");
        return Err(format!("Kho tài sản từ chối nội dung không an toàn: {}", head(&list, 260)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(body: &str, head: &str) -> String {
        format!(r#"<!doctype html><html><head><link rel="stylesheet" href="../assets/deck.css"><script src="../assets/config.js"></script><script src="../assets/deck.js"></script>{head}</head><body><div id="fit"><section class="stage">{body}</section></div></body></html>"#)
    }

    fn deck_dir() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for f in ["assets/deck.css", "assets/deck.js", "assets/config.js", "slides/01.html", "assets/img/a.png"] {
            let p = d.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        d
    }

    #[test]
    fn chan_script_su_kien_iframe_tai_nguyen_ngoai() {
        let d = deck_dir();
        for bad in [
            "<script>parent.hp</script>",
            "<img src=x onerror=alert(1)>",
            "<iframe src=\"/\"></iframe>",
            "<img src=\"https://a.b/c.png\">",
            "<div style=\"background:url(//a.b/c)\">",
            "<a href=\"javascript:x\">a</a>",
            "<svg><script>1</script></svg>",
            "<script src=\"https://a/assets/deck.js\"></script>",
            "<template><script>1</script></template>",
            "<object data=\"x.swf\"></object>",
            "<meta http-equiv=\"refresh\" content=\"0;url=/\">",
            "<svg><image xlink:href=\"https://a/b.png\"/></svg>",
            "<img srcset=\"a.png 1x, https://a/b.png 2x\">",
            "<form action=\"vbscript:x\"></form>",
            "<div style=\"background:url('https://a/x.png')\"></div>",
        ] {
            let r = check_slide(&page(bad, ""), "", d.path(), "slides/01.html");
            assert!(r.as_ref().is_err_and(|e| e.contains("Không được thêm")), "{bad} → {r:?}");
        }
        let r = check_slide(&page("", r#"<style>@import "https://a/b.css"</style>"#), "", d.path(), "slides/01.html");
        assert!(r.unwrap_err().contains("Không được thêm"));
    }

    #[test]
    fn giu_thu_da_co_va_cho_phep_file_trong_bo() {
        let d = deck_dir();
        let old = page("<script>cu()</script>", "");
        assert!(check_slide(&page("<script>cu()</script><b>mới</b>", ""), &old, d.path(), "slides/01.html").is_ok());
        let ok = page(r##"<img src="../assets/img/a.png"><div style="background:url(data:image/png;base64,xx)"></div><a href="#x">a</a>"##, r#"<script src="../assets/extra.js"></script>"#);
        // extra.js không có → script bị chặn
        assert!(check_slide(&ok, "", d.path(), "slides/01.html").is_err());
        std::fs::write(d.path().join("assets/extra.js"), "").unwrap();
        assert_eq!(check_slide(&ok, "", d.path(), "slides/01.html").unwrap(), Vec::<String>::new());
    }

    #[test]
    fn canh_bao_thieu_file_chu_mau_va_khung() {
        let d = deck_dir();
        let w = check_slide(&page(r#"<img src="../assets/img/khong.png"><p>[cần điền: số liệu]</p>"#, ""), "", d.path(), "slides/01.html").unwrap();
        assert_eq!(w, vec!["Thiếu file: ../assets/img/khong.png".to_string(), "Còn chữ mẫu chưa thay: [cần điền: số liệu]".to_string()]);
        assert!(check_slide("<p>x</p>", "", d.path(), "slides/01.html").unwrap_err().contains("stage"));
        let no_cfg = page("", "").replace(r#"<script src="../assets/config.js"></script>"#, "");
        assert!(check_slide(&no_cfg, "", d.path(), "slides/01.html").unwrap_err().contains("config.js"));
        // bộ dùng deck.json + deck.css + deck.js nhưng không có config.js: không được đòi config.js
        let dj = tempfile::tempdir().unwrap();
        for f in ["deck.json", "assets/deck.css", "assets/deck.js", "slides/01.html"] {
            let p = dj.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        assert!(check_slide(&no_cfg, "", dj.path(), "slides/01.html").unwrap().is_empty());
        // bộ không có deck.css: không đòi khung
        let free = tempfile::tempdir().unwrap();
        assert!(check_slide("<p>x</p>", "", free.path(), "a.html").unwrap().is_empty());
    }

    #[test]
    fn scan_doc_chu_va_stage() {
        let s = scan(r#"<div class="a stage"><style>.x{background:url(b.png)}</style><p>Xin <b>chào</b></p></div>"#);
        assert!(s.stage);
        assert_eq!(s.refs, vec!["b.png"]);
        assert!(s.text.contains("Xin") && s.text.contains("chào"));
        assert!(!s.text.contains("background"));
    }

    #[test]
    fn kiem_tra_vault_fragment_qua_scan() {
        assert!(check_vault_fragment("svg", r##"<svg viewBox="0 0 100 100"><circle cx="50" cy="50" r="40" fill="#c43e1c"/></svg>"##).is_ok());
        assert!(check_vault_fragment("html", r#"<div class="card"><h3>Tiêu đề</h3><p>Nội dung sạch</p></div>"#).is_ok());
        assert!(check_vault_fragment("svg", r#"<div>không phải svg</div>"#).is_err());
        assert!(check_vault_fragment("svg", r#"<svg><script>alert(1)</script></svg>"#).is_err());
        assert!(check_vault_fragment("svg", r#"<svg><foreignObject><div>x</div></foreignObject></svg>"#).is_err());
        assert!(check_vault_fragment("html", r#"<img src="x" onerror="alert(1)">"#).is_err());
        assert!(check_vault_fragment("html", r#"<div style="background:url(https://evil.test/a.png)"></div>"#).is_err());
    }
}
