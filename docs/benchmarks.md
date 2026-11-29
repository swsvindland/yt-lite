# Benchmarks

How much lighter is yt-lite than YouTube's own clients? Measured on 2026-11-14 on one machine,
over one network connection, playing the same videos:

- **On a Mac:** the yt-lite app against youtube.com in Chrome and in WebKit (the engine Safari
  uses).
- **On Android:** the yt-lite app against the YouTube app, both in the same emulator.

Everything ran signed out and nothing blocked ads. Every figure is the median of several runs,
with the lowest and highest in brackets. All runs, including the ones that were not counted and
why, are in [benchmarks/data/](benchmarks/data/); the scripts in
[scripts/bench/](../scripts/bench/) produce them.

## The short version

The lower figure in each row is in bold.

| On a Mac | yt-lite | youtube.com in Chrome | youtube.com in WebKit |
|---|---|---|---|
| Memory with a list of videos on screen | **58 MB** | 883 MB | 826 MB |
| CPU time from launch to that list | **0.8 s** | 17.8 s | 7.7 s |
| CPU time to play 30 s of 1080p video | **2.9 s** | 13.7 s | 7.9 s |
| Memory while playing | **198 MB** | 1,011 MB | 1,063 MB |
| Click to first frame, when no ad plays | 600 ms | **505 ms** | 564 ms |

| On Android | yt-lite | YouTube app |
|---|---|---|
| APK size | **12.2 MB** | 133 MB |
| Cold start | **216 ms** | 487 ms |
| Memory while playing a video | **69 MB** | 392 MB |
| Janky frames while scrolling | 3.8 % | **2.0 %** |
| Downloaded during a minute of playback | 2.4 MB | **0.6 MB** |

yt-lite needs far less memory and far less CPU, and on Android it is a tenth of the size and
starts in under half the time. It is not ahead everywhere:

- **Starting a video.** When no ad plays, youtube.com gets the first frame on screen as fast as
  yt-lite or faster, and yt-lite's first frame is the roughest of the three. When an ad played
  first, the video itself began 17 seconds or more after the click.
- **Scrolling on Android.** The YouTube app had about half as many janky frames.
- **Data on Android.** yt-lite downloaded about four times as much during the measured minute of
  playback. It played 1080p from the start where YouTube began at 720p; the rest of the
  difference is unexplained. Its smart downloads had also put 1.4 GB of videos on the device.
- **Playback CPU.** On the Mac part of the gap is the codec YouTube gives each client, and with
  the system's own audio and window work counted the app costs about half as much as a browser.
  On Android the whole device was as busy with either app.

[Reading these numbers](#reading-these-numbers) says what limits all of this. Read it before
quoting any of it.

## Mac: yt-lite and youtube.com

### What ran

- **Machine:** MacBook Pro with an Apple M1 Max (8 performance and 2 efficiency cores), 32 GB,
  macOS 27.2.1, on mains power, built-in display (1728 × 1117 points, 120 Hz).
- **yt-lite:** the Mac app, version 0.1 (4), Release build. Signed out, six public channels in
  its config file, smart downloads off, maximum quality at its default of 1080p.
- **Chrome:** Chrome for Testing 156.0.8078.4, a new profile for every run, 1440 × 900 window.
- **WebKit:** the system WebKit (22625.2.8.11.9, the build in Safari 27.2) in a bare
  1440 × 900 window that keeps nothing between runs.
- **How it was read:** CPU time and memory come from the kernel, the same figures Activity
  Monitor shows, added up over every process of the app or browser and the helpers macOS runs
  for it (the video decoder service for the app; the WebContent, GPU and Networking processes
  for WebKit). "CPU-s" is seconds of CPU time on any core: 30 CPU-s in a 30 s window would be
  one core kept fully busy. MB is 1024 × 1024 bytes.

### Opening a list of videos

The app is launched and shows its Subscriptions feed, starting from an empty database. A browser
is launched and opens the results page for "rust programming language". The readings are taken
30 seconds after loading, with nothing touched.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="benchmarks/desktop-browse-dark.svg">
  <img src="benchmarks/desktop-browse-light.svg" width="760" alt="Bar chart. Memory once the list is idle: yt-lite 58 MB, youtube.com in Chrome 883 MB, in WebKit 826 MB. CPU time from launch to idle: yt-lite 0.82 CPU-seconds, Chrome 17.8, WebKit 7.70.">
</picture>

| | yt-lite (3 runs) | Chrome (5 runs) | WebKit (5 runs) |
|---|---|---|---|
| Memory, all processes | **57.5 MB** (57.2–58.2) | **883 MB** (822–950) | **826 MB** (808–844) |
| Memory, the app or the tab alone | 55.5 MB (55.2–56.1) | 454 MB (418–481) | 736 MB (725–754) |
| CPU time, launch to idle | **0.82 s** (0.82–0.85) | **17.8 s** (12.6–18.5) | **7.70 s** (7.18–8.66) |
| Energy billed for that CPU time | 1.37 J (1.37–1.39) | 24.8 J (21.8–25.3) | 13.8 J (12.4–18.2) |
| Downloaded | 1.48 MB | 9.11 MB (6.79–11.1) | 7.36 MB (7.07–8.62) |
| Processes | 2 | 11 | 5 |

A second visit, with caches warm (WebKit's bare window keeps none, so it has no warm run):

| | yt-lite (3 runs) | Chrome (3 runs) |
|---|---|---|
| Memory, all processes | **56.6 MB** (56.4–56.9) | **708 MB** (686–770) |
| CPU time, launch to idle | **0.65 s** (0.64–0.65) | **10.0 s** (9.58–11.9) |
| Downloaded | 0.13 MB | 1.07 MB (0.93–5.89) |

How long it takes is harder to compare, because the two can only be watched in different ways.
The app's window was on screen 0.79 s after launch (0.78–0.80) and its feed was complete
1.06 s after launch, having fetched six channel feeds. The browsers painted their first content
1.42 s (Chrome) and 1.25 s (WebKit) after the navigation started, and the visible thumbnails at
1.87 s and 1.79 s. Those start from an already running browser: starting Chrome took another
0.69 s, the WebKit window 0.18 s. Read it as "about a second either way", not as a ranking.

### Playing a video

The app plays the first video on its Explore page, and each browser run then plays the video
the app's run of the same number played. That afternoon it was one of two music videos, both
1080p at 24 frames per second. Sound on, window uncovered, and the
measured window starts only once the video itself (not an ad) is playing.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="benchmarks/desktop-playback-dark.svg">
  <img src="benchmarks/desktop-playback-light.svg" width="760" alt="Bar chart. CPU time used in 30 seconds of playback: yt-lite 2.92 CPU-seconds, youtube.com in Chrome 13.7, in WebKit 7.89. Memory while playing: yt-lite 198 MB, Chrome 1,011 MB, WebKit 1,063 MB.">
</picture>

The first 30 seconds (from 4 s into the video), the same video in all three:

| | yt-lite (3 runs) | Chrome (3 runs) | WebKit (2 runs) |
|---|---|---|---|
| Codec YouTube served, 1830 × 1080 | H.264 | AV1 | VP9 |
| CPU time | **2.92 s** (2.89–2.92) | **13.7 s** (13.2–15.0) | **7.89 s** (7.79–7.99) |
| The same as a share of one core | 9.7 % | 45.5 % | 26.2 % |
| Energy billed for that CPU time | 1.46 J (1.46–1.48) | 8.74 J (8.66–9.55) | 4.93 J (4.81–5.05) |
| Memory, all processes | **198 MB** (198–199) | **1,011 MB** (975–1,019) | **1,063 MB** (1,010–1,115) |
| Memory, the app or the tab alone | 123 MB (123–125) | 501 MB (500–519) | 908 MB (856–961) |
| Dropped frames | not available | 0 | 0 |

A longer window, 60 seconds from 20 s into the video. Chrome has no figure here because
youtube.com stops playback in an automated Chrome after about 40 seconds:

| | yt-lite (3 runs) | WebKit (3 runs) |
|---|---|---|
| CPU time | **5.11 s** (5.00–8.41) | **14.2 s** (14.0–16.3) |
| The same as a share of one core | 8.5 % | 23.7 % |
| Memory, all processes | **198 MB** (196–203) | **1,126 MB** (1,064–1,147) |

What is behind those figures:

- **Where the CPU time went.** Chrome spent 9.6 to 11.4 of its 13.7 CPU-seconds in the tab's
  own process, which fits decoding AV1 without hardware help. yt-lite's 2.9 were 1.9 in the app,
  0.6 in the system's video decoder service and 0.4 in `localspeechrecognition`.
- **`localspeechrecognition`** is a system service that macOS starts for AVKit's player view;
  the app calls no speech API. It is counted against yt-lite. In yt-lite's worst run (8.41
  CPU-seconds, on the other video) it accounts for 2.5 of them.
- **Work that is in nobody's column.** While anything plays with sound, the system's audio and
  speech daemons used about 6 CPU-seconds per 30 s, and the window server 1.5 (yt-lite) to 4
  (browsers) more than at idle. Adding those gives roughly 10 CPU-seconds for yt-lite, 22 for
  Chrome and 18 for WebKit: seen that way the app costs about half as much as a browser, rather
  than a fifth (Chrome) or a third (WebKit).
- **Memory.** yt-lite's 198 MB is 123 MB in the app, 46 MB in the video decoder service and
  about 20 MB in the speech service. Chrome's 1,011 MB is about 500 MB in the tab, 230 MB in its
  GPU process and 100 MB in the browser process, with the rest in smaller helpers.

### From a click to the first frame

For the browsers: a click on a result in a loaded results page, or a watch link opened in a
newly started browser, until the first video frame is on screen. For yt-lite: the Rust resolver
turning the video id into a stream address, then `AVPlayer` opening it until its first frame,
both run outside the app.

| | First frame of anything | An ad came first | First frame of the video itself |
|---|---|---|---|
| yt-lite, resolver + `AVPlayer` (5 runs) | **600 ms** (574–615) | never | the same |
| Chrome, click on a result (5 runs) | **505 ms** (394–1,064) | in 0 of 5 | the same |
| WebKit, click on a result (5 runs) | **844 ms** (400–4,136) | in 2 of 5 | 564 ms (400–844) without an ad; 32 s and over 60 s with one |
| Chrome, watch link in a new browser (5 runs) | 2,034 ms (1,585–2,036) | in 5 of 5 | 17.3 s (17.2–47.6) in 3 runs; over 60 s in 2 |
| WebKit, watch link in a new browser (4 runs) | 1,263 ms (1,091–1,334) | in 4 of 4 | 26.4 s (16.6–38.4) |

- **Without an ad, youtube.com starts a video as fast as yt-lite or faster.** Chrome's median
  was 505 ms against 600 ms.
- **yt-lite's first frame is the roughest.** `AVPlayer` starts on the lowest HLS variant
  (426 × 240) and steps up to 1080p over the first seconds. Chrome's first frame was 640 × 360,
  WebKit's mostly 1920 × 1080.
- **yt-lite's 600 ms** is 209 ms resolving and 382 ms in `AVPlayer`. The resolver ran as a new
  process each time, with a new connection and a new signed-out session, which is the app's
  slow case. What the app's interface does between the click and the resolver is not included.
- **The practical difference is the ad.** When one played first, the video itself started
  17 seconds or more after the click, and in three runs not within a minute. Nothing was
  clicked in these runs, so skippable ads ran to their end.

### Size

The yt-lite Mac app is 11.6 MB on disk: the Rust core and the SwiftUI app in one executable
(9.1 MB stripped). That is the arm64 build; a universal build is about twice the size.
youtube.com installs nothing, but showing the results page for the first time meant downloading
4.0 MB of JavaScript in Chrome, 31 MB once unpacked.

## Android: yt-lite and the YouTube app

### What ran

- **Device:** the Android Emulator (37.2.12) on the same Mac: Pixel 9 profile, Android 16,
  arm64, 4 cores, 4 GB, graphics on the host GPU, no window.
- **yt-lite:** 0.1.0, the release APK installed with `adb`. Signed out, about ten channels
  subscribed inside the app, smart downloads kept from running during the pass.
- **YouTube:** 20.10.41, the copy the Google Play system image ships, signed out. It cannot be
  updated without signing in to the Play Store, so it is an old release.
- **How it was read:** over `adb` only, nothing installed on the device. Cold start is
  `am start -W` (time to the app's first frame), ten runs, the apps taking turns. Everything
  else comes from three sessions per app: start, wait 30 s, search for "rust programming
  language", fling through the results with the same scripted gestures, then play the same
  video ("Rust in 100 Seconds") full screen for a minute, measured from 25 s in. Memory is PSS
  over the app's processes, frames come from the system's frame statistics, and network is the
  kernel's byte count for the app. Each app played at its own default quality.

### Results

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="benchmarks/android-dark.svg">
  <img src="benchmarks/android-light.svg" width="760" alt="Bar chart. APK size: yt-lite 12.2 MB, YouTube app 133 MB. Cold start: 216 ms and 487 ms. Memory while playing: 69 MB and 392 MB. Janky frames while scrolling: 3.76 % and 2.00 %. Downloaded during 60 seconds of playback: 2.42 MB and 0.61 MB.">
</picture>

| | yt-lite 0.1.0 | YouTube 20.10.41 |
|---|---|---|
| APK size | **12.2 MB** | **133 MB** |
| Cold start to first frame (10 runs) | **216 ms** (197–242) | **487 ms** (475–508) |
| Memory 30 s after starting | **54 MB** (53–54) | **238 MB** (236–259) |
| Memory on the search results | **59 MB** (59–60) | **268 MB** (264–285) |
| Memory 60 s into a video | **69 MB** (68–70) | **392 MB** (389–417) |
| Janky frames in the same flings | **3.76 %** (3.52–3.93) | **2.00 %** (1.78–2.01) |
| Frame time, 50th / 90th / 99th percentile | 18 / 21 / 22 ms | 18 / 19 / 20 ms |
| Downloaded, start to idle | 0.07 MB (0.06–0.08) | 0.30 MB (0.25–0.75) |
| Downloaded, the search | 0.08 MB (0.07–0.08) | 0.63 MB (0.57–0.65) |
| Downloaded in 60 s of playback | **2.42 MB** | **0.61 MB** (0.45–0.61) |
| Downloaded, tap to the end of that minute | 6.83 MB | 2.49 MB (2.01–3.27) |
| The app's CPU time in 60 s of playback | 3.94 s (3.79–4.09) | 4.99 s (4.85–5.04) |
| The whole device's CPU time in those 60 s | 34.9 s (34.7–35.3) | 35.8 s (35.6–36.4) |
| Tap or link to the video playing | 1.7 s (1.2–1.8) | 8.3 s (1.5–10.0) |

Everything but cold start is three sessions per app. No run or session had to be left out.

- **Cold start** is the time to the app's first frame, not to content. yt-lite then shows its
  Subscriptions feed from its cache; YouTube shows a recommendations feed with a sponsored video
  playing on top, which is also inside its idle memory and bytes.
- **Scrolling.** YouTube is smoother: about half the janky frames, and 2 ms better at the 90th
  and 99th percentile. The gestures are the same but the lists are not: YouTube's has ads and
  goes on forever, yt-lite's is one page of results.
- **Data during playback.** yt-lite played VP9 at 1080p for the whole minute; YouTube played VP9
  at 720p when the minute began and 1080p when it ended. That explains part of the fourfold
  difference, and yt-lite reading further ahead probably the rest; they were not separated.
  yt-lite's Maximum quality setting didn't limit streamed playback on Android then, so a run at
  matched resolution wasn't possible. It does since 2026-11-25 (at 720p the video now decodes at
  1280 × 720), so `scripts/bench/android.sh --ytlite-720p` can do that run; it hasn't been done.
- **Playback CPU is a tie.** yt-lite's own processes used less, the rest of the device (mostly
  the media decoder service) used more with yt-lite, and the totals are within 3 %. The emulator
  also hands video decoding to the Mac, so this row says little about a phone.
- **Tap to video** compares a tap inside yt-lite with a watch link sent to YouTube from outside.
  One YouTube session showed an ad first, and one took 8 s for a reason the harness could not
  see.
- **Storage.** yt-lite's data on the device was 1.4 GB, nearly all of it nine videos that smart
  downloads (on by default, 5 GB budget) fetched in a trial session before the pass. YouTube's
  data and cache were 87 MB. Smart downloads were held off during the pass, so their network and
  CPU cost is in none of the figures above.
- **Not in the memory figures,** for either app: GPU memory (the emulator reports none) and the
  memory of the system's media decoder service.

## iPhone and iPad

Not measured: YouTube's app cannot be installed in the iOS Simulator, and there was no device to
test on. The one figure available is the download size. The App Store lists YouTube's iPhone app
at 398.6 MB (version 21.45.4, on 2026-11-14). yt-lite's iPhone app has not been through the App
Store, so there is no like-for-like figure; its debug build for the simulator is 15 MB.

## Reading these numbers

They compare a small client with a full one, and that is most of the story. yt-lite has no
comments, no recommendations beside the player, no live chat, no ads and no account menus, so it
has less to download, run and keep in memory. The numbers say what that costs or saves on one
machine on one day. They are not a claim that the same work is being done faster.

Things that affect how far the numbers carry:

- **Few runs.** Three runs for memory and CPU, five for timings, ten for Android cold starts. A
  difference smaller than the range in brackets means nothing.
- **Each client got a different codec.** On the Mac at 1080p, yt-lite played H.264 (it plays
  YouTube's HLS stream, and `AVPlayer` picks the H.264 variants), Chrome AV1 and WebKit VP9. This Mac has no hardware AV1
  decoder (those arrived with the M3), so Chrome most likely decoded on the CPU: 9.6 to 11.4 of
  its 13.7 CPU-seconds were in the tab's own process. On a newer Mac Chrome would probably do
  better. This is what each client gets by default, but it is not the same work.
- **Ads.** Signed-out youtube.com and the YouTube app often played an ad before the video.
  Playback is measured after the ad, with the video itself playing. The time-to-first-frame
  table gives both the first frame of anything and the first frame of the video.
- **A browser is more than a tab.** The browser figures are for a fresh browser with one tab,
  because that is what it takes to watch a video from nothing. If the browser is open anyway,
  the extra cost of a YouTube tab is lower; the tables give the tab's own process too.
- **Not Safari, and not your Chrome.** The WebKit figures come from a bare window around the
  system WebKit: Safari's engine without Safari's interface, extensions or content blockers.
  Chrome is Chrome for Testing with a new profile, driven over the DevTools protocol.
  youtube.com notices that and stops playback after about 40 seconds, so Chrome's playback is
  measured over the first 30 seconds only. The scripts do not hide the automation from YouTube.
- **Different lists.** The app opens on its Subscriptions feed (90 videos from six channels);
  the browsers open a search results page, because signed-out youtube.com has no videos on its
  home page. Both are a scrolling list of thumbnails and titles, but not the same list.
- **Different player sizes.** yt-lite's player window was 1280 × 720 points; the web player was
  996 × 588 in a 1440 × 900 window. yt-lite was drawing more pixels.
- **The app is measured from outside.** It has no instrumentation, so its timings are things
  another process can see: its window appearing, rows arriving in its database. Its time to
  first frame is the Rust resolver and an `AVPlayer` set up like the app's, run outside the
  app; the work the app's interface does between the click and the resolver is not in it.
- **The machine was not idle.** It was running the tool that drove the benchmark, and macOS's
  own background work: the "idle" machine used 1.1 to 1.7 cores' worth of CPU. CPU time and
  memory are read per process, so they are insulated from that; timings are less so. Runs taken
  while something else loaded the machine (a 1-minute load average above 8) are not counted.
- **Energy is not battery life.** "Energy" is what the kernel bills to the processes for CPU
  work. The display, the GPU and the media hardware are not in it.
- **The benchmark build** of the Mac app is the Release configuration at commit `dc13ed9`,
  arm64 only, ad-hoc signed, with two differences from a normal build: it keeps its sign-in
  under a different keychain name (so it cannot pick up a real Google sign-in on the test
  machine), and the launch arguments that open a section and play a video are compiled in.
- **Android ran in an emulator**, with the YouTube app that the system image ships (20.10.41,
  which cannot be updated without signing in to the Play Store). See
  [the Android section](#android-yt-lite-and-the-youtube-app).

## Not measured

- **YouTube's iPhone and iPad apps,** beyond the download size above.
- **A real phone.** The Android numbers are for comparing the two apps on one emulator, not for
  predicting either on hardware.
- **Safari itself, a signed-in session, YouTube Premium, an ad blocker, 4K or HDR, battery
  drain, long sessions.**
- **The Linux and Windows apps.**

## Running it yourself

```sh
scripts/bench/build.sh        # once: the Mac app, the resolver, the Swift helpers
scripts/bench/run-all.sh      # the Mac pass: about an hour, plays videos with sound
scripts/bench/android.sh      # the Android pass: about 35 minutes, boots the emulator
node scripts/bench/report.mjs # medians and ranges of everything in docs/benchmarks/data
scripts/bench/charts.py       # redraws the charts on this page
```

Read the header of each script first. Two things to know:

- `build.sh` needs `BENCH_APP_SRC`. The Mac app keeps its Google sign-in in the login keychain
  under a fixed name, so on a Mac where yt-lite has been signed in, any build of it starts
  signed in. The benchmark has to run signed out, so it builds from a copy of the repository
  with that one name changed. The script's header explains how.
- Both passes refuse to start when the machine is busy (load average above 4), and need it left
  alone while they run: windows uncovered, display on, mains power.

`run-all.sh --dry` and `android.sh --dry` do one run of everything in about 20 and 12 minutes
and write to a scratch folder, to check that the harness works before a real pass.
