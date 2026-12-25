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
    fold(value)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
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
        "uk" | "us"
            | "usa"
            | "ca"
            | "au"
            | "ie"
            | "de"
            | "fr"
            | "es"
            | "it"
            | "nl"
            | "pt"
            | "br"
            | "mx"
            | "tr"
            | "gr"
            | "pl"
            | "ru"
            | "in"
            | "pk"
            | "ph"
            | "za"
            | "nz"
            | "se"
            | "no"
            | "dk"
            | "fi"
            | "be"
            | "ch"
            | "at"
            | "cz"
            | "ro"
            | "hu"
            | "bg"
            | "hr"
            | "rs"
            | "si"
            | "sk"
            | "ua"
            | "ae"
            | "sa"
            | "qa"
            | "kw"
            | "eg"
            | "ma"
            | "ng"
            | "ke"
            | "il"
            | "jp"
            | "kr"
            | "cn"
            | "hk"
            | "tw"
            | "sg"
            | "my"
            | "id"
            | "th"
            | "vn"
            | "ar"
            | "cl"
            | "co"
            | "pe"
            | "en"
            | "ex"
            | "yu"
    )
}

fn is_quality_tag(word: &str) -> bool {
    matches!(
        word,
        "hd" | "fhd"
            | "uhd"
            | "sd"
            | "4k"
            | "8k"
            | "h264"
            | "h265"
            | "hevc"
            | "raw"
            | "vip"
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
        && query.split_whitespace().all(|word| {
            haystack
                .split_whitespace()
                .any(|candidate| fuzzy_word_ok(word, candidate))
        })
}

/// Jaro similarity of two strings. Characters match when they are equal and
/// within `floor(max(len1, len2) / 2) - 1` positions of each other; `t` is
/// half the number of transposed matching characters. Returns 0.0 when there
/// are no matches, 1.0 for identical strings.
///
/// This is the similarity (higher = more similar), not a distance.
pub fn jaro_similarity(a: &str, b: &str) -> f64 {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let len_a = a_chars.len();
    let len_b = b_chars.len();
    if len_a == 0 && len_b == 0 {
        return 1.0;
    }
    if len_a == 0 || len_b == 0 {
        return 0.0;
    }

    let match_window = len_a.max(len_b) / 2 - 1;
    let mut b_used = vec![false; len_b];
    // Matched (a_index, b_index) pairs, in the order a's characters are scanned.
    let mut matches: Vec<(usize, usize)> = Vec::new();
    for (i, &a_ch) in a_chars.iter().enumerate() {
        let start = i.saturating_sub(match_window);
        let end = (i + match_window).min(len_b - 1);
        for j in start..=end {
            if !b_used[j] && b_chars[j] == a_ch {
                b_used[j] = true;
                matches.push((i, j));
                break;
            }
        }
    }
    let m = matches.len();
    if m == 0 {
        return 0.0;
    }
    // Transpositions: matched characters that appear in a different relative
    // order in the two strings. Sort by b-index to get b's order, then count
    // how many a-indices are out of order.
    let mut by_b: Vec<(usize, usize)> = matches.clone();
    by_b.sort_by_key(|&(_, b_idx)| b_idx);
    let mut transpositions = 0usize;
    for k in 0..m {
        if matches[k].0 != by_b[k].0 {
            transpositions += 1;
        }
    }
    transpositions /= 2;

    let m = m as f64;
    (m / len_a as f64 + m / len_b as f64 + (m - transpositions as f64) / m) / 3.0
}

/// Jaro-Winkler similarity: Jaro similarity boosted for strings that share a
/// common prefix (up to 4 characters) by a scaling factor `p` (default 0.1).
/// Ideal for TV channel names that share leading network prefixes
/// ("BBC One" vs "BBC One HD", "Sky Sports F1" vs "Sky Sports F1 HD").
/// Returns 0.0..=1.0, higher = more similar.
pub fn jaro_winkler_similarity(a: &str, b: &str) -> f64 {
    const P: f64 = 0.1;
    const MAX_PREFIX: usize = 4;
    let sim_j = jaro_similarity(a, b);
    if sim_j == 0.0 {
        return 0.0;
    }
    let prefix = a
        .chars()
        .zip(b.chars())
        .take_while(|(x, y)| x == y)
        .count()
        .min(MAX_PREFIX) as f64;
    sim_j + prefix * P * (1.0 - sim_j)
}

/// Damerau-Levenshtein distance: like Levenshtein but an adjacent
/// transposition ("ab" ↔ "ba") costs one edit instead of two. Returns the
/// exact distance, capped at `bound + 1` once it must exceed `bound`.
pub fn damerau_levenshtein(a: &str, b: &str, bound: usize) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let len_a = a_chars.len();
    let len_b = b_chars.len();
    if len_a.abs_diff(len_b) > bound {
        return bound + 1;
    }
    // Three rows are needed: a transposition reaches two rows back
    // (d[i-2][j-2] in 1-indexed terms).
    let mut row_prev2: Vec<usize> = (0..=len_b).collect();
    let mut row_prev: Vec<usize> = (0..=len_b).collect();
    let mut row_curr: Vec<usize> = vec![0; len_b + 1];

    for i in 1..=len_a {
        row_curr[0] = i;
        let mut best = row_curr[0];
        for j in 1..=len_b {
            let cost = if a_chars[i - 1] == b_chars[j - 1] {
                0
            } else {
                1
            };
            row_curr[j] = (row_curr[j - 1] + 1)
                .min(row_prev[j] + 1)
                .min(row_prev[j - 1] + cost);
            // Adjacent transposition: a[i-2] == b[j-1] and a[i-1] == b[j-2].
            if i > 1
                && j > 1
                && a_chars[i - 2] == b_chars[j - 1]
                && a_chars[i - 1] == b_chars[j - 2]
            {
                row_curr[j] = row_curr[j].min(row_prev2[j - 2] + 1);
            }
            best = best.min(row_curr[j]);
        }
        if best > bound {
            return bound + 1;
        }
        // Rotate rows: prev2 <- prev <- curr (curr will be overwritten next).
        std::mem::swap(&mut row_prev2, &mut row_prev);
        std::mem::swap(&mut row_prev, &mut row_curr);
    }
    row_prev[len_b].min(bound + 1)
}

/// A confidence score for matching a playlist channel name against a guide
/// channel name, in 0..=100. Combines exact/compact equality, prefix-aware
/// Jaro-Winkler and transposition-tolerant Damerau-Levenshtein so that
/// "BBC One HD" matches "BBC One", "SkySp F1" matches "Sky Sports F1", and
/// "sprots news" matches "sports news".
pub fn fuzzy_channel_match(channel: &str, guide: &str) -> usize {
    let c = fold(channel);
    let g = fold(guide);
    if c.is_empty() || g.is_empty() {
        return 0;
    }
    if c == g {
        return 100;
    }
    // Same letters+digits (compact) is a strong structural match.
    if compact(&c) == compact(&g) {
        return 95;
    }
    let jw = jaro_winkler_similarity(&c, &g);
    let dl = damerau_levenshtein(&c, &g, 3);
    let dl_score = if dl == 0 {
        100
    } else if dl <= 1 {
        85
    } else if dl <= 2 {
        70
    } else if dl <= 3 {
        55
    } else {
        0
    };
    // Jaro-Winkler rewards shared prefixes; scale to 0..100.
    let jw_score = (jw * 100.0) as usize;
    dl_score.max(jw_score)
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
        assert!(fuzzy_query_matches(
            "Discovery Channel",
            "discovery channel"
        ));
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

    #[test]
    fn jaro_matches_identical_and_empty() {
        assert!((jaro_similarity("", "") - 1.0).abs() < f64::EPSILON);
        // "DIXON" vs "DICKSONX": D,I,O,N match (X is outside the window), 4
        // matches, no transpositions → (4/5 + 4/8 + 4/4)/3 ≈ 0.7667.
        assert!((jaro_similarity("DIXON", "DICKSONX") - 0.7667).abs() < 0.001);
        assert!((jaro_similarity("", "abc") - 0.0).abs() < f64::EPSILON);
        assert!((jaro_similarity("abc", "abc") - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn jaro_rewards_shared_prefix() {
        // Same Jaro base, but "martha"/"martha" shares a longer prefix than
        // "martha"/"marhta", so Winkler rates it higher.
        assert!(jaro_winkler_similarity("martha", "martha")
            > jaro_winkler_similarity("martha", "marhta"));
        assert!((jaro_winkler_similarity("BBC One", "BBC One") - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn damerau_counts_a_transposition_as_one() {
        // Levenshtein counts "sprots" <-> "sports" as 2 (delete+insert),
        // Damerau-Levenshtein counts it as 1 (swap).
        assert_eq!(damerau_levenshtein("sprots", "sports", 3), 1);
        assert_eq!(damerau_levenshtein("sports", "sports", 3), 0);
        assert_eq!(damerau_levenshtein("kitten", "sitting", 5), 3);
        assert_eq!(damerau_levenshtein("abc", "def", 1), 2); // over bound -> 2
    }

    #[test]
    fn fuzzy_channel_match_scores() {
        assert_eq!(fuzzy_channel_match("BBC One", "BBC One"), 100);
        // "hd" is a quality distinction: not exact, not compact-equal, but
        // Jaro-Winkler prefix bonus keeps the score high.
        assert!(fuzzy_channel_match("BBC One HD", "BBC One") > 90);
        assert!(fuzzy_channel_match("Sky Sports F1", "Sky Sports Formula 1") > 70);
        assert!(fuzzy_channel_match("sprots news", "sports news") > 70);
        assert_eq!(fuzzy_channel_match("", "news"), 0);
        assert_eq!(fuzzy_channel_match("news", ""), 0);
        assert_eq!(fuzzy_channel_match("Totally Unrelated", "news"), 0);
    }

    #[test]
    fn fuzzy_channel_match_prefix_bonus() {
        // Jaro-Winkler prefix bonus: "bbc world" vs "bbc news" outranks
        // a similarly-distant pair without a shared prefix.
        let with_prefix = fuzzy_channel_match("BBC World", "BBC News");
        let without_prefix = fuzzy_channel_match("CNN World", "BBC News");
        assert!(with_prefix > without_prefix);
    }
}
