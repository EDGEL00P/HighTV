//! Magnet link parsing and building via magnet-url.
//!
//! magnet-url parses magnet links into their components: info hash, trackers,
//! display name. All of this is pure parsing—no network, no globals—so the
//! whole surface is unit-testable offline.

use magnet_url::{Magnet, MagnetBuilder};

/// A parsed magnet link, ready to hand to a torrent client or debrid service.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MagnetLink {
    pub info_hash: String,
    pub display_name: Option<String>,
    pub trackers: Vec<String>,
}

/// Parse a magnet link string into its components. Returns `None` when the
/// string is not a valid magnet URI or lacks an info hash.
pub fn parse_magnet(magnet: &str) -> Option<MagnetLink> {
    let parsed: Magnet = Magnet::new(magnet).ok()?;
    let info_hash = parsed.hash()?.to_string();
    let display_name = parsed.display_name().map(|s| {
        // Magnet display names are URL-encoded; decode '+' as space.
        s.replace('+', " ")
    });
    let trackers: Vec<String> = parsed.trackers().to_vec();
    Some(MagnetLink {
        info_hash,
        display_name,
        trackers,
    })
}

/// Build a magnet link from an info hash and optional display name + trackers.
pub fn build_magnet(info_hash: &str, display_name: Option<&str>, trackers: &[&str]) -> String {
    let mut builder = MagnetBuilder::new().hash_type("btih").hash(info_hash);
    if let Some(name) = display_name {
        builder = builder.display_name(name);
    }
    for tracker in trackers {
        builder = builder.add_tracker(tracker);
    }
    builder.build().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_magnet_link() {
        let magnet = "magnet:?xt=urn:btih:abcdef1234567890abcdef1234567890abcdef12&dn=Example+Movie&tr=http://tracker.example/announce";
        let link = parse_magnet(magnet).expect("valid magnet");
        assert_eq!(link.info_hash, "abcdef1234567890abcdef1234567890abcdef12");
        assert_eq!(link.display_name.as_deref(), Some("Example Movie"));
        assert_eq!(link.trackers, vec!["http://tracker.example/announce"]);
    }

    #[test]
    fn rejects_non_magnet_strings() {
        assert!(parse_magnet("http://example.com/file.torrent").is_none());
        assert!(parse_magnet("not a magnet").is_none());
    }

    #[test]
    fn builds_and_round_trips() {
        let magnet = build_magnet(
            "abcdef1234567890abcdef1234567890abcdef12",
            Some("Example Movie"),
            &["http://tracker.example/announce"],
        );
        let link = parse_magnet(&magnet).expect("round-trips");
        assert_eq!(link.info_hash, "abcdef1234567890abcdef1234567890abcdef12");
        assert_eq!(link.display_name.as_deref(), Some("Example Movie"));
    }
}
