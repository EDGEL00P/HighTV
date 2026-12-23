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
    /// User-arranged app order as the full display sequence of package names
    /// (AT4K's app reordering). Empty means PackageManager order. Applied with
    /// `apply_order`, which drops uninstalled packages and duplicates.
    #[serde(default)]
    pub app_order: Vec<String>,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            mini_dock: false,
            app_columns: DEFAULT_COLUMNS,
            show_clock: true,
            show_brand: true,
            show_widgets: true,
            app_order: Vec::new(),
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

    /// Order the app list the way the user arranged it: packages named in
    /// `app_order` keep that sequence, everything else follows in the order
    /// the list arrived in (PackageManager). Duplicate `app_order` entries
    /// and packages that are no longer installed are ignored.
    pub fn apply_order(&self, apps: Vec<(String, String)>) -> Vec<(String, String)> {
        let mut remaining = apps;
        let mut ordered = Vec::with_capacity(remaining.len());
        let mut seen = std::collections::HashSet::new();
        for package in &self.app_order {
            if seen.insert(package.clone()) {
                if let Some(pos) = remaining.iter().position(|(pkg, _)| pkg == package) {
                    ordered.push(remaining.remove(pos));
                }
            }
        }
        ordered.extend(remaining);
        ordered
    }

    /// Persist a fresh display order (the full package sequence after a move).
    pub fn record_order(&mut self, packages: Vec<String>) {
        self.app_order = packages;
    }

    /// Swap the named package with whatever sits at `target` in the display
    /// list. Returns `false` when the package is absent, the target is out of
    /// bounds, or nothing would change — the caller treats that as a no-op so
    /// a stale focus can never reorder anything.
    pub fn swap_to(apps: &mut [(String, String)], package: &str, target: usize) -> bool {
        let Some(from) = apps.iter().position(|(pkg, _)| pkg == package) else {
            return false;
        };
        if target >= apps.len() || target == from {
            return false;
        }
        apps.swap(from, target);
        true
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
        assert!(settings.app_order.is_empty());
        assert_eq!(settings.normalized().app_columns, MAX_COLUMNS);
    }

    #[test]
    fn apply_order_puts_arranged_apps_first_and_appends_the_rest() {
        let mut settings = LauncherSettings::default();
        settings.record_order(vec!["b".into(), "a".into()]);
        let apps = vec![
            ("a".to_string(), "A".to_string()),
            ("b".to_string(), "B".to_string()),
            ("c".to_string(), "C".to_string()),
        ];
        let ordered = settings.apply_order(apps);
        let packages: Vec<&str> = ordered.iter().map(|(pkg, _)| pkg.as_str()).collect();
        assert_eq!(packages, ["b", "a", "c"]);
    }

    #[test]
    fn apply_order_drops_stale_and_duplicate_entries() {
        let mut settings = LauncherSettings::default();
        settings.record_order(vec!["gone".into(), "c".into(), "c".into()]);
        let apps = vec![
            ("a".to_string(), "A".to_string()),
            ("c".to_string(), "C".to_string()),
        ];
        let ordered = settings.apply_order(apps);
        let packages: Vec<&str> = ordered.iter().map(|(pkg, _)| pkg.as_str()).collect();
        assert_eq!(packages, ["c", "a"]);
    }

    #[test]
    fn swap_to_moves_a_package_and_rejects_noops() {
        let mut apps = vec![
            ("a".to_string(), "A".to_string()),
            ("b".to_string(), "B".to_string()),
            ("c".to_string(), "C".to_string()),
        ];
        assert!(LauncherSettings::swap_to(&mut apps, "a", 2));
        let packages: Vec<&str> = apps.iter().map(|(pkg, _)| pkg.as_str()).collect();
        assert_eq!(packages, ["c", "b", "a"]);
        assert!(!LauncherSettings::swap_to(&mut apps, "missing", 0));
        assert!(!LauncherSettings::swap_to(&mut apps, "a", 9));
        assert!(!LauncherSettings::swap_to(&mut apps, "a", 2));
    }

    #[test]
    fn app_order_round_trips_through_json() {
        let mut settings = LauncherSettings::default();
        settings.record_order(vec!["x".into(), "y".into()]);
        let json = serde_json::to_string(&settings).unwrap();
        let loaded: LauncherSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.app_order, vec!["x".to_string(), "y".to_string()]);
    }
}
