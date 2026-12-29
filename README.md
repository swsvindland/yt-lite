# yt-lite

A small native client for your YouTube subscriptions: one Rust core, and an app on top of it for
each platform, written in that platform's own UI toolkit. Stream URLs are resolved natively in
Rust (~0.2 s) and played by the operating system's own media player, so there is nothing else to
install. The apps never load YouTube's web player or a web view.

> **Unofficial personal project.** yt-lite is not affiliated with, endorsed by, or connected to
> YouTube or Google. It uses YouTube's public RSS feeds, the YouTube Data API with your own OAuth
> client, and YouTube's undocumented internal API, which may change or break at any time. Using
> third-party clients may conflict with YouTube's Terms of Service; use it at your own discretion.
> No credentials, tokens or Google OAuth clients are included in this repository.

## Screenshots

<p align="center">
  <img src="docs/screenshots/iphone/subscriptions.png" width="185" alt="iPhone: Subscriptions feed with a resume bar on the first video">
  <img src="docs/screenshots/iphone/channel.png" width="185" alt="iPhone: a channel page">
  <img src="docs/screenshots/android/subscriptions.png" width="185" alt="Android: Subscriptions feed">
  <img src="docs/screenshots/android/explore.png" width="185" alt="Android: Explore with topic chips">
</p>
<p align="center"><sub>iPhone (SwiftUI) and Android (Jetpack Compose)</sub></p>

<p align="center">
  <img src="docs/screenshots/mac/subscriptions.png" width="760" alt="Mac: sidebar, Subscriptions grid and the details inspector for the selected video">
</p>
<p align="center"><sub>Mac (SwiftUI): sidebar, grid and the details inspector</sub></p>

<p align="center">
  <img src="docs/screenshots/linux/watch.png" width="760" alt="Linux: the GTK app's watch page playing a video, with Up next beside the player">
</p>
<p align="center"><sub>Linux (GTK 4 + libadwaita): the watch page, playing through GStreamer</sub></p>

<p align="center">
  <img src="docs/screenshots/ipad/subscriptions.png" height="200" alt="iPad: sidebar and Subscriptions grid">
  <img src="docs/screenshots/vision/subscriptions.png" height="200" alt="Apple Vision Pro: the main window">
  <img src="docs/screenshots/watch/now-playing.png" height="200" alt="Apple Watch: Now Playing, controlling the phone">
</p>
<p align="center"><sub>iPad, Apple Vision Pro and Apple Watch</sub></p>

These are the real apps showing real feeds, without signing in to Google. Every screen of every
app is in [docs/screenshots.md](docs/screenshots.md). There are none of the Windows app yet: it
hasn't been run on Windows.

## Performance

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/benchmarks/summary-dark.svg">
    <img src="docs/benchmarks/summary-light.svg" width="760" alt="Bar chart. Memory with a list of videos on screen: yt-lite's Mac app 58 MB, youtube.com in Chrome 883 MB, in WebKit 826 MB. CPU time to play 30 seconds of the same 1080p video: yt-lite 2.92 CPU-seconds, Chrome 13.7, WebKit 7.89.">
  </picture>
</p>

Measured on 2026-11-14 on one Mac, signed out, with the same videos. On Android, against the
YouTube app in the same emulator, yt-lite's APK is 12 MB against 133 MB, it cold-starts in
216 ms against 487 ms, and it plays a video in 69 MB of memory against 392 MB.

It is not ahead everywhere. When no ad plays, youtube.com shows a video's first frame as fast as
yt-lite does. On Android the YouTube app scrolls more smoothly and downloaded less during
playback. And this compares a small client with a full one: no comments, no recommendations
beside the player, no ads. [docs/benchmarks.md](docs/benchmarks.md) has every figure, how it was
measured and what it does not show.

## What the core does

`crates/core` (`yt-lite-core`) has no UI. Everything in it is blocking and thread-safe; each app
runs it off its UI thread.

- **Subscriptions** (chronological), **For you** (recommendations), **Explore** (popular this
  week by topic), **Search** and **History** (everything you've played or marked watched, most
  recent first). Everything works without signing in; signing in brings over the channels you
  subscribe to on YouTube.
- **Your subscriptions are yt-lite's.** The phone apps subscribe and unsubscribe locally, from
  channel pages and channel search; YouTube's list is merged in when you're signed in, and
  nothing is ever changed on your YouTube account.
- **Mass-produced channels stay out** of For you, Explore and Search: young channels uploading
  at a pace few people keep up (often AI-generated) are hidden, and For you favors channels that
  are older and have more subscribers. See [Channels](#channels-and-subscriptions-cratescoresrcfeedchannelsrs).
- **No Shorts, anywhere.** Filtered centrally for every feed source; the filter fails closed
- Videos resume where you stopped (a red bar on the thumbnail shows how far you got) and count
  as watched once they've played to the end. Progress and watched state are kept locally
- Native stream resolver (a Rust port of the relevant part of yt-dlp): no yt-dlp, no JavaScript
  runtime, no web view
- **Video details** when you ask for them: views, likes, estimated dislikes, the publish date and
  the description, with working links and timestamps. No comments. See
  [Video details](#video-details-cratescoresrcyoutubedetailsrs).

The phone apps also **download videos for offline playback**: any video on request (or just its
sound), and **smart downloads**, which keep the newest subscription uploads and some of For you
ready to watch, up to a storage budget (5 GB by default), fetched while the phone charges on
Wi-Fi and replaced once watched. See [Downloads](#downloads-cratescoresrcoffline).

## Apps

| Platform | UI | Status | Docs |
|---|---|---|---|
| iPhone | SwiftUI, with CarPlay | working | [docs/apple.md](docs/apple.md) |
| Mac, iPad, Vision Pro, Apple Watch | SwiftUI (the Watch app is a remote for the phone) | in progress | [docs/apple.md](docs/apple.md) |
| Android | Jetpack Compose, Media3, with Android Auto | working | [docs/android.md](docs/android.md) |
| Linux | GTK4 | in progress | [docs/linux.md](docs/linux.md) |
| Windows | WinUI 3 | in progress | [docs/windows.md](docs/windows.md) |

The Apple and Android apps call the core through `crates/ffi`, which generates Swift and Kotlin
bindings with [UniFFI](https://mozilla.github.io/uniffi-rs/). To build the Apple apps, run
`scripts/build-apple.sh`, then open `ios/YtLite.xcodeproj`. For Android, run
`scripts/build-android.sh`, then open `android/` in Android Studio.

---

## Setup

### 1. Rust and build tools

Install Rust: <https://rustup.rs>. SQLite is compiled from source, so you need a C toolchain:
the Xcode Command Line Tools on macOS, Visual Studio Build Tools with the **"Desktop development
with C++"** workload on Windows (`rustup default stable-msvc`), gcc or clang on Linux.

```sh
cargo build
cargo test
```

Each app has its own tools (Xcode, Android Studio, ...); see its doc above.

### 2. Google Cloud OAuth client (for your subscription list)

The subscription list comes from the YouTube Data API, which needs your own OAuth client.
This is free; the apps use roughly 10 quota units per refresh out of 10,000/day.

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
   application type **Desktop app**. Copy the client ID and client secret into `config.toml`
   (below).
5. Build or start an app and sign in with Google. The core listens on a temporary
   `http://127.0.0.1:<port>` and Google's consent page redirects back to it. The desktop apps
   open your browser for that; the phone apps show the page in an in-app browser (a Custom Tab
   on Android).

The refresh token is stored in the system's credential store (the Keychain on Apple platforms,
Credential Manager on Windows, the Secret Service on Linux, an Android Keystore-encrypted store
on Android), never in a file. Access tokens are kept only in memory. **Sign out** deletes the
stored token.

You can skip OAuth entirely and list channel ids in `feed.extra_channels`; see below.

---

## Configuration

The core reads `config.toml` from your per-user config folder. A commented template is
`config.example.toml` in the repository; an app that finds no file writes it there on first run.
`scripts/build-apple.sh` and `scripts/build-android.sh` read the Google client from this file on
the machine you build on and bake it into the app, so create it first (set `YT_LITE_CONFIG` to
use another location):

```sh
mkdir -p ~/Library/Application\ Support/yt-lite       # macOS; see the table for other platforms
cp config.example.toml ~/Library/Application\ Support/yt-lite/config.toml
```

```toml
[google]
client_id = "1234-abc.apps.googleusercontent.com"
client_secret = "GOCSPX-..."

[feed]
refresh_interval_minutes = 15   # automatic refresh; values below 15 are raised to 15
max_age_days = 60               # hide uploads older than this
max_items = 1000                # rows loaded into the list
rss_concurrency = 8             # parallel RSS requests
hide_watched = false
hide_low_effort = true          # leave mass-produced channels out of For you / Explore / Search
extra_channels = []             # channel ids (UC...) followed via RSS, no sign-in needed
```

The template also has `[player]`, `[cache]` and `[ui]` sections left over from the earlier
desktop app (mpv and yt-dlp paths, thumbnail cache sizes, theme). The native apps keep their own
settings and only read what they need. The phone apps keep everything in their app container
instead (`Paths::in_dir`), and take only the Google client from this file.

Where things live on a desktop (`directories`' platform folders):

| | `config.toml` | SQLite cache | Thumbnail cache |
|---|---|---|---|
| Windows | `%APPDATA%\yt-lite\config\` | `%LOCALAPPDATA%\yt-lite\data\cache.sqlite3` | `%LOCALAPPDATA%\yt-lite\cache\thumbs\` |
| macOS | `~/Library/Application Support/yt-lite/` | `~/Library/Application Support/yt-lite/cache.sqlite3` | `~/Library/Caches/yt-lite/thumbs/` |
| Linux | `~/.config/yt-lite/` | `~/.local/share/yt-lite/cache.sqlite3` | `~/.cache/yt-lite/thumbs/` |

The SQLite cache holds videos, durations, Shorts verdicts, watched state, resume points,
subscriptions and channel stats.

Environment variables:

| Variable | Effect |
|---|---|
| `YT_LITE_CONFIG` | Use this config file instead |
| `YT_LITE_HOME` | Portable mode: config, data, cache, and its own credential-store entry under this folder |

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

Videos with no duration yet stay hidden until enrichment fills one in. Without sign-in, or when
the Data API refuses (a rejected sign-in, quota), the probe alone decides, and the duration is
filled in once the API answers again. At most 400 probes run per refresh.

### Playback

Every app plays the HLS master playlist the native resolver returns (all qualities, audio
included) in the platform's own player, so it gets native controls, hardware decoding and system
integration: AVPlayer on Apple platforms (Picture in Picture, AirPlay, lock-screen controls),
Media3 on Android. The Linux and Windows apps are in progress.

### Video details (`crates/core/src/youtube/details.rs`)

Every app shows a video's views, likes, estimated dislikes (with the share of likes), publish
date and description:

- **iPhone, iPad and Android**: a **Details** sheet. Long-press a video and pick *Details*. On
  Android, the ⓘ beside the player's ✕ opens it too.
- **Mac**: the inspector beside the grid.
- **Vision Pro, Linux and Windows**: under the player. Windows also shows details in the pane
  beside its grids.

How it works:

- **Source:** one InnerTube `next` request (the logged-out request behind youtube.com's watch
  page). It carries the exact views and likes, the date as YouTube writes it, and the
  description with its links. Link positions in it count UTF-16 units, so the core cuts the
  description into text and link parts and no app has to count characters.
- **Links:** a timestamp plays the video from there, or seeks it if it's already playing. Every
  other link opens in the browser, links to other videos and channels included. A like count
  the creator hid stays hidden; it isn't shown as 0.
- **Dislikes are an estimate.** YouTube hid dislike counts in 2021.
  [Return YouTube Dislike](https://returnyoutubedislike.com) estimates them, and its request runs
  alongside YouTube's. It gets 1.5 s, counted from when both start; if it's slower, details show
  without dislikes.
- **What Return YouTube Dislike sees:** the ID of each video whose details load, plus what any
  web request shows (your IP address and the app's `yt-lite/<version>` user agent). No account
  and no history are sent. Details load for:
  - every video whose watch page you open on Linux (opening it doesn't start playback)
  - every video played on Windows and Vision Pro (their watch pages show details)
  - every video that stays selected for 0.4 s in the Mac or Windows details pane
  - every Details sheet opened on iPhone, iPad and Android
- **When it's fetched:** only when details show, never in the background and never for the
  videos in a list. Details stay in memory for 10 minutes (the last 64 videos). Offline, details
  say they need a connection.

To see what the apps get for a video:

```sh
cargo run -p yt-lite-core --example details -- <video id>
```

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
3. Format selection: highest quality tier ≤ the requested maximum height (from YouTube's
   `qualityLabel`, so 2:1 and vertical videos are handled), then fps, then codec preference
   (`avc1`, `vp9`, `av01` by default); audio is the original-language track (auto-dubbed videos
   list several), non-DRC, best bitrate. Formats with a signature cipher, an `n` parameter, DRM
   or OTF/live fragments are never used.
4. The apps get the HLS master playlist. googlevideo **throttles open-ended requests** to about
   real time (measured: 150 KB/s for a 4 Mbps stream) but serves bounded range requests at full
   speed (40 MB/s), which is why playback goes through HLS segments and downloads use bounded
   ranges.
5. Live streams use the HLS manifest.

There is no fallback resolver: if YouTube changes something (or the video is age-restricted or
made for kids), the app shows the error. To debug the native path:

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

Smart downloads fetch For you in this order, mixed with your subscriptions. To see how the ranking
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
channel's About panel (once a month per channel, at most 120 a refresh, 8 at a time). The Apple
app shows Search and Explore results before that and takes the flagged ones out a moment later
(`search_unvetted`, `mass_produced`); the other apps wait for it:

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

- **Search**: videos only, by relevance, first page (~20 results).
- **Explore**: topic chips (Popular, Music, Gaming, Tech, …) run "uploaded this week, most
  viewed" searches. Popularity is global, so results skew toward the largest audiences.

Results go through the shared pipeline, so Shorts are filtered the same way as every other feed.

### Downloads (`crates/core/src/offline`)

Shared by the phone apps; the apps only decide *when* downloads run (see
[docs/apple.md](docs/apple.md#downloads) and [docs/android.md](docs/android.md#downloads)).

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
  you are refreshed. Candidates, most wanted first: videos you barely started in the last two
  days, then unwatched subscription uploads (newest first, within `feed.max_age_days`) with a For
  you video, in its order, after every two.
  Live streams, Shorts and anything played and abandoned are left out. Candidates are downloaded
  in order while they fit the budget; one bigger than a quarter of the budget is skipped. Each
  run starts by deleting the ones you finished or got at least 10% into, before it touches the
  network, and those aren't fetched again. To make room, smart downloads delete what's no longer a
  candidate (oldest first), then the least wanted, never anything more wanted than the video
  they're making room for. A smart download that fails is left for 12 hours (the next candidate
  takes its place). If YouTube refuses the streams it just handed out (HTTP 403), the download
  starts over with a new visitor session; after three videos in a row refused even so, the run
  stops. With the Audio only setting on, smart downloads save just the sound.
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

`Config::save` writes settings back into `config.toml` in place, keeping its comments and layout.

### Feed sources

`crates/core/src/feed/mod.rs` defines the `FeedSource` trait; Subscriptions and For you are the two
implementations. A source only *discovers* videos and returns
them with a retention policy. `feed::pipeline::refresh` then caches, enriches, and
Shorts-filters the output of **every** source, so a new source can't bypass the filter. The
planned InnerTube home/recommended feed is another `FeedSource` (`FeedKind::Home`, using
`Retain::OnlyFetched`). If InnerTube breaks, that one source gets fixed or disabled without
touching the UI.

### HTTP without tokio

The core is blocking: **`ureq`** (rustls), no async runtime. Each app runs its calls off the UI
thread the way its platform does (a detached `Task` in Swift, a coroutine dispatcher in Kotlin),
so no second async runtime is needed and threads exist only while requests are in flight.

---

## Development

```sh
cargo build         # the core
cargo test          # Shorts logic, RSS + player-response parsing (saved fixtures), format
                    # selection, LRU eviction, DB, config, offline downloads, …
cargo build -p yt-lite-ffi   # the UniFFI bindings crate (the build scripts do this too)
```

Workspace layout:

```
crates/core/         yt-lite-core: no UI; also builds for iOS and Android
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
crates/ffi/          UniFFI bindings: Swift (Apple), Kotlin (Android), C# (Windows); the GTK app
                     links it as a Rust crate
crates/gtk/          GTK 4 + libadwaita Linux app (see docs/linux.md)
ios/                 SwiftUI apps: iPhone, iPad, Mac, Vision Pro, Watch (see docs/apple.md)
android/             Jetpack Compose Android app (see docs/android.md)
windows/             WinUI 3 Windows app (see docs/windows.md)
scripts/build-apple.sh, scripts/build-android.sh, scripts/build-windows.ps1
scripts/make-icons.swift   the Apple and Windows app icons (Android's is a vector)
scripts/bench/             the benchmarks against youtube.com and the YouTube app (see docs/benchmarks.md)
docs/apple.md, docs/android.md, docs/linux.md, docs/windows.md
docs/screenshots.md, docs/benchmarks.md
```

### Planned

- **Real YouTube home feed** (cookie-authenticated InnerTube), as another `FeedSource` next to
  For you.
- Search pagination (continuations).

Non-goals: comments, uploading, live chat, notifications, Shorts, multiple accounts.

## License

MIT, see [LICENSE](LICENSE).
