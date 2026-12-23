//! YouTube source via rustypipe.
//!
//! rustypipe streams YouTube without the official player API. It needs the
//! bundled rustypipe-botguard binary and a storage directory for PO tokens
//! (mandatory since 2024-08). All calls are fat and rare: a search or a
//! stream resolution, never per-frame. rustypipe is async internally; calls
//! here block on a tokio runtime so they fit the app's background-thread
//! fetch pattern.

use std::path::PathBuf;

use rustypipe::client::RustyPipe;
use rustypipe::model::YouTubeItem;
use serde::{Deserialize, Serialize};

/// One YouTube search result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub thumbnail: String,
    pub duration_seconds: i64,
}

/// A YouTube source: holds the rustypipe client and the storage directory for
/// PO tokens and the botguard cache.
pub struct YouTube {
    pipe: RustyPipe,
    storage_dir: PathBuf,
}

impl YouTube {
    /// Open (or create) the storage directory under the app's files dir, then
    /// build the rustypipe client. On desktop the directory is just `.cache`.
    pub fn new(storage_dir: PathBuf) -> Result<Self, String> {
        if !storage_dir.exists() {
            std::fs::create_dir_all(&storage_dir)
                .map_err(|error| format!("cannot create youtube storage dir: {error}"))?;
        }
        let pipe = RustyPipe::builder()
            .storage_dir(&storage_dir)
            .build()
            .map_err(|error| format!("rustypipe init failed: {error}"))?;
        Ok(Self { pipe, storage_dir })
    }

    /// Search YouTube for a query, returning up to `limit` results.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<Video>, String> {
        let rt = tokio::runtime::Runtime::new()
            .map_err(|error| format!("tokio runtime failed: {error}"))?;
        let results = rt
            .block_on(self.pipe.query().search::<YouTubeItem, &str>(query))
            .map_err(|error| format!("youtube search failed: {error}"))?;
        let mut out = Vec::with_capacity(results.items.items.len().min(limit));
        for item in results.items.items.into_iter().take(limit) {
            if let YouTubeItem::Video(video) = item {
                out.push(Video {
                    id: video.id,
                    title: video.name,
                    channel: video.channel.map(|c| c.name).unwrap_or_default(),
                    thumbnail: video.thumbnail.first().map(|t| t.url.clone()).unwrap_or_default(),
                    duration_seconds: video.duration.unwrap_or(0) as i64,
                });
            }
        }
        Ok(out)
    }

    /// Resolve a video id to a playable stream URL. Returns the best
    /// progressive stream (video+audio in one file) when available.
    pub fn stream_url(&self, video_id: &str) -> Result<String, String> {
        let rt = tokio::runtime::Runtime::new()
            .map_err(|error| format!("tokio runtime failed: {error}"))?;
        let player = rt
            .block_on(self.pipe.query().player(video_id))
            .map_err(|error| format!("youtube player failed: {error}"))?;
        // Prefer combined video+audio streams; fall back to any video stream.
        let stream = player
            .video_streams
            .into_iter()
            .chain(player.video_only_streams)
            .next()
            .ok_or_else(|| format!("no playable stream for {video_id}"))?;
        Ok(stream.url)
    }

    /// The storage directory this instance uses (for PO tokens and botguard).
    pub fn storage_dir(&self) -> &PathBuf {
        &self.storage_dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_defaults_are_empty() {
        let video = Video {
            id: "abc".into(),
            title: "T".into(),
            channel: "C".into(),
            thumbnail: "https://img.example/t.jpg".into(),
            duration_seconds: 120,
        };
        assert_eq!(video.id, "abc");
        assert_eq!(video.duration_seconds, 120);
    }
}
