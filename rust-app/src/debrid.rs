//! Debrid resolution through Premiumize, TorBox or Real-Debrid (thin REST, no
//! SDK).
//!
//! All three turn a magnet link into a direct URL the player can open: add
//! the magnet, poll until the service has the files, request a download link.
//! All calls block; run them off the UI thread.
//!
//! Contracts verified 2026-12-25 against the live API docs: TorBox
//! `createtorrent` takes multipart/form-data; Real-Debrid and Premiumize use
//! `Authorization: Bearer <key>` (Premiumize `apikey`/`pin` query params are
//! legacy); Premiumize's magnet submit is `/api/transfer/create` with `src`
//! (the old `/api/torrent/create` route now serves a 404 HTML page).
//!
//! Request URLs are stripped from transport errors because TorBox's
//! `requestdl` carries the API key in the query string.

use std::time::Duration;

use reqwest::blocking::{RequestBuilder, Response};
use serde::Deserialize;

use crate::config::{DEBRID_MAX_POLLS, DEBRID_POLL_DELAY_MS, RuntimeConfig};
use crate::home;
use crate::home::JsonLimited as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Provider {
    Premiumize,
    TorBox,
    RealDebrid,
}

/// TorBox wraps every response in `{success, detail, data}`.
#[derive(Debug, Deserialize)]
struct TorBoxResponse<T> {
    success: bool,
    #[serde(default)]
    detail: Option<String>,
    data: Option<T>,
}

#[derive(Debug, Deserialize)]
struct TorBoxCreated {
    /// Absent when the torrent was queued instead of added.
    #[serde(default)]
    torrent_id: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct TorBoxTorrent {
    #[serde(default)]
    download_state: String,
    #[serde(default)]
    download_finished: bool,
    #[serde(default)]
    download_present: bool,
    /// `null` until the download has finished.
    #[serde(default)]
    files: Option<Vec<TorBoxFile>>,
}

#[derive(Debug, Deserialize)]
struct TorBoxFile {
    id: u64,
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Deserialize)]
struct RdAdded {
    id: String,
}

#[derive(Debug, Deserialize)]
struct RdInfo {
    status: String,
    #[serde(default)]
    links: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RdUnrestricted {
    download: String,
}

/// The signed-in TorBox account.
#[derive(Debug, PartialEq, Eq)]
pub struct TorBoxAccount {
    pub plan: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TorBoxMe {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    data: Option<TorBoxUserData>,
}

#[derive(Debug, Deserialize)]
struct TorBoxUserData {
    /// Success shape unverified: accept a plan name or a numeric tier.
    #[serde(default)]
    plan: Option<serde_json::Value>,
}

/// Validate a TorBox API key and read the account behind it. The body is read
/// whatever the HTTP status, so TorBox's own error code reaches the user.
pub fn torbox_account(key: &str, cfg: &RuntimeConfig) -> Result<TorBoxAccount, String> {
    let response = home::client()?
        .get(format!("{}/v1/api/user/me", cfg.debrid_base_url))
        .bearer_auth(key)
        .send()
        .map_err(|error| error.without_url().to_string())?;
    let status = response.status();
    match response.json_limited::<TorBoxMe>(home::MAX_JSON_BYTES) {
        Ok(me) => account_from(me),
        Err(_) if !status.is_success() => Err(format!("HTTP {status}")),
        Err(error) => Err(error),
    }
}

fn account_from(me: TorBoxMe) -> Result<TorBoxAccount, String> {
    if !me.success {
        return Err(me
            .error
            .or(me.detail)
            .unwrap_or_else(|| "auth failed".to_string()));
    }
    let plan = me.data.and_then(|data| match data.plan? {
        serde_json::Value::String(name) if !name.is_empty() => Some(name),
        serde_json::Value::Number(tier) => Some(tier.to_string()),
        _ => None,
    });
    Ok(TorBoxAccount { plan })
}

/// Resolve a magnet through TorBox to a direct URL of its largest file.
pub fn torbox_resolve(cfg: &RuntimeConfig, magnet: &str) -> Result<String, String> {
    let key = cfg
        .debrid_key
        .as_deref()
        .ok_or("torbox: no key configured")?;
    let client = home::client()?;
    let api = format!("{}/v1/api/torrents", cfg.debrid_base_url);

    // TorBox create endpoints require multipart/form-data, not urlencoded.
    let created: TorBoxCreated = torbox_data(post_multipart(
        client.post(format!("{api}/createtorrent")).bearer_auth(key),
        "magnet",
        magnet,
    ))?;
    let id = created
        .torrent_id
        .ok_or("torbox: torrent was queued, not added")?;

    for _ in 0..DEBRID_MAX_POLLS {
        let torrent: TorBoxTorrent = torbox_data(
            client
                .get(format!("{api}/myitem?id={id}&bypass_cache=true"))
                .bearer_auth(key),
        )?;
        if let Some(file_id) = ready_file(&torrent)? {
            return torbox_data(client.get(format!(
                "{api}/requestdl?token={}&torrent_id={id}&file_id={file_id}",
                home::encode_query(key)
            )));
        }
        sleep_between_polls();
    }
    Err(format!(
        "torbox: torrent {id} not ready after {DEBRID_MAX_POLLS} polls"
    ))
}

/// Resolve a magnet through Real-Debrid to a direct URL of its first link.
pub fn realdebrid_resolve(cfg: &RuntimeConfig, magnet: &str) -> Result<String, String> {
    let key = cfg
        .rd_key
        .as_deref()
        .ok_or("realdebrid: no key configured")?;
    let client = home::client()?;
    let api = format!("{}/rest/1.0", cfg.rd_base_url);

    let added: RdAdded = rd_json(post_form(
        client
            .post(format!("{api}/torrents/addMagnet"))
            .bearer_auth(key),
        "magnet",
        magnet,
    ))?;
    let id = home::encode_query(&added.id);

    for _ in 0..DEBRID_MAX_POLLS {
        let info: RdInfo = rd_json(
            client
                .get(format!("{api}/torrents/info/{id}"))
                .bearer_auth(key),
        )?;
        match info.status.as_str() {
            "downloaded" => {
                let link = info.links.first().ok_or("realdebrid: no links")?;
                let unrestricted: RdUnrestricted = rd_json(post_form(
                    client
                        .post(format!("{api}/unrestrict/link"))
                        .bearer_auth(key),
                    "link",
                    link,
                ))?;
                return Ok(unrestricted.download);
            }
            // Only valid once the magnet has been converted; answers 204.
            "waiting_files_selection" => {
                rd_send(post_form(
                    client
                        .post(format!("{api}/torrents/selectFiles/{id}"))
                        .bearer_auth(key),
                    "files",
                    "all",
                ))
                .map_err(|error| format!("realdebrid: {error}"))?;
            }
            "magnet_error" | "error" | "virus" | "dead" => {
                return Err(format!("realdebrid: torrent status {}", info.status));
            }
            _ => {}
        }
        sleep_between_polls();
    }
    Err(format!(
        "realdebrid: torrent not ready after {DEBRID_MAX_POLLS} polls"
    ))
}

/// The signed-in Real-Debrid account.
#[derive(Debug, PartialEq, Eq)]
pub struct RealDebridAccount {
    pub username: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RdUser {
    #[serde(default)]
    username: Option<String>,
}

/// Error body Real-Debrid sends with a non-2xx response (`bad_token`, ...).
#[derive(Debug, Deserialize)]
struct RdError {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

/// Validate a Real-Debrid API token against `/rest/1.0/user`. The error body
/// is read so Real-Debrid's own `bad_token` error reaches the user.
pub fn realdebrid_account(token: &str, cfg: &RuntimeConfig) -> Result<RealDebridAccount, String> {
    let user: RdUser = rd_json(
        home::client()?
            .get(format!("{}/rest/1.0/user", cfg.rd_base_url))
            .bearer_auth(token),
    )?;
    Ok(RealDebridAccount {
        username: user.username,
    })
}

/// The signed-in Premiumize account.
#[derive(Debug, PartialEq, Eq)]
pub struct PremiumizeAccount {
    pub premium: bool,
}

#[derive(Debug, Deserialize)]
struct PmAccountInfo {
    /// Unix expiry time; `false`/`0`/absent on free accounts.
    #[serde(default)]
    premium_until: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct PmCreated {
    id: String,
}

#[derive(Debug, Deserialize)]
struct PmTransfers {
    #[serde(default)]
    transfers: Vec<PmTransfer>,
}

#[derive(Debug, Deserialize)]
struct PmTransfer {
    id: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    folder_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PmFolder {
    #[serde(default)]
    content: Vec<PmItem>,
}

#[derive(Debug, Deserialize)]
struct PmItem {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    link: Option<String>,
    /// Number or numeric string.
    #[serde(default)]
    size: Option<serde_json::Value>,
}

/// Validate a Premiumize API key and read the account behind it.
pub fn premiumize_account(key: &str, cfg: &RuntimeConfig) -> Result<PremiumizeAccount, String> {
    let url = format!("{}/api/account/info", cfg.premiumize_base_url);
    let info: PmAccountInfo = premiumize_call(home::client()?.get(url).bearer_auth(key))?;
    Ok(PremiumizeAccount {
        premium: premium_active(info.premium_until.as_ref(), home::now_seconds() as f64),
    })
}

/// Resolve a magnet through Premiumize to a direct URL of its largest file.
pub fn premiumize_resolve(cfg: &RuntimeConfig, magnet: &str) -> Result<String, String> {
    let key = cfg
        .premiumize_key
        .as_deref()
        .ok_or("premiumize: no key configured")?;
    premiumize_fetch(cfg, key, magnet).map_err(|error| format!("premiumize: {error}"))
}

fn premiumize_fetch(cfg: &RuntimeConfig, key: &str, magnet: &str) -> Result<String, String> {
    let client = home::client()?;
    let api = format!("{}/api", cfg.premiumize_base_url);

    let created: PmCreated = premiumize_call(
        client
            .post(format!("{api}/transfer/create"))
            .bearer_auth(key)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!("src={}", home::encode_query(magnet))),
    )?;

    for _ in 0..DEBRID_MAX_POLLS {
        let list: PmTransfers =
            premiumize_call(client.get(format!("{api}/transfer/list")).bearer_auth(key))?;
        if let Some(folder) = finished_folder(&list, &created.id)? {
            let listing: PmFolder = premiumize_call(client.get(format!(
                "{api}/folder/list?id={}",
                home::encode_query(&folder)
            )).bearer_auth(key))?;
            return largest_link(listing).ok_or_else(|| "no playable file".to_string());
        }
        sleep_between_polls();
    }
    Err(format!(
        "transfer {} not ready after {DEBRID_MAX_POLLS} polls",
        created.id
    ))
}

/// Premiumize answers HTTP 200 even for auth failures, so the JSON `status`
/// field decides; the HTTP status only explains an unreadable body.
fn premiumize_call<T: serde::de::DeserializeOwned>(request: RequestBuilder) -> Result<T, String> {
    let response = request
        .send()
        .map_err(|error| error.without_url().to_string())?;
    let status = response.status();
    match response.json_limited::<serde_json::Value>(home::MAX_JSON_BYTES) {
        Ok(body) => unwrap_premiumize(body),
        Err(_) if !status.is_success() => Err(format!("HTTP {status}")),
        Err(error) => Err(error),
    }
}

fn unwrap_premiumize<T: serde::de::DeserializeOwned>(body: serde_json::Value) -> Result<T, String> {
    if body["status"] != "success" {
        return Err(body["message"]
            .as_str()
            .unwrap_or("request failed")
            .to_string());
    }
    serde_json::from_value(body).map_err(|error| error.to_string())
}

fn premium_active(until: Option<&serde_json::Value>, now: f64) -> bool {
    match until {
        Some(serde_json::Value::Number(time)) => time.as_f64().is_some_and(|time| time > now),
        Some(serde_json::Value::String(text)) => match text.parse::<f64>() {
            Ok(time) => time > now,
            Err(_) => !text.is_empty(),
        },
        Some(serde_json::Value::Bool(active)) => *active,
        _ => false,
    }
}

/// The transfer's folder once it has finished, `None` while still in progress.
fn finished_folder(list: &PmTransfers, id: &str) -> Result<Option<String>, String> {
    let Some(transfer) = list.transfers.iter().find(|transfer| transfer.id == id) else {
        return Ok(None);
    };
    match transfer.status.as_str() {
        // Seeding means the torrent finished downloading and is available.
        "finished" | "seeding" => transfer
            .folder_id
            .clone()
            .map(Some)
            .ok_or_else(|| "finished transfer has no folder".to_string()),
        "failed" | "error" | "banned" | "deleted" | "timeout" => {
            Err(format!("transfer status {}", transfer.status))
        }
        _ => Ok(None),
    }
}

/// The largest file's link; the first one when sizes are missing.
fn largest_link(folder: PmFolder) -> Option<String> {
    let mut best: Option<(u64, String)> = None;
    for item in folder.content {
        let Some(link) = item
            .link
            .filter(|link| item.kind == "file" && !link.is_empty())
        else {
            continue;
        };
        let size = match item.size {
            Some(serde_json::Value::Number(size)) => size.as_u64().unwrap_or(0),
            Some(serde_json::Value::String(size)) => size.parse().unwrap_or(0),
            _ => 0,
        };
        if best.as_ref().is_none_or(|(largest, _)| size > *largest) {
            best = Some((size, link));
        }
    }
    best.map(|(_, link)| link)
}

/// Resolve a magnet with whichever provider is configured: Premiumize, then
/// TorBox, then Real-Debrid.
pub fn resolve_magnet(cfg: &RuntimeConfig, magnet: &str) -> Result<String, String> {
    match choose_provider(cfg) {
        Some(Provider::Premiumize) => premiumize_resolve(cfg, magnet),
        Some(Provider::TorBox) => torbox_resolve(cfg, magnet),
        Some(Provider::RealDebrid) => realdebrid_resolve(cfg, magnet),
        None => Err("debrid: no provider configured".to_string()),
    }
}

fn choose_provider(cfg: &RuntimeConfig) -> Option<Provider> {
    if cfg.premiumize_key.is_some() {
        Some(Provider::Premiumize)
    } else if cfg.debrid_key.is_some() {
        Some(Provider::TorBox)
    } else if cfg.rd_key.is_some() {
        Some(Provider::RealDebrid)
    } else {
        None
    }
}

/// The largest file's id once the torrent is downloadable, `None` while it is
/// still in progress.
fn ready_file(torrent: &TorBoxTorrent) -> Result<Option<u64>, String> {
    if matches!(torrent.download_state.as_str(), "error" | "missingFiles") {
        return Err(format!("torbox: torrent state {}", torrent.download_state));
    }
    if !(torrent.download_finished && torrent.download_present) {
        return Ok(None);
    }
    Ok(torrent
        .files
        .iter()
        .flatten()
        .max_by_key(|file| file.size)
        .map(|file| file.id))
}

/// Attach one urlencoded form field (reqwest's `form` feature is not enabled).
fn post_form(request: RequestBuilder, field: &str, value: &str) -> RequestBuilder {
    request
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!("{field}={}", home::encode_query(value)))
}

/// One-field multipart/form-data body and its content type. TorBox's create
/// endpoint documents multipart/form-data only, and reqwest's `multipart`
/// feature is not enabled, so the envelope is built by hand.
fn multipart_body(field: &str, value: &str) -> (String, String) {
    const BOUNDARY: &str = "----HighTVBoundary7MA4YWxkTrZu0gW";
    let content_type = format!("multipart/form-data; boundary={BOUNDARY}");
    let body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n--{BOUNDARY}--\r\n"
    );
    (content_type, body)
}

fn post_multipart(request: RequestBuilder, field: &str, value: &str) -> RequestBuilder {
    let (content_type, body) = multipart_body(field, value);
    request.header("content-type", content_type).body(body)
}

/// Send, turning transport failures and non-2xx statuses into errors.
fn send(request: RequestBuilder) -> Result<Response, String> {
    request
        .send()
        .and_then(Response::error_for_status)
        .map_err(|error| error.without_url().to_string())
}

/// Send a Real-Debrid request. A non-2xx status reads Real-Debrid's error
/// body so its message (`bad_token`, `unavailable_file`, ...) reaches the user.
fn rd_send(request: RequestBuilder) -> Result<Response, String> {
    let response = request
        .send()
        .map_err(|error| error.without_url().to_string())?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    match response.json_limited::<RdError>(home::MAX_JSON_BYTES) {
        Ok(body) => Err(body
            .error_description
            .or(body.error)
            .unwrap_or_else(|| format!("HTTP {status}"))),
        Err(_) => Err(format!("HTTP {status}")),
    }
}

fn rd_json<T: serde::de::DeserializeOwned>(request: RequestBuilder) -> Result<T, String> {
    rd_send(request)
        .and_then(|response| response.json_limited(home::MAX_JSON_BYTES))
        .map_err(|error| format!("realdebrid: {error}"))
}

fn torbox_data<T: serde::de::DeserializeOwned>(request: RequestBuilder) -> Result<T, String> {
    send(request)
        .and_then(|response| response.json_limited(home::MAX_JSON_BYTES))
        .and_then(unwrap_torbox)
        .map_err(|error| format!("torbox: {error}"))
}

fn unwrap_torbox<T>(response: TorBoxResponse<T>) -> Result<T, String> {
    match response.data {
        Some(data) if response.success => Ok(data),
        _ => Err(response
            .detail
            .unwrap_or_else(|| "request failed".to_string())),
    }
}

fn sleep_between_polls() {
    std::thread::sleep(Duration::from_millis(DEBRID_POLL_DELAY_MS));
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAGNET: &str = "magnet:?xt=urn:btih:abcdef1234567890abcdef1234567890abcdef12";

    fn config(rd_key: Option<&str>, debrid_key: Option<&str>) -> RuntimeConfig {
        let mut cfg = RuntimeConfig::load();
        cfg.rd_key = rd_key.map(str::to_string);
        cfg.debrid_key = debrid_key.map(str::to_string);
        cfg.premiumize_key = None;
        cfg
    }

    fn torbox_torrent(body: &str) -> TorBoxTorrent {
        unwrap_torbox(serde_json::from_str(body).expect("parses")).expect("data")
    }

    #[test]
    fn parses_torbox_wrapper_and_picks_largest_file() {
        let pending = torbox_torrent(
            r#"{"success":true,"error":null,"detail":"ok","data":{"id":7,
                "download_state":"downloading","download_finished":false,
                "download_present":false,"files":null}}"#,
        );
        assert_eq!(ready_file(&pending), Ok(None));
        let ready = torbox_torrent(
            r#"{"success":true,"detail":"ok","data":{"download_state":"cached",
                "download_finished":true,"download_present":true,
                "files":[{"id":0,"size":10},{"id":1,"size":900},{"id":2,"size":5}]}}"#,
        );
        assert_eq!(ready_file(&ready), Ok(Some(1)));
        let failed = torbox_torrent(r#"{"success":true,"data":{"download_state":"error"}}"#);
        assert!(ready_file(&failed).is_err());
    }

    #[test]
    fn torbox_failure_reports_detail() {
        let response: TorBoxResponse<String> =
            serde_json::from_str(r#"{"success":false,"detail":"Bad token","data":null}"#)
                .expect("parses");
        assert_eq!(unwrap_torbox(response), Err("Bad token".to_string()));
    }

    #[test]
    fn torbox_account_reports_the_error_code() {
        // Verified unauthenticated response of /v1/api/user/me.
        let me: TorBoxMe = serde_json::from_str(
            r#"{"success":false,"error":"NO_AUTH","detail":"Please provide a valid API token.","data":null}"#,
        )
        .expect("parses");
        assert_eq!(account_from(me), Err("NO_AUTH".to_string()));
    }

    #[test]
    fn torbox_account_reads_the_plan() {
        // Synthetic: the success shape is pending live verification.
        for (body, plan) in [
            (
                r#"{"success":true,"data":{"plan":"Pro","email":"a@b.c"}}"#,
                Some("Pro"),
            ),
            (r#"{"success":true,"data":{"plan":2}}"#, Some("2")),
            (r#"{"success":true,"data":{}}"#, None),
        ] {
            let me: TorBoxMe = serde_json::from_str(body).expect("parses");
            assert_eq!(account_from(me).expect("account").plan.as_deref(), plan);
        }
    }

    fn premiumize_body<T: serde::de::DeserializeOwned>(body: &str) -> Result<T, String> {
        unwrap_premiumize(serde_json::from_str(body).expect("json"))
    }

    #[test]
    fn premiumize_auth_error_reports_the_message() {
        // Verified unauthenticated response of /api/account/info (HTTP 200).
        let info: Result<PmAccountInfo, String> = premiumize_body(
            r#"{"status":"error","message":"Not logged in.","code":"authentication_failed"}"#,
        );
        assert_eq!(info.unwrap_err(), "Not logged in.");
    }

    #[test]
    fn premiumize_premium_needs_a_future_expiry() {
        // ASSUMED shape, pending live probe.
        for (body, premium) in [
            (r#"{"status":"success","premium_until":2000}"#, true),
            (
                r#"{"status":"success","premium_until":"2000","user_id":7}"#,
                true,
            ),
            (r#"{"status":"success","premium_until":500}"#, false),
            (r#"{"status":"success","premium_until":false}"#, false),
            (r#"{"status":"success"}"#, false),
        ] {
            let info: PmAccountInfo = premiumize_body(body).expect("account");
            assert_eq!(
                premium_active(info.premium_until.as_ref(), 1000.0),
                premium,
                "{body}"
            );
        }
    }

    #[test]
    fn premiumize_transfer_states() {
        // ASSUMED shape, pending live probe.
        let created: PmCreated =
            premiumize_body(r#"{"status":"success","id":"T1","type":"torrent"}"#).expect("created");
        let list: PmTransfers = premiumize_body(
            r#"{"status":"success","transfers":[
                {"id":"T1","status":"finished","folder_id":"F1"},
                {"id":"T2","status":"running","folder_id":null},
                {"id":"T3","status":"failed"},
                {"id":"T4","status":"error"},
                {"id":"T5","status":"seeding","folder_id":"F5"},
                {"id":"T6","status":"banned"}]}"#,
        )
        .expect("list");
        assert_eq!(
            finished_folder(&list, &created.id),
            Ok(Some("F1".to_string()))
        );
        assert_eq!(finished_folder(&list, "T2"), Ok(None));
        assert_eq!(finished_folder(&list, "missing"), Ok(None));
        assert!(finished_folder(&list, "T3").is_err());
        assert!(finished_folder(&list, "T4").is_err());
        assert_eq!(finished_folder(&list, "T5"), Ok(Some("F5".to_string())));
        assert!(finished_folder(&list, "T6").is_err());
    }

    #[test]
    fn torbox_create_body_is_multipart_with_the_magnet_field() {
        let (content_type, body) = multipart_body("magnet", MAGNET);
        assert!(content_type.starts_with("multipart/form-data; boundary="));
        let boundary = content_type.split("boundary=").nth(1).expect("boundary");
        assert!(body.starts_with(&format!("--{boundary}\r\n")));
        assert!(body.contains("Content-Disposition: form-data; name=\"magnet\"\r\n\r\n"));
        assert!(body.contains(MAGNET));
        assert!(body.ends_with(&format!("\r\n--{boundary}--\r\n")));
    }

    #[test]
    fn premiumize_picks_the_largest_file() {
        // ASSUMED shape, pending live probe.
        let folder: PmFolder = premiumize_body(
            r#"{"status":"success","content":[
                {"type":"file","name":"a.nfo","size":10,"link":"https://x/nfo"},
                {"type":"folder","name":"sub","size":9999},
                {"type":"file","name":"film.mkv","size":"900","link":"https://x/film"},
                {"type":"file","name":"b.srt","size":20,"link":"https://x/srt"}]}"#,
        )
        .expect("folder");
        assert_eq!(largest_link(folder).as_deref(), Some("https://x/film"));
        let unsized_files: PmFolder = premiumize_body(
            r#"{"status":"success","content":[
                {"type":"file","link":"https://x/first"},{"type":"file","link":"https://x/second"}]}"#,
        )
        .expect("folder");
        assert_eq!(
            largest_link(unsized_files).as_deref(),
            Some("https://x/first")
        );
    }

    #[test]
    fn parses_realdebrid_info() {
        let info: RdInfo = serde_json::from_str(
            r#"{"id":"ABC","status":"downloaded","progress":100,
                "links":["https://real-debrid.com/d/AAA","https://real-debrid.com/d/BBB"]}"#,
        )
        .expect("parses");
        assert_eq!(info.status, "downloaded");
        assert_eq!(info.links[0], "https://real-debrid.com/d/AAA");
    }

    #[test]
    fn prefers_premiumize_then_torbox_then_realdebrid() {
        let mut all = config(Some("r"), Some("t"));
        all.premiumize_key = Some("p".to_string());
        assert_eq!(choose_provider(&all), Some(Provider::Premiumize));
        assert_eq!(
            choose_provider(&config(Some("r"), Some("t"))),
            Some(Provider::TorBox)
        );
        assert_eq!(
            choose_provider(&config(Some("r"), None)),
            Some(Provider::RealDebrid)
        );
        assert_eq!(choose_provider(&config(None, None)), None);
    }

    #[test]
    fn missing_keys_are_reported() {
        let cfg = config(None, None);
        assert_eq!(
            torbox_resolve(&cfg, MAGNET),
            Err("torbox: no key configured".to_string())
        );
        assert_eq!(
            realdebrid_resolve(&cfg, MAGNET),
            Err("realdebrid: no key configured".to_string())
        );
        assert_eq!(
            premiumize_resolve(&cfg, MAGNET),
            Err("premiumize: no key configured".to_string())
        );
        assert_eq!(
            resolve_magnet(&cfg, MAGNET),
            Err("debrid: no provider configured".to_string())
        );
    }
}
