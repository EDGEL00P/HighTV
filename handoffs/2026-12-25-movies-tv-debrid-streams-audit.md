# Movies/TV · Debrid · Streams · Cache audit (2026-12-25)

**Goal:** Audit and repair the movies/TV, debrid, streaming and cached-torrent paths so Streams works out of the box and saved credentials apply everywhere.

**Verified State:** `cargo test` in `rust-app`: 269 passed, 0 failed, 1 ignored (06:02 local). Live probes: `https://zileanfortheweebs.midnightignite.me/dmm/filtered?Query=The%20Matrix` -> HTTP 200 JSON (200 entries; `raw_title`, `info_hash`, `size` string); `api.streamx.qzz.io/search` and `/catalog/movie/top` -> HTTP 200. `https://zilean.elfhosted.com/dmm/filtered` -> HTTP 404 (not usable). Not verified: Android/Shield install, on-device UI, APK build.

**Ruled-Out:** `zilean.elfhosted.com` (404 on `/dmm/filtered` and `/dmm/search`). Local "Cached" badge cannot prove the user's own debrid account has the hash (hashlist membership only).

**Decisions:** Zilean default = public keyless instance in `config::ZILEAN_BASE_URL`; override with `zilean-base-url` / `HIGH_TV_ZILEAN_BASE_URL`, value `off` disables. Saved credentials are seeded+applied at startup in `create_ui`, re-applied in `begin_backdrop_fetch` and in `begin_streams_resolve` (now also loads `rd_key` from prefs, so Real-Debrid configured via phone pairing resolves). `wire_account` refreshes the live credential slot on save/sign-out. `config::is_allowed_artwork_url` allows HTTPS query strings (signed CDN art) while rejecting non-HTTPS, userinfo, fragments and whitespace; used by `fetch_artwork`. Dead credential keys (topposters/mdblist/publicmetadb/fastcrw) cut; Fanart.tv/RPDB added to phone pairing providers; `encode_query` keeps RFC 3986 unreserved chars; Fanart.tv/RPDB URL joins tolerate trimmed base roots. A parallel session was editing `lib.rs`/`pair.rs`/`config.rs` at the same time; duplicate pair entries were removed and full suite re-run.

**Next:** Android build (`.\build-android.ps1`) + device gate. TV-side Real-Debrid row in Settings is still absent (use "Pair with phone" or `rd-key` extra/env); `movies.slint`/`movie-detail.slint` visual match to tvOS was not reviewed on a device. Check for the parallel session's further lib.rs edits before building.
