//! Home-screen data. The row starts on an offline demo playlist parsed by the
//! real engine, then is replaced by the live iptv-org index fetched over HTTPS
//! (M3 direction: real network data through the same engine path).
//!
//! The guide fetch lives here too: the same client, the same error
//! attribution, and gzip support because providers publish `.xml.gz` guides.

use crate::i18n;
use std::io::Read;
use std::sync::OnceLock;

use hightv_core::m3u;

/// The public IPTV Nexus (dearbulut/iptv) index: 31,000+ channels with
/// twice-daily health checks, merged XMLTV EPG, and automatic failover.
/// `best.m3u` picks one working stream per channel; `online.m3u` lists only
/// streams that passed the last health check.
pub const INDEX_URL: &str = "https://dearbulut.github.io/iptv/playlists/best.m3u";

/// HTTP timeout for playlist fetches (seconds).
const PLAYLIST_TIMEOUT_SECS: u64 = 120;
/// HTTP timeout for guide fetches (seconds).
const GUIDE_TIMEOUT_SECS: u64 = 60;
/// Shared client default for callers that do not set a per-request timeout
/// (playlist and guide requests override it per request).
const SAFETY_NET_TIMEOUT_SECS: u64 = PLAYLIST_TIMEOUT_SECS;
/// gzip magic bytes: a `.xml.gz` guide is detected by its bytes, not the URL.
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];
/// Download caps: the real IPTV Nexus playlist is ~3.2 MB and its gzipped
/// guide ~18 MB inflating to ~162 MB of XML (measured on the Shield
/// 2026-12-23), so these leave headroom while blocking an unbounded body /
/// gzip bomb from exhausting the TV.
pub const MAX_PLAYLIST_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_GUIDE_DOWNLOAD_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_GUIDE_XML_BYTES: u64 = 192 * 1024 * 1024;
/// Per-response cap for provider JSON APIs.
pub const MAX_JSON_BYTES: u64 = 4 * 1024 * 1024;

/// Flatten a reqwest error and every cause under it: the top-level message
/// ("error sending request") hides whether the failure was DNS, TCP, TLS or
/// certificate verification, and on-device logcat is the only witness.
fn describe(error: reqwest::Error) -> String {
    // Strip the URL: callers pass URLs that can carry credentials in the query
    // (playlist/guide overrides, Xtream panels) and these messages reach logs,
    // the UI and phone-pairing JSON. The cause chain still names the failure.
    let error = error.without_url();
    let mut message = error.to_string();
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        message.push_str(" <- ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

/// A single shared blocking client with the compiled-in Mozilla roots.
///
/// Android's rustls-platform-verifier needs a JVM/Context that a
/// NativeActivity never hands us (verified: it panics on device), so verify
/// against webpki-roots instead. One client for the process lifetime keeps
/// connection pooling and TLS session reuse working across fetches.
/// Refuse redirects that downgrade HTTPS to plain HTTP (credentials and
/// tokens must not travel cleartext after a redirect) and keep reqwest's
/// default cap of 10 hops (`previous` starts with the original URL, so more
/// than 10 entries means 10 hops were already followed).
fn redirect_allowed(previous: &[reqwest::Url], next: &reqwest::Url) -> Result<(), &'static str> {
    if previous.len() > 10 {
        return Err("too many redirects");
    }
    if let Some(last) = previous.last()
        && last.scheme() == "https"
        && next.scheme() == "http"
    {
        return Err("redirect downgraded HTTPS to plain HTTP");
    }
    Ok(())
}

pub fn client() -> Result<&'static reqwest::blocking::Client, String> {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    Ok(CLIENT.get_or_init(|| {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let provider = std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("safe default TLS versions exist")
            .with_root_certificates(roots)
            .with_no_client_auth();
        let redirect = reqwest::redirect::Policy::custom(|attempt| {
            match redirect_allowed(attempt.previous(), attempt.url()) {
                Ok(()) => attempt.follow(),
                Err(reason) => attempt.error(reason),
            }
        });
        reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(SAFETY_NET_TIMEOUT_SECS))
            .tls_backend_preconfigured(tls)
            .redirect(redirect)
            .build()
            .expect("reqwest client builds")
    }))
}

/// Percent-encode a user or API query so every character is safe in a URL
/// path or query segment (non-alphanumerics become %XX).
pub fn encode_query(input: &str) -> String {
    use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
    // RFC 3986 unreserved characters stay literal: hyphens in API keys and
    // dots in hostnames are valid in a path or query segment.
    const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~');
    utf8_percent_encode(input, UNRESERVED).to_string()
}

pub(crate) fn get_bytes(
    url: &str,
    timeout_seconds: u64,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    get_bytes_as(url, None, timeout_seconds, max_bytes)
}

/// `get_bytes` with a `User-Agent` for providers that reject anonymous ones.
pub(crate) fn get_bytes_as(
    url: &str,
    user_agent: Option<&str>,
    timeout_seconds: u64,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    let mut request = client()?.get(url);
    if let Some(agent) = user_agent {
        request = request.header(reqwest::header::USER_AGENT, agent);
    }
    let response = request
        .timeout(std::time::Duration::from_secs(timeout_seconds))
        .send()
        .map_err(describe)?
        .error_for_status()
        .map_err(describe)?;
    read_bounded(response, max_bytes)
}

/// Read a response body up to `max_bytes`, checking Content-Length first and
/// enforcing the cap while streaming (never buffers more than limit+1 bytes).
fn read_bounded(response: reqwest::blocking::Response, max_bytes: u64) -> Result<Vec<u8>, String> {
    if let Some(length) = response.content_length()
        && length > max_bytes {
            return Err(format!(
                "response too large: {length} bytes (limit {max_bytes})"
            ));
        }
    let mut body = Vec::new();
    response
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut body)
        .map_err(|e| format!("read body: {e}"))?;
    if body.len() as u64 > max_bytes {
        return Err(format!("response exceeds {max_bytes} bytes"));
    }
    Ok(body)
}

/// Bounded JSON decode for provider responses.
pub trait JsonLimited {
    fn json_limited<T: serde::de::DeserializeOwned>(self, max_bytes: u64) -> Result<T, String>;
}

impl JsonLimited for reqwest::blocking::Response {
    fn json_limited<T: serde::de::DeserializeOwned>(self, max_bytes: u64) -> Result<T, String> {
        let body = read_bounded(self, max_bytes)?;
        serde_json::from_slice(&body).map_err(|error| error.to_string())
    }
}

/// Fetch a playlist URL and return it with its channels cut to `limit`.
/// The `#EXTM3U` header's guide links are kept: the Guide screen reads them.
///
/// Blocking on purpose: the caller runs it on a background thread and hands
/// the result back to the UI thread, so the window never waits on the network.
pub fn fetch_playlist(url: &str, limit: usize) -> Result<m3u::Playlist, String> {
    let bytes = get_bytes(url, PLAYLIST_TIMEOUT_SECS, MAX_PLAYLIST_BYTES)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut playlist = m3u::parse(&text);
    // An empty playlist is a valid answer (the empty state), not an error.
    playlist.channels.truncate(limit);
    Ok(playlist)
}

/// Fetch an XMLTV guide. The body may be gzipped (iptv-org's index names a
/// `.xml.gz` guide), detected by its magic bytes rather than the URL.
/// `xml_cap` bounds the inflated text (the config scales it to the device).
pub fn fetch_guide(url: &str, xml_cap: u64) -> Result<String, String> {
    let bytes = get_bytes(url, GUIDE_TIMEOUT_SECS, MAX_GUIDE_DOWNLOAD_BYTES)?;
    if bytes.starts_with(&GZIP_MAGIC) {
        decode_gzip_limited(&bytes, xml_cap)
    } else {
        // XMLTV is often ISO-8859-1; the parser only needs the ASCII tags.
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// Inflate a gzipped guide with a hard output cap (blocks gzip bombs).
fn decode_gzip_limited(bytes: &[u8], max_bytes: u64) -> Result<String, String> {
    let mut text = String::new();
    flate2::read::GzDecoder::new(bytes)
        .take(max_bytes.saturating_add(1))
        .read_to_string(&mut text)
        .map_err(|error| format!("gunzip failed: {error}"))?;
    if text.len() as u64 > max_bytes {
        return Err(format!("guide XML exceeds {max_bytes} bytes"));
    }
    Ok(text)
}

/// Seconds since the Unix epoch.
pub fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// A 24-hour `HH:MM` clock string (e.g. from a feed) in the chosen format:
/// `18:30` in 24-hour, `6:30 PM` in 12-hour. Anything unparseable passes
/// through unchanged.
pub fn hhmm_text(hhmm: &str, h24: bool) -> String {
    let Some((hours, minutes)) = hhmm.split_once(':') else {
        return hhmm.to_string();
    };
    let (Ok(hour), Ok(minute)) = (hours.parse::<u32>(), minutes.parse::<u32>()) else {
        return hhmm.to_string();
    };
    if hour > 23 || minute > 59 {
        return hhmm.to_string();
    }
    if h24 {
        format!("{hour:02}:{minute:02}")
    } else {
        let half = if hour < 12 { "AM" } else { "PM" };
        format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
    }
}

/// The top-bar clock: 24-hour `HH:MM` or 12-hour `H:MM AM`, optionally with
/// seconds, in local time.
pub fn wall_clock(epoch: i64, utc_offset: i64, h24: bool, seconds: bool) -> String {
    let local = (epoch + utc_offset).rem_euclid(86_400);
    let (hour, minute) = (local / 3600, (local / 60) % 60);
    let tail = if seconds {
        format!(":{:02}", local % 60)
    } else {
        String::new()
    };
    if h24 {
        format!("{hour:02}:{minute:02}{tail}")
    } else {
        let half = if hour < 12 { "AM" } else { "PM" };
        format!("{}:{minute:02}{tail} {half}", (hour + 11) % 12 + 1)
    }
}

/// Civil (year, month, day) for a day count since 1970-01-01 (Howard
/// Hinnant's civil-from-days algorithm, proleptic Gregorian calendar).
pub(crate) fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    (year, month, day)
}

/// Weekday + day + short month (e.g. "Tue 22 Dec") in local time, from an
/// epoch second and the device's UTC offset. Pure calendar math, no platform
/// date API needed.
pub fn date_text(epoch: i64, utc_offset: i64) -> String {
    let days = (epoch + utc_offset).div_euclid(86_400);
    let (_, month, day) = civil_from_days(days);
    const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let weekday = WEEKDAYS[days.rem_euclid(7) as usize];
    // The short form is the first three letters of the full name.
    let month_label = &month_name(month)[..3];
    format!("{} {day} {}", i18n::t(weekday), i18n::t(month_label))
}

/// Full English month name, `month` counting from 1.
pub(crate) fn month_name(month: i64) -> &'static str {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    MONTHS[(month - 1) as usize]
}

/// ISO date `YYYY-MM-DD` for an epoch second in local time.
pub fn date_iso(epoch: i64, utc_offset: i64) -> String {
    let days = (epoch + utc_offset).div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feed_clock_strings_follow_the_chosen_format() {
        assert_eq!(hhmm_text("00:00", true), "00:00");
        assert_eq!(hhmm_text("10:30", true), "10:30");
        assert_eq!(hhmm_text("15:00", true), "15:00");
        assert_eq!(hhmm_text("15:00", false), "3:00 PM");
        assert_eq!(hhmm_text("00:05", false), "12:05 AM");
        assert_eq!(hhmm_text("12:30", false), "12:30 PM");
        assert_eq!(hhmm_text("soon", false), "soon");
        assert_eq!(hhmm_text("25:00", false), "25:00");
    }

    #[test]
    fn date_formats_weekday_day_month() {
        // 2026-12-22T12:00:00Z is a Tuesday.
        assert_eq!(date_text(1_797_940_800, 0), "Tue 22 Dec");
        // Epoch day 0 is Thursday 1 Jan 1970.
        assert_eq!(date_text(0, 0), "Thu 1 Jan");
        // Offset crosses midnight into the next day.
        assert_eq!(date_text(0, 37_800), "Thu 1 Jan");
        assert_eq!(date_text(0, 86_400), "Fri 2 Jan");
    }

    /// Serve one canned HTTP/1.0 response (no Content-Length) to one request.
    fn serve_once(status_and_headers: &str, body: &[u8]) -> String {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let head = status_and_headers.to_string();
        let body = body.to_vec();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut scratch = [0u8; 1024];
                let _ = stream.read(&mut scratch);
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });
        format!("http://{addr}/")
    }

    #[test]
    fn get_bytes_rejects_content_length_over_cap() {
        let url = serve_once(
            "HTTP/1.1 200 OK\r\nContent-Length: 4096\r\nConnection: close\r\n\r\n",
            &vec![b'a'; 4096],
        );
        let error = get_bytes(&url, 5, 1024).unwrap_err();
        assert!(error.contains("too large"), "{error}");
    }

    #[test]
    fn get_bytes_caps_streamed_body_without_content_length() {
        let url = serve_once("HTTP/1.0 200 OK\r\n\r\n", &vec![b'b'; 4096]);
        let error = get_bytes(&url, 5, 1024).unwrap_err();
        assert!(error.contains("exceeds 1024 bytes"), "{error}");
    }

    #[test]
    fn get_bytes_accepts_body_under_cap() {
        let url = serve_once(
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n",
            b"data",
        );
        assert_eq!(get_bytes(&url, 5, 1024).unwrap(), b"data");
    }

    #[test]
    fn redirects_stop_https_downgrades_and_keep_the_hop_cap() {
        let https = reqwest::Url::parse("https://provider.example/api").unwrap();
        let http = reqwest::Url::parse("http://provider.example/api").unwrap();
        let next_https = reqwest::Url::parse("https://cdn.example/api").unwrap();
        let loopback = reqwest::Url::parse("http://127.0.0.1:8080/api").unwrap();

        assert!(redirect_allowed(&[], &https).is_ok());
        assert!(redirect_allowed(std::slice::from_ref(&loopback), &https).is_ok());
        assert!(redirect_allowed(std::slice::from_ref(&https), &next_https).is_ok());
        let error = redirect_allowed(std::slice::from_ref(&https), &http).unwrap_err();
        assert!(error.contains("HTTPS"), "{error}");

        // 11 entries in `previous` means 10 hops were already followed.
        let mut chain = vec![https.clone()];
        chain.extend(std::iter::repeat_n(next_https.clone(), 10));
        assert_eq!(chain.len(), 11);
        assert!(redirect_allowed(&chain[..10], &next_https).is_ok());
        assert!(redirect_allowed(&chain, &next_https).is_err());
    }

    #[test]
    fn gzip_inflation_is_bounded() {
        use flate2::Compression;
        use flate2::write::GzEncoder;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        std::io::Write::write_all(&mut encoder, &vec![b'x'; 4096]).unwrap();
        let gz = encoder.finish().unwrap();
        let error = decode_gzip_limited(&gz, 1024).unwrap_err();
        assert!(error.contains("exceeds 1024 bytes"), "{error}");
        let ok = decode_gzip_limited(&gz, 8192).unwrap();
        assert_eq!(ok.len(), 4096);
    }
}
