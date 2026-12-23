//! G0 SPIKE — alhazen-core as the candidate Rust IPTV engine.
//!
//! Selected with a launch extra: `--es engine alhazen` (or HIGH_TV_ENGINE
//! env). Everything else — the player screen, BACK handling, the media
//! session — flows through the same calls mpv uses; `player.rs` routes here
//! when `enabled()` is true, so both engines never run at once.
//!
//! Scope: open -> BGRA frame pump -> `slint::Image` (the same software seam
//! mpv uses), play/pause, seek, volume, async teardown off the UI thread.
//! NOT the integration: no Player trait yet, no zero-copy MediaCodec
//! presenter path, position/duration by polling. Measure click->video,
//! decode health, audio output, PSS and APK delta on real hardware before
//! ANY decision against mpv. aws-lc-sys (ureq's default rustls provider)
//! rides along in this build — a vendored `rustls-no-provider`+ring patch is
//! the follow-up if the engine wins.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use alhazen_core::{Player, PlayerConfig, PlayerEvent, PlayerState, Source, VideoFrame};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

use crate::android;
use crate::player::{end_session, fail, format_seconds, media};
use crate::AppWindow;

/// Engine selection, cached: one JNI read per process, never per open.
fn selected() -> bool {
    static SELECTED: OnceLock<bool> = OnceLock::new();
    *SELECTED.get_or_init(|| match android::intent_extra("engine").as_deref() {
        Some("alhazen") => true,
        _ => std::env::var("HIGH_TV_ENGINE").is_ok_and(|v| v == "alhazen"),
    })
}

pub fn enabled() -> bool {
    selected()
}

fn slot() -> &'static Mutex<Option<Arc<Player>>> {
    static PLAYER: OnceLock<Mutex<Option<Arc<Player>>>> = OnceLock::new();
    PLAYER.get_or_init(|| Mutex::new(None))
}

fn opened_at() -> &'static Mutex<Option<Instant>> {
    static OPENED_AT: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    OPENED_AT.get_or_init(|| Mutex::new(None))
}

fn frame_size_slot() -> &'static Mutex<(u32, u32)> {
    static FRAME_SIZE: OnceLock<Mutex<(u32, u32)>> = OnceLock::new();
    FRAME_SIZE.get_or_init(|| Mutex::new((960, 540)))
}

static FRAME_LOGGED: AtomicBool = AtomicBool::new(false);

/// Open `url` on the alhazen engine. The heavy work (open, HLS, decode)
/// happens on this worker thread; only frame uploads land on the UI thread.
pub fn open(ui: &AppWindow, title: &str, url: &str) {
    ui.set_player_title(title.into());
    ui.set_player_error("".into());
    ui.set_player_state("loading".into());
    let physical = ui.window().size();
    let (width, height) =
        crate::player_frame_size(physical.width, physical.height, ui.window().scale_factor());
    *frame_size_slot().lock().unwrap() = (width as u32, height as u32);
    // A new open replaces any session left from a previous stream.
    end_session();
    media().lock().unwrap().0 = title.to_string();
    *opened_at().lock().unwrap() = Some(Instant::now());
    FRAME_LOGGED.store(false, Ordering::SeqCst);
    log::info!("player[alhazen]: opening {title}");

    let url = url.to_string();
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let started = Instant::now();
        let (max_w, max_h) = *frame_size_slot().lock().unwrap();
        let config = PlayerConfig {
            max_output_size: Some((max_w, max_h)),
            ..PlayerConfig::default()
        };
        let player = match Source::parse(&url).and_then(|source| Player::open(source, config)) {
            Ok(player) => Arc::new(player),
            Err(error) => {
                let message = error.to_string();
                post(&weak, move |ui| fail(ui, &message));
                return;
            }
        };
        log::info!("player[alhazen]: engine open {} ms (total {} ms)",
            started.elapsed().as_millis(),
            opened_at().lock().unwrap().map(|t| t.elapsed().as_millis()).unwrap_or(0));
        player.play();
        *slot().lock().unwrap() = Some(Arc::clone(&player));

        let events = player.events();
        let mut last_pts = Duration::MAX;
        loop {
            // close() empties the slot; the worker drops its own Arc here,
            // off the UI thread (the mpv ANR lesson).
            if slot().lock().unwrap().is_none() {
                break;
            }
            let mut stop = false;
            for event in events.try_iter() {
                match event {
                    PlayerEvent::Error(error) => {
                        let message = error.to_string();
                        post(&weak, move |ui| fail(ui, &message));
                        stop = true;
                        break;
                    }
                    PlayerEvent::Ended => {
                        post(&weak, |ui| ui.set_player_state("idle".into()));
                        stop = true;
                        break;
                    }
                    _ => {}
                }
            }
            if stop {
                break;
            }
            if let Some(VideoFrame::Bgra { width, height, bgra, pts }) = player.current_frame() {
                if pts != last_pts {
                    last_pts = pts;
                    let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
                    let (dst_rows, _) = pixels.make_mut_bytes().as_chunks_mut::<4>();
                    let (src_rows, _) = bgra.as_chunks::<4>();
                    for (dst, src) in dst_rows.iter_mut().zip(src_rows) {
                        // BGRA -> RGBA: slint's from_rgba8 wants RGBA order.
                        dst[0] = src[2];
                        dst[1] = src[1];
                        dst[2] = src[0];
                        dst[3] = src[3];
                    }
                    let first = !FRAME_LOGGED.swap(true, Ordering::SeqCst);
                    let weak_frame = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak_frame.upgrade() {
                            ui.set_player_frame(Image::from_rgba8(pixels));
                            if first {
                                mark_playing(&ui);
                            }
                        }
                    });
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(player);
    });
}

/// Run `draw` on the UI thread.
fn post(ui: &slint::Weak<AppWindow>, draw: impl FnOnce(&AppWindow) + Send + 'static) {
    let weak = ui.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            draw(&ui);
        }
    });
}

/// First-frame bookkeeping: player state + the media session, once.
fn mark_playing(ui: &AppWindow) {
    if ui.get_player_state().as_str() == "playing" {
        return;
    }
    ui.set_player_state("playing".into());
    if let Some(started) = *opened_at().lock().unwrap() {
        log::info!("player[alhazen]: first frame {} ms after open",
            started.elapsed().as_millis());
    }
    let mut state = media().lock().unwrap();
    if !state.2 {
        state.1 = true;
        state.2 = true;
        let title = state.0.clone();
        drop(state);
        if !android::playback_update(&title, true) {
            media().lock().unwrap().2 = false;
        }
    }
}

/// Current playback position in seconds, or None when nothing is open.
pub fn position() -> Option<f64> {
    slot().lock().unwrap().as_ref().map(|player| player.position().as_secs_f64())
}

/// Total duration in seconds, or None when unknown (live reports None).
pub fn duration() -> Option<f64> {
    slot().lock().unwrap().as_ref().and_then(|player| player.duration()).map(|d| d.as_secs_f64())
}

/// Whether playback is currently paused.
pub fn is_paused() -> Option<bool> {
    slot().lock().unwrap().as_ref().map(|player| player.state() == PlayerState::Paused)
}

pub fn position_text() -> Option<String> {
    position().map(format_seconds)
}

pub fn duration_text() -> Option<String> {
    duration().map(format_seconds)
}

/// OK on the player: pause or resume.
pub fn toggle_pause() {
    if let Some(player) = slot().lock().unwrap().as_ref() {
        let paused = player.state() == PlayerState::Paused;
        if paused {
            player.play();
        } else {
            player.pause();
        }
        publish_resumed(!paused);
    }
}

/// Media-session play/pause: unused by the spike (native_command is
/// mpv-only), kept as the seam for the Player-trait integration.
#[allow(dead_code)]
fn set_paused(paused: bool) {
    if let Some(player) = slot().lock().unwrap().as_ref() {
        if paused {
            player.pause();
        } else {
            player.play();
        }
        publish_resumed(!paused);
    }
}

/// Record the play/pause state and refresh the notification when active.
fn publish_resumed(playing: bool) {
    let mut state = media().lock().unwrap();
    state.1 = playing;
    if !state.2 {
        return;
    }
    let (title, playing) = (state.0.clone(), state.1);
    drop(state);
    if !android::playback_update(&title, playing) {
        media().lock().unwrap().2 = false;
    }
}

/// Relative seek (LEFT/RIGHT), clamped; None when not seekable.
pub fn seek_relative(delta: f64) -> Option<f64> {
    let player = slot().lock().unwrap().as_ref().map(Arc::clone)?;
    if !player.is_seekable() {
        return None;
    }
    let target = (position()? + delta).max(0.0);
    player.seek(Duration::from_secs_f64(target));
    Some(target)
}

/// Nudge the volume by `delta` percent, clamped to 0-100.
pub fn step_volume(delta: i32) -> Option<i32> {
    let player = slot().lock().unwrap().as_ref().map(Arc::clone)?;
    let next = ((player.volume() * 100.0).round() as i32 + delta).clamp(0, 100);
    player.set_volume(next as f32 / 100.0);
    Some(next)
}

/// Leave the player: clear the slot synchronously, drop the engine on a
/// worker thread (the UI thread never waits on decoder teardown).
pub fn close() {
    end_session();
    if let Some(player) = slot().lock().unwrap().take() {
        std::thread::spawn(move || drop(player));
    }
}

// GAP (spike scope): the media session's native play/pause command
// (player.rs native_command) drives mpv only; with the alhazen engine the
// notification buttons no-op until the Player trait lands.
