# HighTV doc cache — verified 2026-12-22

Sources fetched live during planning. Read these before claiming library
state; never state versions from memory (AGENTS.md rule).

## UI framework (Slint 1.19.1)
- `slint-main.html` — docs index
- `slint-android.html` — Android backend: android_main pattern, packaging
  tools, NDK r30+ for Skia prebuilts, adb workflow
- `slint-backends.html` — renderer matrix: Skia/femtovg/software/vello,
  software renderer limits (no rotation/scaling/inner-shadows)
- `slint-animation.html` — animate keyword, easing curves
- `slint-focus.html` — focus()/forward-focus, has-focus
- `slint-best-practices.html` — a11y roles, src/ui/ split, @tr() discipline
- `slint-mobile-general.html` — safe-area-insets, keyboard handling
- `slint-fonts.html` — custom fonts: `import "font.ttf";` in .slint (NO
  with_bundled_fonts in 1.19 — that API does not exist)
- `slint-crate.html` (docs.rs) — Rust API: BorrowedOpenGLTexture, models
- `eframe.html` — egui challenger (dropped; Makepad is the sole challenger)

## Player (mpv-engine 0.2.1)
- `mpv-engine.html` — full API: GL + software render, PlaybackEvents,
  observe, GL render options; export backend NOT on Android

## Android glue
- `android-activity.html` — 0.6.2: NativeActivity = only zero-Java path;
  GameActivity 4.4.0 for IME; android_on_create; JNI guidance
- `jni-crate.html` — jni 0.22 Rust API
- `game-activity.html` — developer.android.com GameActivity guide

## Packaging
- `cargo-apk2.json` — 1.6.0 (Dec 11, 2026): builds/signs/installs APK,
  can compile Java/Kotlin into the APK
- `cargo-apk.json`, `cargo-ndk.json` — alternatives (ndk+Gradle = Play path)
- `xbuild.json` — crates.io release STALE; git-only if ever used

## Content crates (crates.io JSON)
- `rustypipe.json` — 0.11.4; PO tokens via rustypipe-botguard binary;
  OAuth device-code or cookie auth; cache storage
- `rustypipe-readme.md` — the details: botguard, auth, cache, reports
- `torbox.json` — official TorBox Rust SDK 9.4 (Dec 14, 2026)
- `tmdb.json` — tmdb_client 2.1.0 (Dec 10, 2026), OpenAPI-generated
- `magnet-url.json` — 3.0.0 magnet parsing
- `redb.json` — 5.0.1 embedded DB (Dec 2, 2026)
- `image.json` — 0.25.10 (306M downloads)
- `winit.json`, `egui.json` — context

## Live services (verified Dec 22, 2026)
- `cinemeta-manifest.json` — Stremio's keyless IMDb metadata: catalogs,
  search, meta by IMDb id, episode calendars
- `torrentio-manifest.json` — debrid-aware stream sources, provider list
- `libmpv.json` — DEAD crate (2020); mpv-engine is the replacement

## AOSP / Soong Rust (verified 2026-12-23, build/soong @ main)
- `platform/manifest` branch `android-latest-release` exists; commit 4d72de2f
  (2026-11-24) points it at `android17-qpr2-release` (trunk-stable model).
- `rust/config/global.go:30` — `DefaultEdition = "2021"` (2024 exists upstream
  but is NOT the Soong default).
- `rust/config/lints.go` — lint/clippy sets: default-by-location, `android`
  (strictest, platform code), `vendor` (relaxed), `none`; 3p crates get
  `--cap-lints allow`.
- `rust/compiler.go` — `ld_flags` (146) → `-C linker-args`/LinkFlags (482),
  `-Wl,-l/-Wl,-L` rejected (463); `android_vndk` cfg set (402); **no
  `android_dylib` cfg found anywhere in build/soong/rust main** (docs claim
  is stale). `Prefer_rlib` (219) = rustlibs→rlib on device.
- `rust/builder.go:374` — `SOONG_RUSTC_INCREMENTAL` env → `-C incremental=`,
  output not bit-identical (docs warning correct).
- `rust/library.go` — rust_library builds rlib+dylib variants; stem must be
  `lib<crate_name>` (901-915). `rust_library_dylib/_rlib`, host variants, and
  `rust_ffi_static` module types registered (37-47).
- Old docs URLs 404 ("android-rust-modules" page gone from
  source.android.com/docs/setup/general/); docs-source repo
  `platform/docs/source.android.com` frozen at 2021-07 — current site is
  generated elsewhere; new canonical URL not located (websearch HTTP 432).
- HighTV relevance: none — we build with cargo-apk2, not Soong.

## RustTV (prior art, verified 2026-12-23 — github.com/damienmiheev/rusttv)
- Rust+Slint launcher + ADB optimizer CLI/MCP; v0.4.0, MIT OR Apache-2.0,
  created 2026-10-23, 15 stars; hybrid Kotlin+Gradle shell (not NativeActivity);
  one device tested (Philips 65OLED818/12, Mali, Android 14). No media/player.
- **Slint #14397 OPEN** (verified today): Android backend creates a new EGL
  context + Skia DirectContext per InitWindow, ignores TerminateWindow ->
  ~1.6-1.85 MB driver leak PER leave/return cycle on Mali (measured: +18.5 MB
  native heap / 10 cycles). NOT fixed in 1.19.1. Our window cycles (dock ->
  Settings/YouTube -> back) hit the same code path. RustTV fix =
  park/reuse GL context thread-locally + suspend() surface on
  TerminateWindow (`third_party/slint-gl-context-reuse.patch`, 1.18.1-based).
  **PORTED to our tree 2026-12-23** (rust-app/third_party, only the renderer
  — the backend half is upstream in 1.19.1); emulator gate: 20/20 verified
  window cycles, PSS flat (73.3 -> 73.3 MB). See AGENTS.md ledger.
- **Slint #14398 CLOSED 2026-10-26** (extra Data::new_copy per image in
  i-slint-renderer-skia cached_image.rs) — **verified FIXED in our 1.19.1
  vendored copy: no new_copy in cached_image.rs; texture-upload patch not
  needed.** Other RustTV patches: frame-time (skip fully-faded elements →
  no offscreen layer; bounding-box repaint) = candidate, needs device A/B;
  ime-done (IME_ACTION_DONE) N/A for us (own keyboard); reis N/A (Linux).
- RustTV RISKS.md: Google TV emulator CONFIRMED ignores third-party
  `set-home-activity` HOME preference — their HOME takeover disables the
  stock launcher package with verify + auto-rollback + one-command
  restore (adopt when we ship HOME takeover); many low-cost TVs are
  32-bit userspace (armv7 recipe matters); `am start -W` may be
  unreliable for HOME activities on Google TV; adb shell can inject
  remote-identical key events (input/uhid groups).
- **Slint GPU resource cache defaults to 256 MB**; RustTV patched a 24 MB
  `set_resource_cache_limit`: screen-visit growth 4.5-6 MB -> 0.5 MB,
  end PSS 101 -> 86 MB, frame drops <0.1% with and without (A/B/A/B,
  p99 = 1 vsync). **PORTED to our tree 2026-12-23** (same vendored crate,
  new_with_config); emulator gate: PSS flat 72.3-73.7 MB across cold
  idle, scrolling and multiple screen visits; 20/20 window cycles still
  pass. See AGENTS.md ledger.
- External frame gate that works where gfxinfo fails (corroborates our
  "gfxinfo 0 frames" fact): `dumpsys SurfaceFlinger --latency` present times
  (their per-frame drop analysis, 127 frames/read).
- `profileable android:shell="true"` in measurement builds enables Perfetto
  heapprofd -> per-driver attribution (they pinned 1.6 MB/cycle to
  libGLES_mali). Our instrumentation upgrade path for the PSS gap.
- armv7: rust-skia publishes NO armv7 Android prebuilt; their CI builds it
  (FORCE_SKIA_BUILD=1, NDK r30, `SKIA_GN_ARGS extra_cflags_c/cc` versioned
  `--target=armv7a-linux-androideabi26` to beat unversioned-target header
  rejection; BINDGEN_EXTRA_CLANG_ARGS_<triple> dashed names). Recipe if we
  ever ship armeabi-v7a for 2019 boxes.
- Their choices validate ours: pin Slint exactly; own D-pad focus in Rust
  (Slint has no spatial nav); Kotlin only for what forces it (updates via
  REQUEST_INSTALL_PACKAGES, WRITE_SECURE_SETTINGS, AccessibilityService
  pointer, exported content provider). Caution: Google TV firmware updates
  reportedly broke Projectivy's launcher override (scope unverified) — test
  HOME takeover across reboots/updates before shipping it.

## Known dead (do not use)
libmpv-rs, libmpv-sir (404), trakt-rs (Mar 2024), `libmpv` (2020),
`m3u` (2017), xbuild crates.io release.
