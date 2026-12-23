//! App launcher icons: pulled from PackageManager over JNI, decoded off the
//! UI thread, kept in a small LRU. Same contract as logos.rs — any failure
//! falls back to the text tile, and a package is attempted once per run.
//!
//! `slint::Image` is not `Send`, so the cache holds pixel buffers and each
//! delivery wraps one on the UI thread. On host builds there is no JNI
//! bridge, so every icon reports failed immediately (the UI never blocks).

use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, LazyLock, Mutex, Once};

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

use crate::logos::{LogoCache, Lookup};
use crate::AppWindow;

/// Decoded icons in memory (64 at 128 px is at most ~4 MB).
const CACHE_CAPACITY: usize = 64;
const WORKERS: usize = 2;
/// Launcher icons render sharp at 128 px on every supported density.
const ICON_PX: u32 = 128;

type Pixels = SharedPixelBuffer<Rgba8Pixel>;
type Waiter = Box<dyn FnOnce(&AppWindow, Option<Image>) + Send>;

/// tvOS-style corner rounding: 18% of the icon's short side, applied as an
/// alpha mask at delivery (the cache keeps the original pixels). Hard edge —
/// at 128 px scaled down to tile size the aliasing is invisible, and no
/// `clip` GPU layer is involved.
const CORNER_RATIO: u32 = 18;

fn round_corners(pixels: &Pixels) -> Result<Pixels, String> {
    let (w, h) = (pixels.width(), pixels.height());
    let radius = (w.min(h) * CORNER_RATIO / 100) as f32;
    let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
    let mut img = image::RgbaImage::from_raw(w, h, pixels.as_bytes().to_vec())
        .ok_or_else(|| "icon frame has the wrong size".to_string())?;
    for (x, y, px) in img.enumerate_pixels_mut() {
        let cx = x as f32 + 0.5;
        let cy = y as f32 + 0.5;
        let qx = (cx - hw).abs() - (hw - radius);
        let qy = (cy - hh).abs() - (hh - radius);
        let outside = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
        if outside > 0.0 {
            px.0[3] = 0;
        }
    }
    Ok(SharedPixelBuffer::clone_from_slice(img.as_raw(), w, h))
}

struct Job {
    package: String,
    ui: slint::Weak<AppWindow>,
}

struct State {
    cache: LogoCache<Pixels>,
    /// Packages with a fetch in flight, so repeated asks share one job.
    pending: HashMap<String, Vec<Waiter>>,
    queue: VecDeque<Job>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        cache: LogoCache::new(CACHE_CAPACITY),
        pending: HashMap::new(),
        queue: VecDeque::new(),
    })
});
static QUEUED: Condvar = Condvar::new();

/// Deliver the icon for `package` to `on_done` on the UI thread; `None`
/// means "keep the text tile". Call from the UI thread: cached and
/// known-bad packages are answered before this returns.
pub fn get(
    ui: slint::Weak<AppWindow>,
    package: &str,
    on_done: impl FnOnce(&AppWindow, Option<Image>) + Send + 'static,
) {
    let mut state = STATE.lock().unwrap();
    let answer = if package.is_empty() {
        Lookup::Failed
    } else {
        state.cache.lookup(package)
    };
    let image = match answer {
        Lookup::Hit(pixels) => match round_corners(&pixels) {
            Ok(rounded) => Some(Image::from_rgba8(rounded)),
            Err(err) => {
                log::warn!("app_icons: {err}");
                Some(Image::from_rgba8(pixels))
            }
        },
        Lookup::Failed => None,
        Lookup::Miss => {
            if let Some(waiters) = state.pending.get_mut(package) {
                waiters.push(Box::new(on_done));
                return;
            }
            state.pending.insert(package.to_string(), vec![Box::new(on_done)]);
            state.queue.push_back(Job {
                package: package.to_string(),
                ui,
            });
            drop(state);
            start_workers();
            QUEUED.notify_one();
            return;
        }
    };
    drop(state);
    if let Some(ui) = ui.upgrade() {
        on_done(&ui, image);
    }
}

/// Like `get`, but a user-chosen image URL goes first, through the logo cache
/// (HTTPS only, size capped); if that fails the launcher icon is used.
pub fn get_for(
    ui: slint::Weak<AppWindow>,
    package: &str,
    custom_url: Option<&str>,
    on_done: impl FnOnce(&AppWindow, Option<Image>) + Send + 'static,
) {
    let Some(url) = custom_url else {
        return get(ui, package, on_done);
    };
    let package = package.to_string();
    crate::logos::get(ui, url, ICON_PX, move |ui, image| match image {
        Some(image) => on_done(ui, Some(image)),
        None => get(ui.as_weak(), &package, on_done),
    });
}

fn start_workers() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        for _ in 0..WORKERS {
            std::thread::spawn(work);
        }
    });
}

fn work() {
    loop {
        let job = {
            let mut state = STATE.lock().unwrap();
            loop {
                if let Some(job) = state.queue.pop_back() {
                    break job;
                }
                state = QUEUED.wait(state).unwrap();
            }
        };
        let result = load(&job.package);
        let (pixels, waiters) = {
            let mut state = STATE.lock().unwrap();
            let waiters = state.pending.remove(&job.package).unwrap_or_default();
            let pixels = match result {
                Ok(pixels) => {
                    state.cache.insert(job.package, pixels.clone());
                    Some(pixels)
                }
                Err(error) => {
                    log::debug!("icon failed: {} ({error})", job.package);
                    state.cache.mark_failed(job.package);
                    None
                }
            };
            (pixels, waiters)
        };
        let weak = job.ui;
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let image = pixels.map(Image::from_rgba8);
            for waiter in waiters {
                waiter(&ui, image.clone());
            }
        });
    }
}

fn load(package: &str) -> Result<Pixels, String> {
    let png = fetch_png(package).ok_or("no icon drawable")?;
    // PNG decode through the shared limited reader (the icon bitmap is
    // created at ICON_PX in Java, so no downscale happens).
    crate::logos::decode(&png, ICON_PX)
}

#[cfg(target_os = "android")]
fn fetch_png(package: &str) -> Option<Vec<u8>> {
    crate::android::app_icon_png(package)
}

#[cfg(not(target_os = "android"))]
fn fetch_png(_package: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_builds_report_every_icon_failed_immediately() {
        // No JNI bridge on host: the loader must answer failed without
        // queueing a job, so the UI keeps its text tile and never blocks.
        if cfg!(target_os = "android") {
            return;
        }
        let state = STATE.lock().unwrap();
        assert!(state.queue.is_empty());
        assert!(state.pending.is_empty());
    }
}
