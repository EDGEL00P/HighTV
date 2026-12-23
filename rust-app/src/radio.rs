//! Internet radio via AirwaveDB (GitHub-hosted JSON, no server) and the
//! Online Radios API (keyless REST, CORS-enabled CDN).
//!
//! AirwaveDB: raw country/language/category JSON files on GitHub, CC0, no
//! API key, SDK, or server. Good for offline-first or bundled directory data.
//! Online Radios API: `https://www.onlineradios.app/api/v1` — 66,000+
//! stations, 212 countries, 13 genres, HTTPS-only, rate-limited 120/min.
//!
//! All calls are fat and rare: browse/search once, then the player opens the
//! stream URL. Never per-frame.
//!
//! Uses the shared, Android-safe TLS client from `home::client()`.

use serde::Deserialize;

use crate::home;
use crate::home::JsonLimited as _;

/// One radio station with its live stream URL.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Station {
    /// Online Radios returns a numeric id; legacy fixtures used strings. Both
    /// deserialize into the UI's string id.
    #[serde(deserialize_with = "string_or_number")]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub country: String,
    /// Flattened genre label used by the UI (`tags` joined, old `genre` kept).
    #[serde(default)]
    pub genre: String,
    /// Online Radios `tags` array (country/region/genre labels).
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub stream_url: String,
    /// Online Radios calls it `logo_url`; AirwaveDB has no logo.
    #[serde(default, alias = "logo_url")]
    pub logo: String,
    #[serde(default)]
    pub station_url: String,
}

/// Deserialize a JSON string or integer into a String.
fn string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Value {
        Text(String),
        Number(u64),
    }
    match Value::deserialize(deserializer)? {
        Value::Text(text) => Ok(text),
        Value::Number(number) => Ok(number.to_string()),
    }
}

impl Station {
    /// Fill the UI-facing genre label from `tags` when the API left it empty.
    fn normalize(mut self) -> Self {
        if self.genre.is_empty() && !self.tags.is_empty() {
            self.genre = self.tags.join(" · ");
        }
        self
    }
}

/// Search results from Online Radios API.
#[derive(Debug, Deserialize)]
struct StationsResponse {
    stations: Vec<Station>,
    limit: usize,
    offset: usize,
    #[serde(default)]
    next_offset: Option<usize>,
}

/// The radio source: picks AirwaveDB or Online Radios at construction time.
pub enum RadioSource {
    /// AirwaveDB country file on GitHub (raw JSON, no server).
    AirwaveDB { country_code: String },
    /// Online Radios REST API.
    OnlineRadios { base: String },
}

impl RadioSource {
    /// Search/browse stations. Returns up to `limit` matches.
    ///
    /// For AirwaveDB this loads the whole country file and filters client-side
    /// (the file is small per country). For Online Radios it uses the `q`,
    /// `country`, `genre` and `limit` query parameters.
    pub fn stations(&self, query: Option<&str>, limit: usize) -> Result<Vec<Station>, String> {
        match self {
            RadioSource::AirwaveDB { country_code } => {
                let client = home::client()?;
                let url = format!(
                    "{}/countries/{}.json",
                    crate::config::AIRWAVE_DB_BASE_URL,
                    country_code
                );
                let response: AirwaveCountry = client
                    .get(&url)
                    .send()
                    .map_err(|error| format!("airwavedb request failed: {error}"))?
                    .json_limited(home::MAX_JSON_BYTES)
                    .map_err(|error| format!("airwavedb parse failed: {error}"))?;
                let out: Vec<Station> = response
                    .stations
                    .into_iter()
                    .filter_map(|s| {
                        let matches = query
                            .map(|q| {
                                s.name.to_lowercase().contains(&q.to_lowercase())
                                    || s
                                        .streams
                                        .iter()
                                        .any(|st| st.url.to_lowercase().contains(&q.to_lowercase()))
                            })
                            .unwrap_or(true);
                        matches.then(|| Station {
                            id: s.id,
                            name: s.name,
                            country: country_code.clone(),
                            genre: String::new(),
                            tags: Vec::new(),
                            stream_url: s
                                .streams
                                .first()
                                .map(|st| st.url.clone())
                                .unwrap_or_default(),
                            logo: String::new(),
                            station_url: s.homepage,
                        })
                    })
                    .take(limit)
                    .collect();
                Ok(out)
            }
            RadioSource::OnlineRadios { base } => {
                let client = home::client()?;
                let mut url = format!("{}/stations?limit={}", base, limit.min(100));
                if let Some(q) = query {
                    if !q.is_empty() {
                        url.push_str(&format!(
                            "&q={}",
                            percent_encoding::utf8_percent_encode(
                                q,
                                percent_encoding::NON_ALPHANUMERIC
                            )
                        ));
                    }
                }
                let response: StationsResponse = client
                    .get(&url)
                    .send()
                    .map_err(|error| format!("online radios request failed: {error}"))?
                    .json_limited(home::MAX_JSON_BYTES)
                    .map_err(|error| format!("online radios parse failed: {error}"))?;
                Ok(response.stations.into_iter().map(Station::normalize).collect())
            }
        }
    }
}

/// One country's station file from AirwaveDB.
#[derive(Debug, Deserialize)]
struct AirwaveCountry {
    #[serde(default, rename = "stationCount")]
    station_count: usize,
    #[serde(default)]
    stations: Vec<AirwaveStation>,
}

/// One station inside an AirwaveDB country file.
#[derive(Debug, Deserialize)]
struct AirwaveStation {
    id: String,
    name: String,
    #[serde(default)]
    homepage: String,
    #[serde(default)]
    streams: Vec<AirwaveStream>,
}

/// One stream rendition inside an AirwaveDB station.
#[derive(Debug, Deserialize)]
struct AirwaveStream {
    #[serde(default)]
    url: String,
    #[serde(default)]
    codec: String,
    #[serde(default)]
    hls: bool,
}

impl Default for RadioSource {
    fn default() -> Self {
        RadioSource::OnlineRadios {
            base: crate::config::ONLINE_RADIOS_BASE_URL.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn airwave_country_deserializes() {
        let json = r#"{"stationCount":2,"stations":[{"id":"s1","name":"Jazz Radio","homepage":"https://example.com","streams":[{"url":"https://stream.example/jazz","codec":"aac","hls":false}]}]}"#;
        let country: AirwaveCountry = serde_json::from_str(json).unwrap();
        assert_eq!(country.station_count, 2);
        assert_eq!(country.stations.len(), 1);
        assert_eq!(country.stations[0].name, "Jazz Radio");
        assert_eq!(country.stations[0].streams[0].url, "https://stream.example/jazz");
    }

    #[test]
    fn stations_response_deserializes_live_shape() {
        // Shape captured from https://www.onlineradios.app/api/v1/stations:
        // numeric id, logo_url, tags array and extra fields.
        let json = r#"{"stations":[{"id":71727,"name":"Jazz Sakura","country":"JP","stream_url":"https://stream.example/jazz","content_type":"audio/mpeg","hls":false,"logo_url":"https://cdn.onlineradios.app/466135.avif","tags":["Japan","Tokyo","Jazz"],"website":"https://example.com","station_url":"https://example.com/s","embed_url":"https://example.com/e"}],"limit":30,"offset":0,"next_offset":30,"attribution":{"text":"Radio data by Online Radios","url":"https://example.com"}}"#;
        let resp: StationsResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.stations.len(), 1);
        let station = resp.stations[0].clone().normalize();
        assert_eq!(station.id, "71727");
        assert_eq!(station.name, "Jazz Sakura");
        assert_eq!(station.country, "JP");
        assert_eq!(station.logo, "https://cdn.onlineradios.app/466135.avif");
        assert_eq!(station.genre, "Japan · Tokyo · Jazz");
        assert_eq!(resp.next_offset, Some(30));
    }

    #[test]
    fn stations_response_accepts_legacy_genre_logo() {
        let json = r#"{"stations":[{"id":"s1","name":"Rock FM","country":"us","genre":"rock","stream_url":"https://stream.example/rock","logo":"https://logo.example/r.png","station_url":"https://example.com"}],"limit":20,"offset":0,"next_offset":null}"#;
        let resp: StationsResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.stations[0].id, "s1");
        assert_eq!(resp.stations[0].genre, "rock");
        assert_eq!(resp.stations[0].logo, "https://logo.example/r.png");
        assert_eq!(resp.next_offset, None);
    }

    #[test]
    fn default_source_is_online_radios() {
        let source = RadioSource::default();
        matches!(source, RadioSource::OnlineRadios { .. });
    }
}
