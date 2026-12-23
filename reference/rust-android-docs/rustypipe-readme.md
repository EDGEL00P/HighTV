<h1><a href="#rustypipe" id="user-content-rustypipe" rel="nofollow noopener noreferrer"></a><img src="https://codeberg.org/ThetaDev/rustypipe/raw/branch/main/notes/logo.svg" alt="RustyPipe"></h1>
<p><a href="https://crates.io/crates/rustypipe" rel="nofollow noopener noreferrer"><img src="https://img.shields.io/crates/v/rustypipe.svg" alt="Current crates.io version"></a>
<a href="https://opensource.org/licenses/GPL-3.0" rel="nofollow noopener noreferrer"><img src="https://img.shields.io/badge/License-GPL--3-blue.svg?style=flat" alt="License"></a>
<a href="https://docs.rs/rustypipe" rel="nofollow noopener noreferrer"><img src="https://img.shields.io/docsrs/rustypipe/latest?style=flat" alt="Docs"></a>
<a href="https://codeberg.org/ThetaDev/rustypipe/actions/?workflow=ci.yaml" rel="nofollow noopener noreferrer"><img src="https://codeberg.org/ThetaDev/rustypipe/actions/workflows/ci.yaml/badge.svg?style=flat&amp;label=CI" alt="CI status"></a></p>
<p>RustyPipe is a fully featured Rust client for the public YouTube / YouTube Music API
(Innertube), inspired by <a href="https://github.com/TeamNewPipe/NewPipeExtractor" rel="nofollow noopener noreferrer">NewPipe</a>.</p>
<h2><a href="#features" id="user-content-features" rel="nofollow noopener noreferrer"></a>Features</h2>
<h3><a href="#youtube" id="user-content-youtube" rel="nofollow noopener noreferrer"></a>YouTube</h3>
<ul>
<li><strong>Player</strong> (video/audio streams, subtitles)</li>
<li><strong>VideoDetails</strong> (metadata, comments, recommended videos)</li>
<li><strong>Playlist</strong></li>
<li><strong>Channel</strong> (videos, shorts, livestreams, playlists, info, search)</li>
<li><strong>ChannelRSS</strong></li>
<li><strong>Search</strong> (with filters)</li>
<li><strong>Search suggestions</strong></li>
<li><strong>Trending</strong></li>
<li><strong>URL resolver</strong></li>
<li><strong>Subscriptions</strong></li>
<li><strong>Playback history</strong></li>
</ul>
<h3><a href="#youtube-music" id="user-content-youtube-music" rel="nofollow noopener noreferrer"></a>YouTube Music</h3>
<ul>
<li><strong>Playlist</strong></li>
<li><strong>Album</strong></li>
<li><strong>Artist</strong></li>
<li><strong>Search</strong></li>
<li><strong>Search suggestions</strong></li>
<li><strong>Radio</strong></li>
<li><strong>Track details</strong> (lyrics, recommendations)</li>
<li><strong>Moods/Genres</strong></li>
<li><strong>Charts</strong></li>
<li><strong>New</strong> (albums, music videos)</li>
<li><strong>Saved items</strong></li>
<li><strong>Playback history</strong></li>
</ul>
<h2><a href="#getting-started" id="user-content-getting-started" rel="nofollow noopener noreferrer"></a>Getting started</h2>
<p>The RustyPipe library works as follows: at first you have to instantiate a RustyPipe
client. You can either create it with default options or use the <code>RustyPipe::builder()</code>
to customize it.</p>
<p>For fetching data you have to start with a new RustyPipe query object (<code>rp.query()</code>).
The query object holds options for an individual query (e.g. content language or
country). You can adjust these options with setter methods. Finally call your query
method to fetch the data you need.</p>
<p>All query methods are async, you need the tokio runtime to execute them.</p>
<pre><code class="language-rust">let rp = RustyPipe::new();
let rp = RustyPipe::builder().storage_dir("/app/data").build().unwrap();
let channel = rp.query().lang(Language::De).channel_videos("UCl2mFZoRqjw_ELax4Yisf6w").await.unwrap();
</code></pre>
<p>Here are a few examples to get you started:</p>
<h3><a href="#cargotoml" id="user-content-cargotoml" rel="nofollow noopener noreferrer"></a>Cargo.toml</h3>
<pre><code class="language-toml">[dependencies]
rustypipe = "0.1.3"
tokio = { version = "1.20.0", features = ["macros", "rt-multi-thread"] }
</code></pre>
<h3><a href="#watch-a-video" id="user-content-watch-a-video" rel="nofollow noopener noreferrer"></a>Watch a video</h3>
<pre><code class="language-rust">use std::process::Command;

use rustypipe::{client::RustyPipe, param::StreamFilter};

#[tokio::main]
async fn main() {
    // Create a client
    let rp = RustyPipe::new();
    // Fetch the player
    let player = rp.query().player("pPvd8UxmSbQ").await.unwrap();
    // Select the best streams
    let (video, audio) = player.select_video_audio_stream(&amp;StreamFilter::default());

    // Open mpv player
    let mut args = vec![video.expect("no video stream").url.to_owned()];
    if let Some(audio) = audio {
        args.push(format!("--audio-file={}", audio.url));
    }
    Command::new("mpv").args(args).output().unwrap();
}
</code></pre>
<h3><a href="#get-a-playlist" id="user-content-get-a-playlist" rel="nofollow noopener noreferrer"></a>Get a playlist</h3>
<pre><code class="language-rust">use rustypipe::client::RustyPipe

#[tokio::main]
async fn main() {
    // Create a client
    let rp = RustyPipe::new();
    // Get the playlist
    let playlist = rp
        .query()
        .playlist("PL2_OBreMn7FrsiSW0VDZjdq0xqUKkZYHT")
        .await
        .unwrap();
    // Get all items (maximum: 1000)
    playlist.videos.extend_limit(rp.query(), 1000).await.unwrap();

    println!("Name: {}", playlist.name);
    println!("Author: {}", playlist.channel.unwrap().name);
    println!("Last update: {}", playlist.last_update.unwrap());

    playlist
        .videos
        .items
        .iter()
        .for_each(|v| println!("[{}] {} ({}s)", v.id, v.name, v.length));
}
</code></pre>
<p><strong>Output:</strong></p>
<pre><code class="">Name: Homelab
Author: Jeff Geerling
Last update: 2023-05-04
[cVWF3u-y-Zg] I put a computer in my computer (720s)
[ecdm3oA-QdQ] 6-in-1: Build a 6-node Ceph cluster on this Mini ITX Motherboard (783s)
[xvE4HNJZeIg] Scrapyard Server: Fastest all-SSD NAS! (733s)
[RvnG-ywF6_s] Nanosecond clock sync with a Raspberry Pi (836s)
[R2S2RMNv7OU] I made the Petabyte Raspberry Pi even faster! (572s)
[FG--PtrDmw4] Hiding Macs in my Rack! (515s)
...
</code></pre>
<h3><a href="#get-a-channel" id="user-content-get-a-channel" rel="nofollow noopener noreferrer"></a>Get a channel</h3>
<pre><code class="language-rust">use rustypipe::client::RustyPipe

#[tokio::main]
async fn main() {
    // Create a client
    let rp = RustyPipe::new();
    // Get the channel
    let channel = rp
        .query()
        .channel_videos("UCl2mFZoRqjw_ELax4Yisf6w")
        .await
        .unwrap();

    println!("Name: {}", channel.name);
    println!("Description: {}", channel.description);
    println!("Subscribers: {}", channel.subscriber_count.unwrap());

    channel
        .content
        .items
        .iter()
        .for_each(|v| println!("[{}] {} ({}s)", v.id, v.name, v.length.unwrap()));
}
</code></pre>
<p><strong>Output:</strong></p>
<pre><code class="">Name: Louis Rossmann
Description: I discuss random things of interest to me. (...)
Subscribers: 1780000
[qBHgJx_rb8E] Introducing Rossmann senior, a genuine fossil 😃 (122s)
[TmV8eAtXc3s] Am I wrong about CompTIA? (592s)
[CjOJJc1qzdY] How FUTO projects loosen Google's grip on your life! (588s)
[0A10JtkkL9A] a private moment between a man and his kitten (522s)
[zbHq5_1Cd5U] Is Texas mandating auto repair shops use OEM parts? SB1083 analysis &amp; breakdown; tldr, no. (645s)
[6Fv8bd9ICb4] Who owns this? (199s)
...
</code></pre>
<h2><a href="#crate-features" id="user-content-crate-features" rel="nofollow noopener noreferrer"></a>Crate features</h2>
<p>Some features of RustyPipe are gated behind features to avoid compiling unneeded
dependencies.</p>
<ul>
<li><code>rss</code> Fetch a channel's RSS feed, which is faster than fetching the channel page</li>
<li><code>userdata</code> Add functions to fetch YouTube user data (watch history, subscriptions,
music library)</li>
</ul>
<p>You can also choose the TLS library used for making web requests using the same features
as the reqwest crate (<code>default-tls</code>, <code>native-tls</code>, <code>native-tls-alpn</code>,
<code>native-tls-vendored</code>, <code>rustls-tls-webpki-roots</code>, <code>rustls-tls-native-roots</code>).</p>
<h2><a href="#cache-storage" id="user-content-cache-storage" rel="nofollow noopener noreferrer"></a>Cache storage</h2>
<p>The RustyPipe cache holds the current version numbers for all clients, the JavaScript
code used to deobfuscate video URLs and the authentication token/cookies. Never share
the contents of the cache if you are using authentication.</p>
<p>By default the cache is written to a JSON file named <code>rustypipe_cache.json</code> in the
current working directory. This path can be changed with the <code>storage_dir</code> option of the
RustyPipeBuilder. The RustyPipe CLI stores its cache in the userdata folder. The full
path on Linux is <code>~/.local/share/rustypipe/rustypipe_cache.json</code>.</p>
<p>You can integrate your own cache storage backend (e.g. database storage) by implementing
the <code>CacheStorage</code> trait.</p>
<h2><a href="#reports" id="user-content-reports" rel="nofollow noopener noreferrer"></a>Reports</h2>
<p>RustyPipe has a builtin error reporting system. If a YouTube response cannot be
deserialized or parsed, the original response data along with some request metadata is
written to a JSON file in the folder <code>rustypipe_reports</code>, located in RustyPipe's storage
directory (current folder by default, <code>~/.local/share/rustypipe</code> for the CLI).</p>
<p>When submitting a bug report to the RustyPipe project, you can share this report to help
resolve the issue.</p>
<p>RustyPipe reports come in 3 severity levels:</p>
<ul>
<li>DBG (no error occurred, report creation was enabled by the <code>RustyPipeQuery::report</code>
query option)</li>
<li>WRN (parts of the response could not be deserialized/parsed, response data may be
incomplete)</li>
<li>ERR (entire response could not be deserialized/parsed, RustyPipe returned an error)</li>
</ul>
<h2><a href="#po-tokens" id="user-content-po-tokens" rel="nofollow noopener noreferrer"></a>PO tokens</h2>
<p>Since August 2024 YouTube requires PO tokens to access streams from web-based clients
(Desktop, Mobile). Otherwise streams will return a 403 error.</p>
<p>Generating PO tokens requires a simulated browser environment, which would be too large
to include in RustyPipe directly.</p>
<p>Therefore, the PO token generation is handled by a seperate CLI application
(<a href="https://codeberg.org/ThetaDev/rustypipe-botguard" rel="nofollow noopener noreferrer">rustypipe-botguard</a>) which is called
by the RustyPipe crate. RustyPipe automatically detects the rustypipe-botguard binary if
it is located in PATH or the current working directory. If your rustypipe-botguard
binary is located at a different path, you can specify it with the <code>.botguard_bin(path)</code>
option.</p>
<h2><a href="#authentication" id="user-content-authentication" rel="nofollow noopener noreferrer"></a>Authentication</h2>
<p>RustyPipe supports authenticating with your YouTube account to access
age-restricted/private videos and user information. There are 2 supported authentication
methods: OAuth and cookies.</p>
<p>To execute a query with authentication, use the <code>.authenticated()</code> query option. This
option is enabled by default for queries that always require authentication like
fetching user data. RustyPipe may automatically use authentication in case a video is
age-restricted or your IP address is banned by YouTube. If you never want to use
authentication, set the <code>.unauthenticated()</code> query option.</p>
<h3><a href="#oauth" id="user-content-oauth" rel="nofollow noopener noreferrer"></a>OAuth</h3>
<p>OAuth is the authentication method used by the YouTube TV client. It is more
user-friendly than extracting cookies, however it only works with the TV client. This
means that you can only fetch videos and not access any user data.</p>
<p>To login using OAuth, you first have to get a new device code using the
<code>rp.user_auth_get_code()</code> function. You can then enter the code on
<a href="https://google.com/device" rel="nofollow noopener noreferrer">https://google.com/device</a> and log in with your Google account. After generating the
code, you can call the <code>rp.user_auth_wait_for_login()</code> function which waits until the
user has logged in and stores the authentication token in the cache.</p>
<h3><a href="#cookies" id="user-content-cookies" rel="nofollow noopener noreferrer"></a>Cookies</h3>
<p>Authenticating with cookies allows you to use the functionality of the YouTube/YouTube
Music Desktop client. You can fetch your subscribed channels, playlists and your music
collection. You can also fetch videos using the Desktop client, including private
videos, as long as you have access to them.</p>
<p>To authenticate with cookies you have to log into YouTube in a fresh browser session
(open Incognito/Private mode). Then extract the cookies from the developer tools or by
using browser plugins like "Get cookies.txt LOCALLY"
(<a href="https://addons.mozilla.org/de/firefox/addon/get-cookies-txt-locally/" rel="nofollow noopener noreferrer">Firefox</a>)
(<a href="https://chromewebstore.google.com/detail/get-cookiestxt-locally/cclelndahbckbenkjhflpdbgdldlbecc" rel="nofollow noopener noreferrer">Chromium</a>).
Close the browser window after extracting the cookies to prevent YouTube from rotating
the cookies.</p>
<p>You can then add the cookies to your RustyPipe client using the <code>user_auth_set_cookie</code>
or <code>user_auth_set_cookie_txt</code> function. The cookies are stored in the cache file. To log
out, use the function <code>user_auth_remove_cookie</code>.</p>
