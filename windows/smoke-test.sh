#!/usr/bin/env bash
# Builds the core for this Mac or Linux machine, generates the C# bindings,
# builds YtLite.Core and runs the smoke test against the real library.
# (The WinUI app itself only builds on Windows: scripts/build-windows.ps1.)
#   windows/smoke-test.sh             offline checks
#   windows/smoke-test.sh --network   also Search, a channel page and a stream
set -euo pipefail
cd "$(dirname "$0")/.."

BINDGEN_TAG="v0.12.0+v0.32.0"
TOOLS=target/tools/uniffi-bindgen-cs
BINDGEN="$TOOLS/bin/uniffi-bindgen-cs"
DOTNET="${DOTNET:-$(command -v dotnet || echo /usr/local/share/dotnet/dotnet)}"

if [[ ! -x "$BINDGEN" ]] || [[ "$("$BINDGEN" --version)" != *"${BINDGEN_TAG#v}"* ]]; then
  echo "==> Installing uniffi-bindgen-cs $BINDGEN_TAG into $TOOLS"
  cargo install uniffi-bindgen-cs --locked --root "$TOOLS" \
    --git https://github.com/NordSecurity/uniffi-bindgen-cs --tag "$BINDGEN_TAG"
fi

echo "==> Building the core (yt-lite-ffi, feature desktop)"
cargo build -p yt-lite-ffi --features desktop

case "$(uname -s)" in
  Darwin) LIB=target/debug/libyt_lite_ffi.dylib ;;
  *) LIB=target/debug/libyt_lite_ffi.so ;;
esac
RID="$("$DOTNET" --info | awk '/^ *RID:/ { print $2; exit }')"

echo "==> Generating C# bindings"
"$BINDGEN" --library "$LIB" --config windows/uniffi.toml --out-dir windows/YtLite.Core/Generated --no-format
mkdir -p "windows/native/$RID"
cp "$LIB" "windows/native/$RID/"

echo "==> Smoke test ($RID)"
"$DOTNET" run --project windows/YtLite.SmokeTest -- "$@"
