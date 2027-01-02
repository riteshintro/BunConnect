<#
.SYNOPSIS
  Builds, signs and publishes a Bun Connect release on GitHub: the Windows installer, the Android APK and the
  second screen's driver setup (the website links to the latest release's), plus latest.json, which both apps
  update from. Also repacks the Microsoft Store package for Partner Center.

  ./scripts/release.ps1 notes.md              build, sign and publish v<version> with notes.md as its text
  ./scripts/release.ps1 notes.md -DryRun      build and sign only, into <target>\github-release
  ./scripts/release.ps1 notes.md -SkipBuild   reuse the PC release exe already built (the APK is always built)

  First raise the version in Cargo.toml and in android/app/build.gradle.kts (versionName, and a higher
  versionCode), commit and push main: the release tag points at GitHub's main.
  Needs NSIS 3, the Android SDK ($env:ANDROID_HOME), cargo-ndk, bun (for Tauri's signer) and gh, logged in.
  Honors CARGO_TARGET_DIR. Keys stay outside the repo in $env:BUNC_KEYS (default ~\BunConnect-signing):
  bunconnect-release.jks + keystore-password.txt sign the APK; updater.key + updater-password.txt sign the
  installer for the updaters (the PC app's and the 0.1.x Tauri app's check the same key).
#>
param([Parameter(Mandatory)][string]$Notes, [switch]$DryRun, [switch]$SkipBuild)
$ErrorActionPreference = "Stop"

$root = Split-Path $PSScriptRoot -Parent
$repo = if ($env:BUNC_REPO) { $env:BUNC_REPO } else { "riteshintro/BunConnect" }
$keys = if ($env:BUNC_KEYS) { $env:BUNC_KEYS } else { Join-Path $HOME "BunConnect-signing" }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
$notesText = Get-Content $Notes -Raw -Encoding UTF8

# The version: Cargo.toml and the Android app must agree.
$ver = (Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version\s*=\s*"(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value
$gradle = Get-Content (Join-Path $root "android\app\build.gradle.kts") -Raw
$apkVer = [regex]::Match($gradle, 'versionName\s*=\s*"([^"]+)"').Groups[1].Value
$apkCode = [regex]::Match($gradle, 'versionCode\s*=\s*(\d+)').Groups[1].Value
if ($apkVer -ne $ver) { throw "Cargo.toml says $ver but android/app/build.gradle.kts says $apkVer" }
Write-Host "Bun Connect $ver (Android versionCode $apkCode)"

# What's released is what's on GitHub: nothing uncommitted, main pushed, this version not released yet.
if (-not $DryRun) {
  $remote = (git -C $root remote -v | Select-String "github\.com[:/]$repo(\.git)? \(fetch\)" | Select-Object -First 1).Line.Split()[0]
  git -C $root fetch -q $remote main
  if (git -C $root status --porcelain --untracked-files=no) { throw "Commit your changes first." }
  if ((git -C $root rev-parse HEAD) -ne (git -C $root rev-parse "$remote/main")) { throw "Push main first: the tag points at GitHub's main." }
  cmd /c "gh release view v$ver --repo $repo >nul 2>&1"
  if ($LASTEXITCODE -eq 0) { throw "v$ver is already released." }
}

$out = Join-Path $target "github-release"
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory $out | Out-Null

# Windows: the release exe, its installer, and the installer's signature for the updaters.
if (-not $SkipBuild) {
  Write-Host "Building the PC app (one job: 8 GB of RAM)..."
  Push-Location (Join-Path $root "desktop") # its rust-toolchain.toml picks the Rust GPUI needs
  try { cargo build -p bunc-desktop --release -j 1; if ($LASTEXITCODE) { throw "cargo build failed" } } finally { Pop-Location }
}
& (Join-Path $PSScriptRoot "build-installer.ps1") -SkipBuild | Out-Null
$setup = Join-Path $out "Bun-Connect-Setup-x64.exe"
Copy-Item (Join-Path $target "installer\Bun-Connect-Setup-x64.exe") $setup
$env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content (Join-Path $keys "updater.key") -Raw).Trim()
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = (Get-Content (Join-Path $keys "updater-password.txt") -Raw).Trim()
try { bunx "@tauri-apps/cli@2.13.0" signer sign $setup | Out-Null; if ($LASTEXITCODE) { throw "Signing the installer failed" } }
finally { Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY, Env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD }
$sig = (Get-Content "$setup.sig" -Raw).Trim()
Remove-Item "$setup.sig"
# Bytes 2..9 of a minisign key or signature name the key: the updaters only take the key in desktop/src/jobs.rs.
function KeyId([string]$b64) { $t = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($b64)).Split("`n")[1]; [Convert]::FromBase64String($t.Trim())[2..9] -join "," }
$pub = [regex]::Match((Get-Content (Join-Path $root "desktop\src\jobs.rs") -Raw), 'const PUBKEY: &str = "([^"]+)"').Groups[1].Value
if ((KeyId $sig) -ne (KeyId $pub)) { throw "The installer was signed with another key than the one the apps check." }

# The second screen's driver: a download of its own, in every release, so the website's link always works.
& (Join-Path $PSScriptRoot "build-driver.ps1") | Out-Null
$driver = Join-Path $out "Bun-Connect-Second-Screen-Setup-x64.exe"
Copy-Item (Join-Path $target "installer\Bun-Connect-Second-Screen-Setup-x64.exe") $driver

# Android: the APK for 64- and 32-bit ARM, 16 KB aligned and signed with the release key (v3: Android 11+).
Write-Host "Building the APK..."
Push-Location (Join-Path $root "android")
try { .\gradlew.bat assembleRelease --console=plain; $code = $LASTEXITCODE; .\gradlew.bat --stop | Out-Null } finally { Pop-Location }
if ($code) { throw "The APK build failed" }
$bt = (Get-ChildItem (Join-Path $env:ANDROID_HOME "build-tools") -Directory | Where-Object { Test-Path "$($_.FullName)\apksigner.bat" } | Sort-Object Name -Descending | Select-Object -First 1).FullName
$apk = Join-Path $out "Bun-Connect-Android.apk"
& "$bt\zipalign.exe" -P 16 -f 4 (Join-Path $root "android\app\build\outputs\apk\release\app-release-unsigned.apk") "$apk.aligned"
& "$bt\apksigner.bat" sign --ks (Join-Path $keys "bunconnect-release.jks") --ks-pass "file:$(Join-Path $keys 'keystore-password.txt')" `
  --v1-signing-enabled false --v2-signing-enabled false --v3-signing-enabled true --out $apk "$apk.aligned"
if ($LASTEXITCODE) { throw "Signing the APK failed" }
Remove-Item "$apk.aligned", "$apk.idsig" -ErrorAction SilentlyContinue
if (-not ((& "$bt\apksigner.bat" verify --print-certs $apk) -match "SHA-256 digest: 66faa6416844792ec66c7bd04bbb2e4586ffff275bba71b4cdc5b3a3b40bd490")) { throw "The APK isn't signed with the release key." }
& "$bt\zipalign.exe" -c -P 16 4 $apk; if ($LASTEXITCODE) { throw "The APK isn't 16 KB aligned." }
$badging = & "$bt\aapt2.exe" dump badging $apk
if (-not ($badging -match "versionCode='$apkCode' versionName='$ver'")) { throw "The APK isn't version $ver ($apkCode)." }
if (-not ($badging -match "native-code: 'arm64-v8a' 'armeabi-v7a'")) { throw "The APK lacks its 64- or 32-bit ARM library." }

# latest.json (what both apps read to find a new version), checksums, and the release text.
$url = "https://github.com/$repo/releases/download/v$ver"
$win = [ordered]@{ signature = $sig; url = "$url/Bun-Connect-Setup-x64.exe" }
$latest = [ordered]@{
  version = $ver; notes = "https://github.com/$repo/releases/tag/v$ver"
  pub_date = (Get-Date).ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
  platforms = [ordered]@{ "windows-x86_64" = $win; "windows-x86_64-nsis" = $win }
  android = @{ url = "$url/Bun-Connect-Android.apk" }
}
[IO.File]::WriteAllText((Join-Path $out "latest.json"), ($latest | ConvertTo-Json -Depth 5 -Compress) + "`n")
$sums = foreach ($f in $setup, $apk, $driver) { "{0}  {1}" -f (Get-FileHash $f -Algorithm SHA256).Hash.ToLower(), (Split-Path $f -Leaf) }
[IO.File]::WriteAllText((Join-Path $out "SHA256SUMS.txt"), ($sums -join "`n") + "`n")
$fence = '```'
[IO.File]::WriteAllText((Join-Path $out "notes.md"), "$($notesText.TrimEnd())`n`n## SHA-256`n`n$fence`n$($sums -join "`n")`n$fence`n")

# The Microsoft Store package: the same exe, repacked in seconds. Upload it in Partner Center (Packages).
& (Join-Path $PSScriptRoot "build-msix.ps1") -SkipBuild | Out-Null
Write-Host "Store package: $(Join-Path $target "msix\BunConnect_$ver.0_x64.msix")"

if ($DryRun) { Write-Host "Built into $out (not published)."; return }
gh release create "v$ver" --repo $repo --target main --title "Bun Connect $ver" --notes-file (Join-Path $out "notes.md") `
  $setup $apk $driver (Join-Path $out "SHA256SUMS.txt") (Join-Path $out "latest.json")
if ($LASTEXITCODE) { throw "gh release create failed" }
# The apps and the website read releases/latest.
$live = (curl.exe -fsSL "https://github.com/$repo/releases/latest/download/latest.json") | ConvertFrom-Json
if ($live.version -ne $ver) { Write-Warning "releases/latest still serves $($live.version); check the release on GitHub." }
Write-Host "Published https://github.com/$repo/releases/tag/v$ver"
