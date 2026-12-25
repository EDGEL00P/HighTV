//! Trakt account watchlist: OAuth device-code sign-in and the movie/show lists.
//!
//! Needs the user's own API app (client id, plus secret for the token poll).
//! Codes and tokens are never logged.

use reqwest::blocking::RequestBuilder;
use serde::Deserialize;

use crate::config::RuntimeConfig;
use crate::home;
use crate::home::JsonLimited as _;
use crate::watchlist::{USER_AGENT, WatchItem, fetch_json};

/// What the sign-in screen shows, and what polling needs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_url: String,
    pub device_code: String,
    #[serde(rename = "interval")]
    pub interval_secs: u64,
    #[serde(rename = "expires_in")]
    pub expires_in_secs: u64,
}

/// One token poll outcome. `refresh` is empty when Trakt sends none.
#[derive(Clone, PartialEq, Eq)]
pub enum Poll {
    Pending,
    Denied,
    Expired,
    Token { access: String, refresh: String },
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ListEntry {
    #[serde(default)]
    listed_at: Option<String>,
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
    cfg.trakt_client_id
        .as_deref()
        .ok_or_else(|| "trakt: no client id configured".to_string())
}

fn headers(request: RequestBuilder, client_id: &str) -> RequestBuilder {
    request
        .header("content-type", "application/json")
        .header("user-agent", USER_AGENT)
        .header("trakt-api-version", "2")
        .header("trakt-api-key", client_id)
}

/// Validate a Trakt OAuth app's client id and secret against the real device
/// code endpoint. Invalid apps answer 403/420 with their own error message.
pub fn validate_client(id: &str, secret: &str, cfg: &RuntimeConfig) -> Result<(), String> {
    let request = home::client()?
        .post(format!("{}/oauth/device/code", cfg.trakt_api_base_url))
        .body(serde_json::json!({ "client_id": id, "client_secret": secret }).to_string());
    let response = headers(request, id)
        .send()
        .map_err(|error| error.without_url().to_string())?;
    let status = response.status();
    let body: serde_json::Value = match response.json_limited(home::MAX_JSON_BYTES) {
        Ok(body) => body,
        Err(_) if !status.is_success() => return Err(format!("trakt: HTTP {status}")),
        Err(error) => return Err(format!("trakt: {error}")),
    };
    if status.is_success() && serde_json::from_value::<DeviceCode>(body.clone()).is_ok() {
        return Ok(());
    }
    let reason = body["error_description"]
        .as_str()
        .or_else(|| body["error"].as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("HTTP {status}"));
    Err(format!("trakt: {reason}"))
}

/// Start the device flow.
pub fn device_code(cfg: &RuntimeConfig) -> Result<DeviceCode, String> {
    let id = client_id(cfg)?;
    let request = home::client()?
        .post(format!("{}/oauth/device/code", cfg.trakt_api_base_url))
        .body(serde_json::json!({ "client_id": id }).to_string());
    fetch_json(headers(request, id)).map_err(|error| format!("trakt device code: {error}"))
}

/// Ask once whether the user has approved; call every `interval_secs`.
pub fn poll_token(cfg: &RuntimeConfig, device_code: &str) -> Result<Poll, String> {
    let id = client_id(cfg)?;
    let secret = cfg
        .trakt_client_secret
        .as_deref()
        .ok_or_else(|| "trakt: no client secret configured".to_string())?;
    let body = serde_json::json!({
        "code": device_code,
        "client_id": id,
        "client_secret": secret,
    });
    let request = home::client()?
        .post(format!("{}/oauth/device/token", cfg.trakt_api_base_url))
        .body(body.to_string());
    let response = headers(request, id)
        .send()
        .map_err(|error| format!("trakt token request failed: {}", error.without_url()))?;
    let status = response.status().as_u16();
    let token = if status == 200 {
        Some(
            response
                .json_limited(home::MAX_JSON_BYTES)
                .map_err(|_| "trakt token parse failed".to_string())?,
        )
    } else {
        None
    };
    poll_outcome(status, token)
}

fn poll_outcome(status: u16, token: Option<TokenResponse>) -> Result<Poll, String> {
    match (status, token) {
        (200, Some(token)) => Ok(Poll::Token {
            access: token.access_token,
            refresh: token.refresh_token.unwrap_or_default(),
        }),
        // 429 is "slow down": the next poll after the interval is the remedy.
        (400 | 429, _) => Ok(Poll::Pending),
        // 409 is "already used", 418 is the user pressing deny.
        (409 | 418, _) => Ok(Poll::Denied),
        (410, _) => Ok(Poll::Expired),
        _ => Err(format!("trakt token: HTTP {status}")),
    }
}

/// Movies and shows as one newest-first list.
fn items(mut entries: Vec<ListEntry>, max: usize) -> Vec<WatchItem> {
    // ISO-8601 UTC timestamps sort as text.
    entries.sort_by(|a, b| b.listed_at.cmp(&a.listed_at));
    entries
        .into_iter()
        .filter_map(|entry| {
            let (media, kind) = match (entry.movie, entry.show) {
                (Some(movie), _) => (movie, "movie"),
                (None, Some(show)) => (show, "series"),
                (None, None) => return None,
            };
            Some(WatchItem {
                provider: "trakt",
                imdb_id: media.ids.imdb.filter(|id| !id.is_empty()),
                title: media.title.filter(|title| !title.is_empty())?,
                year: media.year,
                kind,
            })
        })
        .take(max)
        .collect()
}

/// The signed-in user's movie and show watchlist.
pub fn watchlist(cfg: &RuntimeConfig, access: &str, max: usize) -> Result<Vec<WatchItem>, String> {
    let id = client_id(cfg)?;
    let mut entries: Vec<ListEntry> = Vec::new();
    for list in ["movies", "shows"] {
        let request = home::client()?
            .get(format!(
                "{}/users/me/watchlist/{list}",
                cfg.trakt_api_base_url
            ))
            .bearer_auth(access);
        let page: Vec<ListEntry> = fetch_json(headers(request, id))
            .map_err(|error| format!("trakt watchlist: {error}"))?;
        entries.extend(page);
    }
    Ok(items(entries, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_code_shape() {
        let code: DeviceCode = serde_json::from_str(
            r#"{"device_code":"d","user_code":"5055CC52","verification_url":"https://trakt.tv/activate","expires_in":600,"interval":5}"#,
        )
        .unwrap();
        assert_eq!(code.user_code, "5055CC52");
        assert_eq!(code.verification_url, "https://trakt.tv/activate");
        assert_eq!(code.device_code, "d");
        assert_eq!((code.interval_secs, code.expires_in_secs), (5, 600));
    }

    #[test]
    fn poll_statuses_map_to_outcomes() {
        let outcome = |status| poll_outcome(status, None).ok();
        assert!(outcome(400) == Some(Poll::Pending));
        assert!(outcome(429) == Some(Poll::Pending));
        assert!(outcome(409) == Some(Poll::Denied));
        assert!(outcome(418) == Some(Poll::Denied));
        assert!(outcome(410) == Some(Poll::Expired));
        assert_eq!(
            poll_outcome(404, None).err().unwrap(),
            "trakt token: HTTP 404"
        );

        let token = serde_json::from_str(r#"{"access_token":"a","refresh_token":"r"}"#).unwrap();
        assert!(
            poll_outcome(200, Some(token)).ok()
                == Some(Poll::Token {
                    access: "a".into(),
                    refresh: "r".into()
                })
        );
        let token = serde_json::from_str(r#"{"access_token":"a","refresh_token":null}"#).unwrap();
        assert!(
            poll_outcome(200, Some(token)).ok()
                == Some(Poll::Token {
                    access: "a".into(),
                    refresh: String::new()
                })
        );
    }

    #[test]
    fn movie_and_show_entries_merge_newest_first() {
        let mut entries: Vec<ListEntry> = serde_json::from_str(
            r#"[{"listed_at":"2026-01-01T00:00:00.000Z","type":"movie","movie":{"title":"Heat","year":1995,"ids":{"trakt":1,"imdb":"tt0113277"}}}]"#,
        )
        .unwrap();
        let shows: Vec<ListEntry> = serde_json::from_str(
            r#"[{"listed_at":"2026-02-01T00:00:00.000Z","type":"show","show":{"title":"Severance","year":null,"ids":{"trakt":2,"imdb":null}}}]"#,
        )
        .unwrap();
        entries.extend(shows);
        let list = items(entries, 10);
        assert_eq!(list.len(), 2);
        assert_eq!(
            (list[0].title.as_str(), list[0].kind),
            ("Severance", "series")
        );
        assert_eq!((list[0].imdb_id.as_deref(), list[0].year), (None, None));
        assert_eq!((list[1].title.as_str(), list[1].kind), ("Heat", "movie"));
        assert_eq!(list[1].imdb_id.as_deref(), Some("tt0113277"));
        assert_eq!(list[1].provider, "trakt");
    }

    #[test]
    fn missing_credentials_are_named() {
        let mut cfg = RuntimeConfig::load();
        cfg.trakt_client_id = None;
        assert_eq!(
            device_code(&cfg).unwrap_err(),
            "trakt: no client id configured"
        );
        assert_eq!(
            watchlist(&cfg, "t", 5).unwrap_err(),
            "trakt: no client id configured"
        );
        cfg.trakt_client_id = Some("id".into());
        cfg.trakt_client_secret = None;
        assert_eq!(
            poll_token(&cfg, "d").err().unwrap(),
            "trakt: no client secret configured"
        );
    }
}
