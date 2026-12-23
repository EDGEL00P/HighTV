//! Sports schedule via TheSportsDB (free key `123`, 30/min, v1 only).
//!
//! All calls are fat and rare: one lookup per event/team. Never per-frame.
//!
//! Uses the shared, Android-safe TLS client from `home::client()`.

use serde::Deserialize;

use crate::home;
use crate::home::JsonLimited as _;

/// One sporting event/match.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Event {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub sport: String,
    #[serde(default)]
    pub league: String,
    #[serde(default)]
    pub home: String,
    #[serde(default)]
    pub away: String,
    #[serde(default)]
    pub start_time: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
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
                    .map_err(|error| format!("sportsdb request failed: {error}"))?
                    .json_limited(home::MAX_JSON_BYTES)
                    .map_err(|error| format!("sportsdb parse failed: {error}"))?;
                Ok(response
                    .events
                    .unwrap_or_default()
                    .into_iter()
                    .take(limit)
                    .map(|e| {
                        let home = e.home_team.unwrap_or_default();
                        let away = e.away_team.unwrap_or_default();
                        let name = if e.event.is_empty() {
                            format!("{home} vs {away}")
                        } else {
                            e.event
                        };
                        let score = match (e.home_score, e.away_score) {
                            (Some(h), Some(a)) if !h.is_empty() && !a.is_empty() => {
                                format!("{h} - {a}")
                            }
                            _ => String::new(),
                        };
                        let start_time = match (e.timestamp, e.date_event, e.time) {
                            (Some(ts), _, _) if !ts.is_empty() => ts,
                            (_, Some(date), Some(time)) if !date.is_empty() => {
                                format!("{date} {time}")
                            }
                            (_, Some(date), _) => date,
                            _ => String::new(),
                        };
                        Event {
                            id: e.id.unwrap_or_default(),
                            name,
                            sport: e.sport.unwrap_or_default(),
                            league: e.league.unwrap_or_default(),
                            home,
                            away,
                            start_time,
                            status: e.status.unwrap_or_default(),
                            score,
                        }
                    })
                    .collect())
            }
        }
    }
}

#[cfg(test)]
impl Default for SportsProvider {
    fn default() -> Self {
        SportsProvider::SportsDb {
            base: crate::config::THESPORTSDB_BASE_URL.to_string(),
        }
    }
}

/// True for `YYYY-MM-DD` (what TheSportsDB's eventsday expects).
fn is_iso_date(raw: &str) -> bool {
    raw.len() == 10
        && raw.as_bytes()[4] == b'-'
        && raw.as_bytes()[7] == b'-'
        && raw
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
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
    #[serde(default, rename = "idEvent")]
    id: Option<String>,
    #[serde(default, rename = "strEvent")]
    event: String,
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
    #[serde(default, rename = "intHomeScore")]
    home_score: Option<String>,
    #[serde(default, rename = "intAwayScore")]
    away_score: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sportsdb_day_shape_parses_with_nulls() {
        // Live eventsday rows carry many null fields and a string id.
        let json = r#"{"events":[{"idEvent":"2649742","strTimestamp":"2026-12-23T01:30:00","strEvent":"Washington vs Arizona State","strSport":"American Football","strLeague":"NCAA Division 1","strHomeTeam":"Washington","strAwayTeam":"Arizona State","intHomeScore":null,"intAwayScore":null,"strStatus":null,"dateEvent":"2026-12-23","strTime":"01:30:00"}]}"#;
        let day: SportsDbDay = serde_json::from_str(json).unwrap();
        let events = day.events.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event, "Washington vs Arizona State");
        assert!(events[0].home_score.is_none());
        assert_eq!(events[0].sport.as_deref(), Some("American Football"));
    }

    #[test]
    fn sportsdb_null_events_is_empty_not_error() {
        let day: SportsDbDay = serde_json::from_str(r#"{"events":null}"#).unwrap();
        assert!(day.events.unwrap_or_default().is_empty());
    }

    #[test]
    fn iso_date_guard() {
        assert!(is_iso_date("2026-12-23"));
        assert!(!is_iso_date("2026"));
        assert!(!is_iso_date("today"));
    }

    #[test]
    fn default_provider_is_sportsdb() {
        let provider = SportsProvider::default();
        matches!(provider, SportsProvider::SportsDb { .. });
    }
}
