# Bun Connect

Offline desktop + Android app. Pair over local Wi-Fi, then send files and folders both ways, use the
phone as a remote, scanner, mic or camera for the PC, see and use the PC screen on the phone or from
another PC, chat, print, and more. No internet, no account, no cloud. Free and open source (MIT).

**Website:** https://riteshintro.github.io/BunConnect/

## Download

| Device | Download | Needs |
|---|---|---|
| Windows PC | [Bun-Connect-Setup-x64.exe](https://github.com/riteshintro/BunConnect/releases/latest/download/Bun-Connect-Setup-x64.exe) or the [Microsoft Store](https://apps.microsoft.com/detail/9MT9DTJ8X4VL) | Windows 10 or 11, 64-bit |
| Second screen (optional) | [Bun-Connect-Second-Screen-Setup-x64.exe](https://github.com/riteshintro/BunConnect/releases/latest/download/Bun-Connect-Second-Screen-Setup-x64.exe), the screen driver | Windows 11, or 10 version 1809 and later, 64-bit, with the installer above (not the Store copy) |
| Android phone | [Bun-Connect-Android.apk](https://github.com/riteshintro/BunConnect/releases/latest/download/Bun-Connect-Android.apk) | Android 11 or newer (ARM phones and tablets, 64- or 32-bit) |

All versions and checksums: [Releases](https://github.com/riteshintro/BunConnect/releases).

**New in 0.3.0:** a phone, tablet or laptop can be a second screen for your PC (with a small driver, see
[the website](https://riteshintro.github.io/BunConnect/#second-screen)), and the PC screen on the phone moves
at up to 60 pictures a second. Since
0.2.0 both apps are rebuilt natively (Rust + GPUI on Windows, Kotlin on Android), and the PC app needs about 35 MB
of memory in the tray instead of 130–180 MB. The 0.1.x code (Tauri + React) is on the
[`tauri` branch](https://github.com/riteshintro/BunConnect/tree/tauri).

1. **PC**: run the installer. It isn't code-signed yet, so Windows SmartScreen may say "Windows
   protected your PC": choose **More info → Run anyway**. When Windows asks about the firewall, allow
   Bun Connect on **private** networks.
2. **Phone**: open the APK and allow your browser or file manager to install apps when Android asks.
3. Put both on the same Wi-Fi (or the phone's hotspot) and open Bun Connect on both. On the phone tap
   **Pair**, pick the PC under **Nearby**, check both screens show the same 6-digit code, and tap
   **Allow** on the PC. Two PCs pair the same way: **Pair a device** on one, then pick the other
   under **Nearby**.

**Updates** come from this repo's releases. The PC app checks every 6 hours and installs a new version
by itself while the PC isn't in use (or tap **Restart** when it offers); the Microsoft Store copy
updates through the Store. The phone app asks first:
tap **Install**, then **Update** on Android's screen (the first time, allow Bun Connect to install
apps). Turn it off in Settings → **Update automatically**; the update check is the only time Bun
Connect uses the internet (plus Voice typing, which uses the phone's speech recognition or Gemini).

Roadmap and design notes: [PLAN.md](PLAN.md).

## What works now

- **Pairing**: pick the other device under **Nearby** (found by UDP broadcast) and tap Allow on it after
  checking both screens show the same 6-digit code. Or type the 6-digit code the other device shows under
  **My code** (works once, for 3 minutes; 5 wrong tries cancel it), or scan its QR code.
- **Encrypted link**: TLS 1.3 with a self-signed certificate per device. The dialing side pins the
  fingerprint from the QR code, so nothing on the network can pretend to be the other device.
  Unpaired devices get nothing.
- **No shared Wi-Fi** (say, two phones on mobile data): on both devices tap **Pair** → **No shared
  Wi-Fi?**. Each phone there becomes visible over Wi-Fi Direct (no internet or data needed) and lists
  the others; a PC lists them from its Wi-Fi scan. Tap one to connect (nothing to type), then pair
  under **Nearby** as usual. A PC is off its own Wi-Fi until it leaves. Android can't run Wi-Fi
  Direct while that phone's hotspot is on (devices already on the hotspot just pair under Nearby). The Wi-Fi Direct password
  comes from the network's name, so anyone with Bun Connect nearby could join it while it's shown;
  pairing (Allow + matching code) and the encrypted link still protect the devices.
- **Reconnect**: paired devices find each other again on their own (every 10 s, last known addresses,
  then a Nearby search, so they also meet again on a new network).
- **File transfer**: files and whole folders, both ways, with an accept prompt (or "always accept
  from this device"), progress and speed, cancel, and **resume**. An interrupted file keeps a hidden
  `.name.SIZE.bcpart`, and sending it again continues from there. Name clashes become `name (1).ext`.
  Incoming paths are sanitized (`..`, absolute paths, drive letters and Windows reserved names are
  blocked or fixed).
- **Desktop**: drag files from Explorer onto a device, pick files or folders, choose and open the
  receive folder (default `Downloads\Bun Connect`).
- **One folder per device**: received files go to `<receive folder>\<device name>\` (browser uploads to
  `Browser\`). Each device's **Files** tile shows what was sent and received, with history: tap an
  entry to see the file (PC: File Explorer opens with it selected; phone: it opens). Its **Chat** tile
  shows the conversation. Both still open while the device is offline.
- **Camera (Android)**: **Camera** on a device's Files screen opens the phone's camera app; the photo
  is sent to that device.
- **Share sheet (Android)**: "Send to PC" in any app's Share menu. Files go to the picked device;
  a shared link can be opened on the PC, and text copied to the PC's clipboard.
- **Remote (phone -> PC)**: touchpad (tap, two-finger tap = right click, two-finger scroll, hold to
  drag), air mouse (gyroscope), live keyboard with special keys and shortcuts, media keys,
  presentation clicker, and a Deck of your own buttons (key combos, open a link/file/app, type text)
  in pages, with ready-made Media, Meetings, Browser and Windows pages; a page can be shared as text
  and imported on another phone.
- **Media both ways**: see what's playing on the other device and play/pause/skip/volume.
- **Notifications (phone -> PC)**: shown as PC notifications and in the app (grouped by day, kept
  after restarts), one-time codes copied to the PC clipboard and cleared from it after 2 minutes,
  reply from the PC, and per app: show, no pop-ups, or hide.
- **Phone status on the PC**: battery, charging, free storage and Wi-Fi under the phone, with a PC
  notification at 15% and when it's full.
- **Ring the phone**: the PC rings it at full alarm volume for 30 s, even on silent.
- **Power (phone -> PC)**: lock, sleep, restart or shut down the PC (the last two ask first), and wake
  it with Wake-on-LAN while it's off (the phone learns its network addresses while it's on).
- **Lock when the phone leaves**: optional per phone; Windows locks 30 s after the phone disconnects.
- **Photos**: browse the phone's photos and videos by album from the PC, save the ones you pick or
  copy one to the PC clipboard. Optional automatic backup of new photos to the PC (every 10 min while
  the PC app is open).
- **Quick actions (PC -> phone)**: flashlight, ring or vibrate mode, and media/ring/alarm volume.
- **PC files on the phone**: browse the PC's main folders and drives and download files or folders.
- **Doc scan (phone -> PC)**: photograph pages, optional black-on-white "paper look", sent as one PDF.
- **PC screen on the phone**: the PC screen live on the phone (H.264 video, up to 60 fps: Desktop Duplication and the graphics card's encoder, or Windows' own at 30 fps, on the PC; the phone's own decoder), used like the PC: tap to click, drag to
  drag or draw (with the PC app's own pens, e.g. OneNote's), hold to right-click, pinch to zoom the
  view, two fingers to scroll, a keyboard, and undo / app zoom buttons. Main screen only.
- **Second screen (phone, tablet or laptop -> PC)**: the device becomes an extra screen of the PC: drag windows
  onto it and use them there with your fingers (real Windows touch), or with a laptop's own mouse. H.264 video from
  the PC's graphics card, pushed as it is made, at up to 60 pictures a second; *Sharper* trades speed for detail.
  The PC needs the screen driver, a download of its own (`driver/`, [Virtual Display
  Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver), MIT); the Microsoft Store copy can be a screen
  for another PC but can't have one. Start it from the phone (**Second screen**), from the PC (the same tile on the
  device's page), or on a laptop with **Be its screen**. The PC asks first ("display": that screen and touch on it,
  nothing else). One device at a time. The screen goes off when the device leaves, 15 seconds after a lost
  connection, with **Stop** on the PC, and when Bun Connect closes; the windows move back.
- **Another PC's screen (PC -> PC)**: on a paired Windows PC's page, **Control** shows that PC's main
  screen in the window (JPEG pictures one after another; the phone's H.264 video isn't used here yet),
  and this PC's mouse (move, click, drag, right and middle button), scroll wheel and keyboard (typing
  and shortcuts such as Ctrl+C) work it. Win, Alt+Tab and Ctrl+Alt+Del stay on this PC. The bar on
  top has full screen and close; once the screen shows, Esc and other keys go to the other PC. That PC asks first
  ("control"), as for a phone, and needs Bun Connect 0.2.1 or later.
- **Clipboard sync**: what you copy (text or a picture) on one device lands on the other, when
  "Share clipboard" is on for that device on both sides. Password managers' copies are skipped. On the
  phone, Android only allows reading the clipboard in the foreground, so it sends with the "Send
  clipboard" Quick Settings tile (or from the app).
- **Send from File Explorer**: right-click files or folders → "Send with Bun Connect" (Settings can
  remove the menu entry).
- **Browser share**: a QR code opens a page so phones without the app can send and receive files.
  Plain HTTP on the LAN, guarded by a random link, and only while the dialog is open.
- **Scan to PC**: Remote → Scan reads a barcode or QR code and types it into the active PC window,
  optionally pressing Enter; can keep scanning.
- **Voice typing**: Remote → Voice. Tap and speak: each sentence is typed into the active PC window
  when you pause, using the phone's own speech recognition (free, no key; Android's Google service,
  offline where the phone has the language downloaded). Optional: add a free Gemini API key
  (aistudio.google.com/apikey, kept on the phone) and Gemini turns the whole recording into clean
  text instead (punctuation, no "um"s, your own corrections applied); recordings then go to Google.
- **Chat**: quick text, pictures and files between paired devices, kept per device, with picture
  previews and a notification when the app is in the background.
- **Print (phone -> PC printer)**: turn on "Bun Connect" in Android's print services once, then
  print from any app and pick the PC's printer. Documents up to 11 MB.
- **PC sound on the phone**: the speaker button next to a PC plays its sound on the phone, also in
  the background.
- **Phone as mic / camera**: Remote → Cam/Mic. The mic plays on the PC on the output you choose (pick
  VB-Cable's "CABLE Input" to use it as a microphone in calls). The camera shows in a full-window view
  on the PC. Both need the app open on the phone (the screen stays on).
- **Background**: the PC keeps running in the tray when its window closes and starts with Windows
  (both can be turned off in Settings). The phone keeps a background service that reconnects after a
  restart and shows Accept / Decline for incoming files; "Stay connected in background" turns it off.

Everything beyond files and chat needs the receiving device's consent per paired device ("What it can
do here" under the device; asked the first time).

Measured on one PC (two instances, debug build): a 200 MB file in ~1.5 s, checksum identical.

## Code

```
desktop/       Windows app: GPUI (Rust) window, tray and notch; msix/ holds the Microsoft Store manifest
android/       Android app: Kotlin + Jetpack Compose and a background service; Gradle builds shell/ into it
shell/         What both apps call: commands and events over the core, Windows features (screen, sound, media)
driver/        The second screen's driver setup: the driver as its makers signed it, a small helper, NSIS script
crates/core/   Shared Rust core: identity, pairing code, TLS, wire protocol, node (listen/dial/trust), transfers
scripts/       build-msix.ps1: the Microsoft Store package
```

## Develop

Requires Rust (rustup). `desktop/rust-toolchain.toml` pins Rust 1.100.1, which GPUI needs; rustup
fetches it on first use.

```powershell
cd desktop
cargo run                  # the PC app, debug build
cargo test --workspace     # all tests, incl. end-to-end pairing + transfer over loopback
cargo build --release      # -> target\release\bun-connect.exe
```

Two instances on one PC (each needs its own data folder; the second one picks a free port):

```powershell
$env:BUNC_DATA_DIR="$env:TEMP\bunc-a"; Start-Process target\debug\bun-connect.exe
$env:BUNC_DATA_DIR="$env:TEMP\bunc-b"; Start-Process target\debug\bun-connect.exe
```

Windows installer: `scripts\build-installer.ps1` (needs NSIS 3) builds
`target\installer\Bun-Connect-Setup-x64.exe`. It installs per user and updates a 0.1.x install in place.
Second screen driver setup: `scripts\build-driver.ps1` builds
`target\installer\Bun-Connect-Second-Screen-Setup-x64.exe` (the app detects the driver; neither the app's installer
nor the Store package carries it).
Microsoft Store package: `scripts\build-msix.ps1` (needs the Windows SDK). With `-Test -Install` it
installs a "Bun Connect (test)" copy beside the Store's (needs Windows Developer Mode).

## Android

Kotlin + Jetpack Compose over the same Rust code: Gradle runs `cargo ndk` to build `shell/` into
`libbunc_shell.so` for 64- and 32-bit ARM. Needs:

1. JDK 17+ (e.g. Temurin 21) and the Android SDK. Android Studio works, or just the command-line
   tools: `sdkmanager "platform-tools" "platforms;android-36" "build-tools;37.0.0" "ndk;30.0.16248370"`.
2. Environment variables `JAVA_HOME`, `ANDROID_HOME` (the SDK folder) and
   `NDK_HOME` (`%ANDROID_HOME%\ndk\<version>`).
3. `rustup target add aarch64-linux-android armv7-linux-androideabi` and `cargo install cargo-ndk`.

```powershell
cd android
.\gradlew assembleDebug      # app id com.buneco.bunconnect.next, installs beside the release app
.\gradlew assembleRelease    # unsigned: sign it with apksigner
```

Known gaps:
- Notification mirroring and the "now playing" view need notification access. On Android 13+ a
  sideloaded APK must first allow it under App info -> ⋮ -> Allow restricted settings.
- Notifications reach the PC only while Bun Connect runs on the phone ("Stay connected in the
  background" keeps it running).
- Received files go to `Download/Bun Connect` (Android 11+, `minSdk` 30). `targetSdk` stays at 36
  until a prompt for Android 17's local-network permission is added.

## Releasing

1. Raise the version in `Cargo.toml` and in `android/app/build.gradle.kts` (`versionName`, and a higher
   `versionCode`), then commit and push `main`.
2. Write the release text in a Markdown file and run `scripts\release.ps1 notes.md`. It builds the PC app,
   its installer and the APK, signs them, writes `latest.json` (what both apps update from) and checksums,
   publishes `v<version>` on GitHub, and repacks the Microsoft Store package for upload in Partner Center.
   `-DryRun` builds and signs without publishing; `-SkipBuild` reuses a PC build already made.

The signing keys stay outside the repo; the script's header says which files it needs.

## Notes

- Windows asks once to allow Bun Connect through the firewall. Allow it on **private** networks.
- Public Wi-Fi often blocks devices from talking to each other. Use a phone hotspot, or Pair → **No
  shared Wi-Fi?**, instead.
- The phone's remote and another PC's **Control** can't type into windows running as administrator
  unless Bun Connect does too (Windows blocks it).
- Sound, mic and printing on the PC are Windows-only for now. The camera is not yet a webcam device
  that Zoom/Teams list (planned: Windows 11 virtual camera); share the camera window instead.
- Nearby discovery and pairing use UDP port 29483 and TCP port 47800 on private networks.

## Contributing

Issues and pull requests are welcome. Run `cargo test --workspace` in `desktop/` before sending a change, and say how you
tested it (which PC, which phone).

## License

[MIT](LICENSE). Release APKs are signed with the project's own key; builds you make yourself use
your own key.
