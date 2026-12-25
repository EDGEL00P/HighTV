//! Desktop entry: the same UI as the TV, for fast PC iteration.

use slint::ComponentHandle;

fn main() {
    // HIGH_TV_RENDERER=software pins the software tier on host, so renderer
    // tiers that only degrade on the emulator (it falls back to skia) can be
    // gated visually on the PC — e.g. Path glyphs.
    let preferred = std::env::var("HIGH_TV_RENDERER")
        .ok()
        .filter(|r| ["skia", "femtovg", "software"].contains(&r.as_str()));
    let renderer = preferred.as_deref();
    if let Err(error) = hightv_app::create_ui(hightv_app::INDEX_URL, None, renderer, false).run() {
        eprintln!("HighTV: the UI loop failed: {error}");
        std::process::exit(1);
    }
}
