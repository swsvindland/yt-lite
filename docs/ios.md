# iPhone app (SwiftUI on `yt-lite-core`)

Status: **built and running in the simulator** (2026-10-08). Explore, Search and playback were
checked there end to end. Sign-in and running on a real device haven't been tried yet. Audio only
was reworked to use HLS (2026-10-09; a 3.8-hour video plays and seeks). CarPlay builds and is
wired up, but hasn't been tried on a CarPlay screen yet. Downloads (2026-10-25) were checked in
the iOS 27 simulator: downloading, playing a download as video and as audio, smart downloads from
"Update now", and turning them off. The overnight background task hasn't run (the Simulator
doesn't run `BGProcessingTask`s; see [Downloads](#downloads)).

## Run it on your iPhone

```sh
scripts/build-ios.sh          # Rust core -> ios/Generated/YtLiteCore.xcframework + Swift bindings
open ios/YtLite.xcodeproj
```

1. Put your Apple Developer Team ID in `ios/Local.xcconfig` (gitignored, so it stays out of the
   repo): `DEVELOPMENT_TEAM = ABCDE12345`. Find it in Xcode → Settings → Accounts. Choosing the
   team in Xcode's Signing tab works too, but writes it into the committed project file. If Xcode
   says the bundle id is taken, change `local.ytlite.ios` to anything unique.
2. Plug in the iPhone, select it as the run destination, and press **Run** (⌘R).
3. On the phone: enable **Settings → Privacy & Security → Developer Mode** (it restarts), then
   trust your certificate under **Settings → General → VPN & Device Management**.
4. With a free Apple ID the install expires after **7 days**; press Run again to renew.

Re-run `scripts/build-ios.sh` after changing Rust code. It also copies the Google OAuth client
from your desktop `config.toml` into the gitignored `ios/YtLite/Secrets.swift`, so the phone uses
the same "Desktop app" client. Sign-in shows Google's page in an in-app browser that redirects to
a loopback port the Rust core listens on, so there's nothing new to set up in Google Cloud.

## What's in it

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
                            play / sign-in); builds staticlib (iOS) + cdylib (bindgen)
scripts/build-ios.sh        cargo (aarch64-apple-ios, aarch64-apple-ios-sim) -> xcframework,
                            uniffi-bindgen -> Swift, Secrets.swift
ios/YtLite.xcodeproj        app target; YtLite/ is a synchronized folder (new files are picked up)
ios/YtLite/*.swift          SwiftUI app
ios/Info.plist              background audio, scene manifest with the CarPlay scene (other keys
                            are generated from build settings)
ios/CarPlay.entitlements    com.apple.developer.carplay-audio (see Config.xcconfig)
```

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
