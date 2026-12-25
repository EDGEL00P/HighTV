//! Subtitles via the MySubs API (`https://www.mysubs.org/api/v1`).
//!
//! Keyless, read-only, CORS-open, 60 requests/minute (live-verified):
//!   - `GET /search?q=<title>&page=1` returns matching titles
//!     (`slug, name, year, type, subtitles_count, languages, url`).
//!   - `GET /titles/<slug>/subtitles?page=1` returns a page of subtitle
//!     files (`id, language{code,name}, episode, file{name,size,format},
//!     is_verified, download_count, urls{page,srt,vtt,download}`).
//!
//! The Subtitle DB (`api.thesubtitledb.org/v1/by-imdb/<tt>`) has 15M+ files
//! but no title search endpoint (root/search/by-title all 404 live), so the
//! launcher's title-first screen goes through MySubs. SubDL needs an account
//! key and is not implemented.
//!
//! All calls are fat and rare: once per search / one title open. Never
//! per-frame. Uses the shared Android-safe TLS client from `home::client()`.

use serde::Deserialize;

use crate::home;
use crate::home::JsonLimited as _;

/// One title match from MySubs search.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Title {
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub year: Option<u16>,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub subtitles_count: u32,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub url: String,
}

/// One subtitle file for a title.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Subtitle {
    pub id: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub language_code: String,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub downloads: u32,
    #[serde(default)]
    pub download_url: String,
    /// The plain-text SRT URL (mpv plays subrip natively; the /dl page and
    /// the download endpoint may serve wrappers instead).
    #[serde(default)]
    pub srt_url: String,
}

/// MySubs search response (live: data + links array + meta; links ignored).
#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    data: Vec<RawTitle>,
}

#[derive(Debug, Deserialize)]
struct RawTitle {
    #[serde(default)]
    slug: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    year: Option<u16>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    subtitles_count: Option<u32>,
    #[serde(default)]
    languages: Vec<String>,
    #[serde(default)]
    url: Option<String>,
}

/// MySubs title subtitles response (live: data array + links array + meta).
#[derive(Debug, Deserialize)]
struct TitleSubtitlesResponse {
    #[serde(default)]
    data: Vec<RawSubtitle>,
}

#[derive(Debug, Deserialize)]
struct RawSubtitle {
    #[serde(default)]
    id: u64,
    #[serde(default)]
    language: RawLanguage,
    #[serde(default)]
    file: RawFile,
    #[serde(default)]
    is_verified: bool,
    #[serde(default)]
    download_count: u32,
    #[serde(default)]
    urls: RawUrls,
}

#[derive(Debug, Default, Deserialize)]
struct RawLanguage {
    #[serde(default)]
    code: String,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Default, Deserialize)]
struct RawFile {
    #[serde(default)]
    size: u64,
    #[serde(default)]
    format: String,
}

#[derive(Debug, Default, Deserialize)]
struct RawUrls {
    #[serde(default)]
    download: String,
    #[serde(default)]
    srt: String,
    #[serde(default)]
    page: String,
}

/// The MySubs subtitle source.
pub struct MySubs {
    base: String,
}

impl MySubs {
    /// Build a MySubs client; an empty base uses `MYSUBS_BASE_URL`.
    pub fn new(base: &str) -> Self {
        let base = base.trim().trim_end_matches('/');
        Self {
            base: if base.is_empty() {
                crate::config::MYSUBS_BASE_URL.to_string()
            } else {
                base.to_string()
            },
        }
    }

    /// Search titles by name. Returns up to `limit` matches.
    pub fn search_titles(&self, query: &str, limit: usize) -> Result<Vec<Title>, String> {
        let client = home::client()?;
        let url = format!(
            "{}/api/v1/search?q={}&page=1",
            self.base,
            crate::home::encode_query(query)
        );
        let response: SearchResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("mysubs request failed: {}", error.without_url()))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("mysubs parse failed: {error}"))?;
        Ok(response
            .data
            .into_iter()
            .take(limit)
            .map(|t| Title {
                slug: t.slug,
                name: t.name,
                year: t.year,
                kind: t.kind.unwrap_or_default(),
                subtitles_count: t.subtitles_count.unwrap_or(0),
                languages: t.languages,
                url: t.url.unwrap_or_default(),
            })
            .collect())
    }

    /// List one title's subtitle files (first page). Returns up to `limit`.
    pub fn title_subtitles(&self, slug: &str, limit: usize) -> Result<Vec<Subtitle>, String> {
        let client = home::client()?;
        let url = format!(
            "{}/api/v1/titles/{}/subtitles?page=1",
            self.base,
            crate::home::encode_query(slug)
        );
        let response: TitleSubtitlesResponse = client
            .get(&url)
            .send()
            .map_err(|error| format!("mysubs subtitles request failed: {}", error.without_url()))?
            .json_limited(home::MAX_JSON_BYTES)
            .map_err(|error| format!("mysubs subtitles parse failed: {error}"))?;
        Ok(response
            .data
            .into_iter()
            .take(limit)
            .map(|s| {
                let language = if s.language.name.is_empty() {
                    s.language.code.clone()
                } else {
                    s.language.name
                };
                Subtitle {
                    id: s.id.to_string(),
                    language,
                    language_code: s.language.code,
                    format: s.file.format,
                    size_bytes: s.file.size,
                    verified: s.is_verified,
                    downloads: s.download_count,
                    download_url: if s.urls.download.is_empty() {
                        s.urls.page
                    } else {
                        s.urls.download
                    },
                    srt_url: if s.urls.srt.is_empty() {
                        format!("{}/s/{}.srt", self.base, s.id)
                    } else {
                        s.urls.srt
                    },
                }
            })
            .collect())
    }
}

/// Save subtitle bytes under the app's private files dir as
/// `subtitles/<file>`; returns the path for the player hand-off.
pub fn save_subtitle(slug: &str, language_code: &str, bytes: &[u8]) -> Result<String, String> {
    let file_name = subtitle_file_name(slug, language_code);
    let Some(path) = crate::prefs::data_file(&format!("subtitles/{file_name}")) else {
        return Err("no writable storage".to_string());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("mkdir failed: {error}"))?;
    }
    std::fs::write(&path, bytes).map_err(|error| format!("write failed: {error}"))?;
    Ok(path.display().to_string())
}

/// File name for a saved subtitle: slug + language code, sanitized to
/// alphanumerics/dashes so a hostile feed cannot escape the directory.
fn subtitle_file_name(slug: &str, language_code: &str) -> String {
    fn clean(value: &str) -> String {
        let cleaned: String = value
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let trimmed = cleaned.trim_matches('-').to_string();
        if trimmed.is_empty() {
            "sub".to_string()
        } else {
            trimmed
        }
    }
    format!("{}.{}.srt", clean(slug), clean(language_code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_file_names_are_sanitized() {
        assert_eq!(
            subtitle_file_name("the-matrix-1999", "en"),
            "the-matrix-1999.en.srt"
        );
        // Path traversal, slashes and dots all collapse; empty parts fall
        // back to "sub".
        assert_eq!(
            subtitle_file_name("../../etc/passwd", ""),
            "etc-passwd.sub.srt"
        );
        assert_eq!(subtitle_file_name("…", ".."), "sub.sub.srt");
    }

    #[test]
    fn mysubs_search_live_shape_parses() {
        // Live /api/v1/search?q=matrix&page=1 (links is an array, ignored).
        let json = r#"{"data":[{"slug":"the-matrix-1999","name":"The Matrix","year":1999,"type":"movie","subtitles_count":40,"languages":["ar","da","en"],"url":"https://www.mysubs.org/subtitles/the-matrix-1999"}],"links":[{"url":null,"label":"&laquo; Previous","page":null,"active":false}],"meta":{"current_page":1,"per_page":24,"total":2}}"#;
        let resp: SearchResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.data.len(), 1);
        assert_eq!(resp.data[0].name, "The Matrix");
        assert_eq!(resp.data[0].kind.as_deref(), Some("movie"));
        assert_eq!(resp.data[0].subtitles_count, Some(40));
    }

    #[test]
    fn mysubs_title_subtitles_live_shape_parses() {
        // Live /api/v1/titles/the-matrix-1999/subtitles?language=en item.
        let json = r#"{"data":[{"id":35459,"language":{"code":"en","name":"English"},"title":{"slug":"the-matrix-1999","name":"The Matrix","year":1999,"type":"movie"},"episode":null,"file":{"name":"2026/05/2062/the-matrix.en.35459.srt","size":87708,"format":"srt"},"is_default":false,"is_verified":false,"votes":{"up":0,"down":0},"download_count":11,"uploader":"a community member","urls":{"page":"https://www.mysubs.org/subtitles/the-matrix-1999/en","srt":"https://www.mysubs.org/s/35459.srt","vtt":"https://www.mysubs.org/s/35459.vtt","download":"https://www.mysubs.org/dl/35459"},"updated_at":"2026-11-28T23:50:09+10:00"}],"meta":{"current_page":1,"per_page":50,"total":40}}"#;
        let resp: TitleSubtitlesResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.data.len(), 1);
        let raw = &resp.data[0];
        assert_eq!(raw.id, 35459);
        assert_eq!(raw.language.name, "English");
        assert_eq!(raw.file.size, 87708);
        assert_eq!(raw.file.format, "srt");
        assert_eq!(raw.download_count, 11);
        assert_eq!(raw.urls.download, "https://www.mysubs.org/dl/35459");
    }

    #[test]
    fn empty_base_defaults_to_mysubs() {
        let source = MySubs::new("");
        assert_eq!(source.base, crate::config::MYSUBS_BASE_URL);
    }
}
