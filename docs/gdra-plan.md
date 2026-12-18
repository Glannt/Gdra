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
2. Trong Explorer, kéo 1 ảnh, giữ chuột, nhấn Shift → wheel hiện ngay lúc nhấn (không cần nhả), có hiệu ứng nở ra.
3. Bấm Shift tiếp → đổi Convert → Tools → Actions, vòng xoay nhẹ và hiện dần.
4. Thả lên "JPG" → file mới cạnh file gốc, file gốc không đổi. Toast góc phải dưới có đủ 3 nút Đóng / Hoàn tác / Mở.
6. Chọn file trong Explorer, bấm Ctrl+Alt+Space → wheel cho đúng các file đang chọn (không cần Ctrl+C).
7. Mở Gdra lần 2 → cửa sổ của bản đang chạy hiện lên.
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

## Trạng thái (đợt 2: sửa theo phản hồi)

Đã sửa:
- **Toast bị cắt nút.** Chiều cao cửa sổ toast theo nội dung đo được, nên nút không bao giờ bị cắt. Tiêu đề cửa sổ đổi thành "Gdra notice".
- **Shift lần đầu không ăn.** Có hai nguyên nhân:
  - Cửa sổ wheel được tạo mới mỗi lần mở. Giờ nó được tạo sẵn và ẩn, khi mở chỉ cần dời tới con trỏ rồi hiện.
  - Wheel đợi nhả Shift mới mở. Giờ wheel mở ngay khi nhấn Shift.
- **Wheel.**
  - Các ô là hình quạt tô kín cả vòng, phân cách bằng đường mảnh.
  - Mỗi ô có icon, nhãn tự xuống dòng theo bề rộng ô, và dấu 3 chấm cho nhóm con.
  - Ô đang trỏ phóng ra và đổi sang màu accent.
  - Tâm vòng hiện tên chế độ, số file, và vạch báo chế độ đang chọn (một trong ba).
- **Hiệu ứng.**
  - Mở wheel: nở ra và hiện dần, khoảng 180 ms.
  - Đổi chế độ hoặc vào/ra nhóm con: vòng xoay nhẹ và hiện dần, khoảng 220 ms.
  - Tùy chọn "Giảm hiệu ứng" tắt hết các hiệu ứng trên. Mặc định của tùy chọn này lấy theo thiết lập "Show animations" của Windows.
- **Màu.** Mọi màu nhấn đi qua `theme::accent*()` và `on_accent()` trong `src/ui/theme.rs`; muốn đổi màu thương hiệu chỉ cần sửa ở đó. Icon khay dùng màu trung tính.

Đã làm thêm:
- **Ctrl+Alt+Space** đọc file đang chọn trong Explorer hoặc trên Desktop. Cách đọc là API Shell có tài liệu: IShellWindows → IShellBrowser → IFolderView. Nếu không đọc được thì dùng file trong clipboard.
- **Mở app lần 2** thì cửa sổ của bản đang chạy hiện lên, qua named event `Gdra.Show`.
- **File bị bộ quét tĩnh xếp loại Malicious** thì không được giải mã; job báo "Blocked".
- **Hậu tố tên file đầu ra** theo ngôn ngữ giao diện: `-rotated` hoặc `-xoay`, ...
- **Lịch sử job** lưu ở `jobs.tsv` trong thư mục dữ liệu `%APPDATA%\Gdra\data` (đường dẫn thật do `eframe::storage_dir("Gdra")` quyết định), giữ 30 ngày. Job nạp lại từ lịch sử không có Hoàn tác.
- **Trang Tác vụ** có thẻ "Vòng thao tác" để bật/tắt wheel và bật "Giảm hiệu ứng".
- **Chế độ demo chỉ có ở bản debug.** Đặt biến `GDRA_DEMO_WHEEL` (và `GDRA_DEMO_JOB` nếu cần) thì app chạy cạnh bản thật và không cài hook.

Test mới:
- `malicious_input_is_never_processed`
- `history_survives_restart`
- `sector_mesh_indices_are_valid`

## Trạng thái (đợt 3: phản hồi lần 2)

- **Hiệu ứng không thấy.** Nguyên nhân: tùy chọn "Giảm hiệu ứng" mặc định lấy theo "Show animations" của Windows; máy tắt mục đó thì wheel không còn hiệu ứng nào. Giờ hiệu ứng luôn bật mặc định (khóa lưu mới là `wheel_motion_off`). Hiệu ứng mở chạy từ khung hình đầu tiên được vẽ, không tính từ lúc nhận tín hiệu.
- **Chuyển cảnh.**
  - Shift (đổi chế độ): vòng phóng to từ 85 % và hiện dần.
  - Vào/ra nhóm con: các mục mọc từ hình tròn giữa ra ngoài và hiện dần, nhãn trôi lên vào chỗ.
- **Chấm dưới tâm kiểu slider:** chấm đang chọn kéo dài thành viên thuốc, các chấm khác dịch theo; có ở mọi chế độ và trong nhóm con.
- **Viền và hình học.**
  - Bỏ viền 1 px và góc bo mà Windows 11 tự vẽ quanh cửa sổ wheel và menu (DWM).
  - Đường phân cách nằm đúng mép từng ô.
  - Icon và nhãn căn giữa như một khối trong dải vòng.
- **Độ trễ khi giữ chuột** trên nhóm hoặc tâm: mặc định 1 s, chỉnh 200–2000 ms trong Cài đặt.
- **Phím tắt cho file đang chọn** đổi được trong Cài đặt: bấm nút rồi nhấn tổ hợp mới (bắt buộc có Ctrl hoặc Alt). App báo nếu ứng dụng khác đang dùng tổ hợp đó.
- **Menu khay do app tự vẽ** theo theme:
  - Các mục: Mở Gdra, Tạm dừng vòng hoặc Bật lại vòng (chỉ hiện mục đúng trạng thái), Thoát.
  - Không có separator.
  - Click trái icon khay mở Workspace.

## Trạng thái (đợt 4: menu khay, vị trí theo taskbar, trang Cài đặt)

- **Menu khay.**
  - Chuột phải lần nữa trên icon thì menu đóng (nhấn chuột ngoài menu cũng đóng).
  - Menu mở cạnh taskbar, cách 8 px, không che icon. Đúng với taskbar ở dưới, trên, trái, phải và chế độ tự ẩn (`menu_origin`, có test).
  - Mục theo SPEC S17: dòng trạng thái (Sẵn sàng / Đang tạm dừng), Mở Gdra, Cài đặt, Lịch sử tác vụ, Tạm dừng hoặc Bật lại vòng, Thoát.
- **Wheel gần mép màn hình hoặc taskbar** được đẩy vào trong vùng làm việc của màn hình dưới con trỏ.
- **Trang Cài đặt** (sidebar mục 5, SPEC S15):
  - Chung: khởi động cùng Windows (HKCU Run, `--minimized`), mở app thì ẩn xuống khay, báo khi tác vụ xong.
  - Giao diện: chủ đề, ngôn ngữ, giảm hiệu ứng.
  - Phím tắt: Shift khi kéo; phím tắt cho file đang chọn (ghi lại được).
  - Vòng thao tác: bật/tắt, độ trễ giữ chuột.
  - Tệp: nơi lưu, xử lý trùng tên, hậu tố tiếng Anh.
  - Riêng tư: chỉ xử lý cục bộ, thời gian giữ lịch sử, xoá lịch sử.
  - Nâng cao: thư mục dữ liệu, phiên bản.
- **Chưa làm từ S15:** Input Lock, Focus Follows Mouse, Sleep in These Apps, đồng bộ cài đặt, kích thước wheel, độ tương phản cao, accent tuỳ chọn.

## Trạng thái (đợt 5: P2 phần đầu)

- **Giải nén .zip** (Actions → "Giải nén", chỉ hiện khi chọn file .zip; SPEC S09):
  - Giải nén vào thư mục mới cạnh file, đặt tên theo file zip. Nếu tên đã có thì thêm (2), (3)…
  - Giải nén vào thư mục tạm trước, xong mới đổi tên thành thư mục thật. Lỗi giữa chừng thì không để lại gì.
  - Từ chối entry có `..`, ổ đĩa hoặc đường dẫn tuyệt đối (zip-slip). Bỏ qua symlink.
  - Giới hạn 100 000 entry và 8 GB sau giải nén, đếm theo số byte ghi thật chứ không tin số ghi trong header.
  - .7z, .rar, .tar chưa hỗ trợ.
- **Thông tin file** (Actions → "Thông tin file", SPEC S11):
  - Các mục: chung; hệ thống tệp (giờ UTC); ảnh (kích thước); metadata trong file (hãng máy, đời máy, ngày chụp, tác giả, có GPS hay không, cỡ khối EXIF).
  - Mỗi dòng có nút copy giá trị.
  - Giờ của hệ thống tệp và metadata trong file nằm ở hai mục riêng.
- **Xoá metadata** (Tools, hoặc nút trong cửa sổ Thông tin file):
  - Tạo file mới `-sạch` / `-clean` chỉ giữ điểm ảnh: bỏ EXIF, GPS, XMP, ICC và các khối chữ.
  - JPEG được nén lại ở chất lượng 95.
- **Hướng dẫn lần đầu** (SPEC S16): 4 bước. Mở lại được từ khay → "Cách dùng".
- **Gom nhóm** Copy đường dẫn và Copy tên vào nhóm "Copy" cho vòng Actions đỡ chật.
- **Chưa làm của P2:** S04 trình sửa ảnh, S14 tuỳ biến wheel, S18 clipboard (dán ảnh thành file).

## Trạng thái (đợt 6: phím tắt kiểu PowerToys, P2 còn lại)

- **Menu khay** luôn nằm lệch sang trái icon, cách 20 px, và cách taskbar 12 px, nên thấy được trọn icon. Nếu bên trái không đủ chỗ thì menu nằm bên phải icon. Test kiểm điều này với taskbar ở cả 4 cạnh và chế độ tự ẩn.
- **Shift đổi chế độ:** vòng mới hiện ra lệch 15° rồi xoay về đúng chỗ, kèm hiện dần. Nhóm con vẫn dùng kiểu mọc từ tâm ra.
- **Phím tắt** (Cài đặt › Phím tắt):
  - Phím mở vòng khi đang kéo: chọn Shift, Ctrl, Alt hoặc Caps Lock.
  - 4 phím tắt toàn cục: vòng cho file đang chọn (Ctrl+Alt+Space), lưu clipboard thành file (Ctrl+Alt+V), tạm dừng/bật lại vòng (tắt), mở cài đặt (tắt).
  - Mỗi phím tắt hiện thành các ô phím kèm nút sửa. Nút sửa mở hộp "Phím tắt kích hoạt" có các nút Lưu / Mặc định / Tắt / Huỷ.
  - Bắt buộc có Ctrl hoặc Alt. Báo khi trùng phím tắt khác của Gdra hoặc khi app khác đang giữ tổ hợp đó.
  - Trong lúc ghi phím tắt, mọi phím tắt của Gdra tạm ngắt, giống PowerToys.
- **S18 clipboard:** ảnh trong clipboard được lưu thành `Clipboard image.png`, chữ thành `Clipboard text.txt` (UTF-8 có BOM). File nằm trong thư mục Explorer đang mở phía trước, nếu không có thì lưu ra Desktop. Ảnh đọc từ CF_DIBV5/CF_DIB, 24 hoặc 32 bit, có kiểm biên.
- **S14 tuỳ biến wheel:** bật/tắt từng mục của từng vòng (Cài đặt › Vòng thao tác), có nút "Hiện tất cả". Chưa đổi được thứ tự các mục.
- **S04 chỉnh sửa ảnh** (Tools › Chỉnh sửa…):
  - Các thao tác: đổi kích thước theo % hoặc theo cạnh dài nhất (không phóng to), xoay, lật, ảnh xám, định dạng, chất lượng.
  - Áp dụng cho mọi ảnh đã chọn, mỗi ảnh ra file mới `-sửa` / `-edited`.
  - Kiểm tham số trước khi ghi file. Chưa có ảnh xem trước.
- **UI gọn:**
  - Khoảng cách và nút nhỏ lại (nút tối đa 30 px), card phẳng không viền.
  - Vùng thả file chỉ còn một dòng (64 px).
  - Sidebar rộng 196 px, gồm các dòng phẳng: hover thì nền đậm lên, trang đang mở có nền accent nhạt và một vạch bên trái. Mô tả của từng mục chuyển thành tooltip.
  - Cửa sổ mặc định 1120×700, nhỏ nhất 860×540.

## Trạng thái (đợt 7: hook bàn phím kiểu PowerToys, Acrylic)

- **Phím tắt** dùng `WH_KEYBOARD_LL`, giống PowerToys Keyboard Manager, thay cho `RegisterHotKey`:
  - Dùng được Win và cả tổ hợp mà app khác đã đăng ký.
  - Tổ hợp khớp với phím tắt của Gdra thì bị chặn, không tới app đang mở.
  - Sau khi chặn Win+phím hoặc Alt+phím, gửi phím 0xE8 bằng `SendInput` để thả Win không mở Start và thả Alt không chọn thanh menu.
  - Hook chỉ so phím với các phím tắt của Gdra, không lưu hay ghi log phím nào.
- **Ghi phím tắt:** hộp "Phím tắt kích hoạt" lấy phím từ hook. Phím mở vòng khi kéo giờ cũng ghi bằng cách nhấn phím (nhận mọi phím trừ Esc), không còn chọn từ danh sách. Ô hiển thị phím có chiều cao cố định.
- **Nền kính mờ (Acrylic)** (Cài đặt › Giao diện):
  - Dùng nền Acrylic sẵn có của Windows 11 (`DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW`), phủ thêm một lớp màu có độ đục chỉnh được 60–95 %.
  - Tự về nền đặc khi cửa sổ không được chọn.
  - Không tự làm mờ trong app và không dùng lớp nhiễu.
  - Windows từ chối thì giữ nền đặc.
  - Chưa chỉnh được độ mờ: cần DirectComposition.

## Trạng thái (đợt 8: title bar, tabs, mùa cho wheel)

- **Title bar tự vẽ** (`components/title_bar.rs`):
  - Không còn thanh tiêu đề của Windows.
  - Dải trên cùng dùng để kéo cửa sổ; nhấp đúp để phóng to/thu lại.
  - Nút thu nhỏ/phóng to/đóng kiểu Windows 11. Nút đóng hover chuyển đỏ.
  - Kéo các cạnh 5 pt để đổi kích thước, giao cho Windows qua `BeginResize`.
  - Phóng to được winit giới hạn trong vùng làm việc, không che taskbar.
  - Vẫn giữ bóng đổ và bo góc của DWM.
  - PSH không có title bar tự vẽ nên không có gì để dùng lại.
- **Cài đặt:**
  - Tabs kiểu gạch chân.
  - Chip chủ đề có icon (màn hình / mặt trời / mặt trăng).
- **Nút:**
  - Rộng cố định thay vì giãn hết panel: Nén ngay/Chuyển đổi 180, Quét 180.
  - Hàng nút ở panel xem trước rộng 124 mỗi nút, tự xuống dòng khi panel hẹp.
- **Acrylic:**
  - Độ đục 20–95 %, mặc định 55 %.
  - Card và vùng thả file cũng trong suốt (`theme::card_bg`).
  - Độ mờ (blur) do Windows quyết định và không chỉnh được.
- **Wheel 4 mùa** (Cài đặt › Vòng thao tác › Chủ đề mùa: Tắt / Theo tháng / Xuân / Hạ / Thu / Đông):
  - Xuân: cánh mai rơi, chồi lá và hoa mai mọc quanh vành, cánh mai nằm trên mặt vòng.
  - Hạ: vòng ngả đỏ, quầng nóng phập phồng, đốm lửa bay lên.
  - Thu: lá phong cam/đỏ/nâu xoay khi rơi, ba lá nằm trên mặt vòng, vòng ngả hổ phách.
  - Đông: tuyết phủ dày mặt trên (dày nhất ở đỉnh, mỏng dần tới ±80°), bông tuyết rơi, vòng ngả xanh lạnh.
  - Hạt không lưu trạng thái: vị trí tính theo chỉ số và thời gian.
  - Khi bật giảm chuyển động thì chỉ giữ trang trí tĩnh.
  - "Theo tháng": tháng 2–4 xuân, 5–7 hạ, 8–10 thu, 11–1 đông.

## Trạng thái (đợt 9: icon, mùa theo tháng, thông báo)

- **Icon app:**
  - `assets/app.svg`: logo mũi tên tải xuống màu trắng trên ô bo góc màu accent `#22A34F`.
  - resvg vẽ icon này lúc chạy cho cửa sổ, taskbar và khay. Sidebar dùng `icons::logo`.
- **Mùa "Tự động":** theo tháng trên đồng hồ máy (`GetLocalTime`): tháng 1–3 xuân, 4–6 hạ, 7–9 thu, 10–12 đông. Nếu vùng trong Windows ở Nam bán cầu (vĩ độ âm, theo `GetGeoInfoW`) thì đảo 6 tháng.
- **Thông báo:** một công tắc ở Cài đặt › Chung bật/tắt mọi toast: kết quả tác vụ, copy, clipboard, tạm dừng.
- **Panel "Tuỳ chọn nâng cao"** không còn làm cột Nén rộng ra.

## Việc tiếp theo

1. ~~Icon cho file .exe~~: xong. `build.rs` tự ghi file `.res` từ `assets/app.ico` và đưa cho link.exe, không cần rc.exe. Tạo lại .ico: `cargo test -- --ignored write_app_ico`.
2. ~~Wheel S14: đổi thứ tự~~: xong. Kéo tay cầm 6 chấm ở Cài đặt › Vòng thao tác; lưu ở khoá `wheel_order`.
3. ~~Trình sửa ảnh S04: xem trước~~: xong. Ảnh đầu tiên với xoay/lật/xám, và kích thước gốc → kết quả.
4. S18: thử với clipboard thật (ảnh 16-bit, ảnh nén, HTML). Thêm lựa chọn định dạng (PNG/JPG/WebP).
5. Hook bàn phím: kiểm với phím thật, gồm Win+phím, phím AltGr, bàn phím IME tiếng Việt (Unikey) và các app chạy quyền admin. Hook không thấy phím trong các app admin.
6. ~~Snap Layouts~~: xong. Cửa sổ chính trả `HTMAXBUTTON` cho vùng nút phóng to (thay WndProc, `platform::snap_layouts`). Flyout của Windows 11 chưa được kiểm bằng chuột thật.
7. Acrylic: thử độ mờ trên máy thật, chỉnh độ đục cho chế độ sáng/tối. Cân nhắc Mica (`DWMSBT_MAINWINDOW`) làm lựa chọn nhẹ hơn.
8. Gói phát hành: bản release, trình cài đặt (MSIX hoặc Inno Setup), ký số, tự cập nhật.
9. ~~Dọn cảnh báo dead code~~: xong. App dùng lại crate thư viện thay vì biên dịch các module lõi hai lần.

## v0.2.3 (patch: image correctness)

- Phone photos are no longer sideways: the EXIF orientation is applied on decode and in `dimensions`.
- The decoder is picked from the file's first bytes, so a WebP saved as `.jpg` (or a PNG as `.webp`) still opens.
- JPG output lays transparent areas on white instead of black. The settings panel says so when JPG is chosen.

## v0.2.4 (patch: presets, size estimate)

- Compression presets (S30, image domain): Web, Email and Archive are built in. "+" saves the current settings under a name; right-click a preset to delete it. Stored in the `presets` key.
- "Estimated output ≈ X (±%)" above the run button: the previewed image's real ratio applied to every queued file, capped by the size limit.

## v0.2.5 (patch: SVG input)

- SVG can be added, compressed and converted.
  - resvg draws it with the longer side between 1024 and 8192 px. Outputs are raster; "keep format" writes PNG.
  - Text uses the system fonts.
  - Only images embedded as `data:` URLs are drawn. An href to a local or remote file is never read.
- The scanner checks SVG as text instead of calling every SVG dangerous. Flagged:
  - `<script>`, `javascript:`, `on…=` handlers, `<!ENTITY` (malicious).
  - `foreignObject` and remote hrefs (suspicious).
  - Hidden archives or executables (malicious).

## v0.2.6 (patch: P1 image corpus)

- `tests/image_corpus.rs` covers these cases, all built in code: transparency per format, truncated/garbage/empty files, a PNG header claiming 100 000², a corrupt ICC profile, animated GIF, 16-bit and grayscale inputs. Each case also checks the source file is unchanged.
- Fixed: 16-bit and grayscale images failed to convert to WebP ("Unimplemented"). They are now flattened to 8-bit RGB(A) first.
- Not covered: multi-frame TIFF. The test cannot write one without adding a dependency. Only the first page is converted.

## v0.3.0 (minor: capability module, first public release)

- `domain::capability` decides a file's kind from its contents.
- Jobs go Queued → Validating → Running, one job at a time; there is a stale-file check and "Retry failed".
- Memory is trimmed after start-up, when hidden or minimized, and after work: about 18 MB in use, about 3 MB minimized (`scripts/measure-memory.ps1`).
- Release gates: `docs/RELEASE-CHECKLIST.md`. The licence notice is generated by `scripts/third-party-licenses.ps1`.
