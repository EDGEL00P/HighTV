//! The home widget column: up to `SLOTS` cards the user picks on the Launcher
//! screen. The chosen slots live in `LauncherSettings`; this module owns their
//! rules, the editor rows and the text each card shows. NOW FOCUSED and Search
//! are drawn from markup state, so Rust only places them.

use crate::i18n;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::launcher::{GridApp, LauncherSettings};
use crate::{
    app_icons, edit_key_draft, game2048, home, recent_channels, rss, wallpaper, AppWindow, HomeWidget,
    SharedLive, WidgetRow,
};

pub const SLOTS: u8 = 3;
/// How many playlist channels the channel widget can step through.
const CHANNEL_CHOICES: usize = 50;
/// Longest stored per-slot setting, in bytes.
const CONFIG_MAX: usize = 512;
/// Never offered as a shortcut: launching ourselves does nothing.
const OWN_PACKAGE: &str = "dev.hightv.tv";

/// Stored as its name; an unknown name (newer build, hand edit) reads as
/// `Empty` instead of rejecting the whole launcher value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum WidgetKind {
    Empty,
    Date,
    NowFocused,
    Clock,
    ClockSeconds,
    ClockThin,
    Calendar,
    YearProgress,
    Storage,
    Ram,
    Search,
    YesNo,
    AppShortcut,
    Channel,
    ContinueWatching,
    Rss,
    Podcast,
    Game2048,
}

/// Cycle order of the editor, with each kind's stored name and label.
const KINDS: [(WidgetKind, &str, &str); 18] = [
    (WidgetKind::Empty, "", "— empty —"),
    (WidgetKind::Date, "date", "Date"),
    (WidgetKind::NowFocused, "now-focused", "Now focused"),
    (WidgetKind::Clock, "clock", "Clock"),
    (WidgetKind::ClockSeconds, "clock-seconds", "Clock with seconds"),
    (WidgetKind::ClockThin, "clock-thin", "Thin clock"),
    (WidgetKind::Calendar, "calendar", "Calendar"),
    (WidgetKind::YearProgress, "year", "Year progress"),
    (WidgetKind::Storage, "storage", "Storage"),
    (WidgetKind::Ram, "ram", "Memory"),
    (WidgetKind::Search, "search", "Search"),
    (WidgetKind::YesNo, "yes-no", "Yes or no"),
    (WidgetKind::AppShortcut, "app-shortcut", "App shortcut"),
    (WidgetKind::Channel, "channel", "Channel"),
    (WidgetKind::ContinueWatching, "continue", "Continue watching"),
    (WidgetKind::Rss, "rss", "RSS feed"),
    (WidgetKind::Podcast, "podcast", "Podcast"),
    (WidgetKind::Game2048, "game-2048", "2048"),
];

impl WidgetKind {
    fn index(self) -> usize {
        KINDS.iter().position(|(kind, ..)| *kind == self).unwrap_or(0)
    }

    pub fn as_str(self) -> &'static str {
        KINDS[self.index()].1
    }

    fn label(self) -> &'static str {
        KINDS[self.index()].2
    }

    fn cycle(self, delta: i32) -> Self {
        let next = self.index() as i32 + delta.signum();
        KINDS[next.rem_euclid(KINDS.len() as i32) as usize].0
    }

    fn configurable(self) -> bool {
        matches!(self, Self::AppShortcut | Self::Channel) || self.is_feed()
    }

    /// Set up with a typed feed address.
    fn is_feed(self) -> bool {
        matches!(self, Self::Rss | Self::Podcast)
    }
}

impl From<String> for WidgetKind {
    fn from(name: String) -> Self {
        KINDS
            .iter()
            .find(|(_, known, _)| *known == name)
            .map_or(Self::Empty, |(kind, ..)| *kind)
    }
}

impl From<WidgetKind> for String {
    fn from(kind: WidgetKind) -> Self {
        kind.as_str().into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum WidgetSize {
    Small,
    Big,
}

impl From<String> for WidgetSize {
    fn from(name: String) -> Self {
        if name == "small" {
            Self::Small
        } else {
            Self::Big
        }
    }
}

impl From<WidgetSize> for String {
    fn from(size: WidgetSize) -> Self {
        match size {
            WidgetSize::Small => "small".into(),
            WidgetSize::Big => "big".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WidgetSlot {
    pub slot: u8,
    pub kind: WidgetKind,
    pub size: WidgetSize,
    /// The kind's own setting: a package (shortcut), a playlist index
    /// (channel) or a feed URL (RSS, podcast). Empty is the default choice.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub config: String,
}

fn slot(slot: u8, kind: WidgetKind) -> WidgetSlot {
    WidgetSlot {
        slot,
        kind,
        size: WidgetSize::Big,
        config: String::new(),
    }
}

/// The TODAY and NOW FOCUSED cards. An empty slot is simply absent.
pub fn default_slots() -> Vec<WidgetSlot> {
    vec![slot(0, WidgetKind::Date), slot(1, WidgetKind::NowFocused)]
}

/// Drop empty and out-of-range entries, keep the first per slot, in slot order.
pub fn sanitize(slots: &mut Vec<WidgetSlot>) {
    slots.retain(|s| s.slot < SLOTS && s.kind != WidgetKind::Empty);
    slots.sort_by_key(|s| s.slot);
    slots.dedup_by_key(|s| s.slot);
    for s in slots {
        let usable = match s.kind {
            kind if kind.is_feed() => wallpaper::is_https(&s.config),
            kind => kind.configurable(),
        };
        if !usable || s.config.len() > CONFIG_MAX {
            s.config.clear();
        }
        // The board needs the whole card.
        if s.kind == WidgetKind::Game2048 {
            s.size = WidgetSize::Big;
        }
    }
}

/// Swap the widget in slot `number` with its occupied neighbour (`delta` -1 is
/// up) and close any gaps, so empty slots end up last. Nothing changes at
/// either end. `slots` must be sanitized.
pub fn move_slot(slots: &mut [WidgetSlot], number: u8, delta: i32) -> bool {
    let Some(from) = slots.iter().position(|s| s.slot == number) else {
        return false;
    };
    let to = from as i32 + delta.signum();
    if to < 0 || to as usize >= slots.len() {
        return false;
    }
    slots.swap(from, to as usize);
    for (number, s) in slots.iter_mut().enumerate() {
        s.slot = number as u8;
    }
    true
}

/// Apply a Launcher-screen edit: `widget-next-N`, `widget-prev-N`,
/// `widget-size-N`, `widget-up-N`, `widget-down-N` or `widgets-reset`.
/// `false` = not a widget id.
pub fn edit(slots: &mut Vec<WidgetSlot>, id: &str) -> bool {
    if id == "widgets-reset" {
        *slots = default_slots();
        return true;
    }
    let Some((action, number)) = id.strip_prefix("widget-").and_then(|r| r.split_once('-')) else {
        return false;
    };
    let Some(number) = number.parse::<u8>().ok().filter(|n| *n < SLOTS) else {
        return false;
    };
    let current = slots.iter().position(|s| s.slot == number);
    if action == "up" || action == "down" {
        move_slot(slots, number, if action == "up" { -1 } else { 1 });
        return true;
    }
    let mut entry = current.map_or_else(|| slot(number, WidgetKind::Empty), |i| slots[i].clone());
    match action {
        "next" | "prev" => {
            entry.kind = entry.kind.cycle(if action == "next" { 1 } else { -1 });
            entry.config.clear();
        }
        "size" => {
            entry.size = match entry.size {
                WidgetSize::Small => WidgetSize::Big,
                WidgetSize::Big => WidgetSize::Small,
            }
        }
        _ => return false,
    }
    match current {
        Some(i) => slots[i] = entry,
        None => slots.push(entry),
    }
    sanitize(slots);
    true
}

/// The editor's value text for one slot.
pub fn slot_value(slots: &[WidgetSlot], number: u8) -> String {
    match slots.iter().find(|s| s.slot == number) {
        Some(s) => {
            let size = match s.size {
                WidgetSize::Small => "Small",
                WidgetSize::Big => "Big",
            };
            format!("{} · {}", i18n::t(s.kind.label()), i18n::t(size))
        }
        None => i18n::t(WidgetKind::Empty.label()),
    }
}

/// The shortcut's app: the configured one while installed, else the first.
pub fn shortcut_target<'a>(config: &str, apps: &'a [GridApp]) -> Option<&'a GridApp> {
    apps.iter().find(|app| app.package == config).or_else(|| apps.first())
}

/// The channel widget's playlist index among `count` loaded channels.
pub fn channel_index(config: &str, count: usize) -> Option<usize> {
    let last = count.min(CHANNEL_CHOICES).checked_sub(1)?;
    Some(config.parse::<usize>().unwrap_or(0).min(last))
}

/// `widget-cfg-next-N` / `widget-cfg-prev-N`: step a shortcut through the apps
/// (wrapping) or a channel through the playlist (stopping at the ends).
/// `false` = not a config id.
pub fn config_edit(slots: &mut [WidgetSlot], id: &str, sources: &Sources) -> bool {
    let Some((action, number)) = id.strip_prefix("widget-cfg-").and_then(|r| r.split_once('-'))
    else {
        return false;
    };
    let delta: i64 = match action {
        "next" => 1,
        "prev" => -1,
        _ => return false,
    };
    let Some(entry) = number
        .parse::<u8>()
        .ok()
        .and_then(|n| slots.iter_mut().find(|s| s.slot == n))
    else {
        return false;
    };
    match entry.kind {
        WidgetKind::AppShortcut => {
            let apps = &sources.apps;
            if let Some(current) = shortcut_target(&entry.config, apps) {
                let at = apps.iter().position(|app| app == current).unwrap_or(0) as i64;
                let next = (at + delta).rem_euclid(apps.len() as i64) as usize;
                entry.config = apps[next].package.clone();
            }
        }
        WidgetKind::Channel => {
            let count = sources.channels.len();
            if let Some(at) = channel_index(&entry.config, count) {
                let next = (at as i64 + delta).max(0) as usize;
                if let Some(next) = channel_index(&next.to_string(), count) {
                    entry.config = next.to_string();
                }
            }
        }
        _ => return false,
    }
    true
}

/// Store a typed feed address on an RSS or podcast slot; empty clears it.
pub fn set_feed(slots: &mut [WidgetSlot], number: u8, typed: &str) -> Result<(), String> {
    let entry = slots
        .iter_mut()
        .find(|s| s.slot == number && s.kind.is_feed())
        .ok_or("That widget is no longer a feed")?;
    let typed = typed.trim();
    if typed.is_empty() || typed == "https://" {
        entry.config.clear();
        return Ok(());
    }
    let url = if typed.contains("://") {
        typed.to_string()
    } else {
        format!("https://{typed}")
    };
    if url.len() > CONFIG_MAX || !wallpaper::is_https(&url) {
        return Err("Enter an HTTPS feed URL".into());
    }
    entry.config = url;
    Ok(())
}

/// The YES / NO answer for a spin seed.
pub fn yes_no(seed: u64) -> bool {
    game2048::split_mix(seed) & 1 == 1
}

/// What the cards and editor rows read from the rest of the app.
#[derive(Default)]
pub struct Sources {
    /// Shortcut choices, under the user's names.
    pub apps: Vec<GridApp>,
    /// (name, stream URL) of the first playlist channels.
    pub channels: Vec<(String, String)>,
    /// (name, group) of the last watched channel.
    pub recent: Option<(String, String)>,
    pub spins: [Option<bool>; SLOTS as usize],
    pub game: game2048::Game,
}

/// A card's externally sourced text. Empty strings get the UI's own wording.
#[derive(Debug, Default, PartialEq, Eq)]
struct Content {
    value: String,
    caption: String,
    /// What OK acts on: a package or a stream URL. For a feed without a title,
    /// why: "unset" | "loading" | "error" | "empty". For 2048, "over" once no
    /// move is left.
    target: String,
    icon_url: Option<String>,
    /// The 2048 tiles; blank is an empty cell.
    cells: Vec<String>,
}

fn content(slot: &WidgetSlot, sources: &Sources) -> Content {
    let mut content = Content::default();
    match slot.kind {
        WidgetKind::YesNo => {
            if let Some(answer) = sources.spins.get(slot.slot as usize).copied().flatten() {
                content.value = if answer { "yes" } else { "no" }.into();
            }
        }
        WidgetKind::AppShortcut => {
            if let Some(app) = shortcut_target(&slot.config, &sources.apps) {
                content.value = app.label.clone();
                content.target = app.package.clone();
                content.icon_url = app.icon_url.clone();
            }
        }
        WidgetKind::Channel => {
            if let Some(at) = channel_index(&slot.config, sources.channels.len()) {
                (content.value, content.target) = sources.channels[at].clone();
            }
        }
        WidgetKind::ContinueWatching => {
            if let Some((name, group)) = &sources.recent {
                content.value = name.clone();
                content.caption = group.clone();
            }
        }
        kind if kind.is_feed() && slot.config.is_empty() => content.target = "unset".into(),
        kind if kind.is_feed() => match rss::status(&slot.config) {
            rss::Status::Ready(feed) => {
                content.caption = feed.title;
                if kind == WidgetKind::Rss {
                    content.value = feed.latest;
                } else if let Some(episode) = feed.episode {
                    content.value = episode;
                } else {
                    content.target = "empty".into();
                }
            }
            rss::Status::Loading => content.target = "loading".into(),
            rss::Status::Failed => content.target = "error".into(),
        },
        WidgetKind::Game2048 => {
            content.value = sources.game.score.to_string();
            content.cells = sources
                .game
                .cells
                .iter()
                .map(|&tile| if tile == 0 { String::new() } else { tile.to_string() })
                .collect();
            if sources.game.is_over() {
                content.target = "over".into();
            }
        }
        _ => {}
    }
    content
}

/// One Launcher-screen row of the WIDGETS section.
#[derive(Debug, PartialEq, Eq)]
struct EditorRow {
    /// "slot" | "config" | "move".
    action: &'static str,
    slot: u8,
    /// Row (within the section) to focus after moving up / down.
    up_focus: usize,
    down_focus: usize,
}

/// Each slot's row, then its setting row and its move row where it has them.
fn editor_layout(slots: &[WidgetSlot]) -> Vec<EditorRow> {
    let mut rows = Vec::new();
    for number in 0..SLOTS {
        let entry = slots.iter().find(|s| s.slot == number);
        let actions = [
            Some("slot"),
            entry.filter(|s| s.kind.configurable()).map(|_| "config"),
            entry.map(|_| "move"),
        ];
        for action in actions.into_iter().flatten() {
            let here = rows.len();
            rows.push(EditorRow {
                action,
                slot: number,
                up_focus: here,
                down_focus: here,
            });
        }
    }
    rows
}

fn editor_rows(slots: &[WidgetSlot]) -> Vec<EditorRow> {
    let mut rows = editor_layout(slots);
    for row in rows.iter_mut().filter(|row| row.action == "move") {
        let Some(from) = slots.iter().position(|s| s.slot == row.slot) else {
            continue;
        };
        let after = |delta: i32| {
            let mut moved = slots.to_vec();
            if !move_slot(&mut moved, row.slot, delta) {
                return None;
            }
            // Moves leave the slots compact: the new number is the new index.
            let number = (from as i32 + delta) as u8;
            editor_layout(&moved)
                .iter()
                .position(|r| r.action == "move" && r.slot == number)
        };
        let (up, down) = (after(-1), after(1));
        row.up_focus = up.unwrap_or(row.up_focus);
        row.down_focus = down.unwrap_or(row.down_focus);
    }
    rows
}


fn month_length(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// (day of the year, days in the year) for a civil date.
pub fn year_progress(year: i64, month: i64, day: i64) -> (i64, i64) {
    let before: i64 = (1..month).map(|m| month_length(year, m)).sum();
    let total = (1..=12).map(|m| month_length(year, m)).sum();
    (before + day, total)
}

/// Monday-first month grid for the date `days` after the epoch: day numbers
/// with blanks, in whole weeks, plus the index of that date.
pub fn month_grid(days: i64) -> (Vec<String>, usize) {
    let (year, month, day) = home::civil_from_days(days);
    // 1970-01-01 was a Thursday (Monday = 0 -> 3).
    let lead = (days - (day - 1) + 3).rem_euclid(7) as usize;
    let mut cells = vec![String::new(); lead];
    cells.extend((1..=month_length(year, month)).map(|d| d.to_string()));
    cells.resize(cells.len().div_ceil(7) * 7, String::new());
    (cells, lead + day as usize - 1)
}

#[cfg(target_os = "android")]
fn storage_info() -> Option<(u64, u64)> {
    crate::android::storage_info()
}

#[cfg(target_os = "android")]
fn ram_info() -> Option<(u64, u64)> {
    crate::android::ram_info()
}

/// Host stub: (free, total) bytes.
#[cfg(not(target_os = "android"))]
fn storage_info() -> Option<(u64, u64)> {
    Some((8_000_000_000, 32_000_000_000))
}

/// Host stub: (available, total) bytes.
#[cfg(not(target_os = "android"))]
fn ram_info() -> Option<(u64, u64)> {
    Some((1 << 30, 3 << 30))
}

/// One card's content.
#[derive(Debug, PartialEq)]
struct Card {
    value: String,
    caption: String,
    /// 0..=1 draws a bar; negative draws none.
    progress: f32,
    cells: Vec<String>,
    today: usize,
}

fn card(kind: WidgetKind, epoch: i64, utc_offset: i64, h24: bool) -> Card {
    let mut card = Card {
        value: String::new(),
        caption: String::new(),
        progress: -1.0,
        cells: Vec::new(),
        today: 0,
    };
    let days = (epoch + utc_offset).div_euclid(86_400);
    let (year, month, day) = home::civil_from_days(days);
    let used_of = |free: u64, total: u64| {
        (total.saturating_sub(free) as f64 / total.max(1) as f64) as f32
    };
    match kind {
        WidgetKind::Clock | WidgetKind::ClockThin | WidgetKind::ClockSeconds => {
            card.value = home::wall_clock(epoch, utc_offset, h24, false);
            card.caption = home::date_text(epoch, utc_offset);
        }
        WidgetKind::Calendar => {
            card.value = format!("{} {year}", i18n::t(home::month_name(month)));
            (card.cells, card.today) = month_grid(days);
        }
        WidgetKind::YearProgress => {
            let (passed, total) = year_progress(year, month, day);
            card.value = i18n::t2("{}% of {}", passed * 100 / total, year);
            card.caption = i18n::t1("{} days left", total - passed);
            card.progress = passed as f32 / total as f32;
        }
        WidgetKind::Storage => match storage_info() {
            Some((free, total)) => {
                card.value = i18n::t1("{} GB free", format_args!("{:.1}", free as f64 / 1e9));
                card.caption = i18n::t1("of {} GB", format_args!("{:.1}", total as f64 / 1e9));
                card.progress = used_of(free, total);
            }
            None => card.value = i18n::t("Unavailable"),
        },
        WidgetKind::Ram => match ram_info() {
            Some((free, total)) => {
                card.value = i18n::t1("{} MB used", total.saturating_sub(free) >> 20);
                card.caption = i18n::t1("of {} MB", total >> 20);
                card.progress = used_of(free, total);
            }
            None => card.value = i18n::t("Unavailable"),
        },
        // Drawn from markup state, or filled from `content`.
        WidgetKind::Empty
        | WidgetKind::Date
        | WidgetKind::NowFocused
        | WidgetKind::Search
        | WidgetKind::YesNo
        | WidgetKind::AppShortcut
        | WidgetKind::Channel
        | WidgetKind::ContinueWatching
        | WidgetKind::Rss
        | WidgetKind::Podcast
        | WidgetKind::Game2048 => {}
    }
    card
}

#[derive(PartialEq)]
struct Key {
    minute: i64,
    utc_offset: i64,
    h24: bool,
    show: bool,
    slots: Vec<WidgetSlot>,
    contents: Vec<Content>,
}

#[derive(Default)]
struct HubState {
    utc_offset: i64,
    h24: bool,
    spins: [Option<bool>; SLOTS as usize],
    /// One board per run, shared by every 2048 card.
    game: game2048::Game,
    last: Option<Key>,
    /// The slot and draft of the open feed URL entry.
    feed_slot: u8,
    feed_draft: String,
}

/// Keeps the window's column and editor rows current, from the overlay timer
/// and after every edit. Rebuilt only when something shown changes.
#[derive(Clone)]
pub struct Hub {
    /// The installed apps as (package, system label), in display order.
    apps: Arc<Mutex<Vec<(String, String)>>>,
    settings: Arc<Mutex<LauncherSettings>>,
    live: SharedLive,
    state: Arc<Mutex<HubState>>,
}

impl Hub {
    pub fn new(
        apps: &Arc<Mutex<Vec<(String, String)>>>,
        settings: &Arc<Mutex<LauncherSettings>>,
        live: &SharedLive,
    ) -> Self {
        Self {
            apps: Arc::clone(apps),
            settings: Arc::clone(settings),
            live: Arc::clone(live),
            state: Arc::new(Mutex::new(HubState {
                game: game2048::Game::new(clock_seed()),
                ..HubState::default()
            })),
        }
    }

    /// Takes each lock in turn, never two at once: call it without holding any.
    pub fn sources(&self, ui: &AppWindow) -> Sources {
        let installed = self.apps.lock().unwrap().clone();
        let apps = {
            let settings = self.settings.lock().unwrap();
            installed
                .iter()
                .filter(|(package, _)| package != OWN_PACKAGE)
                .map(|(package, label)| GridApp {
                    package: package.clone(),
                    label: settings.display_label(package, label).to_string(),
                    icon_url: settings.custom_icons.get(package).cloned(),
                })
                .collect()
        };
        let channels = ui.get_channels();
        let recent = recent_channels(&self.live.lock().unwrap())
            .next()
            .map(|channel| (channel.name.clone(), channel.group.clone()));
        let state = self.state.lock().unwrap();
        Sources {
            apps,
            channels: (0..channels.row_count().min(CHANNEL_CHOICES))
                .filter_map(|row| channels.row_data(row))
                .map(|channel| (channel.name.into(), channel.url.into()))
                .collect(),
            recent,
            spins: state.spins,
            game: state.game,
        }
    }

    pub fn tick(&self, ui: &AppWindow, utc_offset: i64, h24: bool) {
        {
            let mut state = self.state.lock().unwrap();
            state.utc_offset = utc_offset;
            state.h24 = h24;
        }
        let seconds = {
            let settings = self.settings.lock().unwrap();
            let shown = if settings.show_widgets { &settings.widgets[..] } else { &[] };
            let feeds: Vec<&str> = shown
                .iter()
                .filter(|s| s.kind.is_feed() && !s.config.is_empty())
                .map(|s| s.config.as_str())
                .collect();
            rss::refresh(&feeds);
            shown.iter().any(|s| s.kind == WidgetKind::ClockSeconds)
        };
        if seconds {
            // Slint ignores an unchanged string, so this repaints once a second.
            let now = home::wall_clock(home::now_seconds(), utc_offset, h24, true);
            ui.set_widget_seconds_text(now.into());
        }
        self.refresh(ui);
    }

    pub fn refresh(&self, ui: &AppWindow) {
        let sources = self.sources(ui);
        let (show, slots) = {
            let settings = self.settings.lock().unwrap();
            (settings.show_widgets, settings.widgets.clone())
        };
        let epoch = home::now_seconds();
        let mut state = self.state.lock().unwrap();
        let key = Key {
            minute: epoch.div_euclid(60),
            utc_offset: state.utc_offset,
            h24: state.h24,
            show,
            contents: slots.iter().map(|s| content(s, &sources)).collect(),
            slots,
        };
        if state.last.as_ref() == Some(&key) {
            return;
        }
        let rows = window_rows(&key);
        let (items, icons) = window_cards(&key, epoch);
        state.last = Some(key);
        drop(state);
        ui.set_launcher_widget_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_widgets(ModelRc::new(VecModel::from(items)));
        // Cached icons land at once, so the cards must already be in place.
        for (package, url) in icons {
            let wanted = package.clone();
            app_icons::get_for(ui.as_weak(), &package, url.as_deref(), move |ui, image| {
                let Some(image) = image else {
                    return;
                };
                let widgets = ui.get_widgets();
                for row in 0..widgets.row_count() {
                    let Some(mut item) = widgets.row_data(row) else {
                        continue;
                    };
                    if item.kind == "app-shortcut" && item.target == wanted.as_str() {
                        item.icon = image.clone();
                        item.has_icon = true;
                        widgets.set_row_data(row, item);
                    }
                }
            });
        }
    }

    /// The kind and slot of the `index`th home card.
    fn card_at(&self, index: usize) -> Option<(WidgetKind, u8)> {
        let settings = self.settings.lock().unwrap();
        settings.widgets.get(index).map(|s| (s.kind, s.slot))
    }

    /// OK on the `index`th home card: a YES / NO spin, or a new game once the
    /// 2048 board is stuck.
    fn activate(&self, ui: &AppWindow, index: usize) {
        match self.card_at(index) {
            Some((WidgetKind::YesNo, slot)) => {
                self.state.lock().unwrap().spins[slot as usize] = Some(yes_no(clock_seed()));
            }
            Some((WidgetKind::Game2048, _)) => {
                let mut state = self.state.lock().unwrap();
                if !state.game.is_over() {
                    return;
                }
                state.game = game2048::Game::new(clock_seed());
            }
            _ => return,
        }
        self.refresh(ui);
    }

    /// A D-pad press on the focused 2048 card.
    fn swipe(&self, ui: &AppWindow, dir: &str) {
        let Some(dir) = game2048::Dir::from_name(dir) else {
            return;
        };
        if self.state.lock().unwrap().game.play(dir) {
            self.refresh(ui);
        }
    }

    fn show_draft(ui: &AppWindow, draft: &str) {
        ui.set_launcher_feed_text(draft.into());
        ui.set_launcher_feed_error("".into());
    }

    pub fn wire(&self, ui: &AppWindow) {
        {
            let weak = ui.as_weak();
            let this = self.clone();
            ui.on_widget_activate(move |index| {
                if let (Some(ui), Ok(index)) = (weak.upgrade(), usize::try_from(index)) {
                    this.activate(&ui, index);
                }
            });
        }
        {
            let weak = ui.as_weak();
            let this = self.clone();
            ui.on_widget_swipe(move |dir| {
                if let Some(ui) = weak.upgrade() {
                    this.swipe(&ui, &dir);
                }
            });
        }
        {
            let weak = ui.as_weak();
            let this = self.clone();
            ui.on_launcher_feed_open(move |number| {
                let (Some(ui), Ok(number)) = (weak.upgrade(), u8::try_from(number)) else {
                    return;
                };
                let current = this
                    .settings
                    .lock()
                    .unwrap()
                    .widgets
                    .iter()
                    .find(|s| s.slot == number)
                    .map(|s| s.config.clone())
                    .unwrap_or_default();
                Self::show_draft(&ui, &current);
                let mut state = this.state.lock().unwrap();
                state.feed_slot = number;
                state.feed_draft = current;
                drop(state);
                ui.set_launcher_feed_entry(true);
            });
        }
        {
            let weak = ui.as_weak();
            let this = self.clone();
            ui.on_launcher_feed_key(move |key| {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let mut state = this.state.lock().unwrap();
                edit_key_draft(&mut state.feed_draft, &key, CONFIG_MAX);
                Self::show_draft(&ui, &state.feed_draft);
            });
        }
        {
            let weak = ui.as_weak();
            let this = self.clone();
            ui.on_launcher_feed_submit(move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let (number, typed) = {
                    let state = this.state.lock().unwrap();
                    (state.feed_slot, state.feed_draft.clone())
                };
                let saved = {
                    let mut settings = this.settings.lock().unwrap();
                    set_feed(&mut settings.widgets, number, &typed).map(|()| settings.save())
                };
                match saved {
                    Err(error) => ui.set_launcher_feed_error(i18n::t(&error).into()),
                    Ok(saved) => {
                        ui.set_launcher_feed_entry(false);
                        this.refresh(&ui);
                        if let Err(error) = saved {
                            log::warn!("launcher: save failed: {error}");
                            ui.set_launcher_error(error.into());
                            ui.set_launcher_state("error".into());
                        }
                    }
                }
            });
        }
        let weak = ui.as_weak();
        ui.on_launcher_feed_cancel(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_launcher_feed_entry(false);
            }
        });
    }
}

fn clock_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

/// The Launcher screen's WIDGETS rows.
fn window_rows(key: &Key) -> Vec<WidgetRow> {
    editor_rows(&key.slots)
        .into_iter()
        .map(|row| {
            let at = key.slots.iter().position(|s| s.slot == row.slot);
            let kind = at.map_or(WidgetKind::Empty, |i| key.slots[i].kind);
            let value = match (row.action, at) {
                ("slot", _) => slot_value(&key.slots, row.slot),
                ("config", Some(i)) if kind.is_feed() => key.slots[i].config.clone(),
                ("config", Some(i)) => key.contents[i].value.clone(),
                _ => "↑ ↓".into(),
            };
            WidgetRow {
                action: row.action.into(),
                slot: row.slot.into(),
                kind: kind.as_str().into(),
                value: value.into(),
                up_focus: row.up_focus as i32,
                down_focus: row.down_focus as i32,
            }
        })
        .collect()
}

/// The home cards, and the (package, custom URL) icons they still need.
fn window_cards(key: &Key, epoch: i64) -> (Vec<HomeWidget>, Vec<(String, Option<String>)>) {
    let mut icons = Vec::new();
    let items = key
        .slots
        .iter()
        .zip(&key.contents)
        .filter(|_| key.show)
        .map(|(s, content)| {
            let mut card = card(s.kind, epoch, key.utc_offset, key.h24);
            if matches!(
                s.kind,
                WidgetKind::YesNo
                    | WidgetKind::AppShortcut
                    | WidgetKind::Channel
                    | WidgetKind::ContinueWatching
                    | WidgetKind::Rss
                    | WidgetKind::Podcast
                    | WidgetKind::Game2048
            ) {
                card.value = content.value.clone();
                card.caption = content.caption.clone();
            }
            if s.kind == WidgetKind::Game2048 {
                card.cells = content.cells.clone();
            }
            if s.kind == WidgetKind::AppShortcut && !content.target.is_empty() {
                icons.push((content.target.clone(), content.icon_url.clone()));
            }
            let cells: Vec<SharedString> = card.cells.into_iter().map(Into::into).collect();
            HomeWidget {
                kind: s.kind.as_str().into(),
                big: s.size == WidgetSize::Big,
                value: card.value.into(),
                caption: card.caption.into(),
                progress: card.progress,
                cells: ModelRc::new(VecModel::from(cells)),
                today: card.today as i32,
                target: content.target.as_str().into(),
                ..Default::default()
            }
        })
        .collect();
    (items, icons)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-23 (a Wednesday), in days since the epoch.
    const DEC_23: i64 = 20_810;

    #[test]
    fn defaults_are_today_and_now_focused() {
        let slots = default_slots();
        assert_eq!(slot_value(&slots, 0), "Date · Big");
        assert_eq!(slot_value(&slots, 1), "Now focused · Big");
        assert_eq!(slot_value(&slots, 2), "— empty —");
        // A launcher value saved before widgets existed keeps both cards.
        let old: LauncherSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.widgets, default_slots());
    }

    #[test]
    fn slots_round_trip_and_sanitize() {
        let mut slots: Vec<WidgetSlot> = serde_json::from_str(
            r#"[{"slot":2,"kind":"ram","size":"small"},{"slot":9,"kind":"date","size":"big"},
                {"slot":0,"kind":"hologram","size":"big"},{"slot":1,"kind":"clock","size":"huge"},
                {"slot":1,"kind":"search","size":"big"}]"#,
        )
        .unwrap();
        sanitize(&mut slots);
        assert_eq!(
            slots,
            [
                slot(1, WidgetKind::Clock),
                WidgetSlot { size: WidgetSize::Small, ..slot(2, WidgetKind::Ram) },
            ]
        );
        let json = serde_json::to_string(&slots).unwrap();
        assert_eq!(serde_json::from_str::<Vec<WidgetSlot>>(&json).unwrap(), slots);
    }

    #[test]
    fn kinds_cycle_both_ways_through_empty() {
        let mut slots = default_slots();
        for (kind, ..) in KINDS.iter().cycle().skip(1).take(KINDS.len()) {
            assert!(edit(&mut slots, "widget-next-2"));
            let got = slots.iter().find(|s| s.slot == 2).map_or(WidgetKind::Empty, |s| s.kind);
            assert_eq!(got, *kind);
        }
        assert_eq!(slots, default_slots(), "a full cycle ends empty");
        assert!(edit(&mut slots, "widget-prev-2"));
        assert_eq!(slot_value(&slots, 2), "2048 · Big");
        assert!(edit(&mut slots, "widget-prev-2"));
        assert_eq!(slot_value(&slots, 2), "Podcast · Big");
        assert!(edit(&mut slots, "widget-prev-2"));
        assert_eq!(slot_value(&slots, 2), "RSS feed · Big");
        assert!(edit(&mut slots, "widget-size-2"));
        assert_eq!(slot_value(&slots, 2), "RSS feed · Small");
        assert!(edit(&mut slots, "widget-prev-0"));
        assert_eq!(slot_value(&slots, 0), "— empty —");
        assert!(edit(&mut slots, "widgets-reset"));
        assert_eq!(slots, default_slots());
        for bad in ["widget-next-3", "widget-spin-0", "widgets", "clock"] {
            assert!(!edit(&mut slots, bad), "{bad}");
        }
    }

    fn kinds(slots: &[WidgetSlot]) -> Vec<(u8, WidgetKind)> {
        slots.iter().map(|s| (s.slot, s.kind)).collect()
    }

    #[test]
    fn move_swaps_neighbours_and_clamps_at_the_ends() {
        use WidgetKind::{Clock, Date, Ram};
        let mut slots = vec![slot(0, Date), slot(1, Clock), slot(2, Ram)];
        assert!(edit(&mut slots, "widget-down-0"));
        assert_eq!(kinds(&slots), [(0, Clock), (1, Date), (2, Ram)]);
        assert!(move_slot(&mut slots, 2, -1));
        assert_eq!(kinds(&slots), [(0, Clock), (1, Ram), (2, Date)]);
        let before = slots.clone();
        assert!(!move_slot(&mut slots, 0, -1));
        assert!(!move_slot(&mut slots, 2, 1));
        assert!(!move_slot(&mut [], 0, 1));
        assert_eq!(slots, before);
    }

    #[test]
    fn moving_the_middle_of_three_occupied_slots_keeps_every_widget() {
        use WidgetKind::{Date, NowFocused, YesNo};
        let start = vec![slot(0, Date), slot(1, NowFocused), slot(2, YesNo)];
        let mut slots = start.clone();
        assert!(edit(&mut slots, "widget-up-1"));
        assert_eq!(kinds(&slots), [(0, NowFocused), (1, Date), (2, YesNo)]);
        let mut slots = start;
        assert!(edit(&mut slots, "widget-down-1"));
        assert_eq!(kinds(&slots), [(0, Date), (1, YesNo), (2, NowFocused)]);
    }

    /// The same moves as remote keys on the real Launcher screen.
    #[test]
    fn launcher_keys_on_a_move_row_move_that_widget() {
        use slint::platform::{Key as Press, WindowEvent};
        use WidgetKind::{Date, NowFocused, YesNo};

        fn publish(ui: &AppWindow, slots: &[WidgetSlot]) {
            let rows = window_rows(&Key {
                minute: 0,
                utc_offset: 0,
                h24: true,
                show: true,
                slots: slots.to_vec(),
                contents: slots.iter().map(|_| Content::default()).collect(),
            });
            ui.set_launcher_widget_rows(ModelRc::new(VecModel::from(rows)));
        }

        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        let start = vec![slot(0, Date), slot(1, NowFocused), slot(2, YesNo)];
        let slots = Arc::new(Mutex::new(start.clone()));
        publish(&ui, &start);
        {
            let weak = ui.as_weak();
            let slots = Arc::clone(&slots);
            ui.on_launcher_toggle(move |id| {
                let mut slots = slots.lock().unwrap();
                assert!(edit(&mut slots, &id), "{id}");
                publish(&weak.unwrap(), &slots);
            });
        }
        ui.set_screen("launcher-settings".into());
        ui.show().unwrap();
        let press = |key: Press, times: usize| {
            for _ in 0..times {
                i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(20));
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: key.into() });
                ui.window().dispatch_event(WindowEvent::KeyReleased { text: key.into() });
            }
        };
        let now = || kinds(&slots.lock().unwrap());

        // 9 fixed rows, then Widget 1, its move row, Widget 2, its move row.
        press(Press::DownArrow, 12);
        press(Press::LeftArrow, 1);
        assert_eq!(now(), [(0, NowFocused), (1, Date), (2, YesNo)]);
        // Focus followed the widget, so → puts it back.
        press(Press::RightArrow, 1);
        assert_eq!(now(), [(0, Date), (1, NowFocused), (2, YesNo)]);
        press(Press::RightArrow, 1);
        assert_eq!(now(), [(0, Date), (1, YesNo), (2, NowFocused)]);
        press(Press::Return, 1);
        assert_eq!(now(), [(0, Date), (1, NowFocused), (2, YesNo)]);
        // One row higher is the Widget 2 row itself, where ← picks the previous
        // kind: the reported [Date, Date, YesNo].
        press(Press::UpArrow, 1);
        press(Press::LeftArrow, 1);
        assert_eq!(now(), [(0, Date), (1, Date), (2, YesNo)]);
    }

    #[test]
    fn move_across_an_empty_slot_leaves_the_gap_last() {
        use WidgetKind::{Date, Ram};
        let mut slots = vec![slot(0, Date), slot(2, Ram)];
        slots[1].config = "kept".into();
        assert!(edit(&mut slots, "widget-up-2"));
        assert_eq!(kinds(&slots), [(0, Ram), (1, Date)]);
        assert_eq!(slots[0].config, "kept", "the setting travels with its widget");
    }

    #[test]
    fn editor_rows_follow_kinds_and_track_moves() {
        use WidgetKind::{Channel, Date};
        let rows = editor_rows(&[slot(0, Date), slot(2, Channel)]);
        let shape: Vec<(&str, u8)> = rows.iter().map(|r| (r.action, r.slot)).collect();
        assert_eq!(
            shape,
            [("slot", 0), ("move", 0), ("slot", 1), ("slot", 2), ("config", 2), ("move", 2)]
        );
        // Date moved down ends below the channel, whose setting row comes
        // first; the channel moved up takes the top move row, after its setting.
        assert_eq!((rows[1].up_focus, rows[1].down_focus), (1, 4));
        assert_eq!((rows[5].up_focus, rows[5].down_focus), (2, 5));
    }

    fn app(package: &str) -> GridApp {
        GridApp {
            package: package.into(),
            label: package.to_uppercase(),
            icon_url: None,
        }
    }

    #[test]
    fn shortcut_maps_to_the_configured_or_first_app() {
        let apps = [app("a"), app("b")];
        assert_eq!(shortcut_target("", &apps).unwrap().package, "a");
        assert_eq!(shortcut_target("b", &apps).unwrap().package, "b");
        assert_eq!(shortcut_target("gone", &apps).unwrap().package, "a");
        assert_eq!(shortcut_target("a", &[]), None);
        let sources = Sources { apps: apps.to_vec(), ..Sources::default() };
        let mut slots = vec![slot(0, WidgetKind::AppShortcut)];
        assert_eq!(content(&slots[0], &sources).target, "a");
        assert!(config_edit(&mut slots, "widget-cfg-next-0", &sources));
        assert_eq!(content(&slots[0], &sources).value, "B");
        assert!(config_edit(&mut slots, "widget-cfg-next-0", &sources));
        assert_eq!(slots[0].config, "a", "wraps");
        assert!(config_edit(&mut slots, "widget-cfg-prev-0", &sources));
        assert_eq!(slots[0].config, "b");
    }

    #[test]
    fn channel_stepper_stops_at_both_ends() {
        assert_eq!(channel_index("", 0), None);
        assert_eq!(channel_index("x", 3), Some(0));
        assert_eq!(channel_index("9", 3), Some(2));
        assert_eq!(channel_index("999", 400), Some(CHANNEL_CHOICES - 1));
        let sources = Sources {
            channels: vec![("One".into(), "u1".into()), ("Two".into(), "u2".into())],
            ..Sources::default()
        };
        let mut slots = vec![slot(1, WidgetKind::Channel)];
        for (id, want) in [("prev", "0"), ("next", "1"), ("next", "1"), ("prev", "0")] {
            assert!(config_edit(&mut slots, &format!("widget-cfg-{id}-1"), &sources));
            assert_eq!(slots[0].config, want);
        }
        assert_eq!(content(&slots[0], &sources).target, "u1");
        // Before the playlist lands the setting is left alone.
        slots[0].config = "1".into();
        assert!(config_edit(&mut slots, "widget-cfg-next-1", &Sources::default()));
        assert_eq!(slots[0].config, "1");
        assert!(!config_edit(&mut slots, "widget-cfg-next-0", &sources));
        assert!(!config_edit(&mut slots, "widget-next-1", &sources));
    }

    #[test]
    fn feed_address_is_https_only_and_cleared_with_the_kind() {
        let mut slots = vec![slot(0, WidgetKind::Rss)];
        assert_eq!(set_feed(&mut slots, 0, "news.test/rss.xml"), Ok(()));
        assert_eq!(slots[0].config, "https://news.test/rss.xml");
        assert!(set_feed(&mut slots, 0, "http://news.test/rss").is_err());
        assert!(set_feed(&mut slots, 1, "news.test").is_err());
        slots[0].config = "file:///etc/hosts".into();
        sanitize(&mut slots);
        assert_eq!(slots[0].config, "");
        set_feed(&mut slots, 0, "news.test").unwrap();
        // Podcast, 2048, then empty: the address never follows a new kind.
        assert!(edit(&mut slots, "widget-next-0"));
        assert_eq!((slots[0].kind, slots[0].config.as_str()), (WidgetKind::Podcast, ""));
        assert!(edit(&mut slots, "widget-next-0"));
        assert!(edit(&mut slots, "widget-next-0"), "cycles to empty");
        assert!(slots.is_empty());
    }

    #[test]
    fn spins_give_both_answers_about_evenly() {
        let yes = (0..1000).filter(|seed| yes_no(*seed)).count();
        assert!((400..600).contains(&yes), "{yes}");
    }

    #[test]
    fn year_progress_counts_leap_days() {

        assert_eq!(year_progress(2026, 1, 1), (1, 365));
        assert_eq!(year_progress(2026, 12, 23), (357, 365));
        assert_eq!(year_progress(2024, 3, 1), (61, 366));
        assert_eq!(year_progress(2000, 12, 31), (366, 366));
        assert_eq!(year_progress(2100, 12, 31), (365, 365));
    }

    #[test]
    fn month_grid_is_monday_first_and_whole_weeks() {
        let (cells, today) = month_grid(DEC_23);
        // December 2026 starts on a Tuesday and spans five weeks.
        assert_eq!(cells.len(), 35);
        assert_eq!((cells[0].as_str(), cells[1].as_str()), ("", "1"));
        assert_eq!(cells[today], "23");
        assert_eq!(today % 7, 2, "Wednesday column");
        // August 2026 starts on a Saturday and needs six.
        let (cells, _) = month_grid(DEC_23 - 130);
        assert_eq!(cells.len(), 42);
        assert_eq!(cells[5], "1");
    }

    #[test]
    fn cards_format_from_the_clock_and_host_stubs() {
        let evening = DEC_23 * 86_400 + 21 * 3600 + 5 * 60;
        assert_eq!(card(WidgetKind::Clock, evening, 0, true).value, "21:05");
        assert_eq!(card(WidgetKind::ClockThin, evening, 0, false).value, "9:05 PM");
        let year = card(WidgetKind::YearProgress, evening, 0, true);
        assert_eq!((year.value.as_str(), year.caption.as_str()), ("97% of 2026", "8 days left"));
        let storage = card(WidgetKind::Storage, evening, 0, true);
        assert_eq!((storage.value.as_str(), storage.caption.as_str()), ("8.0 GB free", "of 32.0 GB"));
        assert_eq!(storage.progress, 0.75);
        let ram = card(WidgetKind::Ram, evening, 0, true);
        assert_eq!((ram.value.as_str(), ram.caption.as_str()), ("2048 MB used", "of 3072 MB"));
        assert_eq!(card(WidgetKind::Calendar, evening, 0, true).value, "December 2026");
    }

    #[test]
    fn podcast_feeds_are_https_only_and_the_board_is_always_big() {
        let mut slots = vec![slot(0, WidgetKind::Podcast)];
        assert_eq!(set_feed(&mut slots, 0, "pod.test/feed"), Ok(()));
        assert_eq!(slots[0].config, "https://pod.test/feed");
        assert!(set_feed(&mut slots, 0, "http://pod.test/feed").is_err());
        assert!(edit(&mut slots, "widget-size-0"));
        assert_eq!(slot_value(&slots, 0), "Podcast · Small");
        slots[0].config = "http://pod.test/feed".into();
        sanitize(&mut slots);
        assert_eq!(slots[0].config, "");
        assert!(edit(&mut slots, "widget-next-0"));
        assert_eq!(slot_value(&slots, 0), "2048 · Big", "forced from Small");
        assert!(edit(&mut slots, "widget-size-0"));
        assert_eq!(slots[0].size, WidgetSize::Big);
        let rows: Vec<&str> = editor_rows(&slots).iter().map(|r| r.action).collect();
        assert_eq!(rows, ["slot", "move", "slot", "slot"], "no setting row");
        // A stored or hand-edited value is repaired the same way.
        let stored = r#"[{"slot":0,"kind":"game-2048","size":"small","config":"x"}]"#;
        let mut slots: Vec<WidgetSlot> = serde_json::from_str(stored).unwrap();
        sanitize(&mut slots);
        assert_eq!(slots, [slot(0, WidgetKind::Game2048)]);
    }

    #[test]
    fn ok_toggles_play_mode_and_the_column_navigates_outside_it() {
        use slint::platform::{Key as Press, WindowEvent};

        i_slint_backend_testing::init_no_event_loop();
        let ui = AppWindow::new().unwrap();
        // The board sits between two cards whose OK reports where focus is.
        let publish = |target: &str| {
            let card = |kind: &str, target: &str| HomeWidget {
                kind: kind.into(),
                big: true,
                target: target.into(),
                ..Default::default()
            };
            ui.set_widgets(ModelRc::new(VecModel::from(vec![
                card("yes-no", ""),
                card("game-2048", target),
                card("yes-no", ""),
            ])));
        };
        ui.set_launcher_show_widgets(true);
        publish("");
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        {
            let log = log.clone();
            ui.on_widget_swipe(move |dir| log.borrow_mut().push(dir.into()));
        }
        {
            let log = log.clone();
            ui.on_widget_activate(move |i| log.borrow_mut().push(format!("ok {i}")));
        }
        ui.show().unwrap();
        let press = |keys: &[Press]| {
            for &key in keys {
                i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(20));
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: key.into() });
                ui.window().dispatch_event(WindowEvent::KeyReleased { text: key.into() });
            }
            std::mem::take(&mut *log.borrow_mut())
        };
        use Press::{Back, DownArrow, LeftArrow, Return, RightArrow, UpArrow};
        let none: [&str; 0] = [];

        // No rows are loaded, so Right steps straight into the column. The
        // focused but idle board lets the arrows through, both ways.
        assert_eq!(press(&[RightArrow, DownArrow, DownArrow, Return]), ["ok 2"]);
        assert_eq!(press(&[UpArrow, UpArrow, Return, DownArrow]), ["ok 0"]);

        // OK enters play mode: every arrow moves the board, OK leaves it.
        assert_eq!(press(&[Return]), none);
        assert_eq!(
            press(&[LeftArrow, RightArrow, UpArrow, DownArrow]),
            ["left", "right", "up", "down"]
        );
        assert_eq!(press(&[Return, DownArrow, Return]), ["ok 2"]);

        // BACK leaves play mode and keeps the focus on the board.
        assert_eq!(press(&[UpArrow, Return, Back]), none);
        assert_eq!(press(&[DownArrow, Return]), ["ok 2"]);

        // A stuck board: arrows are dead, OK restarts and stays in play mode.
        assert_eq!(press(&[UpArrow, Return]), none);
        publish("over");
        assert_eq!(press(&[LeftArrow, UpArrow, DownArrow]), none);
        assert_eq!(press(&[Return]), ["ok 1"]);
        publish("");
        assert_eq!(press(&[UpArrow]), ["up"]);
        // BACK also leaves a stuck board; then the arrows navigate again.
        publish("over");
        assert_eq!(press(&[Back, UpArrow, Return]), ["ok 0"]);
    }
}
