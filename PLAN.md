# Bun Connect — Plan

> Written for the 0.1.x app (Tauri 2 + React, kept on the [`tauri` branch](https://github.com/riteshintro/BunConnect/tree/tauri)). Since 0.2.0 the
> apps are native, `desktop/` (Rust + GPUI) and `android/` (Kotlin + Jetpack Compose) over the same
> Rust core, so the stack, RAM and layout notes below describe the old app.

Offline desktop + Android app. Pair over local Wi-Fi with one QR scan. Share files, use phone as
touchpad/keyboard/remote, sync clipboard, and more. No internet, no account, no cloud.

Goals: small installer, low RAM, one codebase, same stack as the rest of BunEco.

---

## 1. Tech stack

| Layer | Choice | Why |
|---|---|---|
| App shell (desktop + Android) | **Tauri 2** | One codebase, both targets. Uses system WebView (WebView2 / Android System WebView), so nothing bundled. Same stack as every other Bun app. |
| Core logic | **Rust** (runs natively on both sides) | Networking, pairing, transfers, protocol written **once** and shared by PC and phone. |
| UI | **React 19 + Vite + TypeScript** | Matches siblings. No state lib. |
| Styling | **Tailwind CSS v4** (`@tailwindcss/vite` plugin) | Purges unused classes at build → tiny CSS. |
| Components | **shadcn/ui** (copied into `src/components/ui`, Radix primitives) + `lucide-react` icons | Code lives in repo, no runtime UI-kit package. Add only components used (`button, card, dialog, progress, switch, slider, tabs, sonner, scroll-area, badge, input`). Icons tree-shaken. |
| Async / network | `tokio` (trimmed features: `rt-multi-thread, net, io-util, fs, sync, time, macros`) | Not `full`. |
| Encryption | `tokio-rustls` with **`ring`** provider + `rcgen` (self-signed cert per device) | `ring` cross-compiles to Android without CMake/NASM (aws-lc-rs does not). |
| Framing | `tokio-util` `LengthDelimitedCodec` + `serde_json` control messages; raw bytes for file data | Boring, debuggable. Swap to `postcard` only if profiling says so. |
| Discovery (reconnect without QR) | `mdns-sd` | Pure Rust, small. |
| LAN IPs for QR | `if-addrs` | |
| QR render (desktop) | `qrcode` crate → SVG string → UI | Tiny, no JS lib. |
| QR scan (Android) | `@tauri-apps/plugin-barcode-scanner` (official) | Uses camera, no extra code. |
| Input injection (desktop) | `enigo` | Mouse, keys, scroll, media keys. Windows SendInput / macOS / Linux. |
| Clipboard | `@tauri-apps/plugin-clipboard-manager` (official, desktop + Android) | |
| Android-only bits | **Small Kotlin plugin** (inside `src-tauri/gen/android`) | Foreground service, Wi-Fi multicast lock, MediaStore saves, share-sheet intent, notification listener. Tauri has no built-in for these. |
| Other plugins | `single-instance`, `dialog`, `opener`, `notification`, tray-icon | Already used in siblings. |

### Rejected
- **Electron** — 80+ MB installer, 150+ MB RAM. No.
- **Flutter** — APK 8–15 MB, desktop RAM higher, networking rewritten in Dart, breaks ecosystem consistency.
- **Compose Multiplatform / KMP** — desktop needs JVM (heavy).
- **egui / gpui** (checked at 0.1.5, for lower RAM) — gpui has no Android; egui's Android
  keyboard, voice typing and text selection are weak. Means rewriting ~7k lines of React UI to
  save ~60–100 MB, and destroying the window in the tray gets most of that anyway.
- **Native Kotlin + separate desktop app** — two codebases, protocol written twice. Only reconsider if Tauri Android blocks a feature (fallback: keep Rust core as `.so`, swap UI to Kotlin).

---

## 2. Size & RAM budget

| Target | Install size | RAM (idle in tray / background) | RAM (UI open) |
|---|---|---|---|
| Windows (NSIS) | ~4–7 MB installer | ~8–15 MB (window destroyed, Rust core only) | ~60–120 MB (WebView2 processes) |
| Android (arm64 split APK) | ~5–9 MB | ~25–40 MB (foreground service) | ~60–100 MB |

How:
- `Cargo.toml` release profile: `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`.
- **Destroy the desktop window on close, keep tray.** Recreate on tray click. WebView RAM goes to zero while idle — biggest single RAM win.
- Android: `tauri android build --apk --split-per-abi` (ship arm64; armv7 optional). Or AAB for Play Store.
- Only shadcn components actually used; import lucide icons by name (tree-shaken); no lodash/moment/etc. Target JS bundle < ~250 KB gzipped.
- Touchpad surface: raw `pointer` events on a plain `div`, not a shadcn component (no re-render per move).
- Stream files with fixed 256 KB buffers — never load a file into memory.
- Touchpad events coalesced per frame — no flood of IPC calls.

---

## 3. Architecture

```
 Android (Tauri)                                 Desktop (Tauri)
 ┌───────────────────────┐                       ┌──────────────────────┐
 │ React UI (touchpad,   │                       │ React UI (QR, devices│
 │ files, remote)        │                       │ transfers, settings) │
 │   │ invoke / events   │                       │   │                  │
 │ Rust core ────────────┼──── TLS over TCP ─────┼─ Rust core           │
 │  (same crate)         │   (mutual cert pin)   │   ├ enigo (input)    │
 │ Kotlin plugin         │                       │   └ tray, firewall   │
 │  (fg service, MediaSt)│◄─── mDNS reconnect ──►│                      │
 └───────────────────────┘                       └──────────────────────┘
```

Protocol is **symmetric**: any device can listen and dial. So phone↔PC, PC↔PC, phone↔phone all work
from the same code. Desktop shows QR by default; phone scans.

### Pairing (QR)
1. First launch: each device makes a self-signed cert (`rcgen`), stores it in app data. Fingerprint = device identity.
2. Desktop listens on TCP port **47800** (fallback: any free port). Installer adds Windows Firewall rule for Private networks.
3. Desktop shows QR:
   ```
   bunc://pair?h=192.168.1.5,10.0.0.3&p=47800&f=<sha256 cert fingerprint>&t=<one-time token>&n=My-PC
   ```
   - All LAN IPs listed (phone tries each, first success wins).
   - Token: random 128-bit, single use, expires in 2 min.
4. Phone scans → TLS connect → **verifies server cert fingerprint == `f`** (no MITM possible) → sends token + its own cert.
5. Desktop checks token → stores phone fingerprint as trusted. Phone stores desktop fingerprint.
6. Later: both advertise via mDNS (`_bunconnect._tcp`) → auto-reconnect with mutual TLS, no QR.

Security rules (not optional):
- Unpaired peers get nothing except the pairing handshake.
- Remote input control is a per-device toggle, off until user enables it.
- Incoming files: accept prompt (or "auto-accept from this device" setting).
- Dangerous commands (shutdown, run app) need confirmation setting on desktop.
- Revoke device = delete fingerprint.

### Connections
- **Control connection**: one long-lived TLS stream, `TCP_NODELAY`, length-prefixed JSON messages.
- **Data connection**: separate TLS stream per transfer job, so big files never block touchpad/clipboard.
- Heartbeat ping every 5 s; reconnect with backoff.

### Message set (control channel)
```
Hello{id,name,platform,ver}  Pair{token}  Ping/Pong
FileOffer{job,files[{name,size,rel_path}]}  FileAccept{job,resume_offsets}  FileReject{job}  FileDone{job}
Mouse{dx,dy}  Button{btn,down}  Scroll{dx,dy}  Key{code,down}  Text{s}  Media{action}
Clipboard{text}  OpenUrl{url}  Notify{app,title,body}  Command{name}  Ring{}
```

---

## 4. Features

Ideas marked *(TwinDesk)* come from studying TwinDesk 3.3.3 (open source, 407 MB Electron app,
40+ Android permissions). Bun Connect keeps the useful parts at a fraction of the size.

### Phase 1 — MVP (pairing + files) ✅ tested on a real phone
- [x] Tauri 2 project for desktop + Android
- [x] Device identity cert, trusted-devices store
- [x] Desktop: listener + QR screen. Android: QR scanner + connect
- [x] Auto-reconnect to last-known addresses (mDNS later, if addresses go stale)
- [x] Send files/folders both ways, progress, cancel, **resume** (offset)
- [x] Android save to `Download/Bun Connect`
- [ ] Tray + single-instance (desktop), Windows installer firewall rule (NSIS hook)

### Phase 2 — Phone companion ✅ built, checked on PC; phone test pending
- [x] Android share sheet → "Send to PC", and links → "Open on PC" *(TwinDesk)*
- [x] Foreground service while running, so links survive the app being in the background
- [x] Per-device consent: a paired device must be allowed once before it can control this
      device, read its photos, get its notifications or print (pairing for files ≠ remote control)
- [x] Remote: touchpad (tap, two-finger tap = right click, two-finger scroll, drag), keyboard
      with special keys and sticky modifiers, media keys, presentation clicker
- [x] Air mouse: hold and point the phone to move the pointer *(TwinDesk)*
- [x] Deck: grid of custom buttons (key combos, open a file/app/URL on the PC, type a snippet) *(TwinDesk)*
- [x] Media both ways: see what's playing on the other device, play/pause/skip/volume *(TwinDesk)*
- [x] Notification mirror: phone notifications on the PC, **one-time codes copied** to the PC
      clipboard, reply from the PC, mute an app *(TwinDesk)*
- [x] Browse the phone's photos by album from the PC and save the ones you pick *(TwinDesk)*
- [x] Browser fallback: QR opens a page so phones without the app (iPhone, friends) can send
      and receive files *(TwinDesk does this as twindesk.local)*

### Phase 2b — From the Wi-Fi app study ✅ built, checked on PC; phone test pending
- [x] Nearby devices without a QR code: UDP broadcast on port 47801; pairing still needs the
      user to allow it on the other device after checking both screens show the same 6-digit
      code (derived from both certificate fingerprints, so a device in the middle shows another)
- [x] Scan to PC *(Barcode to PC)*: the phone scans a barcode/QR and types it into the active
      PC window, optional Enter, continuous mode, history
- [x] Quick chat between paired devices *(BeeBEEP, LAN Messenger)*: history kept per device,
      system notification when the app isn't in front
- [x] Print from any phone app to a PC printer *(PrintHand)*: Android print service; the PC
      prints the job's PDF with Windows' own PDF renderer + GDI, scaled to the paper (max 11 MB)
- [x] PC sound on the phone *(AudioRelay)*: WASAPI loopback, 48 kHz 16-bit stereo, AudioTrack on
      the phone (keeps playing in the background)
- [x] Phone as mic *(WO Mic)*: plays on the PC on any output; pick VB-Cable's "CABLE Input" to
      use it as a microphone in Zoom/Teams. Needs the app open on the phone.
- [x] Phone as camera *(DroidCam, Iriun)*: JPEG frames, one in flight; shows in a full-window
      view on the PC (share that window or use OBS window capture). Needs the app open.

### Phase 3 — Small adds
- [ ] Clipboard sync both ways, text **and pictures**; skip password-manager entries. Android
      blocks background clipboard reads, so the phone side is a Quick Settings tile *(TwinDesk)*
- [ ] Windows Explorer "Send to → Bun Connect" *(TwinDesk)*
- [ ] Phone status on the PC: battery, storage; "Ring phone" (find my phone) *(TwinDesk)*
- [ ] Wake-on-LAN: wake the PC from the phone *(TwinDesk)*
- [ ] Remote file browser (browse PC folders from the phone)
- [ ] Power commands: lock, sleep, shutdown, restart (with confirm)
- [ ] PC screen preview on phone (periodic JPEG frames; `xcap` crate) — tap-to-click on it
- [x] No-router mode (0.1.2): Pair → "No shared Wi-Fi?" — the phone hosts a Wi-Fi Direct
      network, the PC joins it through a temporary Windows Wi-Fi profile (`wifi.rs`)
- [ ] Speed upgrade (Quick Share's flow): devices on the same router switch to that direct link
      for a big transfer, then back. ~2× only when the PC is on Wi-Fi. Costs: the PC leaves its
      usual Wi-Fi (and internet) while joined; the link shares the phone's Wi-Fi channel; phones
      without dual Wi-Fi leave home Wi-Fi meanwhile. Build only if the real-device test below
      shows the router hop is the limit.
- [x] Android: Wi-Fi lock + partial wake lock while a transfer runs (`stay_awake` / `busy`).
      Android 14+ makes the Wi-Fi lock low-latency, which works only while the app is on screen.
- [ ] Time a 1–2 GB phone→PC and PC→phone transfer over Wi-Fi. Loopback (`speed` test, both
      ends on one PC) costs ~10 CPU-s per GiB; on a PC that's plenty of headroom over Wi-Fi.
      If the phone's CPU turns out to be the limit, profile it with `simpleperf` before changing code.
- [ ] macOS / Linux desktop builds (sound, mic and printing are Windows-only for now)
- [ ] Phone camera as a **real webcam** in Zoom/Teams: today the camera shows in a window. Next:
      Windows 11 virtual camera (`MFCreateVirtualCamera`) with a small Rust camera DLL the
      installer registers once (one admin prompt), fed from the frames we already receive.
      Windows 10: older DirectShow camera. ~1 week.
- [ ] Mic and camera with the phone screen off: move capture into the foreground service
      (types `microphone` / `camera`, Android 14 rules)
- [ ] Print: send big documents as a file transfer instead of one message (lifts the 11 MB cap)
- [ ] **RAM in the tray:** closing the window still only hides it, so the whole WebView2 stays
      alive in the tray (the §2 budget assumes it's destroyed). Destroy `main` on close (the
      `on_window_event` handler); `show_main` and `offer_alert` rebuild it when it's missing,
      e.g. `WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])`. The screen
      must reload its state on mount. The notch is a second always-on webview: set WebView2's
      `MemoryUsageTargetLevel` to Low on it (`with_webview`). Measure private MB of
      bun-connect.exe + its msedgewebview2 children in the tray, before and after.

### Later / maybe (heavy — measure before committing)
- Own virtual microphone instead of VB-Cable: needs a signed audio driver.
- Phone screen mirroring / phone apps in PC windows (TwinDesk needs wireless debugging for it)
- Bluetooth and USB fallback links

### Skipped on purpose
- Calls and SMS from the PC: call-log/SMS permissions are heavily restricted on Google Play.
- Tablet as second screen, virtual gamepad: each needs a Windows driver.
- Folder sync, multi-device mesh, AirPlay receiver, iPhone app: big builds, little daily value.

---

## 5. Project layout

Monorepo: Bun workspaces (JS) + Cargo workspace (Rust). One Tauri app for desktop and Android,
`#[cfg(desktop)]` / `#[cfg(mobile)]` for platform bits. Protocol/pairing/transfer logic lives in
`crates/core` (no Tauri dependency, unit-tested on its own).

```
Bun Connect/
├─ package.json            Bun workspaces + root scripts
├─ Cargo.toml              Cargo workspace + size-optimized release profile
├─ crates/core/src/        Shared Rust (desktop + Android), no Tauri
│  ├─ proto.rs             Message enum
│  ├─ pair.rs              QR payload, token
│  ├─ identity.rs          self-signed cert + fingerprint
│  ├─ net.rs               (next) TLS listen/dial, framing, heartbeat, trusted store
│  ├─ discover.rs          (next) mDNS
│  └─ transfer.rs          (next) file send/recv/resume
└─ apps/app/
   ├─ components.json      shadcn config
   ├─ src/                 React UI
   │  ├─ App.tsx           router by platform + state
   │  ├─ pages/            Pair, Devices, Transfers, Touchpad, Remote, Settings (as built)
   │  ├─ components/ui/    shadcn components (`bunx shadcn@latest add …`)
   │  ├─ lib/utils.ts      shadcn `cn()` helper
   │  └─ index.css         `@import "tailwindcss";` + shadcn theme vars (light/dark)
   └─ src-tauri/
      ├─ tauri.conf.json
      ├─ src/lib.rs        Tauri setup, commands, tray
      ├─ src/input.rs      (next) #[cfg(desktop)] enigo
      └─ gen/android/…     Kotlin plugin: FgService, MulticastLock, MediaStore, ShareIntent
```

---

## 6. Gotchas to plan for

- **Android kills background sockets** → foreground service with persistent notification while connected.
- **mDNS on Android** needs `WifiManager.MulticastLock`, else no packets arrive.
- **Newer Android local-network permission** — check target SDK requirements for LAN access at build time.
- **Windows Firewall** blocks inbound by default → add rule in installer; detect & explain if blocked.
- **Public Wi-Fi / AP isolation** (hotels, colleges) blocks device-to-device → show clear error, suggest hotspot mode.
- **Multiple adapters** (VPN, Hyper-V, WSL vEthernet) → QR lists all IPs, phone tries in parallel.
- **enigo on Linux Wayland** limited → X11 first, libei later.
- **UAC / elevated windows**: SendInput can't control admin windows unless app is elevated — document it.
- **Android file access**: use MediaStore / SAF via Kotlin, not raw paths (scoped storage).

---

## 7. Test checklist per phase
- Pair via QR on same router; reconnect after both apps restart without QR.
- Wrong fingerprint / expired token / replayed token → rejected.
- 4 GB file transfer: RAM flat, resume after Wi-Fi drop.
- Touchpad latency feels instant (< ~20 ms on LAN), no lag during a running file transfer.
- Idle tray RAM (desktop) and background RAM (Android) inside budget table.
