//! The home background image: fetched, decoded and frosted (downscaled,
//! blurred, shaded) off the UI thread, since Slint has no backdrop blur. Only
//! the frosted frame reaches the screen. The source bytes are kept in
//! `wallpaper.img` and the frame in `wallpaper-blur.img` for a cold start.
//! The newest request wins; an identical one already running is not repeated.

use crate::i18n;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use slint::{ComponentHandle, Image};

use crate::appearance::WallpaperCfg;
use crate::{AppWindow, config, adaptive_theme, home, logos, prefs};

const FILE_NAME: &str = "wallpaper.img";
const BLUR_FILE_NAME: &str = "wallpaper-blur.img";
/// Keyless photo source: redirects to a different real photo on every request.
const CURATED_URL: &str = "https://picsum.photos/1920/1080";
const TIMEOUT_SECS: u64 = 20;
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_LISTING_BYTES: u64 = 4 * 1024 * 1024;
/// Longest edge of the frame that is blurred and shown; the GPU scales it up.
const BLUR_MAX_EDGE: u32 = 640;
/// Gaussian sigma at that size (30 px on a 1920 px wide screen).
const BLUR_SIGMA: f32 = 10.0;
/// Brightness kept by the material, so white-tinted panels stay readable
/// over a bright photo.
pub(crate) const BLUR_SHADE_PERCENT: u32 = 60;

/// Adaptive shade ceiling: the frosted frame's mean luminance is clamped to
/// this, so bright photos cannot wash out faint text on the glass even with
/// the dim and glass-opacity knobs at their extremes.
pub(crate) const ADAPTIVE_TARGET_LUMA: u32 = 32;
const MAX_SOURCE_DIM: u32 = 8192;
const MAX_DECODE_ALLOC: u64 = 128 * 1024 * 1024;
const FADE: Duration = Duration::from_millis(600);
const USER_AGENT: &str = concat!(
    "android:dev.hightv.tv:v",
    env!("CARGO_PKG_VERSION"),
    " (wallpaper)"
);

/// Key color extracted from the most recently displayed wallpaper.
/// Populated by `frosted()`; read by `appearance` when the Dynamic preset is
/// active. Not persisted: re-derived from the wallpaper on each load.
static CURRENT_KEY_COLOR: std::sync::Mutex<Option<u32>> = std::sync::Mutex::new(None);

/// The key color from the current wallpaper, if any.
pub fn current_key_color() -> Option<u32> {
    CURRENT_KEY_COLOR
        .lock()
        .ok()
        .and_then(|guard| *guard)
}

struct State {
    /// Bumped on every new request or clear; older results are dropped.
    generation: u64,
    /// Source key being fetched.
    inflight: Option<String>,
    /// Image URL picked last, so a shuffle moves on.
    last_pick: Option<String>,
    /// `(subreddit, image URLs)` from the latest listing.
    listing: Option<(String, Vec<String>)>,
    /// When the shuffle clock last restarted.
    changed: Instant,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        generation: 0,
        inflight: None,
        last_pick: None,
        listing: None,
        changed: Instant::now(),
    })
});

pub fn is_https(url: &str) -> bool {
    url.starts_with("https://") && config::is_allowed_fetch_url(url)
}

pub fn is_subreddit_name(name: &str) -> bool {
    (2..=21).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// What identifies the configured source; `None` when there is nothing to fetch.
fn source_key(cfg: &WallpaperCfg) -> Option<String> {
    match cfg.provider.as_str() {
        "curated" => Some("curated".into()),
        "url" if is_https(&cfg.url) => Some(format!("url:{}", cfg.url)),
        "subreddit" if is_subreddit_name(&cfg.subreddit) => Some(format!("r:{}", cfg.subreddit)),
        _ => None,
    }
}

/// `(source bytes, frosted frame)` cache files.
fn cache_paths() -> Option<(PathBuf, PathBuf)> {
    Some((
        prefs::data_file(FILE_NAME)?,
        prefs::data_file(BLUR_FILE_NAME)?,
    ))
}

/// True once per `minutes` (with slack for the minute-boundary caller).
pub fn shuffle_due(minutes: u32) -> bool {
    if minutes == 0 {
        return false;
    }
    let mut state = STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let due = state.changed.elapsed() >= Duration::from_secs(u64::from(minutes) * 60 - 30);
    if due {
        state.changed = Instant::now();
    }
    due
}

/// Startup: show the cached frame; fetch only when there is none.
pub fn restore(ui: &AppWindow, cfg: &WallpaperCfg) {
    if source_key(cfg).is_none() {
        return;
    }
    let weak = ui.as_weak();
    let cfg = cfg.clone();
    let generation = STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .generation;
    std::thread::spawn(move || {
        let cached = cache_paths().and_then(|(source, frame)| read_cache(&source, &frame));
        let cached = cached.map(|(pixels, rebuilt)| {
            if rebuilt {
                store(None, &pixels, generation);
            }
            pixels
        });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if STATE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .generation
                != generation
            {
                return;
            }
            match cached {
                Some(pixels) => show(&ui, pixels, generation),
                None => fetch(&ui, &cfg),
            }
        });
    });
}

/// The provider or its address changed: drop the old frame, fetch the new one.
pub fn source_changed(ui: &AppWindow, cfg: &WallpaperCfg) {
    {
        let mut state = STATE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.generation += 1;
        state.inflight = None;
        state.last_pick = None;
        state.changed = Instant::now();
        if let Some((source, frame)) = cache_paths() {
            let _ = std::fs::remove_file(source);
            let _ = std::fs::remove_file(frame);
        }
    }
    ui.set_wallpaper_has(false);
    ui.set_wallpaper_fading(false);
    ui.set_wallpaper_image(Image::default());
    ui.set_wallpaper_status("".into());
    fetch(ui, cfg);
}

/// Pick and load an image from the configured source.
pub fn fetch(ui: &AppWindow, cfg: &WallpaperCfg) {
    let Some(key) = source_key(cfg) else {
        return;
    };
    let generation = {
        let mut state = STATE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.inflight.as_deref() == Some(key.as_str()) {
            return;
        }
        state.generation += 1;
        state.inflight = Some(key);
        state.generation
    };
    ui.set_wallpaper_status(i18n::t("Loading…").into());
    let weak = ui.as_weak();
    let cfg = cfg.clone();
    std::thread::spawn(move || {
        let result = load(&cfg).and_then(|bytes| {
            let pixels = frosted(&bytes)?;
            store(Some(&bytes), &pixels, generation);
            Ok(pixels)
        });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            {
                let mut state = STATE
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if state.generation != generation {
                    return;
                }
                state.inflight = None;
            }
            match result {
                Ok(pixels) => {
                    ui.set_wallpaper_status("".into());
                    show(&ui, pixels, generation);
                }
                Err(error) => {
                    log::warn!("wallpaper: {error}");
                    ui.set_wallpaper_status(i18n::t("Couldn’t load the image").into());
                }
            }
        });
    });
}

/// UI thread: fade the old frame out, swap, fade the new one in.
fn show(ui: &AppWindow, pixels: logos::Pixels, generation: u64) {
    if !ui.get_wallpaper_has() || ui.global::<crate::Tokens>().get_motion_reduce() {
        ui.set_wallpaper_image(Image::from_rgba8(pixels));
        ui.set_wallpaper_has(true);
        return;
    }
    ui.set_wallpaper_fading(true);
    let weak = ui.as_weak();
    slint::Timer::single_shot(FADE, move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if STATE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .generation
            == generation
        {
            ui.set_wallpaper_image(Image::from_rgba8(pixels));
        }
        ui.set_wallpaper_fading(false);
    });
}

/// Decode to at most `BLUR_MAX_EDGE`, no larger buffer is kept.
fn decode(bytes: &[u8]) -> Result<logos::Pixels, String> {
    logos::decode_limited(bytes, BLUR_MAX_EDGE, MAX_SOURCE_DIM, MAX_DECODE_ALLOC)
}

/// Worker thread: the frame that goes behind the glass panels.
fn frosted(bytes: &[u8]) -> Result<logos::Pixels, String> {
    let small = decode(bytes)?;
    // Extract the key color from the sharp decoded image before blurring,
    // so dynamic themes can derive their palette from the wallpaper.
    if let Some(key) = adaptive_theme::extract_key_color(&small)
        && let Ok(mut guard) = CURRENT_KEY_COLOR.lock()
    {
        *guard = Some(key);
    }
    let started = Instant::now();
    let (width, height) = (small.width(), small.height());
    let sharp = image::RgbaImage::from_raw(width, height, small.as_bytes().to_vec())
        .ok_or("decoded frame has the wrong size")?;
    let mut blurred = image::imageops::blur(&sharp, BLUR_SIGMA);
    for pixel in blurred.pixels_mut() {
        for channel in &mut pixel.0[..3] {
            *channel = (u32::from(*channel) * BLUR_SHADE_PERCENT / 100) as u8;
        }
    }
    // Bright photos stay bright enough to kill faint text on the glass even
    // at the dim and glass extremes, so the shade adapts: clamp the frame's
    // mean luminance to ADAPTIVE_TARGET_LUMA. Normal and dark photos keep the
    // base-shade mood; only genuinely bright ones are cut harder.
    let mean = {
        let mut total = 0u64;
        let mut count = 0u64;
        for pixel in blurred.pixels_mut() {
            total += u64::from(pixel.0[0]) + u64::from(pixel.0[1]) + u64::from(pixel.0[2]);
            count += 1;
        }
        (total / (count.max(1) * 3)) as u32
    };
    if mean > ADAPTIVE_TARGET_LUMA {
        let factor = ADAPTIVE_TARGET_LUMA as f32 / mean as f32;
        for pixel in blurred.pixels_mut() {
            for channel in &mut pixel.0[..3] {
                *channel = (f32::from(*channel) * factor).round() as u8;
            }
        }
    }
    log::debug!(
        "wallpaper: blurred {width}x{height} ({} B) mean {mean} in {} ms",
        blurred.as_raw().len(),
        started.elapsed().as_millis()
    );
    Ok(logos::Pixels::clone_from_slice(
        blurred.as_raw(),
        width,
        height,
    ))
}

/// The cached frame, else one rebuilt from the cached source bytes; the flag
/// says it was rebuilt and still needs storing.
fn read_cache(source: &Path, frame: &Path) -> Option<(logos::Pixels, bool)> {
    if let Some(pixels) = std::fs::read(frame)
        .ok()
        .and_then(|bytes| decode(&bytes).ok())
    {
        return Some((pixels, false));
    }
    let pixels = frosted(&std::fs::read(source).ok()?).ok()?;
    Some((pixels, true))
}

/// Keep the current source bytes (when newly fetched) and frame, unless a
/// newer request already took over.
fn store(source: Option<&[u8]>, pixels: &logos::Pixels, generation: u64) {
    let Some((source_path, frame_path)) = cache_paths() else {
        return;
    };
    let mut png = Vec::new();
    let encoded = image::write_buffer_with_format(
        &mut Cursor::new(&mut png),
        pixels.as_bytes(),
        pixels.width(),
        pixels.height(),
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    );
    let state = STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if state.generation != generation {
        return;
    }
    if let Some(bytes) = source {
        // Never leave the previous frame beside new source bytes.
        let _ = std::fs::remove_file(&frame_path);
        write_file(&source_path, bytes);
    }
    match encoded {
        Ok(()) => write_file(&frame_path, &png),
        Err(error) => log::warn!("wallpaper: could not encode the frame: {error}"),
    }
}

fn write_file(path: &Path, bytes: &[u8]) {
    let partial = path.with_extension("part");
    if let Err(error) =
        std::fs::write(&partial, bytes).and_then(|()| std::fs::rename(&partial, path))
    {
        log::warn!("wallpaper: could not cache the image: {error}");
    }
}

/// Worker thread: resolve the source to image bytes.
fn load(cfg: &WallpaperCfg) -> Result<Vec<u8>, String> {
    load_with(cfg, |url| {
        home::get_bytes_as(url, Some(USER_AGENT), TIMEOUT_SECS, MAX_IMAGE_BYTES)
    })
}

fn load_with(
    cfg: &WallpaperCfg,
    get: impl FnOnce(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let url = match cfg.provider.as_str() {
        "curated" => CURATED_URL.to_string(),
        "subreddit" => pick_from_subreddit(&cfg.subreddit)?,
        _ => cfg.url.clone(),
    };
    if !is_https(&url) {
        return Err("image URL is not HTTPS".into());
    }
    get(&url)
}

fn pick_from_subreddit(name: &str) -> Result<String, String> {
    let cached = {
        let state = STATE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state
            .listing
            .as_ref()
            .filter(|(n, _)| n == name)
            .map(|(_, urls)| urls.clone())
    };
    let urls = match cached {
        Some(urls) => urls,
        None => {
            let listing = format!("https://www.reddit.com/r/{name}/top.json?limit=50&t=month");
            let body =
                home::get_bytes_as(&listing, Some(USER_AGENT), TIMEOUT_SECS, MAX_LISTING_BYTES)?;
            let urls = parse_listing(&body)?;
            STATE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .listing = Some((name.to_string(), urls.clone()));
            urls
        }
    };
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as usize);
    let mut state = STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let pick = pick_next(&urls, state.last_pick.as_deref(), seed)
        .ok_or("no images in that subreddit")?
        .to_string();
    state.last_pick = Some(pick.clone());
    Ok(pick)
}

/// A pseudo-random entry other than `last` whenever there is another.
fn pick_next<'a>(urls: &'a [String], last: Option<&str>, seed: usize) -> Option<&'a str> {
    let others: Vec<&String> = urls.iter().filter(|u| Some(u.as_str()) != last).collect();
    if others.is_empty() {
        return urls.first().map(String::as_str);
    }
    Some(others[seed % others.len()].as_str())
}

#[derive(Deserialize)]
struct Listing {
    data: ListingData,
}

#[derive(Deserialize)]
struct ListingData {
    children: Vec<Child>,
}

#[derive(Deserialize)]
struct Child {
    data: Post,
}

#[derive(Deserialize)]
struct Post {
    #[serde(default)]
    over_18: bool,
    url_overridden_by_dest: Option<String>,
    preview: Option<Preview>,
}

#[derive(Deserialize)]
struct Preview {
    #[serde(default)]
    images: Vec<PreviewImage>,
}

#[derive(Deserialize)]
struct PreviewImage {
    source: PreviewSource,
}

#[derive(Deserialize)]
struct PreviewSource {
    url: String,
}

fn is_image_url(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    is_https(url)
        && [".jpg", ".jpeg", ".png", ".webp"]
            .iter()
            .any(|ext| path.ends_with(ext))
}

/// HTTPS image URLs of a reddit listing, skipping adult posts: the linked
/// image, else the post's preview.
fn parse_listing(body: &[u8]) -> Result<Vec<String>, String> {
    let listing: Listing = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    Ok(listing
        .data
        .children
        .into_iter()
        .map(|child| child.data)
        .filter(|post| !post.over_18)
        .filter_map(|post| {
            let preview = post
                .preview
                .and_then(|p| p.images.into_iter().next())
                .map(|image| image.source.url.replace("&amp;", "&"));
            [post.url_overridden_by_dest, preview]
                .into_iter()
                .flatten()
                .find(|url| is_image_url(url))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"{"kind":"Listing","data":{"children":[
        {"kind":"t3","data":{"url_overridden_by_dest":"https://i.redd.it/a.jpg"}},
        {"kind":"t3","data":{"url_overridden_by_dest":"https://imgur.com/gallery/x",
            "preview":{"images":[{"source":{"url":"https://preview.redd.it/b.png?width=4000&amp;s=abc","width":4000}}]}}},
        {"kind":"t3","data":{"url_overridden_by_dest":"http://i.redd.it/c.jpg"}},
        {"kind":"t3","data":{"url_overridden_by_dest":"https://v.redd.it/d"}},
        {"kind":"t3","data":{"over_18":true,"url_overridden_by_dest":"https://i.redd.it/e.jpg"}},
        {"kind":"t3","data":{"title":"text post"}}
    ]}}"#;

    #[test]
    fn listing_yields_https_images_with_preview_fallback() {
        assert_eq!(
            parse_listing(FIXTURE.as_bytes()).unwrap(),
            [
                "https://i.redd.it/a.jpg",
                "https://preview.redd.it/b.png?width=4000&s=abc"
            ]
        );
        assert!(parse_listing(b"<html>blocked</html>").is_err());
    }

    #[test]
    fn image_urls_need_https_and_an_image_extension() {
        assert!(is_image_url("https://x.io/a.JPEG"));
        assert!(is_image_url("https://x.io/a.webp?x=1"));
        assert!(!is_image_url("http://x.io/a.jpg"));
        assert!(!is_image_url("https://x.io/a.gif"));
        assert!(!is_image_url("https://x.io/page?img=a.jpg"));
    }

    #[test]
    fn shuffle_does_not_repeat_when_there_is_a_choice() {
        let urls: Vec<String> = ["a", "b", "c"].map(String::from).into();
        for seed in 0..12 {
            assert_ne!(pick_next(&urls, Some("b"), seed), Some("b"));
        }
        assert_eq!(pick_next(&urls[..1], Some("a"), 5), Some("a"));
        assert_eq!(pick_next(&[], None, 0), None);
    }

    #[test]
    fn curated_fetches_the_photo_url_and_passes_the_bytes_through() {
        let cfg = WallpaperCfg {
            provider: "curated".into(),
            url: "https://ignored.example/a.jpg".into(),
            ..WallpaperCfg::default()
        };
        assert_eq!(source_key(&cfg).as_deref(), Some("curated"));
        let bytes = load_with(&cfg, |url| {
            assert_eq!(url, "https://picsum.photos/1920/1080");
            Ok(vec![0xFF, 0xD8, 0xFF])
        });
        assert_eq!(bytes.unwrap(), [0xFF, 0xD8, 0xFF]);
    }

    /// A PNG with a hard black/white vertical edge in the middle.
    fn split_png(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbImage::from_fn(width, height, |x, _| {
            image::Rgb([if x < width / 2 { 0 } else { 255 }; 3])
        });
        let mut png = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    fn red_at(pixels: &logos::Pixels, x: u32, y: u32) -> u8 {
        pixels.as_slice()[(y * pixels.width() + x) as usize].r
    }

    #[test]
    fn frosted_frame_is_capped_blurred_and_shaded() {
        let source = split_png(1920, 1080);
        let sharp = decode(&source).unwrap();
        let started = Instant::now();
        let frame = frosted(&source).unwrap();
        println!(
            "frosted 1920x1080 -> {}x{}, {} B, {} ms incl. decode",
            frame.width(),
            frame.height(),
            frame.as_bytes().len(),
            started.elapsed().as_millis()
        );
        assert_eq!((frame.width(), frame.height()), (640, 360));
        // Left of the edge: black when sharp, lifted by the blur.
        assert_eq!(red_at(&sharp, 316, 180), 0);
        // The adaptive shade clamps the whole frame's mean luminance, so a
        // half-black/half-white source lands the bright side near the target.
        let mean = {
            let mut total = 0u64;
            for pixel in frame.as_slice() {
                total += u64::from(pixel.r) + u64::from(pixel.g) + u64::from(pixel.b);
            }
            total / (frame.as_slice().len() as u64 * 3)
        };
        assert!(
            mean <= u64::from(crate::wallpaper::ADAPTIVE_TARGET_LUMA) + 1,
            "frame mean {mean}"
        );
        // Flat white is shaded and then adaptively clamped: the white side of
        // this half-dark fixture sits above the frame-mean target, but well
        // below the base-shade result.
        assert!(red_at(&frame, 639, 180) < 153 / 2);
        assert_eq!(red_at(&frame, 0, 180), 0);
    }

    #[test]
    fn frosted_frame_caps_the_longest_edge() {
        let frame = frosted(&split_png(900, 1800)).unwrap();
        assert_eq!((frame.width(), frame.height()), (320, BLUR_MAX_EDGE));
        assert!(frosted(b"not an image").is_err());
    }

    #[test]
    fn every_photo_provider_produces_a_frosted_frame() {
        let source = split_png(64, 36);
        STATE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .listing = Some(("walls".into(), vec!["https://i.redd.it/a.png".into()]));
        for provider in ["curated", "url", "subreddit"] {
            let cfg = WallpaperCfg {
                provider: provider.into(),
                url: "https://x.io/a.png".into(),
                subreddit: "walls".into(),
                ..WallpaperCfg::default()
            };
            let bytes = load_with(&cfg, |_| Ok(source.clone())).unwrap();
            let frame = frosted(&bytes).unwrap();
            assert_ne!(
                frame.as_bytes(),
                decode(&bytes).unwrap().as_bytes(),
                "{provider}"
            );
        }
    }

    #[test]
    fn cache_prefers_the_frame_and_rebuilds_it_from_the_source() {
        let dir = std::env::temp_dir().join(format!("hightv-wallpaper-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (source, frame) = (dir.join(FILE_NAME), dir.join(BLUR_FILE_NAME));
        assert!(read_cache(&source, &frame).is_none());
        std::fs::write(&source, split_png(1280, 720)).unwrap();
        let (pixels, rebuilt) = read_cache(&source, &frame).unwrap();
        assert!(rebuilt && pixels.width() == 640);
        std::fs::write(&frame, split_png(32, 18)).unwrap();
        let (pixels, rebuilt) = read_cache(&source, &frame).unwrap();
        assert!(!rebuilt && pixels.width() == 32);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_usable_sources_are_fetched() {
        let mut cfg = WallpaperCfg::default();
        assert_eq!(source_key(&cfg), None);
        // Gradients are palette colors, already smooth: no image to frost.
        cfg.provider = "gradients".into();
        assert_eq!(source_key(&cfg), None);
        cfg.provider = "url".into();
        assert_eq!(source_key(&cfg), None);
        cfg.url = "https://x.io/a.jpg".into();
        assert_eq!(source_key(&cfg).as_deref(), Some("url:https://x.io/a.jpg"));
        cfg.provider = "subreddit".into();
        cfg.subreddit = "../x".into();
        assert_eq!(source_key(&cfg), None);
    }
}
