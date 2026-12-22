// Công cụ sửa slide, hoàn tác cả lượt, chặn nội dung, đính kèm, máy chủ MCP (chuyển từ test/ai.test.js).

use ai::attach::Attachments;
use ai::context::{Brief, Message};
use ai::deckops::{DeckOps, FileDeck, NoScreens};
use ai::mcp::{start_mcp, ToolHandler};
use ai::prompt::new_deck_dir;
use ai::tools::{Content, ToolDef, ToolEnv, Tools, Turn, TOOLS};
use ai::util::BoxFut;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct TestEnv {
    turn: Mutex<Arc<Mutex<Turn>>>,
    changed: Mutex<Vec<PathBuf>>,
}
impl ToolEnv for TestEnv {
    fn turn(&self) -> Option<Arc<Mutex<Turn>>> {
        Some(self.turn.lock().unwrap().clone())
    }
    fn files(&self) -> Vec<Value> {
        vec![]
    }
    fn changed(&self, files: Vec<PathBuf>) {
        self.changed.lock().unwrap().extend(files);
    }
    fn new_deck<'a>(&'a self, _: String) -> BoxFut<'a, Result<PathBuf, String>> {
        Box::pin(async { Err("không".to_string()) })
    }
    fn brief(&self) -> Option<Brief> {
        None
    }
    fn set_brief(&self, _: &Value) -> Option<Brief> {
        None
    }
    fn messages(&self) -> Vec<Message> {
        vec![]
    }
}

struct X {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    env: Arc<TestEnv>,
    ops: Arc<FileDeck>,
    tools: Tools,
}

impl X {
    async fn call(&self, n: &str, a: Value) -> Result<String, String> {
        self.tools.call(n, a).await.map(|c| c.iter().filter_map(Content::as_text).collect::<Vec<_>>().join("\n"))
    }
    fn turn(&self) -> Arc<Mutex<Turn>> {
        self.env.turn.lock().unwrap().clone()
    }
    fn deck(&self) -> ai::DeckView {
        self.ops.deck().unwrap()
    }
    fn snap(&self) -> BTreeMap<String, Vec<u8>> {
        fn walk(root: &Path, d: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                if rel.starts_with(".hp-backup") {
                    continue;
                }
                if p.is_dir() {
                    walk(root, &p, out)
                } else {
                    out.insert(rel, std::fs::read(&p).unwrap());
                }
            }
        }
        let mut m = BTreeMap::new();
        walk(&self.dir, &self.dir, &mut m);
        m
    }
}

fn setup() -> X {
    let tmp = tempfile::tempdir().unwrap();
    let dir = new_deck_dir(tmp.path(), "Bộ thử").unwrap();
    let ops = Arc::new(FileDeck::new());
    ops.open_dir(&dir).unwrap();
    let env = Arc::new(TestEnv { turn: Mutex::new(Arc::new(Mutex::new(Turn::new(&dir)))), changed: Mutex::new(vec![]) });
    let tools = Tools {
        ops: ops.clone(),
        shots: Arc::new(NoScreens),
        attach: Attachments::new(tmp.path()),
        library: Arc::new(ai::library::Library::new(tmp.path(), Some(tmp.path().join("home")))),
        env: env.clone(),
    };
    X { _tmp: tmp, dir, env, ops, tools }
}

fn page(body: &str, head: &str) -> String {
    format!(r#"<!doctype html><html><head><link rel="stylesheet" href="../assets/deck.css"><script src="../assets/config.js"></script><script src="../assets/deck.js"></script>{head}</head><body><div id="fit"><section class="stage">{body}</section></div></body></html>"#)
}

#[tokio::test]
async fn lam_nhieu_viec_roi_hoan_tac_ca_luot_thu_muc_y_nguyen() {
    let x = setup();
    let before = x.snap();
    x.call("set_deck_info", json!({ "title": "Bài $& mới", "org": "Cty A" })).await.unwrap();
    x.call("set_theme", json!({ "vars": { "--navy": "#102030" } })).await.unwrap();
    x.call("add_slides", json!({ "after": 1, "slides": [{ "name": "Thị trường", "title": "Thị trường", "notes": "Giá $1 \"x\"", "html": page("<h2 class=\"h2\">A</h2>", "") }, { "name": "b", "title": "B", "html": page("B", ""), "transition": "zoom" }] })).await.unwrap();
    assert_eq!(x.deck().title, "Bài $& mới");
    assert_eq!(x.deck().slides.len(), 7);
    assert_eq!(x.deck().slides[1].file, "slides/02-thi-truong.html");
    assert_eq!(x.deck().slides[1].notes, "Giá $1 \"x\"");
    assert_eq!(x.deck().slides[2].transition.as_deref(), Some("zoom"));
    x.call("read_slide", json!({ "slide": 1 })).await.unwrap();
    x.call("write_slide", json!({ "slide": 1, "html": page("<h1>Bìa</h1>", "") })).await.unwrap();
    x.call("delete_slides", json!({ "slides": [4, 6] })).await.unwrap();
    x.call("move_slide", json!({ "from": 1, "to": 3 })).await.unwrap();
    x.call("set_slides_info", json!({ "items": [{ "slide": 1, "notes": "n" }] })).await.unwrap();
    assert_eq!(x.deck().slides.len(), 5);
    assert!(!x.env.changed.lock().unwrap().is_empty(), "app phải được báo file đổi");
    x.turn().lock().unwrap().undo().unwrap();
    assert!(x.snap() == before, "thư mục chưa trở lại y nguyên");
}

#[tokio::test]
async fn nguoi_dung_sua_xen_giua_thi_khong_de() {
    let x = setup();
    assert!(x.call("write_slide", json!({ "slide": 1, "html": page("x", "") })).await.unwrap_err().contains("read_slide"));
    x.call("read_slide", json!({ "slide": 1 })).await.unwrap();
    let f = x.dir.join(&x.deck().slides[0].file);
    let add = |s: &str| {
        let mut c = std::fs::read_to_string(&f).unwrap();
        c.push_str(s);
        std::fs::write(&f, c).unwrap();
    };
    add("<!-- tay -->");
    assert!(x.call("write_slide", json!({ "slide": 1, "html": page("x", "") })).await.unwrap_err().contains("Người dùng vừa sửa"));
    x.call("read_slide", json!({ "slide": 1 })).await.unwrap();
    x.call("edit_slide", json!({ "slide": 1, "edits": [{ "old": "<!-- tay -->", "new": "<!-- $& -->" }] })).await.unwrap();
    assert!(std::fs::read_to_string(&f).unwrap().contains("<!-- $& -->"));
    add("sửa sau");
    assert!(x.turn().lock().unwrap().undo().unwrap_err().contains("sửa thêm"));
    assert!(std::fs::read_to_string(&f).unwrap().ends_with("sửa sau"));
}

#[tokio::test]
async fn chan_noi_dung_nguy_hiem_mot_slide_hong_thi_ca_lo_khong_ghi() {
    let x = setup();
    let before = x.snap();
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
    ] {
        let r = x.call("add_slides", json!({ "after": 0, "slides": [{ "name": "a", "title": "a", "html": page("ok", "") }, { "name": "b", "title": "b", "html": page(bad, "") }] })).await;
        assert!(r.as_ref().is_err_and(|e| e.contains("Không được thêm")), "{bad}: {r:?}");
    }
    let r = x.call("add_slides", json!({ "after": 0, "slides": [{ "name": "a", "title": "a", "html": page("", "<style>@import \"https://a/b.css\"</style>") }] })).await;
    assert!(r.unwrap_err().contains("Không được thêm"));
    assert!(x.call("set_theme", json!({ "vars": { "--navy": "red;}body{x" } })).await.unwrap_err().contains("không hợp lệ"));
    assert!(x.call("read_slide", json!({ "slide": 99 })).await.unwrap_err().contains("Không có slide"));
    assert!(x.call("constructor", json!({})).await.unwrap_err().contains("Không có công cụ"));
    assert!(x.call("read_attachment", json!({ "id": "../../etc" })).await.unwrap_err().contains("Không có file"));
    assert!(x.snap() == before);
}

#[tokio::test]
async fn doi_bo_slide_giua_chung_thi_dung() {
    let x = setup();
    *x.env.turn.lock().unwrap() = Arc::new(Mutex::new(Turn::new(Path::new("/khac"))));
    assert!(x.call("get_deck", json!({})).await.unwrap_err().contains("bộ slide khác"));
}

#[tokio::test]
async fn dinh_kem_van_ban_anh_vao_bo_slide() {
    let x = setup();
    let t = x.tools.attach.add("a.txt", "xin chào".as_bytes()).unwrap();
    assert!(x.call("read_attachment", json!({ "id": t.id })).await.unwrap().contains("xin chào"));
    let i = x.tools.attach.add("Ảnh 1.png", b"png").unwrap();
    assert!(x.call("use_image", json!({ "id": i.id })).await.unwrap().contains("../assets/img/anh-1.png"));
    assert!(x.tools.attach.add("a.exe", b"").unwrap_err().contains("Chưa đọc được"));
    let v = x.tools.call("view_attachment", json!({ "id": i.id })).await.unwrap();
    assert!(matches!(&v[0], Content::Image { mime_type, .. } if mime_type == "image/png"));
}

#[tokio::test]
async fn get_deck_check_deck_va_khuon_chuan() {
    let x = setup();
    let d: Value = serde_json::from_str(&x.call("get_deck", json!({})).await.unwrap()).unwrap();
    assert_eq!(d["slides"].as_array().unwrap().len(), 5);
    assert_eq!(d["standard"], true);
    assert!(d["colors"].as_object().unwrap().contains_key("--navy"));
    assert_eq!(d["size"], json!([1920, 1080]));
    let c = x.call("check_deck", json!({})).await.unwrap();
    assert!(c.contains("Slide 4: Còn chữ mẫu chưa thay"), "{c}");
    assert!(x.call("get_standard", json!({})).await.unwrap().contains("# Slide mẫu: bìa"));
    let v = x.tools.call("view_slides", json!({ "slides": [1, 1, 2] })).await.unwrap();
    assert_eq!(v, vec![Content::text("Slide 1:"), Content::text("(không chụp được)"), Content::text("Slide 2:"), Content::text("(không chụp được)")]);
}

#[test]
fn cong_cu_giong_het_ban_js() {
    let names: Vec<&str> = TOOLS.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        ["get_deck", "get_standard", "read_slide", "write_slide", "edit_slide", "add_slides", "delete_slides", "move_slide", "set_slides_info", "set_deck_info", "set_theme", "create_deck", "view_slides", "check_deck", "read_attachment", "view_attachment", "update_brief", "search_history", "read_turn", "use_image", "read_deck_text", "patch_deck_text", "use_skill", "read_skill_file"]
    );
    assert_eq!(TOOLS[2].input_schema, json!({ "type": "object", "properties": { "slide": { "type": "integer", "description": "số slide, từ 1" } }, "required": ["slide"], "additionalProperties": false }));
}

struct One;
impl ToolHandler for One {
    fn tools(&self) -> Vec<ToolDef> {
        vec![ToolDef { name: "t".into(), description: "d".into(), input_schema: json!({}) }]
    }
    fn call<'a>(&'a self, n: &'a str, _: Value) -> BoxFut<'a, Result<Vec<Content>, String>> {
        Box::pin(async move { if n == "t" { Ok(vec![Content::text("ok")]) } else { Err("hỏng".into()) } })
    }
}

#[tokio::test]
async fn mcp_can_ma_bi_mat_chan_trang_web_bao_loi_cong_cu() {
    let m = start_mcp(Arc::new(One)).await.unwrap();
    let c = reqwest::Client::new();
    let rpc = |method: &str, params: Value, auth: Option<String>, origin: bool| {
        let mut r = c.post(&m.url).body(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string());
        if let Some(a) = auth {
            r = r.header("authorization", a);
        }
        if origin {
            r = r.header("origin", "http://evil");
        }
        r.send()
    };
    let tok = Some(format!("Bearer {}", m.token));
    assert_eq!(rpc("ping", json!({}), None, false).await.unwrap().status(), 401);
    assert_eq!(rpc("ping", json!({}), Some("Bearer sai".into()), false).await.unwrap().status(), 401);
    assert_eq!(rpc("ping", json!({}), tok.clone(), true).await.unwrap().status(), 401);
    let j: Value = rpc("tools/list", json!({}), tok.clone(), false).await.unwrap().json().await.unwrap();
    assert_eq!(j["result"]["tools"][0]["name"], "t");
    let j: Value = rpc("tools/call", json!({ "name": "t" }), tok.clone(), false).await.unwrap().json().await.unwrap();
    assert_eq!(j["result"]["content"][0]["text"], "ok");
    let j: Value = rpc("tools/call", json!({ "name": "x" }), tok.clone(), false).await.unwrap().json().await.unwrap();
    assert_eq!(j["result"]["isError"], true);
    assert_eq!(j["result"]["content"][0]["text"], "Lỗi: hỏng");
    let j: Value = rpc("initialize", json!({ "protocolVersion": "2025-06-18" }), tok.clone(), false).await.unwrap().json().await.unwrap();
    assert_eq!(j["result"]["serverInfo"]["name"], "slide");
    assert_eq!(j["result"]["protocolVersion"], "2025-06-18");
    let r = c.post(&m.url).header("authorization", tok.clone().unwrap()).body(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).send().await.unwrap();
    assert_eq!(r.status(), 202);
    let r = c.get(&m.url).header("authorization", tok.unwrap()).send().await.unwrap();
    assert_eq!(r.status(), 405);
    m.close();
}

#[tokio::test]
async fn read_deck_text_va_patch_deck_text_hoan_tac() {
    let x = setup();
    let cfg_path = x.dir.join("assets/config.js");
    let cfg_orig = std::fs::read_to_string(&cfg_path).unwrap();
    let slide1 = x.deck().slides[0].file.clone();
    let html_path = x.dir.join(&slide1);
    let orig_html = std::fs::read_to_string(&html_path).unwrap();
    // Chèn HTML comment có chữ sai để chắc chắn tool bỏ qua comment và giữ nguyên byte-exact.
    let seeded = orig_html.replace(
        "<body>",
        "<body><!-- comment lỗi  chính tả không được sửa -->",
    );
    std::fs::write(&html_path, &seeded).unwrap();
    let before = x.snap();

    let raw_json = x.call("read_deck_text", json!({ "slides": [1] })).await.unwrap();
    assert!(!raw_json.contains("comment lỗi"));
    let parsed: Vec<Value> = serde_json::from_str(&raw_json).unwrap();
    assert_eq!(parsed.len(), 1);
    let blocks = parsed[0]["blocks"].as_array().unwrap();
    assert!(blocks.iter().any(|b| b["scope"] == "title" || b["scope"] == "body"));
    let target_block = blocks.iter().find(|b| b["scope"] == "body" && b["text"].as_str().is_some_and(|t| t.chars().count() >= 3)).unwrap().clone();
    let bid = target_block["id"].as_str().unwrap().to_string();
    let old_txt = target_block["text"].as_str().unwrap().to_string();
    let new_txt = format!("{old_txt} [đã soát]");

    let mut patches = vec![json!({ "slide": 1, "blockId": bid, "find": old_txt, "replace": new_txt })];
    let has_t1 = blocks.iter().any(|b| b["id"] == "t1");
    if has_t1 {
        let t1 = blocks.iter().find(|b| b["id"] == "t1").unwrap()["text"].as_str().unwrap();
        patches.push(json!({ "slide": 1, "blockId": "t1", "find": t1, "replace": format!("{t1} v2") }));
    }

    let res = x.call("patch_deck_text", json!({ "patches": patches })).await.unwrap();
    assert!(res.contains("Đã sửa"));
    let after_html = std::fs::read_to_string(&html_path).unwrap();
    assert!(after_html.contains("<!-- comment lỗi  chính tả không được sửa -->"));
    assert!(after_html.contains("[đã soát]"));
    if has_t1 {
        assert!(std::fs::read_to_string(&cfg_path).unwrap().contains("v2"));
    } else {
        assert_eq!(std::fs::read_to_string(&cfg_path).unwrap(), cfg_orig);
    }

    // Hoàn tác cả lượt phải trả nguyên HTML và config.js
    x.turn().lock().unwrap().undo().unwrap();
    assert_eq!(x.snap(), before);
}

#[test]
fn review_offline_tren_goi_mau_khong_panic() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../goi-mau");
    let ops = FileDeck::new();
    ops.open_dir(&dir).unwrap();
    let (slides, issues) = ai::spell::review_offline(&ops).unwrap();
    let _toks = ai::spell::estimate_review_tokens(&slides);
    assert_eq!(slides.len(), 3);
    assert!(!issues.is_empty());
}
