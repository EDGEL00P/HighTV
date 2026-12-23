# HighTV — agent instructions

THE STANDARD: every gate is a paid-app gate. Anything basic gets reopened.
Verify library facts against `reference/rust-android-docs/` or live fetches —
never state versions/capabilities from memory. Facts below verified 2026-12-22.

## Project
One APK, 100% Rust, premium Android TV launcher (new TVs + 2019+ boxes).
The old Kotlin app was deleted from disk (no local git history). No fallback app, ever.

## Architecture of record (do not re-litigate without new evidence)
- Slint 1.19.1 UI: `backend-android-activity-06`; renderer ladder at runtime:
  Skia (default on Android, prebuilt binaries) → femtovg → software
  (software has NO rotation/scaling/inner-shadows: focus = glow/border there).
- Directory structure (official Slint practice): `src/` = Rust logic,
  `ui/` = .slint files, `ui/images/` = assets. State in Rust, layout in .slint.
- Player: mpv-engine 0.2.1 (GL attach, or software render → `slint::Image`);
  libmpv compiled with the NDK. The player is the sink for IPTV, YouTube,
  debrid, and radio playback.
- Engine: `hightv_core` (ours; 46 tests) + tantivy 0.27 (unified search) +
  redb 5.0.1 (all persisted state) + reqwest/rustls (pure-Rust TLS only).
- Content sources (all free or free-with-key): rustypipe (YouTube; needs the
  bundled rustypipe-botguard binary + storage_dir; PO tokens mandatory since
  2024-08) · Cinemeta (keyless IMDb catalogs/ratings) + tmdb_client 2.1 (art) +
  StreamX API `api.streamx.qzz.io` (keyless, self-hostable metadata floor
  aggregating Cinemeta+MetaHub+TVmaze+AniList+Wikidata+Wikipedia+RT+MC+JustWatch;
  `rust-app/src/streamx.rs`) · Torrentio (stream sources) · TorBox SDK 9.4 /
  Real-Debrid thin REST · magnet-url 3 · IPTV Nexus / dearbulut/iptv
  (`dearbulut.github.io/iptv`; 31k+ channels, twice-daily health checks,
  merged XMLTV EPG, failover; `best.m3u` default index — `home.rs`) · radio-browser
  (keyless radio) · Online Radios API (`onlineradios.app/api/v1`; 66k+ stations,
  212 countries, CORS, HTTPS-only) + AirwaveDB (GitHub JSON, CC0) —
  `rust-app/src/radio.rs` · iTunes Search (podcasts, keyless) + Podcast Index
  Apple Replacement (`api.podcastindex.org/api/1.0/search`, `/lookup`, keyless)
  — `rust-app/src/podcasts.rs` · Open-Meteo (weather) · ipwho.is (`ipwho.is`;
  HTTPS+COS, replaces HTTP-only ip-api) — `rust-app/src/locate.rs` · whisper-rs
  0.16 (offline voice search; Vulkan flag) · The Subtitle DB
  (`api.thesubtitledb.org/v1`; 15M+ subs, keyless, release-aware matching) +
  MySubs API (`mysubs.org/api/v1`; keyless, 60/min) — `rust-app/src/subtitles.rs`
  · Jolpica F1 / OpenF1 / NHL / MLB (no-key sport-specific fallbacks) —
  `rust-app/src/sports_api.rs` · TheSportsDB (sports; public demo key `123`).
- Packaging: cargo-apk2 1.6.0 (NativeActivity; can compile a Kotlin shim if
  a broadcast receiver ever forces one). 16 KB page alignment is MANDATORY
  (Google Play: 2027-02-01) — NDK r30+ aligns by default (r30 is installed:
  `30.0.16248370`); verify every APK with `zipalign -c -P 16 4` (bare `4`).
- JNI (jni 0.22.5): package launch/query, AudioManager, settings — fat, rare
  calls only. Per-keystroke and per-frame work never crosses the bridge.
- Fonts: Manrope family in `rust-app/ui/fonts/` (OFL), imported inside
  `ui/main.slint` (no `with_bundled_fonts`).

## Verified-fact ledger (check before claiming; update in the same change as code)
See `reference/rust-android-docs/INDEX.md`. Dead crates: libmpv-rs,
libmpv-sir, trakt-rs, `libmpv` (2020), `m3u` (2017). xbuild: git-only
(crates.io release stale). egui/iced dropped as challengers; Makepad is the
sole challenger (R3b).

## Build & verification gate (never skip; never claim unobserved passes)
1. `cargo test` — all crates green.
2. cargo-apk2 build → `zipalign -c -P 16 -4` → `adb connect
   192.168.8.242:5555` → install → on-device gate. The
   `hightv-build-gate` skill encodes the full loop.
3. Perf budgets (2019 box, instrumented in-app p50/p95/p99 frame times):
   cold start < 800 ms · p95 frame < 20 ms · focus latency < 100 ms ·
   search < 50 ms · click→video < 2 s · RSS < 120 MB (< 80 MB idle) ·
   APK < 60 MB.
4. Visual gates: `adb screencap` per screen vs the design spec; zero blank
   flashes; LQIP on every image; every gate is a number or a screenshot.

## Known pitfalls
- Slint Skia prebuilts need NDK r30+ C++ runtime; `FORCE_SKIA_BUILD=1`
  builds from source with older NDKs (slow).
- rustypipe: streams 403 without PO tokens → botguard binary required;
  the cache holds tokens (never share it); OAuth device-code = the
  TV-friendly login (video fetch only; subscriptions need cookie auth).
- Software renderer: no rotation/scaling, no inner shadows — design degrades
  deliberately, never breaks.
- cargo-apk2 1.6.0 silently ignores flat `min_sdk_version`/`target_sdk_version`/
  `permissions` metadata. Use `[package.metadata.android.sdk]` and
  `[[package.metadata.android.uses_permission]]`, then verify with
  `aapt2 dump badging` (a missing INTERNET permission shows up as DNS
  EAI_NODATA at runtime, not as a build error).
- rustls-platform-verifier panics on Android NativeActivity unless initialized
  with a JVM/Context ("Expect rustls-platform-verifier to be initialized").
  Fix: rustls ClientConfig over webpki-roots 1.0.12, passed through reqwest
  0.13.5 `tls_backend_preconfigured`.

## Plan of record
Phase 0 (foundations/instrumentation) → R (prove: R1 skeleton, R2 Skia + 16 KB
check, R3 premium home @ budgets, R3b Makepad challenger, R4 JNI launch, R5
report) → D (design system) → M1-M7 (17 screens; each ships loading/empty/
error/content states, full D-pad reachability, on-device gate) → P (ship:
budgets re-met on the release build, 30-min soak, reboot persistence,
showroom test). One app, adaptive renderer tier per device, self-updating.

## Measured on the 2019 box (R1/R2/R3, 2026-12-22)
- R1: cold start 324 ms (am start -W) · APK ~5 MB compressed, 17 MB .so
  (Slint+Skia static) · 16 KB aligned (zipalign + ELF LOADs 0x4000).
- R2: **Skia selected on the ladder** (premium tier initializes on the old
  GPU — the plan's biggest hardware question answered) · first frame 580 ms
  (budget 1500) · scene render 1.3 ms (static content) · **PSS 115 MB**
  (budget 120; in-app RSS reads 192 because the static .so shares pages —
  use PSS for comparisons) · idle rendering is on-demand: frame periods
  equal the 500 ms overlay repaint — the launcher costs ~nothing at rest.
- R3: premium home on a **960x540 dp window** (density 4 on the 4K TV) ·
  cold start 225-265 ms · first frame 352-552 ms · **p95 frame 17.5-17.9 ms**
  (budget 20) · **focus key->frame p95 6-7 ms** (budget 100) · scene 3-4 ms ·
  APK 7.5 MB pre-reqwest · real data verified on device: reqwest 0.13.5
  fetches the iptv-org index over HTTPS, `hightv_core::m3u` parses it, the
  row swaps 120 channels.
- R3 memory: idle PSS 115 MB pre-network, 131-140 MB with reqwest;
  private dirty ~86-91 MB. **The <80 MB idle target is NOT met on the Skia
  baseline** (clean file pages make PSS fluctuate) -> R3b renders the verdict.
- R4: **JNI launch works** · the app queries 2 Leanback apps on this TV
  (`com.android.tv.settings`, `dev.hightv.tv`) and OK on the dock starts
  Settings (`mResumedActivity` flips to `com.android.tv.settings/.MainSettings`).
  Pattern: capture `vm_as_ptr()`/`activity_as_ptr()` in `android_main`
  *before* `slint::android::init(app)` consumes the handle, keep a global
  Activity ref, then call PackageManager from Rust. `getLaunchIntentForPackage`
  returns null for TV-only apps -> resolve the LEANBACK intent and start its
  ComponentName instead.
- Slint live-memory facts: `drop-shadow-*` allocates offscreen GPU layers
  (+34 MB PSS measured) -> sibling halo rectangles instead; `clip: true` adds
  a full-width GPU layer (~+6 MB) -> hide offscreen tiles by geometry.
- Slint API facts learned: fonts import inside .slint (no with_bundled_fonts);
  no slint::VERSION const; set_rendering_notifier takes a plain
  FnMut(RenderingState, &GraphicsAPI) closure, not a trait.

- D: design system in `ui/components/` (focus halo, tile, hero, top bar,
  hint, loading/empty/error states) over extended tokens (type, spacing, radii,
  semantic colors). The four states are verified on the TV: content (real
  iptv-org), error (404), OK on Retry recovers to content, empty
  ("No channels yet"). The playlist URL is runtime-selectable with
  `am start ... --es index-url <url>` (intent extra over JNI) - sources are
  tested without a rebuild.
- Clock: it showed UTC. Fixed by reading
  `TimeZone.getDefault().getOffset(now)` once at startup over JNI and
  formatting locally. Slint: a component root cannot read `parent`; center
  inside an inner element instead.
- M1: app shell with a `screen` state + the Apps screen (5-column D-pad
  grid, real Leanback apps with PackageManager labels, four states, BACK
  returns home and refocuses the dock). On device: p50 16.6 / p95 17.8 /
  p99 19.4 ms, key p95 7 ms.
- Emulator: only 32-bit x86 TV images are unusable for this app (the Android
  backend depends on `i-slint-renderer-skia` unconditionally, and there is no
  i686 Android prebuilt - 404). A **working** TV emulator exists: image
  `system-images;android-36;android-tv;x86_64`, AVD `hightv-tv36` (fix its
  `image.sysdir.1` to the SDK-relative path if avdmanager writes `Sdk\...`),
  and a `x86_64-linux-android` build. Skia has an x86_64 Android prebuilt.
  Never install to the TV while someone is watching it.
- M2: Live TV screen (channel list + preview pane, scroll, four states, Back)
  and the channel model is now `[ChannelInfo]` (name/group/url) shared by the
  home row and the screen. OK logs the real stream URL until the player lands.
- BACK on Android 13+: predictive back finishes the activity instead of
  delivering the key. Fixed with a hand-owned manifest template
  `android/AndroidManifest.template.xml`, rendered by `build-android.ps1` to
  `target/android/AndroidManifest.xml` (cargo-apk2 `manifest_override`) with
  `@VERSION_CODE@`/`@VERSION_NAME@` from Cargo.toml's package version and
  `enableOnBackInvokedCallback="false"`. With an override, cargo-apk2 does NOT
  inject versionCode/versionName. Formula verified in ndk-build2 1.6.0
  `VersionCode::to_code(1)`: `(1<<24)|(major<<16)|(minor<<8)|patch` ->
  0.1.0 = 16777472 (the old hand-written 16777473 was off by one).
- Player (first cut, verified playing on the x86_64 TV emulator): mpv-engine
  0.2.1 + libmpv extracted from the mpv-android release APKs into
  `rust-app/libs/<abi>/` (arm64-v8a and x86_64, 10 libs each: libmpv + its
  ffmpeg/libc++ deps). cargo-apk2 packs them with `runtime_libs = "libs"`;
  only libmpv is linked, via `build.rs` link-search - cargo-apk2 sets its own
  RUSTFLAGS, which silently cancels .cargo/config.toml rustflags (verified).
  Render path: `attach_sw_render` + `render_sw` RGBA at 960x540 ->
  `slint::Image` (no GL sharing with the UI renderer yet).
- libmpv quirks hit and fixed: embedded libcurl has no CA store (TLS verify
  failed) -> bundle `/system/etc/security/cacerts` into
  `files/cacerts.pem` and set `tls-ca-file`; `ytdl_hook` spawns yt-dlp
  subprocesses -> `ytdl=no`.
- APK with the player: 27.4 MB (x86_64, all native libs), under the 60 MB
  budget. Audio and the GL render path are not verified yet (emulator runs
  `-no-audio`), and click->video on the TV is still unmeasured.
- M3: Search screen (on-screen keyboard, query editing and filtering in Rust,
  results open the player). Verified on the x86_64 emulator: "BBC" -> "No
  matches" (the first 120 channels are all 0.../1...), "HD" -> matching
  channels with their groups. It replaces the dead Movies dock tile.
- Cold start attribution (x86_64 emulator): our Rust startup is 5 ms
  (`android_main` -> window -> renderer -> data). The rest of TotalTime
  (~170 ms) is process spawn + mapping ~70 MB of .so + Skia surface/first
  frame. Stock TV Settings app on the same emulator: 384 ms.
  `[profile.release] lto = "thin", codegen-units = 1` shrinks
  libhightv_app.so 26.2 -> 23.7 MB with no measurable cold-start change
  (154-176 ms vs 166-173, within noise). `libplayer.so` removed: nothing
  needs it.
- Never edit sources while a background build runs: a thin-LTO build compiled
  a half-applied edit set and failed with confusing type errors.
- R3b (x86_64 emulator, idle, 25 s settle): PSS skia 72.6 MB ·
  femtovg 73.2 MB · software 72.3 MB. **The renderer tier is NOT the memory
  differentiator** - the TV's higher PSS is device/resolution baseline, not
  Skia. The renderer is launch-selectable for measurements:
  `am start ... --es renderer femtovg` (skia by default).
- R phase report: `docs/R-PROOF-REPORT.md` (rung table, the memory deviation,
  decisions carried into D/M).
- Kotlin/Gradle deletion (2026-12-22): root `build.gradle.kts`,
  `settings.gradle.kts`, `gradle.properties`, `gradlew*`, `local.properties`,
  `gradle/wrapper/`, `src/main/` (31 `.kt`; its 5 Manrope fonts were duplicates of
  `rust-app/ui/fonts/`), `build/`, `.gradle/`, `.kotlin/` removed; `.gitignore`
  now ignores `target/` and `*.apk`. There is **no local `.git` directory** in
  this workspace, so that deletion has no local history to recover from.
- Stale cleanup (2026-12-22): removed ~12.9 GB of rebuildable `rust-app/target/`
  and `rust/target/` outputs (including the last built APK), research clones and
  extracted APKs, screenshot/check/attachment dumps, and old Gradle/session logs.
  Kept `rust/`, `rust-app/`, `reference/rust-android-docs/`, `docs/R-PROOF-REPORT.md`,
  `AGENTS.md`, `.gitignore`, `.opencode/`.
- Clean-tree Android/Rust-only build (2026-12-22): `JAVA_HOME` must point to a
  real JDK (e.g. `C:\Program Files\Eclipse Adoptium\jdk-21.0.13.10002-hotspot`);
  without it cargo-apk2 picks Oracle's `javapath` shim and fails in
  `compile_java_sources` with `os error 3` (nonexistent `javapath\bin\javac`).
  With `JAVA_HOME` + `ANDROID_NDK_ROOT` set, `cargo apk2 build --target
  aarch64-linux-android --lib --release` succeeds in 3m 24s: APK 25.57 MB,
  `dev.hightv.tv`, `arm64-v8a`, INTERNET permission, ELF LOAD `0x4000`.
  `zipalign -c -P 16 4 <apk>` (bare `4`, not `-4` — build-tools 36/37 reject
  `-4` as an unknown option) passes. Reproducible one-command build:
  `.\build-android.ps1` (auto-selects JDK/NDK, builds arm64 release, checks
  alignment); verified exit 0 with no env vars preset.
- 100% Android/Rust cleanup (2026-12-22): removed dead
  `Java_dev_hightv_launcher_data_RustCore_*` JNI exports + `jni` from
  `hightv-core` (now `rlib`-only); aligned `rust-app` to `jni 0.22.5` (single
  crate, `jni_str!`/`jni_sig!`, `Global`, callback `attach_current_thread`,
  pending-exception clearing); `android_logger 0.15.1` + `log` replace
  `eprintln!` (tag `HighTV`); `[profile.release]` adds `strip = "symbols"` and
  `panic = "abort"`. `libhightv_app.so` 23.7 → 16.94 MB, APK 25.57 → 24.09 MB,
  ELF LOAD `0x4000` + GNU_RELRO compliant. Added root `safe-area-insets`,
  `android:allowBackup="false"`, per-screen `FrameStats` + `note-key()` on all
  5 sub-screens, and page-size-independent `VmRSS`. Build-gate skill updated.
- D-pad correctness + on-emulator verification (2026-12-22): hero and home
  channel tiles now open the player via `open-channel`; `player-return` restores
  the source screen (home/live/guide/search) on BACK; hint bars show
  `OK · Retry` in error states; build marker moved bottom-left above perf.
  x86_64 emulator (`emulator-5554`) run: cold start 208 ms, `HighTV` logcat tag,
  JNI 0.22 `launcher_apps`/`launch` + `android_main` re-entry clean, real
  iptv-org channels loaded, per-screen overlay (`home`/`apps`/`guide`/`player`
  /`live`) and player BACK return verified by screenshot, PSS ~142 MB on the
  emulator. Final arm64 APK 24.09 MB, `zipalign -c -P 16 4` pass, ELF LOAD
  `0x4000` + GNU_RELRO aligned. `cargo test`: 46 (engine) + 6 (app) green.
- Search four states (2026-12-23): `search.slint` now renders loading / error
  (message + focusable Retry; DOWN from the keyboard row lands on Retry, OK
  re-fetches through the home `retry` callback) / content with results gated
  on `channels-state == "content"`. Verified on the x86_64 emulator with a
  slow 10.0.2.2 playlist server: loading text, content prompt, error text +
  Retry pill, Retry focus change (pill border `#FFB35C`), and a second fetch
  attempt logged after OK on Retry. a11y roles on Live/Guide/Search loading
  placeholders. Slint quirk: a bare `Text` or layout inside a conditional
  branch of a non-layout `Rectangle` gets zero size unless given explicit
  width/height or x/y - the loading and error copy was invisible until then.
- Visual reference pass (2026-12-23): the 14 reference designs (app-menu,
  audio, control-center, grid, guide, home, homescreenwidgets, profiles,
  search, settings, sports, sportsguide, weather, youtube) drive the visual
  language: dark cinematic backdrops with soft glow fields (`Backdrop`),
  smoked-glass panels, white text, orange reserved for live/guide emphasis,
  solid white pill focus with dark text for lists/keys, white ring + halo for
  scaled tiles/cards, orange glow + progress + now-line for the guide.
  `tokens.slint` holds glass/pill/backdrop/typography/spacing/radii/motion and
  component sizing (app tile 132x74, 6-column grid); components rewritten:
  `backdrop.slint` (new), `chrome.slint` (`TopBar`, `ClockMark`, `HintBar`),
  `tile.slint` (`Tile`, `MediaCard`, `WidgetCard`), `state.slint`
  (`SkeletonRow`/`EmptyRow`/`ErrorRow`), `media.slint`, `focus.slint`.
  Screens rewritten: home (backdrop, TopBar, "Channels" header, 5 dock tiles,
  TODAY date widget + NOW FOCUSED widget, wide featured gradient artwork
  panel), live (glass pill list + preview pane, LIVE badge, raw URL removed),
  guide (channel chips + shared timeline, orange glow focus block, live
  progress bar, now-line, axis labels), apps (6-column grid, top-row glass
  container), search (eyebrow + large query, 10x4 keyboard, 6-column result
  grid), player (scrim + title). All carry `clock-text` from `ClockMark`.
  Rust: `home::date_text(epoch, utc_offset)` (pure civil-from-days math;
  test `date_formats_weekday_day_month`), `Block.progress` computed in
  `guide::layout` (0.25 asserted for 18:15 live show); `main.slint` gained
  `date-text`, passed to HomeScreen. Verified on the Shield (arm64 release,
  24.11 MB, zipalign `-c -P 16 4` pass): cold start TotalTime 208-278 ms,
  first frame 515-608 ms, renderer skia; screenshots + OCR confirm home
  widgets/dock/featured, live pill list + preview, guide content, search
  keyboard, apps grid; guide D-pad focus moves the orange glow row
  (row0 -> row2). Idle PSS with 400 channels 141 MB (TOTAL PSS dumpsys;
  budget 120 NOT met), PSS 181 MB with the player active.
- Guide fetch hang + real guide data (2026-12-23): the Guide sat in the
  loading skeleton forever because `hightv_core::xmltv::find_ci` lowercased
  the entire remaining 39 MB guide string on every tag lookup (O(n^2) over
  63k programmes). Now a linear ASCII byte scan; regression test
  `large_guide_parses_in_linear_time` (8000 programmes < 2 s; suite 47
  engine tests). On the Shield the 39.4 MB gzipped guide
  (`epg.kanya.io/us/guide.xml.gz`) downloads in 483-523 ms and
  fetch+parse+layout finishes in 876-916 ms -> 25 rows / 125 programmes
  (guide comes from the playlist's `x-tvg-url`; the US guide only matches
  2 of the first 120 iptv-org channels, so the playlist limit is now 400 ->
  e.g. BloombergTV+, Trace Brazuca, AMC, FUEL TV, Anger Management...).
  `lib.rs` logs guide startup/fetch/result timings on tag HighTV.
- Player verified on the Shield (2026-12-23): the software render path now
  shows real broadcast frames (screenshot OCR includes the stream's
  "4K 超高清 贵州卫视" ident); `player.rs` logs "opening" and "first frame
  X ms after open": 2715 ms (cold: engine build + /system CA bundle + mpv
  init + HLS start) and 3279 ms after BACK (close drops the engine; mpv
  terminates; no engine reuse across opens). Click->video budget < 2 s is
  NOT met on the Shield yet; the GL attach path / keeping the engine warm
  is the follow-up.
- Hardcoded sweep + runtime config (2026-12-23): `src/config.rs` resolves
  secrets and overrides from launch intent extras then env vars (tmdb-key,
  debrid-key, settings-package, provider base URLs, youtube cache dir; no
  secrets compiled in) and centralizes limits/timeouts (playlist 400, YouTube
  20, TMDb 10 / 6 artwork, debrid 30 polls / 1000 ms, overlay 500 ms, podcast
  20, radio 30, subtitles 10, sports 20). `home::get_bytes` honors its
  per-request timeout; `home::year_utc` replaces the hardcoded F1 season.
  Signing secrets moved out of Cargo.toml: `build-android.ps1` reads
  `CARGO_APK_RELEASE_KEYSTORE*`/`HIGH_TV_KEYSTORE_PASSWORD` env or the
  gitignored `rust-app/hightv-release.keystore.password`; the script also
  dynamically discovers NDK r30+ and a JDK with `bin\javac.exe`, renders the
  versioned manifest, and points rquickjs-sys bindgen at the NDK's libclang +
  Android sysroot (`LIBCLANG_PATH`, forward-slash `BINDGEN_EXTRA_CLANG_ARGS`)
  because rquickjs-sys 0.9.0 ships no aarch64-linux-android bindings.
  Verified: `.\build-android.ps1` exit 0 -> APK 24.14 MB, `zipalign -c -P 16 4`
  pass, aapt2 badging `dev.hightv.tv` versionCode 16777472/versionName 0.1.0,
  arm64-v8a, INTERNET, apksigner v2/v3 verified; `cargo test` 47 engine + 35
  app green (82 total). UI sweep: dock labels/destinations are a Rust `DockItem` model (no
  Settings row/col magic); featured panel title/caption come from the first
  channel with four-state fallbacks; guide slot width is the Rust-owned
  `guide-slot-width` (no duplicated 210px token); the player software frame
  tracks logical window size (`player_frame_size`, even dims, 960x540
  fallback); remaining raw hexes moved into `tokens.slint` (zero raw colors
  outside tokens). Not installed/verified on a device in this change.
- Provider alternatives (2026-12-23, live-fact-checked via Reddit/GitHub/docs):
  - dearbulut/iptv (IPTV Nexus): 31,000+ channels, streams health-checked
    twice daily, merged XMLTV EPG (270k+ programmes), `best.m3u` default,
    `epg/guide.xml.gz` guide; replaces raw iptv-org index in `home.rs`
    (`INDEX_URL`/`GUIDE_URL`). Unlicense, syncs iptv-org daily.
  - ipwho.is: HTTPS+CORS IP geolocation (city, lat/lon, ASN, timezone),
    1,000/day free, replaces HTTP-only ip-api (`rust-app/src/locate.rs`).
  - StreamX API (`api.streamx.qzz.io`): keyless, self-hostable metadata floor
    aggregating Cinemeta+MetaHub+TVmaze+AniList+Wikidata+Wikipedia+RT+MC+
    JustWatch; IMDb/RT/MC ratings + where-to-watch + artwork in one call
    (`rust-app/src/streamx.rs`). TMDb remains optional keyed upgrade.
  - AirwaveDB (GitHub JSON, CC0) + Online Radios API (66k+ stations,
    212 countries, CORS, 120/min) — `rust-app/src/radio.rs`; AirwaveDB for
    offline-first bundled directory, Online Radios for live browse.
  - Podcast Index Apple Replacement (`/search`, `/lookup`, keyless) —
    `rust-app/src/podcasts.rs`; keyless no-key alternative to iTunes Search
    (~20/min).
  - The Subtitle DB (`api.thesubtitledb.org/v1`, 15M+ subs, keyless,
    release-aware matching) + MySubs API (keyless, 60/min) —
    `rust-app/src/subtitles.rs`; SubDL requires free account key (not impl).
  - Jolpica F1 (no key, 4/s, 500/h) as no-key sport fallback —
    `rust-app/src/sports_api.rs`; TheSportsDB (key `123`, 30/min) stays general
    sports source.
- config.rs: base URLs for StreamX, Podcast Index, Online Radios, ipwho.is,
  Subtitle DB, Jolpica all overridable via `HIGH_TV_<PROVIDER>_BASE_URL` env or
  matching launch extra; no secrets compiled in.
- `cargo test`: 47 engine + 35 app green (82 total; includes 18 provider unit
  tests). Verified clean on the current tree — streamx live-shape tests pass.
- Audit follow-up (2026-12-23): `libc++_shared.so` APK bloat root cause —
  ndk-build2 1.6.0's dependency walk (`readelf.rs` `NEEDED` handling) resolves
  `libc++_shared.so` from the NDK r30 sysroot and overwrites the stripped
  copy from `runtime_libs` (APK stored 9,485,032 B vs source 1,423,696 B;
  x86_64 9,091,400 B). Fix: `strip = "strip"` in `[package.metadata.android]`
  (`rust-app/Cargo.toml`) → `objcopy --strip-debug` → libc++ 1,867,040 B
  stored / 538,116 B compressed; APK 25.87 → 24.14 MB (25,314,416 B).
  Verified: zipalign `-c -P 16 4` pass, apksigner v2+v3, ELF LOAD
  alignment `0x4000` + GNU_RELRO on libhightv_app/libc++/libmpv, aapt2
  badging dev.hightv.tv 0.1.0 (16777472) minSdk 26 targetSdk 36 arm64-v8a.
  Manifest sets `android:usesCleartextTraffic="false"` (targetSdk 36 also
  defaults cleartext to blocked); no separate networkSecurityConfig. `rquickjs-sys`
  is only transitive via rustypipe (no direct use in `rust-app/src`). Budgets:
  idle PSS ~89 MB fresh install on the Shield (under the 120 MB target; the
  earlier ~141 MB was with 400 channels + guide loaded); click→video ~2.7–3.3 s
  on the Shield — NOT meeting the 2 s budget (GL attach / warm engine is the
  follow-up). Cold start 317 ms on the Shield (under the 800 ms target).
- Theme layer + token/palette split (2026-12-23): `ui/palette.slint` holds the
  63 semantic color roles (all `in-out property <color>`, defaults = Cinematic)
  and is the only `.slint` file with raw hex colors; `ui/tokens.slint` is now
  structural-only (217 type/spacing/radii/sizing/layout/motion tokens, zero
  `<color>`, zero hex). Every screen/component imports `Palette`. `main.slint`
  imports `Palette` AND re-exports it (`export { Palette }` next to the import);
  without that export Slint generates no `Palette` type for Rust
  (`AppWindow::global::<Palette>()` needs `slint::ComponentHandle` in scope).
  `src/theme.rs`: `ThemeId {cinematic, oled, high-contrast}`, case-insensitive
  parse + aliases, `palette_roles!` macro generates the Rust `Palette` struct,
  `entries()` and `apply()` (all 63 setters) so role list/setters/defaults
  cannot drift; `resolve(requested, stored)` = explicit launch extra/env >
  saved > Cinematic, unknown names log `theme: unknown theme ...` and keep the
  saved choice; `theme::apply(&ui, id)` runs in `create_ui` right after
  `AppWindow::new()`. `src/prefs.rs`: redb 5.0.1 database `prefs.redb`
  (table `prefs`, key `theme`) in `android::files_dir()`; host builds only
  touch `HIGH_TV_PREFS_DIR`; `begin_read` needs `redb::ReadableDatabase`.
  `config.rs` `theme_request` = `theme` launch extra > `HIGH_TV_THEME`.
  Cinematic keeps every pre-split value except 3 WCAG AA fixes: `on-surface-faint`
  #7E8795→#8E97A6 (worst backdrop top 3.91→4.81:1), `focus-ring-accent` (was
  `outline-focused`) #FF9A3C→#D96A1F (on white pill 2.11→3.48:1),
  `overlay-build` #6E747E→#80868F (on base 4.26→5.46:1). OLED = true-black
  base/backdrops, near-opaque #0E1117F2 panels, brighter text; High Contrast =
  opaque surfaces, flat black backdrops (glow alpha 0), near-white dim/faint
  text, #FFB84D accent, black ring on the white pill. Tests in `theme.rs`:
  parse/aliases, resolve precedence, palette.slint↔Rust parity, no raw hex
  outside `palette.slint`, WCAG ratios (primary/dim ≥7:1, faint ≥4.5:1,
  accent/status/focus ≥3:1, overlays ≥4.5:1 on alpha-composited surfaces and
  all 12 backdrop top/bottom roles) for all 3 presets; `prefs.rs` tests redb
  round-trip, unknown stored name and corrupt file. Research + audit:
  `docs/TOKENS-2026-AUDIT.md` (W3C DTCG Format Module 2025.10, WCAG 2.2 SC
  1.4.3/1.4.11; context7 returned Unauthorized and websearch HTTP 432, so docs
  were fetched directly). Verified: `cargo test` in `rust` 47 passed, in
  `rust-app` 57 passed (9 new); x86_64 release APK 27.5 MB `zipalign -c -P 16
  4` pass; on `emulator-5554` (installed debug build with this code): no
  request → `theme cinematic (explicit=false)`, `--es theme oled` →
  `explicit=true`, cold start no request → `theme oled (explicit=false)`
  (screenshots differ 36/130,351 sampled px), `--es theme high-contrast` →
  pure black corners, `--es theme bogus` → warning + `theme high-contrast
  (explicit=false)`, `--es theme cinematic` then cold start → `cinematic
  (explicit=false)` matching explicit cinematic (149/129,600 px = clock/perf
  overlay), corner pixels equal preset `backdrop-home-top` (#16233B / #0A1119 /
  #000000). arm64 release APK (25,699,670 B, built from the shared tree after
  this change): aapt2 badging dev.hightv.tv 0.1.0 (16777472) minSdk 26
  targetSdk 36 arm64-v8a INTERNET, `zipalign -c -P 16 4` exit 0, apksigner V3
  CN=HighTV, ELF LOAD align 0x4000 on libhightv_app.so / libc++_shared.so /
  libmpv.so. Not done: in-app Settings screen row (theme selection is launch
  extra / env + redb persistence; future row calls `prefs::save_theme`);
  `success`/`warning`/`danger` roles still unused by UI; Shield not installed
  with this change.
- Ship blockers 1-5 (2026-12-23): manifest (`AndroidManifest.template.xml`)
  now carries a 320x180 TV banner (`rust-app/android/res/drawable/tv_banner.png`
  via `resources = "android/res"`), banner on application + NativeActivity,
  `screenOrientation="landscape"`, `<queries>` for MAIN+LEANBACK_LAUNCHER and
  MAIN+LAUNCHER, `<uses-feature>` leanback/touchscreen/faketouch required=false,
  and `usesCleartextTraffic="false"`. Verified in the final arm64 release APK
  (25,699,670 B, SHA-256 `8166BDF40731A33DD478126A0A2939193B0673F6145997EC7870D56C34C3D2CB`,
  `zipalign -c -P 16 4` exit 0, apksigner v2+v3 verified, CN=HighTV):
  aapt2 badging shows `banner='res/drawable/tv_banner.png'` on the app and
  leanback-launchable activity, `uses-feature-not-required` for leanback/
  touchscreen/faketouch, implied `android.hardware.screen.landscape`, and the
  APK contains `res/drawable/tv_banner.png` plus `assets/licenses/GPL-3.0.txt`
  (35,149 B) + `THIRD_PARTY_NOTICES.txt`. Emulator `usesCleartextTraffic=false`
  is a Java-stack policy only: Rust reqwest opens raw sockets and is not bound
  by it, so the real enforcement is the app-layer URL guards below (provider
  base URLs HTTPS-only; `index-url`/`guide-url` http/https only, `file://`
  logs `config: ignoring unsafe URL override (http/https only)` and falls back).
- Config/input hardening (2026-12-23): `config::base_url` accepts HTTPS with a
  non-empty authority (no userinfo/whitespace/?/#) or plain HTTP only for
  loopback/emulator hosts (localhost, 127.0.0.1, ::1, 10.0.2.2);
  `secret_value` (tmdb-key, debrid-key) requires visible ASCII <=256 bytes;
  runtime values trimmed, <=1024, no control chars. `tmdb.rs` percent-encodes
  both the API key and query (`search_url`/`artwork_url`, unit-tested).
  `home.rs` caps downloads: playlist 8 MB, guide download 32 MB, inflated XML
  192 MB, provider JSON 4 MB; `read_bounded` checks Content-Length and streams
  through `.take(limit+1)`; all provider `.json()` calls now use
  `json_limited(MAX_JSON_BYTES)` (debrid, locate, podcasts, radio, sports_api,
  streamx, subtitles, tmdb, weather). Tests: Content-Length reject, chunked/
  no-length cap, under-cap accept, gzip-bomb cap. `cargo test`: 57 app + 47
  engine pass.
- GPLv3 (2026-12-23): `docs/GPL-COMPLIANCE.md` records the decision — keep the
  unmodified mpv-android libraries (libmpv `mpv v0.41.0-1049-g0b7ed670f`,
  FFmpeg `N-126627-g094a2f8a2a` built `--enable-gpl --enable-version3`), do
  not prune FFmpeg in this pass (would need a custom cross-build; libavdevice
  is only 9 KB), ship the GPLv3 text + notice in APK assets, publish upstream
  source/written offer before public distribution, and get legal review on
  dynamic linking before release.
- Runtime gates on x86_64 emulator (debug build, since the preinstalled debug
  APK's signature differs from release; release arm64 not installed on Shield):
  cold start TotalTime 534-666 ms; PSS 95.5 MB fresh idle -> 97.7/97.5 MB over
  a 90 s soak after visiting Live/Apps (0 crash-buffer entries, app still top
  activity); 218.7 MB PSS during playback; home first frame 1292 ms, scene
  4.1-5.0 ms; click->video first frame 11,822 ms on the emulator software path
  (emulator is not representative of the Shield's 2.7-3.3 s). `<queries>`
  verified: Apps screen now lists 5 Leanback entries (HighTV, Live TV, Play
  Games, Play Store, Settings) instead of 2. Observed playback bug:
  `jni: playback update failed: failed to resolve Java class
  'dev/hightv/tv/PlaybackService'` even though the class is in classes.dex
  (native-thread FindClass classloader issue; media-session notification
  update still needs fixing). `dumpsys gfxinfo` reports 0 frames for
  NativeActivity/Slint, so it is not a valid frame gate; use in-app FrameStats.
  Still open/unverified: Shield idle PSS >120 MB, Shield click->video >2 s,
  HDR/audio passthrough not implemented, no ambient mode, no arm64 release
  runtime gate on the Shield in this pass, no 30-min soak.
- AT4K launcher settings (2026-12-22, current): `launcher.rs` persists a
  JSON `LauncherSettings` under the `launcher` redb key (`mini_dock`,
  `app_columns` 6/7, `show_clock`, `show_brand`, `show_widgets`; defaults
  preserve the full layout with mini dock off and six columns; older/corrupt
  JSON falls back). The UI is wired end to end:
  `ui/screens/launcher-settings.slint` has five rows (mini dock, app grid,
  clock, brand, widgets), is launched by the home "Launcher" dock tile, and
  Rust saves each toggle immediately and reapplies the settings to home
  (mini-dock sizing, 6/7-column Apps, top-bar clock/brand, widget row).
  `big_picture` was removed as a dead toggle: no Big Picture screen/behavior
  exists, so it must not be advertised. Tests: `cargo test` 77 app + 47 engine
  pass. arm64 release builds and passes `zipalign -c -P 16 4` (24.75 MB).
  Debug x86_64 APK (`rust-app\target\debug\apk\hightv_app.apk`) built and
  installed on `emulator-5554` (old package had a different signature, so it
  was uninstalled first). Verified on-device: Launcher shows five rows;
  Mini dock Off->On and App grid 6->7 persist after force-stop/relaunch.
  Not verified: Shield/arm64 release runtime or Big Picture. The prior
  runtime baseline predates these edits.
  Historical: an earlier pass left stale launcher UI/references that broke
  Slint builds; those were removed before the current wiring.
  Build note: for x86_64 `cargo apk2`, put the NDK LLVM bin on `PATH` so
  bindgen can resolve `libwinpthread-1.dll`; otherwise LoadLibraryExW fails
  with error 126 on `libclang.dll`. The x86_64 build also needs
  `BINDGEN_EXTRA_CLANG_ARGS` targeting `x86_64-linux-android26`; the
  release script only sets the aarch64 target.
- Live TV organisation slice (2026-12-23): `src/live.rs` (LivePrefs JSON under
  redb key `live`: favourites + capped recents; channel key `tvg-id` >
  URL > name; `filters()` = All, Favorites, Recent then playlist groups by
  size; `visible()` indices; 6 unit tests). `ChannelInfo` gained `favorite`
  (`live.slint`); `live.slint` now has a D-pad zone model (0 chips, 1 list,
  2 preview actions Watch / Add·Remove favorite), filter-empty message
  ("Nothing in this view"), favourite dot, live hints; `main.slint`/`home.slint`
  carry `live-channels`/`live-filters`/`live-filter-index` + `live-filter`/
  `live-favorite` callbacks. `lib.rs` (`LiveData`) owns the master list and
  publishes the filtered rows; `on_open_channel` records recents for every
  entry point; toggles/recents save to redb. Verified on x86_64 release APK
  (26.49 MB, built 07:55:17) on `emulator-5554` with OCR screenshots: All
  list (chips All·Favorites·Recent·General…), Right→actions→Down→OK logs
  `live: id:AndorraTV.ad favorite=true` and flips the action to "Remove
  favorite", Favorites filter shows only Andorra TV, Recent filter shows the
  empty-view message; force-stop + relaunch + Favorites still shows Andorra
  TV (redb persistence). `aapt2 dump xmltree` on that APK shows the MAIN +
  HOME + DEFAULT intent-filter (lines 71-74); selecting HighTV as the system
  HOME app on a TV is not tested. Not verified: opening a channel from Live
  to populate Recent on device (code path matches `on_open_channel`),
  Shield/arm64 run of this slice, and any frame-time gate for the chip
  navigation (only the emulator perf overlay was observed, one sample at
  p95 77 ms after an action sequence).
- Home Watch Next shelf + Favorites dock row (2026-12-23, gate-hardened):
  focus grid is row 0 favorites · row 1 watch-next · row 2 channels · row 3
  dock; `publish_favorite_dock` (lib.rs) derives row 0 from the persisted
  favorite keys (redb, via `publish_live` on load AND on `live-favorite`
  toggle). Gate found and fixed: (1) `while` loop in `clamp-home-focus` —
  Slint has NO while statement (language spec: code blocks hold only
  expression/assignment/let/if/return; verified live at
  docs.slint.dev/reference/language/statements) → unrolled to 3 nested ifs
  (grid is 4 rows); (2) **TopBar inside a conditional branch does NOT
  default to y=0** (observed ~y235): brand+clock rendered displaced behind
  the NOW widget ("ghost clock" through the translucent panel, brand hidden
  under watch tiles) → explicit `y: 0` on the home TopBar instance fixes it;
  (3) favorites/watch rails used viewport `width - featured-pad - 2·space-7`
  (800px) so cards bled under the widget column (x672) — both now use
  `Tokens.layout-channel-viewport` (600) like the channel rail, and the two
  WidgetCards are declared AFTER the rails so bleeding tiles slide under the
  glass; (4) NOW FOCUSED widget is row-aware (`now-focused-value/caption`):
  mirrors favorites/watch/channels focus; (5) EmptyRow gained
  `message`/`hint` props (favorites: "No favorites yet"/"Favorite a channel
  on Live TV"); removed dead `featured-valid()` + clipped "Favorites" title
  (row keeps the FAVORITES eyebrow); stale focus-grid comment fixed;
  (6) HomeScreen gained `init => { root.focus(); }` — Slint's `changed
  screen` never fires for the initial value, so a cold-started home held no
  focus. (7) THE ACTUAL cold-start focus bug: `clamp-home-focus` fired on
  every model/state set WHILE all rows were still loading, found nothing
  actionable (row-actionable false for loading rows) and the old walk-up
  parked focus on the empty favorites row (row 0) — no ring anywhere, NOW
  widget stale "No channel", first keys landing nowhere. Fix: clamp is
  skipped until any row has content/error (`home-has-actionable-row()`),
  then focus jumps to the first actionable row top-down; focus row 2
  (channels) survives loading and the ring + NOW widget are correct at cold
  start with ZERO keys (verified, w0 screenshot). Slint quirk: mixing `&&`
  and `||` in one expression requires parentheses per && group ("Use
  parentheses to disambiguate between && and ||"). Emulator gate (x86_64
  release 26.5 MB, zipalign `-c -P 16 4` pass,
  LOAD 0x4000 + GNU_RELRO on all 10 .so): cold start 434-654 ms, idle PSS
  74.9-95.4 MB (< 120 ✓), D-pad ring + scroll + OK→player + BACK restores
  focus position all verified by screenshot; dock OK→Settings opens and its
  "Android TV settings" JNI launch works; theme picker Cinematic/OLED/HC
  renders. **P0 DEFECT FOUND (emulator, reproduced 4x): NO key input for
  the first ~13-26 s after cold start (variable); earlier keys are silently
  dropped (overlay key counter stays 0), then input works permanently —
  focus ring + traversal fine afterwards. Suspect UI-thread block or input
  pipeline delay at startup; MUST be re-tested on the Shield before any
  ship call.** ALL-SCREENS VERIFIED on the emulator after the fixes (w0-w13
  screenshots): home (cold start, zero keys: ring on channels Andorra, NOW
  widget "Andorra TV (1080p)/General"), live (chips + list + preview pane
  + Watch/Add-to-favorites actions), guide (correct loading skeleton; EPG
  fetch exceeds the 1.8 s shot delay), radio (real global stations with
  locale metadata), movies (keyboard + real movie results), podcasts,
  sports (real NCAA fixtures + day chips), weather (real Brisbane data +
  5-day forecast), subtitles, search, apps (5 leanback entries), settings
  (theme picker), launcher-settings (five toggle rows), dock scroll keeps
  the focused tile visible and BACK restores home with dock focus. Every
  screen's own ClockMark renders top-right (all screens already pass
  explicit x/y — the displaced-TopBar bug was home-only). Favorites E2E
  toggle NOT verified this round — blocked by the input dead window on the
  emulator (toggle + redb persistence were device-verified in the live
  slice); home row 0 content state is unit-covered only. Arm64 release APK
  rebuilt post-fix via `.\build-android.ps1` (24.77 MB, zipalign pass, ELF
  0x4000 + RELRO on all 10 .so, ready at
  rust-app\target\release\apk\hightv_app_arm64.apk); TV install + on-device
  gate remain PENDING (nox_iptv in TV foreground — never install while
  someone is watching).
- Full-feature emulator gate (2026-12-23, x86_64 release APK installed 09:51
  = current source): `cargo test` 47 engine + 77 app green; cold starts 218 /
  226 / 395 / 644 ms; idle PSS 67 MB; first frame 523-768 ms; all 12 dock
  screens verified with real data (live, guide 52ch/390 programmes with
  now-line, radio, movies, podcasts, sports NCAA, weather Brisbane, subtitles,
  search, apps 5 leanback, settings, launcher-settings); player plays real
  CNBC Arabiya video + AAC audio (first frame 12.9 s on emulator software
  path; Shield reference 2.7-3.3 s), BACK restores home focus exactly.
  Favorites E2E verified on emulator: Live actions toggle flips to
  "Remove favorite", list shows the dot, home FAVORITES row updates, and the
  favorite survives force-stop + cold relaunch (redb).
- **P0 input-blackout DISAMBIGUATED (2026-12-23): it is a measurement
  artifact, not dead input.** 12/12 RIGHT keys landed from t≈1 s after cold
  start (overlay key counter 12, key-to-frame p50 4 / p95 6 ms, ring moved
  3 tiles, NOW widget live-updated). The earlier `key 1` readings were DOWN
  keys pressed against the dock bottom: focus cannot move, so the counter
  does not increment. The counter counts focus-changing keys only. Shield
  re-test must use movement-producing keys (RIGHT) for the latency probe.
- **Feature gap found — Watch Next shelf is placeholder (lib.rs ~2338):**
  the home row-1 shelf takes the first 6 playlist channels with SYNTHETIC
  progress `(i * 0.33) % 1.0` (comment says so in-code). Recents are
  collected + persisted in `live.rs` (note_recent, redb, feeds the Live
  Recent filter) but never feed the home shelf; shelf is only published on
  playlist load, so it does not refresh after playback or restart. Fix =
  publish recents-backed shelf + refresh on player-return.
- Artifact warning: `hightv_app_arm64.apk` (09:29) predates the last
  `ui/home.slint` edit (09:45) — STALE for the Shield install. Current
  arm64 artifacts: `hightv_app.apk` (10:00, same size class) or rebuild via
  `.\build-android.ps1` before install.
- Cosmetic notes (not gates): search/subtitles/podcasts keyboards have one
  blank slot in row 4 and the search heading duplicates the empty-query copy;
  guide shows slight text overlap on adjacent short blocks; mini-dock strip
  visuals are rougher than the full dock.
- App reordering + favorites link (2026-12-23): AT4K app reordering (move
  mode) and the favorites-dock→Watch-Next link shipped together. launcher.rs:
  `app_order: Vec<String>` (serde default; the full display order of package
  names once the user first moves an app; empty = PackageManager order),
  `apply_order` (arranged sequence first, rest appended, stale + duplicate
  entries dropped), `record_order`, pure `swap_to` (rejects missing package /
  out-of-bounds / no-op). lib.rs: `apps_cache` (Arc<Mutex<Vec<(package,
  label)>>>) filled by `load_apps(ui, cache, settings)` so a move never
  re-walks PackageManager over JNI; `on_apps_move` swaps, persists
  (record_order + save; a failed save logs and keeps the in-memory order),
  republishes via `publish_apps`; `on_watch_next_lead(name, url)` +
  LiveData.watch_lead with a change-guard; pure `watch_next_items` (lead pins
  slot 0, recents follow, lead skipped in the recents pass, cap 6).
  apps.slint: `move-mode` toggled by Key.Menu — fact-checked in vendored
  i-slint-backend-android-activity-1.19.1 `androidwindowadapter.rs:1014`
  (`Keycode::Menu => Some(Key::Menu)`; MediaPlayPause etc. map to None, so
  media keys are unusable) — arrows swap via `move-target()` (flat index,
  -1 at grid edges), OK/BACK exits, accent ring + white MOVE pill on the
  focused tile, hints "← → ↑ ↓ · Swap  OK · Done" and "MENU · Arrange".
  home.slint: `sync-watch-lead()` fired from `changed focus-row` and
  `changed focus-col` (row 0 + favorites content → lead name/url; else
  clears). Slint quirks learned: element `id:` is rejected ("Unknown property
  id in Text" — this codebase uses zero ids; center with a layout instead),
  and Slint 1.19 `Text` has NO horizontal-align/vertical-align → wrap in
  `HorizontalLayout { alignment: center; }`. Tests: launcher.rs +4;
  `cargo test` 47 engine + 81 app green. Emulator gate (x86_64 debug APK,
  fresh installs): MENU enters move mode (orange ring + MOVE badge + hint
  swap), RIGHT swaps HighTV↔Live TV with focus follow, OK exits, the order
  [Live TV, Play Games, HighTV, Play Store, Settings] survives force-stop +
  cold relaunch (redb); favorites link: recents [Ajman(newest), Andorra] with
  row 1 focus → shelf [Ajman, Andorra], row 0 focus → shelf [Andorra, Ajman]
  (focused favorite pinned slot 0, recents deduped), NOW widget mirrors all
  three rows; debug cold starts 287-490 ms on the emulator.
  **EMULATOR SHARED-WRITE HAZARD: another process on this machine (not this
  session) repeatedly uninstalled/reinstalled dev.hightv.tv on emulator-5554
  mid-gate (installs at 12:02:21 and 12:07:31; adb launches of
  `dev.hightv.tv/.MainActivity`, an activity our manifest does not declare —
  ours is android.app.NativeActivity), killing the app mid-sequence twice.
  Suspect a second agent session or an Android Studio run loop. Before any
  gate run: reinstall, then verify `dumpsys package dev.hightv.tv`
  lastUpdateTime; or use a dedicated emulator instance.** Arm64 release APK
  rebuilt via build-android.ps1 with zipalign -c -P 16 4 pass; Shield install
  + on-device gate still pending (TV in use — one install will gate this
  change set plus the theme/hardening slices still unverified on device).
- Duplication fixes (2026-12-23, second session): `search.slint` +
  `movies.slint` no longer pass the same string as both `placeholder` and
  `prompt-text` (search showed "Type to search channels" twice on screen;
  now the prompt reads "Results appear here as you type"); home watch-next
  EmptyRow gained `message`/`hint` ("Nothing watched yet" / "Watch a channel
  to see it here"); lib.rs: shared `watch_item()` replaces the two copied
  WatchNextItem mappings, favorites rail progress 0 (bar hidden — the
  synthetic 0%/33%/66% fake continue-watching bars are gone), and
  `publish_watch_next` is called from `load_channels` AND `open_channel`
  (shelf refreshes when something is watched). The concurrent session's
  `watch_next_items`/`watch_lead` logic (entry above) supplies the rows on
  top of these call sites; combined tree: `cargo test` 47 engine + 81 app
  green. Verified on the emulator's installed build: home row 1 = the two
  real recents (no channels-row copy, no fake bars), search heading and
  prompt now distinct. r29 trap for ad-hoc x86_64 release builds: picking
  the first NDK directory (r29.0.14206865 is also installed) links against
  r29 libc++ while the packer ships the r30-derived `libc++_shared.so` from
  `runtime_libs` — `dlopen` fails at startup with `cannot locate symbol
  "_ZNSt6__ndk113__hash_memoryEPKvm"` and NativeActivity dies before
  `android_main`. Always filter NDK r30+ (as `build-android.ps1` does).
  Shared-device note: the "second process" in the hazard entry above was
  this session (uninstall at 12:03 to swap debug→release signing killed the
  gate mid-run, mutually). Rule of thumb: one session owns emulator-5554 at
  a time; launch-only checks (no install/uninstall/force-stop) are safe to
  interleave. Current Shield artifact: `rust-app\target\release\apk\
  hightv_app.apk` (12:12, arm64, script-built, zipalign -c -P 16 4 pass).
- Home row-overlap fix (2026-12-23): the "duplicate cards" report was data
  being correct (favorite + recent + first playlist channel are three views
  of Andorra TV) rendered as an undifferentiated stack — a real layout bug
  under it: favorites container 88px vs 97px cards (9px overflow), watch
  shelf y196 + 97px cards ending at 293 while the playlist eyebrow (y268)
  and "Channels" title (y284) rendered UNDER the shelf cards (declared
  earlier in z-order), zero gap between the three rows, focused cards
  (media-focus-scale 1.1) bleeding into the next row, and no eyebrow on the
  watch row at all. Fix: new shelf tokens `shelf-width/height/pitch`
  150/84/162 (AT4K top-shelf cards smaller than content tiles);
  WatchNextCard uses them; layout rhythm re-flowed — FAVORITES eyebrow 68,
  favorites 84-168, KEEP WATCHING eyebrow 176 (new), watch 192-276,
  playlist eyebrow 284, Channels title 298, rail 324 (container height
  stays 112 for the four states), dock 430-496 — every band clears the
  previous one; header offsets rail-y -40/-26 (the old -24/-8 put the title
  under the cards even before this pass); shelf scroll/visibility/content
  width move to shelf-pitch/shelf-width (content width = pitch * n; the old
  pitch + gap formula double-counted the gap); SkeletonRow gains
  `skeleton-width/height` (tile defaults; home shelves pass shelf size so
  the loading band stays in its row). Verified card internals fit 84px
  (text block ends 77px, scrim/progress scale by ratio). Emulator gate
  PASSED (x86_64 debug, fresh install, cold start 382 ms): home renders
  three labeled bands — FAVORITES / KEEP WATCHING (new eyebrow) /
  FROM YOUR PLAYLIST + Channels — every header fully visible, shelf cards
  150x84 clearly smaller than the 172x97 channel tiles, no card overlaps a
  header or the next row, dock clear at 430; the favorites-link lead swap
  still works after the re-layout (row 1 focus → shelf [Ajman, Andorra],
  row 0 focus → [Andorra, Ajman], NOW widget mirrors each row).
  Residual cosmetic: the focused card's ring kisses the eyebrow text above
  it by ~2px (row gap is 8px + ~5px focus bleed; window height allows no
  more separation without dropping a header line). Current Shield artifact:
  `rust-app\target\release\apk\hightv_app.apk` (23.20 MB, arm64, built from
  the post-layout tree, zipalign -c -P 16 4 pass, apksigner verified);
  Shield install + on-device gate still pending (TV in use).

- Slint GL-context-reuse patch PORTED to 1.19.1 (2026-12-23): vendored
  `rust-app/third_party/i-slint-renderer-skia-1.19.1/` (registry copy,
  `.cargo-checksum.json` removed) with RustTV's patch: `ParkedContext`
  thread-local + `from_parked()` in `opengl_surface.rs`; Drop replaces the
  window render target with a 1x1 raster surface, flush_and_submit, then
  parks the GL + Skia context (`make_not_current` → thread-local) instead
  of destroying. skia-safe 0.157 note: `flush_and_submit` now returns a
  Result (`let _ =`). The backend half is ALREADY upstream in 1.19.1
  (`androidwindowadapter.rs:278` calls `renderer.suspend()` on
  TerminateWindow) — only the renderer needed porting. Wired via
  `[patch.crates-io]` in `rust-app/Cargo.toml`. cargo check + test: 47
  engine + 81 app green. Emulator gate (x86_64 release 24.84 MB, zipalign
  `-c -P 16 4` exit 0, fresh install): 20/20 VERIFIED window cycles
  (Settings ↔ HighTV, resumed alternation checked per cycle via
  `dumpsys activity activities | grep topResumedActivity` — Android 36
  has NO mResumedActivity), PSS 73.3 → 74.2 transient → 73.3 MB settled:
  **no per-cycle growth** (unpatched Mali expectation +1.6-1.85 MB/cycle).
  Home renders correctly after cycling; logcat clean. Definitive Mali
  number needs a real TV; the 23.20 MB arm64 Shield artifact (other
  session, post-layout tree) includes this patch.
  Probe traps learned: `am start` of an existing task prints "Activity
  not started, its current task has been brought to the front" +
  LaunchState HOT even when launching FROM background — the warning does
  not mean the launch failed; verify coverage with topResumedActivity,
  never by the warning alone. Shared-target collision: x86_64 and arm64
  builds write the SAME `target/release/apk/hightv_app.apk` — the second
  build fails with aapt "classes.dex already exists in archive"; delete
  `target/release/apk/` before switching ABIs. Also installed this
  session: the official `slint` skill (`.agents/skills/slint`; Snyk
  "critical" = 2 non-malicious operational instructions, user-approved),
  rustfmt 1.11.0 + clippy 0.1.100 components.
- RustTV audit continued → Skia GPU cache limit PORTED (2026-12-23, same
  vendored crate): `gr_context.set_resource_cache_limit(24 MB)` in
  opengl_surface.rs new_with_config right after make_gl (skia-safe 0.157
  `direct_context.rs:212`; the parked context carries the limit on reuse).
  Emulator gate (x86_64 release 24.79 MB, zipalign -c -P 16 4 exit 0,
  fresh install): PSS flat across cold idle 72.5 / rail scroll 72.8 /
  screen visit 72.3 / second screen 72.5 / home settled 73.7 / scrolled
  73.7 MB — no per-screen accumulation; 20/20 window cycles still pass on
  the combined patched build. (Probe caveat: the two "screen" samples were
  whatever the dock D-pad path actually opened — one was Subtitles — but
  multiple screen transitions at flat PSS is the finding.) Renderer
  healthy throughout: scene 3.2-3.5 ms, first frame 547 ms.
- RustTV remaining patches — decisions: #14398 texture-upload NOT needed
  (verified fixed upstream: 1.19.1 cached_image.rs has no Data::new_copy);
  frame-time patch (itemrenderer.rs + lib.rs, their PR #78: skip
  fully-faded elements so no offscreen layer, bounding-box repaint +
  scissor, dirty-region skip after 70%-coverage frames) = CANDIDATE only,
  rendering-semantics risk, needs frame-time A/B on a real TV — our p95
  is in budget so not now; ime-done patch (IME_ACTION_DONE for
  single-line TextInput) N/A — we own our on-screen keyboard; reis patch
  N/A (Linux libei only).
- RustTV RISKS.md intel for us: (1) CONFIRMED on the Google TV emulator —
  stock launcher HOME priority beats ANY third-party `set-home-activity`
  preference; role/preferred changes are ignored. Their answer: opt-in
  Home takeover by DISABLING the stock launcher package, with verify,
  auto-rollback and one-command restore — adopt this design when we ship
  HOME takeover (ours is still untested). (2) Many low-cost TVs are
  32-bit userspace (their risk H/M) — the armv7 Skia recipe stays
  relevant. (3) `am start -W` timings may be unreliable for HOME
  activities on Google TV builds (their open question) — if HighTV
  becomes HOME, re-validate the cold-start gate methodology. (4) adb
  shell sits in `input`/`uhid` groups: any adb peer can inject
  remote-identical key events.
- Third_party cleanup (2026-12-23): removed the unused vendored
  `i-slint-backend-android-activity-1.19.1` copy (its fix is upstream in
  1.19.1; it was never wired); `rust-app/third_party/` now holds only the
  patched renderer crate plus a README.md documenting both patches with
  line numbers, gate numbers, why each RustTV patch was/wasn't vendored,
  and the removal condition (Slint ships #14397 → delete dir + [patch]
  section → re-run the 20-cycle probe). cargo check green after the
  deletion (21.6s). Note: the concurrent session's arm64 build (in flight
  12:36) deletes/recreates target/release/apk — x86_64 artifacts there are
  ephemeral; gate evidence lives in the ledger, not the file.
- Visual polish pass #1-#5 (2026-12-23): (1) player error state is now the
  on-language glass card (channel eyebrow, heading, message, RetryPill) with
  OK · Retry — Rust keeps `LAST_STREAM` (static Mutex<Option<(name, url)>>)
  in `open_player_stream` and `on_player_retry` re-opens it; verified live:
  OK on the error card re-opened the stream (key counter + "active 1",
  player re-init), state returns to the error card for the dead emulator
  stream. (2) home favorites/keep-watching empty/loading/error rows cap at
  the 600px viewport (were full-width strips running under the widget
  column). (3) dock icons: new `components/dock-icon.slint` draws all 12
  dock destinations (live/guide/radio/movies/podcasts/sports/weather/
  subtitles/search/apps/settings/launcher-settings + generic "app") from
  plain rects and bordered circles — no assets, no Paths, no transforms,
  so Skia/femtovg/software render identically; `Tile` gained an `icon`
  property (icon above label, label now `vertical-alignment: center` —
  the old HorizontalLayout stretched Text full-height, which drew labels at
  the tile top). (4) live preview pane shows the channel monogram (first
  character, computed in Rust as `ChannelInfo.initial`, large faint
  watermark) instead of an empty artwork gradient. (5) shelf cards use
  `shelf-focus-scale: 1.06` (was media 1.1) so the focused ring clears the
  eyebrow above. Slint facts learned (1.19.1, verified in
  i-slint-compiler builtin_elements.rs): elements have NO rotation /
  rotation-angle / Rotate element — `rotation-angle` survives only as a
  deprecated alias on Image, and the generic mechanism is the builtin
  `Transform` element (`transform-rotation`, `transform-origin` Point);
  bare ints are not lengths (write `6px`); `VerticalAlignment` enum is not
  nameable in .slint (layout alignment takes bare keywords, Text takes
  horizontal-alignment/vertical-alignment); conditional-branch children of
  a plain Rectangle that are explicitly sized CENTER in the parent (x and
  y) — the siblings of the known TopBar y-quirk; set explicit x: 0.
  Emulator gate (x86_64 debug, fresh install + `install -r` re-verify,
  cold starts 363-828 ms): dock icons legible on all tiers of the grid;
  monogram renders on the live preview; player error card verified with
  OK · Retry working; empty rows left-aligned (x: 0) and capped before the
  widget column; pill collision fixed (RetryPill bottom-anchored
  parent.height - height - space-4; the first cut used retry-button-y 92px
  and overlapped the message). `cargo test` green (68 app — count moved by
  the concurrent session's consolidation; all 8 launcher tests incl. the
  4 new order tests pass; engine 47 untouched). Residual cosmetic: dock
  icon for focused Live TV draws bright via on-surface — consistent.

- P0-P3 remediation (2026-12-23, this session; commits 9a378b7, fd063e8,
  8617ad7): **wire-or-cut landed** — deleted youtube.rs/tmdb.rs/torrent.rs/
  debrid.rs, the radio AirwaveDB path, and sports standings + the
  Jolpica/OpenF1/NHL/MLB fallback variants; cut 10 orphaned callback
  handlers (youtube/tmdb/magnet/debrid/locate search+retry — no screen ever
  invoked them), 20 properties + 30 callbacks from main.slint, 12 dead
  consts (MLS/NHL/TMDB/debrid/Airwave base URLs, TMDB_ARTWORK_LIMIT,
  search limits), RuntimeConfig secret plumbing (secret_value deleted —
  tmdb-key/debrid-key extras no longer exist), and deps rustypipe +
  magnet-url + rquickjs-sys from Cargo.toml. **ZERO dead-code warnings on
  x86_64 release** (verified on two builds); `cargo test` 68 app + 47
  engine. streamx MetaDetail pruned to the fields the UI reads. The removed
  providers stay recoverable at commit 9a378b7^ (YouTube returns when the
  botguard binary is bundled — it never was, so playback could never work;
  build-android.ps1's rquickjs bindgen workarounds are now dead weight).
  Stale comments fixed (lib.rs "demo playlist" header, tantivy "later
  rung"). Ledger correction: the ship-blockers line "HDR/audio passthrough
  not implemented" was STALE — `audio-spdif` (ac3,eac3,dts,dts-hd,truehd)
  is set in player.rs and AAC playback + session verified on the emulator;
  what remains unverified is BITSTREAM passthrough on real SPDIF/HDMI
  hardware. **A5 PlaybackService VERIFIED FIXED on the emulator**: FGS
  allowed, `MediaSessionStack: addSession dev.hightv.tv/HighTV`,
  `PlaybackState PLAYING(3)`, Now Playing metadata live; the old
  "failed to resolve Java class" is gone (the app_class Activity-loader
  path works). **A6 player seek/volume SHIPPED + device-verified**:
  LEFT/RIGHT ±10 s, UP/DOWN volume ±5, OSD cleared by a Rust one-shot
  timer (PLAYER_OSD_MS 1600); logcat `player: seek 10s` / `player: volume
  95%` from real D-pad keys on two builds. **P1c: warm-engine reuse was
  MEASURED WORSE and reverted** (reopen first frame 23,285 ms vs 11,721 ms
  cold / 10,642 ms drop baseline — the surviving playloop serializes the
  old HLS teardown with the new load). The gate then exposed a REAL bug:
  close() dropped mpv ON THE UI THREAD — BACK during live playback blocked
  input 5.2 s = ANR (InputDispatcher "not responding", 12:40:50; the
  Shield's ledgered 3.3 s BACK latency was this same bug under budget).
  FIX (8617ad7): `take()` clears the slot synchronously, the engine drops
  on a worker thread; regression: BACK→reopen accepted 1.15 s later, no
  ANR, PSS 119 MB. P3: `Palette.danger` adopted on the ErrorRow heading
  (first status-role consumer; success/warning stay reserved rather than
  forced onto non-warning surfaces). P0 Shield gate STILL PENDING (TV in
  use): rebuild the arm64 artifact from this tree (smaller — rustypipe
  tree gone), install, RIGHT-key input probe per the disambiguation,
  favorites E2E, idle PSS, BACK-latency spot check, 30-min soak.

## Rules
1. One phase at a time; scope changes update this file in the same change.
2. Unknowns get measured, never guessed. "Feels fine" is not a gate.
3. Every screen ships all four states; every action reachable by remote only.
4. New facts → this ledger, in the same change.
5. a11y roles on every custom component; `@tr()` from day one;
   `safe-area-insets` honored at the root window; fixed-width formatting for
   numeric readouts (Slint 1.19 `Text` has no `font-feature-settings`, so
   OpenType tabular numerals cannot be enabled directly).
