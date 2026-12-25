//! The player: libmpv (via mpv-engine) software-rendered into a Slint image.
//!
//! Android only: libmpv is only available for the Android targets here
//! (`libs/<abi>/libmpv.so`, extracted from mpv-android). The render seam is
//! the software backend on purpose: frames arrive as RGBA bytes that Slint
//! uploads, so no GL context has to be shared with the UI renderer. The GL
//! attach path is the later optimization for the 2019 box.
//!
//! Threading contract (from mpv-engine): the update callback fires on mpv's
//! render thread and must not call back into the engine; it only posts to the
//! Slint event loop, where the frame is actually drawn.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use jni::Env;
use jni::native_method;
use jni::objects::{JClass, JString};
use mpv_engine::{Engine, PlaybackEvent};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

use crate::AppWindow;
use crate::android;
use crate::player_alhazen;

/// mpv engine properties.
const PROP_TLS_CA_FILE: &str = "tls-ca-file";
const PROP_YTDL: &str = "ytdl";
const PROP_YTDL_DISABLED: &str = "no";
/// Bitstream passthrough (IEC 61937) for the formats Android's AudioTrack
/// accepts; mpv-android's `audiotrack` AO implements the AudioTrack passthrough
/// path (`ENCODING_IEC61937`). Streams with other codecs decode to PCM as usual.
const PROP_AUDIO_SPDIF: &str = "audio-spdif";
const PROP_AUDIO_SPDIF_CODECS: &str = "ac3,eac3,dts,dts-hd,truehd";

/// Android ships its CA roots as individual PEM files; libcurl needs one
/// bundle. The system root store directory, the cached output name in the
/// app's files dir, and the bundled Mozilla fallback in APK assets.
const CA_ROOTS_DIR: &str = "/system/etc/security/cacerts";
const CA_BUNDLE_NAME: &str = "cacerts.pem";
const CA_ASSET_NAME: &str = "cacert.pem";

struct Player {
    engine: Arc<Engine>,
}

static PLAYER: OnceLock<Mutex<Option<Player>>> = OnceLock::new();
/// Current software video frame size (logical window pixels).
static FRAME_SIZE: OnceLock<Mutex<(i32, i32)>> = OnceLock::new();
/// When the last channel was opened: the click→video budget is measured from
/// here to the first rendered video frame.
static OPENED_AT: OnceLock<Mutex<Option<std::time::Instant>>> = OnceLock::new();
/// Whether the first software video frame has been logged for this open.
static FRAME_LOGGED: AtomicBool = AtomicBool::new(false);

fn frame_size() -> &'static Mutex<(i32, i32)> {
    FRAME_SIZE
        .get_or_init(|| Mutex::new((crate::FALLBACK_FRAME_WIDTH, crate::FALLBACK_FRAME_HEIGHT)))
}

fn slot() -> &'static Mutex<Option<Player>> {
    PLAYER.get_or_init(|| Mutex::new(None))
}

fn opened_at() -> &'static Mutex<Option<std::time::Instant>> {
    OPENED_AT.get_or_init(|| Mutex::new(None))
}

/// Media session state shared with PlaybackService: (title, playing, active).
/// `active` means the foreground service owns a Now Playing notification.
pub(crate) fn media() -> &'static Mutex<(String, bool, bool)> {
    static MEDIA: OnceLock<Mutex<(String, bool, bool)>> = OnceLock::new();
    MEDIA.get_or_init(|| Mutex::new((String::new(), false, false)))
}

/// Current playback position in seconds, or None when nothing is open.
pub fn position() -> Option<f64> {
    if player_alhazen::enabled() {
        return player_alhazen::position();
    }
    slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .and_then(|player| player.engine.get_property::<f64>("time-pos").ok())
}

/// Total duration in seconds, or None when unknown (live streams report None).
pub fn duration() -> Option<f64> {
    if player_alhazen::enabled() {
        return player_alhazen::duration();
    }
    slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .and_then(|player| player.engine.get_property::<f64>("duration").ok())
}

/// Whether playback is currently paused.
pub fn is_paused() -> Option<bool> {
    if player_alhazen::enabled() {
        return player_alhazen::is_paused();
    }
    slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .map(|player| player.engine.is_paused())
}

/// Format seconds as `MM:SS` (or `HH:MM:SS` over an hour).
pub fn position_text() -> Option<String> {
    if player_alhazen::enabled() {
        return player_alhazen::position_text();
    }
    position().map(format_seconds)
}

/// Format seconds as `MM:SS` (or `HH:MM:SS` over an hour).
pub fn duration_text() -> Option<String> {
    if player_alhazen::enabled() {
        return player_alhazen::duration_text();
    }
    duration().map(format_seconds)
}

pub(crate) fn format_seconds(seconds: f64) -> String {
    let total = seconds.max(0.0) as i64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

/// Record the play/pause state and refresh the notification when active.
fn publish_playing(playing: bool) {
    let mut state = media()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.1 = playing;
    if !state.2 {
        return;
    }
    let (title, playing) = (state.0.clone(), state.1);
    drop(state);
    android::playback_update(&title, playing);
}

/// Tear down the Now Playing notification (idempotent).
pub(crate) fn end_session() {
    let mut state = media()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !state.2 {
        return;
    }
    state.2 = false;
    state.1 = false;
    drop(state);
    android::playback_stop();
}

thread_local! {
    /// Reused across frames: an RGBA frame is ~2 MB at 960x540 and must not be
    /// reallocated on every update.
    static FRAME: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Open `url`, reusing the engine if it already exists (one player per
/// process). Errors land in the player screen's error state, never a panic.
pub fn open(ui: &AppWindow, title: &str, url: &str) {
    if player_alhazen::enabled() {
        if crate::has_pending_subtitle() {
            log::info!(
                "player: saved subtitle kept — the alhazen engine has no subtitle support yet; it attaches on the next mpv open"
            );
        }
        return player_alhazen::open(ui, title, url);
    }
    ui.set_player_title(title.into());
    ui.set_player_error("".into());
    ui.set_player_state("loading".into());
    let physical = ui.window().size();
    let (frame_width, frame_height) =
        crate::player_frame_size(physical.width, physical.height, ui.window().scale_factor());
    *frame_size()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = (frame_width, frame_height);
    log::info!("player: frame {frame_width}x{frame_height}");
    // A new open replaces any session left from a previous stream.
    end_session();
    {
        let mut state = media()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.0 = title.to_string();
        state.1 = false;
    }
    *opened_at()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(std::time::Instant::now());
    let started = std::time::Instant::now();
    FRAME_LOGGED.store(false, Ordering::SeqCst);
    log::info!("player: opening {title}");

    let mut guard = slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(player) = guard.as_ref() {
        log::info!(
            "player: warm engine reused after {} ms",
            started.elapsed().as_millis()
        );
        let _ = player.engine.stop();
        if let Err(error) = player.engine.load(url) {
            fail(ui, &error.to_string());
        }
        return;
    }

    let build_started = std::time::Instant::now();
    let engine = match Engine::video()
        .property(PROP_AUDIO_SPDIF, PROP_AUDIO_SPDIF_CODECS)
        .build()
    {
        Ok(engine) => Arc::new(engine),
        Err(error) => {
            fail(ui, &error.to_string());
            return;
        }
    };
    log::info!(
        "player: engine built in {} ms",
        build_started.elapsed().as_millis()
    );

    let attach_started = std::time::Instant::now();
    let weak_ui = ui.as_weak();
    let weak_engine = Arc::downgrade(&engine);
    if let Err(error) = engine.attach_sw_render(move || {
        let Some(engine) = weak_engine.upgrade() else {
            return;
        };
        let weak_ui = weak_ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak_ui.upgrade() {
                draw(&engine, &ui);
            }
        });
    }) {
        fail(ui, &error.to_string());
        return;
    }
    log::info!(
        "player: render attached in {} ms",
        attach_started.elapsed().as_millis()
    );

    // mpv-android's libcurl has no CA store when embedded in another app, so
    // HTTPS fails certificate verification (verified in mpv's log). Android
    // keeps its roots as individual PEM files: bundle them once for libcurl.
    let ca_started = std::time::Instant::now();
    #[allow(clippy::collapsible_if)]
    if let Some(bundle) = ca_bundle() {
        if let Err(error) = engine.set_property(PROP_TLS_CA_FILE, bundle.as_str()) {
            log::warn!("player: tls-ca-file rejected: {error}");
        }
    }
    log::info!(
        "player: ca bundle applied in {} ms",
        ca_started.elapsed().as_millis()
    );
    // Playback events (Loaded / Failed / Ended) drive the player state:
    // audio-only streams never deliver a video frame, and mid-stream errors
    // only arrive through this queue. mpv fires the wakeup on its own
    // threads, so post to the Slint event loop before pumping.
    let weak_events_ui = ui.as_weak();
    let weak_events_engine = Arc::downgrade(&engine);
    engine.set_wakeup_callback(move || {
        let Some(engine) = weak_events_engine.upgrade() else {
            return;
        };
        let weak_ui = weak_events_ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak_ui.upgrade() {
                pump_events(&engine, &ui);
            }
        });
    });

    // No external yt-dlp subprocesses on a TV.
    let _ = engine.set_property(PROP_YTDL, PROP_YTDL_DISABLED);

    let load_started = std::time::Instant::now();
    if let Err(error) = engine.load(url) {
        fail(ui, &error.to_string());
        return;
    }
    log::info!(
        "player: load issued {} ms after open (load call {} ms)",
        started.elapsed().as_millis(),
        load_started.elapsed().as_millis()
    );
    *guard = Some(Player { engine });
}

/// Render the newest frame and upload it. Runs on the Slint UI thread.
fn draw(engine: &Engine, ui: &AppWindow) {
    // The documented "a new frame should be drawn" signal.
    if !engine.render_update() {
        return;
    }
    FRAME.with(|frame| {
        let (width, height) = *frame_size()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut buffer = frame.borrow_mut();
        if let Err(error) = engine.render_sw(width, height, &mut buffer) {
            log::warn!("player: render_sw failed: {error}");
            return;
        }
        let expected = width as usize * height as usize * 4;
        if buffer.len() != expected {
            return;
        }
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(width as u32, height as u32);
        pixels.make_mut_bytes().copy_from_slice(buffer.as_slice());
        ui.set_player_frame(Image::from_rgba8(pixels));
        #[allow(clippy::collapsible_if)]
        if !FRAME_LOGGED.swap(true, Ordering::SeqCst) {
            if let Some(started) = *opened_at()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
            {
                log::info!(
                    "player: first frame {} ms after open",
                    started.elapsed().as_millis()
                );
            }
        }
        mark_playing(ui, engine);
    });
}

/// Mark playback as live and bring up the media session once. Called on the
/// first video frame and on mpv's Loaded event (audio-only streams).
fn mark_playing(ui: &AppWindow, engine: &Engine) {
    if ui.get_player_state().as_str() == "playing" {
        return;
    }
    ui.set_player_state("playing".into());
    // A subtitle saved on the Subtitles screen attaches once the file is
    // actually loaded — sub-add before this races the async loadfile. One
    // mpv call per open (fat-call rule).
    if let Some(path) = crate::take_pending_subtitle() {
        match engine.command("sub-add", &[path.as_str(), "select"]) {
            Ok(()) => log::info!("player: subtitle attached: {path}"),
            Err(error) => log::warn!("player: sub-add {path} failed: {error}"),
        }
    }
    let playing = !engine.is_paused();
    log::info!(
        "player: audio codec={} out={}",
        engine
            .get_property::<String>("audio-codec")
            .unwrap_or_else(|_| "?".into()),
        engine
            .get_property::<String>("audio-out-params")
            .unwrap_or_else(|_| "?".into()),
    );
    let mut state = media()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !state.2 {
        state.1 = playing;
        state.2 = true;
        let title = state.0.clone();
        drop(state);
        if !android::playback_update(&title, playing) {
            // The service is missing: leave it inactive, retry nothing.
            media()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .2 = false;
        }
    }
}

/// Drain mpv playback events: loaded (audio-only playback), failed, ended.
fn pump_events(engine: &Engine, ui: &AppWindow) {
    for event in engine.pump_events() {
        match event {
            PlaybackEvent::Loaded => mark_playing(ui, engine),
            PlaybackEvent::Failed { message, .. } => fail(ui, &message),
            PlaybackEvent::Ended { .. } if ui.get_player_state().as_str() == "playing" => {
                end_session();
                ui.set_player_state("idle".into());
            }
            _ => {}
        }
    }
}

/// OK on the player: pause or resume.
pub fn toggle_pause() {
    if player_alhazen::enabled() {
        return player_alhazen::toggle_pause();
    }
    if let Some(player) = slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
    {
        let paused = player.engine.is_paused();
        if player.engine.set_paused(!paused).is_ok() {
            publish_playing(paused);
        }
    }
}

/// Media-session play/pause: set the engine to `paused` and refresh the card.
fn set_paused(paused: bool) {
    #[allow(clippy::collapsible_if)]
    if let Some(player) = slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
    {
        if player.engine.set_paused(paused).is_ok() {
            publish_playing(!paused);
        }
    }
}

/// Media-session seek: mpv's `time-pos` property takes seconds.
fn seek(seconds: f64) {
    if !seconds.is_finite() || seconds < 0.0 {
        return;
    }
    if let Some(player) = slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
    {
        let _ = player
            .engine
            .set_property("time-pos", format!("{seconds}").as_str());
    }
}

/// Relative seek (LEFT/RIGHT on the player): `delta` seconds from the
/// current position, clamped to the stream's bounds. Returns the target
/// position when a stream is open.
pub fn seek_relative(delta: f64) -> Option<f64> {
    if player_alhazen::enabled() {
        return player_alhazen::seek_relative(delta);
    }
    let target = (position()? + delta).max(0.0);
    seek(target);
    Some(target)
}

/// Nudge the volume by `delta` (UP/DOWN on the player), clamped to 0-100.
/// Returns the new volume, or None when nothing is open.
pub fn step_volume(delta: i32) -> Option<i32> {
    if player_alhazen::enabled() {
        return player_alhazen::step_volume(delta);
    }
    if let Some(player) = slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
    {
        let current = player.engine.get_property::<f64>("volume").ok()?;
        let next = (current.round() as i32 + delta).clamp(0, 100);
        player
            .engine
            .set_property("volume", format!("{next}").as_str())
            .ok()?;
        Some(next)
    } else {
        None
    }
}

/// Leave the player: stop playback and clear the Now Playing card, and
/// drop the engine OFF the UI thread. mpv teardown during live playback
/// takes seconds (measured: 5.2 s on the emulator — an ANR when done on
/// the event loop; 3.3 s Shield BACK latency in the ledger), so `take()`
/// clears the slot synchronously and a worker thread finishes the drop.
/// The warm-reuse alternative was measured worse (23.3 s vs 11.7 s cold
/// reopen); the click→video follow-up is the GL attach path.
pub fn close() {
    if player_alhazen::enabled() {
        return player_alhazen::close();
    }
    end_session();
    if let Some(player) = slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
    {
        std::thread::spawn(move || {
            drop(player);
        });
    }
}

/// Media-session Stop (notification dismissed or system stop): close
/// playback and, if the player screen is up (even if the app is in the
/// background), return the UI to the screen that opened it.
fn stop_from_session() {
    close();
    let _ = slint::invoke_from_event_loop(|| {
        let Some(ui) = crate::window() else {
            return;
        };
        ui.set_player_state("idle".into());
        if ui.get_screen().as_str() == "player" {
            let back = ui.get_player_return().to_string();
            ui.set_screen(back.into());
        }
    });
}

/// JNI natives declared by PlaybackService (Java calls into the player).
fn native_command<'local>(
    env: &mut Env<'local>,
    _class: JClass<'local>,
    command: JString<'local>,
) -> Result<(), jni::errors::Error> {
    let command = command.try_to_string(env)?;
    match command.as_str() {
        "play" => set_paused(false),
        "pause" => set_paused(true),
        "toggle" => toggle_pause(),
        "stop" => stop_from_session(),
        other => log::warn!("player: unknown media command {other}"),
    }
    Ok(())
}

fn native_seek<'local>(
    _env: &mut Env<'local>,
    _class: JClass<'local>,
    seconds: f64,
) -> Result<(), jni::errors::Error> {
    seek(seconds);
    Ok(())
}

const _: jni::NativeMethod = native_method! {
    java_type = "dev.hightv.tv.PlaybackService",
    static extern fn native_command(command: JString),
};

const _: jni::NativeMethod = native_method! {
    java_type = "dev.hightv.tv.PlaybackService",
    static extern fn native_seek(seconds: f64),
};

/// Android ships its CA roots as individual PEM files; libcurl needs one
/// bundle. Sources, in order: the cached bundle in the app's files dir
/// (built once), the system store, and finally the Mozilla bundle shipped in
/// APK assets — some boxes have a stripped or empty /system CA dir, and
/// without any bundle every HTTPS stream fails TLS verification.
fn ca_bundle() -> Option<String> {
    let dir = android::files_dir()?;
    let path = format!("{dir}/{CA_BUNDLE_NAME}");
    if std::path::Path::new(&path).exists() {
        return Some(path);
    }
    let mut bundle = String::new();
    if let Ok(entries) = std::fs::read_dir(CA_ROOTS_DIR) {
        for entry in entries.flatten() {
            #[allow(clippy::collapsible_if)]
            if let Ok(pem) = std::fs::read_to_string(entry.path()) {
                if pem.contains("BEGIN CERTIFICATE") {
                    bundle.push_str(&pem);
                    if !pem.ends_with('\n') {
                        bundle.push('\n');
                    }
                }
            }
        }
    }
    if bundle.is_empty() {
        // Fallback: the bundled Mozilla CA set (android/assets/cacert.pem,
        // MPL-2.0; refresh it when it ages out of browser trust).
        bundle = android::read_asset(CA_ASSET_NAME).unwrap_or_default();
        if !bundle.contains("BEGIN CERTIFICATE") {
            log::warn!("player: no CA source (system store and bundled asset empty)");
            return None;
        }
    }
    std::fs::write(&path, &bundle).ok()?;
    Some(path)
}

pub(crate) fn fail(ui: &AppWindow, message: &str) {
    end_session();
    log::warn!("player: {message}");
    ui.set_player_error(message.into());
    ui.set_player_state("error".into());
}
