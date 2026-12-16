import { invoke } from "@tauri-apps/api/core";

export type Info = { id: string; name: string; platform: string; port: number; download_dir: string };
/** What a paired device may do here beyond files and chat: control (input, links, clipboard, media,
 * sound, mic, camera), photos, notifs, print. */
export type Perm = "control" | "photos" | "notifs" | "print" | "clipboard" | "files";
export type Peer = {
  id: string;
  name: string;
  platform: string;
  online: boolean;
  auto_accept: boolean;
  allow: Perm[];
  /** It no longer has this device paired (removed there or reinstalled): pair again. */
  unpaired: boolean;
};
export type TState = "offered" | "waiting" | "active" | "done" | "failed" | "declined" | "cancelled";
export type Transfer = {
  job: number;
  peer: string;
  peer_name: string;
  incoming: boolean;
  label: string;
  count: number;
  total: number;
  done: number;
  state: TState;
  error: string | null;
  dir: string | null;
  /** The first file on this device (received: once saved; sent: if picked from a path). */
  path: string | null;
  /** bytes/s, computed in the UI */
  speed?: number;
};
export type Notif = {
  peer: string;
  key: string;
  pkg: string;
  app: string;
  title: string;
  text: string;
  reply: boolean;
  when: number;
  /** One-time code found in it (already copied to the clipboard). */
  code: string | null;
};
export type Media = { title: string; artist: string; app: string; playing: boolean } | null;
export type Share = { uris: string[]; text: string };
/** A phone's battery, storage and Wi-Fi, as its PC sees them. `wifi`: 0-4 bars, -1 when not on Wi-Fi. */
export type PhoneStatus = { battery: number; charging: boolean; storage_free: number; storage_total: number; wifi: number };
/** How the PC treats one app's mirrored notifications ("show" when not listed). */
export type NotifMode = "silent" | "hide";
export type Nearby = { id: string; name: string; platform: string; addr: string; paired: boolean };
/** `files`: names of files sent along (they travel as a normal transfer); `path`: a local copy to preview. */
export type ChatMsg = { id?: number; me: boolean; text: string; at: number; files?: string[]; path?: string };
export type Stream = "listen" | "mic";
export type BuncEvent =
  | { type: "peers"; peers: Peer[] }
  | ({ type: "transfer" } & Transfer)
  | { type: "ask"; peer: string; what: Perm }
  | ({ type: "notif" } & Notif)
  | { type: "share" }
  | { type: "send_pick" }
  | { type: "pair_ask"; id: string; name: string; platform: string; code: string }
  | { type: "chat"; peer: string; text: string; files?: string[]; at?: number; id?: number }
  | { type: "chat_del"; id?: number; peer?: string }
  | { type: "chat_me"; peer: string; msg: ChatMsg }
  | { type: "stream"; what: Stream; peer: string; on: boolean; err?: string | null }
  | { type: "cam"; peer: string; d: string | null }
  | { type: "phone_status"; peer: string; status: PhoneStatus }
  /** PC: the notch asked the main window to show this device. */
  | { type: "open"; peer: string; chat?: boolean };
/** PC: the notch at the top of the screen. `always`: the pill stays (else a thin line until pointed at);
 * `pop`: news slides out for a few seconds while it's hidden; `pos`: 0 = left edge, 0.5 = centre, 1 = right. */
export type NotchCfg = { on: boolean; always: boolean; pop: boolean; pos: number };

export const api = {
  info: () => invoke<Info>("info"),
  pairCode: () => invoke<{ uri: string; svg: string; code: string }>("pair_code"),
  qr: (text: string) => invoke<string>("qr", { text }),
  /** Opens the website (at #section) in the browser. */
  openSite: (section?: string) => invoke<void>("open_site", { section }),
  /** Pair from a scanned QR (bunc://pair?...). */
  pairWith: (code: string) => invoke<Peer>("pair_with", { code }),
  /** Pair by typing the 6-digit code another device shows. */
  pairWithCode: (code: string) => invoke<Peer>("pair_with_code", { code }),
  peers: () => invoke<Peer[]>("peers"),
  forget: (id: string) => invoke<void>("forget", { id }),
  setAutoAccept: (id: string, on: boolean) => invoke<void>("set_auto_accept", { id, on }),
  send: (peer: string, paths: string[]) => invoke<number>("send", { peer, paths }),
  respond: (peer: string, job: number, accept: boolean) => invoke<void>("respond", { peer, job, accept }),
  cancel: (peer: string, job: number) => invoke<void>("cancel", { peer, job }),
  setDownloadDir: (dir: string) => invoke<void>("set_download_dir", { dir }),
  setName: (name: string) => invoke<void>("set_name", { name }),
  /** Open the receive folder: `device`'s own folder, or the top one. */
  openDownloads: (device?: string) => invoke<void>("open_downloads", { device }),
  setAllow: (id: string, what: Perm, on: boolean) => invoke<void>("set_allow", { id, what, on }),
  /** Fire-and-forget feature message (remote input). */
  extSend: (peer: string, v: object) => invoke<void>("ext_send", { peer, v }),
  extRequest: <T = unknown>(peer: string, v: object) => invoke<T>("ext_request", { peer, v }),
  fetchPhotos: (peer: string, uris: string[]) => invoke<number>("fetch_photos", { peer, uris }),
  takeShare: () => invoke<Share | null>("take_share"),
  /** Put text or a picture ({img, mime}) on this device's clipboard. */
  clipSet: (v: unknown) => invoke<void>("clip_set", { v }),
  /** Phone: download files from a PC (see PcFiles). */
  fetchFiles: (peer: string, paths: string[]) => invoke<void>("fetch_files", { peer, paths }),
  /** Open a received file with its usual app. */
  openFile: (path: string) => invoke<void>("open_file", { path }),
  /** PC: File Explorer with the file selected. Phone: open it. */
  showFile: (path: string) => invoke<void>("show_file", { path }),
  /** PC: drag files out into another app; resolves once dropped or cancelled. */
  dragOut: (paths: string[]) => invoke<void>("drag_out", { paths }),
  /** Real names of picked files (Android pickers give content:// links). */
  itemNames: (paths: string[]) => invoke<string[]>("item_names", { paths }),
  /** Write a file we made (a scanned PDF) and get its path, to send it. */
  saveTemp: (name: string, data: string) => invoke<string>("save_temp", { name, data }),
  /** PC: paths of the files copied in File Explorer, if that's what's on the clipboard. */
  clipFiles: () => invoke<string[]>("clip_files"),
  /** PC: files picked with "Send with Bun Connect" in Explorer. */
  takeSendPick: () => invoke<string[]>("take_send_pick"),
  /** PC: the Explorer right-click entry. Leave `on` out to read it. */
  /** "check": a newer version on GitHub, or null. "install": PC restarts into it; phone opens Android's installer. */
  update: (step: "check" | "install") => invoke<{ version: string; notes: string } | null>("update", { step }),
  /** PC: installed from the Microsoft Store (it updates the app). */
  fromStore: () => invoke<boolean>("from_store"),
  explorerMenu: (on?: boolean) => invoke<boolean>("explorer_menu", { on }),
  notifModes: () => invoke<Record<string, NotifMode>>("notif_modes"),
  setNotifMode: (pkg: string, mode: NotifMode | "show") => invoke<void>("set_notif_mode", { pkg, mode }),
  /** Phone: wake a sleeping PC with its network addresses (Wake-on-LAN). */
  wake: (macs: string[]) => invoke<void>("wake", { macs }),
  /** PC: lock Windows when this phone leaves. Leave `on` out to read it. */
  lockOnLeave: (peer: string, on?: boolean) => invoke<boolean>("lock_on_leave", { peer, on }),
  /** Phone-only Kotlin helpers: status, background, notif_settings, app_settings, ask_photos. */
  android: <T = unknown>(v: object) => invoke<T>("android", { v }),
  webStart: (paths: string[]) => invoke<{ urls: string[]; svg: string }>("web_start", { paths }),
  webStop: () => invoke<void>("web_stop"),
  nearby: () => invoke<Nearby[]>("nearby"),
  /** PC, no shared Wi-Fi: phones showing it nearby (network names), or join / leave one; else the joined one. */
  pcDirect: <T = string | null>(op?: "list" | "join" | "leave", ssid?: string) => invoke<T>("pc_direct", { op, ssid }),
  pairNearby: (device: Nearby) => invoke<Peer>("pair_nearby", { device }),
  confirmCode: (id: string) => invoke<string>("confirm_code", { id }),
  answerPair: (id: string, accept: boolean) => invoke<void>("answer_pair", { id, accept }),
  /** Phone: play this PC's sound here. */
  listen: (peer: string, on: boolean) => invoke<void>("listen", { peer, on }),
  /** PC: where the phone's mic plays (pick a virtual cable to use it as a microphone). */
  audioOutputs: () => invoke<{ list: [string, string][]; selected: string | null }>("audio_outputs"),
  setMicOut: (id: string | null) => invoke<void>("set_mic_out", { id }),
  /** PC: stop sending sound to phones and playing their mic. */
  stopStreams: () => invoke<void>("stop_streams"),
  /** PC: start with Windows. Leave `on` out to read it. */
  autostart: (on?: boolean) => invoke<boolean>("autostart", { on }),
  /** PC: keep running in the tray when the window closes. Leave `on` out to read it. */
  keepRunning: (on?: boolean) => invoke<boolean>("keep_running", { on }),
  /** PC: notch settings; saving opens or closes its window. Leave `cfg` out to read them. */
  notch: (cfg?: NotchCfg) => invoke<NotchCfg>("notch", { cfg }),
  /** PC, notch window: size it (logical px) at its place along the top of the screen. */
  notchFit: (w: number, h: number) => invoke<void>("notch_fit", { w, h }),
  /** PC: bring the main window back, at `peer`'s panel (or its chat) if given. */
  openMain: (peer?: string, chat?: boolean) => invoke<void>("open_main", { peer, chat }),
  /** Chat history, kept by the core (chats.db). */
  chatRecent: (limit: number) => invoke<Record<string, ChatMsg[]>>("chat_recent", { limit }),
  /** Keep a message sent from here; every window gets it as a `chat_me` event. */
  chatAdd: (peer: string, msg: ChatMsg) => invoke<void>("chat_add", { peer, msg }),
  chatClear: (peer: string) => invoke<void>("chat_clear", { peer }),
  /** Delete one message; every window gets a `chat_del` event. */
  chatDelete: (id: number) => invoke<void>("chat_delete", { id }),
  /** PC: move received files (in the Bun Connect folder) to the Recycle Bin. */
  trashFiles: (paths: string[]) => invoke<void>("trash_files", { paths }),
  chatImport: (all: Record<string, ChatMsg[]>) => invoke<void>("chat_import", { all }),
};

/** Bytes as base64, in slices (String.fromCharCode takes limited arguments). */
export function b64(buf: ArrayBuffer): string {
  const u = new Uint8Array(buf);
  let s = "";
  for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode(...u.subarray(i, i + 0x8000));
  return btoa(s);
}

export const isPhone = (p: { platform: string } | null | undefined) => p?.platform === "android" || p?.platform === "ios";

export const finished = (s: TState) => s === "done" || s === "failed" || s === "declined" || s === "cancelled";

export function fmtBytes(n: number) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1024 && i < units.length - 1) {
    n /= 1024;
    i++;
  }
  return `${i && n < 10 ? n.toFixed(1) : Math.round(n)} ${units[i]}`;
}

/** Readable text for any rejection: Rust commands reject with strings, Android plugins with `{ message }`. */
export function errMsg(e: unknown): string {
  if (e instanceof Error) return e.message;
  if (typeof e === "string") return e;
  const m = (e as { message?: unknown } | null)?.message;
  return typeof m === "string" ? m : JSON.stringify(e);
}
