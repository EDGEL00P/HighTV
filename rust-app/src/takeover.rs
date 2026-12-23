//! Launcher takeover: the opt-in switches read by `HomeInterceptor.java` and
//! `BootReceiver.java`. Everything defaults to off.
//!
//! Escape hatch if HighTV will not let go of HOME: system Settings →
//! Accessibility → HighTV → Off, or
//! `adb shell settings put secure enabled_accessibility_services ""`
//! (this disables every accessibility service).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Takeover {
    /// Start HighTV when HOME is pressed.
    pub override_home: bool,
    pub start_on_boot: bool,
    /// Also react when the stock launcher's window appears.
    pub enhanced: bool,
}

impl Takeover {
    /// The `hightv_flags` SharedPreferences names the Java side reads.
    #[cfg(any(target_os = "android", test))]
    pub fn flags(&self) -> [(&'static str, bool); 3] {
        [
            ("takeover", self.override_home),
            ("boot", self.start_on_boot),
            ("enhanced", self.enhanced),
        ]
    }

    /// Flip one Settings row. `false` = not a takeover row.
    pub fn toggle(&mut self, id: &str) -> bool {
        let flag = match id {
            "takeover-home" => &mut self.override_home,
            "takeover-boot" => &mut self.start_on_boot,
            "takeover-enhanced" => &mut self.enhanced,
            _ => return false,
        };
        *flag = !*flag;
        true
    }

    /// Mirror the switches to the Java side.
    pub fn sync(&self) {
        #[cfg(target_os = "android")]
        for (name, value) in self.flags() {
            crate::android::set_flag(name, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_row_drives_exactly_its_flag_and_all_default_off() {
        assert!(Takeover::default().flags().iter().all(|(_, on)| !on));
        for (id, flag) in [
            ("takeover-home", "takeover"),
            ("takeover-boot", "boot"),
            ("takeover-enhanced", "enhanced"),
        ] {
            let mut t = Takeover::default();
            assert!(t.toggle(id));
            let on: Vec<_> = t.flags().iter().filter(|f| f.1).map(|f| f.0).collect();
            assert_eq!(on, [flag], "{id}");
            assert!(t.toggle(id));
            assert_eq!(t, Takeover::default());
        }
        assert!(!Takeover::default().toggle("takeover-open"));
    }
}
