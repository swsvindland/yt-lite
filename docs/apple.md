# Apple apps (SwiftUI on `yt-lite-core`): iPhone, iPad, Mac, Vision Pro, Apple Watch

One SwiftUI app (`ios/YtLite`, target `YtLite`) builds natively for iPhone, iPad, the Mac (not
Catalyst) and Apple Vision Pro, on the Rust core through UniFFI. A small Apple Watch app
(`ios/YtLiteWatch`, target `YtLiteWatch`) is a remote for the phone and has no Rust core.

| Platform | Layout | Status |
|---|---|---|
| iPhone | tabs (unchanged), CarPlay | shipped on TestFlight; still builds and runs in the simulator |
| iPad | sidebar (`NavigationSplitView`) at regular width, tabs in Slide Over | builds; sidebar and Explore grid checked in the iPad Pro 13" simulator (iOS 27.2) |
| Mac | sidebar + grid + details inspector, player window | builds (arm64 + x86_64); run on macOS 27: layout, selection, inspector, player window playing a video |
| Apple Vision Pro | sidebar, watch window with the system player | builds; run in the visionOS 27.2 simulator: sidebar, Explore, watch window playing a video with Up next. Sign-in needs a core change, see below |
| Apple Watch | Now Playing remote + recent/downloaded videos | builds; run on a watchOS 27.2 simulator paired with an iPhone 17 simulator: Now Playing shows and follows audio playing on the phone |

History: iPhone app built and running in the simulator 2026-10-08; audio only on HLS 2026-10-09;
downloads checked in the iOS 27 simulator 2026-10-25 (downloading, playing a download as video
and as audio, smart downloads from "Update now", turning them off; the overnight background task
can't run in the Simulator, see [Downloads](#downloads)). CarPlay builds and is wired up but hasn't
been tried on a CarPlay screen. Mac, iPad, Vision Pro and Watch: 2026-11-13.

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

It also copies the Google OAuth client from your desktop `config.toml` into the gitignored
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

## iPhone

- Tabs: **Subscriptions** (kept in yt-lite; sign in to bring over YouTube's), **For you**,
  **Explore** (topic chips), **Search** (videos or channels), **You**: your **History**
  (everything played or marked watched, most recent first, with progress; remove videos or clear
  it) and, behind the gear, **Settings** (account, max quality, hide watched, hide mass-produced
  channels).
- Pull to refresh; long-press a video to mark it watched/unwatched, start it over, go to its
  channel, share it, or (in History) remove it.
- **Channel pages** (`ChannelScreens.swift`): picture, handle, subscribers, videos, when it
  joined, Subscribe, and its videos newest first, more as you scroll. Open one from Search →
  Channels, from a video's long-press menu, or from Subscriptions → the people button (your
  channels; swipe to unsubscribe). `ChannelNavigation` gives every tab a stack they push onto.
- **Progress:** videos resume where you stopped them, and count as watched only once they've
  played to the end (within the last 5%, 10 s to 1 min). A red bar on the thumbnail shows how far
  you got. `PlaybackProgress.swift` saves the position on pause, stop and backgrounding, and every
  30 s; the rules live in `yt-lite-core` (`progress.rs`), shared with the desktop players.
- Playback: `AVPlayerViewController` presented modally with the resolver's HLS stream. You get
  native controls, Picture in Picture and AirPlay, capped with `preferredMaximumResolution`.
- **Keep playing in background** (Settings, on by default): when you lock the phone or switch
  apps, video keeps playing as audio. It uses `audiovisualBackgroundPlaybackPolicy` and detaches
  the player from its view in the background, and drops the stream to its smallest variant
  (`preferredPeakBitRate`) until you come back, so it isn't downloading 1080p nobody sees. Lock
  Screen / Control Center show title, channel and artwork, with play/pause, ±15 s and scrubbing
  (`NowPlaying.swift`, updated on play/pause, seeks and stalls rather than on a timer).
- **Audio only** (Settings default, or long-press a video → *Listen*): plays the HLS master's
  audio-only rendition (AAC, about 130 kbps instead of several Mbps), with no video decoding. It
  plays in a mini player above the tab bar with the same lock-screen controls. It doesn't use the
  single AAC file from `adaptiveFormats`. googlevideo throttles requests for more than about
  10 MB to ~32 KB/s, and AVPlayer fetches a progressive file in one request, so anything longer
  than ~10 minutes never started (verified 2026-10-09). HLS segments are a few seconds each. If a
  master has no audio rendition, the master itself is played as audio, never as video.
- **CarPlay** (`CarPlay.swift`): tabs for Subscriptions, For you, Explore (topic → videos) and
  History (pick up where you left off).
  Choosing a video plays it audio only and opens the system Now Playing screen (the same
  `NowPlaying` metadata and ±15 s controls). See [CarPlay](#carplay) for the entitlement.
- Thumbnails load straight from `i.ytimg.com` through `ThumbnailCache` (`VideoViews.swift`):
  about 100 decoded images in memory, emptied when the app goes to the background, over a 100 MB
  disk cache of the JPEGs. Cards that scroll away let go of theirs.
- **Battery:** nothing ticks in the background. The mini player's clock stops, the lists reload
  only while the app is on screen (once on return if anything changed, rather than on every pause
  and progress save), and the lock screen extrapolates the time itself.
- **Downloads**: long-press a video → *Download* or *Download audio only*; a badge marks
  downloaded videos, and You → Downloads lists them with progress and the space they use. See
  [Downloads](#downloads).
- Data lives in the app container (`Application Support/yt-lite`), and the refresh token in the
  iOS Keychain.

## iPad

At regular width (full screen or half of Split View) the iPad gets `SplitRootView`
(`SplitRoot.swift`): a sidebar with Subscriptions, For you, Explore, Search, then History,
Downloads and Channels (the phone's You tab and Channels button), and Settings. The phone's
screens fill the detail column unchanged, each with its own navigation stack for channel pages;
the mini player sits at the bottom of it. Slide Over and narrow Split View keep the phone's tabs
(the layout follows the horizontal size class, so it switches live). Video still plays full
screen in `AVPlayerViewController`, with Picture in Picture.

## Mac

A native SwiftUI Mac app from the same target and sources (`#if os(macOS)` where AppKit
differs), laid out like the design canvas's Desktop window:

- **Sidebar + grid + details.** The same sidebar as the iPad; the grid packs cards from 230 pt.
  Click a video to select it (a ring around its thumbnail) and see it in the **inspector** on the
  right (`VideoDetails.swift`): thumbnail with progress, title, channel and age, *Resume at 12:58*
  or *Play* (Return), *Start over*, and *Listen*, *Download*, *Mark as watched*, *Open channel*,
  *Copy link*, Share. Double-click plays. The toolbar button (or View → Show Inspector) hides it.
  The design's view, like and dislike counts aren't shown: the core doesn't fetch them.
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

A native visionOS app (not "Designed for iPad"): the core builds for `aarch64-apple-visionos`.
The main window is the sidebar layout. Playing a video opens the **watch window** (the design's
Watch page): the system player (`AVPlayerViewController`, which docks into the environment from
its own controls) on top, then the title, channel, age and length, the actions (*Listen*,
*Download*, *Mark as watched*, *Open channel*, *Copy link*, Share) and **Up next**: the next
unwatched videos from the list you started it from. Picking one plays it in the same window;
closing the window stops playback. Audio only and downloads work as on the iPhone (background
audio, `BGProcessingTask`); there's no continued-processing task on visionOS, so downloads you
ask for finish while the app is open or in that background task. The icon is a two-layer
`VisionAppIcon.solidimagestack`.

**Sign-in on Vision Pro needs one change in the core**, not made yet: `crates/core/src/auth.rs`
picks the data-protection keychain store with `cfg(target_os = "ios")`, so on visionOS it falls
through to keyring's all-in-one API, which there picks Linux's D-Bus Secret Service: it compiles,
but saving the sign-in fails ("Keychain unavailable" in Settings). Adding
`target_os = "visionos"` to those `cfg`s fixes it; `crates/core/Cargo.toml` already gives visionOS
the keychain store's crates. Everything that doesn't need an account (local subscriptions, For
you, Explore, Search, downloads) works without it.

## Apple Watch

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

With the phone locked, the Keychain can't be read, so Subscriptions refreshes from the cached
channel list (RSS needs no sign-in) and the subscription list itself updates the next time the
phone is unlocked.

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

The app can't use mpv or yt-dlp on iOS, so the native resolver is required there, not
optional. If YouTube breaks the `visionos` client, the iPhone app breaks until the constants
are updated.


- **FFI:** [UniFFI](https://mozilla.github.io/uniffi-rs/) generates Swift bindings from
  `#[uniffi::export]` annotations. Calls are blocking; Swift wraps them in
  `Task.detached { }` (or UniFFI async with a small executor). No tokio is needed, just as on
  desktop.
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

- Should playback state (resume position) sync between phone and desktop? Not designed; it
  would need a shared store (iCloud, or a file in a synced folder).
- Whether the `visionos` client keeps working is outside our control. The desktop falls back to
  yt-dlp; the phone has no fallback.
