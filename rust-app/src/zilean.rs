//! Cached-torrent search against a Zilean instance (DMM hashlist index).
//!
//! Keyless: `GET /dmm/filtered?Query=`. Defaults to the public instance
//! (`config::ZILEAN_BASE_URL`); override with `zilean-base-url` or set it to
//! `off` to disable. "Cached" means the hash appears in the DMM hashlists,
//! not that the user's debrid account has it.

use serde::Deserialize;

use crate::config::RuntimeConfig;
use crate::home;
use crate::home::JsonLimited as _;

/// Most hits returned from one search.
const ZILEAN_RESULT_LIMIT: usize = 50;

/// One torrent known to the Zilean index.
#[derive(Debug, Clone)]
pub struct ZileanHit {
    pub name: String,
    pub info_hash: String,
    /// Size in bytes; 0 when the index does not know it.
    pub size: u64,
}

/// Upstream returns a bare array; a `{"data": [...]}` wrapper is tolerated.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum SearchResponse {
    Wrapped { data: Vec<Entry> },
    Bare(Vec<Entry>),
}

#[derive(Debug, Deserialize)]
struct Entry {
    #[serde(default, alias = "name")]
    raw_title: Option<String>,
    #[serde(default)]
    info_hash: Option<String>,
    /// Upstream sends a decimal string; numbers are accepted too.
    #[serde(default)]
    size: serde_json::Value,
}

/// Search the configured Zilean instance, returning at most 50 hits.
pub fn search_cached(cfg: &RuntimeConfig, query: &str) -> Result<Vec<ZileanHit>, String> {
    let base = cfg
        .zilean_base_url
        .as_deref()
        .ok_or("zilean: no instance configured")?;
    let url = format!("{base}/dmm/filtered?Query={}", home::encode_query(query));
    let response: SearchResponse = home::client()?
        .get(&url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| format!("zilean: request failed: {}", error.without_url()))?
        .json_limited(home::MAX_JSON_BYTES)
        .map_err(|error| format!("zilean: parse failed: {error}"))?;
    Ok(hits(response))
}

fn hits(response: SearchResponse) -> Vec<ZileanHit> {
    let entries = match response {
        SearchResponse::Wrapped { data } | SearchResponse::Bare(data) => data,
    };
    entries
        .into_iter()
        .filter_map(|entry| {
            let info_hash = entry.info_hash.filter(|hash| !hash.is_empty())?;
            let size = entry
                .size
                .as_u64()
                .or_else(|| entry.size.as_str().and_then(|text| text.parse().ok()))
                .unwrap_or(0);
            Some(ZileanHit {
                name: entry.raw_title.unwrap_or_default(),
                info_hash,
                size,
            })
        })
        .take(ZILEAN_RESULT_LIMIT)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(body: &str) -> Vec<ZileanHit> {
        hits(serde_json::from_str(body).expect("parses"))
    }

    #[test]
    fn parses_bare_and_wrapped_shapes() {
        let bare = parse(r#"[{"raw_title":"Movie 2026 1080p","info_hash":"aa11","size":"2048"}]"#);
        assert_eq!(bare.len(), 1);
        assert_eq!(bare[0].name, "Movie 2026 1080p");
        assert_eq!(bare[0].info_hash, "aa11");
        assert_eq!(bare[0].size, 2048);
        let wrapped = parse(r#"{"data":[{"name":"Show S01","info_hash":"bb22","size":4096}]}"#);
        assert_eq!(wrapped.len(), 1);
        assert_eq!(wrapped[0].name, "Show S01");
        assert_eq!(wrapped[0].size, 4096);
    }

    #[test]
    fn skips_empty_hashes_and_caps_results() {
        let found = parse(
            r#"[{"raw_title":"a","info_hash":""},{"raw_title":"b"},
                {"raw_title":"c","info_hash":null},{"raw_title":"d","info_hash":"dd"}]"#,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "d");
        let many = vec![r#"{"info_hash":"ee"}"#; ZILEAN_RESULT_LIMIT + 5].join(",");
        assert_eq!(parse(&format!("[{many}]")).len(), ZILEAN_RESULT_LIMIT);
    }

    #[test]
    fn live_shape_parses_size_string_and_ignores_extra_fields() {
        // Trimmed live response of the public instance (2026-12-25).
        let found = parse(
            r#"[{"raw_title":"The Matrix 1999 1080p Bluray","info_hash":"15cf23ef5be63f724ec1a34dbc92ea0208fe22cc","size":"5543099871","year":1999,"resolution":"1080p","seasons":[],"episodes":[],"trash":false}]"#,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].size, 5_543_099_871);
        assert_eq!(
            found[0].info_hash,
            "15cf23ef5be63f724ec1a34dbc92ea0208fe22cc"
        );
    }

    #[test]
    fn missing_instance_is_reported() {
        let mut cfg = RuntimeConfig::load();
        cfg.zilean_base_url = None;
        assert_eq!(
            search_cached(&cfg, "movie").unwrap_err(),
            "zilean: no instance configured"
        );
    }
}
