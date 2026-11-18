# Screenshots

Every app, running for real with real feeds, on 2026-11-14. Nothing here is a mock-up.

How they were taken:

- **No Google sign-in.** Each app started from an empty profile and subscribed, inside yt-lite
  only, to nine or ten science and tech channels (NASA, Veritasium, 3Blue1Brown, Computerphile,
  Technology Connections, Marques Brownlee, Practical Engineering and a few more). A few videos
  were played, marked watched or downloaded so resume bars, dimmed cards and download badges
  show.
- **Where:** iPhone, iPad, Apple Watch and Apple Vision Pro in Xcode 27.2 simulators (iOS,
  watchOS and visionOS 27.2); the Mac app on macOS 27.2; Android in the emulator (Pixel 9,
  Android 16); the GTK app on Ubuntu 24.04 (GTK 4.14, libadwaita 1.5) in a container, drawn by
  Xvfb at 2x.
- **For you and Explore** show what YouTube returns, so those shots were scrolled or switched to
  the Tech topic to keep them presentable.
- **Not here:** Windows (the WinUI app hasn't been built or run on Windows yet, see
  [windows.md](windows.md#not-verified-yet)), CarPlay (the simulator's CarPlay display only gave
  black frames) and Android Auto (needs the Desktop Head Unit).

## iPhone

| Subscriptions | For you | Explore | Search |
|---|---|---|---|
| <img src="screenshots/iphone/subscriptions.png" width="200" alt="iPhone: Subscriptions feed with a resume bar on the first video"> | <img src="screenshots/iphone/for-you.png" width="200" alt="iPhone: For you recommendations"> | <img src="screenshots/iphone/explore.png" width="200" alt="iPhone: Explore with topic chips, Tech selected"> | <img src="screenshots/iphone/search.png" width="200" alt="iPhone: search results for rust programming language"> |

| Channel | Player | Downloads | Settings |
|---|---|---|---|
| <img src="screenshots/iphone/channel.png" width="200" alt="iPhone: NASA channel page with Subscribed button"> | <img src="screenshots/iphone/watch.png" width="200" alt="iPhone: system player playing a video"> | <img src="screenshots/iphone/downloads.png" width="200" alt="iPhone: Downloads with two finished downloads and storage"> | <img src="screenshots/iphone/settings.png" width="200" alt="iPhone: Settings"> |

| History (You tab) | Audio only | Long-press menu |
|---|---|---|
| <img src="screenshots/iphone/history.png" width="200" alt="iPhone: You tab with History"> | <img src="screenshots/iphone/mini-player.png" width="200" alt="iPhone: audio-only mini player over the feed"> | <img src="screenshots/iphone/menu.png" width="200" alt="iPhone: long-press menu on a video"> |

## iPad

| Subscriptions | Explore |
|---|---|
| <img src="screenshots/ipad/subscriptions.png" width="420" alt="iPad: sidebar and three-column Subscriptions grid"> | <img src="screenshots/ipad/explore.png" width="420" alt="iPad: Explore, Tech topic"> |

| Channel | Player |
|---|---|
| <img src="screenshots/ipad/channel.png" width="420" alt="iPad: NASA channel page"> | <img src="screenshots/ipad/watch.png" width="420" alt="iPad: full-screen player"> |

| Channels | Downloads |
|---|---|
| <img src="screenshots/ipad/channels.png" width="420" alt="iPad: list of subscribed channels"> | <img src="screenshots/ipad/downloads.png" width="420" alt="iPad: Downloads"> |

## Mac

| Subscriptions, with the inspector | Player window |
|---|---|
| <img src="screenshots/mac/subscriptions.png" width="420" alt="Mac: sidebar, Subscriptions grid and the details inspector for the selected video"> | <img src="screenshots/mac/player.png" width="420" alt="Mac: player window playing a NASA video"> |

| For you | Explore |
|---|---|
| <img src="screenshots/mac/for-you.png" width="420" alt="Mac: For you"> | <img src="screenshots/mac/explore.png" width="420" alt="Mac: Explore, Tech topic"> |

| Search | Channel |
|---|---|
| <img src="screenshots/mac/search.png" width="420" alt="Mac: search results for james webb space telescope"> | <img src="screenshots/mac/channel.png" width="420" alt="Mac: NASA channel page"> |

| Downloads | Settings |
|---|---|
| <img src="screenshots/mac/downloads.png" width="420" alt="Mac: Downloads with four downloaded videos and storage"> | <img src="screenshots/mac/settings.png" width="420" alt="Mac: Settings, signed out"> |

## Apple Vision Pro

| Subscriptions | Explore |
|---|---|
| <img src="screenshots/vision/subscriptions.png" width="420" alt="Vision Pro: main window with Subscriptions"> | <img src="screenshots/vision/explore.png" width="420" alt="Vision Pro: Explore, Tech topic"> |

| Watch window |
|---|
| <img src="screenshots/vision/watch.png" width="420" alt="Vision Pro: watch window playing a video, with actions and Up next"> |

## Apple Watch

The Watch app is a remote for the phone: both shots are the watch simulator connected to the
iPhone simulator while it plays.

| Now Playing | Videos |
|---|---|
| <img src="screenshots/watch/now-playing.png" width="180" alt="Apple Watch: Now Playing, following audio on the paired iPhone"> | <img src="screenshots/watch/videos.png" width="180" alt="Apple Watch: videos from the phone"> |

## Android

| Subscriptions | For you | Explore | Search |
|---|---|---|---|
| <img src="screenshots/android/subscriptions.png" width="200" alt="Android: Subscriptions with a resume bar, a watched video and a download badge"> | <img src="screenshots/android/for-you.png" width="200" alt="Android: For you recommendations"> | <img src="screenshots/android/explore.png" width="200" alt="Android: Explore with topic chips, Tech selected"> | <img src="screenshots/android/search.png" width="200" alt="Android: search results for rust programming language"> |

| Channel | Downloads | Settings | History (You tab) |
|---|---|---|---|
| <img src="screenshots/android/channel.png" width="200" alt="Android: 3Blue1Brown channel page"> | <img src="screenshots/android/downloads.png" width="200" alt="Android: Downloads with four finished downloads and storage"> | <img src="screenshots/android/settings.png" width="200" alt="Android: Settings"> | <img src="screenshots/android/history.png" width="200" alt="Android: You tab with History"> |

| Player (landscape) | Audio only |
|---|---|
| <img src="screenshots/android/watch.png" width="450" alt="Android: full-screen player in landscape"> | <img src="screenshots/android/mini-player.png" width="200" alt="Android: audio-only mini player over the feed"> |

## Linux (GTK 4 + libadwaita)

The player frame is real playback: YouTube's HLS stream decoded by GStreamer inside the
container.

| Subscriptions | Watch page |
|---|---|
| <img src="screenshots/linux/subscriptions.png" width="420" alt="Linux: Subscriptions grid with durations, resume bars and download badges"> | <img src="screenshots/linux/watch.png" width="420" alt="Linux: watch page playing a video, Up next beside the player"> |

| For you | Explore |
|---|---|
| <img src="screenshots/linux/for-you.png" width="420" alt="Linux: For you"> | <img src="screenshots/linux/explore.png" width="420" alt="Linux: Explore, Tech topic"> |

| Search | Channel |
|---|---|
| <img src="screenshots/linux/search.png" width="420" alt="Linux: search results for rust programming language"> | <img src="screenshots/linux/channel.png" width="420" alt="Linux: 3Blue1Brown channel page"> |

| Downloads | Settings |
|---|---|
| <img src="screenshots/linux/downloads.png" width="420" alt="Linux: Downloads with four finished downloads"> | <img src="screenshots/linux/settings.png" width="420" alt="Linux: Settings, signed out"> |

| Phone width (390 px) |
|---|
| <img src="screenshots/linux/narrow.png" width="220" alt="Linux: the one-column layout at phone width"> |

## Windows

No screenshots yet. The WinUI 3 app was written on a Mac and hasn't been built or run on Windows;
[windows.md](windows.md#not-verified-yet) lists what still needs checking.
