# Video details: views, likes, estimated dislikes and the description

Date: 2026-11-29. Status: for Sam's approval (builder check done).

## Why

Sam has the latest builds and wants to see a video's view count, likes and dislikes, and to
read its description (links, timestamps, the full publish date). The apps already have a spot
for some of this: the Windows and Linux watch pages show a stats strip full of dashes, and
Windows has an empty description slot. The Mac and Vision Pro details leave the counts out. The
core has never fetched any of it.

**Success:** open any video's details on any app and see its views, likes, estimated dislikes
with a liked-share bar, the publish date and the description. Tapping a timestamp in the
description jumps to that point; tapping a link opens it.

## Goals

- One core call, `video_info(id)`, that every app uses.
- Every app shows it: iPhone, iPad, Mac, Vision Pro, Android, Linux (GTK), Windows.
- Fetched only when someone opens a video's details or watch page. Never in the background,
  never for every video in a list.

## Non-goals

- **Comments.** Sam said no.
- Counts on the video cards in lists (two requests per video, hundreds per refresh).
- A Settings switch for dislikes. Sam decided this knowing that Return YouTube Dislike sees
  every video whose details load (see Docs below). That's the same as its browser extension,
  which sends every video watched.
- Saving descriptions with downloads, or showing details offline. Offline, details say they
  need a connection; everything else about a downloaded video still works.
- Liking or disliking from the app.
- The Apple Watch app, CarPlay and Android Auto.

## Anti-goals

- A tap on a video must still start playing straight away on the phones and iPad. Details must
  not get between you and the video.
- No new background traffic, and nothing that slows a refresh or the time to first frame.
- If dislikes cause trouble, they are dropped rather than worked around. Sam: "we can always
  cut dislikes if it's too annoying to do". A missing dislike count must never block the rest,
  and a slow one may hold it up by about a second at most (see the dislike timeout below).

## Approaches considered (for the phones and iPad)

Today on iPhone, iPad and Android a tap goes straight to the full-screen player, so there is
no screen where details could go.

1. **A Details sheet (chosen).** "Details" goes in the long-press menu. Android's player also
   gets an ⓘ button beside its ✕. A tap still plays straight away.
2. **A watch page before playing**, like Linux and Windows: everything in one place, but every
   video takes two taps to start. Rejected: it breaks the one-tap anti-goal.
3. **Counts on every card.** Rejected: hundreds of requests per refresh.

Sam picked 1.

## Where the data comes from (checked 2026-11-29)

One request to InnerTube `next` as the logged-out WEB client. This is the same request
`youtube::related::fetch` already makes, through `listing::web_request`. Return YouTube Dislike
runs alongside it.

| What | Where in the `next` response | Example |
|------|------------------------------|---------|
| Views | `contents.twoColumnWatchNextResults.results.results.contents[*].videoPrimaryInfoRenderer.viewCount.videoViewCountRenderer.viewCount.simpleText` | `"449,765,213 views"` |
| Likes (exact) | the like button in that renderer's `videoActions.menuRenderer.topLevelButtons[0].segmentedLikeDislikeButtonViewModel`: accessibility text | `"like this video along with 20,156,766 other people"` |
| Likes (fallback) | `engagementPanels[*]…structuredDescriptionContentRenderer.items[0].videoDescriptionHeaderRenderer.factoid[]` whose label is `Likes` | `"20M"`, or `"N/A"` / "No likes or dislikes" when hidden |
| Publish date | `videoPrimaryInfoRenderer.dateText.simpleText` (also `videoDescriptionHeaderRenderer.publishDate`) | `"Apr 23, 2005"`; for streams and premieres it carries a prefix such as "Premiered" or "Streamed live on" |
| Description | `…structuredDescriptionContentRenderer.items[*].expandableVideoDescriptionBodyRenderer.attributedDescriptionBodyText` (`content` + `commandRuns`); fall back to `videoSecondaryInfoRenderer.attributedDescription` | full text; links are `commandRuns` with `startIndex`/`length` |
| Estimated dislikes | `GET https://returnyoutubedislikeapi.com/votes?videoId=<id>` → `dislikes` | `452966` |

Things found in real responses that the parser must handle:

- **Hidden likes:** the button's title is just "Like" and the factoid says "N/A". Likes are then
  unknown, not zero.
- **`commandRuns` offsets are UTF-16 code units**, not chars or bytes. This was checked on a
  description with emoji before its links. The core does the conversion. Apps never see offsets.
- Links come in several kinds:
  - `urlEndpoint` (`https://www.youtube.com/redirect?…&q=<real URL>`: unwrap `q`)
  - `watchEndpoint` with the same `videoId` and `startTimeSeconds`: a timestamp
  - `watchEndpoint` for another video: shown as a "• Title…" card text
  - `browseEndpoint` for channels (`@handle`) and hashtags
- The display text of a link is often shortened by YouTube (`"https://forkandembers.com/blogs/recip..."`,
  or a video's title for a video link) and uses non-breaking spaces. Show it as YouTube does.
- Live streams: the view text reads "N watching now". The number is still parsed. The app
  already knows from `Video.live` whether to say "watching".
- Text is English because the request sends `hl=en`, as every other request does. Parse
  numbers by removing commas. Treat any form that doesn't parse as unknown, never as an error.

## Design

### Core (`crates/core`)

A new module, `youtube::details`:

```rust
pub struct VideoInfo {
    pub views: Option<u64>,
    pub likes: Option<u64>,           // None when hidden or unparseable
    pub dislikes: Option<u64>,        // Return YouTube Dislike's estimate; None if it failed
    pub date_text: Option<String>,    // as YouTube writes it: "Apr 23, 2005", "Premiered Apr 23, 2005"
    pub description: Vec<DescriptionPart>, // in order; concatenating `text` gives the description
}
pub struct DescriptionPart { pub text: String, pub link: Option<Link> }
pub enum Link {
    Url(String),        // open in the browser (unwrapped redirect, or a youtube.com URL)
    Seek(u32),          // a timestamp in this video, in seconds
}
pub fn fetch(http: &Http, video_id: &str) -> Result<VideoInfo>
pub fn parse(next: &serde_json::Value, video_id: &str) -> VideoInfo  // pure, tested on fixtures
pub fn parse_dislikes(json: &str) -> Option<u64>                      // pure
```

- `fetch` runs `next` and the dislike request in parallel (`std::thread::scope`, the same as
  `YtLite::channel`). An error from `next` is returned. A failed dislike request is logged
  (`log::warn!`) and gives `dislikes: None`.
- The dislike request has its own 1.5 s timeout, counted from when both requests start. The
  shared agent's 20 s timeout doesn't apply to it. `next` usually takes 0.3–0.8 s, so in the
  worst case the rest waits about a second longer. That keeps one call and one loading state
  in every app. A timeout gives `dislikes: None` like any other failure.
- The description is returned as parts, not text plus offsets. Each platform counts string
  positions differently (Swift, Kotlin, C# and Pango all differ), so the core turns YouTube's
  UTF-16 offsets into parts once.
- Links:
  - `watchEndpoint` with this video's id and a `startTimeSeconds` → `Seek`.
  - Every other `watchEndpoint`, and every `browseEndpoint` → `Url` of the youtube.com page it
    points to (`commandMetadata.webCommandMetadata.url`, made absolute).
  - `urlEndpoint` → `Url` with the redirect unwrapped.
  - Runs with none of these stay plain text.
- `Http` gets a small public JSON GET (no auth header, a byte limit like `get_bytes`) for the
  dislike API.
- Fixtures go in `crates/core/tests/fixtures/`, trimmed to the parts the parser reads so they
  stay small:
  - `next_details.json`: "Me at the zoo", with video links and timestamps
  - `next_details_emoji.json`: emoji before URL links
  - `next_details_hidden_likes.json`: likes hidden
  - `ryd_votes.json`: a Return YouTube Dislike response

  Unit tests cover every field above plus the "unknown" cases.

### FFI (`crates/ffi`)

- `YtLite::video_info(id: String) -> Result<VideoInfo>`: blocking, like every other call. Apps
  call it off the UI thread.
- UniFFI records mirror the core types: `VideoInfo`, `DescriptionPart`, and `Link` as a UniFFI
  enum.
- An in-memory cache in `YtLite`: the last 64 videos, each kept 10 minutes. It uses the
  existing `lru::WeightedLru` with weight 1, plus a fetched-at time. Opening the same video's
  details twice in a row costs nothing. Nothing is written to the database.
- Regenerate the Swift, Kotlin and C# bindings with the usual build scripts.

### What every app shows

The same pieces everywhere, in the platform's own style:

- **Stats line:**
  - `449M views · 20M likes · ~453K dislikes`, then a thin bar showing the share of likes
    among likes plus estimated dislikes, with "97.8% liked".
  - Unknown counts are left out (no dashes). With no likes or no dislikes there is no bar.
  - Dislikes always carry the `~` and an "estimated" note: a tooltip or caption saying it is an
    estimate from Return YouTube Dislike.
  - Windows' `VideoStats` already has the formats (compact counts, `~`, "% liked") and can be
    used as the model.
- **Date:** `date_text`.
- **Description:**
  - Selectable text with links.
  - In the sheets and panes it starts collapsed to about 6 lines, with "Show more".
  - `Url` opens in the system browser.
  - `Seek` jumps there. If this video is playing in this app, it seeks the player. Otherwise it
    starts playing the video from that point (video, not audio only).
- **Loading and errors:**
  - A small spinner where the stats and description go. The title, actions and play buttons
    show at once from the `Video` already in hand.
  - On failure: "Couldn't load details" with Retry. When offline: "Details need a connection".

### Per app

- **iPhone and iPad** (`ios/YtLite`):
  - Add "Details" (`info.circle`) to the long-press menu in `VideoViews.swift`, and to the
    Downloads screen's menu.
  - It opens a sheet with the existing `VideoDetails` view (thumbnail, Resume/Play, Listen,
    Download, Mark as watched, Open channel, Copy link, Share), plus the new stats line and
    description below it. Medium and large detents.
  - The system player (`AVPlayerViewController`) has no public place for an extra button on
    iOS, so the iPhone and iPad player gets no ⓘ. Details are in the long-press menu only.
- **Mac** (inspector) and **Vision Pro** (watch window): both already use `VideoDetails`, which
  gains the stats line and description. The Mac inspector fills when a video is selected, so it
  fetches only once the selection has stayed put for 0.4 s. Clicking or arrowing through the
  grid doesn't send a request for every video passed. The same applies to the Windows details
  pane.
- **Android** (`android/.../ui`):
  - Add "Details" to the long-press menus in `VideoGrid.kt` and `DownloadsScreen.kt`. It opens
    a `ModalBottomSheet` with the same actions as the menu, plus stats and description.
  - `VideoPlayer.kt` gets an ⓘ beside its ✕, shown and hidden with its controls. It opens the
    same sheet over the player without pausing, and a timestamp there seeks the player.
- **Linux** (`crates/gtk/src/watch.rs`):
  - When the watch page opens, fetch on a background thread (`bg.rs`), fill `StatsStrip::set`,
    and add the date and the description under it.
  - The description is a `GtkLabel` with markup links. `activate-link` handles `Seek` and
    returns false for URLs so GTK opens them.
- **Windows** (`windows/`):
  - Fill `VideoStats` and `VideoDetailsViewModel.Description` from `video_info`.
  - Render the description with hyperlinks in a `RichTextBlock`. A timestamp seeks the player.
  - Checked with `windows/smoke-test.sh` and `check-winui.sh` on this Mac. It still has never
    run on Windows.

### Docs

- README "What the core does": details, and that the estimated dislikes come from Return
  YouTube Dislike. Under "How it works", say which video IDs go there:
  - every video played on Linux, Windows and Vision Pro (their watch pages show details)
  - every video that stays selected for 0.4 s in the Mac or Windows details pane
  - every Details sheet opened on iPhone, iPad and Android

  Also say that nothing else is sent: no account, and no list of what you watched.
- Remove the "core doesn't fetch them" notes in `docs/apple.md`, `docs/linux.md`,
  `docs/windows.md` and the code comments that say the same.

## Constraints

- Logged out, like everything else (no OAuth for this).
- No tokio: blocking `Http`, threads, the same as the rest of the core.
- UniFFI 0.32 types only. The C# bindings come from uniffi-bindgen-cs, which supports records
  and enums with data.
- Mac builds from this tree sign in from the login keychain. Any Mac run for checking or
  screenshots must use a scratch copy with the keyring service renamed (see the project's
  notes).

## Left to the builder

- Exact layout, spacing, fonts and icons in each app, within each app's existing style.
- How "Show more" collapses in each toolkit.
- Trimming the fixtures.
- Whether the parser prefers the primary-info fields or the description-header fields when
  both exist (they matched in every sample).
- Cache eviction details beyond "64 videos, 10 minutes".

## Calls made without asking Sam (correct any of these)

- The iPhone and iPad player gets no ⓘ, because the system player has no place for one.
- Links to other videos, channels and hashtags open youtube.com in the browser rather than in
  yt-lite.
- The publish date is YouTube's own text, not reformatted per locale.
- Dislikes wait at most 1.5 s (from the start) rather than coming in as a second step.
- The Mac and Windows details panes wait for the selection to settle (0.4 s) before fetching.
- Details are not saved for offline use.
