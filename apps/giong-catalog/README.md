# Gióng Catalog · App pilot Tre 0.1

Ứng dụng công khai để tìm mô-đun Gióng theo tên, nhóm hoặc mô tả, đọc hướng dẫn chọn mô-đun và đi tới tài liệu tích hợp. Dữ liệu ban đầu là tám mô-đun từ repo Gióng, lưu trong PostgreSQL. App sử dụng cấu trúc của starter PostgreSQL và chỉ cần CLI `tre` khi chạy. Main CTA, tìm kiếm và deployment notes dùng HTML gốc. Checklist bổ sung ở trang chi tiết chạy bằng Tre resumability.

## Phạm vi pilot

- `/` hiển thị catalog và hỗ trợ tìm kiếm bằng GET `?q=…`. `/modules/:slug` trả chi tiết hoặc status `404`.
- Dữ liệu công khai, app chỉ đọc lúc phục vụ traffic. Thay đổi nội dung đi qua migration của app. Dùng một DB riêng cho app và cấp role chỉ đọc bảng catalog cho tiến trình `tre serve`. Việc tạo bảng/seed đi qua role migration.
- App build bằng TSX, CSS cục bộ và public CLI. Phép đo chạy trên artifact tạo từ một bản sao thư mục app riêng, không dựa vào native binary hoặc data fixture khác.

## Chạy độc lập

Đặt `TRE_DATABASE_URL` tới PostgreSQL dành cho app. Từ thư mục này trên Linux có CLI `tre` 0.1.0:

```sh
tre migrate --file migrations/001_catalog.sql
tre check src/routes
tre build src/routes dist
GIONG_DRIVER=epoll TRE_REQUIRE_DATABASE=1 TRE_WORKERS=1 TRE_DB_POOL_PER_WORKER=2 \
  tre serve dist 127.0.0.1:8080
```

Mở `http://127.0.0.1:8080/`. Probe `/_tre/health` và `/_tre/ready`. Tài liệu Tre có hướng dẫn [đóng gói OCI từ app ngoài workspace](../../starters/postgres/README.md) và [vận hành release](../../docs/INSTALL.md).

Sau khi migration hoàn tất, khởi động candidate với role PostgreSQL chỉ đọc và chạy `bash preflight.sh <candidate-url>` trước khi chuyển traffic. Dùng URL đi thẳng tới candidate để kiểm tra readiness, danh sách, tìm kiếm và chi tiết. Nếu bước này fail, giữ traffic ở phiên bản hiện hành. CI đóng gói chạy cùng probe trước và sau migration trong database thử nghiệm.

## SLO pilot v1

[slo.json](slo.json) là ngưỡng pass/fail được chốt trước khi đo. Tải server là 200 GET/s trong 30 giây, với tỷ lệ 50% danh sách, 25% tìm kiếm và 25% chi tiết. Một worker Gióng, pool tối đa hai kết nối PostgreSQL theo cấu hình. Đo từ thời điểm request được lên lịch đến lúc đọc hết HTML, có tính thời gian đợi phát tải. Phạm vi CPU và RSS chỉ tính tiến trình Tre.

| Hạng mục | Ngưỡng pass |
|---|---:|
| Tốc độ đạt được | ≥ 196 GET/s, đủ 6.000 lượt thử |
| Tỷ lệ lỗi | ≤ 0,1% |
| Độ trễ server | p95 ≤ 30 ms, p99 ≤ 75 ms |
| CPU app | ≤ 600 µs/GET |
| Peak RSS app | ≤ 64 MiB |
| Transfer một lần mở trang | ≤ 32 KiB tổng, ≤ 14 KiB JavaScript |
| Mobile cold listing | p95 FCP ≤ 1.000 ms |
| Mobile cold CTA → FCP trang đích | p95 ≤ 1.200 ms |

Browser dùng 20 Chromium context lạnh trên mỗi driver, CPU throttle 4×, viewport 390×844, CDP latency 150 ms và download 200.000 B/s. Gate hành vi gồm CTA với keyboard và khi script còn bị giữ, tìm kiếm khi tắt JS, input được escape, 404 và tương tác checklist. Đây là ngân sách để vào pilot trong lab. Chốt release cần đo qua proxy trên hạ tầng thực, theo dõi field metrics, thử DB hồi phục và chạy soak.

Từ root repo Tre trên Linux, cài dependency Playwright của `bench/fixtures/qwik-city`, đặt `TRE_DATABASE_URL` tới DB thử nghiệm và chạy:

```sh
TRE_BENCH_DRIVER=epoll bash bench/pilot-catalog.sh
TRE_BENCH_DRIVER=io_uring bash bench/pilot-catalog.sh
```

Linux connector chạy bài này khi chọn `giong-first`. Script fail nếu vượt một ngưỡng hoặc gặp lỗi hành vi. Chạy gate SLO trên profile hạ tầng đã chốt để so timing giữa các release.

[Kết quả kiểm chứng SLO và số liệu](../../bench/results/pilot-catalog-2026-11-20.md)

## Bước 2 · Chạy qua reverse proxy

Từ root repo Tre, dùng cùng database và Chromium thử nghiệm:

```sh
TRE_BENCH_DRIVER=epoll bash bench/pilot-staging.sh
```

Runner dựng reverse proxy HTTP trên loopback, hai phiên bản của cùng app và một origin riêng để thử mất kết nối PostgreSQL. Hai phiên bản dùng chung thư mục chứa asset theo generation. Proxy đổi origin qua Unix socket trong thư mục tạm. TCP bridge chỉ cắt kết nối của origin thử lỗi. Runner giữ nguyên `slo.json`, chạy 200 GET/s liên tục trong 300 giây và ghi lỗi cùng p95/p99 theo route. Có thể dùng `TRE_PILOT_SOAK_SECONDS` để chạy bài ngắn khi debug. Linux connector chạy gate này khi chọn `giong-first` với `epoll`.

`TRE_PROFILE_ROUTES=1` bật profile cho GET động trên `tre serve`. Runner lấy mẫu profile riêng rồi tắt profiling ở origin dùng để đo SLO. Log JSON chứa route pattern, cờ có query, status và CPU/wall theo công đoạn. Thời gian `postgres` gộp chờ pool, kết nối và round-trip SQL. `pool_waiting_before` là số waiter quan sát trước query. CPU đo trên thread của Tre và cộng theo lần poll, nên thời gian chờ I/O xuất hiện ở wall time. `loader_outside_postgres` gồm QuickJS, JSON và phần host bridge ngoài thao tác DB, còn `compression_path` ước lượng phần nén và xử lý quanh handler.

Git checkout, PostgreSQL và proxy đều chạy trong môi trường kiểm chứng cục bộ. Release trên hạ tầng pilot cần xác nhận lại SLO qua TLS/proxy thực tế và dùng chiến lược giữ asset tương ứng.

[Kết quả bước 2](../../bench/results/pilot-staging-2026-11-20.md)

## Gate release candidate

```sh
bash bench/connector/run-linux.sh pilot-release epoll
```

Runner dựng candidate từ app hiện tại và dựng một biến thể app để mô phỏng generation trước. Hai origin có `dist` chỉ đọc riêng. Reverse proxy HTTPS phục vụ HTML theo origin hiện hành, còn asset của cả hai bản được nạp vào kho chỉ đọc độc lập. Bài kiểm thử xác nhận mỗi origin tự trả `404` cho kernel của bản kia. Chromium giữ request JS qua hai lần chuyển bản khi vẫn có đọc nền, rồi kiểm tra hành vi và handler của từng generation. Chứng chỉ loopback dùng một lần, được cấp riêng cho client kiểm chứng.

Gate kiểm tra PostgreSQL mất kết nối nhanh và tình huống giữ socket nhưng ngừng trả dữ liệu ở 200 GET/s. Báo cáo tách giai đoạn ổn định, đang lỗi và phục hồi. Soak giữ nguyên SLO v1 và ghi p95, p99, lỗi, RSS cùng CPU ước lượng theo cửa sổ 30 giây. Profile vẫn lấy mẫu riêng và chi tiết thêm các phần QuickJS call/microtask, chuyển đổi dữ liệu ở Rust và dựng props AOT.

PR CI (`all epoll`) chạy gate hành vi qua TLS và bỏ phần đo timing của SLO trên runner chia sẻ. Workflow `pilot_performance` chạy gate đầy đủ trên runner Linux có nhãn `tre-pilot-perf`. Sau khi gate đầy đủ pass, thư mục `<run>/epoll-rc` chứa binary đã chạy, `dist`, migration, SLO và manifest checksum. `BUILD_INFO` ghi HEAD và trạng thái worktree để biết chính xác phạm vi của bằng chứng. Archive này tương ứng với kiến trúc và môi trường build đã ghi trong báo cáo.

## Đóng gói và kiểm tra replica

Workflow `Package Tre Linux candidate` build CLI trên AMD64 và ARM64 từ checkout sạch. Mỗi job kiểm tra checksum và revision Tre/Gióng của gói CLI, rồi dùng binary đã giải nén để build và chạy Catalog với PostgreSQL reader. Artifact `catalog/` chứa gói ứng dụng, checksum và checksum gói CLI nguồn trong `BUILD_INFO`. Giữ cùng archive khi chuyển sang staging.

Trên Linux verification runner với database dùng riêng cho thử nghiệm:

```sh
bash bench/connector/run-linux.sh pilot-capacity epoll
```

Bài đo khởi chạy hai tiến trình từ cùng archive đã kiểm checksum và chia đều tổng ngân sách kết nối của SLO v1. Proxy HTTPS phân phối tới cả hai tiến trình. Tải tăng từ 200 GET/s qua từng bậc 10 giây đến bậc đầu vượt SLO hoặc ca cao nhất đã định. Sau đó runner gửi `SIGKILL` cho một replica ở 200 GET/s, báo lỗi trong giây chuyển tiếp, rồi kiểm tra replica còn lại trong 5 giây. Có thể điều chỉnh bậc tải bằng `TRE_PILOT_CAPACITY_RATES` và độ dài mỗi bậc bằng `TRE_PILOT_CAPACITY_SECONDS`. Số liệu loopback dùng để chọn bậc tải cho staging đích.
