//! Shared text folding for matching channel names across playlists and guides.
//!
//! IPTV providers write the same channel in many ways ("UK: Sky Sports F1 HD",
//! "|UK| SkySp F1", "Sky Sports Formula 1"). Folding to lower-case words with
//! accents and punctuation removed lets those compare equal.

/// Lower-case, accent-folded, punctuation as single spaces, trimmed.
pub fn fold(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut last_space = true;
    let mut previous: Option<char> = None;
    for ch in value.chars() {
        if ch == '\'' || ch == '\u{2019}' || ch == '\u{02bc}' {
            // An apostrophe joins its word: "Nott'm" reads as "nottm".
            previous = Some(ch);
            continue;
        }
        // Camel case is two words: "SkySp" reads as "sky sp".
        if ch.is_uppercase() && previous.is_some_and(|p| p.is_lowercase()) {
            out.push(' ');
            last_space = true;
        }
        previous = Some(ch);
        match ch {
            'ß' => {
                out.push_str("ss");
                last_space = false;
            }
            'æ' | 'Æ' => {
                out.push_str("ae");
                last_space = false;
            }
            'œ' | 'Œ' => {
                out.push_str("oe");
                last_space = false;
            }
            _ => match fold_char(ch) {
                Some(c) => {
                    out.push(c);
                    last_space = false;
                }
                None => {
                    if !last_space {
                        out.push(' ');
                        last_space = true;
                    }
                }
            },
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

fn fold_char(ch: char) -> Option<char> {
    // Accented capitals fold like their lower-case forms.
    let ch = if ch.is_ascii() {
        ch
    } else {
        ch.to_lowercase().next().unwrap_or(ch)
    };
    match ch {
        'a'..='z' | '0'..='9' | '+' => Some(ch),
        'A'..='Z' => Some(ch.to_ascii_lowercase()),
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => Some('a'),
        'ç' | 'ć' | 'č' => Some('c'),
        'ď' | 'đ' => Some('d'),
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => Some('e'),
        'ğ' | 'ģ' => Some('g'),
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' => Some('i'),
        'ł' | 'ļ' | 'ľ' => Some('l'),
        'ñ' | 'ń' | 'ň' => Some('n'),
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => Some('o'),
        'ŕ' | 'ř' => Some('r'),
        'ś' | 'š' | 'ş' | 'ș' => Some('s'),
        'ť' | 'ţ' | 'ț' => Some('t'),
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => Some('u'),
        'ý' | 'ÿ' => Some('y'),
        'ž' | 'ź' | 'ż' => Some('z'),
        _ => None,
    }
}

/// `fold` keeping only letters and digits: "Sky Sports 1 HD" -> "skysports1".
pub fn compact(value: &str) -> String {
    fold(value).chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// A channel name without the noise providers add around it: bracketed
/// notes, a leading country tag ("UK:", "|US|", "US -"), quality suffixes
/// ("FHD", "HD", "4K") and a trailing "VIP".
pub fn channel_key(name: &str) -> String {
    let folded = fold(&strip_brackets(name));
    let mut words: Vec<&str> = folded.split_whitespace().collect();
    if words.len() > 1 && is_country_tag(words[0]) {
        words.remove(0);
    }
    while words.len() > 1 && is_quality_tag(words[words.len() - 1]) {
        words.pop();
    }
    words.join(" ")
}

fn strip_brackets(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut depth = 0usize;
    for ch in value.chars() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn is_country_tag(word: &str) -> bool {
    matches!(
        word,
        "uk" | "us" | "usa" | "ca" | "au" | "ie" | "de" | "fr" | "es" | "it" | "nl" | "pt"
            | "br" | "mx" | "tr" | "gr" | "pl" | "ru" | "in" | "pk" | "ph" | "za" | "nz" | "se"
            | "no" | "dk" | "fi" | "be" | "ch" | "at" | "cz" | "ro" | "hu" | "bg" | "hr" | "rs"
            | "si" | "sk" | "ua" | "ae" | "sa" | "qa" | "kw" | "eg" | "ma" | "ng" | "ke" | "il"
            | "jp" | "kr" | "cn" | "hk" | "tw" | "sg" | "my" | "id" | "th" | "vn" | "ar" | "cl"
            | "co" | "pe" | "en" | "ex" | "yu"
    )
}

fn is_quality_tag(word: &str) -> bool {
    matches!(
        word,
        "hd" | "fhd" | "uhd" | "sd" | "4k" | "8k" | "h264" | "h265" | "hevc" | "raw" | "vip"
            | "backup"
    )
}

/// Whole-word test on an already folded, space separated text.
pub fn has_phrase(text: &str, phrase: &str) -> bool {
    let phrase = phrase.trim();
    if phrase.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(position) = text[from..].find(phrase) {
        let start = from + position;
        let end = start + phrase.len();
        let before_ok = start == 0 || !text.as_bytes()[start - 1].is_ascii_alphanumeric();
        let after_ok = end == text.len() || !text.as_bytes()[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
        if from >= text.len() {
            break;
        }
    }
    false
}

/// Levenshtein distance in chars, giving up once it must exceed `bound`: any
/// result above `bound` is reported as `bound + 1`.
fn edit_distance(a: &str, b: &str, bound: usize) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > bound {
        return bound + 1;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, &from) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        let mut best = row[0];
        for (j, &to) in b.iter().enumerate() {
            let substituted = diagonal + usize::from(from != to);
            diagonal = row[j + 1];
            row[j + 1] = substituted.min(row[j] + 1).min(diagonal + 1);
            best = best.min(row[j + 1]);
        }
        if best > bound {
            return bound + 1;
        }
    }
    row[b.len()].min(bound + 1)
}

/// Whether a typed word is close enough to a word of the haystack for TV
/// search: exact up to 3 letters, one edit up to 6, two beyond that. The
/// allowance follows the length of the folded query word.
pub fn fuzzy_word_ok(query_word: &str, haystack_word: &str) -> bool {
    let query = fold(query_word);
    let allowed = match query.chars().count() {
        0 => return false,
        1..=3 => 0,
        4..=6 => 1,
        _ => 2,
    };
    edit_distance(&query, &fold(haystack_word), allowed) <= allowed
}

/// Whether every word of `query` fuzzy-matches some word of `haystack`. An
/// empty query matches nothing.
pub fn fuzzy_query_matches(haystack: &str, query: &str) -> bool {
    let haystack = fold(haystack);
    let query = fold(query);
    !query.is_empty()
        && query
            .split_whitespace()
            .all(|word| haystack.split_whitespace().any(|candidate| fuzzy_word_ok(word, candidate)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_accents_punctuation_and_apostrophes() {
        assert_eq!(fold("Beşiktaş  &  Žalgiris!"), "besiktas zalgiris");
        assert_eq!(fold("Nott'm Forest"), "nottm forest");
        assert_eq!(fold("Weiß"), "weiss");
    }

    #[test]
    fn channel_keys_drop_tags_brackets_and_quality() {
        assert_eq!(channel_key("UK: Sky Sports F1 HD"), "sky sports f1");
        assert_eq!(channel_key("|US| ESPN (backup) 4K"), "espn");
        assert_eq!(channel_key("SkySp F1"), "sky sp f1");
        assert_eq!(channel_key("ESPN"), "espn", "a lone tag-like word stays");
    }

    #[test]
    fn compact_keeps_letters_and_digits() {
        assert_eq!(compact("Channel 4 +1"), "channel41");
    }

    #[test]
    fn phrases_match_whole_words_only() {
        assert!(has_phrase("nba 01 lakers @ celtics", "lakers"));
        assert!(!has_phrase("newcastle united", "castle"));
        assert!(!has_phrase("villareal", "villa"));
    }

    #[test]
    fn fuzzy_matches_exact_words() {
        assert!(fuzzy_query_matches("Discovery Channel", "discovery channel"));
        assert!(fuzzy_word_ok("bbc", "BBC"));
    }

    #[test]
    fn fuzzy_forgives_a_typo_in_a_long_word() {
        assert!(fuzzy_query_matches("Discovery Channel", "discovry"));
        assert!(!fuzzy_word_ok("sprots", "sports"), "a swap is two edits");
    }

    #[test]
    fn fuzzy_rejects_a_typo_in_a_short_word() {
        assert!(!fuzzy_word_ok("bbd", "bbc"));
        assert!(!fuzzy_query_matches("BBC One", "bbd"));
    }

    #[test]
    fn fuzzy_needs_every_query_word() {
        assert!(!fuzzy_query_matches("Sky Sports News", "sports cinema"));
        assert!(!fuzzy_query_matches("Sky Sports News", ""));
        assert!(!fuzzy_query_matches("Sky Sports News", " !? "));
    }

    #[test]
    fn fuzzy_folds_case_accents_and_punctuation() {
        assert!(fuzzy_query_matches("UK: Beşiktaş-TV!", "BESIKTAS, tv"));
    }
}
