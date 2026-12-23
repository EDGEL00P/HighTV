//! Debrid source via torbox (TorBox / Real-Debrid thin REST).
//!
//! torbox resolves magnet links through a debrid service, returning direct
//! stream URLs. All calls are fat and rare: add a magnet, poll for readiness,
//! then resolve a stream. Never per-frame.
//!
//! Uses the shared, Android-safe TLS client from `home::client()`.

use serde::{Deserialize, Serialize};

use crate::home;
use crate::home::JsonLimited as _;

/// A debrid-resolved stream: a direct URL the player can open.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebridStream {
    pub url: String,
    pub filename: String,
    pub size_bytes: u64,
}

/// A torrent registered with the debrid service.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebridTorrent {
    pub id: String,
    pub status: String, // "magnet_conversion", "downloading", "ready", "error"
    pub filename: String,
}

/// The debrid source: an API key and base URL. The HTTP client is the shared
/// one from `home::client()`.
pub struct Debrid {
    api_key: String,
    base: String,
}

impl Debrid {
    /// Build a debrid client with the compiled default endpoint.
    pub fn new(api_key: &str) -> Self {
        Self::with_base(api_key, crate::config::DEBRID_BASE_URL)
    }

    /// Build a debrid client with an explicit service base URL.
    pub fn with_base(api_key: &str, base: &str) -> Self {
        Self {
            api_key: api_key.to_string(),
            base: base.to_string(),
        }
    }

    /// Add a magnet link to the debrid service. Returns the torrent id once
    /// accepted.
    pub fn add_magnet(&self, magnet: &str) -> Result<DebridTorrent, String> {
        let client = home::client()?;
        let url = format!("{}/api/torrent/addMagnet", self.base);
        let response: DebridAddResponse = client
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(&serde_json::json!({ "magnet": magnet }))
            .send()
            .map_err(|error| format!("debrid add magnet request failed: {error}"))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("debrid add magnet parse failed: {error}"))?;
        Ok(DebridTorrent {
            id: response.id,
            status: response.status,
            filename: response.filename,
        })
    }

    /// Poll the debrid service for a torrent's status.
    pub fn torrent_status(&self, id: &str) -> Result<DebridTorrent, String> {
        let client = home::client()?;
        let url = format!("{}/api/torrent/{}/info", self.base, id);
        let response: DebridTorrentResponse = client
            .get(&url)
            .bearer_auth(&self.api_key)
            .send()
            .map_err(|error| format!("debrid torrent info request failed: {error}"))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("debrid torrent info parse failed: {error}"))?;
        Ok(DebridTorrent {
            id: response.id,
            status: response.status,
            filename: response.filename,
        })
    }

    /// Resolve a ready torrent to direct stream URLs.
    pub fn resolve_streams(&self, id: &str) -> Result<Vec<DebridStream>, String> {
        let client = home::client()?;
        let url = format!("{}/api/torrent/{}/streams", self.base, id);
        let response: DebridStreamsResponse = client
            .get(&url)
            .bearer_auth(&self.api_key)
            .send()
            .map_err(|error| format!("debrid streams request failed: {error}"))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("debrid streams parse failed: {error}"))?;
        Ok(response
            .streams
            .into_iter()
            .map(|s| DebridStream {
                url: s.url,
                filename: s.filename,
                size_bytes: s.size,
            })
            .collect())
    }

    /// Convenience: add a magnet, then resolve streams once the torrent is
    /// ready. Polls up to `max_polls` times with `delay_ms` between polls.
    pub fn add_and_resolve(
        &self,
        magnet: &str,
        max_polls: u32,
        delay_ms: u64,
    ) -> Result<Vec<DebridStream>, String> {
        let torrent = self.add_magnet(magnet)?;
        for _ in 0..max_polls {
            let status = self.torrent_status(&torrent.id)?;
            if status.status == "ready" || status.status == "downloaded" {
                return self.resolve_streams(&torrent.id);
            }
            if status.status == "error" {
                return Err(format!("debrid torrent {id} errored", id = torrent.id));
            }
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        }
        Err(format!(
            "debrid torrent {} not ready after {} polls",
            torrent.id, max_polls
        ))
    }
}

#[derive(Debug, Deserialize)]
struct DebridAddResponse {
    id: String,
    status: String,
    filename: String,
}

#[derive(Debug, Deserialize)]
struct DebridTorrentResponse {
    id: String,
    status: String,
    filename: String,
}

#[derive(Debug, Deserialize)]
struct DebridStreamsResponse {
    streams: Vec<DebridStreamEntry>,
}

#[derive(Debug, Deserialize)]
struct DebridStreamEntry {
    url: String,
    filename: String,
    #[serde(default)]
    size: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_defaults() {
        let stream = DebridStream {
            url: "https://debrid.example/stream.m3u8".into(),
            filename: "movie.mkv".into(),
            size_bytes: 1_234_567,
        };
        assert_eq!(stream.filename, "movie.mkv");
        assert_eq!(stream.size_bytes, 1_234_567);
    }
}
