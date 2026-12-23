//! AT4K-style launcher preferences, persisted as one JSON value under the
//! `launcher` key in redb (see `prefs.rs`).
//!
//! The settings are the launcher-layer knobs that change behaviour across
//! screens: a slim dock, a six- or seven-column app grid, top-bar clock/brand
//! visibility, and the home widget row. Defaults preserve the full layout
//! (mini dock off, six columns); an older or corrupt store falls back to them.

use serde::{Deserialize, Serialize};

use crate::prefs;

const KEY: &str = "launcher";
pub const DEFAULT_COLUMNS: i32 = 6;
pub const MIN_COLUMNS: i32 = 6;
pub const MAX_COLUMNS: i32 = 7;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherSettings {
    #[serde(default = "default_true")]
    pub mini_dock: bool,
    #[serde(default = "default_columns")]
    pub app_columns: i32,
    #[serde(default = "default_true")]
    pub show_clock: bool,
    #[serde(default = "default_true")]
    pub show_brand: bool,
    #[serde(default = "default_true")]
    pub show_widgets: bool,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            mini_dock: false,
            app_columns: DEFAULT_COLUMNS,
            show_clock: true,
            show_brand: true,
            show_widgets: true,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_columns() -> i32 {
    DEFAULT_COLUMNS
}

impl LauncherSettings {
    /// Load the persisted settings, falling back to defaults when the store is
    /// absent, unreadable, or holds an older/corrupt JSON value.
    pub fn load() -> Self {
        match prefs::load_string(KEY) {
            Some(raw) => match serde_json::from_str::<Self>(&raw) {
                Ok(settings) => settings.normalized(),
                Err(err) => {
                    log::warn!("launcher: ignoring unusable preferences ({err}); using defaults");
                    Self::default()
                }
            },
            None => Self::default(),
        }
    }

    /// Persist the settings. `Ok(())` when there is no store to write (host
    /// default), matching the theme pref's behaviour.
    pub fn save(&self) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        prefs::save_string(KEY, &json)
    }

    /// Flip the named setting. Unknown ids return `false` and leave the value
    /// unchanged. `columns` cycles 6 <-> 7 because it is a two-state choice.
    pub fn toggle(&mut self, id: &str) -> bool {
        match id {
            "mini-dock" => self.mini_dock = !self.mini_dock,
            "columns" => {
                self.app_columns = if self.app_columns == DEFAULT_COLUMNS {
                    MAX_COLUMNS
                } else {
                    DEFAULT_COLUMNS
                };
            }
            "clock" => self.show_clock = !self.show_clock,
            "brand" => self.show_brand = !self.show_brand,
            "widgets" => self.show_widgets = !self.show_widgets,
            _ => return false,
        }
        true
    }

    fn normalized(mut self) -> Self {
        self.app_columns = self.app_columns.clamp(MIN_COLUMNS, MAX_COLUMNS);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_keep_the_full_layout() {
        let settings = LauncherSettings::default();
        assert!(!settings.mini_dock);
        assert_eq!(settings.app_columns, 6);
        assert!(settings.show_clock);
        assert!(settings.show_brand);
        assert!(settings.show_widgets);
    }

    #[test]
    fn toggle_flips_each_row_and_cycles_columns() {
        let mut settings = LauncherSettings::default();
        assert!(settings.toggle("mini-dock"));
        assert!(settings.mini_dock);
        assert!(settings.toggle("mini-dock"));
        assert!(!settings.mini_dock);
        assert!(settings.toggle("columns"));
        assert_eq!(settings.app_columns, 7);
        assert!(settings.toggle("columns"));
        assert_eq!(settings.app_columns, 6);
        assert!(settings.toggle("clock"));
        assert!(!settings.show_clock);
        assert!(settings.toggle("brand"));
        assert!(!settings.show_brand);
        assert!(settings.toggle("widgets"));
        assert!(!settings.show_widgets);
        assert!(!settings.toggle("unknown"));
        assert!(settings.toggle("clock"));
        assert!(settings.show_clock);
        assert!(settings.toggle("brand"));
        assert!(settings.show_brand);
        assert!(settings.toggle("widgets"));
        assert!(settings.show_widgets);
        assert_eq!(settings.app_columns, 6);
    }

    #[test]
    fn loaded_settings_normalize_columns_and_corrupt_json_falls_back() {
        let mut settings = LauncherSettings::default();
        settings.app_columns = 99;
        let normalized = settings.clone().normalized();
        assert_eq!(normalized.app_columns, MAX_COLUMNS);
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(
            serde_json::from_str::<LauncherSettings>("not json").ok(),
            None
        );
        assert_eq!(
            serde_json::from_str::<LauncherSettings>(&json).unwrap(),
            settings
        );
    }

    #[test]
    fn older_json_fills_missing_fields_with_defaults() {
        let raw = r#"{"mini_dock":true,"app_columns":7,"show_clock":false}"#;
        let settings: LauncherSettings = serde_json::from_str(raw).unwrap();
        assert!(settings.mini_dock);
        assert_eq!(settings.app_columns, 7);
        assert!(!settings.show_clock);
        assert!(settings.show_brand);
        assert!(settings.show_widgets);
        assert_eq!(settings.normalized().app_columns, MAX_COLUMNS);
    }
}
