//! Theme layer: the Rust owner of the color palette.
//!
//! `ui/palette.slint` declares the semantic color roles and holds the Cinematic
//! defaults only so Slint previews render; this module is the source of truth
//! for every preset and applies one to the live window through the `Palette`
//! global. `ui/tokens.slint` owns structure only (type, spacing, motion, sizes).
//!
//! Selection: an explicit `theme` launch extra or `HIGH_TV_THEME` env value
//! wins and is persisted in redb (`prefs.rs`); a cold start without a request
//! restores the saved theme, falling back to Cinematic. Unknown names are
//! ignored with a warning. The contrast tests below enforce WCAG 2.2 AA for
//! every preset (SC 1.4.3 text, SC 1.4.11 non-text contrast); see
//! `docs/TOKENS-2026-AUDIT.md` for sources and the full audit.

use std::fmt;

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

impl Rgba {
    /// Alpha-composite `self` over an opaque background, returning the
    /// effective opaque color (what the screen shows).
    pub fn composite_over(self, bg: Rgba) -> Rgba {
        let a = self.a as u32;
        let inv = 255 - a;
        let mix = |fg: u8, back: u8| ((fg as u32 * a + back as u32 * inv + 127) / 255) as u8;
        Rgba { r: mix(self.r, bg.r), g: mix(self.g, bg.g), b: mix(self.b, bg.b), a: 255 }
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
        write!(f, "#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
    }
}

impl From<Rgba> for slint::Color {
    fn from(c: Rgba) -> Self {
        slint::Color::from_argb_u8(c.a, c.r, c.g, c.b)
    }
}

/// WCAG contrast ratio between two opaque colors.
#[cfg_attr(not(test), allow(dead_code))]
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
}

impl ThemeId {
    pub const ALL: [ThemeId; 3] = [ThemeId::Cinematic, ThemeId::Oled, ThemeId::HighContrast];

    /// Stable identifier used in launch extras, env vars and redb.
    pub const fn as_str(self) -> &'static str {
        match self {
            ThemeId::Cinematic => "cinematic",
            ThemeId::Oled => "oled",
            ThemeId::HighContrast => "high-contrast",
        }
    }

    /// Human label for a future Settings screen row.
    pub const fn label(self) -> &'static str {
        match self {
            ThemeId::Cinematic => "Cinematic",
            ThemeId::Oled => "OLED Black",
            ThemeId::HighContrast => "High Contrast",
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
            _ => None,
        }
    }

    pub const fn palette(self) -> Palette {
        match self {
            ThemeId::Cinematic => Palette::CINEMATIC,
            ThemeId::Oled => Palette::OLED,
            ThemeId::HighContrast => Palette::HIGH_CONTRAST,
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

/// Write one preset onto the live Slint `Palette` global.
pub fn apply(ui: &crate::AppWindow, id: ThemeId) {
    use slint::ComponentHandle;
    let global = ui.global::<crate::Palette>();
    id.palette().apply(&global);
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
    /// Default theme: smoked glass over cinematic backdrops, white focus pill
    /// and ring, orange accent reserved for live/guide emphasis. Values match
    /// the pre-split design 1:1 except for three WCAG fixes recorded in the
    /// audit: on-surface-faint, overlay-build and focus-ring-accent.
    pub const CINEMATIC: Palette = Palette {
        base: rgba(0x06080DFF),
        surface: rgba(0x1B1F2ACC),
        surface_raised: rgba(0x262D3DCC),
        surface_sunken: rgba(0x141824B3),
        on_surface: rgba(0xFFFFFFFF),
        on_surface_dim: rgba(0xB9C0CCFF),
        on_surface_faint: rgba(0x8E97A6FF),
        inverse_surface: rgba(0xFFFFFFFF),
        on_inverse_surface: rgba(0x0C0F15FF),
        on_inverse_surface_dim: rgba(0x4E5665FF),
        outline: rgba(0xFFFFFF1A),
        outline_strong: rgba(0xFFFFFF2E),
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
        artwork_from: rgba(0x182338FF),
        artwork_to: rgba(0x0A0E17FF),
        featured_from: rgba(0x213A5CFF),
        featured_to: rgba(0x0B1018FF),
        scrim_transparent: rgba(0x05070B00),
        scrim: rgba(0x05070BD9),
        scrim_strong: rgba(0x05070BE6),
        video_black: rgba(0x000000FF),
        video_scrim_transparent: rgba(0x00000000),
        video_scrim: rgba(0x000000B3),
        overlay_perf: rgba(0x7A808AFF),
        overlay_build: rgba(0x80868FFF),
        backdrop_home_top: rgba(0x16233BFF),
        backdrop_home_bottom: rgba(0x070A11FF),
        backdrop_home_a: rgba(0x2E6B8C3D),
        backdrop_home_b: rgba(0xFF9A3C26),
        backdrop_live_top: rgba(0x123029FF),
        backdrop_live_bottom: rgba(0x060C0AFF),
        backdrop_live_a: rgba(0x1F7A5A3D),
        backdrop_live_b: rgba(0xFF9A3C1C),
        backdrop_guide_top: rgba(0x1B2A22FF),
        backdrop_guide_bottom: rgba(0x070A0BFF),
        backdrop_guide_a: rgba(0x2E8B573D),
        backdrop_guide_b: rgba(0xFFB35C26),
        backdrop_apps_top: rgba(0x141C2EFF),
        backdrop_apps_bottom: rgba(0x070A11FF),
        backdrop_apps_a: rgba(0x3E5D9A3A),
        backdrop_apps_b: rgba(0xFF9A3C1A),
        backdrop_search_top: rgba(0x151C33FF),
        backdrop_search_bottom: rgba(0x070A11FF),
        backdrop_search_a: rgba(0x4A5DB03A),
        backdrop_search_b: rgba(0xFF9A3C1C),
        backdrop_radio_top: rgba(0x261A33FF),
        backdrop_radio_bottom: rgba(0x08070EFF),
        backdrop_radio_a: rgba(0x7B4FD63D),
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
        on_surface_dim: rgba(0xC6CCD6FF),
        on_surface_faint: rgba(0x98A1B0FF),
        on_inverse_surface: rgba(0x0A0C10FF),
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
            let hex = value.trim().trim_end_matches(';').trim().trim_start_matches('#');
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
                fails.push(format!(
                    "{label}: {fg} on {bg} = {ratio:.2}:1 < {min:.1}:1"
                ));
            }
        };
        let base = p.base;
        for (name, surface) in [
            ("surface", p.surface),
            ("surface-raised", p.surface_raised),
            ("surface-sunken", p.surface_sunken),
        ] {
            let bg = surface.composite_over(base);
            check(&format!("on-surface / {name}"), p.on_surface, bg, 7.0);
            check(&format!("on-surface-dim / {name}"), p.on_surface_dim, bg, 7.0);
            check(&format!("on-surface-faint / {name}"), p.on_surface_faint, bg, 4.5);
            check(&format!("accent / {name}"), p.accent, bg, 3.0);
            check(&format!("accent-deep / {name}"), p.accent_deep, bg, 3.0);
            check(&format!("success / {name}"), p.success, bg, 3.0);
            check(&format!("warning / {name}"), p.warning, bg, 3.0);
            check(&format!("danger / {name}"), p.danger, bg, 3.0);
            check(&format!("focus-ring / {name}"), p.focus_ring, bg, 3.0);
        }
        check("on-inverse-surface / inverse-surface", p.on_inverse_surface, p.inverse_surface, 7.0);
        check(
            "on-inverse-surface-dim / inverse-surface",
            p.on_inverse_surface_dim,
            p.inverse_surface,
            4.5,
        );
        check("focus-ring-accent / inverse-surface", p.focus_ring_accent, p.inverse_surface, 3.0);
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
                check(&format!("on-surface-dim / {role}"), p.on_surface_dim, bg, 4.5);
                check(&format!("on-surface-faint / {role}"), p.on_surface_faint, bg, 4.5);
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
        // Cinematic keeps its translucent smoked glass.
        assert!(Palette::CINEMATIC.surface.a < 255);
        assert_ne!(Palette::CINEMATIC.accent, Palette::HIGH_CONTRAST.accent);
        assert_ne!(Palette::CINEMATIC.surface, Palette::OLED.surface);
    }
}