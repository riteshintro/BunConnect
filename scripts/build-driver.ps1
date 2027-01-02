<#
.SYNOPSIS
  Builds the second screen's driver setup for the website, target\installer\Bun-Connect-Second-Screen-Setup-x64.exe.
.DESCRIPTION
  Packs driver\vdd-26.12.3-x64.zip (Virtual Display Driver, MIT, as its makers released and signed it) and
  driver\src's helper with driver\installer.nsi. Stops if a driver file isn't the one that was checked.
  It is not in the app's installer, nor in the Microsoft Store package: people who want a second screen get it
  from the website.
.EXAMPLE
  ./scripts/build-driver.ps1
#>
param([switch]$SkipBuild)
$ErrorActionPreference = "Stop"

$root = Split-Path $PSScriptRoot -Parent
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
$version = (Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version\s*=\s*"(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value

if (-not $SkipBuild) {
  # No Visual C++ runtime needed on the PC it runs on.
  $flags = $env:RUSTFLAGS
  $env:RUSTFLAGS = "$flags -C target-feature=+crt-static".Trim()
  Push-Location $root
  try { cargo build -p bunc-driver --release --target x86_64-pc-windows-msvc; if ($LASTEXITCODE) { throw "cargo build failed" } }
  finally { Pop-Location; $env:RUSTFLAGS = $flags }
}
$exe = Join-Path $target "x86_64-pc-windows-msvc\release\second-screen-driver.exe"
if (-not (Test-Path $exe)) { throw "No ${exe}: build it first." }

# The driver's three files, exactly as checked (2027-01-01).
$files = Join-Path $target "driver-files"
if (Test-Path $files) { Remove-Item $files -Recurse -Force }
New-Item -ItemType Directory -Force $files | Out-Null
$zip = Join-Path $root "driver\vdd-26.12.3-x64.zip"
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne "9238068C6288E05445381E7BFB111D71E1A554D44F5F9293D5156D181C83C066") { throw "$zip isn't the driver that was checked." }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$z = [IO.Compression.ZipFile]::OpenRead($zip)
try {
  foreach ($want in @{ n = "MttVDD.cat"; h = "EE3501E3120210E16CF198B57CAC55B23F4AD41A58F597199D99C47D6A5F5AC8" },
                     @{ n = "MttVDD.dll"; h = "B0E39E6EA01171F1DCA7B047D09100400F40883CE6A4FE1B37EB80AC095D7828" },
                     @{ n = "MttVDD.inf"; h = "2CB2BBF71A3174BC37E5E12BE245EB8B767B6B3AAC0AB2B36DA55CCC61F943B9" }) {
    $e = $z.Entries | Where-Object Name -eq $want.n | Select-Object -First 1
    $to = Join-Path $files $want.n
    [IO.Compression.ZipFileExtensions]::ExtractToFile($e, $to)
    if ((Get-FileHash $to -Algorithm SHA256).Hash -ne $want.h) { throw "$($want.n) isn't the file that was checked." }
  }
} finally { $z.Dispose() }
Copy-Item $exe $files

$makensis = @((Get-Command makensis -ErrorAction SilentlyContinue).Source,
  "${env:ProgramFiles(x86)}\NSIS\makensis.exe", "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe") |
  Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $makensis) { throw "Install NSIS 3 (winget install NSIS.NSIS)." }
$out = Join-Path $target "installer"
New-Item -ItemType Directory -Force $out | Out-Null
$setup = Join-Path $out "Bun-Connect-Second-Screen-Setup-x64.exe"
& $makensis -V2 "-DVERSION=$version" "-DFILES=$files" "-DOUTFILE=$setup" (Join-Path $root "driver\installer.nsi")
if ($LASTEXITCODE) { throw "makensis failed" }
Get-Item $setup | Select-Object Name, @{n = "KB"; e = { [math]::Round($_.Length / 1KB) } }, LastWriteTime
