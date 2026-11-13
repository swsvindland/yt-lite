<#
.SYNOPSIS
    Builds yt-lite for Windows: the Rust core (yt_lite_ffi.dll), its C#
    bindings, and the WinUI 3 app in windows\YtLite.

.DESCRIPTION
    Needs Rust (rustup, MSVC toolchain), Visual Studio Build Tools with the
    C++ workload, and the .NET 10 SDK. See docs\windows.md.

    Steps:
      1. cargo build -p yt-lite-ffi --features desktop  -> yt_lite_ffi.dll
      2. uniffi-bindgen-cs (installed into target\tools once)
                                                        -> windows\YtLite.Core\Generated\yt_lite_ffi.cs
      3. windows\YtLite\Secrets.cs from your Google OAuth client, if it finds one
      4. Inter and Space Grotesk into windows\YtLite\Assets\Fonts (optional)
      5. the smoke test (the C# bindings calling the real DLL)
      6. dotnet publish                                  -> windows\publish\<rid>\YtLite.exe

    The output folder is self-contained (the .NET runtime and the Windows App
    SDK are inside): run YtLite.exe from it, or copy the folder anywhere.

.PARAMETER Platform
    x64 (default) or ARM64.

.PARAMETER Configuration
    Release (default) or Debug.

.PARAMETER Run
    Start the app when the build is done.

.PARAMETER SkipFonts
    Don't download the fonts (the app falls back to Segoe UI Variable).

.PARAMETER SkipSmokeTest
    Don't run the bindings smoke test.

.EXAMPLE
    .\scripts\build-windows.ps1 -Run

.EXAMPLE
    .\scripts\build-windows.ps1 -Platform ARM64
#>
[CmdletBinding()]
param(
    [ValidateSet('x64', 'ARM64')]
    [string]$Platform = 'x64',
    [ValidateSet('Release', 'Debug')]
    [string]$Configuration = 'Release',
    [switch]$Run,
    [switch]$SkipFonts,
    [switch]$SkipSmokeTest
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location $Root

# uniffi-bindgen-cs releases are tagged <its version>+<the UniFFI version it
# targets>; this one matches crates/ffi's uniffi = "0.32".
$BindgenTag = 'v0.12.0+v0.32.0'
$Triple = @{ x64 = 'x86_64-pc-windows-msvc'; ARM64 = 'aarch64-pc-windows-msvc' }[$Platform]
$Rid = @{ x64 = 'win-x64'; ARM64 = 'win-arm64' }[$Platform]

function Write-Step([string]$Message) {
    Write-Host "==> $Message" -ForegroundColor Cyan
}

# Runs a native command and stops the script if it fails.
function Invoke-Native([scriptblock]$Command) {
    & $Command
    if ($LASTEXITCODE -ne 0) {
        throw "Failed (exit code $LASTEXITCODE): $Command"
    }
}

function ConvertTo-CSharpString([string]$Value) {
    '"' + ($Value -replace '\\', '\\' -replace '"', '\"') + '"'
}

# [google] client_id / client_secret from a config.toml (the GPUI app's, or yt-lite's).
function Read-GoogleClient([string]$Path) {
    if (-not $Path -or -not (Test-Path -LiteralPath $Path)) {
        return $null
    }
    $text = Get-Content -Raw -LiteralPath $Path
    $section = [regex]::Match($text, '(?ms)^\[google\][^\r\n]*\r?\n(.*?)(?=^\[|\z)').Groups[1].Value
    $id = [regex]::Match($section, '(?m)^\s*client_id\s*=\s*"([^"]*)"').Groups[1].Value
    $secret = [regex]::Match($section, '(?m)^\s*client_secret\s*=\s*"([^"]*)"').Groups[1].Value
    if (-not $id) {
        return $null
    }
    @{ Id = $id; Secret = $secret; From = $Path }
}

# 0. Tools ---------------------------------------------------------------

foreach ($tool in 'cargo', 'rustup', 'dotnet') {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        throw "$tool isn't on PATH. See docs\windows.md for what to install."
    }
}
$dotnetVersion = (& dotnet --version).Trim()
if ([int]($dotnetVersion.Split('.')[0]) -lt 10) {
    throw "The .NET 10 SDK is needed (found $dotnetVersion). winget install Microsoft.DotNet.SDK.10"
}
Write-Step "Rust target $Triple"
Invoke-Native { rustup target add $Triple }

# 1. The core ------------------------------------------------------------

Write-Step "Building the Rust core ($Triple, $Configuration)"
$cargoProfile = if ($Configuration -eq 'Release') { 'release' } else { 'dev' }
$profileDir = if ($Configuration -eq 'Release') { 'release' } else { 'debug' }
# The core runs inside the app's process: a panic must reach C# as an
# exception (UniFFI catches it) instead of killing the app, as on the phones.
$env:CARGO_PROFILE_RELEASE_PANIC = 'unwind'
Invoke-Native { cargo build -p yt-lite-ffi --features desktop --target $Triple --profile $cargoProfile }
$Dll = Join-Path $Root "target\$Triple\$profileDir\yt_lite_ffi.dll"
if (-not (Test-Path $Dll)) {
    throw "cargo didn't produce $Dll"
}

$Native = Join-Path $Root "windows\native\$Rid"
New-Item -ItemType Directory -Force -Path $Native | Out-Null
Copy-Item $Dll $Native -Force
$Pdb = [IO.Path]::ChangeExtension($Dll, '.pdb')
if (Test-Path $Pdb) {
    Copy-Item $Pdb $Native -Force
}

# 2. C# bindings ---------------------------------------------------------

$Tools = Join-Path $Root 'target\tools\uniffi-bindgen-cs'
$Bindgen = Join-Path $Tools 'bin\uniffi-bindgen-cs.exe'
$installed = if (Test-Path $Bindgen) { (& $Bindgen --version) -join ' ' } else { '' }
if ($installed -notlike "*$($BindgenTag.TrimStart('v'))*") {
    Write-Step "Installing uniffi-bindgen-cs $BindgenTag into target\tools"
    Invoke-Native {
        cargo install uniffi-bindgen-cs --locked --root $Tools `
            --git https://github.com/NordSecurity/uniffi-bindgen-cs --tag $BindgenTag
    }
}

Write-Step 'Generating C# bindings'
$Generated = Join-Path $Root 'windows\YtLite.Core\Generated'
Invoke-Native { & $Bindgen --library $Dll --config windows\uniffi.toml --out-dir $Generated --no-format }

# 3. Google OAuth client -------------------------------------------------

Write-Step 'Google OAuth client'
$client = $null
if ($env:YT_LITE_GOOGLE_CLIENT_ID) {
    $client = @{ Id = $env:YT_LITE_GOOGLE_CLIENT_ID; Secret = "$env:YT_LITE_GOOGLE_CLIENT_SECRET"; From = 'YT_LITE_GOOGLE_CLIENT_ID' }
}
$configs = @($env:YT_LITE_CONFIG, "$env:APPDATA\yt-lite\config\config.toml", "$env:LOCALAPPDATA\yt-lite\config.toml")
foreach ($config in $configs) {
    if (-not $client) {
        $client = Read-GoogleClient $config
    }
}
$secrets = @(
    '// Generated by scripts/build-windows.ps1 (gitignored). Do not commit.'
    'namespace YtLite;'
    ''
    'internal static partial class Secrets'
    '{'
)
if ($client) {
    $secrets += @(
        '    static partial void Load(ref string clientId, ref string clientSecret)'
        '    {'
        "        clientId = $(ConvertTo-CSharpString $client.Id);"
        "        clientSecret = $(ConvertTo-CSharpString $client.Secret);"
        '    }'
    )
    Write-Host "    from $($client.From)"
}
else {
    Write-Host '    none found: the app reads [google] from %LOCALAPPDATA%\yt-lite\config.toml (Subscriptions sign-in is off without one)'
}
$secrets += '}'
Set-Content -Path (Join-Path $Root 'windows\YtLite\Secrets.cs') -Value $secrets -Encoding utf8

# 4. Fonts ---------------------------------------------------------------

if (-not $SkipFonts) {
    $Fonts = Join-Path $Root 'windows\YtLite\Assets\Fonts'
    New-Item -ItemType Directory -Force -Path $Fonts | Out-Null
    # Google Fonts' repository (SIL Open Font License).
    $wanted = [ordered]@{
        'Inter.ttf'        = 'https://github.com/google/fonts/raw/main/ofl/inter/Inter%5Bopsz%2Cwght%5D.ttf'
        'SpaceGrotesk.ttf' = 'https://github.com/google/fonts/raw/main/ofl/spacegrotesk/SpaceGrotesk%5Bwght%5D.ttf'
    }
    foreach ($name in $wanted.Keys) {
        $dest = Join-Path $Fonts $name
        if (Test-Path $dest) {
            continue
        }
        Write-Step "Fetching $name"
        try {
            Invoke-WebRequest -Uri $wanted[$name] -OutFile $dest -UseBasicParsing
        }
        catch {
            Remove-Item $dest -ErrorAction SilentlyContinue
            Write-Warning "Couldn't fetch $name ($($_.Exception.Message)); the app falls back to Segoe UI Variable."
        }
    }
}

# 5. Smoke test ----------------------------------------------------------

$hostArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
if (-not $SkipSmokeTest -and $hostArch -eq @{ x64 = 'X64'; ARM64 = 'Arm64' }[$Platform]) {
    Write-Step 'Smoke test: the C# bindings calling yt_lite_ffi.dll'
    Invoke-Native { dotnet run --project windows\YtLite.SmokeTest -c $Configuration }
}

# 6. The app -------------------------------------------------------------

Write-Step "Building the app ($Platform, $Configuration)"
$Out = Join-Path $Root "windows\publish\$Rid"
Invoke-Native {
    dotnet publish windows\YtLite\YtLite.csproj -c $Configuration "-p:Platform=$Platform" -r $Rid -o $Out
}

Write-Step "Done: $Out\YtLite.exe"
if ($Run) {
    Start-Process (Join-Path $Out 'YtLite.exe')
}
