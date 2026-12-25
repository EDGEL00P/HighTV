//! Optional TMDb backdrop artwork for the Movies detail screen, and the
//! account watchlist (v4 user access token, sent as a Bearer header).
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
use crate::watchlist::{WatchItem, fetch_json};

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

/// Validate a TMDb v3 API key against `/configuration` (no key leak in errors).
pub fn validate_key(key: &str, cfg: &RuntimeConfig) -> Result<(), String> {
    let response = home::client()?
        .get(format!(
            "{}/configuration?api_key={}",
            cfg.tmdb_api_base_url.trim_end_matches('/'),
            home::encode_query(key)
        ))
        .send()
        .map_err(|error| error.without_url().to_string())?;
    check_status(response, "tmdb key")
}

/// TMDb v4 account routes live under `/4`; the configured root is the v3
/// API base (`…/3`), so swap the trailing version segment when present.
fn v4_base(base: &str) -> String {
    let base = base.trim_end_matches('/');
    match base.strip_suffix("/3") {
        Some(root) => format!("{root}/4"),
        None => base.to_string(),
    }
}

/// The v4 account object id, carried in the user access token's `sub` claim.
fn account_object_id(token: &str) -> Result<String, String> {
    let invalid = || "tmdb: access token is not a v4 user token".to_string();
    let payload = token.split('.').nth(1).ok_or_else(invalid)?;
    let bytes = base64url_decode(payload).ok_or_else(invalid)?;
    let claims: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    claims
        .get("sub")
        .and_then(serde_json::Value::as_str)
        .filter(|sub| !sub.is_empty() && sub.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .map(str::to_string)
        .ok_or_else(invalid)
}

fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            b'=' => continue,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

/// Validate a TMDb v4 user access token against the account watchlist.
pub fn validate_token(token: &str, cfg: &RuntimeConfig) -> Result<(), String> {
    let account_id = account_object_id(token)?;
    let response = home::client()?
        .get(format!(
            "{}/account/{}/movie/watchlist?page=1",
            v4_base(&cfg.tmdb_api_base_url),
            account_id
        ))
        .bearer_auth(token)
        .send()
        .map_err(|error| error.without_url().to_string())?;
    check_status_with(response, "tmdb token", |body| {
        body.get("results").is_some_and(serde_json::Value::is_array)
    })
}

fn check_status(response: reqwest::blocking::Response, label: &str) -> Result<(), String> {
    check_status_with(response, label, |body| {
        body.get("id").is_some() || body.get("images").is_some()
    })
}

fn check_status_with(
    response: reqwest::blocking::Response,
    label: &str,
    accepts: impl Fn(&serde_json::Value) -> bool,
) -> Result<(), String> {
    let status = response.status();
    let body: serde_json::Value = match response.json_limited(home::MAX_JSON_BYTES) {
        Ok(body) => body,
        Err(_) if !status.is_success() => return Err(format!("{label}: HTTP {status}")),
        Err(error) => return Err(format!("{label}: {error}")),
    };
    if status.is_success() && accepts(&body) {
        return Ok(());
    }
    Err(body["status_message"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| format!("{label}: HTTP {status}")))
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
/// the user's v4 user access token. No API key is involved.
pub fn account_watchlist(
    cfg: &RuntimeConfig,
    access_token: &str,
    max: usize,
) -> Result<Vec<WatchItem>, String> {
    if access_token.is_empty() {
        return Err("tmdb: no access token configured".to_string());
    }
    let account_id = account_object_id(access_token)?;
    let request = home::client()?.get(format!(
        "{}/account/{}/movie/watchlist?sort_by=created_at.desc",
        v4_base(&cfg.tmdb_api_base_url),
        account_id
    ));
    let page: WatchlistPage = fetch_json(request.bearer_auth(access_token))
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
        assert_eq!(
            (list[0].imdb_id.as_deref(), list[0].provider),
            (None, "tmdb")
        );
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

    /// Payload `{"sub":"4bc8892a017a3c0f92000002"}`, base64url without padding.
    const USER_TOKEN: &str =
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiI0YmM4ODkyYTAxN2EzYzBmOTIwMDAwMDIifQ.signature";

    #[test]
    fn v4_base_swaps_the_version_segment() {
        assert_eq!(
            v4_base("https://api.themoviedb.org/3"),
            "https://api.themoviedb.org/4"
        );
        assert_eq!(
            v4_base("https://api.themoviedb.org/3/"),
            "https://api.themoviedb.org/4"
        );
        assert_eq!(
            v4_base("https://api.example/custom"),
            "https://api.example/custom"
        );
    }

    #[test]
    fn account_object_id_comes_from_the_token_subject() {
        assert_eq!(
            account_object_id(USER_TOKEN).unwrap(),
            "4bc8892a017a3c0f92000002"
        );
        assert!(account_object_id("not-a-jwt").is_err());
        assert!(account_object_id("a.bm90LWpzb24.c").is_err());
        // Payload `{"sub":"../.."}` must be rejected, not put in the path.
        let bad = "a.eyJzdWIiOiIuLi8uLiJ9.c";
        assert!(account_object_id(bad).is_err());
    }

    /// Serve canned JSON responses on loopback, one connection per response,
    /// and record each request line plus its Authorization header.
    fn mock_server(
        responses: Vec<&str>,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        use std::sync::{Arc, Mutex};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let worker_seen = Arc::clone(&seen);
        let bodies: Vec<String> = responses.into_iter().map(str::to_string).collect();
        std::thread::spawn(move || {
            for body in bodies {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut raw = Vec::new();
                let mut chunk = [0u8; 1024];
                while !raw.windows(4).any(|window| window == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => raw.extend_from_slice(&chunk[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&raw);
                let request_line = text.lines().next().unwrap_or("").to_string();
                let authorization = text
                    .lines()
                    .find(|line| line.to_ascii_lowercase().starts_with("authorization:"))
                    .unwrap_or("")
                    .trim()
                    .to_string();
                worker_seen
                    .lock()
                    .unwrap()
                    .push(format!("{request_line} [{authorization}]"));
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}/3"), seen)
    }

    #[test]
    fn validate_token_calls_the_v4_account_watchlist() {
        let (base, seen) = mock_server(vec![r#"{"page":1,"results":[]}"#]);
        let mut cfg = RuntimeConfig::load();
        cfg.tmdb_api_base_url = base;
        validate_token(USER_TOKEN, &cfg).unwrap();
        let seen = seen.lock().unwrap();
        assert!(
            seen[0].starts_with(
                "GET /4/account/4bc8892a017a3c0f92000002/movie/watchlist?page=1 HTTP/1.1"
            ),
            "{}",
            seen[0]
        );
        assert!(seen[0].to_ascii_lowercase().contains("bearer eyj"), "{}", seen[0]);
    }

    #[test]
    fn account_watchlist_calls_the_v4_movie_watchlist() {
        let (base, seen) = mock_server(vec![
            r#"{"page":1,"results":[{"id":603,"title":"The Matrix","release_date":"1999-03-31"}]}"#,
        ]);
        let mut cfg = RuntimeConfig::load();
        cfg.tmdb_api_base_url = base;
        let items = account_watchlist(&cfg, USER_TOKEN, 5).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "The Matrix");
        let seen = seen.lock().unwrap();
        assert!(
            seen[0].starts_with(
                "GET /4/account/4bc8892a017a3c0f92000002/movie/watchlist?sort_by=created_at.desc HTTP/1.1"
            ),
            "{}",
            seen[0]
        );
        assert!(seen[0].to_ascii_lowercase().contains("bearer eyj"), "{}", seen[0]);
    }
}
