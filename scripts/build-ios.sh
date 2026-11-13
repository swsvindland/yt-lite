#!/usr/bin/env bash
# The old name of scripts/build-apple.sh, which now builds the core for every Apple platform
# (iPhone/iPad, Mac, Vision Pro). YT_LITE_APPLE_PLATFORMS=ios builds just the iPhone slices.
exec "$(dirname "$0")/build-apple.sh" "$@"
