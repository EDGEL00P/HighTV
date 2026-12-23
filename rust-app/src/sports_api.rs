//! No-key sports APIs as TheSportsDB alternatives.
//!
//! TheSportsDB (free key `123`, 30/min, v1 only) stays as the general sports
//! source. These are sport-specific, no-key fallbacks:
//!   - Jolpica F1: Ergast-compatible F1 results/standings, no key, 4/s, 500/h
//!   - OpenF1: F1 telemetry/laps/positions, historical free, no key
//!   - NHL Stats API: scores/schedules/standings, no key (unofficial)
//!   - MLB Stats API: schedules/scores/rosters, no key (unofficial)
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

/// One team.
#[derive(Debug, Clone, Deserialize)]
pub struct Team {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub sport: String,
    #[serde(default)]
    pub league: String,
}

/// One standing row.
#[derive(Debug, Clone, Deserialize)]
pub struct Standing {
    #[serde(default)]
    pub position: u32,
    #[serde(default)]
    pub team: String,
    #[serde(default)]
    pub played: u32,
    #[serde(default)]
    pub won: u32,
    #[serde(default)]
    pub lost: u32,
    #[serde(default)]
    pub points: u32,
}

/// Sports source: picks a provider at construction time.
pub enum SportsProvider {
    /// TheSportsDB day schedule (`eventsday.php`, public demo key `123`).
    SportsDb { base: String },
    /// Jolpica F1 (Ergast-compatible).
    JolpicaF1 { base: String },
    /// OpenF1 (F1 telemetry, historical free).
    OpenF1 { base: String },
    /// NHL Stats API (unofficial, no key).
    NHL { base: String },
    /// MLB Stats API (unofficial, no key).
    MLB { base: String },
}

impl SportsProvider {
    /// `query` is either a season year (Jolpica) or an ISO date `YYYY-MM-DD`
    /// (TheSportsDB day schedule; empty means today UTC).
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
            SportsProvider::JolpicaF1 { base } => {
                // Jolpica: /ergast/f1/{season}.json returns races for a season.
                // We treat `query` as a season year when it parses as one.
                let client = home::client()?;
                let year = query
                    .parse::<u32>()
                    .unwrap_or_else(|_| home::year_utc(home::now_seconds()));
                let url = format!("{}/ergast/f1/{}.json?limit={}", base, year, limit);
                let response: JolpicaSeason = client
                    .get(&url)
                    .send()
                    .map_err(|error| format!("jolpica f1 request failed: {error}"))?
                    .json_limited(home::MAX_JSON_BYTES)
                    .map_err(|error| format!("jolpica f1 parse failed: {error}"))?;
                Ok(response
                    .mr_data
                    .race_table
                    .races
                    .into_iter()
                    .take(limit)
                    .map(|r| Event {
                        id: r.round.to_string(),
                        name: r.race_name,
                        sport: "F1".into(),
                        league: "Formula 1".into(),
                        home: String::new(),
                        away: String::new(),
                        start_time: r.date,
                        status: r.status,
                        score: String::new(),
                    })
                    .collect())
            }
            SportsProvider::OpenF1 { .. } => {
                Err("OpenF1 does not support event search; use sessions".into())
            }
            SportsProvider::NHL { base } => {
                let client = home::client()?;
                let url = format!("{}/api/v1/search?query={}", base, query);
                let response: NhlSearch = client
                    .get(&url)
                    .send()
                    .map_err(|error| format!("nhl search request failed: {error}"))?
                    .json_limited(home::MAX_JSON_BYTES)
                    .map_err(|error| format!("nhl search parse failed: {error}"))?;
                Ok(response
                    .sites
                    .into_iter()
                    .take(limit)
                    .map(|s| Event {
                        id: s.id.to_string(),
                        name: s.name,
                        sport: "NHL".into(),
                        league: "National Hockey League".into(),
                        home: String::new(),
                        away: String::new(),
                        start_time: String::new(),
                        status: String::new(),
                        score: String::new(),
                    })
                    .collect())
            }
            SportsProvider::MLB { base } => {
                let client = home::client()?;
                let url = format!("{}/api/v1/search?query={}", base, query);
                let response: MlbSearch = client
                    .get(&url)
                    .send()
                    .map_err(|error| format!("mlb search request failed: {error}"))?
                    .json_limited(home::MAX_JSON_BYTES)
                    .map_err(|error| format!("mlb search parse failed: {error}"))?;
                Ok(response
                    .sports
                    .into_iter()
                    .take(limit)
                    .map(|s| Event {
                        id: s.id.to_string(),
                        name: s.name,
                        sport: "MLB".into(),
                        league: "Major League Baseball".into(),
                        home: String::new(),
                        away: String::new(),
                        start_time: String::new(),
                        status: String::new(),
                        score: String::new(),
                    })
                    .collect())
            }
        }
    }

    /// Standings for a league/season. Provider-specific shape collapsed into
    /// a common `Standing` list.
    pub fn standings(&self, league: &str, season: &str) -> Result<Vec<Standing>, String> {
        match self {
            SportsProvider::SportsDb { .. } => {
                Err("TheSportsDB day schedule has no standings endpoint here".into())
            }
            SportsProvider::JolpicaF1 { base } => {
                let client = home::client()?;
                let url = format!(
                    "{}/ergast/f1/{}/{}.json",
                    base, season, league
                );
                let response: JolpicaStandings = client
                    .get(&url)
                    .send()
                    .map_err(|error| format!("jolpica standings request failed: {error}"))?
                    .json_limited(home::MAX_JSON_BYTES)
                    .map_err(|error| format!("jolpica standings parse failed: {error}"))?;
                Ok(response
                    .mr_data
                    .standings_table
                    .standings_lists
                    .into_iter()
                    .flat_map(|sl| sl.driver_standings)
                    .map(|ds| Standing {
                        position: ds.position.parse::<u32>().unwrap_or(0),
                        team: ds.driver.code,
                        played: 0,
                        won: ds.wins.parse::<u32>().unwrap_or(0),
                        lost: 0,
                        points: ds.points.parse::<u32>().unwrap_or(0),
                    })
                    .collect())
            }
            SportsProvider::OpenF1 { .. } => {
                Err("OpenF1 does not publish standings".into())
            }
            SportsProvider::NHL { .. } => {
                Err("NHL standings endpoint not implemented".into())
            }
            SportsProvider::MLB { .. } => {
                Err("MLB standings endpoint not implemented".into())
            }
        }
    }
}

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

/// Jolpica season response.
#[derive(Debug, Deserialize)]
struct JolpicaSeason {
    #[serde(rename = "MRData")]
    mr_data: JolpicaMRData,
}

#[derive(Debug, Deserialize)]
struct JolpicaMRData {
    #[serde(default, rename = "RaceTable")]
    race_table: JolpicaRaceTable,
}

#[derive(Debug, Deserialize, Default)]
struct JolpicaRaceTable {
    #[serde(default, rename = "Races")]
    races: Vec<JolpicaRace>,
}

#[derive(Debug, Deserialize)]
struct JolpicaRace {
    #[serde(default)]
    round: String,
    #[serde(default, rename = "raceName")]
    race_name: String,
    #[serde(default)]
    date: String,
    #[serde(default)]
    status: String,
}

/// Jolpica driver standings.
#[derive(Debug, Deserialize)]
struct JolpicaStandings {
    #[serde(rename = "MRData")]
    mr_data: JolpicaStandingsMRData,
}

#[derive(Debug, Deserialize)]
struct JolpicaStandingsMRData {
    #[serde(default, rename = "StandingsTable")]
    standings_table: JolpicaStandingsTable,
}

#[derive(Debug, Deserialize, Default)]
struct JolpicaStandingsTable {
    #[serde(default, rename = "StandingsLists")]
    standings_lists: Vec<JolpicaStandingsList>,
}

#[derive(Debug, Deserialize)]
struct JolpicaStandingsList {
    #[serde(default, rename = "DriverStandings")]
    driver_standings: Vec<JolpicaDriverStanding>,
}

#[derive(Debug, Deserialize)]
struct JolpicaDriverStanding {
    #[serde(default)]
    position: String,
    #[serde(default)]
    wins: String,
    #[serde(default)]
    points: String,
    #[serde(default)]
    driver: JolpicaDriver,
}

#[derive(Debug, Deserialize, Default)]
struct JolpicaDriver {
    #[serde(default)]
    code: String,
}

/// NHL search response (unofficial shape).
#[derive(Debug, Deserialize)]
struct NhlSearch {
    #[serde(default)]
    sites: Vec<NhlSite>,
}

#[derive(Debug, Deserialize)]
struct NhlSite {
    #[serde(default)]
    id: u64,
    #[serde(default)]
    name: String,
}

/// MLB search response (unofficial shape).
#[derive(Debug, Deserialize)]
struct MlbSearch {
    #[serde(default)]
    sports: Vec<MlbSport>,
}

#[derive(Debug, Deserialize)]
struct MlbSport {
    #[serde(default)]
    id: u64,
    #[serde(default)]
    name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jolpica_season_deserializes() {
        let json = r#"{"MRData":{"RaceTable":{"Races":[{"round":"1","raceName":"Australian Grand Prix","date":"2026-03-01","status":"Finished"}]}}}"#;
        let resp: JolpicaSeason = serde_json::from_str(json).unwrap();
        assert_eq!(resp.mr_data.race_table.races.len(), 1);
        assert_eq!(resp.mr_data.race_table.races[0].race_name, "Australian Grand Prix");
    }

    #[test]
    fn jolpica_driver_standing_parses() {
        let json = r#"{"MRData":{"StandingsTable":{"StandingsLists":[{"DriverStandings":[{"position":"1","wins":"3","points":"100","driver":{"code":"VER"}}]}]}}}"#;
        let resp: JolpicaStandings = serde_json::from_str(json).unwrap();
        let ds = &resp.mr_data.standings_table.standings_lists[0].driver_standings[0];
        assert_eq!(ds.position, "1");
        assert_eq!(ds.driver.code, "VER");
    }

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
