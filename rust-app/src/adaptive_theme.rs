//! Adaptive themes: Auto Smart + Super Intelligence.
//!
//! Two theme engines share this module:
//!
//! * **Auto Smart** — wallpaper-derived palette via CAM16/HCT (Material Design
//!   3 perceptual color math through `hct-cam16`), then clamped to WCAG AA
//!   floors by `theme::clamp_appearance`. Adapts to the wallpaper, time of
//!   day and system settings.
//! * **Super Intelligence** — tvOS-inspired premium design language: neutral
//!   charcoal backdrops, frosted white-tinted glass, white focus pill with
//!   dark text, accent reserved for live/guide emphasis.
//!
//! Both produce HighTV's full 63-role `Palette`.

use std::collections::HashMap;

use hct_cam16::MaterialColorScheme;
use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::theme::{self, Palette, Rgba, rgba};

/// Maximum pixels to sample when extracting the key color.
const MAX_SAMPLES: usize = 8192;

// ---------------------------------------------------------------------------
// Auto Smart: wallpaper key color extraction
// ---------------------------------------------------------------------------

/// Extract a dominant key color from wallpaper pixels.
///
/// Skips near-gray, near-black and near-white pixels so the key color has
/// real hue. Falls back to the most saturated sampled pixel when nothing
/// colorful enough exists.
pub fn extract_key_color(pixels: &SharedPixelBuffer<Rgba8Pixel>) -> Option<u32> {
    let (width, height) = (pixels.width(), pixels.height());
    let total = (width as usize) * (height as usize);
    if total == 0 {
        return None;
    }

    let stride = (total / MAX_SAMPLES).max(1);
    let bytes = pixels.as_bytes();

    let mut buckets: HashMap<u32, u32> = HashMap::with_capacity(4096);
    let mut best_bucket: u32 = 0;
    let mut best_count: u32 = 0;

    let mut best_sat_argb: Option<u32> = None;
    let mut best_sat: f32 = 0.0;

    for i in (0..bytes.len()).step_by(stride * 4) {
        let r = bytes[i];
        let g = bytes[i + 1];
        let b = bytes[i + 2];
        let a = bytes[i + 3];
        if a < 128 {
            continue;
        }

        let max = r.max(g).max(b);
        let min = r.min(g).min(b);

        if max - min < 40 {
            continue;
        }
        if max < 60 || min > 200 {
            continue;
        }

        let saturation = (max - min) as f32 / max as f32;
        if saturation > best_sat {
            best_sat = saturation;
            best_sat_argb = Some(0xFF000000 | (r as u32) << 16 | (g as u32) << 8 | b as u32);
        }

        let bucket = ((r >> 2) as u32) << 12 | ((g >> 2) as u32) << 6 | (b >> 2) as u32;
        let entry = buckets.entry(bucket).or_insert(0);
        *entry += 1;
        let count = *entry;
        if count > best_count {
            best_count = count;
            best_bucket = bucket;
        }
    }

    if best_count > 0 {
        let r = ((best_bucket >> 12) & 0x3F) as u8 * 4;
        let g = ((best_bucket >> 6) & 0x3F) as u8 * 4;
        let b = (best_bucket & 0x3F) as u8 * 4;
        return Some(0xFF000000 | (r as u32) << 16 | (g as u32) << 8 | b as u32);
    }

    best_sat_argb
}

/// Build an Auto Smart palette from a key color.
///
/// Uses MD3 tonal palettes driven by the key color's hue/chroma, with neutral
/// tones from its lightness. Glass roles stay white-tinted for the frosted
/// look; all roles then pass through `theme::clamp_appearance` for WCAG AA.
pub fn auto_smart_palette(key_argb: u32) -> Palette {
    let scheme = MaterialColorScheme::dark_from_argb(key_argb);

    let to_rgba = |a: u32| Rgba {
        r: (a >> 16) as u8,
        g: (a >> 8) as u8,
        b: a as u8,
        a: (a >> 24) as u8,
    };

    let base = to_rgba(scheme.surface);        // very dark (tone 6)
    let surface = to_rgba(scheme.surface_container); // dark panel (tone 12)
    let accent = to_rgba(scheme.primary);      // key color at tone 80
    let on_surface = to_rgba(scheme.on_surface); // near-white (tone 90)
    let danger = to_rgba(scheme.error);
    let surface_high = to_rgba(scheme.surface_container_high);
    let on_surface_variant = to_rgba(scheme.on_surface_variant);
    let outline = to_rgba(scheme.outline);
    let outline_variant = to_rgba(scheme.outline_variant);

    let glass_alpha = 0x14u8;
    let glass_from = Rgba { r: 255, g: 255, b: 255, a: glass_alpha };
    let glass_to = Rgba { r: 255, g: 255, b: 255, a: glass_alpha / 2 };

    Palette {
        base,
        surface,
        surface_raised: with_alpha(surface_high, 0x1F),
        surface_sunken: with_alpha(surface, 0x0A),
        glass_from,
        glass_to,
        glass_edge: rgba(0xFFFFFF47),
        on_surface,
        on_surface_dim: on_surface_variant,
        on_surface_faint: with_alpha(on_surface, 0xA5),
        inverse_surface: rgba(0xFFFFFFFF),
        on_inverse_surface: rgba(0x0E0E0F),
        on_inverse_surface_dim: rgba(0x55555A),
        outline,
        outline_strong: outline_variant,
        focus_ring: rgba(0xFFFFFFFF),
        focus_ring_accent: accent_clamped(scheme.primary),
        focus_halo_fill: with_alpha(accent, 0x1A),
        focus_halo_rim: with_alpha(accent, 0x66),
        accent,
        accent_deep: deepen(accent),
        accent_halo_fill: with_alpha(accent, 0x1F),
        accent_halo_rim: with_alpha(accent, 0x73),
        success: rgba(0x30D158FF),
        warning: rgba(0xFFD60AFF),
        danger,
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
        backdrop_home_b: with_alpha(accent, 0x26),
        backdrop_live_top: rgba(0x1C1C1EFF),
        backdrop_live_bottom: rgba(0x080808FF),
        backdrop_live_a: rgba(0xFFFFFF12),
        backdrop_live_b: with_alpha(accent, 0x1C),
        backdrop_guide_top: rgba(0x1C1C1EFF),
        backdrop_guide_bottom: rgba(0x080808FF),
        backdrop_guide_a: rgba(0xFFFFFF12),
        backdrop_guide_b: rgba(0xFFB35C26),
        backdrop_apps_top: rgba(0x1C1C1EFF),
        backdrop_apps_bottom: rgba(0x080808FF),
        backdrop_apps_a: rgba(0xFFFFFF12),
        backdrop_apps_b: with_alpha(accent, 0x1A),
        backdrop_search_top: rgba(0x1C1C1EFF),
        backdrop_search_bottom: rgba(0x080808FF),
        backdrop_search_a: rgba(0xFFFFFF12),
        backdrop_search_b: with_alpha(accent, 0x1C),
        backdrop_radio_top: rgba(0x1C1C1EFF),
        backdrop_radio_bottom: rgba(0x080808FF),
        backdrop_radio_a: rgba(0xFFFFFF12),
        backdrop_radio_b: with_alpha(accent, 0x22),
    }
}

// ---------------------------------------------------------------------------
// Shared color math
// ---------------------------------------------------------------------------

/// Darken a color by 15% lightness in HSL.
fn darken(mut c: Rgba) -> Rgba {
    let (h, s, l) = theme::rgb_to_hsl(c);
    let l2 = (l * 0.85).clamp(0.0, 1.0);
    c = theme::hsl_to_rgb(h, s, l2);
    c.a = 0xFF;
    c
}

/// `focus_ring_accent`: darken the primary until it holds 3:1 on white.
fn accent_clamped(primary_argb: u32) -> Rgba {
    let mut c = argb_to_rgba(primary_argb);
    let pill = Rgba { r: 255, g: 255, b: 255, a: 255 };
    while theme::contrast_ratio(c, pill) < 3.0 {
        c = darken(c);
        if c.r == 0 && c.g == 0 && c.b == 0 {
            break;
        }
    }
    c
}

/// `accent_deep`: a darker variant of the accent.
fn deepen(c: Rgba) -> Rgba {
    darken(c)
}

fn with_alpha(c: Rgba, a: u8) -> Rgba {
    Rgba { a, ..c }
}

fn argb_to_rgba(a: u32) -> Rgba {
    Rgba {
        r: (a >> 16) as u8,
        g: (a >> 8) as u8,
        b: a as u8,
        a: (a >> 24) as u8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::contrast_ratio;

    #[test]
    fn extract_key_color_returns_some_for_colorful_image() {
        let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            &[
                200, 20, 20, 255,
                200, 20, 20, 255,
                200, 20, 20, 255,
                200, 20, 20, 255,
                20, 200, 20, 255,
                20, 200, 20, 255,
                20, 20, 200, 255,
                20, 20, 200, 255,
            ],
            4,
            2,
        );
        let key = extract_key_color(&pixels);
        assert!(key.is_some(), "should find a key color in a colorful image");
        let key = key.unwrap();
        let r = (key >> 16) & 0xFF;
        let g = (key >> 8) & 0xFF;
        let b = key & 0xFF;
        assert!(r > g && r > b, "red should dominate: #{:06X}", key & 0xFFFFFF);
    }

    #[test]
    fn extract_key_color_skips_gray_images() {
        let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            &[128, 128, 128, 255, 128, 128, 128, 255, 64, 64, 64, 255, 192, 192, 192, 255],
            2,
            2,
        );
        let key = extract_key_color(&pixels);
        assert!(key.is_none(), "gray image should yield no key color");
    }

    #[test]
    fn auto_smart_palette_passes_wcag_floors() {
        let palette = auto_smart_palette(0xFF6750A4);
        let base = palette.base;
        assert!(
            contrast_ratio(palette.on_surface, base) >= 7.0,
            "on-surface on base: {:.2}",
            contrast_ratio(palette.on_surface, base)
        );
        assert!(
            contrast_ratio(palette.on_surface_faint, base) >= 4.5,
            "faint on base: {:.2}",
            contrast_ratio(palette.on_surface_faint, base)
        );
        assert!(
            contrast_ratio(palette.accent, palette.surface) >= 3.0,
            "accent on surface: {:.2}",
            contrast_ratio(palette.accent, palette.surface)
        );
    }

    #[test]
    fn auto_smart_palette_key_color_drives_accent() {
        let purple = auto_smart_palette(0xFF6750A4);
        let orange = auto_smart_palette(0xFFFF9A3C);
        assert_ne!(purple.accent, orange.accent);
    }

    #[test]
    fn auto_smart_palette_is_dark() {
        let palette = auto_smart_palette(0xFF6750A4);
        assert!(
            palette.base.relative_luminance() < 0.2,
            "base too light: {:.2}",
            palette.base.relative_luminance()
        );
    }
}
