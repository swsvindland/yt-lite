# Apple apps (SwiftUI on `yt-lite-core`): iPhone, iPad, Mac, Vision Pro, Apple Watch

One SwiftUI app (`ios/YtLite`, target `YtLite`) builds natively for iPhone, iPad, the Mac (not
Catalyst) and Apple Vision Pro, on the Rust core through UniFFI. A small Apple Watch app
(`ios/YtLiteWatch`, target `YtLiteWatch`) is a remote for the phone and has no Rust core.
Screenshots of every screen are in [screenshots.md](screenshots.md) (simulators and this Mac,
2026-11-14, not signed in).

| Platform | Layout | Status |
|---|---|---|
| iPhone | tabs (unchanged), CarPlay | shipped on TestFlight; still builds and runs in the simulator |
| iPad | sidebar (`NavigationSplitView`) at regular width, tabs in Slide Over | builds; sidebar and Explore grid checked in the iPad Pro 13" simulator (iOS 27.2) |
| Mac | sidebar + grid + details inspector, player window | builds (arm64 + x86_64); run on macOS 27: layout, selection, inspector, player window playing a video |
| Apple Vision Pro | sidebar, watch window with the system player | builds; run in the visionOS 27.2 simulator: sidebar, Explore, watch window playing a video with Up next |
| Apple Watch | Now Playing remote + recent/downloaded videos | builds; run on a watchOS 27.2 simulator paired with an iPhone 17 simulator: Now Playing shows and follows audio playing on the phone |

History: iPhone app built and running in the simulator 2026-10-08; audio only on HLS 2026-10-09;
downloads checked in the iOS 27 simulator 2026-10-25 (downloading, playing a download as video
and as audio, smart downloads from "Update now", turning them off; the overnight background task
can't run in the Simulator, see [Downloads](#downloads)). CarPlay builds and is wired up but hasn't
been tried on a CarPlay screen. Mac, iPad, Vision Pro and Watch: 2026-11-13.
[iCloud sync](#icloud-sync) (iPhone, iPad, Mac, Vision Pro): built 2026-11-13 and run in the
Simulator without an iCloud account; not yet run against iCloud.

## Build and run

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin x86_64-apple-darwin \
  aarch64-apple-visionos aarch64-apple-visionos-sim
scripts/build-apple.sh        # Rust core -> ios/Generated/YtLiteCore.xcframework + Swift bindings
open ios/YtLite.xcodeproj
```

`scripts/build-apple.sh` (`scripts/build-ios.sh` is the same script under its old name) builds the
core for every platform and packs one xcframework: `ios-arm64`, `ios-arm64-simulator`,
`macos-arm64_x86_64` (one universal library) and `xros-arm64` / `xros-arm64-simulator`.
`YT_LITE_APPLE_PLATFORMS="ios macos"` builds fewer; a platform whose slice is missing then fails
to link. The visionOS targets are tier 2 with prebuilt std as of Rust 1.99: stable works, no
nightly or `-Z build-std`. Re-run it after changing Rust code.

It also copies the Google OAuth client from your `config.toml` into the gitignored
`ios/YtLite/Secrets.swift`, so every Apple app uses the same "Desktop app" client. Sign-in shows
Google's page in an `ASWebAuthenticationSession` (an in-app browser sheet on iPhone, iPad and
Vision Pro, a browser window on the Mac) that redirects to a loopback port the Rust core listens
on, so there's nothing new to set up in Google Cloud.

In Xcode, pick the destination: an iPhone, iPad or simulator; **My Mac**; or an Apple Vision Pro
(simulator). iPhone builds embed the Watch app (`Embed Watch Content`, iOS only); run the
`YtLiteWatch` scheme on a watch simulator paired with the iPhone simulator to try it.

### Signing

1. Put your Apple Developer Team ID in `ios/Local.xcconfig` (gitignored, so it stays out of the
   repo): `DEVELOPMENT_TEAM = ABCDE12345`. Find it in Xcode → Settings → Accounts. Choosing the
   team in Xcode's Signing tab works too, but writes it into the committed project file. Both
   targets read it.
2. The bundle id is `YTLITE_BUNDLE_ID` (project setting, default `local.ytlite.ios`; the watch app
   is `$(YTLITE_BUNDLE_ID).watchkitapp`). If Xcode says it's taken, set
   `YTLITE_BUNDLE_ID = com.example.ytlite` in `Local.xcconfig`. The Mac and Vision Pro apps share
   the iPhone app's bundle id (one App Store record, universal purchase).
3. **iPhone:** plug it in, select it, **Run** (⌘R). On the phone: enable **Settings → Privacy &
   Security → Developer Mode** (it restarts), then trust your certificate under **Settings →
   General → VPN & Device Management**. With a free Apple ID the install expires after **7
   days**; press Run again to renew.
4. **Mac:** select **My Mac** and Run. Without a team it signs to run locally. The Mac app is
   sandboxed (App Sandbox with outgoing and incoming network connections, from the
   `ENABLE_*` build settings; incoming is for the sign-in loopback port), with the hardened
   runtime, so it's ready for TestFlight and the Mac App Store.
5. Build numbers (`CURRENT_PROJECT_VERSION`) and `MARKETING_VERSION` are project-level settings
   shared by both targets: App Store Connect requires the embedded watch app's to match the
   phone app's. Bump them in the project's build settings, not a target's.
6. iCloud sync is off in builds until you set `YTLITE_ICLOUD = YES` in `Local.xcconfig`, which
   needs a paid team and an iCloud container: see [iCloud sync](#icloud-sync).

## iPhone

<p>
  <img src="screenshots/iphone/subscriptions.png" width="200" alt="Subscriptions with a resume bar on the first video">
  <img src="screenshots/iphone/explore.png" width="200" alt="Explore with topic chips">
  <img src="screenshots/iphone/watch.png" width="200" alt="The system player playing a video">
  <img src="screenshots/iphone/downloads.png" width="200" alt="Downloads and storage">
</p>

- Tabs: **Subscriptions** (kept in yt-lite; sign in to bring over YouTube's), **For you**,
  **Explore** (topic chips), **Search** (videos or channels), **You**: your **History**
  (everything played or marked watched, most recent first, with progress; remove videos or clear
  it) and, behind the gear, **Settings** (account, max quality, hide watched, hide mass-produced
  channels).
- Pull to refresh; ⋯ on a video (or a long-press) to listen, download, mark it watched/unwatched,
  start it over, go to its channel, share it, or (in History) remove it.
- Search keeps your last 10 searches, on this device only. Explore keeps each topic's videos for
  15 minutes, so going back to one is instant.
- **Details** (long-press → *Details*, also on Downloads): a sheet with the video's actions,
  views, likes, estimated dislikes with the liked share, YouTube's date and the description.
  Its links open in the browser; a timestamp plays the video from there. The system player has
  no place for an extra button, so the sheet isn't reachable from the player.
- **Channel pages** (`ChannelScreens.swift`): picture, handle, subscribers, videos, when it
  joined, Subscribe, and its videos newest first, more as you scroll. Open one from Search →
  Channels, from a video's long-press menu, or from Subscriptions → the people button (your
  channels; swipe to unsubscribe). `ChannelNavigation` gives every tab a stack they push onto.
- **Progress:** videos resume where you stopped them, and count as watched only once they've
  played to the end (within the last 5%, 10 s to 1 min). A red bar on the thumbnail shows how far
  you got. `PlaybackProgress.swift` saves the position on pause, stop and backgrounding, and every
  30 s; the rules live in `yt-lite-core` (`progress.rs`), shared with the other apps.
- Playback: `AVPlayerViewController` presented modally with the resolver's HLS stream. You get
  native controls, Picture in Picture and AirPlay, capped with `preferredMaximumResolution`.
  Playback starts as the player slides up, and the system player is loaded shortly after launch
  (`PlayerPresenter.warmUp`), which the first video would otherwise wait for.
- **Keep playing in background** (Settings, on by default): when you lock the phone or switch
  apps, video keeps playing as audio. It uses `audiovisualBackgroundPlaybackPolicy` and detaches
  the player from its view in the background, and drops the stream to its smallest variant
  (`preferredPeakBitRate`) until you come back, so it isn't downloading 1080p nobody sees. Lock
  Screen / Control Center show title, channel and artwork, with play/pause, ±15 s and scrubbing
  (`NowPlaying.swift`, updated on play/pause, seeks and stalls rather than on a timer).
- **Staying on** (`PlaybackSession.swift`, for video and audio only): starts playback again when
  something other than you stopped it.
  - *Locking the phone or covering the app:* if the system pauses the player on the way to the
    background, the sound starts again there (three tries at most). Pausing it yourself, or
    unplugging headphones, keeps it paused.
  - *Calls, Siri, other apps' audio:* playback resumes when iOS says it should
    (`didBecomeInactive` / `resumptionRecommendation` on iOS 27, interruption notifications before).
  - *A refused stream:* stream URLs expire after about 6 hours and are bound to the network they
    were given to, and AVPlayer gives up for good on the first 403. The app gets a new URL and
    carries on from the same position. If YouTube refuses that too (`LOGIN_REQUIRED` on a blocked
    network), it shows the error, and pressing play tries again.
  - What happened is in the system log, kept by the phone: `sudo log collect --device --last 1h`,
    then `log show <archive> --predicate 'subsystem == "yt-lite"'`.
- **Audio only** (Settings default, or long-press a video → *Listen*): plays the HLS master's
  audio-only rendition (AAC, about 130 kbps instead of several Mbps), with no video decoding. It
  plays in a mini player above the tab bar (iOS 26.1's tab bar accessory where there is one) with
  the same lock-screen controls; tap it for the full player, with a scrubber and *Watch the
  video* (`AudioPlayerViews.swift`). It doesn't use the
  single AAC file from `adaptiveFormats`. googlevideo throttles requests for more than about
  10 MB to ~32 KB/s, and AVPlayer fetches a progressive file in one request, so anything longer
  than ~10 minutes never started (verified 2026-10-09). HLS segments are a few seconds each. If a
  master has no audio rendition, the master itself is played as audio, never as video.
- **CarPlay** (`CarPlay.swift`): tabs for Subscriptions, For you, Explore (topic → videos) and
  History (pick up where you left off).
  Choosing a video plays it audio only and opens the system Now Playing screen (the same
  `NowPlaying` metadata and ±15 s controls). See [CarPlay](#carplay) for the entitlement.
- Thumbnails load straight from `i.ytimg.com` through `ThumbnailCache` (`VideoViews.swift`): 640
  pixels wide on cards (about 30 KB), 320 in small rows and for old videos that have nothing
  larger. At most 48 MB of decoded images in memory (about 40), emptied when the app goes to the
  background, over a 100 MB disk cache. Cards that scroll away let go of theirs.
- The core keeps its connections to YouTube open for a minute, so a tap after some scrolling skips
  the handshake; the app tells it when the network changes (`AppModel.watchNetwork`).
- **Battery:** nothing ticks in the background. The mini player's clock stops, the lists reload
  only while they're on screen (once on return if anything changed, rather than on every pause
  and progress save), and the lock screen extrapolates the time itself.
- **Downloads**: long-press a video → *Download* or *Download audio only*; a badge marks
  downloaded videos, and You → Downloads lists them with progress and the space they use. See
  [Downloads](#downloads).
- Data lives in the app container (`Application Support/yt-lite`), and the refresh token in the
  iOS Keychain, for this device only: it isn't in backups and doesn't move to a new phone. It can
  be read once the phone has been unlocked after a restart.

## iPad

<p>
  <img src="screenshots/ipad/subscriptions.png" width="420" alt="iPad: sidebar and three-column Subscriptions grid">
  <img src="screenshots/ipad/channel.png" width="420" alt="iPad: a channel page in the detail column">
</p>

At regular width (full screen or half of Split View) the iPad gets `SplitRootView`
(`SplitRoot.swift`): a sidebar with Subscriptions, For you, Explore, Search, then History,
Downloads and Channels (the phone's You tab and Channels button), and Settings. The phone's
screens fill the detail column unchanged, each with its own navigation stack for channel pages;
the mini player sits at the bottom of it. Slide Over and narrow Split View keep the phone's tabs
(the layout follows the horizontal size class, so it switches live). Video still plays full
screen in `AVPlayerViewController`, with Picture in Picture.

## Mac

<p>
  <img src="screenshots/mac/subscriptions.png" width="420" alt="Mac: sidebar, grid and the inspector for the selected video">
  <img src="screenshots/mac/player.png" width="420" alt="Mac: the player window">
</p>

A native SwiftUI Mac app from the same target and sources (`#if os(macOS)` where AppKit
differs), laid out like the design canvas's Desktop window:

- **Sidebar + grid + details.** The same sidebar as the iPad; the grid packs cards from 230 pt.
  Click a video to select it (a ring around its thumbnail) and see it in the **inspector** on the
  right (`VideoDetails.swift`): thumbnail with progress, title, channel and age, *Resume at 12:58*
  or *Play* (Return), *Start over*, and *Listen*, *Download*, *Mark as watched*, *Open channel*,
  *Copy link*, Share. Double-click plays. The toolbar button (or View → Show Inspector) hides it.
  Below the actions: views, likes, estimated dislikes, YouTube's date and the description
  (`VideoInfoView`), loaded once the selection has stayed on a video for 0.4 s.
- **Player window** (`PlayerWindow.swift`): `AVPlayerView` (floating controls, full screen,
  Picture in Picture, AirPlay) in one reusable window titled with the video. Closing it stops
  playback. Audio only plays in the mini player under the grid, with no window.
- **Now Playing**: the same `NowPlaying` (Control Center, media keys, AirPods), plus
  `MPNowPlayingInfoCenter.playbackState`, which the Mac needs.
- Refresh with ⌘R or the toolbar button (no pull to refresh on the Mac); Settings is in the
  sidebar and under yt-lite → Settings (⌘,). Right-click a video for the phone's long-press menu.
- **Downloads** run in the app (a Mac app isn't suspended; a process activity keeps App Nap
  off). Smart downloads run every few hours from `NSBackgroundActivityScheduler`, while the Mac
  is on AC power and on Wi-Fi or Ethernet (not a hotspot or Low Data Mode).
- **Data**: the app is sandboxed, so its data lives in
  `~/Library/Containers/local.ytlite.ios/Data/Library/Application Support/yt-lite`, not the GPUI
  desktop app's `~/Library/Application Support/yt-lite`. To bring that over (subscriptions,
  history, downloads), quit both and copy the folder into the container.
- **Sign-in**: the refresh token is in the login keychain (keyring's macOS Keychain store), under
  the same name the GPUI desktop app used. So on first launch macOS asks whether yt-lite may use
  the existing "yt-lite" keychain item: *Always Allow* (with your login password) reuses the
  desktop app's sign-in. With an ad-hoc signature (no `DEVELOPMENT_TEAM`) macOS sees each build
  as a new app and asks again; with your team it asks once.

## Apple Vision Pro

<p>
  <img src="screenshots/vision/subscriptions.png" width="420" alt="Vision Pro: the main window with Subscriptions">
  <img src="screenshots/vision/watch.png" width="330" alt="Vision Pro: the watch window with the player, actions and Up next">
</p>

A native visionOS app (not "Designed for iPad"): the core builds for `aarch64-apple-visionos`.
The main window is the sidebar layout. Playing a video opens the **watch window** (the design's
Watch page): the system player (`AVPlayerViewController`, which docks into the environment from
its own controls) on top, then the title, channel, age and length, the actions (*Listen*,
*Download*, *Mark as watched*, *Open channel*, *Copy link*, Share), the video's views, likes,
estimated dislikes and description (a timestamp seeks the player), and **Up next**: the next
unwatched videos from the list you started it from. Picking one plays it in the same window;
closing the window stops playback. Audio only and downloads work as on the iPhone (background
audio, `BGProcessingTask`); there's no continued-processing task on visionOS, so downloads you
ask for finish while the app is open or in that background task. The icon is a two-layer
`VisionAppIcon.solidimagestack`.

The sign-in token goes in the data-protection keychain, as on iOS: `crates/core/src/auth.rs` and
`crates/core/Cargo.toml` select that store for `target_os = "visionos"` too. (keyring's all-in-one
API, which the desktop builds use, would pick Linux's D-Bus Secret Service on visionOS: it
compiles, but can't store anything.)

## Apple Watch

<p>
  <img src="screenshots/watch/now-playing.png" width="180" alt="Apple Watch: Now Playing, following audio on the paired iPhone">
  <img src="screenshots/watch/videos.png" width="180" alt="Apple Watch: videos from the phone">
</p>

`ios/YtLiteWatch` (watchOS 10+) controls the phone over WatchConnectivity; the messages are in
`ios/Shared/WatchLink.swift`, compiled into both apps, and the phone's side is `WatchBridge.swift`.

- **Now Playing** (first page): thumbnail, title, channel, a running clock and progress, and
  -15 s, play/pause, +30 s. It controls whatever plays on the phone (video or audio only) through
  `NowPlaying`, like the Lock Screen. The phone sends its state as the application context (the
  watch sees the latest one whenever it opens) and, while the watch app is open, as a message too;
  the watch runs the clock on by itself.
- **Videos** (scroll down): your downloads and recent history, from the phone. Tap one to play it
  on the phone (video if the phone app is on screen and Audio only is off, otherwise audio only:
  the phone can't present a player from the background); swipe for *Listen*. The last list is
  kept for when the phone is out of reach.
- Starting a video from the watch while the phone app is in the background works when yt-lite
  was the last thing playing (iOS lets the Now Playing app start audio); otherwise open it on the
  phone first.
- No audio on the watch itself: it would need its own resolver (the Rust core) and downloads, for
  little gain over the phone in your pocket.

## Downloads

The Rust core downloads and remuxes (see the README's *Downloads*); `Downloads.swift` decides
when it runs.

- **Downloads you ask for** start right away. On iOS 26 and later they run as a
  `BGContinuedProcessingTask`, which keeps going after you leave the app and shows its progress in
  the system UI. On earlier versions they run in the app with the usual few seconds of background
  time; the rest continues when you come back, or in the background task below.
- **Smart downloads** (Settings → Downloads; on by default, 5 GB, 720p): a `BGProcessingTask`
  with `requiresExternalPower` and `requiresNetworkConnectivity`, so iOS runs it while the phone
  charges, usually overnight. It only fetches on Wi-Fi (`NWPathMonitor`: not expensive, not
  constrained, so no cellular, hotspot or Low Data Mode) and stops when Wi-Fi or the charger goes
  away. *Update smart downloads now* (in Settings, or the button on Downloads) runs them at once on Wi-Fi without the charger.
- The downloads folder (`Application Support/yt-lite/data/downloads`) is excluded from iCloud
  backups. Downloaded videos play from their file (no connection needed); listening to one turns
  its video track off, and so does playing one on with the screen off.
- Info.plist: the `processing` background mode, and `BGTaskSchedulerPermittedIdentifiers` for
  `<bundle id>.downloads` and `<bundle id>.download.*` (continued-processing tasks get their own
  identifier each time).

The Simulator refuses `BGProcessingTask` requests. On a device, with the debugger attached and the
app in the background, start the overnight task with:

```
e -l objc -- (void)[[BGTaskScheduler sharedScheduler] _simulateLaunchForTaskWithIdentifier:@"local.ytlite.ios.downloads"]
```

## iCloud sync

Your subscriptions and History (what you played and watched, and where you stopped each video)
stay the same on every iPhone, iPad, Mac and Vision Pro signed in to your iCloud account.
Downloads and settings stay on each device. The Watch has no core and isn't part of it (it asks
the phone).

- **Who does what:** the Rust core keeps one record per channel and per video and merges them
  last-write-wins (`crates/core/src/db/sync.rs`, API in `crates/ffi/src/sync.rs`).
  `ios/YtLite/CloudSync.swift` moves them through CloudKit and never reads them.
- **CloudKit:** the private database, zone `YtLite`, a `CKSyncEngine`. Each record is a
  `SyncRecord` CKRecord named by its id (`sub/<channel id>`, `video/<video id>`) with the fields
  `modified` (Int64) and `payload` (String). Nothing is ever deleted: unsubscribing or clearing
  History is a state inside the record.
- **Sending:** the core's `SyncListener` (coalesced, 2 s) → `syncPending(limit: 500)` →
  `.saveRecord` pending changes. Each batch is built from `syncRecord(id:)` plus iCloud's system
  fields for that record (kept in `records.plist`), and saved records are passed to
  `syncMarkSent` as iCloud returned them, which is exactly what was sent. The next 500 go out once
  those are marked.
- **Errors:** `serverRecordChanged` → `syncApply` the server's copy; if this device's record wins,
  the core marks it pending again and it goes out next with the server's system fields.
  `zoneNotFound`, `userDeletedZone` or the zone deleted in a fetch → save the zone again,
  `syncReset()`, send everything. `unknownItem` → send it as a new record. Network, rate-limit
  and account errors: the engine retries them. Anything else is shown in Settings and not
  retried until the next launch.
- **Receiving:** every fetched record goes to `syncApply` (deletions are ignored). If anything
  changed, the lists reload; new subscriptions also refresh Subscriptions, once per burst.
- **First sync** on a device, or after signing in to or switching iCloud accounts: `syncReset()`
  (everything here becomes pending, History from before sync included), then fetch, then send.
  Each fetched record that matches or beats the one here stops being pending as it's applied, so
  only what iCloud lacks or has older goes up. The reset runs before any fetch, including one the
  engine starts on its own, and only once per first sync (`iCloudResetDone`). Nothing is sent
  until the fetch is done, so older records here can't overwrite newer ones in iCloud. Signing out of iCloud keeps everything here and forgets the old account's sync
  state.
- **When:** at launch, when the app comes forward (at most once a minute), on **Sync now**, on
  iCloud's pushes while the app runs, and whenever the engine schedules itself.
- **State:** `Application Support/yt-lite/icloud/` (`engine-state.json`: the engine's
  `State.Serialization`; `records.plist`: system fields), plus `iCloudSync`, `iCloudNeedsReset`,
  `iCloudResetDone` and `iCloudLastSynced` in UserDefaults. Deleting the folder is safe: the next sync fetches again
  and conflicts settle themselves.
- **Settings → iCloud:** on/off (on by default in builds that have it), the iCloud account's
  status, when it last reached iCloud, **Sync now**, and the last problem. Builds without iCloud
  show the switch off and disabled.

### Turning it on

CloudKit needs a paid Apple Developer team; a free Apple ID can't use it. Builds leave iCloud
out unless you ask for it, so builds without a team still work, with sync shown as unavailable.

1. **Make the container** (once per team): at developer.apple.com → Certificates, Identifiers &
   Profiles → Identifiers → iCloud Containers, add `iCloud.local.ytlite.ios` (or
   `iCloud.<your YTLITE_BUNDLE_ID>`). Then edit the app's App ID: turn on **iCloud** (CloudKit)
   with that container, and **Push Notifications**. Xcode's Signing & Capabilities → + iCloud
   can create the container too, but it also edits the committed project file.
2. In `ios/Local.xcconfig`, add `YTLITE_ICLOUD = YES`. If the container has another name, also add
   `YTLITE_ICLOUD_CONTAINER = iCloud.…`.
3. Build with automatic signing (Xcode, or `xcodebuild -allowProvisioningUpdates`) so the
   profiles pick up iCloud and push.
4. **Before a TestFlight or App Store build:** those use CloudKit's *production* environment.
   Run a development build once so CloudKit creates the `SyncRecord` type, then in the CloudKit
   Console (icloud.developer.apple.com) deploy the schema to production. Until then, production
   builds can't save.

`YTLITE_ICLOUD = YES` picks the entitlements files with iCloud (`iCloud.entitlements`,
`CarPlay-iCloud.entitlements`, or `iCloud-macOS.entitlements` on the Mac), defines the Swift
condition `ICLOUD_SYNC`, and adds the `remote-notification` background mode to `Info.plist` and
`Info-visionOS.plist` (preprocessed: `#ifdef YTLITE_ICLOUD_YES`) for iCloud's pushes. Builds
without it don't call CloudKit at all, which would crash without the entitlement.

**Testing:** sign two simulators (or devices) in to the same iCloud account in their Settings
apps, run a development build on each, then subscribe, watch and stop partway on one. The other
picks it up on the next push, or at once with **Sync now** or by coming back to the app. The
container's records show in the CloudKit Console's development environment.

## Layout

```
crates/ffi/                 UniFFI wrapper (YtLite object: refresh / videos / search / explore /
                            play / sign-in); builds staticlib (Apple) + cdylib (bindgen, Android)
scripts/build-apple.sh      cargo (iOS, iOS sim, macOS arm64+x86_64, visionOS, visionOS sim)
                            -> xcframework, uniffi-bindgen -> Swift, Secrets.swift
                            (scripts/build-ios.sh: the same, old name)
ios/YtLite.xcodeproj        targets YtLite (iPhone, iPad, Mac, Vision Pro) and YtLiteWatch;
                            YtLite/, YtLiteWatch/ and Shared/ are synchronized folders (new files
                            are picked up)
ios/YtLite/*.swift          SwiftUI app. Platform.swift: UIKit/AppKit shims. SplitRoot.swift:
                            sidebar layout. VideoDetails.swift: Mac inspector / watch-page details.
                            PlayerView.swift: iPhone/iPad player. PlayerWindow.swift: Mac player
                            window, Vision Pro watch window. WatchBridge.swift: the watch's phone side
ios/YtLiteWatch/*.swift     Apple Watch app (no Rust core)
ios/Shared/WatchLink.swift  phone <-> watch messages, in both targets
ios/Info.plist              iPhone/iPad: background audio, scene manifest with the CarPlay scene
ios/Info-visionOS.plist     Vision Pro: background audio and processing, multiple windows
ios/Info-watchOS.plist      WKApplication (the companion bundle id is a build setting)
                            (the Mac's Info.plist is generated from build settings only)
ios/Config.xcconfig         YtLite target: icons, entitlements per platform, simulator archs
ios/Watch.xcconfig          YtLiteWatch target
ios/CarPlay.entitlements    com.apple.developer.carplay-audio (see Config.xcconfig)
```

Platform differences are `#if os(...)` in the shared sources, not separate copies: iOS-only
pieces (CarPlay, `AVPlayerViewController` presented full screen, `BGContinuedProcessingTask`,
WatchConnectivity) are `#if os(iOS)`; AppKit stand-ins are `#if os(macOS)`. The simulators get
arm64 only (`EXCLUDED_ARCHS`), matching the core's simulator slices.

**Screenshots** (Debug builds only): `-ScreenshotSection explore` opens a sidebar section at
launch, and `-ScreenshotPlayFirst YES` plays the first Explore video (add `-audioOnly YES` to
listen), e.g. `xcrun simctl launch <device> local.ytlite.ios -ScreenshotPlayFirst YES`.

## CarPlay

CarPlay only lists apps that have the `com.apple.developer.carplay-audio` entitlement, and
TestFlight builds are no exception: a build without it never shows up on the car's screen
(only yt-lite's audio on Now Playing does).

- **Simulator:** always included. Run the app, then attach a CarPlay display to the simulator
  (Simulator.app: I/O → External Displays → CarPlay).
- **Your iPhone (Xcode or TestFlight):** Apple grants the entitlement only on request, to a paid
  developer team.
  1. Request it at <https://developer.apple.com/contact/carplay/> (sign in as the team's Account
     Holder or an Admin; category **Audio**) and accept the CarPlay Entitlement Addendum.
     Approval takes days to a few weeks.
  2. Once approved, it shows up as a managed capability: Certificates, Identifiers & Profiles →
     Identifiers → `local.ytlite.ios` (or your bundle id) → **Additional Capabilities** → enable
     **CarPlay Audio** and save.
  3. Put `YTLITE_CARPLAY = YES` in `ios/Local.xcconfig`, so the build includes
     `CarPlay.entitlements`. Until then device builds leave it out so signing keeps working.
  4. Archive again. Automatic signing (Xcode 15+) picks the capability up. If Xcode says the
     profile lacks `com.apple.developer.carplay-audio`, create the App Store profile by hand in
     the portal (it offers the entitlement under Additional Entitlements), download it, and
     select it with automatic signing off.
  5. Check before uploading: `codesign -d --entitlements :- <archive>/Products/Applications/YtLite.app`
     must list `com.apple.developer.carplay-audio`.

Until the phone has been unlocked once after a restart, the Keychain can't be read, so
Subscriptions refreshes from the cached channel list (RSS needs no sign-in) and the subscription
list itself updates once it has been. (A sign-in saved by build 7 or earlier can't be read whenever
the phone is locked; signing out and in again saves it the new way.)

## Design notes

## Why it fits

- ✅ `yt-lite-core` has no UI dependencies and **builds for `aarch64-apple-ios`**, including
  bundled SQLite, rustls, and the Keychain (`keyring` with the data-protection keychain store).
- ✅ The native resolver returns an **HLS master playlist** (`Resolved::hls`). AVPlayer can't
  combine separate DASH audio/video, but it plays HLS natively, with Picture in Picture,
  AirPlay and background audio. Verified 2026-10-07: 15 variants up to 1080p with audio muxed
  in; segments are bounded requests, so the open-ended-request throttling doesn't apply.
- ✅ Auth is split into `begin_sign_in(redirect_uri)` / `complete_sign_in(request, code)`, so iOS
  can do the browser step with `ASWebAuthenticationSession`. The core omits `client_secret` when
  it's empty, as iOS OAuth clients require.
- The Shorts filter, feed pipeline, SQLite cache and watched state are shared unchanged.

There is no mpv or yt-dlp on iOS, so the native resolver is the only way to get a stream. If
YouTube breaks the `visionos` client, the iPhone app breaks until the constants are updated.


- **FFI:** [UniFFI](https://mozilla.github.io/uniffi-rs/) generates Swift bindings from
  `#[uniffi::export]` annotations. Calls are blocking; Swift wraps them in
  `Task.detached { }` (or UniFFI async with a small executor). No tokio is needed.
- **Paths:** `Paths::in_dir(<Application Support>)` puts the config, DB and cache in the app
  container. The OAuth client id is entered on a settings screen and stored with
  `@AppStorage`.
- **UI:** `NavigationStack` + `List`/`LazyVGrid` (already virtualized), thumbnails via a small
  `AsyncImage`-like view that gets bytes from `thumbnail(id)` (the shared disk cache), pull to
  refresh, swipe to mark watched.
- **Playback:** `AVPlayerViewController` with `Resolved.hls`. Cap quality with
  `preferredMaximumResolution`. Enable the audio background mode for PiP and lock-screen audio.
- **Refresh:** on foreground plus pull to refresh; `BGAppRefreshTask` is optional.

## Google OAuth on iOS

1. In the same Google Cloud project: **Credentials → Create OAuth client ID → iOS**, with the
   app's bundle id. There is no client secret.
2. Redirect URI: the reversed client id scheme,
   `com.googleusercontent.apps.<CLIENT_ID_PREFIX>:/oauth2redirect`. Register that URL scheme in
   Info.plist.
3. Call `begin_sign_in(redirect)`, open `ASWebAuthenticationSession(url:callbackURLScheme:)`,
   read `code` and `state` from the callback URL (check `state`), then call
   `complete_sign_in(request, code)`. The refresh token lands in the iOS Keychain through the
   same core code.

## Installing on your own iPhone

- Xcode → Signing & Capabilities → Team: your Apple ID ("Personal Team"). Enable Developer Mode
  on the phone (Settings → Privacy & Security).
- With a **free** Apple ID the provisioning profile expires after **7 days**; re-run from Xcode
  to renew it. A paid developer account ($99/yr) makes it 1 year.

## Rough effort

1. `crates/ffi` + build script + XCFramework: half a day, mostly build plumbing.
2. SwiftUI feed + thumbnails + watched: a day.
3. AVPlayer + PiP/background audio: half a day.
4. OAuth via ASWebAuthenticationSession: half a day.

## Open questions

- iCloud sync hasn't run against iCloud yet: it needs the container from
  [Turning it on](#turning-it-on), then two devices on one account.
- Whether the `visionos` client keeps working is outside our control; there is no
  fallback.
