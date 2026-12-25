//! Runtime configuration and tunables.
//!
//! Deployment and machine-specific overrides are never compiled into
//! the binary. On Android they come from launch intent extras
//! (`am start ... --es theme oled`); on the host or as a fallback they
//! come from environment variables. Only safe defaults live in source.

/// Default Android TV settings package. Override with the `settings-package`
/// launch extra or `HIGH_TV_SETTINGS_PACKAGE`.
const DEFAULT_SETTINGS_PACKAGE: &str = "com.android.tv.settings";

/// Channel cap applied after parsing a playlist.
pub const PLAYLIST_CHANNEL_LIMIT: usize = 400;
/// Search result caps for the keyless content sources.
pub const PODCAST_SEARCH_LIMIT: usize = 20;
/// Episodes listed for one podcast (iTunes lookup).
pub const PODCAST_EPISODE_LIMIT: usize = 25;
pub const RADIO_SEARCH_LIMIT: usize = 30;
pub const SUBTITLE_SEARCH_LIMIT: usize = 12;
/// Subtitle rows listed for one MySubs title (first page).
pub const SUBTITLE_LIST_LIMIT: usize = 40;
/// Subtitle file download cap: SRT text is tiny; the cap is abuse insurance
/// for a feed that swaps the URL under a stale row.
pub const SUBTITLE_MAX_BYTES: u64 = 4 * 1024 * 1024;
/// Subtitle download timeout.
pub const SUBTITLE_TIMEOUT_SECS: u64 = 20;
pub const SPORTS_SEARCH_LIMIT: usize = 20;
/// Debrid add-and-resolve: max poll attempts and delay between polls.
pub const DEBRID_MAX_POLLS: u32 = 30;
pub const DEBRID_POLL_DELAY_MS: u64 = 1000;
/// Overlay timer interval: clock text, perf readout, and the now-line tick.
pub const OVERLAY_INTERVAL_MS: u64 = 500;

/// How long the player's seek/volume OSD stays on screen.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const PLAYER_OSD_MS: u64 = 1600;
/// Radio type-ahead debounce: coalesces keystrokes into one search request.
pub const RADIO_DEBOUNCE_MS: u64 = 350;
/// Movie/TV type-ahead debounce.
pub const MOVIES_DEBOUNCE_MS: u64 = 350;
/// Podcast type-ahead debounce (iTunes Search).
pub const PODCAST_DEBOUNCE_MS: u64 = 350;
/// Movie/TV search + top-catalogue cap (the grid shows 6 columns of cards).
pub const MOVIE_SEARCH_LIMIT: usize = 30;

/// Default base URLs for the content providers. The ones consumed by
/// `RuntimeConfig` can be overridden at startup through the matching
/// `HIGH_TV_<PROVIDER>_BASE_URL` environment variable or launch intent extra
/// (e.g. `--es streamx-base-url http://host`) without a rebuild.
pub const STREAMX_BASE_URL: &str = "https://api.streamx.qzz.io";
/// Podcast Index requires signed API credentials (401 keyless, live-verified);
/// Apple's iTunes Search/Lookup API is keyless and serves podcast + episode
/// metadata, so podcasts now go through iTunes.
pub const ITUNES_BASE_URL: &str = "https://itunes.apple.com";
pub const OPEN_METEO_BASE_URL: &str = "https://api.open-meteo.com";
/// TheSportsDB (sports day schedule). Verified live 2026-12-24: the bare host
/// 301-redirects to `www`, so `www` is the canonical base; the free key `123`
/// caps `eventsday.php` at 3 events per day and all timestamps are UTC.
pub const THESPORTSDB_BASE_URL: &str = "https://www.thesportsdb.com";
pub const ONLINE_RADIOS_BASE_URL: &str = "https://www.onlineradios.app/api/v1";
pub const IPWHO_BASE_URL: &str = "https://ipwho.is";
/// MySubs API (keyless title search + subtitle lists; The Subtitle DB's
/// by-imdb endpoint has no title search, so title queries use MySubs).
pub const MYSUBS_BASE_URL: &str = "https://www.mysubs.org";
/// TorBox API root (debrid; needs the user's API key).
pub const DEBRID_BASE_URL: &str = "https://api.torbox.app";
/// Real-Debrid API root (debrid; needs the user's API token).
pub const RD_BASE_URL: &str = "https://api.real-debrid.com";
/// Public Zilean instance (keyless cached-torrent search). Override with
/// `zilean-base-url` / `HIGH_TV_ZILEAN_BASE_URL`; `off` disables the screen.
pub const ZILEAN_BASE_URL: &str = "https://zileanfortheweebs.midnightignite.me";
pub const PREMIUMIZE_BASE_URL: &str = "https://www.premiumize.me";
/// TMDb API and image roots (optional backdrop artwork; needs the user's key).
pub const TMDB_API_BASE_URL: &str = "https://api.themoviedb.org/3";
pub const TMDB_IMAGE_BASE_URL: &str = "https://image.tmdb.org/t/p/";
/// TheTVDB v4 API root (optional artwork fallback; needs the user's key).
pub const TVDB_BASE_URL: &str = "https://api4.thetvdb.com/v4";
/// Fanart.tv v3 webservice (movie/TV backdrop and poster artwork; needs the user's key).
/// Live-verified 2026-12-25: `GET /movies/{tmdb_id}` with an `api-key` header returns
/// JSON whose backdrops are under `moviebackground` (not `moviebackdrop`).
pub const FANARTTV_BASE_URL: &str = "https://webservice.fanart.tv/v3/";
/// RPDB (Rating Poster DB) API root; live-verified 2026-12-25 against
/// `https://rpdb.apidoc.io/`. It serves direct JPEGs at
/// `/{apiKey}/{idType}/poster-default/{id}.jpg` and `backdrop-default`, not JSON.
/// Backdrops need a Tier 2+ key; Tier 0 supports `poster-default` only.
pub const RPDB_BASE_URL: &str = "https://api.ratingposterdb.com";

/// Account watchlist API roots.
pub const TRAKT_API_BASE_URL: &str = "https://api.trakt.tv";
pub const SIMKL_API_BASE_URL: &str = "https://api.simkl.com";

/// Deployment configuration resolved once at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeConfig {
    pub settings_package: String,
    pub streamx_base_url: String,
    pub itunes_base_url: String,
    pub open_meteo_base_url: String,
    pub thesportsdb_base_url: String,
    pub online_radios_base_url: String,
    pub ipwho_base_url: String,
    pub mysubs_base_url: String,
    /// TorBox API key (`debrid-key` extra / `HIGH_TV_DEBRID_KEY`).
    pub debrid_key: Option<String>,
    /// Real-Debrid API token (`rd-key` extra / `HIGH_TV_RD_KEY`).
    pub rd_key: Option<String>,
    /// Premiumize API key (`premiumize-key` extra / `HIGH_TV_PREMIUMIZE_KEY`).
    pub premiumize_key: Option<String>,
    /// Premiumize root (`premiumize-base-url` / `HIGH_TV_PREMIUMIZE_BASE_URL`).
    pub premiumize_base_url: String,
    /// TorBox API root (`debrid-base-url` / `HIGH_TV_DEBRID_BASE_URL`).
    pub debrid_base_url: String,
    /// Real-Debrid API root (`rd-base-url` / `HIGH_TV_RD_BASE_URL`).
    pub rd_base_url: String,
    /// Zilean instance root (`zilean-base-url` / `HIGH_TV_ZILEAN_BASE_URL`).
    /// Defaults to the public instance; `off` disables cached-torrent search.
    pub zilean_base_url: Option<String>,
    /// TMDb v3 API key (`tmdb-key` extra / `HIGH_TV_TMDB_API_KEY`).
    pub tmdb_key: Option<String>,
    /// TMDb API root (`tmdb-api-base-url` / `HIGH_TV_TMDB_API_BASE_URL`).
    pub tmdb_api_base_url: String,
    /// TMDb image root (`tmdb-image-base-url` / `HIGH_TV_TMDB_IMAGE_BASE_URL`).
    pub tmdb_image_base_url: String,
    /// TheTVDB v4 API key (`tvdb-key` extra / `HIGH_TV_TVDB_API_KEY`).
    pub tvdb_key: Option<String>,
    /// TMDb *user* access token for the account watchlist (`tmdb-access-token`
    /// extra / `HIGH_TV_TMDB_ACCESS_TOKEN`); distinct from the app key.
    pub tmdb_access_token: Option<String>,
    /// TVDB subscriber PIN for user endpoints (`tvdb-pin` / `HIGH_TV_TVDB_PIN`).
    pub tvdb_pin: Option<String>,
    /// TheTVDB API root (`tvdb-base-url` / `HIGH_TV_TVDB_BASE_URL`).
    pub tvdb_base_url: String,
    /// Fanart.tv v3 webservice root (`fanarttv-base-url` / `HIGH_TV_FANARTTV_BASE_URL`).
    pub fanarttv_base_url: String,
    /// Fanart.tv v3 API key (`fanarttv-key` / `HIGH_TV_FANARTTV_KEY`).
    pub fanarttv_key: Option<String>,
    /// RPDB API root (`rpdb-base-url` / `HIGH_TV_RPDB_BASE_URL`).
    pub rpdb_base_url: String,
    /// RPDB API key (`rpdb-key` / `HIGH_TV_RPDB_KEY`).
    pub rpdb_key: Option<String>,
    /// Xtream Codes server root (`xtream-server` / `HIGH_TV_XTREAM_SERVER`).
    pub xtream_server: Option<String>,
    /// Xtream Codes username (`xtream-username` / `HIGH_TV_XTREAM_USERNAME`).
    pub xtream_username: Option<String>,
    /// Xtream Codes password (`xtream-password` / `HIGH_TV_XTREAM_PASSWORD`).
    pub xtream_password: Option<String>,
    /// Trakt app client id (`trakt-client-id` / `HIGH_TV_TRAKT_CLIENT_ID`).
    pub trakt_client_id: Option<String>,
    /// Trakt app secret (`trakt-client-secret` / `HIGH_TV_TRAKT_CLIENT_SECRET`).
    pub trakt_client_secret: Option<String>,
    /// Simkl app client id (`simkl-client-id` / `HIGH_TV_SIMKL_CLIENT_ID`).
    pub simkl_client_id: Option<String>,
    /// Trakt API root (`trakt-api-base-url` / `HIGH_TV_TRAKT_API_BASE_URL`).
    pub trakt_api_base_url: String,
    /// Simkl API root (`simkl-api-base-url` / `HIGH_TV_SIMKL_API_BASE_URL`).
    pub simkl_api_base_url: String,
    /// Raw `theme` launch extra / `HIGH_TV_THEME` value, parsed by
    /// `theme::resolve` (kept raw so an unknown name warns and falls back).
    pub theme_request: Option<String>,
    /// Raw `glass` launch extra / `HIGH_TV_GLASS` opacity percent, clamped
    /// into range by the caller (kept raw so junk values warn and fall back).
    pub glass_request: Option<String>,
    /// Raw `accent` launch extra / `HIGH_TV_ACCENT` swatch name, parsed by
    /// `theme::AccentId::parse`.
    pub accent_request: Option<String>,
    /// Channel cap applied after parsing a playlist: the default on healthy
    /// devices, halved when the device reports a small Java heap
    /// (`playlist-limit` extra / `HIGH_TV_PLAYLIST_LIMIT` overrides).
    pub playlist_channel_limit: usize,
    /// Inflate cap for the gunzipped XMLTV guide (bytes): halved on low-RAM
    /// devices (`guide-xml-cap` extra / `HIGH_TV_GUIDE_XML_CAP` overrides).
    pub guide_xml_max_bytes: u64,
    /// Raw instrumentation HUD (renderer, screen, frame percentiles, RSS):
    /// hidden unless explicitly enabled with the `hud` launch extra or
    /// `HIGH_TV_HUD=1`.
    pub show_hud: bool,
}

impl RuntimeConfig {
    /// Resolve configuration from Android intent extras, then environment
    /// variables, then safe defaults.
    pub fn load() -> Self {
        Self {
            settings_package: runtime_value("settings-package", "HIGH_TV_SETTINGS_PACKAGE")
                .unwrap_or_else(|| DEFAULT_SETTINGS_PACKAGE.to_string()),
            streamx_base_url: base_url(
                "streamx-base-url",
                "HIGH_TV_STREAMX_BASE_URL",
                STREAMX_BASE_URL,
            ),
            itunes_base_url: base_url(
                "itunes-base-url",
                "HIGH_TV_ITUNES_BASE_URL",
                ITUNES_BASE_URL,
            ),
            open_meteo_base_url: base_url(
                "open-meteo-base-url",
                "HIGH_TV_OPEN_METEO_BASE_URL",
                OPEN_METEO_BASE_URL,
            ),
            thesportsdb_base_url: base_url(
                "thesportsdb-base-url",
                "HIGH_TV_THESPORTSDB_BASE_URL",
                THESPORTSDB_BASE_URL,
            ),
            online_radios_base_url: base_url(
                "online-radios-base-url",
                "HIGH_TV_ONLINE_RADIOS_BASE_URL",
                ONLINE_RADIOS_BASE_URL,
            ),
            ipwho_base_url: base_url("ipwho-base-url", "HIGH_TV_IPWHO_BASE_URL", IPWHO_BASE_URL),
            mysubs_base_url: base_url(
                "mysubs-base-url",
                "HIGH_TV_MYSUBS_BASE_URL",
                MYSUBS_BASE_URL,
            ),
            debrid_key: secret_value("debrid-key", "HIGH_TV_DEBRID_KEY"),
            rd_key: secret_value("rd-key", "HIGH_TV_RD_KEY"),
            debrid_base_url: base_url(
                "debrid-base-url",
                "HIGH_TV_DEBRID_BASE_URL",
                DEBRID_BASE_URL,
            ),
            rd_base_url: base_url("rd-base-url", "HIGH_TV_RD_BASE_URL", RD_BASE_URL),
            premiumize_key: secret_value("premiumize-key", "HIGH_TV_PREMIUMIZE_KEY"),
            premiumize_base_url: base_url(
                "premiumize-base-url",
                "HIGH_TV_PREMIUMIZE_BASE_URL",
                PREMIUMIZE_BASE_URL,
            ),
            zilean_base_url: zilean_base_url(),
            tmdb_key: secret_value("tmdb-key", "HIGH_TV_TMDB_API_KEY"),
            tmdb_api_base_url: base_url(
                "tmdb-api-base-url",
                "HIGH_TV_TMDB_API_BASE_URL",
                TMDB_API_BASE_URL,
            ),
            // `base_url` trims the slash; image paths are appended as
            // `{base}{size}{path}`, so TMDB_IMAGE_BASE_URL-style roots keep it.
            tmdb_image_base_url: format!(
                "{}/",
                base_url(
                    "tmdb-image-base-url",
                    "HIGH_TV_TMDB_IMAGE_BASE_URL",
                    TMDB_IMAGE_BASE_URL,
                )
                .trim_end_matches('/')
            ),
            tvdb_key: secret_value("tvdb-key", "HIGH_TV_TVDB_API_KEY"),
            // Not `secret_value`: user JWTs can exceed its length cap.
            tmdb_access_token: runtime_value_limited(
                "tmdb-access-token",
                "HIGH_TV_TMDB_ACCESS_TOKEN",
                MAX_TOKEN_LEN,
            )
            .filter(|token| token.chars().all(|c| c.is_ascii_graphic())),
            tvdb_pin: secret_value("tvdb-pin", "HIGH_TV_TVDB_PIN"),
            tvdb_base_url: base_url("tvdb-base-url", "HIGH_TV_TVDB_BASE_URL", TVDB_BASE_URL),
            fanarttv_base_url: base_url(
                "fanarttv-base-url",
                "HIGH_TV_FANARTTV_BASE_URL",
                FANARTTV_BASE_URL,
            ),
            fanarttv_key: secret_value("fanarttv-key", "HIGH_TV_FANARTTV_KEY"),
            rpdb_base_url: base_url("rpdb-base-url", "HIGH_TV_RPDB_BASE_URL", RPDB_BASE_URL),
            rpdb_key: secret_value("rpdb-key", "HIGH_TV_RPDB_KEY"),
            xtream_server: runtime_value("xtream-server", "HIGH_TV_XTREAM_SERVER")
                .map(|value| value.trim().trim_end_matches('/').to_string())
                .filter(|value| is_allowed_fetch_url(value)),
            xtream_username: secret_value("xtream-username", "HIGH_TV_XTREAM_USERNAME"),
            xtream_password: secret_value("xtream-password", "HIGH_TV_XTREAM_PASSWORD"),
            trakt_client_id: secret_value("trakt-client-id", "HIGH_TV_TRAKT_CLIENT_ID"),
            trakt_client_secret: secret_value("trakt-client-secret", "HIGH_TV_TRAKT_CLIENT_SECRET"),
            simkl_client_id: secret_value("simkl-client-id", "HIGH_TV_SIMKL_CLIENT_ID"),
            trakt_api_base_url: base_url(
                "trakt-api-base-url",
                "HIGH_TV_TRAKT_API_BASE_URL",
                TRAKT_API_BASE_URL,
            ),
            simkl_api_base_url: base_url(
                "simkl-api-base-url",
                "HIGH_TV_SIMKL_API_BASE_URL",
                SIMKL_API_BASE_URL,
            ),
            theme_request: runtime_value("theme", "HIGH_TV_THEME"),
            glass_request: runtime_value("glass", "HIGH_TV_GLASS"),
            accent_request: runtime_value("accent", "HIGH_TV_ACCENT"),
            playlist_channel_limit: playlist_channel_limit(),
            guide_xml_max_bytes: guide_xml_max_bytes(),
            show_hud: enabled_flag("hud", "HIGH_TV_HUD"),
        }
    }
}

/// Credentials saved in redb (typed on the TV or submitted from a phone).
/// Shared across every `RuntimeConfig` clone so a phone submission takes
/// effect immediately without a restart; launch extras / env still win because
/// `apply_to` only fills fields the runtime config left empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Credentials {
    pub debrid_key: Option<String>,
    pub premiumize_key: Option<String>,
    pub rd_key: Option<String>,
    pub tmdb_key: Option<String>,
    pub tmdb_access_token: Option<String>,
    pub tvdb_key: Option<String>,
    pub tvdb_pin: Option<String>,
    pub trakt_client_id: Option<String>,
    pub trakt_client_secret: Option<String>,
    pub simkl_client_id: Option<String>,
    pub fanarttv_key: Option<String>,
    pub rpdb_key: Option<String>,
    pub xtream_server: Option<String>,
    pub xtream_username: Option<String>,
    pub xtream_password: Option<String>,
}

impl Credentials {
    /// Snapshot the current saved credentials from redb.
    pub fn from_prefs() -> Self {
        use crate::prefs as p;
        Self {
            debrid_key: p::load_credential(p::KEY_DEBRID_KEY),
            premiumize_key: p::load_credential(p::KEY_PREMIUMIZE_KEY),
            rd_key: p::load_credential(p::KEY_RD_KEY),
            tmdb_key: p::load_credential(p::KEY_TMDB_KEY),
            tmdb_access_token: p::load_credential(p::KEY_TMDB_TOKEN),
            tvdb_key: p::load_credential(p::KEY_TVDB_KEY),
            tvdb_pin: p::load_credential(p::KEY_TVDB_PIN),
            trakt_client_id: p::load_credential(p::KEY_TRAKT_CLIENT_ID),
            trakt_client_secret: p::load_credential(p::KEY_TRAKT_CLIENT_SECRET),
            simkl_client_id: p::load_credential(p::KEY_SIMKL_CLIENT_ID),
            fanarttv_key: p::load_credential(p::KEY_FANARTTV_KEY),
            rpdb_key: p::load_credential(p::KEY_RPDB_KEY),
            xtream_server: p::load_credential(p::KEY_XTREAM_SERVER),
            xtream_username: p::load_credential(p::KEY_XTREAM_USERNAME),
            xtream_password: p::load_credential(p::KEY_XTREAM_PASSWORD),
        }
    }

    /// Fill missing credential slots on a config snapshot. Explicit launch
    /// extras and environment variables are never overwritten.
    pub fn apply_to(&self, cfg: &mut RuntimeConfig) {
        if cfg.debrid_key.is_none() {
            cfg.debrid_key = self.debrid_key.clone();
        }
        if cfg.premiumize_key.is_none() {
            cfg.premiumize_key = self.premiumize_key.clone();
        }
        if cfg.rd_key.is_none() {
            cfg.rd_key = self.rd_key.clone();
        }
        if cfg.tmdb_key.is_none() {
            cfg.tmdb_key = self.tmdb_key.clone();
        }
        if cfg.tmdb_access_token.is_none() {
            cfg.tmdb_access_token = self.tmdb_access_token.clone();
        }
        if cfg.tvdb_key.is_none() {
            cfg.tvdb_key = self.tvdb_key.clone();
        }
        if cfg.tvdb_pin.is_none() {
            cfg.tvdb_pin = self.tvdb_pin.clone();
        }
        if cfg.trakt_client_id.is_none() {
            cfg.trakt_client_id = self.trakt_client_id.clone();
        }
        if cfg.trakt_client_secret.is_none() {
            cfg.trakt_client_secret = self.trakt_client_secret.clone();
        }
        if cfg.simkl_client_id.is_none() {
            cfg.simkl_client_id = self.simkl_client_id.clone();
        }
        if cfg.fanarttv_key.is_none() {
            cfg.fanarttv_key = self.fanarttv_key.clone();
        }
        if cfg.rpdb_key.is_none() {
            cfg.rpdb_key = self.rpdb_key.clone();
        }
        if cfg.xtream_server.is_none() {
            cfg.xtream_server = self.xtream_server.clone();
        }
        if cfg.xtream_username.is_none() {
            cfg.xtream_username = self.xtream_username.clone();
        }
        if cfg.xtream_password.is_none() {
            cfg.xtream_password = self.xtream_password.clone();
        }
    }

    /// Update one credential slot by its stable redb key. `None` clears it.
    fn set(&mut self, key: &str, value: Option<String>) {
        match key {
            crate::prefs::KEY_DEBRID_KEY => self.debrid_key = value,
            crate::prefs::KEY_PREMIUMIZE_KEY => self.premiumize_key = value,
            crate::prefs::KEY_RD_KEY => self.rd_key = value,
            crate::prefs::KEY_TMDB_KEY => self.tmdb_key = value,
            crate::prefs::KEY_TMDB_TOKEN => self.tmdb_access_token = value,
            crate::prefs::KEY_TVDB_KEY => self.tvdb_key = value,
            crate::prefs::KEY_TVDB_PIN => self.tvdb_pin = value,
            crate::prefs::KEY_TRAKT_CLIENT_ID => self.trakt_client_id = value,
            crate::prefs::KEY_TRAKT_CLIENT_SECRET => self.trakt_client_secret = value,
            crate::prefs::KEY_SIMKL_CLIENT_ID => self.simkl_client_id = value,
            crate::prefs::KEY_FANARTTV_KEY => self.fanarttv_key = value,
            crate::prefs::KEY_RPDB_KEY => self.rpdb_key = value,
            crate::prefs::KEY_XTREAM_SERVER => self.xtream_server = value,
            crate::prefs::KEY_XTREAM_USERNAME => self.xtream_username = value,
            crate::prefs::KEY_XTREAM_PASSWORD => self.xtream_password = value,
            _ => {}
        }
    }
}

static LIVE_CREDENTIALS: std::sync::OnceLock<std::sync::RwLock<Credentials>> =
    std::sync::OnceLock::new();

fn live_slot() -> &'static std::sync::RwLock<Credentials> {
    LIVE_CREDENTIALS.get_or_init(|| std::sync::RwLock::new(Credentials::from_prefs()))
}

/// Current in-memory saved credentials.
pub fn live_credentials() -> Credentials {
    live_slot()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Update one saved credential in memory (after redb has been written).
pub fn refresh_live_credential(key: &str, value: Option<String>) {
    live_slot()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .set(key, value);
}

/// Overlay saved credentials on a config snapshot for consumers that captured
/// an `Arc<RuntimeConfig>` before a phone submission.
pub fn apply_credentials(cfg: &mut RuntimeConfig) {
    live_credentials().apply_to(cfg);
}

/// Validate the shape of a credential submitted from the phone: visible ASCII,
/// bounded length. TMDb's v4 read-access token is a long JWT, so it gets a
/// higher cap than ordinary API keys.
pub fn is_valid_credential(key: &str, value: &str) -> bool {
    let limit = if key == crate::prefs::KEY_TMDB_TOKEN {
        MAX_TOKEN_LEN
    } else {
        MAX_SECRET_LEN
    };
    !value.is_empty() && value.len() <= limit && value.chars().all(|c| c.is_ascii_graphic())
}

/// An explicit opt-in boolean override: only a truthy runtime value enables.
fn enabled_flag(intent_key: &str, env_key: &str) -> bool {
    runtime_value(intent_key, env_key).is_some_and(|value| {
        matches!(
            value.to_ascii_lowercase().as_str(),
            "1" | "true" | "on" | "yes"
        )
    })
}

/// Devices reporting a Java heap budget under this many MB get the compact
/// limits: the 400-channel playlist + 192 MB guide ceiling were measured on
/// a healthy 2019 box, and a 1 GB-RAM TV stick cannot carry them.
const LOW_MEMORY_CLASS_MB: i32 = 192;

/// The device's Java heap budget in MB; 256 (the healthy default) when the
/// Android bridge is unavailable (host builds/tests).
fn device_memory_class_mb() -> i32 {
    #[cfg(target_os = "android")]
    {
        crate::android::memory_class_mb().unwrap_or(256)
    }
    #[cfg(not(target_os = "android"))]
    {
        256
    }
}

/// Playlist channel cap: explicit override, then the memory-class scale.
fn playlist_channel_limit() -> usize {
    if let Some(raw) = runtime_value("playlist-limit", "HIGH_TV_PLAYLIST_LIMIT")
        .and_then(|value| value.trim().parse::<usize>().ok())
    {
        return raw.clamp(50, PLAYLIST_CHANNEL_LIMIT * 10);
    }
    if device_memory_class_mb() < LOW_MEMORY_CLASS_MB {
        PLAYLIST_CHANNEL_LIMIT / 2
    } else {
        PLAYLIST_CHANNEL_LIMIT
    }
}

/// Gunzipped-guide inflate cap: explicit override, then the memory scale.
fn guide_xml_max_bytes() -> u64 {
    if let Some(raw) = runtime_value("guide-xml-cap", "HIGH_TV_GUIDE_XML_CAP")
        .and_then(|value| value.trim().parse::<u64>().ok())
    {
        return raw.clamp(4 * 1024 * 1024, crate::home::MAX_GUIDE_XML_BYTES);
    }
    if device_memory_class_mb() < LOW_MEMORY_CLASS_MB {
        crate::home::MAX_GUIDE_XML_BYTES / 2
    } else {
        crate::home::MAX_GUIDE_XML_BYTES
    }
}

/// Upper bound for any runtime override string (intent extra or env var).
const MAX_RUNTIME_VALUE_LEN: usize = 1024;

/// TMDb v4 read-access tokens are long JWTs; must match `is_valid_credential`.
const MAX_TOKEN_LEN: usize = 4096;
/// Upper bound for API keys / tokens.
const MAX_SECRET_LEN: usize = 256;

/// Resolve a base URL override; only HTTPS (or loopback HTTP for local
/// testing) is accepted, anything else is logged and ignored.
fn base_url(intent_key: &str, env_key: &str, default: &str) -> String {
    match runtime_value(intent_key, env_key) {
        Some(value) => {
            let trimmed = value.trim_end_matches('/').to_string();
            if is_allowed_base_url(&trimmed) {
                trimmed
            } else {
                log::warn!("config: ignoring unsafe {intent_key} override (HTTPS required)");
                default.to_string()
            }
        }
        None => default.to_string(),
    }
}

/// Like `base_url` for a provider with no default: unset or unsafe is `None`.
#[cfg_attr(not(test), allow(dead_code))]
fn optional_base_url(intent_key: &str, env_key: &str) -> Option<String> {
    Some(base_url(intent_key, env_key, "")).filter(|url| !url.is_empty())
}

/// Zilean instance: explicit override (or `off`/`none` to disable), else the
/// public keyless instance. An unsafe override logs and keeps the default.
fn zilean_base_url() -> Option<String> {
    match runtime_value("zilean-base-url", "HIGH_TV_ZILEAN_BASE_URL") {
        Some(value)
            if matches!(
                value.to_ascii_lowercase().as_str(),
                "off" | "none" | "disabled"
            ) =>
        {
            None
        }
        Some(value) => {
            let trimmed = value.trim_end_matches('/').to_string();
            if is_allowed_base_url(&trimmed) {
                Some(trimmed)
            } else {
                log::warn!("config: ignoring unsafe zilean-base-url override (HTTPS required)");
                Some(ZILEAN_BASE_URL.to_string())
            }
        }
        None => Some(ZILEAN_BASE_URL.to_string()),
    }
}

/// Validate a playlist/guide URL override: any `http(s)://host/...` URL is
/// allowed (IPTV playlists are sometimes plain HTTP), other schemes are not.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn allowed_fetch_url(candidate: Option<String>) -> Option<String> {
    candidate.filter(|value| {
        let ok = is_allowed_fetch_url(value);
        if !ok {
            log::warn!("config: ignoring unsafe URL override (http/https only)");
        }
        ok
    })
}

/// Accept an HTTPS URL with a host, or plain HTTP only for loopback /
/// emulator hosts (local provider testing). Base URLs reject query strings;
/// artwork URLs allow them because some artwork CDNs sign URLs.
fn is_allowed_url(value: &str, allow_query: bool) -> bool {
    if value.chars().any(|c| c.is_whitespace() || c.is_control())
        || value.contains('#')
        || (!allow_query && value.contains('?'))
    {
        return false;
    }
    let Some(rest) = value.strip_prefix("https://") else {
        return value
            .strip_prefix("http://")
            .is_some_and(|rest| authority(rest).is_some_and(is_loopback_host));
    };
    authority(rest).is_some()
}

/// Accept an HTTPS base URL with a host, or plain HTTP only for loopback /
/// emulator hosts (local provider testing).
pub fn is_allowed_base_url(value: &str) -> bool {
    is_allowed_url(value, false)
}

/// Accept a playlist/guide fetch override URL: any `https://` host, or plain
/// `http://` only for loopback/emulator hosts (localhost, 127.0.0.1, ::1,
/// 10.0.2.2). This is a scheme-and-shape check only — it blocks remote
/// cleartext and embedded credentials, NOT arbitrary HTTPS hosts (so an
/// intent extra can point the launcher at any HTTPS playlist).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn is_allowed_fetch_url(value: &str) -> bool {
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    value
        .strip_prefix("https://")
        .map(|rest| authority(rest).is_some())
        .or_else(|| {
            value
                .strip_prefix("http://")
                .map(|rest| authority(rest).is_some_and(is_loopback_host))
        })
        .unwrap_or(false)
}

/// Accept an Xtream Codes server URL: HTTPS with any host, or plain HTTP
/// only for loopback/emulator hosts and private LAN ranges (`10.x`,
/// `172.16–31.x`, `192.168.x`). Xtream panels are conventionally handed out
/// as `http://host:port` on a home LAN, so remote private IPs are permitted
/// here unlike other fetch URLs.
pub fn is_allowed_xtream_server(value: &str) -> bool {
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) || value.contains('#') {
        return false;
    }
    let Some(rest) = value.strip_prefix("https://") else {
        return value
            .strip_prefix("http://")
            .is_some_and(|rest| authority(rest).is_some_and(is_private_or_loopback_host));
    };
    authority(rest).is_some()
}

/// Loopback host or a private IPv4 address (RFC 1918): `10.x`, `172.16–31.x`,
/// `192.168.x`.
fn is_private_or_loopback_host(authority: &str) -> bool {
    let host = host_of(authority).to_ascii_lowercase();
    // Loopback (host is already extracted, so bare `::1` matches too).
    if matches!(
        host.as_str(),
        "localhost" | "127.0.0.1" | "::1" | "10.0.2.2"
    ) {
        return true;
    }
    // The whole host must be a dotted quad: matching only the leading label
    // lets `http://10.evil.example` through as a "LAN" host.
    let mut octets = host.split('.');
    let (Some(a), Some(b), Some(c), Some(d), None) = (
        octets.next(),
        octets.next(),
        octets.next(),
        octets.next(),
        octets.next(),
    ) else {
        return false;
    };
    let (Ok(a), Ok(b), Ok(_), Ok(_)) = (
        a.parse::<u8>(),
        b.parse::<u8>(),
        c.parse::<u8>(),
        d.parse::<u8>(),
    ) else {
        return false;
    };
    match a {
        10 => true,
        172 => (16..=31).contains(&b),
        192 => b == 168,
        _ => false,
    }
}

/// Accept an artwork URL: HTTPS with a host (query strings allowed, since
/// some artwork CDNs sign URLs), or loopback HTTP for local testing.
pub fn is_allowed_artwork_url(value: &str) -> bool {
    is_allowed_url(value, true)
}

/// Authority (host[:port]) of a URL body after the scheme. Rejects empty
/// authorities, whitespace and embedded credentials.
fn authority(after_scheme: &str) -> Option<&str> {
    let end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let auth = &after_scheme[..end];
    if auth.is_empty()
        || auth.contains('@')
        || auth.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    Some(auth)
}

fn host_of(authority: &str) -> &str {
    if let Some(rest) = authority.strip_prefix('[') {
        // IPv6 literal: [::1]:8080
        match rest.find(']') {
            Some(end) => &rest[..end],
            None => rest,
        }
    } else {
        authority.split(':').next().unwrap_or(authority)
    }
}

fn is_loopback_host(authority: &str) -> bool {
    matches!(
        host_of(authority).to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1" | "10.0.2.2"
    )
}

/// Resolve a configuration value from a launch extra (Android) or environment
/// variable (desktop/fallback). Empty, oversize or control-laden values count
/// as unset.
fn runtime_value(intent_key: &str, env_key: &str) -> Option<String> {
    runtime_value_limited(intent_key, env_key, MAX_RUNTIME_VALUE_LEN)
}

fn runtime_value_limited(intent_key: &str, env_key: &str, limit: usize) -> Option<String> {
    #[cfg(target_os = "android")]
    #[allow(clippy::collapsible_if)]
    if let Some(value) = crate::android::intent_extra(intent_key) {
        if let Some(value) = sanitize_runtime_value_limited(&value, limit) {
            return Some(value);
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = intent_key;
    std::env::var(env_key)
        .ok()
        .and_then(|value| sanitize_runtime_value_limited(&value, limit))
}

fn sanitize_runtime_value_limited(value: &str, limit: usize) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > limit || value.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(value.to_string())
}

/// Resolve an API key or token; malformed values are logged and ignored.
fn secret_value(intent_key: &str, env_key: &str) -> Option<String> {
    let value = runtime_value(intent_key, env_key)?;
    if !is_valid_secret(&value) {
        log::warn!("config: ignoring malformed {intent_key} value");
        return None;
    }
    Some(value)
}

/// Keys must be non-empty visible ASCII with no whitespace, within bounds.
fn is_valid_secret(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_SECRET_LEN
        && value.chars().all(|c| c.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_urls_require_https_except_loopback_http() {
        assert!(is_allowed_base_url("https://api.streamx.qzz.io"));
        assert!(is_allowed_base_url("https://api.torbox.app/"));
        assert!(is_allowed_base_url("http://localhost:8080"));
        assert!(is_allowed_base_url("http://127.0.0.1:9000"));
        assert!(is_allowed_base_url("http://[::1]:8080"));
        assert!(is_allowed_base_url("http://10.0.2.2:8080"));
        // Remote plain HTTP would leak API keys -> rejected.
        assert!(!is_allowed_base_url("http://api.torbox.app"));
        assert!(!is_allowed_base_url("http://192.168.1.50"));
        assert!(!is_allowed_base_url("file:///etc/passwd"));
        assert!(!is_allowed_base_url("https://"));
        assert!(!is_allowed_base_url("https://user:pass@evil.example"));
        assert!(!is_allowed_base_url("https://api.example/ path"));
    }

    #[test]
    fn artwork_urls_allow_https_queries_and_reject_unsafe_schemes() {
        assert!(is_allowed_artwork_url(
            "https://image.tmdb.org/t/p/w1280/a.jpg"
        ));
        assert!(is_allowed_artwork_url(
            "https://cdn.example/img.jpg?token=abc&size=big"
        ));
        assert!(is_allowed_artwork_url("http://127.0.0.1:8080/a.jpg"));
        assert!(!is_allowed_artwork_url("http://cdn.example/img.jpg"));
        assert!(!is_allowed_artwork_url("file:///etc/passwd"));
        assert!(!is_allowed_artwork_url(
            "https://user:pass@cdn.example/img.jpg"
        ));
        assert!(!is_allowed_artwork_url("https://cdn.example/img.jpg#frag"));
        assert!(!is_allowed_artwork_url("https://cdn.example/a b.jpg"));
    }

    #[test]
    fn zilean_defaults_to_the_public_instance_and_can_be_disabled() {
        unsafe { std::env::remove_var("HIGH_TV_ZILEAN_BASE_URL") };
        assert_eq!(zilean_base_url().as_deref(), Some(ZILEAN_BASE_URL));
        unsafe { std::env::set_var("HIGH_TV_ZILEAN_BASE_URL", "off") };
        assert_eq!(zilean_base_url(), None);
        unsafe { std::env::set_var("HIGH_TV_ZILEAN_BASE_URL", "https://zilean.example/") };
        assert_eq!(zilean_base_url().as_deref(), Some("https://zilean.example"));
        unsafe { std::env::set_var("HIGH_TV_ZILEAN_BASE_URL", "http://zilean.example") };
        assert_eq!(zilean_base_url().as_deref(), Some(ZILEAN_BASE_URL));
        unsafe { std::env::remove_var("HIGH_TV_ZILEAN_BASE_URL") };
    }

    #[test]
    fn xtream_servers_allow_private_lan_http_and_https() {
        // HTTPS any host is fine.
        assert!(is_allowed_xtream_server("https://panel.example:8443"));
        assert!(is_allowed_xtream_server("https://192.168.1.50:8080"));
        // Loopback plain HTTP is fine.
        assert!(is_allowed_xtream_server("http://127.0.0.1:8080"));
        assert!(is_allowed_xtream_server("http://localhost:8080"));
        assert!(is_allowed_xtream_server("http://[::1]:8080"));
        assert!(is_allowed_xtream_server("http://10.0.2.2:8080"));
        // Private LAN plain HTTP is fine (Xtream's typical deployment).
        assert!(is_allowed_xtream_server("http://192.168.1.50:8080"));
        assert!(is_allowed_xtream_server("http://10.0.0.1"));
        assert!(is_allowed_xtream_server("http://172.16.0.1:8000"));
        assert!(is_allowed_xtream_server("http://172.31.255.254"));
        // 172.15.x and 172.32.x are NOT private.
        assert!(!is_allowed_xtream_server("http://172.15.0.1"));
        assert!(!is_allowed_xtream_server("http://172.32.0.1"));
        // Remote public plain HTTP is still rejected (SSRF/cleartext risk).
        assert!(!is_allowed_xtream_server("http://panel.example:8080"));
        assert!(!is_allowed_xtream_server("http://8.8.8.8"));
        assert!(!is_allowed_xtream_server("http://203.0.113.50:8080?x=1"));
        // Unsafe schemes / malformed are rejected.
        assert!(!is_allowed_xtream_server("file:///etc/passwd"));
        assert!(!is_allowed_xtream_server("ftp://panel.example"));
        assert!(!is_allowed_xtream_server("javascript:alert(1)"));
        assert!(!is_allowed_xtream_server("https://"));
        assert!(!is_allowed_xtream_server("https://user:pass@evil.example"));
        assert!(!is_allowed_xtream_server("https://panel.example/ path"));
    }

    #[test]
    fn xtream_servers_reject_hostnames_that_only_look_private() {
        for host in [
            "http://10.evil.example",
            "http://10.0.0.1.evil.example",
            "http://172.16.evil.example",
            "http://192.168.evil.example",
        ] {
            assert!(!is_allowed_xtream_server(host), "{host}");
        }
    }

    #[test]
    fn fetch_urls_allow_https_playlists_and_loopback_http_but_not_remote_http() {
        assert!(is_allowed_fetch_url(
            "https://dearbulut.github.io/iptv/playlists/best.m3u"
        ));
        assert!(is_allowed_fetch_url("http://10.0.2.2:8080/list.m3u"));
        assert!(is_allowed_fetch_url("http://localhost/list.m3u"));
        assert!(is_allowed_fetch_url("http://127.0.0.1/list.m3u"));
        assert!(is_allowed_fetch_url("http://[::1]/list.m3u"));
        // Remote plain HTTP is rejected (cleartext + SSRF risk).
        assert!(!is_allowed_fetch_url("http://iptv.example/list.m3u"));
        assert!(!is_allowed_fetch_url("http://192.168.1.50/list.m3u"));
        assert!(!is_allowed_fetch_url("file:///sdcard/list.m3u"));
        assert!(!is_allowed_fetch_url("ftp://iptv.example/list.m3u"));
        assert!(!is_allowed_fetch_url("javascript:alert(1)"));
        assert!(!is_allowed_fetch_url("https://example.com/a b"));
        assert!(allowed_fetch_url(None).is_none());
        assert!(allowed_fetch_url(Some("file:///x".into())).is_none());
    }

    #[test]
    fn secrets_accept_tokens_and_reject_malformed() {
        assert!(is_valid_secret("a1b2-c3_D4.e5"));
        assert!(!is_valid_secret(""));
        assert!(!is_valid_secret("abc def"));
        assert!(!is_valid_secret("abc\u{7f}"));
        assert!(!is_valid_secret("abc\ndef"));
        assert!(!is_valid_secret("clé"));
        assert!(is_valid_secret(&"a".repeat(MAX_SECRET_LEN)));
        assert!(!is_valid_secret(&"a".repeat(MAX_SECRET_LEN + 1)));
    }

    #[test]
    fn base_url_overrides_apply_only_when_safe() {
        unsafe { std::env::set_var("HIGH_TV_TEST_SAFE_URL", "https://zilean.example/") };
        unsafe { std::env::set_var("HIGH_TV_TEST_UNSAFE_URL", "http://zilean.example") };
        assert_eq!(
            base_url("x", "HIGH_TV_TEST_SAFE_URL", RD_BASE_URL),
            "https://zilean.example"
        );
        assert_eq!(
            base_url("x", "HIGH_TV_TEST_UNSAFE_URL", RD_BASE_URL),
            RD_BASE_URL
        );
        assert_eq!(
            optional_base_url("x", "HIGH_TV_TEST_SAFE_URL").as_deref(),
            Some("https://zilean.example")
        );
        assert_eq!(optional_base_url("x", "HIGH_TV_TEST_UNSAFE_URL"), None);
        assert_eq!(optional_base_url("x", "HIGH_TV_TEST_UNSET_URL"), None);
    }

    #[test]
    fn artwork_keys_reject_malformed_secrets() {
        unsafe { std::env::set_var("HIGH_TV_TEST_GOOD_KEY", " abc123 ") };
        unsafe { std::env::set_var("HIGH_TV_TEST_BAD_KEY", "abc 123") };
        assert_eq!(
            secret_value("x", "HIGH_TV_TEST_GOOD_KEY").as_deref(),
            Some("abc123")
        );
        assert_eq!(secret_value("x", "HIGH_TV_TEST_BAD_KEY"), None);
        assert_eq!(secret_value("x", "HIGH_TV_TEST_UNSET_KEY"), None);
    }

    #[test]
    fn artwork_base_url_overrides_round_trip() {
        unsafe { std::env::set_var("HIGH_TV_TEST_TVDB_URL", "http://10.0.2.2:8080/v4/") };
        assert_eq!(
            base_url("x", "HIGH_TV_TEST_TVDB_URL", TVDB_BASE_URL),
            "http://10.0.2.2:8080/v4"
        );
        assert_eq!(
            base_url("x", "HIGH_TV_TEST_UNSET_URL", TVDB_BASE_URL),
            TVDB_BASE_URL
        );
    }

    #[test]
    fn account_api_roots_are_safe_defaults() {
        for url in [TRAKT_API_BASE_URL, SIMKL_API_BASE_URL] {
            assert!(is_allowed_base_url(url));
        }
        unsafe { std::env::set_var("HIGH_TV_TEST_TRAKT_URL", "http://api.trakt.tv") };
        assert_eq!(
            base_url("x", "HIGH_TV_TEST_TRAKT_URL", TRAKT_API_BASE_URL),
            TRAKT_API_BASE_URL
        );
    }

    #[test]
    fn device_limits_honor_overrides_and_clamp() {
        // Explicit override, clamped into a sane range both ways.
        unsafe { std::env::set_var("HIGH_TV_PLAYLIST_LIMIT", "120") };
        assert_eq!(playlist_channel_limit(), 120);
        unsafe { std::env::set_var("HIGH_TV_PLAYLIST_LIMIT", "5") };
        assert_eq!(playlist_channel_limit(), 50);
        unsafe { std::env::set_var("HIGH_TV_PLAYLIST_LIMIT", "999999") };
        assert_eq!(playlist_channel_limit(), PLAYLIST_CHANNEL_LIMIT * 10);
        // Junk falls back to the memory-scaled default (full cap on host).
        unsafe { std::env::set_var("HIGH_TV_PLAYLIST_LIMIT", "lots") };
        assert_eq!(playlist_channel_limit(), PLAYLIST_CHANNEL_LIMIT);
        unsafe { std::env::remove_var("HIGH_TV_PLAYLIST_LIMIT") };

        unsafe { std::env::set_var("HIGH_TV_GUIDE_XML_CAP", (64 * 1024 * 1024).to_string()) };
        assert_eq!(guide_xml_max_bytes(), 64 * 1024 * 1024);
        unsafe { std::env::set_var("HIGH_TV_GUIDE_XML_CAP", "tiny") };
        assert_eq!(guide_xml_max_bytes(), crate::home::MAX_GUIDE_XML_BYTES);
        unsafe { std::env::remove_var("HIGH_TV_GUIDE_XML_CAP") };
    }

    #[test]
    fn runtime_values_are_trimmed_and_bounded() {
        let s = |v: &str| sanitize_runtime_value_limited(v, MAX_RUNTIME_VALUE_LEN);
        assert_eq!(s("  abc  "), Some("abc".into()));
        assert_eq!(s("   "), None);
        assert_eq!(s("abc\nrenderer=x"), None);
        assert_eq!(s(&"a".repeat(MAX_RUNTIME_VALUE_LEN + 1)), None);
    }

    #[test]
    fn debug_hud_needs_an_explicit_truthy_opt_in() {
        let key = "HIGH_TV_TEST_HUD";
        unsafe { std::env::remove_var(key) };
        assert!(!enabled_flag("x", key));
        unsafe { std::env::set_var(key, "off") };
        assert!(!enabled_flag("x", key));
        unsafe { std::env::set_var(key, "TRUE") };
        assert!(enabled_flag("x", key));
        unsafe { std::env::set_var(key, "1") };
        assert!(enabled_flag("x", key));
    }
}
