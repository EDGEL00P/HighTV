//! Phone credential pairing — one-time QR session served by the TV itself.
//!
//! Every credential HighTV accepts is entered from the phone through real HTML
//! `<input>` controls (masked secrets, paste-friendly, no cloud relay), validated
//! against the real provider API on a worker thread, and persisted in redb.
//! The TV shows a QR code + short URL for a single session with a hard TTL;
//! closing the overlay or letting it expire shuts the listener down.
//!
//! Security notes: the pairing token is 256 bits of OS randomness, the URL is
//! LAN-only, no secret is ever logged, and the page forbids external loads via
//! CSP. Plain local HTTP is intentional (a TV cannot serve HTTPS without a
//! trusted LAN certificate); the token + short TTL bound the exposure. Users
//! with a hostile LAN can still use the TV's own on-screen keyboard instead.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::config::{self, RuntimeConfig};
use crate::prefs;

/// Session lifetime; the overlay refreshes the countdown every 500 ms.
pub const SESSION_TTL_SECS: u64 = 600;
/// 256-bit token, hex encoded in the QR URL.
const TOKEN_BYTES: usize = 32;
/// Hard caps on the local HTTP exchange.
const MAX_HEADERS: usize = 8 * 1024;
const MAX_BODY: usize = 16 * 1024;
const IO_TIMEOUT_SECS: u64 = 5;
/// Overall wall-clock budget for one request, so a client dripping bytes
/// cannot hold a connection handler open far past the per-read timeout.
const REQUEST_DEADLINE_SECS: u64 = 10;
/// Concurrent connection handlers; a LAN peer cannot spawn unbounded threads.
const MAX_CONNECTIONS: usize = 16;
const ACCEPT_POLL_MS: u64 = 200;
/// QR quiet zone in modules and pixel size per module.
const QR_QUIET_ZONE: usize = 4;
const QR_MODULE_PX: u32 = 8;

/// One input control on the phone page. All credentials are masked by default;
/// the phone can reveal one with the eye button.
#[derive(Clone, Debug, Serialize)]
pub struct Field {
    /// Form field name and redb credential key — one identity, no drift.
    pub id: &'static str,
    pub label: &'static str,
    pub placeholder: &'static str,
    /// Real HTML input type: always "password" for secrets.
    pub input_type: &'static str,
    pub required: bool,
    pub maxlength: usize,
}

const F_TMDB_TOKEN: &[Field] = &[Field {
    id: prefs::KEY_TMDB_TOKEN,
    label: "User access token",
    placeholder: "Paste the v4 user token",
    input_type: "password",
    required: true,
    maxlength: 4096,
}];

/// One credential group on the phone page.
#[derive(Clone, Debug, Serialize)]
pub struct Provider {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    /// Real HTTPS link to the provider's own API-key page.
    pub docs_url: &'static str,
    pub fields: &'static [Field],
    /// redb keys cleared when the user removes this group.
    pub clear_keys: &'static [&'static str],
}

const F_DEBRID: &[Field] = &[Field {
    id: prefs::KEY_DEBRID_KEY,
    label: "API key",
    placeholder: "Paste your TorBox API key",
    input_type: "password",
    required: true,
    maxlength: 256,
}];
const F_PREMIUMIZE: &[Field] = &[Field {
    id: prefs::KEY_PREMIUMIZE_KEY,
    label: "API key",
    placeholder: "Paste your Premiumize API key",
    input_type: "password",
    required: true,
    maxlength: 256,
}];
const F_RD: &[Field] = &[Field {
    id: prefs::KEY_RD_KEY,
    label: "API token",
    placeholder: "Paste your Real-Debrid API token",
    input_type: "password",
    required: true,
    maxlength: 256,
}];
const F_TMDB: &[Field] = &[Field {
    id: prefs::KEY_TMDB_KEY,
    label: "API key",
    placeholder: "Paste your TMDb v3 API key",
    input_type: "password",
    required: true,
    maxlength: 256,
}];
const F_FANARTTV: &[Field] = &[Field {
    id: prefs::KEY_FANARTTV_KEY,
    label: "API key",
    placeholder: "Paste your Fanart.tv v3 API key",
    input_type: "password",
    required: true,
    maxlength: 256,
}];
const F_RPDB: &[Field] = &[Field {
    id: prefs::KEY_RPDB_KEY,
    label: "API key",
    placeholder: "Paste your RPDB API key",
    input_type: "password",
    required: true,
    maxlength: 256,
}];
const F_XTREAM: &[Field] = &[
    Field {
        id: prefs::KEY_XTREAM_SERVER,
        label: "Server URL",
        placeholder: "http://host:port",
        input_type: "password",
        required: true,
        maxlength: 256,
    },
    Field {
        id: prefs::KEY_XTREAM_USERNAME,
        label: "Username",
        placeholder: "Panel username",
        input_type: "password",
        required: true,
        maxlength: 256,
    },
    Field {
        id: prefs::KEY_XTREAM_PASSWORD,
        label: "Password",
        placeholder: "Panel password",
        input_type: "password",
        required: true,
        maxlength: 256,
    },
];

/// All credentials HighTV knows about, in display order.
pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "torbox",
        label: "TorBox",
        description: "Debrid downloads for Streams",
        docs_url: "https://my.torbox.app/account",
        fields: F_DEBRID,
        clear_keys: &[prefs::KEY_DEBRID_KEY],
    },
    Provider {
        id: "premiumize",
        label: "Premiumize",
        description: "Debrid downloads for Streams",
        docs_url: "https://www.premiumize.me/account",
        fields: F_PREMIUMIZE,
        clear_keys: &[prefs::KEY_PREMIUMIZE_KEY],
    },
    Provider {
        id: "realdebrid",
        label: "Real-Debrid",
        description: "Debrid downloads for Streams",
        docs_url: "https://real-debrid.com/apitoken",
        fields: F_RD,
        clear_keys: &[prefs::KEY_RD_KEY],
    },
    Provider {
        id: "tmdb",
        label: "TMDb API key",
        description: "v3 key for movie backdrop artwork",
        docs_url: "https://www.themoviedb.org/settings/api",
        fields: F_TMDB,
        clear_keys: &[prefs::KEY_TMDB_KEY],
    },
    Provider {
        id: "tmdb_token",
        label: "TMDb user token",
        description: "v4 user access token for your watchlist",
        docs_url: "https://developer.themoviedb.org/v4/docs/authentication-user",
        fields: F_TMDB_TOKEN,
        clear_keys: &[prefs::KEY_TMDB_TOKEN],
    },
    Provider {
        id: "tvdb",
        label: "TheTVDB",
        description: "v4 API key for artwork and favorites",
        docs_url: "https://thetvdb.com/api-information",
        fields: &[
            Field {
                id: prefs::KEY_TVDB_KEY,
                label: "API key",
                placeholder: "Paste your v4 API key",
                input_type: "password",
                required: true,
                maxlength: 256,
            },
            Field {
                id: prefs::KEY_TVDB_PIN,
                label: "Subscriber PIN (optional)",
                placeholder: "Needed for user favorites",
                input_type: "password",
                required: false,
                maxlength: 64,
            },
        ],
        clear_keys: &[prefs::KEY_TVDB_KEY, prefs::KEY_TVDB_PIN],
    },
    Provider {
        id: "trakt",
        label: "Trakt app",
        description: "OAuth app credentials for your watchlist",
        docs_url: "https://trakt.tv/oauth/applications",
        fields: &[
            Field {
                id: prefs::KEY_TRAKT_CLIENT_ID,
                label: "Client ID",
                placeholder: "Paste your Trakt client ID",
                input_type: "password",
                required: true,
                maxlength: 256,
            },
            Field {
                id: prefs::KEY_TRAKT_CLIENT_SECRET,
                label: "Client secret",
                placeholder: "Paste your Trakt client secret",
                input_type: "password",
                required: true,
                maxlength: 256,
            },
        ],
        clear_keys: &[prefs::KEY_TRAKT_CLIENT_ID, prefs::KEY_TRAKT_CLIENT_SECRET],
    },
    Provider {
        id: "simkl",
        label: "Simkl app",
        description: "OAuth V2 app client ID for your watchlist",
        docs_url: "https://simkl.com/settings/developer/",
        fields: &[Field {
            id: prefs::KEY_SIMKL_CLIENT_ID,
            label: "Client ID",
            placeholder: "Paste your Simkl client ID",
            input_type: "password",
            required: true,
            maxlength: 256,
        }],
        clear_keys: &[prefs::KEY_SIMKL_CLIENT_ID],
    },
    Provider {
        id: "fanarttv",
        label: "Fanart.tv",
        description: "Movie and TV backdrop artwork",
        docs_url: "https://www.fanart.tv/fanart-keys",
        fields: F_FANARTTV,
        clear_keys: &[prefs::KEY_FANARTTV_KEY],
    },
    Provider {
        id: "rpdb",
        label: "RPDB",
        description: "Poster and backdrop artwork with ratings",
        docs_url: "https://www.ratingposterdb.com/",
        fields: F_RPDB,
        clear_keys: &[prefs::KEY_RPDB_KEY],
    },
    Provider {
        id: "xtream",
        label: "Xtream Codes",
        description: "IPTV live channels and guide",
        docs_url: "https://github.com/tellytv/telly",
        fields: F_XTREAM,
        clear_keys: &[
            prefs::KEY_XTREAM_SERVER,
            prefs::KEY_XTREAM_USERNAME,
            prefs::KEY_XTREAM_PASSWORD,
        ],
    },
];

/// What the server pushes back to the UI event loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairEvent {
    /// A provider was validated and saved. `detail` is a short status line.
    Saved {
        provider: &'static str,
        label: String,
        detail: String,
    },
    /// A provider's credentials were removed.
    Cleared {
        provider: &'static str,
        label: String,
    },
    /// Session expired (the serve loop reached its TTL). Closing a session
    /// deliberately does not emit this.
    Ended,
}

type Notify = Arc<dyn Fn(PairEvent) + Send + Sync + 'static>;

struct Session {
    token: String,
    started: Instant,
    stop: Arc<AtomicBool>,
    notify: Notify,
    port: u16,
    lan_ip: Option<String>,
}

/// The embedded LAN server for one pairing session.
pub struct PairingServer {
    session: Arc<Session>,
    thread: Option<JoinHandle<()>>,
}

impl PairingServer {
    /// Bind an ephemeral LAN port and start the accept loop.
    pub fn start(notify: Notify) -> Result<Self, String> {
        let listener = TcpListener::bind("0.0.0.0:0").map_err(|e| format!("pair: bind: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("pair: nonblocking: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let token = random_token()?;
        let stop = Arc::new(AtomicBool::new(false));
        let session = Arc::new(Session {
            token,
            started: Instant::now(),
            stop: Arc::clone(&stop),
            notify,
            port,
            lan_ip: lan_ip(),
        });
        let thread = std::thread::spawn({
            let session = Arc::clone(&session);
            move || serve(listener, session)
        });
        log::info!("pair: session ready on port {port}");
        Ok(Self {
            session,
            thread: Some(thread),
        })
    }

    /// `http://<tv-lan-ip>:<port>/p/<token>` — the exact QR payload.
    pub fn url(&self) -> String {
        let host = self.session.lan_ip.as_deref().unwrap_or("127.0.0.1");
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        format!(
            "http://{host}:{}/p/{}",
            self.session.port, self.session.token
        )
    }

    /// The session URL as a scannable RGBA QR image (call on the UI thread).
    pub fn qr_image(&self) -> Option<Image> {
        qr_image(&self.url())
    }

    /// Whole seconds left before the pairing session closes.
    pub fn seconds_left(&self) -> i32 {
        SESSION_TTL_SECS
            .saturating_sub(self.session.started.elapsed().as_secs())
            .min(i32::MAX as u64) as i32
    }

    pub fn expired(&self) -> bool {
        self.session.started.elapsed() >= Duration::from_secs(SESSION_TTL_SECS)
    }
}

impl Drop for PairingServer {
    fn drop(&mut self) {
        self.session.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// OS-random token, hex encoded; never reused or derived from time. Fails
/// closed: if the OS RNG fails, no token is produced and pairing cannot start.
pub(crate) fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| format!("pair: OS random failed: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Detect the LAN address without sending a packet (UDP connect only sets the
/// route). A missing address still lets the user open the URL on the TV itself.
fn lan_ip() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    if ip.is_unspecified() || ip.is_loopback() {
        None
    } else {
        Some(ip.to_string())
    }
}

/// Render a URL as a white-on-dark QR image with a full quiet zone.
pub fn qr_image(url: &str) -> Option<Image> {
    let code = qrcode::QrCode::new(url.as_bytes()).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    let side = ((width + 2 * QR_QUIET_ZONE) as u32) * QR_MODULE_PX;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(side, side);
    let pixels = buffer.make_mut_slice();
    for (index, pixel) in pixels.iter_mut().enumerate() {
        let x = (index as u32) % side / QR_MODULE_PX;
        let y = (index as u32) / side / QR_MODULE_PX;
        let dark = x >= QR_QUIET_ZONE as u32
            && y >= QR_QUIET_ZONE as u32
            && x < (width + QR_QUIET_ZONE) as u32
            && y < (width + QR_QUIET_ZONE) as u32
            && colors[(y as usize - QR_QUIET_ZONE) * width + (x as usize - QR_QUIET_ZONE)]
                == qrcode::Color::Dark;
        *pixel = if dark {
            Rgba8Pixel {
                r: 10,
                g: 10,
                b: 10,
                a: 255,
            }
        } else {
            Rgba8Pixel {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            }
        };
    }
    Some(Image::from_rgba8(buffer))
}

struct ActiveGuard(Arc<AtomicUsize>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn serve(listener: TcpListener, session: Arc<Session>) {
    let active = Arc::new(AtomicUsize::new(0));
    loop {
        if session.stop.load(Ordering::SeqCst) {
            return;
        }
        if session.started.elapsed() >= Duration::from_secs(SESSION_TTL_SECS) {
            (session.notify)(PairEvent::Ended);
            return;
        }
        match listener.accept() {
            Ok((stream, peer)) => {
                if !peer_allowed(peer.ip()) {
                    log::warn!("pair: rejected connection from {}", peer.ip());
                    continue;
                }
                if active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                    log::warn!("pair: connection limit reached; dropping {}", peer.ip());
                    continue;
                }
                active.fetch_add(1, Ordering::SeqCst);
                let session = Arc::clone(&session);
                let worker_active = Arc::clone(&active);
                let spawned = std::thread::Builder::new()
                    .name("pair-conn".into())
                    .spawn(move || {
                        let _guard = ActiveGuard(worker_active);
                        let mut stream = stream;
                        handle_connection(&mut stream, &session);
                    });
                if let Err(err) = spawned {
                    active.fetch_sub(1, Ordering::SeqCst);
                    log::warn!("pair: connection thread failed: {err}");
                }
            }
            Err(ref err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(ACCEPT_POLL_MS));
            }
            Err(err) => {
                log::warn!("pair: accept failed: {err}");
                std::thread::sleep(Duration::from_millis(ACCEPT_POLL_MS));
            }
        }
    }
}

struct Request {
    method: String,
    path: String,
    body: Vec<u8>,
    host: String,
}

/// Only LAN peers may reach the pairing server: loopback, private RFC 1918,
/// link-local, or IPv6 unique-local/link-local. Public addresses are dropped.
fn peer_allowed(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// The Host header must name the TV's own LAN address (or loopback); anything
/// else is refused, so a DNS-rebinding page cannot drive the pairing API.
fn host_allowed(header: &str, session: &Session) -> bool {
    let header = header.trim();
    if header.is_empty() || header.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let (host, port) = if let Some(rest) = header.strip_prefix('[') {
        let Some((host, tail)) = rest.split_once(']') else {
            return false;
        };
        if tail.is_empty() {
            (host, None)
        } else if let Some(port) = tail.strip_prefix(':').and_then(|p| p.parse::<u16>().ok()) {
            (host, Some(port))
        } else {
            return false;
        }
    } else if let Some((host, port)) = header.rsplit_once(':') {
        match port.trim().parse::<u16>() {
            Ok(port) => (host, Some(port)),
            Err(_) => return false,
        }
    } else {
        (header, None)
    };
    if host.is_empty() || port.is_some_and(|port| port != session.port) {
        return false;
    }
    if host.eq_ignore_ascii_case("localhost") || matches!(host, "127.0.0.1" | "::1") {
        return true;
    }
    session
        .lan_ip
        .as_deref()
        .is_some_and(|lan| lan.eq_ignore_ascii_case(host))
}

fn handle_connection(stream: &mut TcpStream, session: &Session) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(IO_TIMEOUT_SECS)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(IO_TIMEOUT_SECS)));
    let request = match read_request(stream) {
        Ok(request) => request,
        Err(_) => return,
    };
    if !host_allowed(&request.host, session) {
        let _ = write_response(stream, 403, "text/plain; charset=utf-8", b"Invalid Host");
        return;
    }
    if session.started.elapsed() >= Duration::from_secs(SESSION_TTL_SECS) {
        let _ = write_response(
            stream,
            403,
            "text/plain; charset=utf-8",
            b"Pairing session expired",
        );
        return;
    }
    let response = route(&request, session);
    let _ = write_response(
        stream,
        response.status,
        response.content_type,
        &response.body,
    );
}

fn read_request(stream: &mut TcpStream) -> Result<Request, String> {
    read_request_until(
        stream,
        Instant::now() + Duration::from_secs(REQUEST_DEADLINE_SECS),
    )
}

fn read_request_until(stream: &mut TcpStream, deadline: Instant) -> Result<Request, String> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let header_end = loop {
        let read = read_with_deadline(stream, &mut chunk, deadline)?;
        if read == 0 {
            return Err("connection closed".into());
        }
        buf.extend_from_slice(&chunk[..read]);
        if buf.len() > MAX_HEADERS {
            return Err("headers too large".into());
        }
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head.split("\r\n");
    let mut parts = lines
        .next()
        .ok_or("missing request line")?
        .split_whitespace();
    let method = parts.next().ok_or("missing method")?.to_string();
    let path = parts.next().ok_or("missing path")?.to_string();
    let mut content_length = 0usize;
    let mut host = String::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().map_err(|_| "bad content length")?;
            } else if name.eq_ignore_ascii_case("host") {
                host = value.trim().to_string();
            }
        }
    }
    if content_length > MAX_BODY {
        return Err("body too large".into());
    }
    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_length {
        let read = read_with_deadline(stream, &mut chunk, deadline)?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
        if body.len() > MAX_BODY {
            return Err("body too large".into());
        }
    }
    body.truncate(content_length);
    Ok(Request {
        method,
        path,
        body,
        host,
    })
}

/// Read once without letting a stalled peer outlive the overall request
/// deadline; each read waits at most `IO_TIMEOUT_SECS` and never past it.
fn read_with_deadline(
    stream: &mut TcpStream,
    chunk: &mut [u8],
    deadline: Instant,
) -> Result<usize, String> {
    let now = Instant::now();
    if now >= deadline {
        return Err("request timed out".into());
    }
    let remaining = deadline.saturating_duration_since(now);
    let wait = remaining.min(Duration::from_secs(IO_TIMEOUT_SECS));
    stream
        .set_read_timeout(Some(wait))
        .map_err(|e| e.to_string())?;
    stream.read(chunk).map_err(|e| e.to_string())
}

struct Response {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
}

fn json_response(status: u16, value: &serde_json::Value) -> Response {
    Response {
        status,
        content_type: "application/json; charset=utf-8",
        body: value.to_string().into_bytes(),
    }
}

fn text_response(status: u16, text: &str) -> Response {
    Response {
        status,
        content_type: "text/plain; charset=utf-8",
        body: text.as_bytes().to_vec(),
    }
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; form-action 'self'\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

/// Constant-time comparison of the full token in the URL.
fn token_matches(expected: &str, actual: &str) -> bool {
    let a = expected.as_bytes();
    let b = actual.as_bytes();
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= (a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0)) as usize;
    }
    diff == 0
}

fn route(request: &Request, session: &Session) -> Response {
    let path = request.path.split('?').next().unwrap_or(&request.path);
    if let Some(token) = path.strip_prefix("/p/") {
        if request.method == "GET" && token_matches(&session.token, token) {
            return Response {
                status: 200,
                content_type: "text/html; charset=utf-8",
                body: phone_page().into_bytes(),
            };
        }
        return text_response(403, "This pairing link is invalid or expired.");
    }
    let Some(rest) = path.strip_prefix("/api/") else {
        return text_response(404, "Not found");
    };
    let Some((token, endpoint)) = rest.split_once('/') else {
        return text_response(404, "Not found");
    };
    if !token_matches(&session.token, token) {
        return json_response(
            403,
            &serde_json::json!({"ok": false, "error": "Pairing session expired"}),
        );
    }
    match (request.method.as_str(), endpoint) {
        ("GET", "state") => json_response(200, &state_json(session)),
        ("POST", "submit") => handle_submit(request, session),
        ("POST", "clear") => handle_clear(request, session),
        ("POST", "device") => handle_device(request, session),
        _ => json_response(
            404,
            &serde_json::json!({"ok": false, "error": "Unknown endpoint"}),
        ),
    }
}

#[derive(Deserialize)]
struct SubmitBody {
    provider: String,
    values: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct ClearBody {
    provider: String,
}

#[derive(Deserialize)]
struct DeviceBody {
    provider: String,
}

fn provider_connected(provider: &Provider, load: impl Fn(&str) -> Option<String>) -> bool {
    provider
        .fields
        .iter()
        .filter(|field| field.required)
        .all(|field| load(field.id).is_some_and(|value| !value.is_empty()))
}

fn state_json(session: &Session) -> serde_json::Value {
    let providers: BTreeMap<&str, serde_json::Value> = PROVIDERS
        .iter()
        .map(|provider| {
            let connected = provider_connected(provider, prefs::load_credential);
            let tail = provider
                .clear_keys
                .iter()
                .find_map(|key| prefs::load_credential(key))
                .as_deref()
                .map(key_tail)
                .unwrap_or_default();
            (
                provider.id,
                serde_json::json!({"connected": connected, "tail": tail}),
            )
        })
        .collect();
    serde_json::json!({
        "seconds_left": SESSION_TTL_SECS.saturating_sub(session.started.elapsed().as_secs()),
        "providers": providers,
        "watchlist": {
            "trakt": prefs::load_token(prefs::KEY_TRAKT_TOKEN).is_some(),
            "simkl": prefs::load_token(prefs::KEY_SIMKL_TOKEN).is_some(),
        }
    })
}

fn key_tail(secret: &str) -> String {
    secret
        .chars()
        .rev()
        .take(4)
        .collect::<String>()
        .chars()
        .rev()
        .collect()
}

fn cfg_for_pairing() -> RuntimeConfig {
    let mut cfg = RuntimeConfig::load();
    config::apply_credentials(&mut cfg);
    cfg
}

fn handle_submit(request: &Request, session: &Session) -> Response {
    let body: SubmitBody = match serde_json::from_slice(&request.body) {
        Ok(body) => body,
        Err(_) => {
            return json_response(
                400,
                &serde_json::json!({"ok": false, "error": "Malformed request"}),
            );
        }
    };
    let Some(provider) = PROVIDERS.iter().find(|p| p.id == body.provider) else {
        return json_response(
            404,
            &serde_json::json!({"ok": false, "error": "Unknown provider"}),
        );
    };
    // Every declared field must be present, visible ASCII and bounded.
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    for field in provider.fields {
        let Some(raw) = body.values.get(field.id) else {
            if field.required {
                return json_response(
                    400,
                    &serde_json::json!({"ok": false, "error": "Missing field"}),
                );
            }
            continue;
        };
        let mut value = raw.trim().to_string();
        if field.id == prefs::KEY_XTREAM_SERVER {
            // Panels are commonly handed out as `host:port`; add the scheme
            // and drop a trailing slash so the URL check sees a complete URL.
            let normalized = if value.contains("://") {
                value.trim_end_matches('/').to_string()
            } else {
                format!("http://{}", value.trim_end_matches('/'))
            };
            if value.is_empty() || !config::is_allowed_xtream_server(&normalized) {
                return json_response(
                    400,
                    &serde_json::json!({"ok": false, "error": "Invalid server URL"}),
                );
            }
            value = normalized;
        } else if (field.required || !value.is_empty())
            && !config::is_valid_credential(field.id, &value)
        {
            return json_response(
                400,
                &serde_json::json!({"ok": false, "error": "Invalid characters or length"}),
            );
        }
        values.insert(field.id, value);
    }
    let cfg = cfg_for_pairing();
    match validate_and_save(provider.id, &values, &cfg) {
        Ok(detail) => {
            (session.notify)(PairEvent::Saved {
                provider: provider.id,
                label: provider.label.to_string(),
                detail: detail.clone(),
            });
            json_response(200, &serde_json::json!({"ok": true, "message": detail}))
        }
        Err(error) => {
            // Errors from provider APIs are user-facing; never include a secret.
            log::warn!("pair: {} validation failed: {}", provider.id, error);
            json_response(200, &serde_json::json!({"ok": false, "error": error}))
        }
    }
}

/// Validate against the real provider endpoint, then persist and refresh live
/// config. Returns the short status line shown on both phone and TV.
fn validate_and_save(
    provider_id: &str,
    values: &BTreeMap<&str, String>,
    cfg: &RuntimeConfig,
) -> Result<String, String> {
    let get = |id: &str| values.get(id).map(String::as_str).unwrap_or("");
    let (saves, detail): (Vec<(&str, &str)>, String) = match provider_id {
        "torbox" => {
            let key = get(prefs::KEY_DEBRID_KEY);
            let info = crate::debrid::torbox_account(key, cfg)?;
            let detail = info.plan.unwrap_or_else(|| "Connected".to_string());
            (vec![(prefs::KEY_DEBRID_KEY, key)], detail)
        }
        "premiumize" => {
            let key = get(prefs::KEY_PREMIUMIZE_KEY);
            let info = crate::debrid::premiumize_account(key, cfg)?;
            (
                vec![(prefs::KEY_PREMIUMIZE_KEY, key)],
                if info.premium { "Premium" } else { "Free" }.to_string(),
            )
        }
        "realdebrid" => {
            let key = get(prefs::KEY_RD_KEY);
            let info = crate::debrid::realdebrid_account(key, cfg)?;
            (
                vec![(prefs::KEY_RD_KEY, key)],
                info.username.unwrap_or_else(|| "Connected".to_string()),
            )
        }
        "tmdb" => {
            let key = get(prefs::KEY_TMDB_KEY);
            crate::tmdb::validate_key(key, cfg)?;
            (vec![(prefs::KEY_TMDB_KEY, key)], "Connected".to_string())
        }
        "tmdb_token" => {
            let token = get(prefs::KEY_TMDB_TOKEN);
            crate::tmdb::validate_token(token, cfg)?;
            (
                vec![(prefs::KEY_TMDB_TOKEN, token)],
                "Connected".to_string(),
            )
        }
        "tvdb" => {
            let key = get(prefs::KEY_TVDB_KEY);
            let pin = get(prefs::KEY_TVDB_PIN);
            crate::tvdb::validate_key(key, (!pin.is_empty()).then_some(pin), cfg)?;
            let mut saves = vec![(prefs::KEY_TVDB_KEY, key)];
            if !pin.is_empty() {
                saves.push((prefs::KEY_TVDB_PIN, pin));
            }
            (saves, "Connected".to_string())
        }
        "fanarttv" => {
            let key = get(prefs::KEY_FANARTTV_KEY);
            crate::fanarttv::validate_key(key, cfg)?;
            (
                vec![(prefs::KEY_FANARTTV_KEY, key)],
                "Connected".to_string(),
            )
        }
        "rpdb" => {
            let key = get(prefs::KEY_RPDB_KEY);
            crate::rpdb::validate_key(key, cfg)?;
            (vec![(prefs::KEY_RPDB_KEY, key)], "Connected".to_string())
        }
        "trakt" => {
            let id = get(prefs::KEY_TRAKT_CLIENT_ID);
            let secret = get(prefs::KEY_TRAKT_CLIENT_SECRET);
            crate::trakt::validate_client(id, secret, cfg)?;
            (
                vec![
                    (prefs::KEY_TRAKT_CLIENT_ID, id),
                    (prefs::KEY_TRAKT_CLIENT_SECRET, secret),
                ],
                "Connected".to_string(),
            )
        }
        "simkl" => {
            let id = get(prefs::KEY_SIMKL_CLIENT_ID);
            crate::simkl::validate_client(id, cfg)?;
            (
                vec![(prefs::KEY_SIMKL_CLIENT_ID, id)],
                "Connected".to_string(),
            )
        }
        "xtream" => {
            let server = get(prefs::KEY_XTREAM_SERVER);
            let username = get(prefs::KEY_XTREAM_USERNAME);
            let password = get(prefs::KEY_XTREAM_PASSWORD);
            let creds = hightv_core::xtream::Credentials::new(server, username, password);
            let account = crate::xtream_client::fetch_account(&creds, cfg)?;
            crate::xtream_client::ensure_active(&account)?;
            let detail = match crate::xtream_client::format_expiry(&account.expires) {
                Some(date) => format!("Active · expires {date}"),
                None => "Active".to_string(),
            };
            (
                vec![
                    (prefs::KEY_XTREAM_SERVER, server),
                    (prefs::KEY_XTREAM_USERNAME, username),
                    (prefs::KEY_XTREAM_PASSWORD, password),
                ],
                detail,
            )
        }
        _ => return Err("Unknown provider".to_string()),
    };
    let entries: Vec<(&str, &str)> = saves.iter().map(|(key, value)| (*key, *value)).collect();
    prefs::save_credentials(&entries).map_err(|e| format!("Couldn’t save: {e}"))?;
    for (key, value) in &saves {
        config::refresh_live_credential(key, Some((*value).to_string()));
    }
    Ok(detail)
}

fn handle_clear(request: &Request, session: &Session) -> Response {
    let body: ClearBody = match serde_json::from_slice(&request.body) {
        Ok(body) => body,
        Err(_) => {
            return json_response(
                400,
                &serde_json::json!({"ok": false, "error": "Malformed request"}),
            );
        }
    };
    let Some(provider) = PROVIDERS.iter().find(|p| p.id == body.provider) else {
        return json_response(
            404,
            &serde_json::json!({"ok": false, "error": "Unknown provider"}),
        );
    };
    let entries: Vec<(&str, &str)> = provider
        .clear_keys
        .iter()
        .map(|key| (*key, ""))
        .collect();
    if let Err(error) = prefs::save_credentials(&entries) {
        return json_response(200, &serde_json::json!({"ok": false, "error": error}));
    }
    for key in provider.clear_keys {
        config::refresh_live_credential(key, None);
    }
    (session.notify)(PairEvent::Cleared {
        provider: provider.id,
        label: provider.label.to_string(),
    });
    json_response(200, &serde_json::json!({"ok": true, "message": "Removed"}))
}

/// Phone-initiated Trakt/Simkl device-code sign-in. The TV starts the real
/// OAuth device flow and polls it in the background, saving the access token
/// just like the Watchlist screen does.
fn handle_device(request: &Request, session: &Session) -> Response {
    let body: DeviceBody = match serde_json::from_slice(&request.body) {
        Ok(body) => body,
        Err(_) => {
            return json_response(
                400,
                &serde_json::json!({"ok": false, "error": "Malformed request"}),
            );
        }
    };
    if body.provider != "trakt" && body.provider != "simkl" {
        return json_response(
            404,
            &serde_json::json!({"ok": false, "error": "Unknown provider"}),
        );
    }
    let cfg = cfg_for_pairing();
    let is_trakt = body.provider == "trakt";
    let code = if is_trakt {
        crate::trakt::device_code(&cfg)
    } else {
        crate::simkl::device_code(&cfg)
    };
    let code = match code {
        Ok(code) => code,
        Err(error) => {
            log::warn!("pair: {} device code failed: {}", body.provider, error);
            return json_response(200, &serde_json::json!({"ok": false, "error": error}));
        }
    };
    let notify = Arc::clone(&session.notify);
    let stop = Arc::clone(&session.stop);
    let response = json_response(
        200,
        &serde_json::json!({
            "ok": true,
            "user_code": code.user_code,
            "verification_url": code.verification_url,
            "expires_in": code.expires_in_secs,
        }),
    );
    std::thread::spawn(move || poll_device_link(is_trakt, cfg, code, notify, stop));
    response
}

fn poll_device_link(
    is_trakt: bool,
    cfg: RuntimeConfig,
    code: crate::trakt::DeviceCode,
    notify: Notify,
    stop: Arc<AtomicBool>,
) {
    let deadline = Instant::now() + Duration::from_secs(code.expires_in_secs);
    let mut interval = code.interval_secs.max(1);
    loop {
        std::thread::sleep(Duration::from_secs(interval));
        if stop.load(Ordering::SeqCst) || Instant::now() >= deadline {
            return;
        }
        let step = if is_trakt {
            crate::trakt::poll_token(&cfg, &code.device_code).map(|poll| match poll {
                crate::trakt::Poll::Pending => Ok(None),
                crate::trakt::Poll::Denied => Err("Sign-in was denied"),
                crate::trakt::Poll::Expired => Err("The code expired"),
                crate::trakt::Poll::Token { access, refresh } => Ok(Some((access, refresh))),
            })
        } else {
            crate::simkl::poll_token(&cfg, &code.device_code).map(|poll| match poll {
                crate::simkl::Poll::Pending => Ok(None),
                crate::simkl::Poll::SlowDown => {
                    interval += 5;
                    Ok(None)
                }
                crate::simkl::Poll::Expired => Err("The code expired"),
                crate::simkl::Poll::Token { access, refresh } => Ok(Some((access, refresh))),
            })
        };
        match step {
            Ok(Ok(None)) => {}
            Ok(Ok(Some((access, refresh)))) => {
                let (token_key, refresh_key) = if is_trakt {
                    (prefs::KEY_TRAKT_TOKEN, "trakt_refresh")
                } else {
                    (prefs::KEY_SIMKL_TOKEN, "simkl_refresh")
                };
                if let Err(error) = prefs::save_token(token_key, &access) {
                    log::warn!("pair: could not save {token_key}: {error}");
                    return;
                }
                let _ = prefs::save_token(refresh_key, &refresh);
                notify(PairEvent::Saved {
                    provider: if is_trakt { "trakt" } else { "simkl" },
                    label: if is_trakt { "Trakt" } else { "Simkl" }.to_string(),
                    detail: "Watchlist linked".to_string(),
                });
                return;
            }
            Ok(Err(error)) => {
                log::warn!("pair: device sign-in: {error}");
                return;
            }
            Err(error) => {
                log::warn!("pair: device poll: {error}");
                interval = interval.saturating_add(1).min(30);
            }
        }
    }
}

/// The phone page: real `<form>` / `<input type="password">` controls,
/// masked by default with a reveal toggle, no external resources.
fn phone_page() -> String {
    let providers = serde_json::to_string(PROVIDERS).unwrap_or_else(|_| "[]".into());
    format!(
        r#"<!doctype html>
<html lang="en"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">
<meta name="referrer" content="no-referrer"><title>HighTV · Phone pairing</title>
<style>
:root {{ color-scheme: dark; --bg:#0a0a0a; --glass:rgba(255,255,255,.09); --edge:rgba(255,255,255,.16); --text:#f5f5f7; --dim:#a1a1a6; --accent:#ff9a3c; }}
* {{ box-sizing:border-box; }}
body {{ margin:0; padding:calc(20px + env(safe-area-inset-top)) 16px calc(40px + env(safe-area-inset-bottom));
 background:radial-gradient(120% 60% at 50% -10%, #23262e 0%, var(--bg) 60%); color:var(--text);
 font:16px/1.45 -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", sans-serif; }}
header {{ max-width:560px; margin:0 auto 18px; }}
h1 {{ font-size:28px; letter-spacing:-.02em; margin:0 0 6px; }}
.sub {{ color:var(--dim); font-size:14px; margin:0; }}
.timer {{ display:inline-block; margin-top:10px; padding:4px 10px; border-radius:999px; background:var(--glass); border:1px solid var(--edge); font-size:12px; }}
#toast {{ max-width:560px; margin:0 auto 14px; padding:10px 14px; border-radius:12px; display:none; font-size:14px; background:var(--glass); border:1px solid var(--edge); }}
#toast.err {{ border-color:var(--accent); color:#ffd7b0; }}
main {{ max-width:560px; margin:0 auto; display:grid; gap:12px; }}
section {{ background:var(--glass); border:1px solid var(--edge); border-radius:18px; padding:16px; backdrop-filter:blur(24px); }}
.row {{ display:flex; align-items:center; justify-content:space-between; gap:12px; }}
h2 {{ font-size:17px; margin:0; letter-spacing:-.01em; }}
.desc {{ color:var(--dim); font-size:13px; margin:2px 0 10px; }}
.pill {{ font-size:12px; padding:3px 9px; border-radius:999px; background:rgba(255,255,255,.08); color:var(--dim); white-space:nowrap; }}
.pill.on {{ background:rgba(108,210,140,.18); color:#9ce6b2; }}
a {{ color:var(--accent); text-decoration:none; font-size:13px; }}
form {{ display:grid; gap:10px; margin-top:10px; }}
label {{ display:grid; gap:4px; font-size:12px; color:var(--dim); }}
.field {{ display:flex; gap:6px; }}
input[type=password], input[type=text] {{ flex:1; min-width:0; width:100%; padding:11px 12px; border-radius:11px;
 border:1px solid var(--edge); background:rgba(0,0,0,.45); color:var(--text); font:15px/1.2 inherit; }}
input:focus {{ outline:2px solid var(--accent); outline-offset:1px; }}
.eye {{ padding:0 12px; border-radius:11px; border:1px solid var(--edge); background:rgba(255,255,255,.08); color:var(--text); font-size:13px; cursor:pointer; }}
button {{ border:0; border-radius:11px; padding:11px 14px; font:600 15px inherit; cursor:pointer; }}
.primary {{ background:#fff; color:#111; }}
.primary:disabled {{ opacity:.5; }}
.link {{ background:rgba(255,255,255,.08); border:1px solid var(--edge); color:var(--text); font-size:13px; padding:7px 10px; }}
.msg {{ font-size:13px; min-height:18px; }}
.msg.err {{ color:#ffb98a; }}
.msg.ok {{ color:#9ce6b2; }}
.code {{ font:600 22px/1.2 ui-monospace, monospace; letter-spacing:.08em; color:var(--accent); }}
</style></head><body>
<header>
<h1>HighTV</h1>
<p class="sub">Paste API keys from your phone. Every key is verified with its provider before it is saved on the TV.</p>
<span class="timer" id="timer">Connecting…</span>
</header>
<div id="toast" role="status" aria-live="polite"></div>
<main id="list"></main>
<script>
const PROVIDERS = {providers};
const API = location.pathname.replace(/^\/p\//, '/api/');
const list = document.getElementById('list');
const toast = document.getElementById('toast');
const timer = document.getElementById('timer');
let toastTimeout = 0;
function flash(message, isError) {{
  toast.textContent = message;
  toast.className = isError ? 'err' : '';
  toast.style.display = 'block';
  clearTimeout(toastTimeout);
  toastTimeout = setTimeout(() => toast.style.display = 'none', 4500);
}}
async function post(endpoint, payload) {{
  const res = await fetch(API + '/' + endpoint, {{
    method: 'POST',
    headers: {{ 'content-type': 'application/json' }},
    body: JSON.stringify(payload)
  }});
  return await res.json();
}}
function el(tag, cls, text) {{
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
}}
function buildProvider(p, state) {{
  const card = el('section');
  const row = el('div', 'row');
  const title = el('div');
  title.appendChild(el('h2', '', p.label));
  title.appendChild(el('div', 'desc', p.description));
  row.appendChild(title);
  const pill = el('span', 'pill' + (state.connected ? ' on' : ''),
    state.connected ? 'Connected · ••••' + state.tail : 'Not connected');
  row.appendChild(pill);
  card.appendChild(row);
  const links = el('div', 'row');
  links.style.marginBottom = '4px';
  const docs = el('a', '', 'Get a key from ' + new URL(p.docs_url).hostname + ' ↗');
  docs.href = p.docs_url; docs.target = '_blank'; docs.rel = 'noopener noreferrer';
  links.appendChild(docs);
  if (state.connected) {{
    const remove = el('button', 'link', 'Remove');
    remove.type = 'button';
    remove.onclick = async () => {{
      remove.disabled = true;
      const result = await post('clear', {{ provider: p.id }});
      remove.disabled = false;
      if (!result.ok) flash(result.error || 'Could not remove', true);
      else {{ flash(p.label + ' removed', false); refresh(); }}
    }};
    links.appendChild(remove);
  }}
  card.appendChild(links);
  const form = el('form');
  for (const field of p.fields) {{
    const label = el('label', '', field.label);
    const line = el('div', 'field');
    const input = document.createElement('input');
    input.type = field.input_type;
    input.name = field.id;
    input.id = p.id + '-' + field.id;
    input.placeholder = field.placeholder;
    input.required = !!field.required;
    input.maxLength = field.maxlength;
    input.autocomplete = 'off';
    input.autocapitalize = 'off';
    input.autocorrect = 'off';
    input.spellcheck = false;
    input.inputMode = 'text';
    line.appendChild(input);
    const eye = el('button', 'eye', 'Show');
    eye.type = 'button';
    eye.setAttribute('aria-label', 'Show ' + field.label);
    eye.onclick = () => {{
      const show = input.type === 'password';
      input.type = show ? 'text' : 'password';
      eye.textContent = show ? 'Hide' : 'Show';
    }};
    line.appendChild(eye);
    label.appendChild(line);
    form.appendChild(label);
  }}
  const msg = el('div', 'msg');
  const actions = el('div', 'row');
  const submit = el('button', 'primary', 'Verify & save');
  submit.type = 'submit';
  actions.appendChild(submit);
  form.appendChild(actions);
  form.appendChild(msg);
  form.onsubmit = async (event) => {{
    event.preventDefault();
    if (!form.reportValidity()) return;
    const values = {{}};
    for (const field of p.fields) values[field.id] = form.elements[field.id].value.trim();
    submit.disabled = true;
    msg.className = 'msg'; msg.textContent = 'Verifying with ' + p.label + '…';
    try {{
      const result = await post('submit', {{ provider: p.id, values }});
      if (result.ok) {{
        msg.className = 'msg ok';
        msg.textContent = 'Saved · ' + (result.message || 'Connected');
        flash(p.label + ' saved on the TV', false);
        for (const field of p.fields) form.elements[field.id].value = '';
        refresh();
      }} else {{
        msg.className = 'msg err';
        msg.textContent = result.error || 'Verification failed';
      }}
    }} catch (err) {{
      msg.className = 'msg err';
      msg.textContent = 'Could not reach the TV';
    }}
    submit.disabled = false;
  }};
  card.appendChild(form);
  return card;
}}
function buildWatchlist(state) {{
  const card = el('section');
  card.appendChild(el('h2', '', 'Watchlist sign-in'));
  card.appendChild(el('div', 'desc', 'Trakt and Simkl use a one-time code you approve in a browser.'));
  for (const id of ['trakt', 'simkl']) {{
    const row = el('div', 'row');
    row.style.marginTop = '8px';
    const info = el('div');
    info.appendChild(el('div', '', id === 'trakt' ? 'Trakt' : 'Simkl'));
    info.appendChild(el('div', 'desc', state.watchlist[id] ? 'Linked' : 'Not linked'));
    row.appendChild(info);
    const btn = el('button', 'link', 'Start sign-in');
    btn.type = 'button';
    btn.onclick = async () => {{
      btn.disabled = true;
      const result = await post('device', {{ provider: id }});
      btn.disabled = false;
      if (!result.ok) {{ flash(result.error || 'Could not start sign-in', true); return; }}
      const box = el('div');
      box.style.marginTop = '8px';
      box.appendChild(el('div', 'code', result.user_code));
      const a = el('a', '', 'Open ' + result.verification_url + ' ↗');
      a.href = result.verification_url; a.target = '_blank'; a.rel = 'noopener noreferrer';
      box.appendChild(a);
      row.after(box);
    }};
    row.appendChild(btn);
    card.appendChild(row);
  }}
  return card;
}}
async function refresh() {{
  try {{
    const res = await fetch(API + '/state');
    const state = await res.json();
    timer.textContent = 'Pairing active · ' + state.seconds_left + 's left';
    list.replaceChildren();
    for (const p of PROVIDERS) list.appendChild(buildProvider(p, state.providers[p.id] || {{}}));
    list.appendChild(buildWatchlist(state.watchlist || {{}}));
  }} catch (err) {{
    timer.textContent = 'Pairing session ended';
    flash('This pairing session has ended. Scan a new QR code on the TV.', true);
  }}
}}
refresh();
setInterval(refresh, 5000);
</script></body></html>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn token_is_256_bits_of_hex() {
        let token = random_token().expect("OS random available in tests");
        assert_eq!(token.len(), 64);
        assert!(
            token
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_ne!(token, random_token().expect("OS random available in tests"));
    }

    #[test]
    fn peer_checks_allow_only_lan_addresses() {
        for ip in [
            "127.0.0.1",
            "10.0.0.5",
            "172.16.4.2",
            "192.168.1.9",
            "169.254.1.2",
        ] {
            assert!(peer_allowed(ip.parse().unwrap()), "{ip}");
        }
        assert!(peer_allowed("::1".parse().unwrap()));
        assert!(peer_allowed("fd00::1".parse().unwrap()));
        assert!(peer_allowed("fe80::1".parse().unwrap()));
        for ip in ["8.8.8.8", "1.1.1.1", "172.32.0.1", "2001:4860:4860::8888"] {
            assert!(!peer_allowed(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn host_check_accepts_only_the_tv_address_and_port() {
        let session = test_session("deadbeef");
        assert!(host_allowed("192.168.1.20:12345", &session));
        assert!(host_allowed("192.168.1.20", &session));
        assert!(host_allowed("localhost:12345", &session));
        assert!(host_allowed("127.0.0.1:12345", &session));
        assert!(host_allowed("[::1]:12345", &session));
        assert!(!host_allowed("192.168.1.20:54321", &session));
        assert!(!host_allowed("evil.example:12345", &session));
        assert!(!host_allowed("192.168.1.20.evil.example", &session));
        assert!(!host_allowed("", &session));
        assert!(!host_allowed("192.168.1.20 bad", &session));
    }

    #[test]
    fn token_comparison_is_exact() {
        let token = "0123456789abcdef";
        assert!(token_matches(token, token));
        assert!(!token_matches(token, "0123456789abcde0"));
        assert!(!token_matches(token, "0123456789abcdef0"));
        assert!(!token_matches(token, ""));
    }

    #[test]
    fn every_credential_is_a_real_masked_input() {
        assert!(PROVIDERS.len() >= 8);
        let mut ids = std::collections::BTreeSet::new();
        for provider in PROVIDERS {
            assert!(provider.docs_url.starts_with("https://"));
            assert!(!provider.fields.is_empty());
            for field in provider.fields {
                assert_eq!(
                    field.input_type, "password",
                    "{} / {}",
                    provider.id, field.id
                );
                assert!(field.maxlength > 0);
                assert!(ids.insert((provider.id, field.id)));
            }
        }
        // Every persisted credential key belongs to exactly one provider group.
        let mut keys: BTreeSet<&str> = BTreeSet::new();
        for provider in PROVIDERS {
            for key in provider.clear_keys {
                assert!(keys.insert(*key), "duplicate key {key}");
                assert!(prefs::CREDENTIAL_KEYS.contains(key));
            }
        }
        assert_eq!(keys.len(), prefs::CREDENTIAL_KEYS.len());
    }

    #[test]
    fn phone_page_uses_real_form_controls_without_external_resources() {
        let page = phone_page();
        assert!(page.contains("document.createElement('input')"));
        assert!(page.contains("input.type = field.input_type"));
        assert!(page.contains("input.autocomplete = 'off'"));
        assert!(page.contains("input.spellcheck = false"));
        assert!(page.contains("form.onsubmit"));
        assert!(page.contains("reportValidity()"));
        assert!(page.contains("https://real-debrid.com/apitoken"));
        assert!(!page.contains("<script src="));
        assert!(!page.contains("<link rel="));
        assert_eq!(page.matches("<!doctype html>").count(), 1);
    }

    #[test]
    fn qr_image_has_quiet_zone_and_expected_size() {
        let url = "http://192.168.1.20:43210/p/0123456789abcdef0123456789abcdef";
        let image = qr_image(url).expect("QR encodes URL");
        let expected_modules =
            qrcode::QrCode::new(url.as_bytes()).unwrap().width() + 2 * QR_QUIET_ZONE;
        assert_eq!(image.size().width, (expected_modules as u32) * QR_MODULE_PX);
        assert_eq!(image.size().height, image.size().width);
    }

    #[test]
    fn http_request_parses_and_enforces_body_cap() {
        let body = r#"{"provider":"torbox","values":{"key":"abc"}}"#;
        let raw = format!(
            "POST /api/tok/submit HTTP/1.1\r\nHost: 192.168.1.20\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let mut stream = fake_stream(raw.as_bytes().to_vec());
        let request = read_request(&mut stream).expect("parses");
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/api/tok/submit");
        assert_eq!(request.body, body.as_bytes());
        assert_eq!(request.host, "192.168.1.20");

        let huge = format!(
            "POST /x HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY + 1
        );
        assert!(read_request(&mut fake_stream(huge.as_bytes().to_vec())).is_err());
    }

    #[test]
    fn routes_reject_wrong_token_and_serve_page_and_state() {
        let session = test_session("deadbeef");
        let page = route(&req("GET", "/p/deadbeef"), &session);
        assert_eq!(page.status, 200);
        assert!(String::from_utf8_lossy(&page.body).contains("HighTV"));
        assert_eq!(route(&req("GET", "/p/wrong"), &session).status, 403);
        assert_eq!(route(&req("GET", "/api/wrong/state"), &session).status, 403);
        let state = route(&req("GET", "/api/deadbeef/state"), &session);
        assert_eq!(state.status, 200);
        let state: serde_json::Value = serde_json::from_slice(&state.body).unwrap();
        assert_eq!(state["seconds_left"], SESSION_TTL_SECS);
        assert_eq!(
            state["providers"].as_object().unwrap().len(),
            PROVIDERS.len()
        );
    }

    #[test]
    fn submit_rejects_unknown_provider_and_bad_characters() {
        let session = test_session("abc123");
        let bad = req_body(
            "POST",
            "/api/abc123/submit",
            r#"{"provider":"torbox","values":{"debrid_key":"bad key"}}"#,
        );
        let response = route(&bad, &session);
        assert_eq!(response.status, 400);
        let unknown = req_body(
            "POST",
            "/api/abc123/submit",
            r#"{"provider":"mystery","values":{"debrid_key":"abc"}}"#,
        );
        assert_eq!(route(&unknown, &session).status, 404);
    }

    #[test]
    fn slow_client_cannot_hold_a_request_open_indefinitely() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let _client = TcpStream::connect(addr).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        let started = Instant::now();
        let result =
            read_request_until(&mut server, Instant::now() + Duration::from_millis(200));
        assert!(result.is_err(), "stalled request must fail");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "stalled read took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn connected_requires_every_required_field() {
        let xtream = PROVIDERS.iter().find(|p| p.id == "xtream").unwrap();
        let only_server = |key: &str| {
            (key == prefs::KEY_XTREAM_SERVER).then(|| "http://panel.example".to_string())
        };
        assert!(!provider_connected(xtream, only_server));
        let all = |_key: &str| Some("value".to_string());
        assert!(provider_connected(xtream, all));

        // TVDB's subscriber PIN is optional: a saved key alone is connected.
        let tvdb = PROVIDERS.iter().find(|p| p.id == "tvdb").unwrap();
        let key_only =
            |key: &str| (key == prefs::KEY_TVDB_KEY).then(|| "key".to_string());
        assert!(provider_connected(tvdb, key_only));
        assert!(!provider_connected(tvdb, |_| None));
    }

    fn req(method: &str, path: &str) -> Request {
        Request {
            method: method.into(),
            path: path.into(),
            body: vec![],
            host: "192.168.1.20:12345".into(),
        }
    }

    fn req_body(method: &str, path: &str, body: &str) -> Request {
        Request {
            method: method.into(),
            path: path.into(),
            body: body.as_bytes().to_vec(),
            host: "192.168.1.20:12345".into(),
        }
    }

    fn fake_stream(bytes: Vec<u8>) -> TcpStream {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.write_all(&bytes).unwrap();
        });
        let stream = TcpStream::connect(addr).unwrap();
        // Let the writer finish before reading so the test never sees EOF early.
        client.join().unwrap();
        stream
    }

    fn test_session(token: &str) -> Session {
        Session {
            token: token.into(),
            started: Instant::now(),
            stop: Arc::new(AtomicBool::new(false)),
            notify: Arc::new(|_| {}),
            port: 12345,
            lan_ip: Some("192.168.1.20".into()),
        }
    }
}
