---
name: Vẽ sơ đồ
group: Thiết kế
description: Vẽ sơ đồ quy trình, tổ chức, hệ thống, vòng lặp, phễu, mốc thời gian, ma trận.
---
# Vẽ sơ đồ

## Chọn kiểu theo quan hệ
Bước nối tiếp → quy-trinh hoặc dãy ngang 3–6 khối · Lặp lại → vòng tròn 3–5 chặng · Lọc dần → phễu · Cấp trên dưới → cây, tối đa 3 tầng · Thành phần hệ thống → tầng xếp chồng hoặc tâm và vệ tinh · Hai tiêu chí → ma trận 2×2 · Phần giao nhau → 2–3 vòng tròn · Mốc thời gian → lo-trinh.

## Cách vẽ
- Chữ là thẻ HTML đặt position:absolute (sửa tay được); chỉ đường nối, mũi tên, vòng tròn mới dùng một lớp <svg viewBox="0 0 1920 1080"> nằm dưới.
- Đặt toạ độ theo lưới trước khi viết: vùng x 140–1780, y 330–950. N khối ngang, khe 40: rộng = (1640 − 40×(N−1)) ÷ N.
- Khối cùng cấp cùng kích thước, cùng hình. Tô đậm đúng một khối quan trọng.
- Mũi tên: nét 3px màu var(--muted), đi thẳng hoặc vuông góc, không cắt nhau, không đè chữ, chừa 12px trước khối. Đầu mũi tên vẽ bằng <path>.
- Nhãn khối 1–4 từ, 24px trở lên; giải thích dài ghi ở ghi chú.
- Đọc trái sang phải, trên xuống dưới. Trên 7 khối thì gộp nhóm hoặc tách slide.
- Hiện dần đúng thứ tự đọc: khối rồi mũi tên, --d tăng đều; đường dùng class="draw" style="--len:N".
Xong view_slides: kiểm mũi tên chạm đúng khối, chữ không tràn.
