# Video details Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every yt-lite app shows a video's views, likes, estimated dislikes, publish date and
description (with working links and timestamps), fetched on demand through one core call.

**Architecture:**
- A pure parser in `yt-lite-core` (`youtube::details`) reads the InnerTube `next` response.
- A fetcher runs that request alongside Return YouTube Dislike, with its own 1.5 s timeout.
- The FFI exposes `YtLite::video_info(id)` with a 64-entry, 10-minute in-memory cache.
- Each app adds the same pieces in its own toolkit: a stats line, the date, and the
  description.
- The phones and iPad get a Details sheet from the long-press menu. Android's player also gets
  an ⓘ button.

**Tech Stack:** Rust (ureq 3, serde_json, UniFFI 0.32), SwiftUI, Jetpack Compose (Material 3),
GTK 4 + libadwaita (gtk-rs), WinUI 3 / C# with uniffi-bindgen-cs.

**Spec:** `docs/superpowers/specs/2026-11-29-video-details-design.md`

## Global Constraints

- Logged out only. Requests go through `listing::web_request` (WEB client, `hl=en`, `gl=US`),
  as `related::fetch` does.
- Blocking calls only, no tokio. Apps call the core off their UI thread.
- Fetch only when details are shown. Never in the background, never per card in a list.
- Mac inspector and Windows details pane: fetch only once the selection has stayed the same
  for 0.4 s.
- Dislikes: `GET https://returnyoutubedislikeapi.com/votes?videoId=<id>`, field `dislikes`.
  - It gets its own 1.5 s timeout, counted from when both requests start.
  - Any failure gives `dislikes: None`, logged with `log::warn!`, and never fails the call.
- Cache: the last 64 videos, each kept 10 minutes, in memory only. Nothing goes in the
  database.
- Unknown counts are left out of the UI (no dashes). The bar and "% liked" show only when both
  likes and dislikes are known and their sum is > 0.
- Dislikes always show with `~` and the note "Estimated by Return YouTube Dislike" (tooltip or
  caption).
- Copy, used exactly:
  - menu item: "Details"
  - loading failed: "Couldn't load details" with a "Retry" button
  - offline: "Details need a connection"
  - collapsed description: "Show more" / "Show less"
  - bar caption: "{p:.1}% liked"
- Description links:
  - `Url` opens in the system browser.
  - `Seek(s)`: if this video is playing in this app, seek to `s`. Otherwise play the video
    (not audio only) starting at `s`.
- The description starts collapsed to 6 lines in sheets and panes. On the Linux and Windows
  watch pages it is collapsed too, with "Show more".
- A tap on a video still plays immediately on iPhone, iPad and Android.
- Mac runs must use a scratch copy with the keyring service renamed. Never run a Mac build
  made from this tree as it is (it signs in with Sam's real account).
- Work on branch `video-details`. Commit after each task, ending messages with
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **A video whose likes are hidden** shows views, date and description, with no likes and no
   bar. It does not show "0 likes". Tested in Task 1 (`hidden_likes_are_unknown`).
2. **A description with emoji before its links** puts every link on the right words.
   YouTube's offsets are UTF-16. Tested in Task 1 (`links_after_emoji_land_on_their_text`).
3. **The "00:00" timestamp** carries no `startTimeSeconds` and must still be `Seek(0)`, not a
   URL. Tested in Task 1 (`timestamps_are_seeks_including_zero`).
4. **Switching videos quickly** never shows the previous video's details. This covers the Up
   next list on the Linux and Windows watch pages, arrowing through the Mac and Windows grids,
   and a sheet closed and reopened on another video. Each app drops a result whose id isn't the
   one on screen. Tested in the Task 3 cache tests (keyed by id), and checked by hand in Tasks
   4, 6, 7 and 8 (step "switch videos fast").
5. **Return YouTube Dislike down or slow** must not hold the rest back by more than about a
   second. Tested in Task 2 (`slow_dislikes_time_out`, a local listener that never answers).

---

### Task 1: Core parser `youtube::details`

**Files:**
- Create: `crates/core/src/youtube/details.rs`
- Modify: `crates/core/src/youtube/mod.rs` (add `pub mod details;`)
- Create fixtures, trimmed:
  - `crates/core/tests/fixtures/next_details.json`
  - `crates/core/tests/fixtures/next_details_emoji.json`
  - `crates/core/tests/fixtures/next_details_hidden_likes.json`
  - `crates/core/tests/fixtures/ryd_votes.json`

**Interfaces:**
- Produces (in `yt_lite_core::youtube::details`):
  ```rust
  #[derive(Clone, Debug, Default, PartialEq)]
  pub struct VideoInfo {
      pub views: Option<u64>,
      pub likes: Option<u64>,
      pub dislikes: Option<u64>,
      pub date_text: Option<String>,
      pub description: Vec<DescriptionPart>,
  }
  #[derive(Clone, Debug, PartialEq)]
  pub struct DescriptionPart { pub text: String, pub link: Option<Link> }
  #[derive(Clone, Debug, PartialEq)]
  pub enum Link { Url(String), Seek(u32) }
  pub fn parse(next: &serde_json::Value, video_id: &str) -> VideoInfo
  pub fn parse_dislikes(body: &str) -> Option<u64>
  ```

- [ ] **Step 1: Save and trim the fixtures**

  Fetch the `next` responses for these three videos, as the logged-out WEB client:
  - `jNQXAC9IVRw` → `next_details.json`
  - `kOmt-_Gso14` → `next_details_emoji.json`
  - `mDYifggCD1I` → `next_details_hidden_likes.json`

  Use the curl body from `listing::web_request`: client WEB, version `2.20261001.00.00`,
  `hl=en`, `gl=US`, the `SOCS=CAI` cookie.

  Trim each one to `{"contents": <same path, keeping only the videoPrimaryInfoRenderer and
  videoSecondaryInfoRenderer items>, "engagementPanels": [<only panels whose content has
  structuredDescriptionContentRenderer>]}`. Also delete every
  `watchEndpointSupportedOnesieConfig` key, since those are long and unused. Save
  `https://returnyoutubedislikeapi.com/votes?videoId=jNQXAC9IVRw` as `ryd_votes.json`.

  If YouTube's text has changed by then, update the expected values in Step 2 from the saved
  files. The structure is what matters.

- [ ] **Step 2: Write the failing tests** (in `details.rs`, `#[cfg(test)]`, fixtures via
  `include_str!("../../tests/fixtures/…")` as `listing.rs` does)

  ```rust
  #[test] fn counts_and_date() {
      let i = parse(&json(ZOO), "jNQXAC9IVRw");
      assert_eq!(i.views, Some(449_765_213));
      assert_eq!(i.likes, Some(20_156_766));        // "along with 20,156,766 other people"
      assert_eq!(i.date_text.as_deref(), Some("Apr 23, 2005"));
      assert_eq!(i.dislikes, None);                  // never from `next`
  }
  #[test] fn description_concatenates_to_the_full_text() {
      let i = parse(&json(ZOO), "jNQXAC9IVRw");
      let text: String = i.description.iter().map(|p| p.text.as_str()).collect();
      assert!(text.starts_with("Microplastics are accumulating in human brains"));
      assert!(text.ends_with("00:17 End"));
  }
  #[test] fn timestamps_are_seeks_including_zero() {
      let i = parse(&json(ZOO), "jNQXAC9IVRw");
      let seeks: Vec<_> = i.description.iter()
          .filter_map(|p| match p.link { Some(Link::Seek(s)) => Some((p.text.as_str(), s)), _ => None })
          .collect();
      assert_eq!(seeks, [("00:00", 0), ("00:05", 5), ("00:17", 17)]);
  }
  #[test] fn other_videos_are_youtube_urls() {
      let i = parse(&json(ZOO), "jNQXAC9IVRw");
      assert!(i.description.iter().any(|p| p.link == Some(Link::Url(
          "https://www.youtube.com/watch?v=0PT5c1z3LL8".into()))));
  }
  #[test] fn redirects_are_unwrapped() {
      let i = parse(&json(EMOJI), "kOmt-_Gso14");
      let p = i.description.iter().find(|p| p.text == "https://forkandembers.com/blogs/recip...").unwrap();
      assert_eq!(p.link, Some(Link::Url(
          "https://forkandembers.com/blogs/recipes/cebu-lechon-belly-crispy-filipino-pork-belly".into())));
  }
  #[test] fn links_after_emoji_land_on_their_text() {
      let i = parse(&json(EMOJI), "kOmt-_Gso14");
      let p = i.description.iter().find(|p| p.link == Some(Link::Url("https://lickd.co/".into()))).unwrap();
      assert_eq!(p.text, "https://lickd.co");
  }
  #[test] fn hidden_likes_are_unknown() {
      let i = parse(&json(HIDDEN), "mDYifggCD1I");
      assert_eq!(i.likes, None);
      assert_eq!(i.views, Some(1_995_133));
      assert_eq!(i.date_text.as_deref(), Some("Feb 9, 2021"));
  }
  #[test] fn junk_is_unknown_not_an_error() {
      assert_eq!(parse(&serde_json::json!({}), "x"), VideoInfo::default());
  }
  #[test] fn dislikes_from_ryd() {
      assert_eq!(parse_dislikes(RYD), Some(452_966));
      assert_eq!(parse_dislikes("not json"), None);
      assert_eq!(parse_dislikes(r#"{"likes":3}"#), None);
  }
  ```

- [ ] **Step 3: Run them and confirm they fail**

  Run: `cargo test -p yt-lite-core details`
  Expected: FAIL to compile (`parse` not found).

- [ ] **Step 4: Implement `parse` and `parse_dislikes`**

  Use `serde_json::Value` lookups, as `listing.rs` does.
  - **Views:** `videoPrimaryInfoRenderer.viewCount.videoViewCountRenderer.viewCount`, from
    `simpleText` or the joined `runs[].text`. Keep the leading digits and commas, strip the
    commas, parse. This also covers "N watching now". Fall back to the header factoid labelled
    `Views`.
  - **Likes:** search the like button subtree
    (`videoActions.menuRenderer.topLevelButtons[0].segmentedLikeDislikeButtonViewModel`) for a
    string containing `along with `, and read the digits and commas after it. The core has no
    `regex` dependency; don't add one. If nothing matches, use the header factoid
    labelled `Likes`, read with a compact-number parser (`20M`, `319K`, `1.2B`). `N/A` or no
    match gives `None`.
  - **Date:** `videoPrimaryInfoRenderer.dateText.simpleText`, falling back to the header's
    `publishDate.simpleText`.
  - **Description:** `attributedDescriptionBodyText` from the
    `expandableVideoDescriptionBodyRenderer`. If it's missing, use
    `videoSecondaryInfoRenderer.attributedDescription`.
    - Encode `content` to UTF-16 (`encode_utf16().collect::<Vec<u16>>()`).
    - Sort `commandRuns` by `startIndex`, skip runs that overlap or fall out of range, and cut
      the text into parts at run edges with `String::from_utf16_lossy`.
    - Join adjacent plain parts, so the description alternates plain text and links.
  - **Link for a run** (from `onTap.innertubeCommand`):
    - `watchEndpoint.videoId == video_id` → `Seek(startTimeSeconds or 0)`.
    - `urlEndpoint.url` → the URL's `q` query parameter when the host is
      `www.youtube.com/redirect`, otherwise the URL itself. Use the `url` crate, already a
      dependency (`Url::parse` + `query_pairs`).
    - Any other `watchEndpoint`, or a `browseEndpoint` → `https://www.youtube.com` +
      `commandMetadata.webCommandMetadata.url`.
    - Anything else: no link.
  - **`parse_dislikes`:** `serde_json::from_str::<Value>` → `["dislikes"].as_u64()`.

- [ ] **Step 5: Run the tests and confirm they pass**

  Run: `cargo test -p yt-lite-core details`
  Expected: 9 passed.

- [ ] **Step 6: Commit** the module and fixtures, with the message "Core: parse a video's
  views, likes, date and description".

---

### Task 2: Core fetch with the dislike timeout

**Files:**
- Modify: `crates/core/src/net.rs` (add `get_text_with_timeout`)
- Modify: `crates/core/src/youtube/details.rs` (add `fetch`)
- Create: `crates/core/examples/details.rs`, run by hand

**Interfaces:**
- Consumes: Task 1's `parse` and `parse_dislikes`, and `listing::web_request`.
- Produces:
  ```rust
  impl Http { pub fn get_text_with_timeout(&self, url: &str, timeout: Duration) -> Result<String> }
  pub fn fetch(http: &Http, video_id: &str) -> Result<VideoInfo>          // details.rs
  pub(crate) fn fetch_with(http: &Http, video_id: &str, ryd_base: &str, ryd_timeout: Duration) -> Result<VideoInfo>
  pub const RYD_BASE: &str = "https://returnyoutubedislikeapi.com";
  pub const RYD_TIMEOUT: Duration = Duration::from_millis(1500);
  ```

- [ ] **Step 1: Write the failing test** `slow_dislikes_time_out`

  Bind a `std::net::TcpListener` on `127.0.0.1:0` that accepts connections and never replies.
  Call `get_text_with_timeout(&format!("http://{addr}/votes?videoId=x"), Duration::from_millis(300))`.
  Assert that it returns `Err` within 1 s of `Instant::now()`.

- [ ] **Step 2: Run it** with `cargo test -p yt-lite-core slow_dislikes_time_out`. Expected:
  FAIL to compile.

- [ ] **Step 3: Implement `get_text_with_timeout`**

  Use a per-request config on the existing agent:
  `self.agent.get(url).config().timeout_global(Some(timeout)).build().call()`. Bail on any
  status other than 200, with a 64 KiB body limit.

- [ ] **Step 4: Implement `fetch` and `fetch_with`**

  - Use `std::thread::scope`. One thread runs
    `get_text_with_timeout(&format!("{ryd_base}/votes?videoId={id}"), ryd_timeout)` and then
    `parse_dislikes`.
  - The calling thread runs `listing::web_request(http, "next", json!({"videoId": id}))` and
    then `parse`.
  - Set `dislikes` from the thread. On an error or a `None`, log
    `log::warn!("dislikes for {id}: {e:#}")`.
  - `fetch` calls `fetch_with(http, id, RYD_BASE, RYD_TIMEOUT)`.

- [ ] **Step 5: Run the tests**

  Run: `cargo test -p yt-lite-core details`. Expected: the 9 Task 1 tests plus
  `slow_dislikes_time_out` pass.

- [ ] **Step 6: Add and run the example**

  `crates/core/examples/details.rs <id>` prints the `VideoInfo` debug and how long it took.

  Run: `cargo run -p yt-lite-core --example details -- jNQXAC9IVRw`
  Expected: views around 449M, likes around 20M, dislikes `Some(...)`, under 2 s.

- [ ] **Step 7: Commit** with the message "Core: fetch video details, with estimated dislikes
  from Return YouTube Dislike".

---

### Task 3: FFI `video_info`, its cache, and the bindings

**Files:**
- Create: `crates/ffi/src/details.rs` (records and the cache)
- Modify: `crates/ffi/src/lib.rs`: a `mod details;`, a `details: details::Cache` field on
  `YtLite` set in its constructor, and the `video_info` method
- Regenerate:
  - `ios/YtLite/Generated/*` (`scripts/build-ios.sh`, or the bindgen step in it)
  - `android/app/src/main/java/uniffi/yt_lite_ffi/yt_lite_ffi.kt` (`scripts/build-android.sh`)
  - `windows/YtLite.Core/Generated/yt_lite_ffi.cs` (`windows/smoke-test.sh`)
- Modify: `windows/YtLite.SmokeTest/Program.cs`, adding a network check

**Interfaces:**
- Consumes: Task 2's `details::fetch`.
- Produces (UniFFI; the generated names in each language follow):
  ```rust
  #[derive(Debug, Clone, uniffi::Record)]
  pub struct VideoInfo { pub views: Option<u64>, pub likes: Option<u64>, pub dislikes: Option<u64>,
                         pub date_text: Option<String>, pub description: Vec<DescriptionPart> }
  #[derive(Debug, Clone, uniffi::Record)]
  pub struct DescriptionPart { pub text: String, pub link: Option<DescriptionLink> }
  #[derive(Debug, Clone, uniffi::Enum)]
  pub enum DescriptionLink { Url { url: String }, Seek { secs: u32 } }
  // on YtLite:
  pub fn video_info(&self, id: String) -> Result<VideoInfo>
  ```
  Generated names:
  - Swift: `core.videoInfo(id:)` → `VideoInfo`, with `.url(url:)` and `.seek(secs:)`
  - Kotlin: `core.videoInfo(id)`, with `DescriptionLink.Url` and `DescriptionLink.Seek`
  - C#: `core.VideoInfo(id)`, with `DescriptionLink.Url` and `DescriptionLink.Seek` records

- [ ] **Step 1: Write the failing tests** in `crates/ffi/src/details.rs` for
  `Cache { new(cap: usize, ttl: Duration), get(&self, id: &str, now: Instant) -> Option<VideoInfo>, put(&self, id: String, info: VideoInfo, now: Instant) }`:
  - `fresh_hit`: put at t0, get at t0 + 9 min returns `Some`.
  - `expired_miss`: get at t0 + 11 min returns `None`.
  - `keyed_by_id`: put "a", get "b" returns `None`.
  - `capped`: with cap 2, put a, b, c, then get "a" returns `None`.

- [ ] **Step 2: Run them** with `cargo test -p yt-lite-ffi details`. Expected: FAIL to compile.

- [ ] **Step 3: Implement**

  - `Cache` wraps `Mutex<WeightedLru<String, (Instant, VideoInfo)>>`, with weight 1 per entry.
  - `video_info` checks the cache first. On a miss it calls `details::fetch`, converts the
    result with `From<core::VideoInfo>`, stores it, and returns it. Errors aren't cached.
  - Constants: `CACHE_CAP = 64`, `CACHE_TTL = 10 * 60 s`.

- [ ] **Step 4: Run the tests**

  Run: `cargo test -p yt-lite-ffi details && cargo clippy -p yt-lite-ffi -- -D warnings`
  Expected: pass, no warnings.

- [ ] **Step 5: Regenerate the bindings and add the smoke-test check**

  - Regenerate Swift, Kotlin and C#.
  - In `Program.cs`, add under `if (network)`:
    `Check("video_info (network)", () => core.VideoInfo("jNQXAC9IVRw").Views > 400_000_000 ? "ok" : null);`

  Run: `windows/smoke-test.sh --network`
  Expected: the new line prints "ok" and every earlier check still passes.

- [ ] **Step 6: Commit** with the message "FFI: video_info with a 10-minute cache; regenerate
  the bindings".

---

### Task 4: Apple: details in the Mac inspector and Vision Pro's watch window

**Files:**
- Create: `ios/YtLite/VideoInfoView.swift`
- Modify:
  - `ios/YtLite/AppModel.swift`: add `videoInfo(_:)` and a `startAt` parameter on
    `play`/`start`
  - `ios/YtLite/VideoDetails.swift`: show `VideoInfoView` below the actions; add a 0.4 s
    debounce in `VideoInspector`
  - `ios/YtLite/PlayerWindow.swift` (Mac/Vision `PlayerPresenter`) and
    `ios/YtLite/PlayerView.swift` (iOS `PlayerPresenter`): add `seekIfPlaying`
  - `ios/YtLite/AudioPlayer.swift`: add `seekIfPlaying`
  - `ios/YtLite/ChannelScreens.swift`: move the private `compact(_:)` to an internal
    `CountText.compact(_:)` in `VideoInfoView.swift`

**Interfaces:**
- Consumes: `core.videoInfo(id:)` from Task 3.
- Produces:
  ```swift
  // AppModel
  func videoInfo(_ id: String) async throws -> VideoInfo        // background { try core.videoInfo(id: id) }
  func play(_ video: Video, audioOnly: Bool? = nil, fromStart: Bool = false, startAt: Double? = nil, from list: [Video]? = nil)
  func seek(_ video: Video, to secs: Double)   // seekIfPlaying on PlayerPresenter or AudioPlayer, else play(video, audioOnly: false, startAt: secs)
  // PlayerPresenter (both implementations) and AudioPlayer
  func seekIfPlaying(videoID: String, to secs: Double) -> Bool
  // View
  struct VideoInfoView: View { let video: Video; var delay: Duration = .zero }
  ```

- [ ] **Step 1: Implement `AppModel` and the players**

  - `start(_:audioOnly:fromStart:startAt:)` passes `startAt ?? playable.startSecs` as the
    `PlayItem` start, or as `AudioPlayer.play(start:)`.
  - `seekIfPlaying` returns false unless the current item's `video.id == videoID`.

- [ ] **Step 2: Build `VideoInfoView`**

  - A `.task(id: video.id)` waits `delay`, then awaits `model.videoInfo(video.id)`. It drops
    the result if the task was cancelled, which happens when `video.id` changed.
  - States: loading (`ProgressView`), loaded, failed ("Couldn't load details" + "Retry"),
    offline (`URLError.notConnectedToInternet`, or the FfiError text containing "offline" /
    "network": "Details need a connection").
  - **Stats line:** a `Text` joining the known items with " · ": `"\(compact) views"`,
    `"\(compact) likes"`, `"~\(compact) dislikes"`. The dislikes item has
    `.help("Estimated by Return YouTube Dislike")` and an accessibility hint with the same
    text. Under it, a `ProgressBar`-style capsule with the likes share and "{p}% liked" when
    the ratio is known.
  - **Date:** `info.dateText` in `.secondary`.
  - **Description:**
    - One `Text(AttributedString)` built from the parts. A `Url` part gets `.link = URL`. A
      `Seek` part gets `.link = URL(string: "ytlite-seek:\(secs)")`.
    - Add `.environment(\.openURL, OpenURLAction { url in … })`. For the `ytlite-seek` scheme
      it calls `model.seek(video, to:)` and returns `.handled`. Anything else returns
      `.systemAction`.
    - `.textSelection(.enabled)`, `.lineLimit(expanded ? nil : 6)`, and a "Show more" /
      "Show less" button when the text is longer than 6 lines (or over 400 characters, as a
      simple stand-in).

- [ ] **Step 3: Wire it in**

  - `VideoDetails` shows `VideoInfoView(video: video, delay: inInspector ? .milliseconds(400) : .zero)`
    under the actions. Add `var inInspector = false`, set to true from `VideoInspector`.
  - Vision's `WatchPage` already uses `VideoDetails(video:inPlayer: true)` and needs nothing
    else.

- [ ] **Step 4: Build every Apple target**

  Run: `scripts/build-apple.sh` (or `xcodebuild` for the YtLite scheme on iOS Simulator,
  macOS and visionOS Simulator, as in `docs/apple.md`).
  Expected: BUILD SUCCEEDED on all three.

- [ ] **Step 5: Check it on the Mac** (scratch copy with the keyring service renamed; see the
  constraint)

  - Select "Me at the zoo" (search for it), and check that the inspector shows views, likes,
    ~dislikes, the bar, "Apr 23, 2005" and the description.
  - Click "00:05": it plays from 0:05.
  - Click a web link: it opens in the browser.
  - **Switch videos fast:** arrow through 10 videos quickly. Only the one you stop on shows
    details, and the core log shows no `next` request for the ones passed through.

- [ ] **Step 6: Commit** with the message "Apple: views, likes, dislikes and the description
  in the Mac inspector and Vision Pro".

---

### Task 5: Apple: Details sheet on iPhone and iPad

**Files:**
- Modify: `ios/YtLite/VideoViews.swift` (context menu), `ios/YtLite/DownloadsScreen.swift`
  (context menu), and the root that presents sheets (the same place as the existing sheets
  or alerts; `AppModel` gets `var detailsVideo: Video?`)

**Interfaces:**
- Consumes: `VideoDetails` and `VideoInfoView` (Task 4).
- Produces: `AppModel.detailsVideo: Video?`. Setting it shows the sheet.

- [ ] **Step 1: Add the menu items**

  Add `Button { model.detailsVideo = video } label: { Label("Details", systemImage: "info.circle") }`
  to both context menus, on iOS only (`#if os(iOS)`). The Mac has the inspector.

- [ ] **Step 2: Present the sheet**

  `.sheet(item: $model.detailsVideo) { NavigationStack { ScrollView { VideoDetails(video: $0).padding() } } .presentationDetents([.medium, .large]) }`
  goes on the iOS root, with a Done button in the toolbar. Starting playback from the sheet
  (Resume, Play, or a timestamp) sets `detailsVideo = nil` first, so the player isn't
  presented under the sheet.

- [ ] **Step 3: Build and run on the iPhone simulator** ("ytlite Shots iPhone")

  - Long-press a video, choose Details, and check the stats and the description.
  - Tap "Show more", then a timestamp: the sheet closes and the video plays from there.
  - Long-press another video, choose Details: the first video's details never flash.
  - Turn on airplane mode (Network Link Conditioner "100% Loss", or turn Wi-Fi off) and open
    Details: it says "Details need a connection".
  - Repeat the first check on "ytlite Shots iPad".

- [ ] **Step 4: Commit** with the message "iPhone and iPad: a Details sheet from the
  long-press menu".

---

### Task 6: Android: Details sheet and the player's ⓘ

**Files:**
- Create: `android/app/src/main/java/local/ytlite/ui/DetailsSheet.kt`
- Modify:
  - `core/AppModel.kt`: add `videoInfo` and a `startAt` parameter on `play`
  - `ui/VideoGrid.kt` and `ui/DownloadsScreen.kt`: add the "Details" menu item
  - `ui/VideoPlayer.kt`: add the ⓘ beside the ✕
  - `ui/App.kt`: hold the sheet state
  - `core/VideoText.kt`: move `compact(n: ULong)` here from `ui/ChannelScreens.kt`, as
    `internal`
  - `playback/PlayerConnection.kt`: add `seekTo`

**Interfaces:**
- Consumes: `core.videoInfo(id)` from Task 3.
- Produces:
  ```kotlin
  // AppModel
  suspend fun videoInfo(id: String): VideoInfo                     // io { core.videoInfo(id) }
  fun play(video: Video, audioOnly: Boolean? = null, fromStart: Boolean = false, startAt: Double? = null)
  fun seek(video: Video, secs: Double)   // player.seekTo when nowPlaying?.videoId == video.id, else play(video, audioOnly = false, startAt = secs)
  val detailsVideo: StateFlow<Video?>; fun showDetails(video: Video?)
  // PlayerConnection
  fun seekTo(secs: Double)
  // UI
  @Composable fun DetailsSheet(model: AppModel, video: Video, onDismiss: () -> Unit)
  ```

- [ ] **Step 1: Implement the `AppModel` and `PlayerConnection` changes**

  - When `startAt` is set, `play` passes `playable.copy(startSecs = startAt)` to
    `player.play`.
  - `seekTo` calls `controller.seekTo((secs * 1000).toLong())`.

- [ ] **Step 2: Build `DetailsSheet`**

  - A `ModalBottomSheet`. A `LaunchedEffect(video.id)` loads the info and ignores the result
    if `video.id` changed.
  - The header: title, channel, and the same action row as the long-press menu (Play or
    Resume, Listen, Download, Mark watched, Go to channel, Share).
  - The stats line and bar: dislikes get the `~` and a supporting caption "Estimated by
    Return YouTube Dislike" under the bar.
  - The date.
  - **Description:** one `Text(buildAnnotatedString { … })`. `Url` parts use
    `LinkAnnotation.Url(url)`. `Seek` parts use
    `LinkAnnotation.Clickable("seek") { model.seek(video, secs.toDouble()) }`.
    `maxLines = if (expanded) Int.MAX_VALUE else 6`, with a "Show more" / "Show less"
    `TextButton`.
  - The states follow the global copy. Offline is the `FfiException` text containing
    "offline" or "network", or `ConnectivityManager` with no active network.

- [ ] **Step 3: Wire it in**

  - Add `MenuItem("Details", Icons.Outlined.Info) { menu = false; model.showDetails(video) }`
    to both menus.
  - `App.kt` shows `DetailsSheet` while `detailsVideo` isn't null.
  - `VideoPlayer` gets an `onInfo: () -> Unit` parameter and an ⓘ `IconButton` in the same
    `AnimatedVisibility` as ✕. `App.kt` passes it with the video that's playing. The sheet
    then opens over the player without pausing it.
  - A `Seek` from a sheet opened over the player stays in the sheet. One opened from the list
    closes the sheet and plays.

- [ ] **Step 4: Build, install and check on the AVD** (`ytlite_shots`; set the battery to
  discharging first, as `scripts/bench/android.sh` does)

  Run: `scripts/build-android.sh`, then `adb install -r` the APK.

  Check by hand:
  - Long-press, Details: the stats and the description show.
  - A timestamp plays from that point.
  - Open a video, tap ⓘ: the sheet opens over the player and a timestamp seeks.
  - **Switch videos fast:** close the sheet and open Details on another video. There is no
    flash of the old one.

- [ ] **Step 5: Commit** with the message "Android: a Details sheet from the long-press menu
  and the player".

---

### Task 7: Linux: fill the watch page's strip and description

**Files:**
- Modify:
  - `crates/gtk/src/watch.rs`: add `load_info`, a `description` widget, `seek_to`, and call
    `load_info` from `new` and wherever `self.video` is replaced
  - `crates/gtk/src/widgets.rs`: `StatsStrip::set` hides a stat that's `None`, hides the
    whole strip when all three are `None`, and drops the "aren't available yet" tooltip. Give
    the dislikes stat the tooltip "Estimated by Return YouTube Dislike".
  - `crates/gtk/src/devtools.rs`: add a `details` step that waits for `load_info` (for
    scripted screenshots)

**Interfaces:**
- Consumes: `yt_lite_ffi::YtLite::video_info`, plus `VideoInfo`, `DescriptionPart` and
  `DescriptionLink` (Task 3).
- Produces:
  ```rust
  impl Watch {
      fn load_info(self: &Rc<Self>)                 // bg::spawn + bg::run(core.video_info(id)); ignore if self.video id changed
      fn set_info(&self, info: Option<&VideoInfo>, error: Option<&str>)
      pub fn seek_to(self: &Rc<Self>, secs: u32)    // media.seek if a stream is loaded, else pending_seek = secs and play(false, false)
  }
  fn description_markup(parts: &[DescriptionPart]) -> String   // pure; tested
  ```

- [ ] **Step 1: Write the failing test** `description_markup_escapes_and_links` in
  `watch.rs`

  ```rust
  let parts = vec![
      DescriptionPart { text: "a < b ".into(), link: None },
      DescriptionPart { text: "00:05".into(), link: Some(DescriptionLink::Seek { secs: 5 }) },
      DescriptionPart { text: " see ".into(), link: None },
      DescriptionPart { text: "site".into(), link: Some(DescriptionLink::Url { url: "https://x.y/?a=1&b=2".into() }) },
  ];
  assert_eq!(description_markup(&parts),
      r#"a &lt; b <a href="seek:5">00:05</a> see <a href="https://x.y/?a=1&amp;b=2">site</a>"#);
  ```

- [ ] **Step 2: Run it** with `cargo test -p yt-lite-gtk description_markup` in the Docker
  image `ytlite-gtk-linux:24.04`, with its target and cargo volumes, as in `docs/linux.md`.
  Expected: FAIL to compile.

- [ ] **Step 3: Implement**

  - `description_markup` uses `glib::markup_escape_text`.
  - The description is a selectable, wrapping `gtk::Label` with `use_markup`, placed after
    the stats strip. Its `connect_activate_link` handles `seek:N` with `seek_to(N)` and
    returns `Propagation::Stop`. Anything else returns `Proceed`, and GTK opens it.
  - Collapse with `lines(6)` + `ellipsize(End)` and a "Show more" / "Show less" link button.
  - Put the date in `meta` ("Published …"), using `date_text` when it's there.
  - A spinner shows while loading. Errors go in a label with a Retry button.

- [ ] **Step 4: Run the tests and a scripted check in Docker**

  Run `cargo test -p yt-lite-gtk`, then the app with
  `YT_LITE_GTK_SCRIPT="wait 5; search me at the zoo; open-first; details; shot watch-details"`.
  Expected: the tests pass, and the PNG shows the numbers, the bar and the description.

  Check by hand, or with a script: click "00:05" and it seeks. **Switch videos fast:** click
  through three Up next rows quickly, and the last one's details show.

- [ ] **Step 5: Commit** with the message "Linux: views, likes, dislikes and the description
  on the watch page".

---

### Task 8: Windows: the details pane and the watch page

**Files:**
- Modify:
  - `windows/YtLite.Core/ViewModels/VideoDetailsViewModel.cs`: load the info when `Video`
    changes
  - `windows/YtLite.Core/ViewModels/VideoStats.cs`: build it from `VideoInfo`
  - `windows/YtLite.Core/CoreService.cs`: add `VideoInfoAsync`
  - `windows/YtLite/Controls/VideoDetailsPane.xaml(.cs)` and
    `windows/YtLite/Views/WatchPage.xaml(.cs)`: replace the description `TextBlock` with a
    `RichTextBlock`
  - `windows/YtLite/Controls/StatsStrip.xaml(.cs)`: hide unknown stats, and add the dislike
    tooltip

**Interfaces:**
- Consumes: the C# `VideoInfo`, `DescriptionPart` and `DescriptionLink` (Task 3).
- Produces:
  ```csharp
  // CoreService
  public Task<VideoInfo> VideoInfoAsync(string id) => Run(c => c.VideoInfo(id));
  // VideoStats
  public static VideoStats From(VideoInfo i) => new(i.Views, i.Likes, i.Dislikes);
  // VideoDetailsViewModel
  [ObservableProperty] public partial VideoStats Stats { get; set; }           // was a computed Unknown
  [ObservableProperty] public partial IReadOnlyList<DescriptionPart> DescriptionParts { get; set; }
  [ObservableProperty] public partial string? DateText { get; set; }
  [ObservableProperty] public partial DetailsState InfoState { get; set; }   // enum DetailsState { Loading, Loaded, Failed, Offline }
  public bool DebounceSelection { get; init; }                               // true for the grid pane, false on the Watch page
  public IRelayCommand RetryInfoCommand { get; }
  public event Action<double>? SeekRequested;                                // the Watch page seeks its player; the pane plays from there
  ```

- [ ] **Step 1: Implement the view model**

  - `partial void OnVideoChanged(Video? value)` cancels the previous load (a
    `CancellationTokenSource`). It waits 400 ms when `DebounceSelection`, calls
    `VideoInfoAsync`, and drops the result unless `Video?.Id` still matches.
  - Remove `HasDescription`'s dependence on `Description`. Drive it from
    `DescriptionParts.Count > 0`.

- [ ] **Step 2: Implement the XAML**

  - A small helper in each code-behind (or a shared static `DescriptionBlocks.Fill(RichTextBlock, parts, Action<uint> onSeek)`
    in `windows/YtLite/Controls/`) fills one `Paragraph`. Each `Url` part is a `Hyperlink`
    with a `NavigateUri`. Each `Seek` part is a `Hyperlink` whose Click raises
    `onSeek(secs)`. Plain parts are `Run`s.
  - Collapse with `MaxLines="6"` and a "Show more" / "Show less" toggle.
  - The Watch page's `SeekRequested` handler sets the player's position, next to the
    existing `SeekBy` calls.

- [ ] **Step 3: Check it from macOS**

  Run: `windows/smoke-test.sh --network && windows/check-winui.sh`
  Expected: every check passes, the C# type-checks against the Windows App SDK, and the XAML
  check is clean. It hasn't run on Windows, so say so.

- [ ] **Step 4: Commit** with the message "Windows: fill the stats strip and description".

---

### Task 9: Docs and the stale comments

**Files:**
- Modify:
  - `README.md`: "What the core does", a "How it works" subsection called "Video details",
    and the Performance paragraph ("no comments" still holds)
  - `docs/apple.md:160`, `docs/linux.md:169`, `docs/windows.md:23-30`, `docs/android.md`
    (the long-press menu and the player's ⓘ)
  - The comments that say the core doesn't fetch these:
    - `ios/YtLite/VideoDetails.swift:3-5`
    - `crates/gtk/src/watch.rs:58-60`
    - `crates/gtk/src/widgets.rs:229-230`
    - `windows/YtLite.Core/ViewModels/VideoStats.cs:3-8`
    - `VideoDetailsViewModel.cs`, where the `Stats` and `Description` doc comments are

- [ ] **Step 1: Write the README "Video details" subsection**

  - **Source:** the `next` request, plus Return YouTube Dislike with a 1.5 s cap, cached 10
    minutes in memory.
  - **Exactly which video IDs go to Return YouTube Dislike:**
    - every video played on Linux, Windows and Vision Pro
    - every video that stays selected for 0.4 s in the Mac or Windows details pane
    - every Details sheet opened on iPhone, iPad and Android

    Nothing else is sent: no account, no history.
  - **The example:** `cargo run -p yt-lite-core --example details -- <id>`.

- [ ] **Step 2: Check what's left**

  Run: `grep -rniE "doesn't fetch|doesn't provide|until the core|slots for when" crates ios android windows docs README.md`
  Expected: no hits about views, likes, dislikes or descriptions.

- [ ] **Step 3: Commit** with the message "Docs: video details on every app".

---

### Task 10: Whole-branch check

- [ ] **Step 1:** Run
  `cargo test --workspace && cargo clippy --workspace -- -D warnings && cargo fmt --check`.
  Expected: all green.
- [ ] **Step 2:** Rebuild every app from the branch tip (Apple, Android, GTK in Docker, and
  the Windows checks). Expected: all build.
- [ ] **Step 3:** Take one screenshot per app of the details showing "Me at the zoo": iPhone
  sheet, iPad sheet, Mac inspector, Android sheet, Linux watch page. Save them to the
  scratchpad, not `docs/screenshots`, unless Sam asks.
- [ ] **Step 4:** Run a fresh whole-branch review (superpowers:requesting-code-review) against
  the spec, then fix what it confirms.
