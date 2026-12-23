//! HighTV — the pure-Rust Android TV launcher.
//!
//! R3: the premium home screen. The engine runs in-process (demo playlist
//! until the network layer lands), the focus grid lives in the markup, and
//! the perf overlay now measures key→frame latency — the focus-feel gate.

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
mod player;
mod debrid;
mod guide;
mod home;
mod launcher;
mod live;
mod locate;
mod perf;
mod podcasts;
mod prefs;
mod radio;
mod streamx;
mod sports_api;
mod subtitles;
mod theme;
mod tmdb;
mod torrent;
mod weather;
mod youtube;
mod config;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::{BackendSelector, ComponentHandle, Model, ModelRc, VecModel};

slint::include_modules!();

/// The live window, for Rust code outside `create_ui` (the player's media
/// session) that needs to read or change UI state.
static WINDOW: std::sync::OnceLock<slint::Weak<AppWindow>> = std::sync::OnceLock::new();

pub(crate) fn window() -> Option<AppWindow> {
    WINDOW.get()?.upgrade()
}

/// The default playlist source, re-exported for the desktop entry.
pub use home::INDEX_URL;

/// The logical frame size used for software video rendering when the Slint
/// window size is not available yet (0x0 before first layout or in tests).
const FALLBACK_FRAME_WIDTH: i32 = 960;
const FALLBACK_FRAME_HEIGHT: i32 = 540;

/// A Dock tile entry: the Rust-owned single source for the home dock's labels,
/// in-app screen destinations and external package launches.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DockEntry {
    label: &'static str,
    /// In-app screen name; empty when the tile launches `package`.
    screen: &'static str,
    /// Android package to launch; empty for in-app screens.
    package: String,
}

impl DockEntry {
    fn screen(label: &'static str, screen: &'static str) -> Self {
        Self { label, screen, package: String::new() }
    }
}

/// The home dock, in display order (12 tiles scroll in a 7-tile viewport).
fn dock_entries() -> Vec<DockEntry> {
    vec![
        DockEntry::screen("Live TV", "live"),
        DockEntry::screen("Guide", "guide"),
        DockEntry::screen("Radio", "radio"),
        DockEntry::screen("Movies", "movies"),
        DockEntry::screen("Podcasts", "podcasts"),
        DockEntry::screen("Sports", "sports"),
        DockEntry::screen("Weather", "weather"),
        DockEntry::screen("Subtitles", "subtitles"),
        DockEntry::screen("Search", "search"),
        DockEntry::screen("Apps", "apps"),
        DockEntry::screen("Launcher", "launcher-settings"),
        DockEntry::screen("Settings", "settings"),
    ]
}

/// Convert the logical window size to the software video frame size: Slint's
/// logical pixels (physical / scale factor), rounded to even dimensions so
/// RGBA rows and YUV chroma stay aligned, with a safe fallback.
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
    (
        even(physical_width as f32 / scale, FALLBACK_FRAME_WIDTH),
        even(physical_height as f32 / scale, FALLBACK_FRAME_HEIGHT),
    )
}

/// Renderer ladder: Skia first (premium), femtovg next, then software.
/// `preferred` (from a launch extra) pins one tier first for measurements.
/// Returns the name of the tier that was actually selected.
fn select_renderer(preferred: Option<&str>) -> &'static str {
    let tiers = ["skia", "femtovg", "software"];
    let mut order: Vec<&str> = Vec::with_capacity(3);
    if let Some(name) = preferred {
        if tiers.contains(&name) {
            order.push(name);
        }
    }
    for name in tiers {
        if !order.contains(&name) {
            order.push(name);
        }
    }
    for name in order {
        if BackendSelector::new().renderer_name(name.into()).select().is_ok() {
            return match name {
                "skia" => "skia",
                "femtovg" => "femtovg",
                "software" => "software",
                _ => "default",
            };
        }
    }
    "default"
}

/// Mirror the persisted launcher settings into the window. Used at startup
/// and after every successful toggle/retry.
fn apply_launcher(ui: &AppWindow, settings: &launcher::LauncherSettings) {
    ui.set_launcher_mini_dock(settings.mini_dock);
    ui.set_launcher_columns(settings.app_columns);
    ui.set_launcher_show_clock(settings.show_clock);
    ui.set_launcher_show_brand(settings.show_brand);
    ui.set_launcher_show_widgets(settings.show_widgets);
}

/// Create the window, load the engine data, wire instrumentation, and start
/// the overlay/clock timer. `index_url` is the playlist source: the default
/// iptv-org index, or whatever an `index-url` launch extra names. `guide_url`
/// overrides the guide link the playlist header names.
pub fn create_ui(index_url: &str, guide_url: Option<&str>, preferred_renderer: Option<&str>) -> AppWindow {
    let t0 = Instant::now();
    let ui = AppWindow::new().expect("the HighTV window could not be created");
    let _ = WINDOW.set(ui.as_weak());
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
    // Theme: explicit request (launch extra / env) wins and is saved to redb;
    // otherwise the saved preference, otherwise Cinematic. Applied before any
    // content renders so no frame ever shows the wrong palette.
    let (theme_id, theme_explicit) = theme::resolve(config.theme_request.as_deref(), prefs::load_theme());
    if theme_explicit {
        if let Err(err) = prefs::save_theme(theme_id) {
            log::warn!("theme: could not save preference: {err}");
        }
    }
    theme::apply(&ui, theme_id);
    log::info!("startup: theme {} (explicit={theme_explicit})", theme_id.as_str());
    let dock = dock_entries();
    let dock_model: Vec<DockItem> = dock
        .iter()
        .map(|entry| DockItem {
            label: entry.label.into(),
            screen: entry.screen.into(),
            package: entry.package.as_str().into(),
        })
        .collect();
    ui.set_dock_items(ModelRc::new(VecModel::from(dock_model)));
    let dock_for_callback = dock.clone();
    ui.on_activate_dock(move |index| activate_dock(index, &dock_for_callback));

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

    // Settings: theme list + current selection. Select applies immediately
    // and persists in redb; a failed save lands the error state.
    ui.set_settings_themes(ModelRc::new(VecModel::from(theme_options())));
    ui.set_settings_selected_id(theme_id.as_str().into());
    let theme_index_of = |id: theme::ThemeId| {
        theme::ThemeId::ALL.iter().position(|theme| *theme == id).unwrap_or(0) as i32
    };
    ui.set_settings_selected_index(theme_index_of(theme_id));
    ui.set_settings_state("content".into());
    let selected_theme = Arc::new(Mutex::new(theme_id));
    {
        let weak = ui.as_weak();
        let selected_theme = Arc::clone(&selected_theme);
        ui.on_settings_select(move |id| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let Some(id) = theme::ThemeId::parse(&id) else {
                log::warn!("theme: unknown selection {id}");
                return;
            };
            *selected_theme.lock().unwrap() = id;
            theme::apply(&ui, id);
            ui.set_settings_selected_id(id.as_str().into());
            ui.set_settings_selected_index(theme_index_of(id));
            match prefs::save_theme(id) {
                Ok(()) => {
                    log::info!("theme: selected {}", id.as_str());
                    ui.set_settings_error("".into());
                    ui.set_settings_state("content".into());
                }
                Err(error) => {
                    log::warn!("theme: save failed: {error}");
                    ui.set_settings_error(error.into());
                    ui.set_settings_state("error".into());
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let selected_theme = Arc::clone(&selected_theme);
        ui.on_settings_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let id = *selected_theme.lock().unwrap();
            theme::apply(&ui, id);
            match prefs::save_theme(id) {
                Ok(()) => {
                    ui.set_settings_error("".into());
                    ui.set_settings_state("content".into());
                }
                Err(error) => {
                    ui.set_settings_error(error.into());
                    ui.set_settings_state("error".into());
                }
            }
        });
    }
    {
        let package = config.settings_package.clone();
        ui.on_open_system_settings(move || {
            #[cfg(target_os = "android")]
            {
                let started = android::launch(&package);
                log::warn!("launch {package}: {started}");
            }
            #[cfg(not(target_os = "android"))]
            {
                let _ = &package;
                log::warn!("system settings launch needs Android");
            }
        });
    }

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
    {
        let weak = ui.as_weak();
        let settings = Arc::clone(&launcher_settings);
        ui.on_launcher_toggle(move |id| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut current = settings.lock().unwrap();
            if !current.toggle(&id) {
                log::warn!("launcher: unknown setting {id}");
                return;
            }
            match current.save() {
                Ok(()) => {
                    apply_launcher(&ui, &current);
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
        let settings = Arc::clone(&launcher_settings);
        ui.on_launcher_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let reloaded = launcher::LauncherSettings::load();
            let mut current = settings.lock().unwrap();
            *current = reloaded;
            apply_launcher(&ui, &current);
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
    }));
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

    // The Guide screen: Rust loads it lazily on first visit, keeps the
    // focused block in view, and refreshes the now-line every minute. The
    // cache is what the callbacks and the timer share.
    let guide_shared: SharedGuide = Arc::new(Mutex::new(GuideCache {
        source: String::new(),
        window_start: guide::window_start(home::now_seconds()),
        minute: 0,
        blocks: Vec::new(),
    }));
    {
        let weak = ui.as_weak();
        let shared = Arc::clone(&guide_shared);
        ui.on_guide_request(move || {
            if let Some(ui) = weak.upgrade() {
                ensure_guide_loaded(&ui, &shared, utc_offset);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let shared = Arc::clone(&guide_shared);
        ui.on_guide_retry(move || {
            if let Some(ui) = weak.upgrade() {
                load_guide(&ui, &shared, utc_offset);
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

    // The channel row ships all four states; Rust owns which one is live.
    load_channels(&ui, index_url, &live_data);
    {
        let weak = ui.as_weak();
        let url = index_url.to_string();
        let live = Arc::clone(&live_data);
        ui.on_retry_channels(move || {
            if let Some(ui) = weak.upgrade() {
                load_channels(&ui, &url, &live);
            }
        });
    }

    // The Apps screen: real Leanback apps from PackageManager. Load once at
    // startup so the dock's Apps tile opens straight into content (empty on
    // the host, real apps on Android). The display list is cached so a move
    // in the arrange grid never crosses the JNI bridge again.
    let apps_cache = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    load_apps(&ui, &apps_cache, &launcher_settings);
    {
        let weak = ui.as_weak();
        let apps_cache = Arc::clone(&apps_cache);
        let settings = Arc::clone(&launcher_settings);
        ui.on_retry_apps(move || {
            if let Some(ui) = weak.upgrade() {
                load_apps(&ui, &apps_cache, &settings);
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
            if !launcher::LauncherSettings::swap_to(&mut apps, &package, target as usize) {
                return;
            }
            {
                let mut current = settings.lock().unwrap();
                current.record_order(apps.iter().map(|(pkg, _)| pkg.clone()).collect());
                if let Err(error) = current.save() {
                    // The in-memory order still applies for this run; the
                    // next successful save (any toggle) rewrites the JSON.
                    log::warn!("apps: persisting order failed: {error}");
                }
            }
            publish_apps(&ui, &apps);
            log::info!("apps: moved {} to slot {}", package, target);
        });
    }

    // Content sources: YouTube (rustypipe), TMDb art, magnet links, debrid.
    // Each source runs on a background thread and lands one of the four states.
    // YouTube search.
    let youtube_cache = config.youtube_cache_dir.clone();
    {
        let weak = ui.as_weak();
        let cache = youtube_cache.clone();
        ui.on_youtube_search(move |query| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let query = query.to_string();
            ui.set_youtube_state("loading".into());
            ui.set_youtube_error("".into());
            ui.set_youtube_query(query.clone().into());
            let weak = ui.as_weak();
            let storage = cache.clone();
            std::thread::spawn(move || {
                let result = youtube::YouTube::new(storage)
                    .and_then(|yt| yt.search(&query, config::YOUTUBE_SEARCH_LIMIT));
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    match result {
                        Ok(videos) if videos.is_empty() => {
                            ui.set_youtube_state("empty".into());
                        }
                        Ok(videos) => {
                            let json = serde_json::to_string(&videos).unwrap_or_else(|_| "[]".to_string());
                            ui.set_youtube_results(json.into());
                            ui.set_youtube_state("content".into());
                        }
                        Err(error) => {
                            log::warn!("youtube search failed: {error}");
                            ui.set_youtube_error(error.into());
                            ui.set_youtube_state("error".into());
                        }
                    }
                });
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_youtube_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let query = ui.get_youtube_query().to_string();
            if !query.is_empty() {
                ui.invoke_youtube_search(query.into());
            }
        });
    }
    // TMDb art search.
    let tmdb_key = config.tmdb_api_key.clone();
    let tmdb_api_base = config.tmdb_api_base_url.clone();
    let tmdb_image_base = config.tmdb_image_base_url.clone();
    {
        let weak = ui.as_weak();
        let api_key = tmdb_key.clone();
        let api_base = tmdb_api_base.clone();
        let image_base = tmdb_image_base.clone();
        ui.on_tmdb_search(move |query| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let query = query.to_string();
            ui.set_tmdb_query(query.clone().into());
            if api_key.is_empty() {
                let message = "TMDb API key not configured (launch with --es tmdb-key <key> or set HIGH_TV_TMDB_API_KEY)";
                log::warn!("tmdb search skipped: {message}");
                ui.set_tmdb_error(message.into());
                ui.set_tmdb_state("error".into());
                return;
            }
            ui.set_tmdb_state("loading".into());
            ui.set_tmdb_error("".into());
            let weak = ui.as_weak();
            let api_key = api_key.clone();
            let api_base = api_base.clone();
            let image_base = image_base.clone();
            std::thread::spawn(move || {
                let tmdb = tmdb::Tmdb::with_base(&api_key, &api_base, &image_base);
                let result = tmdb.search(&query, config::TMDB_SEARCH_LIMIT);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    match result {
                        Ok(results) if results.is_empty() => {
                            ui.set_tmdb_state("empty".into());
                        }
                        Ok(results) => {
                            let json = serde_json::to_string(&results).unwrap_or_else(|_| "[]".to_string());
                            ui.set_tmdb_results(json.into());
                            ui.set_tmdb_state("content".into());
                        }
                        Err(error) => {
                            log::warn!("tmdb search failed: {error}");
                            ui.set_tmdb_error(error.into());
                            ui.set_tmdb_state("error".into());
                        }
                    }
                });
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_tmdb_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let query = ui.get_tmdb_query().to_string();
            if !query.is_empty() {
                ui.invoke_tmdb_search(query.into());
            }
        });
    }
    // Magnet link parsing.
    {
        let weak = ui.as_weak();
        ui.on_magnet_parse(move |input| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let input = input.to_string();
            ui.set_magnet_state("loading".into());
            ui.set_magnet_error("".into());
            ui.set_magnet_input(input.clone().into());
            let weak = ui.as_weak();
            std::thread::spawn(move || {
                let result = torrent::parse_magnet(&input);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    match result {
                        Some(parsed) => {
                            let json = serde_json::to_string(&parsed).unwrap_or_else(|_| "{}".to_string());
                            ui.set_magnet_parsed(json.into());
                            ui.set_magnet_state("content".into());
                        }
                        None => {
                            ui.set_magnet_error("Not a valid magnet link".into());
                            ui.set_magnet_state("error".into());
                        }
                    }
                });
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_magnet_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let input = ui.get_magnet_input().to_string();
            if !input.is_empty() {
                ui.invoke_magnet_parse(input.into());
            }
        });
    }
    // Debrid resolution.
    let debrid_key = config.debrid_api_key.clone();
    let debrid_base = config.debrid_base_url.clone();
    {
        let weak = ui.as_weak();
        let api_key = debrid_key.clone();
        let api_base = debrid_base.clone();
        ui.on_debrid_resolve(move |input| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let input = input.to_string();
            ui.set_debrid_input(input.clone().into());
            if api_key.is_empty() {
                let message = "Debrid API key not configured (launch with --es debrid-key <key> or set HIGH_TV_DEBRID_API_KEY)";
                log::warn!("debrid resolve skipped: {message}");
                ui.set_debrid_error(message.into());
                ui.set_debrid_state("error".into());
                return;
            }
            ui.set_debrid_state("loading".into());
            ui.set_debrid_error("".into());
            let weak = ui.as_weak();
            let api_key = api_key.clone();
            let api_base = api_base.clone();
            std::thread::spawn(move || {
                let debrid = debrid::Debrid::with_base(&api_key, &api_base);
                let result = debrid.add_and_resolve(
                    &input,
                    config::DEBRID_MAX_POLLS,
                    config::DEBRID_POLL_DELAY_MS,
                );
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    match result {
                        Ok(streams) if streams.is_empty() => {
                            ui.set_debrid_state("empty".into());
                        }
                        Ok(streams) => {
                            let json = serde_json::to_string(&streams).unwrap_or_else(|_| "[]".to_string());
                            ui.set_debrid_streams(json.into());
                            ui.set_debrid_state("content".into());
                        }
                        Err(error) => {
                            log::warn!("debrid resolve failed: {error}");
                            ui.set_debrid_error(error.into());
                            ui.set_debrid_state("error".into());
                        }
                    }
                });
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_debrid_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let input = ui.get_debrid_input().to_string();
            if !input.is_empty() {
                ui.invoke_debrid_resolve(input.into());
            }
        });
    }

    // Keyless alternative sources: StreamX metadata (movies/TV), Podcast
    // Index (podcasts), Online Radios + AirwaveDB (radio), ipwho.is (locate),
    // The Subtitle DB (subtitles), Jolpica F1 (sports). Each runs on a
    // background thread and lands one of the four states.
    //
    // Movies & TV (StreamX API): an empty query browses the top movie
    // catalogue; typing searches movies and series and merges them. Same
    // debounced type-ahead + generation guard as radio.
    let streamx_base = config.streamx_base_url.clone();
    let movies_generation = Arc::new(AtomicU64::new(0));
    {
        let weak = ui.as_weak();
        let base = streamx_base.clone();
        let generation = Arc::clone(&movies_generation);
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
                &generation,
                query,
                Duration::from_millis(config::MOVIES_DEBOUNCE_MS),
            );
        });
    }
    {
        let weak = ui.as_weak();
        let base = streamx_base.clone();
        let generation = Arc::clone(&movies_generation);
        ui.on_movies_request(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let state = ui.get_movies_state();
            if state == "content" || state == "loading" || state == "error" {
                return;
            }
            let query = ui.get_movies_query().to_string();
            begin_movies_fetch(&ui, &base, &generation, query, Duration::ZERO);
        });
    }
    {
        let weak = ui.as_weak();
        let base = streamx_base.clone();
        let generation = Arc::clone(&movies_generation);
        ui.on_movies_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let query = ui.get_movies_query().to_string();
            begin_movies_fetch(&ui, &base, &generation, query, Duration::ZERO);
        });
    }
    let movie_selection = Arc::new(Mutex::new((String::new(), String::new())));
    {
        let weak = ui.as_weak();
        let base = streamx_base.clone();
        let selection = Arc::clone(&movie_selection);
        ui.on_movie_open(move |kind, id| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let kind = kind.to_string();
            let id = id.to_string();
            *selection.lock().unwrap() = (kind.clone(), id.clone());
            begin_movie_detail_fetch(&ui, &base, kind, id);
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
            begin_movie_detail_fetch(&ui, &base, kind, id);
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
        ui.on_radio_search(move |query| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let query = query.to_string();
            ui.set_radio_query(query.clone().into());
            let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
            ui.set_radio_state("loading".into());
            ui.set_radio_error("".into());
            spawn_radio_fetch(
                ui.as_weak(),
                base.clone(),
                query,
                Arc::clone(&generation),
                id,
                Duration::ZERO,
            );
        });
    }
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
            ui.invoke_radio_search(query);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_radio_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let query = ui.get_radio_query();
            ui.invoke_radio_search(query);
        });
    }

    {
        let weak = ui.as_weak();
        let base = config.ipwho_base_url.clone();
        ui.on_locate_search(move |_| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            ui.set_locate_state("loading".into());
            ui.set_locate_error("".into());
            ui.set_locate_query("current-ip".into());
            let weak = ui.as_weak();
            let base = base.clone();
            std::thread::spawn(move || {
                let locate = locate::Locate::new(&base);
                let result = locate.current();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    match result {
                        Ok(loc) => {
                            let json = serde_json::to_string(&loc).unwrap_or_else(|_| "{}".to_string());
                            ui.set_locate_results(json.into());
                            ui.set_locate_state("content".into());
                        }
                        Err(error) => {
                            log::warn!("ipwho.is lookup failed: {error}");
                            ui.set_locate_error(error.into());
                            ui.set_locate_state("error".into());
                        }
                    }
                });
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_locate_retry(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            ui.invoke_locate_search("current-ip".into());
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
    let subtitle_selection = Arc::new(Mutex::new((String::new(), String::new())));
    {
        let weak = ui.as_weak();
        let base = mysubs_base.clone();
        let selection = Arc::clone(&subtitle_selection);
        ui.on_subtitles_open(move |slug, title| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let (slug, title) = (slug.to_string(), title.to_string());
            *selection.lock().unwrap() = (slug.clone(), title.clone());
            begin_subtitle_detail_fetch(&ui, &base, slug, title);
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
            let (slug, title) = selection.lock().unwrap().clone();
            if slug.is_empty() || title.is_empty() {
                return;
            }
            begin_subtitle_detail_fetch(&ui, &base, slug, title);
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
    {
        let weak = ui.as_weak();
        let live = Arc::clone(&live_data);
        ui.on_open_channel(move |name, url| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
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
    #[cfg(target_os = "android")]
    {
        ui.on_close_player(player::close);
        ui.on_toggle_player_pause(player::toggle_pause);
        // Seek/volume feedback: show an OSD line, clear it after a beat.
        let osd_timer = std::sync::Arc::new(std::sync::Mutex::new(slint::Timer::default()));
        let show_osd = {
            let weak = ui.as_weak();
            let timer = std::sync::Arc::clone(&osd_timer);
            move |text: String| {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                ui.set_player_osd(text.into());
                let weak = weak.clone();
                let timer = std::sync::Arc::clone(&timer);
                timer.lock().unwrap().start(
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
                    let direction = if delta < 0.0 { "back" } else { "forward" };
                    show(format!("Seek {direction} 10s"));
                }
            });
        }
        {
            let show = show_osd;
            ui.on_player_volume(move |up| {
                if let Some(volume) = player::step_volume(if up { 5 } else { -5 }) {
                    show(format!("Volume {volume}%"));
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
            // Case-insensitive substring match over name and group. The
            // engine's unified index (tantivy) replaces this in a later rung.
            let needle = query.to_lowercase();
            let matches: Vec<ResultCard> = if needle.is_empty() {
                Vec::new()
            } else {
                ui.get_channels()
                    .iter()
                    .filter(|channel| {
                        channel.name.to_lowercase().contains(&needle)
                            || channel.group.to_lowercase().contains(&needle)
                    })
                    .map(|channel| ResultCard {
                        title: channel.name.clone(),
                        subtitle: channel.group.clone(),
                        key: channel.url.clone(),
                        tag: "".into(),
                    })
                    .collect()
            };
            ui.set_search_results(ModelRc::new(VecModel::from(matches)));
        });
    }

    let renderer = select_renderer(preferred_renderer);
    log::info!("startup: renderer selected {} ms ({renderer})", t0.elapsed().as_millis());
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
    {
        let stats = Arc::clone(&stats);
        ui.on_note_key(move || stats.note_key());
    }
    log::info!("startup: window+renderer+data {} ms", t0.elapsed().as_millis());

    let weak = ui.as_weak();
    let guide_timer = Arc::clone(&guide_shared);
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(config::OVERLAY_INTERVAL_MS),
        move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_clock_text(home::clock_text(utc_offset).into());
            ui.set_date_text(home::date_text(home::now_seconds(), utc_offset).into());
            ui.set_perf_info(stats.snapshot(renderer).into());
            refresh_guide_now(&ui, &guide_timer);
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

/// Bump the movies generation, enter loading, and fetch in the background.
fn begin_movies_fetch(
    ui: &AppWindow,
    base: &str,
    generation: &Arc<AtomicU64>,
    query: String,
    delay: Duration,
) {
    let id = generation.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_movies_state("loading".into());
    ui.set_movies_error("".into());
    spawn_movies_fetch(
        ui.as_weak(),
        base.to_string(),
        query,
        Arc::clone(generation),
        id,
        delay,
    );
}

/// Fetch StreamX results off the UI thread for a generation. An empty query
/// browses the top movie catalogue; a real query searches movies and series
/// and merges them. Stale responses are discarded.
fn spawn_movies_fetch(
    weak: slint::Weak<AppWindow>,
    base: String,
    query: String,
    generation: Arc<AtomicU64>,
    id: u64,
    delay: Duration,
) {
    if query.chars().count() == 1 {
        if let Some(ui) = weak.upgrade() {
            ui.set_movies_state("short".into());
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
        let streamx = streamx::StreamX::new(&base);
        let result = if query.is_empty() {
            streamx
                .catalog("movie", "top", None, 0, None)
                .map(|mut items| {
                    items.truncate(config::MOVIE_SEARCH_LIMIT);
                    items
                })
        } else {
            let mut items = Vec::new();
            let mut first_error = None;
            match streamx.search(&query, "movie", 0) {
                Ok(mut found) => items.append(&mut found),
                Err(error) => first_error = Some(error),
            }
            match streamx.search(&query, "series", 0) {
                Ok(mut found) => items.append(&mut found),
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
            if items.is_empty() {
                match first_error {
                    Some(error) => Err(error),
                    None => Ok(items),
                }
            } else {
                items.truncate(config::MOVIE_SEARCH_LIMIT);
                Ok(items)
            }
        };
        let _ = slint::invoke_from_event_loop(move || {
            if generation.load(Ordering::SeqCst) != id {
                return;
            }
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(items) if items.is_empty() => ui.set_movies_state("empty".into()),
                Ok(items) => {
                    let cards: Vec<ResultCard> = items
                        .into_iter()
                        .filter_map(|meta| {
                            if meta.title.is_empty() {
                                return None;
                            }
                            let kind = if meta.r#type == "series" { "series" } else { "movie" };
                            let mut facts: Vec<String> = Vec::new();
                            if let Some(year) = meta.year {
                                facts.push(year.to_string());
                            }
                            if !meta.rating.is_empty() {
                                facts.push(format!("★ {}", meta.rating));
                            }
                            let key = if meta.imdb_id.is_empty() { meta.id } else { meta.imdb_id };
                            Some(ResultCard {
                                title: meta.title.into(),
                                subtitle: facts.join(" · ").into(),
                                key: key.into(),
                                tag: kind.into(),
                            })
                        })
                        .collect();
                    if cards.is_empty() {
                        ui.set_movies_state("empty".into());
                    } else {
                        ui.set_movies_results(ModelRc::new(VecModel::from(cards)));
                        ui.set_movies_state("content".into());
                    }
                }
                Err(error) => {
                    log::warn!("streamx search failed: {error}");
                    ui.set_movies_error(error.into());
                    ui.set_movies_state("error".into());
                }
            }
        });
    });
}

/// Fetch one title's StreamX details off the UI thread.
fn begin_movie_detail_fetch(ui: &AppWindow, base: &str, kind: String, id: String) {
    ui.set_movie_detail_state("loading".into());
    ui.set_movie_detail_error("".into());
    let weak = ui.as_weak();
    let base = base.to_string();
    std::thread::spawn(move || {
        let streamx = streamx::StreamX::new(&base);
        let result = streamx.detail(&kind, &id);
        let _ = slint::invoke_from_event_loop(move || {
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
                    let info = MovieDetailInfo {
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

/// The selectable theme cards shown by the Settings screen.
fn theme_options() -> Vec<ThemeOption> {
    theme::ThemeId::ALL
        .into_iter()
        .map(|id| ThemeOption {
            id: id.as_str().into(),
            label: id.label().into(),
            description: match id {
                theme::ThemeId::Cinematic => "Soft glow, smoked glass and orange accents",
                theme::ThemeId::Oled => "True black backdrops for OLED panels",
                theme::ThemeId::HighContrast => "Opaque surfaces, brighter text, bolder focus",
            }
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
                0 => "Today".to_string(),
                1 => "Tomorrow".to_string(),
                _ => weekday.to_string(),
            };
            SportsDay {
                label: label.into(),
                date: format!("{day} {}", MONTHS[month.saturating_sub(1).min(11)]).into(),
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
                                "movie" => "Movie".to_string(),
                                "series" => "Series".to_string(),
                                other if !other.is_empty() => other.to_string(),
                                _ => String::new(),
                            };
                            if !kind.is_empty() {
                                facts.push(kind);
                            }
                            if title.subtitles_count > 0 {
                                facts.push(format!("{} subtitles", title.subtitles_count));
                            }
                            Some(ResultCard {
                                title: title.name.into(),
                                subtitle: facts.join(" · ").into(),
                                key: title.slug.into(),
                                tag: "".into(),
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

/// Fetch one title's subtitle files from MySubs.
fn begin_subtitle_detail_fetch(ui: &AppWindow, base: &str, slug: String, title: String) {
    ui.set_subtitle_detail_title(title.clone().into());
    ui.set_subtitle_detail_state("loading".into());
    ui.set_subtitle_detail_error("".into());
    let weak = ui.as_weak();
    let base = base.to_string();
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
                        .into_iter()
                        .map(|entry| {
                            let format = if entry.format.is_empty() {
                                "SUB".to_string()
                            } else {
                                entry.format.to_uppercase()
                            };
                            let size = size_text(entry.size_bytes);
                            let downloads = if entry.downloads == 1 {
                                "1 download".to_string()
                            } else {
                                format!("{} downloads", entry.downloads)
                            };
                            let verified = if entry.verified { " · ✓" } else { "" };
                            let language = if entry.language.is_empty() {
                                entry.language_code
                            } else {
                                entry.language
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

/// Locate the device with ipwho.is, then fetch Open-Meteo current + daily.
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
                    "location lookup failed".to_string()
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
                                0 => "Today".to_string(),
                                1 => "Tomorrow".to_string(),
                                _ => weekday_short_from_iso(&daily.time[i]).to_string(),
                            };
                            WeatherDay {
                                label: label.into(),
                                condition: weather::describe(daily.code[i]).into(),
                                high: format!("{:.0}°", daily.max_c[i]).into(),
                                low: format!("Low {:.0}°", daily.min_c[i]).into(),
                            }
                        })
                        .collect();
                    let current = &forecast.current;
                    ui.set_weather_city(city.into());
                    ui.set_weather_region(region.into());
                    ui.set_weather_temp(format!("{:.0}°", current.temp_c).into());
                    ui.set_weather_condition(weather::describe(current.code).into());
                    ui.set_weather_feels(format!("Feels like {:.0}°", current.feels_c).into());
                    ui.set_weather_humidity(format!("Humidity {}%", current.humidity).into());
                    ui.set_weather_wind(format!("Wind {:.0} km/h", current.wind_kmh).into());
                    ui.set_weather_forecast(ModelRc::new(VecModel::from(rows)));
                    ui.set_weather_state("content".into());
                }
                Err(error) => {
                    log::warn!("weather fetch failed: {error}");
                    ui.set_weather_error(error.into());
                    ui.set_weather_state("error".into());
                }
            }
        });
    });
}

/// Open a stream in the player (Android only; libmpv lives there).
fn open_player_stream(ui: &AppWindow, title: &str, url: &str) {
    #[cfg(target_os = "android")]
    player::open(ui, title, url);
    #[cfg(not(target_os = "android"))]
    {
        let _ = (ui, title, url);
        log::warn!("the player needs Android (libmpv)");
    }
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
                    let entries: Vec<ResultCard> = items
                        .into_iter()
                        .map(|station| {
                            let subtitle = if station.genre.is_empty() {
                                station.country
                            } else {
                                station.genre
                            };
                            ResultCard {
                                title: station.name.into(),
                                subtitle: subtitle.into(),
                                key: station.stream_url.into(),
                                tag: "".into(),
                            }
                        })
                        .collect();
                    ui.set_radio_results(ModelRc::new(VecModel::from(entries)));
                    ui.set_radio_state("content".into());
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
}
type SharedLive = Arc<Mutex<LiveData>>;

/// The Slint row for a channel. `favorite` only drives the row's dot.
fn channel_info(channel: &live::Channel, favorite: bool) -> ChannelInfo {
    ChannelInfo {
        name: channel.name.clone().into(),
        group: channel.group.clone().into(),
        url: channel.url.clone().into(),
        id: channel.id.clone().into(),
        shift: channel.shift.clone().into(),
        favorite,
    }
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
    let labels: Vec<slint::SharedString> = filters.iter().map(|filter| filter.label().into()).collect();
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
    for key in &data.prefs.recents {
        if items.len() >= 6 {
            break;
        }
        if lead_key.as_deref() == Some(key.as_str()) {
            continue;
        }
        if let Some(channel) = data.channels.iter().find(|channel| &channel.key() == key) {
            items.push(watch_item(channel));
        }
    }
    items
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
fn load_channels(ui: &AppWindow, index_url: &str, live: &SharedLive) {
    ui.set_channel_state("loading".into());
    ui.set_channel_error("".into());
    ui.set_watch_next_state("loading".into());
    ui.set_watch_next_error("".into());
    let weak = ui.as_weak();
    let url = index_url.to_string();
    let data = Arc::clone(live);
    std::thread::spawn(move || {
        let result = home::fetch_playlist(&url, config::PLAYLIST_CHANNEL_LIMIT);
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
                    // The playlist header names its guide; a launch extra
                    // already set guide-source and wins.
                    if ui.get_guide_source().is_empty() {
                        if let Some(guide) = playlist.guides.first() {
                            ui.set_guide_source(guide.as_str().into());
                        }
                    }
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
                    ui.set_channels(ModelRc::new(VecModel::from(entries)));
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
}
type SharedGuide = Arc<Mutex<GuideCache>>;

/// Load the guide on the Guide screen's first visit (or when its source
/// changed). A load already in flight or current data is left alone.
fn ensure_guide_loaded(ui: &AppWindow, shared: &SharedGuide, utc_offset: i64) {
    if ui.get_guide_state().as_str() == "loading" {
        return;
    }
    let source = ui.get_guide_source().to_string();
    let current = {
        let cache = shared.lock().unwrap();
        ui.get_guide_state().as_str() == "content" && cache.source == source
    };
    if !current {
        load_guide(ui, shared, utc_offset);
    }
}

/// Fetch and parse the guide off the UI thread, then land exactly one of the
/// four states. The source is the playlist header's guide link (or a launch
/// extra). A retry reuses exactly this path.
fn load_guide(ui: &AppWindow, shared: &SharedGuide, utc_offset: i64) {
    let source = ui.get_guide_source().to_string();
    if source.is_empty() {
        ui.set_guide_state("empty".into());
        ui.set_guide_hint(
            "Add a guide link to your playlist (x-tvg-url) to see what's on".into(),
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
        ui.set_guide_hint("Channels are still loading · open the Guide again in a moment".into());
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
        let result = home::fetch_guide(&source)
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
                        "No programmes for your channels in this guide".into(),
                    );
                }
                Ok(rows) => {
                    let now = home::now_seconds();
                    let layout = guide::layout(&rows, now, utc_offset);
                    let row_entries: Vec<GuideRow> = layout
                        .rows
                        .iter()
                        .map(|row| GuideRow {
                            name: row.name.as_str().into(),
                            url: row.url.as_str().into(),
                            program_count: row.program_count as i32,
                        })
                        .collect();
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
/// states. A retry reuses this path. The user's persisted order is applied
/// and the display list cached so a move never re-walks PackageManager.
fn load_apps(
    ui: &AppWindow,
    apps_cache: &Arc<Mutex<Vec<(String, String)>>>,
    settings: &Arc<Mutex<launcher::LauncherSettings>>,
) {
    ui.set_apps_state("loading".into());
    ui.set_apps_error("".into());
    #[cfg(target_os = "android")]
    let result = android::launcher_apps();
    #[cfg(not(target_os = "android"))]
    let result: Result<Vec<(String, String)>, String> = Ok(Vec::new());
    match result {
        Ok(apps) if apps.is_empty() => {
            ui.set_apps(ModelRc::new(VecModel::from(Vec::<AppInfo>::new())));
            ui.set_apps_state("empty".into());
        }
        Ok(apps) => {
            let ordered = {
                let settings = settings.lock().unwrap();
                settings.apply_order(apps)
            };
            *apps_cache.lock().unwrap() = ordered.clone();
            publish_apps(ui, &ordered);
            ui.set_apps_state("content".into());
        }
        Err(error) => {
            log::warn!("app query failed: {error}");
            ui.set_apps_error(error.into());
            ui.set_apps_state("error".into());
        }
    }
}

/// Publish the app grid rows from an ordered (package, label) list.
fn publish_apps(ui: &AppWindow, apps: &[(String, String)]) {
    let entries: Vec<AppInfo> = apps
        .iter()
        .map(|(package, label)| AppInfo {
            package: package.clone().into(),
            label: label.clone().into(),
        })
        .collect();
    ui.set_apps(ModelRc::new(VecModel::from(entries)));
}

/// OK on a dock tile whose model entry names an Android package launches that
/// package. Screen tiles are handled in the UI and never reach this path.
fn activate_dock(index: i32, dock: &[DockEntry]) {
    let Some(entry) = dock.get(index as usize) else {
        log::warn!("dock: no entry at {index}");
        return;
    };
    if entry.package.is_empty() {
        return;
    }
    #[cfg(target_os = "android")]
    {
        let started = android::launch(&entry.package);
        log::warn!("launch {}: {started}", entry.package);
    }
    #[cfg(not(target_os = "android"))]
    log::warn!("launch {}: needs Android", entry.package);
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
    let index_url = config::allowed_fetch_url(android::intent_extra("index-url"))
        .unwrap_or_else(|| home::INDEX_URL.to_string());
    let guide_url = config::allowed_fetch_url(android::intent_extra("guide-url"));
    let renderer = android::intent_extra("renderer");
    create_ui(&index_url, guide_url.as_deref(), renderer.as_deref()).run().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_frame_size_uses_logical_window_pixels() {
        // 4K TV at density 4 reports 960x540 logical, matching the old fixed size.
        assert_eq!(player_frame_size(3840, 2160, 4.0), (960, 540));
        assert_eq!(player_frame_size(3840, 2160, 2.0), (1920, 1080));
        // Odd logical dimensions round down to even; tiny/zero windows fall back.
        assert_eq!(player_frame_size(1921, 1081, 1.0), (1920, 1080));
        assert_eq!(player_frame_size(0, 0, 1.0), (FALLBACK_FRAME_WIDTH, FALLBACK_FRAME_HEIGHT));
        assert_eq!(player_frame_size(3840, 2160, 0.0), (3840, 2160));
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

    #[test]
    fn dock_model_drives_labels_and_screens() {
        let dock = dock_entries();
        let screens: Vec<&str> = dock.iter().map(|entry| entry.screen).collect();
        assert_eq!(
            screens,
            vec![
                "live", "guide", "radio", "movies", "podcasts", "sports", "weather",
                "subtitles", "search", "apps", "launcher-settings", "settings",
            ]
        );
        assert_eq!(dock.len(), 12);
        assert_eq!(dock[0].label, "Live TV");
        assert_eq!(dock[2].label, "Radio");
        assert_eq!(dock[2].screen, "radio");
        assert_eq!(dock[3].screen, "movies");
        assert_eq!(dock[4].label, "Podcasts");
        assert_eq!(dock[4].screen, "podcasts");
        assert_eq!(dock[5].screen, "sports");
        assert_eq!(dock[6].screen, "weather");
        assert_eq!(dock[7].label, "Subtitles");
        assert_eq!(dock[7].screen, "subtitles");
        assert_eq!(dock[10].label, "Launcher");
        assert_eq!(dock[10].screen, "launcher-settings");
        assert_eq!(dock[11].label, "Settings");
        assert_eq!(dock[11].screen, "settings");
        // The 12-tile rail (12*118 + 11*12 = 1548px) overflows the 898px
        // viewport, which is why the dock scrolls.
        assert!(dock.len() * 118 + (dock.len() - 1) * 12 > 898);
        // Every dock tile is an in-app screen: the system settings package is
        // launched from the Settings screen's System row.
        assert!(dock.iter().all(|entry| entry.package.is_empty()));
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
