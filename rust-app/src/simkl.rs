//! Simkl account watchlist: AUTH V2 device flow (RFC 8628) and the
//! `plantowatch` lists. Verified against
//! <https://api.simkl.org/api-reference/oauth2-device.md> and
//! <.../api-reference/simkl/get-all-items.md>.
//!
//! Needs the user's own V2 app client id (no secret). Every request carries
//! `client_id`, `app-name`, `app-version` and a `User-Agent`. Access tokens
//! last 7 days; refresh tokens 180. Codes and tokens are never logged.
//! Do not call `all_watchlist` on a timer: Simkl forbids polling full lists.

use reqwest::blocking::RequestBuilder;
use serde::Deserialize;

use crate::config::RuntimeConfig;
use crate::home;
use crate::home::JsonLimited as _;
use crate::trakt::DeviceCode;
use crate::watchlist::{USER_AGENT, WatchItem, fetch_json};

/// One token poll outcome. There is no "denied": Simkl keeps answering
/// pending, so the caller must stop at `expires_in_secs`.
#[derive(Clone, PartialEq, Eq)]
pub enum Poll {
    Pending,
    /// Add 5 seconds to the interval before the next poll.
    SlowDown,
    Expired,
    Token {
        access: String,
        refresh: String,
    },
}

#[derive(Deserialize)]
struct DeviceResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

impl From<DeviceResponse> for DeviceCode {
    fn from(response: DeviceResponse) -> Self {
        Self {
            user_code: response.user_code,
            verification_url: response.verification_uri,
            device_code: response.device_code,
            interval_secs: response.interval,
            expires_in_secs: response.expires_in,
        }
    }
}

#[derive(Default, Deserialize)]
struct TokenResponse {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    error: String,
}

#[derive(Debug, Default, Deserialize)]
struct AllItems {
    #[serde(default)]
    movies: Vec<Entry>,
    #[serde(default)]
    shows: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
struct Entry {
    #[serde(default)]
    added_to_watchlist_at: Option<String>,
    #[serde(default)]
    movie: Option<Media>,
    #[serde(default)]
    show: Option<Media>,
}

#[derive(Debug, Deserialize)]
struct Media {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    year: Option<u16>,
    #[serde(default)]
    ids: Ids,
}

#[derive(Debug, Default, Deserialize)]
struct Ids {
    #[serde(default)]
    imdb: Option<String>,
}

fn client_id(cfg: &RuntimeConfig) -> Result<&str, String> {
    cfg.simkl_client_id
        .as_deref()
        .ok_or_else(|| "simkl: no client id configured".to_string())
}

fn url(cfg: &RuntimeConfig, path: &str, client_id: &str) -> String {
    format!(
        "{}{path}?client_id={}&app-name=hightv&app-version={}",
        cfg.simkl_api_base_url,
        home::encode_query(client_id),
        env!("CARGO_PKG_VERSION")
    )
}

fn form(
    cfg: &RuntimeConfig,
    path: &str,
    fields: &[(&str, &str)],
) -> Result<RequestBuilder, String> {
    let body: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("{name}={}", home::encode_query(value)))
        .collect();
    Ok(home::client()?
        .post(url(cfg, path, client_id(cfg)?))
        .header("content-type", "application/x-www-form-urlencoded")
        .header("user-agent", USER_AGENT)
        .body(body.join("&")))
}

/// Validate a Simkl OAuth V2 app client id against the real device endpoint.
pub fn validate_client(id: &str, cfg: &RuntimeConfig) -> Result<(), String> {
    let mut cfg = cfg.clone();
    cfg.simkl_client_id = Some(id.to_string());
    device_code(&cfg).map(|_| ())
}

/// Start the device flow, asking for read access only.
pub fn device_code(cfg: &RuntimeConfig) -> Result<DeviceCode, String> {
    let id = client_id(cfg)?;
    let request = form(
        cfg,
        "/oauth2/device",
        &[("client_id", id), ("scope", "media:read")],
    )?;
    fetch_json::<DeviceResponse>(request)
        .map(DeviceCode::from)
        .map_err(|error| format!("simkl device code: {error}"))
}

/// Ask once whether the user has approved; call every `interval_secs`.
pub fn poll_token(cfg: &RuntimeConfig, device_code: &str) -> Result<Poll, String> {
    let id = client_id(cfg)?;
    let request = form(
        cfg,
        "/oauth2/token",
        &[
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("client_id", id),
            ("device_code", device_code),
        ],
    )?;
    let response = request
        .send()
        .map_err(|error| format!("simkl token request failed: {}", error.without_url()))?;
    let status = response.status().as_u16();
    let body: TokenResponse = response
        .json_limited(home::MAX_JSON_BYTES)
        .map_err(|_| format!("simkl token: unreadable HTTP {status} response"))?;
    poll_outcome(status, body)
}

fn poll_outcome(status: u16, body: TokenResponse) -> Result<Poll, String> {
    match (status, body.error.as_str()) {
        (200, _) if !body.access_token.is_empty() => Ok(Poll::Token {
            access: body.access_token,
            refresh: body.refresh_token,
        }),
        (400, "authorization_pending") => Ok(Poll::Pending),
        (400, "slow_down") => Ok(Poll::SlowDown),
        (400, "expired_token") => Ok(Poll::Expired),
        (_, error) => Err(format!("simkl token: HTTP {status} {error}")),
    }
}

/// Movies and shows as one newest-first list.
fn items(all: AllItems, max: usize) -> Vec<WatchItem> {
    let mut entries: Vec<Entry> = all.movies.into_iter().chain(all.shows).collect();
    // ISO-8601 UTC timestamps sort as text.
    entries.sort_by(|a, b| b.added_to_watchlist_at.cmp(&a.added_to_watchlist_at));
    entries
        .into_iter()
        .filter_map(|entry| {
            let (media, kind) = match (entry.movie, entry.show) {
                (Some(movie), _) => (movie, "movie"),
                (None, Some(show)) => (show, "series"),
                (None, None) => return None,
            };
            Some(WatchItem {
                provider: "simkl",
                imdb_id: media.ids.imdb.filter(|id| !id.is_empty()),
                title: media.title.filter(|title| !title.is_empty())?,
                year: media.year,
                kind,
            })
        })
        .take(max)
        .collect()
}

/// The signed-in user's plan-to-watch movies and shows.
pub fn all_watchlist(
    cfg: &RuntimeConfig,
    token: &str,
    max: usize,
) -> Result<Vec<WatchItem>, String> {
    let id = client_id(cfg)?;
    let mut all = AllItems::default();
    for list in ["movies", "shows"] {
        let request = home::client()?
            .get(url(cfg, &format!("/sync/all-items/{list}/plantowatch"), id))
            .header("user-agent", USER_AGENT)
            .bearer_auth(token);
        // An empty list answers `{}` (or `null`).
        let page = fetch_json::<Option<AllItems>>(request)
            .map_err(|error| format!("simkl watchlist: {error}"))?
            .unwrap_or_default();
        all.movies.extend(page.movies);
        all.shows.extend(page.shows);
    }
    Ok(items(all, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_code_shape() {
        let response: DeviceResponse = serde_json::from_str(
            r#"{"device_code":"d","user_code":"BDWP-HQPK","verification_uri":"https://simkl.com/pin","verification_uri_complete":"https://simkl.com/pin?user_code=BDWP-HQPK","expires_in":900,"interval":5}"#,
        )
        .unwrap();
        let code = DeviceCode::from(response);
        assert_eq!(code.user_code, "BDWP-HQPK");
        assert_eq!(code.verification_url, "https://simkl.com/pin");
        assert_eq!((code.interval_secs, code.expires_in_secs), (5, 900));
    }

    #[test]
    fn poll_responses_map_to_outcomes() {
        let outcome =
            |status, json: &str| poll_outcome(status, serde_json::from_str(json).unwrap());
        assert!(outcome(400, r#"{"error":"authorization_pending"}"#).ok() == Some(Poll::Pending));
        assert!(outcome(400, r#"{"error":"slow_down"}"#).ok() == Some(Poll::SlowDown));
        assert!(outcome(400, r#"{"error":"expired_token"}"#).ok() == Some(Poll::Expired));
        assert!(
            outcome(
                200,
                r#"{"access_token":"a","refresh_token":"r","expires_in":604800}"#
            )
            .ok()
                == Some(Poll::Token {
                    access: "a".into(),
                    refresh: "r".into()
                })
        );
        assert_eq!(
            outcome(401, r#"{"error":"invalid_client"}"#).err().unwrap(),
            "simkl token: HTTP 401 invalid_client"
        );
    }

    #[test]
    fn plantowatch_lists_parse_newest_first() {
        let all: AllItems = serde_json::from_str(
            r#"{"movies":[{"added_to_watchlist_at":"2026-01-01T00:00:00Z","status":"plantowatch","movie":{"title":"Heat","year":1995,"ids":{"simkl":1,"imdb":"tt0113277"}}}],
                "shows":[{"added_to_watchlist_at":"2026-02-01T00:00:00Z","status":"plantowatch","show":{"title":"Charmed","year":1998,"ids":{"simkl":297}}}]}"#,
        )
        .unwrap();
        let list = items(all, 10);
        assert_eq!(list.len(), 2);
        assert_eq!(
            (list[0].title.as_str(), list[0].kind),
            ("Charmed", "series")
        );
        assert_eq!(list[0].imdb_id, None);
        assert_eq!(list[1].imdb_id.as_deref(), Some("tt0113277"));
        assert_eq!((list[1].year, list[1].provider), (Some(1995), "simkl"));

        let empty: AllItems = serde_json::from_str("{}").unwrap();
        assert!(items(empty, 10).is_empty());
    }

    #[test]
    fn missing_client_id_is_named_and_urls_carry_app_params() {
        let mut cfg = RuntimeConfig::load();
        cfg.simkl_client_id = None;
        assert_eq!(
            device_code(&cfg).unwrap_err(),
            "simkl: no client id configured"
        );
        assert_eq!(
            all_watchlist(&cfg, "t", 5).unwrap_err(),
            "simkl: no client id configured"
        );
        cfg.simkl_api_base_url = "https://api.example".into();
        assert!(url(&cfg, "/oauth2/device", "a&b").starts_with(
            "https://api.example/oauth2/device?client_id=a%26b&app-name=hightv&app-version="
        ));
    }
}
