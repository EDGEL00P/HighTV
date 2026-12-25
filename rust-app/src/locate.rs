//! Geo / auto-locate via ipwho.is.
//!
//! Replaces ip-api (HTTP-only, HTTPS returns 403, mixed-content blocked on
//! Android). ipwho.is is HTTPS + CORS, no key, 1,000 requests/day, returns
//! country/city/lat/lon/timezone from the connecting IP. All calls are fat
//! and rare: once at startup to set the local clock, never per-frame.
//!
//! Uses the shared, Android-safe TLS client from `home::client()`.

use serde::{Deserialize, Deserializer};

use crate::home;
use crate::home::JsonLimited as _;

/// The IP's timezone from ipwho.is: a nested object in current responses
/// (`{"id":"Australia/Brisbane","offset":36000}`), a bare name in older ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct Timezone {
    #[serde(default)]
    pub id: String,
    /// Seconds east of UTC (the nested object's `offset`).
    #[serde(default)]
    pub offset: Option<i64>,
}

fn timezone_from_any<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Timezone, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_json::Value::String(id) => Timezone { id, offset: None },
        serde_json::Value::Object(map) => Timezone {
            id: map
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            offset: map.get("offset").and_then(|v| v.as_i64()),
        },
        _ => Timezone::default(),
    })
}

/// The resolved location of the device's public IP.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Location {
    pub success: bool,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub country_code: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub latitude: f64,
    #[serde(default)]
    pub longitude: f64,
    #[serde(default, deserialize_with = "timezone_from_any")]
    pub timezone: Timezone,
    #[serde(default)]
    pub message: String,
}

/// The ipwho.is source: no credentials, HTTPS base URL.
pub struct Locate {
    base: String,
}

impl Locate {
    /// Build a locate client; an empty base uses ipwho.is.
    pub fn new(base: &str) -> Self {
        let base = base.trim();
        Self {
            base: if base.is_empty() {
                crate::config::IPWHO_BASE_URL.to_string()
            } else {
                base.to_string()
            },
        }
    }

    /// Resolve the location of the current public IP (no path suffix).
    pub fn current(&self) -> Result<Location, String> {
        let client = home::client()?;
        let url = format!("{}/", self.base);
        let response: Location = client
            .get(&url)
            .send()
            .map_err(|error| format!("ipwho.is request failed: {}", error.without_url()))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("ipwho.is parse failed: {error}"))?;
        if !response.success {
            return Err(format!("ipwho.is lookup failed: {}", response.message));
        }
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_defaults_deserialize_gracefully() {
        let json = r#"{"success":true,"ip":"1.2.3.4","country":"United States","country_code":"US","region":"California","city":"Mountain View","latitude":37.4,"longitude":-122.1,"timezone":"America/Los_Angeles","offset":-28800}"#;
        let loc: Location = serde_json::from_str(json).unwrap();
        assert!(loc.success);
        assert_eq!(loc.country, "United States");
        assert_eq!(loc.city, "Mountain View");
        assert!((loc.latitude - 37.4).abs() < 0.001);
        assert_eq!(loc.timezone.id, "America/Los_Angeles");
        assert_eq!(loc.timezone.offset, None);
    }

    #[test]
    fn live_response_with_nested_timezone_and_connection_parses() {
        // Live ipwho.is wraps timezone in an object and adds flag/connection
        // maps; unknown fields are ignored and the city/coords still land.
        let json = r#"{"ip":"203.0.113.10","success":true,"type":"IPv4","continent":"Oceania","country":"Australia","country_code":"AU","region":"Queensland","region_code":"QLD","city":"Brisbane","latitude":-27.47,"longitude":153.03,"is_eu":false,"postal":"4000","calling_code":"61","capital":"Canberra","borders":"","flag":{"img":"x","emoji":"\ud83c\udde6\ud83c\uddfa","emoji_unicode":"U+1F1E6 U+1F1FA"},"connection":{"asn":1221,"org":"Telstra","isp":"Telstra","domain":"telstra.net"},"timezone":{"id":"Australia/Brisbane","abbr":"AEST","is_dst":false,"offset":36000,"utc":"+10:00"}}"#;
        let loc: Location = serde_json::from_str(json).unwrap();
        assert!(loc.success);
        assert_eq!(loc.city, "Brisbane");
        assert_eq!(loc.region, "Queensland");
        assert_eq!(loc.country, "Australia");
        assert!((loc.latitude + 27.47).abs() < 0.001);
        assert!((loc.longitude - 153.03).abs() < 0.001);
        assert!(loc.message.is_empty());
        assert_eq!(loc.timezone.id, "Australia/Brisbane");
        assert_eq!(loc.timezone.offset, Some(36000));
    }

    #[test]
    fn failed_response_is_rejected() {
        let json = r#"{"success":false,"message":"Invalid IP address"}"#;
        let loc: Location = serde_json::from_str(json).unwrap();
        assert!(!loc.success);
        assert_eq!(loc.message, "Invalid IP address");
    }
}
