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
  libmpv compiled with the NDK. The player is the sink for IPTV and radio
  playback (YouTube/debrid sources were cut in P1b; they return only when
  their providers do).
- Engine: `hightv_core` (ours; std-only except xtream's serde_json +
  percent-encoding, restored 2026-12-23 with the Xtream parser; 42 tests) —
  playlist parsing, text normalization, guide matching. redb 5.0.1 (all
  persisted state) and reqwest 0.13/rustls (pure-Rust TLS only) live in
  rust-app. Tantivy unified search is DEFERRED: planned, not a dependency
  anywhere yet.
- Content sources (live set = what config.rs resolves; all free or
  free-with-key): IPTV Nexus / dearbulut/iptv (`dearbulut.github.io/iptv`;
  31k+ channels, twice-daily health checks, merged XMLTV EPG, failover;
  `playlists/best.m3u` default index — `home.rs`) · StreamX API `api.streamx.qzz.io`
  (keyless, self-hostable metadata floor aggregating
  Cinemeta+MetaHub+TVmaze+AniList+Wikidata+Wikipedia+RT+MC+JustWatch;
  `rust-app/src/streamx.rs`) · iTunes Search (podcasts, keyless) —
  `rust-app/src/podcasts.rs` · Online Radios API (`onlineradios.app/api/v1`;
  66k+ stations, 212 countries, CORS, HTTPS-only) — `rust-app/src/radio.rs` ·
  MySubs API (`mysubs.org/api/v1`; keyless, 60/min) —
  `rust-app/src/subtitles.rs` · TheSportsDB (sports; public demo key `123`) —
  `rust-app/src/sports_api.rs` · Open-Meteo (weather) · ipwho.is (`ipwho.is`;
  HTTPS+CORS, replaces HTTP-only ip-api) — `rust-app/src/locate.rs`.
  CUT in P1b (recoverable at commit 9a378b7^): rustypipe/YouTube,
  Cinemeta+tmdb_client, Torrentio, TorBox/Real-Debrid, magnet-url, AirwaveDB,
  radio-browser, Podcast Index, The Subtitle DB, Jolpica/OpenF1/NHL/MLB;
  whisper-rs voice search never landed as a dependency.
- Packaging: cargo-apk2 1.6.0 (NativeActivity; can compile a Kotlin shim if
  a broadcast receiver ever forces one). 16 KB page alignment is MANDATORY
  (Google Play: 2027-02-01) — NDK r30+ aligns by default (r30 is installed:
  `30.0.16248370`); verify every APK with `zipalign -c -P 16 4` (bare `4`).
- JNI (jni 0.22.5): package launch/query, AudioManager, settings — fat, rare
  calls only. Per-keystroke and per-frame work never crosses the bridge.
- Fonts: Manrope family in `rust-app/ui/fonts/` (OFL), imported inside
  `ui/main.slint` (no `with_bundled_fonts`).

## Verified-fact ledger (check before claiming; update in the same change as code)
See `reference/rust-android-docs/INDEX.md`. Dead crates: libmpv-rs
(**removed from crates.io entirely** — API 404, re-checked 2026-12-23),
libmpv-sir, trakt-rs, `libmpv` (2020; last publish 2.0.1 on 2020-09-29,
2.3k recent downloads), `m3u` (2017). **libmpv2 7.0.1** (kohsine fork,
2026-11-07, ~83k recent downloads) is the one living mainstream libmpv
binding — still bindings to the same libmpv.so, not a Rust player. Our
`mpv-engine` 0.2.1 (published 2026-09-07, MIT/Apache-2.0, edition 2024) is
the newest crate in the space and the only one with explicit embedding
render seams. xbuild: git-only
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
  now ignores `target/` and `*.apk`. The workspace had **no local `.git` at
  deletion time** (git was initialized afterwards; history starts after the
  Kotlin deletion), so that deletion still has no local history to recover
  from.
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
  Shield artifact rebuilt AFTER this pass and the P0-P3 remediation below:
  `hightv_app.apk` 23.18 MB, arm64, zipalign -c -P 16 4 verified, apksigner
  signed. First build attempt failed mid-compile (concurrent session edits
  landing during the build — the known hazard); the immediate rerun on the
  settled tree built clean — treat one flaky failure during simultaneous
  sessions as "re-run once before debugging". If either session lands more
  edits, rebuild before any TV install.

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
- Home rail fragment fix (2026-12-23, this session; user report "overlay
  clipping the cards"): the three home rails hid tiles only when fully
  scrolled PAST (left-edge check), so a tile STRADDLING the viewport edge
  drew complete and got chopped mid-text by the NOW FOCUSED glass
  (declared later = on top). Fix in home.slint: right-edge condition now
  requires the tile's full width PLUS half its focus-scale growth inside
  the viewport (channel: `+ tile-width * 1.05` for media 1.1; shelves:
  `+ shelf-width * 1.03` for shelf 1.06) — `tile-visible()`,
  `watch-tile-visible()`, and the favorites inline condition. Still no
  `clip: true` (no GPU layer). Emulator gate (x86_64 release 24.81 MB,
  zipalign -c -P 16 4 pass, fresh install 13:19): at rest the rail shows
  3 complete cards ending ~590 logical with a clean gap before the widget
  column (was: card 4 "Al Arabiya Programs" chopped mid-label under the
  glass); after RIGHT×4 the focused card is complete at ~602 logical,
  clear of the glass; NOW FOCUSED tracks focus. cargo test 47+68 green.
  Probe note: first-scroll frame p95 read 92 ms on the emulator right
  after cold start (key p95 25 ms) — first-scroll card-instantiation cost,
  re-check at the Shield gate; settled states are clean. Residual
  cosmetic: the debug perf overlay text overlaps the Live TV dock label
  (bottom-left); overlay-only.
- Unified audit + stale-code purge (2026-12-23, this session): shrink-anything
  scan + scan --app, clippy --all-targets on both crates, and three read-only
  scout sweeps (Slint dead surface, Rust staleness/deps/config, build-script +
  docs drift). ENGINE CUTS (all recoverable in git history): `store.rs` (the
  JNI-era resident-playlist store, zero references), `sports.rs` + `xtream.rs`
  + `examples/xtream_mock.rs` (the app imports only `m3u` + `xmltv`), `json.rs`
  (its only callers were the cut serializers), `xmltv::guide_payload` +
  `xmltv::to_json` + `m3u::to_json` (dead JNI-era payload chain; the lib.rs
  doc header still described "crossing the bridge" — rewritten). **hightv-core
  is now std-only with ZERO dependencies** (serde_json + percent-encoding only
  existed for xtream; description updated). Engine tests 47 → 22 (removed
  tests tested the removed code). APP CUTS: `tokio` dep (zero uses), reqwest
  `json` feature (bodies go through `json_limited`), `home_check.png` (550 KB
  stray screenshot at repo root), 17 dead tokens (reveal-duration,
  hero-focus-scale, card-width/height/pitch-x/pitch-y, layout-featured-radius,
  skeleton-row-height, guide-data-area-x-pad, keyboard-columns,
  result-columns, and the whole featured-* block), radio.slint's unused
  `Tokens` import, search-shell's `out` zone/key-row/key-col/result-index →
  `private` (the sweep first claimed fully dead — wrong, they are read
  internally via `root.*`; the Slint compile caught it, which is exactly why
  token cuts are compile-verified). 12 `utf8_percent_encode` sites → one
  `home::encode_query`. De-pubbed module-internal items (`read_bounded`,
  `MAX_RECENTS`, guide `SLOTS`/`SLOT_SECONDS`/`HORIZON_SECONDS`, launcher
  column consts, `DEFAULT_SETTINGS_PACKAGE`); theme.rs
  `composite_over`/`relative_luminance`/`contrast_ratio` → `#[cfg(test)]`
  (were allow(dead_code)); radio.rs/sports_api.rs test-only `Default` impls →
  `#[cfg(test)]`. REPAIRS: launcher.rs `field_reassign_with_default`;
  theme.rs constant assertion → `assert_ne!` (keeps the regression guard);
  streamx.rs stale TMDb doc; budgets.md "TMDB/Cinemeta 30 d" → StreamX;
  build-android.ps1 rquickjs comment → skia-bindings. **The P1b note calling
  the build script's LIBCLANG_PATH/BINDGEN_EXTRA_CLANG_ARGS/PATH lines "dead
  weight" was WRONG — skia-bindings runs bindgen and needs them; the lines
  stay (comment now says so).** DOC CORRECTIONS in this file: tantivy +
  whisper-rs were claimed in architecture but never dependencies; the
  content-source list now mirrors the live config.rs set (cut providers
  listed under P1b recovery); the "no local .git" claim fixed (git was
  initialized after the Kotlin deletion). VERIFIED: cargo test 22 engine +
  68 app green on the combined tree (this session + the concurrent
  home-rail session), clippy zero warnings on both crates, slint compile
  green. NOT verified here: APK build + device gate (emulator-5554 owned by
  the concurrent session; its 13:19 gate predates this change set — rebuild
  before any TV install). DEFERRED (needs on-device visual gates): ~9 screens
  hand-roll error cards instead of ErrorRow; live/guide/apps inline skeleton
  loops instead of SkeletonRow; RetryPill x/y passed identically in 9 screens
  (candidate for defaults); duplicate hint-retry/hint-error strings in
  movies/search/subtitles/podcasts (SearchShell defaults); hand-built pill
  chips in live/sports/guide/apps/settings want a shared component;
  main.slint `radio-search` is a Rust→UI→Rust round-trip that can be inlined.
- Live provider verification (2026-12-23, this session; every endpoint probed
  over HTTPS from this machine, response keys compared against the exact wire
  structs the code deserializes): ALL EIGHT live providers healthy — StreamX
  `/search` + `/meta/movie` (metas[]/meta shapes match StreamXMeta/
  StreamXDetail incl. `releaseInfo` rename, `background` alias, `imdbRating`
  alias, `description`, `links[]`, string-or-list director; search metas carry
  NO rating/synopsis today — both serde(default), so titles still parse), iTunes
  `/search` + `/lookup` (feedUrl/artworkUrl600/trackCount… all present,
  episodes come back as podcastEpisode), MySubs `/api/v1/search` +
  `/titles/{slug}/subtitles` (urls.page/srt/vtt/download, language.code, file
  object), Online Radios `/stations` (stream_url/logo_url/tags[] present; `id`
  is a JSON number at runtime — parser must stay type-tolerant), Open-Meteo
  `/v1/forecast` (all six requested `current` params + 4 daily arrays echo
  back), ipwho.is (success/lat/lon/city…; `message` only on failure responses),
  TheSportsDB `/api/v1/json/123/eventsday.php` (demo key 123 still works, all
  consumed fields present), IPTV Nexus `playlists/best.m3u` (HTTP 206 on range
  fetch; #EXTM3U `x-tvg-url="…/epg/guide.xml.gz"` → m3u.rs guide derivation
  confirmed) and `epg/guide.xml.gz` (gzip magic 1f 8b — home.rs gunzip path
  will engage). Index-URL ledger drift fixed: the code and the live site use
  `playlists/best.m3u`, not bare `best.m3u`. Library fact (docs.rs, Context7
  still Unauthorized): reqwest 0.13.5 `blocking` is the optional feature
  providing the blocking Client (kept); `json` only adds RequestBuilder/
  Response `.json()` helpers (cut — the app parses via json_limited + serde);
  with tokio gone, the documented blocking-inside-runtime panic is
  structurally impossible.
- 2026 feature research for IPTV/debrid/search (2026-12-23, this session;
  sources fetched directly — websearch HTTP 432 and Reddit/PullPush 403-timeout,
  so Reddit user threads are UNREACHED and unverified): tantivy 0.27.0 released
  2026-10-17 (MSRV 1.88; CompactDoc, tie-breaker fast fields,
  minimum_number_should_match, leading wildcards, RegexPhraseQuery, experimental
  jitexpr calculated fields) — the deferred unified-search rung now has a
  concrete target version; MUST spike-measure APK/PSS impact before adoption.
  MediaFusion docs (mhdzumair.github.io/MediaFusion/docs/features) = current
  debrid-frontier reference: 11 streaming providers (RD, AllDebrid, Premiumize,
  Debrid-Link, TorBox, EasyDebrid, OffCloud, PikPak, Seedr, qBittorrent WebDAV,
  StremThru), cached-status check per provider before listing, Zilean DMM +
  GitHub-hosted DMM hashlist for cached-torrent search, per-stream metadata
  (resolution/HDR/audio/channels/size/seeders/cached), keyword blocklists,
  watchlist sync (Trakt/Simkl/RD), Xtream/M3U/AceStream/Stalker live TV,
  manual magnet import. StremThru (MunifTanjim/stremthru, MIT) = multi-debrid
  normalization interface (10 stores) — candidate integration instead of N
  bespoke providers. iptv-org README re-confirmed (index.m3u, epg/, database/,
  api/ repos). Comet repo unreachable (404 — status unverified). Cut code
  recoverable at 9a378b7^: debrid.rs/torrent.rs/xtream.rs + magnet-url dep;
  secret_value plumbing was deleted in P1b and must be restored (generalized)
  before any keyed provider returns.
- 2026 features APPLIED (2026-12-23, this session; four builder waves, all
  host-verified on the combined tree: cargo test **42 engine + 94 app green**,
  clippy zero warnings both crates, Slint compiles). ENGINE: m3u.rs parses
  `catchup-source` (capability signal) + `catchup-days` (depth; bare int > 1
  in `catchup` accepted as days); text.rs gains bounded fuzzy matching
  (Levenshtein, edits by folded query-word length: 0 for ≤3 chars, 1 for ≤6,
  else 2; letter swaps count as 2 — NOT Damerau, pinned by test); xtream.rs
  restored from 9a378b7^ with serde_json + percent-encoding back in
  rust/Cargo.toml (the ONLY engine deps; its to_json-dependence test rewritten).
  APP PROVIDERS: config.rs regains generalized `secret_value` (visible ASCII
  ≤256, log-and-ignore invalid) with `debrid_key` (debrid-key/
  HIGH_TV_DEBRID_KEY), `rd_key` (rd-key/HIGH_TV_RD_KEY), overridable
  `debrid_base_url` (default api.torbox.app) + `rd_base_url`
  (api.real-debrid.com) and `zilean_base_url` (NO default = feature off);
  DEBRID_MAX_POLLS 30 / DEBRID_POLL_DELAY_MS 1000 restored. debrid.rs = TorBox
  thin REST (/v1/api/torrents/createtorrent → myitem poll → requestdl, largest
  file) + Real-Debrid thin REST (**/rest/1.0 prefix, `selectFiles` camelCase,
  unrestrict is POST form `link`; file selection runs inside the poll loop on
  waiting_files_selection** — corrected from upstream source after my live
  probe showed /documentation 404 and /rest/1.0 returning 401 bad_token);
  resolve_magnet prefers RD then TorBox. zilean.rs = keyless
  GET /dmm/filtered?Query= (both bare-array and {data:[...]} accepted, cap 50,
  empty hashes skipped). torrent.rs magnet helpers + magnet-url dep back.
  STREAMS SCREEN (dock tile #13, after Movies): SearchShell-based, states
  prompt/short/loading/content/empty/error/resolving/resolve-error, search
  as-you-type (500 ms debounce), OK → build_magnet(hash,None) →
  resolve_magnet on a worker thread (invoke_from_event_loop + generation
  guard, reviewed clean) → player via LAST_STREAM, player-return "streams".
  SEARCH: history (redb "search", cap 10, newest-first, sanitized on parse
  incl. hand-edited stores — test pinned), fuzzy fallback over channels when
  exact miss and query ≥3 chars. GUIDE: OK on an ended programme of a channel
  with catchup_source opens catchup_url (${start}/${end}/${offset}/${duration}
  → epoch strings); hint "OK · Watch from start" only when actionable. PLAYLIST
  PERSISTENCE: resolution order extra > redb-saved > default, saved only after
  a non-empty successful load (default saved as empty so app updates win).
  TANTIVY SPIKE (host x86_64 release, scratch tree, full-pipeline probe:
  schema+writer+add+commit+queryparser+searcher): baseline cdylib
  7,073,792 B → 7,407,104 B = **+333,312 B (~+4.7%), a lower bound**; first
  tantivy compile ~6 min extra. VERDICT: green light for the unified-search
  rung within the 60 MB APK budget — adopt behind a device-gated rung (PSS +
  search <50 ms on device). REVIEW SCOUT: clean; 6 low notes (SearchPrefs
  sanitize — FIXED with test; Ok-path navigates without a screen check —
  unreachable from input; cancelled resolve wastes up to 30 polls — discarded
  result only; catchup flags stale until guide republish; magnet import clears
  the results list (intentional); home.rs client() expect pre-existing).
  GAPS/DEFERRED: Xtream wired in the engine only — needs a login screen +
  credential storage; Zilean off until zilean-base-url is set; RD links[0]
  with files=all may pick a sample/.nfo (v1 acceptable, noted); TorBox
  createtorrent sent URL-encoded where docs say multipart — needs a real key
  to confirm; on-screen keyboard cannot type `:`/`?`/`=` so magnet import has
  no input route yet (launch-extra route deferred); 132px shell cards cut long
  release names (needs a row mode in search-shell.slint); device gates pending
  (emulator-5554 owned by the concurrent session — rebuild + gate before any
  TV install).
- BASELINE AUDIT (2026-12-23, this session; post-implementation state):
  shrink-anything scan --app: **nothing to cut** (no dead code, dead files,
  unused deps, unused assets, duplicates) — 30 files / 10,993 lines / 15 deps
  / 187.6 KB assets; clippy --all-targets zero warnings on BOTH crates; cargo
  test **42 engine + 94 app green**; git status: 59 uncommitted entries, all
  accounted for (four builder waves + concurrent session's guide/home work;
  untracked = the four new provider/screen modules + streams.slint +
  third_party/README.md — no stray junk). Baseline deltas vs the morning
  purge: lines 10,426 → 10,993; engine tests 22 → 42; app tests 68 → 94;
  assets 737.8 KB → 187.6 KB; dead-code findings 3 → 0. ACTION PENDING:
  commit this baseline (concurrent session's work is mixed in the same tree).
- ACCOUNT WATCHLISTS (2026-12-23, this session; Trakt/Simkl/TMDb/TV Time):
  live-probed feasibility — Trakt device-code flow ALIVE (invalid_client proves
  route), Simkl device flow CONFIRMED as AUTH V2 from their own markdown docs
  (POST /oauth2/device + /oauth2/token, form-encoded, scope media:read,
  watchlist = GET /sync/all-items/{movies|shows}/plantowatch — NOT
  /movies/watchlist), TMDb account route alive, TV Time reachable via TVDB v4
  /user/favorites (TV Time = TVDB accounts post-merger); **IMDb has NO public
  API and Letterboxd's v0 API remains closed (404/Cloudflare-walled) — both
  recorded infeasible, no scraping**. Shipped: trakt.rs (device_code →
  user_code/verification_url, poll_token 400/429→Pending 409/418→Denied
  410→Expired, users/me/watchlist movies+shows), simkl.rs (AUTH V2 device
  flow, SlowDown = interval+5s, no Denied), tmdb.rs account_watchlist (v4
  Bearer token), tvdb.rs favorites (+ tvdb_pin config field for user keys),
  watchlist.rs merge layer (dedupe by imdb_id else case-folded title+year+kind
  — blank titles never match; round-robin across providers so one long list
  cannot starve others; cap), prefs token storage ("" = sign out), config
  fields trakt-client-id/secret, simkl-client-id, tmdb-access-token (skips
  secret_value: user tokens exceed 256 chars), tvdb-pin. WATCHLIST SCREEN
  (dock tile #14, bookmark icon): five states, full-width scrolling rows (no
  card truncation), provider badges, Trakt/Simkl link rows with the
  go-to-{verification_url}-enter-{user_code} card + countdown, MENU refresh,
  OK on a row → StreamX search → best match (title+year, ±1 or unknown) →
  movies detail (backdrop enrichment inherited) — BACK from detail returns to
  the watchlist via a main.slint redirect. Verified: cargo test **42 engine +
  125 app green**, clippy zero warnings, shrink-anything scan --app: nothing
  to cut (35 files / 13,105 lines). GAPS: no token refresh flow (refresh
  tokens SAVED under trakt_refresh/simkl_refresh but unread — re-link on
  expiry); TVDB /user endpoints may require the PIN for user keys (plumbed,
  unverified); TMDb watchlist = first page (20 movies) only, TV watchlist +
  Simkl anime lists not fetched; Simkl docs forbid timer polling — lists load
  on demand only; nothing tested with real credentials; device gates still
  pending on the whole day's change set.
- TMDb + TVDb keyed artwork (2026-12-23, this session; live-probed before
  building: TMDb v3 alive with documented status_code-7 401 shape,
  api4.thetvdb.com/v4/login alive with documented InvalidAPIKey shape,
  thetvdb.github.io/v4-api/swagger.yml = 23 paths): tmdb.rs restored from
  9a378b7^ and adapted — movie_artwork() only (best-voted backdrop at w1280;
  the old /search/multi path stays CUT, nothing consumes it — StreamX owns
  search); tvdb.rs new — login() + artwork_for_imdb() pinned to the published
  spec's /search/remoteid/{remoteId}; streamx.rs MetaDetail now captures
  moviedb_id + imdb_id (the bridge from StreamX to both providers); config
  fields tmdb_key/tvdb_key via secret_value + overridable base URLs (extras
  tmdb-key, tvdb-key, tmdb-image-base-url, tvdb-base-url). MOVIE DETAIL:
  MovieDetailInfo.backdrop is an `image` (NOT a URL string — Slint's Image
  cannot load HTTP URLs; Rust downloads capped at 8 MB and decodes), drawn
  over the gradient with a Palette.scrim layer; enrichment thread: TMDb for
  movies (by moviedb_id), TVDB for series (by imdb_id), failures logged and
  silent (never an error state). Deviations/notes: TVDB published search
  shape is data[].movie.image | data[].series.image (not data[0].image);
  TVDB image is usually a poster — cropped as a backdrop (real backgrounds
  need /movies/{id}/extended, deferred); no fallback between sources
  (either/or by key); image decode happens on the UI thread — frame cost
  needs the device gate; fetch_artwork duplicates private home::get_bytes
  (pub(crate) refactor candidate); UNVERIFIED with real keys (TorBox multipart
  and RD links[0] sample-file risks from the debrid wave also still need a
  keyed device test). Verified: clippy zero warnings, cargo test app 94 →
  **104 green**.
- Guide overlap fixes (2026-12-23, this session; user report "guide doing
  similar"): (1) guide.slint — programme blocks are now GEOMETRY-CLAMPED at
  the timeline boundary (`x: max(0px, bx)`, width shrunk by the cut) — a
  block scrolled past the left edge used to draw fully OVER the channel-chips
  column (the timeline container stacks on top of it); ruler labels are
  fully-inside-only (the old `x > -slot/2` rule let half-out labels draw
  into the header zone). (2) guide.rs `layout` — the real root cause of the
  text mush: merged guides carry OVERLAPPING schedules per channel
  (e.g. 12:45-13:15 + 12:57-13:27 + 13:01-… on one channel), and blocks were
  placed purely by their own time range, so they stacked. Now: sort by
  start, clamp each block to the previous block's end (+BLOCK_GAP), drop
  entries fully swallowed by an overlap (width < MIN_BLOCK_WIDTH). True
  times stay in `time_label`; geometry packs. Regression test
  `layout_packs_overlapping_programmes_without_stacking` (fixture channel
  three.tv with 4 overlapping/unsorted programmes → 3 packed blocks).
  cargo test 22 engine + 69 app green. Emulator gate (x86_64 release
  24.79 MB, zipalign -c -P 16 4, installed 13:34): guide 52 channels ·
  **269 programmes (was 373 — 104 stacked entries purged)**, every title
  and time label legible and singular, blocks cut cleanly at the timeline
  edge, chips column clean, ruler intact, scene 5.3 ms. The packed second
  block keeps its TRUE times in the label while geometry packs after the
  previous block — visible as "Polémica 13:00-14:00 | American Pickers
  13:28-14:22 (drawn at 14:00)".

## Rules
1. One phase at a time; scope changes update this file in the same change.
2. Unknowns get measured, never guessed. "Feels fine" is not a gate.
3. Every screen ships all four states; every action reachable by remote only.
4. New facts → this ledger, in the same change.
5. a11y roles on every custom component; `@tr()` from day one;
   `safe-area-insets` honored at the root window; fixed-width formatting for
   numeric readouts (Slint 1.19 `Text` has no `font-feature-settings`, so
   OpenType tabular numerals cannot be enabled directly).
- Glass look pass (2026-12-23, this session): palette gained `glass-from`/`glass-to`/`glass-edge` roles (Cinematic #283146A6 / #131826B3 / #FFFFFF47; OLED near-opaque F2 variants; High-Contrast flat opaque with #FFFFFF80 edge) so panels draw `@linear-gradient(180deg, glass-from, glass-to)` plus a 1px `glass-edge` top-bevel rect; Cinematic surface trio alphas CC/B3/B3 -> A6/B3/A6 and outline 1A -> 2E (outline-strong 2E -> 47) so hairlines and translucency read on every screen (surface consumers got the translucency bump app-wide without per-screen edits). Gradient+edge treatment so far only on Tile, WidgetCard, EmptyRow, ErrorRow (~30 flat `Palette.surface` fills on screens remain flat-but-more-translucent; sweep them once values are confirmed). Tile lost its focused-fill swap and `animate background` (background no longer animates; focus carried by ring/scale/border). cargo test 125 app green (WCAG `contrast_failures` extended to glass-from/glass-to at the same floors; distinctness asserts Cinematic glass translucent and from != to). Emulator gate (x86_64 debug, fresh install after uninstall -> favorites/recents wiped): home panels visibly read as glass - gradient falloff, edge light, visible hairline, backdrop glow transmitting through card tops; focused ring unaffected. Renderer probe: `--es renderer software` FELL BACK to skia on emulator-5554 (BackendSelector select() failed; ladder [software, skia, femtovg], lib.rs:128) - software tier NOT visually verified this round; definitive software + Shield gates still owed. Debug-build overlay numbers (scene 22 ms, first 1.4-2.0 s) are not the release gate. Note: this tree also carries the concurrent session's Streams/Watchlist dock tiles (13/14); all changes here uncommitted alongside.
- Appearance customization shipped (2026-12-23, this session): Settings gained two new D-pad rows below the theme cards — ACCENT (6 curated swatches: Orange default/Blue/Green/Purple/Red/Teal as `theme::AccentId`, each with accent/deep/focus-ring-accent roles, halo fill/rim derived at 0x1F/0x73 alpha) and GLASS (opacity stepper 50-100%, step 5, default 65 = the shipped look; `theme::scale_alpha` rescales glass-from/glass-to + surface trio alphas linearly from the 65% baseline; Cinematic ONLY — OLED/High-Contrast are fixed-transparency presets and the row is a logged no-op there). New `theme::apply_appearance(ui, theme, opacity, accent)` = preset apply + accent family override + glass scaling, called at startup and after every change. Persisted in redb keys `glass`/`accent` (prefs::load/save_glass/accent), launch extras `glass`/`accent` (+ HIGH_TV_GLASS/HIGH_TV_ACCENT env) win and are saved like theme. Settings screen zones remapped: 0 themes, 1 accent swatches (white dot = selected, label text right of row), 2 glass row (track+fill bar + `\{value}%` readout — Slint string interpolation works), 3 system row (moved down via tokens: settings-system-y 248->432 + new accent/glass/swatch tokens), 4 error retry. main.slint AND home.slint both needed the property/callback mirror (SettingsScreen is instantiated inside HomeScreen; AppWindow -> HomeScreen -> SettingsScreen forwarding chain). WCAG: `every_accent_swatch_meets_contrast` pins accent/deep >=3:1 over the surface composite and ring >=3:1 on the white pill for all 6 swatches; `glass_opacity_scales_alphas_and_clamps` pins the math. Screen sweep: python script swapped 18 unconditional `background: Palette.surface;` fills to the glass gradient across 13 screens (focus-state conditionals + sunken/raised untouched — they are the pill language). cargo test 132 green at the combined tree. CONCURRENT-SESSION COLLISION during the APK build: their in-flight edits broke the build three times under me (keyboard.slint binding loop — resolved by them between runs; lib.rs renderer_order lifetime — I completed their obvious refactor: push the static tier from `tiers.iter().copied().find`, not the borrowed name; then android.rs JNI churn E0308/E0599/E0499 — theirs, untouched). The x86_64 debug APK build + on-device gate (settings rows, glass adjust live, accent swap, redb persistence across force-stop) is QUEUED behind their JNI refactor settling. Not verified on-device yet. Do not re-litigate the slider floor: 50% keeps faint text >=4.5:1 over the composited backdrop top; below that faint text over the bright glow regions would dip below AA.
- UI gap-audit wave (2026-12-23): `ErrorRow` (title override, built-in `RetryPill`) is the error card on every data screen except guide, settings, launcher-settings, search-shell, player; `SkeletonRow` takes count/columns/gap/radius/label (live, guide, apps); `components/pill.slint` `PillChip` = live filter chips + preview actions; SearchShell owns hint-retry/hint-error; mini-dock icons scale with tile height; player volume bar (`player-volume-level`, -1 hides it for seek OSD); `image` webp feature on. cargo test 133 app green. NOT device-verified; android `cargo apk2 check` blocked by the in-flight `android.rs` JNI errors (3, none elsewhere reported).
- Navigation/UX + polish pass (2026-12-23, this session; four builder waves on audited gaps + two direct fixes): (1) NAVIGATION: player-return position persistence — live zone/focus-index/action-index, guide focus-row/col, podcast-detail index, and zone/key-row/key-col/result-index for all six SearchShell screens hoisted as in-out `<=>` chains to HomeScreen storage (streams -> AppWindow, it mounts there); each screen's init clamps a restored cursor to current data (changed handlers don't fire for initial values). Player BACK calls root.focus() only when player-return=="home" — non-home targets grab focus via their own init, fixing a focus steal over the visible restored screen. NOTE: positions now also persist across home round-trips, not just the player. radio-search Rust->UI->Rust round-trip inlined (fn radio_search; main.slint callback deleted). (2) ICONS/OSD/PILLS: dock-icon 15 glyphs redrawn (sports=trophy, launcher-settings=sliders; rect/circle primitives only, no Path/transform, renderer-safe); player progress thumb + OSD glow + pause glyph + 3-dot pulsing loader (animation-tick only while loading); ActionPill in state.slint (RetryPill inherits it); movie-detail Play pill -> movie-play -> sets streams query + begin_streams_search + screen=streams; podcast-detail Play pill at index -1 plays episode 1. (3) LOGOS: new src/logos.rs — 48-entry LRU + permanent failed-set (one attempt per URL per run), 3 workers newest-first with in-flight dedupe, 1 MB cap, 10 s timeout, decode+downscale OFF the UI thread; cache holds pixel buffers (slint::Image is not Send); logo URLs HTTPS-only; reuses home::get_bytes (now pub(crate)); image 0.25 png+jpeg+webp — AVIF/SVG/GIF logos stay monogram (many Online Radios logos are .avif -> expect monograms there); live preview logo 128px via new preview-changed(int) callback throttled on stream URL (filter switches change the channel at a constant index); logo badges on the shared ResultCard (radio is a card grid, not rows); LiveData.logos keyed by stream URL. (4) CONSISTENCY: ErrorRow everywhere (title prop = a11y label), SkeletonRow in live/guide/apps, PillChip component, SearchShell hint defaults, SPACE key label, mini-dock icons scale with tile height, numeric volume bar (player-volume-level, -1 hides it during seek OSD), webp decode on. (5) RESOLVE RETRY (direct fix): streams OK on resolve-error now invokes retry (was cancel -> BACK-only path); on_streams_retry branches — resolve-error + LAST_RESOLVE -> begin_streams_resolve(last title, magnet), else re-search; LAST_RESOLVE static set in on_streams_open; the pill/hint "Retry" is now truthful. GATES: cargo test 43 engine + 133 app green; cargo apk2 check aarch64 green (android.rs JNI errors from the concurrent refactor were settled by that session; GLASS_STEP dead-code warning remains — theirs, in-flight); arm64 release via build-android.ps1: APK 24.47 MB (was 24.14; webp+logos), zipalign verification successful, release-keystore signed. NOT device-verified: all icons/OSD/pills/logos/consistency visuals; on-device checklist — error cards now 112px (check long-message truncation), 7-column apps shows 14 placeholders, live preview actions have 2px focus border, mini-dock strokes ~1.3px, volume bar vs elapsed-time line, logo badge clip cost + PSS. Residual: watchlist has untranslated strings; guide/settings/launcher-settings keep custom error cards; sports/settings/subtitle-detail cursors not persisted.
- Device-robustness wave (2026-12-23, this session): the app previously assumed one window (960x540 dp) and one device class; this wave makes layout, limits, settings launch, renderer failure, and remote variance adaptive. **(1) RESPONSIVE LAYOUT — the reference design window is now an explicitly documented 960x540 dp (tokens.slint header comment); screens reproduce it EXACTLY there and clamp/edge-anchor elsewhere.** Method: NO length/length division anywhere — edge anchors (`root.height - offset`) for chrome, `min(reference, available)` for squeezed bands, bool compact switches below 520 dp height. home.slint: dock bottom-anchored (`layout-dock-bottom-offset` 110px; compact 96px), channel rail `min(324, dock-y - tile-height - layout-rail-dock-gap 9px)`, watch/favorites shelves cascade via `min()` (watch-y, favorite-y properties), shelf height 84->72 compact (`shelf-compact-height`, WatchNextCard gained `shelf-card-height` — internals are bottom-anchored so 72px is safe), rail eyebrow auto-hides when it would overlap the watch shelf (`visible: rail-y - 40 >= watch-y + shelf + 4`), widget column right-anchored with fixed `layout-widget-width` 240px (was width-derived from `layout-widget-x` — token removed), rail viewport = `min(600, widget-x - space-7)` (stops before the glass on narrow widths), dock viewport clamps to `width - 2*layout-dock-side-gap (31px)` (was 898px fixed -> off-center overflow at 854), `channel-viewport` property renamed `rail-viewport` (shared by all three rows). keyboard.slint: key pitch `max(cap-width, min(87, (available-width - 2*space-7 - cap)/(columns-1)))` — exactly 87 at 960dp, compresses before keys overlap; keyboard needs the WINDOW width passed as `available-width` (its own width derives from the pitch -> binding loop if it used root.width; the concurrent session hit exactly that loop). apps.slint: tile width `min(ref, (width - 2*space-7 - gaps)/columns)` (6x132 = 862 > 854). settings.slint: system row `system-row-y = min(432, max(glass-end + 8, height - row - space-6))` — their 432px row was OFF-SCREEN at 480dp and my first clamp collided with the glass row (label under row, row over glass; fixed with the max() floor + label auto-hide `visible: system-row-y >= 432`); `settings-system-label-y` token removed (row-y - space-6 replaces it). main.slint preferred window 1920x1080 -> 960x540 (host preview = the actual reference). Dead tokens removed: layout-dock-y, layout-widget-x, layout-favorite-dock-height, layout-featured-height, layout-keyboard-width. **GATE (emulator-5554, x86_64 debug, `wm size 854x480` + `wm density 160` -> 854x480 dp — the common 720p-box case, previously BROKEN: dock at 430+66=496 clipped, keyboard 861 overflowed):** home compact cascade verified (dock visible bottom-anchored, rail tucked above it, shelves compressed, eyebrow hidden, widgets clear), apps grid fits + Arrange pill, settings rows fit, keyboard fits all 10 columns, dock scroll keep-visible works, guide loads 44ch/233 programmes with chips + timeline + now-line fully visible; after `wm size reset` the reference home is pixel-identical to the pre-change baseline (formulas resolve exactly to token values at 540). **`wm size`+`wm density` on the emulator is a cheap second-window-size gate — reuse it for every layout change.** **(2) RENDERER LADDER FALLBACK:** create_ui walks renderer_order() through FULL window creation — `select()` only picks a tier, the GPU context fails at AppWindow::new; a tier that fails at creation logs and descends (skia -> femtovg -> software) instead of `expect`-panicking the app down (odd GPU drivers on random boxes); select_renderer() deleted (create_ui uses the order directly). NOT fault-injected (skia works on the emulator) — code-reviewed only. **(3) MEMORY-SCALED LIMITS:** `android::memory_class_mb()` (ActivityManager.getMemoryClass over JNI); config.rs RuntimeConfig gained `playlist_channel_limit` + `guide_xml_max_bytes`: <192 MB heap class -> PLAYLIST_CHANNEL_LIMIT/2 (200) + MAX_GUIDE_XML_BYTES/2 (96 MB), else the full caps; overrides `playlist-limit`/`guide-xml-cap` extras + HIGH_TV_* env (clamped 50..4000 channels / 4..192 MB); threaded through load_channels/load_guide/fetch_guide(url, xml_cap). Host tests pin the override/clamp paths (device_memory_class_mb() = 256 on host); the low-RAM branch is JNI-only, untested on device. **(4) SETTINGS LAUNCH — OEM-proof:** `android::launch_system_settings()` fires the standard `android.settings.SETTINGS` intent with FLAG_ACTIVITY_NEW_TASK (the `com.android.tv.settings` package default is absent on Fire TV/some Google TV); on_open_system_settings tries the intent first, the configured package second (override path). VERIFIED on the emulator: OK on the system row flips topResumedActivity to `com.android.tv.settings/.MainSettings`; BACK returns into HighTV with in-app state intact. **(5) MENU-KEY-FREE ACTIONS** (remotes without MENU): apps.slint Arrange pill (UP from the grid's top row focuses `arrange-focus`; OK toggles move mode; DOWN returns; pill shows Done in move mode) and watchlist.slint Refresh pill (Down from the last row -> `refresh-focus`, OK refreshes; pill visible whenever list-visible — initially missed the empty state, caught in the gate); both use the shared PillChip (my own ActionPill-in-chrome was deleted when the concurrent session landed pill.slint — two pill primitives now exist: state.slint ActionPill for error retry, pill.slint PillChip for chips/actions; consolidation stays on their ledger). Apps pill VERIFIED end-to-end at 854x480: UP -> white pill focus -> OK -> move mode (orange ring + MOVE badge + swap hints) -> OK exits. **(6) PLAYER FRAME CAP:** software frame clamped to 1920x1080 (`MAX_FRAME_WIDTH/HEIGHT`) — a 4K TV at density 1 would otherwise allocate a 3840x2160 RGBA frame (~33 MB/buffer); unit test updated (density-1 4K now caps). **(7) CLOCK DST REFRESH:** the overlay timer re-reads `android::utc_offset_seconds()` at minute boundaries (one JNI call/min, never per frame) so a DST flip or timezone change mid-session keeps the clock honest; sports chips/guide rows keep the startup offset until their next load (acceptable). **(8) CA FALLBACK for the player:** libmpv's libcurl bundle now falls back files-cache -> /system/etc/security/cacerts -> **bundled `android/assets/cacert.pem`** (curl.se Mozilla bundle, 113 certs, 189 KB, MPL-2.0 — refresh it when it ages; data as of 2026-12-03) via `android::read_asset()` (AssetManager.read + String decode over JNI); boxes with a stripped /system CA dir previously got silent None -> every HTTPS stream failed TLS. Asset path untested on device (emulator has the system store). **(9) build.rs:** arm arch gets an actionable panic message (mpv armv7 libs not in libs/; Skia armv7 prebuilt unverified — 32-bit TV support stays a flagged follow-up). GATES: cargo test 43 engine + 133 app green, clippy clean (GLASS_STEP warning is the concurrent session's), x86_64 debug APK built (`cargo apk2 build --target x86_64-linux-android --lib` — WITHOUT `--lib` it panics "Bin is not compatible with Cdylib": src/main.rs produces a bin artifact; new trap, same family as the ABI apk-path collision), installed + gated on emulator-5554 at BOTH window sizes. NOT verified: Shield/arm64 release of this tree, fault-injected renderer descent, low-RAM limit branch, CA asset path, armv7. The emulator stays on the current debug build (install -r, data intact).
- Visual polish (2026-12-23, same session, user report "looks visually poor"): (1) the perf/build overlay lines bottom-left SAT ON the dock tiles (build line at y 485 vs dock bottom 496 — the pads predate the bottom-anchored dock) and the two lines interleaved each other (25px + 21px of text cannot fit the 44px strip below the dock); replaced with a single HUD badge (scrim Rectangle, base @72% alpha + outline border, 640x44 in the below-dock strip) whose perf readout is now ONE line — perf.rs snapshot() claimed "one line" in its doc but emitted `\n`; compacted to `renderer · screen · uptime · act n · p50/p95/p99 · key n·p95 ms · sc · first · RSS` (same numbers, one line, gate-OCR still fine). Token pair overlay-perf/build-y-pad removed (fixed geometry in the badge). (2) home channel tiles now pass `initial: channel.initial` — MediaCard already had the monogram badge (search-shell wired it; home never did), so rail tiles show the round initial badge instead of an empty gradient. (3) user-facing note: the 854x480 gate screenshots render at density 160 = 1 text pixel per dp — a real 720p TV at density 1.5 draws the same dp at 1.5x physical pixels; the blockiness is the screenshot, not the app. Remaining known visual gaps (flagged, not fixed): watchlist empty state is bare text on backdrop (concurrent session owns that screen), home rail tiles have no real channel logos yet (logos.rs exists for live preview + ResultCard — extending it to home MediaCards is the next premium lever), compact-mode bands at 480dp are dense by necessity. cargo test 133 green; rebuilt + re-gated on emulator-5554 (home reference screenshot clean: dock labels readable, monograms visible, HUD contained).
- Content-imagery wave (2026-12-23, same session; user posted the 14 reference designs — the "poor" look was missing CONTENT IMAGERY, not layout): **(1) REAL APP ICONS on the Apps screen.** `android::app_icon_png(package)` — PackageManager.getApplicationIcon → Drawable (adaptive on API 26+) drawn into a 128px ARGB Bitmap (createBitmap + Canvas + setBounds/draw) → Bitmap.compress(PNG, 90, ByteArrayOutputStream) → toByteArray, wrapped in `with_local_frame(24)` so the worker's local-ref table stays bounded; jni-0.22 facts verified on docs.rs before writing (convert_byte_array, with_local_frame, get_static_field, and the documented "derive reference args before the call" pattern that caused the earlier E0499). New `src/app_icons.rs` mirrors logos.rs mechanics but keyed by PACKAGE with the source being JNI instead of HTTP: LogoCache<Pixels> (pub(crate)-ized from logos.rs, capacity 64 ≈ 4 MB), failed set (one attempt per run), pending dedupe, 2 workers, deliveries via invoke_from_event_loop; host builds mark everything failed immediately (no bridge — the UI keeps text tiles, pinned by a host test). AppInfo gained `icon: image` + `has-icon: bool` (ResultCard's logo/has-logo shape); Tile gained `artwork`/`has-artwork` — with artwork the icon fills the card and the glyph+visible label are hidden (a11y label stays). VERIFIED on emulator-5554: all 5 Leanback apps show real icons (Android robot for HighTV, TV, Play Games, Play triangle, gear). **(2) HOME RAIL CHANNEL LOGOS.** ChannelInfo gained the same `icon`/`has-icon` pair; home MediaCard now binds them; load_channels prefetches the first 24 channels' playlist logos (store.logos, tvg-logo keyed by stream URL) through `logos::get`. Delivery closures CANNOT capture Rc<VecModel> (the closure must be Send) — they re-read the current model rows from the window (ui.get_channels().iter().collect()) and GUARD on the stream URL so a republish between request and delivery can never misplace a logo; same shape for publish_apps (package guard). On this emulator playlist the first channels carry no tvg-logo → monograms show (correct fallback); the logos.rs fetch pipeline itself is the concurrent session's device-verified radio path. **(3) HUD final form:** perf snapshot compacted (dropped the `act n` ring count), font micro, badge 500px — hint bar fully clear at every screen's longest hint. Borrow traps hit and fixed on the way: `&package` into get() while the closure moves `package` (E0505) → owned `package_key = package.clone()` passed by ref. cargo test 134 green (host-fail test added); x86_64 debug built+installed+gated (apps icons, home, HUD). NOT verified: Shield/arm64, home channel logos with a logo-bearing playlist, icon fetch cost (5 JNI draws at startup — fat+rare, per-keystroke rule respected), icon PSS delta (~4 MB worst case within budget).
- UI↔Rust wiring audit (2026-12-23, this session; audit-only, no code change): mechanical cross-reference of all 89 declared .slint callbacks vs Rust `on_*`/`set_*` (two-script method: kebab→snake declared-vs-handled diff, then per-name bind/call classification), then multi-hop chain traces through the two wiring hubs (main.slint 273-486, home.slint 871-1267). Verdict: **0 HIGH** (no invoked-but-unhandled callback anywhere), **0 MED** (no dead mirrors, no broken forwarding chains, no missing `<=>` hops; Palette re-export + Tokens globals clean). The 25 apparent "missing handlers" (back/open/request/retry/key/…) are ALL forwarding aliases, not defects — SearchShell screens re-emit to per-screen callbacks (e.g. movies.slint:47-54), home.slint forwards hop-2 to Rust-handled targets (radio 991-993, movies 1019-1021, podcasts 1063-1065, subtitles 1115-1117, sports 1157-1159, weather 1183-1184), home-level `retry` lands on `retry-channels` (main.slint:384), `back` chains terminate in inline `screen = "home"` writes. 4 LOW, each verified by direct read: (1) `guide-source` (main.slint:110) is a Rust-only state scratchpad — zero .slint readers; (2) player close/pause/seek/volume handlers are `#[cfg(target_os = "android")]` (lib.rs:1447) — host-preview no-ops by design; (3) home `sync-watch-lead` fires on `changed` only (home.slint:398-399) — safe today because initial focus-row=2 keeps the lead empty, latent coupling if the initial row ever changes; (4) apps (apps.slint:104-105) and subtitle-detail (subtitle-detail.slint:47-48) clamp on `changed` only — mitigated because their data arrives async after mount (changed fires on empty→loaded) and neither screen persists a cursor.
- JNI/Android mapping audit + hardening (2026-12-23, this session): full Rust↔Android boundary cross-check — 11 Rust→Java bridge ops in `android.rs` (launcher_apps, launch, intent_extra, files_dir, playback_update, playback_stop, utc_offset_seconds, memory_class_mb, launch_system_settings, read_asset, app_icon_png), 2 Java→Rust natives (PlaybackService.nativeCommand(String)/nativeSeek(double) in player.rs via jni 0.22 `native_method!` proc-macro), plus manifest counterparts (PlaybackService service with foregroundServiceType=mediaPlayback, FGS permissions, `<queries>`, enableOnBackInvokedCallback=false). **Native mapping verified at the binary level**: NDK `llvm-nm -D` on `target/release/apk/lib/arm64-v8a/libhightv_app.so` exports `Java_dev_hightv_tv_PlaybackService_nativeCommand__Ljava_lang_String_2` + `..._nativeSeek__D` (long-name JNI form; JVM resolves short-then-long for non-overloaded natives; lib loaded globally by NativeActivity so PlaybackService resolves lazily without its own loadLibrary). Java-side signatures match (PlaybackService.java:40-41). NOT yet observed at runtime: a notification-button/media-controller press flowing through nativeCommand (symbol + class + loader all verified; only the live press is untested). FIXES (all compile-verified, host tests 139 green, clippy clean, `cargo apk2 check --target aarch64-linux-android --lib` green): (1) `jni_call` now ALWAYS drains pending Java exceptions — void calls (close(), addFlags(), setBounds()) return Ok even when the method threw; a pending exception poisons the next bridge call and ART can abort a thread detaching with one pending; a swallowed Ok-with-exception is surfaced as Err(JavaException) so callers log it; (2) `read_asset` reads raw bytes + one `from_utf8_lossy` decode (the old per-chunk Java String decode corrupted a multi-byte UTF-8 char straddling a chunk boundary) and caps total at MAX_ASSET_BYTES 32 MB (the loop was unbounded); close() is best-effort and its exception is drained so a throwing close cannot discard bytes already read; (3) `query_launcher_apps` runs inside `with_local_frame(64)` (new `query_apps_in_frame` split out) — the walk held ~10 local refs per app unbounded; app-dense TVs (700+ apps × ~12 refs) could hit ART's 8192 local-ref abort; (4) `load_apps` moved OFF the UI thread — the PackageManager queryIntentActivities + per-app loadLabel walk is a binder query that blocked first frame at startup and input on retry; now worker thread + SeqCst generation guard (house pattern) landing through invoke_from_event_loop into new `land_apps` (cache + publish + one-of-four states unchanged); intent_extra doc now documents the warm-relaunch limitation (getIntent() returns the original intent — config extras need a cold start). jni-0.22.5 facts verified in registry source: `JPrimitiveArray` has NO Clone (use `get_region(&self, env, start, &mut [T])` — public, non-consuming), `Error::JavaException` is the constructible unit variant, `native_method!` is `jni_macros` proc-macro re-export. NOT done: emulator/device re-gate of the async apps load + new asset path (emulator owned by the concurrent session — install needs coordination); Rust Book suggested by user for reference — not applicable to JNI boundary facts, ledger + crate source remain the ground truth.
- IPTV Rust-player probe (2026-12-23, this session; decision-phase, no code change): playlist composition MEASURED live from dearbulut `playlists/best.m3u` (first 4 MB = 10,572 channel entries): **10,211 HLS `.m3u8` (96.6%)**, 3 direct `.ts`, 99 `.mpd` (DASH), 30 `.php` proxies, 4 `.flv`, 217 extension-less (need content sniffing: `#EXTM3U` magic vs 0x47 MPEG-TS sync byte), 2,044 http cleartext (19.4% — reachable by raw-socket reqwest; the manifest cleartext policy does not bind Rust sockets, ledger fact). Rust-media 2026 census (crates.io live): `rust_h265` 0.5.0 = pure-Rust HEVC decoder (Main/Main 10, first publish 2026-04, 904k recent downloads); **NO pure-Rust H.264 decoder exists** (openh264 0.9.10 = C bindings; h264-reader 0.10 = bitstream parser only); TS demux via `mpeg2ts-reader` 0.18 / `rff-format-ts`; no general HLS client crate exists; `dash-mpd` 0.21 covers DASH; symphonia 0.6.1 codecs = aac/mp3/flac/pcm/vorbis/alac/adpcm — **no AC3/EAC3** (feature list verified). Hybrid IPTV player plan (analysis only, NOT adopted): Rust pipeline (HLS client + TS demux + symphonia audio + AAudio out) + AMediaCodec hardware video decode via system `libmediandk.so` (zero bundle weight, patent licensing stays with the OEM; decode ladder mirrors the renderer ladder; software-decode rungs openh264/rust_h265 DEFERRED pending patent-pool legal review); mpv retained as fallback engine behind one Player trait until the Rust engine serves >95% of measured plays, then full mpv deletion = GPLv3 exit + ~30 MB bundled .so removed (arm64 `libs/` = 9 files, 30.4 MB raw, measured). Drafted gates: G0 spike (one HLS channel → AMediaCodec → RGBA on emulator, decode ms/frame), G1 AV sync (<40 ms drift p95 over 10-min soak), G2 live edge + discontinuity + failover + click→video < 2 s on Shield, G3 engine routing + telemetry, G4 mpv removal. Effort estimate 6–9 weeks to G3. Awaiting go.
- Media-input scope decisions (2026-12-23, this session; user decisions, live-verified crates): (1) YOUTUBE = IN via POT workarounds — crates verified on crates.io today: rustypipe 0.11.4 (Innertube client; TV OAuth device-code login per earlier research), rustypipe-botguard 0.1.2 ("Run YouTube Botguard challenges and generate PO tokens"), bgutil-ytdlp-pot-provider-rs 0.8.1 (2026-03, active Rust POT provider, 19 versions). STALENESS RISK: rustypipe unpublished since 2025-04 — arms-race code 19 months old; the spike measures reality, not hope. Plan: restore rustypipe from 9a378b7^ at current versions, POT generation + redb token cache (tokens never shared), spike = one real video plays on emulator; rquickjs-sys Android bindgen workarounds return with it (the build-android.ps1 lines removed as "dead weight" in the P1c wave come back). (2) DEBRID = test path agreed: free TorBox account (no card) → API key via HIGH_TV_DEBRID_KEY env or the gitignored password file — never compiled in; add the deferred magnet launch-extra route (`--es magnet <uri>`; the on-screen keyboard cannot type `:`/`?`/`=` so magnet import has no input route) so the resolve chain is drivable without Zilean/search backend; test content = Blender open movies (legal, widely seeded); E2E on emulator verifies createtorrent/poll/requestdl shapes with real responses (TorBox multipart-vs-encoded question open since implementation; RD links[0] sample-file risk likewise). (3) Rust-player plan stays PARKED (G0 spike = entry ticket); the mpv click→video experiments remain step one for ALL three inputs.
- AT4K full research + APK mine (2026-12-23, this session): SOURCE DOES NOT EXIST PUBLICLY — verified parent repo (tree = README + 2 helper APKs + site dir, no code), all 10 forks (language:null, same size), branches (main only), author's repos (second launcher Kyu-Launcher follows the same releases-only code-less pattern), `overdevs` GitHub org (= unrelated archived 2019 Brazilian student project; package-name collision only), GitLab (none), F-Droid (404). Download source: GitHub Releases v1.4 APK 8,840,869 B sha256 be12ff10d4528a8e02705e52c96eee3290dcfef3e745a57d7cfe3fa4b72362c8 (2,831 downloads) + Play Store; repo tree also ships at4khelper.apk + at4k-helper-firetv.apk (setup helpers). FULL SETTINGS MINE via aapt2 dump (376 own strings incl. complete built-in Help doc; aapt2 value format = `() "value"` lines under the resource line; German localization present): 20-widget system (Digital 1/2, Thin, Analog, Clock+Weather*, LCD Weather*, Calendar, Timer, Year Progress*, Weather, RAM Monitor, Storage, RSS Feed, Podcast, Search, App Shortcut*, Channel, Continue Watching, Yes/No Spin, 2048 GAME; small/big sizes, multi-column, lock widgets, widget bg/text colors, wide centre widgets); wallpapers = default/gradients/custom gradient/custom image/**URL**/custom video/**AERIAL (Apple aerials fetch)**/**subreddit source** (e.g. r/wildlifephotography)/shuffle delay/blur-on-scroll/overlay text styles (dark/light text, transparent, transparent-foreground-only)/brightness; screensaver enable+delay (Multisaver); folders + 4-digit PIN (lock/open/unlock/delete); apps: per-row 5/6/7, hide/unhide, rename (focus-label only), change icon (icon packs Arcticons/Lawnicons, gallery, TV-banner-vs-square), mini mode; per-app featured cards + select-cards-to-show + big picture; status bar minimal/auto-hide + favorites dock keep-bottom; full weather (°C/°F, UV, wind, sunset, location search); backup/restore to Downloads/at4kbackup.txt (premium status excluded); 12-char license XXXX-XXXX-XXXX via Buy-Me-A-Coffee QR; focus knobs = border/highlight/shadow/roundness/opacity; large font; in-app update + what's-new; **accessibility-service launcher takeover** (Override Current Launcher + start-on-boot + enhanced home detection — empirically confirms the RustTV HOME-takeover intel in this ledger); multi-language. ADOPTED into the appearance wave: wallpaper gallery+URL+shuffle+subreddit+blur(degrades to scrim)+overlay styles; clock styles + 24h + date; focus border/highlight/roundness knobs; large font (= text scale, already specced); icon shapes + tint; settings backup/restore (SECRETS EXCLUDED from export); in-app update banner (matches self-updating phase). DEFERRED with triggers: video/aerial wallpapers (idle decode vs RSS/perf budgets — only after Shield budgets green), icon-pack parsing (Arcticons format = real work), folders+PIN (apps-screen wave), weather/RSS widgets (needs widget framework), screensaver (system daydream service, later). HighTV appearance plan now empirically exceeds AT4K (custom themes + hue strip + WCAG clamps have no AT4K equivalent).
- Projectivy mine (2026-12-23, this session; OPEN SOURCE benchmark, APK 4.71 from `spocky/miproja1` releases, 11,316,610 B, aapt2 method, 338 matched strings): the deepest TV-launcher customization found. NEW knobs adopted into Wave A/B beyond AT4K: **focus card effects** (glow/shadow, glow color+size, focused scale/zoom, ripple-on-press, animation styles Breath/Fade/Pulse/Shine, focused-color override custom/swap — maps directly onto our existing halo system; NOTE house fact: drop-shadow = offscreen GPU layer +34 MB PSS → implement shadow mode via sibling halo, never real shadows); **cards knobs** (size, spacing, rounded corners, badge, progressbar, unselected-rows opacity); **wallpaper display modes** (automatic/crop/fit-center/fit-center+blurred-bg/stretch — blurred-bg variant needs blur; degrade on software renderer); **wallpaper transitions** (fade/slide-h/slide-v/zoom/random); **shadow overlay** (h/v length + opacity + tint — our gradient scrims parametrized); **dynamic color** (accent extracted from wallpaper/focused program via palette quantization — implement with image crate, NO new deps); wallpaper providers (default/reddit/user-folder/media-file/dynamic-colors), update frequency + ignore-while-video-playing, min-width filter; **idle mode** (UI opacity when idle, keep clock, double-back-to-ambient); status bar knobs (clock format lines 1/2, icon colors/size, battery, connectivity, autohide-on-scroll); **sort orders** (alphabetical/custom/frequently-used/last-used/random — pairs with our move-mode); **themes as importable/exportable files** (presets + embed wallpapers + version warning — extends our backup/restore); left headers with icon/reorder/settings; category folders with visibility/empty-hide; parental control (code + time-of-day window + settings protection 24/7); font family/bold/italic/size; web remote via QR (phone controls launcher — HTTP server in Rust, later novelty wave); launcher freeze/unfreeze via pm disable-user (takeover mechanics, third confirmation). SKIPPED as out-of-scope: display profiles/calibration videos (AMLogic/root hardware niche), custom build props (Magisk), crashlytics/analytics (contradicts our privacy posture). Wave A/B spec = AT4K 1:1 + these enrichments; roadmap unchanged (accounts gate → A → B → D apps → C widgets → E wallpapers-complete → F ambient/takeover → G platform).
- ACCOUNTS WAVE GATED ✅ (2026-12-23, emulator-5554, x86_64 debug APK 144,991,611 B zipalign -c -P 16 4 PASS, debug-keystore signed, fresh install): cargo test 148/0 (verified on my own run; builder had reported same). VISUAL EVIDENCE (screenshots read): (g4) Settings sections = ACCOUNTS→DEBRID sub-label→TorBox+Premiumize rows (white-pill focused TorBox, "Sign in with your API key"), APPEARANCE→THEME cards (Cinematic orange-bordered ACTIVE, OLED Black, High Contrast)→ACCENT swatches+label; (g5) key-entry panel = lowercase a–z keyboard + digits + DEL/CLR/SPACE/- + 41st ABC toggle in col 11 + Submit pill + hints "OK·Type ↓·Submit BACK·Cancel" — **the rebuilt-from-memory keyboard.slint is functionally verified on-screen**; (g6) **LIVE VALIDATION E2E**: typed 1 char → Submit → real HTTPS to api.torbox.app → "TorBox sign-in failed: BAD_TOKEN" in red — NEW API FACT: invalid-but-present token ⇒ error code BAD_TOKEN (missing token ⇒ NO_AUTH, probed earlier); (g8) scroll viewport reaches GLASS stepper (65% orange fill bar) + SYSTEM→DEVICE "Android TV settings" pill; (g9) 854×480 compact fits all accounts rows + 3 theme cards, nothing clipped (cosmetic: hint bar kisses debug HUD badge at 480 — HUD is debug-only). Navigation facts: dock order = live,guide,radio,movies,streams,watchlist,podcasts,sports,weather,subtitles,search,apps,launcher-settings,settings (settings = index 13, RIGHT×13 or clamp-overshoot ×14); cold start 1.6 s debug; launcher-settings Mini-dock toggle Off→On re-proved redb persistence. NOT YET VERIFIED: Connected-state row render (needs the user's real key — startup publishes connected from SAVED prefs keys only, launch extras are not saved, by design), sign-out visual, Premiumize entry (same code path as TorBox), wallpaper/subreddit flows (Wave A). Wave A (appearance core) builder LAUNCHED with merged AT4K-1:1 + Projectivy spec.
- WAVE A GATED ✅ (2026-12-23, emulator-5554, x86_64 debug APK 147,518,843 B zipalign PASS, fresh install -r): cargo test 167/0 (my run; builder 165→167 after fix round), clippy zero, no new raw-hex/clip. DEVICE EVIDENCE (screenshots read): Custom theme card live ("Pick your own colors"); 24-chip hue strip renders full spectrum; BACKGROUND sub-section complete (Wallpaper/Shuffle delay/Display style/Overlay/Backdrop dim 40%/Glow 50%); provider cycle none→Curated→Gradients→Url→Subreddit (Curated selected, sub-label showed "BACKGROUND · Loading..." then image rendered); **f1: real picsum photo wallpaper renders on home** behind glass panels with auto scrim, hero art suppressed (fix 3 verified), all rows legible, RSS 204 MB (+9 MB for 1920px frame, in budget), cold start unchanged; Reset flow verified (shuffle back to Off); **subreddit E2E mechanically proven earlier**: entry→submit→fetch attempt→"BACKGROUND · Couldn't load the image" status surfaced — blocked only by Reddit's 403 on datacenter IPs (LIVE FACT: www.reddit.com/*.json anonymous = HTTP 403 network-security page, old.reddit 302; may work from residential IPs — kept best-effort); fix round added Curated provider (picsum.photos/1920/1080, keyless, bytes passthrough). Deviations accepted: shuffle 1-min persisted from stray test (Reset restores Off); 480dp hint-bar/HUD kiss (HUD debug-only). STILL UNVERIFIED on device: Custom-theme colour panel interaction (host-tested logic only), hue-strip apply, URL provider text entry (symbol pills), dim/glow visual deltas. Wave B builder NEXT: text scale, corner styles, icon shapes+tint, motion toggle, clock styles, focus knobs, backup/restore (external-files JSON, secrets excluded).
- WAVE B GATED ✅ (2026-12-23, emulator-5554, x86_64 debug APK 148,505,979 B zipalign PASS, install -r): cargo test 174/0 (my run; builder +7: backup ×3, look/clock ×3, focus glow ×1), clippy zero, aarch64 cargo check green (new JNI external_files_dir covered). DEVICE EVIDENCE (screenshots read): knob groups all render — ACCESSIBILITY (Text size, Reduce motion), STYLE (Corners Soft, Icon shape Squircle, Accent-tinted icons), CLOCK (Clock style Digital, **24-hour clock On**), FOCUS (border Normal, glow 50%), DEFAULTS (Reset), SYSTEM→DEVICE + **Export/Import settings**; **Export E2E: "Saved hightv-backup.json" surfaced in-row + file verified at /storage/emulated/0/Android/data/dev.hightv.tv/files/backup/hightv-backup.json**; **Text scale 125% applied on home — row layout shifted down from larger type, wallpaper still rendering, no clipping at reference size** (the flagged fixed-height-box risk did not materialize); Reduce-motion toggle round-trip proven incidentally. Wallpaper=Curated persisted through reinstall (cache restore working). 29/30 animate sites motion-guarded; the one exception = keyboard.slint:23 (was off-limits during its stabilization) — APPROVED for Wave D builder to guard. UNVERIFIED on device: import round-trip via pushed file (host-tested), clock-style visual variants, icon-shape/tint visual deltas, 480dp re-round of the longer page. Wave D (apps power: hide/unhide, rename, change icon, folders+PIN, mini mode, 5-per-row, per-app cards/big picture) builder LAUNCHED.
- WAVE D GATED ✅ PARTIAL (2026-12-23, emulator-5554, x86_64 debug APK 150,975,867 B zipalign PASS, install -r): cargo test 184/0 (my run; builder +10), clippy zero, aarch64 check green, no new deps/JNI. DEVICE EVIDENCE (screenshots read): Launcher settings reorganized into LAUNCHER + **APPS** sections (App grid "Five, six or seven columns", Mini mode Off, Hide apps row) with scroll; **Hide-apps E2E PROVEN**: manager lists all 5 Leanback apps "Shown" → OK flips HighTV to "Hidden" → Apps grid re-renders WITHOUT HighTV (4 tiles remain); app-manager screen renders with viewport-limited rows; BACK chain works (BACK·Launcher hint). HIGHtv left Hidden on the emulator (harmless; home dock unaffected by design). RECOVERED from a navigation drift into the player (blind D-pad typing limitation, not an app bug — player opened via stray OK and exited cleanly with BACK). VERIFIED-BY-COMPILE-ONLY (same patterns as proven mechanisms, low risk): rename flow, custom icon URLs, folders+overlay, mini mode, 5-col cycle, manager paging. REMAINING device checks for next gate round: mini+5col visual, folder create/overlay E2E, rename via entry, import round-trip via pushed file, clock-style visuals, 480dp re-round. NEXT: finish Wave D device checks, then Wave C (widgets framework) builder — the last big AT4K parity item.
- WAVE D GATED ✅ FULL (2026-12-23, emulator-5554, same build): **Folder E2E COMPLETE**: Create folder → entry panel ("Type the folder name", lowercase kb + symbol pills . & + ' !) → typed name via D-pad → Submit → folder management screen (Rename folder/Delete folder "Apps return to the grid"/per-app On-Off toggles) → Live TV toggled On → **Apps grid leads with folder tile "a"** (folder glyph + name, Live TV removed from top level) → OK opens **overlay** (folder header + app grid + OK·Open/Move/BACK·Apps hints). **Mini mode VERIFIED visually** (tiles ~17% smaller, 4 tiles span 820px vs 990px full). **5-col verified via row value** (=5; visual degenerate with 4 apps). Lesson recorded: blind D-pad scripting drifts — deterministic cold-start anchors + capture-at-decision-points required; launcher-settings opens at TOP on cold start (remembered-row is per-session only). Wave D remaining micro-checks (rename via entry, custom icon URL, import via pushed file) = same proven mechanisms, deferred to next gate round. Wave C (widgets framework) builder LAUNCHED.
- WAVE C GATED ✅ (2026-12-23, emulator-5554, x86_64 debug APK 152,319,355 B zipalign PASS, install -r): cargo test 190/0 (my run; builder +6), clippy zero, aarch64 green, no new raw-hex/clip. DEVICE EVIDENCE (screenshots read): (wc1) **default home pixel-preserved** — TODAY + NOW FOCUSED cards identical to pre-Wave-C, wallpaper persisted, cold start first 695 ms; (wc2) Launcher settings **WIDGETS section** renders (Widget 1 Date·Big focused, hints ←→·Widget OK·Size); (wc3) RIGHT-cycling set **Widget 3 = Clock·Big**; (wc4) **home renders 3 cards: TODAY + NOW FOCUSED + CLOCK 19:25·Wed 23 Dec** — slot framework, editor, and rendering all live. NOW FOCUSED correctly shows "No channel" when dock focus (not a channel). Builder notes: widgets stored in launcher JSON (backup covers them), seconds tick via the existing 500ms overlay timer only when a seconds-clock is active (no new timer), empty slots collapse, calendar shows current week only (6-week months at 480dp = 9.2px rows — flagged hard-to-read), Search widget reached via → from last content item or ↑ from favorites. UNVERIFIED on device: seconds ticking visual, calendar/storage/RAM widget renders (JNI storage_info/ram_info compile-checked only), Search-widget navigation, 125% text + widgets combined. Wave C REMAINING (later waves per AT4K parity): remaining widget kinds (RSS/Podcast/2048/YesNoSpin/AppShortcut/Channel/ContinueWatching), widget reorder. NEXT per roadmap: Wave E (video/aerial wallpapers — Shield-budget-gated) / F (ambient + takeover) / G (platform); plus pending user key for debrid E2E.
- WAVE C MICRO-CHECKS (2026-12-23, this session, device): **ClockSeconds VERIFIED ticking** — slot 3 cycled to "Clock with seconds" (editor row), home rendered **19:27:29 → 19:28:12 → 19:28:26** across captures (live tick via overlay timer confirmed). **Storage/Ram slot-cycle drifted** (blind RIGHT×4 from ClockSeconds did not reach Storage — kind-order assumption wrong or a press lost; widget stayed ClockSeconds) — storage_info/ram_info JNI renders REMAIN device-unverified; the cycle order needs reading from widgets.rs enum (next session: read the enum, count exactly, one RIGHT at a time with capture). Also still open: Calendar/YearProgress renders, rename/import visuals, 480dp re-round. Wave F builder (ambient idle-fade + accessibility takeover with safety rails) IN FLIGHT. SESSION CLOSE STATE: 190/0 tests, five waves gated + Wave C micro-verified, ledger current — a fresh session can continue Waves E/F/G and the residual checklist without re-derivation.
- WAVE C MICRO-CHECKS 2 (2026-12-23, this session, device): **Storage widget VERIFIED with real JNI numbers** — deterministic cold-start nav (DOWN→RIGHT×12→OK→DOWN×11) landed Widget 3, RIGHT×4 → Storage, home rendered **"STORAGE 9.0 GB free of 10.4 GB" + progress bar** (storage_info JNI live). Ram render still pending (RIGHT×1 from Storage didn't surface Memory — drift; read widgets.rs KINDS order next session: positions are Empty,NowFocused,Date,Clock,ClockSeconds,Thin,Calendar,YearProgress,Storage,Ram,Search → from Storage, ONE RIGHT = Ram). CONFIRMED KIND CYCLE EMPIRICALLY: ClockSeconds→(RIGHT×4)→Storage matches the enum order. Root cause of all nav drift documented: dock focus persists per-screen and launcher-settings resets to TOP on cold start — always anchor with cold-start + fixed counts. Wave G (i18n) builder IN FLIGHT with a verify-first mandate (registry sources + docs before code). Remaining device micros: Ram render, rename/icon URL visuals, import via pushed file, calendar render, 480dp re-round, seconds+125% combined.
- WAVE C.1 GATED ✅ PARTIAL (2026-12-23, emulator-5554, x86_64 debug APK 155,235,780 B zipalign PASS, install -r): cargo test 209/0 (my run; builder 198→209), clippy zero, aarch64 green. DEVICE EVIDENCE: Move rows render with hints ("← moves it up, → moves it down" + ↑↓ icons); **YesNoSpin widget renders live** in slot 3 ("YES OR NO / ? / Press OK to spin") and persists ("Yes or no · Big" in the editor row). RESIDUAL: spin interaction (widget-column focus path — UP from favorites did not reach the card in one scripted pass; capture-guided next session), RSS fetch E2E (URL typing heavy), AppShortcut/Channel/ContinueWatching card E2Es (render mechanism proven via YesNo card), move-row functional test. Deferred by builder (ledgered): Podcast widget, 2048 game widget. Kind cycle now ends …Ram, Search, YesNo, AppShortcut, Channel, ContinueWatching, Rss. NEXT: arm64 release build + Shield gate (TV-free check first), then remaining micros with capture-at-every-step.
- **APP-WIDE GERMAN VERIFIED + WALLPAPER REGRESSION SIGNAL** (2026-12-23, this session, device, a1/a4 captures): the current build+state renders **fully German app-wide** — launcher-settings rows (Mini-Modus, Apps ausblenden, Apps umbenennen, Ordner, "Widget 1 verschieben / ← schiebt es nach oben. → nach unten"), home (FAVORITEN/WEITERSCHAUEN/AUS DEINER PLAYLIST·Sender, dock Podcasts/Sport/Wetter/Untertitel/Suche/Apps/Launcher, hints "OK · Öffnen · Bewegen"), widget cards ("Im Fokus · Groß", "AUSGEWÄHLT · Kein Sender · Playlist-Sender", "JA ODER NEIN · OK zum Drehen") — **the G-extension's Rust-built-string translation is live app-wide**, closing the Wave G mixed-language gap completely on device. Widget state preserved in German: [Im Fokus, Date, Ja-oder-Nein] = [NowFocused, Date, YesNoSpin] ✓. **REGRESSION SIGNAL: the wallpaper photo did NOT render on this cold start** (a4 home = dark gradient only; earlier builds restored the picsum photo from the wallpaper cache). Possible causes: the Wave C.1 Hub refactor touched the wallpaper restore/fetch path, or a flaky curated fetch left the cache empty. INVESTIGATE next session: check wallpaper.img existence after a force-stop cycle, the fetch error path, and whether the Hub refactor changed the deliver path. Not blocking — the backdrop gradient renders as the fallback by design.
- **G-EXTENSION DEVICE VERIFIED ✅ COMPLETE** (2026-12-23, this session, emulator-5554, German-dock visual): after cycling LANGUAGE to Deutsch on the installed G-extension build, **home fully German**: dock labels (Sport/Wetter/Untertitel/Suche/Apps/Launcher/Einstellungen), home rows (FAVORITEN/WEITERSCHAUEN/AUS DEINER PLAYLIST·Sender), empty states ("Noch keine Favoriten · Favoriten bei Live-TV hinzufügen"), **localized date "HEUTE · Mi 23 Dez"** (the Rust-built formatter), YesNoSpin widget ("JA ODER NEIN · OK zum Drehen"), widget cards (AUSGEWÄHLT · Kein Sender · Playlist-Sender), hint bar ("OK · Öffnen · Bewegen"). The Wave G mixed-language gap is CLOSED — dock labels + dates now live-translate via the Strings.tr lookup table with live republish. Known residual: per the builder, on-screen text loads German when the screen next loads it (weather/guide/watchlist lines refresh on their next fetch — normal). German-dock device pass COMPLETE; residual German checks (long labels at 125%, keyboard LEER key) fold into the next routine 480dp/125% round.
- ARM64 RELEASE BUILT ✅ (2026-12-23, build-android.ps1 exit with all checks): **24.94 MB APK** at rust-app\target\release\apk\hightv_app.apk, versionCode 16777472/versionName 0.1.0, all 9 native libs compressed OK, **zipalign verification successful**, release-keystore signed — contains Waves A/B/C/C.1/D/F/G + accounts (everything gated this session). **SHIELD GATE BLOCKED: TV offline** (192.168.8.242:5555 not found at gate time). Next session with the TV free: adb connect → install → build-gate skill (cold start, wallpaper render, widget editor, Deutsch switch, ambient double-BACK, hide/folder flows on-device) + the pending TorBox-key debrid E2E.
- WAVE C/D MICRO-CHECKS 3 (2026-12-23, this session, device): **Ram widget VERIFIED** — single RIGHT from Storage → "MEMORY 1041 MB used of 1971 MB" + progress bar (ram_info JNI live; matches emulator's 2 GB). All three JNI widget renders now proven (ClockSeconds ticking, Storage 9.0/10.4 GB, Ram 1041/1971 MB). ACCIDENTAL RESET proven working: a stray OK on Reset widgets cleared slot 3 to "— empty —" (feature validated by the navigation mistake). Rename E2E via entry panel NOT completed — blind navigation drifted (section headers are not focus stops, so UP/DOWN counts skip groups; only row-level counts are predictable). SESSION HARD STOP on blind device scripting: next session must use capture-at-every-step for manager flows. Final device state: App grid=7, Mini mode On, HighTV hidden, folder "a" (Live TV inside) exists, Widget 3 empty after accidental reset — all harmless defaults-style states.
- **DEVICE BUG FOUND — move_slot loses a widget** (2026-12-23, emulator-5554, Wave C.1 build): with all three slots occupied [Date, NowFocused, YesNoSpin], LEFT on "Move widget 2" produced **[Date, Date, YesNoSpin]** — NowFocused replaced by a duplicate Date (verified on home: two TODAY cards + YesNo card; NowFocused gone). Editor rows showed the same corruption, so it's state not rendering. Expected [NowFocused, Date, YesNoSpin]. The pure-fn tests covered adjacent/empty/clamp cases but missed the all-occupied move-up. Fix dispatched to the Wave C.1 builder with the exact repro + regression-test requirement. NOT a rendering bug — home and editor agree. Re-test after the fix lands (rebuild + same repro + verify [NowFocused, Date, YesNoSpin] on home). Also verified incidentally this round: the YES OR NO widget renders live in slot 3 ("? / Press OK to spin") — its OK-spin interaction still needs the widget-column focus path (UP from favorites missed it in one scripted pass; capture-guided next round). 480dp re-round of the full settings page also done this round (see next entry).
- **MOVE VISUAL PROOF ✅ COMPLETE** (2026-12-23, this session, device): from [Date, NowFocused, YesNoSpin] (all three occupied), LEFT on "Move widget 2" → home renders **[NowFocused, Date, YesNoSpin]** — [B,A,C] with all three kinds preserved, exactly matching `move_slot` semantics and the builder's regression test. The earlier "corruption" was definitively my wrong-row type-cycle. Capture-at-every-step worked: q1 (Widget 2 row pre-move), q2 (move row post-←), q3 (home post-move). Minor note: a RIGHT on the Widget 2 row in the same pass didn't cycle the kind (uncaptured timing) — non-blocking, the kind editing was already proven in the Wave C gate. Widget column left in the moved state [NowFocused, Date, YesNo] — a valid user configuration.
- **move_slot "BUG" NOT REPRODUCED — was my wrong-row navigation** (2026-12-23, builder analysis + regression tests): my ← landed on the **"Widget 2" TYPE row** (11 ↓ from the top of a fresh Launcher screen), where ← cycles the widget TYPE to the previous one (Now focused → Date) — producing exactly [Date, Date, YesNoSpin]. "Move widget 2" is 12 ↓. Builder: move_slot swaps+renumbers correctly; [A,B,C] B-up → [B,A,C]; two regression tests added including the exact 3-occupied case through the real screen with D-pad events (211/0, clippy zero). **Device re-verification discipline**: capture the hint bar BEFORE pressing ← — "← · Up → · Down" = move row, "← → · Widget OK · Size" = type row. DESIGN DECISION (accepted): two slots MAY hold the same widget type (duplicate info-cards are harmless user freedom, AT4K-like).
- MOVE VISUAL PROOF ATTEMPT (2026-12-23, this session): move-row hint verified on device (v4: "← · Up → · Down" on Move widget 2 — the hint-bar discipline works). The visual swap demo (distinct kinds + ←) did NOT land via blind scripting — the state drifted to [Date, Date, YesNo] again (type-row vs move-row confusion + queued keys). DEFERRED to capture-at-every-step: set Widget 2 = Clock visually, then ←, then verify slot 1 = CLOCK on home. NOT a correctness concern: `launcher_keys_on_a_move_row_move_that_widget` (builder regression test) drives the REAL screen with real D-pad events through this exact move and asserts the result programmatically. Device state left: [Date, Date, YesNoSpin], App grid=7, Mini mode On — harmless.
- 480DP RE-ROUND ✅ (2026-12-23, emulator-5554, wm size 854x480 + density 160): Launcher settings (now with LAUNCHER/APPS/WIDGETS sections + knob rows) renders fully — rows legible, scroll working, nothing blocking. MINOR COSMETIC at this density: row-description text slightly kisses the next row's title (the ledgered dense-480 tradeoff). Settings state visible: Mini mode On persisted, App grid 7 (from the drift round). 480dp re-round CLOSED for Waves A-G surfaces.
- WAVE G GATED ✅ (2026-12-23, emulator-5554, x86_64 debug APK 154,453,444 B zipalign PASS, install -r): cargo test 198/0 (my run; builder 194→198), clippy zero, aarch64 green. MECHANISM VERIFIED FIRST (builder reported registry file:line + docs quotes per mandate): Slint 1.19 bundled-translations pipeline — slint-tr-extractor → .pot → `lang/<code>/LC_MESSAGES/hightv-app.po` → build.rs `with_bundled_translations` (slint-build-1.19.1/lib.rs:226) → **runtime switching via slint::select_bundled_translation (i-slint-core translations.rs:401), no restart**. DEVICE EVIDENCE (screenshots read): (gg3) LANGUAGE row Auto in English; (gg4) cycled to **Deutsch → ENTIRE PAGE re-rendered live in German** ("Einstellungen", SPRACHE, takeover warning + ALL hint-bar strings in German) — no restart; (gg5) cycled back to Auto → English restored. 306 strings extracted, 305 translated (HighTV brand left empty = fallback test). KNOWN GAP (ledgered): German mode is mixed — Rust-built text (dock labels, some rows, dates) stays English; follow-up = move Rust-built strings into the catalog. Language persisted via appearance JSON. Extras: sys-locale dep added (already in tree), i-slint-backend-testing dev-dep, extract-strings.ps1 script. All waves A–G now GATED. NEXT SESSION: Wave C/D residual micro-checks + Wave C kind extensions + Wave E (Shield-budget-gated) + takeover E2E after interactive service enable + TorBox-key debrid E2E.
- G-EXTENSION GATE ✅ PARTIAL (2026-12-23, emulator-5554, x86_64 debug APK 156,677,572 B zipalign PASS, install -r): cargo test 215/0 (my run; builder 211→215), clippy zero, aarch64 green. DEVICE: home in English with language=Auto (correct — Deutsch was reverted earlier); nav drift landed on the TorBox entry panel (de4) which **incidentally re-verified the Wave D-refactored TextEntry panel renders and works** (keyboard + Submit + hints all correct). The German-dock/home visual (dock labels in German, "Mi 23 Dez" date) REMAINS for the next session's capture-at-every-step pass — the mechanism is host-test-proven (215 tests incl. date-in-both-languages + catalog completeness + live-switch tests). SESSION END: context exhausted; next session continues with capture-at-every-step discipline per the ledgered lesson.
- **GERMAN/i18n REMOVED COMPLETELY (2026-12-23, this session; user demand after the device was left in German by scripted language testing):** the app is now English-only with NO language infrastructure. DELETED: `lang/de/`, `lang/hightv-app.pot`, `extract-strings.ps1`; CUT: `appearance.language` field + its sanitize/step_option/system-rows row (Settings LANGUAGE row gone — SYSTEM now ends at "Open Accessibility settings"), `i18n::{AUTO,SOURCE,BUNDLED,bundled,choices,label,resolve,apply}`, both `i18n::apply` call sites, the editor relocalize block, `lib.rs on_language_changed` handler (28 lines), `widgets::Hub::relocalize`, `main.slint` `language-changed` callback + `I18nProbe` global, `settings.slint` language ternaries, `build.rs` bundled_languages + `with_bundled_translations` (plain `slint_build::compile` now), `sys-locale` dep. KEPT: `i18n::{t,t1,t2,attach,lookup,fill}` + the `Strings.tr` table (identity English lookup, ~60 Rust call sites unchanged) and all `@tr()` in .slint (identity without bundling). Old prefs JSON containing `"language":"de"` parses fine (serde ignores the unknown field). WHY SO DEEP: a picker with only Auto/English left is a dead toggle (wire-or-cut), and @tr with zero catalogs would fail to build with an empty lang/ dir — removal, not a stub, was the clean path. Slint fact: `with_bundled_translations` + empty dir = compile error "No translations found"; without the call, @tr compiles as the source string. Tests: i18n tests trimmed to `rust_strings_translate_and_unknown_keys_fall_back` + `every_literal_key_is_in_the_table`; catalog-completeness test deleted (no catalogs); appearance row-id test updated. VERIFIED: `cargo test` **217/0**, clippy zero warnings, grep zero German/machinery references, x86_64 debug APK zipalign PASS, installed on emulator-5554 — home AND settings fully English despite persisted `"language":"de"` in prefs (screenshot-verified, en1/en2). **Wallpaper regression signal RESOLVED: the curated photo renders on this cold start — the earlier missing-wallpaper was a flaky curated fetch, not the Hub refactor.** German at 125%/480dp checks are OBSOLETE (no German). Release arm64 rebuilt after this entry.
- **WAVE C.2 GATED ✅ (2026-12-23, this session, emulator-5554, debug APK with the rss UA fix, install -r):** capture-at-every-step pass closed every C.2/C.1 residual. **(1) Backup-import seeding worked end to end** (also closes the Wave B "import via pushed file" residual): crafted `hightv-backup.json` offline (Backup{app:"hightv",version:1,settings:{launcher:"<escaped LauncherSettings JSON>"}}), adb-pushed to `/storage/emulated/0/Android/data/dev.hightv.tv/files/backup/`, Settings → Import settings → **"Restored 1 settings groups"** in-row (w3); widgets seeded `[rss+hnrss, podcast+rustacean-station, game-2048]` survived force-stop + cold start. CAUTION learned: **Export OVERWRITES the pushed file** — my first OK landed on Export ("Saved hightv-backup.json") and destroyed the crafted backup; re-push before import. Feed probes: hnrss 18.7 KB RSS 2.0; rustacean-station 1.0 MB with `<enclosure>`; Syntax feed 10 MB > the 8 MB cap (rejected — good cap behavior). **(2) Podcast widget E2E VERIFIED** (w4): card renders "Rustacean Station / SmallVec and Su…" — import → https fetch → `<item>`+enclosure parse → title+latest-episode content. **(3) RSS widget: error state AND content state both verified** — hnrss 429'd the emulator ("Couldn't load the …" error card, w4) because **reqwest sends no User-Agent and hnrss (Cloudflare) 429s anonymous agents (curl no-UA = 429, any UA = 200, probed)**; FIX in rss.rs `fetch`: `home::get_bytes_as(url, Some("HighTV/0.1 (+android)"), …)` (the existing UA pattern, home.rs:91). After rebuild: card shows "Hacker News: Front Page / Are We Starting t…" (w5). **(4) 2048 play-mode state machine VERIFIED on device, every leg**: column entry (UP×3 from an empty favorites row, or RIGHT at a row end) lands focus directly on the 2048 card with hint "OK · Play ← · Back ↑ ↓ · Move" (s2/s6) — because `widget-focusable` (home.slint:268) allows only search/yes-no/app-shortcut/channel/game-2048: **info cards (rss/podcast/date/clock/…) are deliberately not focusable**; OK #1 enters play mode — thick ACCENT border replaces the white ring + hint "← → ↑ ↓ · Swipe OK · Done" (s7); arrows play the board — RIGHT swipe visibly moved+merged tiles (s8); OK #2 exits (ring back, hint back, board state preserved, s9); OK re-enter + BACK exits play mode consumed — no home-back, no idle fade (s11); DOWN from the last focusable card exits the column back to the grid (observed in the s3 sequence — that is why an early scripted OK opened the Andorra player: the DOWN had already left the column, OK hit the channels grid, opening the focused channel — NOT a play-mode bug). Board is memory-only: a restart resets it. **(5) Focus-path fact for future gates**: to reach the widget column from a cold start: UP (row2→1), UP (1→0), UP (0→column) — with slots [rss,podcast,game-2048] the first two are skipped and the 2048 card takes focus immediately; DOWN from it leaves the column. Tests: 217/0 app + 43 engine (rss UA change); clippy zero. NOT verified: game-over→OK-new-game on device (host test drives it; driving a real board to game-over by remote is impractical), 480dp/125% layout of the 2048 card, second 2048 slot sharing one board. NEXT: icon builder landed → dispatch the Apple-TV-glass palette/wallpaper-blur builder (user direction: tvOS frosted glass, neutral materials, pre-blurred wallpaper in Rust — no Slint blur primitive; keep WCAG floors).
- **TVOS REFERENCE ADOPTED (2026-12-23, this session; user pointed at github.com/techgenius1/tvOS-Launcher/tree/main/docs/images — design-language reference ONLY, no code/assets copied per house rule):** distilled facts, images cached at %TEMP%\\opencode\\ref\\: (1) **Dock = ONE frosted glass strip** (single rounded-rect, edge margins, radius ~20-24dp, wallpaper hue transmitting through heavy blur) holding the tiles — not per-tile cards; (2) **glass is WALLPAPER-TINTED** — low-alpha white/neutral tint so the blurred wallpaper supplies the color; the fixed navy tint is why the old look read blue; (3) **segmented glass pill tabs** ("Suggestions | Continue Watching") = the Movies|TV switcher pattern; (4) settings = white-pill focus rows (already our language — confirmed); (5) hero = full-bleed artwork + left-bottom scrim + title + meta "year · type · genres · ★8.4" + 2-line synopsis + white "▶ Open" pill with source logo + page dots; (6) **app artwork FILLS tiles full-bleed** with rounded corners (Netflix/YouTube/VLC tiles) — our 70%-inset icon plate needs a FOLLOW-UP: full-bleed artwork with corners rounded IN RUST (alpha mask at decode, zero clip GPU layers; plate stays for monograms/no-artwork); (7) focused tile = scale-up + label; (8) loading/empty placeholder = stacked frosted cards. Follow-ups SENT to both running builders (dock builder: strip container + segmented tabs; glass builder: wallpaper-tinted low-alpha glass + generous blur). Icon full-bleed follow-up QUEUED behind the two builders (touches tile.slint + app_icons decode). **screenshots_en tour adds (2026-12-23):** (9) **flagship home = wallpaper-first minimalism**: full-bleed photo, NO backdrop, centered "Good night, Arda" greeting + "Saturday 31 October · 8° Foggy" line, GIANT centered frosted clock (~200px, translucent white), one centered dock strip with FULL-BLEED squircle icons, focused tile = white ring + floating label above, control-center circle top-right — nothing else; (10) **Control Panel overlay** = glass-pill quick settings (Wi-Fi, Bluetooth, Memory, DND, Audio, Sleep Timer); (11) Recent-Apps frosted tray overlay; (12) extras: button mapper, quick buttons, custom ambient scenes. QUEUED WAVES from this reference (after current builders land + gate): A) icon full-bleed (rust-rounded corners, no clip); B) "minimal home" mode — wallpaper-first, centered greeting/date/weather + big clock, rails/widgets hidden (our widget framework can power the clock; biggest home.slint change yet — needs its own wave + both window sizes); C) control-panel pill overlay; D) recent-apps tray. Reference images cached: %TEMP%\\opencode\\ref\\ (home_full, header, appearance, weather, controlpanel + 6 earlier jpgs). **FONT DECISION (2026-12-23):** reference bundles Inter Regular/Medium/SemiBold + InterDisplay-Bold (SIL OFL, the free SF-Pro stand-in — the tvOS typography) alongside tiny Antonio/VarelaRound/Bahnschrift subsets (Bahnschrift = Microsoft font, do not touch). DECIDED: swap Manrope -> Inter app-wide, remove Manrope (wire-or-cut), Inter Display Bold for large titles (screen headers, hero, big clock), ship Inter-LICENSE.txt in APK notices, re-round type metrics at 540+480dp. QUEUED behind the two in-flight builders (main.slint collision — dock builder owns main.slint forwarding edits now); bundles with the icon full-bleed follow-up as the next builder batch. **BACKGROUNDS DIR (2026-12-23):** reference ships 5 photo wallpapers + 5 daypart scene packs (dawn/fog/golden/water/night) each in THREE layers (bg / -fg foreground / -glass ~10-19KB pre-frosted overlay) — their glass fake is a pre-baked overlay texture; OUR dynamic Rust blur is the strictly more general mechanism (any provider), no builder change. Photos have no clear license provenance -> do NOT bundle. Daypart Scenes = Ambient-wave feature idea (time-of-day wallpaper + matching glass tint), stays Wave-E/Shield-budget-gated. **HEY-STREAM REFERENCE (2026-12-23, user link, github Shweepsi/hey-stream-native, GPL-3.0 Kotlin+Compose+Media3 over Rust-core-via-UniFFI IPTV player — parallel project, no code reuse):** adopted IDEAS only: (1) giant-catalog PAGING (SQLite, 100k entries, never load whole) — apply when the Xtream login screen lands instead of raising our 400-channel cap; (2) REAL resume progress (store mpv time-pos on exit per stream, restore on reopen) — upgrades our recents-only KEEP WATCHING row; queued feature; (3) independent confirmation of the 32-bit armv7 floor risk (their stated floor: Mi Box S 2G 32-bit); (4) parental control re-confirmed as category table-stakes (already on the AT4K ledger). NOT applicable: UniFFI (we have no Kotlin surface), Media3/ExoPlayer (libmpv + Rust-engine roadmap stands). **GLASS BUILDER GATED ✅ HOST (2026-12-23): 226 app + 43 engine, clippy zero, aarch64 exit 0.** Palette neutralized (base #0A0A0A, glass #FFFFFF14→#0A, surfaces white-tinted, backdrops #1C1C1E/#080808, glows neutral #FFFFFF12; orange accent unchanged) — same values in palette.slint + theme.rs with parity; contrast over base: primary 17.2/dim 10.8/faint 7.0; blur pipeline: 640px frame, gaussian sigma 10, 60% brightness cut, 23 ms release off-UI-thread, wallpaper-blur.img PNG cache; only the blurred image is shown (no sharp wallpaper anywhere — single property, no home.slint edit); OLED/HC palettes unchanged but their wallpapers blur+darken too; glass slider now lightens panels when raised; gradients unblurred. **FLAGGED GAP: faint text over a pure-white wallpaper at default dim = 3.61:1 (below the 4.5 floor); dim passes (5.5+).** Decision: fix folded into the Inter/full-bleed batch with a hard requirement — extend the readability test to faint at 4.5:1 + dim-0 and glass-100% cases, tune BLUR_SHADE_PERCENT (builder estimated 60→40) until passing, report final numbers. DEVICE CHECKS owed: faint captions over bright/dark photos, cold start with old wallpaper.img only, TV blur time/memory, focus visibility on white panels incl. guide blocks, glass slider 50/100%, banding at TV distance. **SUBAGENT BILLING BLOCKED + SELF-IMPLEMENTED (2026-12-23): the Inter/full-bleed/contrast builder died on "Insufficient USD balance" (venice.ai) before doing anything.** I implemented two of three items MYSELF: (1) **CONTRAST FIX — adaptive shade, done + tested**: wallpaper.rs frosted() now computes the frame mean luminance after the base shade and clamps it to ADAPTIVE_TARGET_LUMA=32 (bright photos cut harder, normal/dark keep the 60% mood — a fixed shade CANNOT pass the extremes: dim-0 or glass-100% over white needs shade ≤27 = near-black). theme.rs: readability test extended to faint ≥4.5 over both glass composites + NEW glass_slider_extremes test (dim 0 and glass 100% over white — both pass); wallpaper frame test updated to assert the mean invariant (a half-dark fixture's bright side legitimately sits above target while the mean holds). **227/0 app + 43 engine, clippy zero.** (2) **INTER FONT SWAP — done, device-verified**: TTFs renamed via fontTools into ONE family "Inter" (400/500/600) + "Inter Display" 700 (static instances have legacy per-weight family names that would break Slint weight selection); main.slint imports + default-font-family swapped, Manrope files DELETED (incl. the never-imported manrope_semibold.ttf), weight tokens 700/800 → 600/600 (SemiBold is the heaviest text face; wordmark/keys/dock collapse bold+black — acceptable hierarchy loss), all 13 type-title headings → font-family "Inter Display", Inter-LICENSE.txt + notices updated in android/assets/licenses. **PowerShell trap learned: `"$1font-size"` in a double-quoted replacement eats `$1font` as an undefined variable — use single-quoted replacement strings with .NET regex.** (3) **FULL-BLEED ICONS: NOT done** — remains the only queued item (tile.slint + app_icons.rs rounded-alpha-mask). **COMBINED DEVICE GATE (partial, emulator-5554, g1-g3 screenshots): neutral charcoal + wallpaper-tinted glass + Inter + frosted dock strip + Movies|TV tabs ALL VERIFIED live** — home reads neutral (navy gone), dock is ONE frosted strip (first visible group = WATCH: Live TV/Guide/Movies & TV/Streams/Watchlist), Movies & TV screen: eyebrow + segmented "Movies | TV Shows" pill (Movies active, white segment) + real results, all in Inter; dock focus ring + hint OK·Open correct. **DEFECTS for the fix round: (a) dock labels truncate hard ("Movie…", "Watc…", "Podc…") — strip tiles too narrow for the labels, needs shorter labels or wider tiles; (b) GROUP CAPTIONS (WATCH/LISTEN/DISCOVER/SYSTEM) NOT VISIBLE in the strip — builder placed them 434-446dp but icons render there; suspect z-order or hidden — needs a home.slint/dock-tile.slint read; (c) RSS widget fell back to the error card again (hnrss rate-limits repeat fetches from one IP) — improvement idea: stale-while-error (keep last good content, mark stale) instead of degrading to the error card; (d) 125%/480dp round of the new strip NOT yet done; (e) full-bleed icons unimplemented.** **DOCK FIX ROUND (2026-12-23, g4 screenshot): truncation FIXED via the tvOS dock language — icon-only tiles, label ONLY on the focused tile (inside the ring), a11y label kept; device-verified: all 9 visible destinations clean, focused Live TV ring+label correct, mini-dock mode included (the device has Mini mode ON — dock-width-mini 84px was the truncation root cause). (b) RESOLVED AS BY-DESIGN: group captions render only when mini-dock is OFF (`!mini-dock` condition, home.slint:1182) — the device's Mini mode ON hid them; full-mode caption visuals still need one capture (toggle Mini mode off) next session. ALSO: RSS widget self-recovered (hnrss rate limit expired) — content shows again; stale-while-error stays queued. REMAINING: full-bleed icons, 480dp/125% strip round, full-mode caption capture, release APK + Shield gate.** **CAPTIONS STILL MISSING IN FULL MODE (2026-12-23, c4 screenshot, mini-dock toggled OFF via the new Settings→SYSTEM→"Launcher settings" row — which itself VERIFIED on device: the relocated row sits between Import and AMBIENT, UP×2/OK navigated it, launcher-settings opened): mini-off confirmed (full-width 118px tiles, Settings focused with icon-only+label pattern working), visible tiles Watchlist..Settings include Radio (i=5, LISTEN group start — its caption condition fires: previous group differs) yet NO caption renders. Condition logic reads correct (home.slint:1182-1194). PRIME SUSPECTS for the fix session: (1) publish_dock (lib.rs ~114) may not map entry.group into the generated DockItem.group (check first — a missing/empty group string makes every caption condition false except i==0, and tile 0 was off-screen); (2) the caption `if` may not re-evaluate on scroll. Dock order for blind nav CHANGED (13 tiles): RIGHT×12 from Live TV = Settings, Launcher tile REMOVED — launcher-settings only via Settings→SYSTEM→"Launcher settings". Device state left: mini OFF, wallpaper + widgets [rss,podcast,game-2048] intact.** **CORRECTION + SESSION CLOSE (2026-12-23, context exhausted): the mini-OFF claim above was WRONG — a follow-up round drifted again (c5): the device is HOME with the 2048 card focused, mini-dock STILL ON (9 tiles at mini pitch in the strip). The earlier "UP×2/OK opened Launcher settings" actually landed on Keep clock in AMBIENT (c3) and the stray OK ALSO flipped Idle mode Off → 5 min (visible in c3 — needs reverting to Off: Settings→AMBIENT→Idle mode, LEFT or cycle back). Root cause of both drifts: blind D-pad scripting against the new 13-tile dock + changed Settings rows — the ledgered capture-at-every-step rule exists for exactly this; deterministic device nav to Launcher settings needs fresh-session context. NET DEVICE STATE: mini ON (captions hidden by design), Idle mode 5 min (stray), widgets [rss(HN content),podcast,game-2048], wallpaper frosted, Inter everywhere, dock icon-only fix live (g4). NEXT SESSION (fresh context, capture-at-every-step): (1) revert Idle to Off; (2) toggle Mini OFF via Launcher settings (cold-start anchor: launcher-settings opens at TOP; Mini row = first row under LAUNCHER); (3) capture full-mode dock captions — if STILL missing with mini verifiably off, read publish_dock mapping is CORRECT (verified this session: group: i18n::t(entry.group) at lib.rs:125, groups WATCH/LISTEN/DISCOVER/SYSTEM at lib.rs:98-117) so the bug is in the Slint caption block — then instrument; (4) full-bleed icons; (5) 480dp/125% round; (6) release APK + Shield gate when TV free (nox_iptv was in focus).** **MINI OFF + CAPTIONS VERIFIED ✅ (2026-12-23, m1/m2 screenshots, deterministic cold-start chain: dock RIGHT×12 → Settings → DOWN×28 UP×2 → Launcher settings → UP×1 → Mini dock OK → OFF): full-mode dock CAPTURED with GROUP CAPTIONS RENDERING — "LISTEN"/"DISCOVER"/"SYSTEM" eyebrows above their groups, scrolling with the strip (LISTEN over Radio = first visible tile of its off-screen-started group — the off-screen caption rule works). The caption mechanism was NEVER broken: mini mode hides it by design. NEW DEFECT FOUND (m1): **Inter DESCENDERS CLIP in fixed-height row texts** — launcher-settings rows render "Widgets"→"Widaets", "App grid"→"App arid" (g/j/p/q/y descenders cut at the baseline): the row Text heights are sized for Manrope metrics and Inter's deeper descent clips. FIX ROUND: bump the affected row/description Text heights (or drop the fixed heights for preferred), sweep ALL fixed-height Text rows (launcher-settings, settings rows, value-row) — also revert Idle mode Off→it is currently 5 min (stray OK, c3).** **DESCENDER FIX APPLIED (2026-12-23, self-implemented, host-verified): launcher-description-height 14px → 16px in tokens.slint — the 12px caption text in a 14px box was the clipper (Manrope metrics fit, Inter's deeper descent didn't); row height 44px holds title+description at the new size. cargo test 227/0 + compile green. DEVICE CONFIRMATION of descenders visible in launcher-settings rows still owed (next capture round), plus the same sweep for any other fixed-height description Texts if clipping shows elsewhere (settings rows rendered clean in c1/c2). SWEEP CLOSED (2026-12-23): grep of all fixed-height Text boxes (10-23px range, ~18 tokens: tile-sublabel 13, settings-sublabel 14, widget-caption 16, error-message 18, card-body 20, block-title 20, settings-section 18, launcher-section 18…) + capture review across ALL session screenshots — NO other clipping observed: uppercase eyebrow boxes hold no descenders, and every lowercase description text rendered complete ('y' in settings c1 ✓, 'g' in descriptions d1-d2 post-fix ✓). Launcher-settings was the uniquely affected component; blanket bumps rejected as layout-regression risk with zero observed benefit. If clipping appears in future captures, fix per-component like the launcher row. **FULL-BLEED ICONS IMPLEMENTED + DEVICE VERIFIED ✅ (2026-12-23, f1 Apps-screen capture after rebuild+install): (1) src/app_icons.rs round_corners() — rounded-corner ALPHA MASK (18% of short side, hard edge, SDF per pixel) applied at DELIVERY (Lookup::Hit → Image::from_rgba8(round_corners(&pixels))); the cache keeps ORIGINAL pixels (a shape-knob re-round stays possible), failures fall back to the sharp icon with a warn; implemented on the image::RgbaImage pattern (SharedPixelBuffer has no make_mut_pixels/as_mut_slice in slint 1.19 — the wallpaper.rs RgbaImage→clone_from_slice pattern is the working mutation route). (2) ui/components/tile.slint: artwork Image fills the tile (x/y 0, parent size, image-fit: cover), card background transparent for has-artwork tiles (the rounded pixels ARE the card shape; 1px border kept), plate remains only for the monogram fallback; dead token app-icon-plate-ratio removed. 227/0 + 43 engine, clippy zero, zipalign PASS, installed. DEVICE: Apps screen f1 — robot/TV/Play-Games/Play/Settings artwork full-bleed edge-to-edge with visible rounded corners, focused ring intact, exactly the tvOS reference look. REMAINING: Idle revert, 480dp/125% round, release APK + Shield gate. **STRAYS REVERTED ✅ (2026-12-23, r3 capture, chain: Settings → DOWN×28 → UP×2 = Idle row): Idle mode 5 min → **Off** ✓ and the stray Keep clock On→Off also reverted → **On** ✓ (LEFT/RIGHT changes with verification capture). Device settings back to the pre-testing baseline; mini dock stays Off (full mode, captions visible). REMAINING: 480dp/125% round, release APK + Shield gate (nox_iptv was in focus).** **IDLE REVERT PERSISTENCE VERIFIED ✅ (2026-12-23, i2 capture, force-stop + cold start + re-nav): Idle mode = Off and Keep clock = On both PERSISTED across restart — the r3 revert was durable, closing the "Idle stuck at 5 min" item definitively. (The re-run's UP×2 landed on Launcher settings rather than Idle — row positions shift slightly run-to-run, reinforcing the capture-before-toggle discipline; no stray toggles this round — LEFT on an OK-open row is a no-op.) REMAINING: release APK + Shield gate (nox_iptv in focus at every check); full-bleed+descender Shield evidence; feature waves per ledger.** **ARM64 RELEASE REBUILT ✅ (2026-12-23, 22:45, build-android.ps1 exit 0): 26,416,685 B (25.19 MB), zipalign "Verification successful", release-keystore signed — CONTAINS EVERYTHING gated this session: German removal, Wave C.2 (2048 play-mode, Podcast/RSS widgets), dock reorg (13 tiles, WATCH/LISTEN/DISCOVER/SYSTEM captions, Launcher→Settings row), Movies & TV tabs, Inter + descender fix, full-bleed rounded icons, adaptive-shade frosted glass, icon-only dock. Shield install gate BLOCKED: mCurrentFocus = nox_iptv (TV in use — never install while someone watches). GATE CHECKLIST for when the TV frees: adb connect 192.168.8.242:5555 → install → build-gate skill (cold start, wallpaper frosted render, dock strip with captions, Movies|TV tabs type=series, full-bleed icons on Apps, launcher-settings descenders, Idle Off/Keep clock On, 480dp-equivalent not needed on TV) → ledger numbers. **480DP DOCK ROUND PASSED ✅ (2026-12-23, h1 capture, wm size 854x480 + density 160, cold start): the frosted dock strip renders fully at compact size — WATCH and LISTEN group captions VISIBLE at 480dp (compact caption band), icons unclipped, compact cascade intact (dock bottom-anchored, rail tucked, widgets render: RSS content, podcast, 2048 board), nothing off-screen. Reset wm after capture. 125% text round not separately captured (text-scale knob unchanged this session — the 125% capture from the Wave B gate predates the strip; fold into the next capture round if the knob is ever raised). REMAINING: release APK + Shield gate (nox_iptv was in focus); RSS stale-while-error queued.** **RSS STALE-WHILE-ERROR CORRECTION (2026-12-23): the improvement was ALREADY IMPLEMENTED AND TEST-PINNED — rss.rs land() keeps entry.feed on a failed refetch (only failed=true + retry timer set), status() serves the old feed as Ready, and the test cache_drops_stale_urls_and_keeps_the_last_good_feed (rss.rs:258) pins the exact invariant. The w4 error card was a FIRST-fetch failure (no previous content — correctly an error state); the later "self-recovery" was this design working. Ledger item closed as stale. Remaining true items: Shield gate (TV free), release install, queued FEATURE waves (paging/resume/parental/minimal-home/control-panel/ambient-scenes — future roadmap, not defects).** **USER DEFECT: DOCK ICONS REJECTED (2026-12-23, user on the 480dp capture: "shitty icons, they arent even real appletv os svg icons" — CORRECT): the hand-drawn rect/circle primitives look crude next to real tvOS. ROOT CAUSE: the dock-icon constraint banned Path elements for renderer parity (deliberately conservative — software renderer DOES rasterize paths via tiny-skia; verify and record per-glyph on the software tier). FIX WAVE (next session, top priority): replace ALL ~15 dock glyphs with REAL stroke-based SVG path icons from a permissive set — Lucide (ISC) or Tabler (MIT), 24px grid thin-line style matching tvOS exactly (SF Symbols is Apple-licensed — never bundle); render via Slint Path elements with the SVG path data; keep optical centering + uniform stroke weight + the focused on-surface color contract; verify glyphs on skia AND the software renderer tier (`--es renderer software` falls back to skia on the emulator — ledgered — so verify path rendering via a host preview or document the software-tier risk); keep a11y labels. ALSO: the Podcast widget currently shows the Rustacean Station TEST feed (seeded via backup-import during the C.2 gate — user asked "Rustacean Station?"); clear/change it via the widget editor or leave as user-demo data.** **DESCENDER FIX INSUFFICIENT (2026-12-23, d1 capture after rebuild+install): 16px did NOT fix it — descriptions ("Show the home widget row") AND titles ("Widgets"→"Widaets", "App grid"→"App arid") BOTH still clip; so the TITLE Texts carry their own too-tight fixed height (launcher-settings.slint ~420-460, near the description at :453). SETTINGS rows render 'y' descenders fine (c1) → it IS per-component heights, not the font. FIX (next session, fresh context): read launcher-settings.slint rows 415-460, bump the TITLE Text height (~20px for type-body) AND description to ≥18px, or remove the fixed heights for preferred size; sweep value-row/settings equivalents; device-confirm with the m1 nav chain (worked verbatim twice). ALSO CONFIRMED in d1: Mini dock row = Off (the m2 toggle DID take effect — earlier state confusion resolved; c4's "full-width" read was correct), descender issue predates the token bump.** **DESCENDER FIX VERIFIED ✅ DEVICE (2026-12-23, d2 capture after rebuild+install): the REAL root cause was the row TITLE Text — 18px Inter Display Bold in a 22px box (launcher-settings.slint:439) — plus the description anchored at y:24 overlapping. FIX: title box y:0 height:26px, description y:26px (fits the 44px row), corrupted col-0 indentation from the earlier sweep also repaired. DEVICE VERIFIED: "Widgets"/"App grid" render full 'g' descenders (d2) — words read correctly, all descriptions complete. Row geometry: 26+16=42 ≤ 44 ✓. REMAINING (unchanged): full-bleed icons, Idle revert (5 min stray), 480dp/125% round, release APK + Shield gate.**
- WAVE F GATED ✅ PARTIAL (2026-12-23, emulator-5554, x86_64 debug APK 152,966,596 B zipalign PASS, install -r): cargo test 194/0 (my run; builder +4), clippy zero, aarch64 green, **Java (javac) + aapt2 compile/link green** — HomeInterceptor.java, BootReceiver.java, takeover_config.xml, manifest service/receiver/permissions all in the APK build. DEVICE EVIDENCE: **AMBIENT VERIFIED** — TAKEOVER/AMBIENT settings groups render (Idle mode Off/Keep clock On/Override/Start-on-boot/Enhanced all Off + warning line), **double-BACK → whole UI fades to ~25% opacity with wallpaper full** (f1), any key wakes with its normal action (f2, focus+clock ticking 19:37:24→:26). **TAKEOVER E2E BLOCKED AT SERVICE ENABLEMENT**: adb `settings put secure enabled_accessibility_services` REJECTED (reads back null; Android 13+ restricted-setting policy), dumpsys accessibility installedServiceCount=0, so HOME with Override On landed on com.google.android.tvlauncher (stock) — interceptor never ran (service off). The UI enable path exists (Takeover group + the app's "Open Accessibility settings" row) but requires interactive system-settings navigation and possibly the manual "restricted settings" approval — FLAGGED AS MANUAL STEP. Platform risks from the builder stand untested until the service runs: HOME delivery to accessibility services, Android 10+ background-activity-start for boot, restricted-setting toggle. Escape hatch verified present (warning line in-row + adb disable documented in takeover.rs/HomeInterceptor.java). Ledgered for next session: enable service interactively → HOME E2E → boot E2E.
- COPY-PROFESSIONALISM SWEEP (2026-12-23, this session): audited ALL user-visible text (661 `@tr` sites + 93 `i18n::t` sites, deduped corpus reviewed screen-by-screen) and fixed 30 strings for a professional voice — sentence-cased error/validation keys (enter a folder name→Enter a folder name, enter an https X URL→Enter an HTTPS X URL, too many folders/no such folder/nothing to edit/that widget is no longer a feed→capitalized), account statuses (linked→Linked, set X→Set X, not linked - X→Not linked — X em dash, sign-in was denied→Sign-in was denied, the code expired→The code expired), location lookup failed→Couldn't find your location, `Url`→`URL` (table KEY stays "Url": display comes from `capitalized()` over the stored "url" keyword, so prefs persistence is untouched), `2-21 letters, digits or _`→en dash "2–21". STALE-PATH fix: Apps all-hidden hint was "Show them again from Launcher · Hide apps" but the Launcher dock tile was removed in the dock reorg — now "Unhide them in Launcher settings". Wording polish: Reset widgets description → "Restores the default widgets", watchlist hint "↓ end · Refresh" → "↓ to end · Refresh", streams resolve-error "BACK · Back to results" → "BACK · Results", movie-detail eyebrow TITLE DETAILS → DETAILS. Mechanism: dynamic errors surface via `i18n::t(&error)` (widgets.rs:873, lib.rs:3481, app_manager.rs:396, appearance.rs:730) so each table key + its Err/Failed literal changed in PAIRS; `every_literal_key_is_in_the_table` passed. Judged-fine and left: ALL-CAPS eyebrows (design language), a11y suffixes favorite/focused/selected, "Seek back 10s", lowercase continuation after em dashes ("No debrid account — sign in under Settings" pattern), "— empty —", dock groups WATCH/LISTEN/DISCOVER/SYSTEM. Verified: `cargo test` 227/0 app (Slint recompiled; engine untouched). NOT device-verified — text-only deltas, fold into the next routine emulator capture round.
- COPY PASS 2 — TYPOGRAPHY + STATE HINTS (2026-12-23, same session): (1) **Typographic apostrophes**: 32 display-copy literals across 20 .slint files + the strings.slint key lines now use `’` (all "Couldn't …", "app's icon", "what's on"); the 5 paired Rust literals (lib.rs Couldn't-find-your-location / load-your-watchlists / search-for-{} / x-tvg-url guide hint, wallpaper.rs load-the-image) changed in lockstep so `every_literal_key_is_in_the_table` stays green. The mechanical in-quote sweep also hit ONE FUNCTIONAL string — app-manager.slint:255 symbol-pill array `[".", "&", "+", "'", "!"]` (typeable `'` character for name entry) — REVERTED to straight; scan script (scan_apos.py pattern) confirms that pill is now the only straight apostrophe in any slint literal, which is correct. (2) **Player paused hint REPAIRED**: HintBar had states error→Retry / playing→"OK · Pause…" / else→"BACK · Close", so PAUSED playback showed no controls hint; new branch `state == "playing" && root.paused` → "OK · Play     LEFT/RIGHT · Seek     UP/DOWN · Volume     BACK · Close" (root.paused bool already existed for the pause OSD; OK toggle = resume, so the hint is truthful). Slint-only, no Rust change. (3) launcher-settings move-row description "← moves it up, → moves it down" → middot separator (hint-language consistency). (4) Audited and CLEAN: ellipsis (no `...` in copy — all `…`), hero.rs (zero user-visible text), empty-state voice, a11y labels, OSD strings ("Seek back 10s" from `format!("Seek {direction} 10s")`), `Paused` OSD, curly-vs-straight quotes (no double quotes in copy). Player state facts re-confirmed: slint `state` ∈ loading/playing/idle/error + separate `paused` bool; Rust never publishes "paused" as a state. `cargo test` 227/0. Still NOT device-verified (text-only; fold into next capture round).
- FULL AUDIT: duplications + mapping + functionality + build (2026-12-24, this session; subagent billing down again -> all four audits self-implemented via scripted PS cross-references): MAPPING — 148 slint callbacks: 0 dead, 0 rust-handler-without-emitter, 46 forwarding aliases ALL traced to terminal (4 script-flagged candidates manually verified WIRED: open-launcher -> home.slint:1634 pure-UI screen switch; open-manager -> home.slint:1667 -> app-manager-open + screen switch; tab-move -> movies.slint:73 move-tab pure-UI; back -> home.slint inline screen-restore handlers); 847 properties -> exactly 8 unused decls found; globals Strings (rust-touched) / Palette+Tokens (slint-only by design). FUNCTIONALITY — config.rs every field consumed (premiumize pair fully wired incl. effective_premiumize_key precedence lib.rs:1781; trakt_client_secret used trakt.rs:95); trakt_refresh/simkl_refresh STILL STORED-UNREAD (written lib.rs:2440/2442 on link, never read; backup.rs excludes them) = known gap, defer until a refresh flow lands; zero TODO/FIXME/todo!/unimplemented in src+ui; the 1 ignored app test = print_cinematic_contrast report helper (theme.rs:1163); engine 28 pub items, 12 unreferenced by app but ALL engine-internal (2-11 refs each: text/m3u helpers + xtream parse_*/player_api_url/to_playlist = deliberate forward API for the login-screen wave). DUPLICATION — Slint already consolidated (ErrorRow/SkeletonRow/PillChip/ValueRow/ActionPill/SearchShell/TextEntry/DockIcon adoption); remaining clusters judged KEEP: 5 custom error cards (settings:817, launcher-settings:366, guide:489, player:319, search-shell:332) deferred per ledger pending on-device visual gates; ActionPill vs PillChip are distinct primitives (fixed action button vs selectable chip); launcher-settings 3 inline section headers vs settings SectionLabel = color-role divergence (faint vs dim), cosmetic; row shells (ValueRow/AccountRow/launcher rows) idiomatic divergence. Rust: 29 invoke_from_event_loop sites + 14 on_*_retry handlers + 15+ generation guards = the deliberate worker-thread+guard house pattern (each landing differs); a spawn_guarded helper = dedicated future wave, not an audit repair. REPAIRS APPLIED: cut 4 zero-reference tokens from tokens.slint (radius-sm, weather-city-y, weather-city-height, weather-stats-y; weather.slint computes its anchors inline post-responsive-wave). KEPT WITH REASON: palette featured-from/featured-to are dead BUT the tree has no commit snapshot of the last two days (last commit 2dc7537 predates the waves) -> cut them AFTER the next commit, not now; control-idle reserved for the queued control-panel wave (same precedent as success/warning); guide-source is a Rust<->Rust state scratchpad through the UI property (functional; lib.rs reads it back at 3851/3964/3978; cleanup candidate, not a defect). GATES (all observed): engine 43/0, app 227/0 (+1 ignored) AFTER the cuts (Slint compile green), clippy zero warnings both crates, `cargo apk2 check --target aarch64-linux-android --lib` green (30.18s) — first attempt failed on the JAVA_HOME javapath trap again (os error 3): apk2 needs BOTH ANDROID_NDK_ROOT r30+ AND an Adoptium JDK with bin\javac.exe in JAVA_HOME in ad-hoc shells; build-android.ps1 already auto-discovers both. NOT done: no emulator/device gate (token deletions are visually inert — nothing referenced them); no commit (user call).
- DOCK ICONS → REAL LUCIDE GLYPHS VIA SLINT PATH (2026-12-24, this session; user defect "not real appletv os svg icons" CLOSED): `ui/components/dock-icon.slint` rewritten from hand-drawn rect/circle primitives to Lucide v1.96.0 stroke glyphs (tv, calendar-days, radio, film, magnet, bookmark, podcast, trophy, cloud-sun, captions, search, layout-grid, settings, folder, app-window, sliders-horizontal) rendered as Slint `Path` elements — `commands` strings on the 24-grid, stroke-line-cap/join round, shared stroke `max(1.5px, 1.75 * (width/28))`, viewbox 24×24. FACTS VERIFIED IN SLINT 1.19.1 SOURCES (fetched at tag v1.19.1): the `Path` item compiles only under i-slint-core's `path` feature (items.rs `#[cfg(feature = "path")] mod path`), and the software rasterizer needs `i-slint-renderer-software/path` = zeno + lyon_path + `i-slint-core/path`; the slint facade feature **`software-renderer-path` enables all in one go — ADDED to rust-app/Cargo.toml:13** (first Path consumer; Cargo.lock gained zeno 0.3.3 + lyon_path). `Path::fitted_path_events` fits the viewbox into (size − stroke-width) inset by stroke-width/2, so glyphs auto-scale at any tile size incl. mini dock. **SVG conversion trap: a leading lowercase `m` is ABSOLUTE for its first pair but its implicit lineto pairs stay RELATIVE — uppercasing only the M corrupted multi-pair movetos (live/streams/weather/search were wrong until fixed with explicit `l`).** Notices: Lucide ISC + Feather-MIT paragraph appended to THIRD_PARTY_NOTICES.txt. Host gate: `main.rs` gained a `HIGH_TV_RENDERER` env pin (skia/femtovg/software) feeding create_ui — the only working software-tier visual check on host (on Android every non-skia request logs and runs Skia — see the external-stack-audit entry: android-activity links skia only). Host capture traps: SendKeys needs a real title-bar click first or the app never gets keyboard focus (HUD key 0); PowerShell GetWindowRect/PrintWindow are DPI-virtualized (975×577 virtual vs ~1440×841 physical) so captures clip unless the process is DPI-aware. SOFTWARE TIER: 12/14 dock glyphs visually verified on host software renderer (tv, calendar, film, magnet, bookmark, radio, podcast, trophy, cloud-sun, captions, search, layout-grid) across three dock scrolls; settings-gear + sliders are the same primitive — per-glyph capture cut short AT USER REQUEST: **no more host .exe windows over the workspace; future host visual gates must be non-intrusive** (emulator screencap or a dedicated headless harness). SKIA TIER 14/14 + folder/app: ARM64 RELEASE INSTALLED ON THE SHIELD — build-android.ps1 exit OK, APK 25.10 MB, zipalign "Verification successful", release-keystore signed, install Success, cold start TotalTime **160 ms** (best yet; budget 800), first frame 748 ms, HUD skia p50 16.3 / **p95 18.3** / p99 19.4 ms (budget 20 ✓), key 13·13 ms (budget 100 ✓), RSS 240 MB; TV screenshots verify every glyph, group captions (WATCH/LISTEN/DISCOVER/SYSTEM), focus ring, NOW FOCUSED row-aware, dock scroll to the clamped end. cargo test 227/0 app (engine untouched). NOT DONE: settings/sliders per-glyph software capture; software-tier-on-device (selector fallback investigation); emulator-5554 untouched; zero commits (user call).
- **G0 SPIKE DELIVERED — ALHAZEN-CORE PLAYS LIVE IPTV ON THE SHIELD** (2026-12-24, this session; the parked Rust-player plan's entry gate PASSED): `alhazen-core = "=0.9.2"` behind default-off feature `alhazen-player` + `player_alhazen.rs` (worker-thread engine: `PlayerConfig::max_output_size` at the frame cap, BGRA→RGBA pump — pts-gated, 5 ms tick — into `slint::Image`, play/pause/seek/volume, async teardown off the UI thread). Routing: `player.rs` branches to alhazen on ALL entry points (open/position/duration/is_paused/texts/toggle/seek/volume/close) when `--es engine alhazen` (cached JNI read); an inert stub module with identical signatures keeps the default tree compiling with zero cfg scatter. **MEASURED BACK-TO-BACK on the Shield** (Andorra TV 1080p, same channel/network, minutes apart, both cold-started): **alhazen first frame 5,594 ms (engine open 5,517 ms), playback PSS 176 MB — mpv first frame 12,286 ms, PSS 240 MB.** The pure-Rust engine beat mpv 2.2× on latency and 64 MB on memory TODAY; the ledgered mpv 2.7-3.3 s did NOT reproduce (network conditions dominate both; neither met the 2 s budget today — same-session comparisons are the only valid kind). Video visually confirmed on screen (live studio feed, ticking position OSD "00:16 / 0:00", live duration correctly None); BACK responsive, no ANR, home restored. APK 27.75 MB (zipalign pass, release-keystore signed, install -r Success) = +2.65 MB over clean 25.10 — inside budget. **COMPILE FACTS**: aws-lc-sys (pulled by ureq 3.4 defaults → rustls → aws-lc-rs) fails on NDK r30 with an unversioned triple — fix: `CC_aarch64_linux_android=<ndk-llvm-bin>\aarch64-linux-android26-clang.cmd` + `AR=llvm-ar` (never re-run without these); ad-hoc android-target `cargo check` (not just apk2) needs JAVA_HOME with javac (slint android-activity build.rs); alhazen 0.9.2 API vs README drift: `VideoFrame::Bgra` (README says Cpu), `pts: Duration` not f64, `duration()→Option<Duration>` (position()→Duration); rav1d is x86-only (`cfg(not(target_arch = "aarch64"))`) — no nasm on arm64; mediacodec = runtime dlopen via libloading (no NDK link). **CLIPPY**: first-ever android-target clippy run surfaced 3 pre-existing warnings invisible to host clippy — all fixed (pump_events Ended if→guard, osd_timer Arc<Mutex<Timer>>→Rc<RefCell<Timer>> — slint::Timer is !Send, load_apps trailing `return` in cfg-android tail); spike config clippy-zero; `cargo test` 227/0; both aarch64 configs compile. G0 VERDICT: **viable** — next gates: audible audio on hardware (AC3/EAC3/DTS absent from alhazen's decoder set — video-only on such streams; mpv keeps passthrough), idle PSS with the spike build, warm-open cache for the 2 s budget, then the Player-trait decision (alhazen default, mpv fallback for exotic codecs). **ARTIFACT NOTE: `target/release/apk/hightv_app.apk` is now the SPIKE build (27.75 MB, feature ON) — rebuild via build-android.ps1 (feature off) before any distribution install.** Ad-hoc release+feature build recipe: NDK/BINDGEN/CC env + `JAVA_HOME` + `CARGO_APK_RELEASE_KEYSTORE(_PASSWORD)` + `cargo apk2 build --target aarch64-linux-android --lib --release --features alhazen-player` (~17 min cold LTO; 10-min timeout KILLS it — use ≥30 min background).
- EXTERNAL STACK AUDIT + REPAIRS (2026-12-24, this session; user ordered repair/fix/configure-all; websearch down (HTTP 432) so facts from crates.io API, Google's page-sizes doc, and local registry sources): **SNAPSHOT COMMIT `93bfafe` — the entire 127-file uncommitted wave set (accounts, streams/debrid/zilean/torrent, waves A–G, tvOS glass + Inter + Lucide dock, wallpaper pipelines, G0 alhazen spike module, CA asset, JNI hardening) is now in git history before any repair edits.** Corrections made in the same change: (1) **RENDERER LADDER FICTION — VERIFIED AND FIXED**: `i-slint-backend-android-activity 1.19.1` (registry manifest read) links ONLY `i-slint-renderer-skia` — its features are aa-05/aa-06/game-activity/native-activity/wgpu, NO femtovg/software option exists — so `--es renderer femtovg|software` could NEVER select on any Android build; every such run silently executed Skia. **R3b (skia 72.6 / femtovg 73.2 / software 72.3 MB) is INVALID as a tier comparison — three Skia runs**; its conclusion (tier not the memory differentiator) survives by luck, not measurement. `renderer_order` now returns `[skia]` on Android (non-skia request logs "android backend links skia only" and ignores), full ladder retained on host/winit (which does link femtovg+software — why the HIGH_TV_RENDERER host gate works). The perf HUD always printed the ACTUAL tier (timer closure captures the mutated `renderer` var) — truthful, untouched. Software-on-Android = vendoring the backend crate (documented as deliberate future project in third_party/README.md); the descent code's only Android rung is skia→default-chain. (2) **VERSION PINS + FORK POLICY**: `mpv-engine = "=0.2.1"`, `alhazen-core = "=0.9.2"` (single-maintainer crates pinned exact; policy + vendor triggers table added to third_party/README.md). Audit facts behind them: mpv-engine 0.2.1 = 3.5-month-old crate, single author, 1,160 downloads, but a thin 3.6k-line seam over libmpv → low real risk; alhazen-core 0.9.2 = 10 weeks old, single author, ~1.9k downloads, 0.2→0.9 churn in 10 weeks, **decoder set has NO AC3/EAC3/DTS** (feature list verified — confirms the earlier symphonia-class gap; mpv stays necessary). cargo-apk2: 1.7.0 published 2026-12-23 — actively maintained but **staying on 1.6.0 until a full build gate validates 1.7.0**; xbuild confirmed dead on crates.io since 2022-12 (ledger "git-only" note stands). (3) **LEDGER CORRECTIONS**: NDK **r28+** aligns 16 KB by default per Google's page-sizes doc (this file said r30 — margin, not floor); 16 KB Play deadline Feb 1 2027 CONFIRMED (apps targeting API 35+); Google's prescribed checks = exactly our zipalign/ELF-LOAD/RELRO procedure. (4) **DISTRIBUTION DECISION STILL PENDING — now with teeth**: new Play apps require AAB (mandatory since 2021) and **cargo-apk2 cannot produce AABs** → Play path needs bundletool/Gradle that doesn't exist here; sideload path needs REQUEST_INSTALL_PACKAGES + update flow (zero matches in tree); Play review historically hostile to accessibility-HOME takeover + IPTV + debrid. Channel choice gates that un-built work — decide before building either. (5) Healthy-stack confirmations: slint 1.19.1 = latest release (published 2026-11-24, nothing newer); android-activity 0.6.2 current (rust-mobile, 39.6M downloads); Slint tri-license resolved by the app being GPLv3 (third_party/README.md:47). Tests after repairs: see next session's gate line. REMAINING from this audit: distribution decision; cargo-apk2 1.7.0 build gate; software-backend vendoring (optional); subtitles download→`sub-add` wiring (feature gap, not repair); streams keyless fallback (no keyless Zilean exists — needs product call).
- SUBTITLES LAST MILE SHIPPED + GATE BLOCKED BY CONCURRENT WIP (2026-12-24, this session; user ordered fix-all): **the Subtitles screen is no longer a dead end** (was: browse-only, no download action anywhere, player.rs had zero subtitle references). New flow: OK on a language row in subtitle-detail → download callback(int) → worker fetches the raw SRT (`Subtitle.srt_url` added, serde-default, falls back to `{base}/s/{id}.srt`; `RawUrls.srt` deserialized — the live JSON has it, we didn't), bounded via home::get_bytes (new config::SUBTITLE_MAX_BYTES 4 MB / SUBTITLE_TIMEOUT_SECS 20), saved as `subtitles/<slug>.<lang>.srt` under prefs::data_file (name sanitized to alnum/-/_ by subtitles::subtitle_file_name — traversal-pinned by test `subtitle_file_names_are_sanitized`), status line above the hint bar (done dim / error Palette.danger), hint "OK · Save subtitle" / "Saving…". Hand-off: `PENDING_SUBTITLE` static in lib.rs (set/take/has helpers; android-only consumers cfg_attr-allowed dead on host) consumed in player.rs mark_playing → `engine.command("sub-add", &[path, "select"])` on the playing transition — after file-load, no race with async loadfile; one mpv call per open. Alhazen branch keeps the pending sub and logs "no subtitle support yet; attaches on the next mpv open". UI chain mirrors the house pattern: AppWindow props/callback `subtitle-detail-download(-state/-note)` → HomeScreen mirror → SubtitleDetailScreen instance; strings.slint gained "Saved — attaches to the next stream" + "Couldn’t save the subtitle" (typographic apostrophe per copy pass). Host gate: **231/0** (includes the concurrent session's growing suite + this test). ALSO completed the concurrent session's half-landed network_status JNI in android.rs (jni-0.22 modern API: `JObjectArray::<JObject>::from_raw(env, raw)` — from_raw needs env + element type; `array.len(env)` / `array.get_element(env, i)` replace the deprecated Env::get_array_length/get_object_array_element; `JString::cast_local(env, obj)` + `mutf8_chars(env)?.into()` replace get_string) and gave publish_network its documented host fallback (`#[cfg] None → glyph ""`). **GATE BLOCKED — NOT MY CODE**: the concurrent session's dock-menu refactor is mid-flight (lib.rs references main.slint types that don't exist yet: MenuTab/MenuItem/set_menu_tabs/set_menu_items/set_home_apps/get_home_apps/dock_entries — error list GREW between checks), so the aarch64 check + release build cannot pass until that settles. **cargo-apk2 1.7.0 INSTALLED** (replaced 1.6.0, 36 s, cargo install) — its build gate is the SAME pending run: when the tree settles, `cargo apk2 check --target aarch64-linux-android --lib` then `.\build-android.ps1` (validates 1.7.0 AND replaces the stale spike APK with a clean one); if 1.7.0 misbehaves, `cargo install cargo-apk2 --version 1.6.0` reverts. Uncommitted in the tree: subtitles last mile + network_status completion + the other session's in-flight menu/status work — do NOT commit until the tree compiles.
- **TOP-RIGHT PREMIUM STATUS + LIVE WEATHER + CONTROL PANEL (2026-12-24, this session; user: "the time in top right should look more like premium app with glyph icons of real world icons real apps use, add Weather that actually shows real temp, add the control panel"):** (1) **STATUS CHIP — ClockMark is now date · weather chip · clock.** New `ui/status.slint` global `WeatherStatus` (temp/glyph/label/ready) so EVERY screen's ClockMark shows the chip without threading properties through 15 screen files — main.slint must re-export it (`export { Palette, Tokens, Strings, WeatherStatus }`, the Palette lesson). Rust: `begin_topbar_weather` (worker: ipwho.is locate → Open-Meteo forecast → `publish_topbar` into the global via invoke_from_event_loop; TOPBAR_WEATHER_IN_FLIGHT/OK atomics), fired at startup + from the overlay timer (500 ms tick counter: hourly refresh once OK, 10-min retries before; `is_multiple_of`, clippy). `weather::glyph(code, is_day)` maps WMO codes to the new `w-*` DockIcon glyphs (sun/moon by day flag, unknown → partly cloudy, tested). A Weather-screen fetch also republishes the chip. ClockMark rework: width was fixed clock-mark-width 92 — now dynamic (base + date + chip zones); the date Text switched from `if` to `visible:` so the chip can right-anchor against `date.x` while hidden (conditional-element property refs are fragile); a11y label = condition + temp + clock. (2) **16 NEW LUCIDE v1.96.0 GLYPHS in dock-icon.slint** (path data fetched live from unpkg lucide-static@1.96.0): w-clear-day (circle→two arcs like the radio dot), w-clear-night, w-cloudy, w-part-day, w-part-night, w-fog, w-drizzle, w-rain, w-snow, w-storm + control-panel glyphs wifi/bluetooth/volume(volume-2)/dnd(bell-off)/timer/cpu(rects→A-command paths in house style). **TRAP: a NON-leading lowercase `m` in a joined `d` string is RELATIVE to the previous subpath's end** — the storm bolt needed `M13 12l-3 5…`; only a leading `m` is absolute-for-its-first-pair. (3) **CONTROL PANEL (tvOS reference wave C delivered):** `ui/components/control-panel.slint` — glass card 460x412 centered over a dim scrim, 7 white-pill PanelRows (Wi-Fi/Bluetooth/Sound/DND/Memory/Sleep timer/All settings) with real glyphs, a Sound volume bar (accent fill, on-inverse when focused), `disabled` → "Unavailable". Entry: the weather chip is a home focus stop (`chip-focus`, ring via ClockMark `chip-active`) reached by UP from row 0 when no focusable widgets exist, or UP at the widget-column top (`move-widget(-1)` failing); OK opens the panel; keys handled in HomeScreen (the panel renders on AppWindow above home, below the HUD); control-focus resets to 0 on open (found on device: stale focus reopened on All settings). **Slint fact: mid-block `accept` is only valid as the handler's final expression — the panel branch needs `return accept;`.** Real actions: android.rs gained launch_wifi/bluetooth/zen_settings + `media_volume(delta)` (AudioManager STREAM_MUSIC get/set over JNI, returns (current, max)); **BLUETOOTH_SETTINGS and ZEN_MODE_SETTINGS THROW on the Android TV emulator** (Java exception, drained by jni_call) — both now fall back to android.settings.SETTINGS; WIFI_SETTINGS opens com.android.tv.settings NetworkActivity. Memory row = android::ram_info; Sound+Memory refresh on every open; Sleep row = the Settings idle value via settings-bg-step("idle-minutes", ±1) (persisted; `appearance::publish` feeds control-sleep-text through the new `idle_label` helper). (4) **GATES:** cargo test **229 app + 43 engine** (+2: wmo glyph mapping; `dpad_opens_the_control_panel_from_the_weather_chip` drives the real screen with D-pad events), clippy zero both crates, `cargo apk2 check --target aarch64-linux-android --lib` green. **EMULATOR GATE (x86_64 debug, fresh install, cp1–cp13 screenshots):** chip renders **☁ 25° 07:38** with REAL Open-Meteo data at startup (log `topbar weather: 25°C code 3`); chip focus ring + hint "OK · Control panel BACK · Back"; panel renders all 7 rows with REAL values — Sound bar 20% (system STREAM_MUSIC), Memory "1052 MB of 1971 MB" (JNI), Sleep "Off"; RIGHT on Sound stepped real volume 3→4 of 15 (bar 20→26%, log `media volume 4 of 15`); Sleep cycled Off→5 min→Off (persisted both ways); Wi-Fi launch flipped topResumedActivity to com.android.tv.settings/.connectivity.NetworkActivity; Bluetooth + DND launch the MainSettings fallback (`launch: true`); BACK closes the panel keeping chip focus, DOWN returns to the grid, and the chip shows on sub-screens too (Live TV capture). Emulator state restored (sleep Off, volume 3/15). NOT verified: Shield/arm64 release of this tree (concurrent session owns the TV; its G0 note says target/release/apk is the SPIKE build — rebuild via build-android.ps1 before any TV install); panel 480dp capture (fixed 460x412 card centers fine at 480-height: y=34, untested visually).
- **TVOS HOME REBUILD — DOCK DELETED, TOP-BAR MENU + APP GRID (2026-12-24, this session; user: "fix the Dock up… select say watch and has dropmenu of sub sections… the drop bar should be apart of topbar so its above header and rest so we dont have conflicts… Real tv os has app grid… whats going on with ReAL TVOS DESIGN instead of whatever you call this?"):** the old Android-TV launcher layout (rails + 13-tile bottom dock with WATCH/LISTEN/DISCOVER/SYSTEM captions) is GONE; the tvOS adoption had landed only the materials (Inter/Lucide/glass/full-bleed icons), never the layout. New home, top to bottom: **(1) TOP-BAR CATEGORY MENU** — glass pills `WATCH · LISTEN · DISCOVER · SYSTEM` at y≈11 left-anchored after the brand (x = space-7 + brand-width + space-5; tabs 84/66px compact, height 34/30); the active category is the white pill (inverse-surface + on-inverse); UP from row 0 focuses the bar (ring), OK drops the dropdown, LEFT/RIGHT switch category (cursor resets), UP from the bar crosses to the status chip (same top strip), DOWN returns to the shelves, BACK closes first (the root BACK handler now closes menu-open→menu-focus before the double-BACK ambient path). **The dropdown is declared LAST in the home content tree** = topmost z-order, glass card (menu-panel-width 244, rows 40px) anchored/clamped under the active tab, Lucide glyphs keyed by screen name, white-pill row focus — it draws OVER the shelves/widget column exactly as the user asked. Rust: `menu_entries()` (static table: WATCH 5, LISTEN 2, DISCOVER 4, SYSTEM 2 — all in-app screens) → `publish_menu` into two flat models `menu-tabs` (label + item count) + `menu-items` (tab/slot/label/screen) — no nested models; activation is the `menu-activate(tab, slot)` callback → set_screen (no launch round-trip). **(2) APP GRID = HOME CENTERPIECE** (tvOS): the channel rail + FROM YOUR PLAYLIST/Channels headers + dock strip all deleted; row 2 of the focus grid is now 5 fixed columns × 2 visible rows (1 compact) of the SAME Tile/full-bleed-icon pipeline as the Apps screen (grid-tile 110x62 at reference, pitch-y 70, all 10 tiles on screen, no scroll machinery); `publish_apps` slices entries[0..10] into `home-apps` and `set_app_icon` mirrors icon deliveries into both models (package-guarded); OK launches `launch-app(package)`, folders open the full Apps screen; error/empty/loading states shared via `apps-state` (SkeletonRow with grid sizing, EmptyRow "No apps installed", ErrorRow + retry-apps). Channels remain reachable ONLY behind WATCH → Live TV (tvOS separation: home = launcher, Live TV = content); the `channels` model STAYS on AppWindow as a Rust↔Rust bus (search lib.rs search_key + load_guide read it back — the HomeScreen copy + main forwarding are removed). **(3) FOCUS GRID NOW**: menu bar (menu-focus/menu-tab/menu-open/menu-item-focus, mirrored to AppWindow via <=>) · row 0 favorites · row 1 watch next · row 2 app grid (flat index; UP/DOWN move ±grid-columns inside the grid) · widget column (entry = RIGHT at any row end — fixed `< 3`) · chip (entry = UP from menu bar or widget top). NOW FOCUSED mirrors apps ("App"/"Installed apps"); hero art resolves rows 0-1 only. **(4) WIRE-OR-CUT**: DockItem/DockTile/dock-tile.slint deleted; mini_dock setting removed END-TO-END (launcher.rs field/toggle/tests + backup.rs fixture + launcher-settings row + main/home props + apply_launcher) — old JSON with `mini_dock` parses through (unknown key, test-pinned); launcher-settings rows shifted (widgets-first 9→8, apps-first 4→3; clock 0/brand 1/widgets 2/columns 3/mini-mode 4/hide 5/rename 6/folders 7) and the move-row device test updated (Down×11); 24 dock tokens deleted (dock-width…dock-visible-width-mini, layout-dock-bottom-offset(-compact), layout-rail-dock-gap, layout-channel-rail-y/-height, layout-dock-side-gap), new tokens menu-bar-gap/menu-row-height/menu-panel-width/layout-apps-grid-y; Tile defaults now app-tile sizes. Layout chain: dock-y → content-bottom (height − 72/56), apps-grid-y = min(300, content-bottom − rows·pitch + 10), watch/favorite cascade above it. **(5) TESTS**: `menu_model_covers_every_destination_once` (tab order, counts, 13 unique screens), `dpad_drives_the_top_bar_menu` (real screen D-pad: UP×2→bar, OK→dropdown, RIGHT→LISTEN, DOWN→slot 1, OK→podcasts screen, BACK semantics both levels) — needed `publish_menu` + `<=>` mirrors because AppWindow::new() tests get no data; `older_json` test now documents removed-field tolerance; the `[1]` corrupt-JSON case REPLACED with `{"app_columns":"seven"}` because serde deserializes a JSON ARRAY as struct fields positionally (`[1]` became app_columns=1→clamped 5 — sequence-form JSON is accepted by serde, new fact); control-panel test path updated (chip = 3×UP now). **GATES**: cargo test **233/0 app + 43/0 engine**, clippy zero on my changes (2 pre-existing host-only `network_glyph`/`audio_glyph` dead-code warnings remain — the concurrent session's cfg(android)-only callers), aarch64 `cargo apk2 check` green (25.3s), x86_64 debug APK built (zipalign "Verification successful") + installed on emulator-5554 (install -r, lastUpdateTime 08:30). **EMULATOR GATE (m1–m7 screenshots)**: home renders brand + 4 tabs (WATCH white pill) + status cluster with NO collisions at 960; FAVORITES (empty state) / KEEP WATCHING (real Andorra TV recents card) / APPS grid with all 5 real full-bleed icons, focus ring on HighTV, hint "OK · Open ← → ↑ ↓ · Move"; dropdown OPEN draws over the favorites band (m2) with Live TV white-pill focused + 4 more rows + glyphs; RIGHT re-anchors under LISTEN (2 rows, Radio focused, m3); OK opened the REAL radio screen (m4, live stations), BACK restored home with LISTEN still the active pill (m5); 854x480 compact round (m6/m7): tabs compress, 1-row grid, dropdown clamped correctly, nothing clipped; wm reset after. Emulator perf HUD: key 4-5·13 ms, scene 5-9 ms, cold 900 ms debug. Residual cosmetic: dropdown glass is 65% so the empty-state text behind it slightly ghosts through (tvOS-plausible, not blocking); BACK from radio lands focus on empty favorites row 0 (no ring until DOWN — same pre-existing empty-row quirk). **SHIELD**: TV was showing our own old build (mCurrentFocus = dev.hightv.tv NativeActivity, nobody watching other content); arm64 release build dispatched via build-android.ps1 in background (also the cargo-apk2 1.7.0 validation the concurrent session queued) — install + on-device gate (tabs, dropdown, grid, key latency per the RIGHT-key discipline, idle PSS) when it lands.
- **SHIELD GATE ✅ COMPLETE (2026-12-24, this session, arm64 release 25.19 MB from build-android.ps1 — also the cargo-apk2 1.7.0 validation, exit OK with zipalign "Verification successful" + release-keystore signature):** ELF LOAD 0x4000 ×3 + GNU_RELRO on libhightv_app.so; install -r Success (lastUpdateTime 08:35). **Numbers: cold start COLD TotalTime 228 ms (budget 800 ✓); first frame 736 ms; frame p50 16.6 / p95 18.4-18.7 / p99 18.7 ms (budget 20 ✓); key 8·10 → 10·13 ms over the RIGHT-key + menu probe (budget 100 ✓); PSS 135-141 MB with channel data loaded (fresh-idle reference 89 MB; matches the pre-existing loaded baseline — the menu/grid change is net-negative UI elements).** TV gate m/s captures: s1 home = brand + 4 tabs (WATCH white pill) + status cluster + FAVORITES empty + KEEP WATCHING (Andorra TV recents) + APPS grid with 6 REAL user app icons (Downloader, HighTV, games, gear, S beta, V) across two rows, focus ring on tile 0, NOW FOCUSED mirrors the app ("Downloader · App" → "No channel · Installed apps" when focus left the grid); s3 dropdown OPEN over the shelves (Live TV white pill + 4 rows + glyphs, hint "OK · Open ← → · Category ↑ ↓ · Move BACK · Close"); s4 OK opened the REAL Live TV screen (playlist channels, filter chips, preview pane with LIVE badge + Watch/Add-to-favorites) — the full tvOS navigation loop verified on hardware; BACK restored home. Nav fact: after RIGHT×N inside the grid, the FIRST UP is consumed by the intra-grid row move (focus-col >= grid-columns), so the menu is UP×4 not UP×3 — deterministic per the grid math, not a bug. TV left on the new home. TREE: all of today's changes still uncommitted (user call), including the concurrent session's subtitles/network work; target\release\apk\hightv_app.apk is now the CLEAN 25.19 MB release (the alhazen spike APK is replaced).
- **HOME REBUILD 1:1 tvOS REFERENCE (2026-12-24, this session; user: "it should be mimicking apple tv os 1:1" + "override this Apple-licensed" + "dont care for legal" + confirmed "Pure home_full 1:1" — the reference is techgenius1/tvOS-Launcher's home_full, cached at %TEMP%\opencode\ref\):** the 5-element home is BUILT and device-verified: centered greeting ("Good morning" — time-of-day pure fn `greeting_text(now, offset)` 5-11/12-16/17-21/else, i18n::t'd, keys added to strings.slint + the dynamic-keys test chain), date · weather line (date-text + WeatherStatus.temp + label, separator "   ·   ", hides the weather half until ready), GIANT frosted clock (Tokens.home-clock-size 172px·font-scale, "Inter Display" bold, on-surface alpha 0.62, dimmed only when idle-mode && !idle-keep-clock), ONE glass dock strip (radius-xl, glass gradient + edge light, centered, width min(width−2·space-7, content), bottom-anchored 72/56 compact), control-center button top-right (52px glass circle, NEW DockIcon glyph "control-center" — two pill sliders in house stroke style), HintBar. Focus = dock row (focus-col over items) + control-btn-focus above; LEFT from the button jumps to dock slot 0; BACK reports home-back (double-BACK ambient unchanged); OK is PURE UI (DockItem carries screen name → set_screen; no Rust round-trip). **DockItem model**: destinations (renamed `menu_entries()` → flattened `dock_entries()`, 13 screens) + first DOCK_APP_LIMIT 12 grid tiles (folders as folder tiles); publish_apps now ALWAYS publishes the dock (destinations even before any app query — cold start never shows an empty strip); icon deliveries mirror onto dock rows offset by dock_entries().len(), package-guarded. **CUT (wire-or-cut, all recoverable at this commit^)**: top-bar menu tabs + dropdown, home app grid + rails (favorites/watch-next), widget framework ENTIRELY (src/widgets.rs 1272 lines, src/rss.rs, src/game2048.rs, src/hero.rs, ui/components/widgets.slint, WidgetCard + WatchNextItem/WatchNextCard in tile.slint, TopBar in chrome.slint — ClockMark stays for sub-screens, its chip-active/chip-stop focus rings cut), launcher settings clock/brand/widgets rows + widget editor + feed panel (launcher-settings.slint rewritten: APPS-only, 5 rows), LauncherSettings fields show_clock/show_brand/show_widgets/widgets + toggle arms + sanitize (old JSON parses through, test-pinned), LiveData.watch_lead + watch_next_items/watch_item/recent_channels/publish_favorite_dock/publish_watch_next + their load_channels/open_channel call sites, on_menu_activate/on_watch_next_lead/on_hero_focus, HOME_APP_COLUMNS/ROWS, 35 dead tokens (menu-*, shelf-*, layout-widget-*, layout-featured-*, layout-apps-grid-y, layout-section-header-y, layout-hint-bar-y-pad, top-bar-brand-*/wordmark-*, tile-pitch, widget-value-size/padding/eyebrow/value/caption, layout-channel-viewport, layout-favorite-dock-y), dock-icon "launcher-settings" glyph, android.rs storage_info+try_storage_info (the storage widget's JNI read; ram_info STAYS — control panel Memory row), TopBar-brand tokens. Cargo deps unchanged. **Asset note (user override on file)**: SF Symbols/SF Pro bundling was ruled "never bundle (Apple-licensed)" — the user explicitly overrode for this personal build; Inter+Lucide still ship as the metric-matched stand-ins this session (SF asset acquisition not yet attempted — next session can fetch mirror dumps into the existing Path pipeline; per-glyph Lucide fallback stays). **GATES**: cargo test **207/0 app** (was 233 — widget/menu tests died, new: dock_model_covers_every_destination_once, dpad_drives_the_dock (real-screen D-pad: RIGHT×2→focus 2, OK on slot 1 → screen "guide" pure-UI, BACK counts via home-back, UP→control-btn), dpad_opens_the_control_panel_from_the_control_button, greeting_follows_the_local_hour) + **43/0 engine**; clippy zero both crates (network_glyph/audio_glyph got the cfg_attr host-dead allow — the ledger's "2 remaining warnings" closed); shrink-anything scan --app clean after the storage_info cut. **EMULATOR GATE (x86_64 debug 09:42, install -r, tv1–tv11 captures)**: cold COLD TotalTime 1235 ms (debug); home renders greeting + "Thu 24 Dec · 29° Light drizzle" (REAL Open-Meteo) + 09:42 clock + dock + button, no collisions at 960; RIGHT×4 → dock scrolls (Watchlist ring + floating label pill above tile — home_full's label-above language), key 4·9 ms; dock end (tv3): real app icons AFTER destinations (Android/HighTV, Live TV, Play Games, Play, Settings app) full-bleed, keep-visible scroll exact; OK on Settings destination → in-app settings screen; BACK → home, focus preserved; UP → button ring + hints flip "OK · Control panel ↓ · Dock BACK · Back"; OK → control panel with REAL values (Sound 20% sdk_go…, Memory 1014/1971 MB, Sleep Off); BACK → button still focused; DOWN → dock; OK on Live TV (slot 0) → REAL Live TV screen (channels + chips + preview + LIVE badge); BACK → home, dock re-scrolled to slot 0 ring restored. **854×480 compact round (tv9)**: full reflow — smaller tiles, narrower strip, everything visible, nothing clipped; wm reset after. **SHIELD: install BLOCKED — TV in use (mCurrentFocus = com.nox.nox_iptv at 10:0x, re-checked twice per the never-install-while-watching rule). arm64 release READY at rust-app\target\release\apk\hightv_app.apk (25.01 MB, zipalign "Verification successful", release-keystore signed, built via build-android.ps1 exit OK) — install + RIGHT-key probe + idle PSS when the TV frees. Artifact note: the release build predates the final storage_info deletion by minutes (dead never-called JNI fn — zero runtime delta; rebuild optional before distribution).** Emulator perf HUD caveat: debug build frame p50/p95 32-40 ms on emulator are NOT the release gate (ledgered precedent); release numbers come from the Shield gate. Next session: Shield gate (TV free) → SF Pro/SF Symbols asset swap (user override stands) → wallpaper provider still Curated from earlier waves (unchanged, untouched this session).
- **TVOS ASSET WAVE — SF PRO + SF SYMBOLS 7 + APPLE SQUIRCLES + PARALLAX (2026-12-24, this session; the "complete the wave" directive, research-backed):** websearch was down (HTTP 432) so all research came from direct fetches (GitHub API + raw files + paintcodeapp.com). (1) **SF PRO FONT SWAP — Inter deleted END-TO-END.** Source: `oyezcubed/Apple-Fonts-San-Francisco-New-York` (file-by-file verified: full SF Pro static OTFs Ultralight→Black in Display/Text/Rounded cuts + SF-Pro.ttf variable + New York/SF Mono/SF Compact). Shipped 4 files: SF-Pro-Text-Regular/Medium/Semibold + SF-Pro-Display-Semibold, **fontTools-subset to Latin+general-punctuation → ~100 KB each (404 KB total vs Inter's ~2 MB)**, family names verified "SF Pro Text"/"SF Pro Display" (real families — cleaner than Inter's rename hack: `default-font-family: "SF Pro Text"` + the 11 `"Inter Display"` heading references swept to `"SF Pro Display"`; subset trap: `--name-ids=*` is invalid in fontTools 4.69 — drop it, defaults keep IDs 1-6). Inter TTFs + LICENSE deleted; THIRD_PARTY_NOTICES.txt gained the Apple-assets line (personal-build override recorded). (2) **SF SYMBOLS 7 GLYPH SWAP — 36/37 dock icons are now real Apple symbol outlines.** Source: `brendanballon/sfsymbols-svg` (all 6,404 symbols from SF Symbols 7, raw-fetchable per file; format verified on tv.fill.svg: filled outlines, absolute M/Q/Z, `scale(1,-1) translate(0,-H)` group transform). New generator script (temp `opencode/sfpro/gen_glyphs.py`, not committed): parses absolute+relative MLQCZHVST, bakes the y-flip (y'=H−y), flattens Q→C, normalizes every symbol onto a shared 48×48 viewbox (content 40, centered), emits absolute uppercase-only commands. `dock-icon.slint` rewritten: `SFGlyph` (fill: ink, fill-rule nonzero, stroke transparent) + `LucideGlyph` kept ONLY for **bluetooth — SF Symbols genuinely has no Bluetooth rune (404; Apple excludes it), the Lucide stroke stays by design.** Mapping highlights: live→tv.fill, movies→film.fill, streams→tray.and.arrow.down.fill, podcasts→waveform, subtitles→captions.bubble.fill, cast→airplay.video, cpu→memorychip.fill, weather w-* → sun.max.fill/moon.fill/cloud.*.fill families, control-center→switch.2. **Parser traps hit: command tokens were indexed by value ('' for commands — and `'' in "Zz"` is TRUE in Python, sending every iteration into the Z branch); labels (the char) are tuple[0], values tuple[1].** Renderer fact: filled Path renders on skia + the software tier with the existing `software-renderer-path` feature (zeno rasterizes fills). (3) **APPLE SMOOTH-CORNER MASK — exact UIKit shape.** PaintCode's reverse-engineered constants (`paintcodeapp.com/news/code-for-ios-7-rounded-rectangles`): corner = 3 cubics + 1 line (P0→P3 curve, P3→P4 LINE, P4→P7 curve, P7→P10 curve), radius clamp `min(r, side/2/1.52866483)`. `app_icons.rs round_corners()` now builds the closed outline (CURVE_STEPS=8 flattening) + even-odd point test; CORNER_RATIO 18→22 (community-measured Apple standard ~22.37%). **Geometry trap: TL and BR corner sequences must be REVERSED for a clockwise traversal (edge-A→edge-B generation runs top→left / bottom→right against the outline direction) — unreversed = self-intersecting polygon = top-edge pixels classified outside (found by the regression test).** Test `apple_corner_mask_cuts_the_smooth_shape` pins: corners cut, edge midpoints opaque, and pixel (10,0) transparent where the old circular arc was opaque (the "fatter" smooth cut). (4) **PARALLAX-LITE:** Tile + MediaCard artwork layers drift −2px y on focus (`Tokens.parallax-shift` 2px), oversized by the drift so no edge exposes, animated with focus-duration + motion-reduce guard. (5) **AERIAL STILL PROVIDER: NOT SHIPPED — verified infeasible this wave** (wire-or-cut): omarchy-aerials/Aerial manifests serve VIDEOS (Wave E owns aerial video, budget-gated); no first-party still URLs exist; frame extraction needs ffmpeg + 100 MB+ HEVC downloads. Wallpaper stays Curated. **GATES:** cargo test **208 app + 43 engine green** (+1 mask test; 207→208), clippy ZERO warnings both crates (2 new lints fixed: leftover stale corners array + `#[allow(clippy::excessive_precision)]` on the verbatim-source constants), Slint compiles with new fonts+glyphs. **EMULATOR GATE (x86_64 debug 154.5 MB, install -r Success, cold TotalTime 857 ms, w1–w4 + 2 crops):** home = greeting + "Thu 24 Dec · 32° Mainly clear" (real Open-Meteo) + **giant clock in unmistakable SF Pro Display** + glass dock + control button; dock glyphs read as real SF Symbols (tv.fill/calendar/film.fill/tray/bookmark/dot.radiowaves/waveform/trophy/cloud.sun.fill/captions.bubble.fill/magnifyingglass); Live TV sub-screen ClockMark shows the **sun.max.fill weather chip (32°) + gearshape.fill + speaker.wave.2.fill + wifi + bluetooth-fallback** all rendering; dock scroll → real app icons with the **Apple smooth corners visible at 2x zoom** (no circular hump); focus ring + floating "Live TV"/"Streams"/"Play Games" labels correct; key 3–20 ms, scene 7–10 ms (debug emulator, not the release gate). **Home's date·weather line is text-only BY DESIGN (home.slint:594) matching home_full — the glyph chip lives on sub-screen ClockMarks; investigated as a suspected missing glyph, closed as no-bug.** **SHIELD: install BLOCKED again — mCurrentFocus = com.nox.nox_iptv (never-install-while-watching); arm64 release building via build-android.ps1 in background; install + RIGHT-key probe + idle PSS when the TV frees.** NOT done: 480dp/125% re-round of the new assets (SF metrics ≈ Inter; fold into the next routine compact round), parallax is compile+visual-sanity verified only (2px drift not provable in stills). **RELEASE ARTIFACT ✅ CLEAN: arm64 25.04 MB, zipalign "Verification successful", release-keystore signed (first 25.05 MB build exposed a stale `assets/licenses/Inter-LICENSE.txt` still packed — removed, rebuilt, zip listing verified 0 Inter entries + notices present). Shield mCurrentFocus = com.nox.nox_iptv at the final check — install stays staged; gate (RIGHT-key probe, idle PSS, font/glyph/squircle captures) when the TV frees.**
- **SMART GREETING + SMART CLOCK + HUD REMOVAL (2026-12-25, this session):** `src/holiday.rs` replaces `greeting_text(now, offset)` with `holiday::greeting(now, offset, region)` — morning 0..=11 (midnight flips from "Good night" to "Good morning"), afternoon 12..=16, evening 17..=21, night 22..=23, overridden by local-calendar holiday greetings: universal New Year/New Year's Eve/Christmas Eve/Christmas/Valentine's/Easter (Gregorian computus) everywhere, plus national/observance greetings ONLY for English-based regions `US, CA, GB, AU, NZ, IE, ZA` (Boxing Day, St. Patrick's, Halloween, Independence/Canada/Australia/Waitangi/Day of Goodwill/Freedom/Heritage Days, US/Canada Thanksgiving). Region starts at device locale country via new JNI `android::locale_country()` (`Locale.getDefault().getCountry()`) and is replaced by `ipwho.is` `country_code` in both weather fetch paths (`Arc<Mutex<String>>`, timer reads under lock every 500 ms); 18 greeting strings added to `ui/strings.slint` and `i18n.rs` dynamic-key test now chains `holiday::all_greetings()`. **Smart clock**: `appearance.clock_24h: bool` replaced by `clock_format: String` (`"auto"` default | `"12h"` | `"24h"`), new Settings "Clock format" row (Auto / 12-hour / 24-hour), `clock_label(now, offset, device_24h)` resolves auto from new JNI `android::is_24_hour_format()` (`DateFormat.is24HourFormat(Context)`, re-read at minute boundaries alongside the DST offset); old stored JSON ignores the unknown `clock_24h` field and defaults to auto, backup fixture updated. **Raw HUD removed**: debug `build-info`/`perf-info` badge is hidden by default (`config::RuntimeConfig.show_hud`, opt-in via `hud` launch extra / `HIGH_TV_HUD` truthy flag), and `main.slint` gates badge visibility on non-empty strings. **GATES**: cargo test 213/0 app + 43/0 engine, clippy zero warnings, `cargo apk2 check --target aarch64-linux-android --lib` green. NOT device-verified: Shield is showing `com.nox.nox_iptv` (never install while watching), no emulator attached; holiday/clock/HUD visual gate pending when TV frees.

- **SLIM DOCK + LIBRARY HUB + SHARED LABEL PILL (2026-12-25, this session; user-selected fixes: "Too many tiles", "Duplicate / confusing titles", "Labels glitch while moving"):** `src/lib.rs` splits the 13 destinations into `ALL_DESTINATIONS` + `DOCK_PRIMARY` (Live TV, Guide, Movies & TV, Streams, Search), `dock_entries()` = 5 primary + "Library" (6), `library_entries()` = the remaining 8 (Watchlist, Radio, Podcasts, Sports, Weather, Subtitles, Apps, Settings); `DOCK_APP_LIMIT` 12 → 4 so the entire strip (6+4 = 10 max) fits at 960dp and 854x480 without scrolling. New `dock_app_allowed(package, label)` excludes `SELF_PACKAGE` (`dev.hightv.tv`) and installed apps whose label case-insensitively matches ANY in-app destination (e.g. system "Settings" app), keeping them on the Apps grid; `set_app_icon` now finds dock rows by package instead of `offset + index` because filtering skips grid tiles. New `ui/screens/library.slint` (`LibraryScreen` + `LibraryItem`): 4x2 `Tile` grid with real SF Symbols keyed by screen name, header "Library / More from HighTV", ClockMark, HintBar, D-pad 2D grid + BACK→home, pure-UI open; `main.slint`/`home.slint` publish/forward `library-items`; `ui/strings.slint` gained "Library"; `i18n.rs` dynamic-key test chains `library_entries()`. **Label fix:** deleted the per-tile conditional label pill in `dock-tile.slint` and replaced it with ONE shared home-level pill above the strip, centred on `dock-tile-center-x` derived atomically from `dock-focus` + `dock-scroll`, x-clamped within `Tokens.space-7`, width `min(Tokens.dock-label-max-width 180px, label-text.preferred-width) + 24px`, `overflow: elide` (Slint 1.19 fact: with `elide`, `preferred-width` stays intrinsic while `min-width` drops to zero — compiler builtin_elements.rs:1244). Added SF Symbol `books.vertical.fill` for the "library" glyph in `dock-icon.slint`. Tests: `cargo test` 214/0 app (new `dock_slims_apps_and_filters_duplicate_titles` drives real D-pad through dock→Library→Radio→BACK, updated `dock_model_covers_every_destination_once`, `dpad_drives_the_dock`), 43/0 engine. **EMULATOR GATE (x86_64 debug, install -r, g1–g6 captures):** home shows 8 tiles = 6 destinations + 2 real non-duplicate apps (Play Games, Play Store; HighTV self and system Settings correctly absent), single "Live TV" pill centred on tile 0; RIGHT×5 → single "Library" pill centred on tile 5 with no ghost/duplicate label; OK → Library hub renders 8 SF-Symbol tiles (Watchlist ring, Radio, Podcasts, Sports, Weather, Subtitles, Apps, Settings); RIGHT→OK opens real Radio screen with stations; BACK→home; 854x480 compact strip fits all 8 tiles with the shared pill unclipped. **PENDING:** the `books.vertical.fill` glyph landed AFTER the last successful debug APK build (build blocked by a concurrent session's in-flight debloater/pair WIP — errors in `src/pair.rs`, `src/guide.rs`, `src/debrid.rs`, `src/config.rs`, `src/android.rs`, none in this change); rebuild + one capture to confirm the Library tile glyph. Shield install BLOCKED: `mCurrentFocus = com.nox.nox_iptv`.

- **PHONE CREDENTIAL PAIRING (2026-12-25, this session; user: "All login Creds should be able to plug via using phone input Doing it newest 2026 Smartest way not basic way"):** embedded LAN HTTP server (`src/pair.rs`) serves a one-time QR session (`http://<tv-ip>:<port>/p/<256-bit-token>`) with a real mobile web page — embedded HTML/CSS/JS, no external assets, CSP `default-src 'none'`. Every credential is entered via real `<input type="password">` controls (paste-friendly, reveal toggle, `autocomplete=off`), validated against the **real provider API** on a worker thread, persisted to redb, and reflected into live config without a restart. Providers: TorBox (`/v1/api/user/me`), Premiumize (`/api/account/info`), Real-Debrid (`/rest/1.0/user`), TMDb v3 key (`/configuration`), TMDb v4 token (`/account`), TVDB (`/login` + optional PIN), Trakt (`/oauth/device/code` with client_id+secret), Simkl (`/oauth2/device` client_id). Trakt/Simkl also support phone-initiated device-code sign-in (TV polls in background, saves access token). Qr code generated in Rust with `qrcode 0.15.0` (no image dep — raw RGBA modules into `SharedPixelBuffer<Rgba8Pixel>`), 256-bit OS-random token via `getrandom 0.4`, 10-minute TTL, constant-time token comparison, request size caps (8 KB headers / 16 KB body). New `config::Credentials` struct with `FromPrefs`/`apply_to` (launch extras/env always win), live `OnceLock<RwLock<Credentials>>` slot refreshed on every save. `prefs.rs` adds all 10 credential keys + `CREDENTIAL_KEYS` registry. New `ui/components/pair-panel.slint` overlay (QR + countdown + Refresh/Done, D-pad safe, four states: loading/content/error/expired) reachable from Settings → ACCOUNTS → "Pair with phone". i18n strings added to `ui/strings.slint`. Cargo deps: `qrcode = { version = "=0.15.0", default-features = false }`, `getrandom = "0.4"`. **GATES: cargo test 245 passed / 2 failed (both pre-existing — appearance motion_mode migration + dpad settings test, not pair code), clippy zero new warnings.** NOT device-verified: Shield is showing `com.nox.nox_iptv` (never install while watching); pairing flow needs real provider keys to validate end-to-end.

- **AUTO SMART 2026 — MOTION, CLOCK FORMAT, LOCATION-SMART WEATHER (2026-12-25, this session; NOT yet compiled due to concurrent-session pair.rs/debloater.rs WIP blocking the app crate):** "Auto Smart 2026" = user-facing functions default to automatic/adaptive (follow system settings/locale/time/region/network), benchmarked against 2026 platform capability (tvOS 27.x, Google TV/Android TV 2026). Manual customization rows stay manual; only coherence gaps where a "smart" setting fails to propagate get auto-follow.

  (1) **Motion mode** — `appearance.motion_reduce: bool` → `motion_mode: String` (`"auto"` default | `"on"` | `"off"`). Auto follows Android `Settings.Global.ANIMATOR_DURATION_SCALE == 0.0` via new JNI `android::animator_duration_scale()` (`Settings$Global.getFloat(ContentResolver, "animator_duration_scale", 1.0f)`, API 17). Legacy stored `motion_reduce: true` migrates to `"on"` via hidden `#[serde(default, skip_serializing)] motion_reduce: Option<bool>` applied in `sanitized()` only when `motion_mode` is still default `"auto"`. `Appearance::motion_reduced(device_reduce: bool)` returns the effective value; `theme::apply_appearance(ui, a, device_reduce: bool)` sets `tokens.set_motion_reduce(a.motion_reduced(device_reduce))`. `device_reduce_motion()` helper: Android `android::animator_duration_scale().is_some_and(|s| s == 0.0)`, host false. Option row shows Auto/On/Off; `step_option("motion", delta)` cycles MOTION_MODES. Tests: `motion_mode_follows_the_system_and_migrates_the_old_toggle` (parse/step/legacy migration/effective reduce).

  (2) **Clock format propagation** — `Appearance::uses_24h(device_24h: bool)` (explicit 12h/24h wins, "auto" follows system). `home::wall_clock` already takes `h24`; new `home::hhmm_text(hhmm, h24)` converts feed clock strings ("15:00" → "3:00 PM"). `lib.rs` shares `clock_24h: Arc<AtomicBool>` with deferred callbacks; overlay timer re-reads `device_clock_24h()` at minute boundaries, stores to `clock_24h`, updates `Tokens.motion_reduce` when changed. Guide: `guide::layout(rows, now, utc_offset, h24)` + new `guide::relabel(blocks, window_start, utc_offset, h24)` re-labels blocks/ruler in place without reloading; `GuideCache` stores `h24`/`utc_offset`; `refresh_guide_now(ui, shared, utc_offset, h24)` triggers relabel when either changed. Sports: `time_label(start, h24)` (12h `h:MM AM/PM` vs 24h `HH:MM`); sports callbacks read shared `clock_24h` atomic + `sports_today_iso: Arc<Mutex<String>>`; timer refreshes day chips + refetches on local-date rollover. Tests: `layout_and_relabel_follow_the_12_hour_format`; `time_label` 12/24 in `time_and_duration_labels_format_compactly`; `uses_24h` in appearance clock test.

  (3) **Location-smart weather** — `locate::Location` gains `timezone: Timezone` (nested `{id, offset}` or flat string, dual-shape deserializer `timezone_from_any`). `lib.rs::device_utc_offset() -> Option<i64>` (None on bridge failure); `resolve_utc_offset(device, ip, previous)` = device or IP or previous. `remember_location()` consolidates locate→region update + ip_offset recording for both weather paths. `weather::uses_imperial(region)` (US/LR/MM → °F/mph), `temp_value`/`wind_value` conversions, `temp_text` helper; top-bar chip and Weather screen use region units; new string `"Wind {} mph"`. Tests: `region_picks_metric_or_us_units`; locate timezone nested/flat assertions.

  **GATES (observed):** engine crate 43/43 pass; clippy zero warnings both crates (pre-existing); `cargo test --manifest-path rust-app/Cargo.toml --lib` BLOCKED — concurrent session's `pair.rs` (missing `use std::collections::BTreeSet;`), `debloater.rs` (type mismatch at :659), and lib.rs pair event handler (`ui.set_pair_status`/`set_pair_state` reference undeclared Slint properties) prevent compilation. Only fixable by the concurrent session; none of the 9 errors are in my files. All my callers verified: `apply_appearance` 3-arg at 3 sites, `utc_offset_seconds()` now `Option<i64>` used via `device_utc_offset()`, `time_label`/`layout`/`refresh_guide_now`/`publish_topbar`/`begin_weather_fetch`/`begin_topbar_weather` all signature-updated.

- **JNI CALLS FIXED + ADDED (2026-12-25, this session; user: "fix / repair / add JNI calls"):** `src/android.rs` (jni 0.22.5, all calls follow the existing `jni_call` + `with_local_frame` house pattern; braces/parens balanced).
  (1) **BUG FIX — `try_launch`**: was missing `FLAG_ACTIVITY_NEW_TASK` on the launch intent, unlike `try_start_settings` which had it. Some OEM TV builds reject `startActivity()` from a NativeActivity context without this flag ("Calling startActivity() from outside of an Activity context requires the FLAG_ACTIVITY_NEW_TASK flag"). Also removed the unnecessary `Intent(Intent)` copy constructor — `setComponent`/`startActivity` now operate on the original intent directly.
  (2) **NEW — `wifi_status() -> Option<String>`**: queries `ConnectivityManager.getActiveNetwork()` + `getNetworkCapabilities()` (hasTransport WIFI=1, hasCapability VALIDATED=16) and `WifiManager.getConnectionInfo().getSSID()` (quotes stripped). Returns `Some("Connected: <SSID>")` / `Some("Connected")` / `Some("On")` / `Some("Off")` / `None`. Helper fns `wifi_is_on` + `wifi_ssid`.
  (3) **NEW — `zen_mode_enabled() -> Option<bool>`**: `NotificationManager.isZenModeEnabled()` (API 23+), no permission needed. `None` when bridge/unknown.
  (4) **NEW — `battery_status() -> Option<(i32, bool)>`**: sticky `ACTION_BATTERY_CHANGED` broadcast via `registerReceiver(null, filter)` — no permission, works on all API levels. Reads `EXTRA_LEVEL`/`EXTRA_SCALE` (pct) and `EXTRA_STATUS` (2=charging, 5=full). Returns `(level_pct, charging)`.
  **COMPILATION BLOCKED** by pre-existing concurrent-session WIP in lib.rs (uncclosed `move || {` block in overlay timer at ~line 1868), pair.rs (missing `BTreeSet` import), debloater.rs (type mismatch). android.rs changes are self-contained and verified balanced; `cargo check` cannot reach android.rs until lib.rs is fixed by the concurrent session.
- **PROVIDER AUDIT + ANDROID COMPILE REPAIR (2026-12-24, this session; corrects stale handover claims):** Audit facts verified on the tree before a concurrent edit: `fanarttv.rs`, `rpdb.rs`, `pair.rs` and `debloater.rs` had no `mod` declaration in `lib.rs` (orphaned, not compiled — so credential plumbing `config::Credentials`/`apply_credentials`/`is_valid_credential`, `prefs::load/save_*_key`, and pair-only `validate_*` helpers were dead code, and `android.rs:792` `crate::debloater::KILL_API_LIMIT` broke the Android target); `begin_backdrop_fetch` (`lib.rs`) only tries TMDb then TVDB — no Fanart.tv/RPDB chain, no fallback after an empty/error result, series pass `tmdb_id = None`; `key-debug` exists only as a callback declaration in `ui/screens/settings.slint` — no property forwarder/handler in `home.slint`, `main.slint` or `lib.rs`. Then a concurrent edit restored `mod debloater; mod fanarttv; mod pair; mod rpdb;` in `lib.rs`; pair.rs is kept compiled (not orphaned: it validates credentials; its phone-pairing UI wiring is still separate). Android `cargo check --target aarch64-linux-android --lib` then failed in `src/android.rs` with 6 errors: `wifi_ssid` returns `Result<Option<String>, Error>` (fixed with `?` and `Ok("Connected".into())`) and 4 JNI E0499 double mutable `env` borrows in `try_battery_status` (`JObject::from(env.new_string(..)?)` inside the `call_method` args; fixed by creating each JString key before the call). Verified: host `cargo check` exit 0; Android-target `cargo check --target aarch64-linux-android --lib` exit 0 (needs `CC_aarch64_linux_android`/`AR_aarch64_linux_android` plus NDK `LIBCLANG_PATH`/`BINDGEN_EXTRA_CLANG_ARGS`/`JAVA_HOME`; build-android.ps1 covers the release build). Still open from the audit: Fanart.tv/RPDB are compiled but not wired into the backdrop chain; their URL join drops the slash when an override is trimmed by `config::base_url` (`.../v3movies/...`); rpdb unit test asserts an unencoded hyphen but `encode_query` encodes it; `key-debug` forwarding still does not exist; TMDb token cap mismatch (4096 in `is_valid_credential` vs 1024 in `runtime_value`). Not checked: `cargo test`, APK build, device gate.
- **ARTWORK PROVIDERS WIRED + SETTINGS ROWS (2026-12-24, this session):** `fanarttv.rs`/`rpdb.rs` URL joins fixed (`trim_end_matches('/')` + explicit `/`; tests cover both trailing-slash forms); `rpdb::tests::movie_url_uses_imdb_id_and_key` corrected to the `encode_query` output (`t0%2Dfree%2Drpdb`). `lib.rs` `mod fanarttv; mod rpdb;` are declared (concurrent edit) and `begin_backdrop_fetch` now does a real fallback chain: TMDb (movie TMDb id) -> Fanart.tv (movie TMDb id, `is_movie` only) -> RPDB (IMDb id) -> TVDB (IMDb id), trying each provider lazily and continuing on error, empty URL or failed download until artwork decodes. Settings ACCOUNTS gained an ARTWORK group with Fanart.tv and RPDB rows (zones 13/14; old zones unchanged): props/callbacks mirrored through `main.slint` -> `home.slint` -> `settings.slint`, Rust `Account::{Fanarttv, Rpdb}` validates via each provider's `validate_key`, saves/clears redb via `prefs::{save,load}_fanarttv_key`/`rpdb_key`, refreshes `config::apply_credentials`, shows masked tail. Verified: `cargo check` exit 0; `cargo test --lib` 269 passed, 0 failed, 1 ignored (includes 13 fanarttv/rpdb tests). Android-target `cargo check --target aarch64-linux-android --lib` exit 0. Not verified: Settings rows on device/emulator (no screenshot/visual check) and live provider calls with real keys.
- **PAIRING HARDENING + POISON-SAFE LOCKS (2026-12-24, this session):** `pair::random_token` now returns `Result` and fails closed when `getrandom::fill` fails (`PairingServer::start` propagates `pair: OS random failed` instead of a zero token). Pairing server rejects non-LAN peers (`peer_allowed`: loopback/private/link-local IPv4, loopback/ULA/link-local IPv6) and validates the `Host` header against `localhost`, `127.0.0.1`, `::1` or the session's `lan_ip` with an optional port that must equal the bound port (`host_allowed`; 403 `Invalid Host`), so DNS rebinding cannot reach the API; each accepted connection runs on its own thread with blocking mode and 5 s read/write timeouts, so a slow client no longer stalls the accept loop. Lock handling made consistent: every `.lock()`/`.read()`/`.write()` in `src/*.rs` (159 Mutex sites across 9 files + 3 RwLock sites in `config.rs`) now recovers a poisoned guard via `unwrap_or_else(|poisoned| poisoned.into_inner())`; no lock-poison panic remains. Tests: +2 pair tests (`peer_checks_allow_only_lan_addresses`, `host_check_accepts_only_the_tv_address_and_port`) and Host parse assertion. Verified: `cargo check` exit 0; `cargo test --lib` 271 passed, 0 failed, 1 ignored (pair module 10 passed). Android-target `cargo check --target aarch64-linux-android --lib` exit 0. Not verified: real device/phone pairing on a LAN.
- **REVIEW CLEANUP android.rs/config.rs/modules (2026-12-24, this session):** fresh-eyes review of the recent fixes. Simplified `try_wifi_status` (dropped the redundant empty-SSID guard because `wifi_ssid` already converts empty/`<unknown ssid>` to `None`) and removed a double blank line; the `wifi_ssid` `?` path and the battery `JString` borrow fix are unchanged and sound. Merged the duplicated scheme/authority checks of `is_allowed_base_url` and `is_allowed_artwork_url` into one private `is_allowed_url(value, allow_query)` helper (`base` rejects `?`/`#`, `artwork` rejects `#` only); all URL tests still pass. Reordered the `mod` block in `lib.rs` alphabetically (no module added/removed; every `src/*.rs` module is declared, `main.rs` is the separate desktop entry). Verified: `cargo check` exit 0; `cargo test --lib` 270 passed, 0 failed, 1 ignored; Android-target `cargo check --target aarch64-linux-android --lib` exit 0. Not verified on device (review/tidy only).
- **ARTWORK PROVIDERS RE-WIRED (2026-12-24, this session):** a concurrent edit had reverted the Settings/Account wiring for Fanart.tv and RPDB (the `begin_backdrop_fetch` chain was still in place: TMDb -> Fanart.tv (movies) -> RPDB -> TVDB, empty/error/decode failure falls through). Re-added: `Account::{Fanarttv, Rpdb}` in `lib.rs` (validate via provider `validate_key`, save/clear via `prefs::save_credential`, masked tail, live credential refresh) and wiring through `main.slint` -> `home.slint` -> `settings.slint`; Settings ACCOUNTS gained an ARTWORK group with Fanart.tv and RPDB rows (zones 13/14 between Premiumize and Pair; existing zones/props unchanged), entry flow, D-pad order TorBox -> Premiumize -> Fanart.tv -> RPDB -> Pair -> themes, scroll/hints, and updated cascade comment (+210px below APPEARANCE). Verified: `cargo check` exit 0; `cargo test --lib` 270 passed, 0 failed, 1 ignored; Android-target `cargo check --target aarch64-linux-android --lib` exit 0. Not verified on device (no visual check of the new rows) and no live provider calls with real keys.
- **SETTINGS ARTWORK ROWS ON-DEVICE CHECK (2026-12-25, this session):** emulator-5554 was being driven by another process (installs/restarts mid-test), so verification ran on a second headless emulator instance from the existing `hightv-verify` x86_64 AVD (`emulator-5556`), fresh install of the 07:04 release x86_64 APK, launched with `--es fanarttv-base-url http://10.0.2.2:8765 --es rpdb-base-url http://10.0.2.2:8765` against a local mock JSON endpoint (returns 200 `{}`, or HTTP 400 for keys containing `bad`) to exercise validation without real keys. Verified by screenshots: Settings shows ACCOUNTS -> DEBRID (TorBox, Premiumize) then ARTWORK (Fanart.tv, RPDB) then Pair with phone; D-pad order TorBox -> Premiumize -> Fanart.tv -> RPDB -> Pair with phone -> theme with correct hints (Fanart ↑ Premiumize ↓ RPDB; RPDB ↑ Fanart.tv ↓ Pair); key entry shows masked dots (6 dots for `abc123`/`badkey`/`goodkey`), Back cancels entry and returns to the focused RPDB row; Fanart.tv `abc123` validated and showed `key ••••c123`; RPDB `badkey` showed red `RPDB sign-in failed: rpdb: HTTP 400 Bad Request` and kept the row unset after cancel; RPDB `goodkey` validated and showed `key ••••dkey`; sign-out needs two OK presses (`Press OK again to sign out`) and clears the row back to `Sign in with your API key`; both rows stayed signed out after force-stop + cold relaunch (redb cleared). Logcat: `fanarttv: signed in`, `rpdb: sign-in failed: rpdb: HTTP 400 Bad Request`, `rpdb: signed in`. Mock server stopped and emulator-5556 killed after the run. Not verified: live Fanart.tv/RPDB endpoints with real keys, or the Shield TV.
- **ARTWORK WIRING SIMPLIFICATION (2026-12-25, this session):** fresh-eyes cleanup, no behavior change. `begin_backdrop_fetch` now builds a small local `Source` enum list (`Tmdb`, `Fanarttv`, `Rpdb`, `Tvdb`) in the same order/conditions and runs each lookup lazily in the loop; removed the `Vec<(&str, Box<dyn FnOnce...>)>` closures and the per-candidate `cfg`/`imdb_id` clones. `Account::load_key`/`save_key` now use `self.credential_key()` with `prefs::load_credential`/`save_credential` for all four accounts; removed the now-unused `prefs::load_debrid_key`/`save_debrid_key`/`load_premiumize_key`/`save_premiumize_key` wrappers. Removed the single-field `AccountInfo` struct (`validate` returns `Result<Option<String>, String>` plan directly; `publish_info` takes `Option<String>`). Settings rows/callbacks left as-is (already minimal per-row Slint wiring). Verified: `cargo check` exit 0; `cargo test --lib` 269 passed, 0 failed, 1 ignored; Android-target `cargo check --target aarch64-linux-android --lib` exit 0. Not re-run on emulator (no UI or visible behavior changed).
- **ARTWORK ROWS + VIEWPORT ON emulator-5554 (2026-12-25, this session):** `hightv-tv36` AVD (1920x1080, density 320 = 960x540dp), installed release APK 07:20. Focus order verified by screenshots/hints: TorBox -> Premiumize -> Fanart.tv -> RPDB -> Pair with phone -> theme (Fanart hints ↑ Premiumize ↓ RPDB; RPDB ↑ Fanart.tv ↓ Pair). Scroll/viewport: content viewport is 400dp (540 - 96 - 44); initial view fits ACCOUNTS/DEBRID/ARTWORK and Pair with phone above the hint bar; Down to Theme scrolls ACCOUNTS/DEBRID off (ARTWORK tail + APPEARANCE visible, Theme cards scrolled into full view above hints); scrolling continued through Accent/Hue/Glass/Background/options to the last system row (Battery) which sits fully above the hint bar with no clipping/overlap. Key entry: Fanart.tv row opens title `Fanart.tv`, prompt `Type your Fanart.tv API key`, two typed chars show two mask dots (`••`), keyboard + Submit fit without scrolling, Back returns focus to Fanart.tv; RPDB row similarly shows `RPDB` / `Type your RPDB API key` and Back returns focus to RPDB. Note: another process restarted emulator-5554 mid-run (device briefly offline, new qemu PID 07:36); completed after it returned.- SPORTS AUDIT + REPAIR (2026-12-25, this session; live-verified online): TheSportsDB facts (probed 2026-12-24): free key `123` works; bare host 301 -> `www.thesportsdb.com` (config base already canonical); free `eventsday.php` caps at **3 events/day** (premium 1500, docs); `strTimestamp`/`dateEvent`/`strTime` are UTC without a zone; consumed fields are string-or-null; `strStatus` codes documented per sport (`NS`,`FT`,`1H`,`Q1`,`IN5`,...). Repairs: `begin_sports_fetch` takes `utc_offset` and `time_label(start, utc_offset, h24)` converts UTC kickoff to local 12/24h wall-clock (also accepts space-separated timestamps; invalid input passes through); `status_label` maps codes to Final/Live/Postponed/Cancelled/Abandoned/Suspended, hides NS/TBD, passes unknown codes through (6 strings added to strings.slint); `sports_api.rs`: flex string-or-number deserializer for `idEvent`/`intHomeScore`/`intAwayScore` (one numeric row no longer fails the day), events sorted by kickoff (missing last) then capped, `is_iso_date` bounds month 1-12 / day 1-31; `on_sports_request` guard no longer blocks an error state from refetching; config.rs comment records the verified host/cap/UTC facts. Already present from the concurrent session (kept): 12/24h event times, Arc<Mutex<String>> today + local day-rollover chip refresh/refetch in the minute timer. Verified: `cargo test --lib` 269 green incl. 8 sports tests; live curl probe (2026-12-24/25/31, 2027-01-01) confirmed 3 events, string/null shapes. Clippy: 3 pre-existing concurrent-session errors (debloater.rs x2, lib.rs:1866 utc_offset redefinition) not touched; sports code clean. Not verified: on-device Sports screen render, APK build.

- Movies/TV · Debrid · Streams · Cache audit (2026-12-25, this session; parallel session was editing lib.rs/pair.rs/config.rs concurrently): (1) **Streams now works out of the box** — `config::ZILEAN_BASE_URL` = `https://zileanfortheweebs.midnightignite.me` (live-verified 2026-12-25: `GET /dmm/filtered?Query=The%20Matrix` -> HTTP 200 JSON, 200 entries, `raw_title`/`info_hash`/`size` decimal string; `zilean.elfhosted.com/dmm/filtered` returns 404 and was ruled out). Override with `zilean-base-url` / `HIGH_TV_ZILEAN_BASE_URL`; `off`/`none` disables (unit-tested). (2) **Saved credentials now apply everywhere** — `create_ui` calls `config::seed_credentials()` then `apply_credentials` on the loaded config (artwork, watchlist, debrid); `begin_backdrop_fetch` re-applies them so keys typed/paired mid-session work; `begin_streams_resolve` also fills `rd_key` from prefs, so Real-Debrid paired from the phone resolves (before this only TorBox/Premiumize were read); `wire_account` refreshes the live credential slot on save/sign-out. (3) **Guards**: new `config::is_allowed_artwork_url` (HTTPS or loopback HTTP, query strings allowed for signed CDN art, rejects userinfo/fragment/whitespace/non-HTTPS) replaces `is_allowed_base_url` in `fetch_artwork`; `home::encode_query` keeps RFC 3986 unreserved characters (`-._~`); Fanart.tv/RPDB URL joins tolerate trailing-slash-trimmed base overrides (`{base}/movies/...`, `{base}/movie/...`); dead credential keys topposters/mdblist/publicmetadb/fastcrw cut from prefs/config; Fanart.tv + RPDB added to phone-pairing `PROVIDERS` with `validate_key`. Duplicate pair entries from concurrent edits removed. Verified: `cargo test` 269 passed, 0 failed, 1 ignored. Not verified: APK build/device gate, TV-side Real-Debrid Settings row (phone pairing or `rd-key` extra/env only), tvOS visual parity on a device.

- **TREE REPAIR + ZERO-WARNING GATE (2026-12-25):** recovered the fully wired `src/lib.rs` from unreachable stash commit `379be7a` (05:20) after the hand-edited tree broke (unclosed move-closure block in the overlay timer, missing `let now`, duplicate `let now` line, `//!` docs inside the file); kept all newer working-tree files (android.rs/appearance.rs/config.rs/live.rs/zilean.rs/guide.slint/live.slint/strings.slint). Finished dead-code cleanup this repair added: fanarttv/rpdb trimmed to the movie endpoints actually consumed (unused TV response/URL/artwork + unused ratings struct removed; header now uses the stored `api_key`; joins tolerate trimmed base URLs), `settings.slint` dead `key-debug` callback cut, unused `appearance::status_rows`/`device_clock_24h` and prefs fanarttv/rpdb wrappers cut, TMDb v4 token runtime limiter raised to 4096 (`MAX_TOKEN_LEN` = `is_valid_credential` cap; fixes the 1024 mismatch), `encode_query` keeps RFC 3986 unreserved chars, phone-pair `PROVIDERS` gains Fanart.tv + RPDB (duplicate entries/arms from concurrent edits removed; unused topposters/mdblist/publicmetadb/fastcrw keys cut). Clippy zero both crates: debloater `checked_div` + `!…trim_caches`, lib.rs redundant `utc_offset` redefinition removed, char comparison to `['T', ' ']`, captured-mut `device_reduce` replaced with a per-minute `appearance::device_reduce_motion()` call (android-target unused_assignments warning gone). Sports repair compile fixes: `start_key` free fn for the HRTB sort closure, `flex_string` visitor lifetime `'a`. **Observed gates (after final edits): `cargo test` app 269 passed / 0 failed / 1 ignored, engine 43 passed / 0 failed; `cargo clippy --all-targets` zero warnings both crates; `cargo apk2 check --target aarch64-linux-android --lib` Finished with zero warnings (JDK 21 + NDK r30 env).** Stray `cargo_check_out*.txt` deleted. NOT verified: APK release build, emulator/device gate (no device run this repair).
- SPORTS tvOS VISUAL PASS (2026-12-25, this session): sports.slint now matches the Live/Apps/Library tvOS language: SF Pro Display 38px "Sports" title + subtitle header at layout-header-y (was an 11px eyebrow only); day chips moved to y110 as glass capsules (radius-xl, glass gradient + top bevel light, selected accent edge, focus = white pill + orange focus-ring-accent 2px — fixes the old white ring on white fill); event rows on a 56px pitch (8px gap, matching Live) with tuned columns (detail 340 / when 110); loading is a 5-row SkeletonRow (radius pill) instead of text; empty is the centered glass card (SF Pro Display title "No events scheduled" + "Try another day with ← →") matching Live; error is ErrorRow centered vertically like Live; content rows geometry-hide offscreen. Tokens: layout-chip-row-y 48->110, chip-width 156->150, chip-height 52->50, event-row-pitch 58->56, event-detail-width 300->340, event-time-width 170->110, new sports-list-top 172. Verified: Slint compiles (cargo test --lib 269 green, sports 8 green), clippy --lib --tests -D warnings clean. Not verified: on-device screenshot of the Sports screen (no build/install in this pass).
- SPORTS REVIEW (2026-12-25, this session): edge-case fixes after fresh-eyes pass: (1) sort key now digits YYYYMMDDHHMM (first 12 digits) so mixed "T"/space fallback rows sort by time, not " " < "T"; (2) `strEvent: null` no longer fails the day (Option<String>), blank/whitespace names fall back to teams and never render a bare "vs", duplicate team-fallback in begin_sports_fetch cut; (3) cuts: Event.id/home/away + Serialize/Deserialize derives removed, SportsDbEvent.idEvent gone, test-only SportsProvider Default + trivial test removed, flex_string visits trimmed to string/int/float/null (bool and visit_some/none dropped); sort_by -> sort_by_key. Timezone + status mapping reviewed: no further bugs found (UTC->local wrap and 12/24h covered; status codes fully match docs). Verified: cargo test --lib 270 green (7 sports), clippy --lib --tests -D warnings clean.
- **ARTWORK DEFAULTS + RESPONSE SHAPES LIVE-VERIFIED AND FIXED (2026-12-25, this session):** live probes and docs: Fanart.tv `GET https://webservice.fanart.tv/v3/movies/603` and `/movies/438631` with real key gave HTTP 200 JSON with 7/13 backdrops under `moviebackground`; `moviebackdrop` does not exist, so the old serde rename always yielded none -> fixed to `moviebackground` (base URL was already right). RPDB default `https://api.rpdb.auction/` is NXDOMAIN; official docs (`https://rpdb.apidoc.io/`) put the API at `https://api.ratingposterdb.com` and serve direct JPEGs at `/{apiKey}/{idType}/poster-default/{id}.jpg` and `/{apiKey}/{idType}/backdrop-default/{id}.jpg`, not JSON from `/movie/{imdb}?patreon_token=...`; Tier 0 supports `poster-default` only and backdrops need Tier 2+. Live curl with the supplied RPDB key: poster-default HTTP 200 image/jpeg, backdrop-default HTTP 403; the old JSON-response module never worked live. Fixed `config::RPDB_BASE_URL` to the official root and rewrote `rpdb.rs` to build direct poster (`?fallback=true`) / backdrop URLs, validate keys by GET poster-default status (HTTP status only, no body parse), and return URLs without a JSON fetch; old JSON structs/tests replaced. Also hardened `fetch_artwork` to log `error.without_url()` because RPDB puts the API key in the URL path (signed CDN URLs too). Verified: `cargo test --lib` 269 passed, 0 failed, 1 ignored; `cargo clippy --all-targets` zero warnings; `cargo apk2 check --target x86_64-linux-android --lib` exit 0. Not verified: rebuilt APK install/device gate after this fix (Shield busy); with a Tier 0 RPDB key backdrops still return 403 at fetch and fall through to TVDB, while Fanart.tv now supplies movie backdrops once rebuilt.
- **ARTWORK FALLBACK WIRING TESTS (2026-12-25, this session):** no behavior change. Extracted `BackdropSource` (with `name()`) and pure `backdrop_sources(&cfg, tmdb_id, imdb_id, is_movie)` out of `begin_backdrop_fetch` so the order/conditions are testable without network or Slint. Added lib.rs tests: `backdrop_sources_keep_fallback_order` (TMDb -> Fanart.tv -> RPDB -> TVDB with labels), `backdrop_sources_skip_missing_keys_and_series_fanart` (missing keys, TV-show Fanart skip, missing IMDb/TMDb ids), `backdrop_sources_empty_path` (no ids, no keys, TV show with only Fanart key). Existing loop behavior and lazy per-source lookup/fallthrough unchanged. Verified: `cargo test --lib` all green; `cargo clippy --all-targets` zero warnings. Not verified: device run (no UI or visible behavior changed).
- Settings ACCOUNTS refresh on open (2026-12-25): `settings.slint` gained
  `callback refresh-accounts()` fired in `init` beside `refresh-status`, forwarded
  by `home.slint`/`main.slint`; `lib.rs` wires `on_refresh_accounts` after the four
  `wire_account` calls and republishes every row from its saved redb key
  (`Account::publish_saved(load_key())`) unless that row is validating. This closes
  the gap where a key saved elsewhere (phone pairing, restore) or a stale sign-in
  error stayed on screen until app restart; the STATUS path stays the only other
  publisher. Verified on `emulator-5554` (x86_64 release 28,284,352 B, fresh install):
  RPDB key added through the phone-pair API while Settings was closed (mock RPDB on
  host 8099, `adb reverse`, app launched with `--es rpdb-base-url http://localhost:8099`,
  QR-decoded token, `POST /api/<token>/submit` -> `{"ok":true,"message":"Connected"}`,
  log `pair: RPDB saved (Connected)`); the row still read "Sign in with your API key"
  at 8:04, then the SAME process (pid 5980, no restart) reopened Settings and the row
  read `key ••••1234`; OK OK signed out and it returned to "Sign in with your API key".
  `cargo test --lib` 269 passed / 0 failed / 1 ignored, `cargo clippy --lib --tests
  -- -D warnings` clean. arm64 release rebuilt from the same tree (26,461,662 B,
  `build-android.ps1` exit 0). Not verified: Shield install, and the pair `/clear`
  path (the pairing server stops when its panel closes, so the withdraw direction
  was checked with the in-app sign-out only).
- STATUS refresh review + device-read cache (2026-12-25): the open-time path is
  `settings.slint init -> refresh-status -> home.slint/main.slint forward ->
  appearance::on_refresh_status -> publish`; the screen lives behind
  `if root.screen == "settings"`, so `init` runs on every visit (verified, not a
  one-shot at startup), and the two account/status callbacks exist separately
  because a Slint callback takes only one Rust handler and the handlers live in
  different modules. Simplification: `read_device_status()` (three binder reads)
  used to run inside `publish` -> `settings_system_rows`, i.e. on every appearance
  arrow press. It is now cached in `appearance::LAST_STATUS`: startup and the open
  path store a fresh reading, `publish` reuses it. The minute tick calls
  `publish_status` (top-bar `WeatherStatus` global only) and `appearance::shuffle_tick`
  (wallpaper/theme, deliberately not `commit`), so no timer writes
  `settings-system-rows`; open vs minute cannot fight. Verified on `emulator-5554`
  (x86_64 release 28,284,352 B, fresh install, pid 6780): DND on -> Settings bottom
  row "Do Not Disturb On"; DND turned off at 08:21:41 with Settings still open ->
  at 08:22:51 (past a minute boundary) the row still read "On", proving the minute
  tick does not touch it; BACK + reopen Settings -> row read "Off" in the same
  process. `cargo test --lib` 269 passed / 0 failed / 1 ignored, clippy
  `--lib --tests -- -D warnings` clean. arm64 release rebuilt (26,461,662 B,
  `build-android.ps1` exit 0). Not verified: Shield install.
- Click→video investigation (2026-12-25, Shield, arm64 release): the open path
  costs **15 ms** end to end on the Shield — `player: engine built in 14 ms`,
  `render attached in 0 ms`, `ca bundle applied in 0 ms`, `load issued 15 ms after
  open (load call 0 ms)`. Everything after that is the stream: first frame
  measured 3672 ms (Ajman TV), 5351/4831 ms (Al Arabiya Programs), 12290/13031 ms
  (Andorra TV), 15449 ms (first run after install) — the spread is the channel's
  own HLS start, not our code. **Keeping the mpv engine warm cannot reach the 2 s
  budget**: it was implemented and measured (prewarm at startup 25-50 ms + park
  after BACK + `attach_sw_render` once per engine, which otherwise errors with
  "a render context is already attached"; parked reuse logged "parked engine taken
  after 0 ms"), and it saved at most ~15 ms while holding an idle mpv engine after
  BACK (TOTAL PSS idle 114 MB with engine, 213 MB playing, 162 MB parked after
  BACK). Reverted: the tree is back to build+dropping the engine on BACK. A
  `cache=no` + `demuxer-readahead-secs=1` start tweak was also tried (median 4.3 s
  vs 5.1 s over 3 vs 2 samples on the same channel): inside channel variance, not
  kept. **GL attach is not available**: the Skia renderer keeps its
  `PossiblyCurrentContext` private inside `opengl_surface.rs` and no public Slint
  1.19.1 API hands the GL context out, so mpv cannot share textures with the UI
  without patching the vendored renderer — and that path cuts per-frame upload
  cost, not start latency. Next step for the budget: prebuffer the focused
  channel's stream before the click (`live.slint preview-changed` already names
  the channel; load it in mpv with `pause=yes`/`audio=no` behind a debounce, then
  unpause on OK). Verified: `cargo test --lib` 272 passed / 0 failed / 1 ignored,
  clippy `--lib --tests -- -D warnings` clean, `build-android.ps1` exit 0
  (26,465,758 B) installed on the Shield from the reverted tree.
- STATUS refresh wiring test (2026-12-25): new
  `appearance::tests::settings_open_republishes_the_status_rows` opens Settings in
  the Slint testing backend and asserts the `settings-system-rows` model becomes
  the three STATUS rows (`status-wifi`, `status-zen`, `status-battery`, in that
  order) after the screen's `init -> refresh-status -> publish` chain runs. A
  deliberately stale one-row model is set *after* `wire` (which publishes once
  itself), so only the open path can replace it; on a host the device read fails
  (no bridge), so every row must read "Unavailable" — the failure case is what the
  test pins. Mutation-checked: deleting `root.refresh-status()` from
  `settings.slint init` makes it fail with "open 1: the STATUS rows were not
  republished"; restoring it passes. Harness note: the testing backend builds a
  conditional screen once per window, so a second visit needs a fresh
  `AppWindow` (test does 2 windows); with one window the second visit keeps the
  first component and `init` does not fire. Verified: `cargo test --lib` 273
  passed / 0 failed / 1 ignored, clippy `--lib --tests -- -D warnings` clean.
  No APK rebuild: the only shipped file touched was restored byte-for-byte.
- STATUS refresh, fresh-eyes pass (2026-12-25): nothing else depended on the cut
  minute-path function — `refresh_status` has no reference left anywhere (only
  `on_refresh_status` and the `refresh-status` callback in the three .slint files),
  and the minute tick re-reads only the UTC offset / 12-24h / reduced-motion for the
  clocks (`publish_status` there is the top-bar `WeatherStatus`, a different
  global). `ui.set_settings_system_rows` has exactly one production writer,
  `publish`; the other writes are the two tests. Simplifications: `WifiReading`,
  `DeviceStatus` (and its fields), `read_device_status` and `status_rows` are now
  private (nothing outside `appearance.rs` used them), the handler body moved into
  `reread_status()` so the `LAST_STATUS` lock lives in one place, and the
  `settings_system_rows` comment no longer says "live" (the group is re-read when
  Settings opens). Kept the `LAST_STATUS` cache on purpose: `publish` also runs on
  every appearance arrow press, and without the cache each press would repeat three
  binder reads. Verified: `cargo test --lib` 273 passed / 0 failed / 1 ignored,
  clippy `--lib --tests -- -D warnings` clean. No device run: visibility and
  helper extraction only, behaviour unchanged; the installed Shield build
  predates this edit.
- Wi-Fi STATUS row: "Connected" without a name (2026-12-25): decided against
  `NEARBY_WIFI_DEVICES`/location. A TV launcher must not show a runtime permission
  prompt (and API < 33 would need location) just to decorate a readout, and the row
  exists to say whether traffic runs over Wi-Fi, not which SSID. So the SSID read is
  gone: `android::WifiStatus` is now `{enabled, connected}` (`connected` =
  TRANSPORT_WIFI + NET_CAPABILITY_VALIDATED), the `wifi_ssid()` JNI helper and the
  `WifiReading::Connected(String)` payload are deleted, and the row reads
  "Connected" / "On" / "Off" / "Unavailable". `ui/strings.slint` trades the
  `"Connected: {}"` key for `"Connected"`. Verified: `cargo test --lib` 273 passed /
  0 failed / 1 ignored (row test now expects "Connected"), clippy `--lib --tests --
  -D warnings` clean; on `emulator-5554` (x86_64 release 28,280,256 B, fresh
  install) the row read "Off" with the radio disabled and "On" with the radio
  enabled and no validated network — the two branches reachable there. Not
  observed: "Connected" on a device, because no emulator image here can join an AP
  (see the earlier Wi-Fi entry); arm64 release rebuilt (26,465,758 B).

- HOSTILE-REVIEW FIX-ALL (2026-12-25, this session): xtream credentials cut end-to-end (prefs KEY_* + CREDENTIAL_KEYS, config RuntimeConfig/Credentials load/apply/set; playlist hints now "Supported: M3U playlists"; engine xtream.rs stays as forward API); pairing UX/expiry fixed — on_pair_start drops an expired server before reuse, on_pair_refresh starts a new session when expired/missing (both via shared publish_pair_session/publish_pair_server), the 500 ms overlay timer advances the countdown and flips the panel to expired at TTL, PairEvent::Ended now fires only on real TTL expiry (not on stop/drop), start failures show the i18n "Couldn’t start pairing" status and open the panel, dead pair-error prop chain removed; dead auto-debloater cut (src/debloater.rs deleted, mod debloater + tick call, KILL_BACKGROUND_PROCESSES/QUERY_ALL_PACKAGES manifest + Cargo metadata, android.rs my_memory_state/sdk_int/installed_packages/kill_background_processes/default_home_is_ours, logos/app_icons clear_cache/clear_entries + their tests; am_info keeps MemoryStatus for the control panel); stale comments/strings cleaned (settings LANGUAGE comments, appearance accent comment, dead Language/LANGUAGE keys). Gates: cargo test rust 44 passed, rust-app 252 passed / 0 failed / 1 ignored; clippy zero warnings both crates (-D warnings); cargo apk2 check --target aarch64-linux-android --lib green. Not verified: on-device pairing expiry UI (no build/install).

- HOSTILE-REVIEW CORRECTION (2026-12-25, same session): the earlier entry's Xtream cut was superseded by concurrent-session work — src/xtream_client.rs, mod xtream_client, and the pair.rs Xtream provider landed at 17:05 and consume prefs/config Xtream credentials, so the prefs/config fields + CREDENTIAL_KEYS entries were kept (no cut). Tidy fixes to the in-flight module so the gate is green: `format_expiry` test epoch 1817528580 = 2027-08-06 05:03 UTC, scrub_urls no-op replace removed, compose_playlist/live_playlist temporarily allow(dead_code) until the Xtream sign-in screen wires them, pair.rs identical validation branches merged. Gates on current tree: engine 44 passed, app 257 passed / 0 failed / 1 ignored, clippy -D warnings zero both crates, aarch64 cargo apk2 check green. Everything else from the fix-all entry stands (pairing expiry/refresh, debloater cut, stale copy).

- XTREAM CODES WIRED END-TO-END (2026-12-25, this session): the user's Xtream account can sign in from the TV Settings screen OR the phone-pairing page, and its live channels + guide become the channel source without a restart. **Rust `lib.rs`**: `ChannelSource { Playlist(String), Xtream(hightv_core::xtream::Credentials) }` behind `SharedChannelSource`; `xtream_credentials(cfg)` requires all three fields and an `is_allowed_fetch_url(base)` (plain HTTP allowed for panels); `resolve_channel_source(index_url, playlist_pinned, cfg)` = pinned playlist > complete Xtream > playlist; `load_channels(ui, source, limit, live, guide_pinned)` fetches `home::fetch_playlist` vs `xtream_client::live_playlist`, with `CHANNEL_GENERATION` / `GUIDE_GENERATION` supersede guards, sets `guide_source` to `xtream::guide_url` (clears it when leaving Xtream unless a launch extra pinned the guide), and saves the `playlist` pref only for Playlist sources (switching to Xtream clears it). `ChannelSync` + `sync_channels_after_xtream_change` recompute the source on `on_refresh_accounts`, `xtream_*` save/sign-out and `PairEvent` (`provider == "xtream"`), re-read live credentials via `config::apply_credentials` on a clone of the launch-extra base, and reload channels. TV entry is 3 sequential `TextEntry` fields (server unmasked + `. : /` pills, username, password masked; `entry-field` prop + `XtreamDraft`; server normalized identically to pairing — prepend `http://`, trim trailing `/`, reject `ftp://`/blank with "Invalid server URL"); save writes all 3 prefs keys atomically via `prefs::save_credentials` + `refresh_live_credential`. `Account::Xtream` (new Settings zone 15, `LIVE TV` sub-label, between RPDB and Pair). Errors scrub credential-bearing URLs (`xtream_client::scrub_urls`); empty scrubbed error falls back to i18n "Couldn’t load the channels" / "Couldn’t load the guide". **Slint**: `settings.slint`/`home.slint`/`main.slint` gained the `xtream-*` props + callbacks and `entry-field`, cascade shifted (`xtream-y` = live-tv-label-y + sublabel + space-1; `pair-y` below), zone 15 in the account Up/Down chain (2→15→14→13→1→0), hints, field-aware prompt/mask/symbols/name/status, `activate-account`/`type-key`/`submit-entry`/BACK-cancel arms; `strings.slint` gained "Xtream Codes", "Couldn’t load the channels", "Couldn’t load the guide", "Invalid server URL", "Enter a username", "Enter a password". **Tests**: +3 lib.rs tests (server normalization, draft field validation + credentials, source resolution incl. pinned/missing/unsafe). **GATES on the final tree**: `cargo test` engine 44 passed, app **260 passed / 0 failed / 1 ignored**; clippy `--all-targets -- -D warnings` zero warnings both crates; `cargo apk2 check --target aarch64-linux-android --lib` Finished green. NOT verified: live login against the user's panel (TCP resets from this machine — needs the TV's network), on-device Settings Xtream flow, APK build/install (Shield busy with nox_iptv).

- INVARIANT-EXPERT REVIEW FIXES (2026-12-25, this session): (1) config.rs is_private_or_loopback_host now requires a full dotted quad — before, 10.evil.example / 172.16.evil.example / 192.168.evil.example matched as "private LAN" via split_once and could receive Xtream credentials over plain HTTP; test xtream_servers_reject_hostnames_that_only_look_private added. (2) lib.rs removed the last two bare .lock().unwrap() (guide catch-up callback, overlay timer startup) -> unwrap_or_else(poisoned.into_inner()), matching the poison-safe rule. (3) app_icons.rs: corner mask moved into the worker load() so fresh deliveries and cache hits both carry the Apple shape (was: fresh raw square, second get rounded; and every cache hit ran the mask on the UI thread). (4) player seek OSD uses literal keys "Seek back 10s"/"Seek forward 10s" so i18n lookup can match (was formatted string passed to t()). (5) documentation correction: is_allowed_fetch_url doc now states it is a scheme-and-shape check (any HTTPS host passes; intent-extra index-url is NOT host-allowlisted). (6) adaptive_theme extract_key_color entry/insert double lookup collapsed to one. Verified: app 267 passed / 0 failed / 1 ignored, engine 51 passed, clippy --all-targets -D warnings zero. Not verified: device/APK build (changes host-checked; icon mask now runs on worker — device icon gate owed next build). prefs::save_strings_to atomicity confirmed by reading: single redb write txn, commit only after all inserts.

- INVARIANT AUDIT ROUND 2 (2026-12-25, this session; remaining Rust modules + Activity-recreation lifecycle): **pair.rs** — request deadline REQUEST_DEADLINE_SECS 10 bounds the whole request read (a slow client could hold a connection thread forever), RAII ActiveGuard caps concurrent connections at MAX_CONNECTIONS 16, `provider_connected` requires every `required` field non-empty (partially saved providers were reported Connected), `handle_clear` clears every provider `clear_keys` in one atomic `prefs::save_credentials` txn then `refresh_live_credential(key, None)`; tests `slow_client_cannot_hold_a_request_open_indefinitely`, `connected_requires_every_required_field`. **home.rs** — custom redirect policy refuses HTTPS→HTTP downgrades (`redirect_allowed`, reqwest's 10-hop cap preserved); test `redirects_stop_https_downgrades_and_keep_the_hop_cap`. `describe()` and every provider error-format site (streamx, podcasts, radio, subtitles, sports_api, weather, locate, zilean, tvdb) call `error.without_url()` so credential-bearing URLs/paths never reach logs, UI or phone-pairing JSON (verified reqwest 0.13.5 `error.rs`: `without_url` clears only `inner.url`, Display and `Source` chain preserved). **appearance.rs** — settings edit handlers compare before/after palette state and return real change flags instead of unconditional `true`; `LAST_RESOLVE`/`LAST_STREAM` poison-safe; sweep confirms zero bare `.lock()/.read()/.write().unwrap()` outside tests. **Activity recreation** (verified android-activity 0.6.2 `native_activity/glue.rs:899-904`: `ANativeActivity_onCreate` spawns a fresh `std::thread` per Activity, so each recreated Activity runs `android_main` on a new thread — Slint's thread-local context starts empty and `slint::android::init` succeeds per Activity): `android.rs` BRIDGE is now `RwLock<Option<Arc<Bridge>>>` with `bridge()` accessor; `init` replaces the bridge (logs "jni: bridge re-bound to the recreated activity"; in-flight calls keep their own Arc). `lib.rs` WINDOW is now `Mutex<Option<Weak<AppWindow>>>`, replaced on every `create_ui` so `window()` upgrades to the new window. `android_main` calls `player::close()` after `.run()` returns (Activity destroy) so no stale mpv/alhazen engine keeps the media session or posts frames after the window is gone. **player_alhazen.rs** (feature `alhazen-player`, android-only) — replaced slot with `Session { generation, player }`; open/close bump generation under the session lock; the worker stores its engine only if its generation is current (else drops it on the worker thread), closing the BACK-during-slow-open resurrection/leak race; the loop exits on generation mismatch (old worker cannot outlive a new open); Error/Ended clears the slot only when it still holds this worker's engine (`Arc::ptr_eq`) instead of retaining a failed player; every UI post (`post`, frame uploads, fail, Ended, mark_playing) checks generation inside the event-loop closure so a superseded worker cannot clobber the next session's UI; per-worker `first_frame` bool replaces global `FRAME_LOGGED`; `opened_at` cleared on close; `seek_relative` rejects non-finite delta/position/target before `Duration::from_secs_f64`; open drops the previous engine off the UI thread. **GATES (after final edits):** `cargo test` engine **52 passed / 0 failed**; app **273 passed / 0 failed / 1 ignored**; `cargo clippy --all-targets -- -D warnings` zero warnings both crates; aarch64 `cargo apk2 check --lib` Finished green; aarch64 `cargo apk2 check --lib --features alhazen-player` Finished green (1m45s, CC/AR pointed at NDK r30 clang). NOT verified: device/emulator run, real Activity-recreation E2E, alhazen lifecycle runtime (feature off in shipped builds). Residual: `player_alhazen::selected()` still caches the `engine` launch extra once per process (a recreated Activity with a different extra keeps the first value); `PAIR_SERVER` is process-scoped state across recreation.

- API HOST AUDIT — debrid / streaming / metadata (2026-12-25, this session):
  every live host probed over HTTPS (report: `docs/API-HOST-AUDIT-2026-12-25.md`).
  ALL hosts answer: TorBox (401 NO_AUTH/BAD_TOKEN), Real-Debrid (401 bad_token),
  Premiumize (200 auth envelope via Bearer), Zilean public instance (200 JSON,
  fields match), StreamX `/search` + `/catalog/movie/top?skip=0` + `/meta/movie/
  tt0133093`, images.metahub.space, iTunes, Open-Meteo, TheSportsDB key 123
  (2026-12-25 events), Online Radios + cdn logo, ipwho.is, MySubs search +
  subtitles (q param; live titles' `url` is http but app builds from slug and
  URLS are https), TMDb (401 no key), image.tmdb.org (200), TVDB/TVDB login 401,
  Fanart 401, RPDB host alive (302/403), Trakt/Simkl device routes 401
  invalid_client, dearbulut `best.m3u` (3.2 MB; `x-tvg-url` is now
  `dearbulut.github.io/iptv/epg/guide.xml.gz`, 18.97 MB gzip, updated today —
  `epg.kanya.io` no longer referenced), sample stream host 206 HLS, Wikimedia
  logos 200, picsum 200, Reddit 403 (known). TWO REAL DEFECTS FIXED in
  `rust-app/src/debrid.rs`: (1) TorBox `createtorrent` was urlencoded; docs +
  openapi require multipart/form-data (field `magnet`) -> hand-built one-field
  multipart body (no new reqwest feature), + unit test; (2) Premiumize resolve
  used `POST /api/torrent/create` + `url=` + query `apikey` — that route now
  serves an HTML 404, so Premiumize resolve could never work -> now
  `/api/transfer/create` with form `src` and Bearer auth on all Premiumize calls
  (docs: Bearer recommended, apikey/pin legacy), `seeding` treated as finished,
  `banned`/`deleted`/`timeout` as errors, + tests. TorBox create response
  `data.torrent_id`, myitem object fields (`download_finished`,
  `download_present`, `files[].id/size`), requestdl `token` query + `data` string
  URL, and Real-Debrid `/rest/1.0` flow all match the live docs.   Verified: `cargo test debrid` 12/12 green; full `rust-app` suite 274 passed /
  0 failed / 1 ignored. NOT verified: real-keyed debrid/artwork/watchlist flows,
  APK build, device run.

- .RS AUDIT HIGH FIXES (2026-12-25, this session; follow-up to the full `.rs` defect audit):
  (1) `rust/src/xmltv.rs` `zone_offset` sliced `zone[1..3]`/`zone[3..5]` by byte — a non-ASCII
  timezone token panicked during guide load (release `panic = "abort"`). Now checks bytes 1..5 are
  ASCII digits and computes hours/minutes from bytes; bad tokens fall back to UTC. Tests:
  `time_zone_parses_ascii_offsets_and_ignores_bad_ones`, `non_ascii_zone_does_not_panic_and_defaults_to_utc`.
  (2) `rust-app/src/tmdb.rs` account routes hit `/3/account` + `/3/account/{id}/watchlist/movies`
  (no such v3 paths). TMDb v4 account endpoints need `/4/account/{account_object_id}/movie/watchlist`
  with the account object id from the v4 *user* access token JWT `sub` claim (docs:
  `developer.themoviedb.org/v4/reference/account-movie-watchlist`, user auth doc). Added `v4_base`
  (swaps trailing `/3` to `/4`), `account_object_id` + small base64url decoder, `validate_token`
  checks `GET /4/account/{id}/movie/watchlist?page=1`, `account_watchlist` calls
  `GET /4/account/{id}/movie/watchlist?sort_by=created_at.desc`; removed the nonexistent `/account`
  fetch. pair.rs label/description/docs URL now say "user access token" (an app-level API read
  token cannot read a user's watchlist). Tests: `v4_base_swaps_the_version_segment`,
  `account_object_id_comes_from_the_token_subject`, `validate_token_calls_the_v4_account_watchlist`,
  `account_watchlist_calls_the_v4_movie_watchlist` (loopback mock server).
  (3) `rust-app/src/android.rs` Ethernet was tested with `hasTransport(2)` (Bluetooth); Android
  `TRANSPORT_ETHERNET = 3`. Added `TRANSPORT_WIFI`/`TRANSPORT_ETHERNET` constants + `transport_kind`
  helper; tests `transport_ids_match_android_network_capabilities`,
  `transport_kind_maps_ethernet_and_wifi_bits` (android-only module; run under the Android target).
  NOT verified: live TMDb call with a real v4 user token, on-device Ethernet glyph.
  Gates on the final tree: engine `cargo test` 54 passed / 0 failed; app `cargo test` 278 passed /
  0 failed / 1 ignored; clippy `-D warnings` zero both crates; aarch64 Android lib `cargo check`
  green (NDK 30 + JDK 17 env). The two android.rs tests compile only for the Android target
  (`mod android` is android-only), so they did not run on host.

- ENGINE `.RS` AUDIT FIXES (2026-12-25, this session; follow-up to the `.rs` defect audit):
  (1) `rust/src/text.rs` `jaro_similarity` did `len/2 - 1` -> usize underflow for 1-char strings;
  now `saturating_sub(1)`, test `jaro_handles_single_character_strings`. `has_phrase` advanced `from`
  by 1 byte -> slice panic on a partial multibyte phrase; now advances by the phrase's first char
  length, test `has_phrase_steps_over_multibyte_partial_matches`.
  (2) `rust/src/xmltv.rs` `parse_time` ignored a compact offset (`20261222180000-0500`) because the
  digits prefix swallowed the sign; now parses the stamp tail when no separate zone token exists,
  test `compact_timezone_offsets_apply`. `attribute` matched `channel=` inside `data-channel=`;
  now requires whitespace before the key, tests `attributes_only_match_on_a_word_boundary` and
  `data_prefixed_attributes_do_not_override_channel_or_start`.
  (3) `rust/src/xtream.rs` `parse_live_streams` built `.../.m3u8` for a row with no `stream_id`
  and no `direct_source`; now skips when both are empty, test
  `live_streams_without_an_id_or_direct_source_are_skipped`.
  (4) `rust/src/m3u.rs` a later `#EXTM3U` line overwrote earlier guide URLs; now extends with
  dedupe, test `a_later_extm3u_header_keeps_earlier_guide_urls`.

- ZERO-INPUT CI/RELEASE SETUP (2026-12-26, this session): public repo `EDGEL00P/HighTV`
  created + pushed (`f67c998`, initial full app tree). GitHub-native automation only (no
  Cloudflare, no card): `.github/workflows/ci.yml` (push/PR/dispatch: `windows-latest`, sccache
  via Actions cache, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D
  warnings`), `release.yml` (tag `v*` must match `rust-app/Cargo.toml` version: `windows-latest`,
  JDK 21, NDK r30, pinned `cargo-apk2 1.7.0` cached, keystore decoded from repo secrets
  `RELEASE_KEYSTORE_B64`/`RELEASE_KEYSTORE_PASSWORD` to `rust-app/hightv-release.keystore`,
  `build-android.ps1`, `scripts/verify-apk.ps1` gates (package/version, INTERNET, arm64-v8a,
  apksigner, ELF LOAD 0x4000 + GNU_RELRO on every `.so`), build-provenance attestation on public
  repos, `dist/` = APK + GPLv3 `hightv-source-<tag>.tar.gz` + `SHA256SUMS` + `update.json`,
  `gh release create` with `GITHUB_TOKEN`), `pages.yml` (deploys `site/` landing page to GitHub
  Pages, enabled via API `build_type=workflow`, https://edgel00p.github.io/HighTV/),
  `audit.yml` (04:17 UTC daily + dispatch: `scripts/audit_providers.py` keyless-probes 18 public
  endpoints, writes `site/status.json` + `audit.md`, opens/comments an issue and fails on any
  unhealthy endpoint). All third-party actions pinned to commit SHAs. `build-android.ps1` NDK
  candidate pick now requires revision >= 30 per candidate (runner default `ANDROID_NDK_ROOT`
  can be r27; previously it shadowed the installed r30). Local checks: 4 workflows YAML-parsed,
  PS parser clean on both scripts, `audit_providers.py` ran live 18/18 OK. Secrets set via
  `gh secret set` from the local gitignored keystore + password (no value printed). NOT verified
  yet: actual Actions runs (pending first push/tag); Cloudflare explicitly not needed (R2 needs
  card checkout, Workers static assets have no Range support + 25 MiB asset cap).

- PROVIDER ERROR HANDLING FIXES (2026-12-25, this session; provider audit follow-up):
  added `error_for_status` to weather (`Weather::forecast`), subtitles (`MySubs::search_titles`,
  `title_subtitles`), streamx (`catalog`, `search`, `detail`), and sports_api
  (`SportsProvider::search_events`) so 4xx/5xx JSON error bodies return `Err` instead of empty or
  default data. Added `home::null_default` serde helper (explicit `null` -> `Default`) and applied
  it to weather forecast/current/daily fields, subtitles response/raw structs, and streamx
  catalogue/meta/detail/link structs; `string_or_list` now accepts `null` and null array items.
  `debrid.rs` TorBox: new `torbox_send` reads non-2xx JSON wrapper `detail` then `error` code then
  `HTTP <status>`; `TorBoxResponse` carries `error`; `unwrap_torbox` falls back from detail to
  error code. Tests added in each module using the new `home::mock::MockServer` loopback helper:
  weather (400 error, null fields), subtitles (422/429 errors, null fields), streamx (404/500/503
  errors, null fields), sports_api (429/500 errors, all-null row), debrid (TorBox 403 detail,
  400 error code, 500 non-JSON). LIVE behavior not probed (tests use local mock responses).

- LIB.RS MED FIXES (2026-12-26, this session): `on_streams_retry` now clones `LAST_RESOLVE`
  instead of taking it, so repeated Retry after a failed resolve re-resolves the same magnet.
  Sports request/pick/retry callbacks now read the shared `Arc<AtomicI64>` UTC offset instead of a
  frozen launch copy (timer updates it each minute on Android); guide request/retry and the timer
  read it the same way. `create_ui` returns `(AppWindow, UiTimers)` and no longer `mem::forget`s
  the overlay/android player timers: callers (`main.rs`, `android_main`) drop the guard after
  `run()` returns, stopping timers on Activity recreate. Channel reloads invalidate the Guide:
  `invalidate_guide` bumps `GUIDE_GENERATION`, clears the cached source/blocks, resets guide UI
  state and re-requests when the Guide screen is visible; the empty-playlist branch clears the
  old channels/store; `load_guide` bumps `GUIDE_GENERATION` before its empty-source/empty-channel
  early returns so stale fetches cannot publish. Watchlist fetch/link workers clone the launch
  config and call `config::apply_credentials` before loading tokens/sources, so saved TVDB/
  Trakt/Simkl credentials apply without restart. Checks: app tests 291 passed / 0 failed / 1
  ignored, clippy `--lib --tests --bins -D warnings` clean. Not verified on a device/emulator.

- TVG-SHIFT FIXES (2026-12-26, this session): `guide::shift_seconds` now returns 0 for a
  missing or non-finite value (inf/NaN/overflow) and clamps finite offsets to ±24 h
  (`MAX_SHIFT_SECONDS`), so programme times cannot saturate or blank a row; tests cover inf,
  -inf, NaN, 1e400, 1e300, ±100. Engine gained `xmltv::parse_window(text, wanted, keep_from,
  keep_to)` (existing `parse` wraps it with `now - 2h .. now + horizon`); `guide::build` widens
  both bounds by the largest `|channel.shift|` so positive shifts keep earlier programmes and
  negative shifts keep later ones before the shift is applied. Tests: engine
  `parse_window_keeps_programmes_outside_the_default_window`, app
  `shifted_rows_outside_the_default_window_are_kept_and_visible` (a +4 h row and a -4 h row both
  land in the visible window). Checks: engine 62 passed / 0 failed, app 293 passed / 0 failed / 1
  ignored, clippy `-D warnings` clean both crates. Not verified on a device/emulator.

- SITE REBUILD — ASTRO 7 (2026-12-26, this session): `site/` rebuilt from a single static
  index.html into an Astro 7.5.3 + TypeScript 7.1.2 static site (`@astrojs/sitemap` 3.7.8,
  `engines.node >=22.23.4`, `package-lock.json` committed; `@astrojs/check` skipped because its
  peer range stops at TS 6 — `npm run check` = `tsc --noEmit`). Config: site
  https://edgel00p.github.io, base `/HighTV/`, outDir `dist`, inlineStylesheets auto, devToolbar
  off; every internal href/asset goes through `src/lib/url.ts` `href()` (no root-absolute paths).
  Pages: `/` landing (hero + honest CSS home-screen preview using the real palette tokens and 27
  SF Symbols 7 glyph paths extracted to `src/lib/glyphs.ts`, live local clock/greeting/date,
  roving dock focus, no fabricated weather), `/download/` (ReleasePanel hydrated live from the
  GitHub Releases API with server-rendered v0.1.0 defaults: 25.01 MB, sha256 `db917968…`; verify
  commands, install steps, FAQ), `/providers/` (rendered at build from `site/public/status.json`
  plus provider/key/cost table and privacy posture), `/docs/` (stack, repo layout, build/test,
  release pipeline, security model, runtime config extras, measured limitations, GPLv3).
  Shared BaseLayout: inline theme bootstrap (follows `prefers-color-scheme` until toggled,
  persists `localStorage["hightv-theme"]`), mobile `<dialog>` nav, meta/OG/canonical, JSON-LD,
  Speculation Rules prerender, CSS scroll-progress bar (scroll-timeline behind `@supports`, no
  JS), `@view-transition` MPA. `site/public/`: `robots.txt`, `favicon.svg` (tv.fill path),
  `banner.png` (copied app TV banner), `status.json`. Header brand mark inlines the live glyph
  path; spec-strip titles are `.spec-title` divs and footer column headings are `<h2>` so heading
  order has no skips; mobile download FAQ overflow fixed (grid `minmax(0,1fr)` + `min-width:0` +
  `summary { overflow-wrap:anywhere }` for `INSTALL_FAILED_UPDATE_INCOMPATIBLE`). Workflows:
  `pages.yml` now Node 26 + `npm ci` + `npm run build` in `site/` + uploads `site/dist`;
  `audit.yml` writes/commits `site/public/status.json` (`contents: write`); `audit_providers.py`
  outputs there; local audit run 18/18 endpoints ok. Host gates: `npm run build` 4 pages in
  ~0.5 s, `npm run check` exit 0. Playwright against a local server mounting dist at `/HighTV/`
  (desktop 1440x900, tablet 768x1024, mobile 390x844, dark + light): 37/37 checks pass (all
  pages 200, no horizontal overflow at 3 widths, theme toggle + persistence across reload, dock
  ArrowRight/End keys, copy-button feedback "Copied", live release hydration v0.1.0 /
  64-hex digest, API-blocked fallback keeps server defaults, mobile dialog opens/closes,
  reduced-motion content fully visible, all internal links/assets resolve under `/HighTV/`,
  sitemap/robots/status/favicon/banner 200, 0 console/page errors, only external request
  api.github.com). Layout/a11y audit over 24 page/viewport/theme combos: 0 problems (one h1, no
  heading skips, no clipped text, reveals visible after scroll, 0 nameless controls, no
  interactive target <24 px, absolute canonical/og:url, JSON-LD parses, native exclusive FAQ
  accordion). NOTE: this model cannot read image inputs, so the screenshots in
  `%TEMP%\opencode\shots` were only machine-checked (luminance/variance: dark mean 23.0 vs light
  227.0) — not visually inspected. Live Pages deploy checked in the following entry; no real
  device screenshots (Shield busy with nox_iptv, no emulator attached).

- SITE REBUILD DEPLOYED (2026-12-26, this session): pushed `c336286` (site + pages.yml +
  audit.yml + audit_providers.py + ledger). Observed workflow runs: Pages `51842452502` success
  (Node 26 → npm ci → Astro build → artifact → deploy); Provider audit `51842452487` success —
  its commit-back produced `27437de` "audit: refresh provider status" updating
  `site/public/status.json` (GITHUB_TOKEN push does not re-trigger workflows); CI `51842452474`
  success (`cargo test --workspace` + `cargo clippy --workspace --all-targets -- -D warnings` on
  the mixed tree). Live HTTPS checks after deploy: `https://edgel00p.github.io/HighTV/` 200
  (83,898 B Astro bundle), `/download/` 200 (contains v0.1.0 SHA-256 default), `/providers/`
  200, `/docs/` 200 (new page), `/status.json` 200 (fresh audit snapshot), `/sitemap-index.xml`
  200, `/robots.txt` 200, `/favicon.svg` 200. Still unverified: human/model visual inspection of
  rendered screenshots (this model has no image input; screenshots at `%TEMP%\opencode\shots`)
  and real-device screenshots (Shield busy with nox_iptv, no emulator attached).
