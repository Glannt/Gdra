# Gdra — kế hoạch triển khai theo SPEC (OrbitDesk)

Nguồn: `SPEC.md` (OrbitDrop replacement, bản 0.1). Gdra dựng tiếp trên PixelForge đã có (engine ảnh, quét bảo mật, theme, i18n).
Không sao chép logo, icon, tên hay mã nguồn của OrbitDrop (§2.2). Hình học wheel là thiết kế riêng (OD-12).

## Kết quả spike khả thi (§19 P0)

| Mục | Kết quả | Cách kiểm |
|---|---|---|
| Ẩn cửa sổ chính, app vẫn vẽ được wheel | Đạt. `update()` vẫn chạy khi root ẩn, viewport con vẫn render | `cargo run --example spike_hidden_root` |
| FZ-04 chỉ COPY, không MOVE | Đạt theo thiết kế: winit 0.30 trả `DROPEFFECT_COPY` cho mọi drop file | Đọc `winit/src/platform_impl/windows/drop_handler.rs` |
| FZ-02/03 nhận `CF_HDROP` trong cửa sổ wheel | winit tự đăng ký `IDropTarget` cho mỗi cửa sổ có `drag_and_drop`. **Cần thử tay**: kéo file từ Explorer thả lên wheel | Thử tay (mục "Thử tay" dưới) |
| FZ-01 phát hiện bắt đầu kéo, không inject | Hook chuột low-level (`WH_MOUSE_LL`, chạy trong tiến trình của app, không inject vào Explorer). Chỉ đọc phím Shift khi đang giữ chuột trái trên Explorer/Desktop | Thử tay |
| FZ-05 DPI | Đặt vị trí wheel bằng toạ độ vật lý (`GetCursorPos` + `SetWindowPos`), hit-test bằng toạ độ vật lý | Thử tay trên 2 màn hình khác DPI |

## Kiến trúc (giữ một crate; tách workspace khi provider thứ 3 xuất hiện)

```text
src/core/        domain: FileKind, FileContext, Operation, registry (can_apply + lý do)
src/core/output  safe-output: file tạm cùng thư mục, kiểm tra, publish không ghi đè (MoveFileEx không REPLACE)
src/core/jobs    hàng đợi job, kết quả từng file, huỷ, lịch sử (trong RAM; SQLite ở P2)
src/core/undo    bản ghi undo: đưa output vào Thùng rác nếu output chưa bị sửa
src/providers/   image (convert/rotate/flip/grayscale/compress dùng engine cũ), actions (reveal, copy path/name, terminal, copy to, move to, zip)
src/platform/    Windows: hook kéo + Shift, hotkey Ctrl+Alt+Space, khay hệ thống, một instance
src/ui/wheel     hình học wheel (hàm thuần, có test) + vẽ bằng egui Painter
```

## Phạm vi đợt này (P1 Interaction MVP, §19)

- S01/S02 wheel 3 chế độ (Convert → Tools → Actions), Shift đổi chế độ, giữa wheel/Escape = huỷ, menu con mở sau 350 ms.
- S03 chuyển ảnh sang PNG/JPG/WebP/AVIF/BMP/TIFF/GIF/ICO/TGA/QOI.
- S05 xoay 90/180/270, lật ngang/dọc, ảnh xám, nén (chất lượng).
- S10 hiện trong Explorer, copy đường dẫn/tên, mở terminal, copy tới, move tới (có xác nhận), nén zip.
- S12 Job Manager (tab trong Workspace), S13 toast Undo 10 s, S17 khay hệ thống, S15 phần cài đặt cơ bản.
- Chế độ click: Ctrl+Alt+Space mở wheel với các file đang **copy trong clipboard** (Ctrl+C trong Explorer).
  Lấy vùng chọn Explorer qua COM `IShellWindows` để sau.

## Chưa làm (theo lộ trình §19)
P2: S04 editor, S11 thông tin file, S14 tuỳ biến wheel, S16 onboarding, S18 clipboard, giải nén. P3: PDF. P4: video/audio (FFmpeg, cần xét license).
P5: OCR, custom action, sync, Input Lock (§13.2: hoãn tới khi chứng minh được mở khoá an toàn). P6: updater, installer, ký số.

## Thử tay (cần người dùng)
1. Chạy app. Cửa sổ Workspace mở; bấm X → app xuống khay, không thoát.
2. Trong Explorer, kéo 1 ảnh, giữ chuột, bấm nhả Shift → wheel hiện tại con trỏ.
3. Bấm Shift tiếp → đổi Convert → Tools → Actions.
4. Thả lên "PNG" → file mới cạnh file gốc, file gốc không đổi. Toast có nút Hoàn tác.
5. Thả vào giữa wheel hoặc bấm Escape → không có gì xảy ra.

## Trạng thái (đợt 1)

Đã code và có test tự động:
- `src/domain/`: registry, safe-output, jobs, undo.
- `src/platform.rs`: hook kéo + Shift, hotkey, khay, chạy một instance.
- `src/ui/wheel.rs` và `src/ui/pages/jobs.rs`.

Test: `tests/gdra_tests.rs` (T-002, T-011, T-015, T-017, zip/copy folder) và test đơn vị cho output, exec, registry, hình học wheel.

Đã kiểm trên máy:
- Wheel chế độ click hiện đúng tâm, lọc thao tác theo file.
- Đóng cửa sổ thì app ẩn xuống khay và vẫn chạy.
- Lệnh xem wheel không cần kéo (chỉ bản debug): `GDRA_DEMO_WHEEL=<file> cargo run`.

Chưa kiểm (cần thử tay, xem mục "Thử tay"):
- Kéo thật từ Explorer: Shift mở wheel, thả để chạy.
- Góc ngoài vòng tròn có trong suốt trên màn hình thật không (PrintWindow không chụp được độ trong suốt).
- Hai màn hình khác DPI.
