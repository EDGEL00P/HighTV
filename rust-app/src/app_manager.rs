//! The app manager screen (hide, rename / icon, folders): builds its rows from
//! the installed apps and the launcher settings, applies the user's edits, and
//! owns the name / URL entry panel. The screen only draws and moves focus.

use crate::i18n;
use std::sync::{Arc, Mutex};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::launcher::{ICON_URL_MAX, LauncherSettings, NAME_MAX};
use crate::{AppWindow, ManagerRow, edit_key_draft, publish_apps};

/// The installed apps as (package, system label), in display order.
type Apps = Arc<Mutex<Vec<(String, String)>>>;
type Settings = Arc<Mutex<LauncherSettings>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Hide,
    Rename,
    Folders,
    /// One folder's name, deletion and members.
    Folder(usize),
}

/// What the entry panel is typing, carried as its `app-entry-target` string.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    Rename(String),
    Icon(String),
    NewFolder,
    RenameFolder(usize),
}

impl Target {
    fn parse(raw: &str) -> Option<Self> {
        if raw == "folder-new" {
            return Some(Self::NewFolder);
        }
        let (kind, rest) = raw.split_once(':')?;
        match kind {
            "rename" => Some(Self::Rename(rest.into())),
            "icon" => Some(Self::Icon(rest.into())),
            "folder-rename" => rest.parse().ok().map(Self::RenameFolder),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Row {
    id: String,
    label: String,
    value: String,
    /// The first OK only arms the row.
    confirm: bool,
}

fn row(id: impl Into<String>, label: impl Into<String>, value: impl Into<String>) -> Row {
    Row {
        id: id.into(),
        label: label.into(),
        value: value.into(),
        confirm: false,
    }
}

fn rows(mode: Mode, apps: &[(String, String)], settings: &LauncherSettings) -> Vec<Row> {
    match mode {
        Mode::Hide => apps
            .iter()
            .map(|(package, label)| {
                let state = if settings.is_hidden(package) {
                    "Hidden"
                } else {
                    "Shown"
                };
                row(
                    package,
                    settings.display_label(package, label),
                    i18n::t(state),
                )
            })
            .collect(),
        Mode::Rename => apps
            .iter()
            .map(|(package, label)| {
                let value = match (
                    settings.renamed.contains_key(package),
                    settings.custom_icons.contains_key(package),
                ) {
                    (true, true) => "Name, icon",
                    (true, false) => "Name",
                    (false, true) => "Icon",
                    (false, false) => "",
                };
                row(
                    package,
                    settings.display_label(package, label),
                    i18n::t(value),
                )
            })
            .collect(),
        Mode::Folders => std::iter::once(row("new", i18n::t("Create folder"), ""))
            .chain(settings.folders.iter().enumerate().map(|(index, folder)| {
                let installed = apps
                    .iter()
                    .filter(|(package, _)| folder.packages.contains(package))
                    .count();
                let count = if installed == 1 {
                    i18n::t("1 app")
                } else {
                    i18n::t1("{} apps", installed)
                };
                row(index.to_string(), &folder.name, count)
            }))
            .collect(),
        Mode::Folder(index) => {
            let Some(folder) = settings.folders.get(index) else {
                return Vec::new();
            };
            let mut delete = row(
                "delete",
                i18n::t("Delete folder"),
                i18n::t("Apps return to the grid"),
            );
            delete.confirm = true;
            [
                row("rename", i18n::t("Rename folder"), &folder.name),
                delete,
            ]
            .into_iter()
            .chain(apps.iter().map(|(package, label)| {
                let value = if folder.packages.contains(package) {
                    "On"
                } else {
                    "Off"
                };
                row(
                    package,
                    settings.display_label(package, label),
                    i18n::t(value),
                )
            }))
            .collect()
        }
    }
}

/// What OK on a row asks for.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// The settings changed: save and republish.
    Changed,
    /// Open the entry panel with this target and starting text.
    Entry(String, String),
    Open(Mode),
    Nothing,
}

/// `action` is the pill of a two-action row (rename mode: 0 name, 1 icon).
fn activate(mode: &Mode, id: &str, action: i32, settings: &mut LauncherSettings) -> Outcome {
    match *mode {
        Mode::Hide => {
            settings.toggle_hidden(id);
            Outcome::Changed
        }
        Mode::Rename if action == 1 => {
            let url = settings.custom_icons.get(id).cloned().unwrap_or_default();
            Outcome::Entry(format!("icon:{id}"), url)
        }
        Mode::Rename => {
            let name = settings.renamed.get(id).cloned().unwrap_or_default();
            Outcome::Entry(format!("rename:{id}"), name)
        }
        Mode::Folders if id == "new" => Outcome::Entry("folder-new".into(), String::new()),
        Mode::Folders => match id.parse() {
            Ok(index) if index < settings.folders.len() => Outcome::Open(Mode::Folder(index)),
            _ => Outcome::Nothing,
        },
        Mode::Folder(index) => match id {
            "rename" => match settings.folders.get(index) {
                Some(folder) => {
                    Outcome::Entry(format!("folder-rename:{index}"), folder.name.clone())
                }
                None => Outcome::Nothing,
            },
            "delete" => {
                settings.delete_folder(index);
                Outcome::Changed
            }
            package => {
                settings.toggle_folder_member(index, package);
                Outcome::Changed
            }
        },
    }
}

/// Apply a submitted entry; a new folder opens so apps can be added at once.
fn submit(
    target: &str,
    draft: &str,
    settings: &mut LauncherSettings,
) -> Result<Option<Mode>, String> {
    match Target::parse(target).ok_or("Nothing to edit")? {
        Target::Rename(package) => settings.set_rename(&package, draft),
        Target::Icon(package) => settings.set_icon_url(&package, draft)?,
        Target::NewFolder => return settings.create_folder(draft).map(|i| Some(Mode::Folder(i))),
        Target::RenameFolder(index) => settings.rename_folder(index, draft)?,
    }
    Ok(None)
}

#[derive(Clone)]
pub struct Manager {
    apps: Apps,
    settings: Settings,
    mode: Arc<Mutex<Mode>>,
    /// The open entry panel's target string.
    target: Arc<Mutex<String>>,
    draft: Arc<Mutex<String>>,
}

impl Manager {
    pub fn new(apps: &Apps, settings: &Settings) -> Self {
        Self {
            apps: Arc::clone(apps),
            settings: Arc::clone(settings),
            mode: Arc::default(),
            target: Arc::default(),
            draft: Arc::default(),
        }
    }

    /// Push the current mode's rows and state. Also called when the app list
    /// lands, so an already open screen leaves its loading state.
    pub fn publish(&self, ui: &AppWindow) {
        let mode = *self
            .mode
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Cache before settings, the order every holder of both uses.
        let apps = self
            .apps
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let apps_state = ui.get_apps_state();
        // Not the grid's "empty": with every app hidden they must stay listed.
        let state = if apps_state == "loading" || apps_state == "error" {
            apps_state
        } else if apps.is_empty() {
            "empty".into()
        } else {
            "content".into()
        };
        let title = match mode {
            Mode::Hide => i18n::t("Hide apps"),
            Mode::Rename => i18n::t("Rename apps"),
            Mode::Folders => i18n::t("Folders"),
            Mode::Folder(index) => settings
                .folders
                .get(index)
                .map_or_else(String::new, |folder| folder.name.clone()),
        };
        let model: Vec<ManagerRow> = rows(mode, &apps, &settings)
            .into_iter()
            .map(|row| ManagerRow {
                id: row.id.into(),
                label: row.label.into(),
                value: row.value.into(),
                confirm: row.confirm,
            })
            .collect();
        ui.set_app_manager_title(title.into());
        ui.set_app_manager_dual(mode == Mode::Rename);
        ui.set_app_manager_nested(matches!(mode, Mode::Folder(_)));
        ui.set_app_manager_rows(ModelRc::new(VecModel::from(model)));
        ui.set_app_manager_state(state);
    }

    fn show_mode(&self, ui: &AppWindow, mode: Mode, focus: usize) {
        *self
            .mode
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = mode;
        self.publish(ui);
        ui.set_app_manager_focus(focus as i32);
    }

    /// Save, then refresh the grid and this screen.
    fn commit(&self, ui: &AppWindow) {
        let saved = {
            let apps = self
                .apps
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let settings = self
                .settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let saved = settings.save();
            publish_apps(ui, &apps, &settings);
            saved
        };
        self.publish(ui);
        if let Err(error) = saved {
            log::warn!("apps: save failed: {error}");
            ui.set_app_manager_error(error.into());
            ui.set_app_manager_state("error".into());
        }
    }

    fn show_draft(ui: &AppWindow, draft: &str) {
        ui.set_app_entry_text(draft.into());
        ui.set_app_entry_error("".into());
    }

    fn open_entry(&self, ui: &AppWindow, target: String, start: &str) {
        let (prompt, is_icon) = match Target::parse(&target) {
            Some(Target::Icon(_)) => ("Type an image URL (empty restores the app's icon)", true),
            Some(Target::Rename(_)) => ("Type a name (empty restores the original)", false),
            _ => ("Type the folder name", false),
        };
        *self
            .target
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = target;
        Self::show_draft(ui, start);
        ui.set_app_entry_prompt(i18n::t(prompt).into());
        ui.set_app_entry_is_icon(is_icon);
        ui.set_app_entry(true);
    }

    pub fn wire(&self, ui: &AppWindow) {
        {
            let weak = ui.as_weak();
            let this = self.clone();
            ui.on_app_manager_open(move |mode: SharedString| {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let mode = match mode.as_str() {
                    "rename" => Mode::Rename,
                    "folders" => Mode::Folders,
                    _ => Mode::Hide,
                };
                ui.set_app_entry(false);
                ui.set_app_manager_error("".into());
                this.show_mode(&ui, mode, 0);
            });
        }
        {
            let weak = ui.as_weak();
            let this = self.clone();
            ui.on_app_manager_activate(move |id, action| {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let mode = *this
                    .mode
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let outcome = activate(
                    &mode,
                    &id,
                    action,
                    &mut this
                        .settings
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()),
                );
                match outcome {
                    Outcome::Changed => {
                        if id == "delete" && matches!(mode, Mode::Folder(_)) {
                            *this
                                .mode
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Mode::Folders;
                            ui.set_app_manager_focus(0);
                        }
                        this.commit(&ui);
                    }
                    Outcome::Entry(target, start) => {
                        *this
                            .draft
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = start.clone();
                        this.open_entry(&ui, target, &start);
                    }
                    Outcome::Open(mode) => this.show_mode(&ui, mode, 0),
                    Outcome::Nothing => {}
                }
            });
        }
        {
            let weak = ui.as_weak();
            let this = self.clone();
            ui.on_app_manager_up(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let mode = *this
                    .mode
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Mode::Folder(index) = mode {
                    // Row 0 of the list is "Create folder".
                    this.show_mode(&ui, Mode::Folders, index + 1);
                }
            });
        }
        {
            let weak = ui.as_weak();
            let this = self.clone();
            ui.on_app_manager_retry(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                if ui.get_apps_state() == "error" {
                    ui.invoke_retry_apps();
                    this.publish(&ui);
                    return;
                }
                // A failed save: the edit is still in memory, write it again.
                this.commit(&ui);
            });
        }
        {
            let weak = ui.as_weak();
            let this = self.clone();
            ui.on_app_entry_key(move |key| {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let max = if this
                    .target
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .starts_with("icon:")
                {
                    ICON_URL_MAX
                } else {
                    NAME_MAX
                };
                let mut draft = this
                    .draft
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                edit_key_draft(&mut draft, &key, max);
                Self::show_draft(&ui, &draft);
            });
        }
        {
            let weak = ui.as_weak();
            let this = self.clone();
            ui.on_app_entry_submit(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let target = this
                    .target
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                let typed = this
                    .draft
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                let result = submit(
                    &target,
                    &typed,
                    &mut this
                        .settings
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()),
                );
                match result {
                    Err(error) => ui.set_app_entry_error(i18n::t(&error).into()),
                    Ok(next) => {
                        ui.set_app_entry(false);
                        if let Some(mode) = next {
                            *this
                                .mode
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner()) = mode;
                            ui.set_app_manager_focus(0);
                        }
                        this.commit(&ui);
                    }
                }
            });
        }
        let weak = ui.as_weak();
        ui.on_app_entry_cancel(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_app_entry(false);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps() -> Vec<(String, String)> {
        vec![("a".into(), "Alpha".into()), ("b".into(), "Beta".into())]
    }

    fn pairs(rows: &[Row]) -> Vec<(&str, &str)> {
        rows.iter()
            .map(|r| (r.label.as_str(), r.value.as_str()))
            .collect()
    }

    #[test]
    fn hide_rows_list_every_app_and_toggle() {
        let mut settings = LauncherSettings::default();
        assert_eq!(
            activate(&Mode::Hide, "a", 0, &mut settings),
            Outcome::Changed
        );
        assert_eq!(
            pairs(&rows(Mode::Hide, &apps(), &settings)),
            [("Alpha", "Hidden"), ("Beta", "Shown")]
        );
        activate(&Mode::Hide, "a", 0, &mut settings);
        assert!(settings.hidden.is_empty());
    }

    #[test]
    fn rename_rows_open_the_entry_for_the_chosen_action() {
        let mut settings = LauncherSettings::default();
        assert_eq!(
            activate(&Mode::Rename, "a", 0, &mut settings),
            Outcome::Entry("rename:a".into(), String::new())
        );
        assert_eq!(submit("rename:a", "Tele", &mut settings), Ok(None));
        assert_eq!(submit("icon:a", "x.test/i.png", &mut settings), Ok(None));
        assert_eq!(
            activate(&Mode::Rename, "a", 1, &mut settings),
            Outcome::Entry("icon:a".into(), "https://x.test/i.png".into())
        );
        assert_eq!(
            pairs(&rows(Mode::Rename, &apps(), &settings)),
            [("Tele", "Name, icon"), ("Beta", "")]
        );
        assert!(submit("icon:a", "http://x.test/i.png", &mut settings).is_err());
        assert!(submit("bogus", "x", &mut settings).is_err());
    }

    #[test]
    fn folder_flow_creates_fills_and_deletes() {
        let mut settings = LauncherSettings::default();
        assert!(submit("folder-new", " ", &mut settings).is_err());
        assert_eq!(
            submit("folder-new", "Fun", &mut settings),
            Ok(Some(Mode::Folder(0)))
        );
        let mode = Mode::Folder(0);
        assert_eq!(activate(&mode, "b", 0, &mut settings), Outcome::Changed);
        let detail = rows(mode, &apps(), &settings);
        assert_eq!(
            pairs(&detail),
            [
                ("Rename folder", "Fun"),
                ("Delete folder", "Apps return to the grid"),
                ("Alpha", "Off"),
                ("Beta", "On")
            ]
        );
        assert!(detail[1].confirm);
        assert_eq!(
            pairs(&rows(Mode::Folders, &apps(), &settings)),
            [("Create folder", ""), ("Fun", "1 app")]
        );
        assert_eq!(
            activate(&Mode::Folders, "0", 0, &mut settings),
            Outcome::Open(mode)
        );
        assert_eq!(submit("folder-rename:0", "Joy", &mut settings), Ok(None));
        assert_eq!(settings.folders[0].name, "Joy");
        assert_eq!(
            activate(&mode, "delete", 0, &mut settings),
            Outcome::Changed
        );
        assert!(settings.folders.is_empty());
        assert!(rows(mode, &apps(), &settings).is_empty());
    }
}
