//! Matching live sports games to the IPTV channels showing them.
//!
//! A playlist's channel names and the guide's programme titles carry the game
//! in their own words ("NBA 01: Lakers @ Celtics", "Sky Sports Football" with
//! "Arsenal v Chelsea"): two teams named, often abbreviated. The matcher
//! folds both sides to plain words, expands a team's ways of being written
//! and asks for both teams before it suggests a channel, so a channel named
//! after one team alone is never offered as the game's.

use crate::text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub key: String,
    pub home: String,
    pub away: String,
    pub home_abbr: String,
    pub away_abbr: String,
    pub sport: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelLine {
    pub name: String,
    pub program: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub key: String,
    pub channel: usize,
    pub score: i32,
}

/// Events as tab separated lines: `key home away homeAbbr awayAbbr sport`.
pub fn parse_events(lines: &str) -> Vec<Event> {
    lines
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() < 6 || fields[0].trim().is_empty() {
                return None;
            }
            Some(Event {
                key: fields[0].trim().to_string(),
                home: fields[1].trim().to_string(),
                away: fields[2].trim().to_string(),
                home_abbr: fields[3].trim().to_string(),
                away_abbr: fields[4].trim().to_string(),
                sport: fields[5].trim().to_lowercase(),
            })
        })
        .collect()
}

/// Channels as tab separated lines: `name program`.
pub fn parse_channels(lines: &str) -> Vec<ChannelLine> {
    lines
        .lines()
        .filter_map(|line| {
            let (name, program) = line.split_once('\t').unwrap_or((line, ""));
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            Some(ChannelLine {
                name: name.to_string(),
                program: program.trim().to_string(),
            })
        })
        .collect()
}

/// The best channels per event, as `key<TAB>channelIndex<TAB>score` lines.
pub fn to_lines(matches: &[Match]) -> String {
    matches
        .iter()
        .map(|m| format!("{}\t{}\t{}", m.key, m.channel, m.score))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Match every event against every channel, keeping up to three channels
/// per event with a real signal (score 40+), best first.
pub fn match_events(events: &[Event], channels: &[ChannelLine]) -> Vec<Match> {
    let prepared: Vec<PreparedChannel> = channels.iter().map(PreparedChannel::new).collect();
    let mut out = Vec::new();
    for event in events {
        let home = team_phrases(&event.home, &event.home_abbr);
        let away = team_phrases(&event.away, &event.away_abbr);
        if home.is_empty() || away.is_empty() {
            continue;
        }
        let mut found: Vec<(usize, i32)> = Vec::new();
        for (index, channel) in prepared.iter().enumerate() {
            let score = channel.score(event, &home, &away);
            if score >= 40 {
                found.push((index, score));
            }
        }
        found.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (index, score) in found.into_iter().take(3) {
            out.push(Match {
                key: event.key.clone(),
                channel: index,
                score,
            });
        }
    }
    out
}

struct PreparedChannel {
    name: String,
    program: String,
}

impl PreparedChannel {
    fn new(line: &ChannelLine) -> Self {
        PreparedChannel {
            name: format!(" {} ", text::channel_key(&line.name)),
            program: format!(" {} ", text::fold(&line.program)),
        }
    }

    fn score(&self, event: &Event, home: &[String], away: &[String]) -> i32 {
        let home_here = best_phrase(&self.name, home);
        let away_here = best_phrase(&self.name, away);
        let mut score = if let (Some(h), Some(a)) = (home_here, away_here) {
            let mut score = 100;
            if pair(&self.name, h, a) || pair(&self.name, a, h) {
                score += 10;
            }
            score
        } else if best_phrase(&self.program, home).is_some() && best_phrase(&self.program, away).is_some() {
            80
        } else {
            0
        };
        if score < 90 && (abbr_pair(&self.name, event) || abbr_pair(&self.program, event)) {
            score = 90;
        }
        // Both teams named: the sport's own words rank the channels of the
        // right sport above a same-named team's channel from another one.
        if score >= 80 && names_sport(&self.name, &event.sport) {
            score += 5;
        }
        score
    }
}

/// The longest of `phrases` in an already padded text.
fn best_phrase<'a>(text: &str, phrases: &'a [String]) -> Option<&'a str> {
    phrases
        .iter()
        .filter(|phrase| text::has_phrase(text, phrase))
        .max_by_key(|phrase| phrase.len())
        .map(String::as_str)
}

/// The words many clubs share: alone they would name the wrong team.
const GENERIC: &[&str] = &[
    "united", "city", "town", "county", "albion", "rovers", "wanderers", "athletic", "rangers",
    "hotspur", "wednesday", "forest", "sporting", "club", "real", "atletico", "athletico",
    "olympique", "dynamo", "dinamo", "milan", "inter",
];

const CLUB_WORDS: &[&str] = &["fc", "afc", "cf", "sc", "ac", "the", "de", "of"];

/// Names a team goes by in channel names and guide titles.
fn team_phrases(name: &str, abbreviation: &str) -> Vec<String> {
    let folded = text::fold(name);
    let mut out: Vec<String> = Vec::new();
    if folded.len() >= 3 {
        out.push(folded.clone());
    }
    let words: Vec<&str> = folded.split_whitespace().collect();
    let without_club: Vec<&str> = words.iter().copied().filter(|w| !CLUB_WORDS.contains(w)).collect();
    if without_club != words && without_club.join(" ").len() >= 3 {
        out.push(without_club.join(" "));
    }
    for word in &words {
        if word.len() >= 4 && !GENERIC.contains(word) && !CLUB_WORDS.contains(word) {
            out.push((*word).to_string());
        }
    }
    for alias in aliases(&folded) {
        out.push(alias.to_string());
    }
    let abbreviation = abbreviation.trim().to_lowercase();
    if abbreviation.len() >= 2 {
        out.push(abbreviation);
    }
    out.sort();
    out.dedup();
    out
}

/// The common ways a club is written short, by its folded full name.
fn aliases(name: &str) -> &'static [&'static str] {
    match name {
        "manchester united" => &["man utd", "man united", "man u"],
        "manchester city" => &["man city"],
        "tottenham hotspur" => &["spurs", "tottenham"],
        "wolverhampton wanderers" => &["wolves"],
        "brighton hove albion" | "brighton and hove albion" => &["brighton"],
        "nottingham forest" => &["nottm forest", "notts forest"],
        "paris saint germain" => &["psg", "paris sg"],
        "internazionale" => &["inter milan"],
        "afc bournemouth" => &["bournemouth"],
        "west ham united" => &["west ham"],
        "queens park rangers" => &["qpr"],
        "sheffield united" => &["sheff utd"],
        "sheffield wednesday" => &["sheff wed"],
        "bayern munich" => &["bayern"],
        "borussia dortmund" => &["dortmund"],
        "west bromwich albion" => &["west brom"],
        _ => &[],
    }
}

/// Whether two phrases stand next to each other as a fixture, with only a
/// versus word (or nothing) between them.
fn pair(text: &str, first: &str, second: &str) -> bool {
    let mut from = 0;
    while let Some(position) = text[from..].find(first) {
        let after = &text[from + position + first.len()..];
        if let Some(other) = after.find(second) {
            let between = after[..other].trim();
            let words: Vec<&str> = between.split_whitespace().collect();
            if words.len() <= 2 && words.iter().all(|word| VERSUS.contains(word)) {
                return true;
            }
        }
        from += position + 1;
        if from >= text.len() {
            break;
        }
    }
    false
}

const VERSUS: &[&str] = &["", "v", "vs", "versus", "x", "at", "gegen", "contra", "contre"];

/// The sport's own words in a channel name, for a one-team suggestion.
fn names_sport(name: &str, sport: &str) -> bool {
    let words: &[&str] = match sport {
        "soccer" | "football" => &["soccer", "football", "futbol", "premier", "liga", "serie", "bundesliga", "ligue", "mls"],
        "basketball" => &["basketball", "nba", "wnba", "ncaa"],
        "hockey" => &["hockey", "nhl"],
        "baseball" => &["baseball", "mlb"],
        "american-football" | "nfl" => &["nfl", "football"],
        "rugby" => &["rugby", "nrl"],
        "tennis" => &["tennis", "atp", "wta"],
        "cricket" => &["cricket"],
        "mma" | "ufc" => &["ufc", "mma", "fight"],
        _ => &[],
    };
    words.iter().any(|word| text::has_phrase(name, word))
}

/// Abbreviations as providers and ESPN write them differently ("WAS" / "WSH").
const ABBR_GROUPS: &[&[&str]] = &[
    &["WSH", "WAS"],
    &["GSW", "GS"],
    &["NOP", "NO"],
    &["NYK", "NY"],
    &["SAS", "SA"],
    &["UTA", "UTAH"],
    &["PHX", "PHO"],
    &["BKN", "BRK"],
    &["JAX", "JAC"],
    &["LVR", "LV"],
    &["VEG", "VGK"],
    &["NWE", "NE"],
    &["GNB", "GB"],
    &["SFO", "SF"],
    &["TAM", "TB"],
    &["KCC", "KC"],
    &["NJD", "NJ"],
    &["SJS", "SJ"],
    &["MON", "MTL"],
    &["CAL", "CGY"],
    &["NAS", "NSH"],
    &["CLB", "CBJ"],
    &["CWS", "CHW"],
    &["SDP", "SD"],
    &["AZ", "ARI"],
];

fn abbr_variants(code: &str) -> Vec<String> {
    let upper = code.trim().to_uppercase();
    if upper.len() < 2 {
        return Vec::new();
    }
    let mut out = vec![upper.clone()];
    for group in ABBR_GROUPS {
        if group.contains(&upper.as_str()) {
            for other in group.iter() {
                if !out.iter().any(|x| x == other) {
                    out.push((*other).to_string());
                }
            }
        }
    }
    out
}

/// A channel named after the game in team codes: "LAL @ BOS", "WAS vs WSH".
fn abbr_pair(name: &str, event: &Event) -> bool {
    let home = abbr_variants(&event.home_abbr);
    let away = abbr_variants(&event.away_abbr);
    for h in &home {
        for a in &away {
            let h = h.to_lowercase();
            let a = a.to_lowercase();
            if code_pair(name, &h, &a) || code_pair(name, &a, &h) {
                return true;
            }
        }
    }
    false
}

/// Both codes next to each other as whole words, in any fixture form.
fn code_pair(text: &str, x: &str, y: &str) -> bool {
    [
        format!(" {x} {y} "),
        format!(" {x} v {y} "),
        format!(" {x} vs {y} "),
        format!(" {x} at {y} "),
    ]
    .iter()
    .any(|pattern| text.contains(pattern))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(home: &str, away: &str, home_abbr: &str, away_abbr: &str, sport: &str) -> Event {
        Event {
            key: "game".into(),
            home: home.into(),
            away: away.into(),
            home_abbr: home_abbr.into(),
            away_abbr: away_abbr.into(),
            sport: sport.into(),
        }
    }

    fn channel(name: &str, program: &str) -> ChannelLine {
        ChannelLine {
            name: name.into(),
            program: program.into(),
        }
    }

    #[test]
    fn an_event_channel_named_after_the_teams_matches() {
        let events = vec![event("Los Angeles Lakers", "Boston Celtics", "LAL", "BOS", "basketball")];
        let channels = vec![
            channel("US: ESPN", "SportsCenter"),
            channel("NBA 01: Los Angeles Lakers @ Boston Celtics", ""),
        ];
        let matches = match_events(&events, &channels);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].channel, 1);
        assert!(matches[0].score >= 100);
    }

    #[test]
    fn a_guide_title_names_both_teams() {
        let events = vec![event("Arsenal", "Chelsea", "ARS", "CHE", "soccer")];
        let channels = vec![
            channel("UK: Sky Sports Premier League HD", "Arsenal v Chelsea"),
            channel("UK: Sky Sports News", "Transfer talk"),
        ];
        let matches = match_events(&events, &channels);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].channel, 0);
    }

    #[test]
    fn abbreviation_pairs_match_across_spellings() {
        let events = vec![event("Washington Wizards", "Boston Celtics", "WAS", "BOS", "basketball")];
        let channels = vec![channel("US: NBA League Pass 1", "WSH @ BOS")];
        assert!(match_events(&events, &channels).iter().any(|m| m.channel == 0));
    }

    #[test]
    fn one_team_alone_is_not_enough() {
        let events = vec![event("Newcastle United", "Manchester United", "NEW", "MUN", "soccer")];
        let channels = vec![
            channel("UK: Sky Sports Premier League", "Newcastle v Brighton"),
            channel("UK: MUTV", "Manchester United classics"),
        ];
        assert!(match_events(&events, &channels).is_empty());
    }

    #[test]
    fn channel_and_event_lines_round_trip() {
        let events = parse_events("k1\tArsenal\tChelsea\tARS\tCHE\tsoccer\nbroken\n");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].home, "Arsenal");
        let channels = parse_channels("Sky Sports 1\tArsenal v Chelsea\n\n");
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].program, "Arsenal v Chelsea");
        let matches = match_events(&events, &channels);
        assert!(to_lines(&matches).starts_with("k1\t0\t"));
    }
}
