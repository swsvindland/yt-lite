# Android app (Jetpack Compose on `yt-lite-core`)

Status: **built and running in the emulator** (2026-10-09, Android 16). Explore, playback (video,
audio only, background, Picture in Picture), progress and the Android Auto browse tree were checked
there; sign-in got as far as Google's page. Running on a phone, signing in, and Android Auto in a
real car haven't been tried yet. Downloads (2026-10-25) were checked in the emulator: downloading
with the progress notification, playing a download as video and audio with the network off, smart
downloads (periodic and "Update now", staying within the budget), a download you ask for taking
over from smart downloads, and turning them off.

<p>
  <img src="screenshots/android/subscriptions.png" width="200" alt="Subscriptions with a resume bar, a watched video and a download badge">
  <img src="screenshots/android/channel.png" width="200" alt="A channel page">
  <img src="screenshots/android/mini-player.png" width="200" alt="Audio-only mini player over the feed">
  <img src="screenshots/android/downloads.png" width="200" alt="Downloads and storage">
</p>

More in [screenshots.md](screenshots.md#android) (emulator, 2026-11-14, not signed in).

## Run it on your phone

```sh
scripts/build-android.sh      # Rust core -> android/app/src/main/jniLibs + Kotlin bindings + secrets
```

Then open `android/` in Android Studio and press **Run**, or from the command line:

```sh
cd android && ./gradlew installDebug
```

On the phone, enable **Developer options → USB debugging** first. Re-run `scripts/build-android.sh`
after changing Rust code. Like the iOS script, it copies the Google OAuth client from your
`config.toml` (into the gitignored `android/secrets.properties`).

`./gradlew assembleRelease` makes a minified APK (about 12 MB), signed with the debug key since
this is a personal sideloaded app.

## What's in it

- **Material 3** with yt-lite red, light or dark with the system; **Dynamic color** (Material You)
  is a setting. Edge to edge, predictive back, the Android 12+ splash screen, a themed (monochrome)
  launcher icon.
- **Adaptive layout**: a bottom bar on phones, a navigation rail on tablets, foldables and in
  landscape (`NavigationSuiteScaffold`); the video grid adds columns as it gets wider.
- Tabs: **Subscriptions** (kept in yt-lite; sign in to bring over YouTube's), **For you**,
  **Explore** (topic chips), **Search** (videos or channels), **You**: your **History**
  (everything played or marked watched, most recent first, with progress; remove videos or clear
  it) and, behind the gear, **Settings**. Pull to refresh; long-press a video for Watch / Listen /
  Start over / Mark watched / Go to channel / Details / Share (and Remove from history).
- **Details** (`DetailsSheet.kt`): a bottom sheet with Play, Listen, Mark watched, Share, the
  video's views, likes, estimated dislikes with the liked share, YouTube's date and the
  description. Open it from the long-press menu (also on Downloads) or the ⓘ beside the player's
  ✕, which leaves the video playing under the sheet. A timestamp in the description plays the
  video from there; over the player it seeks it. Other links open in the browser.
- **Channel pages** (`ChannelScreens.kt`): picture, handle, subscribers, videos, when it joined,
  Subscribe, and its videos newest first, more as you scroll. Open one from Search → Channels,
  from a video's long-press menu, or from Subscriptions → the people icon (your channels; their
  menu unsubscribes). Pages push onto the current tab (`App.kt` keeps a stack per tab; Back pops).
- **Hide mass-produced channels** (Settings → Feeds, on by default): see the README's
  [Channels](../README.md#channels-and-subscriptions-cratescoresrcfeedchannelsrs).
- **Playback** runs in a Media3 `MediaLibraryService` (`PlaybackService`) with ExoPlayer, so it
  survives leaving the app: the system media controls (notification, lock screen, Bluetooth)
  come with it, with back 10 s / forward 30 s.
  - Video: full screen and immersive, Media3's `PlayerView`, and **Picture in Picture**
    automatically when you leave the app (Android 12+; earlier versions on Home).
  - **Maximum quality** (Settings, 720p to 4K): ExoPlayer's adaptive streaming stays within
    twice that wide and that tall (`setMaxVideoSize`), the same box as on iOS, so 1920 × 960
    counts as 1080p. Checked on the emulator 2026-11-25: at 720p the benchmark video decodes at
    1280 × 720 (1920 × 1080 before), at 1080p at 1920 × 1080.
  - **Keep playing in background** (Settings): leaving the app (not into Picture in Picture)
    keeps a video going as audio, with its video track turned off so nothing is decoded or
    downloaded for it. Off: it pauses. The same happens when the screen goes off with the video
    in Picture in Picture. The screen stays on only while a video plays.
  - **Audio only** (Settings default, or long-press → Listen): the HLS audio-only rendition,
    in a mini player above the tabs.
- **Progress**: resumes where you stopped; watched once played to the end (the shared rules in
  `yt-lite-core`'s `progress.rs`). The service saves on pause, close, the end, and every 30 s
  while playing.
- **Battery:** audio (audio only, or a video in the background) buffers in bursts:
  `AudioBurstLoadControl` fills 10 minutes, then fetches nothing until 2 are left, so the radio
  sleeps in between instead of waking for every few-second segment. Nothing ticks with the screen
  off: the mini player's clock is tied to the activity, and the lists reload only while the app is
  on screen (once on return if anything changed). Coil keeps at most 32 MB of decoded thumbnails
  and drops them when the UI is hidden.
- **Android Auto**: Subscriptions, For you, Explore (topic → videos) and History as tabs, search,
  progress on every video, and the Now Playing screen. Videos play audio only. See below.
- Sign-in: Google's page in a **Custom Tab**. The core listens on a loopback port for Google's
  redirect, then sends the tab to `ytlite://signed-in`, which brings the app back over it.
- The refresh token is stored encrypted with an **Android Keystore** key (`KeystoreSecretStore`),
  registered with the core as keyring-core's default store. The key works while the phone is
  locked, so Subscriptions refreshes in the car too.
- **Downloads**: long-press a video → *Download* or *Download audio only*; a badge marks
  downloaded videos, and You → Downloads lists them with progress and the space they use. See
  [Downloads](#downloads).

## Downloads

The Rust core downloads and remuxes (see the README's *Downloads*); `downloads/` decides when it
runs, with WorkManager:

- **Downloads you ask for**: one-off work on any connection, run as a foreground service
  (`dataSync`) with a progress notification. Android 13+ asks to show notifications at the first
  download. Stopped work (no connection) continues when the connection is back, and the app
  restarts waiting downloads when it starts.
- **Smart downloads** (Settings → Downloads; on by default, 5 GB, 720p): periodic work every 3
  hours that only runs while the phone is charging on an unmetered network (Wi-Fi) with storage
  not low, without a notification. WorkManager stops it when the charger or Wi-Fi goes away, and
  the next run picks up where it left off. *Update smart downloads now* (in Settings, or the button on Downloads) runs it at once on Wi-Fi,
  with the notification.
- Downloads live in the app's private storage (`files/yt-lite/data/downloads`). A downloaded
  video plays from its file with no connection, in Android Auto too; listening to one disables its
  video track, so no video decoder is created.

## Android Auto

Nothing to request from Google for personal use: Android Auto lists any app that declares a media
browse service (`automotive_app_desc.xml`), but only Play Store installs unless you allow others:
on the phone, open **Android Auto settings → tap Version repeatedly → Developer settings →
Unknown sources**.

To try it without a car, Android Studio's SDK Manager has the **Android Auto Desktop Head Unit
emulator** (SDK Tools); it connects to a phone running Android Auto.

`app/src/androidTest/.../AndroidAutoTest.kt` checks the service the way Android Auto uses it: the
platform `MediaBrowser` sees the four tabs and search, and a browse item from Explore resolves and
plays audio only (`./gradlew connectedDebugAndroidTest`, needs a device or emulator and network).

## Layout

```
crates/ffi/                     UniFFI wrapper (shared with iOS); Kotlin bindings via JNA
  src/secret_store.rs           SecretStore callback interface -> keyring-core store
scripts/build-android.sh        cargo (NDK clang, 16 KB pages) -> jniLibs, uniffi-bindgen -> Kotlin
android/app/src/main/java/local/ytlite/
  YtLiteApplication.kt          registers the secret store, creates the AppModel
  core/                         AppModel (the core, settings, sign-in), Keystore store, formatting
  downloads/                    DownloadWorker (runs the core's downloads), Downloads (WorkManager)
  playback/                     PlaybackService (ExoPlayer + session + progress), LibraryTree
                                (Android Auto), ArtworkProvider (content:// thumbnails),
                                PlayerConnection (the UI's MediaController), VideoItems
  ui/                           MainActivity (PiP), App (tabs), screens, grid, mini/video player
```

Versions: AGP 9.3, Kotlin 2.4, Compose BOM 2026.09, Media3 1.11; compileSdk 37.1, targetSdk 36,
minSdk 28. `arm64-v8a` only by default (phones and Apple silicon emulators); set
`YT_LITE_ANDROID_ABIS="arm64-v8a x86_64"` for an Intel emulator.

## Notes

- The core is the same as on iOS: the `visionos` InnerTube client, the Shorts filter,
  the SQLite cache (`files/yt-lite` in the app's private storage).
- Backups are off (`allowBackup="false"`): the Keystore key can't move to another device, and
  everything else is a cache.
- Android and iOS each keep their own progress; nothing syncs.
