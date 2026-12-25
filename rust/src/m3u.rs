//! M3U / M3U8 playlist parsing for the IPTV screen.
//!
//! IPTV providers hand out long M3U files: an `#EXTINF` line with attributes
//! (`group-title`, `tvg-logo`, `tvg-id`, `catchup`, ...) followed by the
//! stream URL. The `#EXTM3U` header can name the TV guide itself
//! (`url-tvg` / `x-tvg-url`) and set catch-up defaults. `#EXTGRP`,
//! `#EXTVLCOPT` and `#KODIPROP` lines carry the rest of an entry's metadata.
//!
//! The parser never fails: bad or half-written entries are skipped.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub name: String,
    pub group: String,
    pub logo: String,
    pub id: String,
    pub url: String,
    pub tvg_name: String,
    pub country: String,
    pub language: String,
    pub shift: String,
    pub number: String,
    /// "live", "movie" or "series", from the link's shape and the title.
    pub kind: String,
    pub user_agent: String,
    pub referrer: String,
    /// Catch-up depth in days, when the playlist advertises one.
    pub catchup_days: Option<u32>,
    /// The `catchup-source` URL template, placeholders (`${start}`, `${end}`,
    /// `${offset}`) left unsubstituted. `catchup_source.is_some()` means the
    /// channel supports catch-up; `catchup_days` gives the depth when
    /// advertised.
    pub catchup_source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Playlist {
    pub channels: Vec<Channel>,
    /// The TV guides named by the `#EXTM3U` line, in order, without repeats.
    pub guides: Vec<String>,
}

struct Pending {
    name: String,
    attrs: HashMap<String, String>,
    user_agent: String,
    referrer: String,
}

/// Parse a playlist. Never fails: bad or half-written entries are skipped.
pub fn parse(text: &str) -> Playlist {
    let mut playlist = Playlist::default();
    let mut pending: Option<Pending> = None;
    let mut last_group = String::new();
    let mut headers = (String::new(), String::new()); // User-Agent, Referer of the pending entry

    for raw in text.lines() {
        let line = raw.trim_start_matches('\u{feff}').trim();
        if line.is_empty() {
            continue;
        }
        let upper = line.to_ascii_uppercase();

        if upper.starts_with("#EXTM3U") {
            playlist.guides = guide_urls(&attributes(line));
        } else if upper.starts_with("#EXTINF") {
            if pending.is_some() {
                // The previous entry had no link: drop its stream headers too.
                headers = (String::new(), String::new());
            }
            let (meta, title) = split_extinf(line);
            let attrs = attributes(meta);
            let name = if title.is_empty() {
                attrs.get("tvg-name").cloned().unwrap_or_default()
            } else {
                title
            };
            let user_agent = attrs
                .get("http-user-agent")
                .or_else(|| attrs.get("user-agent"))
                .cloned()
                .unwrap_or_default();
            let referrer = attrs
                .get("http-referrer")
                .or_else(|| attrs.get("http-referer"))
                .cloned()
                .unwrap_or_default();
            pending = Some(Pending {
                name,
                attrs,
                user_agent,
                referrer,
            });
        } else if upper.starts_with("#EXTGRP:") {
            let group = line["#EXTGRP:".len()..].trim();
            if !group.is_empty() {
                last_group = group.to_string();
                if let Some(entry) = pending.as_mut() {
                    entry
                        .attrs
                        .insert("group-title".to_string(), group.to_string());
                }
            }
        } else if upper.starts_with("#EXTVLCOPT:") {
            note_option(&line["#EXTVLCOPT:".len()..], &mut headers);
        } else if upper.starts_with("#KODIPROP:") {
            note_kodi_prop(&line["#KODIPROP:".len()..], &mut headers);
        } else if upper.starts_with("#EXTHTTP:") {
            for (key, value) in json_pairs(&line["#EXTHTTP:".len()..]) {
                note_header(&key, &value, &mut headers);
            }
        } else if line.starts_with('#') {
            // Comments and directives the launcher doesn't act on.
            continue;
        } else if is_stream_url(line) {
            // A bare URL list (no #EXTINF) still becomes playable channels.
            let entry = pending.take().unwrap_or_else(|| Pending {
                name: format!("Channel {}", playlist.channels.len() + 1),
                attrs: HashMap::new(),
                user_agent: String::new(),
                referrer: String::new(),
            });
            let group = entry
                .attrs
                .get("group-title")
                .map(|group| group.trim())
                .filter(|group| !group.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if last_group.is_empty() {
                        "Other".to_string()
                    } else {
                        last_group.clone()
                    }
                });
            let id = entry.attrs.get("tvg-id").cloned().unwrap_or_default();
            let country = entry
                .attrs
                .get("tvg-country")
                .or_else(|| entry.attrs.get("tvg-country-code"))
                .cloned()
                .unwrap_or_default();
            let user_agent = if !entry.user_agent.is_empty() {
                entry.user_agent.clone()
            } else {
                headers.0.clone()
            };
            let referrer = if !entry.referrer.is_empty() {
                entry.referrer.clone()
            } else {
                headers.1.clone()
            };
            let name = if entry.name.is_empty() {
                format!("Channel {}", playlist.channels.len() + 1)
            } else {
                entry.name
            };
            playlist.channels.push(Channel {
                group,
                logo: entry.attrs.get("tvg-logo").cloned().unwrap_or_default(),
                id,
                url: line.to_string(),
                tvg_name: entry.attrs.get("tvg-name").cloned().unwrap_or_default(),
                country,
                language: entry.attrs.get("tvg-language").cloned().unwrap_or_default(),
                shift: entry.attrs.get("tvg-shift").cloned().unwrap_or_default(),
                number: entry.attrs.get("tvg-chno").cloned().unwrap_or_default(),
                kind: classify(line, &name).to_string(),
                user_agent,
                referrer,
                catchup_days: catchup_days(&entry.attrs),
                catchup_source: entry
                    .attrs
                    .get("catchup-source")
                    .filter(|source| !source.is_empty())
                    .cloned(),
                name,
            });
            headers = (String::new(), String::new());
        }
    }

    playlist
}

/// The leading digits of `catchup-days`; failing that, a `catchup` attribute
/// that is a bare integer above 1 (some playlists put the depth there instead
/// of a flag).
fn catchup_days(attrs: &HashMap<String, String>) -> Option<u32> {
    let advertised = attrs.get("catchup-days").and_then(|value| {
        let value = value.trim();
        let end = value
            .find(|ch: char| !ch.is_ascii_digit())
            .unwrap_or(value.len());
        value[..end].parse::<u32>().ok()
    });
    advertised.or_else(|| {
        attrs
            .get("catchup")?
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|&days| days > 1)
    })
}

/// `#EXTINF:-1 key="v, w" …,Display Name` - the title starts after the first
/// comma outside quotes. Unbalanced quotes fall back to the last comma.
fn split_extinf(line: &str) -> (&str, String) {
    let mut quoted = false;
    for (index, ch) in line.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                let title = line[index + 1..].trim().to_string();
                return (&line[..index], title);
            }
            _ => {}
        }
    }
    match line.rfind(',') {
        Some(index) => (&line[..index], line[index + 1..].trim().to_string()),
        None => (line, String::new()),
    }
}

/// A line's `key="value"` attributes, keys lower-cased.
fn attributes(line: &str) -> HashMap<String, String> {
    let bytes = line.as_bytes();
    let mut out = HashMap::new();
    let mut from = 0;
    while from + 1 < bytes.len() {
        let Some(offset) = find_bytes(bytes, b"=\"", from) else {
            break;
        };
        let mut start = offset;
        while start > from && is_key_byte(bytes[start - 1]) {
            start -= 1;
        }
        if start == offset {
            from = offset + 1;
            continue;
        }
        let Some(end_offset) = line[offset + 2..].find('"') else {
            break;
        };
        let end = offset + 2 + end_offset;
        out.insert(
            line[start..offset].to_ascii_lowercase(),
            line[offset + 2..end].to_string(),
        );
        from = end + 1;
    }
    out
}

fn find_bytes(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from >= haystack.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|position| from + position)
}

fn is_key_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

/// The guides an `#EXTM3U` line names: `url-tvg`, `x-tvg-url` or `tvg-url`,
/// each one link or several separated by commas. Web links only, no repeats.
fn guide_urls(header: &HashMap<String, String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in ["url-tvg", "x-tvg-url", "tvg-url"] {
        let Some(value) = header.get(key) else {
            continue;
        };
        for part in value.split(',') {
            let part = part.trim();
            let lower = part.to_ascii_lowercase();
            if (lower.starts_with("http://") || lower.starts_with("https://"))
                && !out.iter().any(|url| url == part)
            {
                out.push(part.to_string());
            }
        }
    }
    out
}

fn note_option(option: &str, headers: &mut (String, String)) {
    let Some((key, value)) = option.split_once('=') else {
        return;
    };
    note_header(key, value, headers);
}

fn note_header(key: &str, value: &str, headers: &mut (String, String)) {
    let value = unquote(value);
    if value.is_empty() {
        return;
    }
    match key.trim().to_ascii_lowercase().as_str() {
        "http-user-agent" | "user-agent" | "useragent" => headers.0 = value,
        "http-referrer" | "http-referer" | "referrer" | "referer" => headers.1 = value,
        _ => {}
    }
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    let value = value
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .or_else(|| {
            value
                .strip_prefix('\'')
                .and_then(|inner| inner.strip_suffix('\''))
        })
        .unwrap_or(value);
    value.trim().to_string()
}

fn note_kodi_prop(prop: &str, headers: &mut (String, String)) {
    let Some((key, value)) = prop.split_once('=') else {
        return;
    };
    let key = key.trim().to_ascii_lowercase();
    if !key.ends_with("_headers") {
        return;
    }
    for pair in value.split('&') {
        if let Some((name, header_value)) = pair.split_once('=') {
            note_header(name, header_value, headers);
        }
    }
}

/// `#EXTHTTP:{"User-Agent":"…","Referer":"…"}` without a JSON dependency:
/// reads `"key": "value"` pairs and ignores the rest.
fn json_pairs(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = raw;
    while let Some(key_start) = rest.find('"') {
        let after_key = &rest[key_start + 1..];
        let Some(key_end) = after_key.find('"') else {
            break;
        };
        let key = &after_key[..key_end];
        let tail = &after_key[key_end + 1..];
        let Some(colon) = tail.find(':') else {
            break;
        };
        let after_colon = tail[colon + 1..].trim_start();
        let Some(value_start) = after_colon.find('"') else {
            break;
        };
        let after_quote = &after_colon[value_start + 1..];
        let Some(value_end) = after_quote.find('"') else {
            break;
        };
        out.push((key.to_string(), after_quote[..value_end].to_string()));
        rest = &after_quote[value_end + 1..];
    }
    out
}

fn is_stream_url(line: &str) -> bool {
    line.contains("://")
}

/// The tab a link belongs to: Xtream movie/series folders and video file
/// extensions are on demand, everything else is live TV.
fn classify(url: &str, name: &str) -> &'static str {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    let query = url
        .split_once('?')
        .map(|(_, rest)| rest.to_ascii_lowercase())
        .unwrap_or_default();
    let extension = path
        .rsplit('/')
        .next()
        .unwrap_or("")
        .rsplit('.')
        .next()
        .unwrap_or("");
    let movie_extension = matches!(
        extension,
        "mp4" | "mkv" | "avi" | "mov" | "m4v" | "wmv" | "flv" | "webm" | "mpg" | "mpeg"
    );
    if query.contains("type=series") || path.contains("/series/") {
        return "series";
    }
    if path.contains("/movie/")
        || query.contains("type=movie")
        || query.contains("type=vod")
        || movie_extension
    {
        return "movie";
    }
    if has_episode_marker(name) {
        return "series";
    }
    "live"
}

/// "S01E02", "S1 E2" or "1x02" in a title.
fn has_episode_marker(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b's' && index + 1 < bytes.len() && bytes[index + 1].is_ascii_digit() {
            let mut end = index + 1;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            while end < bytes.len() && bytes[end] == b' ' {
                end += 1;
            }
            if end < bytes.len()
                && bytes[end] == b'e'
                && end + 1 < bytes.len()
                && bytes[end + 1].is_ascii_digit()
            {
                return true;
            }
        }
        if bytes[index].is_ascii_digit() {
            let mut end = index;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end < bytes.len()
                && bytes[end] == b'x'
                && end + 1 < bytes.len()
                && bytes[end + 1].is_ascii_digit()
            {
                return true;
            }
        }
        index += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYLIST: &str = r#"#EXTM3U url-tvg="https://guide.example/one.xml, https://guide.example/two.xml"
#EXTINF:-1 tvg-id="one" tvg-logo="https://img.example/one.png" tvg-name="World One HD" tvg-country="UK" tvg-language="English" tvg-chno="101" group-title="News",World One
http://streams.example/one.m3u8
#EXTINF:-1 group-title="Sports",Stadium Live
https://streams.example/stadium.m3u8
#EXTINF:-1,Solo Channel
rtsp://streams.example/solo
#EXTINF:-1 tvg-id="film" group-title="Movies",A Film
http://streams.example/movie/film.mp4
"#;

    #[test]
    fn parses_names_groups_logos_urls_and_metadata() {
        let playlist = parse(PLAYLIST);
        let channels = &playlist.channels;
        assert_eq!(channels.len(), 4);
        assert_eq!(channels[0].name, "World One");
        assert_eq!(channels[0].group, "News");
        assert_eq!(channels[0].logo, "https://img.example/one.png");
        assert_eq!(channels[0].id, "one");
        assert_eq!(channels[0].tvg_name, "World One HD");
        assert_eq!(channels[0].country, "UK");
        assert_eq!(channels[0].language, "English");
        assert_eq!(channels[0].number, "101");
        assert_eq!(channels[0].url, "http://streams.example/one.m3u8");
        assert_eq!(channels[0].kind, "live");
        assert_eq!(channels[1].group, "Sports");
        assert_eq!(channels[2].url, "rtsp://streams.example/solo");
        assert_eq!(channels[3].kind, "movie");
    }

    #[test]
    fn the_header_names_the_guides() {
        let playlist = parse(PLAYLIST);
        assert_eq!(
            playlist.guides,
            vec![
                "https://guide.example/one.xml",
                "https://guide.example/two.xml"
            ]
        );
    }

    #[test]
    fn a_comma_inside_an_attribute_does_not_end_the_title() {
        let text = "#EXTM3U\n#EXTINF:-1 tvg-name=\"News, Weather\" group-title=\"Info\",Real Title\nhttp://example/x\n";
        let playlist = parse(text);
        assert_eq!(playlist.channels[0].name, "Real Title");
        assert_eq!(playlist.channels[0].tvg_name, "News, Weather");
    }

    #[test]
    fn a_missing_title_falls_back_to_the_tvg_name() {
        let text = "#EXTM3U\n#EXTINF:-1 tvg-name=\"From Metadata\"\nhttp://example/x\n";
        assert_eq!(parse(text).channels[0].name, "From Metadata");
    }

    #[test]
    fn bare_url_lists_become_channels() {
        let channels =
            parse("#EXTM3U\nhttp://example/one.m3u8\nhttp://example/two.m3u8\n").channels;
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].name, "Channel 1");
        assert_eq!(channels[1].group, "Other");
    }

    #[test]
    fn extgrp_sets_the_group_for_following_entries() {
        let text = "#EXTM3U\n#EXTGRP:Kids\n#EXTINF:-1,Cartoon\nhttp://example/c\n#EXTINF:-1,Next\nhttp://example/n\n";
        let channels = parse(text).channels;
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].group, "Kids");
        assert_eq!(channels[1].group, "Kids");
    }

    #[test]
    fn vlc_options_and_kodi_props_become_stream_headers() {
        let text = "#EXTM3U\n#EXTINF:-1,With Headers\n#EXTVLCOPT:http-user-agent=TV Agent\n#EXTVLCOPT:http-referrer=http://portal.example/\n#KODIPROP:inputstream.adaptive.stream_headers=Origin=https://portal.example&User-Agent=Kodi Agent\nhttp://example/x\n";
        let channel = &parse(text).channels[0];
        // #KODIPROP comes last and wins over the VLC option.
        assert_eq!(channel.user_agent, "Kodi Agent");
        assert_eq!(channel.referrer, "http://portal.example/");
    }

    #[test]
    fn broken_entries_are_skipped() {
        let channels =
            parse("#EXTM3U\n#EXTINF:-1,No URL\n#EXTINF:-1,Good\nhttp://example/ok\nnot-a-url\n")
                .channels;
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].name, "Good");
    }

    #[test]
    fn a_bom_does_not_hide_the_first_line() {
        let playlist = parse(
            "\u{feff}#EXTM3U url-tvg=\"https://guide.example/x.xml\"\n#EXTINF:-1,One\nhttp://example/1\n",
        );
        assert_eq!(playlist.guides.len(), 1);
        assert_eq!(playlist.channels.len(), 1);
    }

    #[test]
    fn series_links_and_titles_are_recognised() {
        let text = "#EXTM3U\n#EXTINF:-1,Show S02E04\nhttp://example/live/1\n#EXTINF:-1,Episode\nhttp://example/series/2/3.mkv\n";
        let channels = parse(text).channels;
        assert_eq!(channels[0].kind, "series");
        assert_eq!(channels[1].kind, "series");
    }

    #[test]
    fn catchup_attributes_are_read_verbatim() {
        let text = "#EXTM3U\n#EXTINF:-1 catchup=\"1\" catchup-days=\"3\" catchup-source=\"http://example/c${start}+${end}\",Archive\nhttp://example/a\n#EXTINF:-1 catchup=\"7\",Depth In Flag\nhttp://example/b\n";
        let channels = parse(text).channels;
        assert_eq!(channels[0].catchup_days, Some(3));
        assert_eq!(
            channels[0].catchup_source.as_deref(),
            Some("http://example/c${start}+${end}")
        );
        assert_eq!(channels[1].catchup_days, Some(7));
        assert_eq!(channels[1].catchup_source, None);
    }

    #[test]
    fn a_missing_or_empty_logo_attribute_leaves_the_logo_empty() {
        let text = "#EXTM3U\n#EXTINF:-1,Plain\nhttp://example/p\n#EXTINF:-1 tvg-logo=\"\" tvg-id=\"blank\",Blank\nhttp://example/b\n";
        let channels = parse(text).channels;
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].logo, "");
        assert_eq!(channels[1].logo, "");
        // The empty value must not swallow the attribute after it.
        assert_eq!(channels[1].id, "blank");
    }

    #[test]
    fn channels_without_catchup_attributes_have_none() {
        let channel = &parse("#EXTM3U\n#EXTINF:-1,Plain\nhttp://example/p\n").channels[0];
        assert_eq!(channel.catchup_days, None);
        assert_eq!(channel.catchup_source, None);
    }
}
