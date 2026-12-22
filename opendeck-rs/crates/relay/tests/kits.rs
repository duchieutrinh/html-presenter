use relay::{router, Config, Relay};
use serde_json::{json, Value};
use std::io::{Cursor, Write};
use std::net::SocketAddr;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn build_odkit(with_malware: bool) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut zw = ZipWriter::new(Cursor::new(&mut buf));
        let opt = SimpleFileOptions::default();
        let manifest = json!({
            "format": "odkit/1",
            "id": "hitex-brand",
            "name": "HITEX Brand Kit",
            "description": "Màu đỏ cam, font Việt, logo và kỹ năng nội bộ",
            "author": "Design Team",
            "version": "1.0.0",
            "colors": ["#0f172a", "#d35230"],
            "fonts": ["Be Vietnam Pro"]
        });
        zw.start_file("manifest.json", opt).unwrap();
        zw.write_all(manifest.to_string().as_bytes()).unwrap();
        zw.start_file("style/theme.css", opt).unwrap();
        zw.write_all(b":root{--acc:#d35230}").unwrap();
        zw.start_file("skills/brand-tone/SKILL.md", opt).unwrap();
        zw.write_all(b"---\nname: Brand Tone\n---\nGiu giong dieu suc tich, ro rang.").unwrap();
        zw.start_file("vault/index.json", opt).unwrap();
        zw.write_all(br#"{"items":[{"id":"a1","name":"Logo","kind":"svg","file":"assets/a1.svg"}]}"#).unwrap();
        zw.start_file("vault/assets/a1.svg", opt).unwrap();
        zw.write_all(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#d35230"/></svg>"##.as_bytes()).unwrap();
        if with_malware {
            zw.start_file("style/bad.exe", opt).unwrap();
            zw.write_all(b"MZ").unwrap();
            zw.start_file("../escape.txt", opt).unwrap();
            zw.write_all(b"evil").unwrap();
        }
        zw.finish().unwrap();
    }
    buf
}

async fn spawn_relay(require_approval: bool) -> (String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = Config {
        data_dir: dir.path().to_path_buf(),
        admin_token: "adm-secret".into(),
        public: None,
        require_skill_approval: require_approval,
    };
    let r = Relay::new(cfg);
    let app = router(r);
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = ln.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(ln, app.into_make_service_with_connect_info::<SocketAddr>()).await;
    });
    (format!("http://{addr}"), dir)
}

#[tokio::test]
async fn brand_kit_odkit_fts5_sanitizes_and_moderates() {
    let (base, _dir) = spawn_relay(true).await;
    let c = reqwest::Client::new();
    let kit_bytes = build_odkit(true);

    // Upload với require_skill_approval = true → pending_review
    let up = c
        .post(format!("{base}/api/kits"))
        .header("content-type", "application/zip")
        .header("x-tenant-id", "team-a")
        .body(kit_bytes)
        .send()
        .await
        .unwrap();
    assert_eq!(up.status(), 201);
    let rec: Value = up.json().await.unwrap();
    let id = rec["id"].as_str().unwrap().to_string();
    assert_eq!(rec["status"], "pending_review");
    assert_eq!(rec["skillCount"], 1);
    assert_eq!(rec["vaultCount"], 1);
    assert_eq!(rec["styleFiles"], json!(["theme.css"])); // bad.exe & ../escape.txt đã bị loại

    // Khách thường chưa thấy pending_review
    let pub_list: Value = c.get(format!("{base}/api/kits?tenant=team-a")).send().await.unwrap().json().await.unwrap();
    assert_eq!(pub_list.as_array().unwrap().len(), 0);

    // Admin duyệt sang approved
    let patch = c
        .patch(format!("{base}/api/kits/{id}/status?tenant=team-a"))
        .header("authorization", "Bearer adm-secret")
        .json(&json!({ "status": "approved" }))
        .send()
        .await
        .unwrap();
    assert_eq!(patch.status(), 200);

    // Tìm FTS5 theo từ khoá "HITEX"
    let found: Value = c.get(format!("{base}/api/kits?tenant=team-a&q=HITEX")).send().await.unwrap().json().await.unwrap();
    assert_eq!(found.as_array().unwrap().len(), 1);

    // Tải về kèm x-kit-sha256 khớp và không còn bad.exe
    let dl = c.get(format!("{base}/api/kits/{id}/download?tenant=team-a")).send().await.unwrap();
    assert_eq!(dl.status(), 200);
    let sha_hdr = dl.headers().get("x-kit-sha256").unwrap().to_str().unwrap().to_string();
    let dl_bytes = dl.bytes().await.unwrap();
    assert_eq!(sha_hdr, relay::security::sha256_hex(&dl_bytes));
    let mut z = zip::ZipArchive::new(Cursor::new(&dl_bytes)).unwrap();
    let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).collect();
    assert!(!names.iter().any(|n| n.contains("bad.exe") || n.contains("escape")));
    assert!(names.iter().any(|n| n == "manifest.json"));

    // Xoá
    let del = c
        .delete(format!("{base}/api/kits/{id}?tenant=team-a"))
        .header("authorization", "Bearer adm-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(del.status(), 204);
}
