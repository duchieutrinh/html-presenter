//! Crate `remote` của OpenDeck: điện thoại điều khiển / xem trình chiếu qua mạng LAN hoặc Internet.
//! Port của `src/lib/remote.js`, `src/lib/qrcode.js`, `src/lib/tunnel.js` và `exportQaMarkdown` (bản Electron).
//!
//! # Hai vai trò
//! - Diễn giả: `http://<ip>:<cổng>/?t=<token>` — điều khiển slide, xem ghi chú, quản lý Q&A, bình chọn.
//! - Khán giả: `http://<ip>:<cổng>/watch?k=<mã>` — xem slide (đã bỏ ghi chú), chỉ lướt lại slide đã chiếu
//!   (`maxReached`), gửi câu hỏi / cảm xúc / phiếu bầu.
//!
//! Sai token / mã → 403. Đường dẫn, JSON và sự kiện SSE (`update`, `draw`, `ping`) giữ y như bản JS để
//! trang điện thoại (assets/presenter.html, assets/watch.html — chép nguyên từ remote.js) chạy không đổi.
//!
//! # Dùng trong app
//! ```no_run
//! # async fn demo() -> std::io::Result<()> {
//! use remote::*;
//! let audience = AudienceState::shared();               // Q&A + bình chọn, dùng chung với app
//! let (srv, mut events) = RemoteServer::start(RemoteConfig { audience: audience.clone(), ..Default::default() }).await?;
//! srv.set_deck(Some(RemoteDeck { id: "d1".into(), root: "/path/deck".into(), ..Default::default() }));
//! let mut snap = Snapshot::default();                    // giống snapshot() của main.js
//! audience.lock().unwrap().fill(&mut snap);
//! srv.broadcast(&snap);
//! let info = srv.info();                                 // link + QR SVG cho diễn giả / khán giả
//! # let _ = info;
//! while let Some(ev) = events.recv().await {
//!     match ev {
//!         RemoteEvent::Cmd { name, arg } => {
//!             if !audience.lock().unwrap().apply_cmd(&name, &arg) { /* next/prev/goto… */ }
//!         }
//!         RemoteEvent::Reaction { .. } | RemoteEvent::Question(_) | RemoteEvent::Vote { .. } => {}
//!         RemoteEvent::ClientsChanged { .. } => {}
//!     }
//! }
//! srv.stop().await;
//! # Ok(()) }
//! ```
//! Đường hầm: [`TunnelManager`] (tải cloudflared, mở Quick Tunnel, URL tự nhập); khi trạng thái đổi app gọi
//! [`RemoteServer::set_public_base`] với `status.url`.

pub mod collab;
mod model;
mod payload;
pub mod relay;
mod server;
mod tunnel;

pub use model::{AudienceState, Draw, LangOption, Poll, PollOption, Question, RemoteDeck, RemoteSlide, SharedAudience, Snapshot, Timer, QA_MAX};
pub use payload::{export_qa_markdown, export_qa_markdown_at, qr_svg, strip_notes};
pub use server::{pick_lan_ip, RoomLink, RemoteConfig, RemoteEvent, RemoteInfo, RemoteServer, SlideTranslator, ALLOWED_CMDS, REACTIONS};
pub use tunnel::{asset_name, clean_custom_url, download_url, is_registered, parse_tunnel_url, TunnelManager, TunnelStatus};
