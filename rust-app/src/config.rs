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
pub const PREMIUMIZE_BASE_URL: &str = "https://www.premiumize.me";
/// TMDb API and image roots (optional backdrop artwork; needs the user's key).
pub const TMDB_API_BASE_URL: &str = "https://api.themoviedb.org/3";
pub const TMDB_IMAGE_BASE_URL: &str = "https://image.tmdb.org/t/p/";
/// TheTVDB v4 API root (optional artwork fallback; needs the user's key).
pub const TVDB_BASE_URL: &str = "https://api4.thetvdb.com/v4";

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
    /// No default: cached-torrent search is disabled when unset.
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
            mysubs_base_url: base_url("mysubs-base-url", "HIGH_TV_MYSUBS_BASE_URL", MYSUBS_BASE_URL),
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
            zilean_base_url: optional_base_url("zilean-base-url", "HIGH_TV_ZILEAN_BASE_URL"),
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
            tmdb_access_token: runtime_value("tmdb-access-token", "HIGH_TV_TMDB_ACCESS_TOKEN")
                .filter(|token| token.chars().all(|c| c.is_ascii_graphic())),
            tvdb_pin: secret_value("tvdb-pin", "HIGH_TV_TVDB_PIN"),
            tvdb_base_url: base_url("tvdb-base-url", "HIGH_TV_TVDB_BASE_URL", TVDB_BASE_URL),
            trakt_client_id: secret_value("trakt-client-id", "HIGH_TV_TRAKT_CLIENT_ID"),
            trakt_client_secret: secret_value(
                "trakt-client-secret",
                "HIGH_TV_TRAKT_CLIENT_SECRET",
            ),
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
        }
    }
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
fn optional_base_url(intent_key: &str, env_key: &str) -> Option<String> {
    Some(base_url(intent_key, env_key, "")).filter(|url| !url.is_empty())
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

/// Accept an HTTPS base URL with a host, or plain HTTP only for loopback /
/// emulator hosts (local provider testing).
pub fn is_allowed_base_url(value: &str) -> bool {
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) || value.contains(['?', '#']) {
        return false;
    }
    let Some(rest) = value.strip_prefix("https://") else {
        return match value.strip_prefix("http://") {
            Some(rest) => authority(rest).is_some_and(is_loopback_host),
            None => false,
        };
    };
    authority(rest).is_some()
}

/// Accept `http(s)://host...` with a non-empty authority and no userinfo.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn is_allowed_fetch_url(value: &str) -> bool {
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        .and_then(authority)
        .is_some()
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
    #[cfg(target_os = "android")]
    if let Some(value) = crate::android::intent_extra(intent_key) {
        if let Some(value) = sanitize_runtime_value(&value) {
            return Some(value);
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = intent_key;
    std::env::var(env_key)
        .ok()
        .and_then(|value| sanitize_runtime_value(&value))
}

fn sanitize_runtime_value(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > MAX_RUNTIME_VALUE_LEN
        || value.chars().any(|c| c.is_control())
    {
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
    fn fetch_urls_allow_http_playlists_but_reject_other_schemes() {
        assert!(is_allowed_fetch_url("https://dearbulut.github.io/iptv/playlists/best.m3u"));
        assert!(is_allowed_fetch_url("http://iptv.example/list.m3u"));
        assert!(is_allowed_fetch_url("http://10.0.2.2:8080/list.m3u"));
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
        std::env::set_var("HIGH_TV_TEST_SAFE_URL", "https://zilean.example/");
        std::env::set_var("HIGH_TV_TEST_UNSAFE_URL", "http://zilean.example");
        assert_eq!(
            base_url("x", "HIGH_TV_TEST_SAFE_URL", RD_BASE_URL),
            "https://zilean.example"
        );
        assert_eq!(base_url("x", "HIGH_TV_TEST_UNSAFE_URL", RD_BASE_URL), RD_BASE_URL);
        assert_eq!(
            optional_base_url("x", "HIGH_TV_TEST_SAFE_URL").as_deref(),
            Some("https://zilean.example")
        );
        assert_eq!(optional_base_url("x", "HIGH_TV_TEST_UNSAFE_URL"), None);
        assert_eq!(optional_base_url("x", "HIGH_TV_TEST_UNSET_URL"), None);
    }

    #[test]
    fn artwork_keys_reject_malformed_secrets() {
        std::env::set_var("HIGH_TV_TEST_GOOD_KEY", " abc123 ");
        std::env::set_var("HIGH_TV_TEST_BAD_KEY", "abc 123");
        assert_eq!(
            secret_value("x", "HIGH_TV_TEST_GOOD_KEY").as_deref(),
            Some("abc123")
        );
        assert_eq!(secret_value("x", "HIGH_TV_TEST_BAD_KEY"), None);
        assert_eq!(secret_value("x", "HIGH_TV_TEST_UNSET_KEY"), None);
    }

    #[test]
    fn artwork_base_url_overrides_round_trip() {
        std::env::set_var("HIGH_TV_TEST_TVDB_URL", "http://10.0.2.2:8080/v4/");
        assert_eq!(
            base_url("x", "HIGH_TV_TEST_TVDB_URL", TVDB_BASE_URL),
            "http://10.0.2.2:8080/v4"
        );
        assert_eq!(base_url("x", "HIGH_TV_TEST_UNSET_URL", TVDB_BASE_URL), TVDB_BASE_URL);
    }

    #[test]
    fn account_api_roots_are_safe_defaults() {
        for url in [TRAKT_API_BASE_URL, SIMKL_API_BASE_URL] {
            assert!(is_allowed_base_url(url));
        }
        std::env::set_var("HIGH_TV_TEST_TRAKT_URL", "http://api.trakt.tv");
        assert_eq!(
            base_url("x", "HIGH_TV_TEST_TRAKT_URL", TRAKT_API_BASE_URL),
            TRAKT_API_BASE_URL
        );
    }

    #[test]
    fn device_limits_honor_overrides_and_clamp() {
        // Explicit override, clamped into a sane range both ways.
        std::env::set_var("HIGH_TV_PLAYLIST_LIMIT", "120");
        assert_eq!(playlist_channel_limit(), 120);
        std::env::set_var("HIGH_TV_PLAYLIST_LIMIT", "5");
        assert_eq!(playlist_channel_limit(), 50);
        std::env::set_var("HIGH_TV_PLAYLIST_LIMIT", "999999");
        assert_eq!(playlist_channel_limit(), PLAYLIST_CHANNEL_LIMIT * 10);
        // Junk falls back to the memory-scaled default (full cap on host).
        std::env::set_var("HIGH_TV_PLAYLIST_LIMIT", "lots");
        assert_eq!(playlist_channel_limit(), PLAYLIST_CHANNEL_LIMIT);
        std::env::remove_var("HIGH_TV_PLAYLIST_LIMIT");

        std::env::set_var("HIGH_TV_GUIDE_XML_CAP", (64 * 1024 * 1024).to_string());
        assert_eq!(guide_xml_max_bytes(), 64 * 1024 * 1024);
        std::env::set_var("HIGH_TV_GUIDE_XML_CAP", "tiny");
        assert_eq!(guide_xml_max_bytes(), crate::home::MAX_GUIDE_XML_BYTES);
        std::env::remove_var("HIGH_TV_GUIDE_XML_CAP");
    }

    #[test]
    fn runtime_values_are_trimmed_and_bounded() {
        assert_eq!(sanitize_runtime_value("  abc  "), Some("abc".into()));
        assert_eq!(sanitize_runtime_value("   "), None);
        assert_eq!(sanitize_runtime_value("abc\nrenderer=x"), None);
        assert_eq!(sanitize_runtime_value(&"a".repeat(MAX_RUNTIME_VALUE_LEN + 1)), None);
    }
}