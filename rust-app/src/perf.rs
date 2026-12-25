//! Frame instrumentation — the numbers behind every perf gate.
//!
//! A rendering notifier records frame periods only while a key is being
//! handled (an activity window, so idle 500 ms repaint ticks never pollute
//! the pacing numbers), scene render time (Before→After), and key→frame
//! latency samples into rings. A timer publishes percentiles to the overlay.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::RenderingState;

/// Active frames kept for pacing percentiles (~2 s at 60 fps).
const RING: usize = 120;
/// Key→frame samples kept for the focus-latency percentiles.
const KEY_RING: usize = 60;
/// Frames within this window after a focus move count as active; it matches
/// the 150 ms focus animation so idle 500 ms repaint ticks never get counted.
const ACTIVE_WINDOW: Duration = Duration::from_millis(180);

/// Return freed heap pages to the OS (bionic allocator).
///
/// Parsing the live ~160 MB XMLTV guide peaks the native heap, and Android's
/// allocator keeps freed pages mapped afterwards: idle PSS stayed ~141 MB
/// (over the 120 MB budget) after a Guide visit until process restart.
/// `M_PURGE` is API 28+; `mallopt` exists since API 26 and returns 0 on older
/// releases, so calling it is safe for minSdk 26.
pub fn purge_heap() {
    #[cfg(target_os = "android")]
    unsafe {
        unsafe extern "C" {
            fn mallopt(option: i32, value: i32) -> i32;
        }
        const M_DECAY_TIME: i32 = -100;
        const M_PURGE: i32 = -101;
        let _ = mallopt(M_DECAY_TIME, 0);
        let _ = mallopt(M_PURGE, 0);
    }
}

pub struct FrameStats {
    start: Instant,
    inner: Mutex<Inner>,
}

struct Inner {
    screen: String,
    first_frame_ms: Option<f64>,
    last_after: Option<Instant>,
    before: Option<Instant>,
    active_until: Option<Instant>,
    periods: VecDeque<f64>,
    render_ms: f64,
    pending_keys: VecDeque<Instant>,
    key_latencies: VecDeque<f64>,
}

impl FrameStats {
    pub fn new(start: Instant) -> Arc<Self> {
        Arc::new(Self {
            start,
            inner: Mutex::new(Inner {
                screen: "home".into(),
                first_frame_ms: None,
                last_after: None,
                before: None,
                active_until: None,
                periods: VecDeque::with_capacity(RING),
                render_ms: 0.0,
                pending_keys: VecDeque::with_capacity(KEY_RING),
                key_latencies: VecDeque::with_capacity(KEY_RING),
            }),
        })
    }

    /// Switch the active screen: start fresh per-screen pacing and key
    /// latency rings so the overlay reports numbers for the current screen.
    pub fn note_screen(&self, screen: &str) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if inner.screen == screen {
            return;
        }
        inner.screen = screen.to_string();
        inner.periods.clear();
        inner.key_latencies.clear();
        inner.pending_keys.clear();
        inner.active_until = None;
        inner.last_after = None;
        inner.render_ms = 0.0;
    }

    /// A remote key was pressed: open the active window and queue its
    /// timestamp. The next rendered frame closes the latency loop.
    pub(crate) fn note_key(&self) {
        let now = Instant::now();
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner.active_until = Some(now + ACTIVE_WINDOW);
        // The first frame after the key closes the latency loop; do not let
        // the idle gap before the key show up as a "frame period".
        inner.last_after = None;
        if inner.pending_keys.len() < 16 {
            inner.pending_keys.push_back(now);
        }
    }

    pub(crate) fn record(&self, state: RenderingState) {
        let now = Instant::now();
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match state {
            RenderingState::BeforeRendering => inner.before = Some(now),
            RenderingState::AfterRendering => {
                if inner.first_frame_ms.is_none() {
                    inner.first_frame_ms =
                        Some(now.duration_since(self.start).as_secs_f64() * 1000.0);
                }
                while let Some(key) = inner.pending_keys.pop_front() {
                    inner
                        .key_latencies
                        .push_back(now.duration_since(key).as_secs_f64() * 1000.0);
                    while inner.key_latencies.len() > KEY_RING {
                        inner.key_latencies.pop_front();
                    }
                }
                let active = inner.active_until.is_some_and(|until| now <= until);
                if let Some(last) = inner.last_after
                    && active {
                        inner
                            .periods
                            .push_back(now.duration_since(last).as_secs_f64() * 1000.0);
                        while inner.periods.len() > RING {
                            inner.periods.pop_front();
                        }
                    }
                if let Some(before) = inner.before.take() {
                    inner.render_ms = now.duration_since(before).as_secs_f64() * 1000.0;
                }
                inner.last_after = Some(now);
            }
            _ => {}
        }
    }

    /// One line for the debug overlay HUD: renderer, screen, uptime,
    /// active-frame percentiles, key→frame p95, scene time, first frame,
    /// RSS. Single line — the HUD badge is one build line + this.
    pub fn snapshot(&self, renderer: &str) -> String {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let frame_pct = percentiles(inner.periods.iter().copied());
        let key_pct = percentiles(inner.key_latencies.iter().copied());
        format!(
            "{renderer} · {} · {:4.1}s · p50 {} p95 {} p99 {} · key {}·{} ms · sc {:.1} · first {} · RSS {}",
            inner.screen,
            self.start.elapsed().as_secs_f64(),
            frame_pct
                .map(|p| format!("{:.1}", p[0]))
                .unwrap_or_else(|| "–".into()),
            frame_pct
                .map(|p| format!("{:.1}", p[1]))
                .unwrap_or_else(|| "–".into()),
            frame_pct
                .map(|p| format!("{:.1}", p[2]))
                .unwrap_or_else(|| "–".into()),
            inner.key_latencies.len(),
            key_pct
                .map(|p| format!("{:.0}", p[1]))
                .unwrap_or_else(|| "–".into()),
            inner.render_ms,
            inner
                .first_frame_ms
                .map(|v| format!("{v:.0} ms"))
                .unwrap_or_else(|| "–".into()),
            rss_mb()
                .map(|v| format!("{v:.0} MB"))
                .unwrap_or_else(|| "–".into()),
        )
    }
}

/// p50/p95/p99 of a sample set, or None when there are no samples.
fn percentiles(samples: impl Iterator<Item = f64>) -> Option<[f64; 3]> {
    let mut sorted: Vec<f64> = samples.collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(|a, b| a.total_cmp(b));
    let at =
        |p: f64| sorted[(((sorted.len() - 1) as f64 * p).round() as usize).min(sorted.len() - 1)];
    Some([at(0.50), at(0.95), at(0.99)])
}

/// Resident memory from /proc/self/status (VmRSS in kB), so it stays correct
/// on both 4 KB and 16 KB page devices. Absent on Windows.
fn rss_mb() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb: f64 = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:")?.split_whitespace().next())?
        .parse()
        .ok()?;
    Some(kb / 1024.0)
}
