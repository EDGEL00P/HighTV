//! RPDB (Rating Poster DB): movie posters / backdrops with ratings.
//!
//! `https://api.ratingposterdb.com/` serves direct JPEGs at
//! `/{apiKey}/{idType}/poster-default/{id}.jpg` and
//! `/{apiKey}/{idType}/backdrop-default/{id}.jpg` (docs: rpdb.apidoc.io).
//! Needs the user's own API key. Tier 0 supports `poster-default` only;
//! backdrops need Tier 2+ (the detail backdrop chain falls back to the
//! poster when a backdrop returns 403). Without a key nothing is requested.
//! Uses the shared client from `home::client()`.

use crate::config::RuntimeConfig;
use crate::home;

/// Resolved artwork URLs; empty strings mean RPDB has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpdbArtwork {
    pub poster: String,
    pub backdrop: String,
}

/// An API key plus the API root.
struct Rpdb<'a> {
    api_key: &'a str,
    api_base: &'a str,
}

impl<'a> Rpdb<'a> {
    fn with_base(api_key: &'a str, api_base: &'a str) -> Self {
        Self { api_key, api_base }
    }

    /// Direct image URL for one IMDb id and image type (`poster-default` or
    /// `backdrop-default`).
    fn image_url(&self, image_type: &str, imdb_id: &str) -> String {
        format!(
            "{}/{}/imdb/{}/{}.jpg",
            self.api_base.trim_end_matches('/'),
            home::encode_query(self.api_key),
            image_type,
            home::encode_query(imdb_id)
        )
    }

    /// Poster URL; `fallback=true` returns a plain poster when ratings are
    /// missing instead of an error (recommended by the RPDB docs).
    fn poster_url(&self, imdb_id: &str) -> String {
        format!(
            "{}?fallback=true",
            self.image_url("poster-default", imdb_id)
        )
    }

    /// Backdrop URL (Tier 2+ keys only).
    fn backdrop_url(&self, imdb_id: &str) -> String {
        self.image_url("backdrop-default", imdb_id)
    }
}

/// Validate an RPDB API key by requesting the poster for a well-known movie
/// (The Matrix, IMDb tt0133093). Tier 0 keys support `poster-default`, so a
/// 2xx response proves the key is valid even when backdrops are not included.
pub fn validate_key(key: &str, cfg: &RuntimeConfig) -> Result<(), String> {
    let rpdb = Rpdb::with_base(key, &cfg.rpdb_base_url);
    let response = home::client()?
        .get(rpdb.poster_url("tt0133093"))
        .send()
        .map_err(|error| format!("rpdb request failed: {}", error.without_url()))?;
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    Err(format!("rpdb: HTTP {status}"))
}

/// Poster and backdrop URLs for one movie by IMDb id.
pub fn movie_artwork(cfg: &RuntimeConfig, imdb_id: &str) -> Result<RpdbArtwork, String> {
    let key = cfg
        .rpdb_key
        .as_deref()
        .ok_or_else(|| "rpdb: no key configured".to_string())?;
    let rpdb = Rpdb::with_base(key, &cfg.rpdb_base_url);
    Ok(RpdbArtwork {
        poster: rpdb.poster_url(imdb_id),
        backdrop: rpdb.backdrop_url(imdb_id),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RPDB_BASE_URL;

    const TEST_KEY: &str = "test-rpdb-key";

    fn rpdb() -> Rpdb<'static> {
        Rpdb::with_base(TEST_KEY, "https://api.ratingposterdb.com/")
    }

    #[test]
    fn default_base_url_is_the_official_api_root() {
        assert_eq!(RPDB_BASE_URL, "https://api.ratingposterdb.com");
        assert_eq!(crate::config::RPDB_BASE_URL, RPDB_BASE_URL);
        assert!(crate::config::is_allowed_base_url(RPDB_BASE_URL));
    }

    #[test]
    fn urls_use_direct_image_paths() {
        assert_eq!(
            rpdb().poster_url("tt0133093"),
            "https://api.ratingposterdb.com/test-rpdb-key/imdb/poster-default/tt0133093.jpg?fallback=true"
        );
        assert_eq!(
            rpdb().backdrop_url("tt0133093"),
            "https://api.ratingposterdb.com/test-rpdb-key/imdb/backdrop-default/tt0133093.jpg"
        );
        // Override roots arrive with the trailing slash trimmed by config::base_url.
        let trimmed = Rpdb::with_base(TEST_KEY, "https://api.ratingposterdb.com");
        assert_eq!(
            trimmed.backdrop_url("tt0133093"),
            "https://api.ratingposterdb.com/test-rpdb-key/imdb/backdrop-default/tt0133093.jpg"
        );
    }

    #[test]
    fn url_encodes_key_and_id_segments() {
        let key = Rpdb::with_base("a/b?c d", "https://api.ratingposterdb.com");
        let url = key.backdrop_url("tt 1");
        assert_eq!(
            url,
            "https://api.ratingposterdb.com/a%2Fb%3Fc%20d/imdb/backdrop-default/tt%201.jpg"
        );
        // RFC 3986 unreserved characters stay literal.
        assert!(
            rpdb()
                .image_url("poster-default", "tt0133093")
                .contains(TEST_KEY)
        );
    }

    #[test]
    fn artwork_returns_direct_urls_without_network() {
        let mut cfg = RuntimeConfig::load();
        cfg.rpdb_key = Some(TEST_KEY.into());
        cfg.rpdb_base_url = RPDB_BASE_URL.to_string();
        let art = movie_artwork(&cfg, "tt0133093").unwrap();
        assert_eq!(
            art.poster,
            "https://api.ratingposterdb.com/test-rpdb-key/imdb/poster-default/tt0133093.jpg?fallback=true"
        );
        assert_eq!(
            art.backdrop,
            "https://api.ratingposterdb.com/test-rpdb-key/imdb/backdrop-default/tt0133093.jpg"
        );
    }

    #[test]
    fn no_key_is_an_error() {
        let mut cfg = RuntimeConfig::load();
        cfg.rpdb_key = None;
        assert_eq!(
            movie_artwork(&cfg, "tt0133093").unwrap_err(),
            "rpdb: no key configured"
        );
    }

    #[test]
    fn live_keyed_poster_serves_an_image_and_a_bad_key_is_rejected() {
        if !crate::config::live_tests_enabled() {
            return;
        }
        let cfg = RuntimeConfig::load();
        let Some(key) = cfg.rpdb_key.as_deref() else {
            return;
        };
        validate_key(key, &cfg).expect("configured RPDB key validates");
        let error = validate_key("invalid-key", &cfg).unwrap_err();
        assert!(error.contains("403"), "{error}");
        let art = movie_artwork(&cfg, "tt0133093").unwrap();
        assert!(
            art.poster.contains("/imdb/poster-default/tt0133093.jpg")
                && art.poster.ends_with("?fallback=true"),
            "poster URL uses poster-default with fallback=true"
        );
        let poster = home::get_bytes(&art.poster, 30, 8 * 1024 * 1024)
            .expect("RPDB poster-default serves a poster with the configured key");
        assert!(poster.len() > 1024, "poster bytes: {}", poster.len());
        assert!(poster.starts_with(&[0xFF, 0xD8]), "poster is a JPEG");
    }
}
