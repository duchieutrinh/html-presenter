//! Trình sửa slide của OpenDeck (bản Rust): mọi việc phía sau IPC `edit:*` của bản Electron
//! (src/lib/deckedit.js, htmledit.js, shared.js, components.js, configjs.js, library.js) và
//! HTML có chú thích `?hpedit` cho lớp phủ trình sửa.
//!
//! Địa chỉ phần tử: id = thứ tự duyệt trước (pre-order) các phần tử có thẻ mở thật trong `<body>`,
//! không đi vào `<script>`/`<style>`/`<template>` — giống hệt bản JS, nên lớp phủ trình sửa
//! (đọc `data-hp` từ HTML `?hpedit`) dùng lại nguyên được.

pub mod components;
pub mod configjs;
pub mod dom;
mod editor;
mod entities;
pub mod htmledit;
pub mod i18n;
pub mod library;
pub mod shared;
pub mod spell;

pub use components::Component;
pub use editor::*;
pub use htmledit::{annotate, apply_op, hash, index, outer_of, EditError, Op, Result};
pub use library::{library, trash, LibraryItem};
#[doc(hidden)]
pub const EDITOR_HEAD_FOR_TESTS: &str = EDIT_HEAD;

/// Chèn CSS ẩn ghi chú (`aside.notes`) vào HTML slide khi phục vụ bình thường (không `?hpedit`).
pub fn hide_notes(html: &str) -> String {
    const HIDE: &str = "<style data-hp>aside.notes{display:none!important}</style>";
    match html.to_ascii_lowercase().find("</head>") {
        Some(i) => format!("{}{HIDE}{}", &html[..i], &html[i..]),
        None => format!("{HIDE}{html}"),
    }
}

/// HTML trả cho `hp://…/deck/<id>/<file>.html`: có `?hpedit` → bản chú thích cho trình sửa,
/// không thì bản gốc có ẩn ghi chú.
pub fn serve_slide(editor: &Editor, rel: &str, hpedit: bool) -> Result<String> {
    if hpedit {
        return editor.annotated(rel);
    }
    let p = editor.abs(rel)?;
    Ok(hide_notes(&std::fs::read_to_string(p)?))
}
