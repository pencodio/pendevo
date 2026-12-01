# Thay đổi thiết kế sau lần cập nhật spec cuối

Các thay đổi dưới đây có sau lần cập nhật spec cuối (`docs/pendevo-mvp-spec.md`). Chỗ nào khác với spec thì **làm theo file này**. Màn hình tương ứng nằm trong `design/screens/` (1.2, 1.2b, 1.7, 3.2, 3.3, 3.3b).

## A. Nhân bản project với phiên bản khác (1.2, 1.2b, 1.7)

1. **Menu "···" của project** có thêm mục "Duplicate with another version…", đặt sau "Project settings…", kèm gợi ý "same folder". Mỗi mục menu cao 25px. Menu được kẹp vừa cửa sổ, mở lên trên khi dòng ở gần đáy (1.2b).
2. **Dialog 1.7:**
   - Hộp nguồn (project gốc).
   - Name (mặc định `<tên>-<phiên bản>`, ví dụ `shop-api-8416`).
   - Domain.
   - Ô chọn phiên bản PHP (hoặc Node) và ô chọn Web server.
   - Folder chỉ đọc, có chip "same folder": bản nhân dùng chung thư mục mã nguồn.
3. **On start commands** của bản nhân mặc định bỏ tích, mỗi lệnh ghi lý do. Ví dụ: `composer install` sẽ ghi đè `vendor` dùng chung.
4. **Port** được cấp mới (ví dụ :8086 / :9106). Nút "Create duplicate".

## B. Phiên bản component

1. **Mỗi thư mục trong bin là một bản độc lập.** Project ghim vào **id của bản** (xem mục D), không ghim theo số phiên bản. Nhiều bản cùng dòng (8.4.15, 8.4.16), và cả hai bản trùng hẳn phiên bản (hai thư mục 8.4.15), cài cạnh nhau và chạy song song được.
2. **Xdebug lưu theo dòng phiên bản** (8.4, 8.3) và dùng chung cho mọi bản patch của dòng đó.
3. **Có bản mới hơn thì không tự nâng cấp project.** Bản mới chỉ hiện trong Install component. Người dùng tự đổi phiên bản trong trang project, hoặc dùng Duplicate để so sánh.
4. **Nguồn danh mục:**
   - PHP: windows.php.net releases + archives.
   - Node: `index.json` (có SHA-256).
   - Nginx: nginx.org. MySQL: archives của MySQL.
   - Apache Lounge: chỉ có bản hiện tại.
   - GitHub Releases cho Mailpit/Bun.

## C. Màn Components (3.2)

1. **Chỉ liệt kê bản đã cài.** Màn này không còn nút Install từng dòng hay dòng "is available".
2. **Bố cục:**
   - Tab component bên trái, có số đếm. Tab nào có bản lỗi thì thêm badge đỏ.
   - Ô search "Find a component or version, e.g. php 8.4 or 24.11".
   - Bảng gom theo dòng phiên bản (PHP 8.5, PHP 8.4…), giống Install component. Cột: Version | Build | Used by | Size | hành động.
3. **Header** chỉ có "Check for new versions" và "+ Install component".
4. **Cạnh ô search:**
   - Nút "Open bin\<component>": mở Explorer, tên đổi theo tab đang chọn.
   - Nút "Rescan".
5. **Dòng gợi ý dưới search:** chép bản đã giải nén vào `bin\<component>` rồi bấm Rescan. Chỉ chép thư mục của component (ví dụ `xampp\php`), không chép cả xampp.
6. **Mỗi dòng có:**
   - Tên thư mục thật (mono, nhỏ, màu nhạt) dưới phiên bản.
   - Nút mở thư mục.
   - Nút Remove: xoá thư mục của bản đó. Nút bị khoá kèm tooltip tên người dùng nếu có project, instance hoặc Web proxy đang dùng.
   - Dòng Xdebug thụt vào dưới dòng phiên bản tương ứng.
7. **Nhóm "NEEDS ATTENTION · n"** ở đầu danh sách, gom các bản lỗi (xem mục E).

## D. Bỏ Add from folder, dùng thư mục bin

1. **Xoá hẳn màn Add from folder** (3.5 cũ) và nút tương ứng. Người dùng tự chép bản đã giải nén vào `<data>\bin\<component>\`.
2. **Tên thư mục giữ nguyên như bản tải về**, ví dụ:
   - `bin\php\php-8.5.12-nts-Win32-vs17-x64`
   - `bin\node\node-v24.11.1-win-x64`
   - `bin\mysql\mysql-8.4.7-winx64`

   Install component cũng giải nén theo đúng tên này. App không bao giờ tự đổi tên hay tự xoá thư mục của người dùng.
3. **Mỗi bản có file `pendevo.json`** trong thư mục của nó:
   - Nội dung: `id` (ngẫu nhiên, ghi một lần khi nhận diện lần đầu), component, version, build (nts/ts), arch (x64/x86), toolset (vs17/vc15/VC11), source (install/hand), version_source (run/pe/name), checksum (nếu có), added_at.
   - Manifest là nguồn sự thật. Tên thư mục chỉ dùng để đoán khi chưa có manifest.
   - App lưu `id → đường dẫn` trong data. Người dùng đổi tên thư mục thì lần scan sau app tìm lại theo id, project vẫn chạy.
4. **Project ghim theo id của bản.** Nếu bản đó mất hoặc hỏng, dòng project báo "PHP 8.4.15 missing" kèm Install hoặc Reinstall, và không Start được.
5. **Hai bản trùng phiên bản là hai bản riêng, không gộp:**
   - Màn Components: cả hai nằm chung nhóm phiên bản (ví dụ PHP 8.4), mỗi dòng có tên thư mục, Used by và Remove riêng.
   - Ô chọn phiên bản (trang project, New project, Duplicate project): khi có hai bản cùng phiên bản thì thêm tên thư mục, ví dụ `8.4.15 · php84-custom-pecl`. Không trùng thì chỉ hiện `8.4.15`.
   - Pool php-cgi tách theo **id bản**, không theo phiên bản. Hai bản 8.4.15 chạy hai pool riêng, port riêng, bật cùng lúc được.
   - Xdebug vẫn lưu theo dòng (8.4) và dùng chung.

## E. Scan thư mục bin

Scan chạy khi khởi động app, khi mở màn Components và khi bấm Rescan.

- **Có manifest:** chỉ đọc manifest, không chạy exe, và kiểm tra exe chính còn tồn tại.
- **Không có manifest nhưng có exe chính** (php-cgi.exe, node.exe, mysqld.exe, nginx.exe, httpd.exe, redis-server.exe, bun.exe, mailpit.exe, composer.phar): nhận diện phiên bản theo mục F. Nhận diện được thì tự ghi manifest với `source: "hand"` và hiện chip "added by hand", người dùng không phải bấm gì.
- **Exe không chạy được:**
  - Bắt lỗi thiếu DLL và đổi sang tên runtime cần cài: msvcr90 → Visual C++ 2008; msvcr110 → 2012; msvcr120 → 2013; vcruntime140 → 2015–2022. Ghi kèm x86 hoặc x64.
  - Hiện "Can't run: needs VC++ 2012 x86 · Get it". Link mở trang tải của Microsoft. PenDevo không tự cài runtime.
- **Không có exe chính:** hiện "Not recognised", chỉ có nút mở thư mục.
- **Hai thư mục trùng id** (do chép nguyên một thư mục đã có manifest): thư mục ở đúng đường dẫn đã ghi nhận giữ id cũ. Thư mục kia được cấp id mới, `source: "hand"`, và ghi lại manifest của nó.
- **Trùng phiên bản không phải lỗi:** cả hai đều hiện bình thường (xem mục D.5).
- **Thư mục tạm `.tmp-*`** còn sót do cài dở: tự dọn khi khởi động.
- **Chạy lại nhận diện:** chỉ khi bấm Rescan và thư mục có thay đổi (mtime khác, hoặc exe chính đổi kích thước).

## F. Nhận diện phiên bản thư mục chưa có manifest

App thử lần lượt ba cách, cách trước không ra thì chuyển sang cách sau.

**a. Chạy lệnh hỏi phiên bản**
- Chạy ẩn cửa sổ, giới hạn 5 giây, trong Job Object để kill được khi treo. Thư mục làm việc là một thư mục tạm.
- Lấy kết quả từ cả stdout lẫn stderr.

| Component | Lệnh | Cách đọc kết quả |
|---|---|---|
| PHP | `php -n -v` | Lấy version, NTS/TS, toolset (Visual C++ 2022 → vs17), x64/x86 |
| Apache | `httpd -v` | Dòng `Apache/<ver> (Win64\|Win32)` |
| Nginx | `nginx -v` | Ghi ra stderr: `nginx/<ver>` |
| MySQL | `mysqld --version` | Lấy `Ver <ver>` và `Win64`. Nếu chuỗi có `MariaDB` thì báo "Not recognised: MariaDB isn't supported yet" |
| Redis | `redis-server --version` | Lấy `v=<ver>` và `bits=64\|32` |
| Node.js | `node -v`, `node -p process.arch` | |
| Bun | `bun --version` | |
| Mailpit | `mailpit version` | |
| Composer | `<php> composer.phar --version` | `<php>` là bản PHP bất kỳ đã đăng ký. Không có PHP nào thì sang cách c |

**b. Đọc file mà không chạy**
- Kiến trúc lấy từ trường Machine trong PE header: `0x8664` là x64, `0x14c` là x86. Luôn đọc trường này để kiểm tra chéo với kết quả lệnh.
- Phiên bản lấy từ VERSIONINFO (FileVersion/ProductVersion) của: `php8.dll`/`php8ts.dll` (hoặc `php7*.dll`, `php5*.dll`), `httpd.exe`, `node.exe`, `php_xdebug.dll`. Có thể dùng crate `pelite`.
- Dùng cách này khi exe không chạy được (ví dụ thiếu VC++ runtime). Khi đó vẫn hiện đúng phiên bản kèm trạng thái "Can't run".

**c. Đoán từ tên thư mục hoặc tên file**
- Regex theo từng component, ví dụ:
  - `php-(\d+\.\d+\.\d+)-(nts|ts)?-?Win32-(vc\d+|vs\d+)-(x64|x86)`
  - `node-v(\d+\.\d+\.\d+)-win-(x64|x86)`
  - `mysql-(\d+\.\d+\.\d+)-winx64`
  - `nginx-(\d+\.\d+\.\d+)`
  - `php_xdebug-(\d+\.\d+\.\d+)-(\d+\.\d+)-`
- Với Composer: tìm hằng `VERSION` dạng chữ trong `composer.phar`.
- Kết quả từ tên chỉ được dùng khi cách a và b đều không ra. Khi đó ghi `"version_source": "name"` vào manifest.

**Xử lý kết quả**
- **Cả ba cách đều không ra:** hiện dòng "Version unknown" kèm nút mở thư mục. Không cho nhập phiên bản tay và không cho project ghim vào bản này.
- **Cách a ra phiên bản khác tên thư mục:** tin cách a. Hiện ghi chú nhỏ "Folder name says <x>", không đổi tên thư mục.

## G. Install component (3.3, 3.3b)

1. **Dialog:**
   - Tab component bên trái.
   - Ô search phiên bản và công tắc "Show older versions". Khi bật, công tắc liệt kê cả bản trong archives.
   - Danh sách gom theo dòng phiên bản. Bản đã cài hiện chip "Installed" và không chọn được.
2. **Phiên bản đã có trong bin** (kể cả bản chép tay) hiện "Installed" và không chọn được, vì tải lại sẽ trùng tên thư mục. Muốn có bản thứ hai cùng phiên bản thì người dùng tự chép thư mục.
3. **Chân dialog** ghi đường dẫn đích đầy đủ, ví dụ "Goes to bin\php\php-8.5.12-nts-Win32-vs17-x64; no project changes."
4. **Thứ tự cài:**
   1. Tải về và kiểm tra checksum.
   2. Giải nén vào `.tmp-*`.
   3. Chạy thử exe.
   4. Ghi manifest (kèm id mới).
   5. Đổi tên thư mục tạm thành tên thật.
5. **Checksum** (thay cho quy tắc "chỉ SHA-256" trong spec):
   - Dùng SHA-256 khi nguồn có công bố.
   - PHP archives chỉ có `sha1sum.txt`: kiểm tra SHA-1 và hiện hộp vàng "Checksum" giải thích. Sau đó chạy `php -n -v` để xác nhận đúng phiên bản.
6. **Ngoại lệ kiến trúc** (thay cho quy tắc "chỉ x64"):
   - PHP 5.5 và 5.6: mặc định dùng bản x86, ghi chú "recommended for 5.x". Bản x64 vẫn liệt kê nhưng ghi "experimental x64 build".
   - PHP 5.4 trở xuống: chỉ có bản x86.
7. **Bản rất cũ** (PHP < 7.4, Node < 16) hiện hộp vàng "Old build: check before you install" (3.3b):
   - Runtime VC++ cần có, kèm trạng thái đã có hay chưa trên máy và nút "Open Microsoft download page".
   - "Only SHA-1 is published" nếu nguồn chỉ có SHA-1.
   - Các giới hạn đã biết: x86 dùng số nguyên 32-bit, không hỗ trợ file trên 2 GB, không còn bản vá bảo mật. Với Node 10: không có corepack, nên pnpm/yarn phải cài toàn cục.
8. **Tuỳ chọn "Install the CA bundle too"** (mặc định bật) để cURL và HTTPS trong PHP chạy được.

## H. Node cũ và file preload DNS

File preload `pendevo-dns.cjs` phải kiểm tra `dns.promises` có tồn tại không trước khi bọc. Node 10 chỉ có hàm này từ bản 10.6 và vẫn ở dạng thử nghiệm. Luôn nạp preload bằng `--require`, không dùng `--import`.

## I. Domain field and the domain suffix

1. **One suffix for the whole app.** The domain suffix is set only in Settings › Web proxy. Changing it moves every project to the new suffix (the "Change the domain suffix" dialog). There is no per-project suffix.
2. **The Domain field takes only the name**, in New project, Duplicate and the project's General tab. The suffix (`.localhost` or the one set in Settings) is shown beside the field as fixed text and cannot be edited there. A typed suffix is not added twice.
3. **Next.js hot reload on another suffix.** Next.js serves its dev files (`/_next/…`, `/__nextjs…`) only to pages on `localhost` or `*.localhost`. For Node projects whose names use another suffix, the proxy route has an extra `location` for those paths that sends the `.localhost` twin as the `Origin` when the page was opened on one of the project's own names (`http://shop.test` → `http://shop.localhost`). Other origins pass unchanged, so Next.js still blocks other websites. No project file (`next.config`) is changed.
