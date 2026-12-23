//! Movie/TV metadata via StreamX API.
//!
//! `https://api.streamx.qzz.io` — keyless, self-hostable (Cloudflare Pages /
//! Vercel / Docker), no API key, no signup. Aggregates Cinemeta + MetaHub +
//! TVmaze + AniList + Wikidata + Wikipedia + Rotten Tomatoes + Metacritic +
//! JustWatch into one call per title: catalogues, search, artwork, ratings
//! (IMDb / RT / MC), where-to-watch, budget/box office, Wikipedia plot.
//!
//! Replaces Cinemeta + TMDb as the keyless metadata floor; TMDb remains the
//! optional keyed upgrade. All calls are fat and rare: one search, then one
//! detail/artwork fetch per title. Never per-frame.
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
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub r#type: String,
    #[serde(default)]
    pub year: Option<u16>,
    #[serde(default)]
    pub poster: String,
    #[serde(default)]
    pub backdrop: String,
    #[serde(default)]
    pub logo: String,
    #[serde(default)]
    pub rating: String,
    #[serde(default)]
    pub imdb_rating: String,
    #[serde(default)]
    pub rotten_tomatoes: String,
    #[serde(default)]
    pub metacritic: String,
    #[serde(default)]
    pub imdb_id: String,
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
    pub seasons: Vec<MetaSeason>,
    #[serde(default)]
    pub where_to_watch: Vec<String>,
    #[serde(default)]
    pub budget: String,
    #[serde(default)]
    pub box_office: String,
}

/// One season with episode stills.
#[derive(Debug, Clone, Deserialize)]
pub struct MetaSeason {
    #[serde(default)]
    pub season: u32,
    #[serde(default)]
    pub poster: String,
    #[serde(default)]
    pub episodes: Vec<MetaEpisode>,
}

/// One episode with still.
#[derive(Debug, Clone, Deserialize)]
pub struct MetaEpisode {
    #[serde(default)]
    pub episode: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub still: String,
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
    logo: String,
    #[serde(default)]
    rating: String,
    #[serde(default, alias = "imdbRating")]
    imdb_rating: String,
    #[serde(default)]
    rotten_tomatoes: String,
    #[serde(default)]
    metacritic: String,
    #[serde(default)]
    imdb_id: String,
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
    seasons: Vec<StreamXSeasonEntry>,
    #[serde(default)]
    where_to_watch: Vec<String>,
    #[serde(default)]
    links: Vec<StreamXLink>,
    #[serde(default)]
    budget: String,
    #[serde(default)]
    box_office: String,
    #[serde(default)]
    facts: Option<StreamXFacts>,
}

/// Money/box-office facts from Wikidata (integers in the live API).
#[derive(Debug, Default, Deserialize)]
struct StreamXFacts {
    #[serde(default)]
    budget: Option<i64>,
    #[serde(default, rename = "boxOffice")]
    box_office: Option<i64>,
}

/// A provider link row (`links` in the live detail payload).
#[derive(Debug, Deserialize)]
struct StreamXLink {
    #[serde(default)]
    name: String,
    #[serde(default)]
    category: String,
}

/// A season may be a bare number (live API) or an object with episodes.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum StreamXSeasonEntry {
    Number(u32),
    Object(StreamXSeason),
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

/// Raw season.
#[derive(Debug, Deserialize)]
struct StreamXSeason {
    #[serde(default)]
    season: u32,
    #[serde(default)]
    poster: String,
    #[serde(default)]
    episodes: Vec<StreamXEpisode>,
}

/// Raw episode.
#[derive(Debug, Deserialize)]
struct StreamXEpisode {
    #[serde(default)]
    episode: u32,
    #[serde(default)]
    title: String,
    #[serde(default)]
    still: String,
}

/// Raw IMDb search response.
#[derive(Debug, Deserialize)]
struct ImdbSearchResponse {
    #[serde(default)]
    results: Vec<StreamXMeta>,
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
            percent_encoding::utf8_percent_encode(r#type, percent_encoding::NON_ALPHANUMERIC),
            percent_encoding::utf8_percent_encode(catalog, percent_encoding::NON_ALPHANUMERIC),
            skip
        );
        if let Some(g) = genre {
            if !g.is_empty() {
                url.push_str(&format!(
                    "&genre={}",
                    percent_encoding::utf8_percent_encode(g, percent_encoding::NON_ALPHANUMERIC)
                ));
            }
        }
        if let Some(s) = search {
            if !s.is_empty() {
                url.push_str(&format!(
                    "&search={}",
                    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC)
                ));
            }
        }
        let response: CatalogueResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("streamx catalog request failed: {error}"))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("streamx catalog parse failed: {error}"))?;
        Ok(response
            .metas
            .into_iter()
            .map(|m| MetaResult {
                id: m.id,
                title: m.name,
                r#type: m.r#type,
                year: m.year.as_deref().or(m.release_info.as_deref()).and_then(parse_year),
                poster: m.poster,
                backdrop: m.backdrop,
                rating: m.rating,
                imdb_id: m.imdb_id,
                synopsis: m.synopsis,
            })
            .collect())
    }

    /// Search titles across movies and series.
    pub fn search(&self, query: &str, r#type: &str, skip: usize) -> Result<Vec<MetaResult>, String> {
        let client = home::client()?;
        let url = format!(
            "{}/search?q={}&type={}&skip={}",
            self.base,
            percent_encoding::utf8_percent_encode(query, percent_encoding::NON_ALPHANUMERIC),
            percent_encoding::utf8_percent_encode(r#type, percent_encoding::NON_ALPHANUMERIC),
            skip
        );
        let response: CatalogueResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("streamx search request failed: {error}"))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("streamx search parse failed: {error}"))?;
        Ok(response
            .metas
            .into_iter()
            .map(|m| MetaResult {
                id: m.id,
                title: m.name,
                r#type: m.r#type,
                year: m.year.as_deref().or(m.release_info.as_deref()).and_then(parse_year),
                poster: m.poster,
                backdrop: m.backdrop,
                rating: m.rating,
                imdb_id: m.imdb_id,
                synopsis: m.synopsis,
            })
            .collect())
    }

    /// Search by IMDb suggestion (posters, year, top cast).
    pub fn imdb_search(&self, query: &str) -> Result<Vec<MetaResult>, String> {
        let client = home::client()?;
        let url = format!(
            "{}/imdb/search?q={}",
            self.base,
            percent_encoding::utf8_percent_encode(query, percent_encoding::NON_ALPHANUMERIC)
        );
        let response: ImdbSearchResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("streamx imdb search request failed: {error}"))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("streamx imdb search parse failed: {error}"))?;
        Ok(response
            .results
            .into_iter()
            .map(|m| MetaResult {
                id: m.id,
                title: m.name,
                r#type: m.r#type,
                year: m.year.as_deref().or(m.release_info.as_deref()).and_then(parse_year),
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
        let kind = if r#type == "series" { "series" } else { "movie" };
        let raw_id = id.strip_suffix(".json").unwrap_or(id);
        let url = format!(
            "{}/meta/{}/{}",
            self.base,
            kind,
            percent_encoding::utf8_percent_encode(raw_id, percent_encoding::NON_ALPHANUMERIC)
        );
        let response: DetailResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("streamx detail request failed: {error}"))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("streamx detail parse failed: {error}"))?;
        Ok(response.meta.map(|m| {
            let mut genres = m.genres;
            for genre in m.genre {
                if !genres.contains(&genre) {
                    genres.push(genre);
                }
            }
            let synopsis = if m.synopsis.is_empty() { m.description } else { m.synopsis };
            let director = m.director.join(", ");
            let seasons = m
                .seasons
                .into_iter()
                .map(|entry| match entry {
                    StreamXSeasonEntry::Number(season) => MetaSeason {
                        season,
                        poster: String::new(),
                        episodes: Vec::new(),
                    },
                    StreamXSeasonEntry::Object(s) => MetaSeason {
                        season: s.season,
                        poster: s.poster,
                        episodes: s
                            .episodes
                            .into_iter()
                            .map(|e| MetaEpisode {
                                episode: e.episode,
                                title: e.title,
                                still: e.still,
                            })
                            .collect(),
                    },
                })
                .collect();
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
            let (budget, box_office) = match m.facts {
                Some(facts) => (
                    facts.budget.map(|v| v.to_string()).unwrap_or(m.budget),
                    facts.box_office.map(|v| v.to_string()).unwrap_or(m.box_office),
                ),
                None => (m.budget, m.box_office),
            };
            MetaDetail {
                id: m.id,
                title: m.name,
                r#type: m.r#type,
                year: m.year.as_deref().or(m.release_info.as_deref()).and_then(parse_year),
                poster: m.poster,
                backdrop: m.backdrop,
                logo: m.logo,
                rating: m.rating,
                imdb_rating: m.imdb_rating,
                rotten_tomatoes: m.rotten_tomatoes,
                metacritic: m.metacritic,
                imdb_id: m.imdb_id,
                synopsis,
                runtime: m.runtime,
                genres,
                cast: m.cast,
                director,
                seasons,
                where_to_watch,
                budget,
                box_office,
            }
        }))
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
        assert_eq!(meta.year.as_deref().or(meta.release_info.as_deref()).and_then(parse_year), Some(1999));
        assert!(meta.backdrop.contains("/background/medium/tt0133093/"));
    }

    #[test]
    fn live_detail_shape_parses() {
        // Live /meta/movie: description, genre+genres arrays, director array,
        // imdbRating, facts ints, links objects.
        let json = r#"{"meta":{"id":"tt0133093","imdb_id":"tt0133093","name":"The Matrix","type":"movie","year":"1999","releaseInfo":"1999","description":"A hacker learns the truth.","genre":["Action","Sci-Fi"],"genres":["Action","Sci-Fi"],"cast":["Keanu Reeves"],"director":["Lana Wachowski","Lilly Wachowski"],"imdbRating":"8.7","runtime":"136 min","poster":"https://img.example/p.jpg","background":"https://img.example/b.jpg","logo":"https://img.example/l.png","links":[{"name":"8.7","category":"imdb"},{"name":"Stremio","category":"share"}],"facts":{"budget":63000000,"boxOffice":467222728}}}"#;
        let resp: DetailResponse = serde_json::from_str(json).unwrap();
        let m = resp.meta.unwrap();
        assert_eq!(m.description, "A hacker learns the truth.");
        assert_eq!(m.genres, vec!["Action", "Sci-Fi"]);
        assert_eq!(m.director, vec!["Lana Wachowski", "Lilly Wachowski"]);
        assert_eq!(m.imdb_rating, "8.7");
        assert_eq!(m.facts.as_ref().unwrap().box_office, Some(467222728));
        assert_eq!(parse_year(m.year.as_deref().unwrap()), Some(1999));
    }

    #[test]
    fn series_seasons_accept_bare_numbers() {
        let json = r#"{"meta":{"id":"tt0944947","name":"Game of Thrones","type":"series","seasons":[0,1,2,3,4,5,6,7,8]}}"#;
        let resp: DetailResponse = serde_json::from_str(json).unwrap();
        let seasons = resp.meta.unwrap().seasons;
        assert_eq!(seasons.len(), 9);
        assert!(matches!(seasons[1], StreamXSeasonEntry::Number(1)));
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
            percent_encoding::utf8_percent_encode(raw_id, percent_encoding::NON_ALPHANUMERIC)
        );
        assert_eq!(url, "https://api.example/meta/series/tt0944947");
    }
}
