//! Movie/TV artwork source via tmdb_client (The Movie Database).
//!
//! tmdb_client wraps TMDb's REST API: search a title, then fetch its posters
//! and backdrops. All calls are fat and rare (one search, then one art fetch
//! per title), never per-frame. An API key is required by TMDb; it is passed
//! in at construction time.
//!
//! Uses the shared, Android-safe TLS client from `home::client()` so
//! certificate verification works on NativeActivity without rustls-platform-verifier.

use serde::{Deserialize, Serialize};

use crate::home;
use crate::home::JsonLimited as _;

/// One piece of artwork: a poster or backdrop with its TMDb path.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artwork {
    pub kind: String,        // "poster" or "backdrop"
    pub path: String,        // TMDb path, e.g. "/abc123.jpg"
    pub url: String,         // fully resolved image URL
    pub width: u32,
    pub height: u32,
}

/// Search result from TMDb: a title the user might want art for.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub id: u64,
    pub title: String,
    pub year: Option<u16>,
    pub media_type: String, // "movie" or "tv"
}

/// The TMDb source: an API key plus the image base URL. The HTTP client is
/// the shared one from `home::client()`.
pub struct Tmdb {
    api_key: String,
    api_base: String,
    image_base: String,
}

const TMDB_POSTER_SIZE: &str = "w500";
const TMDB_BACKDROP_SIZE: &str = "w780";

impl Tmdb {
    /// Build a TMDb source with the compiled default endpoints.
    pub fn new(api_key: &str) -> Self {
        Self::with_base(
            api_key,
            crate::config::TMDB_API_BASE_URL,
            crate::config::TMDB_IMAGE_BASE_URL,
        )
    }

    /// Build a TMDb source with explicit endpoints (runtime config override).
    pub fn with_base(api_key: &str, api_base: &str, image_base: &str) -> Self {
        Self {
            api_key: api_key.to_string(),
            api_base: api_base.to_string(),
            image_base: image_base.to_string(),
        }
    }

    fn search_url(&self, query: &str) -> String {
        format!(
            "{}/search/multi?api_key={}&query={}&language=en-US",
            self.api_base,
            encode(&self.api_key),
            encode(query)
        )
    }

    fn artwork_url(&self, id: u64, media_type: &str) -> String {
        format!(
            "{}/{}/{}/images?api_key={}&language=en-US",
            self.api_base,
            encode(media_type),
            id,
            encode(&self.api_key)
        )
    }

    /// Search TMDb for a title. Returns up to `limit` matches.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>, String> {
        let client = home::client()?;
        let url = self.search_url(query);
        let response: TmdbSearchResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("tmdb search request failed: {error}"))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("tmdb search parse failed: {error}"))?;
        let mut out = Vec::with_capacity(response.results.len().min(limit));
        for item in response.results.into_iter().take(limit) {
            if item.media_type.as_str() == "movie" || item.media_type.as_str() == "tv" {
                out.push(SearchResult {
                    id: item.id,
                    title: item.title.or_else(|| item.name.clone()).unwrap_or_default(),
                    year: item
                        .release_date
                        .as_ref()
                        .and_then(|d| d[..4].parse::<u16>().ok())
                        .or_else(|| item.first_air_date.as_ref().and_then(|d| d[..4].parse::<u16>().ok())),
                    media_type: item.media_type,
                });
            }
        }
        Ok(out)
    }

    /// Fetch artwork (posters and backdrops) for a title by TMDb id.
    /// `media_type` is "movie" or "tv".
    pub fn artwork(&self, id: u64, media_type: &str) -> Result<Vec<Artwork>, String> {
        let client = home::client()?;
        let url = self.artwork_url(id, media_type);
        let response: TmdbImagesResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("tmdb images request failed: {error}"))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("tmdb images parse failed: {error}"))?;
        let mut out = Vec::new();
        for poster in response.posters.into_iter().take(crate::config::TMDB_ARTWORK_LIMIT) {
            if let Some(path) = poster.file_path {
                out.push(Artwork {
                    kind: "poster".into(),
                    path: path.clone(),
                    url: format!("{}{}{}", self.image_base, TMDB_POSTER_SIZE, path),
                    width: poster.width,
                    height: poster.height,
                });
            }
        }
        for backdrop in response.backdrops.into_iter().take(crate::config::TMDB_ARTWORK_LIMIT) {
            if let Some(path) = backdrop.file_path {
                out.push(Artwork {
                    kind: "backdrop".into(),
                    path: path.clone(),
                    url: format!("{}{}{}", self.image_base, TMDB_BACKDROP_SIZE, path),
                    width: backdrop.width,
                    height: backdrop.height,
                });
            }
        }
        Ok(out)
    }

    /// Resolve a TMDb poster path to a full image URL at the given size.
    pub fn poster_url(&self, path: &str, size: &str) -> String {
        format!("{}{}{}", self.image_base, size, path)
    }
}

/// Raw TMDb multi-search response.
#[derive(Debug, Deserialize)]
struct TmdbSearchResponse {
    results: Vec<TmdbSearchItem>,
}

#[derive(Debug, Deserialize)]
struct TmdbSearchItem {
    id: u64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    first_air_date: Option<String>,
    media_type: String,
}

/// Raw TMDb images response.
#[derive(Debug, Deserialize)]
struct TmdbImagesResponse {
    #[serde(default)]
    posters: Vec<TmdbImage>,
    #[serde(default)]
    backdrops: Vec<TmdbImage>,
}

#[derive(Debug, Deserialize)]
struct TmdbImage {
    #[serde(default)]
    file_path: Option<String>,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
}

fn encode(value: &str) -> String {
    percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poster_url_builds_from_path_and_size() {
        let tmdb = Tmdb::new("test-key");
        let url = tmdb.poster_url("/abc123.jpg", "w500");
        assert_eq!(url, "https://image.tmdb.org/t/p/w500/abc123.jpg");
    }

    #[test]
    fn api_key_and_query_are_percent_encoded() {
        let tmdb = Tmdb::with_base("a&b=c", "https://api.example", "https://img.example/");
        let search = tmdb.search_url("law & order");
        assert!(search.contains("api_key=a%26b%3Dc"), "{search}");
        assert!(search.contains("query=law%20%26%20order"), "{search}");
        let art = tmdb.artwork_url(7, "movie");
        assert!(art.contains("api_key=a%26b%3Dc"), "{art}");
    }
}
