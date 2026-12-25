# API host audit — debrid, streaming, metadata (2026-12-25)

Every host below was probed live over HTTPS from this machine. Hosts that need a
key were probed with an invalid or missing key; that proves the route is alive
and returns the documented envelope, but not a real authenticated flow.

## Debrid / Streams

| Host | Probe | Result |
| --- | --- | --- |
| `api.torbox.app` | `GET /v1/api/user/me` (no key / bad key) | 401 `NO_AUTH` / `BAD_TOKEN` (`{success, error, detail, data}`) |
| `api.real-debrid.com` | `GET /rest/1.0/user` | 401 JSON (`bad_token`) |
| `www.premiumize.me` | `GET /api/account/info` (Bearer bad key) | 200 `{"status":"error","message":"Not logged in.","code":"authentication_failed"}` |
| `zileanfortheweebs.midnightignite.me` | `GET /dmm/filtered?Query=The%20Matrix` | 200 JSON array, 213 KB; `raw_title`, `info_hash`, `size` string |

Doc checks (live):

- **TorBox** (`api-docs.torbox.app`, `api.torbox.app/openapi.json`): base
  `https://api.torbox.app`, paths `/v1/api/...`.
  - `POST /v1/api/torrents/createtorrent` is **`multipart/form-data`** with field
    `magnet`. Response `data.torrent_id` (matches `CreateTorrentResponse`).
  - `GET /v1/api/torrents/myitem?id=&bypass_cache=true` returns `data` as an
    object with `download_state`, `download_finished`, `download_present`,
    `files[].id`, `files[].size` (all present in the schema). `files` is `null`
    until the download finishes.
  - `GET /v1/api/torrents/requestdl?token=&torrent_id=&file_id=` takes the key
    as the `token` query parameter; `data` is a string URL.
- **Real-Debrid** (`api.real-debrid.com` docs): base
  `https://api.real-debrid.com/rest/1.0/`, Bearer token, `addMagnet` (form
  `magnet`), `info/{id}`, `selectFiles/{id}` (form `files`, 204),
  `unrestrict/link` (form `link`). Code matches.
- **Premiumize** (`www.premiumize.me/api`): Bearer header is the recommended
  auth (query `apikey`/`pin` are legacy but still accepted). Magnet submit is
  `POST /api/transfer/create` with form field **`src`**. Transfer statuses:
  `queued`, `running`, `finished`, `seeding`, `error` (`seeding` = files
  available). Folder listing is `GET /api/folder/list?id=`; file entries carry
  `type: "file"` and `link`.

**Defects found and fixed in `rust-app/src/debrid.rs`:**

1. TorBox `createtorrent` was sent as `application/x-www-form-urlencoded`; the
   documented contract is `multipart/form-data`. Now builds a one-field
   multipart body by hand (no new reqwest feature), pinned by unit test
   `torbox_create_body_is_multipart_with_the_magnet_field`.
2. Premiumize resolve used `POST /api/torrent/create` with `url=` and
   `apikey=` in the query. That route now returns the HTML 404 page, so every
   Premiumize resolve failed. Now uses `/api/transfer/create` with `src=` and
   Bearer auth on all Premiumize calls.
3. Premiumize `seeding` transfers were treated as still in progress (timeout).
   Now treated as finished; `banned`/`deleted`/`timeout` are errors.

## Streaming / playlist / guide / artwork hosts

| Host / URL | Probe | Result |
| --- | --- | --- |
| `dearbulut.github.io/iptv/playlists/best.m3u` | GET | 200 `audio/x-mpegurl`, 3.20 MB |
| playlist `x-tvg-url` | header | now `https://dearbulut.github.io/iptv/epg/guide.xml.gz` |
| `dearbulut.github.io/iptv/epg/guide.xml.gz` | HEAD + range | 200 `application/gzip`, 18,974,040 B, gzip magic `1f 8b`, Last-Modified 2026-12-25 |
| sample stream (`livesg1.rtva.hiway.media/...manifest.m3u8`) | range GET | 206 `application/vnd.apple.mpegurl` |
| `upload.wikimedia.org` channel logo | GET | 200 `image/png` |
| `picsum.photos/1920/1080` (curated wallpaper) | GET | 200 `image/jpeg`, 258 KB |
| `www.reddit.com` wallpaper listing (HighTV UA) | GET | 403 (known: works from residential IPs only) |

Note: the current playlist's `x-tvg-url` points at dearbulut's own guide, not
`epg.kanya.io` (that host still answers 200 but is no longer referenced). The
code derives the guide from the playlist header (`rust/src/m3u.rs`
`guide_urls`), so no code change was needed.

## Metadata / content hosts

| Host | Probe | Result |
| --- | --- | --- |
| `api.streamx.qzz.io` | `/search?q=matrix&type=movie&skip=0` | 200, `metas[]` with `name`/`releaseInfo`/`poster`/`background`/`imdb_id` |
| `api.streamx.qzz.io` | `/catalog/movie/top?skip=0` | 200, 131 KB `metas[]` |
| `api.streamx.qzz.io` | `/meta/movie/tt0133093` | 200 `meta{...}` (cast, director, genre, description, …) |
| `images.metahub.space` | backdrop `tt0133093` | 200 `image/jpeg` 689 KB |
| `itunes.apple.com` | `/search?entity=podcast` | 200 JSON |
| `api.open-meteo.com` | `/v1/forecast` | 200 JSON |
| `www.thesportsdb.com` | `/api/v1/json/123/eventsday.php?d=2026-12-25` | 200 JSON events (key `123` works) |
| `www.onlineradios.app/api/v1` | `/stations?limit=2` | 200 JSON (`id` numeric, `stream_url`, `logo_url`, `tags`) |
| `cdn.onlineradios.app` | station logo `.avif` | 200 `image/png` 14 KB |
| `ipwho.is` | `/` | 200 JSON |
| `www.mysubs.org` | `/api/v1/search?q=matrix&page=1` | 200 JSON titles |
| `www.mysubs.org` | `/api/v1/titles/the-matrix-1999/subtitles?page=1` | 200 JSON subtitles |
| `api.themoviedb.org/3` | `/configuration` (no key) | 401 JSON |
| `image.tmdb.org` | known poster path | 200 `image/jpeg` |
| `api4.thetvdb.com/v4` | `/login` (bad key) | 401 `InvalidAPIKey` |
| `webservice.fanart.tv/v3` | `/movies/603` (bad key) | 401 `invalid API key` |
| `api.ratingposterdb.com` | root / dummy key path | 302 to panel / 403 (host alive) |
| `api.trakt.tv` | `POST /oauth/device/code` (dummy client) | 401 `invalid_client` (route alive) |
| `api.simkl.com` | `POST /oauth2/device` (dummy client) | 401 `invalid_client` (route alive) |

MySubs live search titles carry an `http://www.mysubs.org/...` `url` field, but
the app builds its links from `slug` and the `urls.{srt,download,page}` fields,
which are HTTPS. No code change needed.

## Not verified

- Authenticated flows for TorBox, Premiumize, Real-Debrid, TMDb, TVDB, Fanart.tv,
  RPDB, Trakt and Simkl (no real keys used).
- On-device / emulator run of the changed `debrid.rs` paths.
- `cargo test` engine crate was not touched; app debrid tests pass.
