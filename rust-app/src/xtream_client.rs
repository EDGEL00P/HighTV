//! Xtream Codes fetching: account info, live categories and live channels.
//!
//! Everything network-facing here funnels through [`home::get_bytes`] and
//! never logs or returns a URL that carries the account credentials. The
//! parsing itself lives in `hightv_core::xtream`; this module only drives the
//! network + composes a playlist the channel loader can consume.

use hightv_core::m3u::{Channel, Playlist};
use hightv_core::xtream::{self, Action, Credentials};

use crate::config::RuntimeConfig;
use crate::home;

const XTREAM_TIMEOUT_SECS: u64 = 30;
/// Xtream `get_live_streams` lists can be far larger than the 4 MB provider
/// JSON cap: this panel returns 57k channels in a 21 MB payload. The cap stays
/// bounded but has to fit real panels (verified live 2026-12-26).
const XTREAM_LIVE_STREAMS_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// Remove anything URL-shaped from a provider error before it is logged or
/// shown. Xtream embeds `username` and `password` in the query string, and
/// `reqwest`'s Display includes the request URL.
pub(crate) fn scrub_urls(message: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for token in message.split_whitespace() {
        if token.contains("://") || token.contains("password=") || token.contains("username=") {
            continue;
        }
        out.push(token);
    }
    let cleaned = out.join(" ");
    cleaned.trim().to_string()
}

fn fetch_action(creds: &Credentials, action: Action, max_bytes: u64) -> Result<String, String> {
    let url = xtream::player_api_url(creds, action, &[]);
    let bytes = home::get_bytes(&url, XTREAM_TIMEOUT_SECS, max_bytes).map_err(|error| {
        let safe = scrub_urls(&error);
        log::warn!("xtream: request failed: {safe}");
        safe
    })?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Fetch and parse the account status (`player_api.php` default action).
pub fn fetch_account(creds: &Credentials, _cfg: &RuntimeConfig) -> Result<xtream::Account, String> {
    let json = fetch_action(creds, Action::Info, home::MAX_JSON_BYTES)?;
    xtream::parse_account(&json)
        .ok_or_else(|| "The server did not return Xtream account data".to_string())
}

/// Require an active subscription so expired/disabled panels surface the
/// provider's own status instead of an empty channel list.
pub fn ensure_active(account: &xtream::Account) -> Result<(), String> {
    if account.status.eq_ignore_ascii_case("Active") {
        return Ok(());
    }
    let status = if account.status.trim().is_empty() {
        "inactive"
    } else {
        account.status.trim()
    };
    Err(format!("Xtream account is {status}"))
}

/// Format an Xtream expiry epoch (seconds, as a string) as a short date, e.g.
/// `6 Aug 2027`. Empty, zero, negative (`-1` = never expires on some panels)
/// or unparseable values yield `None`.
pub fn format_expiry(raw: &str) -> Option<String> {
    let epoch: i64 = raw.trim().parse().ok()?;
    if epoch <= 0 {
        return None;
    }
    let (year, month, day) = home::civil_from_days(epoch.div_euclid(86_400));
    let month_label = &home::month_name(month)[..3];
    Some(format!("{day} {month_label} {year}"))
}

/// Whether a panel category is English-language. Panels tag categories with a
/// country prefix (`US| NEWS`, `UK| SPORT`, ...) and mix languages inside some
/// of them (`CA| GENERAL FR` vs `CA| GENERAL EN`, `US| TELEMUNDO NETWORK`,
/// `UK| UKRAINE HD/4K`). English = the English-speaking country prefixes
/// (US/UK/CA/AU/NZ/IE) and `ASIA| ENGLISH`, minus the explicit foreign-language
/// sub-categories.
pub(crate) fn is_english_category(name: &str) -> bool {
    let upper = name.trim().to_ascii_uppercase();
    let Some((prefix, rest)) = upper.split_once('|') else {
        return false;
    };
    let prefix = prefix.trim();
    let rest = rest.trim();
    let country = match prefix {
        "US" | "UK" | "AU" | "NZ" | "IE" => true,
        "CA" => true,
        // `ASIA| ENGLISH` and the `ASIA| UK*` buckets hold English-language
        // channels; the other ASIA buckets are South-Asian languages.
        "ASIA" => rest == "ENGLISH" || rest.starts_with("UK"),
        _ => false,
    };
    if !country {
        return false;
    }
    // Foreign-language sub-categories inside English-country prefixes.
    const EXCLUDED: &[&str] = &["TELEMUNDO", "LATIN", "UNIVISION", "UNIMAS", "UKRAINE"];
    if EXCLUDED.iter().any(|word| rest.contains(word)) {
        return false;
    }
    // Canadian French categories (`CA| GENERAL FR`, `CA| CINEMA FR`, ...).
    if prefix == "CA" && rest.split_whitespace().any(|word| word == "FR") {
        return false;
    }
    true
}

/// One ordered selection bucket: every channel of one category.
struct CategoryGroup {
    channels: Vec<Channel>,
}

/// Smart channel filtering + selection. The panel lists tens of thousands of
/// channels in dozens of languages (57k on the live panel) while the launcher
/// holds a few hundred, so:
/// 1. keep only English-language categories (`US|`, `UK|`, `CA| ... EN`,
///    `AU|`, `NZ|`, `IE|`, `ASIA| ENGLISH`/`UK` — see [`is_english_category`]),
///    which includes the English sports categories (`US| SPORT`, `UK| SPORT`,
///    `CA| SPORTS EN`, ...); foreign-language sports are dropped too,
/// 2. pick round-robin one channel per category (categories in panel order) so
///    no single category eats the whole cap and every English category shows
///    at least one channel.
fn select_smart_channels(channels: Vec<Channel>, limit: usize) -> Vec<Channel> {
    let mut groups: Vec<CategoryGroup> = Vec::new();
    let mut group_index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for channel in channels {
        if !is_english_category(&channel.group) {
            continue;
        }
        let slot = *group_index.entry(channel.group.clone()).or_insert_with(|| {
            groups.push(CategoryGroup { channels: Vec::new() });
            groups.len() - 1
        });
        groups[slot].channels.push(channel);
    }

    let mut out = Vec::with_capacity(limit.min(4096));
    let mut round = 0usize;
    while out.len() < limit {
        let mut progressed = false;
        for group in &groups {
            if let Some(channel) = group.channels.get(round) {
                out.push(channel.clone());
                progressed = true;
                if out.len() >= limit {
                    break;
                }
            }
        }
        if !progressed {
            break;
        }
        round += 1;
    }
    out
}

/// Pure playlist composition from the two JSON payloads; unit-testable
/// without a panel.
pub(crate) fn compose_playlist(
    streams_json: &str,
    categories_json: &str,
    creds: &Credentials,
    limit: usize,
) -> Result<Playlist, String> {
    let categories = xtream::parse_categories(categories_json)
        .ok_or_else(|| "The server did not return Xtream category data".to_string())?;
    let playlist = xtream::parse_live_streams(streams_json, creds, &categories)
        .map(xtream::to_playlist)
        .ok_or_else(|| "The server did not return Xtream channel data".to_string())?;
    Ok(Playlist {
        channels: select_smart_channels(playlist.channels, limit),
        guides: playlist.guides,
    })
}

/// Fetch the live channel playlist for a signed-in Xtream account. Logs only
/// counts and status — never the credential-bearing URL.
pub fn live_playlist(creds: &Credentials, limit: usize) -> Result<Playlist, String> {
    let account = fetch_account(creds, &RuntimeConfig::load())?;
    ensure_active(&account)?;
    let categories_json = fetch_action(creds, Action::LiveCategories, home::MAX_JSON_BYTES)?;
    let streams_json = fetch_action(creds, Action::LiveStreams, XTREAM_LIVE_STREAMS_MAX_BYTES)?;
    let playlist = compose_playlist(&streams_json, &categories_json, creds, limit)?;
    log::info!(
        "xtream: loaded {} live channels ({} categories payload bytes)",
        playlist.channels.len(),
        categories_json.len()
    );
    Ok(playlist)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creds() -> Credentials {
        Credentials::new("http://panel.example:8080", "user", "pass")
    }

    #[test]
    fn scrub_urls_drops_credential_bearing_tokens() {
        let raw = "error sending request for url (http://panel.example/player_api.php?username=u&password=p) <- connection reset";
        let clean = scrub_urls(raw);
        assert!(!clean.contains("panel.example"));
        assert!(!clean.contains("password"));
        assert!(!clean.contains("username"));
        assert!(clean.contains("connection reset"));
    }

    #[test]
    fn format_expiry_handles_real_and_sentinel_values() {
        // 2027-08-06 05:03:00 UTC
        assert_eq!(format_expiry("1817528580").as_deref(), Some("6 Aug 2027"));
        assert_eq!(format_expiry("-1"), None);
        assert_eq!(format_expiry(""), None);
        assert_eq!(format_expiry("0"), None);
        assert_eq!(format_expiry("not-a-number"), None);
    }

    #[test]
    fn ensure_active_accepts_active_and_reports_others() {
        let active = xtream::Account {
            status: "Active".to_string(),
            ..Default::default()
        };
        assert!(ensure_active(&active).is_ok());
        let expired = xtream::Account {
            status: "Expired".to_string(),
            ..Default::default()
        };
        assert_eq!(
            ensure_active(&expired).unwrap_err(),
            "Xtream account is Expired"
        );
        let unknown = xtream::Account::default();
        assert_eq!(
            ensure_active(&unknown).unwrap_err(),
            "Xtream account is inactive"
        );
    }

    #[test]
    fn compose_playlist_maps_fixture_channels_and_categories() {
        let categories = r#"[
            {"category_id":"1","category_name":"US| News"},
            {"category_id":"2","category_name":"UK| Sports"},
            {"category_id":"3","category_name":"FR| Général"}
        ]"#;
        let streams = r#"[
            {"stream_id":101,"name":"News One","category_id":"1","stream_icon":"http://logo/1.png","epg_channel_id":"news.one"},
            {"stream_id":"202","name":"Sports Two","category_id":"2","direct_source":"http://cdn/live/sports.m3u8"},
            {"stream_id":303,"name":"Other","category_id":"99"},
            {"stream_id":404,"name":"French One","category_id":"3"}
        ]"#;
        let playlist = compose_playlist(streams, categories, &creds(), 2).expect("valid fixture");
        assert_eq!(playlist.channels.len(), 2);
        assert_eq!(playlist.channels[0].name, "News One");
        assert_eq!(playlist.channels[0].group, "US| News");
        assert_eq!(playlist.channels[0].id, "news.one");
        assert_eq!(playlist.channels[0].logo, "http://logo/1.png");
        assert_eq!(
            playlist.channels[0].url,
            "http://panel.example:8080/live/user/pass/101.m3u8"
        );
        assert_eq!(playlist.channels[1].group, "UK| Sports");
        assert_eq!(playlist.channels[1].url, "http://cdn/live/sports.m3u8");
        // Unmapped category is empty, never English, so "Other" is dropped.
        assert!(playlist.channels.iter().all(|c| c.group.starts_with("US|") || c.group.starts_with("UK|")));
    }

    #[test]
    fn english_filter_selects_only_english_categories() {
        for name in [
            "US| NEWS ᴴᴰ/ᴿᴬᵂ ⁶⁰ᶠᵖˢ",
            "UK| GENERAL ᴴᴰ/ᴿᴬᵂ",
            "CA| NEWS EN",
            "AU| 9NOW ᴿᴬᵂ",
            "NZ| SKY SPORTS ᴴᴰ",
            "IE| IRELAND HD/4K",
            "ASIA| ENGLISH",
        ] {
            assert!(is_english_category(name), "{name} should be English");
        }
        for name in [
            "MX| MEXICO ⱽᴵᴾ",
            "CA| GENERAL FR",
            "US| TELEMUNDO NETWORK ᴴᴰ/ᴿᴬᵂ ⁶⁰ᶠᵖˢ",
            "US| LATIN UNIVISION ᴿᴬᵂ ⁶⁰ᶠᵖˢ",
            "UK| UKRAINE HD/4K",
            "ASIA| HINDI",
            "",
            "News",
        ] {
            assert!(!is_english_category(name), "{name} should not be English");
        }
    }

    #[test]
    fn selection_round_robins_categories_until_the_limit() {
        let categories = r#"[
            {"category_id":"1","category_name":"US| News"},
            {"category_id":"2","category_name":"UK| Sports"}
        ]"#;
        let streams = r#"[
            {"stream_id":1,"name":"US One","category_id":"1"},
            {"stream_id":2,"name":"US Two","category_id":"1"},
            {"stream_id":3,"name":"US Three","category_id":"1"},
            {"stream_id":4,"name":"UK One","category_id":"2"}
        ]"#;
        let playlist = compose_playlist(streams, categories, &creds(), 3).expect("valid fixture");
        let names: Vec<&str> = playlist.channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["US One", "UK One", "US Two"]);
    }

    #[test]
    fn smart_filter_keeps_english_sports_and_drops_foreign_sports() {
        let categories = r#"[
            {"category_id":"1","category_name":"US| News"},
            {"category_id":"2","category_name":"FR| Général"},
            {"category_id":"3","category_name":"AR| SPORT"},
            {"category_id":"4","category_name":"US| SPORT ᴴᴰ/ᴿᴬᵂ"},
            {"category_id":"5","category_name":"8K| SPORT ON AIR ⁸ᴷ"},
            {"category_id":"6","category_name":"ASIA| ENGLISH"}
        ]"#;
        let streams = r#"[
            {"stream_id":1,"name":"News One","category_id":"1"},
            {"stream_id":2,"name":"Journal Français","category_id":"2"},
            {"stream_id":3,"name":"Fútbol Argentino","category_id":"3"},
            {"stream_id":4,"name":"ESPN","category_id":"4"},
            {"stream_id":5,"name":"UK: SKY SPORT NEWS","category_id":"5"},
            {"stream_id":6,"name":"English News","category_id":"6"}
        ]"#;
        let playlist = compose_playlist(streams, categories, &creds(), 10).expect("valid fixture");
        let names: Vec<&str> = playlist.channels.iter().map(|c| c.name.as_str()).collect();
        // English categories (including English sports) survive; foreign
        // general and foreign/mixed sport buckets are weeded out.
        assert_eq!(names, vec!["News One", "ESPN", "English News"]);
    }

    #[test]
    fn compose_playlist_distinguishes_invalid_json_from_empty() {
        assert!(compose_playlist("not json", "[]", &creds(), 10).is_err());
        let empty = compose_playlist("[]", "[]", &creds(), 10).expect("valid empty");
        assert!(empty.channels.is_empty());
    }
}
