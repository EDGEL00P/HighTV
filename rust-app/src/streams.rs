//! Pure logic behind the Streams screen (cached-torrent search, then debrid
//! playback): row formatting, magnet detection and the search outcome that
//! picks the screen state. Threads and UI publishing live in `lib.rs`.

use crate::ResultCard;
use crate::i18n;
use crate::zilean::ZileanHit;

/// Type-ahead debounce before a Zilean search is sent.
pub const DEBOUNCE_MS: u64 = 500;

const BYTES_PER_GB: f64 = 1_073_741_824.0;

/// What one finished search puts on screen.
pub struct Outcome {
    /// "content" | "empty" | "error".
    pub state: &'static str,
    pub rows: Vec<ResultCard>,
    pub error: String,
}

/// Release size in GB with one decimal; the index may not know it (0).
pub fn size_label(bytes: u64) -> String {
    if bytes == 0 {
        i18n::t("Size unknown")
    } else {
        format!("{:.1} GB", bytes as f64 / BYTES_PER_GB)
    }
}

/// A pasted magnet link skips the search and goes straight to the debrid.
pub fn is_magnet(query: &str) -> bool {
    query.starts_with("magnet:?")
}

/// Every Zilean hit is in the hashlists, so every row is badged cached.
fn row(hit: ZileanHit) -> ResultCard {
    let title = if hit.name.is_empty() {
        hit.info_hash.clone()
    } else {
        hit.name
    };
    ResultCard {
        title: title.into(),
        subtitle: i18n::t1("{} · Cached", size_label(hit.size)).into(),
        key: hit.info_hash.into(),
        tag: "".into(),
        ..Default::default()
    }
}

pub fn search_outcome(result: Result<Vec<ZileanHit>, String>) -> Outcome {
    match result {
        Ok(hits) => {
            let rows: Vec<ResultCard> = hits.into_iter().map(row).collect();
            let state = if rows.is_empty() { "empty" } else { "content" };
            Outcome {
                state,
                rows,
                error: String::new(),
            }
        }
        Err(error) => Outcome {
            state: "error",
            rows: Vec::new(),
            error,
        },
    }
}

/// The message under a failed resolve: a missing key names the settings that
/// fix it, anything else passes through.
pub fn resolve_error_message(error: &str) -> String {
    if error.contains("no provider configured") || error.contains("no key configured") {
        i18n::t("No debrid account — sign in under Settings")
    } else {
        error.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(name: &str, hash: &str, size: u64) -> ZileanHit {
        ZileanHit {
            name: name.to_string(),
            info_hash: hash.to_string(),
            size,
        }
    }

    #[test]
    fn sizes_format_as_gigabytes_with_one_decimal() {
        assert_eq!(size_label(1_073_741_824), "1.0 GB");
        assert_eq!(size_label(15_247_133_901), "14.2 GB");
        assert_eq!(size_label(734_003_200), "0.7 GB");
        assert_eq!(size_label(0), "Size unknown");
    }

    #[test]
    fn magnet_import_is_detected_by_prefix() {
        assert!(is_magnet("magnet:?xt=urn:btih:aa11"));
        assert!(!is_magnet("magnet"));
        assert!(!is_magnet("the magnet:? film"));
    }

    #[test]
    fn hits_map_to_cached_rows_and_pick_the_state() {
        let outcome = search_outcome(Ok(vec![
            hit("Film 2026 1080p", "aa11", 2_147_483_648),
            hit("", "bb22", 0),
        ]));
        assert_eq!(outcome.state, "content");
        assert_eq!(outcome.rows.len(), 2);
        assert_eq!(outcome.rows[0].title, "Film 2026 1080p");
        assert_eq!(outcome.rows[0].subtitle, "2.0 GB · Cached");
        assert_eq!(outcome.rows[0].key, "aa11");
        assert_eq!(outcome.rows[1].title, "bb22");

        assert_eq!(search_outcome(Ok(Vec::new())).state, "empty");

        let failed = search_outcome(Err("zilean: request failed".to_string()));
        assert_eq!(failed.state, "error");
        assert_eq!(failed.error, "zilean: request failed");
        assert!(failed.rows.is_empty());
    }

    #[test]
    fn missing_key_errors_name_the_settings() {
        let hint = "No debrid account — sign in under Settings";
        assert_eq!(
            resolve_error_message("debrid: no provider configured"),
            hint
        );
        assert_eq!(resolve_error_message("torbox: no key configured"), hint);
        assert_eq!(
            resolve_error_message("realdebrid: no links"),
            "realdebrid: no links"
        );
    }
}
