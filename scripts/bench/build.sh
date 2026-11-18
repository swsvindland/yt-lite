#!/bin/bash
# build.sh: builds everything the desktop benchmark runs. Measures nothing.
#
#   1. The yt-lite Mac app, optimized (Release), under its own bundle id local.ytlite.bench,
#      so it gets its own sandbox container (~/Library/Containers/local.ytlite.bench) and
#      never touches a real install's data. Ad-hoc signed, iCloud off, arm64 only (the
#      project's Release configuration is universal; the benchmark runs the arm64 slice).
#      The DEBUG Swift condition is added only to compile in the app's launch hooks
#      (-ScreenshotSection, -ScreenshotPlayFirst); optimization settings stay Release's.
#   2. The Rust resolver example (crates/core/examples/resolve.rs), release profile.
#   3. The Swift helpers: avplayer-ttff, webkit-host, winlist.
#
# WARNING, read before building the app: the Mac app keeps its Google sign-in in the login
# keychain under the fixed service name "yt-lite" (crates/ffi), whatever its bundle id. On a
# Mac where yt-lite has ever been signed in, a build of the repo tree therefore starts
# signed in (no prompt) and imports that account's subscriptions. The benchmark must run
# signed out with only the seeded channels, so the app step needs BENCH_APP_SRC: a source
# tree to build from. Point it at a copy of the repository whose only change is that
# keyring service name (with its own ios/Generated/YtLiteCore.xcframework), or, on a Mac
# that has never signed in to yt-lite, at the repository itself. app.mjs checks the app's
# database after launch and refuses to measure if it holds anything but the seeded channels.
#
#   BENCH_APP_SRC=/path/to/source-tree BENCH_SCRATCH=/some/dir scripts/bench/build.sh [app|resolver|helpers ...]
#   BENCH_APP_NOTE="a copy of the repository at <commit> with the keyring service renamed"
#       optional: how the result files should describe that source tree (they never hold
#       local paths; without a note they say "the repository" or "a copy outside it")
#
# Default steps: all three. Products land in $BENCH_SCRATCH (default: $TMPDIR/yt-lite-bench):
# DerivedData/ and bin/. The source tree needs scripts/build-apple.sh run in it first.
set -euo pipefail

BENCH_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$BENCH_DIR/../.." && pwd)"
SCRATCH="${BENCH_SCRATCH:-${TMPDIR:-/tmp}/yt-lite-bench}"
mkdir -p "$SCRATCH/bin"
what=("$@")
[ ${#what[@]} -eq 0 ] && what=(app resolver helpers)

for step in "${what[@]}"; do
  case "$step" in
    app)
      src="${BENCH_APP_SRC:?set BENCH_APP_SRC to the source tree to build the app from (see the warning at the top of this script)}"
      [ -d "$src/ios/YtLite.xcodeproj" ] || { echo "no ios/YtLite.xcodeproj in $src" >&2; exit 2; }
      echo "==> yt-lite Mac app (Release, local.ytlite.bench) from $src"
      xcodebuild -project "$src/ios/YtLite.xcodeproj" -scheme YtLite -configuration Release \
        -destination 'platform=macOS,arch=arm64' -derivedDataPath "$SCRATCH/DerivedData" \
        ARCHS=arm64 ONLY_ACTIVE_ARCH=YES \
        YTLITE_BUNDLE_ID=local.ytlite.bench YTLITE_ICLOUD=NO DEVELOPMENT_TEAM= \
        CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual \
        'SWIFT_ACTIVE_COMPILATION_CONDITIONS=DEBUG $(YTLITE_SWIFT_CONDITIONS_$(YTLITE_ICLOUD))' \
        build > "$SCRATCH/xcodebuild.log" 2>&1 || { tail -40 "$SCRATCH/xcodebuild.log"; exit 1; }
      tail -3 "$SCRATCH/xcodebuild.log"
      ls -d "$SCRATCH"/DerivedData/Build/Products/Release/*.app
      echo "$src" > "$SCRATCH/app-source.txt"
      # How the result files describe the source tree (they must not hold local paths).
      if [ -n "${BENCH_APP_NOTE:-}" ]; then echo "$BENCH_APP_NOTE" > "$SCRATCH/app-source-note.txt"; else rm -f "$SCRATCH/app-source-note.txt"; fi
      ;;
    resolver)
      echo "==> resolver example (cargo, release)"
      (cd "$REPO" && cargo build --release -p yt-lite-core --example resolve)
      cp "$REPO/target/release/examples/resolve" "$SCRATCH/bin/resolve"
      ;;
    helpers)
      echo "==> Swift helpers"
      for name in avplayer-ttff webkit-host winlist; do
        [ -f "$BENCH_DIR/$name.swift" ] || continue
        swiftc -O -o "$SCRATCH/bin/$name" "$BENCH_DIR/$name.swift"
        echo "    $SCRATCH/bin/$name"
      done
      ;;
    *) echo "unknown step: $step" >&2; exit 2 ;;
  esac
done
echo "BUILD_OK"
