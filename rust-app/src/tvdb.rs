//! Optional TheTVDB v4 artwork fallback for the Movies detail screen, and the
//! user's favorites as a watchlist.
//!
//! Needs the user's own API key; without one nothing is requested. One login
//! plus one remote-id search per detail view, so the token is not cached.
//! The search returns base records, whose `image` is the title's primary
//! artwork (a poster, not a dedicated backdrop). Uses `home::client()`.

use serde::Deserialize;
use serde_json::Value;

use crate::config::RuntimeConfig;
use crate::home;
use crate::home::JsonLimited as _;
use crate::watchlist::{self, WatchItem};

#[derive(Debug, Deserialize)]
struct LoginResponse {
    #[serde(default)]
    status: String,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    data: Option<LoginData>,
}

#[derive(Debug, Deserialize)]
struct LoginData {
    #[serde(default)]
    token: String,
}

#[derive(Debug, Deserialize)]
struct RemoteIdResponse {
    #[serde(default)]
    data: Option<Vec<RemoteIdMatch>>,
}

/// One match: the base record sits under its entity kind.
#[derive(Debug, Deserialize)]
struct RemoteIdMatch {
    #[serde(default)]
    movie: Option<BaseRecord>,
    #[serde(default)]
    series: Option<BaseRecord>,
}

#[derive(Debug, Deserialize)]
struct BaseRecord {
    #[serde(default)]
    image: Option<String>,
}

fn token(response: LoginResponse) -> Result<String, String> {
    match response.data {
        Some(data) if response.status == "success" && !data.token.is_empty() => Ok(data.token),
        _ => Err(format!(
            "tvdb login failed: {}",
            response.message.unwrap_or(response.status)
        )),
    }
}

/// The first movie or series image; empty when there is none.
fn first_image(response: RemoteIdResponse) -> String {
    response
        .data
        .unwrap_or_default()
        .into_iter()
        .filter_map(|found| found.movie.or(found.series))
        .filter_map(|record| record.image)
        .find(|image| !image.is_empty())
        .unwrap_or_default()
}

/// User-supported keys also need the subscriber PIN.
fn login_body(key: &str, pin: Option<&str>) -> String {
    let mut body = serde_json::json!({ "apikey": key });
    if let Some(pin) = pin {
        body["pin"] = pin.into();
    }
    body.to_string()
}

/// Validate a TVDB v4 API key (and optional subscriber PIN) by logging in.
pub fn validate_key(key: &str, pin: Option<&str>, cfg: &RuntimeConfig) -> Result<(), String> {
    let mut cfg = cfg.clone();
    cfg.tvdb_key = Some(key.to_string());
    cfg.tvdb_pin = pin.filter(|pin| !pin.is_empty()).map(str::to_string);
    login(&cfg).map(|_| ())
}

/// Exchange the configured API key for a bearer token.
pub fn login(cfg: &RuntimeConfig) -> Result<String, String> {
    let key = cfg
        .tvdb_key
        .as_deref()
        .ok_or_else(|| "tvdb: no key configured".to_string())?;
    // A rejected key answers 401 with a JSON message, so parse any status.
    let response: LoginResponse = home::client()?
        .post(format!("{}/login", cfg.tvdb_base_url))
        .header("Content-Type", "application/json")
        .body(login_body(key, cfg.tvdb_pin.as_deref()))
        .send()
        .map_err(|error| format!("tvdb login request failed: {}", error.without_url()))?
        .json_limited(home::MAX_JSON_BYTES)
        .map_err(|error| format!("tvdb login parse failed: {error}"))?;
    token(response)
}

/// Primary artwork URL for a title by IMDb id; empty when TVDB has none.
pub fn artwork_for_imdb(cfg: &RuntimeConfig, imdb_id: &str) -> Result<String, String> {
    let token = login(cfg)?;
    let response: RemoteIdResponse = home::client()?
        .get(format!(
            "{}/search/remoteid/{}?remoteIdType=imdb",
            cfg.tvdb_base_url,
            home::encode_query(imdb_id)
        ))
        .bearer_auth(token)
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| format!("tvdb search request failed: {}", error.without_url()))?
        .json_limited(home::MAX_JSON_BYTES)
        .map_err(|error| format!("tvdb search parse failed: {error}"))?;
    Ok(first_image(response))
}

/// The favorites of one kind. The published schema lists integer ids; full
/// records are tolerated too. Without a name the title is `TVDB #<id>`.
fn favorite_items(records: &[&Value], key: &str, kind: &'static str) -> Vec<WatchItem> {
    records
        .iter()
        .filter_map(|record| record.get(key)?.as_array())
        .flatten()
        .filter_map(|entry| {
            let id = entry.as_u64().or_else(|| entry.get("id")?.as_u64())?;
            let title = entry
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.is_empty())
                .map_or_else(|| format!("TVDB #{id}"), str::to_string);
            let year = entry.get("year").and_then(|year| match year {
                Value::String(year) => year.parse().ok(),
                year => u16::try_from(year.as_u64()?).ok(),
            });
            Some(WatchItem {
                provider: "tvdb",
                // Only real IMDb ids belong here; TVDB ids never do.
                imdb_id: None,
                title,
                year,
                kind,
            })
        })
        .collect()
}

/// `data` is one favorites record, a list of them, or wraps them in
/// `favorites`.
fn parse_favorites(response: &Value, max: usize) -> Vec<WatchItem> {
    let data = &response["data"];
    let data = data.get("favorites").unwrap_or(data);
    let records: Vec<&Value> = match data.as_array() {
        Some(list) => list.iter().collect(),
        None => vec![data],
    };
    watchlist::merged(
        &[
            favorite_items(&records, "movies", "movie"),
            favorite_items(&records, "series", "series"),
        ],
        max,
    )
}

/// The user's favorite movies and series.
pub fn favorites(cfg: &RuntimeConfig, max: usize) -> Result<Vec<WatchItem>, String> {
    let token = login(cfg)?;
    let request = home::client()?
        .get(format!("{}/user/favorites", cfg.tvdb_base_url))
        .bearer_auth(token);
    let response: Value =
        watchlist::fetch_json(request).map_err(|error| format!("tvdb favorites: {error}"))?;
    Ok(parse_favorites(&response, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorites_accept_ids_from_the_published_shape() {
        let response = serde_json::from_str(
            r#"{"status":"success","data":{"series":[5,7],"movies":[5],"episodes":[9]}}"#,
        )
        .unwrap();
        let list = parse_favorites(&response, 10);
        let rows: Vec<_> = list.iter().map(|i| (i.title.as_str(), i.kind)).collect();
        assert_eq!(
            rows,
            [
                ("TVDB #5", "movie"),
                ("TVDB #5", "series"),
                ("TVDB #7", "series")
            ]
        );
        assert!(
            list.iter()
                .all(|i| i.imdb_id.is_none() && i.provider == "tvdb")
        );
        assert_eq!(parse_favorites(&response, 2).len(), 2);
    }

    #[test]
    fn favorites_accept_records_and_wrapped_lists() {
        let response = serde_json::from_str(
            r#"{"data":[{"movies":[{"id":169,"name":"The Matrix","year":"1999"}]}]}"#,
        )
        .unwrap();
        let list = parse_favorites(&response, 10);
        assert_eq!(
            (list[0].title.as_str(), list[0].year),
            ("The Matrix", Some(1999))
        );

        let wrapped = serde_json::from_str(r#"{"data":{"favorites":{"series":[3]}}}"#).unwrap();
        assert_eq!(parse_favorites(&wrapped, 10)[0].title, "TVDB #3");

        let none = serde_json::from_str(r#"{"status":"success","data":null}"#).unwrap();
        assert!(parse_favorites(&none, 10).is_empty());
    }

    #[test]
    fn login_success_and_failure_shapes() {
        let ok = serde_json::from_str(r#"{"status":"success","data":{"token":"jwt"}}"#).unwrap();
        assert_eq!(token(ok).unwrap(), "jwt");
        let bad =
            serde_json::from_str(r#"{"status":"failure","message":"InvalidAPIKey"}"#).unwrap();
        assert_eq!(token(bad).unwrap_err(), "tvdb login failed: InvalidAPIKey");
    }

    #[test]
    fn remote_id_shape_yields_the_base_record_image() {
        let movie = serde_json::from_str(
            r#"{"status":"success","data":[{"movie":{"id":169,"name":"The Matrix","image":"https://artworks.thetvdb.com/banners/movies/169/posters/169.jpg"}}]}"#,
        )
        .unwrap();
        assert_eq!(
            first_image(movie),
            "https://artworks.thetvdb.com/banners/movies/169/posters/169.jpg"
        );
        let series = serde_json::from_str(
            r#"{"status":"success","data":[{"series":{"id":121361,"image":"https://artworks.thetvdb.com/s.jpg"}}]}"#,
        )
        .unwrap();
        assert_eq!(first_image(series), "https://artworks.thetvdb.com/s.jpg");
    }

    #[test]
    fn no_match_is_empty() {
        let none = serde_json::from_str(r#"{"status":"success","data":null}"#).unwrap();
        assert_eq!(first_image(none), "");
    }

    #[test]
    fn no_key_is_an_error() {
        let mut cfg = RuntimeConfig::load();
        cfg.tvdb_key = None;
        assert_eq!(login(&cfg).unwrap_err(), "tvdb: no key configured");
        assert_eq!(favorites(&cfg, 5).unwrap_err(), "tvdb: no key configured");
        assert_eq!(
            artwork_for_imdb(&cfg, "tt0133093").unwrap_err(),
            "tvdb: no key configured"
        );
    }
}
