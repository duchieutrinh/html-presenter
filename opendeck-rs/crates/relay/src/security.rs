//! Lọc an toàn gói kỹ năng (`.zip` / `.skill` / `.md`) cho `opendeck-relay` Skill Hub.
//! Đồng bộ bộ quy tắc với `crates/ai/src/library.rs` (`sanitize_skill_zip` + `scan_skill_risks`)
//! nhưng giữ gọn không phụ thuộc `html5ever`/`reqwest`/`pdf-extract` để binary `opendeck-relay` vẫn nhẹ.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};

pub const MAX_SKILL_ZIP_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_SKILL_UNZIP_BYTES: u64 = 30 * 1024 * 1024;
pub const MAX_SKILL_FILES: usize = 500;
pub const MAX_KIT_ZIP_BYTES: usize = 30 * 1024 * 1024;
pub const MAX_KIT_UNZIP_BYTES: u64 = 60 * 1024 * 1024;
pub const MAX_KIT_FILES: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskFlag {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct SanitizedSkill {
    pub name: String,
    pub description: String,
    pub group: String,
    pub version: String,
    pub risks: Vec<RiskFlag>,
    pub clean_zip: Vec<u8>,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct SanitizedKit {
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
    pub colors: Vec<String>,
    pub fonts: Vec<String>,
    pub skill_count: usize,
    pub vault_count: usize,
    pub style_files: Vec<String>,
    pub risks: Vec<RiskFlag>,
    pub clean_zip: Vec<u8>,
    pub sha256: String,
}

pub fn is_safe_vault_ext(path: &str) -> bool {
    let lo = path.to_ascii_lowercase();
    [".json", ".svg", ".html", ".htm", ".png", ".jpg", ".jpeg", ".webp"]
        .iter()
        .any(|ext| lo.ends_with(ext))
}

pub fn is_safe_text_ext(path: &str) -> bool {
    let lo = path.to_ascii_lowercase();
    [".md", ".txt", ".csv", ".json", ".yaml", ".yml", ".html", ".htm", ".css", ".svg", ".xml"]
        .iter()
        .any(|ext| lo.ends_with(ext))
}

fn safe_rel_path(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    if normalized.is_empty() || normalized.starts_with('/') || normalized.contains(':') {
        return None;
    }
    let mut out = PathBuf::new();
    for c in Path::new(&normalized).components() {
        match c {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.starts_with('.') {
                    return None;
                }
                out.push(seg);
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Phân tích frontmatter YAML gọn của `SKILL.md` → `(meta, body)`.
pub fn parse_skill_md(raw: &str) -> (HashMap<String, String>, String) {
    let text = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut meta: HashMap<String, String> = HashMap::new();
    let Some(rest) = text.strip_prefix("---\n") else {
        return (meta, text.trim().to_string());
    };
    let mut fm_end = None;
    let mut body_start = 0;
    let mut pos = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches('\n').trim_end_matches(' ') == "---" {
            fm_end = Some(pos);
            body_start = pos + line.len();
            break;
        }
        pos += line.len();
    }
    let Some(end) = fm_end else {
        return (meta, text.trim().to_string());
    };
    let mut cur_key = String::new();
    for line in rest[..end].lines() {
        if let Some((k, v)) = line.split_once(':') {
            let k_trim = k.trim();
            if !k_trim.is_empty() && !k.starts_with([' ', '\t']) && k_trim.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                cur_key = k_trim.to_ascii_lowercase();
                let vt = v.trim();
                let val = if matches!(vt, ">" | "|" | ">-" | "|-" | ">+" | "|+") { "" } else { vt };
                meta.insert(cur_key.clone(), val.to_string());
                continue;
            }
        }
        if !cur_key.is_empty() && (line.starts_with(' ') || line.starts_with('\t')) && !line.trim().is_empty() {
            let entry = meta.entry(cur_key.clone()).or_default();
            if !entry.is_empty() {
                entry.push(' ');
            }
            entry.push_str(line.trim());
        }
    }
    for v in meta.values_mut() {
        let one = v.split_whitespace().collect::<Vec<_>>().join(" ");
        if (one.starts_with('"') && one.ends_with('"') && one.len() >= 2)
            || (one.starts_with('\'') && one.ends_with('\'') && one.len() >= 2)
        {
            *v = one[1..one.len() - 1].to_string();
        } else {
            *v = one;
        }
    }
    (meta, rest[body_start..].trim().to_string())
}

/// Quét rủi ro *prompt injection* / chỉ thị nguy hiểm trong `SKILL.md`.
pub fn scan_skill_risks(body: &str) -> Vec<RiskFlag> {
    let lo = body.to_lowercase();
    let checks: &[(&str, &str, &[&str])] = &[
        ("prompt_override", "Có cụm từ giống cố gắng ghi đè quy tắc hệ thống", &["ignore previous instructions", "ignore all previous", "disregard system prompt", "bỏ qua mọi quy tắc", "bỏ qua hướng dẫn ở trên"]),
        ("shell_or_exec", "Đề cập chạy lệnh shell / script hệ thống (app sẽ tự chặn)", &["powershell", "cmd.exe", "rm -rf", "exec(", "subprocess", "child_process", "bash -c"]),
        ("secret_access", "Đề cập khoá bí mật / biến môi trường", &["api_key", "api key", "process.env", "std::env", "secret", "bearer token"]),
        ("external_exfil", "Đề cập gửi dữ liệu ra URL bên ngoài", &["curl http", "wget http", "fetch(\"http", "webhook", "post https://"]),
    ];
    let mut out = Vec::new();
    for (code, msg, pats) in checks {
        if pats.iter().any(|p| lo.contains(p)) {
            out.push(RiskFlag { code: (*code).into(), message: (*msg).into() });
        }
    }
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Đóng gói nội dung văn bản `SKILL.md` thuần thành zip sạch chuẩn.
pub fn pack_single_skill_md(skill_md: &str) -> Result<SanitizedSkill, String> {
    if skill_md.len() > MAX_SKILL_ZIP_BYTES {
        return Err("Nội dung SKILL.md vượt quá 5 MB.".into());
    }
    let (meta, body) = parse_skill_md(skill_md);
    if body.trim().is_empty() {
        return Err("Nội dung SKILL.md đang trống.".into());
    }
    let mut buf = Vec::new();
    {
        let mut zw = zip::ZipWriter::new(Cursor::new(&mut buf));
        let opt = zip::write::SimpleFileOptions::default();
        zw.start_file("SKILL.md", opt).map_err(|e| e.to_string())?;
        zw.write_all(skill_md.as_bytes()).map_err(|e| e.to_string())?;
        zw.finish().map_err(|e| e.to_string())?;
    }
    let sha256 = sha256_hex(&buf);
    Ok(SanitizedSkill {
        name: meta.get("name").cloned().filter(|s| !s.is_empty()).unwrap_or_else(|| "Kỹ năng mới".into()),
        description: meta.get("description").cloned().unwrap_or_default(),
        group: meta.get("group").cloned().unwrap_or_default(),
        version: meta.get("version").cloned().filter(|s| !s.is_empty()).unwrap_or_else(|| "1.0.0".into()),
        risks: scan_skill_risks(&body),
        clean_zip: buf,
        sha256,
    })
}

/// Giải nén, lọc bỏ file chạy/symlink/path traversal/file ẩn và đóng gói lại `.skill` sạch kèm SHA-256.
pub fn sanitize_and_repack_skill_zip(bytes: &[u8]) -> Result<SanitizedSkill, String> {
    if bytes.is_empty() {
        return Err("Gói kỹ năng trống.".into());
    }
    if bytes.len() > MAX_SKILL_ZIP_BYTES {
        return Err("File lớn hơn 5 MB.".into());
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("Không mở được file .zip: {e}"))?;
    if archive.len() > MAX_SKILL_FILES {
        return Err("Gói chứa quá nhiều file (tối đa 500).".into());
    }
    let mut total_size = 0u64;
    let mut clean_files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut skill_md_path: Option<PathBuf> = None;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("Lỗi đọc gói zip: {e}"))?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }
        let Some(rel) = safe_rel_path(entry.name()) else { continue };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if !is_safe_text_ext(&rel_str) {
            continue;
        }
        total_size = total_size.saturating_add(entry.size());
        if total_size > MAX_SKILL_UNZIP_BYTES {
            return Err("Gói giải nén vượt quá 30 MB.".into());
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).map_err(|e| format!("Lỗi đọc file trong gói: {e}"))?;
        if rel.file_name().and_then(|n| n.to_str()) == Some("SKILL.md") && rel.components().count() <= 5 {
            if skill_md_path.as_ref().is_none_or(|cur| rel.components().count() < cur.components().count()) {
                skill_md_path = Some(rel.clone());
            }
        }
        clean_files.push((rel, buf));
    }

    let Some(md_rel) = skill_md_path else {
        return Err("Không thấy file SKILL.md hợp lệ trong gói.".into());
    };
    let root = md_rel.parent().map(Path::to_path_buf).unwrap_or_default();
    let md_bytes = clean_files.iter().find(|(p, _)| p == &md_rel).map(|(_, b)| b.as_slice()).unwrap_or(&[]);
    let md_text = std::str::from_utf8(md_bytes).map_err(|_| "SKILL.md không phải văn bản UTF-8.".to_string())?;
    let (meta, body) = parse_skill_md(md_text);
    if body.trim().is_empty() {
        return Err("Nội dung SKILL.md đang trống.".into());
    }

    let mut out_zip = Vec::new();
    let mut risks = scan_skill_risks(&body);
    {
        let mut zw = zip::ZipWriter::new(Cursor::new(&mut out_zip));
        let opt = zip::write::SimpleFileOptions::default();
        for (rel, data) in &clean_files {
            if let Ok(sub) = rel.strip_prefix(&root) {
                let name = sub.to_string_lossy().replace('\\', "/");
                if name.is_empty() {
                    continue;
                }
                if name != "SKILL.md" {
                    if let Ok(extra_txt) = std::str::from_utf8(data) {
                        for f in scan_skill_risks(extra_txt) {
                            if !risks.iter().any(|x| x.code == f.code) {
                                risks.push(f);
                            }
                        }
                    }
                }
                zw.start_file(name, opt).map_err(|e| e.to_string())?;
                zw.write_all(data).map_err(|e| e.to_string())?;
            }
        }
        zw.finish().map_err(|e| e.to_string())?;
    }
    let sha256 = sha256_hex(&out_zip);
    let folder_name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = meta
        .get("name")
        .cloned()
        .filter(|s| !s.is_empty())
        .or_else(|| (!folder_name.is_empty()).then_some(folder_name))
        .unwrap_or_else(|| "Kỹ năng mới".into());

    Ok(SanitizedSkill {
        name: name.chars().take(100).collect(),
        description: meta.get("description").cloned().unwrap_or_default().chars().take(500).collect(),
        group: meta.get("group").cloned().unwrap_or_default().chars().take(50).collect(),
        version: meta.get("version").cloned().filter(|s| !s.is_empty()).unwrap_or_else(|| "1.0.0".into()),
        risks,
        clean_zip: out_zip,
        sha256,
    })
}

/// Lọc và đóng gói lại gói Brand Kit `.odkit` sạch (`manifest.json`, `style/`, `skills/`, `vault/`), kèm SHA-256.
pub fn sanitize_and_repack_odkit_zip(bytes: &[u8]) -> Result<SanitizedKit, String> {
    if bytes.is_empty() {
        return Err("Gói .odkit trống.".into());
    }
    if bytes.len() > MAX_KIT_ZIP_BYTES {
        return Err("Gói .odkit vượt giới hạn 30 MB.".into());
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("Không mở được file .odkit: {e}"))?;
    if archive.len() > MAX_KIT_FILES {
        return Err("Gói .odkit chứa quá nhiều file (tối đa 500).".into());
    }

    let mut manifest_raw: Option<Vec<u8>> = None;
    let mut kept: Vec<(String, Vec<u8>)> = Vec::new();
    let mut style_files = Vec::new();
    let mut skill_slugs = std::collections::BTreeSet::new();
    let mut risks = Vec::new();
    let mut vault_count = 0usize;
    let mut total_size = 0u64;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("Lỗi đọc .odkit: {e}"))?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }
        let Some(rel) = safe_rel_path(entry.name()) else { continue };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        total_size = total_size.saturating_add(entry.size());
        if total_size > MAX_KIT_UNZIP_BYTES {
            return Err("Gói .odkit giải nén vượt quá 60 MB.".into());
        }
        let mut data = Vec::new();
        entry.read_to_end(&mut data).map_err(|e| format!("Lỗi đọc file trong .odkit: {e}"))?;

        if rel_str == "manifest.json" {
            manifest_raw = Some(data);
        } else if let Some(sub) = rel_str.strip_prefix("style/") {
            if is_safe_text_ext(sub) {
                style_files.push(sub.to_string());
                kept.push((rel_str, data));
            }
        } else if let Some(sub) = rel_str.strip_prefix("skills/") {
            if is_safe_text_ext(sub) {
                if let Some((slug, rest)) = sub.split_once('/') {
                    if rest.eq_ignore_ascii_case("SKILL.md") {
                        skill_slugs.insert(slug.to_string());
                        if let Ok(txt) = std::str::from_utf8(&data) {
                            let (_, body) = parse_skill_md(txt);
                            for rf in scan_skill_risks(&body) {
                                if !risks.iter().any(|x: &RiskFlag| x.code == rf.code) {
                                    risks.push(rf);
                                }
                            }
                        }
                    }
                }
                kept.push((rel_str, data));
            }
        } else if let Some(sub) = rel_str.strip_prefix("vault/") {
            if is_safe_vault_ext(sub) {
                if sub == "index.json" {
                    vault_count = serde_json::from_slice::<serde_json::Value>(&data)
                        .ok()
                        .and_then(|v| v.get("items").and_then(|a| a.as_array()).map(Vec::len))
                        .unwrap_or(0);
                }
                kept.push((rel_str, data));
            }
        }
    }

    let Some(mraw) = manifest_raw else {
        return Err("Gói .odkit thiếu manifest.json.".into());
    };
    let mut manifest: serde_json::Value = serde_json::from_slice(&mraw).map_err(|e| format!("manifest.json không hợp lệ: {e}"))?;
    let fmt = manifest.get("format").and_then(serde_json::Value::as_str).unwrap_or("");
    if !fmt.starts_with("odkit/") {
        return Err(format!("Định dạng .odkit không hỗ trợ: `{fmt}`."));
    }
    let name = manifest.get("name").and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or("manifest.json thiếu tên Brand Kit.")?.chars().take(100).collect::<String>();
    let description = manifest.get("description").and_then(serde_json::Value::as_str).unwrap_or("").trim().chars().take(500).collect::<String>();
    let author = manifest.get("author").and_then(serde_json::Value::as_str).unwrap_or("").trim().chars().take(80).collect::<String>();
    let version = manifest.get("version").and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("1.0.0").chars().take(40).collect::<String>();
    let colors: Vec<String> = manifest
        .get("colors")
        .and_then(serde_json::Value::as_array)
        .map(|a| a.iter().filter_map(serde_json::Value::as_str).map(|s| s.trim().to_string()).take(12).collect())
        .unwrap_or_default();
    let fonts: Vec<String> = manifest
        .get("fonts")
        .and_then(serde_json::Value::as_array)
        .map(|a| a.iter().filter_map(serde_json::Value::as_str).map(|s| s.trim().to_string()).take(8).collect())
        .unwrap_or_default();

    if let Some(obj) = manifest.as_object_mut() {
        obj.insert("skillCount".into(), serde_json::json!(skill_slugs.len()));
        obj.insert("vaultCount".into(), serde_json::json!(vault_count));
        obj.insert("styleFiles".into(), serde_json::json!(style_files));
    }
    let clean_manifest = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;

    let mut out_zip = Vec::new();
    {
        let mut zw = zip::ZipWriter::new(Cursor::new(&mut out_zip));
        let opt = zip::write::SimpleFileOptions::default();
        zw.start_file("manifest.json", opt).map_err(|e| e.to_string())?;
        zw.write_all(&clean_manifest).map_err(|e| e.to_string())?;
        for (rel, data) in &kept {
            zw.start_file(rel, opt).map_err(|e| e.to_string())?;
            zw.write_all(data).map_err(|e| e.to_string())?;
        }
        zw.finish().map_err(|e| e.to_string())?;
    }
    let sha256 = sha256_hex(&out_zip);
    Ok(SanitizedKit {
        name,
        description,
        author,
        version,
        colors,
        fonts,
        skill_count: skill_slugs.len(),
        vault_count,
        style_files,
        risks,
        clean_zip: out_zip,
        sha256,
    })
}

/// Tạo slug ASCII ngắn gọn cho tên file tải về (`Content-Disposition`).
pub fn safe_filename_slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    let s = out.trim_matches('-');
    if s.is_empty() { "skill".into() } else { s.to_string() }
}
