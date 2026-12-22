---
name: Dùng ảnh cho đẹp
group: Thiết kế
description: Đưa ảnh đính kèm vào slide, chọn bố cục ảnh, cắt khung, đặt chữ lên ảnh.
---
# Dùng ảnh cho đẹp

- Xem ảnh trước (view_attachment): chủ thể ở đâu, sáng hay tối, dọc hay ngang, có chữ hay mặt người không. Rồi use_image.
- Ảnh đẹp, rộng → tràn cả trang hoặc nửa trang (anh-chu). Ảnh chụp màn hình → .browser hoặc .phone, không cắt mất phần đang nói. Nhiều ảnh → lưới khe 16–24px, một ảnh to và hai ảnh nhỏ thay vì chia đều. Logo → cùng chiều cao, nhiều khoảng trống, không kéo méo.
- Cắt bằng object-fit:cover và object-position hướng vào mặt hoặc chủ thể. Không cắt ngang trán, cằm. Không bao giờ bóp méo.
- Chữ trên ảnh: lớp phủ tối dạng dải mờ dần phía có chữ (linear-gradient rgba(0,0,0,.65) → 0), chữ trắng, đặt ở vùng trống. Không đặt chữ lên mặt người.
- Ảnh mờ, nhỏ (dưới 1000px chiều rộng): không phóng to tràn trang; đặt nhỏ có khung.
- alt mô tả ngắn. Có nguồn ảnh thì ghi .note.
- Không có ảnh: đừng để ô xám. Dùng con số lớn, icon lớn, mảng màu hoặc chữ lớn; gợi ý người dùng nên chụp ảnh gì. Không lấy ảnh từ Internet (app chặn, và có thể vướng bản quyền).
