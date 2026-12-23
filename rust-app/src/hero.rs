//! Home hero artwork: StreamX-backed full-bleed art for the focused home row.
//!
//! D-pad focus moves are frequent, so every request is deduplicated by name
//! and resolved art is kept in a tiny LRU. Search, download and decode run
//! off the UI thread; only the final property set touches the UI. A name that
//! has no close StreamX match — or whose art failed once — is remembered so
//! refocusing never refetches it.

use std::sync::{LazyLock, Mutex};

use slint::Image;

use crate::{home, logos, streamx, AppWindow};
use logos::{LogoCache, Lookup, Pixels};

/// Decoded heroes kept in memory (4 at up to 960 px is ~8 MB worst case).
const CACHE_CAPACITY: usize = 4;
/// The hero draws full-bleed; 960 px keeps one decoded frame ~2 MB.
const MAX_HERO_DIM: u32 = 960;
const TIMEOUT_SECS: u64 = 10;
const MAX_DOWNLOAD_BYTES: u64 = 8 * 1024 * 1024;

struct HeroState {
    /// The name currently on screen; repeated focus events on it are no-ops.
    current: String,
    generation: u64,
    /// Keyed by the focused NAME (row identity), values are decoded art.
    cache: LogoCache<Pixels>,
}

static STATE: LazyLock<Mutex<HeroState>> = LazyLock::new(|| {
    Mutex::new(HeroState {
        current: String::new(),
        generation: 0,
        cache: LogoCache::new(CACHE_CAPACITY),
    })
});

enum Action {
    /// Cache hit: deliver immediately on this (UI) thread.
    Deliver(Pixels),
    /// Tried before and produced nothing: show the gradient.
    Skip,
    Fetch(u64),
}

/// Resolve hero art for `name` (a channel/display name) and publish it to the
/// window. Call from the UI thread; cache hits answer synchronously.
pub fn request(ui: slint::Weak<AppWindow>, name: String, base: String) {
    if name.is_empty() {
        return;
    }
    let action = {
        let mut state = STATE.lock().unwrap();
        if name == state.current {
            return;
        }
        state.current = name.clone();
        state.generation += 1;
        match state.cache.lookup(&name) {
            Lookup::Hit(pixels) => Action::Deliver(pixels),
            Lookup::Failed => Action::Skip,
            Lookup::Miss => Action::Fetch(state.generation),
        }
    };
    match action {
        Action::Deliver(pixels) => {
            if let Some(ui) = ui.upgrade() {
                deliver(&ui, Some(Image::from_rgba8(pixels)));
            }
        }
        // The previous row's art must not stand in for this one: wrong art is
        // worse than no art.
        Action::Skip => {
            if let Some(ui) = ui.upgrade() {
                deliver(&ui, None);
            }
        }
        Action::Fetch(generation) => {
            std::thread::spawn(move || {
                let pixels = streamx::StreamX::new(&base)
                    .art_for_title(&name)
                    .ok()
                    .flatten()
                    .and_then(|url| {
                        home::get_bytes(&url, TIMEOUT_SECS, MAX_DOWNLOAD_BYTES)
                            .and_then(|bytes| logos::decode(&bytes, MAX_HERO_DIM))
                            .ok()
                    });
                {
                    let mut state = STATE.lock().unwrap();
                    match &pixels {
                        Some(pixels) => state.cache.insert(name, pixels.clone()),
                        None => state.cache.mark_failed(name),
                    }
                }
                let _ = slint::invoke_from_event_loop(move || {
                    // A newer focus replaced this one: the art is parked in the
                    // cache (above) but the screen keeps what the user is
                    // pointing at now. Checked on the UI thread, where requests
                    // are made, so no focus move can slip in between.
                    if STATE.lock().unwrap().generation != generation {
                        return;
                    }
                    let Some(ui) = ui.upgrade() else {
                        return;
                    };
                    deliver(&ui, pixels.map(Image::from_rgba8));
                });
            });
        }
    }
}

fn deliver(ui: &AppWindow, image: Option<Image>) {
    ui.set_hero_has_image(image.is_some());
    ui.set_hero_image(image.unwrap_or_default());
}
