//! Live TV organisation: favourites, recents and the channel filter list,
//! persisted as one JSON value under the `live` key in redb (see `prefs.rs`).
//!
//! The Slint `LiveScreen` stays a renderer: it shows whatever filtered list
//! Rust hands it and reports filter picks / favourite toggles back. All the
//! rules live here so they can be unit-tested without a UI.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::prefs;

const KEY: &str = "live";
const MAX_RECENTS: usize = 20;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LivePrefs {
    #[serde(default)]
    pub favorites: Vec<String>,
    #[serde(default)]
    pub recents: Vec<String>,
}

/// The playlist fields the Live screen needs. Mirrors the Slint `ChannelInfo`
/// without depending on the generated type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    pub name: String,
    pub group: String,
    pub url: String,
    pub id: String,
    pub shift: String,
}

impl Channel {
    /// Stable identity: the playlist's `tvg-id` when present (survives URL
    /// rotation), else the stream URL, else the display name.
    pub fn key(&self) -> String {
        let id = self.id.trim();
        if !id.is_empty() {
            return format!("id:{id}");
        }
        let url = self.url.trim();
        if !url.is_empty() {
            return format!("url:{url}");
        }
        format!("name:{}", self.name.trim())
    }
}

/// What the channel list is currently showing. `All`, `Favorites` and
/// `Recent` are always the first three filters; groups follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Favorites,
    Recent,
    Group(String),
}

impl Filter {
    pub fn label(&self) -> &str {
        match self {
            Filter::All => "All",
            Filter::Favorites => "Favorites",
            Filter::Recent => "Recent",
            Filter::Group(group) => group,
        }
    }
}

impl LivePrefs {
    /// Load persisted preferences. A missing store starts empty; a corrupt
    /// or unusable value logs and starts empty rather than blocking Live TV.
    pub fn load() -> Self {
        match prefs::load_string(KEY) {
            Some(raw) => match Self::parse(&raw) {
                Some(prefs) => prefs.sanitized(),
                None => {
                    log::warn!("live: ignoring unusable preferences; starting fresh");
                    Self::default()
                }
            },
            None => Self::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        prefs::save_string(KEY, &json)
    }

    fn parse(raw: &str) -> Option<Self> {
        serde_json::from_str::<Self>(raw).ok()
    }

    /// Trim keys, drop blanks, duplicates and recents beyond the cap. Keys
    /// are stored trimmed so a whitespace-padded persisted entry still matches
    /// the key `Channel::key()` computes.
    fn sanitized(mut self) -> Self {
        fn clean(keys: Vec<String>) -> Vec<String> {
            let mut seen = HashSet::new();
            keys.into_iter()
                .filter_map(|key| {
                    let key = key.trim();
                    if key.is_empty() || !seen.insert(key.to_string()) {
                        return None;
                    }
                    Some(key.to_string())
                })
                .collect()
        }
        self.favorites = clean(self.favorites);
        self.recents = clean(self.recents);
        self.recents.truncate(MAX_RECENTS);
        self
    }

    pub fn is_favorite(&self, key: &str) -> bool {
        self.favorites.iter().any(|favorite| favorite == key)
    }

    /// Flip the favourite flag. Returns the new state (`true` = favourite).
    pub fn toggle_favorite(&mut self, key: &str) -> bool {
        if let Some(index) = self.favorites.iter().position(|favorite| favorite == key) {
            self.favorites.remove(index);
            false
        } else {
            self.favorites.push(key.to_string());
            true
        }
    }

    /// Put a channel at the front of the recents list, without duplicates,
    /// capped at [`MAX_RECENTS`].
    pub fn note_recent(&mut self, key: &str) {
        self.recents.retain(|recent| recent != key);
        self.recents.insert(0, key.to_string());
        self.recents.truncate(MAX_RECENTS);
    }

    /// The filter chip list: All, Favorites, Recent, then the playlist's
    /// groups by channel count descending (then name). Empty groups are not
    /// offered as chips.
    pub fn filters(&self, channels: &[Channel]) -> Vec<Filter> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for channel in channels {
            let group = channel.group.trim();
            if !group.is_empty() {
                *counts.entry(group).or_default() += 1;
            }
        }
        let mut groups: Vec<(&str, usize)> = counts.into_iter().collect();
        groups.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
                .then_with(|| a.0.cmp(b.0))
        });
        let mut filters = vec![Filter::All, Filter::Favorites, Filter::Recent];
        filters.extend(
            groups
                .into_iter()
                .map(|(group, _)| Filter::Group(group.to_string())),
        );
        filters
    }

    /// Indices into `channels` for the selected filter, in display order.
    pub fn visible(&self, channels: &[Channel], filter: &Filter) -> Vec<usize> {
        match filter {
            Filter::All => (0..channels.len()).collect(),
            Filter::Favorites => channels
                .iter()
                .enumerate()
                .filter(|(_, channel)| self.is_favorite(&channel.key()))
                .map(|(index, _)| index)
                .collect(),
            Filter::Recent => {
                let mut visible = Vec::new();
                for key in &self.recents {
                    if let Some(index) = channels.iter().position(|channel| channel.key() == *key)
                        && !visible.contains(&index) {
                            visible.push(index);
                        }
                }
                visible
            }
            Filter::Group(group) => {
                let wanted = group.trim();
                channels
                    .iter()
                    .enumerate()
                    .filter(|(_, channel)| channel.group.trim() == wanted)
                    .map(|(index, _)| index)
                    .collect()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(name: &str, group: &str, id: &str) -> Channel {
        Channel {
            name: name.to_string(),
            group: group.to_string(),
            url: format!("https://example.test/{name}.m3u8"),
            id: id.to_string(),
            shift: String::new(),
        }
    }

    fn sample() -> Vec<Channel> {
        vec![
            channel("News One", "News", "news.one"),
            channel("Docs", "Documentary", ""),
            channel("News Two", "News", ""),
            channel("Sport", "Sports", "sport.one"),
            channel("Local", "", ""),
        ]
    }

    #[test]
    fn defaults_are_empty_and_state_toggles_round_trip() {
        let mut prefs = LivePrefs::default();
        assert!(!prefs.is_favorite("id:news.one"));
        assert!(prefs.toggle_favorite("id:news.one"));
        assert!(prefs.is_favorite("id:news.one"));
        assert!(!prefs.toggle_favorite("id:news.one"));
        assert!(!prefs.is_favorite("id:news.one"));
        assert_eq!(prefs.filters(&sample()).len(), 6);
        assert_eq!(
            prefs.visible(&sample(), &Filter::Favorites),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn key_prefers_tvg_id_then_url_then_name() {
        let mut ch = channel("News One", "News", "news.one");
        assert_eq!(ch.key(), "id:news.one");
        ch.id = "  ".into();
        assert_eq!(ch.key(), "url:https://example.test/News One.m3u8");
        ch.url = String::new();
        assert_eq!(ch.key(), "name:News One");
    }

    #[test]
    fn duplicate_and_blank_keys_are_sanitized_and_recents_are_capped() {
        let mut prefs = LivePrefs {
            favorites: vec!["a".into(), "a".into(), " ".into(), "b".into()],
            recents: (0..30).map(|i| format!("id:{i}")).collect(),
        };
        prefs.recents.insert(0, "id:1".into());
        let prefs = prefs.sanitized();
        assert_eq!(prefs.favorites, vec!["a", "b"]);
        assert_eq!(prefs.recents.len(), MAX_RECENTS);
        assert_eq!(prefs.recents.iter().filter(|k| *k == "id:1").count(), 1);
        assert!(LivePrefs::parse("not json").is_none());
        assert_eq!(
            LivePrefs::parse("{}").unwrap().sanitized(),
            LivePrefs::default()
        );
        assert_eq!(
            LivePrefs::parse(r#"{"favorites":["x"],"unknown":1}"#)
                .unwrap()
                .favorites,
            vec!["x"]
        );
    }

    #[test]
    fn sanitized_trims_padded_keys_so_they_match_channel_keys() {
        let mut prefs = LivePrefs {
            favorites: vec!["  id:news.one  ".into(), "id:news.one".into()],
            recents: vec![" id:sport.one".into(), "  ".into()],
        };
        prefs.recents.insert(0, "\tid:sport.one\n".into());
        let prefs = prefs.sanitized();
        assert_eq!(prefs.favorites, vec!["id:news.one"]);
        assert_eq!(prefs.recents, vec!["id:sport.one"]);
        let channels = sample();
        assert_eq!(prefs.visible(&channels, &Filter::Favorites), vec![0]);
        assert_eq!(prefs.visible(&channels, &Filter::Recent), vec![3]);
    }

    #[test]
    fn note_recent_moves_existing_to_front_without_duplicates() {
        let mut prefs = LivePrefs::default();
        prefs.note_recent("a");
        prefs.note_recent("b");
        prefs.note_recent("a");
        assert_eq!(prefs.recents, vec!["a", "b"]);
    }

    #[test]
    fn filters_list_all_favorites_recent_then_groups_by_size() {
        let prefs = LivePrefs::default();
        let filters = prefs.filters(&sample());
        let labels: Vec<&str> = filters.iter().map(|f| f.label()).collect();
        assert_eq!(
            labels,
            vec![
                "All",
                "Favorites",
                "Recent",
                "News",
                "Documentary",
                "Sports"
            ]
        );
    }

    #[test]
    fn visible_indices_follow_favorites_recents_and_group_membership() {
        let mut prefs = LivePrefs::default();
        prefs.note_recent("id:sport.one");
        prefs.note_recent("id:news.one");
        prefs.note_recent("id:missing");
        prefs.toggle_favorite("id:news.one");
        prefs.toggle_favorite("url:https://example.test/Docs.m3u8");
        let channels = sample();
        assert_eq!(prefs.visible(&channels, &Filter::All), vec![0, 1, 2, 3, 4]);
        assert_eq!(prefs.visible(&channels, &Filter::Favorites), vec![0, 1]);
        // Recents are ordered most-recent first; unknown keys are ignored.
        assert_eq!(prefs.visible(&channels, &Filter::Recent), vec![0, 3]);
        assert_eq!(
            prefs.visible(&channels, &Filter::Group("News".into())),
            vec![0, 2]
        );
        assert_eq!(
            prefs.visible(&channels, &Filter::Group("Documentary".into())),
            vec![1]
        );
        assert!(
            prefs
                .visible(&channels, &Filter::Group("Missing".into()))
                .is_empty()
        );
    }
}
