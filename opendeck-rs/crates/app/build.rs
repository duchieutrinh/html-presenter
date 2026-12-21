// Gói bridge (Rust → WASM) được nhúng thẳng vào file chạy; phải dựng trước bằng scripts/build-bridge.sh (hoặc .ps1 trên Windows).
fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/bridge");
    for f in ["bridge.js", "bridge_bg.wasm"] {
        let p = dir.join(f);
        if !p.is_file() {
            let hint = if cfg!(windows) { "scripts\\build-bridge.ps1" } else { "scripts/build-bridge.sh" };
            panic!("Thiếu {}: chạy {} trước.", p.display(), hint);
        }
        println!("cargo:rerun-if-changed={}", p.display());
    }
}
