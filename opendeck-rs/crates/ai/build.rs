// Nhúng khuôn bộ slide chuẩn (chuan/template) và 24 kỹ năng AI (library/) vào thư viện:
// chạy offline 100%, không cần chép thư mục đi kèm.
use std::path::Path;

fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    v.sort();
    for p in v {
        if p.is_dir() {
            walk(&p, base, out);
        } else {
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            out.push(format!("    ({rel:?}, include_bytes!({:?})),\n", p.display().to_string()));
        }
    }
}

fn main() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out_dir = std::env::var("OUT_DIR").unwrap();

    let tpl_root = manifest.join("chuan/template");
    println!("cargo:rerun-if-changed=chuan");
    let mut tpl_items = Vec::new();
    walk(&tpl_root, &tpl_root, &mut tpl_items);
    let tpl_code = format!("pub static TEMPLATE: &[(&str, &[u8])] = &[\n{}];\n", tpl_items.concat());
    std::fs::write(Path::new(&out_dir).join("template.rs"), tpl_code).unwrap();

    let lib_root = manifest.join("library");
    println!("cargo:rerun-if-changed=library");
    let mut lib_items = Vec::new();
    walk(&lib_root, &lib_root, &mut lib_items);
    let lib_code = format!("pub static BUILTIN_SKILLS: &[(&str, &[u8])] = &[\n{}];\n", lib_items.concat());
    std::fs::write(Path::new(&out_dir).join("builtin_skills.rs"), lib_code).unwrap();
}
