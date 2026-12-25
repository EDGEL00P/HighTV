//! The user's look as one value (JSON under the `appearance` key in redb) and
//! the Settings wiring that edits it. `theme.rs` turns it into a palette,
//! `wallpaper.rs` fetches the background image.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::takeover::Takeover;
use crate::theme::{self, AccentId, ThemeId};
use crate::{AccentOption, AppWindow, CustomRole, OptionRow, config, home, i18n, prefs, wallpaper};

const PROVIDERS: [&str; 5] = ["none", "curated", "gradients", "url", "subreddit"];
const DISPLAYS: [&str; 3] = ["cover", "contain", "stretch"];
const OVERLAYS: [&str; 3] = ["auto", "dark", "light"];
const SHUFFLE_MINUTES: [u32; 5] = [0, 1, 5, 15, 60];
// In each list the first entry is the fallback for an unknown stored value.
const TEXT_SCALES: [u8; 4] = [100, 90, 110, 125];
const CORNERS: [&str; 3] = ["soft", "round", "sharp"];
const ICON_SHAPES: [&str; 3] = ["squircle", "circle", "square"];
const CLOCK_STYLES: [&str; 3] = ["digital", "digital2", "thin"];
/// Clock format: follow the device setting, or force 12/24-hour.
const CLOCK_FORMATS: [&str; 3] = ["auto", "12h", "24h"];
// Motion: "auto" follows the system animator scale (0 = animations removed);
// "on" always reduces motion, "off" always animates.
const MOTION_MODES: [&str; 3] = ["auto", "on", "off"];
const FOCUS_BORDERS: [u8; 3] = [0, 1, 2];
/// Step of the dim and glow rows, in percent.
const PERCENT_STEP: i32 = 10;
/// Ambient mode delay in minutes, 0 = off.
const IDLE_MINUTES: [u8; 4] = [0, 5, 10, 20];
/// Longest wallpaper URL the entry panel accepts.
const URL_MAX: usize = 512;
const SUBREDDIT_MAX: usize = 21;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperCfg {
    /// "none" | "curated" | "gradients" | "url" | "subreddit".
    pub provider: String,
    pub url: String,
    pub subreddit: String,
    /// Minutes between picks, 0 = off.
    pub shuffle_min: u32,
    /// "cover" | "contain" | "stretch".
    pub display: String,
    /// "auto" | "dark" | "light".
    pub overlay: String,
    /// 100 hides the image behind the gradient.
    pub dim: u8,
    /// Backdrop glow, `theme::GLOW_DEFAULT` = the preset.
    pub glow: u8,
    /// Current `theme::GRADIENTS` entry.
    pub gradient: u8,
}

impl Default for WallpaperCfg {
    fn default() -> Self {
        Self {
            provider: "none".into(),
            url: String::new(),
            subreddit: String::new(),
            shuffle_min: 0,
            display: "cover".into(),
            overlay: "auto".into(),
            dim: 40,
            glow: theme::GLOW_DEFAULT,
            gradient: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// A `ThemeId` name.
    pub base_preset: String,
    /// Palette role -> `[hue step, lightness index, saturation index]`.
    pub overrides: BTreeMap<String, [u8; 3]>,
    /// `None` = the default orange swatch.
    pub accent_hue: Option<u16>,
    /// Panel opacity percent (Cinematic only).
    pub glass: u8,
    pub wallpaper: WallpaperCfg,
    /// Percent: 90, 100, 110 or 125.
    pub text_scale: u8,
    /// "sharp" | "soft" | "round".
    pub corner_style: String,
    /// "square" | "squircle" | "circle".
    pub icon_shape: String,
    /// Accent-colored monograms and dock glyphs.
    pub icon_tint: bool,
    /// "auto" (follow the system "Remove animations" setting) | "on" | "off".
    pub motion_mode: String,
    /// Legacy (pre-auto) boolean toggle, read only to migrate stored prefs:
    /// `true` meant always reduce motion.
    #[serde(default, skip_serializing)]
    pub motion_reduce: Option<bool>,
    /// "digital" | "digital2" (seconds) | "thin".
    pub clock_style: String,
    /// "auto" (follow the device 12/24-hour setting) | "12h" | "24h".
    pub clock_format: String,
    pub clock_show_date: bool,
    /// Focus ring: 0 off, 1 normal, 2 bold.
    pub focus_border: u8,
    /// Focus halo strength, `theme::GLOW_DEFAULT` = the preset.
    pub focus_glow: u8,
    /// Roles the contrast clamp changed on the last apply.
    pub adjusted_roles: Vec<String>,
    /// Dim the home screen after this many minutes without input, 0 = off.
    pub idle_minutes: u8,
    pub idle_keep_clock: bool,
    /// Key color extracted from the wallpaper when `base_preset == "auto-smart"`.
    /// Not persisted: re-derived from the wallpaper on each load.
    #[serde(default, skip_serializing)]
    pub smart_key: Option<u32>,
    pub takeover: Takeover,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            base_preset: ThemeId::Cinematic.as_str().into(),
            overrides: BTreeMap::new(),
            accent_hue: None,
            glass: theme::GLASS_DEFAULT,
            wallpaper: WallpaperCfg::default(),
            text_scale: TEXT_SCALES[0],
            corner_style: CORNERS[0].into(),
            icon_shape: ICON_SHAPES[0].into(),
            icon_tint: false,
            motion_mode: MOTION_MODES[0].into(),
            motion_reduce: None,
            clock_style: CLOCK_STYLES[0].into(),
            clock_format: CLOCK_FORMATS[0].into(),
            clock_show_date: false,
            focus_border: 1,
            focus_glow: theme::GLOW_DEFAULT,
            adjusted_roles: Vec::new(),
            idle_minutes: IDLE_MINUTES[0],
            idle_keep_clock: true,
            smart_key: None,
            takeover: Takeover::default(),
        }
    }
}

fn keep_known(value: &mut String, known: &[&str]) {
    if !known.contains(&value.as_str()) {
        *value = known[0].to_string();
    }
}

/// The neighbour of `current` in `options`, wrapping both ways.
fn cycle<T: Copy + PartialEq>(options: &[T], current: T, delta: i32) -> T {
    let index = options.iter().position(|o| *o == current).unwrap_or(0) as i32;
    options[(index + delta.signum()).rem_euclid(options.len() as i32) as usize]
}

fn on_off(on: bool) -> String {
    i18n::t(if on { "On" } else { "Off" })
}

/// One Settings option row; `section` is set on the first row of a group.
#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub section: &'static str,
    pub id: &'static str,
    pub label: &'static str,
    pub value: String,
}

fn row(id: &'static str, label: &'static str, value: String) -> Row {
    first_row("", id, label, value)
}

fn first_row(section: &'static str, id: &'static str, label: &'static str, value: String) -> Row {
    Row {
        section,
        id,
        label,
        value,
    }
}

/// A stored option word as shown: capitalised, then translated.
fn title(word: &str) -> String {
    i18n::t(&capitalized(word))
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

impl Appearance {
    /// A missing or corrupt value is the default look; a hand-edited one is
    /// brought back into range.
    pub fn parse(raw: Option<String>) -> Self {
        let Some(raw) = raw else {
            return Self::default();
        };
        match serde_json::from_str::<Self>(&raw) {
            Ok(appearance) => appearance.sanitized(),
            Err(err) => {
                log::warn!("appearance: ignoring unusable preferences ({err}); using defaults");
                Self::default()
            }
        }
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    fn sanitized(mut self) -> Self {
        if ThemeId::parse(&self.base_preset).is_none() {
            self.base_preset = ThemeId::Cinematic.as_str().into();
        }
        self.overrides
            .retain(|role, _| theme::CUSTOM_ROLES.iter().any(|(known, _)| known == role));
        for indices in self.overrides.values_mut() {
            *indices = theme::clamp_indices(*indices);
        }
        self.accent_hue = self.accent_hue.map(|hue| hue % 360);
        self.glass = theme::clamp_glass(self.glass as i32);
        let w = &mut self.wallpaper;
        keep_known(&mut w.provider, &PROVIDERS);
        keep_known(&mut w.display, &DISPLAYS);
        keep_known(&mut w.overlay, &OVERLAYS);
        if !SHUFFLE_MINUTES.contains(&w.shuffle_min) {
            w.shuffle_min = 0;
        }
        w.dim = w.dim.min(100);
        w.glow = w.glow.min(100);
        w.gradient %= theme::GRADIENTS.len() as u8;
        if !TEXT_SCALES.contains(&self.text_scale) {
            self.text_scale = TEXT_SCALES[0];
        }
        keep_known(&mut self.corner_style, &CORNERS);
        keep_known(&mut self.icon_shape, &ICON_SHAPES);
        keep_known(&mut self.clock_style, &CLOCK_STYLES);
        keep_known(&mut self.clock_format, &CLOCK_FORMATS);
        // A legacy `reduce_motion: true` becomes "on"; `false` leaves auto.
        if self.motion_reduce.take() == Some(true)
            && !["on", "off"].contains(&self.motion_mode.as_str())
        {
            self.motion_mode = "on".into();
        }
        keep_known(&mut self.motion_mode, &MOTION_MODES);
        self.focus_border = self.focus_border.min(2);
        self.focus_glow = self.focus_glow.min(100);
        if !IDLE_MINUTES.contains(&self.idle_minutes) {
            self.idle_minutes = IDLE_MINUTES[0];
        }
        self
    }

    /// Whether clocks use 24-hour time: explicit 12h/24h wins, "auto" (the
    /// default) follows the system setting.
    pub fn uses_24h(&self, device_24h: bool) -> bool {
        match self.clock_format.as_str() {
            "12h" => false,
            "24h" => true,
            _ => device_24h,
        }
    }

    /// Whether motion should be reduced: "on"/"off" are explicit, "auto"
    /// (the default) follows the system animator scale.
    pub fn motion_reduced(&self, device_reduce: bool) -> bool {
        match self.motion_mode.as_str() {
            "on" => true,
            "off" => false,
            _ => device_reduce,
        }
    }

    /// The top-bar clock in the chosen format. `device_24h` is the system
    /// setting, used when the format is `auto` (the default).
    pub fn clock_label(&self, epoch: i64, utc_offset: i64, device_24h: bool) -> String {
        home::wall_clock(
            epoch,
            utc_offset,
            self.uses_24h(device_24h),
            self.clock_style == "digital2",
        )
    }

    /// Picking a preset card drops the custom colors.
    pub fn select_preset(&mut self, id: ThemeId) {
        self.base_preset = id.as_str().into();
        self.overrides.clear();
    }

    /// Picking an accent drops the custom accent colors that would hide it.
    pub fn select_accent(&mut self, hue: u16) {
        self.accent_hue = Some(hue % 360);
        for role in ["accent", "accent-deep", "focus-ring-accent"] {
            self.overrides.remove(role);
        }
    }

    /// The indexes an edit of `role` starts from.
    fn role_indices(&self, role: &str) -> Option<[u8; 3]> {
        if let Some(indices) = self.overrides.get(role) {
            return Some(*indices);
        }
        let mut palette = theme::resolve_appearance(self).0;
        palette
            .role_mut(role)
            .map(|color| theme::nearest_indices(role, *color))
    }

    pub fn turn_role_hue(&mut self, role: &str, delta: i32) {
        if let Some([hue, light, saturation]) = self.role_indices(role) {
            let hue = (hue as i32 + delta).rem_euclid(24) as u8;
            self.overrides.insert(role.into(), [hue, light, saturation]);
        }
    }

    /// Next lightness level; wrapping it moves on to the next saturation.
    pub fn cycle_role_level(&mut self, role: &str) {
        if let Some([hue, mut light, mut saturation]) = self.role_indices(role) {
            light = (light + 1) % 5;
            if light == 0 {
                saturation = (saturation + 1) % 3;
            }
            self.overrides.insert(role.into(), [hue, light, saturation]);
        }
    }

    /// LEFT/RIGHT (or OK, as `+1`) on an option row. `false` = no change.
    pub fn step_option(&mut self, id: &str, delta: i32) -> bool {
        let percent =
            |value: u8| (value as i32 + delta.signum() * PERCENT_STEP).clamp(0, 100) as u8;
        let before = self.clone();
        let w = &mut self.wallpaper;
        match id {
            "provider" => {
                w.provider = cycle(&PROVIDERS, w.provider.as_str(), delta).to_string();
                // Each visit to "gradients" shows the next one.
                if w.provider == "gradients" {
                    w.gradient = (w.gradient + 1) % theme::GRADIENTS.len() as u8;
                }
            }
            "shuffle" => w.shuffle_min = cycle(&SHUFFLE_MINUTES, w.shuffle_min, delta),
            "display" => w.display = cycle(&DISPLAYS, w.display.as_str(), delta).to_string(),
            "overlay" => w.overlay = cycle(&OVERLAYS, w.overlay.as_str(), delta).to_string(),
            "dim" => w.dim = percent(w.dim),
            "glow" => w.glow = percent(w.glow),
            // RIGHT goes up in size.
            "text-scale" => self.text_scale = cycle(&[90, 100, 110, 125], self.text_scale, delta),
            "motion" => {
                self.motion_mode =
                    cycle(&MOTION_MODES, self.motion_mode.as_str(), delta).to_string()
            }
            "corner" => {
                self.corner_style = cycle(&CORNERS, self.corner_style.as_str(), delta).to_string()
            }
            "icon-shape" => {
                self.icon_shape = cycle(&ICON_SHAPES, self.icon_shape.as_str(), delta).to_string()
            }
            "icon-tint" => self.icon_tint = !self.icon_tint,
            "clock-style" => {
                self.clock_style =
                    cycle(&CLOCK_STYLES, self.clock_style.as_str(), delta).to_string()
            }
            "clock-format" => {
                self.clock_format =
                    cycle(&CLOCK_FORMATS, self.clock_format.as_str(), delta).to_string()
            }
            "clock-date" => self.clock_show_date = !self.clock_show_date,
            "focus-border" => self.focus_border = cycle(&FOCUS_BORDERS, self.focus_border, delta),
            "focus-glow" => self.focus_glow = percent(self.focus_glow),
            "idle-minutes" => self.idle_minutes = cycle(&IDLE_MINUTES, self.idle_minutes, delta),
            "idle-keep-clock" => self.idle_keep_clock = !self.idle_keep_clock,
            _ => return self.takeover.toggle(id),
        }
        *self != before
    }

    /// The option rows under BACKGROUND and the groups that follow it.
    pub fn option_rows(&self) -> Vec<Row> {
        let w = &self.wallpaper;
        let or_unset = |value: &str| {
            if value.is_empty() {
                i18n::t("Not set")
            } else {
                value.to_string()
            }
        };
        let mut rows = vec![row("provider", "Wallpaper", title(&w.provider))];
        match w.provider.as_str() {
            "url" => rows.push(row("url", "Image URL", or_unset(&w.url))),
            "subreddit" => rows.push(row("subreddit", "Subreddit", or_unset(&w.subreddit))),
            _ => {}
        }
        let shuffle = match w.shuffle_min {
            0 => i18n::t("Off"),
            minutes => format!("{minutes} min"),
        };
        let clock = match self.clock_style.as_str() {
            "digital2" => i18n::t("Digital 2 (seconds)"),
            style => title(style),
        };
        let clock_format = match self.clock_format.as_str() {
            "12h" => i18n::t("12-hour"),
            "24h" => i18n::t("24-hour"),
            _ => i18n::t("Auto"),
        };
        let motion = match self.motion_mode.as_str() {
            "on" => on_off(true),
            "off" => on_off(false),
            _ => i18n::t("Auto"),
        };
        let border = ["Off", "Normal", "Bold"][self.focus_border.min(2) as usize];
        rows.extend([
            row("shuffle", "Shuffle delay", shuffle),
            row("display", "Display style", title(&w.display)),
            row("overlay", "Overlay", title(&w.overlay)),
            row("dim", "Backdrop dim", format!("{}%", w.dim)),
            row("glow", "Glow", format!("{}%", w.glow)),
            first_row(
                "ACCESSIBILITY",
                "text-scale",
                "Text size",
                format!("{}%", self.text_scale),
            ),
            row("motion", "Reduce motion", motion),
            first_row("STYLE", "corner", "Corners", title(&self.corner_style)),
            row("icon-shape", "Icon shape", title(&self.icon_shape)),
            row("icon-tint", "Accent-tinted icons", on_off(self.icon_tint)),
            first_row("CLOCK", "clock-style", "Clock style", clock),
            row("clock-format", "Clock format", clock_format),
            row("clock-date", "Show date", on_off(self.clock_show_date)),
            first_row("FOCUS", "focus-border", "Focus border", i18n::t(border)),
            row("focus-glow", "Focus glow", format!("{}%", self.focus_glow)),
            first_row("DEFAULTS", "reset", "Reset appearance", String::new()),
        ]);
        rows
    }

    /// The rows under SYSTEM: the launcher screen, then the AMBIENT and
    /// TAKEOVER groups.
    pub fn system_rows(&self) -> Vec<Row> {
        let delay = idle_label(self.idle_minutes);
        let t = &self.takeover;
        // Takeover only works once the Accessibility service is enabled.
        let needs_service = |on: bool| {
            if on {
                i18n::t("On · requires Accessibility service")
            } else {
                on_off(on)
            }
        };
        vec![
            // Opened by the screen itself; it has no value to step.
            row("launcher-settings", "Launcher settings", String::new()),
            first_row("AMBIENT", "idle-minutes", "Idle mode", delay),
            row(
                "idle-keep-clock",
                "Keep clock",
                on_off(self.idle_keep_clock),
            ),
            first_row(
                "TAKEOVER",
                "takeover-home",
                "Override current launcher",
                needs_service(t.override_home),
            ),
            row(
                "takeover-boot",
                "Start on boot",
                needs_service(t.start_on_boot),
            ),
            row(
                "takeover-enhanced",
                "Enhanced home detection",
                needs_service(t.enhanced),
            ),
            row(
                "takeover-open",
                "Open Accessibility settings",
                String::new(),
            ),
        ]
    }

    /// Store a typed wallpaper source. `target` is the entry-target name.
    pub fn set_source(&mut self, target: &str, draft: &str) -> Result<(), String> {
        let draft = draft.trim();
        if target == "wallpaper-subreddit" {
            if !wallpaper::is_subreddit_name(draft) {
                return Err("2–21 letters, digits or _".into());
            }
            self.wallpaper.subreddit = draft.to_string();
        } else {
            let url = if draft.contains("://") {
                draft.to_string()
            } else {
                format!("https://{draft}")
            };
            if draft.is_empty() || !wallpaper::is_https(&url) {
                return Err("Enter an HTTPS image URL".into());
            }
            self.wallpaper.url = url;
        }
        Ok(())
    }
}

pub type Shared = Arc<Mutex<Appearance>>;

/// The Wi-Fi reading as the STATUS row shows it. Only the Android read builds
/// the variants; host tests pass them in.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
enum WifiReading {
    Off,
    On,
    /// A validated Wi-Fi network carries the traffic. No name: Android hides
    /// the SSID from an app without a location or nearby-devices permission.
    Connected,
}

/// What the box really reports for the Settings STATUS group. A field is
/// `None` when the bridge is absent (host builds) or the read failed: the row
/// then says "Unavailable" instead of guessing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct DeviceStatus {
    wifi: Option<WifiReading>,
    zen: Option<bool>,
    /// `(percent, charging)`, absent on boxes without a battery.
    battery: Option<(i32, bool)>,
}

/// Read the device once. Fat and rare: startup and the Settings open path,
/// never per frame and never per key press.
fn read_device_status() -> DeviceStatus {
    #[cfg(target_os = "android")]
    {
        DeviceStatus {
            wifi: crate::android::wifi_status().map(|wifi| match (wifi.enabled, wifi.connected) {
                (false, _) => WifiReading::Off,
                (true, true) => WifiReading::Connected,
                (true, false) => WifiReading::On,
            }),
            zen: crate::android::zen_mode_enabled(),
            battery: crate::android::battery_status(),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        DeviceStatus::default()
    }
}

/// The STATUS rows for one reading. Pure: the tests feed readings straight in.
fn status_rows(status: &DeviceStatus) -> Vec<Row> {
    let unavailable = i18n::t("Unavailable");
    let wifi = match &status.wifi {
        Some(WifiReading::Off) => on_off(false),
        Some(WifiReading::On) => on_off(true),
        Some(WifiReading::Connected) => i18n::t("Connected"),
        None => unavailable.clone(),
    };
    let zen = match status.zen {
        Some(on) => on_off(on),
        None => unavailable.clone(),
    };
    let battery = match status.battery {
        Some((percent, true)) => format!("{percent}% \u{b7} {}", i18n::t("Charging")),
        Some((percent, false)) => format!("{percent}%"),
        None => unavailable,
    };
    vec![
        first_row("STATUS", "status-wifi", "Wi-Fi", wifi),
        row("status-zen", "Do Not Disturb", zen),
        row("status-battery", "Battery", battery),
    ]
}

/// The last device reading. Stored so the STATUS rows cost nothing when the
/// user presses an arrow on an appearance row: only startup and the Settings
/// open path re-read the device.
static LAST_STATUS: Mutex<Option<DeviceStatus>> = Mutex::new(None);

/// The reading the STATUS rows show: the stored one, or a fresh read on the
/// first call after launch.
fn cached_status() -> DeviceStatus {
    let mut last = LAST_STATUS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(status) = last.as_ref() {
        return status.clone();
    }
    let fresh = read_device_status();
    *last = Some(fresh.clone());
    fresh
}

/// Read the device again and keep it for the next `publish`: the Settings
/// open path, and nothing else.
fn reread_status() {
    *LAST_STATUS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(read_device_status());
}

/// Settings' SYSTEM section: every option row, then the STATUS group.
fn settings_system_rows(a: &Appearance) -> Vec<Row> {
    let mut rows = a.system_rows();
    rows.extend(status_rows(&cached_status()));
    rows
}

/// Whether the system asks for reduced motion ("Remove animations" sets the
/// animator duration scale to 0). Host builds keep normal motion.
pub fn device_reduce_motion() -> bool {
    #[cfg(target_os = "android")]
    {
        crate::android::animator_duration_scale().is_some_and(|scale| scale == 0.0)
    }
    #[cfg(not(target_os = "android"))]
    {
        false
    }
}

/// Load, apply explicit launch requests (which are saved) and paint the
/// palette and cached wallpaper.
pub fn start(ui: &AppWindow, cfg: &config::RuntimeConfig) -> Shared {
    let mut a = prefs::load_appearance();
    let saved = a.clone();
    let (theme_id, theme_explicit) =
        theme::resolve(cfg.theme_request.as_deref(), ThemeId::parse(&a.base_preset));
    a.base_preset = theme_id.as_str().into();
    if let Some(value) = cfg
        .glass_request
        .as_deref()
        .and_then(|raw| raw.trim().parse().ok())
    {
        a.glass = theme::clamp_glass(value);
    }
    if let Some(id) = cfg.accent_request.as_deref().and_then(AccentId::parse) {
        a.select_accent(id.hue());
    }
    // When the Auto Smart preset is active, re-derive the key color from the
    // current wallpaper so the theme matches the displayed background.
    if ThemeId::parse(&a.base_preset) == Some(ThemeId::AutoSmart) {
        a.smart_key = wallpaper::current_key_color();
    }
    a.adjusted_roles = theme::apply_appearance(ui, &a, device_reduce_motion());
    // The Java side's copy may be stale (cleared data, older install).
    a.takeover.sync();
    if a != saved
        && let Err(err) = prefs::save_appearance(&a) {
            log::warn!("appearance: could not save preference: {err}");
        }
    log::info!(
        "startup: theme {} (explicit={theme_explicit}) glass {}% accent hue {:?}",
        theme_id.as_str(),
        a.glass,
        a.accent_hue
    );
    wallpaper::restore(ui, &a.wallpaper);
    Arc::new(Mutex::new(a))
}

/// Push the Settings screen's view of the appearance.
fn publish(ui: &AppWindow, a: &Appearance) {
    let id = ThemeId::parse(&a.base_preset).unwrap_or(ThemeId::Cinematic);
    let index = ThemeId::ALL.iter().position(|t| *t == id).unwrap_or(0);
    ui.set_settings_selected_id(id.as_str().into());
    ui.set_settings_selected_index(index as i32);
    let hue = a.accent_hue.unwrap_or(AccentId::Orange.hue());
    let swatch = AccentId::from_hue(hue);
    ui.set_settings_accent_id(swatch.map_or("", AccentId::as_str).into());
    ui.set_settings_accent_index(swatch.map_or(0, AccentId::index) as i32);
    ui.set_settings_hue_index(if hue.is_multiple_of(15) {
        (hue / 15) as i32
    } else {
        -1
    });
    ui.set_settings_glass_opacity(a.glass as i32);
    ui.set_wallpaper_display(a.wallpaper.display.as_str().into());
    ui.set_wallpaper_overlay(a.wallpaper.overlay.as_str().into());
    ui.set_wallpaper_dim(a.wallpaper.dim as i32);

    ui.set_settings_custom_active(!a.overrides.is_empty());
    let mut palette = theme::resolve_appearance(a).0;
    let roles: Vec<CustomRole> = theme::CUSTOM_ROLES
        .iter()
        .map(|(role, label)| CustomRole {
            id: (*role).into(),
            label: i18n::t(label).into(),
            color: palette
                .role_mut(role)
                .map(|c| (*c).into())
                .unwrap_or_default(),
            readout: match a.overrides.get(*role) {
                Some([hue, light, saturation]) => {
                    format!(
                        "H {}°  L {}/5  S {}/3",
                        *hue as u16 * 15,
                        light + 1,
                        saturation + 1
                    )
                }
                None => i18n::t("Preset"),
            }
            .into(),
        })
        .collect();
    ui.set_settings_custom_roles(ModelRc::new(VecModel::from(roles)));
    let adjusted = if a.adjusted_roles.is_empty() {
        String::new()
    } else {
        i18n::t1("Adjusted for contrast: {}", a.adjusted_roles.join(", "))
    };
    ui.set_settings_adjusted(adjusted.into());
    ui.set_settings_bg_rows(option_model(a.option_rows()));
    ui.set_settings_system_rows(option_model(settings_system_rows(a)));
    ui.set_idle_keep_clock(a.idle_keep_clock);
    // The control panel's Sleep row mirrors the AMBIENT idle-mode value.
    ui.set_control_sleep_text(idle_label(a.idle_minutes).into());
}

/// The idle-mode delay as shown on the Settings row and the control panel.
fn idle_label(minutes: u8) -> String {
    match minutes {
        0 => i18n::t("Off"),
        value => format!("{value} min"),
    }
}

fn option_model(rows: Vec<Row>) -> ModelRc<OptionRow> {
    let mut offset = 0;
    let rows: Vec<OptionRow> = rows
        .into_iter()
        .map(|row| {
            offset += i32::from(!row.section.is_empty());
            OptionRow {
                id: row.id.into(),
                label: i18n::t(row.label).into(),
                value: row.value.into(),
                section: i18n::t(row.section).into(),
                offset,
            }
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// Apply, show and persist; a failed save lands the screen's error state.
fn commit(ui: &AppWindow, a: &mut Appearance) {
    // When the Auto Smart preset is active, re-derive the key color from the
    // current wallpaper so a wallpaper change updates the theme.
    if ThemeId::parse(&a.base_preset) == Some(ThemeId::AutoSmart) {
        a.smart_key = wallpaper::current_key_color();
    }
    a.adjusted_roles = theme::apply_appearance(ui, a, device_reduce_motion());
    publish(ui, a);
    match prefs::save_appearance(a) {
        Ok(()) => {
            ui.set_settings_error("".into());
            ui.set_settings_state("content".into());
        }
        Err(error) => {
            log::warn!("appearance: save failed: {error}");
            ui.set_settings_error(error.into());
            ui.set_settings_state("error".into());
        }
    }
}

/// A callback body that edits the appearance on the UI thread. `edit` returns
/// `false` when nothing changed; a new wallpaper source is fetched.
fn editor(ui: &AppWindow, shared: &Shared) -> impl Fn(&dyn Fn(&mut Appearance) -> bool) + 'static {
    let weak = ui.as_weak();
    let shared = Arc::clone(shared);
    move |edit| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut a = shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let before = a.wallpaper.clone();
        let takeover = a.takeover;
        if !edit(&mut a) {
            return;
        }
        commit(&ui, &mut a);
        if a.takeover != takeover {
            a.takeover.sync();
        }
        let w = &a.wallpaper;
        if (&w.provider, &w.url, &w.subreddit) != (&before.provider, &before.url, &before.subreddit)
        {
            wallpaper::source_changed(&ui, w);
        }
        drop(a);
    }
}

fn swatch_options() -> Vec<AccentOption> {
    AccentId::ALL
        .iter()
        .map(|a| AccentOption {
            id: a.as_str().into(),
            label: i18n::t(a.label()).into(),
            color: a.colors().0.into(),
        })
        .collect()
}

/// The accent swatches.
pub fn publish_accents(ui: &AppWindow) {
    ui.set_settings_accents(ModelRc::new(VecModel::from(swatch_options())));
}

/// Wire the APPEARANCE section of Settings.
pub fn wire(ui: &AppWindow, shared: &Shared) {
    publish_accents(ui);
    let hues: Vec<slint::Color> = (0..24)
        .map(|step| theme::accent_from_hue(step * 15).0.into())
        .collect();
    ui.set_settings_hues(ModelRc::new(VecModel::from(hues)));
    publish(
        ui,
        &shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
    );
    ui.set_settings_state("content".into());
    // Settings re-reads the STATUS group every time it opens (the screen is
    // built per visit, so `init` runs on each one), and a Wi-Fi or Do Not
    // Disturb change since the last visit shows at once. This is the only
    // re-read of the device: the minute tick repaints the top bar only, so the
    // two paths never write these rows.
    {
        let weak = ui.as_weak();
        let shared = Arc::clone(shared);
        ui.on_refresh_status(move || {
            if let Some(ui) = weak.upgrade() {
                reread_status();
                let a = shared
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                publish(&ui, &a);
            }
        });
    }

    let edit = editor(ui, shared);
    ui.on_settings_select(move |id| {
        edit(&|a| {
            let Some(theme) = ThemeId::parse(&id) else {
                return false;
            };
            let before = a.clone();
            a.select_preset(theme);
            *a != before
        })
    });
    let edit = editor(ui, shared);
    ui.on_settings_accent_select(move |id| {
        edit(&|a| {
            let Some(accent) = AccentId::parse(&id) else {
                return false;
            };
            let before = a.clone();
            a.select_accent(accent.hue());
            *a != before
        })
    });
    let edit = editor(ui, shared);
    ui.on_settings_hue_select(move |index| {
        edit(&|a| {
            let before = a.clone();
            a.select_accent(index.clamp(0, 23) as u16 * 15);
            *a != before
        })
    });
    let edit = editor(ui, shared);
    ui.on_settings_glass_adjust(move |delta| {
        edit(&|a| {
            // OLED Black and High Contrast are fixed-transparency presets.
            if ThemeId::parse(&a.base_preset) != Some(ThemeId::Cinematic) {
                log::info!("glass: {} preset ignores opacity", a.base_preset);
                return false;
            }
            let next = theme::clamp_glass(a.glass as i32 + delta);
            std::mem::replace(&mut a.glass, next) != next
        })
    });
    let edit = editor(ui, shared);
    ui.on_settings_role_hue(move |role, delta| {
        edit(&|a| {
            let before = a.clone();
            a.turn_role_hue(&role, delta);
            *a != before
        })
    });
    let edit = editor(ui, shared);
    ui.on_settings_role_cycle(move |role| {
        edit(&|a| {
            let before = a.clone();
            a.cycle_role_level(&role);
            *a != before
        })
    });
    let edit = editor(ui, shared);
    ui.on_settings_bg_step(move |id, delta| edit(&|a| a.step_option(&id, delta)));
    let edit = editor(ui, shared);
    ui.on_settings_appearance_reset(move || {
        edit(&|a| {
            // Takeover is not part of the look: kept.
            *a = Appearance {
                takeover: a.takeover,
                ..Appearance::default()
            };
            true
        })
    });
    let edit = editor(ui, shared);
    ui.on_settings_system_step(move |id, delta| match id.as_str() {
        "takeover-open" => open_accessibility_settings(),
        // STATUS rows are read-only readouts: OK opens the system panel that
        // controls them, the arrows do nothing.
        "status-wifi" | "status-zen" | "status-battery" => {
            if delta > 0 {
                open_device_settings(&id);
            }
        }
        _ => edit(&|a| a.step_option(&id, delta)),
    });
    let edit = editor(ui, shared);
    ui.on_settings_retry(move || edit(&|_| true));

    wire_entry(ui, shared);
}

/// OK on a STATUS row opens the system panel that owns the value.
fn open_device_settings(id: &str) {
    #[cfg(target_os = "android")]
    {
        let started = match id {
            "status-wifi" => crate::android::launch_wifi_settings(),
            "status-zen" => crate::android::launch_zen_settings(),
            _ => crate::android::launch_system_settings(),
        };
        log::info!("settings: {id} panel launch: {started}");
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = id;
        log::warn!("system settings launch needs Android");
    }
}

fn open_accessibility_settings() {
    #[cfg(target_os = "android")]
    log::info!(
        "accessibility settings: {}",
        crate::android::launch_accessibility_settings()
    );
    #[cfg(not(target_os = "android"))]
    log::warn!("accessibility settings need Android");
}

/// Re-read the saved appearance (after a settings import) and apply it.
pub fn reload(ui: &AppWindow, shared: &Shared) {
    editor(ui, shared)(&|a| {
        *a = prefs::load_appearance();
        true
    });
}

/// Wallpaper source entry, sharing the account key-entry panel.
fn wire_entry(ui: &AppWindow, shared: &Shared) {
    let draft: Arc<Mutex<String>> = Arc::default();
    fn show(ui: &AppWindow, draft: &str) {
        ui.set_entry_draft_len(draft.chars().count() as i32);
        ui.set_entry_draft_text(draft.into());
        ui.set_wallpaper_entry_error("".into());
    }
    {
        let weak = ui.as_weak();
        let draft = Arc::clone(&draft);
        let shared = Arc::clone(shared);
        ui.on_wallpaper_open_entry(move |target: SharedString| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut draft = draft
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let w = shared
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .wallpaper
                .clone();
            // Start from the current value so a typo is a fix, not a retype.
            *draft = if target == "wallpaper-subreddit" {
                w.subreddit
            } else {
                w.url
            };
            show(&ui, &draft);
            ui.set_entry_target(target);
            ui.set_account_entry(true);
        });
    }
    {
        let weak = ui.as_weak();
        let draft = Arc::clone(&draft);
        ui.on_wallpaper_key(move |key| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let max = if ui.get_entry_target() == "wallpaper-subreddit" {
                SUBREDDIT_MAX
            } else {
                URL_MAX
            };
            let mut draft = draft
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            crate::edit_key_draft(&mut draft, &key, max);
            show(&ui, &draft);
        });
    }
    {
        let weak = ui.as_weak();
        let draft = Arc::clone(&draft);
        let edit = editor(ui, shared);
        ui.on_wallpaper_submit(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let target = ui.get_entry_target();
            let typed = draft
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            let mut candidate = Appearance::default();
            if let Err(error) = candidate.set_source(&target, &typed) {
                ui.set_wallpaper_entry_error(i18n::t(&error).into());
                return;
            }
            ui.set_account_entry(false);
            edit(&|a| a.set_source(&target, &typed).is_ok());
        });
    }
    let weak = ui.as_weak();
    ui.on_wallpaper_cancel_entry(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_account_entry(false);
        }
    });
}

/// Called at minute boundaries: move on to the next wallpaper when due.
pub fn shuffle_tick(ui: &AppWindow, shared: &Shared) {
    let mut a = shared
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !wallpaper::shuffle_due(a.wallpaper.shuffle_min) {
        return;
    }
    match a.wallpaper.provider.as_str() {
        "gradients" => {
            a.wallpaper.gradient = (a.wallpaper.gradient + 1) % theme::GRADIENTS.len() as u8;
            // Not `commit`: a timer must not move the Settings screen's state.
            a.adjusted_roles = theme::apply_appearance(ui, &a, device_reduce_motion());
            if let Err(err) = prefs::save_appearance(&a) {
                log::warn!("appearance: save failed: {err}");
            }
        }
        "curated" | "url" | "subreddit" => wallpaper::fetch(ui, &a.wallpaper),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;

    /// A model as if left behind by an earlier visit. `refresh-status` must
    /// replace it, so nothing on this screen is stale. On a host the device
    /// read fails (no bridge), so the replacement is three "Unavailable" rows:
    /// that is the failure case the gate must keep.
    fn stale_system_rows() -> ModelRc<OptionRow> {
        ModelRc::new(VecModel::from(vec![OptionRow {
            id: "stale".into(),
            label: "Stale row".into(),
            value: "stale".into(),
            ..Default::default()
        }]))
    }

    fn status_values(ui: &AppWindow) -> Vec<(String, String)> {
        let rows = ui.get_settings_system_rows();
        rows.iter()
            .filter(|row| row.id.as_str().starts_with("status-"))
            .map(|row| (row.id.to_string(), row.value.to_string()))
            .collect()
    }

    /// Opening Settings reaches `publish` through the `refresh-status`
    /// callback that the screen fires from `init`. A host has no device
    /// bridge, so the read fails and every STATUS row must say "Unavailable"
    /// rather than keep whatever the last visit left. This is the wiring the
    /// gate needs: if the callback or the handler is dropped, the stale rows
    /// survive and this fails.
    #[test]
    fn settings_open_republishes_the_status_rows() {
        i_slint_backend_testing::init_no_event_loop();
        let unavailable = i18n::t("Unavailable");
        let expected: Vec<(String, String)> = ["status-wifi", "status-zen", "status-battery"]
            .iter()
            .map(|id| ((*id).to_string(), unavailable.clone()))
            .collect();
        // The testing backend builds a conditional screen once per window, so
        // each visit gets its own window. `wire` publishes once itself, so the
        // stale model is set after it: only the open path may replace it.
        for open in 1..=2 {
            let ui = AppWindow::new().unwrap();
            let shared: Shared = Arc::new(Mutex::new(Appearance::default()));
            wire(&ui, &shared);
            ui.show().unwrap();
            ui.set_settings_system_rows(stale_system_rows());
            ui.set_screen("settings".into());
            slint::platform::update_timers_and_animations();
            // The testing backend builds the branch on the next event; a key
            // the screen ignores is enough.
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::KeyPressed {
                    text: slint::platform::Key::DownArrow.into(),
                });
            slint::platform::update_timers_and_animations();
            assert_eq!(
                status_values(&ui),
                expected,
                "open {open}: the STATUS rows were not republished"
            );
            let ids: Vec<String> = ui
                .get_settings_system_rows()
                .iter()
                .map(|row| row.id.to_string())
                .collect();
            assert!(
                !ids.iter().any(|id| id == "stale"),
                "open {open}: the stale model survived"
            );
        }
    }

    #[test]
    fn partial_and_hand_edited_values_are_normalized() {
        let a = Appearance::parse(Some(
            r#"{"base_preset":"solarized","glass":5,"accent_hue":725,
                "overrides":{"nope":[1,1,1],"accent":[99,99,99]},
                "wallpaper":{"provider":"ftp","shuffle_min":7,"dim":250}}"#
                .into(),
        ));
        assert_eq!(a.base_preset, "cinematic");
        assert_eq!(a.glass, theme::GLASS_MIN);
        assert_eq!(a.accent_hue, Some(5));
        assert_eq!(a.overrides.len(), 1);
        assert_eq!(a.overrides["accent"], [3, 4, 2]);
        assert_eq!(a.wallpaper.provider, "none");
        assert_eq!((a.wallpaper.shuffle_min, a.wallpaper.dim), (0, 100));
        assert_eq!(a.wallpaper.display, "cover");
    }

    #[test]
    fn preset_and_accent_picks_drop_the_overrides_they_replace() {
        let mut a = Appearance::default();
        a.turn_role_hue("accent", 1);
        a.turn_role_hue("on-surface", 1);
        a.select_accent(AccentId::Blue.hue());
        assert_eq!(a.overrides.keys().collect::<Vec<_>>(), ["on-surface"]);
        a.select_preset(ThemeId::Oled);
        assert!(a.overrides.is_empty());
        assert_eq!(
            a.accent_hue,
            Some(211),
            "the accent survives a preset change"
        );
    }

    #[test]
    fn role_edits_start_at_the_current_color_and_reach_every_level() {
        let mut a = Appearance::default();
        a.turn_role_hue("accent", 1);
        // Cinematic orange is near hue step 2 (30°); one turn lands on 3.
        assert_eq!(a.overrides["accent"][0], 3);
        let start = a.overrides["accent"];
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..15 {
            a.cycle_role_level("accent");
            let [hue, light, saturation] = a.overrides["accent"];
            assert_eq!(hue, start[0]);
            seen.insert((light, saturation));
        }
        assert_eq!(seen.len(), 15);
        assert_eq!(a.overrides["accent"], start);
    }

    #[test]
    fn provider_cycle_order_and_shuffle_off_by_default() {
        let mut a = Appearance::default();
        for expected in ["curated", "gradients", "url", "subreddit", "none"] {
            assert!(a.step_option("provider", 1));
            assert_eq!(a.wallpaper.provider, expected);
        }
        // A missing value and Reset (`Appearance::default`) are both Off.
        assert_eq!(Appearance::default().wallpaper.shuffle_min, 0);
        assert_eq!(
            Appearance::parse(Some(r#"{"wallpaper":{}}"#.into()))
                .wallpaper
                .shuffle_min,
            0
        );
    }

    #[test]
    fn option_rows_follow_the_provider_and_step() {
        let mut a = Appearance::default();
        let ids = |a: &Appearance| a.option_rows().iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(
            ids(&a),
            [
                "provider",
                "shuffle",
                "display",
                "overlay",
                "dim",
                "glow",
                "text-scale",
                "motion",
                "corner",
                "icon-shape",
                "icon-tint",
                "clock-style",
                "clock-format",
                "clock-date",
                "focus-border",
                "focus-glow",
                "reset",
            ]
        );
        let sections: Vec<_> = a
            .option_rows()
            .iter()
            .map(|r| r.section)
            .filter(|s| !s.is_empty())
            .collect();
        assert_eq!(
            sections,
            ["ACCESSIBILITY", "STYLE", "CLOCK", "FOCUS", "DEFAULTS"]
        );
        assert!(a.step_option("provider", -1));
        assert_eq!(a.wallpaper.provider, "subreddit");
        assert_eq!(ids(&a)[1], "subreddit");
        assert!(a.step_option("provider", -1));
        assert_eq!(ids(&a)[1], "url");
        assert!(a.step_option("shuffle", -1));
        assert_eq!(a.wallpaper.shuffle_min, 60);
        assert!(a.step_option("dim", 1));
        assert_eq!(a.wallpaper.dim, 50);
        for _ in 0..10 {
            a.step_option("glow", 1);
        }
        assert_eq!(a.wallpaper.glow, 100);
        assert!(!a.step_option("glow", 1), "clamped step is no change");
        assert!(!a.step_option("reset", 1));
    }

    #[test]
    fn look_knobs_cycle_and_persist() {
        let mut a = Appearance::default();
        for expected in [110, 125, 90, 100] {
            assert!(a.step_option("text-scale", 1));
            assert_eq!(a.text_scale, expected);
        }
        assert!(a.step_option("text-scale", -1));
        assert_eq!(a.text_scale, 90);
        for id in [
            "motion",
            "corner",
            "icon-shape",
            "icon-tint",
            "clock-style",
            "clock-format",
            "clock-date",
            "focus-border",
            "focus-glow",
        ] {
            assert!(a.step_option(id, 1), "{id}");
        }
        assert_eq!(
            (
                a.corner_style.as_str(),
                a.icon_shape.as_str(),
                a.clock_style.as_str()
            ),
            ("round", "circle", "digital2")
        );
        assert_eq!(
            (
                a.motion_mode.as_str(),
                a.icon_tint,
                a.clock_format.as_str(),
                a.clock_show_date
            ),
            ("on", true, "12h", true)
        );
        assert_eq!((a.focus_border, a.focus_glow), (2, 60));
        assert_eq!(Appearance::parse(Some(a.to_json().unwrap())), a);
    }

    #[test]
    fn unusable_look_knobs_fall_back_to_defaults() {
        let a = Appearance::parse(Some(
            r#"{"text_scale":101,"corner_style":"x","icon_shape":"hex","clock_style":"",
                "focus_border":9,"focus_glow":200}"#
                .into(),
        ));
        let d = Appearance::default();
        assert_eq!(
            (a.text_scale, a.corner_style, a.icon_shape, a.clock_style),
            (d.text_scale, d.corner_style, d.icon_shape, d.clock_style)
        );
        assert_eq!((a.focus_border, a.focus_glow), (2, 100));
    }

    #[test]
    fn clock_label_follows_style_and_format() {
        let mut a = Appearance::default();
        let evening = 21 * 3600 + 5 * 60 + 9;
        // Auto follows the device 12/24-hour setting.
        assert_eq!(a.clock_format, "auto");
        assert_eq!(a.clock_label(evening, 0, true), "21:05");
        assert_eq!(a.clock_label(evening, 0, false), "9:05 PM");
        // Explicit overrides win regardless of the device.
        a.clock_format = "12h".into();
        assert_eq!(a.clock_label(evening, 0, true), "9:05 PM");
        assert_eq!(a.clock_label(0, 0, true), "12:00 AM");
        a.clock_format = "24h".into();
        assert_eq!(a.clock_label(evening, 0, false), "21:05");
        a.clock_format = "12h".into();
        a.clock_style = "digital2".into();
        assert_eq!(a.clock_label(evening, 0, true), "9:05:09 PM");
        // An unknown stored value returns to auto.
        let odd = Appearance::parse(Some(r#"{"clock_format":"bogus"}"#.into()));
        assert_eq!(odd.clock_format, "auto");
        // Everything that formats a clock uses the same effective choice.
        let mut a = Appearance::default();
        assert!(a.uses_24h(true));
        assert!(!a.uses_24h(false));
        a.clock_format = "12h".into();
        assert!(!a.uses_24h(true));
        a.clock_format = "24h".into();
        assert!(a.uses_24h(false));
    }

    #[test]
    fn motion_mode_follows_the_system_and_migrates_the_old_toggle() {
        let mut a = Appearance::default();
        assert_eq!(a.motion_mode, "auto");
        // Auto honours the system reduced-motion request either way.
        assert!(!a.motion_reduced(false));
        assert!(a.motion_reduced(true));
        // Explicit on/off override the system.
        assert!(a.step_option("motion", 1));
        assert_eq!(a.motion_mode, "on");
        assert!(a.motion_reduced(false));
        assert!(a.motion_reduced(true));
        assert!(a.step_option("motion", 1));
        assert_eq!(a.motion_mode, "off");
        assert!(!a.motion_reduced(true));
        assert!(a.step_option("motion", 1));
        assert_eq!(a.motion_mode, "auto");
        // Legacy prefs: `motion_reduce: true` becomes "on"; false stays auto.
        let legacy_on = Appearance::parse(Some(r#"{"motion_reduce":true}"#.into()));
        assert_eq!(legacy_on.motion_mode, "on");
        assert_eq!(legacy_on.motion_reduce, None);
        let legacy_off = Appearance::parse(Some(r#"{"motion_reduce":false}"#.into()));
        assert_eq!(legacy_off.motion_mode, "auto");
        // The migrated value serializes without the legacy key.
        let json = legacy_on.to_json().unwrap();
        assert!(json.contains(r#""motion_mode":"on""#));
        assert!(!json.contains("motion_reduce"));
        // An unknown stored mode returns to auto; rows show Auto/On/Off.
        let odd = Appearance::parse(Some(r#"{"motion_mode":"warp"}"#.into()));
        assert_eq!(odd.motion_mode, "auto");
        let row = |a: &Appearance| {
            a.option_rows()
                .into_iter()
                .find(|r| r.id == "motion")
                .unwrap()
                .value
        };
        assert_eq!(row(&Appearance::default()), "Auto");
        let mut a = Appearance::default();
        a.step_option("motion", 1);
        assert_eq!(row(&a), "On");
        a.step_option("motion", 1);
        assert_eq!(row(&a), "Off");
    }

    #[test]
    fn ambient_and_takeover_default_off_persist_and_sanitize() {
        let mut a = Appearance::default();
        assert_eq!((a.idle_minutes, a.idle_keep_clock), (0, true));
        assert_eq!(a.takeover, Takeover::default());
        for expected in [5, 10, 20, 0] {
            assert!(a.step_option("idle-minutes", 1));
            assert_eq!(a.idle_minutes, expected);
        }
        assert!(a.step_option("idle-minutes", -1));
        assert!(a.step_option("idle-keep-clock", 1));
        for id in ["takeover-home", "takeover-boot", "takeover-enhanced"] {
            assert!(a.step_option(id, 1), "{id}");
        }
        assert!(!a.step_option("takeover-open", 1));
        assert!(!a.step_option("launcher-settings", 1));
        assert_eq!(Appearance::parse(Some(a.to_json().unwrap())), a);
        let ids: Vec<_> = a.system_rows().iter().map(|r| r.id).collect();
        assert_eq!(
            ids,
            [
                "launcher-settings",
                "idle-minutes",
                "idle-keep-clock",
                "takeover-home",
                "takeover-boot",
                "takeover-enhanced",
                "takeover-open",
            ]
        );
        assert_eq!(
            a.system_rows()[3].value,
            "On · requires Accessibility service"
        );

        let odd = Appearance::parse(Some(r#"{"idle_minutes":7,"takeover":{}}"#.into()));
        assert_eq!((odd.idle_minutes, odd.takeover), (0, Takeover::default()));
        // A wrongly typed switch makes the value unusable: everything off.
        let bad = Appearance::parse(Some(r#"{"takeover":{"override_home":"yes"}}"#.into()));
        assert_eq!(bad, Appearance::default());
    }

    /// The STATUS group names the real device readings; a missing one says
    /// "Unavailable" instead of a fake zero.
    #[test]
    fn status_rows_show_device_readings() {
        let rows = status_rows(&DeviceStatus {
            wifi: Some(WifiReading::Connected),
            zen: Some(true),
            battery: Some((82, true)),
        });
        let ids: Vec<_> = rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, ["status-wifi", "status-zen", "status-battery"]);
        assert_eq!(rows[0].section, "STATUS");
        assert_eq!(rows[1].section, "");
        assert_eq!(rows[0].value, i18n::t("Connected"));
        assert_eq!(rows[1].value, on_off(true));
        assert_eq!(rows[2].value, format!("82% \u{b7} {}", i18n::t("Charging")));

        // No bridge, no battery: both read as unknown, never as a value.
        let empty = status_rows(&DeviceStatus::default());
        assert_eq!(empty[0].value, i18n::t("Unavailable"));
        assert_eq!(empty[1].value, i18n::t("Unavailable"));
        assert_eq!(empty[2].value, i18n::t("Unavailable"));

        // A Wi-Fi radio that is on with no network is not "connected".
        let radio_on = status_rows(&DeviceStatus {
            wifi: Some(WifiReading::On),
            ..Default::default()
        });
        assert_eq!(radio_on[0].value, on_off(true));
        let radio_off = status_rows(&DeviceStatus {
            wifi: Some(WifiReading::Off),
            ..Default::default()
        });
        assert_eq!(radio_off[0].value, on_off(false));
    }

    #[test]
    fn typed_sources_are_validated() {
        let mut a = Appearance::default();
        a.set_source("wallpaper-url", "example.com/a.jpg").unwrap();
        assert_eq!(a.wallpaper.url, "https://example.com/a.jpg");
        assert!(
            a.set_source("wallpaper-url", "http://example.com/a.jpg")
                .is_err()
        );
        assert!(a.set_source("wallpaper-url", "  ").is_err());
        a.set_source("wallpaper-subreddit", "EarthPorn").unwrap();
        assert!(a.set_source("wallpaper-subreddit", "a b").is_err());
        assert_eq!(a.wallpaper.subreddit, "EarthPorn");
    }
}
