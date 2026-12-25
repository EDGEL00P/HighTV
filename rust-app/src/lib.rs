//! HighTV — the pure-Rust Android TV launcher.
//!
//! The engine runs in-process (live IPTV playlist + XMLTV guide over the
//! network layer), the focus grid lives in the markup, and the perf overlay
//! measures key→frame latency — the focus-feel gate.

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
mod player;
// G0 spike scaffold: the alhazen-core engine candidate. Real implementation
// under the feature; inert stubs with identical signatures otherwise, so
// player.rs routes through one code path in both configs.
#[cfg(all(target_os = "android", feature = "alhazen-player"))]
pub mod player_alhazen;
#[cfg(all(target_os = "android", not(feature = "alhazen-player")))]
pub(crate) mod player_alhazen {
    pub fn enabled() -> bool {
        false
    }
    pub fn open(_ui: &crate::AppWindow, _title: &str, _url: &str) {}
    pub fn position() -> Option<f64> {
        None
    }
    pub fn duration() -> Option<f64> {
        None
    }
    pub fn is_paused() -> Option<bool> {
        None
    }
    pub fn position_text() -> Option<String> {
        None
    }
    pub fn duration_text() -> Option<String> {
        None
    }
    pub fn toggle_pause() {}
    pub fn seek_relative(_delta: f64) -> Option<f64> {
        None
    }
    pub fn step_volume(_delta: i32) -> Option<i32> {
        None
    }
    pub fn close() {}
}
mod app_icons;
mod app_manager;
mod appearance;
mod backup;
mod config;
mod debrid;
mod adaptive_theme;
mod fanarttv;
mod guide;
mod holiday;
mod home;
mod i18n;
mod idle;
mod launcher;
mod live;
mod locate;
mod logos;
mod pair;
mod perf;
mod podcasts;
mod prefs;
mod radio;
mod rpdb;
mod simkl;
mod sports_api;
mod streams;
mod streamx;
mod subtitles;
mod takeover;
mod theme;
mod tmdb;
mod torrent;
mod trakt;
mod tvdb;
mod wallpaper;
mod watchlist;
mod weather;
mod xtream_client;
mod zilean;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use slint::{BackendSelector, ComponentHandle, Model, ModelRc, VecModel};

slint::include_modules!();

/// The live window, for Rust code outside `create_ui` (the player's media
/// session) that needs to read or change UI state. Replaced on every
/// `create_ui` so a recreated Activity rebinds it to the new window.
static WINDOW: Mutex<Option<slint::Weak<AppWindow>>> = Mutex::new(None);

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn window() -> Option<AppWindow> {
    WINDOW
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()?
        .upgrade()
}

/// The default playlist source, re-exported for the desktop entry.
pub use home::INDEX_URL;

/// The logical frame size used for software video rendering when the Slint
/// window size is not available yet (0x0 before first layout or in tests).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const FALLBACK_FRAME_WIDTH: i32 = 960;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const FALLBACK_FRAME_HEIGHT: i32 = 540;

/// Every in-app destination, in the order they appear across the slim dock
/// and the Library hub. Activation is pure UI — each dock/hub item carries
/// its screen name, so OK is a property write with no launch round-trip.
const ALL_DESTINATIONS: [(&str, &str); 13] = [
    ("Live TV", "live"),
    ("Guide", "guide"),
    ("Movies & TV", "movies"),
    ("Streams", "streams"),
    ("Watchlist", "watchlist"),
    ("Radio", "radio"),
    ("Podcasts", "podcasts"),
    ("Sports", "sports"),
    ("Weather", "weather"),
    ("Subtitles", "subtitles"),
    ("Search", "search"),
    ("Apps", "apps"),
    ("Settings", "settings"),
];

/// Primary tvOS dock destinations. Everything else lives in the Library hub.
const DOCK_PRIMARY: [&str; 5] = ["live", "guide", "movies", "streams", "search"];

/// Primary destinations + the Library tile (six slots; the whole strip fits
/// on screen without scrolling at both 960x540 dp and 854x480 dp).
fn dock_entries() -> Vec<(&'static str, &'static str)> {
    ALL_DESTINATIONS
        .iter()
        .copied()
        .filter(|(_, screen)| DOCK_PRIMARY.contains(screen))
        .chain([("Library", "library")])
        .collect()
}

/// Secondary destinations shown inside the Library hub.
fn library_entries() -> Vec<(&'static str, &'static str)> {
    ALL_DESTINATIONS
        .iter()
        .copied()
        .filter(|(_, screen)| !DOCK_PRIMARY.contains(screen))
        .collect()
}

/// How many installed apps join the destinations on the slim dock (the full
/// grid stays on the Apps screen). Six destinations + four apps = ten tiles.
const DOCK_APP_LIMIT: usize = 4;

/// Our own launcher and installed apps whose titles collide with an in-app
/// destination (e.g. the system "Settings" app) stay in the Apps grid, not on
/// the dock — otherwise the dock shows two different "Settings" icons.
const SELF_PACKAGE: &str = "dev.hightv.tv";

/// Google's own packages (Play Store, Play Games, YouTube, TV launcher, …)
/// open from the system launcher, so they don't need a second icon on this
/// dock — keep them on the Apps grid instead.
fn is_google_package(package: &str) -> bool {
    package == "com.android.vending" || package.starts_with("com.google.")
}

fn dock_app_allowed(package: &str, label: &str) -> bool {
    package != SELF_PACKAGE
        && !is_google_package(package)
        && !ALL_DESTINATIONS
            .iter()
            .any(|(title, _)| title.eq_ignore_ascii_case(label.trim()))
}

/// Convert the logical window size to the software video frame size: Slint's
/// logical pixels (physical / scale factor), rounded to even dimensions so
/// RGBA rows and YUV chroma stay aligned, with a safe fallback.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn player_frame_size(
    physical_width: u32,
    physical_height: u32,
    scale_factor: f32,
) -> (i32, i32) {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let even = |logical: f32, fallback: i32| {
        let dimension = (logical.round() as i32) & !1;
        if dimension >= 2 { dimension } else { fallback }
    };
    // Cap at 1080p: a 4K TV reporting density 1 would otherwise ask for a
    // 3840x2160 RGBA software frame (~33 MB per buffer) on boxes that chose
    // the software tier precisely because they are small. The frame is
    // upscaled to the window by the renderer, so the cap costs sharpness
    // only on the software tier of such devices.
    (
        even(physical_width as f32 / scale, FALLBACK_FRAME_WIDTH).min(MAX_FRAME_WIDTH),
        even(physical_height as f32 / scale, FALLBACK_FRAME_HEIGHT).min(MAX_FRAME_HEIGHT),
    )
}

/// Software-frame cap (even values): keeps low-density 4K boxes from
/// allocating huge RGBA buffers.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const MAX_FRAME_WIDTH: i32 = 1920;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const MAX_FRAME_HEIGHT: i32 = 1080;

/// The renderer ladder order: Skia first (premium), femtovg next, then
/// software. `preferred` (from a launch extra) pins one tier first for
/// measurements. Callers walk the order through full window creation.
///
/// Android reality (verified in i-slint-backend-android-activity 1.19.1,
/// 2026-12-24): the backend links ONLY the Skia renderer — its features are
/// aa-05/aa-06/game-activity/native-activity/wgpu, with no femtovg or
/// software option, so those tiers can never be selected on device. The
/// Android ladder is therefore a single rung: a non-skia request is logged
/// and ignored instead of wasting a doomed BackendSelector probe (and every
/// earlier per-tier measurement on emulator/Shield actually ran Skia).
/// Host/winit builds keep the full ladder — winit links femtovg + software,
/// which is why the host HIGH_TV_RENDERER gate can pin them.
fn renderer_order(preferred: Option<&str>) -> Vec<&'static str> {
    #[cfg(target_os = "android")]
    {
        #[allow(clippy::collapsible_if)]
        if let Some(name) = preferred {
            if name != "skia" {
                log::warn!(
                    "renderer: '{name}' requested, but the android backend links skia only; using skia"
                );
            }
        }
        vec!["skia"]
    }
    #[cfg(not(target_os = "android"))]
    {
        let tiers = ["skia", "femtovg", "software"];
        let mut order: Vec<&'static str> = Vec::with_capacity(3);
        if let Some(name) = preferred {
            // Push the static tier, not the borrowed name (the extra is not 'static).
            if let Some(tier) = tiers.iter().copied().find(|tier| *tier == name) {
                order.push(tier);
            }
        }
        for name in tiers {
            if !order.contains(&name) {
                order.push(name);
            }
        }
        order
    }
}

/// Mirror the persisted launcher settings into the window. Used at startup
/// and after every successful toggle/retry.
fn apply_launcher(ui: &AppWindow, settings: &launcher::LauncherSettings) {
    ui.set_launcher_columns(settings.app_columns);
    ui.set_launcher_mini_mode(settings.mini_mode);
}

/// The device's region code for regional holiday greetings: the locale country
/// at startup, replaced by the IP country once `ipwho.is` resolves.
fn device_region() -> String {
    #[cfg(target_os = "android")]
    {
        android::locale_country()
    }
    #[cfg(not(target_os = "android"))]
    {
        String::new()
    }
}

/// Whether the device's system setting asks for a 24-hour clock (auto format).
fn device_clock_24h() -> bool {
    #[cfg(target_os = "android")]
    {
        android::is_24_hour_format().unwrap_or(true)
    }
    #[cfg(not(target_os = "android"))]
    {
        true
    }
}

/// The device's UTC offset in seconds, `None` when the platform query fails
/// (then the IP timezone from `ipwho.is` fills the gap).
fn device_utc_offset() -> Option<i64> {
    #[cfg(target_os = "android")]
    {
        android::utc_offset_seconds()
    }
    #[cfg(not(target_os = "android"))]
    {
        Some(0)
    }
}

/// Device timezone first, IP timezone as the fallback, last known otherwise.
fn resolve_utc_offset(device: Option<i64>, ip: Option<i64>, previous: i64) -> i64 {
    device.or(ip).unwrap_or(previous)
}

/// Remember what the IP locate learned: the country drives regional greetings
/// and weather units, the timezone offset backs up a failed device clock-zone
/// query. Empty fields never overwrite what is already known.
fn remember_location(
    location: &locate::Location,
    region: &Arc<Mutex<String>>,
    ip_offset: &Arc<Mutex<Option<i64>>>,
) {
    let country = location.country_code.trim();
    if !country.is_empty()
        && let Ok(mut slot) = region.lock() {
            *slot = country.to_ascii_uppercase();
        }
    if let Some(offset) = location.timezone.offset
        && let Ok(mut slot) = ip_offset.lock() {
            *slot = Some(offset);
        }
}

/// Region code for weather units: the IP country just resolved, else the
/// remembered region (locale country before any locate, IP country after).
fn effective_region(location: &locate::Location, region: &Arc<Mutex<String>>) -> String {
    let country = location.country_code.trim().to_ascii_uppercase();
    if !country.is_empty() {
        country
    } else {
        region.lock().map(|slot| slot.clone()).unwrap_or_default()
    }
}

/// A temperature in the region's unit, rounded to whole degrees.
fn temp_text(celsius: f64, imperial: bool) -> String {
    format!("{:.0}°", weather::temp_value(celsius, imperial))
}

/// Reuse a live pairing session or open a fresh one, then publish its QR,
/// URL, status and countdown into the overlay. An expired session is dropped
/// before a new one starts so its listener thread and port are released.
fn publish_pair_session(
    ui: &AppWindow,
    server: &Arc<Mutex<Option<pair::PairingServer>>>,
    notify: &Arc<dyn Fn(pair::PairEvent) + Send + Sync>,
) {
    let mut slot = server
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.as_ref().is_some_and(|existing| existing.expired()) {
        *slot = None;
    }
    if let Some(existing) = slot.as_ref() {
        publish_pair_server(ui, existing);
        return;
    }
    match pair::PairingServer::start(Arc::clone(notify)) {
        Ok(fresh) => {
            publish_pair_server(ui, &fresh);
            *slot = Some(fresh);
        }
        Err(error) => {
            log::warn!("pair: could not start server: {error}");
            ui.set_pair_status(i18n::t("Couldn’t start pairing").into());
            ui.set_pair_state("error".into());
            ui.set_pair_open(true);
        }
    }
}

/// Publish one live session's QR, URL, countdown and active status into the
/// overlay.
fn publish_pair_server(ui: &AppWindow, server: &pair::PairingServer) {
    match server.qr_image() {
        Some(image) => {
            ui.set_pair_qr(image);
            ui.set_pair_has_qr(true);
        }
        None => ui.set_pair_has_qr(false),
    }
    ui.set_pair_url(server.url().into());
    ui.set_pair_status(i18n::t("Pairing session active").into());
    ui.set_pair_state("content".into());
    ui.set_pair_seconds(server.seconds_left());
    ui.set_pair_open(true);
}

/// Create the window, load the engine data, wire instrumentation, and start
/// the overlay/clock timer. `index_url` is the playlist source: the default
/// iptv-org index, or whatever an `index-url` launch extra names. `guide_url`
/// overrides the guide link the playlist header names.
pub fn create_ui(
    index_url: &str,
    guide_url: Option<&str>,
    preferred_renderer: Option<&str>,
    playlist_pinned: bool,
) -> AppWindow {
    let t0 = Instant::now();
    // Renderer ladder with a real fallback. `select` only picks a tier; the
    // window creation is where a GPU context actually fails — so every tier
    // goes through full window creation, descending on failure instead of
    // taking the app down (an unsupported GPU driver on a random TV box must
    // degrade, never crash). On Android the ladder is skia-only (the backend
    // links no other renderer — see renderer_order); host builds descend
    // skia -> femtovg -> software.
    let mut renderer = "default";
    let ui = renderer_order(preferred_renderer)
        .into_iter()
        .find_map(|tier| {
            if BackendSelector::new()
                .renderer_name(tier.into())
                .select()
                .is_err()
            {
                return None;
            }
            match AppWindow::new() {
                Ok(window) => {
                    renderer = tier;
                    Some(window)
                }
                Err(error) => {
                    log::warn!(
                        "startup: {tier} window failed: {error}; descending the renderer ladder"
                    );
                    None
                }
            }
        })
        // Every named tier failed: last resort, the default backend chain.
        .unwrap_or_else(|| AppWindow::new().expect("the HighTV window could not be created"));
    *WINDOW
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(ui.as_weak());
    i18n::attach(&ui);
    log::info!("startup: AppWindow::new {} ms", t0.elapsed().as_millis());
    // Saved credentials (TV keyboard, phone pairing, prior launch) fill any
    // slots the launch extras/env left empty, so artwork, watchlist and debrid
    // work on the first session without a restart.
    let mut config = config::RuntimeConfig::load();
    // Launch extras / env only: saved credentials overlay this snapshot later
    // (see `ChannelSync`) after the live credential slot changes.
    let credential_base = Arc::new(config.clone());
    config::apply_credentials(&mut config);
    let show_hud = config.show_hud;
    if show_hud {
        ui.set_build_info(format!("HighTV · android · v{}", env!("CARGO_PKG_VERSION")).into());
    }
    // The guide link: a launch extra wins, the playlist header fills the rest.
    let guide_pinned = guide_url.is_some();
    ui.set_guide_source(guide_url.unwrap_or_default().into());
    // The guide timeline geometry is owned by Rust (`guide::SLOT_WIDTH`); the
    // UI renders its ruler from the same value.
    ui.set_guide_slot_width(guide::SLOT_WIDTH);

    // Appearance is applied before any content renders so no frame ever shows
    // the wrong palette.
    let appearance = appearance::start(&ui, &config);

    // Local time: the device's UTC offset is read once over JNI (a fat, rare
    // call), then formatting is pure. If that query fails, the IP timezone
    // from the first locate fills the gap.
    let ip_utc_offset: Arc<Mutex<Option<i64>>> = Arc::new(Mutex::new(None));
    #[cfg_attr(not(target_os = "android"), allow(unused_mut))]
    let mut utc_offset = resolve_utc_offset(
        device_utc_offset(),
        *ip_utc_offset
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
        0,
    );
    #[cfg_attr(not(target_os = "android"), allow(unused_mut))]
    let mut device_24h = device_clock_24h();
    // Effective 12/24-hour choice shared with deferred callbacks (guide,
    // sports) so they follow format and system-setting changes.
    let clock_24h = Arc::new(AtomicBool::new(
        appearance
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .uses_24h(device_24h),
    ));
    // Holiday greeting region: locale country now, IP country when located.
    let region: Arc<Mutex<String>> = Arc::new(Mutex::new(device_region()));

    // Sports day chips (Today / Tomorrow / next two days) in local time.
    let sports_day_list = sports_days_model(home::now_seconds(), utc_offset);
    let sports_today_iso: Arc<Mutex<String>> = Arc::new(Mutex::new(
        sports_day_list
            .first()
            .map(|day| day.iso.to_string())
            .unwrap_or_default(),
    ));
    ui.set_sports_days(ModelRc::new(VecModel::from(sports_day_list)));

    // Settings: appearance (see `appearance.rs`) plus the system row.
    ui.set_settings_themes(ModelRc::new(VecModel::from(theme_options())));
    appearance::wire(&ui, &appearance);
    {
        let package = config.settings_package.clone();
        ui.on_open_system_settings(move || {
            #[cfg(target_os = "android")]
            {
                // The standard settings intent works on every OEM build
                // (the com.android.tv.settings package default is absent on
                // Fire TV and some Google TV boxes); the package launch is
                // the override path for a custom `settings-package` extra.
                let started = if android::launch_system_settings() {
                    true
                } else {
                    let started = android::launch(&package);
                    log::warn!("launch {package}: {started}");
                    started
                };
                log::info!("settings launch: {started}");
            }
            #[cfg(not(target_os = "android"))]
            {
                let _ = &package;
                log::warn!("system settings launch needs Android");
            }
        });
    }

    // Control panel: live sound/memory readouts and the quick settings jumps.
    let weak = ui.as_weak();
    ui.on_control_refresh(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        #[cfg(target_os = "android")]
        {
            // Refresh all status glyphs first so the Sound row can name
            // the real output device (HDMI, a Bluetooth headphone, …).
            publish_status(&ui);
            let audio_name = ui.global::<WeatherStatus>().get_audio_name().to_string();
            match android::media_volume(0) {
                Some((current, max)) if max > 0 => {
                    ui.set_control_volume_ok(true);
                    ui.set_control_volume_frac(current as f32 / max as f32);
                    ui.set_control_volume_text(
                        if audio_name.is_empty() {
                            format!("{}%", current * 100 / max)
                        } else {
                            format!("{}% · {}", current * 100 / max, audio_name)
                        }
                        .into(),
                    );
                }
                _ => {
                    ui.set_control_volume_ok(false);
                    ui.set_control_volume_text("".into());
                }
            }
            ui.set_control_memory_text(match android::ram_info() {
                Some((free, total)) if total > 0 => {
                    i18n::t2("{} MB of {} MB", (total - free) >> 20, total >> 20).into()
                }
                _ => i18n::t("Unavailable").into(),
            });
        }
        #[cfg(not(target_os = "android"))]
        {
            ui.set_control_volume_ok(false);
            ui.set_control_volume_text("".into());
            ui.set_control_memory_text(i18n::t("Unavailable").into());
        }
    });
    {
        let weak = ui.as_weak();
        ui.on_control_volume(move |delta| {
            #[cfg(target_os = "android")]
            {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                #[allow(clippy::collapsible_if)]
                if let Some((current, max)) = android::media_volume(delta) {
                    if max > 0 {
                        ui.set_control_volume_frac(current as f32 / max as f32);
                        ui.set_control_volume_text(format!("{}%", current * 100 / max).into());
                        log::info!("control: media volume {} of {}", current, max);
                    }
                }
            }
            #[cfg(not(target_os = "android"))]
            {
                let _ = delta;
                let _ = &weak;
            }
        });
    }
    ui.on_control_open_settings(move |target| {
        #[cfg(target_os = "android")]
        {
            let started = match target.as_str() {
                "wifi" => android::launch_wifi_settings(),
                "bluetooth" => android::launch_bluetooth_settings(),
                "dnd" => android::launch_zen_settings(),
                _ => false,
            };
            log::info!("control panel: {target} settings launch: {started}");
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = target;
            log::warn!("control panel settings launch needs Android");
        }
    });

    // Launcher settings: one JSON value under the `launcher` key in redb. The
    // defaults are the full AT4K layout; toggles save immediately and a failed
    // save lands the screen in its error state with Retry.
    let launcher_settings = Arc::new(Mutex::new(launcher::LauncherSettings::load()));
    {
        let settings = launcher_settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        apply_launcher(&ui, &settings);
        ui.set_launcher_state("content".into());
        ui.set_launcher_error("".into());
    }
    // The installed apps in display order, cached so arranging or editing them
    // never crosses the JNI bridge.
    let apps_cache = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let manager = app_manager::Manager::new(&apps_cache, &launcher_settings);
    manager.wire(&ui);
    {
        let weak = ui.as_weak();
        let settings = Arc::clone(&launcher_settings);
        let apps_cache = Arc::clone(&apps_cache);
        ui.on_launcher_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let reloaded = launcher::LauncherSettings::load();
            let apps = apps_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut current = settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *current = reloaded;
            apply_launcher(&ui, &current);
            publish_apps(&ui, &apps, &current);
            ui.set_launcher_error("".into());
            ui.set_launcher_state("content".into());
        });
    }

    // Live TV organisation: favourites, recents and the filter list live in
    // one JSON value under the `live` key. Channels land here from
    // load_channels; the visible list is computed here and rendered by Slint.
    let live_data: SharedLive = Arc::new(Mutex::new(LiveData {
        prefs: live::LivePrefs::load(),
        channels: Vec::new(),
        filter_index: 0,
        catchup: HashMap::new(),
        logos: HashMap::new(),
    }));
    {
        let weak = ui.as_weak();
        let settings = Arc::clone(&launcher_settings);
        ui.on_launcher_toggle(move |id| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut current = settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !current.toggle(&id) {
                log::warn!("launcher: unknown setting {id}");
                return;
            }
            let saved = current.save();
            if saved.is_ok() {
                apply_launcher(&ui, &current);
            }
            drop(current);
            match saved {
                Ok(()) => {
                    ui.set_launcher_error("".into());
                    ui.set_launcher_state("content".into());
                    log::info!("launcher: toggled {id}");
                }
                Err(error) => {
                    log::warn!("launcher: save failed: {error}");
                    ui.set_launcher_error(error.into());
                    ui.set_launcher_state("error".into());
                }
            }
        });
    }

    {
        let weak = ui.as_weak();
        let data = Arc::clone(&live_data);
        // Stream URL the preview pane currently shows a logo (or monogram) for.
        let previewed: Arc<Mutex<String>> = Arc::default();
        ui.on_live_preview_changed(move |index| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let Some(channel) = ui.get_live_channels().row_data(index as usize) else {
                return;
            };
            {
                let mut current = previewed
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *current == channel.url.as_str() {
                    return;
                }
                *current = channel.url.to_string();
            }
            ui.set_live_preview_has_logo(false);
            let logo = data
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .logos
                .get(channel.url.as_str())
                .cloned();
            let previewed = Arc::clone(&previewed);
            logos::get(
                ui.as_weak(),
                logo.as_deref().unwrap_or(""),
                PREVIEW_LOGO_PX,
                move |ui, image| {
                    // A slow download must not land on a later selection.
                    if *previewed
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        != channel.url.as_str()
                    {
                        return;
                    }
                    if let Some(image) = image {
                        ui.set_live_preview_logo(image);
                        ui.set_live_preview_has_logo(true);
                    }
                },
            );
        });
    }
    {
        let weak = ui.as_weak();
        let data = Arc::clone(&live_data);
        ui.on_live_filter(move |index| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut store = data.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let count = store.prefs.filters(&store.channels).len();
            if index < 0 || index as usize >= count {
                return;
            }
            store.filter_index = index as usize;
            publish_live(&ui, &store);
        });
    }
    {
        let weak = ui.as_weak();
        let data = Arc::clone(&live_data);
        ui.on_live_favorite(move |name, url| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut store = data.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(channel) = find_channel(&store.channels, &name, &url) else {
                log::warn!("live: favourite toggle for unknown channel {name}");
                return;
            };
            let key = channel.key();
            let now_favorite = store.prefs.toggle_favorite(&key);
            if let Err(error) = store.prefs.save() {
                log::warn!("live: save failed: {error}");
            }
            log::info!("live: {key} favorite={now_favorite}");
            publish_live(&ui, &store);
        });
    }

    // The Guide screen: Rust loads it lazily on first visit, keeps the
    // focused block in view, and refreshes the now-line every minute. The
    // cache is what the callbacks and the timer share.
    let guide_shared: SharedGuide = Arc::new(Mutex::new(GuideCache {
        source: String::new(),
        window_start: guide::window_start(home::now_seconds()),
        minute: 0,
        h24: clock_24h.load(Ordering::SeqCst),
        utc_offset,
        blocks: Vec::new(),
        live: Arc::clone(&live_data),
    }));
    {
        let weak = ui.as_weak();
        let shared = Arc::clone(&guide_shared);
        let guide_xml_cap = config.guide_xml_max_bytes;
        let clock_24h = Arc::clone(&clock_24h);
        ui.on_guide_request(move || {
            if let Some(ui) = weak.upgrade() {
                ensure_guide_loaded(
                    &ui,
                    &shared,
                    utc_offset,
                    guide_xml_cap,
                    clock_24h.load(Ordering::SeqCst),
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        let shared = Arc::clone(&guide_shared);
        let guide_xml_cap = config.guide_xml_max_bytes;
        let clock_24h = Arc::clone(&clock_24h);
        ui.on_guide_retry(move || {
            if let Some(ui) = weak.upgrade() {
                load_guide(
                    &ui,
                    &shared,
                    utc_offset,
                    guide_xml_cap,
                    clock_24h.load(Ordering::SeqCst),
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        let shared = Arc::clone(&guide_shared);
        ui.on_guide_focus_moved(move |row, position, viewport| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let cache = shared
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(block) = cache
                .blocks
                .iter()
                .find(|block| block.row == row as usize && block.position == position as usize)
            else {
                return;
            };
            let (x, width) = (block.x, block.width);
            drop(cache);
            keep_block_in_view(&ui, x, width, viewport);
        });
    }

    {
        // "Watch from start": replay a finished programme through the normal
        // open-channel path, so recents, retry and BACK behave as for live.
        let weak = ui.as_weak();
        let shared = Arc::clone(&guide_shared);
        let data = Arc::clone(&live_data);
        ui.on_guide_catchup(move |row, position| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let Some(channel) = ui.get_guide_rows().row_data(row as usize) else {
                return;
            };
            let source = data
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .catchup
                .get(channel.url.as_str())
                .cloned();
            let target = shared
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .blocks
                .iter()
                .find(|block| block.row == row as usize && block.position == position as usize)
                .and_then(|block| {
                    guide::catchup_target(
                        source.as_deref(),
                        block.start,
                        block.stop,
                        home::now_seconds(),
                    )
                });
            // The UI has already switched to the player: never leave it
            // without a stream.
            let url = target
                .map(Into::into)
                .unwrap_or_else(|| channel.url.clone());
            ui.invoke_open_channel(channel.name, url);
        });
    }

    // The channel row ships all four states; Rust owns which one is live.
    // A signed-in Xtream account supplies the channels unless a playlist URL
    // was pinned at launch.
    let channel_source: SharedChannelSource = Arc::new(Mutex::new(resolve_channel_source(
        index_url,
        playlist_pinned,
        &config,
    )));
    load_channels(
        &ui,
        &channel_source
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone(),
        config.playlist_channel_limit,
        &live_data,
        guide_pinned,
    );
    {
        let weak = ui.as_weak();
        let source = Arc::clone(&channel_source);
        let live = Arc::clone(&live_data);
        let limit = config.playlist_channel_limit;
        ui.on_retry_channels(move || {
            if let Some(ui) = weak.upgrade() {
                let current = source
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                load_channels(&ui, &current, limit, &live, guide_pinned);
            }
        });
    }

    // The Apps screen: real Leanback apps from PackageManager. Kick the load
    // at startup so the dock's Apps tile lands in content without a second
    // query; the walk itself never blocks the UI thread.
    let apps_generation = Arc::new(AtomicU64::new(0));
    load_apps(
        &ui,
        &apps_cache,
        &launcher_settings,
        &apps_generation,
        &manager,
    );
    {
        let weak = ui.as_weak();
        let apps_cache = Arc::clone(&apps_cache);
        let settings = Arc::clone(&launcher_settings);
        let generation = Arc::clone(&apps_generation);
        let manager = manager.clone();
        ui.on_retry_apps(move || {
            if let Some(ui) = weak.upgrade() {
                load_apps(&ui, &apps_cache, &settings, &generation, &manager);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let apps_cache = Arc::clone(&apps_cache);
        let settings = Arc::clone(&launcher_settings);
        ui.on_apps_move(move |package, target| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut apps = apps_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut current = settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !current.move_on_grid(&mut apps, &package, target as usize) {
                return;
            }
            current.record_order(apps.iter().map(|(pkg, _)| pkg.clone()).collect());
            if let Err(error) = current.save() {
                // The in-memory order still applies for this run; the
                // next successful save (any toggle) rewrites the JSON.
                log::warn!("apps: persisting order failed: {error}");
            }
            publish_apps(&ui, &apps, &current);
            log::info!("apps: moved {} to slot {}", package, target);
        });
    }

    // Settings export / import (see `backup.rs`). An import is re-read into
    // every owner of the restored values, so no restart is needed.
    {
        let weak = ui.as_weak();
        ui.on_settings_export(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let status = match backup::export() {
                Ok(path) => {
                    log::info!("backup: exported to {}", path.display());
                    i18n::t1("Saved {}", backup::FILE_NAME)
                }
                Err(error) => {
                    log::warn!("backup: export failed: {error}");
                    i18n::t(&error)
                }
            };
            ui.set_settings_export_status(status.into());
        });
    }
    {
        let weak = ui.as_weak();
        let appearance = Arc::clone(&appearance);
        let settings = Arc::clone(&launcher_settings);
        let live = Arc::clone(&live_data);
        let apps_cache = Arc::clone(&apps_cache);
        let generation = Arc::clone(&apps_generation);
        let manager = manager.clone();
        ui.on_settings_import(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let status = match backup::import() {
                Ok(summary) => {
                    log::info!("backup: {summary}");
                    appearance::reload(&ui, &appearance);
                    let reloaded = launcher::LauncherSettings::load();
                    apply_launcher(&ui, &reloaded);
                    *settings
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = reloaded;
                    load_apps(&ui, &apps_cache, &settings, &generation, &manager);
                    let mut store = live.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    store.prefs = live::LivePrefs::load();
                    // Before the playlist lands there is nothing to republish.
                    if !store.channels.is_empty() {
                        publish_live(&ui, &store);
                    }
                    summary
                }
                Err(error) => {
                    log::warn!("backup: import failed: {error}");
                    i18n::t(&error)
                }
            };
            ui.set_settings_import_status(status.into());
        });
    }

    // Keyless alternative sources: StreamX metadata (movies/TV), iTunes
    // (podcasts), Online Radios (radio), MySubs (subtitles). Each runs on a
    // background thread and lands one of the four states.
    //
    // Movies & TV (StreamX API): one tab per title kind, each with its own
    // results, state and generation. An empty query browses that kind's top
    // catalogue; typing searches it. Same debounced type-ahead as radio.
    let streamx_base = config.streamx_base_url.clone();
    let movie_tabs = MovieTabs::default();
    {
        let weak = ui.as_weak();
        let base = streamx_base.clone();
        let tabs = movie_tabs.clone();
        ui.on_movies_key(move |key| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut query = ui.get_movies_query().to_string();
            match key.as_str() {
                "DEL" => {
                    query.pop();
                }
                "CLR" => query.clear(),
                typed => query.push_str(typed),
            }
            ui.set_movies_query(query.clone().into());
            begin_movies_fetch(
                &ui,
                &base,
                &tabs,
                MovieTab::from_index(ui.get_movies_tab()),
                query,
                Duration::from_millis(config::MOVIES_DEBOUNCE_MS),
            );
        });
    }
    {
        let weak = ui.as_weak();
        let base = streamx_base.clone();
        let tabs = movie_tabs.clone();
        ui.on_movies_request(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let tab = MovieTab::from_index(ui.get_movies_tab());
            let state = tab.state(&ui);
            if state == "content" || state == "loading" || state == "error" {
                return;
            }
            let query = ui.get_movies_query().to_string();
            begin_movies_fetch(&ui, &base, &tabs, tab, query, Duration::ZERO);
        });
    }
    {
        let weak = ui.as_weak();
        let base = streamx_base.clone();
        let tabs = movie_tabs.clone();
        ui.on_movies_tab_picked(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let tab = MovieTab::from_index(ui.get_movies_tab());
            let query = ui.get_movies_query().to_string();
            // A tab still holding this query's answer is shown as it was left.
            if tabs.needs_fetch(tab, &query) {
                tab.set_results(&ui, ModelRc::default());
                begin_movies_fetch(&ui, &base, &tabs, tab, query, Duration::ZERO);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let base = streamx_base.clone();
        let tabs = movie_tabs.clone();
        ui.on_movies_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let query = ui.get_movies_query().to_string();
            let tab = MovieTab::from_index(ui.get_movies_tab());
            begin_movies_fetch(&ui, &base, &tabs, tab, query, Duration::ZERO);
        });
    }
    let movie_selection = Arc::new(Mutex::new((String::new(), String::new())));
    let artwork_config = Arc::new(config.clone());
    let movie_detail_generation = Arc::new(AtomicU64::new(0));
    {
        let weak = ui.as_weak();
        let base = streamx_base.clone();
        let selection = Arc::clone(&movie_selection);
        let cfg = Arc::clone(&artwork_config);
        let generation = Arc::clone(&movie_detail_generation);
        ui.on_movie_open(move |kind, id| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let kind = kind.to_string();
            let id = id.to_string();
            *selection
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = (kind.clone(), id.clone());
            begin_movie_detail_fetch(&ui, &base, &cfg, &generation, kind, id);
        });
    }
    {
        let weak = ui.as_weak();
        let base = streamx_base;
        let selection = Arc::clone(&movie_selection);
        ui.on_movie_detail_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let (kind, id) = selection
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if kind.is_empty() || id.is_empty() {
                return;
            }
            begin_movie_detail_fetch(
                &ui,
                &base,
                &artwork_config,
                &movie_detail_generation,
                kind,
                id,
            );
        });
    }

    // Streams: debounced Zilean search; OK resolves the release through the
    // debrid and plays it. One generation covers search and resolve, so newer
    // typing or a cancel discards whatever is still in flight.
    let streams_config = Arc::new(config.clone());
    let streams_generation = Arc::new(AtomicU64::new(0));
    // Debrid rows plus the artwork-key rows (Fanart.tv, RPDB) sit on the
    // Settings screen. TMDb, TVDB, Trakt and Simkl credentials come from phone
    // pairing ("Pair with phone") or launch extra / env overrides.
    wire_account(&ui, &streams_config, Account::TorBox);
    wire_account(&ui, &streams_config, Account::Premiumize);
    wire_account(&ui, &streams_config, Account::Fanarttv);
    wire_account(&ui, &streams_config, Account::Rpdb);
    // Xtream Codes owns the channel source when signed in: the row's sign-in
    // and sign-out (or a phone submission) reload the channel row and guide.
    let channel_sync = Arc::new(ChannelSync {
        source: Arc::clone(&channel_source),
        base: Arc::clone(&credential_base),
        playlist_pinned,
        index_url: index_url.to_string(),
        limit: config.playlist_channel_limit,
        live: Arc::clone(&live_data),
        guide_pinned,
    });
    wire_xtream_account(&ui, &channel_sync);
    // Settings re-reads the ACCOUNTS rows every time it opens, so a key
    // saved elsewhere (phone pairing, a restore) shows at once. A row that is
    // validating keeps its "checking" state; the validation publishes the
    // result when it finishes. An Xtream account paired (or removed) while
    // Settings was closed reloads the channel source here too.
    {
        let weak = ui.as_weak();
        let sync = Arc::clone(&channel_sync);
        ui.on_refresh_accounts(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            for account in [
                Account::TorBox,
                Account::Premiumize,
                Account::Fanarttv,
                Account::Rpdb,
                Account::Xtream,
            ] {
                if !account.checking(&ui) {
                    account.publish_saved(&ui, account.load_key().as_deref());
                }
            }
            sync_channels_after_xtream_change(&ui, &sync);
        });
    }
    ui.set_streams_configured(streams_config.zilean_base_url.is_some());
    // Play on a title's detail sheet: search streams for that title.
    {
        let weak = ui.as_weak();
        let cfg = Arc::clone(&streams_config);
        let generation = Arc::clone(&streams_generation);
        ui.on_movie_play(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let title = ui.get_movie_detail_info().title.to_string();
            ui.set_streams_query(title.clone().into());
            ui.set_screen("streams".into());
            begin_streams_search(&ui, &cfg, &generation, title, Duration::ZERO);
        });
    }
    {
        let weak = ui.as_weak();
        let cfg = Arc::clone(&streams_config);
        let generation = Arc::clone(&streams_generation);
        ui.on_streams_key(move |key| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut query = ui.get_streams_query().to_string();
            match key.as_str() {
                "DEL" => {
                    query.pop();
                }
                "CLR" => query.clear(),
                typed => query.push_str(typed),
            }
            ui.set_streams_query(query.clone().into());
            begin_streams_search(
                &ui,
                &cfg,
                &generation,
                query,
                Duration::from_millis(streams::DEBOUNCE_MS),
            );
        });
    }
    // The most recent resolve attempt, so "Retry" on a resolve error can
    // re-run the resolve itself instead of falling back to a re-search.
    static LAST_RESOLVE: Mutex<Option<(String, String)>> = Mutex::new(None);
    {
        let weak = ui.as_weak();
        let cfg = Arc::clone(&streams_config);
        let generation = Arc::clone(&streams_generation);
        ui.on_streams_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            // On a failed resolve, retry the resolve (the pill and hint both
            // say "Retry"); anywhere else, refresh the search.
            let retry_resolve = if ui.get_streams_state() == "resolve-error" {
                LAST_RESOLVE
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take()
            } else {
                None
            };
            match retry_resolve {
                Some((title, magnet)) => {
                    begin_streams_resolve(&ui, &cfg, &generation, title, magnet);
                }
                None => {
                    let query = ui.get_streams_query().to_string();
                    begin_streams_search(&ui, &cfg, &generation, query, Duration::ZERO);
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let cfg = Arc::clone(&streams_config);
        let generation = Arc::clone(&streams_generation);
        ui.on_streams_open(move |title, hash| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let magnet = torrent::build_magnet(&hash, None, &[]);
            *LAST_RESOLVE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                Some((title.to_string(), magnet.clone()));
            begin_streams_resolve(&ui, &cfg, &generation, title.to_string(), magnet);
        });
    }
    {
        let weak = ui.as_weak();
        let generation = Arc::clone(&streams_generation);
        ui.on_streams_cancel(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            generation.fetch_add(1, Ordering::SeqCst);
            ui.set_streams_error("".into());
            // A magnet import has no list to return to.
            let state = if ui.get_streams_results().row_count() == 0 {
                "prompt"
            } else {
                "content"
            };
            ui.set_streams_state(state.into());
        });
    }

    // Watchlist: the linked accounts, merged. One generation covers the list
    // fetch and the device sign-in, a second one the title lookup.
    let watch_config = Arc::new(config.clone());
    let watch_generation = Arc::new(AtomicU64::new(0));
    let watch_open_generation = Arc::new(AtomicU64::new(0));
    let watch_items = Arc::new(Mutex::new(Vec::<watchlist::WatchItem>::new()));
    {
        let weak = ui.as_weak();
        let cfg = Arc::clone(&watch_config);
        let generation = Arc::clone(&watch_generation);
        let items = Arc::clone(&watch_items);
        ui.on_watchlist_request(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let state = ui.get_watchlist_state();
            if state == "content" || state == "loading" || state == "linking" {
                ui.set_watchlist_notice("".into());
                return;
            }
            begin_watchlist_fetch(&ui, &cfg, &generation, &items);
        });
    }
    {
        let weak = ui.as_weak();
        let cfg = Arc::clone(&watch_config);
        let generation = Arc::clone(&watch_generation);
        let items = Arc::clone(&watch_items);
        ui.on_watchlist_refresh(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.get_watchlist_state() != "loading" {
                begin_watchlist_fetch(&ui, &cfg, &generation, &items);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let cfg = Arc::clone(&watch_config);
        let generation = Arc::clone(&watch_generation);
        ui.on_watchlist_link(move |provider| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            begin_watchlist_link(&ui, &cfg, &generation, &provider);
        });
    }
    {
        let weak = ui.as_weak();
        let generation = Arc::clone(&watch_generation);
        ui.on_watchlist_cancel_link(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            generation.fetch_add(1, Ordering::SeqCst);
            leave_watchlist_link(&ui, "");
        });
    }
    {
        let weak = ui.as_weak();
        let base = config.streamx_base_url.clone();
        let items = Arc::clone(&watch_items);
        ui.on_watchlist_open(move |index| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let Some(item) = items
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(index as usize)
                .cloned()
            else {
                return;
            };
            begin_watchlist_open(&ui, &base, &watch_open_generation, item);
        });
    }

    // Podcasts (Apple iTunes Search/Lookup): debounced type-ahead with a
    // generation guard, then one show's episodes on OK.
    let itunes_base = config.itunes_base_url.clone();
    let podcasts_generation = Arc::new(AtomicU64::new(0));
    {
        let weak = ui.as_weak();
        let base = itunes_base.clone();
        let generation = Arc::clone(&podcasts_generation);
        ui.on_podcasts_key(move |key| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut query = ui.get_podcasts_query().to_string();
            match key.as_str() {
                "DEL" => {
                    query.pop();
                }
                "CLR" => query.clear(),
                typed => query.push_str(typed),
            }
            ui.set_podcasts_query(query.clone().into());
            begin_podcasts_fetch(
                &ui,
                &base,
                &generation,
                query,
                Duration::from_millis(config::PODCAST_DEBOUNCE_MS),
            );
        });
    }
    {
        let weak = ui.as_weak();
        let base = itunes_base.clone();
        let generation = Arc::clone(&podcasts_generation);
        ui.on_podcasts_request(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let state = ui.get_podcasts_state();
            if state == "content" || state == "loading" || state == "error" {
                return;
            }
            let query = ui.get_podcasts_query().to_string();
            begin_podcasts_fetch(&ui, &base, &generation, query, Duration::ZERO);
        });
    }
    {
        let weak = ui.as_weak();
        let base = itunes_base.clone();
        let generation = Arc::clone(&podcasts_generation);
        ui.on_podcasts_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let query = ui.get_podcasts_query().to_string();
            if !query.is_empty() {
                begin_podcasts_fetch(&ui, &base, &generation, query, Duration::ZERO);
            }
        });
    }
    let podcast_selection = Arc::new(Mutex::new((String::new(), String::new())));
    {
        let weak = ui.as_weak();
        let base = itunes_base.clone();
        let selection = Arc::clone(&podcast_selection);
        ui.on_podcasts_open(move |title, id| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let (title, id) = (title.to_string(), id.to_string());
            *selection
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = (title.clone(), id.clone());
            begin_podcast_detail_fetch(&ui, &base, title, id);
        });
    }
    {
        let weak = ui.as_weak();
        let base = itunes_base;
        let selection = Arc::clone(&podcast_selection);
        ui.on_podcast_detail_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let (title, id) = selection
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if title.is_empty() || id.is_empty() {
                return;
            }
            begin_podcast_detail_fetch(&ui, &base, title, id);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_podcast_play(move |title, url| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            open_player_stream(&ui, &title, &url);
        });
    }

    // Internet radio (Online Radios API): debounced type-ahead. Each edit
    // bumps a generation; a fetch that returns after a newer edit is
    // discarded, and a short delay coalesces bursts of typing.
    let radio_base = config.online_radios_base_url.clone();
    let radio_generation = Arc::new(AtomicU64::new(0));
    {
        let weak = ui.as_weak();
        let base = radio_base.clone();
        let generation = Arc::clone(&radio_generation);
        ui.on_radio_key(move |key| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            // Query editing lives here: Slint strings cannot be sliced.
            let mut query = ui.get_radio_query().to_string();
            match key.as_str() {
                "DEL" => {
                    query.pop();
                }
                "CLR" => query.clear(),
                typed => query.push_str(typed),
            }
            let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
            ui.set_radio_query(query.clone().into());
            ui.set_radio_state("loading".into());
            ui.set_radio_error("".into());
            spawn_radio_fetch(
                ui.as_weak(),
                base.clone(),
                query,
                Arc::clone(&generation),
                id,
                Duration::from_millis(config::RADIO_DEBOUNCE_MS),
            );
        });
    }
    {
        let weak = ui.as_weak();
        let base = radio_base.clone();
        let generation = Arc::clone(&radio_generation);
        ui.on_radio_request(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            // Keep cached stations across visits; an error waits for Retry
            // (or the next keystroke).
            let state = ui.get_radio_state();
            if state == "content" || state == "loading" || state == "error" {
                return;
            }
            let query = ui.get_radio_query();
            radio_search(&ui, &base, &generation, query.into());
        });
    }
    {
        let weak = ui.as_weak();
        let base = radio_base.clone();
        let generation = Arc::clone(&radio_generation);
        ui.on_radio_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let query = ui.get_radio_query();
            radio_search(&ui, &base, &generation, query.into());
        });
    }

    // Subtitles (MySubs): title search in the shared shell; OK lists the
    // title's subtitle files.
    let mysubs_base = config.mysubs_base_url.clone();
    let subtitles_generation = Arc::new(AtomicU64::new(0));
    {
        let weak = ui.as_weak();
        let base = mysubs_base.clone();
        let generation = Arc::clone(&subtitles_generation);
        ui.on_subtitles_key(move |key| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut query = ui.get_subtitles_query().to_string();
            match key.as_str() {
                "DEL" => {
                    query.pop();
                }
                "CLR" => query.clear(),
                typed => query.push_str(typed),
            }
            ui.set_subtitles_query(query.clone().into());
            begin_subtitles_fetch(
                &ui,
                &base,
                &generation,
                query,
                Duration::from_millis(config::PODCAST_DEBOUNCE_MS),
            );
        });
    }
    {
        let weak = ui.as_weak();
        let base = mysubs_base.clone();
        let generation = Arc::clone(&subtitles_generation);
        ui.on_subtitles_request(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let state = ui.get_subtitles_state();
            if state == "content" || state == "loading" || state == "error" {
                return;
            }
            let query = ui.get_subtitles_query().to_string();
            begin_subtitles_fetch(&ui, &base, &generation, query, Duration::ZERO);
        });
    }
    {
        let weak = ui.as_weak();
        let base = mysubs_base.clone();
        let generation = Arc::clone(&subtitles_generation);
        ui.on_subtitles_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let query = ui.get_subtitles_query().to_string();
            if !query.is_empty() {
                begin_subtitles_fetch(&ui, &base, &generation, query, Duration::ZERO);
            }
        });
    }
    let subtitle_selection: SubtitleSelection =
        Arc::new(Mutex::new((String::new(), String::new(), Vec::new())));
    {
        let weak = ui.as_weak();
        let base = mysubs_base.clone();
        let selection = Arc::clone(&subtitle_selection);
        ui.on_subtitles_open(move |slug, title| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let (slug, title) = (slug.to_string(), title.to_string());
            *selection
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                (slug.clone(), title.clone(), Vec::new());
            begin_subtitle_detail_fetch(&ui, &base, &selection, slug, title);
        });
    }
    {
        let weak = ui.as_weak();
        let base = mysubs_base;
        let selection = Arc::clone(&subtitle_selection);
        ui.on_subtitle_detail_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let (slug, title, _) = selection
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if slug.is_empty() || title.is_empty() {
                return;
            }
            begin_subtitle_detail_fetch(&ui, &base, &selection, slug, title);
        });
    }
    {
        let weak = ui.as_weak();
        let selection = Arc::clone(&subtitle_selection);
        let download_busy = Arc::new(AtomicBool::new(false));
        let busy = Arc::clone(&download_busy);
        ui.on_subtitle_detail_download(move |index| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.get_subtitle_detail_state().as_str() != "content" {
                return;
            }
            if busy.load(Ordering::SeqCst) {
                return;
            }
            let (slug, _, items) = selection
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            let entry = match items.get(index as usize) {
                Some(entry) => entry.clone(),
                None => return,
            };
            if entry.srt_url.is_empty() {
                ui.set_subtitle_detail_download_state("error".into());
                ui.set_subtitle_detail_download_note(i18n::t("Couldn’t save the subtitle").into());
                return;
            }
            busy.store(true, Ordering::SeqCst);
            ui.set_subtitle_detail_download_state("busy".into());
            ui.set_subtitle_detail_download_note("".into());
            let weak = ui.as_weak();
            let busy_inner = Arc::clone(&busy);
            std::thread::spawn(move || {
                let result = home::get_bytes(
                    &entry.srt_url,
                    config::SUBTITLE_TIMEOUT_SECS,
                    config::SUBTITLE_MAX_BYTES,
                )
                .and_then(|bytes| subtitles::save_subtitle(&slug, &entry.language_code, &bytes));
                let _ = slint::invoke_from_event_loop(move || {
                    busy_inner.store(false, Ordering::SeqCst);
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    match result {
                        Ok(path) => {
                            set_pending_subtitle(Some(path.clone()));
                            log::info!("subtitles: saved {path} — attaches to the next stream");
                            ui.set_subtitle_detail_download_state("done".into());
                            ui.set_subtitle_detail_download_note(
                                i18n::t("Saved — attaches to the next stream").into(),
                            );
                        }
                        Err(error) => {
                            log::warn!("subtitles: save failed: {error}");
                            ui.set_subtitle_detail_download_state("error".into());
                            ui.set_subtitle_detail_download_note(
                                i18n::t("Couldn’t save the subtitle").into(),
                            );
                        }
                    }
                });
            });
        });
    }

    // Sports (TheSportsDB day schedule): day chips pick an ISO date; a
    // generation guard discards stale day responses.
    let sports_base = config.thesportsdb_base_url.clone();
    let sports_generation = Arc::new(AtomicU64::new(0));
    let sports_loaded_date = Arc::new(Mutex::new(String::new()));
    {
        let weak = ui.as_weak();
        let base = sports_base.clone();
        let generation = Arc::clone(&sports_generation);
        let loaded = Arc::clone(&sports_loaded_date);
        let today = Arc::clone(&sports_today_iso);
        let clock_24h = Arc::clone(&clock_24h);
        let offset = utc_offset;
        ui.on_sports_request(move |date| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let date = if date.is_empty() {
                today
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone()
            } else {
                date.to_string()
            };
            let state = ui.get_sports_state();
            let current = loaded
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if current == date && (state == "content" || state == "loading") {
                return;
            }
            begin_sports_fetch(
                &ui,
                &base,
                &generation,
                &loaded,
                date,
                offset,
                clock_24h.load(Ordering::SeqCst),
            );
        });
    }
    {
        let weak = ui.as_weak();
        let base = sports_base.clone();
        let generation = Arc::clone(&sports_generation);
        let loaded = Arc::clone(&sports_loaded_date);
        let today = Arc::clone(&sports_today_iso);
        let clock_24h = Arc::clone(&clock_24h);
        let offset = utc_offset;
        ui.on_sports_pick(move |date| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let date = if date.is_empty() {
                today
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone()
            } else {
                date.to_string()
            };
            begin_sports_fetch(
                &ui,
                &base,
                &generation,
                &loaded,
                date,
                offset,
                clock_24h.load(Ordering::SeqCst),
            );
        });
    }
    {
        let weak = ui.as_weak();
        let base = sports_base;
        let generation = Arc::clone(&sports_generation);
        let loaded = Arc::clone(&sports_loaded_date);
        let today = Arc::clone(&sports_today_iso);
        let clock_24h = Arc::clone(&clock_24h);
        let offset = utc_offset;
        ui.on_sports_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let current = loaded
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            let date = if current.is_empty() {
                today
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone()
            } else {
                current
            };
            begin_sports_fetch(
                &ui,
                &base,
                &generation,
                &loaded,
                date,
                offset,
                clock_24h.load(Ordering::SeqCst),
            );
        });
    }

    // Weather: ipwho.is resolves the device's city/coordinates, then
    // Open-Meteo returns current conditions + 5-day forecast.
    let weather_ipwho_base = config.ipwho_base_url.clone();
    let weather_meteo_base = config.open_meteo_base_url.clone();
    let weather_generation = Arc::new(AtomicU64::new(0));
    // The top-bar status chip shares the same providers on its own cadence.
    let topbar_ipwho = weather_ipwho_base.clone();
    let topbar_meteo = weather_meteo_base.clone();
    {
        let ui = &ui;
        begin_topbar_weather(ui, &topbar_ipwho, &topbar_meteo, &region, &ip_utc_offset);
        publish_status(ui);
    }
    {
        let weak = ui.as_weak();
        let ipwho = weather_ipwho_base.clone();
        let meteo = weather_meteo_base.clone();
        let generation = Arc::clone(&weather_generation);
        let region = Arc::clone(&region);
        let ip_offset = Arc::clone(&ip_utc_offset);
        ui.on_weather_request(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let state = ui.get_weather_state();
            if state == "content" || state == "loading" || state == "error" {
                return;
            }
            begin_weather_fetch(&ui, &ipwho, &meteo, &generation, &region, &ip_offset);
        });
    }
    {
        let weak = ui.as_weak();
        let ipwho = weather_ipwho_base;
        let meteo = weather_meteo_base;
        let generation = Arc::clone(&weather_generation);
        let region = Arc::clone(&region);
        let ip_offset = Arc::clone(&ip_utc_offset);
        ui.on_weather_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            begin_weather_fetch(&ui, &ipwho, &meteo, &generation, &region, &ip_offset);
        });
    }

    ui.on_launch_app(|package| {
        #[cfg(target_os = "android")]
        {
            let started = android::launch(&package);
            log::warn!("launch {package}: {started}");
        }
        #[cfg(not(target_os = "android"))]
        let _ = package;
    });
    // Channel search history: a search counts as submitted when one of its
    // results is opened (typing filters live, there is no submit key).
    let search_prefs = Arc::new(Mutex::new(prefs::load_search()));
    publish_search_history(
        &ui,
        &search_prefs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
    );
    {
        let weak = ui.as_weak();
        let live = Arc::clone(&live_data);
        let search = Arc::clone(&search_prefs);
        ui.on_open_channel(move |name, url| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.get_player_return().as_str() == "search" {
                let mut search = search
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if search.push(&ui.get_search_query()) {
                    if let Err(error) = prefs::save_search(&search) {
                        log::warn!("search: save failed: {error}");
                    }
                    publish_search_history(&ui, &search);
                }
            }
            // Every entry point (home rail, Live, Guide, Search) records the
            // channel as recently watched before playback starts.
            {
                let mut store = live.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some(channel) = find_channel(&store.channels, &name, &url) {
                    let key = channel.key();
                    store.prefs.note_recent(&key);
                    if let Err(error) = store.prefs.save() {
                        log::warn!("live: save failed: {error}");
                    }
                    publish_live(&ui, &store);
                }
            }
            open_player_stream(&ui, &name, &url);
        });
    }
    {
        // OK on the player's error card: re-open the last stream. Registered
        // on every target (the host just logs); the stream it needs was
        // remembered by open_player_stream.
        let weak = ui.as_weak();
        ui.on_player_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let last = LAST_STREAM
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if let Some((title, url)) = last {
                log::info!("player: retrying {title}");
                open_player_stream(&ui, &title, &url);
            } else {
                log::warn!("player: retry with nothing played yet");
            }
        });
    }
    #[cfg(target_os = "android")]
    {
        ui.on_close_player(player::close);
        ui.on_toggle_player_pause(player::toggle_pause);
        // Seek/volume feedback: show an OSD line, clear it after a beat.
        let osd_timer = std::rc::Rc::new(std::cell::RefCell::new(slint::Timer::default()));
        let show_osd = {
            let weak = ui.as_weak();
            let timer = std::rc::Rc::clone(&osd_timer);
            move |text: String, volume_level: f32| {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                ui.set_player_volume_level(volume_level);
                ui.set_player_osd(text.into());
                let weak = weak.clone();
                let timer = std::rc::Rc::clone(&timer);
                timer.borrow_mut().start(
                    slint::TimerMode::SingleShot,
                    Duration::from_millis(config::PLAYER_OSD_MS),
                    move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.set_player_osd("".into());
                        }
                    },
                );
            }
        };
        {
            let show = show_osd.clone();
            ui.on_player_seek(move |delta| {
                if player::seek_relative(delta as f64).is_some() {
                    log::info!("player: seek {}s", delta);
                    let key = if delta < 0.0 {
                        "Seek back 10s"
                    } else {
                        "Seek forward 10s"
                    };
                    show(i18n::t(key), -1.0);
                }
            });
        }
        {
            let show = show_osd;
            ui.on_player_volume(move |up| {
                if let Some(volume) = player::step_volume(if up { 5 } else { -5 }) {
                    log::info!("player: volume {}%", volume);
                    show(i18n::t1("Volume {}%", volume), volume as f32);
                }
            });
        }
    }

    {
        let weak = ui.as_weak();
        let weak_req = weak.clone();
        ui.on_search_key(move |key| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            // Query editing lives here: Slint strings cannot be sliced.
            let mut query = ui.get_search_query().to_string();
            match key.as_str() {
                "DEL" => {
                    query.pop();
                }
                "CLR" => query.clear(),
                typed => query.push_str(typed),
            }
            ui.set_search_query(query.as_str().into());
            publish_search_matches(&ui, &query);
        });
        ui.on_search_request(move || {
            let Some(ui) = weak_req.upgrade() else {
                return;
            };
            let query = ui.get_search_query().to_string();
            publish_search_matches(&ui, &query);
        });
    }

    log::info!(
        "startup: renderer tier {renderer}, selected {} ms",
        t0.elapsed().as_millis()
    );
    let stats = perf::FrameStats::new(Instant::now());
    {
        let stats = Arc::clone(&stats);
        ui.on_note_screen(move |screen| stats.note_screen(&screen));
    }
    let notifier_stats = Arc::clone(&stats);
    if let Err(error) = ui
        .window()
        .set_rendering_notifier(move |state, _api| notifier_stats.record(state))
    {
        // The software renderer does not support notifiers — the overlay then
        // reports identity only, which is itself a data point.
        if show_hud {
            ui.set_perf_info(format!("{renderer} · notifier unsupported: {error}").into());
        }
    }

    // Remote keys mark the timestamp; the next frame closes the latency loop.
    // They also restart the ambient timer; the home screen reports every key.
    let idle = Arc::new(Mutex::new(idle::Idle::new(Instant::now())));
    {
        let stats = Arc::clone(&stats);
        let idle = Arc::clone(&idle);
        ui.on_note_key(move || {
            stats.note_key();
            idle.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .touch_input(Instant::now());
        });
    }
    {
        let idle = Arc::clone(&idle);
        let weak = ui.as_weak();
        ui.on_home_activity(move || {
            idle.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .touch_input(Instant::now());
            if let Some(ui) = weak.upgrade() {
                ui.set_idle_mode(false);
            }
        });
    }
    {
        let idle = Arc::clone(&idle);
        let weak = ui.as_weak();
        ui.on_home_back(move || {
            if idle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .back(Instant::now())
                && let Some(ui) = weak.upgrade() {
                    ui.set_idle_mode(true);
                }
        });
    }
    log::info!(
        "startup: window+renderer+data {} ms",
        t0.elapsed().as_millis()
    );

    let weak = ui.as_weak();
    let guide_timer = Arc::clone(&guide_shared);
    let guide_xml_cap_timer = config.guide_xml_max_bytes;
    let clock_24h_timer = Arc::clone(&clock_24h);
    let ip_offset_timer = Arc::clone(&ip_utc_offset);
    let sports_today_timer = Arc::clone(&sports_today_iso);
    let sports_base_timer = config.thesportsdb_base_url.clone();
    let sports_generation_timer = Arc::clone(&sports_generation);
    let sports_loaded_timer = Arc::clone(&sports_loaded_date);
    // Phone credential pairing: one QR session at a time, served by this TV.
    // Declared before the overlay timer so every tick can advance the
    // countdown and flip the panel to expired at the TTL boundary.
    static PAIR_SERVER: OnceLock<Arc<Mutex<Option<pair::PairingServer>>>> = OnceLock::new();
    let pair_server = PAIR_SERVER.get_or_init(|| Arc::new(Mutex::new(None)));
    let pair_server_timer = Arc::clone(pair_server);
    let timer = slint::Timer::default();
    // The device's UTC offset, 12/24-hour choice, reduced-motion request and
    // local date can all change under us (DST flip, timezone setting, system
    // or in-app toggles). Re-read them at minute boundaries — a few fat JNI
    // calls per minute, never per frame — and propagate each change to every
    // surface that formats clocks or chips.
    let mut offset_minute: i64 = home::now_seconds().div_euclid(60);
    let mut last_motion = appearance
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .motion_reduced(appearance::device_reduce_motion());
    let mut sports_today = sports_today_iso
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    // 500 ms ticks; the top-bar weather refreshes hourly once fetched and
    // retries every 10 minutes until the first success.
    let mut topbar_tick: u64 = 0;
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(config::OVERLAY_INTERVAL_MS),
        move || {
            if let Some(ui) = weak.upgrade() {
                let minute = home::now_seconds().div_euclid(60);
                if minute != offset_minute {
                    offset_minute = minute;
                    #[cfg(target_os = "android")]
                    {
                        utc_offset = resolve_utc_offset(
                            device_utc_offset(),
                            *ip_offset_timer
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner()),
                            utc_offset,
                        );
                        device_24h = device_clock_24h();
                    }
                    let now = home::now_seconds();
                    let (h24_now, reduce_now) = {
                        let look = appearance
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        (
                            look.uses_24h(device_24h),
                            look.motion_reduced(appearance::device_reduce_motion()),
                        )
                    };
                    clock_24h_timer.store(h24_now, Ordering::SeqCst);
                    if reduce_now != last_motion {
                        last_motion = reduce_now;
                        ui.global::<Tokens>().set_motion_reduce(reduce_now);
                    }
                    // Local-day rollover: refresh the sports day chips and reload
                    // when the visible schedule was the previous "Today".
                    let today_iso = home::date_iso(now, utc_offset);
                    if today_iso != sports_today {
                        let previous = std::mem::replace(&mut sports_today, today_iso.clone());
                        *sports_today_timer
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = today_iso.clone();
                        ui.set_sports_days(ModelRc::new(VecModel::from(sports_days_model(
                            now, utc_offset,
                        ))));
                        let loaded_date = sports_loaded_timer
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .clone();
                        if loaded_date == previous {
                            begin_sports_fetch(
                                &ui,
                                &sports_base_timer,
                                &sports_generation_timer,
                                &sports_loaded_timer,
                                today_iso,
                                utc_offset,
                                clock_24h_timer.load(Ordering::SeqCst),
                            );
                        }
                    }
                    // Network, Bluetooth and audio changes (wifi toggled in
                    // system settings, headphones paired, cable pulled) reach
                    // the glyphs within a minute.
                    publish_status(&ui);
                }
                let now = home::now_seconds();
                let (clock, idle_minutes, h24_now) = {
                    let look = appearance
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    (
                        look.clock_label(now, utc_offset, device_24h),
                        look.idle_minutes,
                        look.uses_24h(device_24h),
                    )
                };
                {
                    // Only home dims, and time spent elsewhere is not idle time.
                    let mut idle = idle.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    let now = Instant::now();
                    if ui.get_screen() != "home" {
                        idle.touch_input(now);
                    }
                    ui.set_idle_mode(idle.is_idle(now, idle_minutes));
                }
                ui.set_clock_text(clock.into());
                ui.set_date_text(home::date_text(now, utc_offset).into());
                ui.set_greeting_text({
                    let region = region
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .clone();
                    i18n::t(holiday::greeting(now, utc_offset, &region)).into()
                });
                if show_hud {
                    ui.set_perf_info(stats.snapshot(renderer).into());
                }
                refresh_guide_now(&ui, &guide_timer, utc_offset, guide_xml_cap_timer, h24_now);
                appearance::shuffle_tick(&ui, &appearance);
                if ui.get_pair_open() {
                    let slot = pair_server_timer
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if let Some(server) = slot.as_ref() {
                        let seconds = server.seconds_left();
                        if seconds <= 0 {
                            ui.set_pair_seconds(0);
                            if ui.get_pair_state() != "expired" {
                                ui.set_pair_status(i18n::t("Pairing session expired").into());
                                ui.set_pair_state("expired".into());
                            }
                        } else if ui.get_pair_state() == "content" {
                            ui.set_pair_seconds(seconds);
                        }
                    }
                }
                topbar_tick += 1;
                let topbar_due = if TOPBAR_WEATHER_OK.load(Ordering::SeqCst) {
                    7200
                } else {
                    1200
                };
                if topbar_tick.is_multiple_of(topbar_due) {
                    begin_topbar_weather(
                        &ui,
                        &topbar_ipwho,
                        &topbar_meteo,
                        &region,
                        &ip_offset_timer,
                    );
                }
            }
        },
    );
    // Poll mpv's position/duration once a second while a stream plays so the
    // player screen can draw a progress bar and elapsed/remaining time.
    // libmpv (and therefore the player module) only exists on Android.
    #[cfg(target_os = "android")]
    {
        let player_ui = ui.as_weak();
        let player_timer = slint::Timer::default();
        player_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(1),
            move || {
                #[allow(clippy::collapsible_if)]
                if let Some(ui) = player_ui.upgrade() {
                    if ui.get_player_state().as_str() == "playing" {
                        if let Some(text) = player::position_text() {
                            ui.set_player_position(text.into());
                        }
                        if let Some(text) = player::duration_text() {
                            ui.set_player_duration(text.into());
                        }
                        let progress = match (player::position(), player::duration()) {
                            (Some(pos), Some(dur)) if dur > 0.0 => (pos / dur).clamp(0.0, 1.0),
                            _ => ui.get_player_progress().into(),
                        };
                        ui.set_player_progress(progress as f32);
                        ui.set_player_paused(player::is_paused().unwrap_or(false));
                    }
                }
            },
        );
        std::mem::forget(player_timer);
    }
    std::mem::forget(timer);

    let ui_weak = ui.as_weak();
    let pair_sync = Arc::clone(&channel_sync);
    let pair_notify: Arc<dyn Fn(pair::PairEvent) + Send + Sync> = Arc::new(move |event| {
        let weak = ui_weak.clone();
        let sync = Arc::clone(&pair_sync);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match event {
                pair::PairEvent::Saved {
                    provider,
                    label,
                    detail,
                } => {
                    log::info!("pair: {provider} saved ({detail})");
                    ui.set_pair_status(format!("{label}: {detail}").into());
                    ui.set_pair_state("content".into());
                    if provider == "xtream" {
                        if !Account::Xtream.checking(&ui) {
                            Account::Xtream
                                .publish_saved(&ui, Account::Xtream.load_key().as_deref());
                        }
                        sync_channels_after_xtream_change(&ui, &sync);
                    }
                }
                pair::PairEvent::Cleared { provider, label } => {
                    log::info!("pair: {provider} removed");
                    ui.set_pair_status(format!("{label}: Removed").into());
                    ui.set_pair_state("content".into());
                    if provider == "xtream" {
                        if !Account::Xtream.checking(&ui) {
                            Account::Xtream.publish_saved(&ui, None);
                        }
                        sync_channels_after_xtream_change(&ui, &sync);
                    }
                }
                // Device link info travels in the HTTP response to the
                // phone, not through this event stream.
                pair::PairEvent::Ended => {
                    ui.set_pair_status(i18n::t("Pairing session expired").into());
                    ui.set_pair_state("expired".into());
                }
            }
        });
    });

    {
        let weak = ui.as_weak();
        let server = Arc::clone(pair_server);
        let notify = Arc::clone(&pair_notify);
        ui.on_pair_start(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            publish_pair_session(&ui, &server, &notify);
        });
    }
    {
        let weak = ui.as_weak();
        let server = Arc::clone(pair_server);
        let notify = Arc::clone(&pair_notify);
        ui.on_pair_refresh(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            publish_pair_session(&ui, &server, &notify);
        });
    }
    {
        let weak = ui.as_weak();
        let server = Arc::clone(pair_server);
        ui.on_pair_close(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut slot = server
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(server) = slot.take() {
                drop(server); // PairingServer::Drop closes the listener
                *slot = None;
            }
            ui.set_pair_open(false);
            ui.set_pair_status("".into());
            ui.set_pair_state("loading".into());
        });
    }

    ui
}

/// Bump the streams generation and act on the query: prompt, "keep typing",
/// a direct magnet resolve, or a Zilean search off the UI thread.
fn begin_streams_search(
    ui: &AppWindow,
    cfg: &Arc<config::RuntimeConfig>,
    generation: &Arc<AtomicU64>,
    query: String,
    delay: Duration,
) {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_streams_error("".into());
    ui.set_streams_results(ModelRc::new(VecModel::from(Vec::<ResultCard>::new())));
    if streams::is_magnet(&query) {
        let title = torrent::parse_magnet(&query)
            .and_then(|link| link.display_name)
            .unwrap_or_else(|| i18n::t("Magnet link"));
        begin_streams_resolve(ui, cfg, generation, title, query);
        return;
    }
    match query.chars().count() {
        0 => ui.set_streams_state("prompt".into()),
        1 => ui.set_streams_state("short".into()),
        _ => {
            ui.set_streams_state("loading".into());
            let weak = ui.as_weak();
            let cfg = Arc::clone(cfg);
            let generation = Arc::clone(generation);
            std::thread::spawn(move || {
                if !delay.is_zero() {
                    std::thread::sleep(delay);
                }
                if generation.load(Ordering::SeqCst) != id {
                    return;
                }
                let result = zilean::search_cached(&cfg, &query);
                let _ = slint::invoke_from_event_loop(move || {
                    if generation.load(Ordering::SeqCst) != id {
                        return;
                    }
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    let outcome = streams::search_outcome(result);
                    if !outcome.error.is_empty() {
                        log::warn!("streams search failed: {}", outcome.error);
                    }
                    ui.set_streams_results(ModelRc::new(VecModel::from(outcome.rows)));
                    ui.set_streams_error(outcome.error.into());
                    ui.set_streams_state(outcome.state.into());
                    if outcome.state == "content" {
                        let first_key = ui
                            .get_streams_results()
                            .iter()
                            .next()
                            .map(|row| row.key.to_string());
                        spawn_streams_art(
                            weak.clone(),
                            cfg.streamx_base_url.clone(),
                            query.clone(),
                            first_key,
                        );
                    }
                });
            });
        }
    }
}

/// Resolve one StreamX art URL for a streams query off the UI thread and
/// paint it on every published row (they are all releases of the same title).
/// `first_key` pins the delivery to exactly the row set published for this
/// search, so a newer search can never receive the older query's art.
fn spawn_streams_art(
    weak: slint::Weak<AppWindow>,
    base: String,
    query: String,
    first_key: Option<String>,
) {
    let Some(first_key) = first_key else {
        return;
    };
    std::thread::spawn(move || {
        let art = match streamx::StreamX::new(&base).art_for_title(&query) {
            Ok(Some(url)) => url,
            Ok(None) => return,
            Err(error) => {
                log::debug!("streams art lookup failed: {error}");
                return;
            }
        };
        // logos::get answers cache hits synchronously, so it must run on the
        // UI thread even though the lookup itself was off-thread.
        let _ = slint::invoke_from_event_loop(move || {
            logos::get(weak, &art, 288, move |ui, image| {
                let Some(image) = image else {
                    return;
                };
                let mut rows: Vec<ResultCard> = ui.get_streams_results().iter().collect();
                let Some(first) = rows.first() else {
                    return;
                };
                if first.key.as_str() != first_key || first.has_artwork {
                    return;
                }
                for row in &mut rows {
                    row.artwork = image.clone();
                    row.has_artwork = true;
                }
                ui.set_streams_results(ModelRc::new(VecModel::from(rows)));
            });
        });
    });
}

/// Resolve a magnet through the debrid off the UI thread, then play it; BACK
/// from the player returns to Streams.
fn begin_streams_resolve(
    ui: &AppWindow,
    cfg: &Arc<config::RuntimeConfig>,
    generation: &Arc<AtomicU64>,
    title: String,
    magnet: String,
) {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_streams_error("".into());
    ui.set_streams_state("resolving".into());
    let weak = ui.as_weak();
    let cfg = Arc::clone(cfg);
    let generation = Arc::clone(generation);
    // Keys saved in Settings or phone pairing apply without a restart. Saved
    // credentials fill only empty slots, so launch extras/env keep precedence.
    let mut cfg = config::RuntimeConfig::clone(&cfg);
    config::apply_credentials(&mut cfg);
    std::thread::spawn(move || {
        let result = debrid::resolve_magnet(&cfg, &magnet);
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(url) => {
                    let state = if ui.get_streams_results().row_count() == 0 {
                        "prompt"
                    } else {
                        "content"
                    };
                    ui.set_streams_state(state.into());
                    ui.set_player_return("streams".into());
                    open_player_stream(&ui, &title, &url);
                    ui.set_screen("player".into());
                }
                Err(error) => {
                    log::warn!("streams resolve failed: {error}");
                    ui.set_streams_error(streams::resolve_error_message(&error).into());
                    ui.set_streams_state("resolve-error".into());
                }
            }
        });
    });
}

/// A launch extra / env key wins over the one saved in Settings.
/// Longest API key the entry panel accepts.
const ACCOUNT_KEY_MAX: usize = 128;

/// Apply one on-screen keyboard key to a text draft of at most `max` bytes.
fn edit_key_draft(draft: &mut String, key: &str, max: usize) {
    match key {
        "DEL" => {
            draft.pop();
        }
        "CLR" => draft.clear(),
        "ABC" => {} // the keyboard's case toggle
        typed if draft.len() + typed.len() <= max => draft.push_str(typed),
        _ => {}
    }
}

/// The last four characters of a key, the only part ever shown.
fn key_tail(key: &str) -> String {
    let skip = key.chars().count().saturating_sub(4);
    key.chars().skip(skip).collect()
}

/// A provider in the Settings ACCOUNTS section.
#[derive(Clone, Copy)]
enum Account {
    TorBox,
    Premiumize,
    Fanarttv,
    Rpdb,
    Xtream,
}

impl Account {
    /// The screen's `entry-target` value.
    fn target(self) -> &'static str {
        match self {
            Account::TorBox => "torbox",
            Account::Premiumize => "premiumize",
            Account::Fanarttv => "fanarttv",
            Account::Rpdb => "rpdb",
            Account::Xtream => "xtream",
        }
    }

    fn load_key(self) -> Option<String> {
        match self {
            // Xtream needs all three fields saved to count as signed in; the
            // username is the one that gets shown as a tail.
            Account::Xtream => {
                prefs::load_credential(prefs::KEY_XTREAM_SERVER)?;
                prefs::load_credential(prefs::KEY_XTREAM_PASSWORD)?;
                prefs::load_credential(prefs::KEY_XTREAM_USERNAME)
            }
            _ => prefs::load_credential(self.credential_key()),
        }
    }

    /// The redb credential slot this account occupies.
    fn credential_key(self) -> &'static str {
        match self {
            Account::TorBox => prefs::KEY_DEBRID_KEY,
            Account::Premiumize => prefs::KEY_PREMIUMIZE_KEY,
            Account::Fanarttv => prefs::KEY_FANARTTV_KEY,
            Account::Rpdb => prefs::KEY_RPDB_KEY,
            Account::Xtream => prefs::KEY_XTREAM_USERNAME,
        }
    }

    /// `""` signs out. Xtream's three fields are saved together by
    /// `wire_xtream_account` instead.
    fn save_key(self, key: &str) -> Result<(), String> {
        match self {
            Account::Xtream => Err("Xtream credentials are saved together".into()),
            _ => prefs::save_credential(self.credential_key(), key),
        }
    }

    fn validate(self, key: &str, cfg: &config::RuntimeConfig) -> Result<Option<String>, String> {
        match self {
            Account::TorBox => debrid::torbox_account(key, cfg).map(|account| account.plan),
            Account::Premiumize => debrid::premiumize_account(key, cfg)
                .map(|account| Some(if account.premium { "Premium" } else { "Free" }.to_string())),
            Account::Fanarttv => fanarttv::validate_key(key, cfg).map(|()| None),
            Account::Rpdb => rpdb::validate_key(key, cfg).map(|()| None),
            Account::Xtream => Err("Xtream needs a server, username and password".into()),
        }
    }

    fn checking(self, ui: &AppWindow) -> bool {
        match self {
            Account::TorBox => ui.get_torbox_status() == "checking",
            Account::Premiumize => ui.get_premiumize_status() == "checking",
            Account::Fanarttv => ui.get_fanarttv_status() == "checking",
            Account::Rpdb => ui.get_rpdb_status() == "checking",
            Account::Xtream => ui.get_xtream_status() == "checking",
        }
    }

    fn set_status(self, ui: &AppWindow, status: &str, error: &str) {
        let short: String = error.chars().take(80).collect();
        match self {
            Account::TorBox => {
                ui.set_torbox_error(short.into());
                ui.set_torbox_status(status.into());
            }
            Account::Premiumize => {
                ui.set_premiumize_error(short.into());
                ui.set_premiumize_status(status.into());
            }
            Account::Fanarttv => {
                ui.set_fanarttv_error(short.into());
                ui.set_fanarttv_status(status.into());
            }
            Account::Rpdb => {
                ui.set_rpdb_error(short.into());
                ui.set_rpdb_status(status.into());
            }
            Account::Xtream => {
                ui.set_xtream_error(short.into());
                ui.set_xtream_status(status.into());
            }
        }
    }

    /// Show the account as the saved key describes it. The plan is only
    /// known right after a validation, so it reads as the provider name.
    fn publish_saved(self, ui: &AppWindow, saved: Option<&str>) {
        let status = if saved.is_some() { "connected" } else { "none" };
        let tail = saved.map(key_tail).unwrap_or_default();
        self.set_status(ui, status, "");
        match self {
            Account::TorBox => {
                ui.set_torbox_plan(if saved.is_some() { "TorBox" } else { "" }.into());
                ui.set_torbox_key_tail(tail.into());
            }
            Account::Premiumize => {
                ui.set_premiumize_plan(if saved.is_some() { "Premiumize" } else { "" }.into());
                ui.set_premiumize_key_tail(tail.into());
            }
            Account::Fanarttv => ui.set_fanarttv_key_tail(tail.into()),
            Account::Rpdb => ui.set_rpdb_key_tail(tail.into()),
            Account::Xtream => ui.set_xtream_key_tail(tail.into()),
        }
    }

    fn publish_info(self, ui: &AppWindow, plan: Option<String>) {
        match self {
            Account::TorBox => {
                if let Some(plan) = plan {
                    ui.set_torbox_plan(plan.into());
                }
            }
            Account::Premiumize => {
                if let Some(plan) = plan {
                    ui.set_premiumize_plan(i18n::t(&plan).into());
                }
            }
            Account::Fanarttv | Account::Rpdb | Account::Xtream => {}
        }
    }
}

/// Wire one ACCOUNTS row: key entry, validation, sign-out.
fn wire_account(ui: &AppWindow, cfg: &Arc<config::RuntimeConfig>, account: Account) {
    account.publish_saved(ui, account.load_key().as_deref());
    let draft: Arc<Mutex<String>> = Arc::default();
    // Cancel and sign-out bump it so a late validation is discarded.
    let generation = Arc::new(AtomicU64::new(0));
    let open = {
        let weak = ui.as_weak();
        let draft = Arc::clone(&draft);
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            draft
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clear();
            ui.set_entry_draft_len(0);
            ui.set_entry_target(account.target().into());
            ui.set_account_entry(true);
        }
    };
    let type_key = {
        let weak = ui.as_weak();
        let draft = Arc::clone(&draft);
        move |key: slint::SharedString| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut draft = draft
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            edit_key_draft(&mut draft, &key, ACCOUNT_KEY_MAX);
            ui.set_entry_draft_len(draft.chars().count() as i32);
        }
    };
    let submit = {
        let weak = ui.as_weak();
        let cfg = Arc::clone(cfg);
        let draft = Arc::clone(&draft);
        let generation = Arc::clone(&generation);
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let key = draft
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .trim()
                .to_string();
            if key.is_empty() || account.checking(&ui) {
                return;
            }
            let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
            account.set_status(&ui, "checking", "");
            let weak = weak.clone();
            let cfg = Arc::clone(&cfg);
            let draft = Arc::clone(&draft);
            let generation = Arc::clone(&generation);
            std::thread::spawn(move || {
                let result = account.validate(&key, &cfg);
                let _ = slint::invoke_from_event_loop(move || {
                    if generation.load(Ordering::SeqCst) != id {
                        return;
                    }
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    match result.and_then(|plan| account.save_key(&key).map(|()| plan)) {
                        Ok(plan) => {
                            config::refresh_live_credential(
                                account.credential_key(),
                                Some(key.clone()),
                            );
                            draft
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .clear();
                            account.publish_saved(&ui, Some(&key));
                            account.publish_info(&ui, plan);
                            ui.set_entry_draft_len(0);
                            ui.set_account_entry(false);
                            log::info!("{}: signed in", account.target());
                        }
                        Err(error) => {
                            log::warn!("{}: sign-in failed: {error}", account.target());
                            account.set_status(&ui, "error", &error);
                        }
                    }
                });
            });
        }
    };
    let sign_out = {
        let weak = ui.as_weak();
        let generation = Arc::clone(&generation);
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            generation.fetch_add(1, Ordering::SeqCst);
            match account.save_key("") {
                Ok(()) => {
                    config::refresh_live_credential(account.credential_key(), None);
                    account.publish_saved(&ui, None);
                }
                Err(error) => {
                    log::warn!("{}: sign-out failed: {error}", account.target());
                    account.set_status(&ui, "error", &error);
                }
            }
        }
    };
    let cancel = {
        let weak = ui.as_weak();
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            generation.fetch_add(1, Ordering::SeqCst);
            draft
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clear();
            ui.set_entry_draft_len(0);
            ui.set_account_entry(false);
            account.publish_saved(&ui, account.load_key().as_deref());
        }
    };
    match account {
        Account::TorBox => {
            ui.on_torbox_open_entry(open);
            ui.on_torbox_key(type_key);
            ui.on_torbox_submit(submit);
            ui.on_torbox_sign_out(sign_out);
            ui.on_torbox_cancel_entry(cancel);
        }
        Account::Premiumize => {
            ui.on_premiumize_open_entry(open);
            ui.on_premiumize_key(type_key);
            ui.on_premiumize_submit(submit);
            ui.on_premiumize_sign_out(sign_out);
            ui.on_premiumize_cancel_entry(cancel);
        }
        Account::Fanarttv => {
            ui.on_fanarttv_open_entry(open);
            ui.on_fanarttv_key(type_key);
            ui.on_fanarttv_submit(submit);
            ui.on_fanarttv_sign_out(sign_out);
            ui.on_fanarttv_cancel_entry(cancel);
        }
        Account::Rpdb => {
            ui.on_rpdb_open_entry(open);
            ui.on_rpdb_key(type_key);
            ui.on_rpdb_submit(submit);
            ui.on_rpdb_sign_out(sign_out);
            ui.on_rpdb_cancel_entry(cancel);
        }
        // Xtream needs three fields, so it has its own wiring below.
        Account::Xtream => {}
    }
}

/// Longest Xtream field the entry panel accepts (server URL, username or
/// password), matching the credential shape check.
const XTREAM_FIELD_MAX: usize = 256;

/// The three Xtream fields typed on the TV keyboard, in order: 0 server,
/// 1 username, 2 password.
#[derive(Clone, Default)]
struct XtreamDraft {
    server: String,
    username: String,
    password: String,
    field: usize,
}

/// Normalize a panel address the same way the phone pairing page does:
/// prepend `http://` when no scheme is given, trim, drop trailing slashes.
fn normalize_xtream_server(input: &str) -> Result<String, String> {
    let creds = hightv_core::xtream::Credentials::new(input, "", "");
    if !config::is_allowed_xtream_server(&creds.base) {
        return Err(i18n::t("Invalid server URL"));
    }
    Ok(creds.base)
}

/// The complete credential from a draft, with clear errors for a missing
/// field.
fn xtream_draft_credentials(
    draft: &XtreamDraft,
) -> Result<hightv_core::xtream::Credentials, String> {
    let server = normalize_xtream_server(&draft.server)?;
    let username = draft.username.trim();
    if username.is_empty() {
        return Err(i18n::t("Enter a username"));
    }
    let password = draft.password.trim();
    if password.is_empty() {
        return Err(i18n::t("Enter a password"));
    }
    Ok(hightv_core::xtream::Credentials::new(
        &server, username, password,
    ))
}

/// Save all three Xtream slots atomically and publish them to the live
/// credential slot so the channel source sees them without a restart.
fn save_xtream_credentials(creds: &hightv_core::xtream::Credentials) -> Result<(), String> {
    prefs::save_credentials(&[
        (prefs::KEY_XTREAM_SERVER, creds.base.as_str()),
        (prefs::KEY_XTREAM_USERNAME, creds.username.as_str()),
        (prefs::KEY_XTREAM_PASSWORD, creds.password.as_str()),
    ])?;
    config::refresh_live_credential(prefs::KEY_XTREAM_SERVER, Some(creds.base.clone()));
    config::refresh_live_credential(prefs::KEY_XTREAM_USERNAME, Some(creds.username.clone()));
    config::refresh_live_credential(prefs::KEY_XTREAM_PASSWORD, Some(creds.password.clone()));
    Ok(())
}

/// Clear all three Xtream slots and the live credential copies.
fn clear_xtream_credentials() -> Result<(), String> {
    prefs::save_credentials(&[
        (prefs::KEY_XTREAM_SERVER, ""),
        (prefs::KEY_XTREAM_USERNAME, ""),
        (prefs::KEY_XTREAM_PASSWORD, ""),
    ])?;
    config::refresh_live_credential(prefs::KEY_XTREAM_SERVER, None);
    config::refresh_live_credential(prefs::KEY_XTREAM_USERNAME, None);
    config::refresh_live_credential(prefs::KEY_XTREAM_PASSWORD, None);
    Ok(())
}

/// Wire the Xtream Codes ACCOUNTS row: three sequential text fields (server,
/// username, password), validation against the panel, atomic save and a
/// sign-out that clears all three slots.
fn wire_xtream_account(ui: &AppWindow, sync: &Arc<ChannelSync>) {
    Account::Xtream.publish_saved(ui, Account::Xtream.load_key().as_deref());
    let draft: Arc<Mutex<XtreamDraft>> = Arc::default();
    // Cancel and sign-out bump it so a late validation is discarded.
    let generation = Arc::new(AtomicU64::new(0));

    let open = {
        let weak = ui.as_weak();
        let draft = Arc::clone(&draft);
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            *draft
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = XtreamDraft::default();
            ui.set_entry_draft_text("".into());
            ui.set_entry_draft_len(0);
            ui.set_entry_field(0);
            Account::Xtream.set_status(&ui, "none", "");
            ui.set_entry_target("xtream".into());
            ui.set_account_entry(true);
        }
    };
    let type_key = {
        let weak = ui.as_weak();
        let draft = Arc::clone(&draft);
        move |key: slint::SharedString| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut draft = draft
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let field = draft.field.min(2);
            let buffer = match field {
                0 => &mut draft.server,
                1 => &mut draft.username,
                _ => &mut draft.password,
            };
            edit_key_draft(buffer, &key, XTREAM_FIELD_MAX);
            let len = buffer.chars().count() as i32;
            let text = if field == 2 {
                String::new()
            } else {
                buffer.clone()
            };
            ui.set_entry_draft_len(len);
            ui.set_entry_draft_text(text.into());
        }
    };
    let submit = {
        let weak = ui.as_weak();
        let draft = Arc::clone(&draft);
        let generation = Arc::clone(&generation);
        let sync = Arc::clone(sync);
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if Account::Xtream.checking(&ui) {
                return;
            }
            let field = draft
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .field
                .min(2);
            if field == 0 {
                let result = {
                    let mut draft = draft
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    match normalize_xtream_server(&draft.server) {
                        Ok(server) => {
                            draft.server = server;
                            draft.field = 1;
                            Ok(())
                        }
                        Err(error) => Err(error),
                    }
                };
                match result {
                    Ok(()) => {
                        ui.set_entry_field(1);
                        ui.set_entry_draft_text("".into());
                        ui.set_entry_draft_len(0);
                        Account::Xtream.set_status(&ui, "none", "");
                    }
                    Err(error) => Account::Xtream.set_status(&ui, "error", &error),
                }
                return;
            }
            if field == 1 {
                let result = {
                    let mut draft = draft
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let username = draft.username.trim().to_string();
                    if username.is_empty() {
                        Err(i18n::t("Enter a username"))
                    } else {
                        draft.username = username;
                        draft.field = 2;
                        Ok(())
                    }
                };
                match result {
                    Ok(()) => {
                        ui.set_entry_field(2);
                        ui.set_entry_draft_text("".into());
                        ui.set_entry_draft_len(0);
                        Account::Xtream.set_status(&ui, "none", "");
                    }
                    Err(error) => Account::Xtream.set_status(&ui, "error", &error),
                }
                return;
            }
            let creds = {
                let draft = draft
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                xtream_draft_credentials(&draft)
            };
            let creds = match creds {
                Ok(creds) => creds,
                Err(error) => {
                    Account::Xtream.set_status(&ui, "error", &error);
                    return;
                }
            };
            let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
            Account::Xtream.set_status(&ui, "checking", "");
            let weak = weak.clone();
            let draft = Arc::clone(&draft);
            let generation = Arc::clone(&generation);
            let sync = Arc::clone(&sync);
            std::thread::spawn(move || {
                let result = xtream_client::fetch_account(&creds, &config::RuntimeConfig::load())
                    .and_then(|account| {
                        xtream_client::ensure_active(&account)?;
                        Ok(account)
                    });
                let _ = slint::invoke_from_event_loop(move || {
                    if generation.load(Ordering::SeqCst) != id {
                        return;
                    }
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    let saved = result
                        .and_then(|account| save_xtream_credentials(&creds).map(|()| account));
                    match saved {
                        Ok(account) => {
                            *draft
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                                XtreamDraft::default();
                            ui.set_entry_draft_text("".into());
                            ui.set_entry_draft_len(0);
                            ui.set_entry_field(0);
                            Account::Xtream.publish_saved(&ui, Some(&creds.username));
                            ui.set_account_entry(false);
                            let detail = match xtream_client::format_expiry(&account.expires) {
                                Some(date) => format!("Active · expires {date}"),
                                None => "Active".to_string(),
                            };
                            log::info!("xtream: signed in ({detail})");
                            sync_channels_after_xtream_change(&ui, &sync);
                        }
                        Err(error) => {
                            log::warn!("xtream: sign-in failed: {error}");
                            Account::Xtream.set_status(&ui, "error", &error);
                        }
                    }
                });
            });
        }
    };
    let sign_out = {
        let weak = ui.as_weak();
        let draft = Arc::clone(&draft);
        let generation = Arc::clone(&generation);
        let sync = Arc::clone(sync);
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            generation.fetch_add(1, Ordering::SeqCst);
            match clear_xtream_credentials() {
                Ok(()) => {
                    *draft
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = XtreamDraft::default();
                    Account::Xtream.publish_saved(&ui, None);
                    sync_channels_after_xtream_change(&ui, &sync);
                }
                Err(error) => {
                    log::warn!("xtream: sign-out failed: {error}");
                    Account::Xtream.set_status(&ui, "error", &error);
                }
            }
        }
    };
    let cancel = {
        let weak = ui.as_weak();
        let draft = Arc::clone(&draft);
        let generation = Arc::clone(&generation);
        move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            generation.fetch_add(1, Ordering::SeqCst);
            *draft
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = XtreamDraft::default();
            ui.set_entry_draft_text("".into());
            ui.set_entry_draft_len(0);
            ui.set_entry_field(0);
            ui.set_account_entry(false);
            Account::Xtream.publish_saved(&ui, Account::Xtream.load_key().as_deref());
        }
    };
    ui.on_xtream_open_entry(open);
    ui.on_xtream_key(type_key);
    ui.on_xtream_submit(submit);
    ui.on_xtream_sign_out(sign_out);
    ui.on_xtream_cancel_entry(cancel);
}

/// Rows kept after merging every account's list.
const WATCHLIST_LIMIT: usize = 60;
/// Consecutive failed token polls before a sign-in is abandoned.
const WATCHLIST_POLL_ERRORS: u32 = 3;
/// Stored for a later refresh flow; nothing reads them yet.
const KEY_TRAKT_REFRESH: &str = "trakt_refresh";
const KEY_SIMKL_REFRESH: &str = "simkl_refresh";

/// The saved (or launch-supplied) account tokens.
#[derive(Default)]
struct WatchTokens {
    trakt: Option<String>,
    simkl: Option<String>,
    tmdb: Option<String>,
}

impl WatchTokens {
    /// A launch-supplied TMDb token wins and is saved for later launches.
    fn load(cfg: &config::RuntimeConfig) -> Self {
        let saved_tmdb = prefs::load_token(prefs::KEY_TMDB_TOKEN);
        if let Some(token) = cfg.tmdb_access_token.as_deref()
            && saved_tmdb.as_deref() != Some(token)
                && let Err(error) = prefs::save_token(prefs::KEY_TMDB_TOKEN, token) {
                    log::warn!("watchlist: could not save the tmdb token: {error}");
                }
        Self {
            trakt: prefs::load_token(prefs::KEY_TRAKT_TOKEN),
            simkl: prefs::load_token(prefs::KEY_SIMKL_TOKEN),
            tmdb: cfg.tmdb_access_token.clone().or(saved_tmdb),
        }
    }
}

/// One account that can be fetched.
enum WatchSource {
    Trakt(String),
    Simkl(String),
    Tmdb(String),
    Tvdb,
}

impl WatchSource {
    fn name(&self) -> &'static str {
        match self {
            Self::Trakt(_) => "trakt",
            Self::Simkl(_) => "simkl",
            Self::Tmdb(_) => "tmdb",
            Self::Tvdb => "tvdb",
        }
    }

    fn fetch(&self, cfg: &config::RuntimeConfig) -> Result<Vec<watchlist::WatchItem>, String> {
        match self {
            Self::Trakt(token) => trakt::watchlist(cfg, token, WATCHLIST_LIMIT),
            Self::Simkl(token) => simkl::all_watchlist(cfg, token, WATCHLIST_LIMIT),
            Self::Tmdb(token) => tmdb::account_watchlist(cfg, token, WATCHLIST_LIMIT),
            Self::Tvdb => tvdb::favorites(cfg, WATCHLIST_LIMIT),
        }
    }
}

/// The accounts that have everything they need to be fetched.
fn watch_sources(cfg: &config::RuntimeConfig, tokens: &WatchTokens) -> Vec<WatchSource> {
    let mut sources = Vec::new();
    if let (Some(_), Some(token)) = (&cfg.trakt_client_id, &tokens.trakt) {
        sources.push(WatchSource::Trakt(token.clone()));
    }
    if let (Some(_), Some(token)) = (&cfg.simkl_client_id, &tokens.simkl) {
        sources.push(WatchSource::Simkl(token.clone()));
    }
    if let Some(token) = &tokens.tmdb {
        sources.push(WatchSource::Tmdb(token.clone()));
    }
    if cfg.tvdb_key.is_some() {
        sources.push(WatchSource::Tvdb);
    }
    sources
}

/// Providers to offer a sign-in for: able to run the device flow, and either
/// not linked or failing (an expired token is only fixed by linking again).
fn linkable_providers(
    cfg: &config::RuntimeConfig,
    tokens: &WatchTokens,
    failed: &[&str],
) -> Vec<&'static str> {
    let mut linkable = Vec::new();
    if cfg.trakt_client_id.is_some()
        && cfg.trakt_client_secret.is_some()
        && (tokens.trakt.is_none() || failed.contains(&"trakt"))
    {
        linkable.push("trakt");
    }
    if cfg.simkl_client_id.is_some() && (tokens.simkl.is_none() || failed.contains(&"simkl")) {
        linkable.push("simkl");
    }
    linkable
}

/// `provider: reason`, without repeating the provider the reason starts with.
fn watch_error_line(provider: &str, error: &str) -> String {
    let reason = error
        .strip_prefix(provider)
        .map_or(error, |rest| rest.trim_start_matches([':', ' ']));
    format!("{provider}: {reason}")
}

/// What each provider still needs; linked providers say so.
fn watch_setup_lines(
    cfg: &config::RuntimeConfig,
    tokens: &WatchTokens,
) -> Vec<(&'static str, String)> {
    let trakt = if cfg.trakt_client_id.is_none() || cfg.trakt_client_secret.is_none() {
        "Set trakt-client-id and trakt-client-secret"
    } else if tokens.trakt.is_none() {
        "Not linked — choose Link Trakt"
    } else {
        "Linked"
    };
    let simkl = if cfg.simkl_client_id.is_none() {
        "Set simkl-client-id"
    } else if tokens.simkl.is_none() {
        "Not linked — choose Link Simkl"
    } else {
        "Linked"
    };
    let tmdb = if tokens.tmdb.is_none() {
        "Set tmdb-access-token"
    } else {
        "Linked"
    };
    let tvdb = if cfg.tvdb_key.is_none() {
        "Set tvdb-key (and tvdb-pin)"
    } else {
        "Linked"
    };
    [
        ("trakt", trakt),
        ("simkl", simkl),
        ("tmdb", tmdb),
        ("tvdb", tvdb),
    ]
    .into_iter()
    .map(|(name, status)| (name, format!("{name}: {}", i18n::t(status))))
    .collect()
}

/// The lines under the header: failures always; setup help only while there
/// is nothing to list.
fn watch_hint_lines(
    errors: &[(&str, String)],
    setup: Vec<(&str, String)>,
    has_rows: bool,
) -> Vec<String> {
    let mut lines: Vec<String> = errors
        .iter()
        .map(|(name, error)| watch_error_line(name, error))
        .collect();
    if !has_rows {
        lines.extend(
            setup
                .into_iter()
                .filter(|(name, _)| errors.iter().all(|(failed, _)| failed != name))
                .map(|(_, line)| line),
        );
    }
    lines
}

fn watch_row(item: &watchlist::WatchItem) -> WatchRow {
    WatchRow {
        provider: item.provider.into(),
        title: item.title.as_str().into(),
        year: item
            .year
            .map(|year| year.to_string())
            .unwrap_or_default()
            .into(),
        kind: item.kind.into(),
    }
}

/// The search result for a watchlist title: same title, preferring the same
/// year, then an unknown or adjacent year. A different year is a remake.
fn best_match<'a>(
    results: &'a [streamx::MetaResult],
    title: &str,
    year: Option<u16>,
) -> Option<&'a streamx::MetaResult> {
    let wanted = title.trim().to_lowercase();
    results
        .iter()
        .filter(|found| found.title.trim().to_lowercase() == wanted)
        .filter_map(|found| {
            let rank = match (year, found.year) {
                (Some(a), Some(b)) if a == b => 0,
                (Some(a), Some(b)) if a.abs_diff(b) == 1 => 2,
                (Some(_), Some(_)) => return None,
                _ => 1,
            };
            Some((rank, found))
        })
        // `min_by_key` keeps the first of equals: search relevance order.
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, found)| found)
}

fn string_model(lines: impl IntoIterator<Item = String>) -> ModelRc<slint::SharedString> {
    ModelRc::new(VecModel::from(
        lines
            .into_iter()
            .map(Into::into)
            .collect::<Vec<slint::SharedString>>(),
    ))
}

/// Fetch every linked account in parallel, merge, and land one state.
fn begin_watchlist_fetch(
    ui: &AppWindow,
    cfg: &Arc<config::RuntimeConfig>,
    generation: &Arc<AtomicU64>,
    items: &Arc<Mutex<Vec<watchlist::WatchItem>>>,
) {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_watchlist_notice("".into());
    ui.set_watchlist_message("".into());
    ui.set_watchlist_state("loading".into());
    let weak = ui.as_weak();
    let cfg = Arc::clone(cfg);
    let generation = Arc::clone(generation);
    let items = Arc::clone(items);
    std::thread::spawn(move || {
        let tokens = WatchTokens::load(&cfg);
        let sources = watch_sources(&cfg, &tokens);
        let shared: &config::RuntimeConfig = &cfg;
        let results: Vec<_> = std::thread::scope(|scope| {
            let handles: Vec<_> = sources
                .iter()
                .map(|source| (source.name(), scope.spawn(move || source.fetch(shared))))
                .collect();
            handles
                .into_iter()
                .map(|(name, handle)| {
                    let result = handle
                        .join()
                        .unwrap_or_else(|_| Err("fetch failed".to_string()));
                    (name, result)
                })
                .collect()
        });
        let mut lists = Vec::new();
        let mut errors = Vec::new();
        for (name, result) in results {
            match result {
                Ok(list) => lists.push(list),
                Err(error) => {
                    log::warn!("watchlist: {}", watch_error_line(name, &error));
                    errors.push((name, error));
                }
            }
        }
        let merged = watchlist::merged(&lists, WATCHLIST_LIMIT);
        let failed: Vec<&str> = errors.iter().map(|(name, _)| *name).collect();
        let linkable = linkable_providers(&cfg, &tokens, &failed);
        let all_failed = lists.is_empty() && !errors.is_empty();
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let state = if all_failed {
                "error"
            } else if merged.is_empty() {
                "empty"
            } else {
                "content"
            };
            // Worded here: translation needs the UI thread.
            let hints = watch_hint_lines(
                &errors,
                watch_setup_lines(&cfg, &tokens),
                !merged.is_empty(),
            );
            if all_failed {
                ui.set_watchlist_message(i18n::t("Couldn’t load your watchlists").into());
            }
            let rows: Vec<WatchRow> = merged.iter().map(watch_row).collect();
            *items
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = merged;
            ui.set_watchlist_rows(ModelRc::new(VecModel::from(rows)));
            ui.set_watchlist_hints(string_model(hints));
            ui.set_watchlist_linkable(string_model(linkable.iter().map(|name| name.to_string())));
            ui.set_watchlist_state(state.into());
        });
    });
}

/// What a token poll asks the sign-in loop to do.
#[derive(Debug, PartialEq)]
enum LinkStep {
    /// Poll again, after adding this many seconds to the interval.
    Wait(u64),
    Token {
        access: String,
        refresh: String,
    },
    Failed(&'static str),
}

fn trakt_step(poll: trakt::Poll) -> LinkStep {
    match poll {
        trakt::Poll::Pending => LinkStep::Wait(0),
        trakt::Poll::Denied => LinkStep::Failed("Sign-in was denied"),
        trakt::Poll::Expired => LinkStep::Failed("The code expired"),
        trakt::Poll::Token { access, refresh } => LinkStep::Token { access, refresh },
    }
}

fn simkl_step(poll: simkl::Poll) -> LinkStep {
    match poll {
        simkl::Poll::Pending => LinkStep::Wait(0),
        simkl::Poll::SlowDown => LinkStep::Wait(5),
        simkl::Poll::Expired => LinkStep::Failed("The code expired"),
        simkl::Poll::Token { access, refresh } => LinkStep::Token { access, refresh },
    }
}

/// Back from the sign-in card to whatever the list was showing.
fn leave_watchlist_link(ui: &AppWindow, notice: &str) {
    let state = if ui.get_watchlist_rows().row_count() > 0 {
        "content"
    } else if !ui.get_watchlist_message().is_empty() {
        "error"
    } else {
        "empty"
    };
    // "provider: reason" or a bare reason.
    let notice = match notice.split_once(": ") {
        Some((provider, reason)) => format!("{provider}: {}", i18n::t(reason)),
        None => i18n::t(notice),
    };
    ui.set_watchlist_notice(notice.into());
    ui.set_watchlist_state(state.into());
}

/// Run the device sign-in off the UI thread: show the code, poll until the
/// user approves, save the token, reload the lists.
fn begin_watchlist_link(
    ui: &AppWindow,
    cfg: &Arc<config::RuntimeConfig>,
    generation: &Arc<AtomicU64>,
    provider: &str,
) {
    let is_trakt = provider == "trakt";
    let provider = if is_trakt { "trakt" } else { "simkl" };
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_watchlist_notice(i18n::t("Requesting a sign-in code…").into());
    let weak = ui.as_weak();
    let cfg = Arc::clone(cfg);
    let generation = Arc::clone(generation);
    std::thread::spawn(move || {
        // Runs `update` on the UI thread unless this sign-in was superseded.
        let post = |update: Box<dyn FnOnce(&AppWindow) + Send>| {
            let weak = weak.clone();
            let generation = Arc::clone(&generation);
            let _ = slint::invoke_from_event_loop(move || {
                if generation.load(Ordering::SeqCst) != id {
                    return;
                }
                if let Some(ui) = weak.upgrade() {
                    update(&ui);
                }
            });
        };
        let fail = |reason: String| {
            log::warn!("watchlist link: {reason}");
            post(Box::new(move |ui: &AppWindow| {
                leave_watchlist_link(ui, &reason)
            }));
        };
        let code = if is_trakt {
            trakt::device_code(&cfg)
        } else {
            simkl::device_code(&cfg)
        };
        let code = match code {
            Ok(code) => code,
            Err(error) => return fail(watch_error_line(provider, &error)),
        };
        let tokens = WatchTokens::load(&cfg);
        let setup_cfg = Arc::clone(&cfg);
        let url = code.verification_url.clone();
        let user_code = code.user_code.clone();
        let seconds = code.expires_in_secs.min(i32::MAX as u64) as i32;
        post(Box::new(move |ui: &AppWindow| {
            ui.set_watchlist_link_url(url.into());
            ui.set_watchlist_link_code(user_code.into());
            ui.set_watchlist_link_seconds(seconds);
            let status = watch_setup_lines(&setup_cfg, &tokens)
                .into_iter()
                .filter(|(name, _)| *name != provider)
                .map(|(_, line)| line);
            ui.set_watchlist_link_status(string_model(status));
            ui.set_watchlist_notice("".into());
            ui.set_watchlist_state("linking".into());
        }));

        let deadline = Instant::now() + Duration::from_secs(code.expires_in_secs);
        let mut interval = code.interval_secs.max(1);
        let mut errors = 0;
        loop {
            std::thread::sleep(Duration::from_secs(interval));
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            if Instant::now() >= deadline {
                return fail(format!("{provider}: The code expired"));
            }
            let step = if is_trakt {
                trakt::poll_token(&cfg, &code.device_code).map(trakt_step)
            } else {
                simkl::poll_token(&cfg, &code.device_code).map(simkl_step)
            };
            match step {
                Ok(LinkStep::Wait(extra)) => {
                    errors = 0;
                    interval += extra;
                }
                Ok(LinkStep::Failed(reason)) => return fail(format!("{provider}: {reason}")),
                Ok(LinkStep::Token { access, refresh }) => {
                    if generation.load(Ordering::SeqCst) != id {
                        return;
                    }
                    let (key, refresh_key) = if is_trakt {
                        (prefs::KEY_TRAKT_TOKEN, KEY_TRAKT_REFRESH)
                    } else {
                        (prefs::KEY_SIMKL_TOKEN, KEY_SIMKL_REFRESH)
                    };
                    if let Err(error) = prefs::save_token(key, &access)
                        .and_then(|()| prefs::save_token(refresh_key, &refresh))
                    {
                        return fail(format!("{provider}: could not save the sign-in: {error}"));
                    }
                    post(Box::new(|ui: &AppWindow| ui.invoke_watchlist_refresh()));
                    return;
                }
                Err(error) => {
                    errors += 1;
                    if errors >= WATCHLIST_POLL_ERRORS {
                        return fail(watch_error_line(provider, &error));
                    }
                    log::warn!("watchlist link poll: {error}");
                }
            }
        }
    });
}

/// Find the title on StreamX and open it exactly like a Movies result.
fn begin_watchlist_open(
    ui: &AppWindow,
    base: &str,
    generation: &Arc<AtomicU64>,
    item: watchlist::WatchItem,
) {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_watchlist_notice(i18n::t1("Opening {}…", &item.title).into());
    let weak = ui.as_weak();
    let base = base.to_string();
    let generation = Arc::clone(generation);
    std::thread::spawn(move || {
        let result = streamx::StreamX::new(&base).search(&item.title, item.kind, 0);
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            // The user may have left while the search ran.
            if ui.get_screen() != "watchlist" || ui.get_watchlist_state() != "content" {
                return;
            }
            let notice = match &result {
                Ok(found) => match best_match(found, &item.title, item.year) {
                    Some(meta) => {
                        let key = if meta.imdb_id.is_empty() {
                            &meta.id
                        } else {
                            &meta.imdb_id
                        };
                        ui.set_watchlist_notice("".into());
                        ui.set_watchlist_detail_open(true);
                        ui.invoke_movie_open(item.kind.into(), key.as_str().into());
                        ui.set_screen("movie-detail".into());
                        return;
                    }
                    None => i18n::t1("No match found for {}", &item.title),
                },
                Err(error) => {
                    log::warn!("watchlist: streamx search failed: {error}");
                    i18n::t1("Couldn’t search for {}", &item.title)
                }
            };
            ui.set_watchlist_notice(notice.into());
        });
    });
}

/// The two tabs of the Movies & TV screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MovieTab {
    Movies,
    Series,
}

impl MovieTab {
    fn from_index(index: i32) -> Self {
        if index == 1 {
            Self::Series
        } else {
            Self::Movies
        }
    }

    /// The StreamX `type` of the tab's titles.
    fn kind(self) -> &'static str {
        match self {
            Self::Movies => "movie",
            Self::Series => "series",
        }
    }

    fn state(self, ui: &AppWindow) -> slint::SharedString {
        match self {
            Self::Movies => ui.get_movies_state(),
            Self::Series => ui.get_series_state(),
        }
    }

    fn set_state(self, ui: &AppWindow, state: &str) {
        match self {
            Self::Movies => ui.set_movies_state(state.into()),
            Self::Series => ui.set_series_state(state.into()),
        }
    }

    fn set_error(self, ui: &AppWindow, error: &str) {
        match self {
            Self::Movies => ui.set_movies_error(error.into()),
            Self::Series => ui.set_series_error(error.into()),
        }
    }

    fn results(self, ui: &AppWindow) -> ModelRc<ResultCard> {
        match self {
            Self::Movies => ui.get_movies_results(),
            Self::Series => ui.get_series_results(),
        }
    }

    fn set_results(self, ui: &AppWindow, results: ModelRc<ResultCard>) {
        match self {
            Self::Movies => ui.set_movies_results(results),
            Self::Series => ui.set_series_results(results),
        }
    }
}

/// Per-tab fetch bookkeeping: the generation that discards stale responses and
/// the query the tab's rows answer.
#[derive(Clone, Default)]
struct MovieTabs {
    generation: [Arc<AtomicU64>; 2],
    query: Arc<Mutex<[Option<String>; 2]>>,
}

impl MovieTabs {
    fn needs_fetch(&self, tab: MovieTab, query: &str) -> bool {
        self.query
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())[tab as usize]
            .as_deref()
            != Some(query)
    }
}

/// Bump the tab's generation, enter loading, and fetch in the background.
fn begin_movies_fetch(
    ui: &AppWindow,
    base: &str,
    tabs: &MovieTabs,
    tab: MovieTab,
    query: String,
    delay: Duration,
) {
    let generation = &tabs.generation[tab as usize];
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    tabs.query
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())[tab as usize] = Some(query.clone());
    tab.set_state(ui, "loading");
    tab.set_error(ui, "");
    spawn_movies_fetch(
        ui.as_weak(),
        base.to_string(),
        tab,
        query,
        Arc::clone(generation),
        id,
        delay,
    );
}

/// One tab's titles: its top catalogue for an empty query, else a search.
fn fetch_titles(base: &str, kind: &str, query: &str) -> Result<Vec<streamx::MetaResult>, String> {
    let streamx = streamx::StreamX::new(base);
    let mut items = if query.is_empty() {
        streamx.catalog(kind, "top", None, 0, None)?
    } else {
        streamx.search(query, kind, 0)?
    };
    items.truncate(config::MOVIE_SEARCH_LIMIT);
    Ok(items)
}

/// Fetch one tab's StreamX results off the UI thread for a generation. Stale
/// responses are discarded.
fn spawn_movies_fetch(
    weak: slint::Weak<AppWindow>,
    base: String,
    tab: MovieTab,
    query: String,
    generation: Arc<AtomicU64>,
    id: u64,
    delay: Duration,
) {
    if query.chars().count() == 1 {
        if let Some(ui) = weak.upgrade() {
            tab.set_state(&ui, "short");
        }
        return;
    }
    std::thread::spawn(move || {
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        if generation.load(Ordering::SeqCst) != id {
            return;
        }
        let result = fetch_titles(&base, tab.kind(), &query);
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(items) if items.is_empty() => tab.set_state(&ui, "empty"),
                Ok(items) => {
                    // Art URL per card: 16:9 backdrop preferred, portrait
                    // poster as the fallback; empty = the plain gradient.
                    let mut art_urls: Vec<(usize, String, String)> = Vec::new();
                    let cards: Vec<ResultCard> = items
                        .into_iter()
                        // Untitled entries are dropped before numbering so
                        // each art index matches its card's row.
                        .filter(|meta| !meta.title.is_empty())
                        .enumerate()
                        .map(|(index, meta)| {
                            let mut facts: Vec<String> = Vec::new();
                            if let Some(year) = meta.year {
                                facts.push(year.to_string());
                            }
                            if !meta.rating.is_empty() {
                                facts.push(format!("★ {}", meta.rating));
                            }
                            let key = if meta.imdb_id.is_empty() {
                                meta.id
                            } else {
                                meta.imdb_id
                            };
                            let art = if meta.backdrop.is_empty() {
                                meta.poster
                            } else {
                                meta.backdrop
                            };
                            if !art.is_empty() {
                                art_urls.push((index, key.clone(), art));
                            }
                            ResultCard {
                                title: meta.title.into(),
                                subtitle: facts.join(" · ").into(),
                                key: key.into(),
                                tag: tab.kind().into(),
                                ..Default::default()
                            }
                        })
                        .collect();
                    if cards.is_empty() {
                        tab.set_state(&ui, "empty");
                    } else {
                        tab.set_results(&ui, ModelRc::new(VecModel::from(cards)));
                        tab.set_state(&ui, "content");
                        // Art prefetch: same shape as the channel logo
                        // prefetch — deliveries re-read the current model and
                        // guard on (index, key) so a newer search's rows can
                        // never receive an older search's art.
                        let weak = ui.as_weak();
                        for (index, key, art) in art_urls {
                            logos::get(weak.clone(), &art, 288, move |ui, image| {
                                let Some(image) = image else {
                                    return;
                                };
                                let mut rows: Vec<ResultCard> = tab.results(ui).iter().collect();
                                let Some(row) = rows.get_mut(index) else {
                                    return;
                                };
                                if row.key.as_str() != key {
                                    return;
                                }
                                row.artwork = image;
                                row.has_artwork = true;
                                tab.set_results(ui, ModelRc::new(VecModel::from(rows)));
                            });
                        }
                    }
                }
                Err(error) => {
                    log::warn!("streamx search failed: {error}");
                    tab.set_error(&ui, &error);
                    tab.set_state(&ui, "error");
                }
            }
        });
    });
}

/// Fetch one title's StreamX details off the UI thread, then its optional
/// backdrop. A newer fetch discards both.
fn begin_movie_detail_fetch(
    ui: &AppWindow,
    base: &str,
    cfg: &Arc<config::RuntimeConfig>,
    generation: &Arc<AtomicU64>,
    kind: String,
    id: String,
) {
    ui.set_movie_detail_state("loading".into());
    ui.set_movie_detail_error("".into());
    let weak = ui.as_weak();
    let base = base.to_string();
    let cfg = Arc::clone(cfg);
    let generation = Arc::clone(generation);
    let request = generation.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        let streamx = streamx::StreamX::new(&base);
        let result = streamx.detail(&kind, &id);
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != request {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(Some(detail)) if !detail.title.is_empty() => {
                    let movie_kind = if detail.r#type.is_empty() {
                        kind
                    } else {
                        detail.r#type
                    };
                    let rating = if detail.imdb_rating.is_empty() {
                        detail.rating
                    } else {
                        detail.imdb_rating
                    };
                    let is_movie = movie_kind != "series";
                    let tmdb_id = detail.tmdb_id;
                    let imdb_id = detail.imdb_id;
                    let info = MovieDetailInfo {
                        backdrop: Default::default(),
                        title: detail.title.into(),
                        kind: movie_kind.into(),
                        year: detail
                            .year
                            .map(|year| year.to_string())
                            .unwrap_or_default()
                            .into(),
                        runtime: detail.runtime.into(),
                        rating: rating.into(),
                        genres: detail.genres.join(" · ").into(),
                        director: detail.director.into(),
                        cast: detail
                            .cast
                            .into_iter()
                            .take(5)
                            .collect::<Vec<_>>()
                            .join(", ")
                            .into(),
                        synopsis: detail.synopsis.into(),
                        where_to_watch: detail.where_to_watch.join(", ").into(),
                    };
                    ui.set_movie_detail_info(info);
                    ui.set_movie_detail_state("content".into());
                    begin_backdrop_fetch(
                        ui.as_weak(),
                        cfg,
                        Arc::clone(&generation),
                        request,
                        // `/movie/{id}` is wrong for a series' TMDb id.
                        tmdb_id.filter(|_| is_movie),
                        imdb_id,
                        is_movie,
                    );
                }
                Ok(_) => ui.set_movie_detail_state("empty".into()),
                Err(error) => {
                    log::warn!("streamx detail failed: {error}");
                    ui.set_movie_detail_error(error.into());
                    ui.set_movie_detail_state("error".into());
                }
            }
        });
    });
}

/// Longest side of a decoded logo, in pixels.
const PREVIEW_LOGO_PX: u32 = 128;
const STATION_LOGO_PX: u32 = 96;

/// Cap for one downloaded artwork file.
const MAX_ARTWORK_BYTES: u64 = 8 * 1024 * 1024;

/// One provider in the backdrop fallback chain.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BackdropSource {
    Tmdb(u64),
    Fanarttv(u64),
    Rpdb(String),
    Tvdb(String),
}

impl BackdropSource {
    /// Provider name used in log lines.
    fn name(&self) -> &'static str {
        match self {
            Self::Tmdb(_) => "tmdb",
            Self::Fanarttv(_) => "fanarttv",
            Self::Rpdb(_) => "rpdb",
            Self::Tvdb(_) => "tvdb",
        }
    }
}

/// Build the ordered backdrop source list for one title: TMDb (movie TMDb id)
/// -> Fanart.tv (movie TMDb id) -> RPDB (IMDb id) -> TVDB (IMDb id). Missing
/// keys and ids are skipped; no usable source gives an empty list. Pure so the
/// wiring and fallback order are unit-tested without network access.
fn backdrop_sources(
    cfg: &config::RuntimeConfig,
    tmdb_id: Option<u64>,
    imdb_id: &str,
    is_movie: bool,
) -> Vec<BackdropSource> {
    let mut sources = Vec::new();
    if let Some(id) = tmdb_id {
        if cfg.tmdb_key.is_some() {
            sources.push(BackdropSource::Tmdb(id));
        }
        if is_movie && cfg.fanarttv_key.is_some() {
            sources.push(BackdropSource::Fanarttv(id));
        }
    }
    if !imdb_id.is_empty() {
        if cfg.rpdb_key.is_some() {
            sources.push(BackdropSource::Rpdb(imdb_id.to_string()));
        }
        if cfg.tvdb_key.is_some() {
            sources.push(BackdropSource::Tvdb(imdb_id.to_string()));
        }
    }
    sources
}

/// Enrich the shown detail with a backdrop, trying TMDb, then Fanart.tv, then
/// RPDB, then TVDB until one returns artwork that downloads and decodes. A
/// provider that is unconfigured, errors, or has no backdrop falls through to
/// the next one. Failures are logged only: artwork never changes the screen's
/// state. `is_movie` picks the Fanart.tv endpoint (movies use a TMDb id; TV
/// shows would need a TVDB id we don't have here).
fn begin_backdrop_fetch(
    weak: slint::Weak<AppWindow>,
    cfg: Arc<config::RuntimeConfig>,
    generation: Arc<AtomicU64>,
    request: u64,
    tmdb_id: Option<u64>,
    imdb_id: String,
    is_movie: bool,
) {
    std::thread::spawn(move || {
        // Keys typed or paired while the app runs apply without a restart.
        let mut cfg = (*cfg).clone();
        config::apply_credentials(&mut cfg);
        let sources = backdrop_sources(&cfg, tmdb_id, &imdb_id, is_movie);
        let mut artwork: Option<(&'static str, Vec<u8>)> = None;
        for source in sources {
            let name = source.name();
            let result = match source {
                BackdropSource::Tmdb(id) => tmdb::movie_artwork(&cfg, id).map(|art| art.backdrop),
                BackdropSource::Fanarttv(id) => {
                    fanarttv::movie_artwork(&cfg, id).map(|art| art.backdrop)
                }
                BackdropSource::Rpdb(id) => rpdb::movie_artwork(&cfg, &id).map(|art| art.backdrop),
                BackdropSource::Tvdb(id) => tvdb::artwork_for_imdb(&cfg, &id),
            };
            match result {
                Ok(url) if url.is_empty() => {
                    log::info!("detail: backdrop {name} returned none");
                }
                Ok(url) => match fetch_artwork(&url) {
                    Ok(bytes) => {
                        artwork = Some((name, bytes));
                        break;
                    }
                    Err(error) => log::warn!("detail: backdrop from {name} failed: {error}"),
                },
                Err(error) => log::warn!("detail: backdrop from {name} failed: {error}"),
            }
        }
        let Some((source, bytes)) = artwork else {
            log::info!("detail: backdrop from none");
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != request {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            // `slint::Image` is not `Send`, so it is decoded here.
            match slint::Image::load_from_data(&bytes, None) {
                Ok(image) => {
                    let mut info = ui.get_movie_detail_info();
                    info.backdrop = image;
                    ui.set_movie_detail_info(info);
                    log::info!("detail: backdrop from {source}");
                }
                Err(_) => log::warn!("detail: backdrop from none ({source}: undecodable)"),
            }
        });
    });
}

/// Download one artwork file, bounded.
fn fetch_artwork(url: &str) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    if !config::is_allowed_artwork_url(url) {
        return Err("artwork URL is not HTTPS".into());
    }
    let response = home::client()?
        .get(url)
        .send()
        .and_then(|response| response.error_for_status())
        // Artwork URLs can carry API keys (RPDB) or signed tokens; never log them.
        .map_err(|error| format!("artwork request failed: {}", error.without_url()))?;
    let mut bytes = Vec::new();
    response
        .take(MAX_ARTWORK_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("artwork read failed: {error}"))?;
    if bytes.len() as u64 > MAX_ARTWORK_BYTES {
        return Err("artwork too large".into());
    }
    Ok(bytes)
}

/// The selectable theme cards shown by the Settings screen.
fn theme_options() -> Vec<ThemeOption> {
    theme::ThemeId::ALL
        .into_iter()
        .map(|id| ThemeOption {
            id: id.as_str().into(),
            label: i18n::t(id.label()).into(),
            description: i18n::t(match id {
                theme::ThemeId::Cinematic => "Soft glow, smoked glass and orange accents",
                theme::ThemeId::Oled => "True black backdrops for OLED panels",
                theme::ThemeId::HighContrast => "Opaque surfaces, brighter text, bolder focus",
                theme::ThemeId::AutoSmart => "Wallpaper-adaptive premium palette with frosted glass",
            })
            .into(),
        })
        .collect()
}

/// Sports day chips: today, tomorrow and the next two local days.
fn sports_days_model(now: i64, utc_offset: i64) -> Vec<SportsDay> {
    const WEEKDAYS: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let today = (now + utc_offset).div_euclid(86_400);
    (0..4)
        .map(|offset| {
            let days = today + offset;
            let iso = home::date_iso(now, utc_offset + offset * 86_400);
            let mut parts = iso.split('-');
            let _year = parts.next().unwrap_or("1970");
            let month: usize = parts.next().and_then(|m| m.parse().ok()).unwrap_or(1);
            let day: i64 = parts.next().and_then(|d| d.parse().ok()).unwrap_or(1);
            let weekday = WEEKDAYS[(days + 4).rem_euclid(7) as usize];
            let label = match offset {
                0 => i18n::t("Today"),
                1 => i18n::t("Tomorrow"),
                _ => i18n::t(weekday),
            };
            SportsDay {
                label: label.into(),
                date: format!("{day} {}", i18n::t(MONTHS[month.saturating_sub(1).min(11)])).into(),
                iso: iso.into(),
            }
        })
        .collect()
}

/// `h:mm:ss` / `m:ss` for a millisecond duration.
fn duration_text(ms: u64) -> String {
    let total = ms / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else if minutes > 0 {
        format!("{minutes}:{seconds:02}")
    } else {
        format!("{seconds}s")
    }
}

/// Compact file size for a subtitle row ("86 KB", "1.2 MB").
fn size_text(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// Human label for a TheSportsDB `strStatus` code (documented at
/// thesportsdb.com/docs_api_data). "NS"/"TBD" hide because the kickoff time
/// is already shown; unknown codes pass through so no data is lost.
fn status_label(code: &str) -> String {
    let code = code.trim().to_ascii_uppercase();
    match code.as_str() {
        "" | "NS" | "TBD" | "NOT STARTED" => String::new(),
        "FT" | "AET" | "AOT" | "AP" | "PEN" | "AWD" | "AW" | "WO" | "FINISHED" | "FINAL" => {
            i18n::t("Final")
        }
        "1H" | "HT" | "2H" | "ET" | "BT" | "P" | "PT" | "OT" | "SO" | "Q1" | "Q2" | "Q3" | "Q4"
        | "P1" | "P2" | "P3" | "IN1" | "IN2" | "IN3" | "IN4" | "IN5" | "IN6" | "IN7" | "IN8"
        | "IN9" | "S1" | "S2" | "S3" | "S4" | "S5" => i18n::t("Live"),
        "PST" | "POST" | "POSTPONED" => i18n::t("Postponed"),
        "CANC" | "CANCELLED" | "CANCELED" => i18n::t("Cancelled"),
        "ABD" | "ABANDONED" => i18n::t("Abandoned"),
        "SUSP" | "SUSPENDED" | "INT" | "INTR" | "INTERRUPTED" => i18n::t("Suspended"),
        other => other.to_string(),
    }
}

/// Wall-clock start time for a UTC TheSportsDB timestamp ("2026-12-23T15:00:00"
/// or "2026-12-23 15:00:00"), converted to local time and formatted per the
/// 12/24-hour choice ("15:00" / "3:00 PM"); anything else passes through
/// trimmed.
fn time_label(start: &str, utc_offset: i64, h24: bool) -> String {
    let trimmed = start.trim();
    let Some(pos) = trimmed.find(['T', ' ']) else {
        return trimmed.to_string();
    };
    let (date_part, time_part) = (&trimmed[..pos], &trimmed[pos + 1..]);
    let mut date = date_part.split('-');
    let (Some(year), Some(month), Some(day)) = (date.next(), date.next(), date.next()) else {
        return trimmed.to_string();
    };
    let (Ok(year), Ok(month), Ok(day)) = (
        year.parse::<i64>(),
        month.parse::<i64>(),
        day.parse::<i64>(),
    ) else {
        return trimmed.to_string();
    };
    let mut clock = time_part.split(':');
    let (Some(hour), Some(minute)) = (clock.next(), clock.next()) else {
        return trimmed.to_string();
    };
    let (Ok(hour), Ok(minute)) = (hour.parse::<i64>(), minute.parse::<i64>()) else {
        return trimmed.to_string();
    };
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
    {
        return trimmed.to_string();
    }
    let utc = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60;
    let local = (utc + utc_offset).rem_euclid(86_400);
    let hhmm = format!("{:02}:{:02}", local / 3600, (local / 60) % 60);
    home::hhmm_text(&hhmm, h24)
}

/// Day count since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Short weekday for an ISO date ("2026-12-25" -> "Fri").
fn weekday_short_from_iso(iso: &str) -> &'static str {
    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let mut parts = iso.split('-');
    let y: i64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1970);
    let m: i64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
    let d: i64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
    let days = days_from_civil(y, m, d);
    WEEKDAYS[(days + 4).rem_euclid(7) as usize]
}

/// Podcasts (iTunes Search) type-ahead: an empty query is the prompt, one
/// character means "keep typing", a longer query debounces and fetches.
fn begin_podcasts_fetch(
    ui: &AppWindow,
    base: &str,
    generation: &Arc<AtomicU64>,
    query: String,
    delay: Duration,
) {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    let trimmed = query.trim().to_string();
    let empty_cards = || ModelRc::new(VecModel::from(Vec::<ResultCard>::new()));
    if trimmed.is_empty() {
        ui.set_podcasts_results(empty_cards());
        ui.set_podcasts_state("prompt".into());
        ui.set_podcasts_error("".into());
        return;
    }
    if trimmed.chars().count() == 1 {
        ui.set_podcasts_results(empty_cards());
        ui.set_podcasts_state("short".into());
        ui.set_podcasts_error("".into());
        return;
    }
    ui.set_podcasts_state("loading".into());
    ui.set_podcasts_error("".into());
    let weak = ui.as_weak();
    let base = base.to_string();
    let generation = Arc::clone(generation);
    std::thread::spawn(move || {
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        if generation.load(Ordering::SeqCst) != id {
            return;
        }
        let podcasts = podcasts::Podcasts::new(&base);
        let result = podcasts.search(&trimmed, config::PODCAST_SEARCH_LIMIT);
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(items) if items.is_empty() => ui.set_podcasts_state("empty".into()),
                Ok(items) => {
                    let cards: Vec<ResultCard> = items
                        .into_iter()
                        .filter_map(|show| {
                            if show.title.is_empty() {
                                return None;
                            }
                            let mut facts: Vec<String> = Vec::new();
                            if !show.publisher.is_empty() {
                                facts.push(show.publisher);
                            }
                            if !show.genre.is_empty() {
                                facts.push(show.genre);
                            }
                            Some(ResultCard {
                                title: show.title.into(),
                                subtitle: facts.join(" · ").into(),
                                key: show.id.to_string().into(),
                                tag: "".into(),
                                ..Default::default()
                            })
                        })
                        .collect();
                    if cards.is_empty() {
                        ui.set_podcasts_state("empty".into());
                    } else {
                        ui.set_podcasts_results(ModelRc::new(VecModel::from(cards)));
                        ui.set_podcasts_state("content".into());
                    }
                }
                Err(error) => {
                    log::warn!("itunes podcast search failed: {error}");
                    ui.set_podcasts_error(error.into());
                    ui.set_podcasts_state("error".into());
                }
            }
        });
    });
}

/// Fetch one podcast's episodes (iTunes lookup, `entity=podcastEpisode`).
fn begin_podcast_detail_fetch(ui: &AppWindow, base: &str, title: String, id: String) {
    ui.set_podcast_detail_title(title.clone().into());
    ui.set_podcast_detail_state("loading".into());
    ui.set_podcast_detail_error("".into());
    let weak = ui.as_weak();
    let base = base.to_string();
    std::thread::spawn(move || {
        let podcasts = podcasts::Podcasts::new(&base);
        let result = match id.parse::<u64>() {
            Ok(collection_id) => podcasts.episodes(collection_id, config::PODCAST_EPISODE_LIMIT),
            Err(_) => Err("invalid podcast id".to_string()),
        };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            // Another show may have been opened while this fetch ran.
            if ui.get_podcast_detail_title().as_str() != title {
                return;
            }
            match result {
                Ok(episodes) if episodes.is_empty() => ui.set_podcast_detail_state("empty".into()),
                Ok(episodes) => {
                    let rows: Vec<PodcastEpisode> = episodes
                        .into_iter()
                        .filter_map(|episode| {
                            if episode.title.is_empty() || episode.audio_url.is_empty() {
                                return None;
                            }
                            let when: String = episode.released.chars().take(10).collect();
                            Some(PodcastEpisode {
                                title: episode.title.into(),
                                when: when.into(),
                                duration: duration_text(episode.duration_ms).into(),
                                url: episode.audio_url.into(),
                            })
                        })
                        .collect();
                    if rows.is_empty() {
                        ui.set_podcast_detail_state("empty".into());
                    } else {
                        ui.set_podcast_detail_episodes(ModelRc::new(VecModel::from(rows)));
                        ui.set_podcast_detail_state("content".into());
                    }
                }
                Err(error) => {
                    log::warn!("itunes podcast episodes failed: {error}");
                    ui.set_podcast_detail_error(error.into());
                    ui.set_podcast_detail_state("error".into());
                }
            }
        });
    });
}

/// Subtitles (MySubs title search) type-ahead, same prompt/short/debounce
/// shape as podcasts.
fn begin_subtitles_fetch(
    ui: &AppWindow,
    base: &str,
    generation: &Arc<AtomicU64>,
    query: String,
    delay: Duration,
) {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    let trimmed = query.trim().to_string();
    let empty_cards = || ModelRc::new(VecModel::from(Vec::<ResultCard>::new()));
    if trimmed.is_empty() {
        ui.set_subtitles_results(empty_cards());
        ui.set_subtitles_state("prompt".into());
        ui.set_subtitles_error("".into());
        return;
    }
    if trimmed.chars().count() == 1 {
        ui.set_subtitles_results(empty_cards());
        ui.set_subtitles_state("short".into());
        ui.set_subtitles_error("".into());
        return;
    }
    ui.set_subtitles_state("loading".into());
    ui.set_subtitles_error("".into());
    let weak = ui.as_weak();
    let base = base.to_string();
    let generation = Arc::clone(generation);
    std::thread::spawn(move || {
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        if generation.load(Ordering::SeqCst) != id {
            return;
        }
        let source = subtitles::MySubs::new(&base);
        let result = source.search_titles(&trimmed, config::SUBTITLE_SEARCH_LIMIT);
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(items) if items.is_empty() => ui.set_subtitles_state("empty".into()),
                Ok(items) => {
                    let cards: Vec<ResultCard> = items
                        .into_iter()
                        .filter_map(|title| {
                            if title.name.is_empty() || title.slug.is_empty() {
                                return None;
                            }
                            let mut facts: Vec<String> = Vec::new();
                            if let Some(year) = title.year {
                                facts.push(year.to_string());
                            }
                            let kind = match title.kind.as_str() {
                                "movie" => i18n::t("Movie"),
                                "series" => i18n::t("Series"),
                                other if !other.is_empty() => other.to_string(),
                                _ => String::new(),
                            };
                            if !kind.is_empty() {
                                facts.push(kind);
                            }
                            if title.subtitles_count > 0 {
                                facts.push(i18n::t1("{} subtitles", title.subtitles_count));
                            }
                            Some(ResultCard {
                                title: title.name.into(),
                                subtitle: facts.join(" · ").into(),
                                key: title.slug.into(),
                                tag: "".into(),
                                ..Default::default()
                            })
                        })
                        .collect();
                    if cards.is_empty() {
                        ui.set_subtitles_state("empty".into());
                    } else {
                        ui.set_subtitles_results(ModelRc::new(VecModel::from(cards)));
                        ui.set_subtitles_state("content".into());
                    }
                }
                Err(error) => {
                    log::warn!("mysubs search failed: {error}");
                    ui.set_subtitles_error(error.into());
                    ui.set_subtitles_state("error".into());
                }
            }
        });
    });
}

/// The Subtitles screen scratchpad: the open slug/title plus the fetched
/// rows (the UI model carries display strings only).
type SubtitleSelection = Arc<Mutex<(String, String, Vec<subtitles::Subtitle>)>>;

/// Subtitle file saved from the Subtitles screen; the next mpv open attaches
/// it (`sub-add`, on file-loaded so it cannot race the async loadfile).
/// Consumed on attach — mpv only, until the alhazen engine grows a subtitle
/// path.
static PENDING_SUBTITLE: Mutex<Option<String>> = Mutex::new(None);

/// Store (or clear) the pending subtitle path.
pub(crate) fn set_pending_subtitle(path: Option<String>) {
    *PENDING_SUBTITLE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = path;
}

/// Take the pending subtitle path — attaching consumes it.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn take_pending_subtitle() -> Option<String> {
    PENDING_SUBTITLE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
}

/// Peek without consuming (engine-capability checks).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn has_pending_subtitle() -> bool {
    PENDING_SUBTITLE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .is_some()
}

/// Fetch one title's subtitle files from MySubs.
fn begin_subtitle_detail_fetch(
    ui: &AppWindow,
    base: &str,
    selection: &SubtitleSelection,
    slug: String,
    title: String,
) {
    ui.set_subtitle_detail_title(title.clone().into());
    ui.set_subtitle_detail_state("loading".into());
    ui.set_subtitle_detail_error("".into());
    ui.set_subtitle_detail_download_state("idle".into());
    ui.set_subtitle_detail_download_note("".into());
    let weak = ui.as_weak();
    let base = base.to_string();
    let selection = Arc::clone(selection);
    std::thread::spawn(move || {
        let source = subtitles::MySubs::new(&base);
        let result = source.title_subtitles(&slug, config::SUBTITLE_LIST_LIMIT);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.get_subtitle_detail_title().as_str() != title {
                return;
            }
            match result {
                Ok(items) if items.is_empty() => ui.set_subtitle_detail_state("empty".into()),
                Ok(items) => {
                    let rows: Vec<SubtitleRow> = items
                        .iter()
                        .map(|entry| {
                            let format = if entry.format.is_empty() {
                                "SUB".to_string()
                            } else {
                                entry.format.to_uppercase()
                            };
                            let size = size_text(entry.size_bytes);
                            let downloads = if entry.downloads == 1 {
                                i18n::t("1 download")
                            } else {
                                i18n::t1("{} downloads", entry.downloads)
                            };
                            let verified = if entry.verified { " · ✓" } else { "" };
                            let language = if entry.language.is_empty() {
                                entry.language_code.clone()
                            } else {
                                entry.language.clone()
                            };
                            SubtitleRow {
                                language: language.into(),
                                detail: format!("{format} · {size} · {downloads}{verified}").into(),
                            }
                        })
                        .collect();
                    if rows.is_empty() {
                        ui.set_subtitle_detail_state("empty".into());
                    } else {
                        *selection
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                            (slug.clone(), title.clone(), items.clone());
                        ui.set_subtitle_detail_rows(ModelRc::new(VecModel::from(rows)));
                        ui.set_subtitle_detail_state("content".into());
                    }
                }
                Err(error) => {
                    log::warn!("mysubs subtitles failed: {error}");
                    ui.set_subtitle_detail_error(error.into());
                    ui.set_subtitle_detail_state("error".into());
                }
            }
        });
    });
}

/// Fetch one day's fixtures from TheSportsDB off the UI thread; stale day
/// responses are discarded by the generation guard.
fn begin_sports_fetch(
    ui: &AppWindow,
    base: &str,
    generation: &Arc<AtomicU64>,
    loaded: &Arc<Mutex<String>>,
    date: String,
    utc_offset: i64,
    h24: bool,
) {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    *loaded
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = date.clone();
    ui.set_sports_state("loading".into());
    ui.set_sports_error("".into());
    let weak = ui.as_weak();
    let base = base.to_string();
    let generation = Arc::clone(generation);
    std::thread::spawn(move || {
        let provider = sports_api::SportsProvider::SportsDb { base };
        let result = provider.search_events(&date, config::SPORTS_SEARCH_LIMIT);
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(items) if items.is_empty() => {
                    ui.set_sports_events(ModelRc::new(VecModel::from(Vec::<SportsEvent>::new())));
                    ui.set_sports_state("empty".into());
                }
                Ok(items) => {
                    let rows: Vec<SportsEvent> = items
                        .into_iter()
                        .filter_map(|event| {
                            let name = event.name.trim();
                            if name.is_empty() {
                                return None;
                            }
                            let status = status_label(&event.status);
                            let mut facts: Vec<&str> = Vec::new();
                            for fact in [
                                event.sport.as_str(),
                                event.league.as_str(),
                                event.score.as_str(),
                                status.as_str(),
                            ] {
                                let fact = fact.trim();
                                if !fact.is_empty() {
                                    facts.push(fact);
                                }
                            }
                            Some(SportsEvent {
                                name: name.into(),
                                detail: facts.join(" · ").into(),
                                when: time_label(&event.start_time, utc_offset, h24).into(),
                            })
                        })
                        .collect();
                    if rows.is_empty() {
                        ui.set_sports_state("empty".into());
                    } else {
                        ui.set_sports_events(ModelRc::new(VecModel::from(rows)));
                        ui.set_sports_state("content".into());
                    }
                }
                Err(error) => {
                    log::warn!("sportsdb day failed: {error}");
                    ui.set_sports_error(error.into());
                    ui.set_sports_state("error".into());
                }
            }
        });
    });
}

/// DockIcon glyph id for a `network_status` code: ethernet, wifi, or the
/// crossed-out arcs when offline. Bit 4 (16) marks connected-but-unvalidated
/// — the glyph stays, the `!` badge joins it. Unknown/bridge-less hides.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn network_glyph(status: i32) -> &'static str {
    match status & 15 {
        1 => "network",
        2 => "wifi",
        0 => "wifi-off",
        _ => "",
    }
}

/// DockIcon glyph id for an `audio_output` kind: what the box really plays
/// out of right now.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn audio_glyph(kind: i32) -> &'static str {
    match kind {
        1 => "volume",          // built-in speaker
        2 => "monitor-speaker", // HDMI / ARC / eARC
        3 => "headphones",      // wired
        4 => "bluetooth",       // Bluetooth A2DP
        5 => "headphones",      // USB audio
        _ => "",
    }
}

/// Publish the real device state into the status global — network (with the
/// no-internet badge), Bluetooth, cast and the audio output. Fat and rare:
/// startup, minute boundaries in the overlay timer (same discipline as the
/// UTC-offset refresh), and control-panel opens. Host builds have no bridge:
/// every icon hides instead of guessing.
fn publish_status(ui: &AppWindow) {
    let status = ui.global::<WeatherStatus>();
    #[cfg(target_os = "android")]
    {
        let network = android::network_status();
        status.set_network(network_glyph(network.unwrap_or(-1)).into());
        status.set_network_limited(network.is_some_and(|code| code & 16 != 0));
        status.set_bluetooth(
            match android::bluetooth_status() {
                Some(2) => "connected",
                Some(_) => "on",
                None => "",
            }
            .into(),
        );
        status.set_casting(android::cast_active().unwrap_or(false));
        match android::audio_output() {
            Some((kind, name)) => {
                status.set_audio(audio_glyph(kind).into());
                status.set_audio_name(name.into());
            }
            None => {
                status.set_audio("".into());
                status.set_audio_name("".into());
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        status.set_network("".into());
        status.set_network_limited(false);
        status.set_bluetooth("".into());
        status.set_casting(false);
        status.set_audio("".into());
        status.set_audio_name("".into());
    }
}

/// Publish a forecast into the top-bar status chip (the WeatherStatus global
/// every screen's ClockMark reads).
fn publish_topbar(ui: &AppWindow, forecast: &weather::Forecast, imperial: bool) {
    let status = ui.global::<WeatherStatus>();
    let current = &forecast.current;
    status.set_temp(temp_text(current.temp_c, imperial).into());
    status.set_glyph(weather::glyph(current.code, current.is_day == 1).into());
    status.set_label(i18n::t(weather::describe(current.code)).into());
    status.set_ready(true);
}

/// One top-bar weather fetch on a worker thread: locate + current conditions
/// into the WeatherStatus global. Fat and rare: at startup, then hourly from
/// the overlay timer (10-minute retries until the first success). The locate
/// also refreshes the holiday greeting region with the IP country.
fn begin_topbar_weather(
    ui: &AppWindow,
    ipwho: &str,
    meteo: &str,
    region: &Arc<Mutex<String>>,
    ip_offset: &Arc<Mutex<Option<i64>>>,
) {
    if TOPBAR_WEATHER_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return;
    }
    let weak = ui.as_weak();
    let ipwho = ipwho.to_string();
    let meteo = meteo.to_string();
    let region = Arc::clone(region);
    let ip_offset = Arc::clone(ip_offset);
    std::thread::spawn(move || {
        let result = (|| -> Result<(weather::Forecast, bool), String> {
            let location = locate::Locate::new(&ipwho).current()?;
            if !location.success
                || !location.latitude.is_finite()
                || !location.longitude.is_finite()
            {
                return Err("Couldn’t find your location".to_string());
            }
            remember_location(&location, &region, &ip_offset);
            let imperial = weather::uses_imperial(&effective_region(&location, &region));
            let forecast =
                weather::Weather::new(&meteo).forecast(location.latitude, location.longitude)?;
            Ok((forecast, imperial))
        })();
        let ok = result.is_ok();
        let _ = slint::invoke_from_event_loop(move || {
            TOPBAR_WEATHER_IN_FLIGHT.store(false, Ordering::SeqCst);
            if ok {
                TOPBAR_WEATHER_OK.store(true, Ordering::SeqCst);
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok((forecast, imperial)) => {
                    let temp = forecast.current.temp_c;
                    log::info!(
                        "topbar weather: {:.0}°C code {} {}",
                        temp,
                        forecast.current.code,
                        if imperial { "imperial" } else { "metric" }
                    );
                    publish_topbar(&ui, &forecast, imperial);
                }
                Err(error) => log::warn!("topbar weather failed: {error}"),
            }
        });
    });
}

fn begin_weather_fetch(
    ui: &AppWindow,
    ipwho: &str,
    meteo: &str,
    generation: &Arc<AtomicU64>,
    holiday_region: &Arc<Mutex<String>>,
    ip_offset: &Arc<Mutex<Option<i64>>>,
) {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_weather_state("loading".into());
    ui.set_weather_error("".into());
    let weak = ui.as_weak();
    let ipwho = ipwho.to_string();
    let meteo = meteo.to_string();
    let generation = Arc::clone(generation);
    let holiday_region = Arc::clone(holiday_region);
    let ip_offset = Arc::clone(ip_offset);
    std::thread::spawn(move || {
        let result = (|| -> Result<(String, String, weather::Forecast, bool), String> {
            let location = locate::Locate::new(&ipwho).current()?;
            if !location.success
                || !location.latitude.is_finite()
                || !location.longitude.is_finite()
            {
                return Err(if location.message.is_empty() {
                    "Couldn’t find your location".to_string()
                } else {
                    location.message
                });
            }
            remember_location(&location, &holiday_region, &ip_offset);
            let imperial = weather::uses_imperial(&effective_region(&location, &holiday_region));
            let forecast =
                weather::Weather::new(&meteo).forecast(location.latitude, location.longitude)?;
            let city = if !location.city.trim().is_empty() {
                location.city.trim().to_string()
            } else if !location.region.trim().is_empty() {
                location.region.trim().to_string()
            } else {
                location.country.trim().to_string()
            };
            let mut place = String::new();
            if !location.region.trim().is_empty() && location.region.trim() != city {
                place.push_str(location.region.trim());
            }
            if !location.country.trim().is_empty() && location.country.trim() != city {
                if !place.is_empty() {
                    place.push_str(", ");
                }
                place.push_str(location.country.trim());
            }
            Ok((city, place, forecast, imperial))
        })();
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok((city, region, forecast, imperial)) => {
                    let daily = &forecast.daily;
                    let days = daily
                        .time
                        .len()
                        .min(daily.code.len())
                        .min(daily.max_c.len())
                        .min(daily.min_c.len())
                        .min(5);
                    if days == 0 {
                        ui.set_weather_forecast(ModelRc::new(VecModel::from(
                            Vec::<WeatherDay>::new(),
                        )));
                        ui.set_weather_state("empty".into());
                        return;
                    }
                    let rows: Vec<WeatherDay> = (0..days)
                        .map(|i| {
                            let label = match i {
                                0 => i18n::t("Today"),
                                1 => i18n::t("Tomorrow"),
                                _ => i18n::t(weekday_short_from_iso(&daily.time[i])),
                            };
                            let high = weather::temp_value(daily.max_c[i], imperial);
                            let low = weather::temp_value(daily.min_c[i], imperial);
                            WeatherDay {
                                label: label.into(),
                                condition: i18n::t(weather::describe(daily.code[i])).into(),
                                high: format!("{high:.0}°").into(),
                                low: i18n::t1("Low {}°", format_args!("{low:.0}")).into(),
                            }
                        })
                        .collect();
                    let current = &forecast.current;
                    ui.set_weather_city(city.into());
                    ui.set_weather_region(region.into());
                    ui.set_weather_temp(temp_text(current.temp_c, imperial).into());
                    ui.set_weather_condition(i18n::t(weather::describe(current.code)).into());
                    let feels =
                        format_args!("{:.0}", weather::temp_value(current.feels_c, imperial));
                    ui.set_weather_feels(i18n::t1("Feels like {}°", feels).into());
                    ui.set_weather_humidity(i18n::t1("Humidity {}%", current.humidity).into());
                    let wind =
                        format_args!("{:.0}", weather::wind_value(current.wind_kmh, imperial));
                    let wind_line = if imperial {
                        i18n::t1("Wind {} mph", wind)
                    } else {
                        i18n::t1("Wind {} km/h", wind)
                    };
                    ui.set_weather_wind(wind_line.into());
                    ui.set_weather_forecast(ModelRc::new(VecModel::from(rows)));
                    ui.set_weather_state("content".into());
                    // Keep the top-bar chip in sync with the screen fetch.
                    publish_topbar(&ui, &forecast, imperial);
                }
                Err(error) => {
                    log::warn!("weather fetch failed: {error}");
                    ui.set_weather_error(i18n::t(&error).into());
                    ui.set_weather_state("error".into());
                }
            }
        });
    });
}

/// Open a stream in the player (Android only; libmpv lives there).
fn open_player_stream(ui: &AppWindow, title: &str, url: &str) {
    // Remembered so the player error card can offer OK · Retry: it re-opens
    // exactly this stream, whatever entry point started it.
    if let Ok(mut last) = LAST_STREAM.lock() {
        *last = Some((title.to_string(), url.to_string()));
    }
    // Ad-free playback contract: `url` is handed to the player exactly as
    // received — no ad redirect, no ad-insertion stitching, no ad server
    // proxy. The player (libmpv or the alhazen spike) decodes the stream
    // bytes as-is, with no mid-roll/pre-roll. Podcast `previewUrl`s, IPTV
    // stream URLs, and debrid direct links all flow through this same
    // unmodified path.
    #[cfg(target_os = "android")]
    player::open(ui, title, url);
    #[cfg(not(target_os = "android"))]
    {
        let _ = (ui, title, url);
        log::warn!("the player needs Android (libmpv)");
    }
}

/// The stream the player last tried, for the error card's retry.
static LAST_STREAM: Mutex<Option<(String, String)>> = Mutex::new(None);

// Top-bar weather: one fetch in flight at a time, and whether the chip has
// ever been fed (drives the retry cadence in the overlay timer).
static TOPBAR_WEATHER_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static TOPBAR_WEATHER_OK: AtomicBool = AtomicBool::new(false);

/// Search radio stations for `query` right away (first visit and Retry).
fn radio_search(ui: &AppWindow, base: &str, generation: &Arc<AtomicU64>, query: String) {
    ui.set_radio_query(query.clone().into());
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_radio_state("loading".into());
    ui.set_radio_error("".into());
    spawn_radio_fetch(
        ui.as_weak(),
        base.to_string(),
        query,
        Arc::clone(generation),
        id,
        Duration::ZERO,
    );
}

/// Fetch radio stations off the UI thread for a generation. Debounces typing,
/// discards stale results, and lands exactly one of the four states.
fn spawn_radio_fetch(
    weak: slint::Weak<AppWindow>,
    base: String,
    query: String,
    generation: Arc<AtomicU64>,
    id: u64,
    delay: Duration,
) {
    // The API rejects queries shorter than two characters; one keystroke is
    // not an error, it just means "keep typing".
    if query.chars().count() == 1 {
        if let Some(ui) = weak.upgrade() {
            ui.set_radio_state("short".into());
        }
        return;
    }
    std::thread::spawn(move || {
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        if generation.load(Ordering::SeqCst) != id {
            return;
        }
        let source = radio::RadioSource::OnlineRadios { base };
        let filter = if query.is_empty() {
            None
        } else {
            Some(query.as_str())
        };
        let result = source.stations(filter, config::RADIO_SEARCH_LIMIT);
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(items) if items.is_empty() => ui.set_radio_state("empty".into()),
                Ok(items) => {
                    let logo_urls: Vec<String> =
                        items.iter().map(|station| station.logo.clone()).collect();
                    let entries: Vec<ResultCard> = items
                        .into_iter()
                        .map(|station| {
                            let subtitle = if station.genre.is_empty() {
                                station.country
                            } else {
                                station.genre
                            };
                            ResultCard {
                                initial: monogram(&station.name).into(),
                                title: station.name.into(),
                                subtitle: subtitle.into(),
                                key: station.stream_url.into(),
                                tag: "".into(),
                                ..Default::default()
                            }
                        })
                        .collect();
                    ui.set_radio_results(ModelRc::new(VecModel::from(entries)));
                    ui.set_radio_state("content".into());
                    load_station_logos(&ui, &logo_urls, &generation, id);
                }
                Err(error) => {
                    log::warn!("online radios search failed: {error}");
                    ui.set_radio_error(error.into());
                    ui.set_radio_state("error".into());
                }
            }
        });
    });
}

/// Fill in the station badges as their logos arrive. The loader takes the
/// newest request first, so stations are queued back to front.
fn load_station_logos(ui: &AppWindow, urls: &[String], generation: &Arc<AtomicU64>, id: u64) {
    for (index, url) in urls.iter().enumerate().rev() {
        let generation = Arc::clone(generation);
        logos::get(ui.as_weak(), url, STATION_LOGO_PX, move |ui, image| {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(image) = image else {
                return;
            };
            let results = ui.get_radio_results();
            if let Some(mut card) = results.row_data(index) {
                card.logo = image;
                card.has_logo = true;
                results.set_row_data(index, card);
            }
        });
    }
}

/// Live TV state shared between the UI callbacks and the playlist load.
struct LiveData {
    prefs: live::LivePrefs,
    /// The full playlist, in playlist order.
    channels: Vec<live::Channel>,
    /// Index into `prefs.filters(&channels)`. 0 is always `All`.
    filter_index: usize,
    /// Stream URL -> `catchup-source` template, for channels that have one.
    catchup: HashMap<String, String>,
    /// Stream URL -> `tvg-logo` URL, for channels that have one.
    logos: HashMap<String, String>,
}
type SharedLive = Arc<Mutex<LiveData>>;

fn publish_search_history(ui: &AppWindow, search: &prefs::SearchPrefs) {
    let rows: Vec<slint::SharedString> = search
        .recent
        .iter()
        .map(|query| query.as_str().into())
        .collect();
    ui.set_search_history(ModelRc::new(VecModel::from(rows)));
}

/// Channel search over `(name, group)`: case-insensitive substring first. Only
/// when that finds nothing for 3+ characters, fuzzy match on the name. Returns
/// `(index, is_fuzzy)`.
fn search_matches(channels: &[(&str, &str)], query: &str) -> Vec<(usize, bool)> {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let exact: Vec<(usize, bool)> = channels
        .iter()
        .enumerate()
        .filter(|(_, (name, group))| {
            name.to_lowercase().contains(&needle) || group.to_lowercase().contains(&needle)
        })
        .map(|(index, _)| (index, false))
        .collect();
    if !exact.is_empty() || query.chars().count() < 3 {
        return exact;
    }
    channels
        .iter()
        .enumerate()
        .filter(|(_, (name, _))| hightv_core::text::fuzzy_query_matches(name, query))
        .map(|(index, _)| (index, true))
        .collect()
}

/// Filter the loaded channels by `query` and publish the result cards so the
/// search shell can render them. Used both on every keystroke and on the
/// initial mount (`request`), so a pre-populated query shows matches instead
/// of staying stuck in the loading/prompt state.
fn publish_search_matches(ui: &AppWindow, query: &str) {
    let channels: Vec<ChannelInfo> = ui.get_channels().iter().collect();
    let names: Vec<(&str, &str)> = channels
        .iter()
        .map(|channel| (channel.name.as_str(), channel.group.as_str()))
        .collect();
    let matches: Vec<ResultCard> = search_matches(&names, query)
        .into_iter()
        .map(|(index, similar)| {
            let channel = &channels[index];
            let subtitle = if similar {
                i18n::t1("{} · similar", &channel.group).into()
            } else {
                channel.group.clone()
            };
            ResultCard {
                title: channel.name.clone(),
                subtitle,
                key: channel.url.clone(),
                tag: "".into(),
                ..Default::default()
            }
        })
        .collect();
    ui.set_search_results(ModelRc::new(VecModel::from(matches)));
}

/// Playlist source: launch extra, else the last one that loaded, else the
/// default. An empty or unsafe saved value counts as unset.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn resolve_playlist_url(extra: Option<String>, saved: Option<String>) -> String {
    extra
        .or_else(|| saved.filter(|url| config::is_allowed_fetch_url(url)))
        .unwrap_or_else(|| home::INDEX_URL.to_string())
}

/// Where the channel row comes from: a playlist URL (an `index-url` override
/// or the default index) or a signed-in Xtream Codes account.
#[derive(Clone, PartialEq, Eq)]
enum ChannelSource {
    Playlist(String),
    Xtream(hightv_core::xtream::Credentials),
}
type SharedChannelSource = Arc<Mutex<ChannelSource>>;

/// Newer channel loads supersede whatever is still in flight.
static CHANNEL_GENERATION: AtomicU64 = AtomicU64::new(0);
/// Newer guide loads supersede whatever is still in flight.
static GUIDE_GENERATION: AtomicU64 = AtomicU64::new(0);

/// The runtime config's Xtream credentials as a validated server root,
/// username and password, when all three are present and the URL is safe.
fn xtream_credentials(cfg: &config::RuntimeConfig) -> Option<hightv_core::xtream::Credentials> {
    let server = cfg.xtream_server.as_deref()?.trim();
    let username = cfg.xtream_username.as_deref()?.trim();
    let password = cfg.xtream_password.as_deref()?.trim();
    if server.is_empty() || username.is_empty() || password.is_empty() {
        return None;
    }
    let creds = hightv_core::xtream::Credentials::new(server, username, password);
    if !config::is_allowed_xtream_server(&creds.base) {
        log::warn!("xtream: ignoring unsafe server URL");
        return None;
    }
    Some(creds)
}

/// A pinned playlist URL always wins; otherwise a complete Xtream account
/// owns the channel source; otherwise the playlist URL (saved or default).
fn resolve_channel_source(
    index_url: &str,
    playlist_pinned: bool,
    cfg: &config::RuntimeConfig,
) -> ChannelSource {
    if !playlist_pinned
        && let Some(creds) = xtream_credentials(cfg) {
            return ChannelSource::Xtream(creds);
        }
    ChannelSource::Playlist(index_url.to_string())
}

/// Everything `sync_channels_after_xtream_change` needs to reload the channel
/// row when the Xtream credentials change mid-session.
struct ChannelSync {
    source: SharedChannelSource,
    /// Launch-extra / env snapshot; saved credentials overlay a clone.
    base: Arc<config::RuntimeConfig>,
    playlist_pinned: bool,
    index_url: String,
    limit: usize,
    live: SharedLive,
    guide_pinned: bool,
}

/// Recompute the channel source from the live credentials. A changed source
/// replaces it and reloads the channels; an Xtream source owns the guide
/// link, so a switch away from it clears the guide source it set (unless a
/// launch extra pinned it) and a switch to it drops the saved playlist URL so
/// a later sign-out returns to the default index.
fn sync_channels_after_xtream_change(ui: &AppWindow, sync: &ChannelSync) {
    let mut cfg = (*sync.base).clone();
    config::apply_credentials(&mut cfg);
    let desired = resolve_channel_source(&sync.index_url, sync.playlist_pinned, &cfg);
    let previous = {
        let mut source = sync
            .source
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *source == desired {
            return;
        }
        std::mem::replace(&mut *source, desired.clone())
    };
    if let ChannelSource::Xtream(old) = &previous {
        let old_guide = hightv_core::xtream::guide_url(old);
        if !sync.guide_pinned && ui.get_guide_source().as_str() == old_guide.as_str() {
            ui.set_guide_source("".into());
        }
    }
    if matches!(desired, ChannelSource::Xtream(_))
        && let Err(error) = prefs::save_string("playlist", "") {
            log::warn!("playlist: could not clear saved url: {error}");
        }
    load_channels(ui, &desired, sync.limit, &sync.live, sync.guide_pinned);
}

/// The Slint row for a channel. `favorite` only drives the row's dot.
fn channel_info(channel: &live::Channel, favorite: bool) -> ChannelInfo {
    ChannelInfo {
        name: channel.name.clone().into(),
        group: channel.group.clone().into(),
        url: channel.url.clone().into(),
        id: channel.id.clone().into(),
        shift: channel.shift.clone().into(),
        favorite,
        initial: monogram(&channel.name).into(),
        // Logos arrive asynchronously (prefetch below); until then the
        // monogram shows.
        icon: Default::default(),
        has_icon: false,
    }
}

/// First character of a name, upper-cased: the stand-in for missing artwork.
fn monogram(name: &str) -> String {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default()
}

/// Match a channel the way the UI callbacks identify it: stream URL first
/// (stable across screens), display name as the fallback.
fn find_channel<'a>(
    channels: &'a [live::Channel],
    name: &str,
    url: &str,
) -> Option<&'a live::Channel> {
    channels
        .iter()
        .find(|channel| channel.url == url)
        .or_else(|| channels.iter().find(|channel| channel.name == name))
}

/// Recompute the visible channel list for the active filter and publish the
/// filter chips, their selection and the rows to the UI. The caller holds the
/// `LiveData` lock.
fn publish_live(ui: &AppWindow, data: &LiveData) {
    let filters = data.prefs.filters(&data.channels);
    let index = data.filter_index.min(filters.len().saturating_sub(1));
    let active = &filters[index];
    let labels: Vec<slint::SharedString> = filters
        .iter()
        .map(|filter| match filter {
            // A group name is playlist data.
            live::Filter::Group(group) => group.into(),
            fixed => i18n::t(fixed.label()).into(),
        })
        .collect();
    let rows: Vec<ChannelInfo> = data
        .prefs
        .visible(&data.channels, active)
        .into_iter()
        .map(|position| {
            let channel = &data.channels[position];
            channel_info(channel, data.prefs.is_favorite(&channel.key()))
        })
        .collect();
    ui.set_live_filters(ModelRc::new(VecModel::from(labels)));
    ui.set_live_filter_index(index as i32);
    ui.set_live_channels(ModelRc::new(VecModel::from(rows)));
}

/// Fetch the channel row off the UI thread and land one of the four states.
/// A retry reuses exactly this path, so the error state can never get stuck.
fn load_channels(
    ui: &AppWindow,
    source: &ChannelSource,
    limit: usize,
    live: &SharedLive,
    guide_pinned: bool,
) {
    let id = CHANNEL_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_channel_state("loading".into());
    ui.set_channel_error("".into());
    let weak = ui.as_weak();
    let source = source.clone();
    let data = Arc::clone(live);
    std::thread::spawn(move || {
        let (result, xtream_guide) = match &source {
            ChannelSource::Playlist(url) => (home::fetch_playlist(url, limit), None),
            ChannelSource::Xtream(creds) => (
                xtream_client::live_playlist(creds, limit),
                Some(hightv_core::xtream::guide_url(creds)),
            ),
        };
        // Parsing the 31k-channel playlist allocates a transient map per entry;
        // the kept 400 channels are small, so hand the freed pages back now
        // instead of carrying ~45 MB of retained native heap while idle.
        perf::purge_heap();
        let _ = slint::invoke_from_event_loop(move || {
            if CHANNEL_GENERATION.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(playlist) if playlist.channels.is_empty() => {
                    ui.set_channel_state("empty".into());
                }
                Ok(playlist) => {
                    // Only a playlist that loaded is remembered, so a bad
                    // override never sticks. The default is stored as unset,
                    // so an app update can still move it. Xtream credentials
                    // own the channels while signed in, so no playlist URL is
                    // saved for them.
                    if let ChannelSource::Playlist(url) = &source {
                        let remember = if url == home::INDEX_URL {
                            ""
                        } else {
                            url.as_str()
                        };
                        if let Err(error) = prefs::save_string("playlist", remember) {
                            log::warn!("playlist: could not save url: {error}");
                        }
                    }
                    // The playlist header names its guide; an Xtream account
                    // supplies its own xmltv link. A launch extra already set
                    // guide-source and wins.
                    if !guide_pinned {
                        let guide = match (&source, xtream_guide) {
                            (ChannelSource::Xtream(_), Some(guide)) => guide,
                            _ => playlist.guides.first().cloned().unwrap_or_default(),
                        };
                        if ui.get_guide_source().as_str() != guide {
                            ui.set_guide_source(guide.into());
                        }
                    }
                    // Only absolute templates can be opened on their own;
                    // append-style query suffixes are not supported.
                    let catchup: HashMap<String, String> = playlist
                        .channels
                        .iter()
                        .filter_map(|channel| {
                            let source = channel
                                .catchup_source
                                .as_ref()
                                .filter(|source| source.contains("://"))?;
                            Some((channel.url.clone(), source.clone()))
                        })
                        .collect();
                    let logos: HashMap<String, String> = playlist
                        .channels
                        .iter()
                        .filter(|channel| !channel.logo.is_empty())
                        .map(|channel| (channel.url.clone(), channel.logo.clone()))
                        .collect();
                    let channels: Vec<live::Channel> = playlist
                        .channels
                        .into_iter()
                        .map(|channel| live::Channel {
                            name: channel.name,
                            group: channel.group,
                            url: channel.url,
                            id: channel.id,
                            shift: channel.shift,
                        })
                        .collect();
                    let mut store = data.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    store.channels = channels;
                    store.catchup = catchup;
                    store.logos = logos;
                    store.filter_index = 0;
                    // The home rail and Search use the full list; the Live
                    // screen uses the filtered list Rust publishes below.
                    let entries: Vec<ChannelInfo> = store
                        .channels
                        .iter()
                        .map(|channel| {
                            channel_info(channel, store.prefs.is_favorite(&channel.key()))
                        })
                        .collect();
                    // Logo prefetch: the rail's first channels get their
                    // playlist logos through the shared pipeline, keyed by
                    // stream URL. Deliveries re-read the current model rows
                    // from the window (Send-safe) and guard on the stream
                    // URL, so a republish between request and delivery can
                    // never misplace a logo.
                    ui.set_channels(ModelRc::new(VecModel::from(entries)));
                    let logo_urls: Vec<Option<String>> = store
                        .channels
                        .iter()
                        .take(24)
                        .map(|channel| store.logos.get(channel.url.as_str()).cloned())
                        .collect();
                    let weak = ui.as_weak();
                    for (index, logo_url) in logo_urls.into_iter().enumerate() {
                        let Some(logo_url) = logo_url else {
                            continue;
                        };
                        let stream_url = store.channels[index].url.clone();
                        logos::get(weak.clone(), &logo_url, 128, move |ui, image| {
                            let Some(logo) = image else {
                                return;
                            };
                            let mut rows: Vec<ChannelInfo> = ui.get_channels().iter().collect();
                            let Some(item) = rows.get_mut(index) else {
                                return;
                            };
                            if item.url != stream_url {
                                return;
                            }
                            item.icon = logo;
                            item.has_icon = true;
                            ui.set_channels(ModelRc::new(VecModel::from(rows)));
                        });
                    }
                    publish_live(&ui, &store);
                    ui.set_channel_state("content".into());
                }
                Err(error) => {
                    let scrubbed = xtream_client::scrub_urls(&error);
                    let message = if scrubbed.is_empty() {
                        i18n::t("Couldn’t load the channels")
                    } else {
                        scrubbed
                    };
                    log::warn!("channel fetch failed: {message}");
                    ui.set_channel_error(message.into());
                    ui.set_channel_state("error".into());
                }
            }
        });
    });
}

/// What the Guide screen last loaded: the source it came from, the window it
/// was laid out around, and the blocks (so focus can be kept in view).
struct GuideCache {
    source: String,
    window_start: i64,
    minute: i64,
    /// Clock format and UTC offset the blocks were labelled with, so a change
    /// to either re-labels in place without a reload.
    h24: bool,
    utc_offset: i64,
    blocks: Vec<guide::Block>,
    /// Read for each channel's catch-up support.
    live: SharedLive,
}
type SharedGuide = Arc<Mutex<GuideCache>>;

/// The Slint programme rows for a laid-out guide.
fn guide_programs(blocks: &[guide::Block]) -> Vec<GuideProgram> {
    blocks
        .iter()
        .map(|block| GuideProgram {
            row: block.row as i32,
            position: block.position as i32,
            x: block.x,
            width: block.width,
            title: block.title.as_str().into(),
            time_label: block.time_label.as_str().into(),
            live: block.live,
            progress: block.progress,
        })
        .collect()
}

/// Load the guide on the Guide screen's first visit, or when its source or
/// time window changed. A load already in flight or current data is left
/// alone.
fn ensure_guide_loaded(
    ui: &AppWindow,
    shared: &SharedGuide,
    utc_offset: i64,
    xml_cap: u64,
    h24: bool,
) {
    let source = ui.get_guide_source().to_string();
    if ui.get_guide_state().as_str() == "loading" {
        // Only a load for this same source is left alone; a changed source
        // (sign-in, sign-out, playlist reload) starts a fresh load.
        let cache = shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if cache.source == source {
            return;
        }
    }
    let window_start = guide::window_start(home::now_seconds());
    let current = {
        let cache = shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        ui.get_guide_state().as_str() == "content"
            && cache.source == source
            && cache.window_start == window_start
    };
    if !current {
        load_guide(ui, shared, utc_offset, xml_cap, h24);
    }
}

/// Fetch and parse the guide off the UI thread, then land exactly one of the
/// four states. The source is the playlist header's guide link (or a launch
/// extra). A retry reuses exactly this path.
fn load_guide(ui: &AppWindow, shared: &SharedGuide, utc_offset: i64, xml_cap: u64, h24: bool) {
    let source = ui.get_guide_source().to_string();
    if source.is_empty() {
        ui.set_guide_state("empty".into());
        ui.set_guide_hint(
            i18n::t("Add a guide link to your playlist (x-tvg-url) to see what’s on").into(),
        );
        return;
    }
    let channels: Vec<guide::ChannelEntry> = ui
        .get_channels()
        .iter()
        .map(|channel| guide::ChannelEntry {
            name: channel.name.to_string(),
            url: channel.url.to_string(),
            id: channel.id.to_string(),
            shift: guide::shift_seconds(channel.shift.as_str()),
        })
        .collect();
    if channels.is_empty() {
        ui.set_guide_state("empty".into());
        ui.set_guide_hint(
            i18n::t("Channels are still loading · open the Guide again in a moment").into(),
        );
        return;
    }
    let id = GUIDE_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_guide_state("loading".into());
    ui.set_guide_error("".into());
    ui.set_guide_hint("".into());
    // Record the source at load start so a same-source re-entry knows a load
    // is already in flight for it; a changed source supersedes this load.
    shared
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .source = source.clone();
    log::info!("guide: loading {} channels", channels.len());
    let weak = ui.as_weak();
    let shared = Arc::clone(shared);
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let result = home::fetch_guide(&source, xml_cap).map(|xml| {
            log::info!(
                "guide: fetched {} chars in {} ms",
                xml.len(),
                started.elapsed().as_millis()
            );
            guide::build(&channels, &xml, home::now_seconds())
        });
        // The inflated XML string was just dropped on this thread; hand its
        // pages back now so the Guide does not leave ~50 MB resident.
        perf::purge_heap();
        log::info!(
            "guide: result rows={} in {} ms",
            result.as_ref().map(|rows| rows.len()).unwrap_or(0),
            started.elapsed().as_millis()
        );
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if GUIDE_GENERATION.load(Ordering::SeqCst) != id {
                return;
            }
            match result {
                Ok(rows) if rows.is_empty() => {
                    ui.set_guide_state("empty".into());
                    ui.set_guide_hint(
                        i18n::t("No programmes for your channels in this guide").into(),
                    );
                }
                Ok(rows) => {
                    let now = home::now_seconds();
                    let layout = guide::layout(&rows, now, utc_offset, h24);
                    let live = Arc::clone(
                        &shared
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .live,
                    );
                    let mut guide_logos: Vec<(usize, String, String)> = Vec::new();
                    let row_entries: Vec<GuideRow> = {
                        let live = live.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                        layout
                            .rows
                            .iter()
                            .enumerate()
                            .map(|(index, row)| {
                                let source = live.catchup.get(&row.url).map(String::as_str);
                                let logo_url = live.logos.get(&row.url).cloned();
                                if let Some(logo_url) = &logo_url {
                                    guide_logos.push((index, row.url.clone(), logo_url.clone()));
                                }
                                let catchup: Vec<bool> = layout
                                    .blocks
                                    .iter()
                                    .filter(|block| block.row == index)
                                    .map(|block| {
                                        guide::catchup_target(source, block.start, block.stop, now)
                                            .is_some()
                                    })
                                    .collect();
                                GuideRow {
                                    name: row.name.as_str().into(),
                                    url: row.url.as_str().into(),
                                    program_count: row.program_count as i32,
                                    catchup: ModelRc::new(VecModel::from(catchup)),
                                    logo: Default::default(),
                                    has_logo: false,
                                }
                            })
                            .collect()
                    };
                    let program_entries: Vec<GuideProgram> = guide_programs(&layout.blocks);
                    let axis: Vec<slint::SharedString> = layout
                        .axis
                        .iter()
                        .map(|label| label.as_str().into())
                        .collect();
                    ui.set_guide_rows(ModelRc::new(VecModel::from(row_entries)));
                    // Chip logos: playlist artwork through the shared
                    // pipeline, guarded by (index, stream URL) so a later
                    // guide load's rows never take an older load's logos.
                    let weak = ui.as_weak();
                    for (index, stream_url, logo_url) in guide_logos {
                        logos::get(weak.clone(), &logo_url, 128, move |ui, image| {
                            let Some(image) = image else {
                                return;
                            };
                            let mut rows: Vec<GuideRow> = ui.get_guide_rows().iter().collect();
                            let Some(row) = rows.get_mut(index) else {
                                return;
                            };
                            if row.url.as_str() != stream_url {
                                return;
                            }
                            row.logo = image;
                            row.has_logo = true;
                            ui.set_guide_rows(ModelRc::new(VecModel::from(rows)));
                        });
                    }
                    ui.set_guide_programs(ModelRc::new(VecModel::from(program_entries)));
                    ui.set_guide_axis(ModelRc::new(VecModel::from(axis)));
                    ui.set_guide_now_x(layout.now_x);
                    ui.set_guide_subtitle(layout.subtitle.as_str().into());
                    ui.set_guide_column_scroll(0.0);
                    ui.set_guide_state("content".into());
                    let mut cache = shared
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    cache.source = source;
                    cache.window_start = guide::window_start(now);
                    cache.minute = now / 60;
                    cache.h24 = h24;
                    cache.utc_offset = utc_offset;
                    cache.blocks = layout.blocks;
                }
                Err(error) => {
                    let safe = xtream_client::scrub_urls(&error);
                    let message = if safe.is_empty() {
                        i18n::t("Couldn’t load the guide")
                    } else {
                        safe
                    };
                    log::warn!("guide fetch failed: {message}");
                    ui.set_guide_error(message.as_str().into());
                    ui.set_guide_state("error".into());
                }
            }
            // Row/layout scratch is freed; purge again on the UI thread (the
            // timeline models hold their own copies) so idle PSS returns to
            // the pre-guide ~90 MB.
            perf::purge_heap();
        });
    });
}

/// Scroll the timeline just enough to show the focused block.
fn keep_block_in_view(ui: &AppWindow, x: f32, width: f32, viewport: f32) {
    let content = guide::WINDOW_SECONDS as f32 * guide::PX_PER_SECOND;
    let viewport = viewport.max(1.0);
    let mut scroll = ui.get_guide_column_scroll();
    if x < scroll {
        scroll = x;
    } else if x + width > scroll + viewport {
        scroll = x + width - viewport;
    }
    ui.set_guide_column_scroll(scroll.clamp(0.0, (content - viewport).max(0.0)));
}

/// Once a minute, move the now-line and refresh each block's live flag and
/// progress. A window rollover reloads the guide while it is on screen
/// (re-entering also reloads through `ensure_guide_loaded`). A changed clock
/// format (12/24-hour) or UTC offset (DST flip, timezone change) re-labels
/// the blocks and ruler in place — geometry, rows and logos are untouched.
fn refresh_guide_now(
    ui: &AppWindow,
    shared: &SharedGuide,
    utc_offset: i64,
    xml_cap: u64,
    h24: bool,
) {
    if ui.get_guide_state().as_str() != "content" {
        return;
    }
    let now = home::now_seconds();
    let minute = now / 60;
    let grid_start = guide::window_start(now);
    let on_guide = ui.get_screen() == "guide";
    // One lock decides whether this tick has any work at all; the two
    // locks never overlap.
    let reload_cap = {
        let cache = shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if cache.window_start != grid_start && on_guide {
            Some(xml_cap)
        } else if cache.h24 == h24 && cache.utc_offset == utc_offset && cache.minute == minute {
            return;
        } else {
            None
        }
    };
    if let Some(xml_cap) = reload_cap {
        log::info!("guide: window rolled over; reloading");
        load_guide(ui, shared, utc_offset, xml_cap, h24);
        return;
    }
    let (axis, programs, x) = {
        let mut cache = shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.minute = minute;
        guide::tick(&mut cache.blocks, now);
        let relabel = cache.h24 != h24 || cache.utc_offset != utc_offset;
        if relabel {
            cache.h24 = h24;
            cache.utc_offset = utc_offset;
        }
        let window_start = cache.window_start;
        let axis = if relabel {
            Some(guide::relabel(
                &mut cache.blocks,
                window_start,
                utc_offset,
                h24,
            ))
        } else {
            None
        };
        let x = ((now - window_start) as f32 * guide::PX_PER_SECOND)
            .clamp(0.0, guide::WINDOW_SECONDS as f32 * guide::PX_PER_SECOND);
        (axis, guide_programs(&cache.blocks), x)
    };
    if let Some(axis) = axis {
        let axis: Vec<slint::SharedString> =
            axis.iter().map(|label| label.as_str().into()).collect();
        ui.set_guide_axis(ModelRc::new(VecModel::from(axis)));
    }
    ui.set_guide_programs(ModelRc::new(VecModel::from(programs)));
    ui.set_guide_now_x(x);
}

/// Fill the Apps screen from the JNI bridge with exactly one of the four
/// states. The walk runs on a worker thread (a binder query that can take
/// hundreds of ms on app-dense TVs — never on the UI thread); a generation
/// guard drops results superseded by a newer retry. A retry reuses this
/// path. The user's persisted order is applied
/// and the display list cached so a move never re-walks PackageManager.
fn load_apps(
    ui: &AppWindow,
    apps_cache: &Arc<Mutex<Vec<(String, String)>>>,
    settings: &Arc<Mutex<launcher::LauncherSettings>>,
    generation: &Arc<AtomicU64>,
    manager: &app_manager::Manager,
) {
    ui.set_apps_state("loading".into());
    ui.set_apps_error("".into());
    #[cfg(target_os = "android")]
    {
        let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
        let weak = ui.as_weak();
        let apps_cache = Arc::clone(apps_cache);
        let settings = Arc::clone(settings);
        let generation = Arc::clone(generation);
        let manager = manager.clone();
        std::thread::spawn(move || {
            let result = android::launcher_apps();
            let _ = slint::invoke_from_event_loop(move || {
                if generation.load(Ordering::SeqCst) != id {
                    return; // a retry superseded this walk
                }
                if let Some(ui) = weak.upgrade() {
                    land_apps(&ui, &apps_cache, &settings, result);
                    manager.publish(&ui);
                }
            });
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = generation; // no bridge on host; the guard is meaningless
        land_apps(
            ui,
            apps_cache,
            settings,
            Ok(Vec::new()) as Result<Vec<(String, String)>, String>,
        );
        manager.publish(ui);
    }
}

/// Land one apps query: apply the persisted order, cache the display list,
/// publish, and set exactly one of the four states. UI-thread only.
fn land_apps(
    ui: &AppWindow,
    apps_cache: &Arc<Mutex<Vec<(String, String)>>>,
    settings: &Arc<Mutex<launcher::LauncherSettings>>,
    result: Result<Vec<(String, String)>, String>,
) {
    match result {
        Ok(apps) if apps.is_empty() => {
            apps_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clear();
            ui.set_apps(ModelRc::new(VecModel::from(Vec::<AppInfo>::new())));
            ui.set_apps_all_hidden(false);
            ui.set_apps_state("empty".into());
        }
        Ok(apps) => {
            let ordered = {
                let settings = settings
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                settings.apply_order(apps)
            };
            *apps_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = ordered.clone();
            publish_apps(
                ui,
                &ordered,
                &settings
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()),
            );
        }
        Err(error) => {
            log::warn!("app query failed: {error}");
            ui.set_apps_error(error.into());
            ui.set_apps_state("error".into());
        }
    }
}

/// Publish the Apps grid from the installed (package, label) list: hidden apps,
/// names, icons and folders applied, then the launcher icons filled in as their
/// fetches complete. The dock (destinations + the first apps in grid order) is
/// republished here too. An empty list leaves the state alone (still loading,
/// or nothing installed).
fn publish_apps(ui: &AppWindow, apps: &[(String, String)], settings: &launcher::LauncherSettings) {
    // The dock and Library hub always show their destinations, even before
    // any app query ran.
    let mut dock: Vec<DockItem> = dock_entries()
        .into_iter()
        .map(|(label, screen)| DockItem {
            label: i18n::t(label).into(),
            screen: screen.into(),
            ..Default::default()
        })
        .collect();
    ui.set_library_items(ModelRc::new(VecModel::from(
        library_entries()
            .into_iter()
            .map(|(label, screen)| LibraryItem {
                label: i18n::t(label).into(),
                screen: screen.into(),
            })
            .collect::<Vec<_>>(),
    )));
    if apps.is_empty() {
        ui.set_dock_items(ModelRc::new(VecModel::from(dock)));
        return;
    }
    // (tile, member) slot of every app, with what its icon comes from.
    let mut icons = Vec::new();
    let entries: Vec<AppInfo> = settings
        .grid(apps)
        .into_iter()
        .enumerate()
        .map(|(index, tile)| match tile {
            launcher::GridTile::App(app) => {
                let entry = AppInfo {
                    package: app.package.as_str().into(),
                    label: app.label.as_str().into(),
                    ..Default::default()
                };
                icons.push((index, None, app));
                entry
            }
            launcher::GridTile::Folder { name, members } => {
                let rows: Vec<FolderApp> = members
                    .iter()
                    .map(|app| FolderApp {
                        package: app.package.as_str().into(),
                        label: app.label.as_str().into(),
                        ..Default::default()
                    })
                    .collect();
                for (member, app) in members.into_iter().enumerate() {
                    icons.push((index, Some(member), app));
                }
                AppInfo {
                    label: name.into(),
                    is_folder: true,
                    members: ModelRc::new(VecModel::from(rows)),
                    ..Default::default()
                }
            }
        })
        .collect();
    ui.set_apps_all_hidden(entries.is_empty());
    ui.set_apps_state(
        if entries.is_empty() {
            "empty"
        } else {
            "content"
        }
        .into(),
    );
    ui.set_apps(ModelRc::new(VecModel::from(entries)));
    // The dock's slim app run: the first non-duplicate grid tiles in display
    // order (tvOS dock language — real app icons; the full grid stays on Apps).
    for entry in ui
        .get_apps()
        .iter()
        .filter(|entry| dock_app_allowed(&entry.package, &entry.label))
        .take(DOCK_APP_LIMIT)
    {
        dock.push(DockItem {
            label: entry.label.clone(),
            package: entry.package.clone(),
            icon: entry.icon.clone(),
            has_icon: entry.has_icon,
            is_folder: entry.is_folder,
            ..Default::default()
        });
    }
    ui.set_dock_items(ModelRc::new(VecModel::from(dock)));
    for (index, member, app) in icons {
        let package = app.package.clone();
        app_icons::get_for(
            ui.as_weak(),
            &app.package,
            app.icon_url.as_deref(),
            move |ui, image| {
                if let Some(image) = image {
                    set_app_icon(ui, index, member, &package, image);
                }
            },
        );
    }
}

/// Put an icon on the grid tile (or folder member) that still shows `package`.
/// Plain-app tiles inside the dock's app run mirror onto the dock model too,
/// so the same delivery patches both (guarded by the package: a republish
/// between request and delivery can never misplace it).
fn set_app_icon(
    ui: &AppWindow,
    index: usize,
    member: Option<usize>,
    package: &str,
    image: slint::Image,
) {
    if member.is_none() {
        let dock = ui.get_dock_items();
        let offset = dock_entries().len();
        // Filtering can skip grid tiles, so locate the dock row by package
        // instead of assuming grid index == dock offset + index.
        for row in offset..dock.row_count() {
            if let Some(mut tile) = dock.row_data(row)
                && tile.package == package && !tile.is_folder {
                    tile.icon = image.clone();
                    tile.has_icon = true;
                    dock.set_row_data(row, tile);
                    break;
                }
        }
    }
    let apps = ui.get_apps();
    let Some(mut tile) = apps.row_data(index) else {
        return;
    };
    match member {
        None if tile.package == package => {
            tile.icon = image;
            tile.has_icon = true;
            apps.set_row_data(index, tile);
        }
        None => {}
        Some(member) => {
            if let Some(mut app) = tile.members.row_data(member)
                && app.package == package {
                    app.icon = image;
                    app.has_icon = true;
                    tile.members.set_row_data(member, app);
                }
        }
    }
}

/// The Android entry point: NativeActivity hands us the app handle, Slint
/// takes over the event loop from there (official Slint Android pattern).
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    let process_start = std::time::Instant::now();
    // android_main can run again if the Activity is recreated; init logging once.
    static LOGGER: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    LOGGER.get_or_init(|| {
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("HighTV"),
        );
    });
    // Take the JNI handles before Slint consumes the app handle.
    let (vm, activity) = (app.vm_as_ptr(), app.activity_as_ptr());
    slint::android::init(app).expect("Slint Android init failed");
    log::info!(
        "startup: slint android init {} ms",
        process_start.elapsed().as_millis()
    );
    android::init(vm, activity);
    log::info!(
        "startup: jni bridge {} ms",
        process_start.elapsed().as_millis()
    );
    let extra = config::allowed_fetch_url(android::intent_extra("index-url"));
    let saved = prefs::load_string("playlist");
    let from_extra = extra.is_some();
    let index_url = resolve_playlist_url(extra, saved);
    if from_extra {
        log::info!("playlist: using launch extra url");
    } else if index_url == home::INDEX_URL {
        log::info!("playlist: default index");
    } else {
        // The URL itself is not logged: playlist links often carry credentials.
        log::info!("playlist: using saved url");
    }
    let guide_url = config::allowed_fetch_url(android::intent_extra("guide-url"));
    let renderer = android::intent_extra("renderer");
    // Each Activity creation spawns a fresh thread that calls `android_main`
    // again (android-activity 0.6.2 `glue.rs` `ANativeActivity_onCreate`), so
    // Slint's thread-local context starts empty and `init` succeeds per
    // Activity; `android::init` and `create_ui` rebind the process-wide
    // bridge and window below.
    let result = create_ui(
        &index_url,
        guide_url.as_deref(),
        renderer.as_deref(),
        from_extra,
    )
    .run();
    // The Activity is going away (destroyed or recreated): tear down any
    // playback session so no stale engine keeps the media session or posts
    // frames after the window is gone.
    player::close();
    result.unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_artwork_keys(cfg: &mut config::RuntimeConfig) {
        cfg.tmdb_key = Some("tmdb-key".into());
        cfg.fanarttv_key = Some("fanart-key".into());
        cfg.rpdb_key = Some("rpdb-key".into());
        cfg.tvdb_key = Some("tvdb-key".into());
    }

    #[test]
    fn backdrop_sources_keep_fallback_order() {
        let mut cfg = config::RuntimeConfig::load();
        all_artwork_keys(&mut cfg);
        let sources = backdrop_sources(&cfg, Some(603), "tt0133093", true);
        assert_eq!(
            sources,
            vec![
                BackdropSource::Tmdb(603),
                BackdropSource::Fanarttv(603),
                BackdropSource::Rpdb("tt0133093".into()),
                BackdropSource::Tvdb("tt0133093".into()),
            ]
        );
        assert_eq!(
            sources.iter().map(BackdropSource::name).collect::<Vec<_>>(),
            vec!["tmdb", "fanarttv", "rpdb", "tvdb"]
        );
    }

    #[test]
    fn backdrop_sources_skip_missing_keys_and_series_fanart() {
        let mut cfg = config::RuntimeConfig::load();
        cfg.tmdb_key = None;
        cfg.fanarttv_key = Some("fanart-key".into());
        cfg.rpdb_key = Some("rpdb-key".into());
        cfg.tvdb_key = None;
        assert_eq!(
            backdrop_sources(&cfg, Some(42), "tt42", true),
            vec![
                BackdropSource::Fanarttv(42),
                BackdropSource::Rpdb("tt42".into()),
            ]
        );

        // TV shows skip Fanart.tv (movies only) but keep the other providers.
        all_artwork_keys(&mut cfg);
        assert_eq!(
            backdrop_sources(&cfg, Some(42), "tt42", false),
            vec![
                BackdropSource::Tmdb(42),
                BackdropSource::Rpdb("tt42".into()),
                BackdropSource::Tvdb("tt42".into()),
            ]
        );

        // Without an IMDb id, RPDB and TVDB are skipped.
        assert_eq!(
            backdrop_sources(&cfg, Some(603), "", true),
            vec![BackdropSource::Tmdb(603), BackdropSource::Fanarttv(603)]
        );
        // Without a TMDb id, only IMDb-id providers are tried.
        assert_eq!(
            backdrop_sources(&cfg, None, "tt0133093", true),
            vec![
                BackdropSource::Rpdb("tt0133093".into()),
                BackdropSource::Tvdb("tt0133093".into()),
            ]
        );
    }

    #[test]
    fn backdrop_sources_empty_path() {
        // No ids at all -> no source, even when every key is set.
        let mut cfg = config::RuntimeConfig::load();
        all_artwork_keys(&mut cfg);
        assert!(backdrop_sources(&cfg, None, "", true).is_empty());
        assert!(backdrop_sources(&cfg, None, "", false).is_empty());

        // Ids present but no provider key -> no source.
        let mut none = config::RuntimeConfig::load();
        none.tmdb_key = None;
        none.fanarttv_key = None;
        none.rpdb_key = None;
        none.tvdb_key = None;
        assert!(backdrop_sources(&none, Some(603), "tt0133093", true).is_empty());

        // TV show with only the Fanart.tv key (movies only) -> no source.
        let mut fanart_only = config::RuntimeConfig::load();
        fanart_only.tmdb_key = None;
        fanart_only.fanarttv_key = Some("fanart-key".into());
        fanart_only.rpdb_key = None;
        fanart_only.tvdb_key = None;
        assert!(backdrop_sources(&fanart_only, Some(603), "tt0133093", false).is_empty());
    }

    #[test]
    fn search_falls_back_to_fuzzy_only_on_an_exact_miss() {
        let channels = [("BBC News", "UK"), ("Sky Sports", "Sport")];
        assert_eq!(search_matches(&channels, "bbc"), vec![(0, false)]);
        assert_eq!(search_matches(&channels, "bbc newz"), vec![(0, true)]);
        assert!(
            search_matches(&channels, "zz").is_empty(),
            "too short for fuzzy"
        );
        assert!(search_matches(&channels, "").is_empty());
        assert!(search_matches(&[], "bbc newz").is_empty());
    }

    #[test]
    fn playlist_url_prefers_extra_then_saved_then_default() {
        let extra = Some("https://a/1.m3u".to_string());
        let saved = Some("https://b/2.m3u".to_string());
        assert_eq!(resolve_playlist_url(extra, saved.clone()), "https://a/1.m3u");
        assert_eq!(resolve_playlist_url(None, saved), "https://b/2.m3u");
        // remote plain HTTP is not an allowed saved playlist (SSRF/cleartext).
        assert_eq!(
            resolve_playlist_url(None, Some("http://b/2.m3u".to_string())),
            home::INDEX_URL
        );
        assert_eq!(
            resolve_playlist_url(None, Some(String::new())),
            home::INDEX_URL
        );
        assert_eq!(resolve_playlist_url(None, None), home::INDEX_URL);
    }

    #[test]
    fn xtream_server_normalizes_like_the_pairing_page() {
        // loopback plain HTTP is allowed (local panel testing).
        assert_eq!(
            normalize_xtream_server("127.0.0.1:8080/ ").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            normalize_xtream_server("https://panel.example").unwrap(),
            "https://panel.example"
        );
        // remote plain HTTP is rejected (SSRF/cleartext risk).
        assert!(normalize_xtream_server("panel.example:8080").is_err());
        assert!(normalize_xtream_server("").is_err());
        assert!(normalize_xtream_server("ftp://panel.example").is_err());
    }

    #[test]
    fn xtream_completes_a_credential_or_explains_the_missing_field() {
        let draft = XtreamDraft {
            server: "https://panel.example:8080".into(),
            username: " user ".into(),
            password: "pw".into(),
            field: 0,
        };
        let creds = xtream_draft_credentials(&draft).unwrap();
        assert_eq!(
            creds,
            hightv_core::xtream::Credentials::new("https://panel.example:8080", "user", "pw")
        );
        let mut missing_user = XtreamDraft {
            username: " ".into(),
            ..draft.clone()
        };
        assert!(xtream_draft_credentials(&missing_user).is_err());
        missing_user.username = "user".into();
        missing_user.password = String::new();
        assert!(xtream_draft_credentials(&missing_user).is_err());
    }

    #[test]
    fn xtream_source_yields_to_a_pinned_playlist_and_needs_all_three_fields() {
        let mut cfg = config::RuntimeConfig::load();
        cfg.xtream_server = Some("https://panel.example:8080".into());
        cfg.xtream_username = Some("user".into());
        cfg.xtream_password = Some("pw".into());
        assert!(matches!(
            resolve_channel_source("http://index/list.m3u", false, &cfg),
            ChannelSource::Xtream(creds)
                if creds.base == "https://panel.example:8080" && creds.username == "user"
        ));
        assert!(matches!(
            resolve_channel_source("http://index/list.m3u", true, &cfg),
            ChannelSource::Playlist(url) if url == "http://index/list.m3u"
        ));
        cfg.xtream_password = None;
        assert!(matches!(
            resolve_channel_source("http://index/list.m3u", false, &cfg),
            ChannelSource::Playlist(url) if url == "http://index/list.m3u"
        ));
        cfg.xtream_password = Some("pw".into());
        cfg.xtream_server = Some("ftp://panel.example".into());
        assert!(matches!(
            resolve_channel_source("http://index/list.m3u", false, &cfg),
            ChannelSource::Playlist(_)
        ));
    }

    #[test]
    fn player_frame_size_uses_logical_window_pixels() {
        // 4K TV at density 4 reports 960x540 logical, matching the old fixed size.
        assert_eq!(player_frame_size(3840, 2160, 4.0), (960, 540));
        assert_eq!(player_frame_size(3840, 2160, 2.0), (1920, 1080));
        // Odd logical dimensions round down to even; tiny/zero windows fall back.
        assert_eq!(player_frame_size(1921, 1081, 1.0), (1920, 1080));
        assert_eq!(
            player_frame_size(0, 0, 1.0),
            (FALLBACK_FRAME_WIDTH, FALLBACK_FRAME_HEIGHT)
        );
        // Low-density 4K (density 1 or a junk 0 scale) caps at 1080p instead
        // of allocating a 3840x2160 RGBA software frame (~33 MB per buffer).
        assert_eq!(player_frame_size(3840, 2160, 1.0), (1920, 1080));
        assert_eq!(player_frame_size(3840, 2160, 0.0), (1920, 1080));
    }

    #[test]
    fn manifest_declares_high_tv_as_a_home_app() {
        let manifest = include_str!("../android/AndroidManifest.template.xml");
        let activity = manifest
            .split("<activity")
            .nth(1)
            .expect("NativeActivity entry")
            .split("</activity>")
            .next()
            .unwrap();
        assert!(
            activity.contains("android.intent.action.MAIN")
                && activity.contains("android.intent.category.HOME")
                && activity.contains("android.intent.category.DEFAULT"),
            "activity must carry the MAIN/HOME/DEFAULT filter to be selectable as the TV home app"
        );
        assert!(
            activity.contains("android.intent.category.LEANBACK_LAUNCHER"),
            "activity must stay in the Apps grid"
        );
        assert!(activity.contains("android.app.NativeActivity"));
    }

    /// Answer one request with an empty title list and return its request line.
    fn request_line_of(kind: &str, query: &str) -> String {
        use std::io::{BufRead as _, BufReader, Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut header = String::new();
            while reader.read_line(&mut header).unwrap() > 2 {
                header.clear();
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{\"metas\":[]}")
                .unwrap();
            let _ = stream.read(&mut [0; 1]);
            line.trim_end().to_string()
        });
        assert!(fetch_titles(&base, kind, query).unwrap().is_empty());
        server.join().unwrap()
    }

    #[test]
    fn each_tab_asks_streamx_for_its_own_type() {
        assert_eq!(
            (
                MovieTab::from_index(0).kind(),
                MovieTab::from_index(1).kind()
            ),
            ("movie", "series")
        );
        assert_eq!(
            request_line_of("series", "office"),
            "GET /search?q=office&type=series&skip=0 HTTP/1.1"
        );
        assert_eq!(
            request_line_of("movie", "heat"),
            "GET /search?q=heat&type=movie&skip=0 HTTP/1.1"
        );
        assert_eq!(
            request_line_of("series", ""),
            "GET /catalog/series/top?skip=0 HTTP/1.1"
        );
    }

    #[test]
    fn a_tab_is_refetched_only_when_the_query_moved_on() {
        let tabs = MovieTabs::default();
        assert!(tabs.needs_fetch(MovieTab::Series, ""));
        tabs.query
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())[MovieTab::Series as usize] =
            Some("office".into());
        assert!(!tabs.needs_fetch(MovieTab::Series, "office"));
        assert!(tabs.needs_fetch(MovieTab::Series, "offic"));
        assert!(tabs.needs_fetch(MovieTab::Movies, "office"));
    }

    /// The real screens driven by D-pad events: the tab row above the keyboard,
    /// per-tab cursors, and the launcher row under Settings.
    #[test]
    fn dpad_switches_movie_tabs_and_opens_the_launcher_from_settings() {
        use slint::platform::{Key, WindowEvent};
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        let press = |key: Key| {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
            slint::platform::update_timers_and_animations();
        };
        let picked = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = picked.clone();
        ui.on_movies_tab_picked(move || count.set(count.get() + 1));

        let card = |title: &str, tag: &str| ResultCard {
            title: title.into(),
            key: title.into(),
            tag: tag.into(),
            ..Default::default()
        };
        ui.set_movies_results(ModelRc::new(VecModel::from(vec![
            card("m0", "movie"),
            card("m1", "movie"),
        ])));
        ui.set_movies_state("content".into());
        ui.set_series_results(ModelRc::new(VecModel::from(vec![card("s0", "series")])));
        ui.set_series_state("content".into());
        let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = opened.clone();
        ui.on_movie_open(move |kind, key| log.borrow_mut().push(format!("{kind}:{key}")));
        ui.set_screen("movies".into());
        slint::platform::update_timers_and_animations();

        // Up from the keyboard reaches the tabs; Left of the first tab stays.
        press(Key::UpArrow);
        press(Key::LeftArrow);
        assert_eq!((ui.get_movies_tab(), picked.get()), (0, 0));
        press(Key::RightArrow);
        assert_eq!((ui.get_movies_tab(), picked.get()), (1, 1));
        press(Key::LeftArrow);
        assert_eq!((ui.get_movies_tab(), picked.get()), (0, 2));

        // Movie grid: move to the second card, then leave for the other tab.
        let into_grid = || {
            for _ in 0..5 {
                press(Key::DownArrow);
            }
        };
        let back_to_tabs = || {
            for _ in 0..5 {
                press(Key::UpArrow);
            }
        };
        into_grid();
        press(Key::RightArrow);
        back_to_tabs();
        press(Key::RightArrow);
        into_grid();
        press(Key::Return);
        assert_eq!(opened.borrow().as_slice(), ["series:s0"]);

        // Back on Movies, the cursor is where it was left.
        ui.set_screen("movies".into());
        slint::platform::update_timers_and_animations();
        back_to_tabs();
        press(Key::LeftArrow);
        into_grid();
        press(Key::Return);
        assert_eq!(opened.borrow().last().unwrap(), "movie:m1");

        ui.set_settings_state("content".into());
        ui.set_settings_themes(ModelRc::new(VecModel::from(theme_options())));
        ui.set_settings_system_rows(ModelRc::new(VecModel::from(vec![OptionRow {
            id: "launcher-settings".into(),
            label: "Launcher settings".into(),
            ..Default::default()
        }])));
        ui.set_screen("settings".into());
        slint::platform::update_timers_and_animations();
        // Down to the last row: the only system row. The Down chain walks
        // 0→1→2→3→4→5→7→8→9→10→11→12 (11 presses), then oscillates 11↔12;
        // 41 is an odd number >= 11, landing on zone 12.
        for _ in 0..41 {
            press(Key::DownArrow);
        }
        press(Key::Return);
        assert_eq!(ui.get_screen(), "launcher-settings");
    }

    /// The status glyph mirrors the real network transport: offline shows
    /// the crossed arcs, ethernet and wifi their own icons, unknown hides.
    /// Bit 4 (16) is the unvalidated no-internet flag — glyph unchanged.
    #[test]
    fn network_status_maps_to_glyphs() {
        assert_eq!(network_glyph(0), "wifi-off");
        assert_eq!(network_glyph(1), "network");
        assert_eq!(network_glyph(2), "wifi");
        assert_eq!(network_glyph(2 | 16), "wifi");
        assert_eq!(network_glyph(1 | 16), "network");
        assert_eq!(network_glyph(-1), "");
        assert_eq!(network_glyph(99), "");
    }

    /// The audio glyph names the real output class.
    #[test]
    fn audio_output_maps_to_glyphs() {
        assert_eq!(audio_glyph(1), "volume");
        assert_eq!(audio_glyph(2), "monitor-speaker");
        assert_eq!(audio_glyph(3), "headphones");
        assert_eq!(audio_glyph(4), "bluetooth");
        assert_eq!(audio_glyph(5), "headphones");
        assert_eq!(audio_glyph(0), "");
    }

    /// The control-center button and the control panel: UP from the dock
    /// reaches the button, OK opens the panel, the panel navigates, BACK
    /// closes it with the button still focused, and DOWN returns to the dock.
    #[test]
    fn dpad_opens_the_control_panel_from_the_control_button() {
        use slint::platform::{Key, WindowEvent};
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        publish_apps(&ui, &[], &launcher::LauncherSettings::default());
        let press = |key: Key| {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
            slint::platform::update_timers_and_animations();
        };

        // Cold start: the dock holds focus (item 0 = Live TV).
        assert_eq!(ui.get_dock_focus(), 0);
        assert!(!ui.get_control_btn_focus());
        // UP reaches the control-center button; OK opens the panel.
        press(Key::UpArrow);
        assert!(ui.get_control_btn_focus());
        press(Key::Return);
        assert!(ui.get_control_open());
        assert_eq!(ui.get_control_focus(), 0);
        // The panel is a single focus column.
        press(Key::DownArrow);
        assert_eq!(ui.get_control_focus(), 1);
        press(Key::DownArrow);
        assert_eq!(ui.get_control_focus(), 2);
        press(Key::Back);
        assert!(!ui.get_control_open());
        // The button still holds focus: OK reopens the panel.
        press(Key::Return);
        assert!(ui.get_control_open());
        press(Key::Back);
        // DOWN hands focus back to the dock; OK then opens the first
        // destination (Live TV) through the pure-UI screen switch.
        press(Key::DownArrow);
        assert!(!ui.get_control_btn_focus());
        press(Key::Return);
        assert_eq!(ui.get_screen(), "live");
    }

    /// The slim dock keeps five primary destinations plus Library; the hub
    /// holds the remaining eight, so every screen is still reachable once.
    #[test]
    fn dock_model_covers_every_destination_once() {
        let dock = dock_entries();
        let library = library_entries();
        assert_eq!(dock.len(), 6);
        assert_eq!(library.len(), 8);
        assert_eq!(dock[5], ("Library", "library"));
        // Every destination names an in-app screen, and no screen repeats.
        let mut screens: Vec<&str> = Vec::new();
        for (label, screen) in dock.iter().chain(library.iter()) {
            assert!(!label.is_empty());
            assert!(screens.iter().all(|seen| *seen != *screen), "{screen}");
            screens.push(screen);
        }
        assert_eq!(screens.len(), ALL_DESTINATIONS.len() + 1); // + Library
        for (_, screen) in &ALL_DESTINATIONS {
            assert!(screens.contains(screen), "{screen} missing from dock/hub");
        }
    }

    /// The dock's app run excludes our own launcher and installed apps whose
    /// names collide with a destination ("Settings"), excludes Google packages
    /// (Play Store, Play Games, …), and caps at four tiles.
    #[test]
    fn dock_slims_apps_and_filters_duplicate_titles() {
        use slint::platform::{Key, WindowEvent};
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        let installed = vec![
            ("dev.hightv.tv".to_string(), "HighTV".to_string()),
            ("com.android.vending".to_string(), "Play Store".to_string()),
            (
                "com.google.android.play.games".to_string(),
                "Play Games".to_string(),
            ),
            (
                "com.android.tv.settings".to_string(),
                "Settings".to_string(),
            ),
            ("com.esaba.downloader".to_string(), "Downloader".to_string()),
            (
                "net.mullvad.mullvadvpn".to_string(),
                "MullvadVPN".to_string(),
            ),
            (
                "org.smarttube.beta".to_string(),
                "SmartTube beta".to_string(),
            ),
            ("com.nox.nox_iptv".to_string(), "VesperTV".to_string()),
            ("com.example.extra".to_string(), "Extra".to_string()),
        ];
        publish_apps(&ui, &installed, &launcher::LauncherSettings::default());
        let dock = ui.get_dock_items();
        assert_eq!(dock.row_count(), 6 + DOCK_APP_LIMIT);
        assert_eq!(ui.get_library_items().row_count(), 8);
        let app_labels: Vec<String> = (6..dock.row_count())
            .map(|row| dock.row_data(row).unwrap().label.to_string())
            .collect();
        assert_eq!(
            app_labels,
            ["Downloader", "MullvadVPN", "SmartTube beta", "VesperTV"]
        );
        for row in 6..dock.row_count() {
            let tile = dock.row_data(row).unwrap();
            assert_ne!(tile.package, SELF_PACKAGE);
            assert!(!is_google_package(&tile.package));
        }
        // Case/whitespace variants of a destination title are filtered too.
        assert!(!dock_app_allowed("com.other", "  settings "));
        assert!(dock_app_allowed("com.other", "Settings Pro"));
        // Focus + OK on the Library tile opens the hub; its items navigate and
        // activate screens; BACK from the hub returns home.
        let press = |key: Key| {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
            slint::platform::update_timers_and_animations();
        };
        for _ in 0..5 {
            press(Key::RightArrow);
        }
        assert_eq!(ui.get_dock_focus(), 5);
        press(Key::Return);
        assert_eq!(ui.get_screen(), "library");
        press(Key::RightArrow);
        press(Key::Return);
        assert_eq!(ui.get_screen(), "radio");
        ui.set_screen("library".into());
        press(Key::Back);
        assert_eq!(ui.get_screen(), "home");
    }

    /// Google packages never reach the dock's app run, whatever their title.
    #[test]
    fn google_packages_stay_off_the_dock() {
        assert!(is_google_package("com.android.vending"));
        assert!(is_google_package("com.google.android.play.games"));
        assert!(is_google_package("com.google.android.youtube"));
        assert!(!is_google_package("com.esaba.downloader"));
        assert!(!is_google_package("dev.hightv.tv"));
        assert!(!is_google_package("org.smarttube.beta"));
        assert!(!is_google_package("com.example.extra"));
    }

    /// The dock end to end on the real screen: LEFT/RIGHT walk the
    /// destinations, OK switches screens (pure UI), UP reaches the
    /// control-center button and BACK reports through the home-back callback.
    #[test]
    fn dpad_drives_the_dock() {
        use slint::platform::{Key, WindowEvent};
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        publish_apps(&ui, &[], &launcher::LauncherSettings::default());
        assert!(ui.get_dock_items().row_count() >= 6);
        let backs = std::rc::Rc::new(std::cell::Cell::new(0));
        {
            let backs = std::rc::Rc::clone(&backs);
            ui.on_home_back(move || backs.set(backs.get() + 1));
        }
        let press = |key: Key| {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
            slint::platform::update_timers_and_animations();
        };
        // RIGHT walks the destinations.
        press(Key::RightArrow);
        press(Key::RightArrow);
        assert_eq!(ui.get_dock_focus(), 2);
        press(Key::LeftArrow);
        assert_eq!(ui.get_dock_focus(), 1);
        // OK on "Guide" (dock slot 1) switches screens without Rust.
        press(Key::Return);
        assert_eq!(ui.get_screen(), "guide");
        // BACK from the sub-screen returns home; BACK on home reports through
        // home-back (the double-BACK ambient path).
        ui.set_screen("home".into());
        press(Key::Back);
        assert_eq!(backs.get(), 1);
        // UP reaches the control-center button.
        press(Key::UpArrow);
        assert!(ui.get_control_btn_focus());
        press(Key::DownArrow);
        assert!(!ui.get_control_btn_focus());
    }

    /// The greeting follows local time of day and the calendar.
    #[test]
    fn greeting_follows_the_local_hour() {
        // 2026-12-23 12:00 UTC.
        let now = 1_798_027_200;
        assert_eq!(holiday::greeting(now, 0, ""), "Good afternoon");
        assert_eq!(holiday::greeting(now, 2 * 3600, ""), "Good afternoon");
        assert_eq!(holiday::greeting(now - 7 * 3600, 0, ""), "Good morning");
        assert_eq!(holiday::greeting(now + 6 * 3600, 0, ""), "Good evening");
        assert_eq!(holiday::greeting(now + 11 * 3600, 0, ""), "Good night");
    }

    fn watch_config() -> config::RuntimeConfig {
        let mut cfg = config::RuntimeConfig::load();
        cfg.trakt_client_id = Some("t".into());
        cfg.trakt_client_secret = Some("s".into());
        cfg.simkl_client_id = Some("k".into());
        cfg.tvdb_key = None;
        cfg
    }

    #[test]
    fn watchlist_providers_need_credentials_and_tokens() {
        let mut cfg = watch_config();
        let mut tokens = WatchTokens::default();
        let names = |cfg: &config::RuntimeConfig, tokens: &WatchTokens| -> Vec<&'static str> {
            watch_sources(cfg, tokens)
                .iter()
                .map(WatchSource::name)
                .collect()
        };
        assert!(names(&cfg, &tokens).is_empty());
        assert_eq!(linkable_providers(&cfg, &tokens, &[]), ["trakt", "simkl"]);

        tokens.trakt = Some("a".into());
        tokens.tmdb = Some("b".into());
        cfg.tvdb_key = Some("v".into());
        assert_eq!(names(&cfg, &tokens), ["trakt", "tmdb", "tvdb"]);
        assert_eq!(linkable_providers(&cfg, &tokens, &[]), ["simkl"]);
        // A failing token is offered again.
        assert_eq!(
            linkable_providers(&cfg, &tokens, &["trakt"]),
            ["trakt", "simkl"]
        );

        cfg.trakt_client_id = None;
        cfg.simkl_client_id = None;
        assert_eq!(names(&cfg, &tokens), ["tmdb", "tvdb"]);
        assert!(linkable_providers(&cfg, &tokens, &["trakt"]).is_empty());
    }

    #[test]
    fn watchlist_match_prefers_title_and_year() {
        let meta = |id: &str, title: &str, year: Option<u16>| streamx::MetaResult {
            id: id.into(),
            title: title.into(),
            r#type: "movie".into(),
            year,
            poster: String::new(),
            backdrop: String::new(),
            rating: String::new(),
            imdb_id: String::new(),
            synopsis: String::new(),
        };
        let results = [
            meta("sequel", "Dune: Part Two", Some(2021)),
            meta("old", "Dune", Some(1984)),
            meta("near", "Dune", Some(2020)),
            meta("unknown", "Dune", None),
            meta("exact", "DUNE", Some(2021)),
        ];
        let pick = |list: &[streamx::MetaResult], year| {
            best_match(list, "Dune", year).map(|found| found.id.clone())
        };
        assert_eq!(pick(&results, Some(2021)).as_deref(), Some("exact"));
        assert_eq!(pick(&results[..4], Some(2021)).as_deref(), Some("unknown"));
        assert_eq!(pick(&results[..3], Some(2021)).as_deref(), Some("near"));
        assert_eq!(pick(&results[..2], Some(2021)), None);
        assert_eq!(pick(&results, None).as_deref(), Some("old"));
    }

    #[test]
    fn watchlist_hints_name_failures_and_setup() {
        let errors = [("trakt", "trakt watchlist: HTTP 401".to_string())];
        let setup = || {
            vec![
                ("trakt", "trakt: linked".to_string()),
                ("tmdb", "tmdb: set x".to_string()),
            ]
        };
        assert_eq!(
            watch_hint_lines(&errors, setup(), true),
            ["trakt: watchlist: HTTP 401"]
        );
        assert_eq!(
            watch_hint_lines(&errors, setup(), false),
            ["trakt: watchlist: HTTP 401", "tmdb: set x"]
        );
        assert_eq!(watch_error_line("simkl", "timed out"), "simkl: timed out");
    }

    #[test]
    fn watchlist_rows_and_poll_steps_map() {
        let row = watch_row(&watchlist::WatchItem {
            provider: "tmdb",
            imdb_id: None,
            title: "Heat".into(),
            year: None,
            kind: "movie",
        });
        assert_eq!(
            (row.provider.as_str(), row.title.as_str()),
            ("tmdb", "Heat")
        );
        assert_eq!((row.year.as_str(), row.kind.as_str()), ("", "movie"));
        assert_eq!(simkl_step(simkl::Poll::SlowDown), LinkStep::Wait(5));
        assert_eq!(trakt_step(trakt::Poll::Pending), LinkStep::Wait(0));
        assert!(matches!(
            trakt_step(trakt::Poll::Denied),
            LinkStep::Failed(_)
        ));
    }

    #[test]
    fn sports_days_start_today_and_cover_four_local_days() {
        // 2026-12-23 12:00 UTC; at UTC+0 the first chip is Wed 23 Dec.
        let now = 1_798_027_200;
        assert_eq!(home::date_iso(now, 0), "2026-12-23");
        let days = sports_days_model(now, 0);
        assert_eq!(days.len(), 4);
        assert_eq!(days[0].label, "Today");
        assert_eq!(days[0].iso, "2026-12-23");
        assert_eq!(days[0].date, "23 Dec");
        assert_eq!(days[1].label, "Tomorrow");
        assert_eq!(days[1].iso, "2026-12-24");
        assert_eq!(days[2].iso, "2026-12-25");
        assert_eq!(days[2].label.as_str(), "Friday");
        // At UTC+14 the local day is already the 24th.
        assert_eq!(home::date_iso(now, 14 * 3600), "2026-12-24");
    }

    #[test]
    fn sports_status_codes_become_short_labels() {
        assert_eq!(status_label("NS"), "");
        assert_eq!(status_label("FT"), "Final");
        assert_eq!(status_label("ft"), "Final");
        assert_eq!(status_label("Q3"), "Live");
        assert_eq!(status_label("PST"), "Postponed");
        assert_eq!(status_label("CANC"), "Cancelled");
        assert_eq!(status_label("IN7"), "Live");
        assert_eq!(status_label("XYZ"), "XYZ");
        assert_eq!(status_label(""), "");
    }

    #[test]
    fn time_and_duration_labels_format_compactly() {
        // UTC timestamps become local wall-clock times.
        assert_eq!(time_label("2026-12-23T15:00:00", 0, true), "15:00");
        assert_eq!(time_label("2026-12-23T15:00:00", 0, false), "3:00 PM");
        assert_eq!(time_label("2026-12-23T00:05:00", 0, false), "12:05 AM");
        assert_eq!(time_label("2026-12-23T12:30:00", 0, false), "12:30 PM");
        // UTC+10: 15:00 UTC is 01:00 the next local day; 12-hour wraps to AM.
        assert_eq!(time_label("2026-12-23T15:00:00", 10 * 3600, true), "01:00");
        assert_eq!(
            time_label("2026-12-23T15:00:00", 10 * 3600, false),
            "1:00 AM"
        );
        // UTC-5: 02:00 UTC is 21:00 the previous local day.
        assert_eq!(time_label("2026-12-24T02:00:00", -5 * 3600, true), "21:00");
        // Space-separated timestamp (dateEvent + strTime fallback).
        assert_eq!(time_label("2026-12-23 19:30:00", 0, true), "19:30");
        assert_eq!(time_label("  ", 0, true), "");
        assert_eq!(time_label("soon", 0, true), "soon");
        assert_eq!(duration_text(0), "0s");
        assert_eq!(duration_text(45_000), "45s");
        assert_eq!(duration_text(125_000), "2:05");
        assert_eq!(duration_text(3_725_000), "1:02:05");
        assert_eq!(size_text(87_708), "86 KB");
        assert_eq!(size_text(1_258_291), "1.2 MB");
        assert_eq!(size_text(512), "512 B");
        assert_eq!(weekday_short_from_iso("2026-12-25"), "Fri");
        assert_eq!(theme_options().len(), 4);
    }
}

#[cfg(test)]
mod account_tests {
    use super::*;

    #[test]
    fn draft_editing_and_masked_tail() {
        let mut draft = String::new();
        for key in ["a", "b", "ABC", "C", "-", "9", "DEL"] {
            edit_key_draft(&mut draft, key, ACCOUNT_KEY_MAX);
        }
        assert_eq!(draft, "abC-");
        assert_eq!(key_tail("0123-abcd"), "abcd");
        assert_eq!(key_tail("ab"), "ab");
        edit_key_draft(&mut draft, "CLR", ACCOUNT_KEY_MAX);
        assert_eq!(draft, "");
        for _ in 0..ACCOUNT_KEY_MAX + 5 {
            edit_key_draft(&mut draft, "x", ACCOUNT_KEY_MAX);
        }
        assert_eq!(draft.len(), ACCOUNT_KEY_MAX);
    }
}
