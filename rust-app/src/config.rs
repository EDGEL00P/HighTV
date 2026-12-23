//! Runtime configuration and tunables.
//!
//! Deployment secrets and machine-specific overrides are never compiled into
//! the binary. On Android they come from launch intent extras
//! (`am start ... --es tmdb-key <key>`); on the host or as a fallback they
//! come from environment variables. Only safe defaults live in source.

use std::path::PathBuf;

/// Default Android TV settings package. Override with the `settings-package`
/// launch extra or `HIGH_TV_SETTINGS_PACKAGE`.
pub const DEFAULT_SETTINGS_PACKAGE: &str = "com.android.tv.settings";

/// Subdirectory under the app's private files dir for rustypipe's PO token
/// cache and the bundled botguard state.
pub const YOUTUBE_CACHE_SUBDIR: &str = "rustypipe_cache";

/// Channel cap applied after parsing a playlist.
pub const PLAYLIST_CHANNEL_LIMIT: usize = 400;
/// YouTube search result cap.
pub const YOUTUBE_SEARCH_LIMIT: usize = 20;
/// TMDb search result cap.
pub const TMDB_SEARCH_LIMIT: usize = 10;
/// Artwork entries fetched per kind (posters, backdrops) for a title.
pub const TMDB_ARTWORK_LIMIT: usize = 6;
/// Debrid add-and-resolve: max poll attempts and delay between polls.
pub const DEBRID_MAX_POLLS: u32 = 30;
pub const DEBRID_POLL_DELAY_MS: u64 = 1000;
/// Search result caps for the keyless content sources.
pub const PODCAST_SEARCH_LIMIT: usize = 20;
/// Episodes listed for one podcast (iTunes lookup).
pub const PODCAST_EPISODE_LIMIT: usize = 25;
pub const RADIO_SEARCH_LIMIT: usize = 30;
pub const SUBTITLE_SEARCH_LIMIT: usize = 12;
/// Subtitle rows listed for one MySubs title (first page).
pub const SUBTITLE_LIST_LIMIT: usize = 40;
pub const SPORTS_SEARCH_LIMIT: usize = 20;
/// Overlay timer interval: clock text, perf readout, and the now-line tick.
pub const OVERLAY_INTERVAL_MS: u64 = 500;

/// How long the player's seek/volume OSD stays on screen.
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
pub const AIRWAVE_DB_BASE_URL: &str = "https://raw.githubusercontent.com/AirwaveDB/api/main/v1";
pub const IPWHO_BASE_URL: &str = "https://ipwho.is";
/// MySubs API (keyless title search + subtitle lists; The Subtitle DB's
/// by-imdb endpoint has no title search, so title queries use MySubs).
pub const MYSUBS_BASE_URL: &str = "https://www.mysubs.org";

pub const MLS_BASE_URL: &str = "https://statsapi.mlb.com";
pub const NHL_BASE_URL: &str = "https://api-web.nhle.com";
pub const TMDB_API_BASE_URL: &str = "https://api.themoviedb.org/3";
pub const TMDB_IMAGE_BASE_URL: &str = "https://image.tmdb.org/t/p/";
pub const DEBRID_BASE_URL: &str = "https://api.torbox.app";

/// Deployment configuration resolved once at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeConfig {
    pub tmdb_api_key: String,
    pub tmdb_api_base_url: String,
    pub tmdb_image_base_url: String,
    pub debrid_api_key: String,
    pub debrid_base_url: String,
    pub settings_package: String,
    pub youtube_cache_dir: PathBuf,
    pub streamx_base_url: String,
    pub itunes_base_url: String,
    pub open_meteo_base_url: String,
    pub thesportsdb_base_url: String,
    pub online_radios_base_url: String,
    pub ipwho_base_url: String,
    pub mysubs_base_url: String,
    /// Raw `theme` launch extra / `HIGH_TV_THEME` value, parsed by
    /// `theme::resolve` (kept raw so an unknown name warns and falls back).
    pub theme_request: Option<String>,
}

impl RuntimeConfig {
    /// Resolve configuration from Android intent extras, then environment
    /// variables, then safe defaults.
    pub fn load() -> Self {
        Self {
            tmdb_api_key: secret_value("tmdb-key", "HIGH_TV_TMDB_API_KEY")
                .unwrap_or_default(),
            tmdb_api_base_url: base_url(
                "tmdb-api-base-url",
                "HIGH_TV_TMDB_API_BASE_URL",
                TMDB_API_BASE_URL,
            ),
            tmdb_image_base_url: base_url(
                "tmdb-image-base-url",
                "HIGH_TV_TMDB_IMAGE_BASE_URL",
                TMDB_IMAGE_BASE_URL,
            ),
            debrid_api_key: secret_value("debrid-key", "HIGH_TV_DEBRID_API_KEY")
                .unwrap_or_default(),
            debrid_base_url: base_url(
                "debrid-base-url",
                "HIGH_TV_DEBRID_BASE_URL",
                DEBRID_BASE_URL,
            ),
            settings_package: runtime_value("settings-package", "HIGH_TV_SETTINGS_PACKAGE")
                .unwrap_or_else(|| DEFAULT_SETTINGS_PACKAGE.to_string()),
            youtube_cache_dir: youtube_cache_dir(),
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
            theme_request: runtime_value("theme", "HIGH_TV_THEME"),
        }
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

/// Validate a playlist/guide URL override: any `http(s)://host/...` URL is
/// allowed (IPTV playlists are sometimes plain HTTP), other schemes are not.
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

/// Keys must be visible ASCII with no whitespace (URL-encoded by callers).
fn secret_value(intent_key: &str, env_key: &str) -> Option<String> {
    let value = runtime_value(intent_key, env_key)?;
    let valid = value.len() <= MAX_SECRET_LEN
        && value
            .chars()
            .all(|c| c.is_ascii_graphic());
    if !valid {
        log::warn!("config: ignoring malformed {intent_key} value");
        return None;
    }
    Some(value)
}

/// rustypipe's storage directory: a subdirectory of the app's private files
/// dir on Android, `HIGH_TV_YOUTUBE_CACHE_DIR` or `./rustypipe_cache` on the
/// host.
pub fn youtube_cache_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    if let Some(files) = crate::android::files_dir() {
        return PathBuf::from(files).join(YOUTUBE_CACHE_SUBDIR);
    }
    if let Some(dir) = runtime_value("youtube-cache-dir", "HIGH_TV_YOUTUBE_CACHE_DIR") {
        return PathBuf::from(dir);
    }
    PathBuf::from(".").join(YOUTUBE_CACHE_SUBDIR)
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
    fn runtime_values_are_trimmed_and_bounded() {
        assert_eq!(sanitize_runtime_value("  abc  "), Some("abc".into()));
        assert_eq!(sanitize_runtime_value("   "), None);
        assert_eq!(sanitize_runtime_value("abc\nrenderer=x"), None);
        assert_eq!(sanitize_runtime_value(&"a".repeat(MAX_RUNTIME_VALUE_LEN + 1)), None);
    }

    #[test]
    fn secrets_reject_whitespace_and_non_ascii() {
        // secret_value reads env on host; exercise the same predicate directly.
        assert!("a1b2c3".chars().all(|c| c.is_ascii_graphic()));
        assert!(!"abc def".chars().all(|c| c.is_ascii_graphic()));
        assert!(!"abc\u{7f}".chars().all(|c| c.is_ascii_graphic()));
    }
}