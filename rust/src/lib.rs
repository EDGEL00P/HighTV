//! HighTV engine, compiled into the launcher as a Rust library (`rlib`).
//!
//! Called in-process by the Android launcher (`rust-app`): playlist parsing,
//! playlist text normalization, guide matching and Xtream Codes parsing.
//! Storage, filtering and networking live in the launcher; only `xtream`
//! has dependencies.

pub mod m3u;
pub mod text;
pub mod xmltv;
pub mod xtream;
