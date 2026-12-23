//! Playlists kept resident in the engine, so search filters them without
//! re-crossing the bridge per keystroke.
//!
//! `nativeParsePlaylist` indexes every playlist it parses and returns the
//! handle with the JSON payload. The Android side keeps the full channel
//! list for display and sends only the query back to
//! `nativeFilterChannels`, which answers with matching indices.

use std::sync::Mutex;

use crate::m3u;

/// The fields a search touches, lower-cased once at insert time.
struct SearchEntry {
    name: String,
    group: String,
    tvg_name: String,
    country: String,
    language: String,
}

static REGISTRY: Mutex<Vec<Option<Vec<SearchEntry>>>> = Mutex::new(Vec::new());

/// Index a parsed playlist for filtering and return its handle. Handles are
/// never reused, so a stale one from the Android side is always detectable.
pub fn index(playlist: &m3u::Playlist) -> u64 {
    let entries = playlist
        .channels
        .iter()
        .map(|channel| SearchEntry {
            name: channel.name.to_lowercase(),
            group: channel.group.to_lowercase(),
            tvg_name: channel.tvg_name.to_lowercase(),
            country: channel.country.to_lowercase(),
            language: channel.language.to_lowercase(),
        })
        .collect();
    // Nothing between lock and unlock can panic: filtering never indexes
    // beyond the range it just measured.
    let mut registry = REGISTRY.lock().unwrap();
    registry.push(Some(entries));
    (registry.len() - 1) as u64
}

/// Drop the playlist behind a handle. Unknown or already-dropped handles are
/// ignored: the Android side releases its cache entries blindly.
pub fn remove(handle: u64) {
    if let Ok(mut registry) = REGISTRY.lock() {
        if let Some(slot) = registry.get_mut(handle as usize) {
            *slot = None;
        }
    }
}

/// Indices of the channels where every word of the query appears in the name,
/// group, tvg-name, country or language. An empty query matches everything.
/// `None` when the handle is unknown.
pub fn filter(handle: u64, query: &str) -> Option<Vec<usize>> {
    let registry = REGISTRY.lock().ok()?;
    let entries = registry.get(handle as usize)?.as_ref()?;
    let needles: Vec<String> = query
        .trim()
        .to_lowercase()
        .split(' ')
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();
    let indices = (0..entries.len())
        .filter(|&index| {
            let entry = &entries[index];
            needles.iter().all(|needle| {
                entry.name.contains(needle)
                    || entry.group.contains(needle)
                    || entry.tvg_name.contains(needle)
                    || entry.country.contains(needle)
                    || entry.language.contains(needle)
            })
        })
        .collect();
    Some(indices)
}

/// The indices as the JSON array the Android side expects.
pub fn indices_json(indices: &[usize]) -> String {
    let mut out = String::from("[");
    for (position, index) in indices.iter().enumerate() {
        if position > 0 {
            out.push(',');
        }
        out.push_str(&index.to_string());
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> m3u::Playlist {
        m3u::parse(
            "#EXTM3U\n#EXTINF:-1 tvg-name=\"World One HD\" tvg-country=\"UK\" tvg-language=\"English\" group-title=\"News\",World One\nhttp://example/one\n#EXTINF:-1 group-title=\"Sports\",Stadium Live\nhttp://example/two\n",
        )
    }

    #[test]
    fn every_word_must_appear_in_some_field() {
        let handle = index(&sample());
        assert_eq!(filter(handle, "world one"), Some(vec![0]));
        assert_eq!(filter(handle, "sky f1"), Some(Vec::<usize>::new()));
        // A word can come from any field: "english" is the language.
        assert_eq!(filter(handle, "english"), Some(vec![0]));
    }

    #[test]
    fn matching_ignores_case_and_extra_spaces() {
        let handle = index(&sample());
        assert_eq!(filter(handle, "  STADIUM  live "), Some(vec![1]));
    }

    #[test]
    fn an_empty_query_matches_every_channel() {
        let handle = index(&sample());
        assert_eq!(filter(handle, "   "), Some(vec![0, 1]));
    }

    #[test]
    fn unknown_or_released_handles_answer_none() {
        assert_eq!(filter(999, "x"), None);
        let handle = index(&sample());
        remove(handle);
        assert_eq!(filter(handle, "world"), None);
        // Releasing twice stays harmless.
        remove(handle);
    }

    #[test]
    fn indices_json_is_a_plain_number_array() {
        assert_eq!(indices_json(&[0, 2, 5]), "[0,2,5]");
        assert_eq!(indices_json(&[]), "[]");
    }
}
