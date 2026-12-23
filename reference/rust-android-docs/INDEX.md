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

## Known dead (do not use)
libmpv-rs, libmpv-sir (404), trakt-rs (Mar 2024), `libmpv` (2020),
`m3u` (2017), xbuild crates.io release.
