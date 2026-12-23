//! Optional TMDb backdrop artwork for the Movies detail screen, and the
//! account watchlist (v4 read access token, sent as a Bearer header).
//!
//! Artwork needs the user's own v3 API key; without one nothing is requested. The old
//! `/search/multi` path is gone on purpose: StreamX owns search and already
//! reports each title's TMDb id. Uses the shared client from `home::client()`.
//!
//! The api key travels in the query string, so request errors are stripped of
//! their URL before they reach a log.

use serde::Deserialize;

use crate::config::RuntimeConfig;
use crate::home;
use crate::home::JsonLimited as _;
use crate::watchlist::{fetch_json, WatchItem};

const BACKDROP_SIZE: &str = "w1280";

/// Resolved artwork URLs; an empty string means TMDb has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TmdbArtwork {
    pub backdrop: String,
}

/// An API key plus the API and image roots.
struct Tmdb<'a> {
    api_key: &'a str,
    api_base: &'a str,
    image_base: &'a str,
}

impl<'a> Tmdb<'a> {
    fn with_base(api_key: &'a str, api_base: &'a str, image_base: &'a str) -> Self {
        Self {
            api_key,
            api_base,
            image_base,
        }
    }

    /// No `language` filter: most backdrops carry a null `iso_639_1`.
    fn images_url(&self, id: u64) -> String {
        format!(
            "{}/movie/{}/images?api_key={}",
            self.api_base,
            id,
            home::encode_query(self.api_key)
        )
    }

    /// The best-voted backdrop (the first one on ties).
    fn artwork(&self, images: ImagesResponse) -> TmdbArtwork {
        let backdrop = images
            .backdrops
            .into_iter()
            .filter(|image| image.file_path.as_deref().is_some_and(|p| !p.is_empty()))
            .reduce(|best, next| {
                if next.vote_average > best.vote_average {
                    next
                } else {
                    best
                }
            })
            .and_then(|image| image.file_path)
            .map(|path| format!("{}{}{}", self.image_base, BACKDROP_SIZE, path))
            .unwrap_or_default();
        TmdbArtwork { backdrop }
    }
}

#[derive(Debug, Deserialize)]
struct ImagesResponse {
    #[serde(default)]
    backdrops: Vec<Image>,
}

#[derive(Debug, Deserialize)]
struct Image {
    #[serde(default)]
    file_path: Option<String>,
    #[serde(default)]
    vote_average: f64,
}

/// Artwork for one movie by TMDb id.
pub fn movie_artwork(cfg: &RuntimeConfig, tmdb_id: u64) -> Result<TmdbArtwork, String> {
    let key = cfg
        .tmdb_key
        .as_deref()
        .ok_or_else(|| "tmdb: no key configured".to_string())?;
    let tmdb = Tmdb::with_base(key, &cfg.tmdb_api_base_url, &cfg.tmdb_image_base_url);
    let images: ImagesResponse = home::client()?
        .get(tmdb.images_url(tmdb_id))
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| format!("tmdb images request failed: {}", error.without_url()))?
        .json_limited(home::MAX_JSON_BYTES)
        .map_err(|error| format!("tmdb images parse failed: {error}"))?;
    Ok(tmdb.artwork(images))
}

#[derive(Debug, Deserialize)]
struct Account {
    id: u64,
}

#[derive(Debug, Deserialize)]
struct WatchlistPage {
    #[serde(default)]
    results: Vec<WatchlistMovie>,
}

#[derive(Debug, Deserialize)]
struct WatchlistMovie {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
}

/// List results carry no IMDb id; the merge falls back to title and year.
fn watch_items(page: WatchlistPage, max: usize) -> Vec<WatchItem> {
    page.results
        .into_iter()
        .filter_map(|movie| {
            Some(WatchItem {
                provider: "tmdb",
                imdb_id: None,
                title: movie.title.filter(|title| !title.is_empty())?,
                year: movie
                    .release_date
                    .as_deref()
                    .and_then(|date| date.get(..4))
                    .and_then(|year| year.parse().ok()),
                kind: "movie",
            })
        })
        .take(max)
        .collect()
}

/// The newest movies on the account watchlist (first page, up to 20), using
/// the user's v4 read access token. No API key is involved.
pub fn account_watchlist(
    cfg: &RuntimeConfig,
    access_token: &str,
    max: usize,
) -> Result<Vec<WatchItem>, String> {
    if access_token.is_empty() {
        return Err("tmdb: no access token configured".to_string());
    }
    let get = |path: String| {
        home::client().map(|client| {
            client
                .get(format!("{}{path}", cfg.tmdb_api_base_url))
                .bearer_auth(access_token)
        })
    };
    let account: Account = fetch_json(get("/account".to_string())?)
        .map_err(|error| format!("tmdb account: {error}"))?;
    let page: WatchlistPage = fetch_json(get(format!(
        "/account/{}/watchlist/movies?sort_by=created_at.desc",
        account.id
    ))?)
    .map_err(|error| format!("tmdb watchlist: {error}"))?;
    Ok(watch_items(page, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchlist_movies_map_to_items() {
        let page: WatchlistPage = serde_json::from_str(
            r#"{"page":1,"results":[{"id":603,"title":"The Matrix","release_date":"1999-03-31"},{"id":1,"title":"Untitled","release_date":""},{"id":2}]}"#,
        )
        .unwrap();
        let list = watch_items(page, 10);
        assert_eq!(list.len(), 2);
        assert_eq!(
            (list[0].title.as_str(), list[0].year, list[0].kind),
            ("The Matrix", Some(1999), "movie")
        );
        assert_eq!((list[0].imdb_id.as_deref(), list[0].provider), (None, "tmdb"));
        assert_eq!(list[1].year, None);
    }

    #[test]
    fn watchlist_without_a_token_is_an_error() {
        let cfg = RuntimeConfig::load();
        assert_eq!(
            account_watchlist(&cfg, "", 5).unwrap_err(),
            "tmdb: no access token configured"
        );
    }

    fn tmdb() -> Tmdb<'static> {
        Tmdb::with_base("a&b=c", "https://api.example", "https://img.example/t/p/")
    }

    #[test]
    fn images_url_encodes_the_key() {
        assert_eq!(
            tmdb().images_url(603),
            "https://api.example/movie/603/images?api_key=a%26b%3Dc"
        );
    }

    #[test]
    fn picks_the_best_voted_backdrop() {
        let json = r#"{"id":603,"backdrops":[{"file_path":"/low.jpg","iso_639_1":null,"vote_average":5.1},{"file_path":"/best.jpg","iso_639_1":null,"vote_average":5.9},{"file_path":null,"vote_average":9.0}],"logos":[{"file_path":"/l.png","iso_639_1":"en"}],"posters":[]}"#;
        let images: ImagesResponse = serde_json::from_str(json).unwrap();
        assert_eq!(
            tmdb().artwork(images).backdrop,
            "https://img.example/t/p/w1280/best.jpg"
        );
    }

    #[test]
    fn missing_fields_give_empty_artwork() {
        let images: ImagesResponse = serde_json::from_str(r#"{"id":603}"#).unwrap();
        assert_eq!(tmdb().artwork(images).backdrop, "");
    }

    #[test]
    fn no_key_is_an_error() {
        let mut cfg = RuntimeConfig::load();
        cfg.tmdb_key = None;
        assert_eq!(
            movie_artwork(&cfg, 603).unwrap_err(),
            "tmdb: no key configured"
        );
    }
}
