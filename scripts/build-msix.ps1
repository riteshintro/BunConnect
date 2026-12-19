<#
.SYNOPSIS
  Builds the Microsoft Store package (MSIX) for Bun Connect (Store ID 9MT9DTJ8X4VL).
.DESCRIPTION
  Packs the desktop app's release exe into an MSIX: logos in every size Windows asks for, a
  resource index (makepri) and the package (makeappx). The Store signs MSIX uploads itself, so no
  code-signing certificate is needed.
.EXAMPLE
  ./scripts/build-msix.ps1                   # the Store upload (identity from desktop/msix/store.json)
.EXAMPLE
  ./scripts/build-msix.ps1 -Test -Install    # "Bun Connect (test)", installed unpacked beside the
                                             # Store's copy (needs Windows Developer Mode)
#>
param([switch]$Test, [switch]$Install, [switch]$SkipBuild)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

$root = Split-Path $PSScriptRoot -Parent
$desktop = Join-Path $root "desktop"
$cfg = Get-Content (Join-Path $desktop "msix\store.json") -Raw -Encoding UTF8 | ConvertFrom-Json
if ($Test) {
  # Another identity, so it installs beside the Store's copy instead of over it.
  $cfg.identityName = "QubeBook.BunConnect.Test"
  $cfg.displayName = "Bun Connect (test)"
  $cfg.shortName = "Bun Connect (test)"
}
# The Store wants four-part versions with a 0 at the end: 0.1.5 becomes 0.1.5.0.
$semver = (Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"').Matches[0].Groups
$version = "$($semver[1].Value).$($semver[2].Value).$($semver[3].Value).0"

# Newest Windows SDK that has the packaging tools.
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*" -Directory |
  Sort-Object { [version]$_.Name } -Descending |
  Where-Object { Test-Path "$($_.FullName)\x64\makeappx.exe" } | Select-Object -First 1
if (-not $sdk) { throw "Install the Windows SDK (it provides makeappx.exe and makepri.exe)." }
$makeappx = "$($sdk.FullName)\x64\makeappx.exe"
$makepri = "$($sdk.FullName)\x64\makepri.exe"

# The workspace's target folder, at the repo root unless CARGO_TARGET_DIR says otherwise.
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
$exeName = "bun-connect.exe"
$exe = Join-Path $target "release\$exeName"
if (-not $SkipBuild) {
  # From desktop/, so its rust-toolchain.toml picks the Rust that GPUI needs.
  Push-Location $desktop
  try { cargo build -p bunc-desktop --release; if ($LASTEXITCODE) { throw "cargo build failed" } } finally { Pop-Location }
}

# The test copy runs from its layout folder (-Install), so a Store build mustn't clear it.
$out = Join-Path $target "$(if ($Test) { 'msix-test' } else { 'msix' })"
$layout = Join-Path $out "layout"
if (Test-Path $layout) { Remove-Item $layout -Recurse -Force }
New-Item -ItemType Directory -Force (Join-Path $layout "Assets") | Out-Null
Copy-Item $exe $layout

# Logos. `fill` is how much of the image the bun takes up: icons fill it, tiles get a margin.
$src = [System.Drawing.Image]::FromFile((Join-Path $desktop "assets\icon.png"))
function Save-Logo([string]$name, [int]$w, [int]$h, [double]$fill) {
  $bmp = New-Object System.Drawing.Bitmap $w, $h, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.InterpolationMode = "HighQualityBicubic"; $g.PixelOffsetMode = "HighQuality"; $g.CompositingQuality = "HighQuality"
  $size = [int][Math]::Round([Math]::Min($w, $h) * $fill)
  $g.DrawImage($src, [int](($w - $size) / 2), [int](($h - $size) / 2), $size, $size)
  $g.Dispose()
  $bmp.Save((Join-Path $layout "Assets\$name"), [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
}
$logos = @(
  @{ Name = "Square44x44Logo"; W = 44; H = 44; Fill = 1.0; Scales = 100, 125, 150, 200, 400 },
  @{ Name = "Square71x71Logo"; W = 71; H = 71; Fill = 0.75; Scales = 100, 200 },
  @{ Name = "Square150x150Logo"; W = 150; H = 150; Fill = 0.7; Scales = 100, 125, 150, 200, 400 },
  @{ Name = "Square310x310Logo"; W = 310; H = 310; Fill = 0.7; Scales = 100, 200 },
  @{ Name = "Wide310x150Logo"; W = 310; H = 150; Fill = 0.75; Scales = 100, 200 },
  @{ Name = "StoreLogo"; W = 50; H = 50; Fill = 1.0; Scales = 100, 125, 150, 200, 400 }
)
foreach ($l in $logos) {
  foreach ($s in $l.Scales) {
    Save-Logo "$($l.Name).scale-$s.png" ([Math]::Round($l.W * $s / 100)) ([Math]::Round($l.H * $s / 100)) $l.Fill
  }
}
# Exact-size icons for the taskbar, Start list and Alt+Tab; "unplated" means no coloured square behind them.
foreach ($t in 16, 24, 32, 48, 256) {
  Save-Logo "Square44x44Logo.targetsize-$t.png" $t $t 1.0
  Save-Logo "Square44x44Logo.targetsize-$($t)_altform-unplated.png" $t $t 1.0
}
$src.Dispose()

$manifest = Get-Content (Join-Path $desktop "msix\AppxManifest.xml") -Raw
$values = @{
  IdentityName = $cfg.identityName; Publisher = $cfg.publisher; PublisherDisplayName = $cfg.publisherDisplayName
  DisplayName = $cfg.displayName; ShortName = $cfg.shortName; Description = $cfg.description; Version = $version; Executable = $exeName
}
foreach ($v in $values.GetEnumerator()) {
  $manifest = $manifest.Replace("{{$($v.Key)}}", [System.Security.SecurityElement]::Escape([string]$v.Value))
}
if ($manifest -match "\{\{\w+\}\}") { throw "AppxManifest.xml has a placeholder ($($Matches[0])) that the script doesn't fill." }
[System.IO.File]::WriteAllText((Join-Path $layout "AppxManifest.xml"), $manifest, (New-Object System.Text.UTF8Encoding $false))

# The resource index lets Windows pick the right logo size for each display scale.
& $makepri createconfig /cf (Join-Path $out "priconfig.xml") /dq en-US /pv 10.0.0 /o | Out-Null
if ($LASTEXITCODE) { throw "makepri createconfig failed" }
& $makepri new /pr $layout /cf (Join-Path $out "priconfig.xml") /mn (Join-Path $layout "AppxManifest.xml") /of (Join-Path $layout "resources.pri") /o | Out-Null
if ($LASTEXITCODE) { throw "makepri new failed" }

$msix = Join-Path $out "BunConnect_$($version)_x64.msix"
& $makeappx pack /d $layout /p $msix /o | Out-Null
if ($LASTEXITCODE) { throw "makeappx pack failed" }
"Built $msix ($([Math]::Round((Get-Item $msix).Length / 1MB, 1)) MB, version $version, identity $($cfg.identityName))"

if ($Install) {
  $old = Get-AppxPackage -Name $cfg.identityName
  if ($old | Where-Object SignatureKind -ne "None") { throw "$($cfg.identityName) is installed from the Store: install a test copy beside it instead (-Test)." }
  $old | Remove-AppxPackage # replaces an earlier test install
  Add-AppxPackage -Register (Join-Path $layout "AppxManifest.xml")
  $pkg = Get-AppxPackage -Name $cfg.identityName
  "Installed $($pkg.PackageFullName). Open it from Start, or run: explorer.exe shell:AppsFolder\$($pkg.PackageFamilyName)!App"
  "Remove it with: Get-AppxPackage -Name $($cfg.identityName) | Remove-AppxPackage"
}
