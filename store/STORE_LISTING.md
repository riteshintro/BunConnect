# Microsoft Store listing: Bun Connect

Store ID 9MT9DTJ8X4VL: https://apps.microsoft.com/detail/9MT9DTJ8X4VL
Package identity in `desktop/msix/store.json`. Build the upload with `scripts/build-msix.ps1`.

## Product names (reserved 15 December 2026)

- **Bun Connect – Phone to PC File Transfer & Remote**: product and listing title, also the package display name.
- **Bun Connect**: second reserved name, shown in the Start menu.

## Short title (max 50)

Bun Connect

## Short description (max 500)

Send files between your Android phone and your PC over Wi-Fi, any size, both ways. Use the phone as a remote, mouse and keyboard, see the PC screen on the phone, share the clipboard, get phone notifications on the PC, chat and more. No cloud, no account: everything stays on your own network. Light on your PC: about 35 MB of memory while it runs in the background.

## Description (max 10,000)

Your phone and PC, connected over Wi-Fi.

Bun Connect is one app for everything between your Android phone and your Windows PC. Pair once with a 6-digit code; after that your devices find each other on their own whenever they're on the same Wi-Fi or hotspot. Nothing goes through the cloud.

LIGHT ON YOUR PC
• A native Windows app: about 35 MB of memory while it waits in the tray, so it can stay on all day without slowing your PC down

SEND FILES BOTH WAYS
• Files and whole folders, any size, with progress, cancel and resume
• Drag files onto a device, or paste a screenshot with Ctrl+V to send it
• Snap a photo on the phone and it lands on the PC
• Browse the phone's albums from the PC and save what you pick, or back up new photos automatically

TOP NOTCH
• A small bar at the top of your screen: drop files on it to send them
• See received files there and drag them straight into any app
• Chat with your phone without opening the app

USE YOUR PHONE AS A REMOTE
• Touchpad, air mouse, keyboard and media keys
• Presentation clicker for slides
• A Deck of your own buttons, with ready-made pages for meetings and browsers
• Voice typing: speak on the phone and the text appears on the PC

SEE AND USE A PC FROM YOUR PHONE OR ANOTHER PC
• The PC screen live on the phone: tap to click, drag, pinch to zoom, scroll and type
• Use one Windows PC from another: see its screen in a window and work it with your own mouse and keyboard (that PC asks first)

SHARE MORE
• Shared clipboard: copy on one device, paste on the other, text and pictures (password manager copies are skipped)
• Phone notifications on the PC, with replies, and one-time codes put on the PC clipboard
• Use the phone's microphone and camera on the PC, and play the PC's sound on the phone
• Scan documents with the phone into one clean PDF on the PC
• Print from any phone app on the PC's printers
• Chat between your devices, with files

POWER AND MORE
• Lock, sleep or wake the PC from the phone
• Ring a lost phone, even on silent
• Lock the PC when your phone leaves

PRIVATE BY DESIGN
• No servers, no account, no ads, no tracking
• Devices talk directly over your Wi-Fi, with TLS 1.3 encryption
• Each device asks before it may control the PC, read the clipboard, see photos or notifications
• Free and open source (MIT): https://github.com/riteshintro/BunConnect

For the phone features, you also need the free Bun Connect app on your Android phone (Android 11 or later): get it from https://riteshintro.github.io/BunConnect/

## For 0.3.0 (checked 2027-01-02, not submitted)

The page can stay as it is: nothing has to be added. The Store copy can't add a screen to its own PC and doesn't
mention the driver (policy 10.2.4: apps generally may not depend on drivers that aren't Microsoft's). It can be the second
screen of another PC, which needs no driver here. Only if you want to say so:

- What's new: "Use this PC as a second screen for another PC that runs Bun Connect: open that PC and click Be its screen."
- Notes for certification: "Be its screen shows another paired PC's video full screen (Esc closes it). It installs and needs no driver."

Don't write "second screen for your phone", and don't link to the driver: a reviewer could read it as a dependency.

## What's new in this version

0.2.5:
• In the top notch's chat, drag to select part of a message and press Ctrl+C. Use Copy beside a message to copy it in full.

0.2.4 (Submission 6):
• Fixed: Ctrl+V works again in the chat and every other text box in the app.
• New: paste a copied file or a screenshot into the top notch's chat to send it, as in the main window's chat.
• Since 0.2.3: control another PC from this one. On a paired Windows PC's page, the Control tile shows that PC's screen in your window, and your mouse, scroll wheel and keyboard work it. That PC asks its user first.

0.2.3 (Submission 5, in place of 0.2.2.0, which never went live):
• New: control another PC from this one. On a paired Windows PC's page, the Control tile shows that PC's screen in your window, and your mouse, scroll wheel and keyboard work it. That PC asks its user first.
• Still light on your PC: about 35 MB of memory while it waits in the tray, a fraction of the 130–180 MB the old version used.
• Phones running Bun Connect 0.2.2 or later show up on your PC by their own name, such as "realme 9", instead of "Android phone".
• The phone app's remote for your PC is tidier: its tools are grouped as cards on the PC's page, and each opens with the rest of its group at the top.

0.2.1 (Submission 4):
• Still light on your PC: about 35 MB of memory while it waits in the tray, a fraction of the 130–180 MB the old version used.
• A long chat message no longer stretches the window's content past its edges.
• When your phone stops its camera, the camera view on the PC now closes instead of keeping the last picture.

0.2.0 (Submission 3):
• Rebuilt as a native Windows app, so it uses much less memory: about 35 MB while it waits in the tray, instead of 130–180 MB.
• Looks and works as before.
• Your pairings and chats carry over, so your phone reconnects without pairing again. The Files history list and your theme choice start fresh.

## Features (up to 20, max 200 each)

- Light on memory: about 35 MB of RAM while it waits in the tray
- Send files and folders between phone and PC over Wi-Fi, any size
- Phone as touchpad, keyboard, media remote and presentation clicker
- See and control the PC screen from the phone, or use one Windows PC from another
- Shared clipboard for text and pictures
- Phone notifications on the PC, with replies
- Top notch: drop files to send, drag received files out
- Voice typing from the phone into any PC app
- Use the phone's camera and microphone on the PC
- Scan documents to PDF and print from the phone
- No cloud, no account: encrypted, on your own network

## Search terms (up to 7)

file transfer, phone to pc, send files, android, wifi, remote control, clipboard sync

## Category

Productivity (subcategory: none). Free.

## Privacy policy

Required (the app uses the network, microphone and camera). Paste `store/PRIVACY.md`, or link https://github.com/riteshintro/BunConnect/blob/main/store/PRIVACY.md once pushed.

## Restricted capability reason (runFullTrust)

Bun Connect is a desktop (Win32) app built with Rust (GPUI). It needs full trust to listen for the user's own devices on the local network, send and receive files in folders the user chooses, simulate keyboard and mouse input for the phone remote, and capture the screen when the user shares it with their phone.

## Notes for certification

To test, install the free Android app from https://riteshintro.github.io/BunConnect/ on a phone on the same Wi-Fi as the PC, open Bun Connect on both, tap Pair on the phone and pick the PC, then confirm the 6-digit code on both. Without a phone the PC app opens and shows "Pair a device"; the top notch (Settings → Top notch) and settings can be tried on their own.
