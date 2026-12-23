# R phase report — proof on real hardware

Status: **closed with one documented deviation** (memory) and two budgets not
yet exercisable (search, click→video). Every number below was measured on the
2019 Android TV box at `192.168.8.242`; nothing here is estimated.

## Why the R phase existed

The plan put the riskiest assumptions first: that a 100% Rust Slint app runs
premium on a 2019 GPU, ships 16 KB aligned, can act as a real launcher (JNI
launch), and can pull real data. All four are now answered with evidence.

## Rung results

| Rung | Gate | Measured | Budget | Verdict |
|---|---|---|---|---|
| R1 | Skeleton APK runs | cold start 324 ms | < 800 ms | pass |
| R1 | Packaging | 16 KB aligned (`zipalign` + ELF LOADs 0x4000) | mandatory | pass |
| R2 | Premium renderer on old GPU | **Skia selected** on the ladder | must initialize | pass |
| R2 | First frame | 580 ms | < 1500 ms | pass |
| R2 | Idle cost | on-demand frames; ~nothing at rest | minimal | pass |
| R3 | Cold start | 225–265 ms | < 800 ms | pass |
| R3 | Frame time p95 | 17.5–17.9 ms (120 real channels) | < 20 ms | pass |
| R3 | Focus key→frame p95 | 6–7 ms | < 100 ms | pass |
| R3 | Scene render | 3–4 ms | — | pass |
| R3 | Real data path | iptv-org index fetched over HTTPS, parsed, row swapped | must work | pass |
| R3 | Memory | PSS 131–140 MB; private dirty ~86–91 MB | < 120 MB (< 80 idle) | **fail — deviation** |
| R4 | JNI query | 2 Leanback apps found on the TV | must work | pass |
| R4 | JNI launch | OK on dock → `com.android.tv.settings/.MainSettings` resumed | must work | pass |
| — | Search | not built yet | < 50 ms | not exercised |
| — | Click→video | no player wired yet | < 2 s | not exercised |

## What was proven

- **Skia initializes on a 2019 GPU.** This was the plan's biggest hardware
  question. The renderer ladder ran top-down and selected Skia.
- **The window is 960×540 logical dp at density 4** on the 4K panel. All design
  work targets 960 dp width; anything laid out for 1920 dp is wrong by 2×.
- **Slint holds the frame budget with headroom**: p95 17.7 ms on the worst-case
  row (120 channels, focus-follow scrolling), even on the software-heavy
  path-free design. Focus latency is an order of magnitude under budget.
- **A NativeActivity Rust app can be a launcher**: query Leanback apps and
  start one, verified by the resumed activity changing.
- **The engine consumes real provider data**: iptv-org M3U over HTTPS, and
  Xtream `player_api.php` JSON in `hightv_core::xtream` (13 tests, 46 total in
  the engine), both mapping into one `Channel` model.

## The deviation: memory

The `< 80 MB idle` line is **not met**. Settled PSS is 131–140 MB with the
network stack loaded (~115 MB before it); private dirty is ~86–91 MB. PSS
fluctuates because clean file pages (`.so`, `.ttf`, `.apk`) change attribution
between runs, so the private-dirty figure is the honest footprint.

This is a renderer baseline cost, not a leak: no images are loaded yet and
idle rendering is on-demand. The planned response is the deferred **R3b**
comparison (femtovg vs Skia on the same real-data screen before considering
Makepad). Until then the deviation stays open and is re-attacked at ship time.

## Decisions carried into D/M

1. Slint 1.19.1 + `backend-android-activity-06`, Skia preferred, femtovg and
   software as documented fallbacks.
2. Design in dp for a 960-wide window; `safe-area-insets` at the root.
3. JNI pattern: capture the VM/Activity in `android_main` before
   `slint::android::init`, keep a global Activity ref, cross the bridge only for
   fat, rare calls. Launch TV apps by resolving the `LEANBACK_LAUNCHER` intent.
4. One `Channel` model for M3U and Xtream; the store/filter/JSON layer is
   source-agnostic.
5. Memory comparisons use PSS/private dirty, never in-app RSS.
6. TLS on Android uses webpki roots via a preconfigured rustls config;
   `rustls-platform-verifier` cannot be initialized in a NativeActivity.

## Open risks

- **Memory** (above) — the only failing number.
- **Xtream client has no real-provider validation yet**; it is tested against
  fixtures and a local mock panel (`cargo run --example xtream_mock`).
- **webpki roots** are compiled in, so CA updates ship with app updates.
- **cargo-apk2 1.6.0** silently ignores flat metadata keys; manifests are
  verified with `aapt2 dump badging`, not assumed.

## Gate method (reused for every later phase)

`cargo test` → `cargo apk2 build` → `zipalign -c -P 16 4` → install → on-device
run → screenshot + OCR → `dumpsys meminfo` + logcat. A gate is a number or a
screenshot, never a feeling.
