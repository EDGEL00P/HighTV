//! Podcasts via Apple's iTunes Search/Lookup API.
//!
//! ## Ad-free guarantee
//!
//! Every step of the podcast path is ad-free:
//!
//! - **iTunes Search/Lookup is metadata-only.** It returns show and episode
//!   records (title, publisher, artwork, feed URL, episode `previewUrl`).
//!   Apple does not inject ads, sponsored placements, or tracking into the
//!   JSON response, and no ad SDK or ad network is consulted.
//!
//! - **Episode audio is played directly.** The `previewUrl` iTunes returns
//!   is a direct link to the episode audio file hosted by the podcast
//!   publisher. `open_player_stream` hands that URL to the player
//!   (libmpv or the alhazen spike) with no redirect through an ad server,
//!   no ad insertion, and no mid-roll/pre-roll stitching. The player
//!   decodes the stream bytes as-is.
//!
//! - **No ad identifiers.** The app never reads the advertising ID, never
//!   sends an ad request, and never logs listening behavior to an ad
//!   network.
//!
//! Keyless and stable: `search?term=...&entity=podcast` returns shows
//! (collectionId, publisher, genre, artwork, feed); `lookup?id=...&
//! entity=podcastEpisode` returns the show's episodes with a playable
//! `previewUrl` (the full episode audio, live-verified ~39 min episodes).
//!
//! Podcast Index was the original source but its API requires signed
//! credentials (live: 401 without Authorization), so iTunes replaced it.
//!
//! All calls are fat and rare: search once, then fetch the episode list.
//! Never per-frame.
//!
//! Uses the shared, Android-safe TLS client from `home::client()`.

use serde::Deserialize;

use crate::home;
use crate::home::JsonLimited as _;

/// One podcast show from iTunes Search.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Podcast {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub episodes: u32,
    #[serde(default)]
    pub feed_url: String,
    #[serde(default)]
    pub image: String,
}

/// One episode from iTunes Lookup (`entity=podcastEpisode`).
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Episode {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    /// Release date as YYYY-MM-DD (from the ISO timestamp).
    #[serde(default)]
    pub released: String,
    pub duration_ms: u64,
    /// Full episode audio URL (iTunes' `previewUrl` on podcast episodes).
    #[serde(default)]
    pub audio_url: String,
    #[serde(default)]
    pub description: String,
}

/// Raw iTunes search response (podcasts).
#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    results: Vec<ItunesItem>,
}

/// Raw iTunes lookup response (podcast + episodes).
#[derive(Debug, Deserialize)]
struct LookupResponse {
    #[serde(default)]
    results: Vec<ItunesItem>,
}

/// One iTunes result row; search and lookup share the item shape.
#[derive(Debug, Deserialize)]
struct ItunesItem {
    #[serde(default, rename = "wrapperType")]
    wrapper_type: String,
    #[serde(default, rename = "collectionId")]
    collection_id: u64,
    #[serde(default, rename = "trackId")]
    track_id: u64,
    #[serde(default, rename = "collectionName")]
    collection_name: String,
    #[serde(default, rename = "trackName")]
    track_name: String,
    #[serde(default, rename = "artistName")]
    artist_name: String,
    #[serde(default, rename = "primaryGenreName")]
    genre: String,
    #[serde(default, rename = "trackCount")]
    track_count: u32,
    #[serde(default, rename = "feedUrl")]
    feed_url: String,
    #[serde(default, rename = "artworkUrl600")]
    artwork: String,
    #[serde(default, rename = "artworkUrl100")]
    artwork_small: String,
    #[serde(default, rename = "releaseDate")]
    release_date: String,
    #[serde(default, rename = "trackTimeMillis")]
    track_time_ms: u64,
    #[serde(default, rename = "previewUrl")]
    preview_url: String,
    #[serde(default)]
    description: String,
    #[serde(default, rename = "shortDescription")]
    short_description: String,
}

impl ItunesItem {
    fn podcast(self) -> Option<Podcast> {
        let id = if self.collection_id != 0 {
            self.collection_id
        } else {
            self.track_id
        };
        if id == 0 {
            return None;
        }
        let title = if self.collection_name.is_empty() {
            self.track_name
        } else {
            self.collection_name
        };
        if title.is_empty() {
            return None;
        }
        Some(Podcast {
            id,
            title,
            publisher: self.artist_name,
            genre: self.genre,
            episodes: self.track_count,
            feed_url: self.feed_url,
            image: if self.artwork.is_empty() {
                self.artwork_small
            } else {
                self.artwork
            },
        })
    }

    fn episode(self) -> Option<Episode> {
        if self.wrapper_type != "podcastEpisode" {
            return None;
        }
        let id = if self.track_id != 0 {
            self.track_id
        } else {
            self.collection_id
        };
        if id == 0 || self.track_name.is_empty() || self.preview_url.is_empty() {
            return None;
        }
        let released = self
            .release_date
            .get(..10)
            .filter(|s| s.chars().all(|c| c.is_ascii_digit() || c == '-'))
            .unwrap_or("")
            .to_string();
        Some(Episode {
            id,
            title: self.track_name,
            released,
            duration_ms: self.track_time_ms,
            audio_url: self.preview_url,
            description: if self.description.is_empty() {
                self.short_description
            } else {
                self.description
            },
        })
    }
}

/// The podcast source: keyless iTunes Search/Lookup.
pub struct Podcasts {
    base: String,
}

impl Podcasts {
    /// Build a podcast client; an empty base uses iTunes.
    pub fn new(base: &str) -> Self {
        let base = base.trim();
        Self {
            base: if base.is_empty() {
                crate::config::ITUNES_BASE_URL.to_string()
            } else {
                base.to_string()
            },
        }
    }

    /// Search for podcasts by term. Returns up to `limit` shows.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Podcast>, String> {
        let client = home::client()?;
        let url = format!(
            "{}/search?term={}&entity=podcast&limit={}",
            self.base,
            crate::home::encode_query(query),
            limit
        );
        let response: SearchResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("podcast search request failed: {}", error.without_url()))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("podcast search parse failed: {error}"))?;
        Ok(response
            .results
            .into_iter()
            .take(limit)
            .filter_map(ItunesItem::podcast)
            .collect())
    }

    /// List one show's episodes (playable audio). Returns up to `limit`.
    pub fn episodes(&self, collection_id: u64, limit: usize) -> Result<Vec<Episode>, String> {
        let client = home::client()?;
        let url = format!(
            "{}/lookup?id={}&entity=podcastEpisode&limit={}",
            self.base, collection_id, limit
        );
        let response: LookupResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("podcast episodes request failed: {}", error.without_url()))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("podcast episodes parse failed: {error}"))?;
        Ok(response
            .results
            .into_iter()
            .take(limit + 1)
            .filter_map(ItunesItem::episode)
            .take(limit)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn itunes_search_shape_maps_podcast() {
        // Live iTunes /search?entity=podcast result shape (trimmed).
        let json = r#"{"resultCount":1,"results":[{"wrapperType":"track","kind":"podcast","collectionId":1611767434,"trackId":1611767434,"artistName":"Bloomberg","collectionName":"Bloomberg Tech","feedUrl":"https://feed.example/rss","trackCount":42,"primaryGenreName":"Tech News","artworkUrl100":"https://img.example/s.jpg","artworkUrl600":"https://img.example/l.jpg"}]}"#;
        let resp: SearchResponse = serde_json::from_str(json).unwrap();
        let podcast = resp.results.into_iter().next().unwrap().podcast().unwrap();
        assert_eq!(podcast.id, 1611767434);
        assert_eq!(podcast.title, "Bloomberg Tech");
        assert_eq!(podcast.publisher, "Bloomberg");
        assert_eq!(podcast.genre, "Tech News");
        assert_eq!(podcast.episodes, 42);
        assert_eq!(podcast.image, "https://img.example/l.jpg");
    }

    #[test]
    fn itunes_lookup_filters_to_episodes_and_maps_audio() {
        // Live /lookup?id=...&entity=podcastEpisode starts with the show row.
        let json = r#"{"resultCount":2,"results":[{"wrapperType":"track","collectionId":1611767434,"collectionName":"Bloomberg Tech","trackName":"Bloomberg Tech"},{"wrapperType":"podcastEpisode","trackId":1000598234,"collectionId":1611767434,"trackName":"Weekend Listen","releaseDate":"2026-12-21T08:00:00Z","trackTimeMillis":2377000,"previewUrl":"https://audio.example/ep.mp3","description":"Episode notes"}]}"#;
        let resp: LookupResponse = serde_json::from_str(json).unwrap();
        let episodes: Vec<Episode> = resp
            .results
            .into_iter()
            .filter_map(ItunesItem::episode)
            .collect();
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].title, "Weekend Listen");
        assert_eq!(episodes[0].released, "2026-12-21");
        assert_eq!(episodes[0].duration_ms, 2377000);
        assert_eq!(episodes[0].audio_url, "https://audio.example/ep.mp3");
    }

    #[test]
    fn default_base_is_itunes() {
        let p = Podcasts::new("");
        assert_eq!(p.base, crate::config::ITUNES_BASE_URL);
    }
}
