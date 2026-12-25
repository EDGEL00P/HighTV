//! Theme layer: the Rust owner of the color palette.
//!
//! `ui/palette.slint` declares the semantic color roles and holds the Cinematic
//! defaults only so Slint previews render; this module is the source of truth
//! for every preset and applies one to the live window through the `Palette`
//! global. `ui/tokens.slint` owns structure only (type, spacing, motion, sizes).
//!
//! What the user chose (base preset, accent hue, role overrides, glass, glow,
//! gradient) is one `appearance::Appearance` value; `resolve_appearance` turns
//! it into a palette and clamps custom colors to the WCAG floors. An explicit
//! `theme` launch extra or `HIGH_TV_THEME` env value wins over the saved
//! preset. The contrast tests below enforce WCAG 2.2 AA for every preset (SC 1.4.3 text, SC 1.4.11 non-text contrast); see
//! `docs/TOKENS-2026-AUDIT.md` for sources and the full audit.

use std::fmt;

use crate::appearance::Appearance;
use crate::adaptive_theme;

/// A color as 8-bit sRGB + alpha, packed like Slint's `#RRGGBBAA` literals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// Build an `Rgba` from a `0xRRGGBBAA` literal (same digit order as Slint).
pub const fn rgba(hex: u32) -> Rgba {
    Rgba {
        r: (hex >> 24) as u8,
        g: (hex >> 16) as u8,
        b: (hex >> 8) as u8,
        a: hex as u8,
    }
}

// Color math (alpha compositing + WCAG luminance) for the contrast clamp on
// custom colors and the palette gate tests.
impl Rgba {
    /// Alpha-composite `self` over an opaque background, returning the
    /// effective opaque color (what the screen shows).
    pub fn composite_over(self, bg: Rgba) -> Rgba {
        let a = self.a as u32;
        let inv = 255 - a;
        let mix = |fg: u8, back: u8| ((fg as u32 * a + back as u32 * inv + 127) / 255) as u8;
        Rgba {
            r: mix(self.r, bg.r),
            g: mix(self.g, bg.g),
            b: mix(self.b, bg.b),
            a: 255,
        }
    }

    /// WCAG 2.x relative luminance (sRGB linearized, IEC 61966-2-1).
    pub fn relative_luminance(self) -> f32 {
        fn lin(channel: u8) -> f32 {
            let v = channel as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }
}

impl fmt::Display for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "#{:02X}{:02X}{:02X}{:02X}",
            self.r, self.g, self.b, self.a
        )
    }
}

impl From<Rgba> for slint::Color {
    fn from(c: Rgba) -> Self {
        slint::Color::from_argb_u8(c.a, c.r, c.g, c.b)
    }
}

/// WCAG contrast ratio between two opaque colors.
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
    let (la, lb) = (a.relative_luminance(), b.relative_luminance());
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The selectable color themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeId {
    Cinematic,
    Oled,
    HighContrast,
    /// Auto Smart: wallpaper-adaptive premium palette (CAM16/HCT) with
    /// tvOS-inspired frosted glass, neutral backdrops and adaptive behavior
    /// that follows the wallpaper, time of day and system settings.
    AutoSmart,
}

impl ThemeId {
    pub const ALL: [ThemeId; 4] = [
        ThemeId::Cinematic,
        ThemeId::Oled,
        ThemeId::HighContrast,
        ThemeId::AutoSmart,
    ];

    /// Stable identifier used in launch extras, env vars and redb.
    pub const fn as_str(self) -> &'static str {
        match self {
            ThemeId::Cinematic => "cinematic",
            ThemeId::Oled => "oled",
            ThemeId::HighContrast => "high-contrast",
            ThemeId::AutoSmart => "auto-smart",
        }
    }

    /// Human label for a Settings screen row.
    pub const fn label(self) -> &'static str {
        match self {
            ThemeId::Cinematic => "Cinematic",
            ThemeId::Oled => "OLED Black",
            ThemeId::HighContrast => "High Contrast",
            ThemeId::AutoSmart => "Auto Smart",
        }
    }

    /// Parse a theme name; case-insensitive, tolerates common aliases.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cinematic" | "default" | "standard" => Some(ThemeId::Cinematic),
            "oled" | "oled-black" | "oled_black" => Some(ThemeId::Oled),
            "high-contrast" | "high_contrast" | "highcontrast" | "contrast" | "hc" => {
                Some(ThemeId::HighContrast)
            }
            "auto-smart" | "autosmart" | "auto_smart" | "smart" | "auto" => Some(ThemeId::AutoSmart),
            _ => None,
        }
    }

    /// The static preset palette. `AutoSmart` has no fixed palette — it is
    /// generated from the wallpaper key color at runtime. Returns Cinematic
    /// as a safe fallback.
    pub fn palette(self) -> Palette {
        match self {
            ThemeId::Cinematic => Palette::CINEMATIC,
            ThemeId::Oled => Palette::OLED,
            ThemeId::HighContrast => Palette::HIGH_CONTRAST,
            ThemeId::AutoSmart => Palette::CINEMATIC,
        }
    }
}

/// Decide the startup theme. Returns `(theme, explicit)`, where `explicit`
/// means a valid request should be persisted. An unknown request logs and
/// falls back to the saved theme, then to Cinematic.
pub fn resolve(requested: Option<&str>, stored: Option<ThemeId>) -> (ThemeId, bool) {
    if let Some(raw) = requested {
        match ThemeId::parse(raw) {
            Some(id) => return (id, true),
            None => log::warn!(
                "theme: unknown theme {raw:?} (expected oled, high-contrast or cinematic); ignoring"
            ),
        }
    }
    (stored.unwrap_or(ThemeId::Cinematic), false)
}

/// Glass opacity control: percentage of panel opacity, `GLASS_MIN`-`GLASS_MAX`.
/// 65 is the shipped Cinematic look; only Cinematic reacts (OLED Black and
/// High Contrast are fixed-transparency presets by design).
pub const GLASS_DEFAULT: u8 = 65;
pub const GLASS_MIN: u8 = 50;
pub const GLASS_MAX: u8 = 100;

/// Clamp a slider/extra value into the supported opacity range.
pub fn clamp_glass(value: i32) -> u8 {
    value.clamp(GLASS_MIN as i32, GLASS_MAX as i32) as u8
}

/// Rescale one translucent role for the chosen opacity: the palette default
/// encodes the 65% look, so the alpha byte scales linearly from that.
pub fn scale_alpha(base_alpha: u8, opacity: u8) -> u8 {
    ((base_alpha as u32 * opacity as u32) / GLASS_DEFAULT as u32).min(255) as u8
}

/// Keep a color's channels, replace its alpha.
const fn with_alpha(c: Rgba, a: u8) -> Rgba {
    Rgba { a, ..c }
}

/// Accent color swatches selectable in Settings (persisted by id, applied to
/// the accent role family on every theme).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccentId {
    Orange,
    Blue,
    Green,
    Purple,
    Red,
    Teal,
}

impl AccentId {
    pub const ALL: [AccentId; 6] = [
        AccentId::Orange,
        AccentId::Blue,
        AccentId::Green,
        AccentId::Purple,
        AccentId::Red,
        AccentId::Teal,
    ];

    /// Stable identifier used in launch extras, env vars and redb.
    pub const fn as_str(self) -> &'static str {
        match self {
            AccentId::Orange => "orange",
            AccentId::Blue => "blue",
            AccentId::Green => "green",
            AccentId::Purple => "purple",
            AccentId::Red => "red",
            AccentId::Teal => "teal",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            AccentId::Orange => "Orange",
            AccentId::Blue => "Blue",
            AccentId::Green => "Green",
            AccentId::Purple => "Purple",
            AccentId::Red => "Red",
            AccentId::Teal => "Teal",
        }
    }

    /// Parse a swatch name; case-insensitive.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "orange" | "default" => Some(AccentId::Orange),
            "blue" => Some(AccentId::Blue),
            "green" => Some(AccentId::Green),
            "purple" => Some(AccentId::Purple),
            "red" => Some(AccentId::Red),
            "teal" => Some(AccentId::Teal),
            _ => None,
        }
    }

    /// The swatch: (accent, deep variant, focus-ring accent on white pills).
    /// `ring` stays dark enough for 3:1 on the white focus pill and `deep`
    /// holds 3:1 on surfaces; `every_accent_swatch_meets_contrast` pins both.
    pub const fn colors(self) -> (Rgba, Rgba, Rgba) {
        match self {
            AccentId::Orange => (rgba(0xFF9A3CFF), rgba(0xE8762AFF), rgba(0xD96A1FFF)),
            AccentId::Blue => (rgba(0x4DA3FFFF), rgba(0x2E7CCFFF), rgba(0x2E7CCFFF)),
            AccentId::Green => (rgba(0x3DDC6AFF), rgba(0x2AA84FFF), rgba(0x218C40FF)),
            AccentId::Purple => (rgba(0xA06BFFFF), rgba(0x7E4BD6FF), rgba(0x7E4BD6FF)),
            AccentId::Red => (rgba(0xFF5C5CFF), rgba(0xD93A3AFF), rgba(0xD93A3AFF)),
            AccentId::Teal => (rgba(0x35C9C3FF), rgba(0x22A39DFF), rgba(0x1B807BFF)),
        }
    }

    /// The swatch accent's hue in whole degrees: the persisted accent choice
    /// is a hue, and these six resolve to the hand-tuned swatch colors.
    pub const fn hue(self) -> u16 {
        match self {
            AccentId::Orange => 29,
            AccentId::Blue => 211,
            AccentId::Green => 137,
            AccentId::Purple => 261,
            AccentId::Red => 0,
            AccentId::Teal => 178,
        }
    }

    pub fn from_hue(hue: u16) -> Option<Self> {
        AccentId::ALL.into_iter().find(|id| id.hue() == hue)
    }

    pub const fn index(self) -> usize {
        match self {
            AccentId::Orange => 0,
            AccentId::Blue => 1,
            AccentId::Green => 2,
            AccentId::Purple => 3,
            AccentId::Red => 4,
            AccentId::Teal => 5,
        }
    }
}

/// Backdrop glow control: percent knob where `GLOW_DEFAULT` is the preset.
pub const GLOW_DEFAULT: u8 = 50;

/// sRGB from hue (degrees), saturation and lightness (0.0-1.0), opaque.
pub fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> Rgba {
    let h = hue.rem_euclid(360.0) / 60.0;
    let c = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = lightness - c / 2.0;
    let byte = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Rgba {
        r: byte(r),
        g: byte(g),
        b: byte(b),
        a: 255,
    }
}

/// `(hue degrees, saturation, lightness)` of a color, alpha ignored.
pub fn rgb_to_hsl(color: Rgba) -> (f32, f32, f32) {
    let [r, g, b] = [color.r, color.g, color.b].map(|c| c as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let delta = max - min;
    if delta == 0.0 {
        return (0.0, 0.0, lightness);
    }
    let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
    let sextant = if max == r {
        ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    (sextant * 60.0, saturation.min(1.0), lightness)
}

/// Move `color`'s lightness away from the opaque `bg` until it reaches `min`
/// contrast (or hits white/black). Returns whether it changed.
fn lift_to_contrast(color: &mut Rgba, bg: Rgba, min: f32) -> bool {
    let passes = |c: Rgba| contrast_ratio(c.composite_over(bg), bg) >= min;
    if passes(*color) {
        return false;
    }
    let (hue, saturation, mut lightness) = rgb_to_hsl(*color);
    // Darken on light backgrounds (the white focus pill), lighten on dark.
    let step = if bg.relative_luminance() > 0.18 {
        -0.01
    } else {
        0.01
    };
    let alpha = color.a;
    loop {
        lightness = (lightness + step).clamp(0.0, 1.0);
        *color = with_alpha(hsl_to_rgb(hue, saturation, lightness), alpha);
        if passes(*color) || lightness <= 0.0 || lightness >= 1.0 {
            return true;
        }
    }
}

/// `(accent, deep, focus-ring accent)` for any hue. The six swatch hues are
/// their hand-tuned colors; every other hue follows the swatch family's mean
/// saturation/lightness, adjusted to the same contrast floors.
pub fn accent_from_hue(hue: u16) -> (Rgba, Rgba, Rgba) {
    if let Some(swatch) = AccentId::from_hue(hue) {
        return swatch.colors();
    }
    let surface = Palette::CINEMATIC
        .surface
        .composite_over(Palette::CINEMATIC.base);
    let mut accent = hsl_to_rgb(hue as f32, 0.90, 0.63);
    let mut deep = hsl_to_rgb(hue as f32, 0.66, 0.50);
    let mut ring = deep;
    lift_to_contrast(&mut accent, surface, 3.0);
    lift_to_contrast(&mut deep, surface, 3.0);
    lift_to_contrast(&mut ring, Palette::CINEMATIC.inverse_surface, 3.0);
    (accent, deep, ring)
}

/// Built-in home backdrop gradients (`top`, `bottom`) for the "gradients"
/// wallpaper provider; all dark enough for the text floors.
pub const GRADIENTS: [(Rgba, Rgba); 8] = [
    (rgba(0x2B1B4AFF), rgba(0x070A11FF)),
    (rgba(0x0C2E37FF), rgba(0x05090BFF)),
    (rgba(0x3A1420FF), rgba(0x0B0608FF)),
    (rgba(0x14351FFF), rgba(0x050A07FF)),
    (rgba(0x3B2A10FF), rgba(0x0B0805FF)),
    (rgba(0x12285AFF), rgba(0x04060DFF)),
    (rgba(0x351040FF), rgba(0x09050CFF)),
    (rgba(0x262B33FF), rgba(0x07080AFF)),
];

/// Roles the Custom theme panel edits: Slint name and row label.
pub const CUSTOM_ROLES: [(&str, &str); 7] = [
    ("base", "Background"),
    ("on-surface", "Text"),
    ("on-surface-dim", "Secondary text"),
    ("on-surface-faint", "Faint text"),
    ("accent", "Accent"),
    ("accent-deep", "Deep accent"),
    ("focus-ring-accent", "Focus ring"),
];

const HUE_STEPS: u8 = 24;
const LIGHT_LEVELS: [f32; 5] = [0.20, 0.40, 0.55, 0.75, 0.95];
/// The window background stays dark, so it has its own lightness ladder.
const BASE_LIGHT_LEVELS: [f32; 5] = [0.02, 0.04, 0.06, 0.09, 0.12];
const SATURATION_LEVELS: [f32; 3] = [0.15, 0.55, 0.95];

fn light_levels(role: &str) -> &'static [f32; 5] {
    if role == "base" {
        &BASE_LIGHT_LEVELS
    } else {
        &LIGHT_LEVELS
    }
}

/// Keep stored override indexes inside their ladders.
pub fn clamp_indices([hue, light, saturation]: [u8; 3]) -> [u8; 3] {
    [
        hue % HUE_STEPS,
        light.min(LIGHT_LEVELS.len() as u8 - 1),
        saturation.min(SATURATION_LEVELS.len() as u8 - 1),
    ]
}

/// The color an override `[hue step, lightness, saturation]` stands for.
pub fn override_color(role: &str, indices: [u8; 3]) -> Rgba {
    let [hue, light, saturation] = clamp_indices(indices);
    hsl_to_rgb(
        hue as f32 * 15.0,
        SATURATION_LEVELS[saturation as usize],
        light_levels(role)[light as usize],
    )
}

/// The override indexes closest to `color`: where editing a preset role starts.
pub fn nearest_indices(role: &str, color: Rgba) -> [u8; 3] {
    fn nearest(levels: &[f32], value: f32) -> u8 {
        let distance = |level: &f32| (level - value).abs();
        levels
            .iter()
            .enumerate()
            .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
            .map_or(0, |(index, _)| index as u8)
    }
    let (hue, saturation, lightness) = rgb_to_hsl(color);
    [
        (hue / 15.0).round() as u8 % HUE_STEPS,
        nearest(light_levels(role), lightness),
        nearest(&SATURATION_LEVELS, saturation),
    ]
}

/// Enforce the contrast floors on the customizable roles; returns the names of
/// the roles that had to change.
pub fn clamp_appearance(p: &mut Palette) -> Vec<String> {
    const WHITE: Rgba = rgba(0xFFFFFFFF);
    let mut adjusted = Vec::new();
    let mut note = |changed: bool, role: &str| {
        if changed {
            adjusted.push(role.to_string());
        }
    };
    // First the background: unless white reads on it, no text color can.
    let mut base_changed = false;
    let (hue, saturation, mut lightness) = rgb_to_hsl(p.base);
    while contrast_ratio(WHITE, p.base) < 7.0 && lightness > 0.0 {
        lightness = (lightness - 0.01).max(0.0);
        p.base = hsl_to_rgb(hue, saturation, lightness);
        base_changed = true;
    }
    note(base_changed, "base");
    let base = p.base;
    note(lift_to_contrast(&mut p.on_surface, base, 7.0), "on-surface");
    note(
        lift_to_contrast(&mut p.on_surface_dim, base, 7.0),
        "on-surface-dim",
    );
    note(
        lift_to_contrast(&mut p.on_surface_faint, base, 4.5),
        "on-surface-faint",
    );
    let surface = p.surface.composite_over(base);
    note(lift_to_contrast(&mut p.accent, surface, 3.0), "accent");
    note(
        lift_to_contrast(&mut p.accent_deep, surface, 3.0),
        "accent-deep",
    );
    let pill = p.inverse_surface.composite_over(base);
    note(
        lift_to_contrast(&mut p.focus_ring_accent, pill, 3.0),
        "focus-ring-accent",
    );
    adjusted
}

/// Build the palette for an appearance: preset, accent family, gradient, role
/// overrides, glass, glow, then the contrast clamp.
pub fn resolve_appearance(a: &Appearance) -> (Palette, Vec<String>) {
    let id = ThemeId::parse(&a.base_preset).unwrap_or(ThemeId::Cinematic);
    let mut p = match id {
        ThemeId::AutoSmart => {
            // Auto Smart: wallpaper-adaptive palette via CAM16/HCT.
            adaptive_theme::auto_smart_palette(a.smart_key.unwrap_or(0xFF6750A4))
        }
        _ => id.palette(),
    };
    let hue = a.accent_hue.unwrap_or(AccentId::Orange.hue());
    (p.accent, p.accent_deep, p.focus_ring_accent) = accent_from_hue(hue);
    if a.wallpaper.provider == "gradients" {
        (p.backdrop_home_top, p.backdrop_home_bottom) =
            GRADIENTS[a.wallpaper.gradient as usize % GRADIENTS.len()];
    }
    for (role, indices) in &a.overrides {
        if let Some(slot) = p.role_mut(role) {
            *slot = with_alpha(override_color(role, *indices), slot.a);
        }
    }
    // OLED Black and High Contrast are fixed-transparency presets.
    if id == ThemeId::Cinematic {
        for c in [
            &mut p.glass_from,
            &mut p.glass_to,
            &mut p.surface,
            &mut p.surface_raised,
            &mut p.surface_sunken,
        ] {
            c.a = scale_alpha(c.a, a.glass);
        }
    }
    let glow = a.wallpaper.glow;
    for c in [
        &mut p.backdrop_home_a,
        &mut p.backdrop_home_b,
        &mut p.backdrop_live_a,
        &mut p.backdrop_live_b,
        &mut p.backdrop_guide_a,
        &mut p.backdrop_guide_b,
        &mut p.backdrop_apps_a,
        &mut p.backdrop_apps_b,
        &mut p.backdrop_search_a,
        &mut p.backdrop_search_b,
        &mut p.backdrop_radio_a,
        &mut p.backdrop_radio_b,
    ] {
        c.a = ((c.a as u32 * glow as u32) / GLOW_DEFAULT as u32).min(255) as u8;
    }
    let adjusted = clamp_appearance(&mut p);
    p.accent_halo_fill = with_alpha(p.accent, 0x1F);
    p.accent_halo_rim = with_alpha(p.accent, 0x73);
    for c in [
        &mut p.focus_halo_fill,
        &mut p.focus_halo_rim,
        &mut p.accent_halo_fill,
        &mut p.accent_halo_rim,
    ] {
        c.a = ((c.a as u32 * a.focus_glow as u32) / GLOW_DEFAULT as u32).min(255) as u8;
    }
    (p, adjusted)
}

fn corner_scale(style: &str) -> f32 {
    match style {
        "sharp" => 0.0,
        "round" => 1.6,
        _ => 1.0,
    }
}

/// Write the resolved appearance onto the live Slint `Palette` global (every
/// role, so none goes stale) and the look knobs onto `Tokens`. `device_reduce`
/// is the system's reduced-motion request, honoured by `motion_mode: auto`.
/// Returns the roles the contrast clamp adjusted.
pub fn apply_appearance(ui: &crate::AppWindow, a: &Appearance, device_reduce: bool) -> Vec<String> {
    use slint::ComponentHandle;
    let (palette, adjusted) = resolve_appearance(a);
    palette.apply(&ui.global::<crate::Palette>());
    let tokens = ui.global::<crate::Tokens>();
    tokens.set_font_scale(f32::from(a.text_scale) / 100.0);
    tokens.set_corner_scale(corner_scale(&a.corner_style));
    tokens.set_icon_shape(a.icon_shape.as_str().into());
    tokens.set_icon_tint(a.icon_tint);
    tokens.set_motion_reduce(a.motion_reduced(device_reduce));
    tokens.set_clock_style(a.clock_style.as_str().into());
    tokens.set_clock_show_date(a.clock_show_date);
    tokens.set_focus_border_scale(f32::from(a.focus_border));
    adjusted
}

/// Single source for the palette roles: Slint property name => Rust field and
/// Slint setter. `entries()` and `apply()` are generated from this list, and a
/// test checks it against `ui/palette.slint`.
macro_rules! palette_roles {
    ($($slint:literal => $field:ident / $setter:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct Palette {
            $(pub $field: Rgba,)*
        }

        impl Palette {
            /// Every role as `(slint-name, value)` in declaration order.
            #[cfg_attr(not(test), allow(dead_code))]
            pub fn entries(&self) -> Vec<(&'static str, Rgba)> {
                vec![$(($slint, self.$field),)*]
            }

            /// Set every role on the Slint global (never leaves a stale role).
            pub fn apply(self, global: &crate::Palette) {
                $(global.$setter(self.$field.into());)*
            }
        }
    };
}

palette_roles! {
    "base" => base / set_base,
    "surface" => surface / set_surface,
    "surface-raised" => surface_raised / set_surface_raised,
    "surface-sunken" => surface_sunken / set_surface_sunken,
    "glass-from" => glass_from / set_glass_from,
    "glass-to" => glass_to / set_glass_to,
    "glass-edge" => glass_edge / set_glass_edge,
    "on-surface" => on_surface / set_on_surface,
    "on-surface-dim" => on_surface_dim / set_on_surface_dim,
    "on-surface-faint" => on_surface_faint / set_on_surface_faint,
    "inverse-surface" => inverse_surface / set_inverse_surface,
    "on-inverse-surface" => on_inverse_surface / set_on_inverse_surface,
    "on-inverse-surface-dim" => on_inverse_surface_dim / set_on_inverse_surface_dim,
    "outline" => outline / set_outline,
    "outline-strong" => outline_strong / set_outline_strong,
    "focus-ring" => focus_ring / set_focus_ring,
    "focus-ring-accent" => focus_ring_accent / set_focus_ring_accent,
    "focus-halo-fill" => focus_halo_fill / set_focus_halo_fill,
    "focus-halo-rim" => focus_halo_rim / set_focus_halo_rim,
    "accent" => accent / set_accent,
    "accent-deep" => accent_deep / set_accent_deep,
    "accent-halo-fill" => accent_halo_fill / set_accent_halo_fill,
    "accent-halo-rim" => accent_halo_rim / set_accent_halo_rim,
    "success" => success / set_success,
    "warning" => warning / set_warning,
    "danger" => danger / set_danger,
    "track" => track / set_track,
    "control-idle" => control_idle / set_control_idle,
    "skeleton-soft" => skeleton_soft / set_skeleton_soft,
    "skeleton-strong" => skeleton_strong / set_skeleton_strong,
    "artwork-from" => artwork_from / set_artwork_from,
    "artwork-to" => artwork_to / set_artwork_to,
    "featured-from" => featured_from / set_featured_from,
    "featured-to" => featured_to / set_featured_to,
    "scrim-transparent" => scrim_transparent / set_scrim_transparent,
    "scrim" => scrim / set_scrim,
    "scrim-strong" => scrim_strong / set_scrim_strong,
    "video-black" => video_black / set_video_black,
    "video-scrim-transparent" => video_scrim_transparent / set_video_scrim_transparent,
    "video-scrim" => video_scrim / set_video_scrim,
    "overlay-perf" => overlay_perf / set_overlay_perf,
    "overlay-build" => overlay_build / set_overlay_build,
    "backdrop-home-top" => backdrop_home_top / set_backdrop_home_top,
    "backdrop-home-bottom" => backdrop_home_bottom / set_backdrop_home_bottom,
    "backdrop-home-a" => backdrop_home_a / set_backdrop_home_a,
    "backdrop-home-b" => backdrop_home_b / set_backdrop_home_b,
    "backdrop-live-top" => backdrop_live_top / set_backdrop_live_top,
    "backdrop-live-bottom" => backdrop_live_bottom / set_backdrop_live_bottom,
    "backdrop-live-a" => backdrop_live_a / set_backdrop_live_a,
    "backdrop-live-b" => backdrop_live_b / set_backdrop_live_b,
    "backdrop-guide-top" => backdrop_guide_top / set_backdrop_guide_top,
    "backdrop-guide-bottom" => backdrop_guide_bottom / set_backdrop_guide_bottom,
    "backdrop-guide-a" => backdrop_guide_a / set_backdrop_guide_a,
    "backdrop-guide-b" => backdrop_guide_b / set_backdrop_guide_b,
    "backdrop-apps-top" => backdrop_apps_top / set_backdrop_apps_top,
    "backdrop-apps-bottom" => backdrop_apps_bottom / set_backdrop_apps_bottom,
    "backdrop-apps-a" => backdrop_apps_a / set_backdrop_apps_a,
    "backdrop-apps-b" => backdrop_apps_b / set_backdrop_apps_b,
    "backdrop-search-top" => backdrop_search_top / set_backdrop_search_top,
    "backdrop-search-bottom" => backdrop_search_bottom / set_backdrop_search_bottom,
    "backdrop-search-a" => backdrop_search_a / set_backdrop_search_a,
    "backdrop-search-b" => backdrop_search_b / set_backdrop_search_b,
    "backdrop-radio-top" => backdrop_radio_top / set_backdrop_radio_top,
    "backdrop-radio-bottom" => backdrop_radio_bottom / set_backdrop_radio_bottom,
    "backdrop-radio-a" => backdrop_radio_a / set_backdrop_radio_a,
    "backdrop-radio-b" => backdrop_radio_b / set_backdrop_radio_b,
}

impl Palette {
    /// The customizable role named like its Slint property.
    pub fn role_mut(&mut self, role: &str) -> Option<&mut Rgba> {
        Some(match role {
            "base" => &mut self.base,
            "on-surface" => &mut self.on_surface,
            "on-surface-dim" => &mut self.on_surface_dim,
            "on-surface-faint" => &mut self.on_surface_faint,
            "accent" => &mut self.accent,
            "accent-deep" => &mut self.accent_deep,
            "focus-ring-accent" => &mut self.focus_ring_accent,
            _ => return None,
        })
    }

    /// Default theme: tvOS-style frosted glass (white tints) over neutral
    /// charcoal backdrops, white focus pill and ring, orange accent reserved
    /// for live/guide emphasis.
    pub const CINEMATIC: Palette = Palette {
        base: rgba(0x0A0A0AFF),
        surface: rgba(0xFFFFFF12),
        surface_raised: rgba(0xFFFFFF1F),
        surface_sunken: rgba(0xFFFFFF0A),
        glass_from: rgba(0xFFFFFF14),
        glass_to: rgba(0xFFFFFF0A),
        glass_edge: rgba(0xFFFFFF47),
        on_surface: rgba(0xFFFFFFFF),
        on_surface_dim: rgba(0xCCCCD1FF),
        on_surface_faint: rgba(0xA5A5AAFF),
        inverse_surface: rgba(0xFFFFFFFF),
        on_inverse_surface: rgba(0x0E0E0FFF),
        on_inverse_surface_dim: rgba(0x55555AFF),
        outline: rgba(0xFFFFFF2E),
        outline_strong: rgba(0xFFFFFF47),
        focus_ring: rgba(0xFFFFFFFF),
        focus_ring_accent: rgba(0xD96A1FFF),
        focus_halo_fill: rgba(0xFFFFFF1A),
        focus_halo_rim: rgba(0xFFFFFF66),
        accent: rgba(0xFF9A3CFF),
        accent_deep: rgba(0xE8762AFF),
        accent_halo_fill: rgba(0xFF9A3C1F),
        accent_halo_rim: rgba(0xFF9A3C73),
        success: rgba(0x30D158FF),
        warning: rgba(0xFFD60AFF),
        danger: rgba(0xFF453AFF),
        track: rgba(0xFFFFFF33),
        control_idle: rgba(0xFFFFFF14),
        skeleton_soft: rgba(0xFFFFFF0D),
        skeleton_strong: rgba(0xFFFFFF1C),
        artwork_from: rgba(0x28282BFF),
        artwork_to: rgba(0x101011FF),
        featured_from: rgba(0x333336FF),
        featured_to: rgba(0x0F0F10FF),
        scrim_transparent: rgba(0x05050500),
        scrim: rgba(0x050505D9),
        scrim_strong: rgba(0x050505E6),
        video_black: rgba(0x000000FF),
        video_scrim_transparent: rgba(0x00000000),
        video_scrim: rgba(0x000000B3),
        overlay_perf: rgba(0x808083FF),
        overlay_build: rgba(0x86868BFF),
        backdrop_home_top: rgba(0x1C1C1EFF),
        backdrop_home_bottom: rgba(0x080808FF),
        backdrop_home_a: rgba(0xFFFFFF12),
        backdrop_home_b: rgba(0xFF9A3C26),
        backdrop_live_top: rgba(0x1C1C1EFF),
        backdrop_live_bottom: rgba(0x080808FF),
        backdrop_live_a: rgba(0xFFFFFF12),
        backdrop_live_b: rgba(0xFF9A3C1C),
        backdrop_guide_top: rgba(0x1C1C1EFF),
        backdrop_guide_bottom: rgba(0x080808FF),
        backdrop_guide_a: rgba(0xFFFFFF12),
        backdrop_guide_b: rgba(0xFFB35C26),
        backdrop_apps_top: rgba(0x1C1C1EFF),
        backdrop_apps_bottom: rgba(0x080808FF),
        backdrop_apps_a: rgba(0xFFFFFF12),
        backdrop_apps_b: rgba(0xFF9A3C1A),
        backdrop_search_top: rgba(0x1C1C1EFF),
        backdrop_search_bottom: rgba(0x080808FF),
        backdrop_search_a: rgba(0xFFFFFF12),
        backdrop_search_b: rgba(0xFF9A3C1C),
        backdrop_radio_top: rgba(0x1C1C1EFF),
        backdrop_radio_bottom: rgba(0x080808FF),
        backdrop_radio_a: rgba(0xFFFFFF12),
        backdrop_radio_b: rgba(0xFF9A3C22),
    };

    /// OLED: true-black base and backdrop floors, near-opaque dark panels,
    /// slightly brighter secondary text, same accent and focus language.
    /// Meets the same contrast gates as Cinematic.
    pub const OLED: Palette = Palette {
        base: rgba(0x000000FF),
        surface: rgba(0x0E1117F2),
        surface_raised: rgba(0x181C25F2),
        surface_sunken: rgba(0x07090DF2),
        glass_from: rgba(0x181C25F2),
        glass_to: rgba(0x0C0F16F2),
        glass_edge: rgba(0xFFFFFF3D),
        on_surface_dim: rgba(0xC6CCD6FF),
        on_surface_faint: rgba(0x98A1B0FF),
        on_inverse_surface: rgba(0x0A0C10FF),
        on_inverse_surface_dim: rgba(0x4E5665FF),
        outline: rgba(0xFFFFFF22),
        outline_strong: rgba(0xFFFFFF3D),
        track: rgba(0xFFFFFF3D),
        control_idle: rgba(0xFFFFFF1A),
        skeleton_soft: rgba(0xFFFFFF12),
        skeleton_strong: rgba(0xFFFFFF24),
        artwork_from: rgba(0x0F1622FF),
        artwork_to: rgba(0x000000FF),
        featured_from: rgba(0x162A44FF),
        featured_to: rgba(0x030508FF),
        scrim_transparent: rgba(0x00000000),
        scrim: rgba(0x000000D9),
        scrim_strong: rgba(0x000000F0),
        overlay_perf: rgba(0x8E96A3FF),
        overlay_build: rgba(0x8E96A3FF),
        backdrop_home_top: rgba(0x0A1119FF),
        backdrop_home_bottom: rgba(0x000000FF),
        backdrop_home_a: rgba(0x2E6B8C26),
        backdrop_home_b: rgba(0xFF9A3C14),
        backdrop_live_top: rgba(0x081310FF),
        backdrop_live_bottom: rgba(0x000000FF),
        backdrop_live_a: rgba(0x1F7A5A24),
        backdrop_live_b: rgba(0xFF9A3C12),
        backdrop_guide_top: rgba(0x0B130FFF),
        backdrop_guide_bottom: rgba(0x000000FF),
        backdrop_guide_a: rgba(0x2E8B5724),
        backdrop_guide_b: rgba(0xFFB35C14),
        backdrop_apps_top: rgba(0x090E17FF),
        backdrop_apps_bottom: rgba(0x000000FF),
        backdrop_apps_a: rgba(0x3E5D9A22),
        backdrop_apps_b: rgba(0xFF9A3C10),
        backdrop_search_top: rgba(0x0A0F1CFF),
        backdrop_search_bottom: rgba(0x000000FF),
        backdrop_search_a: rgba(0x4A5DB022),
        backdrop_search_b: rgba(0xFF9A3C10),
        backdrop_radio_top: rgba(0x100A17FF),
        backdrop_radio_bottom: rgba(0x000000FF),
        backdrop_radio_a: rgba(0x7B4FD622),
        backdrop_radio_b: rgba(0xFF9A3C14),
        ..Palette::CINEMATIC
    };

    /// High contrast: opaque surfaces on pure black, flat backdrops (no glow
    /// fields), brighter text and outlines, brighter accent, dark ring on the
    /// white focus pill. Built for distance viewing and low vision.
    pub const HIGH_CONTRAST: Palette = Palette {
        base: rgba(0x000000FF),
        surface: rgba(0x0D0D0DFF),
        surface_raised: rgba(0x1F1F1FFF),
        surface_sunken: rgba(0x000000FF),
        glass_from: rgba(0x0D0D0DFF),
        glass_to: rgba(0x0D0D0DFF),
        glass_edge: rgba(0xFFFFFF80),
        on_surface_dim: rgba(0xF5F5F5FF),
        on_surface_faint: rgba(0xE0E0E0FF),
        inverse_surface: rgba(0xFFFFFFFF),
        on_inverse_surface: rgba(0x000000FF),
        on_inverse_surface_dim: rgba(0x262626FF),
        outline: rgba(0xFFFFFF80),
        outline_strong: rgba(0xFFFFFFB3),
        focus_ring: rgba(0xFFFFFFFF),
        focus_ring_accent: rgba(0x000000FF),
        focus_halo_fill: rgba(0xFFFFFF40),
        focus_halo_rim: rgba(0xFFFFFFFF),
        accent: rgba(0xFFB84DFF),
        accent_deep: rgba(0xFF9A3CFF),
        accent_halo_fill: rgba(0xFFC24D40),
        accent_halo_rim: rgba(0xFFC24DFF),
        success: rgba(0x3DDC6AFF),
        warning: rgba(0xFFE14DFF),
        danger: rgba(0xFF6B61FF),
        track: rgba(0xFFFFFF66),
        control_idle: rgba(0xFFFFFF26),
        skeleton_soft: rgba(0xFFFFFF1F),
        skeleton_strong: rgba(0xFFFFFF40),
        artwork_from: rgba(0x242424FF),
        artwork_to: rgba(0x000000FF),
        featured_from: rgba(0x1C1C1CFF),
        featured_to: rgba(0x000000FF),
        scrim_transparent: rgba(0x00000000),
        scrim: rgba(0x000000E6),
        scrim_strong: rgba(0x000000FF),
        overlay_perf: rgba(0xE6E6E6FF),
        overlay_build: rgba(0xCCCCCCFF),
        backdrop_home_top: rgba(0x000000FF),
        backdrop_home_bottom: rgba(0x000000FF),
        backdrop_home_a: rgba(0x00000000),
        backdrop_home_b: rgba(0x00000000),
        backdrop_live_top: rgba(0x000000FF),
        backdrop_live_bottom: rgba(0x000000FF),
        backdrop_live_a: rgba(0x00000000),
        backdrop_live_b: rgba(0x00000000),
        backdrop_guide_top: rgba(0x000000FF),
        backdrop_guide_bottom: rgba(0x000000FF),
        backdrop_guide_a: rgba(0x00000000),
        backdrop_guide_b: rgba(0x00000000),
        backdrop_apps_top: rgba(0x000000FF),
        backdrop_apps_bottom: rgba(0x000000FF),
        backdrop_apps_a: rgba(0x00000000),
        backdrop_apps_b: rgba(0x00000000),
        backdrop_search_top: rgba(0x000000FF),
        backdrop_search_bottom: rgba(0x000000FF),
        backdrop_search_a: rgba(0x00000000),
        backdrop_search_b: rgba(0x00000000),
        backdrop_radio_top: rgba(0x000000FF),
        backdrop_radio_bottom: rgba(0x000000FF),
        backdrop_radio_a: rgba(0x00000000),
        backdrop_radio_b: rgba(0x00000000),
        ..Palette::CINEMATIC
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Per-screen backdrop role names checked against every preset.
    const SCREENS: [&str; 6] = ["home", "live", "guide", "apps", "search", "radio"];
    use std::path::Path;

    /// Parse the `Palette` global from `ui/palette.slint`:
    /// `in-out property <color> name: #HEX;` -> (name, RGBA).
    fn parse_slint_palette(src: &str) -> Vec<(String, Rgba)> {
        let mut roles = Vec::new();
        for line in src.lines() {
            let Some(rest) = line.trim().strip_prefix("in-out property <color> ") else {
                continue;
            };
            let (name, value) = rest.split_once(':').expect("role has a default");
            let hex = value
                .trim()
                .trim_end_matches(';')
                .trim()
                .trim_start_matches('#');
            let raw = u32::from_str_radix(hex, 16).expect("hex color literal");
            let color = match hex.len() {
                6 => rgba((raw << 8) | 0xFF),
                8 => rgba(raw),
                _ => panic!("unexpected hex length for {name}: {hex}"),
            };
            roles.push((name.trim().to_string(), color));
        }
        roles
    }

    fn raw_hex_color(src: &str) -> Option<String> {
        let bytes = src.as_bytes();
        let is_hex = |b: u8| b.is_ascii_hexdigit();
        for i in 0..bytes.len() {
            if bytes[i] != b'#' {
                continue;
            }
            let hex_len = bytes[i + 1..].iter().take_while(|b| is_hex(**b)).count();
            let after = bytes.get(i + 1 + hex_len).copied();
            let boundary = matches!(after, None | Some(b';') | Some(b' '));
            if (hex_len == 6 || hex_len == 8) && boundary {
                return Some(src[i..i + 1 + hex_len].to_string());
            }
        }
        None
    }

    fn ui_dir() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/ui"))
    }

    fn collect_slint_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("ui dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                collect_slint_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "slint") {
                out.push(path);
            }
        }
    }

    #[test]
    fn theme_names_parse_and_aliases_work() {
        assert_eq!(ThemeId::parse("cinematic"), Some(ThemeId::Cinematic));
        assert_eq!(ThemeId::parse(" Default "), Some(ThemeId::Cinematic));
        assert_eq!(ThemeId::parse("OLED"), Some(ThemeId::Oled));
        assert_eq!(ThemeId::parse("oled-black"), Some(ThemeId::Oled));
        assert_eq!(ThemeId::parse("high-contrast"), Some(ThemeId::HighContrast));
        assert_eq!(ThemeId::parse("hc"), Some(ThemeId::HighContrast));
        assert_eq!(ThemeId::parse("solarized"), None);
        assert_eq!(ThemeId::parse(""), None);
        for id in ThemeId::ALL {
            assert_eq!(ThemeId::parse(id.as_str()), Some(id));
            assert!(!id.label().is_empty());
        }
    }

    #[test]
    fn explicit_theme_wins_and_unknown_falls_back_to_stored_then_cinematic() {
        assert_eq!(
            resolve(Some("oled"), Some(ThemeId::HighContrast)),
            (ThemeId::Oled, true)
        );
        assert_eq!(
            resolve(Some("bogus"), Some(ThemeId::Oled)),
            (ThemeId::Oled, false)
        );
        assert_eq!(resolve(None, Some(ThemeId::Oled)), (ThemeId::Oled, false));
        assert_eq!(resolve(None, None), (ThemeId::Cinematic, false));
        assert_eq!(resolve(Some("bogus"), None), (ThemeId::Cinematic, false));
    }

    #[test]
    fn slint_palette_roles_match_rust_and_cinematic_defaults() {
        let src = include_str!("../ui/palette.slint");
        let slint_roles = parse_slint_palette(src);
        let rust_roles = Palette::CINEMATIC.entries();
        let slint_names: Vec<&str> = slint_roles.iter().map(|(n, _)| n.as_str()).collect();
        let rust_names: Vec<&str> = rust_roles.iter().map(|(n, _)| *n).collect();
        assert_eq!(
            slint_names, rust_names,
            "ui/palette.slint and theme.rs role lists drifted"
        );
        for ((name, slint_value), (_, rust_value)) in slint_roles.iter().zip(&rust_roles) {
            assert_eq!(
                slint_value, rust_value,
                "Palette.{name} default must equal Palette::CINEMATIC"
            );
        }
        assert!(slint_names.len() >= 60, "unexpectedly few palette roles");
    }

    #[test]
    fn only_palette_declares_raw_colors() {
        let mut files = Vec::new();
        collect_slint_files(ui_dir(), &mut files);
        assert!(files.len() >= 15, "ui scan found too few files");
        for path in &files {
            let name = path.file_name().unwrap().to_string_lossy();
            let src = std::fs::read_to_string(path).expect("slint source");
            if name == "palette.slint" {
                continue;
            }
            if let Some(hex) = raw_hex_color(&src) {
                panic!("{name} declares a raw color {hex}; use Palette.* instead");
            }
        }
        let tokens = std::fs::read_to_string(ui_dir().join("tokens.slint")).unwrap();
        assert!(
            !tokens.contains("property <color>"),
            "tokens.slint must stay structural (colors live in palette.slint)"
        );
    }

    #[test]
    fn contrast_ratio_matches_wcag_reference_points() {
        let black = rgba(0x000000FF);
        let white = rgba(0xFFFFFFFF);
        assert!((contrast_ratio(black, white) - 21.0).abs() < 0.01);
        assert!((contrast_ratio(white, white) - 1.0).abs() < 0.001);
        // Opaque composite is a no-op; half transparent blends evenly.
        let mid = rgba(0xFFFFFF80).composite_over(black);
        assert!(mid.r >= 127 && mid.r <= 128 && mid.a == 255);
    }

    /// WCAG 2.2 AA: >= 4.5:1 normal text (we hold primary + dim text to the
    /// 7:1 AAA bar), >= 3:1 for large text and non-text UI boundaries.
    fn contrast_failures(p: &Palette) -> Vec<String> {
        let mut fails = Vec::new();
        let mut check = |label: &str, fg: Rgba, bg: Rgba, min: f32| {
            let ratio = contrast_ratio(fg, bg);
            if ratio < min {
                fails.push(format!("{label}: {fg} on {bg} = {ratio:.2}:1 < {min:.1}:1"));
            }
        };
        let base = p.base;
        for (name, surface) in [
            ("surface", p.surface),
            ("surface-raised", p.surface_raised),
            ("surface-sunken", p.surface_sunken),
            ("glass-from", p.glass_from),
            ("glass-to", p.glass_to),
        ] {
            let bg = surface.composite_over(base);
            check(&format!("on-surface / {name}"), p.on_surface, bg, 7.0);
            check(
                &format!("on-surface-dim / {name}"),
                p.on_surface_dim,
                bg,
                7.0,
            );
            check(
                &format!("on-surface-faint / {name}"),
                p.on_surface_faint,
                bg,
                4.5,
            );
            check(&format!("accent / {name}"), p.accent, bg, 3.0);
            check(&format!("accent-deep / {name}"), p.accent_deep, bg, 3.0);
            check(&format!("success / {name}"), p.success, bg, 3.0);
            check(&format!("warning / {name}"), p.warning, bg, 3.0);
            check(&format!("danger / {name}"), p.danger, bg, 3.0);
            check(&format!("focus-ring / {name}"), p.focus_ring, bg, 3.0);
        }
        check(
            "on-inverse-surface / inverse-surface",
            p.on_inverse_surface,
            p.inverse_surface,
            7.0,
        );
        check(
            "on-inverse-surface-dim / inverse-surface",
            p.on_inverse_surface_dim,
            p.inverse_surface,
            4.5,
        );
        check(
            "focus-ring-accent / inverse-surface",
            p.focus_ring_accent,
            p.inverse_surface,
            3.0,
        );
        check("overlay-perf / base", p.overlay_perf, base, 4.5);
        check("overlay-build / base", p.overlay_build, base, 4.5);
        check("focus-ring / base", p.focus_ring, base, 3.0);
        let entries = p.entries();
        for screen in SCREENS {
            for edge in ["top", "bottom"] {
                let role = format!("backdrop-{screen}-{edge}");
                let (_, color) = entries
                    .iter()
                    .find(|(n, _)| *n == role)
                    .expect("backdrop role exists");
                let bg = color.composite_over(base);
                check(&format!("on-surface / {role}"), p.on_surface, bg, 7.0);
                check(
                    &format!("on-surface-dim / {role}"),
                    p.on_surface_dim,
                    bg,
                    4.5,
                );
                check(
                    &format!("on-surface-faint / {role}"),
                    p.on_surface_faint,
                    bg,
                    4.5,
                );
            }
        }
        fails
    }

    #[test]
    fn every_theme_meets_wcag_aa_contrast() {
        for id in ThemeId::ALL {
            let failures = contrast_failures(&id.palette());
            assert!(
                failures.is_empty(),
                "theme {} fails WCAG AA pairs:\n  {}",
                id.as_str(),
                failures.join("\n  ")
            );
        }
    }

    #[test]
    fn presets_are_visually_distinct_and_keep_focus_language() {
        // OLED flattens to true black; High Contrast is opaque and flat.
        assert_eq!(Palette::OLED.base, rgba(0x000000FF));
        assert_eq!(Palette::HIGH_CONTRAST.base, rgba(0x000000FF));
        assert_eq!(Palette::HIGH_CONTRAST.surface.a, 255);
        for screen in SCREENS {
            let entries = Palette::HIGH_CONTRAST.entries();
            for suffix in ["a", "b"] {
                let role = format!("backdrop-{screen}-{suffix}");
                let (_, color) = entries.iter().find(|(n, _)| *n == role).unwrap();
                assert_eq!(color.a, 0, "high-contrast {role} glow must be off");
            }
        }
        // Cinematic keeps its translucent frosted glass.
        assert_ne!(Palette::CINEMATIC.surface.a, 255);
        assert_ne!(Palette::CINEMATIC.glass_from.a, 255);
        assert_ne!(Palette::CINEMATIC.glass_from, Palette::CINEMATIC.glass_to);
        assert_ne!(Palette::CINEMATIC.accent, Palette::HIGH_CONTRAST.accent);
        assert_ne!(Palette::CINEMATIC.surface, Palette::OLED.surface);
    }

    #[test]
    fn cinematic_materials_and_backdrops_are_neutral() {
        for (name, c) in Palette::CINEMATIC.entries() {
            let material = name == "base"
                || ["surface", "glass-", "artwork-", "featured-", "scrim"]
                    .iter()
                    .any(|prefix| name.starts_with(prefix))
                || (name.starts_with("backdrop-") && !name.ends_with("-b"));
            if material {
                let channels = [c.r, c.g, c.b];
                let spread = channels.iter().max().unwrap() - channels.iter().min().unwrap();
                assert!(spread <= 3, "{name} {c} is tinted");
            }
        }
    }

    /// The home stack with a pure white photo, the worst case for white-tinted
    /// glass: the frosted frame clamps its mean to ADAPTIVE_TARGET_LUMA
    /// (wallpaper.rs), then dim, auto scrim, then the panel.
    #[test]
    fn frosted_panels_stay_readable_over_a_white_wallpaper() {
        const AUTO_SCRIM: f32 = 0.45; // Tokens.wallpaper-scrim-auto
        let p = Palette::CINEMATIC;
        let photo_gray = crate::wallpaper::ADAPTIVE_TARGET_LUMA as u8;
        let dim = u32::from(Appearance::default().wallpaper.dim);
        let photo = Rgba {
            r: photo_gray,
            g: photo_gray,
            b: photo_gray,
            a: ((100 - dim) * 255 / 100) as u8,
        };
        let scrim = with_alpha(p.scrim, (AUTO_SCRIM * 255.0).round() as u8);
        let backdrop = scrim.composite_over(photo.composite_over(p.backdrop_home_top));
        for panel in [p.glass_from, p.glass_to] {
            let bg = panel.composite_over(backdrop);
            assert!(contrast_ratio(p.on_surface, bg) >= 7.0, "primary on {bg}");
            assert!(contrast_ratio(p.on_surface_dim, bg) >= 4.5, "dim on {bg}");
            assert!(
                contrast_ratio(p.on_surface_faint, bg) >= 4.5,
                "faint on {bg}"
            );
            println!(
                "white wallpaper {bg}: primary {:.2} dim {:.2} faint {:.2}",
                contrast_ratio(p.on_surface, bg),
                contrast_ratio(p.on_surface_dim, bg),
                contrast_ratio(p.on_surface_faint, bg),
            );
        }
    }

    /// The glass slider must not be able to produce unreadable panels: the
    /// extremes (0 dim, 100% glass) over the same white photo.
    #[test]
    fn glass_slider_extremes_over_a_white_wallpaper() {
        const AUTO_SCRIM: f32 = 0.45;
        let p = Palette::CINEMATIC;
        let photo_gray = crate::wallpaper::ADAPTIVE_TARGET_LUMA as u8;
        // dim 0: the photo fully covers the backdrop.
        let photo = Rgba {
            r: photo_gray,
            g: photo_gray,
            b: photo_gray,
            a: 255,
        };
        let scrim = with_alpha(p.scrim, (AUTO_SCRIM * 255.0).round() as u8);
        let backdrop = scrim.composite_over(photo.composite_over(p.backdrop_home_top));
        for panel in [p.glass_from, p.glass_to] {
            let bg = panel.composite_over(backdrop);
            assert!(
                contrast_ratio(p.on_surface_faint, bg) >= 4.5,
                "faint at dim 0 on {bg}"
            );
        }
        // Glass 100%: scale_alpha rescales the 65% baseline linearly.
        let alpha = scale_alpha(0x14, 100);
        let full = Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: alpha,
        };
        let bg = full.composite_over(backdrop);
        assert!(
            contrast_ratio(p.on_surface_faint, bg) >= 4.5,
            "faint at glass 100% on {bg}"
        );
    }

    /// Report helper: `cargo test print_cinematic_contrast -- --nocapture`.
    #[test]
    #[ignore]
    fn print_cinematic_contrast() {
        let p = Palette::CINEMATIC;
        let backdrop = p.backdrop_home_top;
        for (name, c) in [
            ("surface", p.surface),
            ("surface-raised", p.surface_raised),
            ("surface-sunken", p.surface_sunken),
            ("glass-from", p.glass_from),
            ("glass-to", p.glass_to),
            ("base", p.base),
            ("backdrop-top", backdrop),
        ] {
            let bg = c.composite_over(p.base);
            println!(
                "{name} {bg}: primary {:.2} dim {:.2} faint {:.2} accent {:.2} deep {:.2}",
                contrast_ratio(p.on_surface, bg),
                contrast_ratio(p.on_surface_dim, bg),
                contrast_ratio(p.on_surface_faint, bg),
                contrast_ratio(p.accent, bg),
                contrast_ratio(p.accent_deep, bg),
            );
        }
        println!(
            "overlay-perf {:.2} overlay-build {:.2} on-inverse {:.2} on-inverse-dim {:.2}",
            contrast_ratio(p.overlay_perf, p.base),
            contrast_ratio(p.overlay_build, p.base),
            contrast_ratio(p.on_inverse_surface, p.inverse_surface),
            contrast_ratio(p.on_inverse_surface_dim, p.inverse_surface),
        );
    }

    #[test]
    fn accent_swatches_parse_and_index() {
        assert_eq!(AccentId::parse("BLUE"), Some(AccentId::Blue));
        assert_eq!(AccentId::parse(" default "), Some(AccentId::Orange));
        assert_eq!(AccentId::parse("chartreuse"), None);
        for (i, id) in AccentId::ALL.iter().enumerate() {
            assert_eq!(id.index(), i);
            assert_eq!(AccentId::parse(id.as_str()), Some(*id));
        }
    }

    #[test]
    fn every_accent_swatch_meets_contrast() {
        let bg = Palette::CINEMATIC
            .surface
            .composite_over(Palette::CINEMATIC.base);
        for id in AccentId::ALL {
            let (accent, deep, ring) = id.colors();
            assert!(
                contrast_ratio(accent, bg) >= 3.0,
                "accent {id:?} on surfaces"
            );
            assert!(
                contrast_ratio(deep, bg) >= 3.0,
                "accent-deep {id:?} on surfaces"
            );
            assert!(
                contrast_ratio(ring, rgba(0xFFFFFFFF)) >= 3.0,
                "ring {id:?} on white pill"
            );
        }
    }

    #[test]
    fn hsl_conversion_matches_known_hues() {
        assert_eq!(hsl_to_rgb(0.0, 1.0, 0.5), rgba(0xFF0000FF));
        assert_eq!(hsl_to_rgb(120.0, 1.0, 0.5), rgba(0x00FF00FF));
        assert_eq!(hsl_to_rgb(240.0, 1.0, 0.5), rgba(0x0000FFFF));
        assert_eq!(hsl_to_rgb(60.0, 1.0, 0.5), rgba(0xFFFF00FF));
        assert_eq!(hsl_to_rgb(200.0, 0.0, 1.0), rgba(0xFFFFFFFF));
        let (hue, saturation, lightness) = rgb_to_hsl(rgba(0x0000FFFF));
        assert_eq!((hue, saturation, lightness), (240.0, 1.0, 0.5));
    }

    #[test]
    fn swatch_hues_are_pinned_to_their_colors() {
        for id in AccentId::ALL {
            let (accent, _, _) = id.colors();
            assert_eq!(rgb_to_hsl(accent).0.round() as u16, id.hue(), "{id:?}");
            assert_eq!(accent_from_hue(id.hue()), id.colors(), "{id:?}");
        }
    }

    #[test]
    fn every_hue_meets_the_accent_floors() {
        let bg = Palette::CINEMATIC
            .surface
            .composite_over(Palette::CINEMATIC.base);
        for hue in 0..360 {
            let (accent, deep, ring) = accent_from_hue(hue);
            assert!(contrast_ratio(accent, bg) >= 3.0, "accent {hue}");
            assert!(contrast_ratio(deep, bg) >= 3.0, "deep {hue}");
            assert!(contrast_ratio(ring, rgba(0xFFFFFFFF)) >= 3.0, "ring {hue}");
        }
    }

    #[test]
    fn default_appearance_is_the_cinematic_preset_and_needs_no_clamp() {
        let (palette, adjusted) = resolve_appearance(&Appearance::default());
        assert_eq!(palette, Palette::CINEMATIC);
        assert!(adjusted.is_empty());
        for id in ThemeId::ALL {
            for swatch in AccentId::ALL {
                let a = Appearance {
                    base_preset: id.as_str().into(),
                    accent_hue: Some(swatch.hue()),
                    ..Appearance::default()
                };
                assert!(resolve_appearance(&a).1.is_empty(), "{id:?} {swatch:?}");
            }
        }
    }

    #[test]
    fn clamp_raises_faint_text_until_it_reads() {
        let mut p = Palette::CINEMATIC;
        p.on_surface_faint = rgba(0x20242CFF);
        assert!(contrast_ratio(p.on_surface_faint, p.base) < 4.5);
        assert_eq!(clamp_appearance(&mut p), ["on-surface-faint"]);
        assert!(contrast_ratio(p.on_surface_faint, p.base) >= 4.5);
        assert!(rgb_to_hsl(p.on_surface_faint).2 > rgb_to_hsl(rgba(0x20242CFF)).2);
    }

    #[test]
    fn clamp_darkens_an_over_bright_ring_accent() {
        let mut p = Palette::CINEMATIC;
        let bright = rgba(0xFFF2B0FF);
        p.focus_ring_accent = bright;
        assert_eq!(clamp_appearance(&mut p), ["focus-ring-accent"]);
        assert!(contrast_ratio(p.focus_ring_accent, p.inverse_surface) >= 3.0);
        assert!(rgb_to_hsl(p.focus_ring_accent).2 < rgb_to_hsl(bright).2);
    }

    #[test]
    fn overrides_apply_and_stay_readable_at_every_index() {
        for (role, _) in CUSTOM_ROLES {
            for hue in 0..24 {
                for light in 0..5 {
                    let mut a = Appearance::default();
                    a.overrides.insert(role.to_string(), [hue, light, 2]);
                    let (p, _) = resolve_appearance(&a);
                    assert!(
                        contrast_ratio(p.on_surface, p.base) >= 7.0,
                        "{role} {hue} {light}"
                    );
                    assert!(contrast_ratio(p.on_surface_dim, p.base) >= 7.0);
                    assert!(contrast_ratio(p.on_surface_faint, p.base) >= 4.5);
                    assert!(contrast_ratio(p.focus_ring_accent, p.inverse_surface) >= 3.0);
                }
            }
        }
        let mut a = Appearance::default();
        a.overrides.insert("accent".into(), [8, 3, 2]);
        let (p, adjusted) = resolve_appearance(&a);
        assert!(adjusted.is_empty());
        assert_eq!(p.accent, override_color("accent", [8, 3, 2]));
        assert_eq!(p.accent_halo_rim, with_alpha(p.accent, 0x73));
    }

    #[test]
    fn glow_and_gradients_reshape_the_backdrops() {
        let mut a = Appearance::default();
        a.wallpaper.glow = 0;
        assert_eq!(resolve_appearance(&a).0.backdrop_live_a.a, 0);
        a.wallpaper.glow = 100;
        assert_eq!(resolve_appearance(&a).0.backdrop_home_a.a, 0x12 * 2);
        a.wallpaper.provider = "gradients".into();
        for (index, (top, bottom)) in GRADIENTS.iter().enumerate() {
            a.wallpaper.gradient = index as u8;
            let p = resolve_appearance(&a).0;
            assert_eq!(
                (p.backdrop_home_top, p.backdrop_home_bottom),
                (*top, *bottom)
            );
            assert!(contrast_ratio(p.on_surface_dim, *top) >= 4.5);
            assert!(
                contrast_ratio(p.on_surface_faint, *top) >= 4.5,
                "gradient {index}"
            );
        }
    }

    #[test]
    fn focus_glow_scales_every_halo_from_the_preset() {
        let halos = |glow: u8| {
            let p = resolve_appearance(&Appearance {
                focus_glow: glow,
                ..Appearance::default()
            })
            .0;
            [
                p.focus_halo_fill.a,
                p.focus_halo_rim.a,
                p.accent_halo_fill.a,
                p.accent_halo_rim.a,
            ]
        };
        assert_eq!(halos(GLOW_DEFAULT), [0x1A, 0x66, 0x1F, 0x73]);
        assert_eq!(halos(0), [0; 4]);
        assert_eq!(halos(100), [0x34, 0xCC, 0x3E, 0xE6]);
    }

    #[test]
    fn glass_opacity_scales_alphas_and_clamps() {
        assert_eq!(
            scale_alpha(0xA6, GLASS_DEFAULT),
            0xA6,
            "default is identity"
        );
        assert_eq!(scale_alpha(0xA6, 50), 127, "most transparent step");
        assert_eq!(scale_alpha(0xA6, 100), 255, "opaque cap");
        assert_eq!(scale_alpha(0xB3, 100), 255);
        assert_eq!(clamp_glass(10), GLASS_MIN);
        assert_eq!(clamp_glass(999), GLASS_MAX);
        assert_eq!(clamp_glass(70), 70);
    }
}
