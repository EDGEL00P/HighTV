//! A tiny Xtream Codes panel for manual and on-device testing.
//!
//! Serves just enough of `player_api.php` for the launcher's Xtream path,
//! with the quirks real panels show: ids as strings *and* numbers, `null`
//! where a string belongs, unmapped categories, missing fields. Point the app
//! at `http://<this machine>:8099` with any username/password (except
//! `bad`/`bad`, which is refused) and the TV exercises the same code path a
//! real provider would.
//!
//! Run with: `cargo run --example xtream_mock`

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

const PORT: u16 = 8099;

const CATEGORIES: &str = r#"[
  {"category_id":"1","category_name":"News","parent_id":0},
  {"category_id":"2","category_name":"Sports","parent_id":0},
  {"category_id":"3","category_name":"Movies","parent_id":0},
  {"category_id":"4","category_name":"Kids","parent_id":0}
]"#;

const LIVE_STREAMS: &str = r#"[
  {"num":1,"name":"BBC News HD","stream_id":"101","stream_icon":"","epg_channel_id":null,"category_id":"1","tv_archive_duration":"7"},
  {"num":2,"name":"CNN International","stream_id":102,"stream_icon":"","epg_channel_id":"cnn.int","category_id":"1"},
  {"num":3,"name":"Al Jazeera English","stream_id":"103","stream_icon":"","epg_channel_id":"aljazz","category_id":"1"},
  {"num":4,"name":"Sky Sports F1 HD","stream_id":"104","stream_icon":"","epg_channel_id":"sky.f1","category_id":"2"},
  {"num":5,"name":"ESPN HD","stream_id":"105","stream_icon":"","epg_channel_id":"espn","category_id":"2"},
  {"num":6,"name":"Eurosport 1 HD","stream_id":"106","stream_icon":"","epg_channel_id":"eurosport","category_id":"2"},
  {"num":7,"name":"HBO HD","stream_id":"107","stream_icon":"","epg_channel_id":"hbo","category_id":"3"},
  {"num":8,"name":"Cartoon Network HD","stream_id":"108","stream_icon":"","epg_channel_id":"cartoon","category_id":"4"},
  {"num":9,"name":"Uncategorized Channel","stream_id":"109","stream_icon":"","epg_channel_id":null,"category_id":"99"},
  {"num":10,"name":"Direct Source Channel","stream_id":"110","direct_source":"http://origin.example/live/110.m3u8","category_id":"1"}
]"#;

const VOD_CATEGORIES: &str = r#"[{"category_id":"10","category_name":"Action"}]"#;

const VOD_STREAMS: &str = r#"[
  {"num":1,"name":"A Movie","stream_id":"501","stream_icon":"","container_extension":"mkv","category_id":"10"}
]"#;

const SERIES: &str = r#"[
  {"series_id":"31","name":"A Show","cover":"","category_id":"10"}
]"#;

const INFO: &str = r#"{"user_info":{"username":"demo","status":"Active","exp_date":"1767225600","active_cons":"1","max_connections":"2"},"server_info":{"url":"127.0.0.1:8099","port":"8099"}}"#;

const REFUSED: &str = r#"{"user_info":{"auth":0,"status":"Disabled"}}"#;

/// The action from a request line, e.g. `action=get_live_streams`.
fn action_of(request: &str) -> String {
    request
        .split([' '])
        .nth(1)
        .and_then(|target| target.split('?').nth(1))
        .map(|query| {
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix("action="))
                .unwrap_or("")
                .to_string()
        })
        .unwrap_or_default()
}

fn refused(request: &str) -> bool {
    request.contains("username=bad") && request.contains("password=bad")
}

fn body_for(action: &str) -> &'static str {
    match action {
        "get_live_categories" => CATEGORIES,
        "get_live_streams" => LIVE_STREAMS,
        "get_vod_categories" => VOD_CATEGORIES,
        "get_vod_streams" => VOD_STREAMS,
        "get_series" => SERIES,
        _ => INFO,
    }
}

fn respond(stream: &mut TcpStream) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(clone) => clone,
        Err(_) => return,
    });
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    let request = request.trim_end();
    let action = action_of(request);
    println!("GET action={:?}", action);

    let body = if refused(request) {
        REFUSED
    } else {
        body_for(&action)
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(response.as_bytes());
}

fn main() {
    let listener = TcpListener::bind(("0.0.0.0", PORT)).expect("port 8099 is free");
    println!("mock Xtream panel on http://0.0.0.0:{PORT}/player_api.php (user/pass: anything but bad/bad)");
    for mut stream in listener.incoming().flatten() {
        std::thread::spawn(move || respond(&mut stream));
    }
}
