//! AT4K-style launcher preferences, persisted as one JSON value under the
//! `launcher` key in redb (see `prefs.rs`).
//!
//! The settings are the launcher-layer knobs that change behaviour across
//! screens: a slim dock, the app grid (5-7 columns, mini tiles), top-bar
//! clock/brand visibility, the home widget row, and the user's app
//! organisation (order, hidden apps, names, icons, folders). Defaults preserve
//! the full layout (mini dock off, six columns); an older or corrupt store
//! falls back to them.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::widgets::{self, WidgetSlot};
use crate::{prefs, wallpaper};

const KEY: &str = "launcher";
const DEFAULT_COLUMNS: i32 = 6;
const MIN_COLUMNS: i32 = 5;
const MAX_COLUMNS: i32 = 7;
/// Longest app or folder name, in characters.
pub const NAME_MAX: usize = 40;
/// Longest custom icon URL, in bytes.
pub const ICON_URL_MAX: usize = 512;
const MAX_FOLDERS: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub name: String,
    #[serde(default)]
    pub packages: Vec<String>,
}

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
    /// Apps grid tiles at ~70% size.
    #[serde(default)]
    pub mini_mode: bool,
    /// Packages kept off the Apps grid.
    #[serde(default)]
    pub hidden: Vec<String>,
    /// Package -> the user's display name.
    #[serde(default)]
    pub renamed: BTreeMap<String, String>,
    /// Package -> https image URL drawn instead of the launcher icon.
    #[serde(default)]
    pub custom_icons: BTreeMap<String, String>,
    #[serde(default)]
    pub folders: Vec<Folder>,
    /// The home widget column; a slot without an entry is empty.
    #[serde(default = "widgets::default_slots")]
    pub widgets: Vec<WidgetSlot>,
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
            mini_mode: false,
            hidden: Vec::new(),
            renamed: BTreeMap::new(),
            custom_icons: BTreeMap::new(),
            folders: Vec::new(),
            widgets: widgets::default_slots(),
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_columns() -> i32 {
    DEFAULT_COLUMNS
}

/// One installed app as the grid draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridApp {
    pub package: String,
    pub label: String,
    pub icon_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GridTile {
    App(GridApp),
    Folder { name: String, members: Vec<GridApp> },
}

/// A trimmed name of at most `NAME_MAX` characters.
fn clean_name(name: &str) -> String {
    let cut: String = name.trim().chars().take(NAME_MAX).collect();
    cut.trim_end().to_string()
}

fn is_icon_url(url: &str) -> bool {
    url.len() <= ICON_URL_MAX && wallpaper::is_https(url)
}

impl LauncherSettings {
    /// Load the persisted settings, falling back to defaults when the store is
    /// absent, unreadable, or holds an older/corrupt JSON value.
    pub fn load() -> Self {
        match prefs::load_string(KEY) {
            Some(raw) => Self::parse(&raw),
            None => Self::default(),
        }
    }

    /// Read a stored JSON value, sanitized.
    fn parse(raw: &str) -> Self {
        match serde_json::from_str::<Self>(raw) {
            Ok(settings) => settings.normalized(),
            Err(err) => {
                log::warn!("launcher: ignoring unusable preferences ({err}); using defaults");
                Self::default()
            }
        }
    }

    /// Persist the settings. `Ok(())` when there is no store to write (host
    /// default), matching the theme pref's behaviour.
    pub fn save(&self) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        prefs::save_string(KEY, &json)
    }

    /// Flip the named setting. Unknown ids return `false` and leave the value
    /// unchanged. `columns` cycles 5 -> 6 -> 7 -> 5.
    pub fn toggle(&mut self, id: &str) -> bool {
        match id {
            "mini-dock" => self.mini_dock = !self.mini_dock,
            "columns" => {
                self.app_columns = if self.app_columns >= MAX_COLUMNS {
                    MIN_COLUMNS
                } else {
                    self.app_columns + 1
                };
            }
            "mini-mode" => self.mini_mode = !self.mini_mode,
            "clock" => self.show_clock = !self.show_clock,
            "brand" => self.show_brand = !self.show_brand,
            "widgets" => self.show_widgets = !self.show_widgets,
            _ => return widgets::edit(&mut self.widgets, id),
        }
        true
    }

    /// Clamp and clean whatever the store (or an imported file) holds.
    fn normalized(mut self) -> Self {
        self.app_columns = self.app_columns.clamp(MIN_COLUMNS, MAX_COLUMNS);
        let mut seen = HashSet::new();
        self.hidden
            .retain(|package| !package.is_empty() && seen.insert(package.clone()));
        self.renamed.retain(|package, name| {
            *name = clean_name(name);
            !package.is_empty() && !name.is_empty()
        });
        self.custom_icons
            .retain(|package, url| !package.is_empty() && is_icon_url(url));
        // An app belongs to at most one folder.
        let mut taken = HashSet::new();
        self.folders.retain_mut(|folder| {
            folder.name = clean_name(&folder.name);
            folder
                .packages
                .retain(|package| !package.is_empty() && taken.insert(package.clone()));
            !folder.name.is_empty()
        });
        self.folders.truncate(MAX_FOLDERS);
        widgets::sanitize(&mut self.widgets);
        self
    }

    /// Order the app list the way the user arranged it: packages named in
    /// `app_order` keep that sequence, everything else follows in the order
    /// the list arrived in (PackageManager). Duplicate `app_order` entries
    /// and packages that are no longer installed are ignored.
    pub fn apply_order(&self, apps: Vec<(String, String)>) -> Vec<(String, String)> {
        let mut remaining = apps;
        let mut ordered = Vec::with_capacity(remaining.len());
        let mut seen = HashSet::new();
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

    /// The user's name for an app, else the system one.
    pub fn display_label<'a>(&'a self, package: &str, system: &'a str) -> &'a str {
        self.renamed.get(package).map_or(system, String::as_str)
    }

    fn grid_app(&self, package: &str, label: &str) -> GridApp {
        GridApp {
            package: package.to_string(),
            label: self.display_label(package, label).to_string(),
            icon_url: self.custom_icons.get(package).cloned(),
        }
    }

    pub fn is_hidden(&self, package: &str) -> bool {
        self.hidden.iter().any(|p| p == package)
    }

    /// The Apps grid for the installed `apps` (in display order): folders
    /// first, then the apps outside them. Hidden apps appear nowhere, and a
    /// folder with nothing to show is left out.
    pub fn grid(&self, apps: &[(String, String)]) -> Vec<GridTile> {
        let visible: Vec<&(String, String)> =
            apps.iter().filter(|(pkg, _)| !self.is_hidden(pkg)).collect();
        let mut grouped = HashSet::new();
        let mut tiles = Vec::new();
        for folder in &self.folders {
            let members: Vec<GridApp> = visible
                .iter()
                .filter(|(pkg, _)| folder.packages.contains(pkg))
                .map(|(pkg, label)| self.grid_app(pkg, label))
                .collect();
            grouped.extend(folder.packages.iter());
            if !members.is_empty() {
                tiles.push(GridTile::Folder {
                    name: folder.name.clone(),
                    members,
                });
            }
        }
        tiles.extend(
            visible
                .iter()
                .filter(|(pkg, _)| !grouped.contains(pkg))
                .map(|(pkg, label)| GridTile::App(self.grid_app(pkg, label))),
        );
        tiles
    }

    /// Move mode: swap `package` with the app drawn at grid slot `target`.
    /// Folder tiles do not move.
    pub fn move_on_grid(
        &self,
        apps: &mut [(String, String)],
        package: &str,
        target: usize,
    ) -> bool {
        let Some(GridTile::App(other)) = self.grid(apps).into_iter().nth(target) else {
            return false;
        };
        let Some(position) = apps.iter().position(|(pkg, _)| *pkg == other.package) else {
            return false;
        };
        Self::swap_to(apps, package, position)
    }

    pub fn toggle_hidden(&mut self, package: &str) {
        if self.is_hidden(package) {
            self.hidden.retain(|p| p != package);
        } else {
            self.hidden.push(package.to_string());
        }
    }

    /// An empty name restores the system one.
    pub fn set_rename(&mut self, package: &str, name: &str) {
        let name = clean_name(name);
        if name.is_empty() {
            self.renamed.remove(package);
        } else {
            self.renamed.insert(package.to_string(), name);
        }
    }

    /// An empty entry restores the launcher icon; a bare host gets https.
    pub fn set_icon_url(&mut self, package: &str, draft: &str) -> Result<(), String> {
        let draft = draft.trim();
        if draft.is_empty() || draft == "https://" {
            self.custom_icons.remove(package);
            return Ok(());
        }
        let url = if draft.contains("://") {
            draft.to_string()
        } else {
            format!("https://{draft}")
        };
        if !is_icon_url(&url) {
            return Err("Enter an HTTPS image URL".into());
        }
        self.custom_icons.insert(package.to_string(), url);
        Ok(())
    }

    pub fn create_folder(&mut self, name: &str) -> Result<usize, String> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err("Enter a folder name".into());
        }
        if self.folders.len() >= MAX_FOLDERS {
            return Err("Too many folders".into());
        }
        self.folders.push(Folder {
            name,
            packages: Vec::new(),
        });
        Ok(self.folders.len() - 1)
    }

    pub fn rename_folder(&mut self, index: usize, name: &str) -> Result<(), String> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err("Enter a folder name".into());
        }
        let folder = self.folders.get_mut(index).ok_or("No such folder")?;
        folder.name = name;
        Ok(())
    }

    /// The folder's apps return to the grid.
    pub fn delete_folder(&mut self, index: usize) {
        if index < self.folders.len() {
            self.folders.remove(index);
        }
    }

    /// Put an app into a folder (leaving any other) or take it out.
    pub fn toggle_folder_member(&mut self, index: usize, package: &str) {
        let Some(folder) = self.folders.get(index) else {
            return;
        };
        let member = folder.packages.iter().any(|p| p == package);
        for folder in &mut self.folders {
            folder.packages.retain(|p| p != package);
        }
        if !member {
            self.folders[index].packages.push(package.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps(names: &[&str]) -> Vec<(String, String)> {
        names
            .iter()
            .map(|n| (n.to_string(), n.to_uppercase()))
            .collect()
    }

    fn describe(tiles: &[GridTile]) -> Vec<String> {
        tiles
            .iter()
            .map(|tile| match tile {
                GridTile::App(app) => app.label.clone(),
                GridTile::Folder { name, members } => format!(
                    "{name}[{}]",
                    members
                        .iter()
                        .map(|m| m.label.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                ),
            })
            .collect()
    }

    #[test]
    fn defaults_keep_the_full_layout() {
        let settings = LauncherSettings::default();
        assert!(!settings.mini_dock);
        assert_eq!(settings.app_columns, 6);
        assert!(settings.show_clock);
        assert!(settings.show_brand);
        assert!(settings.show_widgets);
        assert!(!settings.mini_mode);
    }

    #[test]
    fn toggle_flips_each_row_and_cycles_columns() {
        let mut settings = LauncherSettings::default();
        assert!(settings.toggle("mini-dock"));
        assert!(settings.mini_dock);
        assert!(settings.toggle("mini-dock"));
        assert!(!settings.mini_dock);
        for expected in [7, 5, 6] {
            assert!(settings.toggle("columns"));
            assert_eq!(settings.app_columns, expected);
        }
        assert!(settings.toggle("mini-mode"));
        assert!(settings.mini_mode);
        assert!(settings.toggle("clock"));
        assert!(!settings.show_clock);
        assert!(settings.toggle("brand"));
        assert!(!settings.show_brand);
        assert!(settings.toggle("widgets"));
        assert!(!settings.show_widgets);
        assert!(!settings.toggle("unknown"));
    }

    #[test]
    fn loaded_settings_normalize_columns_and_corrupt_json_falls_back() {
        for (stored, expected) in [(99, MAX_COLUMNS), (1, MIN_COLUMNS), (5, 5)] {
            let raw = format!(r#"{{"app_columns":{stored}}}"#);
            assert_eq!(LauncherSettings::parse(&raw).app_columns, expected);
        }
        for raw in ["not json", r#"{"hidden":"x"}"#, "[1]"] {
            assert_eq!(LauncherSettings::parse(raw), LauncherSettings::default(), "{raw}");
        }
    }

    #[test]
    fn loading_sanitizes_hand_edited_organisation() {
        let raw = r#"{
            "hidden":["a","","a"],
            "renamed":{"a":"  Alpha  ","b":"   "},
            "custom_icons":{"a":"http://x/i.png","b":"https://x/i.png","c":"file:///x"},
            "folders":[{"name":" ","packages":["a"]},
                       {"name":"One","packages":["b","b",""]},
                       {"name":"Two","packages":["b","c"]}]
        }"#;
        let settings = LauncherSettings::parse(raw);
        assert_eq!(settings.hidden, ["a"]);
        assert_eq!(settings.renamed.len(), 1);
        assert_eq!(settings.renamed["a"], "Alpha");
        assert_eq!(settings.custom_icons.keys().collect::<Vec<_>>(), ["b"]);
        assert_eq!(settings.folders.len(), 2);
        assert_eq!(settings.folders[0].packages, ["b"]);
        assert_eq!(settings.folders[1].packages, ["c"]);
    }

    #[test]
    fn hidden_apps_leave_the_grid_and_come_back() {
        let mut settings = LauncherSettings::default();
        let installed = apps(&["a", "b", "c"]);
        settings.toggle_hidden("b");
        assert_eq!(describe(&settings.grid(&installed)), ["A", "C"]);
        settings.toggle_hidden("b");
        assert_eq!(describe(&settings.grid(&installed)), ["A", "B", "C"]);
    }

    #[test]
    fn rename_applies_and_an_empty_name_restores_the_original() {
        let mut settings = LauncherSettings::default();
        let installed = apps(&["a"]);
        settings.set_rename("a", "  My TV ");
        assert_eq!(describe(&settings.grid(&installed)), ["My TV"]);
        settings.set_rename("a", &"x".repeat(NAME_MAX + 5));
        assert_eq!(settings.renamed["a"].len(), NAME_MAX);
        settings.set_rename("a", " ");
        assert_eq!(describe(&settings.grid(&installed)), ["A"]);
        assert!(settings.renamed.is_empty());
    }

    #[test]
    fn folders_become_one_tile_ahead_of_the_loose_apps() {
        let mut settings = LauncherSettings::default();
        let installed = apps(&["a", "b", "c", "d"]);
        let games = settings.create_folder("Games").unwrap();
        // An empty folder has no tile yet.
        assert_eq!(describe(&settings.grid(&installed)).len(), 4);
        settings.toggle_folder_member(games, "d");
        settings.toggle_folder_member(games, "b");
        assert_eq!(describe(&settings.grid(&installed)), ["Games[B,D]", "A", "C"]);
        // Hidden members stay hidden inside the folder.
        settings.toggle_hidden("b");
        assert_eq!(describe(&settings.grid(&installed)), ["Games[D]", "A", "C"]);
    }

    #[test]
    fn folder_membership_is_exclusive_and_delete_returns_the_apps() {
        let mut settings = LauncherSettings::default();
        let installed = apps(&["a", "b"]);
        let one = settings.create_folder("One").unwrap();
        let two = settings.create_folder("Two").unwrap();
        settings.toggle_folder_member(one, "a");
        settings.toggle_folder_member(two, "a");
        assert!(settings.folders[one].packages.is_empty());
        assert_eq!(settings.folders[two].packages, ["a"]);
        settings.rename_folder(two, "Deux").unwrap();
        assert_eq!(describe(&settings.grid(&installed)), ["Deux[A]", "B"]);
        settings.delete_folder(two);
        assert_eq!(describe(&settings.grid(&installed)), ["A", "B"]);
        assert!(settings.create_folder("  ").is_err());
        assert!(settings.rename_folder(9, "x").is_err());
    }

    #[test]
    fn icon_urls_must_be_https() {
        let mut settings = LauncherSettings::default();
        for bad in [
            "http://example.com/a.png",
            "file:///a.png",
            "https://",
            "https://user@example.com/a.png",
        ] {
            // A bare prefix means "remove", everything else is refused.
            let result = settings.set_icon_url("a", bad);
            assert_eq!(result.is_ok(), bad == "https://", "{bad}");
            assert!(settings.custom_icons.is_empty(), "{bad}");
        }
        settings.set_icon_url("a", "example.com/a.png").unwrap();
        assert_eq!(settings.custom_icons["a"], "https://example.com/a.png");
        let tiles = settings.grid(&apps(&["a"]));
        assert!(matches!(&tiles[0], GridTile::App(app)
            if app.icon_url.as_deref() == Some("https://example.com/a.png")));
        settings.set_icon_url("a", "").unwrap();
        assert!(settings.custom_icons.is_empty());
    }

    #[test]
    fn move_on_grid_swaps_apps_by_slot_and_leaves_folders_and_hidden_alone() {
        let mut settings = LauncherSettings::default();
        let mut installed = apps(&["a", "h", "f", "b"]);
        settings.toggle_hidden("h");
        let folder = settings.create_folder("F").unwrap();
        settings.toggle_folder_member(folder, "f");
        // Grid: F, a, b.
        assert!(!settings.move_on_grid(&mut installed, "a", 0));
        assert!(!settings.move_on_grid(&mut installed, "a", 9));
        assert!(settings.move_on_grid(&mut installed, "a", 2));
        assert_eq!(installed, apps(&["b", "h", "f", "a"]));
    }

    #[test]
    fn older_json_fills_missing_fields_with_defaults() {
        let raw = r#"{"mini_dock":true,"app_columns":7,"show_clock":false}"#;
        let settings = LauncherSettings::parse(raw);
        assert!(settings.mini_dock);
        assert_eq!(settings.app_columns, 7);
        assert!(!settings.show_clock);
        assert!(settings.show_brand);
        assert!(settings.show_widgets);
        assert!(settings.app_order.is_empty());
        assert!(!settings.mini_mode);
        assert!(settings.hidden.is_empty() && settings.folders.is_empty());
    }

    #[test]
    fn apply_order_puts_arranged_apps_first_and_appends_the_rest() {
        let mut settings = LauncherSettings::default();
        settings.record_order(vec!["b".into(), "a".into()]);
        let ordered = settings.apply_order(apps(&["a", "b", "c"]));
        assert_eq!(ordered, apps(&["b", "a", "c"]));
    }

    #[test]
    fn apply_order_drops_stale_and_duplicate_entries() {
        let mut settings = LauncherSettings::default();
        settings.record_order(vec!["gone".into(), "c".into(), "c".into()]);
        let ordered = settings.apply_order(apps(&["a", "c"]));
        assert_eq!(ordered, apps(&["c", "a"]));
    }

    #[test]
    fn swap_to_moves_a_package_and_rejects_noops() {
        let mut list = apps(&["a", "b", "c"]);
        assert!(LauncherSettings::swap_to(&mut list, "a", 2));
        assert_eq!(list, apps(&["c", "b", "a"]));
        assert!(!LauncherSettings::swap_to(&mut list, "missing", 0));
        assert!(!LauncherSettings::swap_to(&mut list, "a", 9));
        assert!(!LauncherSettings::swap_to(&mut list, "a", 2));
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
