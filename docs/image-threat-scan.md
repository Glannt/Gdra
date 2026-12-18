# Image Threat Scan: thiết kế đề xuất

Trạng thái: **GĐ1–3 đã code** (xem §12). Quyết định ở §10 đã chốt.

## 1. Phạm vi và định vị

Module này **không phải antivirus tổng quát**. Nó không thay Windows Defender hay ClamAV.
Nó là **bộ quét chuyên cho file ảnh**. Nó trả lời 3 câu hỏi:

1. File này có đúng là ảnh như nó tự nhận không?
2. Ngoài pixel, file có mang theo thứ gì khác không (code, file khác, payload)?
3. Mở file có an toàn cho decoder không (bomb, cấu trúc lỗi, khai thác CVE)?

Lợi thế sẵn có của app: pipeline nén đã **decode ra pixel rồi encode lại**.
Đây chính là kỹ thuật **CDR (Content Disarm & Reconstruction)**. Ảnh đầu ra chỉ còn pixel.
Mọi payload, metadata và dữ liệu thừa đều bị loại. Module quét chỉ cần thêm phần
**phát hiện + báo cáo + cách ly** phía trước pipeline đó.

## 2. Mô hình mối đe doạ (ảnh bị lợi dụng thế nào)

| # | Kỹ thuật tấn công | Ví dụ thực tế | Cách phát hiện |
|---|---|---|---|
| T1 | Giả mạo loại file | `invoice.jpg` thật ra là PE/EXE, script, HTML | Magic bytes ≠ đuôi file |
| T2 | Tên file đánh lừa | `photo.jpg.exe`, ký tự RTLO `U+202E` (`gpj.exe` hiển thị thành `exe.jpg`), tên thiết bị `CON.jpg` | Kiểm tra tên |
| T3 | Polyglot / dữ liệu sau điểm kết thúc | ZIP/JAR/RAR/PE gắn sau `FFD9` (JPEG), sau `IEND` (PNG), sau `0x3B` (GIF): "GIFAR" | Đi hết cấu trúc, đo byte thừa, dò chữ ký file trong phần thừa |
| T4 | Webshell / script trong metadata | `<?php system($_GET[c]); ?>` trong comment JPEG, EXIF, XMP, `tEXt`/`zTXt`/`iTXt` PNG | Trích metadata, so mẫu + YARA |
| T5 | Bomb giải nén / tài nguyên | PNG 1 KB khai báo 100 000×100 000 px, zTXt/iCCP nở hàng GB, GIF hàng nghìn frame | Giới hạn trước khi decode |
| T6 | Cấu trúc lỗi khai thác decoder | CVE-2023-4863 (libwebp Huffman, BLASTPASS), lỗi ICC profile, chunk length âm/tràn | Parser chặt, CRC, decode thử trong tiến trình cách ly |
| T7 | Mã độc đã biết | Mẫu malware dạng ảnh đã có hash | SHA-256 so blocklist; tuỳ chọn gọi Defender/ClamAV |
| T8 | Giấu tin (steganography) | Payload giấu ở bit thấp (LSB) | Thống kê chi-square/RS. **Báo nhẹ, không chặn** vì dương tính giả cao |
| T9 | SVG chứa script/XXE | `<script>`, `onload=`, `<!ENTITY ... SYSTEM>` | App hiện **không nhận SVG**. Nếu sau này nhận thì quét riêng |

Đã kiểm tra trong repo: `libwebp-sys 0.9.6` đóng gói libwebp 1.3.1 **có backport bản vá CVE-2023-4863**
(có hàm `VP8LHuffmanTablesAllocate` trong `vendor/src/utils/huffman_utils.c`).
Decoder AVIF (`av1oxide`) và phần lớn `image` là Rust thuần, nên rủi ro hỏng bộ nhớ thấp hơn C.

## 3. Cơ chế kỹ thuật

### 3.1 Nhận dạng loại thật (T1)
- Đọc 64 byte đầu, so bảng magic: JPEG `FF D8 FF`, PNG `89 50 4E 47 0D 0A 1A 0A`,
  GIF `GIF87a/GIF89a`, WebP `RIFF....WEBP`, AVIF `....ftypavif/avis`, BMP `BM`, TIFF `II*\0`/`MM\0*`,
  ICO `00 00 01 00`, QOI `qoif`. TGA không có magic: chỉ kiểm header hợp lệ.
- Magic của file nguy hiểm: `MZ` (PE), `\x7FELF`, `PK\x03\x04` (ZIP/JAR/DOCX), `%PDF`, `Rar!`, `7z\xBC\xAF`,
  `#!`, `<html`, `<script`, `<?php`, `<svg`.
- Đuôi ≠ loại thật → **Đáng ngờ**. Loại thật là thực thi/script → **Độc hại**.

### 3.2 Kiểm tra tên file (T2)
- Đuôi kép có đuôi thực thi: `.exe .scr .bat .cmd .com .pif .js .vbs .ps1 .hta .lnk .msi`.
- Ký tự điều khiển hướng chữ Unicode: `U+202A–U+202E`, `U+2066–U+2069`.
- Tên thiết bị Windows: `CON PRN AUX NUL COM1–9 LPT1–9`.

### 3.3 Đi cấu trúc file (T3, T6)
Parser **chỉ đọc**, không decode pixel, mọi độ dài đều kiểm biên:
- **JPEG**: đi qua các marker `FFxx` + độ dài segment đến `FFD9`. Lấy APPn (EXIF/XMP/ICC) và COM.
- **PNG**: đi qua các chunk `len|type|data|crc`. Kiểm CRC32, chunk đầu phải là `IHDR`, dừng ở `IEND`.
  Lấy `tEXt/zTXt/iTXt/iCCP/eXIf`. Chunk lạ không có cờ ancillary → đáng ngờ.
- **GIF**: đi qua block đến trailer `0x3B`. Lấy comment extension, đếm frame.
- **WebP/AVIF (RIFF/ISOBMFF)**: đi qua chunk/box theo kích thước khai báo. Kích thước tổng phải khớp file.
- **Byte thừa sau điểm kết thúc**: > 0 → báo. Dò magic (3.1) trong phần thừa.
  Có ZIP/PE/script → **Độc hại** (polyglot). Chỉ có padding `00`/`FF` ≤ 1 KB → bỏ qua.
- Dùng crate `img-parts` (JPEG/PNG/WebP) hoặc tự viết parser nhỏ (~300 dòng). Tự viết dễ kiểm biên hơn.

### 3.4 Quét metadata và payload (T4)
- Gom text từ: COM, EXIF (ImageDescription, UserComment, Make, Model…), XMP, các chunk text PNG
  (giải nén `zTXt` **có giới hạn** 1 MB), comment GIF, phần byte thừa.
- Mẫu nguy hiểm: `<?php`, `<?=`, `eval(`, `base64_decode(`, `system(`, `exec(`, `shell_exec`, `passthru`,
  `<script`, `javascript:`, `onerror=`, `powershell`, `-EncodedCommand`, `cmd.exe /c`, `#!/bin/sh`, `MZ` trong text.
- Entropy Shannon của từng khối metadata. > 7.5 bit/byte và dài > 4 KB → nghi dữ liệu mã hoá/nén giấu.
- **Giai đoạn 2**: thay danh sách mẫu bằng **YARA** qua crate `yara-x` (Rust thuần, của VirusTotal).
  Rule để trong `%APPDATA%\PixelForge\rules\*.yar`. Cập nhật rule không cần build lại app.

### 3.5 Giới hạn tài nguyên (T5)
Kiểm **trước khi decode**, chỉ từ header:
- Rộng hoặc cao > 30 000 px, hoặc tổng > 200 MP → từ chối.
- Ước lượng bộ nhớ `w × h × 4` > 1 GB → từ chối.
- Tỉ lệ giải nén (pixel thô / dung lượng file) > 1000:1 → cảnh báo bomb.
- GIF > 1 000 frame, ICO > 64 ảnh con, chunk text giải nén > 1 MB → từ chối.
- Khi decode thật: đặt `image::Limits { max_image_width, max_image_height, max_alloc }` cho mọi decoder.

### 3.6 Decode thử trong tiến trình cách ly (T6)
- App tự gọi lại chính nó: `pixelforge.exe --scan-worker <file>`.
- Windows: gắn tiến trình con vào **Job Object** (giới hạn RAM ~1.5 GB, 1 tiến trình, không tạo con),
  timeout 15 giây. Linux: `setrlimit` + timeout.
- Tiến trình con crash, vượt RAM hoặc treo → file **Độc hại** (decoder bị tấn công hoặc file bomb).
  App chính không bị ảnh hưởng.

### 3.7 Danh tiếng (T7), tuỳ chọn
- SHA-256 từng file, so với blocklist cục bộ (file text, mỗi dòng một hash). **Không gửi file hay hash ra mạng.**
- Tuỳ chọn, người dùng bật: gọi engine có sẵn của hệ điều hành.
  - Windows: `MpCmdRun.exe -Scan -ScanType 3 -File <path> -DisableRemediation`, đọc exit code.
  - Linux: `clamdscan --no-summary <path>` nếu có cài.

### 3.8 Steganalysis (T8), giai đoạn 3
- Chi-square trên cặp giá trị LSB, hoặc RS analysis cho ảnh lossless (PNG/BMP).
- Chỉ ghi "có dấu hiệu giấu tin". **Không bao giờ tự cách ly** vì lý do này.

## 4. Chấm điểm và kết luận

Mỗi phát hiện có mức điểm. Tổng điểm quyết định kết luận:

| Phát hiện | Điểm |
|---|---|
| Magic là PE/ELF/script/ZIP | 100 |
| Polyglot (file thực thi/nén sau điểm kết thúc) | 100 |
| Decode làm crash, treo hoặc vượt RAM | 100 |
| Hash khớp blocklist / Defender báo | 100 |
| Mẫu webshell/script trong metadata | 60 |
| Tên file RTLO / đuôi kép thực thi | 60 |
| Vượt giới hạn kích thước / bomb | 60 |
| Đuôi ≠ loại thật (nhưng vẫn là ảnh) | 20 |
| Byte thừa không rõ loại > 1 KB | 20 |
| CRC sai / chunk lạ | 15 |
| Metadata entropy cao | 10 |
| Dấu hiệu giấu tin | 5 |

- **0–19: Sạch** → xử lý bình thường.
- **20–59: Đáng ngờ** → vẫn cho nén. Kết quả luôn là bản CDR (chỉ pixel). Hiện cảnh báo.
- **≥ 60: Độc hại** → **chặn** khỏi hàng đợi. Đề xuất cách ly.

## 5. Flow kiểm tra

```
Thêm file/thư mục (kéo thả, chọn file)
        │
        ▼
[1] Tên file ── RTLO / đuôi kép / tên thiết bị ──► +điểm
        │
        ▼
[2] Magic bytes ── thực thi/script ──► ĐỘC HẠI (dừng)
        │            đuôi ≠ loại thật ──► +điểm
        ▼
[3] Header ── vượt giới hạn kích thước/bộ nhớ ──► +điểm (≥ ngưỡng: không decode)
        │
        ▼
[4] Đi cấu trúc ── CRC, chunk lạ, byte thừa ──► dò magic trong phần thừa ──► polyglot: ĐỘC HẠI
        │
        ▼
[5] Metadata ── mẫu webshell/script, entropy, (YARA) ──► +điểm
        │
        ▼
[6] Hash ── blocklist / (Defender, ClamAV nếu bật) ──► khớp: ĐỘC HẠI
        │
        ▼
[7] Decode thử trong worker cách ly ── crash/treo/vượt RAM ──► ĐỘC HẠI
        │
        ▼
Kết luận + danh sách lý do ──► hiện trong bảng hàng đợi và modal chi tiết
        │
        ├─ Sạch     → nén/chuyển đổi bình thường
        ├─ Đáng ngờ → nén được, đầu ra luôn là CDR, ghi log
        └─ Độc hại  → chặn; nút: Cách ly | Bỏ qua | Xem báo cáo
```

Bước 1–6 chỉ đọc byte, rất nhanh (ms/file), chạy song song bằng rayon ngay lúc quét thư mục.
Bước 7 tốn thời gian. Nó chỉ chạy khi bước 1–6 có điểm > 0, hoặc khi người dùng chọn "Quét sâu".

## 6. Hành động với file

- **Cách ly**: chuyển file vào `%APPDATA%\PixelForge\quarantine\<sha256>.bin`, đổi đuôi để không chạy được.
  Ghi kèm `.json` chứa đường dẫn gốc, thời gian và lý do. Có nút **Khôi phục**.
  **Không xoá vĩnh viễn** từ app.
- **Làm sạch (CDR)**: dùng pipeline hiện có. Decode ra pixel rồi encode lại, không giữ metadata.
  Với file độc hại, chỉ cho làm khi người dùng xác nhận, vì decode chính là bước nguy hiểm.
- **Báo cáo**: xuất JSON/CSV gồm tên, hash, kết luận, lý do, thời gian.

## 7. Kiến trúc trong code

```
src/security/
  mod.rs          ScanReport { verdict, score, findings: Vec<Finding> }, scan(path) -> ScanReport
  magic.rs        bảng magic + nhận dạng loại
  filename.rs     RTLO, đuôi kép, tên thiết bị
  structure.rs    đi chunk JPEG/PNG/GIF/RIFF/ISOBMFF, byte thừa
  metadata.rs     trích text + so mẫu (+ yara-x ở GĐ2)
  limits.rs       giới hạn kích thước/bộ nhớ từ header
  sandbox.rs      --scan-worker, Job Object, timeout
  quarantine.rs   cách ly/khôi phục
```
- `ImageFile` thêm `scan: Option<ScanReport>`. `AppState::add_paths` gọi `security::scan` trong thread quét sẵn có.
- `worker::start` bỏ qua file có verdict Độc hại.
- UI:
  - Sidebar thêm tab thứ 3 **"Quét bảo mật"**: tổng quan, danh sách phát hiện, quản lý cách ly.
  - Bảng hàng đợi thêm cột/biểu tượng kết luận.
  - Modal chi tiết thêm mục "Bảo mật" với danh sách lý do.
- Test: thư mục `tests/fixtures/threats/` chứa mẫu **tự tạo, vô hại**:
  JPEG + ZIP nối đuôi, PNG có `<?php` trong tEXt, PNG khai báo 100k×100k, `a.jpg` có nội dung `MZ`, tên RTLO.
  **Không đưa malware thật vào repo.**

## 8. Lộ trình

| Giai đoạn | Nội dung | Phụ thuộc mới | Ước lượng |
|---|---|---|---|
| GĐ1 | 3.1–3.5, chấm điểm, cách ly, tab UI, fixtures + test | không (hoặc `sha2`) | 2–3 ngày |
| GĐ2 | YARA (`yara-x`), worker cách ly + Job Object, blocklist hash | `yara-x`, `windows-sys` (JobObjects) | 2–3 ngày |
| GĐ3 | Defender/ClamAV tuỳ chọn, steganalysis, xuất báo cáo | không | 1–2 ngày |

## 9. Giới hạn cần biết

- Không phát hiện được mã độc **mới hoàn toàn** nằm trong pixel hợp lệ, nhắm vào decoder khác (VD trình xem ảnh của hệ điều hành).
  CDR vẫn vô hiệu nó nếu người dùng chỉ dùng file đầu ra.
- Mẫu chữ ký có thể bị né bằng mã hoá payload. Entropy và YARA giảm rủi ro này nhưng không loại hết.
- `yara-x` làm binary nặng thêm vài MB và build lâu hơn.
- Gọi Defender cần `MpCmdRun.exe` có mặt. Một số máy doanh nghiệp chặn lệnh này.

## 10. Quyết định cần chốt

1. File **Độc hại**: chặn + hỏi người dùng (đề xuất), hay tự cách ly luôn?(tự cách ly trước rồi hỏi người dùng muốn tải không)
2. Có cần **YARA** ngay GĐ1 không? Nó làm binary to hơn.(không)
3. Có tích hợp **Defender/ClamAV** không, hay giữ app 100% tự quét?có vẫn tự quét nhưng có tích hợp(bật hoặc không - nếu Defender/ClamAV gây nặng thì cho phép bật tắt)
4. Tab "Quét bảo mật" là **công cụ riêng** (quét thư mục bất kỳ, không nén), hay **chỉ là bước tự động** trước khi nén/chuyển đổi? Có thể làm cả hai.(có nút bật tắt luôn, quét tự động nếu bật còn tắt thì không cần quét)
5. Ngưỡng điểm 20/60 như trên có ổn không?(không rõ)
## 11. Tự test
1. Đóng vai làm 1 hacker hack để cài mã độc để test xem có pass không.
2. Mã độc ở đây là những mã giả dụ phỏng theo mã chính không gây hại không làm gì trên máy dịch ra thì là text hoặc mã gì đó hiển thị đã pass mã

## 12. Trạng thái triển khai

GĐ1, GĐ2 và GĐ3 đã code. Không dùng YARA (§10).

### 12.1 Quyết định §10 đã áp dụng
- File độc hại (≥ 60 điểm) **tự chuyển vào cách ly**. Sau đó app hiện hộp hỏi: khôi phục từng file, hoặc giữ cách ly.
- Mẫu mã độc là danh sách cố định trong `src/security/inspect.rs` (`CODE`, `EMBEDDED`, `EMBEDDED_TEXT`).
- Windows Defender và ClamAV là **tuỳ chọn, mặc định tắt**. Mục nào không có trên máy thì bị khoá.
- Nút **"Tự quét ảnh khi thêm vào"**, mặc định bật. Tắt thì không quét gì.
- Ngưỡng điểm giữ 20/60. Bom giải nén tính 60 điểm.

### 12.2 Các lớp kiểm tra

| Lớp | Nơi | Ghi chú |
|---|---|---|
| Magic, tên file (RTLO, ký tự vô hình, đuôi thực thi, tên thiết bị) | `inspect.rs` | §3.1–3.2 |
| Đi cấu trúc JPEG/PNG (CRC)/GIF/WebP/AVIF/BMP | `inspect.rs` | Hỏng cấu trúc → quét mã trên toàn file |
| Dữ liệu sau điểm kết thúc ảnh | `inspect.rs` | Bỏ qua padding 00/FF, ảnh phụ MPF, PNG thứ 2, phần thừa của lần lưu cũ kết thúc bằng IEND. Nội dung vẫn được quét mã/file ẩn |
| Mẫu mã (PHP, JS, PowerShell, superglobal `$_GET[`…), cả UTF-16 | `inspect.rs` | Metadata + phần nén giải ra; toàn file chỉ mẫu ≥ 6 ký tự |
| File ẩn trong ảnh (ZIP, RAR, 7z, PDF, PE) | `inspect.rs` | Chữ ký ngắn/OLE chỉ tính khi ở đầu dữ liệu thừa, tránh trùng ngẫu nhiên |
| Entropy trường text (COM, XMP, tEXt/iTXt/zTXt) > 4 KB và > 5,5 bit/byte | `inspect.rs` | +10, chỉ gợi ý |
| NTFS Alternate Data Stream (`anh.png:run.exe`) | `mod.rs` | Có chương trình → 100; stream lạ khác → 20; bỏ qua `Zone.Identifier` |
| File > 1 GB | `mod.rs` | Không đọc, 20 điểm "quá lớn để quét" |
| Decode thử trong tiến trình cách ly | `sandbox.rs` | §3.6, xem 12.3 |
| Steganalysis LSB (chi-square) | `stego.rs` | Chỉ ảnh không mất dữ liệu, +5 khi p > 0,99, không chặn |
| Blocklist SHA-256, Defender, ClamAV | `mod.rs`, `external.rs` | §3.7 |

### 12.3 Worker decode cách ly (GĐ2)
- App chạy lại chính nó: `image-converter.exe --scan-worker <file>`, không có cửa sổ.
- Worker chờ 1 byte trên stdin. Trong lúc đó app gắn nó vào **Job Object**: RAM tối đa 2 GB, chỉ 1 tiến trình (không tạo tiến trình con), tự chết khi app đóng handle, lỗi không xử lý thì chết ngay.
- Kết quả:
  - Decode xong → sạch.
  - Từ chối file → ghi chú 0 điểm.
  - Panic → +15.
  - Crash, vượt RAM hoặc quá 20 giây → **+100 (độc hại)**.
- Chạy khi bật **"Quét sâu"**, hoặc tự chạy khi file đã có điểm 1–59. File đã độc hại không bao giờ được decode.
- Tối đa 2 worker cùng lúc.
- Ngoài Windows chỉ có giới hạn thời gian, chưa có giới hạn RAM.

### 12.4 Báo cáo (GĐ3)
Nút **"Xuất CSV"** ở tab Bảo mật. Định dạng: UTF-8 có BOM (Excel đọc được tiếng Việt). Cột: file, trạng thái, điểm, sha256, lý do. Gồm cả hàng chờ và khu cách ly.
Tên file do kẻ tấn công đặt, nên ô bắt đầu bằng `= + - @` được thêm `'` để chặn CSV injection.

### 12.5 Red-team (§11)
File `tests/security_tests.rs`, 36 test. Mỗi test đóng vai kẻ tấn công. Payload chỉ là chuỗi `PIXELFORGE-TEST`, không chạy được.

| Vòng | Tấn công | Lỗ tìm thấy → đã vá |
|---|---|---|
| 1 | Polyglot ZIP, GIFAR, webshell tEXt/zTXt, script COM, PE/HTML đổi đuôi, bom, RTLO, blocklist | — (thiết kế ban đầu) |
| 2 | PHP trong IDAT, PHP trong dữ liệu quét JPEG, UTF-16 EXIF, `<?=`, ZIP trong chunk riêng, OLE gắn sau, BOM+DOCTYPE, ký tự zero-width trong tên, RIFF size nuốt payload, fuzz | 8 lỗ, đã vá hết |
| 3 | `<?=` + `$_GET` trong pixel, ZIP giả làm ảnh MPF, CSV injection, EXE trong NTFS ADS, worker treo/crash/vượt RAM, PNG thứ 2 chứa ZIP, phần thừa lưu cũ chứa ZIP | 2 lỗ (webshell ngắn trong pixel, ADS), đã vá |

Test worker dùng chế độ giả lập chỉ có ở bản debug (`PIXELFORGE_WORKER_TEST=hang|crash|oom`). Có test đối chứng: cùng mức cấp phát 512 MB thì qua khi giới hạn là 2 GB, bị chặn khi giới hạn là 256 MB. Như vậy lỗi đến từ Job Object chứ không phải nguyên nhân khác.

### 12.6 Dương tính giả
Lệnh: `IMG_SCAN_DIR=<thư mục> cargo test --release --test security_tests sweep -- --ignored --nocapture`.
Chỉ quét tĩnh, không bật worker.

| Thư mục | Số ảnh | Độc hại | Đáng ngờ |
|---|---|---|---|
| `C:\Windows\SystemApps` | 2 365 | 0 | 0 |
| `C:\Windows\Web` | 36 | 0 | 0 |
| `C:\Program Files (x86)` | 20 944 | 0 | 1 (PNG mang đuôi .jpg — đúng sự thật) |
| `C:\Program Files` | 17 864 | 4 (đã vá; kiểm bằng test giả lập, chưa quét lại thư mục) | 17 (Office lưu JPEG với đuôi .png — đúng sự thật) |

Các ca độc hại giả đã vá, mỗi ca có test hồi quy (`sweep_false_positives_stay_fixed`, `design_tool_quirks_are_not_flagged`):
- Texture Autodesk: chunk text chứa dữ liệu nhị phân ngẫu nhiên, tình cờ có `<?=`. Mẫu ngắn (< 6 ký tự) giờ chỉ tính trong đoạn có entropy < 7.
- Sprite Autodesk 84 096×64 px: luật bom giờ chỉ xét tổng pixel (> 200 MP), cạnh dài không còn bị tính.
- Icon Visual Studio: tài liệu OLE nguồn trong chunk riêng. Chữ ký OLE/CAB/LNK/RTF giờ không tính khi nằm giữa dữ liệu.

### 12.7 Vị trí lưu
- Khu cách ly: `%APPDATA%\PixelForge\data\quarantine\`. Mỗi file có `<id>.quarantined` (nội dung gốc) và `<id>.txt` (đường dẫn gốc, thời gian, SHA-256, lý do).
- Blocklist: `%APPDATA%\PixelForge\data\blocklist.txt`, mỗi dòng một SHA-256, `#` là chú thích.

### 12.8 Rủi ro còn lại
- Quét theo mẫu: payload được mã hoá hoặc làm rối kỹ (không còn `<?php`, `eval(`) sẽ lọt. Lớp entropy chỉ gợi ý (+10).
- Lỗ 0-day trong decoder có thể không gây crash. Job Object chỉ giới hạn RAM và tiến trình con, chưa hạ quyền (low integrity/AppContainer).
- Steganalysis chỉ bắt kiểu giấu LSB tuần tự hoặc ngẫu nhiên đầy ảnh; giấu ít bit thì p thấp, không báo.
- ADS chỉ đọc được trên NTFS; file copy qua FAT/USB/zip sẽ mất stream (cũng mất luôn mối nguy).
