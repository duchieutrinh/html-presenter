//! `opendeck-relay`: máy chủ phòng OpenDeck.
//!
//! Biến môi trường:
//! - `RELAY_ADDR` (mặc định `0.0.0.0:8787`)
//! - `RELAY_DATA` thư mục lưu phòng (mặc định `./relay-data`)
//! - `RELAY_ADMIN_TOKEN` token quản trị; không đặt thì tự tạo và lưu ở `<RELAY_DATA>/admin-token`
//! - `RELAY_PUBLIC` gốc công khai, vd `https://relay.example.com` (đặt sau proxy HTTPS)
//! - `RELAY_REQUIRE_SKILL_APPROVAL` (`true`/`1` để mọi kỹ năng gửi lên vào `pending_review` chờ duyệt)

use std::path::PathBuf;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let addr = std::env::var("RELAY_ADDR").unwrap_or_else(|_| "0.0.0.0:8787".into());
    let data_dir = PathBuf::from(std::env::var("RELAY_DATA").unwrap_or_else(|_| "relay-data".into()));
    std::fs::create_dir_all(&data_dir)?;
    let admin_token = match std::env::var("RELAY_ADMIN_TOKEN").ok().filter(|s| !s.trim().is_empty()) {
        Some(t) => t.trim().to_string(),
        None => {
            let f = data_dir.join("admin-token");
            match std::fs::read_to_string(&f).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                Some(t) => t,
                None => {
                    use rand::Rng;
                    let t: String = (0..24).map(|_| format!("{:02x}", rand::thread_rng().gen::<u8>())).collect();
                    std::fs::write(&f, &t)?;
                    eprintln!("Đã tạo token quản trị, lưu ở {}", f.display());
                    t
                }
            }
        }
    };
    let public = std::env::var("RELAY_PUBLIC").ok().filter(|s| !s.trim().is_empty());
    let require_skill_approval = std::env::var("RELAY_REQUIRE_SKILL_APPROVAL")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"));
    let relay = relay::Relay::new(relay::Config { data_dir, admin_token, public, require_skill_approval });
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    eprintln!("opendeck-relay đang chạy ở http://{addr} (quản trị: /admin, duyệt skill: {require_skill_approval})");
    relay::serve(relay, listener).await
}
