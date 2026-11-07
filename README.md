# yt-lite

A small native desktop client for your YouTube subscriptions, built with Rust and
[GPUI Kit](https://github.com/longbridge/gpui-kit) (GPUI + gpui-component). Stream URLs are
resolved natively in Rust (~0.2 s) and played by the operating system's own media player
(AVPlayer on macOS, the WinRT MediaPlayer on Windows), so there is nothing else to install.
[mpv](https://mpv.io) is available as an alternative backend, and
[yt-dlp](https://github.com/yt-dlp/yt-dlp), if installed, is a fallback resolver. The app
never loads YouTube's web player or a web view.

> **Unofficial personal project.** yt-lite is not affiliated with, endorsed by, or connected to
> YouTube or Google. It uses YouTube's public RSS feeds, the YouTube Data API with your own OAuth
> client, and YouTube's undocumented internal API, which may change or break at any time. Using
> third-party clients may conflict with YouTube's Terms of Service; use it at your own discretion.
> No credentials, tokens or Google OAuth clients are included in this repository.

- Sidebar with **Subscriptions** (chronological), **For you** (recommendations), **Explore**
  (popular this week by topic), **Search**, **History** (everything you've played or marked
  watched, most recent first; remove videos or clear it) and **Settings**. Everything works
  without signing in; signing in brings over the channels you subscribe to on YouTube.
- **Your subscriptions are yt-lite's.** The phone apps subscribe and unsubscribe locally, from
  channel pages and channel search; YouTube's list is merged in when you're signed in, and
  nothing is ever changed on your YouTube account.
- **Mass-produced channels stay out** of For you, Explore and Search: young channels uploading
  at a pace few people keep up (often AI-generated) are hidden, and For you favors channels that
  are older and have more subscribers. See [Channels](#channels-and-subscriptions-cratescoresrcfeedchannelsrs).
- Responsive grid: thumbnail, title, channel, duration, age
- **No Shorts, anywhere.** Filtered centrally for every feed source; the filter fails closed
- Click a video to play it in a native player window (1080p max by default). It resumes where
  you stopped (a red bar on the thumbnail shows how far you got; ↺ starts over) and counts as
  watched once it has played to the end. Progress and watched state are kept locally, for every
  player backend
- Native stream resolver (a Rust port of the relevant part of yt-dlp), yt-dlp as fallback
- Optional SponsorBlock via the mpv script (mpv backend)
- Low memory: virtualized grid, byte-capped thumbnail cache, idle trimming, and a live RSS readout

Primary target is Windows 11; macOS is supported too (menu bar, ⌘ shortcuts, `.app` bundle).
There are phone apps on the same Rust core too:

- **iPhone** (SwiftUI, with CarPlay): `scripts/build-ios.sh`, then open `ios/YtLite.xcodeproj`.
  See [docs/ios.md](docs/ios.md).
- **Android** (Jetpack Compose, Media3, with Android Auto): `scripts/build-android.sh`, then open
  `android/` in Android Studio. See [docs/android.md](docs/android.md).

The phone apps also **download videos for offline playback**: any video on request (or just its
sound), and **smart downloads**, which keep the newest subscription uploads and then For you
ready to watch, up to a storage budget (5 GB by default), fetched while the phone charges on
Wi-Fi and replaced once watched. See [Downloads](#downloads-cratescoresrcoffline).

---

## Setup (Windows 11)

### 1. Build tools

1. Install Rust with the MSVC toolchain: <https://rustup.rs> (`rustup default stable-msvc`).
2. Install **Visual Studio 2022 Build Tools** with the **"Desktop development with C++"**
   workload. It must include a **Windows 10/11 SDK**: GPUI's release build compiles its
   HLSL shaders with `fxc.exe` from the SDK, and SQLite is compiled from source.

```powershell
cargo build --release
.\target\release\yt-lite.exe
```

Release builds run without a console window and log to `%LOCALAPPDATA%\yt-lite\data\yt-lite.log`.
Debug builds (`cargo run`) log to the console.

### 2. Optional: yt-dlp (fallback) and mpv (alternative player)

Nothing is required to play videos. Optionally:

```powershell
winget install yt-dlp.yt-dlp     # fallback when the native resolver fails
winget install shinchiro.mpv     # only if you set player.backend = "mpv"
```

or with scoop:

```powershell
scoop bucket add extras
scoop install extras/mpv yt-dlp
```

The app finds them on `PATH`, in scoop's `shims` folder, and in winget's `Links` folder. If it
can't, clicking a video shows an error with install instructions; set `player.mpv_path` /
`player.ytdlp_path` in the config to full paths. yt-dlp is only used when the native resolver
fails, but keep it installed and up to date (`yt-dlp -U` or `winget upgrade yt-dlp.yt-dlp`):
YouTube changes often break old versions of either.

## Setup (macOS)

```sh
scripts/bundle-macos.sh --install     # builds target/release/yt-lite.app, copies to /Applications
brew install yt-dlp                   # optional fallback resolver (and mpv, for the mpv backend)
```

Any Xcode Command Line Tools install is enough to build. Config lives in
`~/Library/Application Support/yt-lite/config.toml` (⌘, opens the folder), the refresh token in
the login Keychain.

**Keychain prompts:** macOS ties Keychain access to the app's code signature. `cargo run` (via the
runner in `.cargo/config.toml`) and `scripts/bundle-macos.sh` sign yt-lite with your first
"Apple Development" certificate (Xcode creates one when you add your Apple ID; override with
`YT_LITE_SIGN_IDENTITY`). The signature then stays the same across rebuilds, so click
**Always Allow** once. Without a certificate it falls back to ad-hoc signing and macOS asks after
every rebuild. The token is read once per run. Logs go to
`~/Library/Application Support/yt-lite/data/yt-lite.log` when launched from the bundle.

Shortcuts: ⌘K / ⌘F search, ⌘R refresh, ⇧⌘H hide/show watched, ⌘, settings, ⌘W / ⌘Q quit
(Ctrl on Windows; F5 also refreshes).

### 3. Google Cloud OAuth client (for your subscription list)

The subscription list comes from the YouTube Data API, which needs your own OAuth client.
This is free; the app uses roughly 10 quota units per refresh out of 10,000/day.

1. Go to <https://console.cloud.google.com/> and create a project (e.g. "yt-lite").
2. **APIs & Services → Library**: enable **YouTube Data API v3**.
3. **APIs & Services → OAuth consent screen** (also called "Google Auth Platform"):
   - User type **External**. Fill in the app name and your email.
   - Scopes: add `https://www.googleapis.com/auth/youtube.readonly`.
   - Audience / test users: add your own Google account.
   - **Publishing status:** while the app is in **Testing**, Google expires refresh tokens
     after **7 days**, so you'd have to sign in again every week. To avoid that, click
     **Publish app** ("In production"). You don't need verification for personal use. You'll
     see a "Google hasn't verified this app" warning at sign-in; click *Advanced → Go to
     yt-lite*.
4. **APIs & Services → Credentials → Create credentials → OAuth client ID**,
   application type **Desktop app**. Copy the client ID and client secret into the config
   file (below).
5. Start yt-lite and click **Sign in with Google**. Your browser opens Google's consent page
   and redirects back to a temporary `http://127.0.0.1:<port>` listener in the app.

The refresh token is stored in **Windows Credential Manager** (service `yt-lite`), never in a
file. Access tokens are kept only in memory. **Sign out** deletes the stored token.

You can skip OAuth entirely and list channel ids in `feed.extra_channels`; see below.

---

## Configuration

`%APPDATA%\yt-lite\config\config.toml` (created with defaults on first run; the gear button
opens its folder). Restart the app after editing. A commented template is in `config.example.toml` in the repository.

```toml
[google]
client_id = "1234-abc.apps.googleusercontent.com"
client_secret = "GOCSPX-..."

[player]
backend = "system"        # "system" (built-in OS player, nothing to install) or "mpv"
mpv_path = "mpv"          # full path, or a name found on PATH
ytdlp_path = "yt-dlp"     # passed to mpv as ytdl_hook-ytdl_path
max_height = 1080         # yt-dlp format: bestvideo[height<=?1080]+bestaudio
sponsorblock = false      # load the SponsorBlock mpv script if present
# sponsorblock_script = 'C:\Tools\mpv\sponsorblock.lua'
extra_args = []           # appended to the mpv command line, e.g. ["--volume=60"]
resolver = "native"       # "native" (falls back to yt-dlp if it fails) or "yt-dlp"
codecs = ["avc1", "vp9", "av01"]   # native resolver preference at equal quality

[feed]
refresh_interval_minutes = 15   # automatic refresh; values below 15 are raised to 15
max_age_days = 60               # hide uploads older than this
max_items = 1000                # rows loaded into the grid
rss_concurrency = 8             # parallel RSS requests
hide_watched = false
hide_low_effort = true          # leave mass-produced channels out of For you / Explore / Search
extra_channels = []             # channel ids (UC...) followed via RSS, no sign-in needed

[cache]
thumb_memory_mb = 50     # hard cap on decoded thumbnails in RAM (minimum 16)
thumb_disk_mb = 300      # on-disk JPEG cache, pruned least-recently-used on startup

[ui]
show_memory = true       # RSS readout in the status bar
dark = true
```

Other locations:

| What | Where |
|---|---|
| SQLite cache (videos, durations, Shorts verdicts, watched, resume points, subscriptions, channel stats) | `%LOCALAPPDATA%\yt-lite\data\cache.sqlite3` |
| Thumbnail disk cache | `%LOCALAPPDATA%\yt-lite\cache\thumbs\` |

Environment variables:

| Variable | Effect |
|---|---|
| `YT_LITE_CONFIG` | Use this config file instead |
| `YT_LITE_HOME` | Portable mode: config, data, cache, and its own Keychain/Credential Manager entry under this folder |
| `YT_LITE_SCROLL_TEST=1` | Memory self-test: scroll the whole grid twice and log RSS |
| `YT_LITE_AUTOPLAY=<id>` | Play this video on startup (testing aid) |
| `YT_LITE_PAGE=foryou\|explore\|search\|settings` | Start on that page (testing aid) |
| `YT_LITE_SEARCH=<query>` | Start with this search (testing aid) |
| `RUST_LOG` | Log filter, e.g. `info,yt_lite=debug` |

### SponsorBlock (mpv backend only)

Download `sponsorblock.lua` from <https://github.com/po5/mpv_sponsorblock> and save it as
`%APPDATA%\yt-lite\config\mpv-scripts\sponsorblock.lua` (or point `player.sponsorblock_script`
at it), then set `sponsorblock = true`. Keep it **out of** mpv's own `scripts` folder, or mpv
will autoload it regardless of this setting.

---

## How it works

### Subscriptions feed

1. The channel list is yt-lite's own (the `channels` table). Signed in, `subscriptions.list`
   (50 per page, 1 unit/page) is merged into it on each refresh: channels new on YouTube are
   added, ones imported earlier that are gone from YouTube's list are dropped, and channels you
   subscribed to or unsubscribed from in yt-lite stay that way (`Db::import_subscriptions`). A
   failed call (offline, quota) just leaves the list as it was. Not signed in, the local list
   (and `feed.extra_channels`) is all there is.
2. Each channel's uploads come from the free RSS feed
   `https://www.youtube.com/feeds/videos.xml?channel_id=…` (latest 15, no quota), 8 at a time.
   If RSS fails for a channel, its uploads playlist (`UC…` → `UU…`) is read via
   `playlistItems.list` instead (1 unit).
3. Durations come from `videos.list`, 50 ids per call, only for videos that don't have one
   yet. Each video is fetched once and cached in SQLite.

### Shorts filter (fails closed)

A video is shown only after it has a cached **not-a-Short** verdict:

1. **RSS link:** YouTube's RSS now links Shorts as `/shorts/<id>` instead of `/watch?v=`. That
   is a definitive Short.
2. **Duration:** longer than 3 minutes (181 s with rounding slack), or live/upcoming, means not
   a Short.
3. **Probe** for anything ≤ 3 minutes: a non-following `HEAD https://www.youtube.com/shorts/<id>`.
   `200` means Short; a redirect to `/watch` means not a Short. Anything else (e.g. a consent
   wall) is inconclusive: the video stays hidden and is retried on the next refresh. The probe
   sends the `SOCS=CAI` consent cookie so EU users don't get the consent redirect.

Videos with no duration yet stay hidden until enrichment fills one in. Without sign-in, the
probe alone decides. At most 400 probes run per refresh.

### Playback backends

**`system` (default)** plays the HLS stream from the native resolver in the OS's own player:

- **macOS:** AVPlayer in an AVKit window. Native controls, fullscreen, Picture in Picture,
  AirPlay, hardware decoding. `crates/desktop/src/system_player/macos.rs`.
- **Windows:** the built-in WinRT `MediaPlayer`, rendered through Windows.UI.Composition into a
  Win32 window (`crates/winplayer`). Media keys and the Windows media flyout work. Controls:
  Space/K or click = pause, ←/→ = 5 s, J/L = 10 s, ↑/↓ = volume, M = mute, F or double-click =
  fullscreen, Esc = leave fullscreen. The title bar shows the time; click the bar at the bottom
  to seek.

The player window is reused for the next video. Closing it stops playback and releases the
stream. If native resolution fails and yt-dlp is installed, yt-dlp supplies the URL instead.

**`mpv`** starts an external mpv with direct URLs (or with yt-dlp as its resolver as a
fallback). It supports the SponsorBlock script; see below.

`YT_LITE_AUTOPLAY=<video id>` plays a video on startup, which is handy for testing playback.

### Native stream resolver (`crates/core/src/resolve`)

A port of the part of yt-dlp's YouTube extractor that matters here (yt-dlp is public domain):

1. One InnerTube `POST /youtubei/v1/player` request as the **`visionos`** client. As of
   2026-10 it is the only client yt-dlp uses whose stream URLs need neither a JS runtime
   (signature/`n` deciphering) nor a PO token. `android_vr` started getting 403s in 2026-08.
2. `visitorData` (a logged-out session id) is required; without it YouTube answers
   `LOGIN_REQUIRED` "confirm you're not a bot". That response carries a fresh one, so the
   resolver retries once with it and caches it in SQLite. YouTube flags sessions after a
   while; when the cached one gets `LOGIN_REQUIRED`, the resolver starts a new session the
   same way. If a brand-new session is rejected too, YouTube is blocking the IP address.
3. Format selection: highest quality tier ≤ `max_height` (from YouTube's `qualityLabel`, so
   2:1 and vertical videos are handled), then fps, then `codecs` order; audio is the
   original-language track (auto-dubbed videos list several), non-DRC, best bitrate. Formats
   with a signature cipher, an `n` parameter, DRM or OTF/live fragments are never used.
4. The system player gets the HLS master playlist (all qualities, audio included). For the mpv
   backend, mpv gets the two adaptive URLs directly (`--audio-file`), with `--ytdl=no`. Two
   details:
   - googlevideo **throttles open-ended requests** to about real time (measured: 150 KB/s for a
     4 Mbps stream) but serves bounded range requests at full speed (40 MB/s). mpv is told to
     fetch in 10 MiB chunks (`--stream-lavf-o-append=request_size=10485760`), as mpv's own
     ytdl_hook does.
   - A `Referer: https://www.youtube.com/watch?v=<id>` header lets the SponsorBlock script
     find the video id.
5. Live streams use the HLS manifest.

If anything fails (YouTube changed something, age-restricted, made-for-kids), playback falls
back to mpv + yt-dlp automatically. To debug the native path:

```sh
cargo run -p yt-lite-core --example resolve -- <video id or URL> [max_height]
```

When YouTube breaks it, the fix is usually updating the `VISIONOS` constants in
`crates/core/src/resolve/innertube.rs` from yt-dlp's `INNERTUBE_CLIENTS`.

### For you (`crates/core/src/feed/foryou.rs`)

Recommendations without signing in to YouTube. Logged out, YouTube's own home feed is empty
("Try searching to get started"), so yt-lite builds one:

1. Seeds are up to 10 videos you recently watched most of in yt-lite, weighted by how recently
   and how much (ones you left within seconds aren't seeds), topped up with your newest
   subscription uploads until you've played a few.
2. For each seed, the InnerTube `next` endpoint (WEB client, logged out) returns the related
   videos youtube.com shows next to it.
3. The candidates are ordered by how likely you are to watch them (`feed/interest.rs`):
   relevance, added up over every seed that lists a video and weighted by the seed and the
   position there, times your affinity for the channel, learned from your history (a finished
   video counts 1, one stopped partway the share you watched, one left within seconds −½, all
   fading with a 45-day half-life). Smaller factors: subscribed channels, freshness, and a
   penalty for videos much longer than what you usually watch. Then variety: each further video
   from a channel already picked counts for less. The seeds and anything already played are
   dropped, up to 150 videos.
4. Listings include the duration, so the shared pipeline's Shorts filter rarely needs the Data
   API. Shorts shelves are skipped outright.

Smart downloads fetch For you in this order, after your subscriptions. To see how the ranking
does on your own history (it learns from all but your last few days and shows where the channels
and videos you then watched land, next to the old round-robin order):

```sh
cargo run -p yt-lite-core --example foryou -- <copy of cache.sqlite3> [holdout days]
```

On one phone's history (288 videos played), the channels watched in the following 3 days filled
6 of the top 10 instead of 1, and the videos actually watched next moved from positions 46+ to
1, 2, 3, 5 and 6.

It refreshes when stale (15 min) and whenever you open the tab after playing something.

### Channels and subscriptions (`crates/core/src/feed/channels.rs`)

Logged-out InnerTube again (`youtube/channel.rs`):

- **Channel page**: `browse` on the channel's Videos tab gives its header (title, avatar, handle,
  subscribers, video count) and about 30 videos, newest first, with a continuation token for
  the next page. The **About panel** (when it joined, subscribers, videos, views) is a `browse`
  continuation whose token youtube.com takes from the header; yt-lite builds it (a small
  protobuf), so it's one request on its own.
- **Channel search**: `search` with the channels-only filter.
- **Subscribe / unsubscribe** happen in yt-lite only. Subscribing puts the channel's videos
  already loaded (its page) into Subscriptions at once; the next refresh fetches the rest by RSS.

**Vetting.** For you, Explore and Search show channels YouTube picked, so yt-lite reads each new
channel's About panel (once a month per channel, at most 120 a refresh, 8 at a time):

- **Mass-produced** (`low_effort`): younger than two years, 40 or more uploads, averaging two or
  more a week since it joined (over at least four weeks). That's what AI-generated channels look
  like ("started this year, already 100 videos"); people rarely keep up that pace from the start.
  With `feed.hide_low_effort` (on by default; a switch in Settings on every app) their videos are
  left out of For you, Explore and Search, never Subscriptions or a channel's page, and never
  channels you subscribe to. Smart downloads always skip them. A channel's page says why it was
  flagged.
- **Trust** in For you's ranking: about 0.5 for a channel under six months old with under a
  thousand subscribers, up to 1.1 for one over five years old with a million or more;
  mass-produced ones get 0.2. The more you finish a channel's videos, the less this counts, so a
  small channel you like isn't held back.

Dislikes aren't public any more (YouTube hid them in 2021), so like/dislike ratios can't be
used. To see how the rules judge real channels:

```sh
cargo run -p yt-lite-core --example channels -- "<search query>" <UC… id>…
```

On 2026-10-27, For you on a test phone vetted 60 channels and flagged 5, among them one that
started in April 2026 with 105 videos and one with 1,961 videos in two years; they had ranked
62nd and 75th–78th of 79.

### Search and Explore (`crates/core/src/feed/query.rs`)

Both use InnerTube `search` as the logged-out WEB client (YouTube removed the logged-out
Trending/Explore pages in 2025; their browse ids now return "invalid argument").

- **Search** (⌘K / ⌘F): videos only, by relevance, first page (~20 results).
- **Explore**: topic chips (Popular, Music, Gaming, Tech, …) run "uploaded this week, most
  viewed" searches. Popularity is global, so results skew toward the largest audiences.

Results go through the shared pipeline, so Shorts are filtered the same way as every other feed.

### Downloads (`crates/core/src/offline`)

Shared by the phone apps; the apps only decide *when* downloads run (see
[docs/ios.md](docs/ios.md#downloads) and [docs/android.md](docs/android.md#downloads)). The desktop
app doesn't download yet.

- **What's downloaded:** the H.264 video stream (up to the download quality; YouTube offers H.264
  up to 1080p) and the AAC audio stream from the same `visionos` player response the resolver
  uses, or just the audio. H.264 because every player decodes it in hardware, and both fit in MP4.
- **Fetching** (`fetch.rs`): bounded range requests of up to 10 MiB, which googlevideo serves at
  full speed (about 35 MB/s measured; open-ended requests are throttled). Each stream is appended
  to a `.part` file, so a download resumes from that file's length after the app was stopped, the
  network dropped, or Wi-Fi went away. Stream URLs expire after about 6 hours: a refused URL is
  resolved again and the download carries on from the same byte (the database remembers which
  streams, `itag:length`, the parts belong to).
- **Remuxing** (`mux.rs`, no ffmpeg): YouTube's streams are DASH, fragmented MP4 (`moov` without
  samples, then `moof`+`mdat` pairs). They're rewritten as one ordinary MP4 with the `moov` first:
  samples are copied untouched, and the fragments' runs become the sample tables (`stts`, `ctts`,
  `stss`, `stsz`, `stsc`, `stco`/`co64`); the edit list (B-frame delay) is kept. A 10-minute 720p
  video is 78 MB and remuxes in about 60 ms. AVFoundation and ExoPlayer open, seek and decode
  every frame of the result; audio-only downloads are `.m4a` files made the same way.
- **Smart downloads** (`plan.rs`, `Db::smart_candidates`): before each run, Subscriptions and For
  you are refreshed. Candidates, most wanted first: videos you barely started, unwatched
  subscription uploads (newest first, within `feed.max_age_days`), then For you in its order.
  Live streams, Shorts and anything played and abandoned are left out. Candidates are downloaded
  in order while they fit the budget; one bigger than a quarter of the budget is skipped. Each
  run starts by deleting the ones you finished or got at least 10% into, before it touches the
  network, and those aren't fetched again. To make room, smart downloads delete what's no longer a
  candidate (oldest first), then the least wanted, never anything more wanted than the video
  they're making room for. A smart download that fails is given up on (the next candidate takes
  its place). With the Audio only setting on, smart downloads save just the sound.
- **Yours vs smart:** downloads you ask for don't count toward the budget and are never deleted
  for you (you get three tries before one is marked failed). Keeping a smart download makes it
  yours. Deleting any download stops smart downloads from fetching that video again.
- **Space:** smart downloads leave at least 2 GB free on the device, yours 512 MB.
- **One run at a time:** a run for your downloads makes a smart run stop and takes over; the smart
  run continues afterwards. Losing the connection ends a run (it resumes later).
- **Playback:** `play` returns the downloaded file when there is one, so a downloaded video plays
  with no connection at all (in CarPlay and Android Auto too). Listening to a downloaded video
  turns its picture track off, so nothing is decoded for it.

```sh
cargo run -p yt-lite-core --example download -- <video id or URL> [max_height|audio] [out dir]
```

### Settings

Settings (sidebar, or ⌘,) edits `config.toml` in place with comments preserved. Quality, hide
watched, feed age and theme apply immediately; the player backend, Google client, refresh
interval and thumbnail memory apply after a restart.

### Feed sources

`crates/core/src/feed/mod.rs` defines the `FeedSource` trait; Subscriptions and For you are the two
implementations. A source only *discovers* videos and returns
them with a retention policy. `feed::pipeline::refresh` then caches, enriches, and
Shorts-filters the output of **every** source, so a new source can't bypass the filter. The
planned InnerTube home/recommended feed is another `FeedSource` (`FeedKind::Home`, using
`Retain::OnlyFetched`). If InnerTube breaks, that one source gets fixed or disabled without
touching the UI.

### HTTP without tokio

GPUI has its own executors and isn't tokio-based. Rather than running a tokio runtime on a side
thread for `reqwest`, yt-lite uses blocking **`ureq`** (rustls) on **smol's blocking thread
pool** (`smol::unblock`), which hands back an ordinary future that GPUI tasks `.await`. No
second async runtime, and threads exist only while requests are in flight.

---

## Memory

The status bar shows the process RSS (Windows: working set) plus the thumbnail cache size, and
the log records RSS at startup, after each refresh, and every 5 minutes.

What keeps it low:

- **Virtualized grid** (`uniform_list`): only visible rows are built, and only visible cards
  request thumbnails.
- **Thumbnails** are `mqdefault.jpg` (320×180, no letterboxing) decoded once at display size
  into a byte-capped LRU (`cache.thumb_memory_mb`). Evicted images are also removed from
  GPUI's GPU sprite atlas (`cx.drop_image`), otherwise the atlas would grow without bound.
- **Idle trim:** 60 s after the window loses focus, all decoded thumbnails are released. They
  reload from the disk cache in milliseconds when you come back.
- SQLite page cache is limited to about 2 MB; refresh runs at most every 15 minutes.

Measured on macOS (Apple Silicon, Retina, 1400×900 window), release build, 23 channels
→ 345 videos, 121 Shorts hidden, 224 shown:

| State | RSS |
|---|---|
| Window open, idle | 75–105 MB |
| After scrolling all 224 cards, thumbnail LRU full (49 MB) | 229 MB, stable across passes (no leak) |
| Thumbnail cap 20 MB, same scroll | 177–184 MB |
| 60 s after backgrounding (idle trim) | 181 MB |

With the `system` backend the player runs inside the yt-lite process, so its memory counts too:
on macOS, RSS was 212 MB while playing a 1080p video, versus about 89 MB for the feed alone.
The stream is released when you close the player window. With `backend = "mpv"`, playback
memory is in mpv's process instead.

On Apple Silicon each cached thumbnail counts about twice: the CPU buffer plus its GPU-atlas
copy share unified memory. On Windows with a discrete GPU the atlas lives in VRAM, and a
non-Retina window has much smaller swapchain buffers. **The Windows numbers have not been
measured yet.** To check against the 150 MB target:

```powershell
$env:YT_LITE_SCROLL_TEST=1; $env:RUST_LOG="info"; cargo run --release
```

The output includes `memory [scroll test pass 2]`. If a full cache goes over budget, lower
`cache.thumb_memory_mb` (24–32 still holds several screens of thumbnails).

---

## Development

```sh
cargo test          # Shorts logic, RSS + player-response parsing (saved fixtures), format
                    # selection, LRU eviction, DB, config, mpv args, …
cargo run           # debug build (dependencies are optimized even in dev)
```

Workspace layout:

```
crates/core/         yt-lite-core: no UI; also builds for iOS (aarch64-apple-ios)
  src/config.rs        config.toml + platform dirs
  src/net.rs           ureq client, Shorts probe, bounded parallel map
  src/auth.rs          OAuth + PKCE (loopback flow behind the `loopback-auth` feature)
  src/db.rs            SQLite cache
  src/shorts.rs        pure Shorts classification
  src/resolve/         native stream resolver (InnerTube player + format selection)
  src/thumbcache.rs    thumbnail disk cache
  src/offline/         downloads: resumable range fetches, MP4 remuxer, smart-download planning
  src/lru.rs           byte-capped LRU
  src/youtube/         Data API, RSS, durations, URL parsing
  src/feed/            FeedSource trait, pipeline, subscriptions and For you sources, interest ranking,
                       channel vetting (channels.rs)
  examples/resolve.rs  CLI for the native resolver
  examples/download.rs downloads and remuxes a video like the phone apps (no database)
  examples/foryou.rs   For you's ranking against your own history (holdout)
  examples/channels.rs vets channels (About panel) like the feeds do
  tests/fixtures/      RSS feeds and player responses captured 2026-10-07 (URLs scrubbed)
crates/desktop/      yt-lite: GPUI app
  src/main.rs          bootstrap, menus, shortcuts, logging, window
  src/player.rs        playback planning: backend choice, native resolve / yt-dlp, mpv launch
  src/system_player/   OS player: AVPlayer (macOS), winplayer (Windows)
  src/thumbs.rs        decode to display size + in-memory LRU
  src/mem.rs           RSS readout
  src/app_state.rs     shared config / services / account state (GPUI globals)
  src/ui/              app shell + sidebar, feed grid, settings, shared thumbnail store
crates/winplayer/     Windows MediaPlayer window (pure-Rust bindings; type-checks from any host
                     with `cargo check -p yt-lite-winplayer --target x86_64-pc-windows-msvc`)
crates/ffi/          UniFFI bindings (Swift and Kotlin) for the phone apps
ios/                 SwiftUI iPhone app (see docs/ios.md)
android/             Jetpack Compose Android app (see docs/android.md)
scripts/bundle-macos.sh, scripts/build-ios.sh, scripts/build-android.sh
scripts/make-icons.swift   the app icon for iOS, macOS and Windows (Android's is a vector)
docs/ios.md, docs/android.md
```

### Phase 2 (designed for, not built)

- **Real YouTube home feed** (cookie-authenticated InnerTube), as another `FeedSource` next to
  For you.
- Search pagination (continuations), and channel pages on the desktop (the phone apps have them).
- **Embedded libmpv** inside the GPUI window.

- **Search.**

Non-goals: comments, uploading, live chat, notifications, Shorts, multiple accounts, mobile.

## License

MIT, see [LICENSE](LICENSE).
