//! Weather via Open-Meteo (keyless, HTTPS, no signup).
//!
//! One call returns current conditions plus a 5-day daily forecast for a
//! latitude/longitude. The Weather screen pairs it with `locate::Locate`
//! (ipwho.is) to resolve the device's city from its public IP.
//!
//! All calls are fat and rare: on screen visit / retry only. Never per-frame.
//!
//! Uses the shared, Android-safe TLS client from `home::client()`.

use serde::Deserialize;

use crate::home;
use crate::home::JsonLimited as _;

/// Current conditions for the device's location.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Current {
    #[serde(default, rename = "temperature_2m")]
    pub temp_c: f64,
    #[serde(default, rename = "apparent_temperature")]
    pub feels_c: f64,
    #[serde(default, rename = "relative_humidity_2m")]
    pub humidity: i32,
    #[serde(default, rename = "weather_code")]
    pub code: i32,
    #[serde(default, rename = "wind_speed_10m")]
    pub wind_kmh: f64,
    #[serde(default)]
    pub is_day: i32,
}

/// Five-day daily forecast.
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
pub struct Daily {
    #[serde(default)]
    pub time: Vec<String>,
    #[serde(default, rename = "weather_code")]
    pub code: Vec<i32>,
    #[serde(default, rename = "temperature_2m_max")]
    pub max_c: Vec<f64>,
    #[serde(default, rename = "temperature_2m_min")]
    pub min_c: Vec<f64>,
}

/// One forecast response.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Forecast {
    #[serde(default)]
    pub timezone: String,
    #[serde(default)]
    pub current: Current,
    #[serde(default)]
    pub daily: Daily,
}

impl Default for Current {
    fn default() -> Self {
        Self {
            temp_c: 0.0,
            feels_c: 0.0,
            humidity: 0,
            code: 0,
            wind_kmh: 0.0,
            is_day: 1,
        }
    }
}

/// Human description for a WMO weather interpretation code.
pub fn describe(code: i32) -> &'static str {
    match code {
        0 => "Clear sky",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 => "Fog",
        48 => "Rime fog",
        51 => "Light drizzle",
        53 => "Drizzle",
        55 => "Dense drizzle",
        56 | 57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        66 | 67 => "Freezing rain",
        71 => "Light snow",
        73 => "Snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80 => "Rain showers",
        81 => "Rain showers",
        82 => "Violent showers",
        85 | 86 => "Snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm with hail",
        _ => "Unsettled",
    }
}

/// DockIcon glyph id for a WMO weather interpretation code. `is_day` is
/// Open-Meteo's 1/0 day flag; it only splits clear/partly into a sun or a
/// moon variant. The ids map to the `w-*` glyphs in dock-icon.slint.
pub fn glyph(code: i32, is_day: bool) -> &'static str {
    let night = !is_day;
    match code {
        0 | 1 => {
            if night {
                "w-clear-night"
            } else {
                "w-clear-day"
            }
        }
        2 => {
            if night {
                "w-part-night"
            } else {
                "w-part-day"
            }
        }
        3 => "w-cloudy",
        45 | 48 => "w-fog",
        51..=57 => "w-drizzle",
        61..=67 | 80..=82 => "w-rain",
        71..=77 | 85 | 86 => "w-snow",
        95..=99 => "w-storm",
        _ => {
            if night {
                "w-part-night"
            } else {
                "w-part-day"
            }
        }
    }
}

/// Regions whose everyday weather units are Fahrenheit and mph. Open-Meteo
/// always answers in metric; the display converts for these regions.
const IMPERIAL_REGIONS: [&str; 3] = ["US", "LR", "MM"];

/// Whether the region code (ISO-3166, `""` when unknown) expects US-style
/// weather units.
pub fn uses_imperial(region: &str) -> bool {
    IMPERIAL_REGIONS.contains(&region.trim().to_ascii_uppercase().as_str())
}

/// Celsius -> the region's temperature number.
pub fn temp_value(celsius: f64, imperial: bool) -> f64 {
    if imperial {
        celsius * 9.0 / 5.0 + 32.0
    } else {
        celsius
    }
}

/// km/h -> the region's wind-speed number.
pub fn wind_value(kmh: f64, imperial: bool) -> f64 {
    if imperial { kmh * 0.621_371 } else { kmh }
}

/// The Open-Meteo source.
pub struct Weather {
    base: String,
}

impl Weather {
    /// Build a weather client; an empty base uses Open-Meteo.
    pub fn new(base: &str) -> Self {
        let base = base.trim();
        Self {
            base: if base.is_empty() {
                crate::config::OPEN_METEO_BASE_URL.to_string()
            } else {
                base.to_string()
            },
        }
    }

    /// Current conditions + 5-day forecast for a coordinate.
    pub fn forecast(&self, latitude: f64, longitude: f64) -> Result<Forecast, String> {
        let client = home::client()?;
        let url = format!(
            "{}/v1/forecast?latitude={:.4}&longitude={:.4}\
             &current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,is_day\
             &daily=weather_code,temperature_2m_max,temperature_2m_min\
             &timezone=auto&forecast_days=5",
            self.base, latitude, longitude
        );
        let response: Forecast = client
            .get(&url)
            .send()
            .map_err(|error| format!("open-meteo request failed: {}", error.without_url()))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("open-meteo parse failed: {error}"))?;
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_forecast_shape_parses() {
        // Live response keys (trimmed): current uses *_2m names, daily is
        // parallel arrays aligned by index.
        let json = r#"{"latitude":27.47,"longitude":153.03,"timezone":"Australia/Brisbane","current":{"time":"2026-12-23T06:15","interval":900,"temperature_2m":23.8,"apparent_temperature":24.8,"relative_humidity_2m":83,"weather_code":1,"wind_speed_10m":22.8,"is_day":0},"daily":{"time":["2026-12-23","2026-12-24"],"weather_code":[51,80],"temperature_2m_max":[24.4,25.0],"temperature_2m_min":[23.2,23.1]}}"#;
        let f: Forecast = serde_json::from_str(json).unwrap();
        assert!((f.current.temp_c - 23.8).abs() < 0.001);
        assert!((f.current.wind_kmh - 22.8).abs() < 0.001);
        assert_eq!(f.current.humidity, 83);
        assert_eq!(f.current.code, 1);
        assert_eq!(f.current.is_day, 0);
        assert_eq!(f.daily.time.len(), 2);
        assert_eq!(f.daily.code[1], 80);
        assert_eq!(f.timezone, "Australia/Brisbane");
    }

    #[test]
    fn wmo_codes_map_to_copy() {
        assert_eq!(describe(0), "Clear sky");
        assert_eq!(describe(3), "Overcast");
        assert_eq!(describe(61), "Light rain");
        assert_eq!(describe(95), "Thunderstorm");
        assert_eq!(describe(999), "Unsettled");
    }

    #[test]
    fn wmo_codes_map_to_glyphs() {
        // Sun by day, moon by night; precipitation families share one glyph.
        assert_eq!(glyph(0, true), "w-clear-day");
        assert_eq!(glyph(0, false), "w-clear-night");
        assert_eq!(glyph(1, false), "w-clear-night");
        assert_eq!(glyph(2, true), "w-part-day");
        assert_eq!(glyph(2, false), "w-part-night");
        assert_eq!(glyph(3, true), "w-cloudy");
        assert_eq!(glyph(45, true), "w-fog");
        assert_eq!(glyph(48, true), "w-fog");
        assert_eq!(glyph(51, true), "w-drizzle");
        assert_eq!(glyph(57, false), "w-drizzle");
        assert_eq!(glyph(61, true), "w-rain");
        assert_eq!(glyph(67, true), "w-rain");
        assert_eq!(glyph(82, true), "w-rain");
        assert_eq!(glyph(73, false), "w-snow");
        assert_eq!(glyph(86, true), "w-snow");
        assert_eq!(glyph(95, true), "w-storm");
        assert_eq!(glyph(99, true), "w-storm");
        // Unknown codes fall back to partly cloudy, not to nothing.
        assert_eq!(glyph(999, true), "w-part-day");
        assert_eq!(glyph(999, false), "w-part-night");
    }

    #[test]
    fn default_base_is_open_meteo() {
        let w = Weather::new("");
        assert_eq!(w.base, crate::config::OPEN_METEO_BASE_URL);
    }

    #[test]
    fn region_picks_metric_or_us_units() {
        assert!(uses_imperial("US"));
        assert!(uses_imperial(" us "));
        assert!(uses_imperial("LR"));
        assert!(uses_imperial("MM"));
        assert!(!uses_imperial("AU"));
        assert!(!uses_imperial("GB"));
        assert!(!uses_imperial(""));
        // 20 °C is 68 °F; 10 km/h is 6 mph.
        assert!((temp_value(20.0, true) - 68.0).abs() < 0.001);
        assert_eq!(temp_value(20.0, false), 20.0);
        assert!((wind_value(10.0, true) - 6.21371).abs() < 0.001);
        assert_eq!(wind_value(10.0, false), 10.0);
    }
}
