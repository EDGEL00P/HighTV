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

use crate::AppWindow;
use crate::logos::{LogoCache, Lookup};

/// Decoded icons in memory (64 at 128 px is at most ~4 MB).
const CACHE_CAPACITY: usize = 64;
const WORKERS: usize = 2;
/// Launcher icons render sharp at 128 px on every supported density.
const ICON_PX: u32 = 128;

type Pixels = SharedPixelBuffer<Rgba8Pixel>;
type Waiter = Box<dyn FnOnce(&AppWindow, Option<Image>) + Send>;

/// Apple's smooth-corner shape: UIKit's `bezierPathWithRoundedRect` corner
/// control points, reverse-engineered by PaintCode ("Drawing Code for iOS 7
/// Rounded Rectangles") and expressed per corner in radius-relative inward
/// units (u along one edge, v along the other). Three cubics joined by one
/// short line per corner — no circular-arc "hump".
/// Corner sequence (P0 = start on the first edge, P10 = end on the second).
/// Digits kept verbatim from the source write-up; f32 rounds them anyway.
#[allow(clippy::excessive_precision)]
const CORNER: [(f32, f32); 11] = [
    (1.52866471, 0.0),
    (1.08849323, 0.0), // cp1
    (0.86840689, 0.0), // cp2
    (0.66993427, 0.06549600),
    (0.63149399, 0.07491100),
    (0.37282392, 0.16905899), // cp1
    (0.16906013, 0.37282401), // cp2
    (0.07491176, 0.63149399),
    (0.0, 0.86840701), // cp1
    (0.0, 1.08849299), // cp2
    (0.0, 1.52866483),
];
/// Apple's radius clamp: a corner can never exceed side/2/1.52866 (same
/// verbatim source constant; f32 rounds it).
#[allow(clippy::excessive_precision)]
const CORNER_LIMIT: f32 = 1.52866483;
/// tvOS/iOS icon corner radius (community-measured standard: ~22.37% of the
/// short side; rounded to 22).
const CORNER_RATIO: u32 = 22;
/// Cubic flattening samples per bezier segment (3 segments per corner).
const CURVE_STEPS: usize = 8;

/// Flatten the four Apple corners into one closed outline polygon (pixel
/// coordinates), ready for an even-odd point test.
fn apple_outline(w: f32, h: f32, radius: f32) -> Vec<(f32, f32)> {
    let r = radius.min(w.min(h) / 2.0 / CORNER_LIMIT);
    // Corners as (corner position, inward direction, reversed). The outline
    // is traversed clockwise (top -> right -> bottom -> left), so the TL
    // corner (left edge -> top edge) and the BR corner (right edge -> bottom
    // edge) run against the generated edge-A -> edge-B direction.
    let corners = [
        ((0.0, 0.0), (1.0, 1.0), true), // top-left
        ((w, 0.0), (-1.0, 1.0), false), // top-right
        ((w, h), (-1.0, -1.0), true),   // bottom-right
        ((0.0, h), (1.0, -1.0), false), // bottom-left
    ];
    let mut poly = Vec::with_capacity(CURVE_STEPS * 3 * 4 + 4);
    for (corner, inward, reversed) in corners {
        // Local point in inward units -> pixel space.
        let local = |(u, v): (f32, f32)| (corner.0 + inward.0 * u * r, corner.1 + inward.1 * v * r);
        // Four segments: curve P0->P3, LINE P3->P4, curve P4->P7, curve
        // P7->P10 (indices into CORNER: start, cp1, cp2, end per segment).
        let segments: [(usize, usize, usize, usize, bool); 4] = [
            (0, 1, 2, 3, false),
            (3, 0, 0, 4, true),
            (4, 5, 6, 7, false),
            (7, 8, 9, 10, false),
        ];
        let mut seq = Vec::with_capacity(CURVE_STEPS * 3 + 1);
        seq.push(local(CORNER[0]));
        for (i0, i1, i2, i3, is_line) in segments {
            let p0 = local(CORNER[i0]);
            let p1 = local(CORNER[i1]);
            let p2 = local(CORNER[i2]);
            let p3 = local(CORNER[i3]);
            for s in 1..=CURVE_STEPS {
                let t = s as f32 / CURVE_STEPS as f32;
                let pt = if is_line {
                    (p0.0 + (p3.0 - p0.0) * t, p0.1 + (p3.1 - p0.1) * t)
                } else {
                    let mt = 1.0 - t;
                    let a = mt * mt * mt;
                    let b = 3.0 * mt * mt * t;
                    let c = 3.0 * mt * t * t;
                    let d = t * t * t;
                    (
                        a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
                        a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
                    )
                };
                seq.push(pt);
            }
        }
        if reversed {
            seq.reverse();
        }
        poly.extend(seq);
    }
    poly
}

/// Even-odd point-in-polygon test.
fn inside_poly(poly: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if (yi > y) != (yj > y) {
            let cross = (xj - xi) * (y - yi) / (yj - yi) + xi;
            if x < cross {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn round_corners(pixels: &Pixels) -> Result<Pixels, String> {
    let (w, h) = (pixels.width(), pixels.height());
    let radius = w.min(h) * CORNER_RATIO / 100;
    let poly = apple_outline(w as f32, h as f32, radius as f32);
    let mut img = image::RgbaImage::from_raw(w, h, pixels.as_bytes().to_vec())
        .ok_or_else(|| "icon frame has the wrong size".to_string())?;
    for (x, y, px) in img.enumerate_pixels_mut() {
        if !inside_poly(&poly, x as f32 + 0.5, y as f32 + 0.5) {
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
    let mut state = STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let answer = if package.is_empty() {
        Lookup::Failed
    } else {
        state.cache.lookup(package)
    };
    let image = match answer {
        Lookup::Hit(pixels) => Some(Image::from_rgba8(pixels)),
        Lookup::Failed => None,
        Lookup::Miss => {
            if let Some(waiters) = state.pending.get_mut(package) {
                waiters.push(Box::new(on_done));
                return;
            }
            state
                .pending
                .insert(package.to_string(), vec![Box::new(on_done)]);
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
            let mut state = STATE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            loop {
                if let Some(job) = state.queue.pop_back() {
                    break job;
                }
                state = QUEUED
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };
        let result = load(&job.package);
        let (pixels, waiters) = {
            let mut state = STATE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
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
    let pixels = crate::logos::decode(&png, ICON_PX)?;
    // Mask on the worker (off the UI thread) so fresh and cached deliveries
    // carry the same shape.
    match round_corners(&pixels) {
        Ok(rounded) => Ok(rounded),
        Err(err) => {
            log::warn!("app_icons: {err}");
            Ok(pixels)
        }
    }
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
        let state = STATE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(state.queue.is_empty());
        assert!(state.pending.is_empty());
    }

    #[test]
    fn apple_corner_mask_cuts_the_smooth_shape() {
        if cfg!(target_os = "android") {
            return;
        }
        let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 255, 255, 255]));
        let pixels = SharedPixelBuffer::clone_from_slice(img.as_raw(), 64, 64);
        let rounded = round_corners(&pixels).expect("mask runs");
        let out = image::RgbaImage::from_raw(64, 64, rounded.as_bytes().to_vec()).unwrap();
        // Far corner and opposite far corner: fully cut.
        assert_eq!(out.get_pixel(0, 0).0[3], 0);
        assert_eq!(out.get_pixel(63, 63).0[3], 0);
        // Straight-edge midpoints stay opaque.
        assert_eq!(out.get_pixel(32, 0).0[3], 255);
        assert_eq!(out.get_pixel(0, 32).0[3], 255);
        assert_eq!(out.get_pixel(16, 16).0[3], 255);
        // The Apple cut is fatter than the circular arc at the same radius:
        // pixel (10, 0) sits inside the circular arc (old mask: opaque) but
        // outside Apple's smooth corner (this mask: transparent).
        assert_eq!(out.get_pixel(10, 0).0[3], 0);
        // One pixel further along the same edge is inside both shapes.
        assert_eq!(out.get_pixel(11, 0).0[3], 255);
    }
}
