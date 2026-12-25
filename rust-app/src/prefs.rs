//! Persisted user preferences in redb.
//!
//! One database in the app's private files dir: `prefs.redb`, table `prefs`
//! mapping `&str` key -> `&str` value. Keys: `appearance` (a JSON
//! `Appearance`, see `appearance.rs`), `launcher` (a JSON `LauncherSettings`, see `launcher.rs`), `live`
//! (favourites/recents JSON, see `live.rs`), `search` (history JSON, see
//! `SearchPrefs`), `playlist` (last playlist URL that loaded) and
//! `trakt_token` / `simkl_token` / `tmdb_token`. Host builds only touch a
//! store when `HIGH_TV_PREFS_DIR` is set.

use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use std::path::{Path, PathBuf};

use crate::appearance::Appearance;

const PREFS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("prefs");
const KEY_APPEARANCE: &str = "appearance";
const FILE_NAME: &str = "prefs.redb";

/// Location of the preferences database, or `None` when this build has no
/// app-private writable directory (host without `HIGH_TV_PREFS_DIR`).
pub(crate) fn prefs_path() -> Option<PathBuf> {
    data_file(FILE_NAME)
}

/// `name` inside the app's private files dir, under the same rule.
pub(crate) fn data_file(name: &str) -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    if let Some(files) = crate::android::files_dir() {
        return Some(PathBuf::from(files).join(name));
    }
    std::env::var("HIGH_TV_PREFS_DIR")
        .ok()
        .map(|dir| dir.trim().to_string())
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join(name))
}

/// Saved string preference, if any. Read errors and unknown values are the
/// caller's problem; this only surfaces I/O failures as `Err`.
pub fn load_string(key: &str) -> Option<String> {
    let path = prefs_path()?;
    match load_string_from(&path, key) {
        Ok(value) => value,
        Err(err) => {
            log::warn!("prefs: could not read {}: {err}", path.display());
            None
        }
    }
}

/// Persist a string preference. `Ok(())` when there is no store to write
/// (host default).
pub fn save_string(key: &str, value: &str) -> Result<(), String> {
    let Some(path) = prefs_path() else {
        return Ok(());
    };
    save_string_to(&path, key, value)
}

pub(crate) fn load_string_from(path: &Path, key: &str) -> Result<Option<String>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let db = Database::create(path).map_err(|e| e.to_string())?;
    let txn = db.begin_read().map_err(|e| e.to_string())?;
    let table = match txn.open_table(PREFS_TABLE) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let stored = table.get(key).map_err(|e| e.to_string())?;
    Ok(stored.map(|value| value.value().to_string()))
}

pub(crate) fn save_string_to(path: &Path, key: &str, value: &str) -> Result<(), String> {
    save_strings_to(path, &[(key, value)])
}

/// Write several keys in one transaction: all of them land or none do.
pub(crate) fn save_strings_to(path: &Path, entries: &[(&str, &str)]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let db = Database::create(path).map_err(|e| e.to_string())?;
    let txn = db.begin_write().map_err(|e| e.to_string())?;
    {
        let mut table = txn.open_table(PREFS_TABLE).map_err(|e| e.to_string())?;
        for (key, value) in entries {
            table.insert(*key, *value).map_err(|e| e.to_string())?;
        }
    }
    txn.commit().map_err(|e| e.to_string())?;
    Ok(())
}

const KEY_SEARCH: &str = "search";
const MAX_SEARCHES: usize = 10;

/// Recently submitted channel searches, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SearchPrefs {
    #[serde(default)]
    pub recent: Vec<String>,
}

impl SearchPrefs {
    /// Move `query` to the front, without duplicates, capped. Returns `false`
    /// when nothing changed (blank query or already the newest).
    pub fn push(&mut self, query: &str) -> bool {
        let query = query.trim();
        if query.is_empty() || self.recent.first().is_some_and(|first| first == query) {
            return false;
        }
        self.recent.retain(|recent| recent != query);
        self.recent.insert(0, query.to_string());
        self.recent.truncate(MAX_SEARCHES);
        true
    }

    /// A missing or corrupt value starts empty rather than blocking Search.
    /// A hand-edited store is normalized (dedupe, trim, cap) like `push` does.
    fn parse(raw: Option<String>) -> Self {
        let Some(raw) = raw else {
            return Self::default();
        };
        let parsed: Option<Self> = match serde_json::from_str(&raw) {
            Ok(parsed) => Some(parsed),
            Err(err) => {
                log::warn!("search: ignoring unusable history: {err}");
                None
            }
        };
        parsed.unwrap_or_default().sanitized()
    }

    /// Drop blanks, dedupe (keeping the newest occurrence) and cap the list.
    fn sanitized(mut self) -> Self {
        let mut seen: Vec<String> = Vec::with_capacity(self.recent.len());
        for query in self.recent.drain(..) {
            let query = query.trim().to_string();
            if query.is_empty() || seen.contains(&query) {
                continue;
            }
            seen.push(query);
        }
        seen.truncate(MAX_SEARCHES);
        self.recent = seen;
        self
    }
}

pub fn load_search() -> SearchPrefs {
    SearchPrefs::parse(load_string(KEY_SEARCH))
}

pub fn save_search(search: &SearchPrefs) -> Result<(), String> {
    let json = serde_json::to_string(search).map_err(|e| e.to_string())?;
    save_string(KEY_SEARCH, &json)
}

/// Account token keys. Tokens sit in plain text in `prefs.redb`, inside the
/// app's private files dir (unreadable by other apps). Never log them.
pub const KEY_TRAKT_TOKEN: &str = "trakt_token";
pub const KEY_SIMKL_TOKEN: &str = "simkl_token";
pub const KEY_TMDB_TOKEN: &str = "tmdb_token";

/// Saved account token; an empty value means signed out.
pub fn load_token(key: &str) -> Option<String> {
    non_empty(load_string(key))
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|token| !token.is_empty())
}

/// Persist an account token; save `""` to sign out.
pub fn save_token(key: &str, token: &str) -> Result<(), String> {
    save_string(key, token)
}

/// TorBox API key typed into Settings or paired from a phone.
pub const KEY_DEBRID_KEY: &str = "debrid_key";
/// Premiumize API key.
pub const KEY_PREMIUMIZE_KEY: &str = "premiumize_key";
/// Real-Debrid API token.
pub const KEY_RD_KEY: &str = "rd_key";
/// TMDb v3 API key (backdrop artwork).
pub const KEY_TMDB_KEY: &str = "tmdb_key";
/// TheTVDB v4 API key (artwork fallback / favorites).
pub const KEY_TVDB_KEY: &str = "tvdb_key";
/// TheTVDB subscriber PIN (user favorites).
pub const KEY_TVDB_PIN: &str = "tvdb_pin";
/// Trakt OAuth app credentials.
pub const KEY_TRAKT_CLIENT_ID: &str = "trakt_client_id";
pub const KEY_TRAKT_CLIENT_SECRET: &str = "trakt_client_secret";
/// Simkl OAuth app client id.
pub const KEY_SIMKL_CLIENT_ID: &str = "simkl_client_id";
/// Fanart.tv v3 API key (movie/TV artwork).
pub const KEY_FANARTTV_KEY: &str = "fanarttv_key";
/// RPDB API key (movie/TV posters and backdrops).
pub const KEY_RPDB_KEY: &str = "rpdb_key";
/// Xtream Codes server root (e.g. `http://host:port`).
pub const KEY_XTREAM_SERVER: &str = "xtream_server";
/// Xtream Codes username.
pub const KEY_XTREAM_USERNAME: &str = "xtream_username";
/// Xtream Codes password.
pub const KEY_XTREAM_PASSWORD: &str = "xtream_password";

/// Every credential accepted from the phone pairing page, in one place.
/// Launch extras / env vars still win at runtime; these fill the blanks.
pub const CREDENTIAL_KEYS: &[&str] = &[
    KEY_DEBRID_KEY,
    KEY_PREMIUMIZE_KEY,
    KEY_RD_KEY,
    KEY_TMDB_KEY,
    KEY_TMDB_TOKEN,
    KEY_TVDB_KEY,
    KEY_TVDB_PIN,
    KEY_TRAKT_CLIENT_ID,
    KEY_TRAKT_CLIENT_SECRET,
    KEY_SIMKL_CLIENT_ID,
    KEY_FANARTTV_KEY,
    KEY_RPDB_KEY,
    KEY_XTREAM_SERVER,
    KEY_XTREAM_USERNAME,
    KEY_XTREAM_PASSWORD,
];

/// Load one known credential; an empty value means signed out.
pub fn load_credential(id: &str) -> Option<String> {
    if !CREDENTIAL_KEYS.contains(&id) {
        return None;
    }
    load_token(id)
}

/// Save or clear (`""`) one known credential.
pub fn save_credential(id: &str, value: &str) -> Result<(), String> {
    save_credentials(&[(id, value)])
}

/// Save or clear several credentials atomically (one transaction).
pub fn save_credentials(entries: &[(&str, &str)]) -> Result<(), String> {
    if let Some((id, _)) = entries.iter().find(|(id, _)| !CREDENTIAL_KEYS.contains(id)) {
        return Err(format!("unknown credential: {id}"));
    }
    let Some(path) = prefs_path() else {
        return Ok(());
    };
    save_strings_to(&path, entries)
}

/// Saved appearance; a missing or corrupt value is the default look.
pub fn load_appearance() -> Appearance {
    Appearance::parse(load_string(KEY_APPEARANCE))
}

/// Persist the appearance. `Ok(())` when there is no store (host default).
pub fn save_appearance(appearance: &Appearance) -> Result<(), String> {
    save_string(KEY_APPEARANCE, &appearance.to_json()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hightv-prefs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join(FILE_NAME)
    }

    #[test]
    fn appearance_round_trips_through_redb() {
        let path = temp_store("appearance");
        assert_eq!(
            load_string_from(&path, KEY_APPEARANCE).unwrap(),
            None,
            "absent store is unset"
        );
        let mut appearance = Appearance {
            base_preset: "oled".into(),
            accent_hue: Some(300),
            glass: 80,
            adjusted_roles: vec!["accent".into()],
            ..Appearance::default()
        };
        appearance.overrides.insert("on-surface".into(), [3, 4, 1]);
        appearance.wallpaper.provider = "url".into();
        appearance.wallpaper.url = "https://example.com/a.jpg".into();
        save_string_to(&path, KEY_APPEARANCE, &appearance.to_json().unwrap()).unwrap();
        let loaded = Appearance::parse(load_string_from(&path, KEY_APPEARANCE).unwrap());
        assert_eq!(loaded, appearance);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn search_history_round_trips_newest_first() {
        let path = temp_store("search");
        let mut search = SearchPrefs::default();
        assert!(search.push("bbc"));
        assert!(search.push("sky"));
        assert!(!search.push("sky"), "duplicate in a row is skipped");
        assert!(!search.push("  "), "blank is skipped");
        assert!(search.push("bbc"), "an older entry moves to the front");
        save_string_to(&path, KEY_SEARCH, &serde_json::to_string(&search).unwrap()).unwrap();
        let loaded = SearchPrefs::parse(load_string_from(&path, KEY_SEARCH).unwrap());
        assert_eq!(loaded.recent, ["bbc", "sky"]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn account_keys_round_trip_and_empty_signs_out() {
        let path = temp_store("accounts");
        let load = |key| non_empty(load_string_from(&path, key).unwrap());
        assert_eq!(load(KEY_DEBRID_KEY), None);
        save_string_to(&path, KEY_DEBRID_KEY, "abc-123").unwrap();
        save_string_to(&path, KEY_PREMIUMIZE_KEY, "xyz9").unwrap();
        assert_eq!(load(KEY_DEBRID_KEY).as_deref(), Some("abc-123"));
        assert_eq!(load(KEY_PREMIUMIZE_KEY).as_deref(), Some("xyz9"));
        save_string_to(&path, KEY_DEBRID_KEY, "").unwrap();
        assert_eq!(load(KEY_DEBRID_KEY), None);
        assert_eq!(
            load(KEY_PREMIUMIZE_KEY).as_deref(),
            Some("xyz9"),
            "keys are independent"
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn search_history_is_capped() {
        let mut search = SearchPrefs::default();
        for i in 0..MAX_SEARCHES + 3 {
            search.push(&format!("q{i}"));
        }
        assert_eq!(search.recent.len(), MAX_SEARCHES);
        assert_eq!(search.recent[0], "q12");
        assert_eq!(search.recent[MAX_SEARCHES - 1], "q3");
    }

    #[test]
    fn corrupt_search_history_json_is_default() {
        assert_eq!(
            SearchPrefs::parse(Some("{not json".into())),
            SearchPrefs::default()
        );
        assert_eq!(SearchPrefs::parse(None), SearchPrefs::default());
    }

    #[test]
    fn hand_edited_search_history_is_sanitized_on_parse() {
        let raw = r#"{"recent":["  ", "dupe", "BBC", "dupe", "one", "two", "three", "four", "five", "six", "seven", "eight"]}"#;
        let search = SearchPrefs::parse(Some(raw.into()));
        // Stored newest-first: blanks dropped, first (newest) "dupe" kept.
        // 12 - 1 blank - 1 dup = 10 kept, so the cap itself does not bite here.
        assert_eq!(search.recent.first().map(String::as_str), Some("dupe"));
        assert!(!search.recent.contains(&"  ".to_string()));
        assert_eq!(
            search
                .recent
                .iter()
                .filter(|q| q.as_str() == "dupe")
                .count(),
            1
        );
        assert_eq!(search.recent.len(), MAX_SEARCHES);
        assert_eq!(search.recent.last().map(String::as_str), Some("eight"));
    }

    #[test]
    fn corrupt_appearance_and_corrupt_store_do_not_panic() {
        let path = temp_store("corrupt");
        save_string_to(&path, KEY_APPEARANCE, "{not json").unwrap();
        let loaded = Appearance::parse(load_string_from(&path, KEY_APPEARANCE).unwrap());
        assert_eq!(loaded, Appearance::default());
        std::fs::write(&path, b"not a redb database").unwrap();
        assert!(
            load_string_from(&path, KEY_APPEARANCE).is_err(),
            "corrupt file must surface as error"
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
