//! Persisted user preferences in redb.
//!
//! One database in the app's private files dir: `prefs.redb`, table `prefs`
//! mapping `&str` key -> `&str` value. Keys: `theme` (see `theme::resolve`),
//! `launcher` (a JSON `LauncherSettings`, see `launcher.rs`) and `live`
//! (favourites/recents JSON, see `live.rs`). Host builds
//! only touch a store when `HIGH_TV_PREFS_DIR` is set.

use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use std::path::{Path, PathBuf};

use crate::theme::ThemeId;

const PREFS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("prefs");
const KEY_THEME: &str = "theme";
const FILE_NAME: &str = "prefs.redb";

/// Location of the preferences database, or `None` when this build has no
/// app-private writable directory (host without `HIGH_TV_PREFS_DIR`).
fn prefs_path() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    if let Some(files) = crate::android::files_dir() {
        return Some(PathBuf::from(files).join(FILE_NAME));
    }
    std::env::var("HIGH_TV_PREFS_DIR")
        .ok()
        .map(|dir| dir.trim().to_string())
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join(FILE_NAME))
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
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let db = Database::create(path).map_err(|e| e.to_string())?;
    let txn = db.begin_write().map_err(|e| e.to_string())?;
    {
        let mut table = txn.open_table(PREFS_TABLE).map_err(|e| e.to_string())?;
        table.insert(key, value).map_err(|e| e.to_string())?;
    }
    txn.commit().map_err(|e| e.to_string())?;
    Ok(())
}

/// Saved theme, if any. Read errors and unknown stored names count as unset.
pub fn load_theme() -> Option<ThemeId> {
    load_string(KEY_THEME).and_then(|value| ThemeId::parse(&value))
}

/// Persist the theme. `Ok(())` when there is no store to write (host default).
pub fn save_theme(theme: ThemeId) -> Result<(), String> {
    save_string(KEY_THEME, theme.as_str())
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
    fn theme_round_trips_through_redb() {
        let path = temp_store("roundtrip");
        assert_eq!(load_string_from(&path, KEY_THEME).unwrap(), None, "absent store is unset");
        save_string_to(&path, KEY_THEME, ThemeId::Oled.as_str()).unwrap();
        assert_eq!(load_string_from(&path, KEY_THEME).unwrap().as_deref(), Some("oled"));
        save_string_to(&path, KEY_THEME, ThemeId::HighContrast.as_str()).unwrap();
        assert_eq!(load_string_from(&path, KEY_THEME).unwrap().as_deref(), Some("high-contrast"));
        // Persisted value is the stable identifier, not a display label.
        let db = Database::create(&path).unwrap();
        let txn = db.begin_read().unwrap();
        let table = txn.open_table(PREFS_TABLE).unwrap();
        assert_eq!(table.get(KEY_THEME).unwrap().unwrap().value(), "high-contrast");
        drop(table);
        drop(txn);
        drop(db);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn unknown_stored_theme_and_corrupt_store_do_not_panic() {
        let path = temp_store("unknown");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        {
            let db = Database::create(&path).unwrap();
            let txn = db.begin_write().unwrap();
            {
                let mut table = txn.open_table(PREFS_TABLE).unwrap();
                table.insert(KEY_THEME, "solarized").unwrap();
            }
            txn.commit().unwrap();
        }
        assert_eq!(load_string_from(&path, KEY_THEME).unwrap().as_deref(), Some("solarized"));
        assert!(ThemeId::parse("solarized").is_none(), "unknown name => unset");
        std::fs::write(&path, b"not a redb database").unwrap();
        assert!(load_string_from(&path, KEY_THEME).is_err(), "corrupt file must surface as error");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}