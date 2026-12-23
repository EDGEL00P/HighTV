//! The RSS and podcast widgets' feeds: an RSS 2.0 / Atom title scanner and a
//! small per-URL cache refreshed off the UI thread. Only the feed name, the
//! newest item's title and the newest playable episode's title are read.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use hightv_core::xmltv::decode_entities;

use crate::home;

const TIMEOUT_SECS: u64 = 10;
/// Podcast feeds list every episode and routinely run to several MB.
const MAX_FEED_BYTES: u64 = 8 * 1024 * 1024;
const REFRESH: Duration = Duration::from_secs(15 * 60);
const RETRY: Duration = Duration::from_secs(60);
const TITLE_MAX: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feed {
    /// Empty when the feed does not name itself.
    pub title: String,
    pub latest: String,
    /// The first item with an audio or video enclosure (podcast feeds).
    pub episode: Option<String>,
}

/// What the card can show for one URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    Ready(Feed),
    Failed,
}

struct Entry {
    /// The last good result; a failed refresh keeps it.
    feed: Option<Feed>,
    failed: bool,
    inflight: bool,
    due: Instant,
}

static CACHE: LazyLock<Mutex<HashMap<String, Entry>>> = LazyLock::new(Mutex::default);

/// The position of the first `<name` start tag (not a longer tag name).
fn find_tag(xml: &str, name: &str) -> Option<usize> {
    let open = format!("<{name}");
    xml.match_indices(&open).map(|(at, _)| at).find(|at| {
        xml[at + open.len()..]
            .starts_with(|c: char| c == '>' || c == '/' || c.is_ascii_whitespace())
    })
}

/// The text of the first `<title>` element, unwrapped from CDATA or with its
/// entities decoded, whitespace collapsed.
fn first_title(xml: &str) -> Option<String> {
    let tag = &xml[find_tag(xml, "title")?..];
    let open = tag.find('>')?;
    if tag[..open].ends_with('/') {
        return None;
    }
    let body = &tag[open + 1..];
    let trimmed = body.trim_start();
    let text = match trimmed.strip_prefix("<![CDATA[") {
        Some(data) => data[..data.find("]]>")?].to_string(),
        None => decode_entities(&body[..body.find("</title>")?]),
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    Some(words.join(" ").chars().take(TITLE_MAX).collect()).filter(|t: &String| !t.is_empty())
}

/// The value of `name="..."` (either quote) inside one start tag.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name}=");
    tag.match_indices(&key).find_map(|(at, _)| {
        if !tag[..at].ends_with(|c: char| c.is_ascii_whitespace()) {
            return None;
        }
        let value = &tag[at + key.len()..];
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        value[1..].split_once(quote).map(|(value, _)| value)
    })
}

/// Whether the item's `<enclosure>` names something to play: a URL, and an
/// audio or video type when it states one.
fn playable(item: &str) -> bool {
    let Some(at) = find_tag(item, "enclosure") else {
        return false;
    };
    let tag = item[at..].split('>').next().unwrap_or_default();
    attribute(tag, "url").is_some_and(|url| !url.trim().is_empty())
        && attribute(tag, "type")
            .is_none_or(|mime| mime.starts_with("audio/") || mime.starts_with("video/"))
}

/// The title of the first playable item in `items`.
fn first_episode(mut items: &str) -> Option<String> {
    while let Some(at) = find_tag(items, "item") {
        let body = &items[at + 1..];
        let end = find_tag(body, "item").unwrap_or(body.len());
        if playable(&body[..end]) {
            return first_title(&body[..end]);
        }
        items = &body[end..];
    }
    None
}

/// `None` for anything that is not a feed with at least one titled item.
pub fn parse(xml: &str) -> Option<Feed> {
    if ["rss", "feed", "rdf:RDF"]
        .iter()
        .all(|root| find_tag(xml, root).is_none())
    {
        return None;
    }
    let first_item = ["item", "entry"]
        .iter()
        .filter_map(|name| find_tag(xml, name))
        .min()?;
    Some(Feed {
        title: first_title(&xml[..first_item]).unwrap_or_default(),
        latest: first_title(&xml[first_item..])?,
        episode: first_episode(&xml[first_item..]),
    })
}

pub fn status(url: &str) -> Status {
    match CACHE.lock().unwrap().get(url) {
        Some(Entry { feed: Some(feed), .. }) => Status::Ready(feed.clone()),
        Some(Entry { failed: true, .. }) => Status::Failed,
        _ => Status::Loading,
    }
}

fn fetch(url: &str) -> Result<Feed, String> {
    // Cloudflare-fronted feeds (hnrss and friends) 429 anonymous agents.
    let bytes = home::get_bytes_as(url, Some("HighTV/0.1 (+android)"), TIMEOUT_SECS, MAX_FEED_BYTES)?;
    parse(&String::from_utf8_lossy(&bytes)).ok_or_else(|| "not an RSS or Atom feed".into())
}

/// Forget URLs no longer shown and return those due for a fetch.
fn claim_due(cache: &mut HashMap<String, Entry>, urls: &[&str], now: Instant) -> Vec<String> {
    cache.retain(|url, _| urls.contains(&url.as_str()));
    let mut due = Vec::new();
    for url in urls {
        let entry = cache.entry((*url).to_string()).or_insert(Entry {
            feed: None,
            failed: false,
            inflight: false,
            due: now,
        });
        if !entry.inflight && entry.due <= now {
            entry.inflight = true;
            due.push((*url).to_string());
        }
    }
    due
}

/// A result for a URL that was dropped in the meantime is discarded.
fn land(cache: &mut HashMap<String, Entry>, url: &str, result: Result<Feed, String>, now: Instant) {
    let Some(entry) = cache.get_mut(url) else {
        return;
    };
    entry.inflight = false;
    match result {
        Ok(feed) => {
            entry.feed = Some(feed);
            entry.failed = false;
            entry.due = now + REFRESH;
        }
        Err(error) => {
            log::warn!("rss: {error}");
            entry.failed = true;
            entry.due = now + RETRY;
        }
    }
}

/// Keep the shown feeds current; called from the overlay timer.
pub fn refresh(urls: &[&str]) {
    let due = claim_due(&mut CACHE.lock().unwrap(), urls, Instant::now());
    for url in due {
        std::thread::spawn(move || {
            let result = fetch(&url);
            let _ = slint::invoke_from_event_loop(move || {
                land(&mut CACHE.lock().unwrap(), &url, result, Instant::now());
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(title: &str, latest: &str) -> Option<Feed> {
        Some(Feed {
            title: title.into(),
            latest: latest.into(),
            episode: None,
        })
    }

    #[test]
    fn rss_2_reads_the_channel_and_first_item() {
        let xml = r#"<?xml version="1.0"?><rss version="2.0"><channel>
            <title>World &amp; News</title><image><title>logo</title></image>
            <item><media:title>no</media:title><title>
              First   &#8220;story&#8221; </title></item>
            <item><title>Second</title></item></channel></rss>"#;
        assert_eq!(parse(xml), feed("World & News", "First \u{201c}story\u{201d}"));
    }

    #[test]
    fn atom_and_cdata_titles() {
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title type="text">Blog</title>
            <entry><title>Post one</title></entry></feed>"#;
        assert_eq!(parse(atom), feed("Blog", "Post one"));
        let cdata = "<rss><channel><title><![CDATA[A <b> & B]]></title>\
            <item><title> <![CDATA[x &amp; y]]> </title></item></channel></rss>";
        assert_eq!(parse(cdata), feed("A <b> & B", "x &amp; y"));
    }

    #[test]
    fn the_episode_is_the_first_item_with_playable_media() {
        let xml = r#"<rss><channel><title>Show</title>
            <item><title>Announcement</title></item>
            <item><title>Cover art</title><enclosure url="https://x.test/a.jpg" type="image/jpeg"/></item>
            <item><title>No address</title><enclosure url="" type="audio/mpeg"/></item>
            <item><title>Episode 2</title>
              <enclosure length="1" type='audio/mpeg' url='https://x.test/2.mp3' /></item>
            <item><title>Episode 1</title><enclosure url="https://x.test/1.mp3" type="audio/mpeg"/></item>
            </channel></rss>"#;
        let parsed = parse(xml).unwrap();
        assert_eq!(parsed.latest, "Announcement");
        assert_eq!(parsed.episode.as_deref(), Some("Episode 2"));
        let untyped = r#"<rss><item><title>Bare</title><enclosure url="https://x.test/b"></enclosure></item></rss>"#;
        assert_eq!(parse(untyped).unwrap().episode.as_deref(), Some("Bare"));
        // An enclosure never lends itself to the item before it.
        let none = r#"<rss><item><title>a</title></item><item><enclosure url="u"/></item></rss>"#;
        assert_eq!(parse(none).unwrap().episode, None);
    }

    #[test]
    fn non_feeds_and_empty_feeds_are_rejected() {
        assert_eq!(parse("<html><title>Page</title><entry></entry></html>"), None);
        assert_eq!(parse("<rss><channel><title>Empty</title></channel></rss>"), None);
        assert_eq!(parse("<rss><items/><item><title/></item></rss>"), None);
        assert_eq!(parse("<rss><item><title>cut off"), None);
    }

    #[test]
    fn cache_drops_stale_urls_and_keeps_the_last_good_feed() {
        let mut cache = HashMap::new();
        let now = Instant::now();
        assert_eq!(claim_due(&mut cache, &["a"], now), ["a"]);
        assert!(claim_due(&mut cache, &["a"], now).is_empty(), "in flight");
        let good = feed("t", "l").unwrap();
        land(&mut cache, "a", Ok(good.clone()), now);
        assert!(claim_due(&mut cache, &["a"], now + RETRY).is_empty());
        assert_eq!(claim_due(&mut cache, &["a"], now + REFRESH), ["a"]);
        land(&mut cache, "a", Err("down".into()), now);
        assert_eq!(cache["a"].feed, Some(good));
        assert_eq!(claim_due(&mut cache, &["b"], now), ["b"]);
        land(&mut cache, "a", Err("late".into()), now);
        assert!(!cache.contains_key("a"));
    }
}
