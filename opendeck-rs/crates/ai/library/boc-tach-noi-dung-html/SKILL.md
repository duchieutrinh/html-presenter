---
name: Bóc tách nội dung HTML tiết kiệm token
group: Nội dung
description: Trích và sửa chỉ phần chữ có nghĩa (Tiêu đề, Nội dung, Ghi chú) từ file HTML nặng CSS/SVG/script/comment; giảm 90–99% token và áp dụng thống nhất cho mọi provider AI.
---
# Bóc tách nội dung HTML tiết kiệm token

Khi làm việc với slide HTML hoặc trang HTML giàu giao diện (CSS nội tuyến, SVG biểu đồ, JS, `<!-- comment -->`, base64), **tuyệt đối không đọc nguyên văn cả file HTML** nếu tác vụ chỉ liên quan đến chữ nghĩa.

## 1. Phân loại nội dung cần trích vs phải bỏ
- **Giữ lại (3 scope có mã khối ổn định):**
  - `t1` (`title`): tiêu đề metadata (`deck.json` / `assets/config.js`).
  - `t2` (`title`): thẻ `<title>` trong `<head>` (bỏ nếu trùng `t1`).
  - `b1, b2, ...` (`body`): text node hiển thị trong `<body>` ngoài `<aside class="notes">`.
  - `n0` (`notes`): ghi chú metadata; `n1, n2, ...` (`notes`): chữ trong `<aside class="notes">`.
- **Loại bỏ tuyệt đối:** `<!-- HTML comment -->`, `<script>`, `<style>`, `<svg>`, `<noscript>`, `<template>`, mọi thuộc tính (`class`, `style`, `data-*`, `src`, `href`), và các thẻ `<head>` khác ngoài `<title>`.

## 2. Định dạng nén khi gửi AI (`id|text`)
Thay vì JSON lặp khoá (`{"id":"b1","scope":"body","text":"..."}` gây tốn gấp 2–3 lần token), dùng định dạng dòng siêu gọn:
```text
# S1
t1|Tiêu đề slide
b1|Nội dung hiển thị chính
n0|Ghi chú người nói
```
- Thoát ký tự xuống dòng nội bộ thành `\n` để mỗi block nằm đúng 1 dòng.
- Mã `(slide, blockId)` ổn định dùng chung được cho **rà soát chính tả**, **dịch thuật đa ngôn ngữ (`i18n/<lang>.json`)**, **tóm tắt dàn ý**, và **AI Co-pilot Q&A**.

## 3. Quy trình sửa an toàn (áp dụng cho mọi provider AI)
1. **Trong OpenDeck:** ưu tiên gọi `read_deck_text` → kiểm tra offline trước (`0 token`) → nếu cần AI thì gửi batch định dạng `id|text` → sửa bằng `patch_deck_text` (vá byte-exact đúng vị trí text node, không phá HTML/CSS/SVG/comment, kiểm tra hash chống ghi đè).
2. **Chỉ đọc HTML đầy đủ (`read_slide`)** khi thật sự cần sửa bố cục, màu sắc, SVG, animation hoặc thêm/bớt thẻ HTML.
3. **Ngoại lệ tiếng Việt khi soát lỗi lặp từ:** giữ nguyên từ láy/từ ghép lặp âm hợp lệ (`song song`, `từ từ`, `luôn luôn`, `đều đều`, `người người`, `lớp lớp`…). Chỉ tự động đề xuất xoá với từ chức năng gõ lặp chắc chắn sai (`của`, `và`, `là`, `có`, `cho`, `trong`, `được`…).
