//! XMLTV program-guide parsing for the Live TV screen.
//!
//! IPTV providers publish their TV guide as one big XML file (`programme`
//! elements with `start`, `stop`, `channel` and a `title`). The Android side
//! only needs the next day or so for the channels in the playlist, so the
//! parser filters while it scans and never builds the whole document as a tree.

use std::collections::{HashMap, HashSet};

use crate::text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub channel: String,
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub desc: String,
    pub category: String,
}

/// One `<channel>` of the guide: its XMLTV id and the names it goes by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideChannel {
    pub id: String,
    pub names: Vec<String>,
}

/// Parse the guide, keeping programmes for `wanted` channels between
/// `now - 2h` and `now + horizon`. An empty `wanted` list keeps every channel.
pub fn parse(text: &str, wanted: &[String], now: i64, horizon: i64) -> Vec<Program> {
    let mut programs = Vec::new();
    let mut from = 0;
    // O(1) wanted-channel lookups instead of a linear scan per programme:
    // a 270k-programme guide against 400 wanted channels was ~108M
    // comparisons; this is one set build plus one hash per programme.
    let wanted_set: Option<HashSet<String>> = if wanted.is_empty() {
        None
    } else {
        Some(
            wanted
                .iter()
                .map(|id| id.to_ascii_lowercase())
                .collect(),
        )
    };
    while let Some(position) = find_ci(text, "<programme", from) {
        let tag_start = position + "<programme".len();
        let tag_end = match tag_end(text, tag_start) {
            Some(end) => end,
            None => break,
        };
        let tag = &text[position..tag_end];
        let body_end = find_ci(text, "</programme>", tag_end).unwrap_or(text.len());
        let body = &text[tag_end..body_end];
        from = (body_end + "</programme>".len()).min(text.len());

        let channel = attribute(tag, "channel").unwrap_or_default();
        if channel.is_empty() {
            continue;
        }
        if let Some(ref wanted) = wanted_set
            && !wanted.contains(&channel.to_ascii_lowercase())
        {
            continue;
        }
        let start = match attribute(tag, "start").and_then(|value| parse_time(&value)) {
            Some(value) => value,
            None => continue,
        };
        let stop = attribute(tag, "stop")
            .and_then(|value| parse_time(&value))
            .filter(|stop| *stop > start)
            .unwrap_or(start + 3600);
        if stop < now - 7200 || start > now + horizon {
            continue;
        }
        let title = element_text(body, "title").unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let desc = element_text(body, "desc").unwrap_or_default();
        let category = element_text(body, "category").unwrap_or_default();
        programs.push(Program {
            channel,
            start,
            stop,
            title,
            desc,
            category,
        });
    }
    programs.sort_by(|a, b| (a.channel.as_str(), a.start).cmp(&(b.channel.as_str(), b.start)));
    programs
}

/// Parse the guide's `<channel>` entries: their XMLTV ids and display names.
pub fn parse_channels(text: &str) -> Vec<GuideChannel> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(position) = find_ci(text, "<channel", from) {
        let tag_start = position + "<channel".len();
        if !matches!(
            text.as_bytes().get(tag_start),
            Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') | Some(b'>')
        ) {
            from = tag_start;
            continue;
        }
        let Some(end) = tag_end(text, tag_start) else {
            break;
        };
        let id = attribute(&text[position..end], "id").unwrap_or_default();
        let body_end = find_ci(text, "</channel>", end).unwrap_or(text.len());
        let body = &text[end..body_end];
        let mut names = Vec::new();
        let mut at = 0;
        while let Some(open) = find_ci(body, "<display-name", at) {
            let name_start = open + "<display-name".len();
            let Some(name_tag_end) = tag_end(body, name_start) else {
                break;
            };
            let Some(close) = find_ci(body, "</display-name>", name_tag_end) else {
                break;
            };
            let name = decode_entities(body[name_tag_end..close].trim());
            if !name.is_empty() {
                names.push(name);
            }
            at = close + "</display-name>".len();
        }
        if !id.is_empty() {
            out.push(GuideChannel { id, names });
        }
        from = (body_end + "</channel>".len()).min(text.len());
    }
    out
}

/// Confidence floor (0..=100) below which a fuzzy name match is rejected.
/// Providers write the same channel in many ways; 80 tolerates dropped
/// quality suffixes and reordered words without linking unrelated channels.
const FUZZY_MATCH_FLOOR: usize = 80;

/// Links playlist channels to guide channels. Each entry is
/// `(key, channel name, tvg-id)`; the result is `(key, xmltv id)`.
///
/// First hit wins: the exact tvg-id, then the channel name equal to one of
/// the guide's display names (with provider tags and quality suffixes
/// dropped), then the same letters and digits only, then shortened words
/// ("SkySp Golf" for "Sky Sports Golf") when exactly one guide channel fits.
/// As a last resort, a confidence-scored fuzzy match links near-identical
/// names ("BBC One HD" -> "BBC One", "sprots News" -> "Sports News").
pub fn resolve(
    entries: &[(String, String, String)],
    guide: &[GuideChannel],
) -> Vec<(String, String)> {
    // The shortened-name index: first word and word count, then each candidate.
    type ShortIndex<'a> = HashMap<(String, usize), Vec<(Vec<String>, &'a str)>>;

    let mut by_id: HashMap<String, &str> = HashMap::new();
    let mut exact: HashMap<String, &str> = HashMap::new();
    let mut compact: HashMap<String, &str> = HashMap::new();
    let mut short: ShortIndex<'_> = HashMap::new();
    // Flat list of every guide (name, id) for the fuzzy fallback.
    let mut guide_names: Vec<(String, &str)> = Vec::new();
    for channel in guide {
        by_id
            .entry(channel.id.to_ascii_lowercase())
            .or_insert(channel.id.as_str());
        for name in &channel.names {
            let key = text::channel_key(name);
            if key.is_empty() {
                continue;
            }
            exact.entry(key.clone()).or_insert(channel.id.as_str());
            compact
                .entry(text::compact(name))
                .or_insert(channel.id.as_str());
            let words: Vec<String> = key.split_whitespace().map(str::to_string).collect();
            if words.len() >= 2 {
                short
                    .entry((words[0].clone(), words.len()))
                    .or_default()
                    .push((words, channel.id.as_str()));
            }
            guide_names.push((name.clone(), channel.id.as_str()));
        }
    }

    let mut out = Vec::new();
    for (key, name, tvg_id) in entries {
        let by_tvg_id = by_id
            .get(&tvg_id.trim().to_ascii_lowercase())
            .copied()
            .filter(|_| !tvg_id.trim().is_empty());
        let matched = by_tvg_id.or_else(|| {
            let name_key = text::channel_key(name);
            if name_key.is_empty() {
                return None;
            }
            exact
                .get(&name_key)
                .copied()
                .or_else(|| compact.get(&text::compact(name)).copied())
                .or_else(|| {
                    let words: Vec<&str> = name_key.split_whitespace().collect();
                    if words.len() < 2 {
                        return None;
                    }
                    let bucket = short.get(&(words[0].to_string(), words.len()))?;
                    let fits: Vec<&str> = bucket
                        .iter()
                        .filter(|(guide_words, _)| words_fit(guide_words, &words))
                        .map(|(_, id)| *id)
                        .collect();
                    let distinct: std::collections::HashSet<&str> = fits.iter().copied().collect();
                    if distinct.len() == 1 {
                        fits.first().copied()
                    } else {
                        None
                    }
                })
                // Fuzzy fallback: score every guide name against the playlist
                // name and link the best-scoring one above the floor.
                .or_else(|| {
                    let mut best: Option<(usize, &str)> = None;
                    for (guide_name, guide_id) in &guide_names {
                        let score = text::fuzzy_channel_match(name, guide_name);
                        if score >= FUZZY_MATCH_FLOOR {
                            let better = best
                                .map(|(s, _)| score > s)
                                .unwrap_or(true);
                            if better {
                                best = Some((score, *guide_id));
                            }
                        }
                    }
                    best.map(|(_, id)| id)
                })
        });
        if let Some(id) = matched {
            out.push((key.clone(), id.to_string()));
        }
    }
    out
}

/// As many words, the first equal, and every other word equal or the start
/// of its counterpart (2+ letters). Numbers must be equal: "Sky Sports 1"
/// never takes "Sky Sports 10".
fn words_fit(guide: &[String], channel: &[&str]) -> bool {
    guide.len() == channel.len()
        && guide.first().map(String::as_str) == channel.first().copied()
        && guide.iter().zip(channel).all(|(x, y)| {
            let x = x.as_str();
            let y = *y;
            x == y
                || (!x.chars().any(|c| c.is_ascii_digit())
                    && !y.chars().any(|c| c.is_ascii_digit())
                    && x.len().min(y.len()) >= 2
                    && (x.starts_with(y) || y.starts_with(x)))
        })
}

/// XMLTV stamps look like `20261222180000 +0000`; shorter prefixes and a
/// missing timezone are allowed, in which case the missing parts default and
/// UTC is assumed.
pub fn parse_time(value: &str) -> Option<i64> {
    let mut parts = value.split_whitespace();
    let stamp = parts.next()?;
    let zone = parts.next().unwrap_or("");
    let digits: String = stamp.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() < 4 {
        return None;
    }
    let piece = |from: usize, to: usize, fallback: i64| -> i64 {
        digits
            .get(from..to.min(digits.len()))
            .filter(|slice| !slice.is_empty())
            .and_then(|slice| slice.parse().ok())
            .unwrap_or(fallback)
    };
    let year = piece(0, 4, 1970);
    let month = piece(4, 6, 1).clamp(1, 12);
    let day = piece(6, 8, 1).clamp(1, 31);
    let hour = piece(8, 10, 0).clamp(0, 23);
    let minute = piece(10, 12, 0).clamp(0, 59);
    let second = piece(12, 14, 0).clamp(0, 59);
    let offset = zone_offset(zone);
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

fn zone_offset(zone: &str) -> i64 {
    let bytes = zone.as_bytes();
    if bytes.len() < 5
        || !(bytes[0] == b'+' || bytes[0] == b'-')
        || !bytes[1..5].iter().all(u8::is_ascii_digit)
    {
        return 0;
    }
    let hours = i64::from(bytes[1] - b'0') * 10 + i64::from(bytes[2] - b'0');
    let minutes = i64::from(bytes[3] - b'0') * 10 + i64::from(bytes[4] - b'0');
    let sign = if bytes[0] == b'-' { -1 } else { 1 };
    sign * (hours * 3600 + minutes * 60)
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// ASCII-case-insensitive search, scanning in place. Every tag needle is
/// ASCII, so a byte scan is valid on UTF-8 and linear: the old version
/// lowercased the whole remainder on every call, which made a real 39 MB
/// guide take minutes instead of milliseconds.
fn find_ci(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    let hay = haystack.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() {
        return Some(from.min(hay.len()));
    }
    if from >= hay.len() || needle.len() > hay.len() - from {
        return None;
    }
    let first = needle[0];
    let last_start = hay.len() - needle.len();
    for start in from..=last_start {
        if hay[start].eq_ignore_ascii_case(&first)
            && hay[start..start + needle.len()]
                .iter()
                .zip(needle)
                .all(|(byte, wanted)| byte.eq_ignore_ascii_case(wanted))
        {
            return Some(start);
        }
    }
    None
}

/// End of an opening tag, skipping `>` inside quoted attribute values.
fn tag_end(text: &str, from: usize) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (offset, ch) in text[from..].char_indices() {
        match ch {
            '"' | '\'' => {
                if quote == Some(ch) {
                    quote = None;
                } else if quote.is_none() {
                    quote = Some(ch);
                }
            }
            '>' if quote.is_none() => return Some(from + offset + 1),
            _ => {}
        }
    }
    None
}

fn attribute(tag: &str, key: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{}=", key.to_ascii_lowercase());
    let mut from = 0;
    while let Some(position) = lower[from..].find(&needle) {
        let start = from + position + needle.len();
        let rest = &tag[start..];
        let (quote, skip) = match rest.chars().next() {
            Some('"') => ('"', 1),
            Some('\'') => ('\'', 1),
            _ => return None,
        };
        let value_start = start + skip;
        if let Some(end) = tag[value_start..].find(quote) {
            let value = &tag[value_start..value_start + end];
            if !value.is_empty() {
                return Some(decode_entities(value));
            }
            from = value_start + end + 1;
        } else {
            break;
        }
    }
    None
}

fn element_text(body: &str, name: &str) -> Option<String> {
    let open = format!("<{name}");
    let start = find_ci(body, &open, 0)?;
    let tag_end = tag_end(body, start + open.len())?;
    let close = format!("</{name}>");
    let end = find_ci(body, &close, tag_end)?;
    let raw = &body[tag_end..end];
    let text = raw.trim();
    if text.is_empty() {
        None
    } else {
        Some(decode_entities(text))
    }
}

pub fn decode_entities(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(position) = rest.find('&') {
        out.push_str(&rest[..position]);
        rest = &rest[position..];
        let end = rest.find(';').filter(|end| *end <= 10);
        match end {
            Some(end) => {
                let entity = &rest[1..end];
                let decoded = match entity {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                        u32::from_str_radix(&entity[2..], 16)
                            .ok()
                            .and_then(char::from_u32)
                    }
                    _ if entity.starts_with('#') => {
                        entity[1..].parse().ok().and_then(char::from_u32)
                    }
                    _ => None,
                };
                match decoded {
                    Some(ch) => {
                        out.push(ch);
                        rest = &rest[end + 1..];
                    }
                    None => {
                        out.push('&');
                        rest = &rest[1..];
                    }
                }
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUIDE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<tv>
  <channel id="one.tv"><display-name>One</display-name></channel>
  <programme start="20261222180000 +0000" stop="20261222190000 +0000" channel="one.tv">
    <title lang="en">Evening News &amp; Weather</title>
    <desc>Headlines, then the forecast.</desc>
  </programme>
  <programme start="20261222190000 +0000" stop="20261222200000 +0000" channel="one.tv">
    <title>Film Night</title>
  </programme>
  <programme start="20261222180000 +0100" stop="20261222190000 +0100" channel="two.tv">
    <title>Match of the Day</title>
  </programme>
  <programme start="20261223180000 +0000" channel="two.tv">
    <title>Tomorrow</title>
  </programme>
</tv>"#;

    fn at(text: &str) -> i64 {
        parse_time(text).unwrap()
    }

    #[test]
    fn time_stamps_parse_with_offsets_and_short_forms() {
        assert_eq!(at("19700101000000 +0000"), 0);
        assert_eq!(at("19700101010000 +0100"), 0);
        assert_eq!(at("19700101000000 -0500"), 5 * 3600);
        assert_eq!(
            at("20261222180000 +0000") - at("20261222170000 +0000"),
            3600
        );
        // A date prefix alone is midnight of that day.
        assert_eq!(at("19700102"), 86_400);
    }

    #[test]
    fn time_zone_parses_ascii_offsets_and_ignores_bad_ones() {
        assert_eq!(zone_offset("+0000"), 0);
        assert_eq!(zone_offset("+0530"), 5 * 3600 + 30 * 60);
        assert_eq!(zone_offset("-0500"), -5 * 3600);
        assert_eq!(zone_offset("+€ab"), 0);
        assert_eq!(zone_offset("+é12"), 0);
        assert_eq!(zone_offset("+12x4"), 0);
        assert_eq!(zone_offset("+12"), 0);
    }

    #[test]
    fn non_ascii_zone_does_not_panic_and_defaults_to_utc() {
        assert_eq!(
            parse_time("20261222180000 +€a"),
            parse_time("20261222180000 +0000")
        );
        assert_eq!(
            parse_time("20261222180000 +é12"),
            Some(at("20261222180000 +0000"))
        );
    }

    #[test]
    fn parses_and_filters_programmes() {
        let now = at("20261222181500 +0000");
        let all = parse(GUIDE, &[], now, 48 * 3600);
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].title, "Evening News & Weather");
        assert_eq!(all[0].desc, "Headlines, then the forecast.");
        assert_eq!(all[0].stop - all[0].start, 3600);

        let only_one = parse(GUIDE, &["ONE.TV".to_string()], now, 24 * 3600);
        assert_eq!(only_one.len(), 2);
        assert!(only_one.iter().all(|program| program.channel == "one.tv"));

        let near = parse(GUIDE, &[], now, 6 * 3600);
        assert_eq!(near.len(), 3, "tomorrow's programme is outside the horizon");
    }

    #[test]
    fn large_guide_parses_in_linear_time() {
        // 8000 programmes (~1.6 MB): the old quadratic find_ci copied the
        // whole tail per tag and would need minutes here.
        let mut guide = String::from(
            "<tv>\n<channel id=\"one.tv\"><display-name>One</display-name></channel>\n",
        );
        for index in 0..8000 {
            guide.push_str(&format!(
                "<programme start=\"20261222180000 +0000\" stop=\"20261222190000 +0000\" channel=\"one.tv\"><title>Show {index}</title></programme>\n"
            ));
        }
        let now = at("20261222181500 +0000");
        let started = std::time::Instant::now();
        let programs = parse(&guide, &["one.tv".to_string()], now, 6 * 3600);
        assert_eq!(programs.len(), 8000);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "parse took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn missing_stop_gets_an_hour_and_bad_entries_are_skipped() {
        let now = at("20261223175900 +0000");
        let programs = parse(GUIDE, &[], now, 2 * 3600);
        assert_eq!(programs.len(), 1);
        assert_eq!(programs[0].title, "Tomorrow");
        assert_eq!(programs[0].stop - programs[0].start, 3600);

        let broken = "<programme start=\"oops\" channel=\"x\"><title>Bad</title></programme>";
        assert!(parse(broken, &[], now, 3600).is_empty());
    }

    #[test]
    fn entities_decode() {
        assert_eq!(
            decode_entities("A &amp; B &#65; &#x42; &lt;tag&gt;"),
            "A & B A B <tag>"
        );
    }

    const CHANNELS: &str = r#"<tv>
  <channel id="one.tv"><display-name>One</display-name><display-name>One HD</display-name></channel>
  <channel id="sky.sports.f1"><display-name>Sky Sports F1</display-name></channel>
  <channel id="espn.us"><display-name>ESPN</display-name></channel>
</tv>"#;

    #[test]
    fn guide_channels_parse_their_ids_and_names() {
        let channels = parse_channels(CHANNELS);
        assert_eq!(channels.len(), 3);
        assert_eq!(channels[0].id, "one.tv");
        assert_eq!(channels[0].names, vec!["One", "One HD"]);
    }

    #[test]
    fn playlist_channels_link_by_id_then_name() {
        let guide = parse_channels(CHANNELS);
        let entries = vec![
            ("u1".to_string(), "UK: One FHD".to_string(), String::new()),
            ("u2".to_string(), "SkySp F1".to_string(), String::new()),
            (
                "u3".to_string(),
                "Anything".to_string(),
                "ONE.TV".to_string(),
            ),
            (
                "u4".to_string(),
                "Unrelated Channel".to_string(),
                String::new(),
            ),
        ];
        let links = resolve(&entries, &guide);
        assert_eq!(
            links,
            vec![
                ("u1".to_string(), "one.tv".to_string()),
                ("u2".to_string(), "sky.sports.f1".to_string()),
                ("u3".to_string(), "one.tv".to_string()),
            ],
            "shortened words only link when one guide channel fits; unknown names stay unlinked"
        );
    }

    #[test]
    fn shortened_words_link_a_unique_guide_channel() {
        let guide = vec![GuideChannel {
            id: "sky.golf".to_string(),
            names: vec!["Sky Sports Golf".to_string()],
        }];
        let links = resolve(
            &[("u".to_string(), "SkySp Golf HD".to_string(), String::new())],
            &guide,
        );
        assert_eq!(links, vec![("u".to_string(), "sky.golf".to_string())]);
    }

    #[test]
    fn fuzzy_fallback_links_near_identical_names() {
        let guide = vec![
            GuideChannel {
                id: "bbc.one".to_string(),
                names: vec!["BBC One".to_string()],
            },
            GuideChannel {
                id: "bbc.two".to_string(),
                names: vec!["BBC Two".to_string()],
            },
            GuideChannel {
                id: "sky.sports.news".to_string(),
                names: vec!["Sports News".to_string()],
            },
        ];
        let links = resolve(
            &[
                // Quality suffix dropped -> fuzzy match BBC One.
                ("u1".to_string(), "BBC One HD".to_string(), String::new()),
                // Transposition tolerated -> fuzzy match Sports News.
                ("u2".to_string(), "Sprots News".to_string(), String::new()),
                // Unrelated -> stays unlinked.
                ("u3".to_string(), "Totally Different Channel".to_string(), String::new()),
            ],
            &guide,
        );
        let links: std::collections::HashMap<String, String> =
            links.into_iter().collect();
        assert_eq!(links.get("u1"), Some(&"bbc.one".to_string()));
        assert_eq!(
            links.get("u2"),
            Some(&"sky.sports.news".to_string())
        );
        assert_eq!(links.get("u3"), None);
    }

    #[test]
    fn fuzzy_fallback_picks_the_best_scoring_guide_channel() {
        let guide = vec![GuideChannel {
            id: "bbc.one".to_string(),
            names: vec!["BBC One".to_string()],
        }];
        // "BBC 1" has a digit where "One" has letters; words_fit rejects it,
        // but the fuzzy floor links it anyway.
        let links = resolve(
            &[("u1".to_string(), "BBC 1".to_string(), String::new())],
            &guide,
        );
        assert_eq!(links, vec![("u1".to_string(), "bbc.one".to_string())]);
    }
}
