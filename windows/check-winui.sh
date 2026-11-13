#!/usr/bin/env bash
# Checks the WinUI app as far as macOS or Linux can (the app itself only
# builds on Windows):
#   1. its C# type-checks against the Windows App SDK reference assemblies,
#      with stubs standing in for what the XAML compiler generates
#      (tools/xaml_stubs.py; event handler signatures included);
#   2. its XAML: element attributes, property elements, x:Bind paths and
#      function bindings, TwoWay setters, Style setters, template setter
#      targets and StaticResource keys (tools/XamlCheck).
# Run windows/smoke-test.sh first: it generates the C# bindings.
set -euo pipefail
cd "$(dirname "$0")"

DOTNET="${DOTNET:-$(command -v dotnet || echo /usr/local/share/dotnet/dotnet)}"
if [[ ! -f YtLite.Core/Generated/yt_lite_ffi.cs ]]; then
  echo "No C# bindings yet: run windows/smoke-test.sh first." >&2
  exit 1
fi

echo "==> Stubs for the XAML compiler's output"
mkdir -p tools/WinUiCheck/obj
python3 -I tools/xaml_stubs.py YtLite tools/WinUiCheck/obj/XamlStubs.g.cs

echo "==> Type-checking windows/YtLite against the Windows App SDK"
"$DOTNET" build tools/WinUiCheck -v q -nologo

echo "==> Checking the XAML"
"$DOTNET" run --project tools/XamlCheck -v q -- \
  tools/WinUiCheck/bin/x64/Debug/net10.0-windows10.0.26100.0/win-x64 YtLite
