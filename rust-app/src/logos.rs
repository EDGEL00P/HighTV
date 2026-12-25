//! Channel / station logos: fetched, decoded and downscaled off the UI thread,
//! kept in a small LRU. Any failure falls back to the monogram, and a URL is
//! attempted once per app run.
//!
//! `slint::Image` is not `Send`, so the cache holds pixel buffers and each
//! delivery wraps one on the UI thread.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;
use std::sync::{Condvar, LazyLock, Mutex, Once};

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::{AppWindow, config, home};

/// Decoded logos kept in memory (48 at 128 px is at most ~3 MB).
const CACHE_CAPACITY: usize = 48;
const WORKERS: usize = 3;
const TIMEOUT_SECS: u64 = 10;
const MAX_DOWNLOAD_BYTES: u64 = 1024 * 1024;
/// Decoder limits: a small file must not expand into a huge bitmap.
const MAX_SOURCE_DIM: u32 = 4096;
const MAX_DECODE_ALLOC: u64 = 32 * 1024 * 1024;

pub(crate) type Pixels = SharedPixelBuffer<Rgba8Pixel>;
type Waiter = Box<dyn FnOnce(&AppWindow, Option<Image>) + Send>;

/// Least-recently-used map by URL, plus the URLs that already failed.
/// Shared with the app-icon cache (same shape, different key source).
pub(crate) struct LogoCache<V> {
    capacity: usize,
    /// Least recently used first.
    pub(crate) entries: VecDeque<(String, V)>,
    failed: HashSet<String>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Lookup<V> {
    Hit(V),
    Failed,
    Miss,
}

impl<V: Clone> LogoCache<V> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: VecDeque::new(),
            failed: HashSet::new(),
        }
    }

    pub(crate) fn lookup(&mut self, url: &str) -> Lookup<V> {
        if self.failed.contains(url) {
            return Lookup::Failed;
        }
        let Some(position) = self.entries.iter().position(|(key, _)| key == url) else {
            return Lookup::Miss;
        };
        let Some(entry) = self.entries.remove(position) else {
            return Lookup::Miss;
        };
        let value = entry.1.clone();
        self.entries.push_back(entry);
        Lookup::Hit(value)
    }

    pub(crate) fn insert(&mut self, url: String, value: V) {
        self.entries.retain(|(key, _)| *key != url);
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((url, value));
    }

    pub(crate) fn mark_failed(&mut self, url: String) {
        self.failed.insert(url);
    }
}

struct Job {
    url: String,
    max_dim: u32,
    ui: slint::Weak<AppWindow>,
}

struct State {
    cache: LogoCache<Pixels>,
    /// Callbacks waiting on a URL that is queued or downloading.
    pending: HashMap<String, Vec<Waiter>>,
    /// Newest last; workers take the newest so the focused preview wins.
    queue: Vec<Job>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        cache: LogoCache::new(CACHE_CAPACITY),
        pending: HashMap::new(),
        queue: Vec::new(),
    })
});
static QUEUED: Condvar = Condvar::new();

/// Deliver the logo at `url`, scaled to fit `max_dim` pixels, to `on_done` on/// the UI thread; `None` means "draw the monogram". Call from the UI thread:
/// cached and known-bad URLs are answered before this returns.
pub fn get(
    ui: slint::Weak<AppWindow>,
    url: &str,
    max_dim: u32,
    on_done: impl FnOnce(&AppWindow, Option<Image>) + Send + 'static,
) {
    let mut state = STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let answer = if url.is_empty() {
        Lookup::Failed
    } else {
        state.cache.lookup(url)
    };
    let image = match answer {
        Lookup::Hit(pixels) => Some(Image::from_rgba8(pixels)),
        Lookup::Failed => None,
        Lookup::Miss => {
            if let Some(waiters) = state.pending.get_mut(url) {
                waiters.push(Box::new(on_done));
                return;
            }
            state
                .pending
                .insert(url.to_string(), vec![Box::new(on_done)]);
            state.queue.push(Job {
                url: url.to_string(),
                max_dim,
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
                if let Some(job) = state.queue.pop() {
                    break job;
                }
                state = QUEUED
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };
        let result = load(&job.url, job.max_dim);
        let (pixels, waiters) = {
            let mut state = STATE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let waiters = state.pending.remove(&job.url).unwrap_or_default();
            let pixels = match result {
                Ok(pixels) => {
                    state.cache.insert(job.url, pixels.clone());
                    Some(pixels)
                }
                Err(error) => {
                    log::debug!("logo failed: {} ({error})", job.url);
                    state.cache.mark_failed(job.url);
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

fn load(url: &str, max_dim: u32) -> Result<Pixels, String> {
    if !(url.starts_with("https://") && config::is_allowed_fetch_url(url)) {
        return Err("logo URL is not HTTPS".into());
    }
    let bytes = home::get_bytes(url, TIMEOUT_SECS, MAX_DOWNLOAD_BYTES)?;
    decode(&bytes, max_dim)
}

pub(crate) fn decode(bytes: &[u8], max_dim: u32) -> Result<Pixels, String> {
    decode_limited(bytes, max_dim, MAX_SOURCE_DIM, MAX_DECODE_ALLOC)
}

/// `decode` with the caller's decoder limits (wallpapers are far larger).
pub(crate) fn decode_limited(
    bytes: &[u8],
    max_dim: u32,
    max_source_dim: u32,
    max_alloc: u64,
) -> Result<Pixels, String> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_source_dim);
    limits.max_image_height = Some(max_source_dim);
    limits.max_alloc = Some(max_alloc);
    reader.limits(limits);
    let mut decoded = reader.decode().map_err(|error| error.to_string())?;
    // `thumbnail` would also scale small logos up.
    if decoded.width() > max_dim || decoded.height() > max_dim {
        decoded = decoded.thumbnail(max_dim, max_dim);
    }
    let rgba = decoded.into_rgba8();
    Ok(Pixels::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_evicts_the_least_recently_used_at_capacity() {
        let mut cache = LogoCache::new(2);
        cache.insert("a".into(), 1);
        cache.insert("b".into(), 2);
        assert_eq!(cache.lookup("a"), Lookup::Hit(1));
        cache.insert("c".into(), 3);
        assert_eq!(cache.lookup("b"), Lookup::Miss);
        assert_eq!(cache.lookup("a"), Lookup::Hit(1));
        assert_eq!(cache.lookup("c"), Lookup::Hit(3));
        assert_eq!(cache.entries.len(), 2);
    }

    #[test]
    fn cache_keys_by_url_and_replaces_without_evicting() {
        let mut cache = LogoCache::new(2);
        cache.insert("a".into(), 1);
        cache.insert("b".into(), 2);
        cache.insert("a".into(), 9);
        assert_eq!(cache.lookup("a"), Lookup::Hit(9));
        assert_eq!(cache.lookup("b"), Lookup::Hit(2));
    }

    #[test]
    fn cache_reports_failed_urls_so_they_are_not_refetched() {
        let mut cache: LogoCache<u32> = LogoCache::new(1);
        cache.mark_failed("bad".into());
        cache.insert("good".into(), 1);
        cache.insert("other".into(), 2);
        assert_eq!(cache.lookup("bad"), Lookup::Failed);
        assert_eq!(cache.lookup("unknown"), Lookup::Miss);
    }

    #[test]
    fn decode_rejects_bytes_that_are_not_an_image() {
        assert!(decode(b"<html></html>", 96).is_err());
    }
}
