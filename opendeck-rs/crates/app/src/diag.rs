//! Ghi log chẩn đoán liên tục ra `<dataDir>\logs\opendeck.log` (flush ngay lập tức mỗi dòng)
//! để theo dõi trực tiếp bằng PowerShell (`Get-Content ... -Wait -Tail 50`) kể cả ở bản release
//! không có cửa sổ console (`windows_subsystem = "windows"`).
//!
//! Bật mặc định; đặt `OPENDECK_LOG=0` để tắt. Tự xoay file khi vượt quá 5 MB (`opendeck.log.1`).

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const MAX_BYTES: u64 = 5 * 1024 * 1024;

struct Logger {
    path: PathBuf,
    file: Option<File>,
    started: Instant,
    enabled: bool,
}

static LOGGER: OnceLock<Mutex<Logger>> = OnceLock::new();

fn enabled_from_env() -> bool {
    match std::env::var("OPENDECK_LOG") {
        Ok(v) => {
            let s = v.trim().to_ascii_lowercase();
            !(s == "0" || s == "false" || s == "off" || s == "no")
        }
        Err(_) => true,
    }
}

fn open_file(path: &Path) -> Option<File> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() >= MAX_BYTES {
            let rot = path.with_extension("log.1");
            let _ = fs::rename(path, rot);
        }
    }
    OpenOptions::new().create(true).append(true).open(path).ok()
}

fn stamp(started: Instant) -> String {
    let up = started.elapsed();
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let sec_day = (ms / 1000) % 86_400;
    let hh = (sec_day / 3600 + 7) % 24;
    let mm = (sec_day % 3600) / 60;
    let ss = sec_day % 60;
    let mmm = ms % 1000;
    format!("{hh:02}:{mm:02}:{ss:02}.{mmm:03} +{:.3}s", up.as_secs_f64())
}

/// Khởi tạo file log `<data_dir>/logs/opendeck.log` và gắn panic hook ghi trực tiếp vào file.
pub fn init(data_dir: &Path) -> PathBuf {
    let path = data_dir.join("logs").join("opendeck.log");
    let enabled = enabled_from_env();
    let started = Instant::now();
    let file = if enabled { open_file(&path) } else { None };
    let _ = LOGGER.set(Mutex::new(Logger {
        path: path.clone(),
        file,
        started,
        enabled,
    }));
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log("PANIC", &format!("{info}"));
        prev(info);
    }));
    log("BOOT", &format!("===== OpenDeck start pid={} log={} =====", std::process::id(), path.display()));
    path
}

/// Đường dẫn file log hiện tại (nếu đã khởi tạo).
pub fn log_path() -> Option<PathBuf> {
    LOGGER.get().and_then(|m| m.lock().ok()).map(|g| g.path.clone())
}

/// Ghi một dòng log đã flush ngay lập tức (an toàn đa luồng).
pub fn log(tag: &str, msg: &str) {
    let Some(m) = LOGGER.get() else {
        eprintln!("[{tag}] {msg}");
        return;
    };
    let Ok(mut g) = m.lock() else { return };
    if !g.enabled {
        return;
    }
    let line = format!("[{}] [{tag}] {msg}\n", stamp(g.started));
    if cfg!(debug_assertions) || std::env::var_os("OPENDECK_LOG_STDERR").is_some() {
        let _ = std::io::stderr().write_all(line.as_bytes());
    }
    if g.file.as_ref().and_then(|f| f.metadata().ok()).is_some_and(|mt| mt.len() >= MAX_BYTES) {
        g.file = open_file(&g.path);
    }
    if let Some(f) = g.file.as_mut() {
        let _ = f.write_all(line.as_bytes());
        let _ = f.flush();
    }
}
