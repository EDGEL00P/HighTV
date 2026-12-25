//! Sports schedule via TheSportsDB (free key `123`, 30/min, v1 only).
//!
//! All calls are fat and rare: one lookup per event/team. Never per-frame.
//!
//! Verified live 2026-12-24: the free key `123` works on the `www` host
//! (`thesportsdb.com` 301-redirects to `www.thesportsdb.com`), `eventsday.php`
//! returns at most **3 events per day** on the free tier (documented free
//! limit; premium keys get 1500), `strTimestamp` / `dateEvent` / `strTime` are
//! UTC without a zone, and every consumed field is a string or `null`.
//!
//! Uses the shared, Android-safe TLS client from `home::client()`.

use serde::Deserialize;

use crate::home;
use crate::home::JsonLimited as _;

/// One sporting event/match, in the shape the screen renders.
#[derive(Debug, Clone)]
pub struct Event {
    pub name: String,
    pub sport: String,
    pub league: String,
    /// UTC timestamp (`YYYY-MM-DDTHH:MM:SS`) or the `dateEvent`/`strTime`
    /// fallback. Empty when the provider has no kickoff time.
    pub start_time: String,
    pub status: String,
    pub score: String,
}

/// Sports source: picks a provider at construction time.
pub enum SportsProvider {
    /// TheSportsDB day schedule (`eventsday.php`, public demo key `123`).
    SportsDb { base: String },
}

impl SportsProvider {
    /// `query` is an ISO date `YYYY-MM-DD` (empty means today UTC).
    pub fn search_events(&self, query: &str, limit: usize) -> Result<Vec<Event>, String> {
        match self {
            SportsProvider::SportsDb { base } => {
                let client = home::client()?;
                let date = if is_iso_date(query) {
                    query.to_string()
                } else {
                    home::date_iso(home::now_seconds(), 0)
                };
                let url = format!("{}/api/v1/json/123/eventsday.php?d={}", base, date);
                let response: SportsDbDay = client
                    .get(&url)
                    .send()
                    .map_err(|error| format!("sportsdb request failed: {}", error.without_url()))?
                    .json_limited(home::MAX_JSON_BYTES)
                    .map_err(|error| format!("sportsdb parse failed: {error}"))?;
                let events = response
                    .events
                    .unwrap_or_default()
                    .into_iter()
                    .map(map_event)
                    .collect();
                Ok(sort_and_cap(events, limit))
            }
        }
    }
}

/// Map one wire row to the app's [`Event`]. Missing/blank fields collapse to
/// empty strings so the UI can hide them; an event with no usable name is
/// dropped upstream.
fn map_event(e: SportsDbEvent) -> Event {
    let event = e.event.unwrap_or_default();
    let event = event.trim();
    let home = e.home_team.unwrap_or_default();
    let away = e.away_team.unwrap_or_default();
    let (home, away) = (home.trim(), away.trim());
    let name = if !event.is_empty() {
        event.to_string()
    } else if !home.is_empty() && !away.is_empty() {
        format!("{home} vs {away}")
    } else if !home.is_empty() {
        home.to_string()
    } else {
        away.to_string()
    };
    let score = match (e.home_score, e.away_score) {
        (Some(h), Some(a)) if !h.trim().is_empty() && !a.trim().is_empty() => {
            format!("{} - {}", h.trim(), a.trim())
        }
        _ => String::new(),
    };
    let start_time = match (e.timestamp, e.date_event, e.time) {
        (Some(ts), _, _) if !ts.trim().is_empty() => ts.trim().to_string(),
        (_, Some(date), Some(time)) if !date.trim().is_empty() => {
            format!("{} {}", date.trim(), time.trim())
        }
        (_, Some(date), _) => date.trim().to_string(),
        _ => String::new(),
    };
    Event {
        name,
        sport: e.sport.unwrap_or_default(),
        league: e.league.unwrap_or_default(),
        start_time,
        status: e.status.unwrap_or_default(),
        score,
    }
}

/// Chronological order, then cap to `limit`. TheSportsDB returns a day's
/// fixtures unsorted and mixes `T` and space separators, so compare the
/// digits (`YYYYMMDDHHMM`), not the raw string; missing times go last.
fn sort_and_cap(mut events: Vec<Event>, limit: usize) -> Vec<Event> {
    events.sort_by_key(start_key);
    events.truncate(limit);
    events
}

fn start_key(event: &Event) -> u64 {
    let digits: String = event
        .start_time
        .chars()
        .filter(char::is_ascii_digit)
        .take(12)
        .collect();
    if digits.len() == 12 {
        digits.parse().unwrap_or(u64::MAX)
    } else {
        u64::MAX
    }
}

/// True for a calendar-shaped `YYYY-MM-DD` (what TheSportsDB's eventsday
/// expects). The month/day bounds keep a typo from being sent upstream.
fn is_iso_date(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let digits = |range: std::ops::Range<usize>| bytes[range].iter().all(u8::is_ascii_digit);
    if !(digits(0..4) && digits(5..7) && digits(8..10)) {
        return false;
    }
    let month: u32 = raw[5..7].parse().unwrap_or(0);
    let day: u32 = raw[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

/// Accept a JSON string, number or `null` for a field the docs type as a
/// string: one numeric score row must never fail the whole day's parse.
fn flex_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::{self, Visitor};
    struct Flex;
    impl Visitor<'_> for Flex {
        type Value = Option<String>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a string, number or null")
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
            Ok(Some(value.to_string()))
        }
        fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
            Ok(Some(value))
        }
        fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
            Ok(Some(value.to_string()))
        }
        fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
            Ok(Some(value.to_string()))
        }
        fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
            Ok(Some(value.to_string()))
        }
    }
    deserializer.deserialize_any(Flex)
}

/// TheSportsDB day schedule response (`events` is null on days with no games).
#[derive(Debug, Deserialize)]
struct SportsDbDay {
    #[serde(default)]
    events: Option<Vec<SportsDbEvent>>,
}

/// One TheSportsDB event row (many optional fields go null in live payloads).
#[derive(Debug, Deserialize)]
struct SportsDbEvent {
    #[serde(default, rename = "strEvent")]
    event: Option<String>,
    #[serde(default, rename = "strSport")]
    sport: Option<String>,
    #[serde(default, rename = "strLeague")]
    league: Option<String>,
    #[serde(default, rename = "strHomeTeam")]
    home_team: Option<String>,
    #[serde(default, rename = "strAwayTeam")]
    away_team: Option<String>,
    #[serde(default, rename = "strTimestamp")]
    timestamp: Option<String>,
    #[serde(default, rename = "dateEvent")]
    date_event: Option<String>,
    #[serde(default, rename = "strTime")]
    time: Option<String>,
    #[serde(default, rename = "strStatus")]
    status: Option<String>,
    #[serde(default, rename = "intHomeScore", deserialize_with = "flex_string")]
    home_score: Option<String>,
    #[serde(default, rename = "intAwayScore", deserialize_with = "flex_string")]
    away_score: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sportsdb_day_shape_parses_with_nulls() {
        // Live eventsday rows carry many null fields and unknown extra keys.
        let json = r#"{"events":[{"idEvent":"2649742","strTimestamp":"2026-12-23T01:30:00","strEvent":"Washington vs Arizona State","strSport":"American Football","strLeague":"NCAA Division 1","strHomeTeam":"Washington","strAwayTeam":"Arizona State","intHomeScore":null,"intAwayScore":null,"strStatus":null,"dateEvent":"2026-12-23","strTime":"01:30:00"}]}"#;
        let day: SportsDbDay = serde_json::from_str(json).unwrap();
        let events = day.events.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0].event.as_deref(),
            Some("Washington vs Arizona State")
        );
        assert!(events[0].home_score.is_none());
        assert_eq!(events[0].sport.as_deref(), Some("American Football"));
    }

    #[test]
    fn sportsdb_null_events_is_empty_not_error() {
        let day: SportsDbDay = serde_json::from_str(r#"{"events":null}"#).unwrap();
        assert!(day.events.unwrap_or_default().is_empty());
    }

    #[test]
    fn numeric_scores_parse_and_blank_names_fall_back_to_teams() {
        // Some rows send numbers where the docs type a string; a single row
        // must not fail the whole day. Blank/whitespace names use the teams,
        // and never produce a bare "vs".
        let json = r#"{"events":[
            {"strEvent":"A vs B","intHomeScore":34,"intAwayScore":"20"},
            {"strEvent":"  ","strHomeTeam":"Home","strAwayTeam":"Away"},
            {"strEvent":"","strHomeTeam":"Solo","strAwayTeam":null},
            {"strEvent":null,"strHomeTeam":"","strAwayTeam":""}
        ]}"#;
        let day: SportsDbDay = serde_json::from_str(json).unwrap();
        let rows: Vec<Event> = day.events.unwrap().into_iter().map(map_event).collect();
        assert_eq!(rows[0].score, "34 - 20");
        assert_eq!(rows[1].name, "Home vs Away");
        assert_eq!(rows[2].name, "Solo");
        assert_eq!(rows[3].name, "");
    }

    #[test]
    fn events_sort_by_kickoff_across_separators_and_cap() {
        let event = |name: &str, start: &str| Event {
            name: name.to_string(),
            sport: String::new(),
            league: String::new(),
            start_time: start.to_string(),
            status: String::new(),
            score: String::new(),
        };
        let events = vec![
            event("late", "2026-12-24T21:30:00"),
            event("no-time", ""),
            event("early", "2026-12-24T00:30:00"),
            // Space-separated fallback rows must sort by time, not by " " < "T".
            event("space-late", "2026-12-24 23:00:00"),
        ];
        let sorted = sort_and_cap(events.clone(), 20);
        let names: Vec<&str> = sorted.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["early", "late", "space-late", "no-time"]);
        assert_eq!(sort_and_cap(events, 2).len(), 2);
    }

    #[test]
    fn iso_date_guard() {
        assert!(is_iso_date("2026-12-23"));
        assert!(!is_iso_date("2026"));
        assert!(!is_iso_date("today"));
        assert!(!is_iso_date("2026-13-01"));
        assert!(!is_iso_date("2026-00-10"));
        assert!(!is_iso_date("2026-12-32"));
    }
}
