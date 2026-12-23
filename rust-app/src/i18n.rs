//! English is the only UI language. Strings built in Rust go through [`t`],
//! which looks them up in the `ui/strings.slint` table; every key maps to
//! itself, so the calls read as plain English with `{}` holes to fill.

use crate::{AppWindow, Strings};
use slint::ComponentHandle;
use std::cell::RefCell;

thread_local! {
    static WINDOW: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
}

/// Translate through `ui` from now on, on this (the UI) thread.
pub fn attach(ui: &AppWindow) {
    WINDOW.with_borrow_mut(|window| *window = Some(ui.as_weak()));
}

/// `english` in the selected language. It comes back unchanged without a
/// catalog entry, without a window, and off the UI thread.
pub fn t(english: &str) -> String {
    lookup(english, "", "")
}

/// [`t`] for a key with one `{}`.
pub fn t1(english: &str, a: impl std::fmt::Display) -> String {
    lookup(english, &a.to_string(), "")
}

/// [`t`] for a key with two `{}`.
pub fn t2(english: &str, a: impl std::fmt::Display, b: impl std::fmt::Display) -> String {
    lookup(english, &a.to_string(), &b.to_string())
}

fn lookup(key: &str, a: &str, b: &str) -> String {
    if key.is_empty() {
        return String::new();
    }
    WINDOW
        .with_borrow(|window| window.as_ref().and_then(slint::Weak::upgrade))
        .map_or_else(
            || fill(key, a, b),
            |ui| {
                let text = ui.global::<Strings>().invoke_tr(key.into(), a.into(), b.into());
                // An unknown key returns itself, placeholders and all.
                if text == key {
                    fill(key, a, b)
                } else {
                    text.into()
                }
            },
        )
}

fn fill(key: &str, a: &str, b: &str) -> String {
    let mut parts = key.split("{}");
    let mut text = parts.next().unwrap_or_default().to_string();
    for (part, value) in parts.zip([a, b]) {
        text.push_str(value);
        text.push_str(part);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn rust_strings_translate_and_unknown_keys_fall_back() {
        // Without a window every key is the English text.
        assert_eq!(t1("{} days left", 3), "3 days left");

        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        attach(&ui);
        assert_eq!(t("Live TV"), "Live TV");
        assert_eq!(t("Settings"), "Settings");
        assert_eq!(t2("{}% of {}", 98, 2026), "98% of 2026");
        assert_eq!(t("BBC News"), "BBC News");
        assert_eq!(t2("{} of {} (untranslated)", 1, 2), "1 of 2 (untranslated)");
        assert_eq!(t(""), "");
    }

    /// Keys reach the table through variables too, so a typo would silently
    /// stay English: every literal in a `t()` call must have its line.
    #[test]
    fn every_literal_key_is_in_the_table() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let table = std::fs::read_to_string(root.join("ui/strings.slint")).unwrap();
        let mut checked = 0;
        for entry in std::fs::read_dir(root.join("src")).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with("i18n.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            for call in ["i18n::t(\"", "i18n::t1(\"", "i18n::t2(\""] {
                for rest in source.split(call).skip(1) {
                    let key = &rest[..rest.find('"').unwrap()];
                    assert!(table.contains(&format!("key == \"{key}\")")), "{path:?}: {key:?}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 50, "the scan found only {checked}");
        let dynamic = crate::menu_entries()
            .into_iter()
            .flat_map(|(_, items)| items.into_iter().map(|(label, _)| label))
            .chain(menu_entries_tabs())
            .chain((0..100).map(crate::weather::describe))
            .chain((1..=12).map(crate::home::month_name));
        for key in dynamic {
            assert!(table.contains(&format!("key == \"{key}\")")), "{key:?}");
        }
    }

    /// The tab labels go through `i18n::t` like the item labels.
    fn menu_entries_tabs() -> Vec<&'static str> {
        crate::menu_entries().into_iter().map(|(tab, _)| tab).collect()
    }
}
