# RustZone performance checks

## Run the checks

From the repository root on Linux, use a desktop session and Python 3 for the benchmark.

```sh
cargo test --locked
cargo clippy --locked -- -D warnings
bin/benchmark --runs 4
bin/benchmark --onboarding --runs 4
```

Each benchmark invocation creates a private temporary profile with no cookie, automatic updates disabled and an offline institution. The default fixture has 40 courses across two years, 32 active courses and 800 announcements. Each run opens the app for four seconds and then exits. The first run starts with empty XDG caches, including any driver caches stored there. Further runs share the temporary cache. The operating system can still have the executable and libraries in its page cache.

For profiling an ordinary development launch, use `RUSTZONE_STARTUP_TIMING=1 cargo run`. The clock starts inside Rust, after process loading. The first UI marker measures view construction before presentation. The remaining markers include the cache batches. For a real account, keep the year, viewport, scale, and cache contents consistent between runs. Avoid sharing session data or UI trees containing personal information.

The CLI flags `--benchmark-frames` and `--scroll-check` request redraws at Rune's display cadence. The latter also scrolls the current dashboard, course or reader. The benchmark tracks intervals between view builds and observes the actual scroll offset. A compositor can combine several builds into one presentation. These intervals cannot establish presented FPS or idle CPU usage.

## Local results

Four Linux x86_64 release launches per scenario produced the following measurements. Peak resident memory comes from the process high-water mark in procfs. It includes the renderer and excludes separate GPU allocations.

| Scenario | First UI, empty XDG cache (ms) | First UI, warm runs (ms) | Peak RSS, empty XDG cache (MiB) | Peak RSS, warm runs (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Dashboard with scrolling | 158.41 | 32.98, 32.48, 33.32 | 211.9 | 152.1, 153.8, 153.2 |
| Onboarding | 151.85 | 32.54, 32.80, 32.96 | 226.9 | 148.9, 148.4, 148.5 |

The dashboard moved 1,020.8 logical pixels in each run. Warm p95 view-build intervals ranged from 5.06 to 5.10 ms. These are fixture measurements on one desktop. There is no comparable pre-change timing or RSS baseline.

| Artifact | Reference bytes | Current bytes |
| --- | ---: | ---: |
| Linux release executable | 91,815,200 | 83,192,368 |
| Combined ELF .eh_frame and .gcc_except_table | 6,126,300 | 3,265,972 |
| Android classes.dex | 5,955,788 | 146,812 |

The reference executable was in the workspace before editing. Its source revision is unknown. The ELF section sizes come from `readelf -WS`. The executable size difference includes all build and code changes. The Android comparison uses D8 and R8 on the same Kotlin input JAR with minimum API 26. The comparison D8 invocation warned about newer Kotlin metadata. The R8 packaging run succeeded. DEX sizes exclude the native library and ZIP compression.

All 170 Linux tests passed. Ten development scenes produced valid UI trees. The 400-row test at 412 and 1280 logical pixels wide reported 8–44 mounted rows per list across files, activity, announcements, grades and deadlines. On the same PNG, Rune's ordinary loader produced 150 × 150 pixels while the scaled path produced 32 × 32. These dimensions measure decoded pixels. They cannot establish a specific reduction in process memory across real courses.

The startup queue test uses 20 courses with four active courses and one older pin. It enqueues zero per-course jobs when every entry is fresh and 25 on explicit refresh. Enrollment, authentication, pagination and calendar requests are separate. These figures count jobs in a deterministic test. Actual HTTP traffic varies with the server response.

## Runtime and packaging choices

- Startup refreshes visible courses including pins. Changing years or opening archived courses fetches more data. Explicit refresh bypasses startup metadata freshness. Successfully parsed files use modification time as the last successful cache update. The windows are 10 minutes for news and deadlines, 30 minutes for grades, one hour for content, and one day for banners.
- Content, news, grades and banners support conditional GET when the server supplies an ETag. A complete empty deadline result can clear deleted items. Incomplete results leave the disk snapshot untouched. Calendar requests share a multi-course query with pagination and fall back to individual queries when ownership is ambiguous.
- Assignment history can carry files and Turnitin reports absent from the submissions API. It still runs, concurrently with independent requests. Concurrent mutations share a session-bound CSRF token for up to one minute. Authentication failures invalidate that token without replaying submissions.
- The raster cache reserves 24 MiB on Android and 64 MiB elsewhere, including estimated mip levels. The inspector displays two thumbnails at a time and supports previous and next navigation. Full previews target 64 MiB on Android and 192 MiB elsewhere. Visible pages take priority, so these are soft CPU pixel budgets. GPU memory, in-flight work and decoder scratch space are additional.
- Each desktop PDF worker uses an independent 32 MiB MuPDF store. Closing the reader cancels work and releases the store on worker exit. The pinned upstream MuPDF revision exposes independent contexts and fetches its native sources as Git submodules. A clean dependency download is larger than with the previous crates.io package.
- Deckcraft and Wordcraft use matching upstream dependency branches from November 29 instead of the December 1 pins. Their shared craft-libs revision is `9949e08d`. This removes duplicate craft crates and trades away some later upstream changes, including presentation font and shape fixes. Document tests cover sample files. They cannot establish fidelity for every Office document. Unrelated crates still use multiple versions of dependencies including harfrust and png.
- The release profile aborts on panic. Desktop builds use an rlib. The Android packaging script explicitly requests a cdylib. R8 preserves Rune and RustZone JNI classes. CI publishes separate arm64-v8a and x86_64 packages. A universal build is still available. Direct loading can increase APK size while reducing installed storage. Rune's GPU prewarm function currently performs work only on macOS.
- macOS packaging enables hardened runtime for a supplied signing identity. Setting `APPLE_NOTARY_PROFILE` opts into submission and stapling with the named Keychain profile. Windows uses a job object for the login browser. Fallback cleanup checks complete browser profile arguments using native process information.

## Verification limits

The arm64 debug APK passed signing and 16 KiB ZIP alignment verification. Its uncompressed native library had 0x4000 alignment on every LOAD segment. Android x86_64 passed a Rust library check. The platform, authentication and theme modules passed isolated macOS arm64 and Windows x86_64 GNU Rust checks with stubs for the rest of the app.

Full Windows and macOS builds, notarization, Android runtime behavior and live Brightspace were unavailable for verification. Further device checks would cover presentation timing, request counts, peak and retained memory after large-document navigation, Android memory pressure, macOS Keychain access and Windows browser cleanup and notification delivery.

## LearningZone network measurements, 14 December 2026

These measurements used an authenticated Linux development build, an isolated cache and one 883,281-byte PowerPoint. The transfer timer ran from the first request through the atomic rename. A SHA-256 check after each run matched the original file. Warm runs reused one client and still fetched the entire file over the network.

| Check | Result |
| --- | --- |
| First transfer after warm-up on a new client | 2.57 s |
| Five warm transfers | 2.05, 2.06, 2.19, 2.25, 2.63 s (2.19 s median) |
| Earlier eight-connection build, separate session | 4.38 s median |
| Original single-connection build | 14.30 s median |
| Deadline rows available, five refreshes | 393 ms median (374–394 ms) |
| Submission details complete, same refreshes (overlapped) | 1.25 s median (682 ms best) |
| Repeat deadline refresh with cached lists | 439 ms |
| Cached deck through rendering four slides at 900 px | 66 ms |

The deck preview measurement excludes display presentation. The deadline test used 26 rows and cleared the submission list cache between samples. The two transfer builds were tested at different times. Network conditions varied, so the comparison is indicative.

### Checking a transfer

Run `RUSTZONE_DOWNLOAD_DEBUG=1 cargo run` and open an uncached document. The terminal reports header latency, range count and the number of duplicate requests sent for slow ranges. Validate downloaded bytes separately from timing. Opening a prefetched revision may produce no network request.

Course cards request metadata after 220 ms of hover or focus. Course navigation can fetch up to two eligible documents in the background, each at most 8 MiB. A foreground transfer cancels speculative work. Cancellation cannot recover bytes already in transit. The background transfer uses four workers at most and skips servers without verifiable ranges.
