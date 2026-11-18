#!/bin/bash
# run-all.sh: the whole desktop benchmark in one command: yt-lite's Mac app against
# youtube.com in Chrome and in WebKit, same machine, same network, same video.
#
# What it runs, in order (each step writes one JSON file, see the script named):
#   baseline.mjs   60 s of the idle machine, before and after
#   app.mjs        yt-lite: setup, browse (cold, warm), playback, install size
#   app-ttff.mjs   yt-lite: resolver + AVPlayer time to first frame
#   web.mjs        Chrome, then WebKit: browse, playback, cold and click time to first frame
#   report.mjs     prints the medians / ranges of everything that was written
# Playback is measured twice for every subject: the steady window (20 s into the video, 60 s
# long) and an "early" window (4 s in, 30 s long). The early one exists because youtube.com
# stops playback after about 40 s in a Chrome that is under DevTools-protocol control (see
# web.mjs), so Chrome's steady runs come out invalid; the early window is the one all three
# subjects can be compared on.
#
# How to run:
#   scripts/bench/build.sh                 # once (see its header: BENCH_APP_SRC)
#   scripts/bench/run-all.sh               # official pass: about an hour, results in
#                                          # docs/benchmarks/data/, marked "official": true
#   scripts/bench/run-all.sh --dry         # one run of everything, results in
#                                          # $BENCH_SCRATCH/dry-run/, about 20 minutes
#   scripts/bench/run-all.sh app chrome    # only some subjects (app, chrome, webkit)
#
# Every run is checked as it is recorded and kept but not counted ("invalid") when its
# window was covered, an ad or a player error fell inside it, playback paused, or the machine
# was busy (the load rule in lib/common.mjs). To redo only those, once the machine is quiet:
#   node scripts/bench/web.mjs --browser webkit --scenario playback --rerun invalid
# (app.mjs and app-ttff.mjs take --rerun too; the replaced runs stay in the file under
# "superseded_runs"). The result files hold no local paths (lib/scrub.mjs).
#
# Settings (environment): BENCH_SCRATCH (build products, temporary profiles),
# BENCH_TIMING_RUNS (default 5), BENCH_LOAD_RUNS (memory / CPU scenarios, default 3),
# BENCH_VIDEO (play this video id on the web instead of the one the app played),
# BENCH_FORCE=1 (run an official pass although the load average is above 4),
# BENCH_CHROME_STEADY=0 (skip Chrome's 60 s playback window, which youtube.com cuts short).
#
# Before an official pass: quit other apps, plug in power, leave the display on and the
# windows it opens uncovered, and do not touch the machine. Videos play with sound. The
# script keeps the display awake (caffeinate) and refuses to call a pass official when the
# machine is busy. It never signs in anywhere; a bot check on youtube.com stops the web steps.
set -u

BENCH_DIR="$(cd "$(dirname "$0")" && pwd)"
export BENCH_SCRATCH="${BENCH_SCRATCH:-${TMPDIR:-/tmp}/yt-lite-bench}"
TIMING_RUNS="${BENCH_TIMING_RUNS:-5}"
LOAD_RUNS="${BENCH_LOAD_RUNS:-3}"
DRY=0
SUBJECTS=()
for arg in "$@"; do
  case "$arg" in
    --dry) DRY=1 ;;
    app|chrome|webkit) SUBJECTS+=("$arg") ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done
[ ${#SUBJECTS[@]} -eq 0 ] && SUBJECTS=(app chrome webkit)
want() { [[ " ${SUBJECTS[*]} " == *" $1 "* ]]; }

if [ "$DRY" = 1 ]; then
  TIMING_RUNS=1; LOAD_RUNS=1
  export BENCH_OUT="${BENCH_OUT:-$BENCH_SCRATCH/dry-run}"
else
  export BENCH_OFFICIAL=1
  # A loaded machine makes every number meaningless.
  load=$(sysctl -n vm.loadavg | awk '{print $2}')
  if [ "${BENCH_FORCE:-0}" != 1 ] && awk -v l="$load" 'BEGIN { exit !(l > 4) }'; then
    echo "load average is $load: the machine is busy. Not running an official pass." >&2
    echo "(use --dry to exercise the harness anyway, or BENCH_FORCE=1 to overrule)" >&2
    exit 1
  fi
  if ! pmset -g batt | grep -q "AC Power"; then
    echo "warning: on battery power; results will be recorded as such" >&2
  fi
fi
mkdir -p "$BENCH_SCRATCH"
LOG="$BENCH_SCRATCH/run-all-$(date +%Y%m%d-%H%M%S).log"
echo "results: ${BENCH_OUT:-$BENCH_DIR/../../docs/benchmarks/data}   log: $LOG"

caffeinate -dimsu -w $$ &
step() {
  echo "==> $*" | tee -a "$LOG"
  "$@" 2>&1 | tee -a "$LOG"
  local rc=${PIPESTATUS[0]}
  [ "$rc" -ne 0 ] && echo "    (exit $rc)" | tee -a "$LOG"
  return "$rc"
}
N() { node "$BENCH_DIR/$1" "${@:2}"; }

step N baseline.mjs --label before

if want app; then
  rm -f "$BENCH_SCRATCH"/video-id.txt "$BENCH_SCRATCH"/video-ids*.txt "$BENCH_SCRATCH"/avplayer-describe-*.json   # from an earlier pass
  step N app.mjs --scenario setup || { echo "app setup failed; skipping the app" | tee -a "$LOG"; SUBJECTS=("${SUBJECTS[@]/app}"); }
fi
if want app; then
  step N app.mjs --scenario size
  step N app.mjs --scenario browse --state cold --runs "$LOAD_RUNS"
  step N app.mjs --scenario browse --state warm --runs "$LOAD_RUNS"
  step N app.mjs --scenario playback --runs "$LOAD_RUNS"
  step N app.mjs --scenario playback --runs "$LOAD_RUNS" --settle 4 --window 30 --tag early
  step N app-ttff.mjs --runs "$TIMING_RUNS" --describe ${BENCH_VIDEO:+--video "$BENCH_VIDEO"}
fi

VIDEO=()
[ -n "${BENCH_VIDEO:-}" ] && VIDEO=(--video "$BENCH_VIDEO")
for browser in chrome webkit; do
  want "$browser" || continue
  step N web.mjs --browser "$browser" --scenario browse --runs "$TIMING_RUNS"
  rc=$?
  if [ "$rc" = 3 ]; then echo "youtube.com showed a bot check: stopping the web steps." | tee -a "$LOG"; break; fi
  [ "$browser" = chrome ] && step N web.mjs --browser chrome --scenario browse --state warm --runs "$LOAD_RUNS"
  if [ "$browser" = chrome ] && [ "${BENCH_CHROME_STEADY:-1}" = 0 ]; then
    echo "==> skipping Chrome's steady playback window (BENCH_CHROME_STEADY=0)" | tee -a "$LOG"
  else
    step N web.mjs --browser "$browser" --scenario playback --runs "$LOAD_RUNS" ${VIDEO[@]+"${VIDEO[@]}"}
    [ $? = 3 ] && { echo "bot check: stopping the web steps." | tee -a "$LOG"; break; }
  fi
  step N web.mjs --browser "$browser" --scenario playback --runs "$LOAD_RUNS" --settle 4 --window 30 --tag early ${VIDEO[@]+"${VIDEO[@]}"}
  [ $? = 3 ] && { echo "bot check: stopping the web steps." | tee -a "$LOG"; break; }
  step N web.mjs --browser "$browser" --scenario ttff-cold --runs "$TIMING_RUNS" ${VIDEO[@]+"${VIDEO[@]}"}
  [ $? = 3 ] && { echo "bot check: stopping the web steps." | tee -a "$LOG"; break; }
  step N web.mjs --browser "$browser" --scenario ttff-click --runs "$TIMING_RUNS" ${VIDEO[@]+"${VIDEO[@]}"}
  [ $? = 3 ] && { echo "bot check: stopping the web steps." | tee -a "$LOG"; break; }
done

step N baseline.mjs --label after
step N report.mjs
echo "done. log: $LOG"
