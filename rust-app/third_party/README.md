# Patched third-party crates

## i-slint-renderer-skia 1.19.1 — GL context reuse + GPU cache limit

Vendored from the cargo registry (`.cargo-checksum.json` removed), wired via
`[patch.crates-io]` in `../Cargo.toml`. Two local changes, both in
`opengl_surface.rs`:

1. **Park and reuse the GL + Skia context across Android windows** (lines
   63, 263–264, 353, 635). Stock Slint creates a new EGL context and Skia
   `DirectContext` per window and destroys it on drop; on Mali GPUs each
   cycle leaked ~1.6–1.85 MB of driver memory (measured by RustTV on a
   Philips 65OLED818; slint-ui/slint#14397, still open). Our Drop makes the
   context not-current and parks it in a thread-local slot; the next window
   reuses it via `from_parked` with a fresh EGL window surface and
   `gr_context.reset(None)`. The backend half (calling `renderer.suspend()`
   on `TerminateWindow`) is already upstream in 1.19.1 —
   `androidwindowadapter.rs:278` — which is why only this crate is vendored.
2. **Skia GPU resource cache capped at 24 MB** (line 321). The 256 MB
   default lets every new screen leave a few MB of driver memory behind.
   RustTV measured 4.5–6 MB per new screen on Mali; a 24 MB limit cut their
   end-of-run PSS 101 → 86 MB with no frame regression (<0.1% drops,
   p99 = 1 vsync). skia-safe 0.157: `DirectContext::set_resource_cache_limit`
   (`direct_context.rs:212`).

**Gated on emulator-5554 (x86_64 release, 2026-12-23):** 20/20 verified
window cycles (Settings ↔ HighTV, `topResumedActivity` alternation checked
per cycle), PSS 73.3 → 73.3 MB settled across cycles; PSS flat 72.3–73.7 MB
across cold idle, rail scrolling and multiple screen visits; no EGL/Skia
errors in logcat. Definitive Mali/NVIDIA numbers pending a real-TV install.

**Not vendored, with reasons:** `slint-texture-upload` (#14398) — already
fixed upstream, our 1.19.1 `cached_image.rs` has no `Data::new_copy`;
`slint-ime-done` — we own our on-screen keyboard, no Android IME;
`slint-frame-time` (their PR #78: skip fully-faded elements, bounding-box
repaint + scissor) — real win but rendering-semantics risk, needs a
frame-time A/B on a real TV before adoption; `reis` — Linux libei only.

**Removal:** once a Slint release fixes #14397, delete this directory and
the `[patch.crates-io]` section, then re-run the 20-cycle leak probe
(`dumpsys meminfo dev.hightv.tv` before/after) to confirm upstream before
dropping the patch.

Source of the patch design: damienmiheev/rusttv `third_party/`
(MIT OR Apache-2.0); patched files keep Slint's own licenses
(GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR
LicenseRef-Slint-Software-3.0) — this app is GPLv3, so the GPL option
applies.
