<#
.SYNOPSIS
  Builds the Windows installer, target\installer\Bun-Connect-Setup-x64.exe (NSIS, per user, no admin).
.DESCRIPTION
  Builds the release exe (unless -SkipBuild) and packs it with desktop\installer.nsi. The installer
  updates a 0.1.x (Tauri) install in place, and both apps' updaters can run it.
.EXAMPLE
  ./scripts/build-installer.ps1
#>
param([switch]$SkipBuild)
$ErrorActionPreference = "Stop"

$root = Split-Path $PSScriptRoot -Parent
$desktop = Join-Path $root "desktop"
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
$version = (Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version\s*=\s*"(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value

if (-not $SkipBuild) {
  # From desktop/, so its rust-toolchain.toml picks the Rust that GPUI needs.
  Push-Location $desktop
  try { cargo build -p bunc-desktop --release; if ($LASTEXITCODE) { throw "cargo build failed" } } finally { Pop-Location }
}
$exe = Join-Path $target "release\bun-connect.exe"
if (-not (Test-Path $exe)) { throw "No ${exe}: build it first." }

# NSIS 3: on PATH, its own installer's folder, or the copy the Tauri CLI downloaded.
$makensis = @((Get-Command makensis -ErrorAction SilentlyContinue).Source,
  "${env:ProgramFiles(x86)}\NSIS\makensis.exe", "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe") |
  Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $makensis) { throw "Install NSIS 3 (winget install NSIS.NSIS)." }

$out = Join-Path $target "installer"
New-Item -ItemType Directory -Force $out | Out-Null
$setup = Join-Path $out "Bun-Connect-Setup-x64.exe"
& $makensis -V2 "-DVERSION=$version" "-DEXE_PATH=$exe" "-DOUTFILE=$setup" (Join-Path $desktop "installer.nsi")
if ($LASTEXITCODE) { throw "makensis failed" }
Get-Item $setup | Select-Object Name, @{n = "MB"; e = { [math]::Round($_.Length / 1MB, 1) } }, LastWriteTime
