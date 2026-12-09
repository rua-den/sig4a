# SIG4A · Kane's Tool Box

Ứng dụng Windows có khay hệ thống, công cụ Grammar / Translation / OCR chạy với Local AI, theo dõi quota Claude và xem trước các artefact có thể dọn.

## Build và mở ứng dụng trên Windows

Cần Rust stable qua `rustup` và bộ công cụ C++ MSVC x64 (Visual Studio Build Tools và Windows SDK). Dashboard mặc định là giao diện native (egui, OpenGL), không cần WebView2. Giao diện WebView2 cũ vẫn mở được trong một bản phát hành bằng `claude-usage-dashboard.exe --webview` hoặc biến môi trường `SIG4A_DASHBOARD=webview`; khi đó cần [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/).

Tab **Workspace** quét thư mục bạn chọn, nhận diện project (.NET, Angular, Node, Python, Rust, Docker Compose, Go) và có nút **Start** mở lệnh chạy trong tab **Terminal** (lưới terminal ConPTY); nút **Claude** mở `claude` ở thư mục repo với profile đã chọn. Lệnh chỉ chạy khi bấm.

Từ thư mục gốc repo:

```powershell
Set-Location rust
cargo build --locked --release --workspace
.\target\release\claude-usage.exe
```

Có thể build và đóng gói bản phát hành bằng script ở thư mục gốc repo:

```powershell
.\build.ps1
```

Nếu đang ở thư mục khác, gọi script bằng đường dẫn đầy đủ.

Script đọc version từ `rust/Cargo.toml`, build workspace release và tạo `dist\sig4a-<version>-windows.zip`. Bên trong ZIP, hai file EXE vẫn giữ tên chuẩn để tray, dashboard và hook tìm thấy nhau khi đặt cạnh nhau.

Giữ **`claude-usage.exe` và `claude-usage-dashboard.exe` cạnh nhau** khi chép sang thư mục khác. Chạy `claude-usage.exe` để mở tray, sau đó mở dashboard từ biểu tượng tray. Trang **Tổng quan** có các lối tắt. Giao diện mặc định đen–cam; dùng **Màu giao diện** trên thanh tiêu đề để chọn **Cam**, **Xanh** hoặc **Tím**. Màu được lưu cho lần mở sau. Khi thu hẹp cửa sổ, cuộn phần nội dung để tới các nút phía dưới.

## Phím tắt và công cụ văn bản

| Phím tắt | Thao tác |
| --- | --- |
| `Ctrl+Alt+G` | Kiểm tra ngữ pháp tiếng Anh |
| `Ctrl+Alt+T` | Dịch sang tiếng Việt mặc định; chọn **English** nếu cần |
| `Ctrl+Alt+O` | Mở bộ chọn vùng màn hình để nhận chữ |

Với Grammar và Translation, bôi đen văn bản rồi bấm phím tắt. Popup tự gửi phần được chọn nếu ứng dụng nguồn hỗ trợ Windows UI Automation; với ô nhập văn bản thông thường đang trống vùng chọn, Grammar đọc giá trị hiện tại và chạy Harper cục bộ ngay. Nếu không lấy được văn bản (hoặc điều khiển không an toàn), popup đặt con trỏ vào ô nhập; dùng `Ctrl+V` hoặc nhập tay. Không có thao tác tự động thay thế văn bản trong ứng dụng nguồn. Có thể mở hai công cụ này từ dashboard, sửa kết quả rồi bấm **Sao chép**. Khi xử lý lỗi, dùng **Thử lại** hoặc mở **Cài đặt Local AI**; văn bản đang soạn không bị xóa.

Với OCR, kéo chọn vùng sau khi bấm phím tắt. Sau khi thả chuột, popup xuất hiện cạnh vùng đã chọn và tự nhận chữ. Bấm **Sao chép** để chép chữ nhận được, hoặc **Dịch** để dịch sang tiếng Việt ngay trong popup; **Sao chép bản dịch** chép riêng bản dịch. `Esc` trong bộ chọn sẽ hủy chụp: lần đầu không mở popup rỗng; nếu đang chụp lại từ popup, kết quả trước vẫn còn. Trong tab OCR của dashboard, cũng có thể dán ảnh PNG, JPEG hoặc WebP tối đa 6 MB, hoặc dùng **Chụp vùng màn hình**, rồi bấm **Nhận chữ**.

Mặc định popup OCR vẫn nổi khi bạn bấm sang ứng dụng khác. Đổi tại **Cài đặt → OCR Popup → Giữ popup OCR nổi khi bấm ra ngoài**, rồi bấm **Lưu cài đặt**. Thay đổi áp dụng từ lần chụp tiếp theo. Khi popup có focus, bấm `Esc` hoặc nút đóng để đóng nó.

Đổi các phím tắt toàn hệ thống tại **Cài đặt → Phím tắt**. SIG4A trong khay hệ thống phải đang chạy. Phím mở Tool Box mặc định để trống; có thể mở bằng cách bấm biểu tượng khay hoặc nút **Mở Tool Box** trong popup. Chọn **Lưu phím tắt** để áp dụng ngay. Nếu Windows không đăng ký được tổ hợp mới hoặc hai chức năng trùng phím, SIG4A báo lỗi và giữ các phím cũ.

## Live Translate (thử nghiệm)

Xem [trạng thái kiểm thử Windows và việc còn lại](docs/windows-handoff.md).

Bản ZIP chuẩn cần .NET 8 SDK và PowerShell 7 trên máy **build**; khi giải nén, helper Windows x64 đi kèm không cần cài .NET. Nếu chỉ cần các công cụ cũ, dùng `build.ps1 -SkipLiveTranslate`.

Sau khi giải nén trọn ZIP vào một thư mục Windows cục bộ (NTFS), vào **Tool Box → Live Translate → Tuỳ chọn âm thanh và model → Cài model tiếng Anh**. Chỉ khi xác nhận và trang Live Translate còn hoạt động, app mới tải gói Sherpa-ONNX chính thức đã ghim (~310 MB, cần khoảng 450 MB trống). App xác minh gói và các tệp trước khi báo **sẵn sàng**; cài xong không tự mở micro hay nghe tiếng máy.

Mở trang chỉ hiển thị **chưa xác minh**, không kiểm tra tệp, mở helper hay tải gì. **Kiểm tra model đã cài** chạy xác minh ngoại tuyến khi bấm, phân biệt thiếu helper, thiếu model và model không hợp lệ. Nếu cần sửa, app không tự ghi đè: sao lưu thư mục `live-translate/models` hoặc giải nén bản ZIP đầy đủ vào thư mục mới rồi cài lại. Cài đặt không hỗ trợ ổ mạng hoặc đường dẫn đi qua junction hay liên kết tượng trưng.

Nếu muốn cài chủ động từ PowerShell, dùng cùng bộ cài và kiểm tra:

```powershell
pwsh -NoProfile -File .\live-translate\Provision-Model.ps1
```

Vào **Tool Box → Live Translate**. Chọn **Tiếng máy** (mọi âm thanh phát qua thiết bị đã chọn) hoặc **Mic** (phải chọn đích danh). Chỉ **Bắt đầu** hoặc **Tiếp tục** mới mở nguồn. Mở trang/phím tắt không nghe; **Tạm dừng**, **Dừng**, chuyển nguồn hoặc rời trang sẽ dừng phiên. Không tự đổi sang mic nếu mất thiết bị. Âm thanh và phụ đề không được lưu hay gửi lên dịch vụ bên ngoài.

Nếu bật **Dịch tiếng Việt**, app chỉ dùng Ollama cục bộ đã cài sẵn tại `127.0.0.1:11434` với model cố định `gemma4:e2b`. Trước khi gửi bất kỳ phụ đề nào, helper xác minh listener loopback, kiểm tra `/api/tags` không chứa nội dung và yêu cầu đúng model local; không proxy, redirect, tải/pull, cloud fallback hay endpoint tùy ý. Tiếng Anh vẫn hiện trước; nếu Ollama/model không xác minh được, app báo và vẫn giữ phụ đề tiếng Anh.

Bản thử nghiệm ưu tiên câu tiếng Anh. Sai tên, số và ý phủ định vẫn có thể xảy ra; không dựa vào phụ đề để xác nhận quyết định quan trọng. Máy Windows CI không có thiết bị âm thanh vật lý; các kết quả thiết bị thật và bài chạy 60 phút được theo dõi riêng trong plan.

## Cài Local AI

Thẻ **Kiểm tra sẵn sàng** trong Tổng quan chỉ chạy khi bấm **Kiểm tra**; mở dashboard không tự chạy helper âm thanh hoặc kết nối Local AI.

Mở **Local AI** từ Tổng quan hoặc nút **Local AI readiness** trong **Cài đặt**. Chọn backend, địa chỉ và model. SIG4A chỉ gửi yêu cầu đến địa chỉ HTTP loopback (ví dụ `127.0.0.1` hoặc `localhost`), không dùng endpoint hoặc model cloud. OCR cần model hỗ trợ ảnh; nếu cần dịch tiếng Việt, chọn model phù hợp với tiếng Việt.

- **[Ollama](https://docs.ollama.com/windows)**: chạy Ollama trên Windows và dùng `http://127.0.0.1:11434`. Ví dụ để tải Gemma 4 E2B dùng thử các công cụ Local AI:

  ```powershell
  ollama pull gemma4:e2b
  ```

- **[llama.cpp](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md)**: chạy một bản `llama-server.exe` hỗ trợ model của bạn. Ví dụ CPU cho model vision có file GGUF và projector riêng; thay hai đường dẫn bằng các file tương ứng:

  ```powershell
  llama-server.exe --host 127.0.0.1 --port 8080 -m "C:\Models\vision-model.gguf" --mmproj "C:\Models\vision-mmproj.gguf" --alias local-vision -c 4096 -np 1 -ngl 0
  ```

  Trong SIG4A, chọn **llama.cpp server**, endpoint `http://127.0.0.1:8080` và ID model mà server công bố (ví dụ `local-vision`).

Bấm **Kiểm tra kết nối** hoặc **Lấy model**, chọn ID đã nạp, rồi bấm **Thử model với ảnh mẫu** và **Lưu Local AI**. Kết nối được chưa có nghĩa là model đọc được ảnh. Nếu gặp lỗi, kiểm tra server, cổng và model theo trạng thái hiển thị rồi thử lại.

Chọn backend và model ngoài rồi bấm **Lưu Local AI** nếu muốn đổi cấu hình. Gemma 4 E2B là mặc định; cập nhật Ollama nếu cần và chạy `ollama pull gemma4:e2b`. Bản Ollama Windows khoảng 4,6 GB; không tự tải trong SIG4A. SIG4A dùng model đã chọn cho các công cụ Local AI (không thay đổi model của Live Translate). Dùng server do chính bạn quản lý cho tài liệu nhạy cảm; loopback không đảm bảo một server bên ngoài không tự chuyển tiếp nội dung.

Có thể sửa riêng prompt **Grammar**, **Dịch** và **OCR** trong **Local AI**, rồi bấm **Lưu Local AI**. Dùng `{text}` để chèn văn bản và `{target}` để chèn ngôn ngữ đích trong prompt dịch. Dùng nút khôi phục prompt mặc định nếu muốn quay lại cấu hình ban đầu. Không có fallback sang dịch vụ ngoài.

## Claude Usage, widget và hook

**Claude Usage** xếp theo mức cần chú ý. Mỗi profile có quota và thời điểm reset riêng cho **5h** và **7d**, lần tải gần nhất, trạng thái cập nhật và cảnh báo nếu dữ liệu cũ hoặc cần đăng nhập lại. Chạm ngưỡng không có nghĩa là prompt đang bị chặn. Nhãn **Hook sẽ chặn theo cache** dựa trên hook đã cài ở profile, lệnh chạy hợp lệ và chính sách trong cache còn hiệu lực; không phải bằng chứng một phiên CLI đã chạy hook. Khi vừa đổi chính sách, hook vẫn dùng cache hiện tại cho tới lần cập nhật tiếp theo.

Phần **Cài đặt** tách **Widget**, **Cảnh báo** và **Hook CLI** khỏi danh sách account. Có thể xem tình trạng cài hook, cài hoặc gỡ hook trong **Hook CLI**.

## Dọn ổ và file trùng

1. Vào **Dọn ổ**, nhập rồi lưu thư mục muốn quét. Cài mới không tự chọn thư mục. Kiểm tra **Phạm vi đã lưu** trước khi quét.
2. Bấm **Quét artefact**. Kiểm tra phạm vi của phiên quét, cảnh báo nếu kết quả bị cắt, đường dẫn đầy đủ, loại và dung lượng. Không mục nào được chọn sẵn.
3. Chọn mục, mở **Đưa vào Thùng rác…** và kiểm tra lại danh sách, số mục và dung lượng trước khi xác nhận. Nếu Windows báo không thể đưa vào Thùng rác và đề nghị xóa vĩnh viễn, hãy hủy nếu chỉ muốn đưa vào Thùng rác.
4. **Xoá vĩnh viễn…** là một lựa chọn riêng, có xác nhận riêng và không khôi phục qua Thùng rác. Khi đổi lựa chọn hoặc quét lại, phải xác nhận lại. Xem kết quả thành công và lỗi sau thao tác.

Mục **File trùng (chỉ đọc)** chỉ lập báo cáo; không có nút xóa và không đưa file vào danh sách artefact đang chọn.

Mục **Phân tích dung lượng** quét thư mục hoặc ổ bạn nhập và hiện cây theo dung lượng. Để dọn:

1. Bung cây, tick các thư mục con muốn bỏ (tối đa 20 mỗi lần). Không chọn được chính thư mục gốc đã phân tích, và không chọn cùng lúc một thư mục với thư mục con của nó.
2. Bấm **Đưa vào Thùng rác…**, kiểm tra danh sách đường dẫn đầy đủ và tổng dung lượng, rồi bấm **Xác nhận đưa vào Thùng rác**. Đổi lựa chọn, quét lại hoặc rời tab sẽ huỷ xác nhận.
3. Chỉ có Thùng rác, không có xoá vĩnh viễn. Nếu Windows báo không thể đưa vào Thùng rác, hãy huỷ lời nhắc đó.

Luôn bị chặn: `Windows`, `Program Files`, `ProgramData`, `Recovery`, `$Recycle.Bin` và các thư mục hệ thống khác trên mỗi ổ; thư mục dữ liệu và thư mục chứa exe của SIG4A; `AppData\Local\Microsoft`, `AppData\Roaming\Microsoft`, `AppData\Local\Packages`, `.ssh`, `.aws`, `.azure`, `.kube`, `.gnupg`. Thư mục hồ sơ người dùng, `C:\Users`, `AppData`, `AppData\Local`, `Desktop`, `Documents`, `Downloads`… không xoá được, nhưng thư mục con bên trong thì được. Junction và symlink không bao giờ được xoá hay đi theo.

## Kiểm thử trên Windows

`rust/rust-toolchain.toml` dùng kênh stable với target `x86_64-pc-windows-msvc`. `ui.html` và `assets/icon.ico` ở gốc repo là tài nguyên được dashboard và build script sử dụng. Từ thư mục `rust/`, chạy toàn bộ workspace, không lọc theo tên test:

```powershell
cargo check --locked --workspace --all-targets
cargo build --locked --release --workspace
cargo test --locked --workspace -- --test-threads=1
```

Chạy trên desktop Windows tương tác đã có WebView2, trong phiên kiểm thử riêng và không dùng profile thật. Fixture parity của `cu-core` cần múi giờ Windows **SE Asia Standard Time** (UTC+07:00); dùng runner riêng đã cấu hình múi giờ đó. Test debug có các đầu dò UI dành riêng cho kiểm thử; chạy smoke test bằng hai file release thông thường, không bật feature `e2e`. Bài thử TLS trực tiếp tới dịch vụ bên ngoài vốn được đánh dấu `ignore`; không cần chạy để kiểm thử fixture không có thông tin đăng nhập.

Các lệnh kiểm tra định dạng và lint bổ sung:

```powershell
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
```

### Kiểm tra Local AI

Trong **Cài đặt → Local AI**, chọn **Kiểm tra thành phần** để xem đúng backend,
endpoint và model đang chọn, trạng thái kết nối, model local đã có hay chưa, và
khả năng nhận ảnh. Kiểm tra chỉ đọc danh sách và metadata model qua loopback,
không gửi đoạn văn hay ảnh của bạn. Ollama dùng trường `capabilities` trả về
từ [API Show model details](https://docs.ollama.com/api-reference/show-model-details);
llama.cpp có thể hiện “chưa xác định” vì danh sách model không xác nhận vision.
Chọn **Thử model với ảnh mẫu** để gửi riêng một ảnh do ứng dụng tạo sẵn và kiểm
tra model đọc đúng câu mẫu; báo có hỗ trợ từ metadata không có nghĩa là ảnh đã
được thử thành công.

**Cài phần còn thiếu** chỉ chạy khi bạn bấm. SIG4A nhận diện Ollama chính thức
(Ollama Inc.) từ vị trí cài per-user và chỉ dùng Microsoft App Installer / WinGet
để cài gói `Ollama.Ollama` từ nguồn `winget` nếu thiếu. [Ollama cho Windows](https://docs.ollama.com/windows)
cần ít nhất khoảng 4 GB sau khi cài và trình cài có thể thêm Ollama vào chương
trình tự khởi động cùng Windows; model `gemma4:e2b` tải thêm khoảng
4,6 GB cho bản Q4 từ [kho Ollama](https://ollama.com/library/gemma4) nếu chưa có; kích thước có thể đổi theo tag. Thư mục model có thể nằm trên ổ khác.
SIG4A không tự đồng ý điều khoản, không nâng cấp Ollama và không gửi dữ liệu
OCR/dịch trong quá trình cài.

Nếu cần cài Ollama, hãy tự thoát Ollama và server llama.cpp,
rồi đừng mở lại trong lúc cài. [Trình cài Ollama](https://raw.githubusercontent.com/ollama/ollama/main/app/ollama.iss)
có thể dừng các tiến trình có tên `ollama.exe`, `ollama app.exe` hoặc
`llama-server.exe`. SIG4A kiểm tra danh sách tiến trình ngay trước khi cho
WinGet chạy và chặn cài nếu thấy bất kỳ tên nào trong số đó hoặc không kiểm
tra được. SIG4A không tự dừng các tiến trình này; bước kiểm tra không thể
ngăn một tiến trình được khởi động sau đó. Nếu `OLLAMA_HOST` hiện tại hoặc
trong biến môi trường Windows khác địa chỉ mặc định 127.0.0.1:11434 hoặc
không kiểm tra được, SIG4A không chạy WinGet hay tự sửa biến môi trường.

Nếu cổng 11434 thuộc một tiến trình chưa xác minh, cài đặt dừng chứ không dừng
hay cấu hình lại tiến trình đó. Server do SIG4A khởi động dùng 127.0.0.1 và
`OLLAMA_NO_CLOUD=1` riêng cho tiến trình mới; với Ollama đã chạy sẵn, SIG4A
không thay đổi hay xác nhận cài đặt cloud. Server tự khởi động bởi trình cài
cũng không được xác nhận cài đặt cloud. Giữ cửa sổ mở khi cài. Nút hủy chỉ
dừng tiến trình thuộc lượt cài hiện tại, không gỡ gói đã cài hay xóa file model.

Trạng thái sẵn sàng chỉ xác nhận tag local và metadata vision, không thay
cho thử ảnh mẫu hoặc xác thực nội dung trọng số. Sau khi sẵn sàng, **Chọn preset Gemma 4 E2B** chỉ đổi backend, endpoint và
model trong màn hình cấu hình. Bấm **Lưu Local AI** nếu muốn lưu lựa chọn; prompt
không cần thay đổi.

### Báo cáo chẩn đoán đã lọc

Mở **Cài đặt → Chung → Xem báo cáo**. Gói JSON chỉ có phiên bản ứng dụng,
nền tảng, kiến trúc, loại bản dựng và dấu mốc cài Local AI đã quan sát trong
tiến trình dashboard này. Dấu mốc sẵn sàng là lịch sử, không kiểm tra server hiện
tại hay xác nhận model đã suy luận. Không có nhật ký, tài khoản, tên model, đường
dẫn, văn bản, ảnh hay âm thanh; tạo báo cáo không chạy thêm phép kiểm tra nào.

**Sao chép JSON** sao chép đúng bản xem trước khi bạn bấm. SIG4A không tự gửi
đi. **Xóa xem trước** xóa bản trong màn hình, không thu hồi nội dung đã sao chép.
