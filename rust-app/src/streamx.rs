//! Movie/TV metadata via StreamX API.
//!
//! `https://api.streamx.qzz.io` — keyless, self-hostable (Cloudflare Pages /
//! Vercel / Docker), no API key, no signup. Aggregates Cinemeta + MetaHub +
//! TVmaze + AniList + Wikidata + Wikipedia + Rotten Tomatoes + Metacritic +
//! JustWatch into one call per title: catalogues, search, artwork, ratings
//! (IMDb / RT / MC), where-to-watch, budget/box office, Wikipedia plot.
//!
//! StreamX is the keyless metadata floor (ratings, artwork, where-to-watch);
//! its TMDb/IMDb ids feed the optional keyed backdrop enrichers (`tmdb`,
//! `tvdb`). All calls are fat and rare: one search, then one detail/artwork
//! fetch per title. Never per-frame.
//!
//! Uses the shared, Android-safe TLS client from `home::client()`.

use serde::Deserialize;

use crate::home;
use crate::home::JsonLimited as _;

/// One catalogue/search result.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct MetaResult {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub r#type: String, // "movie" or "series"
    #[serde(default)]
    pub year: Option<u16>,
    #[serde(default)]
    pub poster: String,
    #[serde(default)]
    pub backdrop: String,
    #[serde(default)]
    pub rating: String,
    #[serde(default)]
    pub imdb_id: String,
    #[serde(default)]
    pub synopsis: String,
}

/// Full metadata for one title.
#[derive(Debug, Clone, Deserialize)]
pub struct MetaDetail {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub r#type: String,
    #[serde(default)]
    pub year: Option<u16>,
    #[serde(default)]
    pub rating: String,
    #[serde(default)]
    pub imdb_rating: String,
    #[serde(default)]
    pub synopsis: String,
    #[serde(default)]
    pub runtime: String,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub cast: Vec<String>,
    #[serde(default)]
    pub director: String,
    #[serde(default)]
    pub where_to_watch: Vec<String>,
    /// TMDb id (`moviedb_id` on the wire), for optional artwork.
    #[serde(default)]
    pub tmdb_id: Option<u64>,
    /// IMDb id; empty when the source has none.
    #[serde(default)]
    pub imdb_id: String,
}

/// Raw catalogue response.
#[derive(Debug, Deserialize)]
struct CatalogueResponse {
    #[serde(default)]
    metas: Vec<StreamXMeta>,
}

/// Raw StreamX meta item.
#[derive(Debug, Deserialize)]
struct StreamXMeta {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    r#type: String,
    #[serde(default)]
    year: Option<String>,
    #[serde(default, rename = "releaseInfo")]
    release_info: Option<String>,
    #[serde(default)]
    poster: String,
    #[serde(default, alias = "background")]
    backdrop: String,
    #[serde(default)]
    rating: String,
    #[serde(default)]
    imdb_id: String,
    #[serde(default)]
    synopsis: String,
}

/// Raw detail response.
#[derive(Debug, Deserialize)]
struct DetailResponse {
    #[serde(default)]
    meta: Option<StreamXDetail>,
}

/// Raw StreamX detail.
#[derive(Debug, Deserialize)]
struct StreamXDetail {
    #[serde(default)]
    name: String,
    #[serde(default)]
    r#type: String,
    #[serde(default)]
    year: Option<String>,
    #[serde(default, rename = "releaseInfo")]
    release_info: Option<String>,
    #[serde(default)]
    rating: String,
    #[serde(default, alias = "imdbRating")]
    imdb_rating: String,
    #[serde(default)]
    synopsis: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    runtime: String,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    genre: Vec<String>,
    #[serde(default)]
    cast: Vec<String>,
    #[serde(default, deserialize_with = "string_or_list")]
    director: Vec<String>,
    #[serde(default)]
    where_to_watch: Vec<String>,
    #[serde(default)]
    links: Vec<StreamXLink>,
    #[serde(default, rename = "moviedb_id")]
    tmdb_id: Option<u64>,
    #[serde(default)]
    imdb_id: Option<String>,
}

/// A provider link row (`links` in the live detail payload).
#[derive(Debug, Deserialize)]
struct StreamXLink {
    #[serde(default)]
    name: String,
    #[serde(default)]
    category: String,
}

/// Accept either a single string or an array of strings.
fn string_or_list<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }
    Ok(match OneOrMany::deserialize(deserializer)? {
        OneOrMany::One(text) => {
            if text.is_empty() {
                Vec::new()
            } else {
                vec![text]
            }
        }
        OneOrMany::Many(items) => items,
    })
}

/// First four digits of a release string ("1999", "1999–2003") as a year.
fn parse_year(raw: &str) -> Option<u16> {
    let digits: String = raw
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take(4)
        .collect();
    digits.parse().ok()
}

/// Lower-case, fold accents, keep only alphanumeric + spaces, collapse runs.
fn normalize_title(value: &str) -> String {
    let folded = hightv_core::text::fold(value);
    let mut out = String::with_capacity(folded.len());
    let mut last_space = true;
    for c in folded.chars() {
        if c.is_alphanumeric() {
            out.push(c);
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim_end().to_string()
}

/// Strict best-match art URL: normalized equality scores 3, one name being a
/// prefix of the other scores 2; anything looser is skipped. Backdrop wins
/// over poster; the first (highest-scoring) match wins ties.
fn pick_art_url(query: &str, metas: &[MetaResult]) -> Option<String> {
    let needle = normalize_title(query);
    if needle.is_empty() {
        return None;
    }
    let mut best: Option<(u8, &str)> = None;
    for meta in metas {
        let hay = normalize_title(&meta.title);
        if hay.is_empty() {
            continue;
        }
        let score = if hay == needle {
            3u8
        } else if hay.starts_with(&needle) || needle.starts_with(&hay) {
            2
        } else {
            continue;
        };
        let url = if meta.backdrop.is_empty() {
            &meta.poster
        } else {
            &meta.backdrop
        };
        if url.is_empty() {
            continue;
        }
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, url));
        }
    }
    best.map(|(_, url)| url.to_string())
}

/// The StreamX source: keyless, base URL configurable (self-host or public).
pub struct StreamX {
    base: String,
}

impl StreamX {
    /// Build a StreamX client; an empty base uses the public instance.
    pub fn new(base: &str) -> Self {
        let base = base.trim();
        Self {
            base: if base.is_empty() {
                crate::config::STREAMX_BASE_URL.to_string()
            } else {
                base.to_string()
            },
        }
    }

    /// Browse a catalogue (`movie` or `series`), optionally filtered by
    /// genre, paginated with `skip`, and/or search-filtered.
    pub fn catalog(
        &self,
        r#type: &str,
        catalog: &str,
        genre: Option<&str>,
        skip: usize,
        search: Option<&str>,
    ) -> Result<Vec<MetaResult>, String> {
        let client = home::client()?;
        let mut url = format!(
            "{}/catalog/{}/{}?skip={}",
            self.base,
            crate::home::encode_query(r#type),
            crate::home::encode_query(catalog),
            skip
        );
        if let Some(g) = genre
            && !g.is_empty() {
                url.push_str(&format!("&genre={}", crate::home::encode_query(g)));
            }
        if let Some(s) = search
            && !s.is_empty() {
                url.push_str(&format!("&search={}", crate::home::encode_query(s)));
            }
        let response: CatalogueResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("streamx catalog request failed: {}", error.without_url()))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("streamx catalog parse failed: {error}"))?;
        Ok(response
            .metas
            .into_iter()
            .map(|m| MetaResult {
                id: m.id,
                title: m.name,
                r#type: m.r#type,
                year: m
                    .year
                    .as_deref()
                    .or(m.release_info.as_deref())
                    .and_then(parse_year),
                poster: m.poster,
                backdrop: m.backdrop,
                rating: m.rating,
                imdb_id: m.imdb_id,
                synopsis: m.synopsis,
            })
            .collect())
    }

    /// Search titles across movies and series.
    pub fn search(
        &self,
        query: &str,
        r#type: &str,
        skip: usize,
    ) -> Result<Vec<MetaResult>, String> {
        let client = home::client()?;
        let url = format!(
            "{}/search?q={}&type={}&skip={}",
            self.base,
            crate::home::encode_query(query),
            crate::home::encode_query(r#type),
            skip
        );
        let response: CatalogueResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("streamx search request failed: {}", error.without_url()))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("streamx search parse failed: {error}"))?;
        Ok(response
            .metas
            .into_iter()
            .map(|m| MetaResult {
                id: m.id,
                title: m.name,
                r#type: m.r#type,
                year: m
                    .year
                    .as_deref()
                    .or(m.release_info.as_deref())
                    .and_then(parse_year),
                poster: m.poster,
                backdrop: m.backdrop,
                rating: m.rating,
                imdb_id: m.imdb_id,
                synopsis: m.synopsis,
            })
            .collect())
    }

    /// Full metadata for one title by id (IMDb id or StreamX id).
    /// The live API serves `/meta/{movie|series}/{id}` (no `.json` suffix).
    pub fn detail(&self, r#type: &str, id: &str) -> Result<Option<MetaDetail>, String> {
        let client = home::client()?;
        let kind = if r#type == "series" {
            "series"
        } else {
            "movie"
        };
        let raw_id = id.strip_suffix(".json").unwrap_or(id);
        let url = format!(
            "{}/meta/{}/{}",
            self.base,
            kind,
            crate::home::encode_query(raw_id)
        );
        let response: DetailResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("streamx detail request failed: {}", error.without_url()))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("streamx detail parse failed: {error}"))?;
        Ok(response.meta.map(|m| {
            let mut genres = m.genres;
            for genre in m.genre {
                if !genres.contains(&genre) {
                    genres.push(genre);
                }
            }
            let synopsis = if m.synopsis.is_empty() {
                m.description
            } else {
                m.synopsis
            };
            let director = m.director.join(", ");
            let mut where_to_watch = m.where_to_watch;
            for link in &m.links {
                let category = link.category.to_ascii_lowercase();
                if (category.contains("watch") || category.contains("stream"))
                    && !link.name.is_empty()
                    && !where_to_watch.contains(&link.name)
                {
                    where_to_watch.push(link.name.clone());
                }
            }
            MetaDetail {
                title: m.name,
                r#type: m.r#type,
                year: m
                    .year
                    .as_deref()
                    .or(m.release_info.as_deref())
                    .and_then(parse_year),
                rating: m.rating,
                imdb_rating: m.imdb_rating,
                synopsis,
                runtime: m.runtime,
                genres,
                cast: m.cast,
                director,
                where_to_watch,
                tmdb_id: m.tmdb_id,
                imdb_id: m.imdb_id.unwrap_or_default(),
            }
        }))
    }

    /// Best-match artwork URL for a title: a strict name match against movie
    /// and series search, 16:9 backdrop preferred over the portrait poster.
    /// `Ok(None)` means nothing matched closely enough — callers keep their
    /// gradient/monogram (wrong art is worse than no art).
    pub fn art_for_title(&self, query: &str) -> Result<Option<String>, String> {
        let mut metas: Vec<MetaResult> = Vec::new();
        let mut last_error = None;
        for kind in ["movie", "series"] {
            match self.search(query, kind, 0) {
                Ok(mut found) => metas.append(&mut found),
                Err(error) => last_error = Some(error),
            }
        }
        if metas.is_empty() {
            return match last_error {
                Some(error) => Err(error),
                None => Ok(None),
            };
        }
        Ok(pick_art_url(query, &metas))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_response_deserializes() {
        let json = r#"{"metas":[{"id":"tt0111161","name":"The Shawshank Redemption","type":"movie","year":"1994","poster":"https://img.example/p.jpg","backdrop":"https://img.example/b.jpg","rating":"9.3","imdb_id":"tt0111161","synopsis":"Two imprisoned men bond over years"}]}"#;
        let resp: CatalogueResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.metas.len(), 1);
        assert_eq!(resp.metas[0].name, "The Shawshank Redemption");
    }

    #[test]
    fn meta_result_conversion() {
        let m = StreamXMeta {
            id: "tt123".into(),
            name: "Film".into(),
            r#type: "movie".into(),
            year: Some("2020".into()),
            release_info: None,
            poster: "https://img.example/p.jpg".into(),
            backdrop: "https://img.example/b.jpg".into(),
            rating: "8.0".into(),
            imdb_id: "tt123".into(),
            synopsis: "A film".into(),
        };
        let r: MetaResult = MetaResult {
            id: m.id,
            title: m.name,
            r#type: m.r#type,
            year: m.year.and_then(|y| y.parse::<u16>().ok()),
            poster: m.poster,
            backdrop: m.backdrop,
            rating: m.rating,
            imdb_id: m.imdb_id,
            synopsis: m.synopsis,
        };
        assert_eq!(r.title, "Film");
        assert_eq!(r.year, Some(2020));
    }

    #[test]
    fn default_base_is_public_instance() {
        let s = StreamX::new("");
        assert_eq!(s.base, crate::config::STREAMX_BASE_URL);
    }

    #[test]
    fn live_search_shape_maps_release_info_and_background() {
        // Live /search returns releaseInfo and background, not year/backdrop.
        let json = r#"{"metas":[{"id":"tt0133093","imdb_id":"tt0133093","type":"movie","name":"The Matrix","releaseInfo":"1999","poster":"https://images.metahub.space/poster/small/tt0133093/img","background":"https://images.metahub.space/background/medium/tt0133093/img","links":[],"behaviorHints":{"defaultVideoId":"tt0133093","hasScheduledVideos":false}}]}"#;
        let resp: CatalogueResponse = serde_json::from_str(json).unwrap();
        let meta = &resp.metas[0];
        assert_eq!(meta.name, "The Matrix");
        assert_eq!(
            meta.year
                .as_deref()
                .or(meta.release_info.as_deref())
                .and_then(parse_year),
            Some(1999)
        );
        assert!(meta.backdrop.contains("/background/medium/tt0133093/"));
    }

    #[test]
    fn live_detail_shape_parses() {
        // Live /meta/movie: description, genre+genres arrays, director array,
        // imdbRating, links objects.
        let json = r#"{"meta":{"id":"tt0133093","imdb_id":"tt0133093","moviedb_id":603,"name":"The Matrix","type":"movie","year":"1999","releaseInfo":"1999","description":"A hacker learns the truth.","genre":["Action","Sci-Fi"],"genres":["Action","Sci-Fi"],"cast":["Keanu Reeves"],"director":["Lana Wachowski","Lilly Wachowski"],"imdbRating":"8.7","runtime":"136 min","poster":"https://img.example/p.jpg","background":"https://img.example/b.jpg","logo":"https://img.example/l.png","links":[{"name":"8.7","category":"imdb"},{"name":"Stremio","category":"share"}],"facts":{"budget":63000000,"boxOffice":467222728}}}"#;
        let resp: DetailResponse = serde_json::from_str(json).unwrap();
        let m = resp.meta.unwrap();
        assert_eq!(m.description, "A hacker learns the truth.");
        assert_eq!(m.genres, vec!["Action", "Sci-Fi"]);
        assert_eq!(m.director, vec!["Lana Wachowski", "Lilly Wachowski"]);
        assert_eq!(m.imdb_rating, "8.7");
        assert_eq!(m.tmdb_id, Some(603));
        assert_eq!(m.imdb_id.as_deref(), Some("tt0133093"));
        assert_eq!(parse_year(m.year.as_deref().unwrap()), Some(1999));
    }

    #[test]
    fn detail_url_has_no_json_suffix() {
        let s = StreamX::new("https://api.example");
        let kind = "series";
        let id = "tt0944947.json";
        let raw_id = id.strip_suffix(".json").unwrap_or(id);
        let url = format!(
            "{}/meta/{}/{}",
            s.base,
            kind,
            crate::home::encode_query(raw_id)
        );
        assert_eq!(url, "https://api.example/meta/series/tt0944947");
    }

    fn meta(title: &str, poster: &str, backdrop: &str) -> MetaResult {
        MetaResult {
            id: String::new(),
            title: title.into(),
            r#type: "movie".into(),
            year: None,
            poster: poster.into(),
            backdrop: backdrop.into(),
            rating: String::new(),
            imdb_id: String::new(),
            synopsis: String::new(),
        }
    }

    #[test]
    fn art_picks_exact_match_and_prefers_backdrop() {
        let metas = vec![
            meta("The Matrix Reloaded", "p2", "b2"),
            meta("The Matrix", "p1", "b1"),
        ];
        assert_eq!(pick_art_url("the matrix!", &metas).as_deref(), Some("b1"));
    }

    #[test]
    fn art_falls_back_to_the_poster_without_a_backdrop() {
        let metas = vec![meta("The Matrix", "p1", "")];
        assert_eq!(pick_art_url("The Matrix", &metas).as_deref(), Some("p1"));
    }

    #[test]
    fn art_accepts_prefix_matches_both_ways() {
        let metas = vec![meta("Bloomberg Television", "p", "b")];
        assert_eq!(pick_art_url("Bloomberg", &metas).as_deref(), Some("b"));
        assert_eq!(
            pick_art_url("Bloomberg Television News", &metas).as_deref(),
            Some("b")
        );
    }

    #[test]
    fn art_rejects_loose_matches_and_empty_queries() {
        let metas = vec![
            meta("The Matrix", "p", "b"),
            meta("Not The Matrix", "p2", "b2"),
        ];
        assert_eq!(pick_art_url("Matrix Revolutions Tale", &metas), None);
        assert_eq!(pick_art_url("   ", &metas), None);
    }

    #[test]
    fn art_skips_entries_without_any_artwork() {
        let metas = vec![meta("The Matrix", "", "")];
        assert_eq!(pick_art_url("The Matrix", &metas), None);
    }
}
