# yt-lite for Windows (WinUI 3)

The Windows app lives in [`windows/`](../windows). It replaces the GPUI desktop
app on Windows. It's a WinUI 3 app (Windows App SDK 1.8, C#/.NET 10) over the
same Rust core as the phone apps, called through UniFFI's C# bindings
([uniffi-bindgen-cs](https://github.com/NordSecurity/uniffi-bindgen-cs)).

It's **unpackaged and self-contained**. The build output folder holds
`YtLite.exe`, the .NET runtime, the Windows App SDK and `yt_lite_ffi.dll`, so
you can run it from there or copy the folder anywhere. Nothing is installed,
and data stays in `%LOCALAPPDATA%\yt-lite`, with no MSIX virtualization.

## What it does

- **Sidebar** (NavigationView over Mica): Subscriptions, For you, Explore,
  Search, History, Downloads, Settings.
- **Video grid** with All / Unwatched / In progress filters. Click a video to
  open its details beside the grid (the canvas's *Desktop* artboard).
  Double-click or Enter plays it. Right-click gives Play, Start over, Listen,
  Mark watched, Download, Open channel, Copy link and Open on YouTube.
- **Watch page** (the *Watch* artboard). It shows the player, title and
  publish date, the channel with Subscribe, and the Download / Listen /
  Watched / Share tiles. Below those come the read-only views, likes and
  estimated dislikes strip, and the description. Up next sits beside all
  this on wide windows and below it on narrow ones.
  - `VideoDetailsViewModel` loads the video's details. The details pane
    beside a grid waits until the selection has stayed on a video for
    0.4 s.
    - The strip shows the known counts, with a hover note that dislikes
      are an estimate from Return YouTube Dislike.
    - `DescriptionView` shows the description with links. A timestamp
      seeks the player if this video is playing, or plays it from there;
      other links open in the browser.
- **Channel pages**: header, About, Subscribe, and videos that load page by
  page as you scroll. There's also a *Channels* list (the people icon on
  Subscriptions). Subscribing only changes yt-lite's list, never your YouTube
  account.
- **Playback** uses `MediaPlayerElement` over one WinRT `MediaPlayer`:
  - HLS goes through `AdaptiveMediaSource`, falling back to
    `MediaSource.CreateFromUri`. Downloads play from their file.
  - Playback resumes where you left off. Progress is saved every 30 s, on
    pause, at the end, when you switch videos and on exit, so the core can
    mark videos watched.
  - The Windows media flyout and media keys work through the player's System
    Media Transport Controls, with title, channel and thumbnail. Next plays
    Up next.
  - Listen plays just the sound.
  - Full screen: F, F11, double-click, or the player's full-window button.
  - Playback keeps going while you browse, under a now-playing bar.
- **Keyboard**:
  - Anywhere: Ctrl+F search, F5 refresh, Alt+← or the mouse back button to
    go back.
  - On the Watch page: Space or K play/pause, J/L 10 s back/forward, ←/→
    5 s, F full screen, M mute, N next, Esc leave full screen.
- **Settings**:
  - Google sign-in and sign-out.
  - Maximum quality, and audio only by default.
  - Hide watched, and hide mass-produced channels.
  - Download quality, and smart downloads with their size.
  - The data folder and the log.

## Build it on Windows 11

### 1. Install the tools (once)

In a terminal:

```powershell
winget install Git.Git
winget install Rustlang.Rustup
winget install Microsoft.DotNet.SDK.10
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --add Microsoft.VisualStudio.Component.VC.Tools.ARM64 --includeRecommended"
```

- **Rust** must use the MSVC toolchain, which is rustup's default on Windows.
  Open a new terminal after installing it so `cargo` is on PATH.
- **Build Tools**: the C++ workload provides the MSVC compiler and linker
  plus the Windows SDK. The Rust core needs them to link the DLL and to
  compile SQLite and `ring`.
  - The ARM64 component is only needed for `-Platform ARM64`.
  - If you already have Visual Studio 2022 or 2026 with **Desktop
    development with C++**, skip this one.
- **.NET 10 SDK** builds the WinUI app; Visual Studio isn't required for that.
  To edit and debug the XAML in Visual Studio, also add the **WinUI
  application development** workload.

### 2. Build and run

From the repository root:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1 -Run
```

The first build takes a while (the Rust core in release mode, plus NuGet
restores). Later builds are incremental. The script does six things:

1. `cargo build -p yt-lite-ffi --features desktop --target x86_64-pc-windows-msvc`
   (release, with `panic = "unwind"` so a Rust panic surfaces as a C#
   exception instead of killing the app). It copies `yt_lite_ffi.dll` to
   `windows\native\win-x64\`.
2. Installs `uniffi-bindgen-cs` **v0.12.0+v0.32.0** into `target\tools` the
   first time. That's the release built for UniFFI 0.32, which crates/ffi
   uses. It then generates `windows\YtLite.Core\Generated\yt_lite_ffi.cs`
   from the DLL.
3. Writes `windows\YtLite\Secrets.cs` (gitignored) with your Google OAuth
   client. See [Google sign-in](#google-sign-in).
4. Fetches Inter and Space Grotesk (OFL) into `windows\YtLite\Assets\Fonts`.
   Without them (`-SkipFonts`, or offline) the app uses Segoe UI Variable.
5. Runs the smoke test (`windows\YtLite.SmokeTest`): the generated bindings
   loading the DLL and calling it.
6. `dotnet publish` produces `windows\publish\win-x64\YtLite.exe`.

Options:

- `-Platform ARM64` builds for Snapdragon PCs: `aarch64-pc-windows-msvc`
  into `windows\publish\win-arm64`. The smoke test only runs when the
  platform matches the machine.
- `-Configuration Debug` builds a debug core and app.
- `-SkipFonts` and `-SkipSmokeTest` skip those steps.

Run the script again after changing Rust code: the DLL and the bindings must
come from the same build.

### Visual Studio

Run the script once, so the DLL and bindings exist. Then:

1. Open `windows\YtLite.sln`.
2. Pick the **x64** (or ARM64) platform.
3. Set **YtLite** as the startup project and press F5.

The solution has three projects:

- `YtLite`: the WinUI app (XAML views, the player, the window).
- `YtLite.Core`: plain .NET (bindings, services, view models).
- `YtLite.SmokeTest`.

## Google sign-in

Subscriptions sign-in needs a Google OAuth client of type **Desktop app**,
the same one the GPUI app used. The redirect is a loopback address
(`http://127.0.0.1:<random port>`), which Desktop clients allow. The build
script looks for the client, first match wins:

1. The `YT_LITE_GOOGLE_CLIENT_ID` and `YT_LITE_GOOGLE_CLIENT_SECRET`
   environment variables.
2. `[google]` in the GPUI app's config, `%APPDATA%\yt-lite\config\config.toml`
   (or `YT_LITE_CONFIG`).
3. `[google]` in `%LOCALAPPDATA%\yt-lite\config.toml`.

If the build has none, the app reads `[google]` from
`%LOCALAPPDATA%\yt-lite\config.toml` at startup:

```toml
[google]
client_id = "….apps.googleusercontent.com"
client_secret = "…"
```

To sign in, go to Settings → **Sign in with Google**, or use the button on
an empty Subscriptions page:

- Your default browser opens Google's consent page.
- After you approve, the browser shows "Signed in to yt-lite" and the app
  comes back to the front.
- Cancel stops waiting.

The refresh token is kept in **Windows Credential Manager** as a generic
credential named `google-refresh-token.yt-lite`, through the core's `keyring`.
It's the same entry the GPUI app used, so if you were signed in there, you
still are.

## Where things are

Everything is in `%LOCALAPPDATA%\yt-lite` (or the `YT_LITE_HOME` folder, for
a portable copy):

| Path | What |
| --- | --- |
| `config.toml` | The core's settings, including the Google client. On first run it's copied from the GPUI app's `%APPDATA%\yt-lite\config\config.toml` if there is one. |
| `windows-settings.json` | The Windows app's settings and window position. |
| `data\cache.sqlite3` | Feeds, history, progress, subscriptions. |
| `data\downloads\` | Downloaded videos. |
| `cache\` | Thumbnails (the core's cache). |
| `logs\yt-lite.log` | The core's log. Set `YT_LITE_VERBOSE=1` for debug lines. |

The database and downloads sit where the GPUI app kept them on Windows, so
history, resume points, subscriptions and downloads carry over.

## Checking it from macOS or Linux

The WinUI app only builds on Windows, but most of it can be checked
elsewhere:

```bash
windows/smoke-test.sh --network
```

That script:

1. Builds the core for this machine.
2. Installs uniffi-bindgen-cs into `target/tools` if needed and generates
   the C# bindings.
3. Runs `YtLite.SmokeTest` against the real `.dylib` / `.so`. That covers the
   offline API checks, a Rust→C# callback and error mapping. With
   `--network` it also runs Search, a channel page, resolving an HLS stream,
   progress and resume, and the view models end to end with a fake player.

```bash
windows/check-winui.sh
```

That script checks the app's own code:

- It type-checks all of `windows/YtLite`'s C# against the Windows App SDK
  reference assemblies. Generated stubs stand in for the XAML compiler's
  output, and they also check every XAML event handler's signature.
- It checks the XAML against the compiled types: every attribute, property
  element, `x:Bind` path and function binding, TwoWay target, style setter
  and `StaticResource` key.

What neither can check is how the app behaves when it runs. See
[Not verified yet](#not-verified-yet).

## CI

[`.github/workflows/windows.yml`](../.github/workflows/windows.yml) has two
kinds of job:

- `windows-latest` runs `scripts\build-windows.ps1` for x64 and ARM64 and
  uploads `windows\publish\<rid>` as an artifact.
- Ubuntu runs the two scripts above.

## Not verified yet

These were written on a Mac and have never run on Windows:

- **The WinUI build itself**: the XAML compiler, resource generation and
  `dotnet publish` of the unpackaged, self-contained app.
- **Everything at runtime**:
  - Layout and the Mica look.
  - The custom title bar.
  - The fonts.
  - The responsive card grid and the details pane.
  - Full screen through the window presenter.
  - The single-instance redirect.
  - Saving and restoring the window position.
- **Playback on Windows**: YouTube's HLS through `AdaptiveMediaSource`
  (the GPUI app played the same URLs through `MediaSource.CreateFromUri`,
  which is the fallback here), resume and progress, the media flyout, and
  turning off the picture of a downloaded MP4 in Listen mode.
- **Sign-in through the browser and Credential Manager** on Windows. The core
  code is unchanged from the GPUI app; the app side (open the URL, wait,
  cancel) is new.
- **The PowerShell script**. No PowerShell was available to run it.
- **The Rust core for `x86_64-pc-windows-msvc`**. A cross `cargo check` from
  macOS stops at `ring`'s C code, which needs the Windows SDK. The new ffi
  code (`crates/ffi/src/desktop.rs`) has no Windows-only paths and passes
  `cargo check` and clippy on macOS.

If something fails on the first run:

1. Read `%LOCALAPPDATA%\yt-lite\logs\yt-lite.log`.
2. Run again with `YT_LITE_VERBOSE=1` for more detail.

## How it fits together

```
windows/
  YtLite.sln
  uniffi.toml              uniffi-bindgen-cs settings: namespace YtLite.Interop, public, YtLite → YtLiteCore
  Directory.Build.props    shared C# settings; Directory.Packages.props: package versions
  Native.targets           copies native/<rid>/yt_lite_ffi.dll next to the executables
  YtLite.Core/             net10.0, no WinUI (builds anywhere)
    Generated/             the C# bindings (generated, gitignored)
    CoreService.cs         owns YtLiteCore: every call on the thread pool, sign-in, downloads, messages
    AppPaths.cs, AppSettings.cs, VideoText.cs
    ViewModels/            CommunityToolkit.Mvvm: feeds, Explore, Search, History, Channel(s),
                           Downloads, Settings, Watch, details, chips
  YtLite/                  the WinUI 3 app
    App.xaml(.cs), Program.cs (single instance), MainWindow.xaml(.cs) (shell)
    Playback/PlayerService.cs   MediaPlayer, AdaptiveMediaSource, SMTC, progress
    Controls/              VideoGrid, VideoDetailsPane, StatsStrip, ChipBar, EmptyState
    Views/                 one page per section, plus Channel, Channels and Watch
    Styles/                the canvas's palette, type and pill/chip/tile styles
  YtLite.SmokeTest/        console app over YtLite.Core
  tools/                   the macOS/Linux checks (check-winui.sh)
crates/ffi/src/desktop.rs  ffi feature `desktop`: init_logging, credential_store_name,
                           YtLite::sign_in_with_browser (the core's loopback-auth)
```

The view models never touch WinUI. They reach the app through `IAppHost`
(clipboard, browser, navigation) and `IVideoPlayer`. That's why they can
build, and run in the smoke test, on any OS.
