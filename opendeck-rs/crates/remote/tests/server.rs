//! Máy chủ thật trên 127.0.0.1:0, gọi bằng reqwest (không ra Internet).

use remote::*;
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

struct T {
    srv: RemoteServer,
    ev: UnboundedReceiver<RemoteEvent>,
    base: String,
    c: reqwest::Client,
    _dir: tempfile::TempDir,
    audience: SharedAudience,
}

async fn setup() -> T {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    std::fs::create_dir_all(root.join("slides")).unwrap();
    for i in 1..=3 {
        std::fs::write(
            root.join(format!("slides/0{i}.html")),
            format!("<html><head><title>S{i}</title></head><body><h1>Slide {i}</h1><aside class=\"notes\">ghi chú bí mật {i}</aside></body></html>"),
        ).unwrap();
    }
    std::fs::write(root.join("logo.png"), b"\x89PNG").unwrap();
    std::fs::write(dir.path().join("secret.txt"), b"x").unwrap();
    let audience = AudienceState::shared();
    let cfg = RemoteConfig {
        bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        lan_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        audience: audience.clone(),
    };
    let (srv, ev) = RemoteServer::start(cfg).await.unwrap();
    srv.set_deck(Some(RemoteDeck {
        id: "d1".into(),
        title: "Bộ thử".into(),
        size: (1920, 1080),
        root,
        slides: (1..=3).map(|i| RemoteSlide { file: format!("slides/0{i}.html"), title: format!("Tiêu đề {i}"), notes: format!("ghi chú {i}") }).collect(),
    }));
    srv.broadcast(&Snapshot { total: 3, ..Default::default() });
    let base = format!("http://127.0.0.1:{}", srv.port());
    T { srv, ev, base, c: reqwest::Client::new(), _dir: dir, audience }
}

impl T {
    async fn get(&self, path: &str) -> (u16, String) {
        let r = self.c.get(format!("{}{}", self.base, path)).send().await.unwrap();
        (r.status().as_u16(), r.text().await.unwrap())
    }
    async fn post(&self, path: &str, body: Value, ip: &str) -> (u16, Value) {
        let r = self.c.post(format!("{}{}", self.base, path)).header("x-forwarded-for", ip).body(body.to_string()).send().await.unwrap();
        let s = r.status().as_u16();
        (s, serde_json::from_str(&r.text().await.unwrap()).unwrap_or(Value::Null))
    }
    fn tok(&self) -> String { self.srv.token().to_string() }
    fn code(&self) -> String { self.srv.audience_code().to_string() }
    fn next_event(&mut self) -> Option<RemoteEvent> {
        loop {
            match self.ev.try_recv() {
                Ok(RemoteEvent::ClientsChanged { .. }) => continue,
                Ok(e) => return Some(e),
                Err(_) => return None,
            }
        }
    }
}

#[tokio::test]
async fn auth_routes() {
    let t = setup().await;
    assert_eq!(t.get("/health").await, (200, "ok".into()));
    assert_eq!(t.get("/?t=nope").await.0, 403);
    assert_eq!(t.get("/").await.0, 403);
    assert_eq!(t.get("/state").await.0, 403);
    let (s, body) = t.get(&format!("/?t={}", t.tok())).await;
    assert_eq!(s, 200);
    assert!(body.contains(&format!("const token = \"{}\";", t.tok())));
    assert_eq!(t.get("/watch?k=000000").await.0, 403);
    assert_eq!(t.get("/watch/state").await.0, 403);
    assert_eq!(t.get(&format!("/watch/{}/deck/d1/slides/01.html", "abcabc")).await.0, 403);
    let (s, body) = t.get(&format!("/watch?k={}", t.code())).await;
    assert_eq!(s, 200);
    assert!(body.contains(&format!("const k = \"{}\";", t.code())));
    // mã khán giả không mở được trang diễn giả
    assert_eq!(t.get(&format!("/?t={}", t.code())).await.0, 403);
    let info = t.srv.info();
    assert!(info.running && info.presenter_url.ends_with(&format!("/?t={}", t.tok())) && info.audience_qr_svg.starts_with("<svg"));
    let v = serde_json::to_value(&info).unwrap();
    assert!(v.get("url").is_some() && v.get("qrSvg").is_some() && v.get("audienceCount").is_some());
    let info = t.srv.set_public_base(Some("https://x.trycloudflare.com/"));
    assert_eq!(info.audience_url, format!("https://x.trycloudflare.com/watch?k={}", t.code()));
    assert_eq!(info.lan_audience_url, format!("http://127.0.0.1:{}/watch?k={}", t.srv.port(), t.code()));
    t.srv.stop().await;
}

#[tokio::test]
async fn notes_stripped_and_max_reached_gate() {
    let t = setup().await;
    let k = t.code();
    // khán giả: không có ghi chú, tên slide chưa tới bị ẩn
    let (_, st) = t.get(&format!("/watch/state?k={k}")).await;
    let st: Value = serde_json::from_str(&st).unwrap();
    assert!(!st.to_string().contains("ghi chú"));
    assert_eq!(st["deck"]["slides"][0]["title"], "Tiêu đề 1");
    assert_eq!(st["deck"]["slides"][1]["title"], "");
    assert_eq!(st["deck"]["size"], json!([1920, 1080]));
    // diễn giả thấy ghi chú
    let (_, ps) = t.get(&format!("/state?t={}", t.tok())).await;
    let ps: Value = serde_json::from_str(&ps).unwrap();
    assert_eq!(ps["deck"]["slides"][1]["notes"], "ghi chú 2");
    assert_eq!(ps["state"]["audienceCount"], 0);

    let (s, html) = t.get(&format!("/watch/{k}/deck/d1/slides/01.html")).await;
    assert_eq!(s, 200);
    assert!(!html.contains("bí mật") && html.contains("aside.notes{display:none!important}</style></head>"));
    assert_eq!(t.get(&format!("/watch/{k}/deck/d1/slides/02.html")).await.0, 403);
    // dạng cũ /watch/deck/<id>/… với ?k=
    assert_eq!(t.get(&format!("/watch/deck/d1/slides/02.html?k={k}")).await.0, 403);
    assert_eq!(t.get(&format!("/watch/deck/d1/slides/01.html?k={k}")).await.0, 200);
    let r = t.c.get(format!("{}/watch/{k}/deck/d1/logo.png", t.base)).send().await.unwrap();
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(t.get(&format!("/watch/{k}/deck/other/slides/01.html")).await.0, 404);
    assert_eq!(t.get(&format!("/watch/{k}/deck/d1/slides%2F..%2F..%2Fsecret.txt")).await.0, 404);
    assert_eq!(t.get(&format!("/watch/{k}/deck/d1/nope.png")).await.0, 404);

    // chiếu tới slide 3 rồi quay về 1: vẫn xem lại được 2 và 3
    t.srv.broadcast(&Snapshot { index: 2, total: 3, ..Default::default() });
    t.srv.broadcast(&Snapshot { index: 0, max_reached: 2, total: 3, ..Default::default() });
    assert_eq!(t.get(&format!("/watch/{k}/deck/d1/slides/03.html")).await.0, 200);
    t.srv.stop().await;
}

#[tokio::test]
async fn cmd_whitelist() {
    let mut t = setup().await;
    let path = format!("/cmd?t={}", t.tok());
    let (s, j) = t.post(&path, json!({ "type": "goto", "arg": 2 }), "1.1.1.1").await;
    assert_eq!((s, j), (200, json!({ "ok": true })));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(t.next_event(), Some(RemoteEvent::Cmd { name: "goto".into(), arg: json!(2) }));
    for bad in ["start", "edit", "setAudienceDisplay", "pollCreate", ""] {
        let (s, j) = t.post(&path, json!({ "type": bad }), "1.1.1.1").await;
        assert_eq!((s, j), (400, json!({ "ok": false, "error": "Unsupported cmd" })), "{bad}");
    }
    assert_eq!(t.next_event(), None);
    let r = t.c.post(format!("{}{}", t.base, path)).body("{oops").send().await.unwrap();
    assert_eq!(r.status().as_u16(), 400);
    // không có token → 403
    assert_eq!(t.post("/cmd", json!({ "type": "next" }), "1.1.1.1").await.0, 403);
    // qa*/poll* của diễn giả: app chuyển cho AudienceState
    let q = t.audience.lock().unwrap().submit_question("A", "Hỏi?");
    {
    let mut a = t.audience.lock().unwrap();
    assert!(a.apply_cmd("qaSpotlight", &json!(q.id)));
    assert!(a.qa_list[0].spotlight);
    a.apply_cmd("qaAnswer", &json!(q.id));
    assert!(a.qa_list[0].answered && !a.qa_list[0].spotlight);
    a.apply_cmd("qaDelete", &json!(q.id));
    assert!(a.qa_list.is_empty());
    let q1 = a.submit_question("A", "Nhóm 1");
    let q2 = a.submit_question("B", "Nhóm 2");
    a.qa_spotlight(&q1.id);
    assert!(a.apply_cmd("qaAnswerBatch", &json!([q1.id, q2.id])));
    assert!(a.qa_list.iter().all(|x| x.answered && !x.spotlight));
    assert!(!a.apply_cmd("next", &Value::Null));
    }
    for ok_cmd in ["copilotRun", "copilotCancel", "copilotClear", "clearInk"] {
        let (s, j) = t.post(&path, json!({ "type": ok_cmd }), "1.1.1.1").await;
        assert_eq!((s, j), (200, json!({ "ok": true })), "{ok_cmd}");
    }
    t.srv.stop().await;
}

#[tokio::test]
async fn questions_reactions_and_cap() {
    let mut t = setup().await;
    let k = t.code();
    let qa = format!("/watch/qa?k={k}");
    let (s, j) = t.post(&qa, json!({ "author": "  Lan ", "text": " Bao giờ ra mắt? " }), "10.0.0.1").await;
    assert_eq!((s, j), (200, json!({ "ok": true })));
    assert_eq!(t.post(&qa, json!({ "text": "lần nữa" }), "10.0.0.1").await.0, 429);
    assert_eq!(t.post(&qa, json!({ "text": "   " }), "10.0.0.2").await.0, 400);
    tokio::time::sleep(Duration::from_millis(20)).await;
    match t.next_event() {
        Some(RemoteEvent::Question(q)) => assert_eq!((q.author.as_str(), q.text.as_str()), ("Lan", "Bao giờ ra mắt?")),
        e => panic!("{e:?}"),
    }
    assert_eq!(t.audience.lock().unwrap().qa_list.len(), 1);
    // câu chưa chiếu không tới khán giả, câu đang chiếu thì có
    let (_, st) = t.get(&format!("/watch/state?k={k}")).await;
    assert!(!st.contains("Bao giờ"));
    let id = t.audience.lock().unwrap().qa_list[0].id.clone();
    t.audience.lock().unwrap().qa_spotlight(&id);
    t.srv.broadcast(&Snapshot::default());
    let (_, st) = t.get(&format!("/watch/state?k={k}")).await;
    assert!(st.contains("Bao giờ"));
    // khoá Q&A
    t.srv.broadcast(&Snapshot { qa_open: false, ..Default::default() });
    assert_eq!(t.post(&qa, json!({ "text": "x" }), "10.0.0.3").await.0, 403);
    // giới hạn 200 câu, câu mới ở đầu
    {
        let mut a = t.audience.lock().unwrap();
        for i in 0..205 { a.submit_question("", &format!("q{i}")); }
        assert_eq!(a.qa_list.len(), QA_MAX);
        assert_eq!(a.qa_list[0].text, "q204");
    }
    // cảm xúc
    let react = format!("/watch/react?k={k}");
    assert_eq!(t.post(&react, json!({ "emoji": "🤡" }), "10.0.0.9").await.0, 400);
    assert_eq!(t.post(&react, json!({ "emoji": "👏" }), "10.0.0.9").await.0, 200);
    assert_eq!(t.post(&react, json!({ "emoji": "👏" }), "10.0.0.9").await.0, 429);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(matches!(t.next_event(), Some(RemoteEvent::Reaction { emoji, .. }) if emoji == "👏"));
    t.srv.stop().await;
}

#[tokio::test]
async fn empty_deck_id_fallback_and_backstage_qa_slide() {
    let mut t = setup().await;
    let k = t.code();
    let tok = t.tok();
    // Mô phỏng caller truyền RemoteDeck.id rỗng: vẫn phải phát id="deck" và phục vụ slide 200 OK (không 403)
    t.srv.set_deck(Some(RemoteDeck {
        id: String::new(),
        title: "Không ID".into(),
        size: (1920, 1080),
        root: t._dir.path().to_path_buf(),
        slides: vec![
            RemoteSlide { file: "slides/01.html".into(), title: "S1".into(), notes: String::new() },
            RemoteSlide { file: "slides/02.html".into(), title: "S2".into(), notes: String::new() },
            RemoteSlide { file: "slides/03.html".into(), title: "S3".into(), notes: String::new() },
        ],
    }));
    t.srv.broadcast(&Snapshot { index: 1, max_reached: 1, showing: true, ..Default::default() });
    let (_, raw_aud) = t.get(&format!("/watch/state?k={k}")).await;
    let aud: Value = serde_json::from_str(&raw_aud).unwrap();
    let did = aud["deck"]["id"].as_str().unwrap();
    assert!(!did.is_empty());
    let (code, body) = t.get(&format!("/watch/{k}/deck/{did}/slides/01.html")).await;
    assert_eq!(code, 200, "unexpected body: {body}");

    // Gửi câu hỏi kèm slide = 99 khi max_reached = 1 (slide 2) → phải ép xuống tối đa slide 2
    let (s, _) = t.post(&format!("/watch/qa?k={k}"), json!({ "author": "Minh", "text": "Số liệu này ở đâu?", "slide": 99 }), "10.0.0.5").await;
    assert_eq!(s, 200);
    tokio::time::sleep(Duration::from_millis(20)).await;
    let qid = match t.next_event() {
        Some(RemoteEvent::Question(q)) => {
            assert_eq!(q.slide, Some(2));
            q.id
        }
        e => panic!("{e:?}"),
    };
    // Chiếu lên màn: khán giả KHÔNG được thấy trường slide, diễn giả PHẢI thấy slide = 2
    t.audience.lock().unwrap().qa_spotlight(&qid);
    t.srv.broadcast(&Snapshot {
        index: 1,
        max_reached: 1,
        showing: true,
        copilot: Some(json!({ "running": false, "result": { "clusters": [{ "topic": "Số liệu" }] } })),
        ..Default::default()
    });
    let (_, raw_aud2) = t.get(&format!("/watch/state?k={k}")).await;
    let aud2: Value = serde_json::from_str(&raw_aud2).unwrap();
    assert_eq!(aud2["state"]["qaList"][0]["text"], "Số liệu này ở đâu?");
    assert!(aud2["state"]["qaList"][0].get("slide").is_none());
    assert!(aud2["state"].get("copilot").is_none());

    let (_, raw_pres) = t.get(&format!("/state?t={tok}")).await;
    let pres: Value = serde_json::from_str(&raw_pres).unwrap();
    assert_eq!(pres["state"]["qaList"][0]["slide"], 2);
    assert_eq!(pres["state"]["copilot"]["result"]["clusters"][0]["topic"], "Số liệu");
    t.srv.stop().await;
}

#[tokio::test]
async fn one_vote_per_voter() {
    let mut t = setup().await;
    let vote = format!("/watch/vote?k={}", t.code());
    assert_eq!(t.post(&vote, json!({ "option": 0, "voterId": "a" }), "1.2.3.4").await.0, 400); // chưa có bình chọn
    assert!(t.audience.lock().unwrap().apply_cmd("pollCreate", &json!({ "question": "Chọn?", "options": ["X", " ", "Y", "Z"] })));
    assert_eq!(t.audience.lock().unwrap().poll.as_ref().unwrap().options.len(), 3);
    assert_eq!(t.post(&vote, json!({ "option": 1, "voterId": "a" }), "1.2.3.4").await, (200, json!({ "ok": true })));
    assert_eq!(t.post(&vote, json!({ "option": 0, "voterId": "a" }), "1.2.3.4").await, (400, json!({ "ok": false, "error": "Không thể bình chọn." })));
    assert_eq!(t.post(&vote, json!({ "option": 9, "voterId": "b" }), "1.2.3.4").await.0, 400);
    assert_eq!(t.post(&vote, json!({ "option": 1.5, "voterId": "b" }), "1.2.3.4").await.0, 400);
    assert_eq!(t.post(&vote, json!({ "option": 1, "voterId": "b" }), "1.2.3.4").await.0, 200);
    // không có voterId → theo IP
    assert_eq!(t.post(&vote, json!({ "option": 0 }), "5.5.5.5").await.0, 200);
    assert_eq!(t.post(&vote, json!({ "option": 0 }), "5.5.5.5").await.0, 400);
    let (_, st) = t.get(&format!("/watch/state?k={}", t.code())).await;
    let st: Value = serde_json::from_str(&st).unwrap();
    assert_eq!(st["state"]["poll"]["options"][1]["votes"], 2);
    assert_eq!(st["state"]["poll"]["options"][0]["votes"], 1);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(t.next_event(), Some(RemoteEvent::Vote { option: 1, voter: "a".into() }));
    t.audience.lock().unwrap().poll_close();
    assert_eq!(t.post(&vote, json!({ "option": 0, "voterId": "c" }), "1.2.3.4").await.0, 400);
    t.srv.stop().await;
}

#[tokio::test]
async fn per_viewer_i18n_gating_and_note_stripping() {
    let t = setup().await;
    let k = t.code();
    let tok = t.tok();
    std::fs::create_dir_all(t._dir.path().join("slides")).unwrap();
    std::fs::write(
        t._dir.path().join("slides/01.html"),
        "<!doctype html><html><head></head><body><h1>Xin chào</h1><aside class=\"notes\">Bí mật</aside></body></html>",
    )
    .unwrap();
    t.srv.set_deck(Some(RemoteDeck {
        id: "d-i18n".into(),
        title: "Test i18n".into(),
        root: t._dir.path().to_path_buf(),
        size: (1920, 1080),
        slides: vec![RemoteSlide { file: "slides/01.html".into(), title: "Trang 1".into(), notes: "Bí mật".into() }],
    }));
    t.srv.set_translator(Some(std::sync::Arc::new(|_root, _rel, lang, html| {
        if lang == "en" {
            html.replace("Xin chào", "Hello World").replace("Bí mật", "Secret Note")
        } else if lang == "fr" {
            html.replace("Xin chào", "Bonjour")
        } else {
            html.to_string()
        }
    })));
    t.srv.broadcast(&Snapshot {
        index: 0,
        max_reached: 0,
        showing: true,
        i18n_open: true,
        i18n_langs: vec![LangOption { code: "en".into(), label: "English".into() }],
        i18n_all_langs: vec![
            LangOption { code: "en".into(), label: "English".into() },
            LangOption { code: "fr".into(), label: "Français".into() },
        ],
        ..Default::default()
    });

    // Khán giả CHỈ thấy `en` (không rò rỉ `i18nAllLangs` hay `fr`)
    let (_, raw_aud) = t.get(&format!("/watch/state?k={k}")).await;
    let aud: Value = serde_json::from_str(&raw_aud).unwrap();
    assert_eq!(aud["state"]["i18nOpen"], true);
    assert_eq!(aud["state"]["i18nLangs"].as_array().unwrap().len(), 1);
    assert_eq!(aud["state"]["i18nLangs"][0]["code"], "en");
    assert!(aud["state"].get("i18nAllLangs").is_none());

    // Diễn giả thấy đầy đủ `en` & `fr`
    let (_, raw_pres) = t.get(&format!("/state?t={tok}")).await;
    let pres: Value = serde_json::from_str(&raw_pres).unwrap();
    assert_eq!(pres["state"]["i18nAllLangs"].as_array().unwrap().len(), 2);

    // Khán giả tải ?lang=en → nhận bản tiếng Anh, KHÔNG lộ ghi chú đã dịch
    let (s_en, body_en) = t.get(&format!("/watch/{k}/deck/d-i18n/slides/01.html?lang=en")).await;
    assert_eq!(s_en, 200);
    assert!(body_en.contains("Hello World"));
    assert!(!body_en.contains("Secret Note") && !body_en.contains("Bí mật"));

    // Khán giả cố tải ?lang=fr (chưa mở) → trả về bản gốc
    let (s_fr, body_fr) = t.get(&format!("/watch/{k}/deck/d-i18n/slides/01.html?lang=fr")).await;
    assert_eq!(s_fr, 200);
    assert!(body_fr.contains("Xin chào") && !body_fr.contains("Bonjour"));

    // Diễn giả tắt i18nOpen → khán giả không còn chọn được ?lang=en
    t.srv.broadcast(&Snapshot {
        index: 0,
        max_reached: 0,
        showing: true,
        i18n_open: false,
        i18n_langs: vec![LangOption { code: "en".into(), label: "English".into() }],
        ..Default::default()
    });
    let (_, body_off) = t.get(&format!("/watch/{k}/deck/d-i18n/slides/01.html?lang=en")).await;
    assert!(body_off.contains("Xin chào") && !body_off.contains("Hello World"));
    t.srv.stop().await;
}

#[tokio::test]
async fn long_poll_and_sse() {
    let t = setup().await;
    let (_, st) = t.get(&format!("/state?t={}", t.tok())).await;
    let rev = serde_json::from_str::<Value>(&st).unwrap()["rev"].as_u64().unwrap();
    // chưa đổi → chờ; broadcast → trả changed:true
    let url = format!("{}/poll?t={}&v={rev}&cid=p1", t.base, t.tok());
    let c = t.c.clone();
    let h = tokio::spawn(async move { c.get(url).send().await.unwrap().text().await.unwrap() });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!h.is_finished());
    t.srv.broadcast(&Snapshot { index: 1, ..Default::default() });
    let j: Value = serde_json::from_str(&h.await.unwrap()).unwrap();
    assert_eq!(j["changed"], true);
    assert_eq!(j["state"]["index"], 1);
    assert_eq!(j["rev"].as_u64().unwrap(), rev + 1);

    // khán giả: nét vẽ đánh thức long-poll
    let url = format!("{}/watch/poll?k={}&v={}&d=0&cid=a1", t.base, t.code(), rev + 1);
    let c = t.c.clone();
    let h = tokio::spawn(async move { c.get(url).send().await.unwrap().text().await.unwrap() });
    tokio::time::sleep(Duration::from_millis(100)).await;
    t.srv.broadcast_draw(json!({ "type": "clear" }));
    let j: Value = serde_json::from_str(&h.await.unwrap()).unwrap();
    assert_eq!(j["changed"], false);
    assert_eq!(j["draws"], json!([{ "type": "clear" }]));
    assert_eq!(t.srv.info().audience_count, 1);

    // SSE khán giả: bản tin đầu là update
    let mut r = t.c.get(format!("{}/watch/events?k={}", t.base, t.code())).send().await.unwrap();
    assert_eq!(r.headers()["content-type"], "text/event-stream; charset=utf-8");
    let first = String::from_utf8(r.chunk().await.unwrap().unwrap().to_vec()).unwrap();
    assert!(first.starts_with("event: update\ndata: {") && first.ends_with("\n\n"));
    t.srv.broadcast_draw(json!({ "type": "end" }));
    let next = String::from_utf8(r.chunk().await.unwrap().unwrap().to_vec()).unwrap();
    assert_eq!(next, "event: draw\ndata: {\"type\":\"end\"}\n\n");
    tokio::time::timeout(Duration::from_secs(5), t.srv.stop()).await.unwrap();
}
