use relay::{router, Config, Relay};
use remote::collab::{
    apply_event, spawn_collab_ws, ClientCollabCmd, CollabSnapshot, CollabWsEvent, CollabWsStatus,
    SlideEvent, LOCK_TIMEOUT_MS,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;

async fn spawn_relay() -> (String, Arc<Relay>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        data_dir: dir.path().to_path_buf(),
        admin_token: "adm-collab".into(),
        public: None,
        require_skill_approval: false,
    };
    let r = Relay::new(cfg);
    let app = router(r.clone());
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = ln.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(ln, app.into_make_service_with_connect_info::<SocketAddr>()).await;
    });
    (format!("http://{addr}"), r, dir)
}

#[tokio::test]
async fn collab_per_slide_lock_comments_brief_ai_turn_and_isolation() {
    let (base, relay, _dir) = spawn_relay().await;
    let client = reqwest::Client::new();

    // Tạo 2 phòng để kiểm tra cô lập dữ liệu
    let r1: Value = client
        .post(format!("{base}/api/rooms"))
        .bearer_auth("adm-collab")
        .json(&json!({ "name": "Phòng A" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let r2: Value = client
        .post(format!("{base}/api/rooms"))
        .bearer_auth("adm-collab")
        .json(&json!({ "name": "Phòng B" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id1 = r1["id"].as_str().unwrap();
    let key1 = r1["key"].as_str().unwrap();
    let id2 = r2["id"].as_str().unwrap();
    let key2 = r2["key"].as_str().unwrap();

    // Không có khoá → 401
    let unauth = client
        .get(format!("{base}/api/rooms/{id1}/collab"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status().as_u16(), 401);

    // Đăng ký nhận sự kiện realtime ở cả phòng A và B
    let mut rx1 = relay.collab.subscribe(id1);
    let mut rx2 = relay.collab.subscribe(id2);

    // A: Minh khoá slide 1
    let lock_res = client
        .post(format!("{base}/api/rooms/{id1}/collab/locks"))
        .bearer_auth(key1)
        .json(&json!({ "slideIndex": 1, "holderId": "u-minh", "holderName": "Minh" }))
        .send()
        .await
        .unwrap();
    assert_eq!(lock_res.status().as_u16(), 200);
    assert!(matches!(rx1.try_recv(), Ok(SlideEvent::LockAcquire { .. })));
    assert!(rx2.try_recv().is_err(), "Sự kiện phòng A không được rò sang phòng B");

    // Lan cố khoá slide 1 → 409 Conflict
    let conflict = client
        .post(format!("{base}/api/rooms/{id1}/collab/locks"))
        .bearer_auth(key1)
        .json(&json!({ "slideIndex": 1, "holderId": "u-lan", "holderName": "Lan" }))
        .send()
        .await
        .unwrap();
    assert_eq!(conflict.status().as_u16(), 409);

    // Minh gia hạn heartbeat cùng holder → 200 OK
    let renew = client
        .post(format!("{base}/api/rooms/{id1}/collab/locks"))
        .bearer_auth(key1)
        .json(&json!({ "slideIndex": 1, "holderId": "u-minh", "holderName": "Minh" }))
        .send()
        .await
        .unwrap();
    assert_eq!(renew.status().as_u16(), 200);

    // Lan gửi yêu cầu mở khoá 1 chạm
    let req_unlock = client
        .post(format!("{base}/api/rooms/{id1}/collab/locks/1/request"))
        .bearer_auth(key1)
        .json(&json!({ "requesterId": "u-lan", "requesterName": "Lan", "message": "Cho mình chỉnh số liệu Q4" }))
        .send()
        .await
        .unwrap();
    assert_eq!(req_unlock.status().as_u16(), 201);

    // Người khác không thả được khoá của Minh
    let bad_rel: Value = client
        .delete(format!("{base}/api/rooms/{id1}/collab/locks/1?holderId=u-lan"))
        .bearer_auth(key1)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bad_rel["released"], false);

    // Minh thả khoá → Lan khoá được
    let ok_rel: Value = client
        .delete(format!("{base}/api/rooms/{id1}/collab/locks/1?holderId=u-minh"))
        .bearer_auth(key1)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ok_rel["released"], true);

    // Thêm comment ghim (kẹp toạ độ ngoài 1920x1080) → đánh dấu đã xử lý
    let c_res: Value = client
        .post(format!("{base}/api/rooms/{id1}/collab/comments"))
        .bearer_auth(key1)
        .json(&json!({ "slideIndex": 1, "x": 2500.0, "y": -50.0, "authorId": "u-lan", "authorName": "Lan", "body": "Kiểm tra lại biểu đồ" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(c_res["x"], 1920.0);
    assert_eq!(c_res["y"], 0.0);
    let cid = c_res["id"].as_str().unwrap();

    let resolved: Value = client
        .patch(format!("{base}/api/rooms/{id1}/collab/comments/{cid}"))
        .bearer_auth(key1)
        .json(&json!({ "resolved": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(resolved["resolved"], true);

    // Shared <ghi-nho> & AiTurnSummary
    let brief_res = client
        .put(format!("{base}/api/rooms/{id1}/collab/brief"))
        .bearer_auth(key1)
        .json(&json!({ "markdown": "## Mục tiêu\nPitch Series A 12 slide", "updatedBy": "Minh" }))
        .send()
        .await
        .unwrap();
    assert_eq!(brief_res.status().as_u16(), 200);

    let ai_res = client
        .post(format!("{base}/api/rooms/{id1}/collab/ai-turns"))
        .bearer_auth(key1)
        .json(&json!({ "slideIndex": 1, "authorName": "Minh", "provider": "gemini", "summary": "Chỉnh gọn KPI thành 3 cột", "filesChanged": ["slides/02.html"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(ai_res.status().as_u16(), 201);

    // Phong bì CRDT tương lai (chưa bật yrs vẫn đi xuyên SyncEngine bình thường)
    let crdt_res = client
        .post(format!("{base}/api/rooms/{id1}/collab/crdt"))
        .bearer_auth(key1)
        .json(&json!({ "slideIndex": 1, "docId": "s02", "updateB64": "AQID", "authorId": "u-minh" }))
        .send()
        .await
        .unwrap();
    assert_eq!(crdt_res.status().as_u16(), 202);

    // Kiểm tra Snapshot phòng A đầy đủ & phòng B trống
    let snap1: CollabSnapshot = client
        .get(format!("{base}/api/rooms/{id1}/collab"))
        .bearer_auth(key1)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(snap1.comments.len(), 1);
    assert_eq!(snap1.brief.unwrap().updated_by, "Minh");
    assert_eq!(snap1.ai_turns.len(), 1);

    let snap2: CollabSnapshot = client
        .get(format!("{base}/api/rooms/{id2}/collab"))
        .bearer_auth(key2)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(snap2.comments.is_empty());
    assert!(snap2.brief.is_none());
    assert!(snap2.ai_turns.is_empty());

    // Kiểm tra timeout 45s tự nhả khoá qua đồng hồ trực tiếp trên SyncEngine
    let t0 = 1_000_000_i64;
    let l = relay.collab.acquire_or_renew_lock(id2, 3, "u-a", "An", t0).unwrap();
    assert_eq!(l.expires_ms, t0 + LOCK_TIMEOUT_MS);
    assert!(relay.collab.acquire_or_renew_lock(id2, 3, "u-b", "Bình", t0 + LOCK_TIMEOUT_MS - 1).is_err());
    let stolen = relay.collab.acquire_or_renew_lock(id2, 3, "u-b", "Bình", t0 + LOCK_TIMEOUT_MS).unwrap();
    assert_eq!(stolen.holder_id, "u-b");
    assert_eq!(stolen.version, 2);
}

#[tokio::test]
async fn collab_ws_two_clients_live_sync() {
    let (base, _relay, _dir) = spawn_relay().await;
    let client = reqwest::Client::new();
    let r: Value = client
        .post(format!("{base}/api/rooms"))
        .bearer_auth("adm-collab")
        .json(&json!({ "name": "Phòng WS" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id = r["id"].as_str().unwrap().to_string();
    let key = r["key"].as_str().unwrap().to_string();

    let (tx1, mut rx1) = tokio::sync::mpsc::unbounded_channel::<CollabWsEvent>();
    let (tx2, mut rx2) = tokio::sync::mpsc::unbounded_channel::<CollabWsEvent>();

    let h1 = spawn_collab_ws(base.clone(), id.clone(), key.clone(), "u1".into(), "Minh".into(), move |ev| {
        let _ = tx1.send(ev);
    });
    let h2 = spawn_collab_ws(base.clone(), id.clone(), key.clone(), "u2".into(), "Lan".into(), move |ev| {
        let _ = tx2.send(ev);
    });

    async fn wait_online(rx: &mut tokio::sync::mpsc::UnboundedReceiver<CollabWsEvent>) {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while let Some(ev) = rx.recv().await {
                if matches!(ev, CollabWsEvent::Status(CollabWsStatus::Online)) {
                    return;
                }
            }
            panic!("WS closed before Online");
        })
        .await
        .expect("timeout waiting Online");
    }

    wait_online(&mut rx1).await;
    wait_online(&mut rx2).await;

    let mut snap2 = CollabSnapshot::default();
    async fn wait_for(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<CollabWsEvent>,
        snap: &mut CollabSnapshot,
        pred: fn(&CollabSnapshot) -> bool,
    ) {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while let Some(ev) = rx.recv().await {
                if let CollabWsEvent::Event(se) = ev {
                    apply_event(snap, &se);
                    if pred(snap) {
                        return;
                    }
                }
            }
            panic!("WS closed before predicate matched");
        })
        .await
        .expect("timeout waiting event");
    }

    // Minh khoá slide 1
    assert!(h1.send(ClientCollabCmd::AcquireLock { slide_index: 1 }));
    wait_for(&mut rx2, &mut snap2, |s| s.locks.iter().any(|l| l.slide_index == 1 && l.holder_id == "u1")).await;

    // Minh thêm bình luận ghim
    assert!(h1.send(ClientCollabCmd::AddComment {
        slide_index: 1,
        x: 420.0,
        y: 260.0,
        body: "Rút gọn tiêu đề".into(),
    }));
    wait_for(&mut rx2, &mut snap2, |s| s.comments.len() == 1).await;
    let cid = snap2.comments[0].id.clone();

    // Lan đánh dấu xong bình luận
    assert!(h2.send(ClientCollabCmd::ResolveComment { comment_id: cid, resolved: true }));
    wait_for(&mut rx2, &mut snap2, |s| s.comments.iter().any(|c| c.resolved)).await;

    // Minh cập nhật <ghi-nho> chung
    assert!(h1.send(ClientCollabCmd::UpdateBrief { markdown: "- **Mục tiêu:** Demo WS".into() }));
    wait_for(&mut rx2, &mut snap2, |s| s.brief.as_ref().is_some_and(|b| b.markdown.contains("Demo WS"))).await;

    // Minh đăng tóm tắt lượt AI
    assert!(h1.send(ClientCollabCmd::PostAiTurn {
        slide_index: Some(1),
        provider: "gemini".into(),
        summary: "Căn đều 3 thẻ KPI".into(),
        files_changed: vec!["slides/02.html".into()],
    }));
    wait_for(&mut rx2, &mut snap2, |s| s.ai_turns.len() == 1).await;

    h1.close();
    h2.close();
}
