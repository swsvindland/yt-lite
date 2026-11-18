#!/bin/bash
# android.sh: yt-lite's Android app against the official YouTube app, both on the same
# emulator, same network, same search and same video. adb only: no root, nothing extra
# installed on the device, no sign-in anywhere.
#
# What it measures, per package (android_bench.py does the measuring; one JSON file each,
# android-yt-lite.json and android-youtube.json, with every sample):
#   A  install footprint   APK size(s) on the device, code / data / cache (dumpsys diskstats)
#   B  cold start          am force-stop, am start -W: TotalTime and WaitTime, 10 runs,
#                          the two apps taking turns (plus one uncounted launch each first)
#   C  memory              dumpsys meminfo, PSS and RSS summed over the package's processes:
#                          30 s after a cold start, on the search results, 60 s into the video
#   D  scrolling           dumpsys gfxinfo after the same flings over the search results:
#                          janky frames, 50/90/95/99th percentile frame times
#   E  network             bytes per app UID (the kernel's counters, via dumpsys netstats):
#                          cold start to idle, the search, the playback window
#   F  playback cost       60 s of the same video (from 25 s in), full screen, landscape:
#                          CPU time of the app's processes and of every other process, the
#                          decoder and decoded size each app used, the time from the tap or
#                          link to the video starting, ads before it; 60 s of the idle device
#                          before and after for comparison. Each app at its own default
#                          quality (they differ; the result says what each one decoded).
#   C to F run as one session per app (start, idle, search, flings, playback), 3 sessions each.
#
# How to run:
#   scripts/bench/android.sh           # official pass, about 35 minutes: boots the AVD if it
#                                      # is not running, writes docs/benchmarks/data/android-*.json
#                                      # marked "official": true, shuts the AVD down again
#   scripts/bench/android.sh --dry     # one run of everything, results in
#                                      # $BENCH_SCRATCH/dry-run/, about 12 minutes
#   scripts/bench/android.sh --dry --only start local.ytlite.android
#                                      # some scenarios (footprint, start, load), some packages
#   scripts/bench/android.sh --ytlite-720p
#                                      # also play the video in yt-lite with Maximum quality set
#                                      # to 720p, as "playback_720p". Pointless until that setting
#                                      # limits streamed playback (it did not when this was
#                                      # written: playback_720p.video says what was decoded)
#   --keep                             # leave the emulator running afterwards
#   node scripts/bench/report.mjs      # prints the medians and ranges of what was written
#
# Needs: the AVD (BENCH_AVD, default ytlite_shots) with the release build of yt-lite
# installed (cd android && ./gradlew assembleRelease, adb install -r) and a few channels
# subscribed, and YouTube as the system image ships it. Any other package can be passed
# too; without a driver in android_bench.py it gets A, B and the idle part of C and E.
#
# Settings (environment): BENCH_SCRATCH (screenshots of every step, logs), BENCH_OUT,
# BENCH_AVD, ANDROID_SERIAL (use this device instead of the AVD), BENCH_ANDROID_START_RUNS
# (default 10), BENCH_LOAD_RUNS (default 3), BENCH_QUERY (the search), BENCH_VIDEO +
# BENCH_VIDEO_TITLE (the video, at least 2 minutes long: YouTube gets the id as a watch
# link, yt-lite plays the title from its History, or finds it by searching the first time).
#
# Before an official pass: quit other work on the Mac (the script refuses when the load
# average is over 4 or xcodebuild is running) and leave it alone. The emulator runs without
# a window. The host's load average is recorded with every run: a cold start or a session
# taken above 8 is kept but not counted and repeated once, like a session in which a step
# failed or an ad got into the playback window ("validity" in the result files).
#
# What the numbers are not: see "caveats" in every result file. In short: an emulator, not a
# phone; first frame, not first content; YouTube signed out, with ads, in the old version
# the image ships; and playback CPU on an emulator is indicative only.
set -u

BENCH_DIR="$(cd "$(dirname "$0")" && pwd)"
export BENCH_SCRATCH="${BENCH_SCRATCH:-${TMPDIR:-/tmp}/yt-lite-bench}"
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
export ADB="${ADB:-$SDK/platform-tools/adb}"
AVD="${BENCH_AVD:-ytlite_shots}"

DRY=0
KEEP=0
ARGS=()
for arg in "$@"; do
  case "$arg" in
    --dry) DRY=1; ARGS+=(--dry) ;;
    --keep) KEEP=1 ;;   # leave the emulator running afterwards
    *) ARGS+=("$arg") ;;
  esac
done

if [ "$DRY" = 1 ]; then
  export BENCH_OUT="${BENCH_OUT:-$BENCH_SCRATCH/dry-run}"
else
  export BENCH_OFFICIAL=1
  # A loaded host makes every number meaningless: the emulator's CPUs are host threads.
  load=$(sysctl -n vm.loadavg | awk '{print $2}')
  if awk -v l="$load" 'BEGIN { exit !(l > 4) }'; then
    echo "load average is $load: the machine is busy. Not running an official pass." >&2
    echo "(use --dry to exercise the harness anyway)" >&2
    exit 1
  fi
  if pgrep -x xcodebuild >/dev/null || pgrep -f 'xctest|XCTRunner' >/dev/null; then
    echo "xcodebuild or a simulator test runner is active. Not running an official pass." >&2
    exit 1
  fi
fi
mkdir -p "$BENCH_SCRATCH"
LOG="$BENCH_SCRATCH/android-$(date +%Y%m%d-%H%M%S).log"

# The running emulator that is this AVD, if any.
find_avd() {
  local serial
  for serial in $("$ADB" devices | awk '$2 == "device" && $1 ~ /^emulator-/ { print $1 }'); do
    if [ "$("$ADB" -s "$serial" emu avd name 2>/dev/null | head -1 | tr -d '\r')" = "$AVD" ]; then
      echo "$serial"
      return 0
    fi
  done
  return 1
}

BOOTED=0
if [ -z "${ANDROID_SERIAL:-}" ]; then
  ANDROID_SERIAL="$(find_avd)"
  if [ -z "$ANDROID_SERIAL" ]; then
    echo "booting $AVD (headless)" | tee -a "$LOG"
    "$SDK/emulator/emulator" -avd "$AVD" -no-snapshot-save -no-boot-anim -no-window -no-audio -gpu host \
      >"$BENCH_SCRATCH/android-emulator.log" 2>&1 &
    EMULATOR_PID=$!
    BOOTED=1
    for _ in $(seq 1 100); do
      sleep 3
      ANDROID_SERIAL="$(find_avd)"
      [ -n "$ANDROID_SERIAL" ] && [ "$("$ADB" -s "$ANDROID_SERIAL" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break
    done
    if [ -z "$ANDROID_SERIAL" ]; then
      echo "the emulator did not come up; see $BENCH_SCRATCH/android-emulator.log" >&2
      exit 1
    fi
    sleep 45   # first minute after boot: the system is still starting things
  fi
fi
export ANDROID_SERIAL
echo "device: $ANDROID_SERIAL   results: ${BENCH_OUT:-$BENCH_DIR/../../docs/benchmarks/data}   log: $LOG"

caffeinate -dimsu -w $$ &
python3 "$BENCH_DIR/android_bench.py" ${ARGS[@]+"${ARGS[@]}"} 2>&1 | tee -a "$LOG"
rc=${PIPESTATUS[0]}

if [ "$BOOTED" = 1 ] && [ "$KEEP" = 0 ]; then
  "$ADB" -s "$ANDROID_SERIAL" shell sync
  "$ADB" -s "$ANDROID_SERIAL" emu kill >/dev/null 2>&1
  wait "$EMULATOR_PID" 2>/dev/null
fi
echo "done (exit $rc). log: $LOG"
exit "$rc"
