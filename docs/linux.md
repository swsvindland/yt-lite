# Linux app (GTK 4 + libadwaita on `yt-lite-ffi`)

`crates/gtk` (package `yt-lite-gtk`) is the Linux desktop app. It replaces the GPUI app on
Linux. It uses the phones' API, `YtLite` from `crates/ffi`, linked as a plain Rust library, so
feeds, search, channels, history, progress, downloads and sign-in behave the same as on iOS and
Android.

Status (2026-11-13): built and run on macOS against Homebrew's GTK 4.24 / libadwaita 1.10 with
real feeds. Checked there: Subscriptions (58 channels refreshed over RSS without signing in),
For you, Explore, Search (videos and channels), History, Downloads, Settings, channel pages,
subscribe/unsubscribe, the watch page, and the wide and phone-width layouts.

**Run on Linux 2026-11-14**: Ubuntu 24.04 (arm64) in a container, GTK 4.14.5, libadwaita 1.5.0,
GStreamer 1.24, drawn by Xvfb with software GL (see [In a container](#in-a-container)). All of
the above works there, and so does what macOS couldn't show:

- **Playback**: YouTube's HLS through GStreamer, with sound, resuming at the saved point and
  saving progress on pause and on quit.
- **MPRIS**: `playerctl` lists `yt_lite`; status, metadata, position, pause, play and seeking work.
- **Downloads**: four videos fetched and listed (playing one back from its file wasn't tried).
- **Secret Service**: reading works against gnome-keyring.

**Still not tried**: Google sign-in and storing its token, a real desktop session (Wayland, a
GPU), and x86_64.

<p>
  <img src="screenshots/linux/subscriptions.png" width="420" alt="Subscriptions grid with durations, resume bars and download badges">
  <img src="screenshots/linux/watch.png" width="420" alt="The watch page playing a video, Up next beside the player">
</p>

More in [screenshots.md](screenshots.md#linux-gtk-4--libadwaita); the player frame is real
playback in that container.

Found on that run and **fixed 2026-11-25** (checked in the same container, signed out, with a
fresh profile following 10 channels):

- **Without a Secret Service, a signed-out Subscriptions feed stayed empty.** keyring's
  `NoDefaultStore` (no credential store could be set up) wasn't treated as "not signed in", so
  videos waited for durations from the API. Now it is (`Auth::read_refresh_token`): with no D-Bus
  session at all, the same refresh lists 150 videos and checks 112 for Shorts. A store that's there
  but can't be read (a locked iPhone) still counts as signed in.
- **Signed out, played videos had no duration** (RSS carries none), so no resume bar, *Resume at*
  or In progress. The player's duration now fills in a missing one when progress is saved
  (`Db::save_progress`, every platform).
- **The grid jumped to the top** when a video's state changed: every item was replaced, and
  GtkGridView loses its place when the item it's anchored to goes. `VideoGrid::set_videos` now
  updates the videos that stay in place and replaces only what changed; scrolled to 1800 px,
  marking a video watched leaves it at 1800.
- ***Maximum quality* wasn't applied**: at 360p a video played at 3840x2160. GTK's media stream
  can't pass GStreamer a maximum resolution, so the app plays a copy of the master playlist
  without the variants above it (`hls::cap_master`, written to `cache/playlists`). The same video
  now plays at 640x360 at 360p and 1920x1080 at 1080p.

Not fixed: **one stall** at 2x scale under software rendering (the position froze and pause and
seek did nothing). A second 2x run and the 1x run were fine, so it may only be llvmpipe at
2880x1800.

## Build and run

Rust 1.88 or newer ([rustup](https://rustup.rs)), a C compiler, `pkg-config`, and the GTK 4 and
libadwaita development packages. The app needs GTK 4.14 and libadwaita 1.5 or newer: Ubuntu
24.04, Debian 13, Fedora 40, or a current Arch.

Debian / Ubuntu:

```sh
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev
# Playback: GTK's GStreamer media backend, HLS and the decoders
sudo apt install libgtk-4-media-gstreamer gstreamer1.0-plugins-good \
  gstreamer1.0-plugins-bad gstreamer1.0-libav
```

Fedora:

```sh
sudo dnf install gcc pkgconf-pkg-config gtk4-devel libadwaita-devel
sudo dnf install gstreamer1-plugins-good gstreamer1-plugins-bad-free gstreamer1-plugin-libav
```

Fedora's own codecs don't decode H.264, which most YouTube streams use. Add
`gstreamer1-plugin-openh264` (from the `fedora-cisco-openh264` repository), or RPM Fusion's
`gstreamer1-libav` and `gstreamer1-plugins-bad-freeworld`.

Arch:

```sh
sudo pacman -S --needed base-devel rust gtk4 libadwaita gst-plugins-good gst-plugins-bad gst-libav
```

Then, from the repository root:

```sh
cargo run --release -p yt-lite-gtk
```

To install it for your user, with a launcher entry and icon:

```sh
cargo build --release -p yt-lite-gtk
install -Dm755 target/release/yt-lite-gtk ~/.local/bin/yt-lite-gtk
install -Dm644 crates/gtk/data/local.ytlite.YtLite.desktop \
  ~/.local/share/applications/local.ytlite.YtLite.desktop
install -Dm644 crates/gtk/data/icons/scalable/apps/local.ytlite.YtLite.svg \
  ~/.local/share/icons/hicolor/scalable/apps/local.ytlite.YtLite.svg
```

The stylesheet and icons are compiled into the binary (`build.rs` runs `glib-compile-resources`,
which comes with GLib's development package). Nothing else needs installing.

## Signing in

Signing in brings in your YouTube subscriptions. You don't need it: you can search for channels
and subscribe in yt-lite, and Subscriptions follows them over RSS.

Signing in needs a Google OAuth client of type "Desktop app". Either build with
`YT_LITE_GOOGLE_CLIENT_ID` and `YT_LITE_GOOGLE_CLIENT_SECRET` set, or put the ID and secret under
`[google]` in `config.toml` in the data folder (below) and restart. Settings → Sign In opens
Google's page in your browser; the core waits on `127.0.0.1` for Google to send you back.

The refresh token is kept in the Secret Service (GNOME Keyring, KWallet) through the core's
`keyring` crate, under the service name `yt-lite`, the same entry the old GPUI app used. The
crate talks D-Bus in pure Rust, so building needs no `libdbus`. If no Secret Service is running,
the app says so before you sign in instead of losing the sign-in.

## Where things are

Everything is in one folder, like the phones' app containers: `$XDG_DATA_HOME/yt-lite`
(normally `~/.local/share/yt-lite`).

| Path | What |
| --- | --- |
| `config.toml` | The core's settings (`[google]` client, feed age, RSS concurrency, extra channels) |
| `gtk.json` | This app's settings (quality, audio only, filters, volume, window size) |
| `data/cache.sqlite3` | Feeds, channels, subscriptions, history, resume points |
| `data/downloads/` | Downloaded videos |
| `cache/thumbs/` | Thumbnails and avatars (kept under 300 MB) |

`YT_LITE_HOME=/some/folder` uses another folder, with its own keyring entry (portable mode,
testing).

Coming from the GPUI app: it kept its database in `~/.local/share/yt-lite/cache.sqlite3` and its
config in `~/.config/yt-lite/config.toml`. On first run this app copies both into the layout
above (copies, so the GPUI app keeps working), keeping your history, subscriptions and OAuth
client. The sign-in carries over too: it's the same keyring entry.

## What's in it

- **Layout**: `AdwNavigationSplitView` with the sections in a sidebar (Subscriptions, For you,
  Explore, Search, History, Downloads, Settings). Below 720 px it collapses to one pane, with
  Back to the sections, down to phone width (360 px). Channels and videos push onto the
  section's navigation stack.
- **Look**: the design canvas's dark theme (#0E0E10) with the red accent, through libadwaita's
  palette (CSS variables on libadwaita 1.6+, named colors on 1.5) plus `data/style.css`. Text
  uses the system font (Adwaita Sans is based on Inter); headings use Space Grotesk when
  installed.
- **Video grid**: `GtkGridView`, so only visible cards exist. Thumbnails load newest first on
  six worker threads into a 64 MB texture cache, through the core's disk cache. Cards show
  duration or LIVE, watch progress, downloaded, and dim once watched. Right-click (or
  long-press) for Play, Listen, Mark watched, Download, Remove from history, Open channel, Copy
  link, Open in browser.
- **Subscriptions**: All / Unwatched / In progress, and the people icon for the channels you
  subscribe to. For you, Explore (topic chips), Search (videos or channels).
- **Channel pages**: picture, handle, subscribers, video count, joined, description, Subscribe,
  Latest / Unwatched, more videos as you scroll.
- **Watch page** (the canvas's Watch and Desktop artboards): player, title, published date,
  Resume at (from the saved progress) and Start over, the channel with Subscribe, Download /
  Listen / Watched / Copy link, the stats strip, and Up next (the rest of the list it was opened
  from). Wide windows put Up next beside the player; narrow ones stack everything.
  - Opening the page loads the video's details (`load_info`):
    - The **stats strip** shows views, likes, estimated dislikes and the ratio bar, leaving out
      any count that's unknown.
    - The date becomes YouTube's own.
    - The **description** shows with links. A timestamp seeks the player, or starts it from
      there; other links open in the browser. It starts at six lines with *Show more*.
- **Playback**: GTK's media stream (`gtk::MediaFile` in a `gtk::Video`), which GTK implements
  with GStreamer. The core resolves the HLS stream (or a download's file); the app starts at
  the resume point once the stream can seek, and saves progress every 15 s, on pause, at the
  end (the core marks it watched), when leaving the page and when quitting. Audio only plays
  the HLS audio rendition with a control bar over the thumbnail. Fullscreen: F, double-click
  or the button; Escape leaves. Space/K, J/L or the arrow keys (10 s), M to mute.
- **MPRIS** (`mpris.rs`): `org.mpris.MediaPlayer2.yt_lite` on the session bus, through GIO's
  D-Bus, so media keys, GNOME's and KDE's media controls and `playerctl` work. Exported on Linux
  only.
- **Downloads**: request from a video or its menu; one background run at a time, progress live
  in Downloads; delete or cancel there. Smart downloads (the phones' overnight fill) aren't
  scheduled on the desktop.
- **Settings**: account, maximum quality, audio only, hide watched, hide mass-produced channels,
  download quality, storage, data folder, clear history.

Keyboard: Ctrl+R / F5 refresh, Ctrl+F search, Alt+1…7 sections, Ctrl+Q quit, Escape or Alt+Left
back.

## Code

| File | What |
| --- | --- |
| `main.rs`, `window.rs` | Application, window, sidebar, sections, shortcuts |
| `app.rs` | Shared state (`Ctx`): core, settings, thumbnails, change notifications, downloads |
| `bg.rs` | Blocking core calls on worker threads, awaited on the main loop |
| `feed.rs`, `search.rs`, `history.rs`, `downloads.rs`, `settings.rs`, `channel.rs` | Pages |
| `watch.rs` | Watch page and player |
| `grid.rs`, `widgets.rs` | Video grid and card menu; cards, chips, stats strip, status pages |
| `thumbs.rs` | Thumbnail and avatar loading |
| `mpris.rs`, `signin.rs`, `prefs.rs`, `format.rs`, `style.rs` | As named |

The only addition to `crates/ffi` is `keyring_service.rs`: `YtLite::with_keyring_service`, a
Rust-only constructor so portable folders and test homes use their own keyring entry. It isn't
exported to Swift or Kotlin.

Debug builds can be driven by a script and save screenshots of the window (no screen-recording
permission needed, works headless):

```sh
YT_LITE_HOME=/tmp/yt-home YT_LITE_GTK_SHOTS=/tmp/shots \
YT_LITE_GTK_SCRIPT="wait 6; shot subs; open-first; wait 3; shot watch; size 390 844; shot narrow; quit" \
  cargo run -p yt-lite-gtk
```

Steps are listed at the top of `src/devtools.rs`.

### In a container

The run above used `ubuntu:24.04` with the build packages from [Build and run](#build-and-run),
the GStreamer playback set, and what a headless session needs:

```sh
apt-get install -y xvfb xauth dbus libgl1-mesa-dri libegl1 libgles2 \
  pulseaudio gstreamer1.0-pulseaudio gnome-keyring fonts-inter playerctl
```

Then, as a normal user, with the repository at `/src` and `CARGO_TARGET_DIR` outside it:

```sh
cargo build -p yt-lite-gtk --locked
export XDG_RUNTIME_DIR=/tmp/xdg-runtime; mkdir -p $XDG_RUNTIME_DIR; chmod 700 $XDG_RUNTIME_DIR
dbus-run-session -- bash -c '
  pulseaudio --start --exit-idle-time=-1
  YT_LITE_HOME=$HOME/.local/share/yt-lite YT_LITE_GTK_SHOTS=/shots \
  YT_LITE_GTK_SCRIPT="wait 8; shot subs; open-first; wait 3; play; wait 16; shot watch; quit" \
  xvfb-run -a -s "-screen 0 2560x1600x24" $CARGO_TARGET_DIR/debug/yt-lite-gtk'
```

PulseAudio gives GStreamer a (null) audio device to play into, and gnome-keyring (which D-Bus
starts on first use) holds the sign-in; without `dbus-run-session` the app runs signed out with
no credential store. `shot` always renders at 1x, with square
window corners when no compositor runs. For 2x images, run Xvfb and `xcompmgr` yourself, start
the app with `GDK_SCALE=2`, and grab the X root window instead.

## On macOS (development only)

`brew install gtk4 libadwaita pkg-config` is enough to build and run it, which is handy for UI
work. Playback can't work there: Homebrew builds GTK with `-Dmedia-gstreamer=disabled`, so the
watch page shows "GTK could not find a media module", even with GStreamer installed. MPRIS is
Linux only.
