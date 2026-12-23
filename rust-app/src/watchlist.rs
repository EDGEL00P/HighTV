//! Provider-agnostic watchlist rows, the merge across accounts, and the
//! request helper the account providers share.

use reqwest::blocking::{RequestBuilder, Response};

use crate::home;
use crate::home::JsonLimited as _;

/// Sent on account API requests (the shared client sets none; Simkl requires it).
pub(crate) const USER_AGENT: &str = concat!("HighTV/", env!("CARGO_PKG_VERSION"));

/// One synced watchlist row, provider-agnostic.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchItem {
    pub provider: &'static str,  // "trakt" | "simkl" | "tmdb" | "tvdb"
    pub imdb_id: Option<String>, // primary merge key when present
    pub title: String,
    pub year: Option<u16>,
    pub kind: &'static str, // "movie" | "series"
}

impl WatchItem {
    /// Same IMDb id; when either side lacks one, same kind, case-folded title
    /// and year. A blank title identifies nothing.
    fn same_title(&self, other: &Self) -> bool {
        match (&self.imdb_id, &other.imdb_id) {
            (Some(a), Some(b)) => a == b,
            _ => {
                !self.title.is_empty()
                    && self.kind == other.kind
                    && self.year == other.year
                    && self.title.to_lowercase() == other.title.to_lowercase()
            }
        }
    }
}

/// Merge provider lists (each already newest-first) into one. Dedupes, caps at
/// `max`, and takes turns across lists so a long one cannot starve the others.
pub fn merged(lists: &[Vec<WatchItem>], max: usize) -> Vec<WatchItem> {
    let mut rest: Vec<_> = lists.iter().map(|list| list.iter()).collect();
    let mut out: Vec<WatchItem> = Vec::new();
    loop {
        let before = out.len();
        for list in &mut rest {
            if out.len() >= max {
                return out;
            }
            if let Some(item) = list.find(|item| !out.iter().any(|kept| kept.same_title(item))) {
                out.push(item.clone());
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// Send and decode a bounded JSON body. Non-2xx is an error, and URLs (which
/// can carry client ids) are stripped from messages.
pub(crate) fn fetch_json<T: serde::de::DeserializeOwned>(
    request: RequestBuilder,
) -> Result<T, String> {
    request
        .send()
        .and_then(Response::error_for_status)
        .map_err(|error| error.without_url().to_string())?
        .json_limited(home::MAX_JSON_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(imdb: Option<&str>, title: &str, year: u16) -> WatchItem {
        WatchItem {
            provider: "trakt",
            imdb_id: imdb.map(str::to_string),
            title: title.to_string(),
            year: Some(year),
            kind: "movie",
        }
    }

    fn titles(items: &[WatchItem]) -> Vec<&str> {
        items.iter().map(|item| item.title.as_str()).collect()
    }

    #[test]
    fn dedupes_by_imdb_id() {
        let lists = [
            vec![item(Some("tt1"), "The Matrix", 1999)],
            vec![item(Some("tt1"), "Matrix", 2000)],
            vec![item(Some("tt2"), "The Matrix", 1999)],
        ];
        assert_eq!(titles(&merged(&lists, 10)), ["The Matrix", "The Matrix"]);
    }

    #[test]
    fn falls_back_to_title_and_year_when_an_id_is_missing() {
        let lists = [
            vec![item(Some("tt1"), "The Matrix", 1999)],
            vec![
                item(None, "THE MATRIX", 1999),
                item(None, "The Matrix", 2021),
            ],
        ];
        let out = merged(&lists, 10);
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].year, Some(2021));

        let blank = [vec![item(None, "", 1999), item(None, "", 1999)]];
        assert_eq!(merged(&blank, 10).len(), 2);
    }

    #[test]
    fn takes_turns_so_a_long_list_cannot_starve_others() {
        let lists = [
            vec![
                item(None, "a1", 1),
                item(None, "a2", 1),
                item(None, "a3", 1),
            ],
            // The duplicate does not cost this list its turn.
            vec![item(None, "a1", 1), item(None, "b1", 1)],
        ];
        assert_eq!(titles(&merged(&lists, 10)), ["a1", "b1", "a2", "a3"]);
    }

    #[test]
    fn caps_at_max() {
        let lists = [
            vec![item(None, "a1", 1), item(None, "a2", 1)],
            vec![item(None, "b1", 1), item(None, "b2", 1)],
        ];
        assert_eq!(titles(&merged(&lists, 3)), ["a1", "b1", "a2"]);
        assert!(merged(&lists, 0).is_empty());
        assert!(merged(&[], 5).is_empty());
    }
}
