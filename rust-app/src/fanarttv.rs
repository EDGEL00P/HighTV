//! Fanart.tv v3 webservice: movie backdrop / poster artwork.
//!
//! `https://webservice.fanart.tv/v3/` — needs the user's own client API key,
//! sent as the `api-key` header. Without a key nothing is requested.
//! Uses the shared client from `home::client()`.
//!
//! The movie endpoint takes a TMDb id and returns arrays of image objects;
//! backdrops live under `moviebackground` (live-verified 2026-12-25). We pick
//! the highest-liked English (or lang-neutral) backdrop, falling back to any
//! available backdrop.

use serde::Deserialize;

use crate::config::RuntimeConfig;
use crate::home;
use crate::home::JsonLimited as _;

/// Resolved artwork URLs; empty strings mean Fanart.tv has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanarttvArtwork {
    pub backdrop: String,
    pub poster: String,
}

/// An API key plus the API root.
struct Fanarttv<'a> {
    api_key: &'a str,
    api_base: &'a str,
}

impl<'a> Fanarttv<'a> {
    fn with_base(api_key: &'a str, api_base: &'a str) -> Self {
        Self { api_key, api_base }
    }

    fn movie_url(&self, tmdb_id: u64) -> String {
        format!("{}/movies/{}", self.api_base.trim_end_matches('/'), tmdb_id)
    }

    /// Score an image: English language preferred, then most likes.
    fn score(image: &&FanartImage) -> u64 {
        let lang_score = if image.lang.as_deref() == Some("en") {
            2u64
        } else {
            0
        };
        let likes = image
            .likes
            .as_deref()
            .and_then(|l| l.parse::<u64>().ok())
            .unwrap_or(0);
        lang_score * 10000 + likes
    }

    /// Pick the best backdrop: English first, then most liked, then first.
    fn pick_backdrop(images: &[FanartImage]) -> String {
        images
            .iter()
            .max_by_key(Self::score)
            .and_then(|i| i.url.as_deref())
            .map(str::to_string)
            .unwrap_or_default()
    }

    /// Pick the best poster: English first, then most liked.
    fn pick_poster(images: &[FanartImage]) -> String {
        images
            .iter()
            .max_by_key(Self::score)
            .and_then(|i| i.url.as_deref())
            .map(str::to_string)
            .unwrap_or_default()
    }
}

#[derive(Debug, Deserialize)]
struct MovieResponse {
    #[serde(default, rename = "moviebackground")]
    backdrops: Vec<FanartImage>,
    #[serde(default, rename = "movieposter")]
    posters: Vec<FanartImage>,
}

#[derive(Debug, Deserialize)]
struct FanartImage {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    likes: Option<String>,
}

/// Validate a Fanart.tv API key by requesting a well-known movie (The Matrix,
/// TMDb id 603) and checking we get a JSON object back.
pub fn validate_key(key: &str, cfg: &RuntimeConfig) -> Result<(), String> {
    let fanart = Fanarttv::with_base(key, &cfg.fanarttv_base_url);
    let response = home::client()?
        .get(fanart.movie_url(603))
        .header("api-key", fanart.api_key)
        .send()
        .map_err(|error| format!("fanart.tv request failed: {}", error.without_url()))?;
    let status = response.status();
    let body: serde_json::Value = response
        .json_limited(home::MAX_JSON_BYTES)
        .map_err(|error| format!("fanart.tv parse failed: {error}"))?;
    if status.is_success() && body.is_object() {
        return Ok(());
    }
    Err(format!("fanart.tv: HTTP {status}"))
}

/// Backdrop and poster artwork for one movie by TMDb id.
pub fn movie_artwork(cfg: &RuntimeConfig, tmdb_id: u64) -> Result<FanarttvArtwork, String> {
    let key = cfg
        .fanarttv_key
        .as_deref()
        .ok_or_else(|| "fanart.tv: no key configured".to_string())?;
    let fanart = Fanarttv::with_base(key, &cfg.fanarttv_base_url);
    let response: MovieResponse = home::client()?
        .get(fanart.movie_url(tmdb_id))
        .header("api-key", fanart.api_key)
        .send()
        .map_err(|error| format!("fanart.tv movie request failed: {}", error.without_url()))?
        .error_for_status()
        .map_err(|error| format!("fanart.tv movie error: {}", error.without_url()))?
        .json_limited(home::MAX_JSON_BYTES)
        .map_err(|error| format!("fanart.tv movie parse failed: {error}"))?;
    Ok(FanarttvArtwork {
        backdrop: Fanarttv::pick_backdrop(&response.backdrops),
        poster: Fanarttv::pick_poster(&response.posters),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fanart() -> Fanarttv<'static> {
        Fanarttv::with_base("key-123", "https://webservice.fanart.tv/v3/")
    }

    #[test]
    fn movie_url_uses_tmdb_id() {
        assert_eq!(
            fanart().movie_url(603),
            "https://webservice.fanart.tv/v3/movies/603"
        );
        // Override roots arrive with the trailing slash trimmed by config::base_url.
        let trimmed = Fanarttv::with_base("key-123", "https://webservice.fanart.tv/v3");
        assert_eq!(
            trimmed.movie_url(603),
            "https://webservice.fanart.tv/v3/movies/603"
        );
    }

    #[test]
    fn score_prefers_english_then_likes() {
        let en_low = FanartImage {
            url: Some("a.jpg".into()),
            lang: Some("en".into()),
            likes: Some("10".into()),
        };
        let en_high = FanartImage {
            url: Some("b.jpg".into()),
            lang: Some("en".into()),
            likes: Some("100".into()),
        };
        let non_en = FanartImage {
            url: Some("c.jpg".into()),
            lang: Some("es".into()),
            likes: Some("999".into()),
        };
        assert!(Fanarttv::score(&&en_high) > Fanarttv::score(&&en_low));
        assert!(Fanarttv::score(&&en_low) > Fanarttv::score(&&non_en));
    }

    #[test]
    fn pick_backdrop_prefers_english_then_likes() {
        let images = vec![
            FanartImage {
                url: Some("https://a.jpg".into()),
                lang: Some("en".into()),
                likes: Some("10".into()),
            },
            FanartImage {
                url: Some("https://b.jpg".into()),
                lang: Some("en".into()),
                likes: Some("100".into()),
            },
            FanartImage {
                url: Some("https://c.jpg".into()),
                lang: Some("es".into()),
                likes: Some("999".into()),
            },
        ];
        assert_eq!(Fanarttv::pick_backdrop(&images), "https://b.jpg");
    }

    #[test]
    fn pick_backdrop_falls_back_to_any_available() {
        let images = vec![FanartImage {
            url: Some("https://only.jpg".into()),
            lang: None,
            likes: None,
        }];
        assert_eq!(Fanarttv::pick_backdrop(&images), "https://only.jpg");
    }

    #[test]
    fn pick_backdrop_empty_is_empty() {
        assert_eq!(Fanarttv::pick_backdrop(&[]), "");
    }

    #[test]
    fn pick_poster_prefers_english_then_likes() {
        let images = vec![
            FanartImage {
                url: Some("https://a.jpg".into()),
                lang: Some("en".into()),
                likes: Some("10".into()),
            },
            FanartImage {
                url: Some("https://b.jpg".into()),
                lang: Some("en".into()),
                likes: Some("100".into()),
            },
        ];
        assert_eq!(Fanarttv::pick_poster(&images), "https://b.jpg");
    }

    #[test]
    fn movie_response_deserializes() {
        let json = r#"{
            "id": "603",
            "name": "The Matrix",
            "moviebackground": [
                {"url": "https://fanart.tv/backdrop1.jpg", "lang": "en", "likes": "50"},
                {"url": "https://fanart.tv/backdrop2.jpg", "lang": "en", "likes": "200"}
            ],
            "movieposter": [
                {"url": "https://fanart.tv/poster1.jpg", "lang": "en", "likes": "75"}
            ]
        }"#;
        let resp: MovieResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.backdrops.len(), 2);
        assert_eq!(resp.posters.len(), 1);
        assert_eq!(
            Fanarttv::pick_backdrop(&resp.backdrops),
            "https://fanart.tv/backdrop2.jpg"
        );
        assert_eq!(
            Fanarttv::pick_poster(&resp.posters),
            "https://fanart.tv/poster1.jpg"
        );
    }

    #[test]
    fn no_key_is_an_error() {
        let mut cfg = RuntimeConfig::load();
        cfg.fanarttv_key = None;
        assert_eq!(
            movie_artwork(&cfg, 603).unwrap_err(),
            "fanart.tv: no key configured"
        );
    }
}
