# Third-party license obligations — native media libraries

Date: 2026-12-23. Status: **decision recorded, packaging updated, legal review still recommended.**

## What ships

`rust-app/libs/<abi>/` bundles the libmpv and FFmpeg shared libraries extracted
from **mpv-android** release APKs (arm64-v8a, x86_64). Embedded build metadata
read from the binaries:

| Library | Identifier |
| --- | --- |
| libmpv | `mpv v0.41.0-1049-g0b7ed670f` (mpv-android buildscripts build, `-Dlibmpv=true -Dcplayer=false -Dlua=enabled -Dlibcurl=enabled`, features include `gpl libplacebo`) |
| FFmpeg (`libavcodec`, `libavformat`, `libavutil`, …) | `FFmpeg version N-126627-g094a2f8a2a`, `Lavc/Lavf 63.x`, license strings: **GPL version 3 or later** |
| FFmpeg config | `--enable-gpl --enable-version3 --enable-libdav1d --enable-mediacodec --disable-vulkan --enable-mbedtls --enable-jni --enable-shared --disable-static --disable-doc --disable-programs --disable-muxers --disable-encoders --disable-devices --enable-muxer='mov,matroska,mpegts' --enable-encoder='mjpeg,png'` |
| libc++_shared | NDK r30 sysroot copy (runtime), stripped via `objcopy --strip-debug` |

Because the bundled FFmpeg is built `--enable-gpl --enable-version3`, the
combined libmpv/FFmpeg binaries are **GPLv3-or-later**, not LGPL. Shipping them
inside the HighTV APK triggers GPLv3 conveyance obligations.

## Decision

1. **Keep the prebuilt mpv-android libraries for this release** (they are the
   only verified working player stack on the Shield; rebuilding FFmpeg/mpv from
   source is a separate, time-boxed project).
2. **Do not prune FFmpeg codecs/muxers in this pass.** The embedded config
   already disables most encoders/muxers/devices (`mjpeg`, `png`, mov/matroska/
   mpegts remain for mpv's subtitle/thumbnail paths). Cutting `libavcodec`
   (12.39 MB stored) further requires a custom FFmpeg cross-build, not a
   packaging flag; `libavdevice.so` is only 9 KB. Revisit only if APK size or
   license scope becomes a blocker.
3. **Meet the GPLv3 conveyance requirements** for a self-distributed APK:
   - The APK now carries the GPLv3 license text in `assets/licenses/GPL-3.0.txt`
     and the notice in `assets/licenses/THIRD_PARTY_NOTICES.txt`
     (`rust-app/Cargo.toml` `assets = "android/assets"`).
   - Corresponding source: upstream mpv-android
     (https://github.com/mpv-android/mpv-android, release used for extraction)
     plus mpv (`0b7ed670f`) and FFmpeg (`N-126627-g094a2f8a2a`, upstream git
     commit `094a2f8a2a`) at those revisions. The mpv-android release APKs ship
     these libraries unmodified; HighTV does not patch them.
   - Written offer: before any store/public distribution, publish the exact
     mpv-android release tag + source archive (or a written offer valid for
     three years) next to the APK, and make the license text reachable from the
     product page. This repository is not yet a public distribution; the
     written offer must be added before release.
4. **Legal review before release** is recommended on GPLv3 aggregation with
   the rest of the app (Rust/Slint code is MIT/Apache-style crates; Rust links
   libmpv dynamically via `dlopen`-style shared library, which is the factor to
   have counsel confirm).

## Verification

- `llvm-readelf -d` on `libmpv.so` lists `NEEDED` for the bundled FFmpeg libs
  and `libc++_shared.so`; `libavutil.so` embeds the GPLv3 configuration above.
- After rebuild, `unzip -l hightv_app.apk` must list
  `assets/licenses/GPL-3.0.txt` and `assets/licenses/THIRD_PARTY_NOTICES.txt`.
- Verified in the arm64 release APK (25,699,670 B, SHA-256 `8166BDF40731A33DD478126A0A2939193B0673F6145997EC7870D56C34C3D2CB`):
  both files are present in the APK under `assets/licenses/`; `res/drawable/tv_banner.png`
  is also present; `zipalign -c -P 16 4` passes; apksigner reports v2+v3 verified.