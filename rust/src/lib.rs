//! HighTV engine, compiled into the launcher as a Rust library (`rlib`).
//!
//! Called in-process by the Android launcher (`rust-app`), not over JNI:
//! playlist parsing, channel filtering, guide matching and sports channel
//! matching. Parsed playlists stay resident (`store`) so filtering only
//! crosses the bridge with the query and the matching indices.

pub mod json;
pub mod m3u;
pub mod sports;
pub mod store;
pub mod text;
pub mod xmltv;
pub mod xtream;
