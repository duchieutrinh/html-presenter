//! Trọn vòng: tạo phòng → app nối vào → điện thoại vào /j/<mã> → xem, SSE, khoá phòng.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

async fn start_relay(dir: &std::path::Path) -> String {
    let r = relay::Relay::new(relay::Config { data_dir: dir.to_path_buf(), admin_token: "admintok".into(), public: None, require_skill_approval: false });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(relay::serve(r, l));
    format!("http://{addr}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn room_flow() {
    let dir = tempfile::tempdir().unwrap();
    let base = start_relay(dir.path()).await;
    let c = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();

    // tạo phòng cần token quản trị
    assert_eq!(c.post(format!("{base}/api/rooms")).send().await.unwrap().status(), 401);
    let room = remote::relay::create_room(&base, "admintok", "Họp quý").await.unwrap();
    assert_eq!(room.id.len(), 6);
    assert!(room.join_url.ends_with(&format!("/j/{}", room.id)) && room.key.is_some());
    let qr = remote::relay::fetch_qr(&room.qr_url).await.unwrap();
    assert!(qr.starts_with("<svg"));

    // chưa có app nối vào: trang "Chưa bắt đầu"
    let r = c.get(&room.join_url).send().await.unwrap();
    assert_eq!(r.status(), 503);
    assert!(r.text().await.unwrap().contains("Chưa bắt đầu"));

    // app: máy chủ nội bộ + nối vào phòng
    let cfg = remote::RemoteConfig { bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0), lan_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)), ..Default::default() };
    let (srv, _ev) = remote::RemoteServer::start(cfg).await.unwrap();
    let key = room.key.clone().unwrap();
    let link = remote::relay::RelayRoom { server: base.clone(), id: room.id.clone(), key: key.clone() };
    let _h = remote::relay::spawn_host(link, srv.port(), srv.audience_code().to_string(), |_| {});
    let mut ok = false;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if remote::relay::get_room(&base, &room.id, &key).await.unwrap().host_online { ok = true; break }
    }
    assert!(ok, "app chưa nối được vào phòng");
    tokio::time::sleep(Duration::from_millis(200)).await;

    // /j/<mã> → trang xem của app (qua máy chủ phòng)
    let r = c.get(&room.join_url).send().await.unwrap();
    assert_eq!(r.status(), 307);
    let loc = r.headers()["location"].to_str().unwrap().to_string();
    assert_eq!(loc, format!("/r/{}/watch?k={}", room.id, srv.audience_code()));
    let page = c.get(format!("{base}{loc}")).send().await.unwrap();
    assert_eq!(page.status(), 200);
    assert!(page.text().await.unwrap().contains("manifest.webmanifest"));
    let st = c.get(format!("{base}/r/{}/watch/state?k={}", room.id, srv.audience_code())).send().await.unwrap();
    assert_eq!(st.status(), 200);
    let _: serde_json::Value = st.json().await.unwrap();
    // mã khán giả sai vẫn bị app chặn
    assert_eq!(c.get(format!("{base}/r/{}/watch/state?k=zzz", room.id)).send().await.unwrap().status(), 403);

    // SSE chạy qua máy chủ phòng theo luồng
    let mut sse = c.get(format!("{base}/r/{}/watch/events?k={}", room.id, srv.audience_code())).send().await.unwrap();
    assert_eq!(sse.status(), 200);
    let first = tokio::time::timeout(Duration::from_secs(5), sse.chunk()).await.unwrap().unwrap().unwrap();
    assert!(String::from_utf8_lossy(&first).contains("event: update"));
    drop(sse);

    // PWA của phòng mở lại vào /j/<mã>
    let mf: serde_json::Value = c.get(format!("{base}/r/{}/manifest.webmanifest", room.id)).send().await.unwrap().json().await.unwrap();
    assert_eq!(mf["start_url"], format!("/j/{}", room.id));

    // khoá phòng bằng khoá của phòng → điện thoại thấy "Phòng đang khoá"
    let locked = remote::relay::set_enabled(&base, &room.id, &key, false).await.unwrap();
    assert!(!locked.enabled && !locked.active);
    let r = c.get(format!("{base}/r/{}/watch/state?k={}", room.id, srv.audience_code())).send().await.unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("Phòng đang khoá"));

    // khoá sai không mở được
    assert!(remote::relay::set_enabled(&base, &room.id, "sai", true).await.is_err());

    // danh sách (quản trị) + lưu xuống đĩa
    let list: Vec<serde_json::Value> = c.get(format!("{base}/api/rooms")).bearer_auth("admintok").send().await.unwrap().json().await.unwrap();
    assert_eq!(list.len(), 1);
    assert!(dir.path().join("rooms.json").exists());
}
