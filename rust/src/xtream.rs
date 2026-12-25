//! Xtream Codes (`player_api.php`) support.
//!
//! Xtream panels hand out *constructed* URLs rather than a playlist: the client
//! signs in with a username/password, asks for categories and streams as JSON,
//! and builds the play/stream URL itself (`/live/{user}/{pass}/{id}.m3u8`).
//! That is the important difference from M3U, where the stream URL is given
//! verbatim, so this module owns URL construction and never trusts a caller to
//! concatenate one.
//!
//! Everything here is pure: no network, no globals. The caller fetches the
//! JSON and hands it in, which keeps the whole surface unit-testable offline
//! and lets each provider quirk be pinned by a fixture.
//!
//! Parsing is deliberately lenient. Real panels return ids as numbers *and* as
//! numeric strings, `null` where a string belongs, and omit fields entirely.
//! `None` means "this was not JSON we understand" (an error state for the UI);
//! `Some(vec![])` means "valid response, nothing in it" (an empty state). Those
//! two must stay distinguishable, because the launcher renders them differently.

use std::collections::HashMap;

use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use serde_json::Value;

use crate::m3u::Channel;

/// Everything except the RFC 3986 unreserved characters is escaped. This is
/// what keeps `p@ss/w&rd` from silently truncating the query string.
const QUERY: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'$')
    .add(b'%')
    .add(b'&')
    .add(b'\'')
    .add(b'(')
    .add(b')')
    .add(b'*')
    .add(b'+')
    .add(b',')
    .add(b'/')
    .add(b':')
    .add(b';')
    .add(b'<')
    .add(b'=')
    .add(b'>')
    .add(b'?')
    .add(b'@')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

/// A panel address and the account on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    /// Scheme and host, without a trailing slash, e.g. `http://panel.example:8080`.
    pub base: String,
    pub username: String,
    pub password: String,
}

impl Credentials {
    /// Trim what users paste. Panels are handed out as `http://host:port/`, and
    /// a doubled slash produces a path that some panels 404 on.
    pub fn new(base: &str, username: &str, password: &str) -> Self {
        let base = base.trim().trim_end_matches('/').to_string();
        let base = if base.contains("://") {
            base
        } else {
            format!("http://{base}")
        };
        Self {
            base,
            username: username.trim().to_string(),
            password: password.trim().to_string(),
        }
    }
}

/// The `player_api.php` actions the launcher uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Account status and expiry (the action is omitted for this one).
    Info,
    LiveCategories,
    LiveStreams,
    VodCategories,
    VodStreams,
    Series,
    ShortEpg,
}

impl Action {
    fn as_str(self) -> Option<&'static str> {
        match self {
            Action::Info => None,
            Action::LiveCategories => Some("get_live_categories"),
            Action::LiveStreams => Some("get_live_streams"),
            Action::VodCategories => Some("get_vod_categories"),
            Action::VodStreams => Some("get_vod_streams"),
            Action::Series => Some("get_series"),
            Action::ShortEpg => Some("get_short_epg"),
        }
    }
}

/// Build a `player_api.php` URL. Extra parameters are appended in order.
pub fn player_api_url(creds: &Credentials, action: Action, params: &[(&str, &str)]) -> String {
    let encode = |v: &str| utf8_percent_encode(v, QUERY).to_string();
    let mut url = format!(
        "{}/player_api.php?username={}&password={}",
        creds.base,
        encode(&creds.username),
        encode(&creds.password)
    );
    if let Some(action) = action.as_str() {
        url.push_str("&action=");
        url.push_str(action);
    }
    for (key, value) in params {
        url.push('&');
        url.push_str(&encode(key));
        url.push('=');
        url.push_str(&encode(value));
    }
    url
}

/// What kind of stream a URL points at. Xtream uses a different path prefix for
/// each, and a movie requested from `/live/` simply fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    Live,
    Movie,
    Series,
}

impl StreamKind {
    fn prefix(self) -> &'static str {
        match self {
            StreamKind::Live => "live",
            StreamKind::Movie => "movie",
            StreamKind::Series => "series",
        }
    }
}

/// Build a stream URL for an id. `extension` is the container the panel
/// advertises (`m3u8`, `ts`, `mp4`, ...); an empty one yields a bare id, which
/// some panels redirect to the default format.
pub fn stream_url(
    creds: &Credentials,
    kind: StreamKind,
    stream_id: &str,
    extension: &str,
) -> String {
    let encode = |v: &str| utf8_percent_encode(v, QUERY).to_string();
    let id = stream_id.trim();
    let mut url = format!(
        "{}/{}/{}/{}/{}",
        creds.base,
        kind.prefix(),
        encode(&creds.username),
        encode(&creds.password),
        encode(id)
    );
    let extension = extension.trim().trim_start_matches('.');
    if !extension.is_empty() {
        url.push('.');
        url.push_str(&encode(extension));
    }
    url
}

/// The panel's XMLTV guide URL (`/xmltv.php`), same credential escaping as
/// `player_api.php`.
pub fn guide_url(creds: &Credentials) -> String {
    let encode = |v: &str| utf8_percent_encode(v, QUERY).to_string();
    format!(
        "{}/xmltv.php?username={}&password={}",
        creds.base,
        encode(&creds.username),
        encode(&creds.password)
    )
}

/// The `#EXTM3U`-equivalent for a panel: channels plus an empty guide list, so
/// both sources hand the launcher the same type.
pub fn to_playlist(channels: Vec<Channel>) -> crate::m3u::Playlist {
    crate::m3u::Playlist {
        channels,
        guides: Vec::new(),
    }
}

/// Account status from the default action, for the "subscription expired" and
/// "too many connections" error states.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Account {
    pub status: String,
    pub expires: String,
    pub active_connections: String,
    pub max_connections: String,
}

/// A JSON value as text: strings pass through, numbers stringify, `null` and
/// everything else become empty. This is what absorbs the number/string split.
fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// The objects of the top-level array, or `None` if this is not the shape we
/// expect. One parse per response: the value is borrowed for the whole mapping.
fn objects(json: &str) -> Option<Vec<Value>> {
    let parsed: Value = serde_json::from_str(json).ok()?;
    match parsed {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

/// Category id to display name. Panels nest categories (`parent_id`), but the
/// launcher shows the flat list, so parents and children are treated alike.
pub fn parse_categories(json: &str) -> Option<HashMap<String, String>> {
    let items = objects(json)?;
    let mut map = HashMap::with_capacity(items.len());
    for item in &items {
        let id = text(item.get("category_id"));
        let name = text(item.get("category_name"));
        if !id.is_empty() {
            map.insert(id, name);
        }
    }
    Some(map)
}

/// Live channels. `direct_source` wins when the panel sets it: some providers
/// give a stable URL that outlives the numeric id.
pub fn parse_live_streams(
    json: &str,
    creds: &Credentials,
    categories: &HashMap<String, String>,
) -> Option<Vec<Channel>> {
    let items = objects(json)?;
    let mut channels = Vec::with_capacity(items.len());
    for item in &items {
        let stream_id = text(item.get("stream_id"));
        let name = text(item.get("name"));
        if stream_id.is_empty() && name.is_empty() {
            continue;
        }
        // Panels insert decorative category dividers (`##### 4K #####`) into
        // the stream list; they are headings, not playable channels.
        if name.starts_with('#') {
            continue;
        }
        let direct = text(item.get("direct_source"));
        let url = if direct.is_empty() {
            stream_url(creds, StreamKind::Live, &stream_id, "m3u8")
        } else {
            direct
        };
        let category_id = text(item.get("category_id"));
        channels.push(Channel {
            name: name.clone(),
            group: categories.get(&category_id).cloned().unwrap_or_default(),
            logo: text(item.get("stream_icon")),
            id: text(item.get("epg_channel_id")),
            url,
            tvg_name: name,
            country: String::new(),
            language: String::new(),
            shift: text(item.get("tv_archive_duration")),
            number: text(item.get("num")),
            kind: "live".to_string(),
            user_agent: String::new(),
            referrer: String::new(),
            catchup_days: None,
            catchup_source: None,
        });
    }
    Some(channels)
}

/// VOD titles. The container extension matters: a `.mkv` handed to a player
/// expecting `.mp4` is a failure the user sees, not a decoder detail.
pub fn parse_vod_streams(
    json: &str,
    creds: &Credentials,
    categories: &HashMap<String, String>,
) -> Option<Vec<Channel>> {
    let items = objects(json)?;
    let mut channels = Vec::with_capacity(items.len());
    for item in &items {
        let stream_id = text(item.get("stream_id"));
        let name = text(item.get("name"));
        if stream_id.is_empty() && name.is_empty() {
            continue;
        }
        let extension = text(item.get("container_extension"));
        let category_id = text(item.get("category_id"));
        channels.push(Channel {
            name: name.clone(),
            group: categories.get(&category_id).cloned().unwrap_or_default(),
            logo: text(item.get("stream_icon")),
            id: stream_id.clone(),
            url: stream_url(creds, StreamKind::Movie, &stream_id, &extension),
            tvg_name: name,
            country: String::new(),
            language: String::new(),
            shift: String::new(),
            number: String::new(),
            kind: "movie".to_string(),
            user_agent: String::new(),
            referrer: String::new(),
            catchup_days: None,
            catchup_source: None,
        });
    }
    Some(channels)
}

/// Series entries. A series has no playable URL until an episode is chosen, so
/// `url` is left empty on purpose and filled by the episode selection later.
pub fn parse_series(json: &str, categories: &HashMap<String, String>) -> Option<Vec<Channel>> {
    let items = objects(json)?;
    let mut channels = Vec::with_capacity(items.len());
    for item in &items {
        let series_id = text(item.get("series_id"));
        let name = text(item.get("name"));
        if series_id.is_empty() && name.is_empty() {
            continue;
        }
        let category_id = text(item.get("category_id"));
        channels.push(Channel {
            name: name.clone(),
            group: categories.get(&category_id).cloned().unwrap_or_default(),
            logo: text(item.get("cover")),
            id: series_id,
            url: String::new(),
            tvg_name: name,
            country: String::new(),
            language: String::new(),
            shift: String::new(),
            number: String::new(),
            kind: "series".to_string(),
            user_agent: String::new(),
            referrer: String::new(),
            catchup_days: None,
            catchup_source: None,
        });
    }
    Some(channels)
}

/// Account status. `None` when the payload is not the expected object, which
/// the UI treats as a failed sign-in rather than an expired subscription.
pub fn parse_account(json: &str) -> Option<Account> {
    let parsed: Value = serde_json::from_str(json).ok()?;
    let user = parsed.get("user_info")?;
    if !user.is_object() {
        return None;
    }
    Some(Account {
        status: text(user.get("status")),
        expires: text(user.get("exp_date")),
        active_connections: text(user.get("active_cons")),
        max_connections: text(user.get("max_connections")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creds() -> Credentials {
        Credentials::new("http://panel.example:8080/", "user1", "p@ss w&rd/x")
    }

    #[test]
    fn credentials_normalize_scheme_and_trailing_slash() {
        let c = Credentials::new("  http://panel.example:8080/  ", " user1 ", " pw ");
        assert_eq!(c.base, "http://panel.example:8080");
        assert_eq!(c.username, "user1");
        assert_eq!(c.password, "pw");

        let bare = Credentials::new("panel.example", "u", "p");
        assert_eq!(bare.base, "http://panel.example");
    }

    #[test]
    fn player_api_url_encodes_credentials() {
        let url = player_api_url(&creds(), Action::LiveStreams, &[]);
        assert_eq!(
            url,
            "http://panel.example:8080/player_api.php\
             ?username=user1&password=p%40ss%20w%26rd%2Fx&action=get_live_streams"
        );
    }

    #[test]
    fn guide_url_encodes_credentials() {
        let url = guide_url(&creds());
        assert_eq!(
            url,
            "http://panel.example:8080/xmltv.php\
             ?username=user1&password=p%40ss%20w%26rd%2Fx"
        );
    }

    #[test]
    fn info_action_omits_the_action_parameter() {
        let url = player_api_url(&creds(), Action::Info, &[]);
        assert!(
            !url.contains("action="),
            "info must not send an action: {url}"
        );
        assert!(url.ends_with("&password=p%40ss%20w%26rd%2Fx"), "{url}");
    }

    #[test]
    fn extra_params_are_encoded_in_order() {
        let url = player_api_url(
            &creds(),
            Action::ShortEpg,
            &[("stream_id", "42"), ("limit", "5")],
        );
        assert!(
            url.ends_with("&action=get_short_epg&stream_id=42&limit=5"),
            "{url}"
        );
    }

    #[test]
    fn stream_urls_use_the_right_prefix_and_extension() {
        let c = creds();
        assert_eq!(
            stream_url(&c, StreamKind::Live, "12", "m3u8"),
            "http://panel.example:8080/live/user1/p%40ss%20w%26rd%2Fx/12.m3u8"
        );
        assert_eq!(
            stream_url(&c, StreamKind::Movie, "99", ".mkv"),
            "http://panel.example:8080/movie/user1/p%40ss%20w%26rd%2Fx/99.mkv"
        );
        assert_eq!(
            stream_url(&c, StreamKind::Series, "7", ""),
            "http://panel.example:8080/series/user1/p%40ss%20w%26rd%2Fx/7"
        );
    }

    #[test]
    fn categories_map_ids_to_names() {
        let json = r#"[
            {"category_id":"1","category_name":"News","parent_id":0},
            {"category_id":"2","category_name":"Sport","parent_id":1}
        ]"#;
        let map = parse_categories(json).expect("valid array");
        assert_eq!(map.get("1").map(String::as_str), Some("News"));
        assert_eq!(map.get("2").map(String::as_str), Some("Sport"));
    }

    #[test]
    fn live_streams_map_quirky_fields() {
        // stream_id as a string, epg_channel_id null, num as a number.
        let json = r#"[
            {"num":1,"name":"Alpha HD","stream_id":"101","stream_icon":"https://img/a.png",
             "epg_channel_id":null,"category_id":"1","tv_archive_duration":"7"},
            {"name":"Bravo","stream_id":202,"category_id":"2"}
        ]"#;
        let mut categories = HashMap::new();
        categories.insert("1".to_string(), "News".to_string());
        let channels = parse_live_streams(json, &creds(), &categories).expect("valid array");

        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].name, "Alpha HD");
        assert_eq!(channels[0].group, "News");
        assert_eq!(channels[0].logo, "https://img/a.png");
        assert_eq!(channels[0].id, "", "null epg id must not become \"null\"");
        assert_eq!(channels[0].number, "1");
        assert_eq!(channels[0].shift, "7");
        assert_eq!(channels[0].kind, "live");
        assert_eq!(
            channels[0].url,
            "http://panel.example:8080/live/user1/p%40ss%20w%26rd%2Fx/101.m3u8"
        );
        // Unmapped category is empty, not a panic and not the raw id.
        assert_eq!(channels[1].group, "");
        assert_eq!(channels[1].number, "");
    }

    #[test]
    fn live_streams_skip_category_marker_rows() {
        let json = "[{\"name\":\"##### 4K #####\",\"stream_id\":1,\"category_id\":\"9\"},{\"name\":\"Real Channel\",\"stream_id\":2,\"category_id\":\"9\"}]";
        let channels = parse_live_streams(json, &creds(), &HashMap::new()).expect("valid array");
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].name, "Real Channel");
    }

    #[test]
    fn direct_source_wins_over_a_constructed_url() {
        let json = r#"[{"name":"Raw","stream_id":"5","direct_source":"rtmp://origin/live/raw"}]"#;
        let channels = parse_live_streams(json, &creds(), &HashMap::new()).expect("valid array");
        assert_eq!(channels[0].url, "rtmp://origin/live/raw");
    }

    #[test]
    fn vod_keeps_the_container_extension() {
        let json = r#"[{"num":3,"name":"Film","stream_id":"77","container_extension":"mkv",
                         "stream_icon":"https://img/f.jpg","category_id":"9"}]"#;
        let channels = parse_vod_streams(json, &creds(), &HashMap::new()).expect("valid array");
        assert_eq!(channels[0].kind, "movie");
        assert_eq!(
            channels[0].url,
            "http://panel.example:8080/movie/user1/p%40ss%20w%26rd%2Fx/77.mkv"
        );
    }

    #[test]
    fn series_have_no_playable_url_until_an_episode_is_chosen() {
        let json =
            r#"[{"series_id":"31","name":"Show","cover":"https://img/s.jpg","category_id":"9"}]"#;
        let channels = parse_series(json, &HashMap::new()).expect("valid array");
        assert_eq!(channels[0].kind, "series");
        assert_eq!(channels[0].logo, "https://img/s.jpg");
        assert!(channels[0].url.is_empty());
    }

    #[test]
    fn malformed_and_empty_stay_distinguishable() {
        assert!(parse_live_streams("not json", &creds(), &HashMap::new()).is_none());
        assert!(parse_live_streams(r#"{"user_info":{}}"#, &creds(), &HashMap::new()).is_none());
        // Valid JSON, no channels: an empty state, not an error.
        let empty =
            parse_live_streams("[]", &creds(), &HashMap::new()).expect("empty array is valid");
        assert!(empty.is_empty());
    }

    #[test]
    fn account_status_surfaces_expiry_and_connections() {
        let json = r#"{"user_info":{"username":"user1","status":"Active",
                        "exp_date":"1767225600","active_cons":"1","max_connections":"2"},
                       "server_info":{"url":"panel.example:8080"}}"#;
        let account = parse_account(json).expect("valid info");
        assert_eq!(account.status, "Active");
        assert_eq!(account.expires, "1767225600");
        assert_eq!(account.max_connections, "2");
        assert!(
            parse_account("[]").is_none(),
            "an array is a failed sign-in"
        );
    }

    #[test]
    fn xtream_reuses_the_m3u_playlist_type() {
        let json = r#"[{"name":"One","stream_id":"1"}]"#;
        let channels = parse_live_streams(json, &creds(), &HashMap::new()).expect("valid array");
        let playlist = to_playlist(channels);
        assert_eq!(playlist.channels.len(), 1);
        assert_eq!(playlist.channels[0].name, "One");
        assert!(playlist.guides.is_empty());
    }
}
