---
name: Vẽ biểu đồ số liệu
group: Thiết kế
description: Chọn đúng loại biểu đồ, biến bảng số thành hình dễ hiểu và trung thực.
---
# Vẽ biểu đồ số liệu

## Chọn theo câu muốn nói
| Muốn nói | Dùng |
|---|---|
| Một con số gây chú ý | so-lieu (1–4 số) |
| Cái nào lớn hơn | bieu-do-cot; tên dài hoặc trên 6 mục thì cột ngang, sắp giảm dần |
| Thay đổi theo thời gian | bieu-do-duong (từ 4 mốc; ít hơn thì cột) |
| Phần trong tổng | bieu-do-tron, 2–4 phần, có số lớn ở giữa |
| Trước và sau | so-sanh, hoặc hai cột |
| Tiến độ so với mục tiêu | thanh tiến độ .bar-track |
| Tra cứu chính xác | bang, tối đa 6 hàng |

## Luật
- Tiêu đề là KẾT LUẬN của biểu đồ, không phải tên biểu đồ.
- Một màu nổi cho điều đang nói, còn lại xám hoặc nhạt. Không cầu vồng.
- Ghi số thẳng lên cột hoặc đầu đường, bỏ lưới, bỏ khung chú giải nếu ghi nhãn cạnh được.
- Cột luôn bắt đầu từ 0. Chiều cao đúng tỉ lệ: tính từng cột = giá trị ÷ lớn nhất × 100%. Đường có thể không từ 0 nhưng phải ghi rõ.
- Không 3D, không hai trục tung, không bánh trên 5 phần.
- Nhãn từ 20px; ghi đơn vị, kỳ, nguồn ở .note.
- Vẽ bằng SVG/CSS tĩnh trong slide theo mẫu có sẵn để có chuyển động. Đường: tính toạ độ từng điểm, y = đáy − (v − min)/(max − min) × cao.
- Đừng chỉ dựa vào màu đỏ/xanh lá: thêm dấu +/− hoặc chữ.
- Thiếu số thì không vẽ minh hoạ giả; để [cần điền] hoặc chuyển sang sơ đồ ý.
Làm xong view_slides, so lại từng con số với nguồn.
