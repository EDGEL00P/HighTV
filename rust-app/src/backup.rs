//! Settings export / import: the user's preferences as one JSON file in the
//! app's external files dir, so they survive a reinstall or move to another TV.
//!
//! Only the keys in `KEYS` ever leave or enter the store. Account keys and
//! tokens are not in it, so they are neither exported nor accepted from a file.

use crate::i18n;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::appearance::Appearance;
use crate::launcher::LauncherSettings;
use crate::live::LivePrefs;
use crate::prefs;

pub const FILE_NAME: &str = "hightv-backup.json";
/// `theme`, `glass` and `accent` are the keys older builds wrote.
const KEYS: [&str; 6] = ["appearance", "launcher", "live", "theme", "glass", "accent"];
const APP: &str = "hightv";
const VERSION: u32 = 1;
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Backup {
    app: String,
    version: u32,
    /// Stored key -> stored value.
    settings: BTreeMap<String, String>,
}

/// Write the preferences in `db` to `dir/hightv-backup.json`.
pub fn export_backup(db: &Path, dir: &Path) -> Result<PathBuf, String> {
    let mut settings = BTreeMap::new();
    for key in KEYS {
        if let Some(value) = prefs::load_string_from(db, key)? {
            settings.insert(key.to_string(), value);
        }
    }
    let backup = Backup {
        app: APP.into(),
        version: VERSION,
        settings,
    };
    let json = serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(FILE_NAME);
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(path)
}

fn is_valid<T: DeserializeOwned>(value: &str) -> bool {
    // An object only: serde would also read a struct from an array.
    serde_json::from_str::<serde_json::Value>(value).is_ok_and(|json| json.is_object())
        && serde_json::from_str::<T>(value).is_ok()
}

/// Validate a backup and write it into `db`, all or nothing. Returns a short
/// summary for the Settings row.
pub fn import_backup(db: &Path, json: &str) -> Result<String, String> {
    let backup: Backup =
        serde_json::from_str(json).map_err(|_| "Not a HighTV settings file".to_string())?;
    if backup.app != APP || backup.version != VERSION {
        return Err("Unsupported settings file".into());
    }
    let mut entries = Vec::new();
    for key in KEYS {
        let Some(value) = backup.settings.get(key) else {
            continue;
        };
        let valid = match key {
            "appearance" => is_valid::<Appearance>(value),
            "launcher" => is_valid::<LauncherSettings>(value),
            "live" => is_valid::<LivePrefs>(value),
            _ => value.len() <= 64,
        };
        if !valid {
            return Err(i18n::t1("Damaged settings file ({})", key));
        }
        entries.push((key, value.as_str()));
    }
    if entries.is_empty() {
        return Err("The file holds no settings".into());
    }
    prefs::save_strings_to(db, &entries)?;
    Ok(i18n::t1("Restored {} settings groups", entries.len()))
}

/// `backup/` under the external files dir on Android; under
/// `HIGH_TV_PREFS_DIR` on a host.
fn backup_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        crate::android::external_files_dir().map(|dir| PathBuf::from(dir).join("backup"))
    }
    #[cfg(not(target_os = "android"))]
    {
        prefs::data_file("backup")
    }
}

fn locations() -> Result<(PathBuf, PathBuf), String> {
    let db = prefs::prefs_path().ok_or("No settings store")?;
    let dir = backup_dir().ok_or("No backup folder")?;
    Ok((db, dir))
}

/// Export this install's settings.
pub fn export() -> Result<PathBuf, String> {
    let (db, dir) = locations()?;
    export_backup(&db, &dir)
}

/// Import from the file `export` writes.
pub fn import() -> Result<String, String> {
    use std::io::Read;
    let (db, dir) = locations()?;
    let file = std::fs::File::open(dir.join(FILE_NAME)).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => i18n::t1("No {} to import", FILE_NAME),
        _ => e.to_string(),
    })?;
    let mut json = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut json)
        .map_err(|e| e.to_string())?;
    if json.len() as u64 > MAX_BYTES {
        return Err("Settings file is too large".into());
    }
    import_backup(&db, &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every account key or token a store or config can name.
    const SECRETS: [&str; 9] = [
        "debrid_key",
        "premiumize_key",
        "rd_key",
        "trakt_token",
        "trakt_refresh",
        "simkl_token",
        "simkl_refresh",
        "tmdb_token",
        "tvdb_pin",
    ];

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hightv-backup-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn load(db: &Path, key: &str) -> Option<String> {
        prefs::load_string_from(db, key).unwrap()
    }

    #[test]
    fn export_then_import_restores_appearance_launcher_and_live() {
        let dir = temp_dir("roundtrip");
        let source = dir.join("a.redb");
        let appearance = Appearance {
            text_scale: 125,
            corner_style: "sharp".into(),
            clock_format: "12h".into(),
            idle_minutes: 10,
            idle_keep_clock: false,
            takeover: crate::takeover::Takeover {
                override_home: true,
                start_on_boot: true,
                enhanced: true,
            },
            ..Appearance::default()
        };
        let launcher = LauncherSettings {
            app_columns: 5,
            mini_mode: true,
            hidden: vec!["a.b".into()],
            renamed: [("c.d".to_string(), "Name".to_string())].into(),
            custom_icons: [("c.d".to_string(), "https://x.test/i.png".to_string())].into(),
            folders: vec![crate::launcher::Folder {
                name: "Games".into(),
                packages: vec!["e.f".into()],
            }],
            ..LauncherSettings::default()
        };
        let live = LivePrefs {
            favorites: vec!["id:one".into()],
            recents: vec!["id:two".into()],
        };
        let stored = [
            ("appearance", appearance.to_json().unwrap()),
            ("launcher", serde_json::to_string(&launcher).unwrap()),
            ("live", serde_json::to_string(&live).unwrap()),
        ];
        for (key, value) in &stored {
            prefs::save_string_to(&source, key, value).unwrap();
        }
        let file = export_backup(&source, &dir.join("out")).unwrap();

        let target = dir.join("b.redb");
        let summary = import_backup(&target, &std::fs::read_to_string(file).unwrap()).unwrap();
        assert_eq!(summary, "Restored 3 settings groups");
        assert_eq!(Appearance::parse(load(&target, "appearance")), appearance);
        for (key, value) in &stored {
            assert_eq!(load(&target, key).as_ref(), Some(value), "{key}");
        }
        let restored: LauncherSettings =
            serde_json::from_str(&load(&target, "launcher").unwrap()).unwrap();
        assert_eq!(restored, launcher);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn secrets_are_never_exported_or_imported() {
        let dir = temp_dir("secrets");
        let source = dir.join("a.redb");
        prefs::save_string_to(&source, "appearance", "{}").unwrap();
        for key in SECRETS.iter().copied().chain([
            prefs::KEY_TRAKT_TOKEN,
            prefs::KEY_SIMKL_TOKEN,
            prefs::KEY_TMDB_TOKEN,
        ]) {
            prefs::save_string_to(&source, key, &format!("SECRET-{key}")).unwrap();
        }
        let file = export_backup(&source, &dir).unwrap();
        let json = std::fs::read_to_string(file).unwrap();
        assert!(json.contains("appearance"), "the export is not vacuous");
        assert!(!json.contains("SECRET-"));
        for key in SECRETS {
            assert!(!json.contains(key), "{key}");
        }

        let target = dir.join("b.redb");
        let crafted = r#"{"app":"hightv","version":1,"settings":
            {"appearance":"{}","debrid_key":"x","trakt_token":"y"}}"#;
        import_backup(&target, crafted).unwrap();
        assert_eq!(load(&target, "debrid_key"), None);
        assert_eq!(load(&target, "trakt_token"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_file_changes_nothing() {
        let dir = temp_dir("damaged");
        let db = dir.join("a.redb");
        prefs::save_string_to(&db, "appearance", r#"{"glass":80}"#).unwrap();
        for bad in [
            "{not json",
            r#"{"app":"other","version":1,"settings":{"appearance":"{}"}}"#,
            r#"{"app":"hightv","version":2,"settings":{"appearance":"{}"}}"#,
            r#"{"app":"hightv","version":1,"settings":{}}"#,
            r#"{"app":"hightv","version":1,"settings":{"appearance":"{}","launcher":"{oops"}}"#,
            r#"{"app":"hightv","version":1,"settings":{"live":"[]"}}"#,
        ] {
            assert!(import_backup(&db, bad).is_err(), "{bad}");
            assert_eq!(
                load(&db, "appearance").as_deref(),
                Some(r#"{"glass":80}"#),
                "{bad}"
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
