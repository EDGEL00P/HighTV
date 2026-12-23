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
mod i18n;
mod backup;
mod debrid;
mod game2048;
mod guide;
mod hero;
mod home;
mod idle;
mod launcher;
mod live;
mod locate;
mod logos;
mod perf;
mod podcasts;
mod prefs;
mod radio;
mod rss;
mod streams;
mod streamx;
mod takeover;
mod sports_api;
mod simkl;
mod subtitles;
mod theme;
mod tmdb;
mod torrent;
mod trakt;
mod tvdb;
mod wallpaper;
mod watchlist;
mod weather;
mod widgets;
mod config;
mod zilean;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::{BackendSelector, ComponentHandle, Model, ModelRc, VecModel};

slint::include_modules!();

/// The live window, for Rust code outside `create_ui` (the player's media
/// session) that needs to read or change UI state.
static WINDOW: std::sync::OnceLock<slint::Weak<AppWindow>> = std::sync::OnceLock::new();

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn window() -> Option<AppWindow> {
    WINDOW.get()?.upgrade()
}

/// The default playlist source, re-exported for the desktop entry.
pub use home::INDEX_URL;

/// The logical frame size used for software video rendering when the Slint
/// window size is not available yet (0x0 before first layout or in tests).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const FALLBACK_FRAME_WIDTH: i32 = 960;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const FALLBACK_FRAME_HEIGHT: i32 = 540;

/// The top-bar menu, tvOS-style: four categories, each dropping a list of
/// in-app sub-screens. Rust owns the labels and destinations; the tab bar and
/// dropdown live in home.slint (all destinations are in-app screens, so
/// switching is pure UI — no launch round-trip).
fn menu_entries() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    vec![
        (
            "WATCH",
            vec![
                ("Live TV", "live"),
                ("Guide", "guide"),
                ("Movies & TV", "movies"),
                ("Streams", "streams"),
                ("Watchlist", "watchlist"),
            ],
        ),
        ("LISTEN", vec![("Radio", "radio"), ("Podcasts", "podcasts")]),
        (
            "DISCOVER",
            vec![
                ("Sports", "sports"),
                ("Weather", "weather"),
                ("Subtitles", "subtitles"),
                ("Search", "search"),
            ],
        ),
        ("SYSTEM", vec![("Apps", "apps"), ("Settings", "settings")]),
    ]
}

/// Publish the menu as two flat models: one tab per category (label + item
/// count for the dropdown height) and every item with its tab/slot indices,
/// so the dropdown renders `slot * row-height` rows of the active tab.
fn publish_menu(ui: &AppWindow) {
    let menu = menu_entries();
    let tabs: Vec<MenuTab> = menu
        .iter()
        .map(|(label, items)| MenuTab {
            label: i18n::t(label).into(),
            items: items.len() as i32,
        })
        .collect();
    ui.set_menu_tabs(ModelRc::new(VecModel::from(tabs)));
    let mut items: Vec<MenuItem> = Vec::new();
    for (tab, (_, entries)) in menu.iter().enumerate() {
        for (slot, (label, screen)) in entries.iter().enumerate() {
            items.push(MenuItem {
                tab: tab as i32,
                slot: slot as i32,
                label: i18n::t(label).into(),
                screen: (*screen).into(),
            });
        }
    }
    ui.set_menu_items(ModelRc::new(VecModel::from(items)));
}

/// Home app grid size: the tvOS centerpiece shows the first two rows of five
/// apps; the full grid stays on the Apps screen.
const HOME_APP_COLUMNS: usize = 5;
const HOME_APP_ROWS: usize = 2;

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
    ui.set_launcher_show_clock(settings.show_clock);
    ui.set_launcher_show_brand(settings.show_brand);
    ui.set_launcher_show_widgets(settings.show_widgets);
    ui.set_launcher_mini_mode(settings.mini_mode);
}

/// Create the window, load the engine data, wire instrumentation, and start
/// the overlay/clock timer. `index_url` is the playlist source: the default
/// iptv-org index, or whatever an `index-url` launch extra names. `guide_url`
/// overrides the guide link the playlist header names.
pub fn create_ui(index_url: &str, guide_url: Option<&str>, preferred_renderer: Option<&str>) -> AppWindow {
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
            if BackendSelector::new().renderer_name(tier.into()).select().is_err() {
                return None;
            }
            match AppWindow::new() {
                Ok(window) => {
                    renderer = tier;
                    Some(window)
                }
                Err(error) => {
                    log::warn!("startup: {tier} window failed: {error}; descending the renderer ladder");
                    None
                }
            }
        })
        // Every named tier failed: last resort, the default backend chain.
        .unwrap_or_else(|| AppWindow::new().expect("the HighTV window could not be created"));
    let _ = WINDOW.set(ui.as_weak());
    i18n::attach(&ui);
    log::info!("startup: AppWindow::new {} ms", t0.elapsed().as_millis());
    ui.set_build_info(
        format!("HighTV · android · v{}", env!("CARGO_PKG_VERSION")).into(),
    );
    // The guide link: a launch extra wins, the playlist header fills the rest.
    ui.set_guide_source(guide_url.unwrap_or_default().into());
    // The guide timeline geometry is owned by Rust (`guide::SLOT_WIDTH`);
    // the UI renders its ruler from the same value.
    ui.set_guide_slot_width(guide::SLOT_WIDTH);

    let config = config::RuntimeConfig::load();
    // Appearance is applied before any content renders so no frame ever shows
    // the wrong palette.
    let appearance = appearance::start(&ui, &config);
    publish_menu(&ui);
    // OK in the menu dropdown: (tab, slot) resolves through the same static
    // table publish_menu rendered from. Every entry is an in-app screen, so
    // the switch is a property write — no launch round-trip.
    let menu_weak = ui.as_weak();
    ui.on_menu_activate(move |tab, slot| {
        let Some(ui) = menu_weak.upgrade() else {
            return;
        };
        let menu = menu_entries();
        let Some((_, items)) = menu.get(tab as usize) else {
            log::warn!("menu: no tab {tab}");
            return;
        };
        let Some((_, screen)) = items.get(slot as usize) else {
            log::warn!("menu: tab {tab} has no slot {slot}");
            return;
        };
        ui.set_screen((*screen).into());
    });

    // Local time: the device's UTC offset is read once over JNI (a fat, rare
    // call), then formatting is pure.
    #[cfg(target_os = "android")]
    let utc_offset = android::utc_offset_seconds();
    #[cfg(not(target_os = "android"))]
    let utc_offset = 0;

    // Sports day chips (Today / Tomorrow / next two days) in local time.
    let sports_day_list = sports_days_model(home::now_seconds(), utc_offset);
    let sports_today_iso = sports_day_list
        .first()
        .map(|day| day.iso.to_string())
        .unwrap_or_default();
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
    {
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
    }
    {
        let weak = ui.as_weak();
        ui.on_control_volume(move |delta| {
            #[cfg(target_os = "android")]
            {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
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
        let settings = launcher_settings.lock().unwrap();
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
            let apps = apps_cache.lock().unwrap();
            let mut current = settings.lock().unwrap();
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
        watch_lead: None,
        catchup: HashMap::new(),
        logos: HashMap::new(),
    }));
    // Home widgets and their editor rows (see `widgets.rs`).
    let widget_hub = widgets::Hub::new(&apps_cache, &launcher_settings, &live_data);
    widget_hub.wire(&ui);
    {
        let weak = ui.as_weak();
        let settings = Arc::clone(&launcher_settings);
        let hub = widget_hub.clone();
        ui.on_launcher_toggle(move |id| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            // Read before the settings lock: it takes that lock itself.
            let sources = hub.sources(&ui);
            let mut current = settings.lock().unwrap();
            if !current.toggle(&id) && !widgets::config_edit(&mut current.widgets, &id, &sources) {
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
                    hub.refresh(&ui);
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
                let mut current = previewed.lock().unwrap();
                if *current == channel.url.as_str() {
                    return;
                }
                *current = channel.url.to_string();
            }
            ui.set_live_preview_has_logo(false);
            let logo = data.lock().unwrap().logos.get(channel.url.as_str()).cloned();
            let previewed = Arc::clone(&previewed);
            logos::get(ui.as_weak(), logo.as_deref().unwrap_or(""), PREVIEW_LOGO_PX, move |ui, image| {
                // A slow download must not land on a later selection.
                if *previewed.lock().unwrap() != channel.url.as_str() {
                    return;
                }
                if let Some(image) = image {
                    ui.set_live_preview_logo(image);
                    ui.set_live_preview_has_logo(true);
                }
            });
        });
    }
    {
        let weak = ui.as_weak();
        let data = Arc::clone(&live_data);
        ui.on_live_filter(move |index| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut store = data.lock().unwrap();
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
            let mut store = data.lock().unwrap();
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
    {
        // The home favorites row leads the Watch Next shelf: while a favorite
        // is focused, Rust rebuilds the shelf with it pinned to slot 0. An
        // empty pair clears the lead. The guard keeps repeated focus moves
        // from republishing an unchanged shelf.
        let weak = ui.as_weak();
        let data = Arc::clone(&live_data);
        ui.on_watch_next_lead(move |name, url| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut store = data.lock().unwrap();
            let lead = if name.is_empty() && url.is_empty() {
                None
            } else {
                Some((name.to_string(), url.to_string()))
            };
            if store.watch_lead != lead {
                store.watch_lead = lead;
                publish_watch_next(&ui, &store);
            }
        });
    }

    {
        // Home hero art: the focused row's display name resolves StreamX
        // artwork off-thread. hero::request dedupes by name, so repeated
        // focus events cost nothing.
        let weak = ui.as_weak();
        let streamx_base = config.streamx_base_url.clone();
        ui.on_hero_focus(move |name| {
            hero::request(weak.clone(), name.to_string(), streamx_base.clone());
        });
    }

    // The Guide screen: Rust loads it lazily on first visit, keeps the
    // focused block in view, and refreshes the now-line every minute. The
    // cache is what the callbacks and the timer share.
    let guide_shared: SharedGuide = Arc::new(Mutex::new(GuideCache {
        source: String::new(),
        window_start: guide::window_start(home::now_seconds()),
        minute: 0,
        blocks: Vec::new(),
        live: Arc::clone(&live_data),
    }));
    {
        let weak = ui.as_weak();
        let shared = Arc::clone(&guide_shared);
        let guide_xml_cap = config.guide_xml_max_bytes;
        ui.on_guide_request(move || {
            if let Some(ui) = weak.upgrade() {
                ensure_guide_loaded(&ui, &shared, utc_offset, guide_xml_cap);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let shared = Arc::clone(&guide_shared);
        let guide_xml_cap = config.guide_xml_max_bytes;
        ui.on_guide_retry(move || {
            if let Some(ui) = weak.upgrade() {
                load_guide(&ui, &shared, utc_offset, guide_xml_cap);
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
            let cache = shared.lock().unwrap();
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
            let source = data.lock().unwrap().catchup.get(channel.url.as_str()).cloned();
            let target = shared
                .lock()
                .unwrap()
                .blocks
                .iter()
                .find(|block| block.row == row as usize && block.position == position as usize)
                .and_then(|block| {
                    guide::catchup_target(source.as_deref(), block.start, block.stop, home::now_seconds())
                });
            // The UI has already switched to the player: never leave it
            // without a stream.
            let url = target.map(Into::into).unwrap_or_else(|| channel.url.clone());
            ui.invoke_open_channel(channel.name, url);
        });
    }

    // The channel row ships all four states; Rust owns which one is live.
    load_channels(&ui, index_url, config.playlist_channel_limit, &live_data);
    {
        let weak = ui.as_weak();
        let url = index_url.to_string();
        let live = Arc::clone(&live_data);
        let limit = config.playlist_channel_limit;
        ui.on_retry_channels(move || {
            if let Some(ui) = weak.upgrade() {
                load_channels(&ui, &url, limit, &live);
            }
        });
    }

    // The Apps screen: real Leanback apps from PackageManager. Kick the load
    // at startup so the dock's Apps tile lands in content without a second
    // query; the walk itself never blocks the UI thread.
    let apps_generation = Arc::new(AtomicU64::new(0));
    load_apps(&ui, &apps_cache, &launcher_settings, &apps_generation, &manager);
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
            let mut apps = apps_cache.lock().unwrap();
            let mut current = settings.lock().unwrap();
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
                    *settings.lock().unwrap() = reloaded;
                    load_apps(&ui, &apps_cache, &settings, &generation, &manager);
                    let mut store = live.lock().unwrap();
                    store.prefs = live::LivePrefs::load();
                    // Before the playlist lands there is nothing to republish.
                    if !store.channels.is_empty() {
                        publish_live(&ui, &store);
                        publish_watch_next(&ui, &store);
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
            *selection.lock().unwrap() = (kind.clone(), id.clone());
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
            let (kind, id) = selection.lock().unwrap().clone();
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
    wire_account(&ui, &streams_config, Account::TorBox);
    wire_account(&ui, &streams_config, Account::Premiumize);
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
                LAST_RESOLVE.lock().ok().and_then(|mut last| last.take())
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
            if let Ok(mut last) = LAST_RESOLVE.lock() {
                *last = Some((title.to_string(), magnet.clone()));
            }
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
            let state = if ui.get_streams_results().row_count() == 0 { "prompt" } else { "content" };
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
            let Some(item) = items.lock().unwrap().get(index as usize).cloned() else {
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
            *selection.lock().unwrap() = (title.clone(), id.clone());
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
            let (title, id) = selection.lock().unwrap().clone();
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
            *selection.lock().unwrap() = (slug.clone(), title.clone(), Vec::new());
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
            let (slug, title, _) = selection.lock().unwrap().clone();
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
            let (slug, _, items) = selection.lock().unwrap().clone();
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
        let today = sports_today_iso.clone();
        ui.on_sports_request(move |date| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let date = if date.is_empty() { today.clone() } else { date.to_string() };
            let state = ui.get_sports_state();
            let current = loaded.lock().unwrap().clone();
            if current == date && (state == "content" || state == "loading" || state == "error") {
                return;
            }
            begin_sports_fetch(&ui, &base, &generation, &loaded, date);
        });
    }
    {
        let weak = ui.as_weak();
        let base = sports_base.clone();
        let generation = Arc::clone(&sports_generation);
        let loaded = Arc::clone(&sports_loaded_date);
        let today = sports_today_iso.clone();
        ui.on_sports_pick(move |date| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let date = if date.is_empty() { today.clone() } else { date.to_string() };
            begin_sports_fetch(&ui, &base, &generation, &loaded, date);
        });
    }
    {
        let weak = ui.as_weak();
        let base = sports_base;
        let generation = Arc::clone(&sports_generation);
        let loaded = Arc::clone(&sports_loaded_date);
        let today = sports_today_iso;
        ui.on_sports_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let current = loaded.lock().unwrap().clone();
            let date = if current.is_empty() { today.clone() } else { current };
            begin_sports_fetch(&ui, &base, &generation, &loaded, date);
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
        begin_topbar_weather(ui, &topbar_ipwho, &topbar_meteo);
        publish_status(ui);
    }
    {
        let weak = ui.as_weak();
        let ipwho = weather_ipwho_base.clone();
        let meteo = weather_meteo_base.clone();
        let generation = Arc::clone(&weather_generation);
        ui.on_weather_request(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let state = ui.get_weather_state();
            if state == "content" || state == "loading" || state == "error" {
                return;
            }
            begin_weather_fetch(&ui, &ipwho, &meteo, &generation);
        });
    }
    {
        let weak = ui.as_weak();
        let ipwho = weather_ipwho_base;
        let meteo = weather_meteo_base;
        let generation = Arc::clone(&weather_generation);
        ui.on_weather_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            begin_weather_fetch(&ui, &ipwho, &meteo, &generation);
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
    publish_search_history(&ui, &search_prefs.lock().unwrap());
    {
        let weak = ui.as_weak();
        let live = Arc::clone(&live_data);
        let search = Arc::clone(&search_prefs);
        ui.on_open_channel(move |name, url| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.get_player_return().as_str() == "search" {
                let mut search = search.lock().unwrap();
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
                let mut store = live.lock().unwrap();
                if let Some(channel) = find_channel(&store.channels, &name, &url) {
                    let key = channel.key();
                    store.prefs.note_recent(&key);
                    if let Err(error) = store.prefs.save() {
                        log::warn!("live: save failed: {error}");
                    }
                    publish_live(&ui, &store);
                    publish_watch_next(&ui, &store);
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
            let last = LAST_STREAM.lock().ok().and_then(|guard| guard.clone());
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
                    let direction = if delta < 0.0 { "back" } else { "forward" };
                    show(i18n::t(&format!("Seek {direction} 10s")), -1.0);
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
            let channels: Vec<ChannelInfo> = ui.get_channels().iter().collect();
            let names: Vec<(&str, &str)> = channels
                .iter()
                .map(|channel| (channel.name.as_str(), channel.group.as_str()))
                .collect();
            let matches: Vec<ResultCard> = search_matches(&names, &query)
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
        });
    }

    log::info!("startup: renderer tier {renderer}, selected {} ms", t0.elapsed().as_millis());
    let stats = perf::FrameStats::new(Instant::now());
    {
        let stats = Arc::clone(&stats);
        ui.on_note_screen(move |screen| stats.note_screen(&screen));
    }
    let notifier_stats = Arc::clone(&stats);
    if let Err(error) =
        ui.window()
            .set_rendering_notifier(move |state, _api| notifier_stats.record(state))
    {
        // The software renderer does not support notifiers — the overlay then
        // reports identity only, which is itself a data point.
        ui.set_perf_info(format!("{renderer} · notifier unsupported: {error}").into());
    }

    // Remote keys mark the timestamp; the next frame closes the latency loop.
    // They also restart the ambient timer; the home screen reports every key.
    let idle = Arc::new(Mutex::new(idle::Idle::new(Instant::now())));
    {
        let stats = Arc::clone(&stats);
        let idle = Arc::clone(&idle);
        ui.on_note_key(move || {
            stats.note_key();
            idle.lock().unwrap().touch_input(Instant::now());
        });
    }
    {
        let idle = Arc::clone(&idle);
        let weak = ui.as_weak();
        ui.on_home_activity(move || {
            idle.lock().unwrap().touch_input(Instant::now());
            if let Some(ui) = weak.upgrade() {
                ui.set_idle_mode(false);
            }
        });
    }
    {
        let idle = Arc::clone(&idle);
        let weak = ui.as_weak();
        ui.on_home_back(move || {
            if idle.lock().unwrap().back(Instant::now()) {
                if let Some(ui) = weak.upgrade() {
                    ui.set_idle_mode(true);
                }
            }
        });
    }
    log::info!("startup: window+renderer+data {} ms", t0.elapsed().as_millis());

    let weak = ui.as_weak();
    let guide_timer = Arc::clone(&guide_shared);
    let timer = slint::Timer::default();
    // The device's UTC offset can change under us (DST flip, timezone set-
    // ting). Re-read it at minute boundaries — one fat JNI call per minute,
    // never per frame. Sports chips and already-loaded guide rows keep the
    // startup offset until their next load, which is fine for day chips.
    #[cfg_attr(not(target_os = "android"), allow(unused_mut))]
    let mut utc_offset = utc_offset;
    let mut offset_minute: i64 = home::now_seconds().div_euclid(60);
    // 500 ms ticks; the top-bar weather refreshes hourly once fetched and
    // retries every 10 minutes until the first success.
    let mut topbar_tick: u64 = 0;
    // Home widgets: painted now for the first frame, then kept by the timer.
    let h24 = appearance.lock().unwrap().clock_24h;
    widget_hub.tick(&ui, utc_offset, h24);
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
                    utc_offset = android::utc_offset_seconds();
                }
                // Network, Bluetooth and audio changes (wifi toggled in
                // system settings, headphones paired, cable pulled) reach
                // the glyphs within a minute.
                publish_status(&ui);
            }
            let (clock, h24, idle_minutes) = {
                let look = appearance.lock().unwrap();
                (
                    look.clock_label(home::now_seconds(), utc_offset),
                    look.clock_24h,
                    look.idle_minutes,
                )
            };
            {
                // Only home dims, and time spent elsewhere is not idle time.
                let mut idle = idle.lock().unwrap();
                let now = Instant::now();
                if ui.get_screen() != "home" {
                    idle.touch_input(now);
                }
                ui.set_idle_mode(idle.is_idle(now, idle_minutes));
            }
            widget_hub.tick(&ui, utc_offset, h24);
            ui.set_clock_text(clock.into());
            ui.set_date_text(home::date_text(home::now_seconds(), utc_offset).into());
            ui.set_perf_info(stats.snapshot(renderer).into());
            refresh_guide_now(&ui, &guide_timer);
            appearance::shuffle_tick(&ui, &appearance);
            topbar_tick += 1;
            let topbar_due = if TOPBAR_WEATHER_OK.load(Ordering::SeqCst) { 7200 } else { 1200 };
            if topbar_tick.is_multiple_of(topbar_due) {
                begin_topbar_weather(&ui, &topbar_ipwho, &topbar_meteo);
            }
        }
    });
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
        });
        std::mem::forget(player_timer);
    }
    std::mem::forget(timer);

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
                        let first_key = ui.get_streams_results().iter().next().map(|row| row.key.to_string());
                        spawn_streams_art(weak.clone(), cfg.streamx_base_url.clone(), query.clone(), first_key);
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
fn spawn_streams_art(weak: slint::Weak<AppWindow>, base: String, query: String, first_key: Option<String>) {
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
    // Keys saved in Settings apply without a restart; read them here, on the
    // UI thread, so the read never races a save for the database lock.
    let mut cfg = config::RuntimeConfig::clone(&cfg);
    cfg.debrid_key = effective_debrid_key(&cfg, prefs::load_debrid_key());
    cfg.premiumize_key = effective_premiumize_key(&cfg, prefs::load_premiumize_key());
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
fn effective_debrid_key(cfg: &config::RuntimeConfig, saved: Option<String>) -> Option<String> {
    cfg.debrid_key.clone().or(saved)
}

/// Same precedence as `effective_debrid_key`, for Premiumize.
fn effective_premiumize_key(cfg: &config::RuntimeConfig, saved: Option<String>) -> Option<String> {
    cfg.premiumize_key.clone().or(saved)
}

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
}

/// What a validated key says about its account.
struct AccountInfo {
    plan: Option<String>,
}

impl Account {
    /// The screen's `entry-target` value.
    fn target(self) -> &'static str {
        match self {
            Account::TorBox => "torbox",
            Account::Premiumize => "premiumize",
        }
    }

    fn load_key(self) -> Option<String> {
        match self {
            Account::TorBox => prefs::load_debrid_key(),
            Account::Premiumize => prefs::load_premiumize_key(),
        }
    }

    /// `""` signs out.
    fn save_key(self, key: &str) -> Result<(), String> {
        match self {
            Account::TorBox => prefs::save_debrid_key(key),
            Account::Premiumize => prefs::save_premiumize_key(key),
        }
    }

    fn validate(self, key: &str, cfg: &config::RuntimeConfig) -> Result<AccountInfo, String> {
        match self {
            Account::TorBox => debrid::torbox_account(key, cfg).map(|account| AccountInfo {
                plan: account.plan,
            }),
            Account::Premiumize => {
                debrid::premiumize_account(key, cfg).map(|account| AccountInfo {
                    plan: Some(if account.premium { "Premium" } else { "Free" }.to_string()),
                })
            }
        }
    }

    fn checking(self, ui: &AppWindow) -> bool {
        match self {
            Account::TorBox => ui.get_torbox_status() == "checking",
            Account::Premiumize => ui.get_premiumize_status() == "checking",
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
        }
    }

    fn publish_info(self, ui: &AppWindow, info: AccountInfo) {
        match self {
            Account::TorBox => {
                if let Some(plan) = info.plan {
                    ui.set_torbox_plan(plan.into());
                }
            }
            Account::Premiumize => {
                if let Some(plan) = info.plan {
                    ui.set_premiumize_plan(i18n::t(&plan).into());
                }
            }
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
            draft.lock().unwrap().clear();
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
            let mut draft = draft.lock().unwrap();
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
            let key = draft.lock().unwrap().trim().to_string();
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
                    match result.and_then(|info| account.save_key(&key).map(|()| info)) {
                        Ok(info) => {
                            draft.lock().unwrap().clear();
                            account.publish_saved(&ui, Some(&key));
                            account.publish_info(&ui, info);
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
                Ok(()) => account.publish_saved(&ui, None),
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
            draft.lock().unwrap().clear();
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
    }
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
        if let Some(token) = cfg.tmdb_access_token.as_deref() {
            if saved_tmdb.as_deref() != Some(token) {
                if let Err(error) = prefs::save_token(prefs::KEY_TMDB_TOKEN, token) {
                    log::warn!("watchlist: could not save the tmdb token: {error}");
                }
            }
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
fn watch_setup_lines(cfg: &config::RuntimeConfig, tokens: &WatchTokens) -> Vec<(&'static str, String)> {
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
    let tmdb = if tokens.tmdb.is_none() { "Set tmdb-access-token" } else { "Linked" };
    let tvdb = if cfg.tvdb_key.is_none() { "Set tvdb-key (and tvdb-pin)" } else { "Linked" };
    [("trakt", trakt), ("simkl", simkl), ("tmdb", tmdb), ("tvdb", tvdb)]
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
        year: item.year.map(|year| year.to_string()).unwrap_or_default().into(),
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
        lines.into_iter().map(Into::into).collect::<Vec<slint::SharedString>>(),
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
                    let result = handle.join().unwrap_or_else(|_| Err("fetch failed".to_string()));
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
            let hints =
                watch_hint_lines(&errors, watch_setup_lines(&cfg, &tokens), !merged.is_empty());
            if all_failed {
                ui.set_watchlist_message(i18n::t("Couldn’t load your watchlists").into());
            }
            let rows: Vec<WatchRow> = merged.iter().map(watch_row).collect();
            *items.lock().unwrap() = merged;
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
    Token { access: String, refresh: String },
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
            post(Box::new(move |ui: &AppWindow| leave_watchlist_link(ui, &reason)));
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
                        let key = if meta.imdb_id.is_empty() { &meta.id } else { &meta.imdb_id };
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
        if index == 1 { Self::Series } else { Self::Movies }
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
        self.query.lock().unwrap()[tab as usize].as_deref() != Some(query)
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
    tabs.query.lock().unwrap()[tab as usize] = Some(query.clone());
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
                            let key = if meta.imdb_id.is_empty() { meta.id } else { meta.imdb_id };
                            let art = if meta.backdrop.is_empty() { meta.poster } else { meta.backdrop };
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
                    let movie_kind = if detail.r#type.is_empty() { kind } else { detail.r#type };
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
                        year: detail.year.map(|year| year.to_string()).unwrap_or_default().into(),
                        runtime: detail.runtime.into(),
                        rating: rating.into(),
                        genres: detail.genres.join(" · ").into(),
                        director: detail.director.into(),
                        cast: detail.cast.into_iter().take(5).collect::<Vec<_>>().join(", ").into(),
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

/// Enrich the shown detail with a backdrop from TMDb, else TVDB. Failures are
/// logged only: artwork never changes the screen's state.
fn begin_backdrop_fetch(
    weak: slint::Weak<AppWindow>,
    cfg: Arc<config::RuntimeConfig>,
    generation: Arc<AtomicU64>,
    request: u64,
    tmdb_id: Option<u64>,
    imdb_id: String,
) {
    std::thread::spawn(move || {
        let (source, url) = match tmdb_id {
            Some(id) if cfg.tmdb_key.is_some() => (
                "tmdb",
                tmdb::movie_artwork(&cfg, id).map(|art| art.backdrop),
            ),
            _ if cfg.tvdb_key.is_some() && !imdb_id.is_empty() => {
                ("tvdb", tvdb::artwork_for_imdb(&cfg, &imdb_id))
            }
            _ => ("none", Ok(String::new())),
        };
        let bytes = url.and_then(|url| {
            if url.is_empty() {
                Ok(None)
            } else {
                fetch_artwork(&url).map(Some)
            }
        });
        let bytes = match bytes {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                log::info!("detail: backdrop from none");
                return;
            }
            Err(error) => {
                log::warn!("detail: backdrop from none ({source}: {error})");
                return;
            }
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
    if !config::is_allowed_base_url(url) {
        return Err("artwork URL is not HTTPS".into());
    }
    let response = home::client()?
        .get(url)
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| format!("artwork request failed: {error}"))?;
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
            })
            .into(),
        })
        .collect()
}

/// Sports day chips: today, tomorrow and the next two local days.
fn sports_days_model(now: i64, utc_offset: i64) -> Vec<SportsDay> {
    const WEEKDAYS: [&str; 7] = [
        "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday",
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

/// Show just the wall-clock part of an ISO timestamp ("2026-12-23T15:00:00"
/// -> "15:00"); anything else passes through trimmed.
fn time_label(start: &str) -> String {
    let trimmed = start.trim();
    if let Some(pos) = trimmed.find('T') {
        let short: String = trimmed[pos + 1..].chars().take(5).collect();
        if short.len() == 5 && short.contains(':') {
            return short;
        }
    }
    trimmed.to_string()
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
                Ok(episodes) if episodes.is_empty() => {
                    ui.set_podcast_detail_state("empty".into())
                }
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
    *PENDING_SUBTITLE.lock().unwrap() = path;
}

/// Take the pending subtitle path — attaching consumes it.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn take_pending_subtitle() -> Option<String> {
    PENDING_SUBTITLE.lock().unwrap().take()
}

/// Peek without consuming (engine-capability checks).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn has_pending_subtitle() -> bool {
    PENDING_SUBTITLE.lock().unwrap().is_some()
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
                Ok(items) if items.is_empty() => {
                    ui.set_subtitle_detail_state("empty".into())
                }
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
                                detail: format!("{format} · {size} · {downloads}{verified}")
                                    .into(),
                            }
                        })
                        .collect();
                    if rows.is_empty() {
                        ui.set_subtitle_detail_state("empty".into());
                    } else {
                        *selection.lock().unwrap() =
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
) {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    *loaded.lock().unwrap() = date.clone();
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
                            let name = if event.name.trim().is_empty() {
                                format!("{} vs {}", event.home, event.away)
                            } else {
                                event.name
                            };
                            if name.trim().is_empty() {
                                return None;
                            }
                            let mut facts: Vec<&str> = Vec::new();
                            for fact in [
                                event.sport.as_str(),
                                event.league.as_str(),
                                event.score.as_str(),
                                event.status.as_str(),
                            ] {
                                let fact = fact.trim();
                                if !fact.is_empty() {
                                    facts.push(fact);
                                }
                            }
                            Some(SportsEvent {
                                name: name.into(),
                                detail: facts.join(" · ").into(),
                                when: time_label(&event.start_time).into(),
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
        status.set_network_limited(network.map_or(false, |code| code & 16 != 0));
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
fn publish_topbar(ui: &AppWindow, forecast: &weather::Forecast) {
    let status = ui.global::<WeatherStatus>();
    let current = &forecast.current;
    status.set_temp(format!("{:.0}°", current.temp_c).into());
    status.set_glyph(weather::glyph(current.code, current.is_day == 1).into());
    status.set_label(i18n::t(weather::describe(current.code)).into());
    status.set_ready(true);
}

/// One top-bar weather fetch on a worker thread: locate + current conditions
/// into the WeatherStatus global. Fat and rare: at startup, then hourly from
/// the overlay timer (10-minute retries until the first success).
fn begin_topbar_weather(ui: &AppWindow, ipwho: &str, meteo: &str) {
    if TOPBAR_WEATHER_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return;
    }
    let weak = ui.as_weak();
    let ipwho = ipwho.to_string();
    let meteo = meteo.to_string();
    std::thread::spawn(move || {
        let result = (|| -> Result<weather::Forecast, String> {
            let location = locate::Locate::new(&ipwho).current()?;
            if !location.success
                || !location.latitude.is_finite()
                || !location.longitude.is_finite()
            {
                return Err("Couldn’t find your location".to_string());
            }
            weather::Weather::new(&meteo).forecast(location.latitude, location.longitude)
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
                Ok(forecast) => {
                    let temp = forecast.current.temp_c;
                    log::info!("topbar weather: {:.0}°C code {}", temp, forecast.current.code);
                    publish_topbar(&ui, &forecast);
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
) {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_weather_state("loading".into());
    ui.set_weather_error("".into());
    let weak = ui.as_weak();
    let ipwho = ipwho.to_string();
    let meteo = meteo.to_string();
    let generation = Arc::clone(generation);
    std::thread::spawn(move || {
        let result = (|| -> Result<(String, String, weather::Forecast), String> {
            let location = locate::Locate::new(&ipwho).current()?;
            if !location.success || !location.latitude.is_finite() || !location.longitude.is_finite()
            {
                return Err(if location.message.is_empty() {
                    "Couldn’t find your location".to_string()
                } else {
                    location.message
                });
            }
            let forecast = weather::Weather::new(&meteo).forecast(location.latitude, location.longitude)?;
            let city = if !location.city.trim().is_empty() {
                location.city.trim().to_string()
            } else if !location.region.trim().is_empty() {
                location.region.trim().to_string()
            } else {
                location.country.trim().to_string()
            };
            let mut region = String::new();
            if !location.region.trim().is_empty() && location.region.trim() != city {
                region.push_str(location.region.trim());
            }
            if !location.country.trim().is_empty() && location.country.trim() != city {
                if !region.is_empty() {
                    region.push_str(", ");
                }
                region.push_str(location.country.trim());
            }
            Ok((city, region, forecast))
        })();
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok((city, region, forecast)) => {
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
                            WeatherDay {
                                label: label.into(),
                                condition: i18n::t(weather::describe(daily.code[i])).into(),
                                high: format!("{:.0}°", daily.max_c[i]).into(),
                                low: i18n::t1("Low {}°", format_args!("{:.0}", daily.min_c[i])).into(),
                            }
                        })
                        .collect();
                    let current = &forecast.current;
                    ui.set_weather_city(city.into());
                    ui.set_weather_region(region.into());
                    ui.set_weather_temp(format!("{:.0}°", current.temp_c).into());
                    ui.set_weather_condition(i18n::t(weather::describe(current.code)).into());
                    let feels = format_args!("{:.0}", current.feels_c);
                    ui.set_weather_feels(i18n::t1("Feels like {}°", feels).into());
                    ui.set_weather_humidity(i18n::t1("Humidity {}%", current.humidity).into());
                    let wind = format_args!("{:.0}", current.wind_kmh);
                    ui.set_weather_wind(i18n::t1("Wind {} km/h", wind).into());
                    ui.set_weather_forecast(ModelRc::new(VecModel::from(rows)));
                    ui.set_weather_state("content".into());
                    // Keep the top-bar chip in sync with the screen fetch.
                    publish_topbar(&ui, &forecast);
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
        let filter = if query.is_empty() { None } else { Some(query.as_str()) };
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
                    let logo_urls: Vec<String> = items.iter().map(|station| station.logo.clone()).collect();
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
    /// The favorite focused on the home favorites row (name, url); it pins to
    /// the front of the Watch Next shelf while row 0 holds focus. Cleared as
    /// soon as focus leaves the row.
    watch_lead: Option<(String, String)>,
    /// Stream URL -> `catchup-source` template, for channels that have one.
    catchup: HashMap<String, String>,
    /// Stream URL -> `tvg-logo` URL, for channels that have one.
    logos: HashMap<String, String>,
}
type SharedLive = Arc<Mutex<LiveData>>;

fn publish_search_history(ui: &AppWindow, search: &prefs::SearchPrefs) {
    let rows: Vec<slint::SharedString> = search.recent.iter().map(|query| query.as_str().into()).collect();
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

/// Playlist source: launch extra, else the last one that loaded, else the
/// default. An empty or unsafe saved value counts as unset.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn resolve_playlist_url(extra: Option<String>, saved: Option<String>) -> String {
    extra
        .or_else(|| saved.filter(|url| config::is_allowed_fetch_url(url)))
        .unwrap_or_else(|| home::INDEX_URL.to_string())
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
fn find_channel<'a>(channels: &'a [live::Channel], name: &str, url: &str) -> Option<&'a live::Channel> {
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
    publish_favorite_dock(ui, data);
}

/// Publish the Favorites dock (row 0 of the home focus grid) from the persisted
/// favorite keys. Empty when no favorites exist; content otherwise. This is a
/// derived view of already-loaded data, so it never errors.
fn publish_favorite_dock(ui: &AppWindow, data: &LiveData) {
    let favorite_keys: std::collections::HashSet<String> =
        data.prefs.favorites.iter().cloned().collect();
    let favorites: Vec<WatchNextItem> = data
        .channels
        .iter()
        .filter(|channel| favorite_keys.contains(&channel.key()))
        .map(watch_item)
        .collect();
    let state = if favorites.is_empty() { "empty" } else { "content" };
    ui.set_favorite_dock(ModelRc::new(VecModel::from(favorites)));
    ui.set_favorite_dock_state(state.into());
    ui.set_favorite_dock_error("".into());
}

/// One card for the home rails. Progress stays 0 for live channels: a
/// broadcast stream has no resumable position, and the card hides the bar at
/// 0, so the rails never fake continue-watching state.
fn watch_item(channel: &live::Channel) -> WatchNextItem {
    WatchNextItem {
        name: channel.name.clone().into(),
        group: channel.group.clone().into(),
        url: channel.url.clone().into(),
        id: channel.id.clone().into(),
        progress: 0.0,
    }
}

/// The Watch Next shelf rows: the focused favorite first while row 0 leads
/// (so the shelf relates to what the user is pointing at), then the persisted
/// recents, most recent first, capped at 6. The lead is skipped in the recents
/// pass so it never appears twice.
fn watch_next_items(data: &LiveData) -> Vec<WatchNextItem> {
    let lead = data
        .watch_lead
        .as_ref()
        .and_then(|(name, url)| find_channel(&data.channels, name, url));
    let lead_key = lead.map(|channel| channel.key());
    let mut items: Vec<WatchNextItem> = Vec::with_capacity(6);
    if let Some(channel) = lead {
        items.push(watch_item(channel));
    }
    let room = 6 - items.len();
    items.extend(
        recent_channels(data)
            .filter(|channel| lead_key.as_deref() != Some(channel.key().as_str()))
            .take(room)
            .map(watch_item),
    );
    items
}

/// The persisted recents still in the playlist, most recent first.
fn recent_channels(data: &LiveData) -> impl Iterator<Item = &live::Channel> {
    data.prefs
        .recents
        .iter()
        .filter_map(|key| data.channels.iter().find(|channel| &channel.key() == key))
}

/// Publish the Watch Next shelf (row 1). Like the Favorites dock, it is a
/// derived view of already-loaded data, so it never errors.
fn publish_watch_next(ui: &AppWindow, data: &LiveData) {
    let watch_next = watch_next_items(data);
    let state = if watch_next.is_empty() { "empty" } else { "content" };
    ui.set_watch_next(ModelRc::new(VecModel::from(watch_next)));
    ui.set_watch_next_state(state.into());
    ui.set_watch_next_error("".into());
}

/// Fetch the channel row off the UI thread and land one of the four states.
/// A retry reuses exactly this path, so the error state can never get stuck.
fn load_channels(ui: &AppWindow, index_url: &str, limit: usize, live: &SharedLive) {
    ui.set_channel_state("loading".into());
    ui.set_channel_error("".into());
    ui.set_watch_next_state("loading".into());
    ui.set_watch_next_error("".into());
    let weak = ui.as_weak();
    let url = index_url.to_string();
    let data = Arc::clone(live);
    std::thread::spawn(move || {
        let result = home::fetch_playlist(&url, limit);
        // Parsing the 31k-channel playlist allocates a transient map per entry;
        // the kept 400 channels are small, so hand the freed pages back now
        // instead of carrying ~45 MB of retained native heap while idle.
        perf::purge_heap();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(playlist) if playlist.channels.is_empty() => {
                    ui.set_channel_state("empty".into());
                    ui.set_watch_next_state("empty".into());
                    ui.set_favorite_dock_state("empty".into());
                    ui.set_favorite_dock_error("".into());
                    ui.set_favorite_dock(ModelRc::new(VecModel::from(Vec::<WatchNextItem>::new())));
                }
                Ok(playlist) => {
                    // Only a playlist that loaded is remembered, so a bad
                    // override never sticks. The default is stored as unset,
                    // so an app update can still move it.
                    let remember = if url == home::INDEX_URL { "" } else { url.as_str() };
                    if let Err(error) = prefs::save_string("playlist", remember) {
                        log::warn!("playlist: could not save url: {error}");
                    }
                    // The playlist header names its guide; a launch extra
                    // already set guide-source and wins.
                    if ui.get_guide_source().is_empty() {
                        if let Some(guide) = playlist.guides.first() {
                            ui.set_guide_source(guide.as_str().into());
                        }
                    }
                    // Only absolute templates can be opened on their own;
                    // append-style query suffixes are not supported.
                    let catchup: HashMap<String, String> = playlist
                        .channels
                        .iter()
                        .filter_map(|channel| {
                            let source = channel.catchup_source.as_ref().filter(|source| source.contains("://"))?;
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
                    let mut store = data.lock().unwrap();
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
                    let logo_urls: Vec<Option<String>> = store.channels.iter().take(24).map(|channel| store.logos.get(channel.url.as_str()).cloned()).collect();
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
                    // Watch Next (row 1) is the recents-backed top shelf; it
                    // shows what was actually watched, never a copy of the
                    // playlist rows below it.
                    publish_watch_next(&ui, &store);
                    publish_live(&ui, &store);
                    ui.set_channel_state("content".into());
                }
                Err(error) => {
                    log::warn!("channel fetch failed: {error}");
                    ui.set_channel_error(error.clone().into());
                    ui.set_channel_state("error".into());
                    ui.set_watch_next_error(error.into());
                    ui.set_watch_next_state("error".into());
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
    blocks: Vec<guide::Block>,
    /// Read for each channel's catch-up support.
    live: SharedLive,
}
type SharedGuide = Arc<Mutex<GuideCache>>;

/// Load the guide on the Guide screen's first visit (or when its source
/// changed). A load already in flight or current data is left alone.
fn ensure_guide_loaded(ui: &AppWindow, shared: &SharedGuide, utc_offset: i64, xml_cap: u64) {
    if ui.get_guide_state().as_str() == "loading" {
        return;
    }
    let source = ui.get_guide_source().to_string();
    let current = {
        let cache = shared.lock().unwrap();
        ui.get_guide_state().as_str() == "content" && cache.source == source
    };
    if !current {
        load_guide(ui, shared, utc_offset, xml_cap);
    }
}

/// Fetch and parse the guide off the UI thread, then land exactly one of the
/// four states. The source is the playlist header's guide link (or a launch
/// extra). A retry reuses exactly this path.
fn load_guide(ui: &AppWindow, shared: &SharedGuide, utc_offset: i64, xml_cap: u64) {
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
    ui.set_guide_state("loading".into());
    ui.set_guide_error("".into());
    ui.set_guide_hint("".into());
    log::info!("guide: loading {} channels from {source}", channels.len());
    let weak = ui.as_weak();
    let shared = Arc::clone(shared);
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let result = home::fetch_guide(&source, xml_cap)
            .map(|xml| {
                log::info!("guide: fetched {} chars in {} ms", xml.len(), started.elapsed().as_millis());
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
            match result {
                Ok(rows) if rows.is_empty() => {
                    ui.set_guide_state("empty".into());
                    ui.set_guide_hint(
                        i18n::t("No programmes for your channels in this guide").into(),
                    );
                }
                Ok(rows) => {
                    let now = home::now_seconds();
                    let layout = guide::layout(&rows, now, utc_offset);
                    let live = Arc::clone(&shared.lock().unwrap().live);
                    let mut guide_logos: Vec<(usize, String, String)> = Vec::new();
                    let row_entries: Vec<GuideRow> = {
                        let live = live.lock().unwrap();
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
                                        guide::catchup_target(source, block.start, block.stop, now).is_some()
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
                    let program_entries: Vec<GuideProgram> = layout
                        .blocks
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
                        .collect();
                    let axis: Vec<slint::SharedString> =
                        layout.axis.iter().map(|label| label.as_str().into()).collect();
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
                    let mut cache = shared.lock().unwrap();
                    cache.source = source;
                    cache.window_start = guide::window_start(now);
                    cache.minute = now / 60;
                    cache.blocks = layout.blocks;
                }
                Err(error) => {
                    log::warn!("guide fetch failed: {error}");
                    ui.set_guide_error(error.as_str().into());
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

/// Once a minute, move the now-line. The programme blocks stay as loaded;
/// re-entering the Guide reloads them.
fn refresh_guide_now(ui: &AppWindow, shared: &SharedGuide) {
    if ui.get_guide_state().as_str() != "content" {
        return;
    }
    let now = home::now_seconds();
    let x = {
        let mut cache = shared.lock().unwrap();
        if now / 60 == cache.minute {
            return;
        }
        cache.minute = now / 60;
        ((now - cache.window_start) as f32 * guide::PX_PER_SECOND)
            .clamp(0.0, guide::WINDOW_SECONDS as f32 * guide::PX_PER_SECOND)
    };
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
            apps_cache.lock().unwrap().clear();
            ui.set_apps(ModelRc::new(VecModel::from(Vec::<AppInfo>::new())));
            ui.set_apps_all_hidden(false);
            ui.set_apps_state("empty".into());
        }
        Ok(apps) => {
            let ordered = {
                let settings = settings.lock().unwrap();
                settings.apply_order(apps)
            };
            *apps_cache.lock().unwrap() = ordered.clone();
            publish_apps(ui, &ordered, &settings.lock().unwrap());
        }
        Err(error) => {
            log::warn!("app query failed: {error}");
            ui.set_apps_error(error.into());
            ui.set_apps_state("error".into());
        }
    }
}

/// Publish the app grid from the installed (package, label) list: hidden apps,
/// names, icons and folders applied, then the launcher icons filled in as their
/// fetches complete. An empty list leaves the state alone (still loading, or
/// nothing installed).
fn publish_apps(ui: &AppWindow, apps: &[(String, String)], settings: &launcher::LauncherSettings) {
    if apps.is_empty() {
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
    ui.set_apps_state(if entries.is_empty() { "empty" } else { "content" }.into());
    ui.set_apps(ModelRc::new(VecModel::from(entries)));
    // Home shows the first two rows of the same grid (tvOS: the app grid IS
    // the home centerpiece); cloned rows get the same icon deliveries below.
    let home: Vec<AppInfo> = ui
        .get_apps()
        .iter()
        .take(HOME_APP_ROWS * HOME_APP_COLUMNS)
        .collect();
    ui.set_home_apps(ModelRc::new(VecModel::from(home)));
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
/// The first HOME_APP_ROWS * HOME_APP_COLUMNS plain-app tiles mirror onto the
/// home grid, so the same delivery patches that model too (guarded by the
/// package: a republish between request and delivery can never misplace it).
fn set_app_icon(
    ui: &AppWindow,
    index: usize,
    member: Option<usize>,
    package: &str,
    image: slint::Image,
) {
    if member.is_none() && index < HOME_APP_ROWS * HOME_APP_COLUMNS {
        let home = ui.get_home_apps();
        if let Some(mut tile) = home.row_data(index) {
            if tile.package == package && !tile.is_folder {
                tile.icon = image.clone();
                tile.has_icon = true;
                home.set_row_data(index, tile);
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
            if let Some(mut app) = tile.members.row_data(member) {
                if app.package == package {
                    app.icon = image;
                    app.has_icon = true;
                    tile.members.set_row_data(member, app);
                }
            }
        }
    }
}

/// The Android entry point: NativeActivity hands us the app handle, Slint
/// takes over the event loop from there (official Slint Android pattern).
#[cfg(target_os = "android")]
#[no_mangle]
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
    log::info!("startup: slint android init {} ms", process_start.elapsed().as_millis());
    android::init(vm, activity);
    log::info!("startup: jni bridge {} ms", process_start.elapsed().as_millis());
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
    create_ui(&index_url, guide_url.as_deref(), renderer.as_deref()).run().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_falls_back_to_fuzzy_only_on_an_exact_miss() {
        let channels = [("BBC News", "UK"), ("Sky Sports", "Sport")];
        assert_eq!(search_matches(&channels, "bbc"), vec![(0, false)]);
        assert_eq!(search_matches(&channels, "bbc newz"), vec![(0, true)]);
        assert!(search_matches(&channels, "zz").is_empty(), "too short for fuzzy");
        assert!(search_matches(&channels, "").is_empty());
        assert!(search_matches(&[], "bbc newz").is_empty());
    }

    #[test]
    fn playlist_url_prefers_extra_then_saved_then_default() {
        let extra = Some("http://a/1.m3u".to_string());
        let saved = Some("http://b/2.m3u".to_string());
        assert_eq!(resolve_playlist_url(extra, saved.clone()), "http://a/1.m3u");
        assert_eq!(resolve_playlist_url(None, saved), "http://b/2.m3u");
        assert_eq!(resolve_playlist_url(None, Some(String::new())), home::INDEX_URL);
        assert_eq!(resolve_playlist_url(None, None), home::INDEX_URL);
    }

    #[test]
    fn player_frame_size_uses_logical_window_pixels() {
        // 4K TV at density 4 reports 960x540 logical, matching the old fixed size.
        assert_eq!(player_frame_size(3840, 2160, 4.0), (960, 540));
        assert_eq!(player_frame_size(3840, 2160, 2.0), (1920, 1080));
        // Odd logical dimensions round down to even; tiny/zero windows fall back.
        assert_eq!(player_frame_size(1921, 1081, 1.0), (1920, 1080));
        assert_eq!(player_frame_size(0, 0, 1.0), (FALLBACK_FRAME_WIDTH, FALLBACK_FRAME_HEIGHT));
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
        assert_eq!((MovieTab::from_index(0).kind(), MovieTab::from_index(1).kind()), ("movie", "series"));
        assert_eq!(
            request_line_of("series", "office"),
            "GET /search?q=office&type=series&skip=0 HTTP/1.1"
        );
        assert_eq!(
            request_line_of("movie", "heat"),
            "GET /search?q=heat&type=movie&skip=0 HTTP/1.1"
        );
        assert_eq!(request_line_of("series", ""), "GET /catalog/series/top?skip=0 HTTP/1.1");
    }

    #[test]
    fn a_tab_is_refetched_only_when_the_query_moved_on() {
        let tabs = MovieTabs::default();
        assert!(tabs.needs_fetch(MovieTab::Series, ""));
        tabs.query.lock().unwrap()[MovieTab::Series as usize] = Some("office".into());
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
            ui.window().dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            ui.window().dispatch_event(WindowEvent::KeyReleased { text: key.into() });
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
        // Down to the last row: the only system row.
        for _ in 0..40 {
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

    /// The weather chip and the control panel: UP from a bare home grid
    /// reaches the chip, OK opens the panel, the panel navigates, BACK closes
    /// it with the chip still focused, and DOWN returns to the content rows.
    #[test]
    fn dpad_opens_the_control_panel_from_the_weather_chip() {
        use slint::platform::{Key, WindowEvent};
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        let press = |key: Key| {
            ui.window().dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            ui.window().dispatch_event(WindowEvent::KeyReleased { text: key.into() });
            slint::platform::update_timers_and_animations();
        };
        ui.set_launcher_show_clock(true);
        let status = ui.global::<WeatherStatus>();
        status.set_ready(true);
        status.set_temp("22°".into());
        status.set_glyph("w-clear-day".into());
        slint::platform::update_timers_and_animations();

        // Cold start: row 2. UP walks toward row 0 (nothing loaded yet).
        press(Key::UpArrow);
        // UP from the top row focuses the top-bar menu, and one more UP
        // crosses the shared top strip to the status chip.
        press(Key::UpArrow);
        press(Key::UpArrow);
        press(Key::UpArrow);
        press(Key::Return);
        assert!(ui.get_control_open());
        assert_eq!(ui.get_control_focus(), 0);
        // The panel is a single focus column.
        press(Key::DownArrow);
        assert_eq!(ui.get_control_focus(), 1);
        // Arrow keys inside never leak into the grid (the dock would move).
        press(Key::DownArrow);
        assert_eq!(ui.get_control_focus(), 2);
        press(Key::Back);
        assert!(!ui.get_control_open());
        // The chip still holds focus: OK reopens the panel.
        press(Key::Return);
        assert!(ui.get_control_open());
        press(Key::Back);
        // DOWN from the chip hands focus back to the content rows; the panel
        // stays closed while the grid moves.
        press(Key::DownArrow);
        press(Key::Return);
        assert!(!ui.get_control_open());
    }

    #[test]
    fn menu_model_covers_every_destination_once() {
        let menu = menu_entries();
        assert_eq!(
            menu.iter().map(|(tab, _)| *tab).collect::<Vec<_>>(),
            ["WATCH", "LISTEN", "DISCOVER", "SYSTEM"]
        );
        // The dropdown rows: five watch entries at most (dropdown height).
        assert_eq!(menu[0].1.len(), 5);
        assert_eq!(menu[1].1.len(), 2);
        assert_eq!(menu[2].1.len(), 4);
        assert_eq!(menu[3].1.len(), 2);
        // Every destination names an in-app screen, and no screen repeats.
        let mut screens: Vec<&str> = Vec::new();
        for (_, items) in &menu {
            for (label, screen) in items {
                assert!(!label.is_empty());
                assert!(screens.iter().all(|seen| *seen != *screen), "{screen}");
                screens.push(screen);
            }
        }
        assert_eq!(screens.len(), 13);
    }

    /// The top-bar menu end to end on the real screen: UP from the top row
    /// focuses the tabs, OK drops the list, LEFT/RIGHT switch categories,
    /// OK opens the sub-screen, BACK closes without leaving home.
    #[test]
    fn dpad_drives_the_top_bar_menu() {
        use slint::platform::{Key, WindowEvent};
        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        publish_menu(&ui);
        // Wire the screen switch the same way create_ui does.
        {
            let weak = ui.as_weak();
            ui.on_menu_activate(move |tab, slot| {
                let menu = menu_entries();
                let (_, items) = &menu[tab as usize];
                let (_, screen) = &items[slot as usize];
                weak.unwrap().set_screen((*screen).into());
            });
        }
        let press = |key: Key| {
            ui.window().dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            ui.window().dispatch_event(WindowEvent::KeyReleased { text: key.into() });
            slint::platform::update_timers_and_animations();
        };
        press(Key::UpArrow);
        press(Key::UpArrow);
        assert!(ui.get_menu_focus());
        assert!(!ui.get_menu_open());
        // OK drops the list; the first Watch row is Live TV.
        press(Key::Return);
        assert!(ui.get_menu_open());
        assert_eq!(ui.get_menu_tab(), 0);
        assert_eq!(ui.get_menu_item_focus(), 0);
        // RIGHT switches to LISTEN with the cursor reset.
        press(Key::RightArrow);
        assert_eq!(ui.get_menu_tab(), 1);
        assert_eq!(ui.get_menu_item_focus(), 0);
        // DOWN walks to the second Listen row, then OK opens Podcasts.
        press(Key::DownArrow);
        assert_eq!(ui.get_menu_item_focus(), 1);
        press(Key::Return);
        assert!(!ui.get_menu_open());
        assert_eq!(ui.get_screen(), "podcasts");
        // BACK from the sub-screen returns home; the menu stays closed.
        ui.set_screen("home".into());
        press(Key::Back);
        assert_eq!(ui.get_screen(), "home");
        assert!(!ui.get_menu_focus());
        // BACK with the dropdown open only closes it.
        press(Key::UpArrow);
        press(Key::Return);
        assert!(ui.get_menu_open());
        press(Key::Back);
        assert!(!ui.get_menu_open());
        assert!(ui.get_menu_focus());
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
            watch_sources(cfg, tokens).iter().map(WatchSource::name).collect()
        };
        assert!(names(&cfg, &tokens).is_empty());
        assert_eq!(linkable_providers(&cfg, &tokens, &[]), ["trakt", "simkl"]);

        tokens.trakt = Some("a".into());
        tokens.tmdb = Some("b".into());
        cfg.tvdb_key = Some("v".into());
        assert_eq!(names(&cfg, &tokens), ["trakt", "tmdb", "tvdb"]);
        assert_eq!(linkable_providers(&cfg, &tokens, &[]), ["simkl"]);
        // A failing token is offered again.
        assert_eq!(linkable_providers(&cfg, &tokens, &["trakt"]), ["trakt", "simkl"]);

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
        let setup = || vec![("trakt", "trakt: linked".to_string()), ("tmdb", "tmdb: set x".to_string())];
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
        assert_eq!((row.provider.as_str(), row.title.as_str()), ("tmdb", "Heat"));
        assert_eq!((row.year.as_str(), row.kind.as_str()), ("", "movie"));
        assert_eq!(simkl_step(simkl::Poll::SlowDown), LinkStep::Wait(5));
        assert_eq!(trakt_step(trakt::Poll::Pending), LinkStep::Wait(0));
        assert!(matches!(trakt_step(trakt::Poll::Denied), LinkStep::Failed(_)));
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
    fn time_and_duration_labels_format_compactly() {
        assert_eq!(time_label("2026-12-23T15:00:00"), "15:00");
        assert_eq!(time_label("  "), "");
        assert_eq!(duration_text(0), "0s");
        assert_eq!(duration_text(45_000), "45s");
        assert_eq!(duration_text(125_000), "2:05");
        assert_eq!(duration_text(3_725_000), "1:02:05");
        assert_eq!(size_text(87_708), "86 KB");
        assert_eq!(size_text(1_258_291), "1.2 MB");
        assert_eq!(size_text(512), "512 B");
        assert_eq!(weekday_short_from_iso("2026-12-25"), "Fri");
        assert_eq!(theme_options().len(), 3);
    }
}

#[cfg(test)]
mod account_tests {
    use super::*;

    #[test]
    fn launch_keys_beat_the_saved_ones() {
        let mut cfg = config::RuntimeConfig::load();
        cfg.debrid_key = Some("extra".to_string());
        cfg.premiumize_key = Some("pm-extra".to_string());
        let saved = Some("saved".to_string());
        assert_eq!(effective_debrid_key(&cfg, saved.clone()).as_deref(), Some("extra"));
        assert_eq!(effective_premiumize_key(&cfg, saved.clone()).as_deref(), Some("pm-extra"));
        cfg.debrid_key = None;
        cfg.premiumize_key = None;
        assert_eq!(effective_debrid_key(&cfg, saved.clone()).as_deref(), Some("saved"));
        assert_eq!(effective_premiumize_key(&cfg, saved).as_deref(), Some("saved"));
        assert_eq!(effective_debrid_key(&cfg, None), None);
        assert_eq!(effective_premiumize_key(&cfg, None), None);
    }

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
