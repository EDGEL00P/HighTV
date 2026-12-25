//! The TV guide's data: match playlist channels to an XMLTV guide, keep the
//! programmes near now, and lay them out on one shared time axis.
//!
//! The engine (`hightv_core::xmltv`) owns the parsing, matching and time
//! parsing. This module turns its output into flat, absolutely positioned
//! blocks: Slint never needs a nested model, and every layout decision here
//! is testable on the host.

use crate::i18n;
use std::collections::HashMap;

use hightv_core::xmltv;

use crate::home;

/// The visible window: 7 half-hour slots, starting half an hour before now
/// (so the now-line is never pinned to the left edge).
const SLOTS: i64 = 7;
const SLOT_SECONDS: i64 = 1800;
pub const WINDOW_SECONDS: i64 = SLOTS * SLOT_SECONDS;
/// Horizontal px per slot (the old Compose guide's 210dp).
pub const SLOT_WIDTH: f32 = 210.0;
pub const PX_PER_SECOND: f32 = SLOT_WIDTH / SLOT_SECONDS as f32;
/// Programmes are kept this far ahead so blocks straddling the window edge
/// keep their full titles and times.
const HORIZON_SECONDS: i64 = 6 * 3600;
/// The gap between neighbouring programme blocks.
const BLOCK_GAP: f32 = 3.0;
const MIN_BLOCK_WIDTH: f32 = 8.0;

/// One playlist channel as the guide matcher needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelEntry {
    pub name: String,
    pub url: String,
    /// `tvg-id`: the guide's own channel id, when the playlist has one.
    pub id: String,
    /// `tvg-shift` in seconds: the guide's offset for this channel.
    pub shift: i64,
}

/// One programme of a row, in guide time (shift already applied).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramSpan {
    pub start: i64,
    pub stop: i64,
    pub title: String,
}

/// A channel row: the channel and every programme kept for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowData {
    pub name: String,
    pub url: String,
    pub programs: Vec<ProgramSpan>,
}

/// One rendered programme block. `row`/`position` identify it inside the row
/// so the UI can compare them with the focus indices.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub row: usize,
    pub position: usize,
    pub start: i64,
    pub stop: i64,
    pub x: f32,
    pub width: f32,
    pub title: String,
    pub time_label: String,
    pub live: bool,
    /// How far through a live programme we are, 0.0..1.0 (0 when not live).
    pub progress: f32,
}

/// A rendered channel row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowInfo {
    pub name: String,
    pub url: String,
    pub program_count: usize,
}

/// Everything the Guide screen renders for one moment in time.
#[derive(Debug, Clone, PartialEq)]
pub struct GuideLayout {
    pub rows: Vec<RowInfo>,
    pub blocks: Vec<Block>,
    pub axis: Vec<String>,
    pub now_x: f32,
    pub subtitle: String,
}

/// `tvg-shift` is a guide offset in hours: "+1", "-2", "0.5".
pub fn shift_seconds(value: &str) -> i64 {
    let value = value.trim();
    let value = value.strip_prefix('+').unwrap_or(value);
    (value.parse::<f64>().unwrap_or(0.0) * 3600.0) as i64
}

/// Fill an M3U `catchup-source` template for one programme. `${start}` and
/// `${end}` are epoch seconds, `${offset}` is seconds since the start and
/// `${duration}` the programme length; anything else is left untouched.
pub fn catchup_url(source: &str, start_epoch: i64, stop_epoch: i64, now_epoch: i64) -> String {
    source
        .replace("${start}", &start_epoch.to_string())
        .replace("${end}", &stop_epoch.to_string())
        .replace("${offset}", &(now_epoch - start_epoch).to_string())
        .replace("${duration}", &(stop_epoch - start_epoch).to_string())
}

/// The "watch from start" URL, only for a programme that has ended on a
/// channel with a catch-up source.
pub fn catchup_target(source: Option<&str>, start: i64, stop: i64, now: i64) -> Option<String> {
    let source = source.filter(|_| stop <= now)?;
    Some(catchup_url(source, start, stop, now))
}

/// The start of the visible window: half an hour before now, on the grid.
pub fn window_start(now: i64) -> i64 {
    (now / SLOT_SECONDS) * SLOT_SECONDS - SLOT_SECONDS
}

/// Match the playlist against the guide and keep the programmes of the
/// linked channels. Rows come back in playlist order; channels the guide
/// cannot be matched to are left out.
pub fn build(channels: &[ChannelEntry], guide_xml: &str, now: i64) -> Vec<RowData> {
    let guide_channels = xmltv::parse_channels(guide_xml);
    let entries: Vec<(String, String, String)> = channels
        .iter()
        .map(|channel| {
            (
                channel.url.clone(),
                channel.name.clone(),
                channel.id.clone(),
            )
        })
        .collect();
    let links = xmltv::resolve(&entries, &guide_channels);
    if links.is_empty() {
        return Vec::new();
    }
    let mut wanted: Vec<String> = links.iter().map(|(_, id)| id.clone()).collect();
    wanted.sort();
    wanted.dedup();
    let programs = xmltv::parse(guide_xml, &wanted, now, HORIZON_SECONDS);

    // The id is matched case-insensitively (guide ids are free-form).
    let mut by_id: HashMap<String, Vec<&xmltv::Program>> = HashMap::new();
    for program in &programs {
        by_id
            .entry(program.channel.to_ascii_lowercase())
            .or_default()
            .push(program);
    }
    let link_of: HashMap<&str, &str> = links
        .iter()
        .map(|(url, id)| (url.as_str(), id.as_str()))
        .collect();

    let mut rows = Vec::new();
    for channel in channels {
        let Some(id) = link_of.get(channel.url.as_str()) else {
            continue;
        };
        let Some(list) = by_id.get(&id.to_ascii_lowercase()) else {
            continue;
        };
        let programs: Vec<ProgramSpan> = list
            .iter()
            .map(|program| ProgramSpan {
                start: program.start + channel.shift,
                stop: program.stop + channel.shift,
                title: program.title.clone(),
            })
            .collect();
        if programs.is_empty() {
            continue;
        }
        rows.push(RowData {
            name: channel.name.clone(),
            url: channel.url.clone(),
            programs,
        });
    }
    rows
}

/// One block's clock range in the chosen format ("18:00 – 19:00" or
/// "6:00 PM – 7:00 PM").
fn range_label(start: i64, stop: i64, utc_offset: i64, h24: bool) -> String {
    format!(
        "{} – {}",
        home::wall_clock(start, utc_offset, h24, false),
        home::wall_clock(stop, utc_offset, h24, false)
    )
}

/// Ruler labels for a window, matching the programme blocks' clock format.
fn axis_labels(window_start: i64, utc_offset: i64, h24: bool) -> Vec<String> {
    (0..SLOTS)
        .map(|slot| home::wall_clock(window_start + slot * SLOT_SECONDS, utc_offset, h24, false))
        .collect()
}

/// Lay the rows out over the window around `now`. Only programmes that
/// intersect the window become blocks; their x/width are px from the left of
/// the timeline, clipped to the window's edges. `h24` picks the clock format
/// (effective device/override setting, not just the system one).
pub fn layout(rows: &[RowData], now: i64, utc_offset: i64, h24: bool) -> GuideLayout {
    let start = window_start(now);
    let end = start + WINDOW_SECONDS;
    let mut blocks = Vec::new();
    let mut infos = Vec::new();
    for row in rows {
        let first = blocks.len();
        // Merged guides can carry overlapping schedules for one channel (the
        // same slot present twice, or shifted re-runs); packed left-to-right
        // they would draw on top of each other. Sort by start and clamp each
        // block to the previous block's end — an entry fully swallowed by an
        // overlap is dropped instead of stacked.
        let mut sorted: Vec<&ProgramSpan> = row.programs.iter().collect();
        sorted.sort_by_key(|program| program.start);
        let mut pack_x = 0.0_f32;
        for program in sorted {
            let from = program.start.max(start);
            let to = program.stop.min(end);
            if to <= from {
                continue;
            }
            let x = ((from - start) as f32 * PX_PER_SECOND).max(pack_x);
            let width = ((to - start) as f32 * PX_PER_SECOND - x - BLOCK_GAP).max(0.0);
            if width < MIN_BLOCK_WIDTH {
                continue;
            }
            pack_x = x + width + BLOCK_GAP;
            let (live, progress) = live_state(program.start, program.stop, now);
            blocks.push(Block {
                row: infos.len(),
                position: blocks.len() - first,
                start: program.start,
                stop: program.stop,
                x,
                width,
                title: program.title.clone(),
                time_label: range_label(program.start, program.stop, utc_offset, h24),
                live,
                progress,
            });
        }
        if blocks.len() > first {
            infos.push(RowInfo {
                name: row.name.clone(),
                url: row.url.clone(),
                program_count: blocks.len() - first,
            });
        }
    }
    let axis = axis_labels(start, utc_offset, h24);
    GuideLayout {
        subtitle: i18n::t2("{} channels · {} programmes", infos.len(), blocks.len()),
        rows: infos,
        blocks,
        axis,
        now_x: ((now - start) as f32 * PX_PER_SECOND)
            .clamp(0.0, WINDOW_SECONDS as f32 * PX_PER_SECOND),
    }
}

/// Whether a programme is on air at `now`, and how far through it is.
fn live_state(start: i64, stop: i64, now: i64) -> (bool, f32) {
    if now >= start && now < stop {
        let span = (stop - start).max(1) as f32;
        (true, (((now - start) as f32) / span).clamp(0.0, 1.0))
    } else {
        (false, 0.0)
    }
}

/// Update a laid-out block's live flag and progress for a new moment in
/// time. Geometry, titles and clock labels stay untouched.
pub fn tick(blocks: &mut [Block], now: i64) {
    for block in blocks.iter_mut() {
        (block.live, block.progress) = live_state(block.start, block.stop, now);
    }
}

/// Re-render the clock labels of an already laid-out guide for a new 12/24-
/// hour format (the setting changed, or the device format did). Geometry is
/// untouched; returns the replacement ruler axis.
pub fn relabel(blocks: &mut [Block], window_start: i64, utc_offset: i64, h24: bool) -> Vec<String> {
    for block in blocks.iter_mut() {
        block.time_label = range_label(block.start, block.stop, utc_offset, h24);
    }
    axis_labels(window_start, utc_offset, h24)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUIDE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<tv>
  <channel id="one.tv"><display-name>One</display-name></channel>
  <channel id="two.tv"><display-name>Two</display-name></channel>
  <channel id="three.tv"><display-name>Three</display-name></channel>
  <programme start="20261222170000 +0000" stop="20261222180000 +0000" channel="three.tv">
    <title>Overlapper</title>
  </programme>
  <programme start="20261222174000 +0000" stop="20261222180000 +0000" channel="three.tv">
    <title>Hidden</title>
  </programme>
  <programme start="20261222173000 +0000" stop="20261222183000 +0000" channel="three.tv">
    <title>Extended</title>
  </programme>
  <programme start="20261222174500 +0000" stop="20261222193000 +0000" channel="three.tv">
    <title>Shifted</title>
  </programme>
  <programme start="20261222170000 +0000" stop="20261222180000 +0000" channel="one.tv">
    <title>Early Show</title>
  </programme>
  <programme start="20261222180000 +0000" stop="20261222190000 +0000" channel="one.tv">
    <title>Evening News</title>
  </programme>
  <programme start="20261222190000 +0000" stop="20261222200000 +0000" channel="one.tv">
    <title>Film Night</title>
  </programme>
  <programme start="20261222183000 +0000" stop="20261222190000 +0000" channel="two.tv">
    <title>Match of the Day</title>
  </programme>
  <programme start="20261223080000 +0000" stop="20261223090000 +0000" channel="two.tv">
    <title>Tomorrow</title>
  </programme>
</tv>"#;

    fn at(text: &str) -> i64 {
        xmltv::parse_time(text).unwrap()
    }

    fn entry(name: &str, url: &str, id: &str, shift: i64) -> ChannelEntry {
        ChannelEntry {
            name: name.into(),
            url: url.into(),
            id: id.into(),
            shift,
        }
    }

    #[test]
    fn catchup_url_fills_all_placeholders_and_keeps_unknown_ones() {
        assert_eq!(
            catchup_url(
                "http://h/a?s=${start}&e=${end}&o=${offset}&d=${duration}&x=${other}",
                100,
                400,
                1000
            ),
            "http://h/a?s=100&e=400&o=900&d=300&x=${other}"
        );
    }

    #[test]
    fn catchup_target_needs_an_ended_programme_and_a_source() {
        let source = Some("http://h/${start}");
        assert_eq!(
            catchup_target(source, 100, 200, 200).as_deref(),
            Some("http://h/100")
        );
        assert_eq!(catchup_target(source, 100, 200, 150), None, "still airing");
        assert_eq!(catchup_target(source, 300, 400, 200), None, "future");
        assert_eq!(catchup_target(None, 100, 200, 500), None);
    }

    #[test]
    fn shifts_parse_as_hours() {
        assert_eq!(shift_seconds(""), 0);
        assert_eq!(shift_seconds("+1"), 3600);
        assert_eq!(shift_seconds("-2"), -7200);
        assert_eq!(shift_seconds("0.5"), 1800);
        assert_eq!(shift_seconds("junk"), 0);
    }

    #[test]
    fn build_links_playlist_channels_to_the_guide() {
        let channels = vec![
            entry("One", "u1", "one.tv", 0),
            entry("Two HD", "u2", "", 3600),
            entry("Unlinked", "u3", "nope.tv", 0),
        ];
        let now = at("20261222181500 +0000");
        let rows = build(&channels, GUIDE, now);
        assert_eq!(rows.len(), 2, "the unlinked channel is left out");
        assert_eq!(rows[0].url, "u1");
        assert_eq!(rows[1].url, "u2", "matched by display name, not tvg-id");
        // u2's guide is shifted an hour forward by tvg-shift.
        let first = &rows[1].programs[0];
        assert_eq!(first.start, at("20261222193000 +0000"));
        assert_eq!(first.stop, at("20261222200000 +0000"));
    }

    #[test]
    fn build_without_a_match_is_empty() {
        let channels = vec![entry("Nobody", "u", "nobody.tv", 0)];
        assert!(build(&channels, GUIDE, at("20261222181500 +0000")).is_empty());
        assert!(build(&[], GUIDE, at("20261222181500 +0000")).is_empty());
    }

    #[test]
    fn layout_clips_to_the_window_and_positions_blocks() {
        let now = at("20261222181500 +0000"); // window 17:30 - 21:00
        let rows = build(&[entry("One", "u1", "one.tv", 0)], GUIDE, now);
        let layout = layout(&rows, now, 0, true);
        assert_eq!(layout.rows.len(), 1);
        assert_eq!(layout.rows[0].program_count, 3);
        let blocks = &layout.blocks;
        // 17:00-18:00 is clipped to 17:30: x = 0, width = 30 min - gap.
        assert_eq!(blocks[0].start, at("20261222170000 +0000"));
        assert_eq!(blocks[0].x, 0.0);
        assert!((blocks[0].width - (SLOT_WIDTH - BLOCK_GAP)).abs() < 0.01);
        // 18:00-19:00 starts half an hour in: x = one slot.
        assert!((blocks[1].x - SLOT_WIDTH).abs() < 0.01);
        assert!((blocks[1].width - (2.0 * SLOT_WIDTH - BLOCK_GAP)).abs() < 0.01);
        assert_eq!(blocks[1].position, 1);
        assert_eq!(blocks[1].row, 0);
        assert!(blocks[1].time_label.starts_with("18:00"));
        // now is 18:15, so the 18:00 show is live.
        assert!(blocks[1].live);
        assert!(!blocks[2].live);
        // 18:15 is 25% through the live 18:00-19:00 show; not-live blocks 0.
        assert!((blocks[1].progress - 0.25).abs() < 0.001);
        assert_eq!(blocks[0].progress, 0.0);
        assert_eq!(blocks[2].progress, 0.0);
        // The now-line is 45 minutes into the window.
        assert!((layout.now_x - (45.0 * 60.0 * PX_PER_SECOND)).abs() < 0.01);
        // The axis starts at the window's first slot.
        assert_eq!(layout.axis.len(), SLOTS as usize);
        assert_eq!(layout.axis[0], "17:30");
        assert_eq!(layout.axis[1], "18:00");
        assert_eq!(layout.subtitle, "1 channels · 3 programmes");
    }

    #[test]
    fn layout_packs_overlapping_programmes_without_stacking() {
        let now = at("20261222181500 +0000"); // window 17:30 - 21:00
        let channels = vec![entry("Three", "u3b", "three.tv", 0)];
        let rows = build(&channels, GUIDE, now);
        let layout = layout(&rows, now, 0, true);
        let blocks = &layout.blocks;
        // three.tv's schedule overlaps itself (17:00-18:00, 17:40-18:00,
        // 17:30-18:30, 17:45-19:30 — document order deliberately unsorted).
        // Blocks pack left to right: the 17:40 entry is fully covered by the
        // first and dropped; the rest clamp to the previous block's end.
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].title, "Overlapper");
        assert_eq!(blocks[0].x, 0.0);
        assert!((blocks[0].width - (SLOT_WIDTH - BLOCK_GAP)).abs() < 0.01);
        assert_eq!(blocks[1].title, "Extended");
        assert!((blocks[1].x - SLOT_WIDTH).abs() < 0.01);
        assert!((blocks[1].width - (SLOT_WIDTH - BLOCK_GAP)).abs() < 0.01);
        assert_eq!(blocks[2].title, "Shifted");
        assert!((blocks[2].x - 2.0 * SLOT_WIDTH).abs() < 0.01);
        assert!((blocks[2].width - (2.0 * SLOT_WIDTH - BLOCK_GAP)).abs() < 0.01);
    }

    #[test]
    fn layout_shifts_labels_with_the_local_offset() {
        let now = at("20261222181500 +0000");
        let rows = build(&[entry("One", "u1", "one.tv", 0)], GUIDE, now);
        let layout = layout(&rows, now, 3600, true);
        assert_eq!(layout.axis[0], "18:30");
        assert_eq!(layout.axis[1], "19:00");
        assert!(layout.blocks[1].time_label.starts_with("19:00"));
    }

    #[test]
    fn layout_and_relabel_follow_the_12_hour_format() {
        let now = at("20261222181500 +0000");
        let rows = build(&[entry("One", "u1", "one.tv", 0)], GUIDE, now);
        let layout = layout(&rows, now, 0, false);
        assert_eq!(layout.axis[0], "5:30 PM");
        assert_eq!(layout.axis[1], "6:00 PM");
        assert_eq!(layout.blocks[1].time_label, "6:00 PM – 7:00 PM");
        // Switching the format re-labels blocks in place, geometry untouched.
        let x_before = layout.blocks[1].x;
        let mut blocks = layout.blocks;
        let axis = relabel(&mut blocks, window_start(now), 0, true);
        assert_eq!(axis[1], "18:00");
        assert_eq!(blocks[1].time_label, "18:00 – 19:00");
        assert_eq!(blocks[1].x, x_before);
    }

    #[test]
    fn tick_moves_live_progress_and_clears_finished_blocks() {
        let now = at("20261222181500 +0000");
        let rows = build(&[entry("One", "u1", "one.tv", 0)], GUIDE, now);
        let mut blocks = layout(&rows, now, 0, true).blocks;
        assert!(blocks[1].live);
        assert!((blocks[1].progress - 0.25).abs() < 0.001);
        // 18:30: the 18:00-19:00 show is half done, the 17:00-18:00 is over.
        tick(&mut blocks, at("20261222183000 +0000"));
        assert!(blocks[1].live);
        assert!((blocks[1].progress - 0.5).abs() < 0.001);
        assert!(!blocks[0].live);
        assert_eq!(blocks[0].progress, 0.0);
        // 19:00: everything before Film Night has ended and gone non-live.
        tick(&mut blocks, at("20261222190000 +0000"));
        assert!(!blocks[1].live);
        assert_eq!(blocks[1].progress, 0.0);
        assert!(blocks[2].live);
        assert_eq!(blocks[2].progress, 0.0);
    }

    #[test]
    fn layout_skips_rows_with_nothing_in_the_window() {
        let now = at("20261222181500 +0000");
        let rows = vec![RowData {
            name: "Late".into(),
            url: "u".into(),
            programs: vec![ProgramSpan {
                start: at("20261223080000 +0000"),
                stop: at("20261223090000 +0000"),
                title: "Tomorrow".into(),
            }],
        }];
        let layout = layout(&rows, now, 0, true);
        assert!(layout.rows.is_empty());
        assert!(layout.blocks.is_empty());
    }
}
