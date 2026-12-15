import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ask, open } from "@tauri-apps/plugin-dialog";
import {
  Bell,
  BellRing,
  Camera,
  ChevronLeft,
  ClipboardCopy,
  Files,
  FileText,
  MonitorSmartphone,
  FolderOpen,
  Globe,
  Image,
  MessageSquare,
  Mic,
  MousePointer2,
  Music,
  Plus,
  Power,
  Printer,
  ScanLine,
  Settings as Gear,
  SlidersHorizontal,
  Volume2,
} from "lucide-react";
import { toast } from "sonner";
import { addMsg, Conversation, loadChats, PhoneConversation, removeChat } from "@/components/chat-view";
import { Badge, DeviceCard, DeviceIcon, DeviceScreen, DeviceView, PhoneStatusLine, SectionLabel, Status, type Tile } from "@/components/device-view";
import { FilesView, PhoneFiles } from "@/components/files-view";
import { MediaPanel } from "@/components/media-panel";
import { loadNotifs, Notifs, saveNotifs } from "@/components/notifs";
import { PairDialog } from "@/components/pair-dialog";
import { CamView, MicOutDialog, StreamsBar } from "@/components/pc-streams";
import { PhotosDialog } from "@/components/photos-dialog";
import { DocScan } from "@/components/doc-scan";
import { PcFiles } from "@/components/pc-files";
import { PcScreen } from "@/components/screen";
import { PowerDialog } from "@/components/power";
import { QuickDialog } from "@/components/quick";
import { Remote, type Tab } from "@/components/remote";
import { Settings } from "@/components/settings";
import { TitleBar } from "@/components/title-bar";
import { WebDialog } from "@/components/web-dialog";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Toaster } from "@/components/ui/sonner";
import { autoCheck } from "@/lib/update";
import { Switch } from "@/components/ui/switch";
import {
  api,
  errMsg,
  finished,
  fmtBytes,
  isPhone,
  type BuncEvent,
  type ChatMsg,
  type Info,
  type Notif,
  type NotifMode,
  type Peer,
  type Perm,
  type PhoneStatus,
  type Share,
  type Transfer,
} from "@/lib/api";
import { backupOn, runBackup, setBackup } from "@/lib/backup";
import { addHistory, loadHistory, saveHistory, type HistoryItem } from "@/lib/history";
import { pastedFiles } from "@/lib/paste";
import { askDelete } from "@/lib/delete";
import { useTheme } from "@/lib/theme";
import { cn } from "@/lib/utils";

function notify(t: Transfer) {
  const who = t.peer_name;
  if (t.state === "done") toast.success(t.incoming ? `Received ${t.label} from ${who}` : `Sent ${t.label} to ${who}`);
  else if (t.state === "failed") toast.error(`${t.label}: ${t.error ?? "failed"}`);
  else if (t.state === "declined" && !t.incoming) toast(`${who} declined ${t.label}`);
}

export function App() {
  const [info, setInfo] = useState<Info | null>(null);
  const [peers, setPeers] = useState<Peer[]>([]);
  const [transfers, setTransfers] = useState<Transfer[]>([]); // newest first
  const [pairOpen, setPairOpen] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [always, setAlways] = useState(false);
  const [asks, setAsks] = useState<{ peer: string; what: Perm }[]>([]);
  const [notifs, setNotifs] = useState<Notif[]>(loadNotifs);
  const [modes, setModes] = useState<Record<string, NotifMode>>({});
  const [status, setStatus] = useState<Record<string, PhoneStatus>>({}); // PC: each phone's battery etc.
  const [lockLeave, setLockLeave] = useState<Record<string, boolean>>({}); // PC: lock when this phone leaves
  const [powerFor, setPowerFor] = useState<string | null>(null); // phone: a PC's Power screen
  const [sendPick, setSendPick] = useState<string[]>([]); // PC: picked in Explorer, waiting for a device
  const [quickFor, setQuickFor] = useState<string | null>(null); // PC: a phone's quick actions
  const [pcFilesFor, setPcFilesFor] = useState<string | null>(null); // phone: browsing a PC's files
  const [docFor, setDocFor] = useState<string | null>(null); // phone: scanning pages for a PC
  const [screenFor, setScreenFor] = useState<string | null>(null); // phone: using a PC through its screen
  const [, setBackupTick] = useState(0); // re-render after the backup switch
  const [share, setShare] = useState<Share | null>(null);
  const [remote, setRemote] = useState<{ id: string; tab?: Tab } | null>(null);
  const [openDev, setOpenDev] = useState<string | null>(null); // phone: device screen
  const [selected, setSelected] = useState<string | null>(null); // PC: device panel
  const [clipFor, setClipFor] = useState<string | null>(null);
  const [clipText, setClipText] = useState("");
  const [micOut, setMicOut] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const { dark } = useTheme();
  const [photos, setPhotos] = useState<string | null>(null);
  const [media, setMedia] = useState<string | null>(null);
  const [webOpen, setWebOpen] = useState(false);
  const [bg, setBg] = useState<boolean | null>(null);
  const [pairAsks, setPairAsks] = useState<{ id: string; name: string; code: string }[]>([]);
  const [chats, setChats] = useState<Record<string, ChatMsg[]>>({});
  const [chat, setChat] = useState<string | null>(null);
  const [unread, setUnread] = useState<Record<string, number>>({});
  const [listening, setListening] = useState<string | null>(null);
  const [panel, setPanel] = useState<"device" | "files" | "chat">("device"); // PC: what the device panel shows
  const [filesFor, setFilesFor] = useState<string | null>(null); // phone: a device's Files screen
  const [history, setHistory] = useState<HistoryItem[]>(loadHistory);
  const peersRef = useRef(peers);
  peersRef.current = peers;
  // The conversation on screen: its messages arrive read.
  const chatRef = useRef<string | null>(null);
  const last = useRef(new Map<number, { state: string; done: number; at: number; speed: number }>());
  // Before info arrives, guess from the WebView so a phone never flashes the PC layout.
  const mobile = info ? isPhone(info) : /Android|iPhone/i.test(navigator.userAgent);

  // PC: each connected phone's battery, storage and Wi-Fi, every minute (phones also push battery changes).
  const onlinePhones = mobile ? "" : peers.filter((p) => p.online && isPhone(p)).map((p) => p.id).join(",");
  useEffect(() => {
    if (!onlinePhones) return;
    const get = () =>
      onlinePhones.split(",").forEach((id) =>
        api.extRequest<PhoneStatus>(id, { op: "phone_status" }).then((s) => setStatus((m) => ({ ...m, [id]: s })), () => {}),
      );
    // New photos to this PC, for phones with backup on.
    const backup = () => onlinePhones.split(",").forEach((id) => runBackup(id).catch(() => {}));
    get();
    backup();
    const t = setInterval(get, 60_000);
    const b = setInterval(backup, 600_000);
    return () => (clearInterval(t), clearInterval(b));
  }, [onlinePhones]);

  // Updates from GitHub: a minute after start, then every 6 hours.
  const ready = info !== null;
  useEffect(() => {
    if (!ready) return;
    const run = () => autoCheck(mobile, () => !peersRef.current.some((p) => p.online)).catch(() => {});
    const first = setTimeout(run, 60_000);
    const every = setInterval(run, 6 * 3600_000);
    return () => (clearTimeout(first), clearInterval(every));
  }, [ready, mobile]);

  useEffect(() => {
    const takeShare = () => api.takeShare().then((s) => s && setShare(s));
    const takePick = () => api.takeSendPick().then((l) => l.length && setSendPick((old) => [...old, ...l]), () => {});
    takePick();
    api.info().then(setInfo);
    api.peers().then(setPeers);
    api.notifModes().then(setModes);
    takeShare();
    const un = listen<BuncEvent>("bunc", ({ payload }) => {
      if (payload.type === "peers") return setPeers(payload.peers);
      if (payload.type === "share") return void takeShare();
      if (payload.type === "send_pick") return void takePick();
      if (payload.type === "ask") {
        const { peer, what } = payload;
        return setAsks((l) => (l.some((a) => a.peer === peer && a.what === what) ? l : [...l, { peer, what }]));
      }
      if (payload.type === "notif") {
        const { type: _, ...n } = payload;
        return setNotifs((l) => saveNotifs([n, ...l.filter((x) => x.key !== n.key)]));
      }
      if (payload.type === "phone_status") return setStatus((m) => ({ ...m, [payload.peer]: payload.status }));
      if (payload.type === "open") {
        setSettingsOpen(false); // what the notch opened must not be behind it
        return payload.chat ? showChat.current(payload.peer) : (setSelected(payload.peer), setPanel("device"));
      }
      if (payload.type === "pair_ask") {
        const { id, name, code } = payload;
        // The other device gives up after a minute; so do we.
        setTimeout(() => setPairAsks((l) => l.filter((a) => a.id !== id)), 60_000);
        return setPairAsks((l) => [...l.filter((a) => a.id !== id), { id, name, code }]);
      }
      if (payload.type === "chat_del") {
        const { id, peer } = payload;
        return setChats((c) =>
          peer ? removeChat(c, peer) : Object.fromEntries(Object.entries(c).map(([k, l]) => [k, l.filter((m) => m.id !== id)])),
        );
      }
      if (payload.type === "chat_me") {
        // Sent from here, the notch included: answered, so read.
        setUnread((u) => ({ ...u, [payload.peer]: 0 }));
        return setChats((c) => addMsg(c, payload.peer, payload.msg));
      }
      if (payload.type === "chat") {
        const { peer, text, files, at, id } = payload;
        setChats((c) => addMsg(c, peer, { id, me: false, text, files, at: at ?? Date.now() }));
        if (chatRef.current !== peer) {
          setUnread((u) => ({ ...u, [peer]: (u[peer] ?? 0) + 1 }));
          const name = peersRef.current.find((p) => p.id === peer)?.name ?? "Message";
          const desc = text || `Sending you ${files?.length ?? 0} file${files?.length === 1 ? "" : "s"}`;
          toast(name, { description: desc.slice(0, 140), action: { label: "Reply", onClick: () => showChat.current(peer) } });
        }
        return;
      }
      if (payload.type === "stream") {
        if (payload.what === "listen" && !payload.on) {
          setListening((l) => (l === payload.peer ? null : l));
          if (payload.err) toast.error(`PC sound: ${payload.err}`);
        }
        return;
      }
      if (payload.type !== "transfer") return;
      const { type: _, ...t } = payload;
      const prev = last.current.get(t.job);
      const now = performance.now();
      let speed = prev?.speed ?? 0;
      if (prev && t.state === "active" && now > prev.at) {
        const inst = ((t.done - prev.done) * 1000) / (now - prev.at);
        speed = speed ? speed * 0.7 + inst * 0.3 : inst; // smooth the jumpy instant rate
      }
      last.current.set(t.job, { state: t.state, done: t.done, at: now, speed });
      if (prev?.state !== t.state) notify(t);
      if (finished(t.state)) {
        // Done one way or another: it moves from "in progress" to the history.
        setHistory((h) => addHistory(h, t));
        return setTransfers((list) => list.filter((x) => x.job !== t.job));
      }
      setTransfers((list) => {
        const next = { ...t, speed };
        return list.some((x) => x.job === t.job) ? list.map((x) => (x.job === t.job ? next : x)) : [next, ...list];
      });
    });
    return () => void un.then((f) => f());
  }, []);

  useEffect(() => {
    loadChats(undefined, true).then(setChats, (e) => toast.error(errMsg(e)));
  }, []);
  /** Keep a message sent from here (it then shows up through the `chat_me` event). */
  const keepMine = (peer: string, m: ChatMsg) => void api.chatAdd(peer, m).catch((e) => toast.error(errMsg(e)));

  const sendTo = useCallback(async (peer: Peer, paths: string[] | string | null) => {
    const list = paths == null ? [] : Array.isArray(paths) ? paths : [paths];
    if (!list.length) return;
    try {
      await api.send(peer.id, list);
    } catch (e) {
      toast.error(errMsg(e));
    }
  }, []);

  // PC, a device's Files open: Ctrl+V sends what's pasted (a screenshot, files copied in Explorer).
  const pasteTo = !mobile && panel === "files" ? (peers.find((p) => p.id === selected) ?? peers[0]) : undefined; // the device shown
  useEffect(() => {
    if (!pasteTo?.online) return;
    const onPaste = (e: ClipboardEvent) => {
      if ((e.target as Element | null)?.closest?.("input, textarea")) return; // typing somewhere
      pastedFiles(e)?.then((p) => sendTo(pasteTo, p), (err) => toast.error(errMsg(err)));
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [pasteTo, sendTo]);

  // Desktop: drop files onto a device (or anywhere, if only one device is connected).
  useEffect(() => {
    const un = getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (payload.type === "enter" || payload.type === "over") return setDragging(true);
      setDragging(false);
      if (payload.type !== "drop") return;
      const dpr = window.devicePixelRatio || 1;
      const el = document
        .elementFromPoint(payload.position.x / dpr, payload.position.y / dpr)
        ?.closest<HTMLElement>("[data-peer]");
      const online = peersRef.current.filter((p) => p.online);
      const target = el ? online.find((p) => p.id === el.dataset.peer) : online.length === 1 ? online[0] : undefined;
      if (target) {
        sendTo(target, payload.paths);
        setSelected(target.id);
        setPanel("files"); // the PC shows the progress in that device's Files
      }
      else toast(online.length ? "Drop the files onto a connected device." : "No device is connected.");
    });
    return () => void un.then((f) => f());
  }, [sendTo]);

  useEffect(() => {
    if (mobile) api.android<{ background: boolean }>({ op: "status" }).then((s) => setBg(s.background), () => {});
  }, [mobile]);

  /** Allow/deny a paired device something; on the phone, also get the Android access it needs. */
  async function setPerm(p: Peer, what: Perm, on: boolean) {
    await api.setAllow(p.id, what, on);
    if (!on || !mobile) return;
    const st = await api.android<{ notif_access: boolean; photos: boolean }>({ op: "status" }).catch(() => null);
    if (what === "notifs" && st && !st.notif_access) {
      toast("Turn on notification access for Bun Connect. If Android says it's restricted: App info → ⋮ → Allow restricted settings.", {
        duration: 12000,
      });
      api.android({ op: "notif_settings" });
    }
    if (what === "photos" && st && !st.photos) api.android({ op: "ask_photos" });
  }

  const permLabels: Record<Perm, string> = mobile
    ? {
        control: "Control media, volume and flashlight on this phone",
        notifs: "Show this phone's notifications on it",
        photos: "Browse photos on this phone",
        print: "",
        clipboard: "Share clipboard (send yours with the “Send clipboard” quick setting)",
        files: "",
      }
    : {
        control: "Control this PC (mouse, keyboard, media, links, sound, mic, camera, screen)",
        notifs: "",
        photos: "",
        print: "Print on this PC's printers",
        clipboard: "Share clipboard (what you copy here goes there)",
        files: "Browse and download files on this PC",
      };
  const askText: Record<Perm, string> = {
    control: mobile
      ? "control media, volume and the flashlight on this phone"
      : "control this PC: see and use its screen, mouse, keyboard, media, links, the clipboard, its sound, and using the phone's mic and camera",
    photos: "browse the photos and videos on this phone",
    notifs: "answer notifications on this phone",
    print: "print on this PC's printers",
    clipboard: "share clipboards with this device. Turn on “Share clipboard” for it on both devices",
    files: "browse and download files on this PC",
  };
  const pairAsk = pairAsks[0];
  function answerPair(accept: boolean) {
    if (!pairAsk) return;
    api.answerPair(pairAsk.id, accept);
    setPairAsks((l) => l.slice(1));
  }
  async function toggleListen(p: Peer) {
    const on = listening !== p.id;
    try {
      await api.listen(p.id, on);
      setListening(on ? p.id : null);
    } catch (e) {
      toast.error(errMsg(e));
    }
  }
  const chatPeer = chat ? peers.find((p) => p.id === chat) : undefined;
  const ask0 = asks[0];
  const askPeer = ask0 && peers.find((p) => p.id === ask0.peer);
  const closeRemote = useCallback(() => setRemote(null), []);
  const remotePeer = remote ? peers.find((p) => p.id === remote.id) : undefined;
  const photosPeer = photos ? peers.find((p) => p.id === photos) : undefined;
  const powerPeer = powerFor ? peers.find((p) => p.id === powerFor) : undefined;

  const shareUrl = share?.text.match(/https?:\/\/\S+/)?.[0];
  async function shareTo(p: Peer, how: "files" | "open" | "clip") {
    const s = share!;
    setShare(null);
    try {
      if (how === "files") await api.send(p.id, s.uris);
      else if (how === "open") {
        await api.extRequest(p.id, { op: "open", target: shareUrl });
        toast.success(`Opened on ${p.name}`);
      } else {
        await api.extRequest(p.id, { op: "clip", text: s.text });
        toast.success(`Copied to ${p.name}`);
      }
    } catch (e) {
      toast.error(errMsg(e));
    }
  }

  const offer = transfers.find((t) => t.incoming && t.state === "offered");
  async function answer(t: Transfer, accept: boolean, always = false) {
    try {
      if (accept && always) await api.setAutoAccept(t.peer, true);
      await api.respond(t.peer, t.job, accept);
    } catch (e) {
      toast.error(errMsg(e));
    }
  }
  async function answerOffer(accept: boolean) {
    if (offer) await answer(offer, accept, always);
    setAlways(false);
  }

  async function forget(p: Peer) {
    if (await ask(`Remove ${p.name}? You will need to pair it again to reconnect.`, { kind: "warning" }))
      api.forget(p.id);
  }

  const byId = (id: string | null) => (id ? peers.find((p) => p.id === id) : undefined);
  const openPeer = byId(openDev);
  const sel = byId(selected) ?? peers[0];
  const selPhone = !mobile && sel && isPhone(sel) ? sel.id : "";
  useEffect(() => {
    if (selPhone) api.lockOnLeave(selPhone).then((v) => setLockLeave((m) => ({ ...m, [selPhone]: v })), () => {});
  }, [selPhone]);
  const clipPeer = byId(clipFor);
  const closeDev = useCallback(() => setOpenDev(null), []);
  chatRef.current = mobile ? chat : panel === "chat" ? (sel?.id ?? null) : null;
  /** A device's conversation: full screen on the phone, in the device panel on the PC. */
  const openChat = (id: string) => {
    setChat(id);
    setUnread((u) => ({ ...u, [id]: 0 }));
    if (!mobile) {
      setSelected(id);
      setPanel("chat");
    }
  };
  const showChat = useRef(openChat);
  showChat.current = openChat;
  /** A device's Files: full screen on the phone, in the device panel on the PC. */
  const goFiles = (p: Peer) => {
    if (mobile) setFilesFor(p.id);
    else {
      setSelected(p.id);
      setPanel("files");
    }
  };
  const waitingFrom = (id: string) => transfers.filter((t) => t.incoming && t.state === "offered" && t.peer === id).length;
  const filesPeer = byId(filesFor);
  const covered = mobile && !!(openPeer || remotePeer || chatPeer || filesPeer);
  const pickFiles = async (p: Peer) => sendTo(p, await open({ multiple: true }));
  /** Chat: send files and show them in the conversation. */
  async function attachTo(p: Peer) {
    const picked = await open({ multiple: true });
    await attachPaths(p, picked == null ? [] : Array.isArray(picked) ? picked : [picked]);
  }
  async function attachPaths(p: Peer, list: string[]) {
    if (!list.length) return;
    try {
      const files = await api.itemNames(list);
      await api.send(p.id, list);
      await api.extRequest(p.id, { op: "chat", text: "", files });
      keepMine(p.id, { me: true, text: "", files, path: list.length === 1 ? list[0] : undefined, at: Date.now() });
    } catch (e) {
      toast.error(errMsg(e));
    }
  }
  const fileDir = (p: Peer) => info && `${info.download_dir}/${p.name}`;
  const pickFolder = async (p: Peer) => sendTo(p, await open({ directory: true, multiple: true }));
  const permsFor = (p: Peer) =>
    (mobile ? (isPhone(p) ? [] : (["control", "notifs", "photos", "clipboard"] as Perm[])) : (["control", "files", "print", "clipboard"] as Perm[])).map((what) => ({
      what,
      label: permLabels[what],
    }));
  function printSetup() {
    toast("Turn on Bun Connect under Print services. Then print from any app and pick your PC's printer.", { duration: 10000 });
    api.android({ op: "print_settings" }).catch((e) => toast.error(errMsg(e)));
  }
  async function sendClip() {
    if (!clipPeer) return;
    try {
      await api.extRequest(clipPeer.id, { op: "clip", text: clipText });
      toast.success(`Copied to ${clipPeer.name}`);
      setClipFor(null);
      setClipText("");
    } catch (e) {
      toast.error(errMsg(e));
    }
  }

  /** What this device can do with `p`, as tiles on its screen. */
  function tilesFor(p: Peer): Tile[] {
    const n = unread[p.id];
    const chatTile: Tile = { label: "Chat", sub: n ? `${n} new` : "Messages", icon: MessageSquare, badge: n, offline: true, onClick: () => openChat(p.id) };
    const w = waitingFrom(p.id);
    const filesTile: Tile = { label: "Files", sub: w ? `${w} waiting` : "Send and history", icon: Files, badge: w, offline: true, onClick: () => goFiles(p) };
    if (isPhone(p) === mobile) return [filesTile, chatTile]; // phone and phone, or PC and PC
    if (mobile) {
      const rem = (tab: Tab) => () => setRemote({ id: p.id, tab });
      const on = listening === p.id;
      return [
        filesTile,
        chatTile,
        { label: "Remote", sub: "Mouse, keys, slides", icon: MousePointer2, onClick: rem("pad") },
        { label: "PC sound", sub: on ? "Playing here" : "Play it here", icon: Volume2, active: on, onClick: () => toggleListen(p) },
        { label: "Scan", sub: "Type codes on PC", icon: ScanLine, onClick: rem("scan") },
        { label: "Cam & mic", sub: "Use them on the PC", icon: Camera, onClick: rem("cam") },
        { label: "Media", sub: "Play, skip, volume", icon: Music, onClick: rem("media") },
        {
          label: "Clipboard",
          sub: "Copy text to PC",
          icon: ClipboardCopy,
          onClick: () => {
            setClipFor(p.id);
            // Start with what's on the phone's clipboard (readable now: the app is on screen).
            api.android<string>({ op: "clip_get" }).then((t) => t && setClipText(t), () => {});
          },
        },
        { label: "Print", sub: "On its printers", icon: Printer, onClick: printSetup },
        { label: "PC files", sub: "Browse and download", icon: FolderOpen, onClick: () => setPcFilesFor(p.id) },
        { label: "Doc scan", sub: "Pages to PDF on PC", icon: FileText, onClick: () => setDocFor(p.id) },
        { label: "PC screen", sub: "See and use it", icon: MonitorSmartphone, onClick: () => setScreenFor(p.id) },
        { label: "Power", sub: p.online ? "Lock, sleep, shut down" : "Wake it up", icon: Power, offline: true, onClick: () => setPowerFor(p.id) },
      ];
    }
    const count = notifs.filter((x) => x.peer === p.id).length;
    return [
      filesTile,
      chatTile,
      { label: "Photos", sub: "Browse by album", icon: Image, onClick: () => setPhotos(p.id) },
      { label: "Media", sub: "Play, skip, volume", icon: Music, onClick: () => setMedia(p.id) },
      {
        label: "Notifications",
        sub: count ? `${count} below` : "Codes copied for you",
        icon: Bell,
        onClick: () =>
          count
            ? document.getElementById("notifs")?.scrollIntoView({ behavior: "smooth" })
            : toast("On the phone, open this PC in Bun Connect and turn on “Show this phone's notifications on it”.", { duration: 8000 }),
      },
      {
        label: "Camera",
        sub: "Start it on the phone",
        icon: Camera,
        onClick: () => toast("On the phone, open this PC and tap Camera. It shows here full-window.", { duration: 8000 }),
      },
      { label: "Phone mic", sub: "Choose where it plays", icon: Mic, onClick: () => setMicOut(true) },
      { label: "Ring", sub: "Find the phone", icon: BellRing, onClick: () => ringPhone(p) },
      { label: "Quick actions", sub: "Flashlight, volume", icon: SlidersHorizontal, onClick: () => setQuickFor(p.id) },
    ];
  }

  async function ringPhone(p: Peer) {
    try {
      await api.extRequest(p.id, { op: "ring" });
      toast(`Ringing ${p.name} for 30 seconds`, {
        duration: 30_000,
        action: { label: "Stop", onClick: () => void api.extRequest(p.id, { op: "ring", on: false }).catch(() => {}) },
      });
    } catch (e) {
      toast.error(errMsg(e));
    }
  }

  async function toggleLockLeave(p: Peer, on: boolean) {
    try {
      const v = await api.lockOnLeave(p.id, on);
      setLockLeave((m) => ({ ...m, [p.id]: v }));
    } catch (e) {
      toast.error(errMsg(e));
    }
  }

  /** One chat message; a received file can go to the Recycle Bin with it (PC). */
  async function deleteMsg(p: Peer, m: ChatMsg) {
    if (m.id == null) return;
    const dir = fileDir(p);
    const files = !mobile && !m.me && dir && m.files?.length ? m.files.map((f) => `${dir}/${f}`) : [];
    const how = await askDelete("message", "chat", files);
    if (!how) return;
    try {
      if (how === "file") await api.trashFiles(files);
      await api.chatDelete(m.id); // shows up as `chat_del`
    } catch (e) {
      toast.error(errMsg(e));
    }
  }
  /** One file history entry; a received file can go to the Recycle Bin with it (PC). */
  async function deleteHistory(h: HistoryItem) {
    const files = !mobile && h.incoming && h.state === "done" && h.path ? [h.path] : [];
    const how = await askDelete("entry", "history", files);
    if (!how) return;
    try {
      if (how === "file") await api.trashFiles(files);
      setHistory((l) => saveHistory(l.filter((x) => x !== h)));
    } catch (e) {
      toast.error(errMsg(e));
    }
  }

  async function clearChat(p: Peer) {
    if (await ask(`Delete this chat with ${p.name}? This only clears it on this device.`, { kind: "warning" })) {
      try {
        await api.chatClear(p.id); // shows up as `chat_del`
      } catch (e) {
        toast.error(errMsg(e));
      }
      setChat(null);
    }
  }
  const sendHistoryClear = async () => {
    if (await ask("Clear the file history on this device? The files themselves stay where they are.", { kind: "warning" }))
      setHistory(saveHistory([]));
  };
  const offerInline = mobile ? filesFor === offer?.peer : panel === "files" && sel?.id === offer?.peer;

  return (
    <>
    {/* PC: a fixed window, title bar on top; only the device list and the device card scroll. */}
    <div className={mobile ? "contents" : "flex h-svh flex-col overflow-hidden"}>
    {!mobile && (
      <TitleBar name={info?.name} onShare={() => setWebOpen(true)} onPair={() => setPairOpen(true)} onSettings={() => setSettingsOpen(true)} />
    )}
    {mobile && (
      <header inert={covered} className="sticky top-0 z-20 flex items-center gap-3 border-b bg-background/85 px-safe pt-safe pb-3 backdrop-blur">
        <img src="/logo.png" alt="" className="h-8 w-auto shrink-0 dark:invert" />
        <div className="min-w-0 flex-1">
          <h1 className="truncate text-[17px] leading-tight font-semibold">Bun Connect</h1>
          <p className="truncate text-xs text-muted-foreground">{info?.name ?? "Starting…"}</p>
        </div>
        <Button variant="ghost" size="icon" className="size-11 rounded-xl" onClick={() => setWebOpen(true)} title="Share with a browser" aria-label="Share with a browser">
          <Globe className="size-5" />
        </Button>
        <Button variant="ghost" size="icon" className="size-11 rounded-xl" onClick={() => setSettingsOpen(true)} title="Settings" aria-label="Settings">
          <Gear className="size-5" />
        </Button>
      </header>
    )}
    <main
      className={cn(
        "mx-auto flex w-full min-w-0 flex-col gap-5",
        mobile ? "min-h-[calc(100svh-4rem)] max-w-2xl px-safe pt-4 pb-safe" : "min-h-0 max-w-6xl flex-1 px-4 py-5 sm:px-6",
      )}
    >
      {/* Hidden from screen readers while a full-screen view covers it. */}
      <div className="contents" inert={covered}>
      {peers.length === 0 ? (
        <div className="flex flex-col items-center gap-3 rounded-2xl border border-dashed px-4 py-12 text-center">
          <img src="/logo.png" alt="" className="h-14 w-auto opacity-60 dark:invert" />
          <p className="max-w-xs text-sm text-muted-foreground">No devices yet. Pair your phone or another PC on the same Wi-Fi.</p>
          <Button onClick={() => setPairOpen(true)}>
            <Plus /> Pair a device
          </Button>
        </div>
      ) : mobile ? (
        <section className="flex flex-col gap-2">
          <SectionLabel
            action={
              <Button size="sm" variant="ghost" className="h-9 text-sm" onClick={() => setPairOpen(true)}>
                <Plus /> Pair
              </Button>
            }
          >
            Devices
          </SectionLabel>
          {peers.map((p) => (
            <DeviceCard
              key={p.id}
              p={p}
              unread={unread[p.id]}
              listening={listening === p.id}
              onOpen={() => setOpenDev(p.id)}
              onFiles={() => goFiles(p)}
              onChat={() => openChat(p.id)}
              onRemote={() => setRemote({ id: p.id })}
              onStopListen={() => toggleListen(p)}
            />
          ))}
        </section>
      ) : (
        <div className="flex min-h-0 flex-1 gap-5">
          <aside className="flex w-60 shrink-0 flex-col gap-2 overflow-y-auto pr-1 lg:w-72">
            <SectionLabel>Devices</SectionLabel>
            {peers.map((p) => (
              <button
                key={p.id}
                data-peer={p.id}
                onClick={() => {
                  setSelected(p.id);
                  setPanel("device");
                }}
                aria-current={sel?.id === p.id}
                className={cn(
                  "flex min-h-16 items-center gap-3 rounded-2xl border p-3 text-left transition-colors hover:bg-muted/50",
                  sel?.id === p.id && "border-foreground/40 bg-card",
                  dragging && p.online && "border-dashed border-primary bg-accent",
                )}
              >
                <DeviceIcon p={p} className="size-10" />
                <span className="min-w-0 flex-1">
                  <span className={cn("block truncate font-semibold", !p.online && "text-muted-foreground")}>{p.name}</span>
                  <Status p={p} battery={status[p.id]?.battery} />
                </span>
                <Badge n={(unread[p.id] ?? 0) + waitingFrom(p.id)} />
              </button>
            ))}
            <Button variant="outline" className="h-12 rounded-2xl border-dashed text-muted-foreground" onClick={() => setPairOpen(true)}>
              <Plus /> Pair a device
            </Button>
            {peers.some((p) => p.online) && <p className="px-1 text-xs text-muted-foreground">Drop files on a device to send them.</p>}
            <StreamsBar peers={peers} />
          </aside>
          {sel && (
            <div
              data-peer={sel.id}
              className={cn(
                "min-w-0 flex-1 rounded-3xl border bg-card",
                panel === "chat" ? "overflow-hidden" : "overflow-y-auto p-5 sm:p-6",
                dragging && sel.online && "border-dashed border-primary",
              )}
            >
              {panel === "files" ? (
                <div className="flex flex-col gap-4">
                  <Button variant="ghost" className="-ml-3 h-10 self-start text-muted-foreground" onClick={() => setPanel("device")}>
                    <ChevronLeft className="size-5" /> {sel.name}
                  </Button>
                  <FilesView
                    mobile={false}
                    info={info}
                    target={sel}
                    transfers={transfers}
                    history={history}
                    onSendFiles={pickFiles}
                    onSendFolder={pickFolder}
                    onAnswer={(t, accept) => answer(t, accept)}
                    onClearHistory={sendHistoryClear}
                    onDeleteHistory={deleteHistory}
                  />
                </div>
              ) : panel === "chat" ? (
                <div className="h-full">
                  <Conversation
                    peer={sel}
                    msgs={chats[sel.id] ?? []}
                    onSent={(text) => keepMine(sel.id, { me: true, text, at: Date.now() })}
                    onAttach={() => attachTo(sel)}
                    onPasteFiles={(paths) => attachPaths(sel, paths)}
                    fileDir={fileDir(sel) ?? undefined}
                    onClear={() => clearChat(sel)}
                    onDelete={(m) => deleteMsg(sel, m)}
                    onBack={() => setPanel("device")}
                  />
                </div>
              ) : (
              <DeviceView
                p={sel}
                mobile={false}
                tiles={tilesFor(sel)}
                tilesLabel={isPhone(sel) ? "Use the phone" : "Features"}
                perms={permsFor(sel)}
                onSend={() => {
                  setPanel("files");
                  pickFiles(sel);
                }}
                onSendFolder={() => {
                  setPanel("files");
                  pickFolder(sel);
                }}
                onAutoAccept={(on) => api.setAutoAccept(sel.id, on)}
                onPerm={(w, on) => setPerm(sel, w, on)}
                onForget={() => forget(sel)}
                status={isPhone(sel) && sel.online ? <PhoneStatusLine s={status[sel.id]} /> : undefined}
                extraSettings={
                  isPhone(sel) ? (
                    <>
                    <label className="flex min-h-14 items-center gap-3 px-4 py-2">
                      <span className="flex-1">
                        <span className="block text-sm font-medium">Back up new photos to this PC</span>
                        <span className="block text-xs text-muted-foreground">
                          Photos and videos taken from now on, every 10 minutes while connected. Saved to its folder.
                        </span>
                      </span>
                      <Switch
                        checked={backupOn(sel.id)}
                        onCheckedChange={(on) => {
                          setBackup(sel.id, on);
                          setBackupTick((n) => n + 1);
                          if (on) toast("Backup is on. On the phone, allow “Browse photos” for this PC if it asks.");
                        }}
                      />
                    </label>
                    <label className="flex min-h-14 items-center gap-3 px-4 py-2">
                      <span className="flex-1">
                        <span className="block text-sm font-medium">Lock this PC when the phone leaves</span>
                        <span className="block text-xs text-muted-foreground">After it's been disconnected for 30 seconds.</span>
                      </span>
                      <Switch checked={!!lockLeave[sel.id]} onCheckedChange={(on) => toggleLockLeave(sel, on)} />
                    </label>
                    </>
                  ) : undefined
                }
              >
                {isPhone(sel) && (
                  <div id="notifs" className="scroll-mt-4">
                    <Notifs
                      list={notifs.filter((n) => n.peer === sel.id)}
                      modes={modes}
                      onModes={setModes}
                      onClear={(key) =>
                        setNotifs((l) =>
                          saveNotifs(
                            key === undefined
                              ? l.filter((n) => n.peer !== sel.id)
                              : key.startsWith("pkg:")
                                ? l.filter((n) => `pkg:${n.pkg}` !== key)
                                : l.filter((n) => n.key !== key),
                          ),
                        )
                      }
                    />
                  </div>
                )}
              </DeviceView>
              )}
            </div>
          )}
        </div>
      )}



      </div>

      {settingsOpen && (
        <Settings
          info={info}
          mobile={mobile}
          onInfo={setInfo}
          modes={modes}
          onModes={setModes}
          bg={bg}
          onBg={(on) => api.android({ op: "background", on }).then(() => setBg(on), (e) => toast.error(errMsg(e)))}
          onClose={() => setSettingsOpen(false)}
        />
      )}

      <PairDialog open={pairOpen} onOpenChange={setPairOpen} mobile={mobile} peers={peers} />

      <Dialog open={!!offer && !offerInline} onOpenChange={(o) => !o && answerOffer(false)}>
        {offer && (
          <DialogContent showCloseButton={false}>
            <DialogHeader>
              <DialogTitle>{offer.peer_name} wants to send you files</DialogTitle>
              <DialogDescription>
                {offer.label} · {offer.count} file{offer.count === 1 ? "" : "s"} · {fmtBytes(offer.total)}
              </DialogDescription>
            </DialogHeader>
            <label className="flex items-center gap-2 text-sm">
              <Switch checked={always} onCheckedChange={setAlways} />
              Always accept from {offer.peer_name}
            </label>
            <DialogFooter>
              <Button variant="outline" onClick={() => answerOffer(false)}>
                Decline
              </Button>
              <Button onClick={() => answerOffer(true)}>Accept</Button>
            </DialogFooter>
          </DialogContent>
        )}
      </Dialog>

      <Dialog open={!!ask0} onOpenChange={(o) => !o && setAsks((l) => l.slice(1))}>
        {ask0 && (
          <DialogContent showCloseButton={false}>
            <DialogHeader>
              <DialogTitle>Allow {askPeer?.name ?? "this device"}?</DialogTitle>
              <DialogDescription>
                It wants to {askText[ask0.what]}. You can change this later under the device.
              </DialogDescription>
            </DialogHeader>
            <DialogFooter>
              <Button variant="outline" onClick={() => setAsks((l) => l.slice(1))}>
                Not now
              </Button>
              <Button
                onClick={() => {
                  if (askPeer) setPerm(askPeer, ask0.what, true);
                  setAsks((l) => l.slice(1));
                }}
              >
                Allow
              </Button>
            </DialogFooter>
          </DialogContent>
        )}
      </Dialog>

      <Dialog open={sendPick.length > 0} onOpenChange={(o) => !o && setSendPick([])}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Send to which device?</DialogTitle>
            <DialogDescription className="break-all">
              {sendPick.length === 1
                ? sendPick[0].split(/[\\/]/).pop()
                : `${sendPick.length} items: ${sendPick.slice(0, 3).map((f) => f.split(/[\\/]/).pop()).join(", ")}${sendPick.length > 3 ? "…" : ""}`}
            </DialogDescription>
          </DialogHeader>
          <div className="flex flex-col gap-2">
            {peers.map((p) => (
              <button
                key={p.id}
                disabled={!p.online}
                onClick={() => {
                  sendTo(p, sendPick);
                  setSendPick([]);
                  setSelected(p.id);
                  setPanel("files");
                }}
                className="flex min-h-14 items-center gap-3 rounded-xl border p-3 text-left transition-colors hover:bg-muted/50 disabled:opacity-50"
              >
                <DeviceIcon p={p} className="size-9" />
                <span className="min-w-0 flex-1">
                  <span className="block truncate font-medium">{p.name}</span>
                  <Status p={p} />
                </span>
              </button>
            ))}
            {!peers.length && <p className="text-sm text-muted-foreground">No paired devices yet. Pair one first.</p>}
          </div>
        </DialogContent>
      </Dialog>

      <Dialog open={!!share} onOpenChange={(o) => !o && setShare(null)}>
        {share && (
          <DialogContent>
            <DialogHeader>
              <DialogTitle>Send to PC</DialogTitle>
              <DialogDescription className="break-all">
                {share.uris.length
                  ? `${share.uris.length} item${share.uris.length === 1 ? "" : "s"}`
                  : (shareUrl ?? share.text).slice(0, 200)}
              </DialogDescription>
            </DialogHeader>
            {peers.some((p) => p.online) ? (
              peers
                .filter((p) => p.online)
                .map((p) => (
                  <div key={p.id} className="flex flex-wrap items-center gap-2 rounded-lg border p-3">
                    <span className="min-w-0 flex-1 truncate font-medium">{p.name}</span>
                    {share.uris.length > 0 && (
                      <Button size="sm" onClick={() => shareTo(p, "files")}>
                        Send
                      </Button>
                    )}
                    {!share.uris.length && shareUrl && !isPhone(p) && (
                      <Button size="sm" onClick={() => shareTo(p, "open")}>
                        Open link
                      </Button>
                    )}
                    {!share.uris.length && !isPhone(p) && (
                      <Button size="sm" variant="outline" onClick={() => shareTo(p, "clip")}>
                        Copy
                      </Button>
                    )}
                  </div>
                ))
            ) : (
              <p className="text-sm text-muted-foreground">
                No device is connected. Open Bun Connect on your PC, on the same Wi-Fi.
              </p>
            )}
          </DialogContent>
        )}
      </Dialog>

      <Dialog open={!!media} onOpenChange={(o) => !o && setMedia(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Playing on {peers.find((p) => p.id === media)?.name}</DialogTitle>
          </DialogHeader>
          {media && <MediaPanel peer={media} />}
        </DialogContent>
      </Dialog>

      <Dialog open={!!pairAsk} onOpenChange={(o) => !o && answerPair(false)}>
        {pairAsk && (
          <DialogContent showCloseButton={false}>
            <DialogHeader>
              <DialogTitle>Pair with {pairAsk.name}?</DialogTitle>
              <DialogDescription>Allow only if {pairAsk.name} shows the same code.</DialogDescription>
            </DialogHeader>
            <p className="text-center font-mono text-4xl font-semibold tracking-widest">{pairAsk.code}</p>
            <DialogFooter>
              <Button variant="outline" onClick={() => answerPair(false)}>
                Deny
              </Button>
              <Button onClick={() => answerPair(true)}>Allow</Button>
            </DialogFooter>
          </DialogContent>
        )}
      </Dialog>

      {mobile && filesPeer && (
        <PhoneFiles
          mobile
          info={info}
          target={filesPeer}
          transfers={transfers}
          history={history}
          onSendFiles={pickFiles}
          onSendFolder={pickFolder}
          onAnswer={(t, accept) => answer(t, accept)}
          onClearHistory={sendHistoryClear}
          onDeleteHistory={deleteHistory}
          onBack={() => setFilesFor(null)}
        />
      )}
      {mobile && chatPeer && (
        <PhoneConversation
          peer={chatPeer}
          msgs={chats[chatPeer.id] ?? []}
          onSent={(text) => keepMine(chatPeer.id, { me: true, text, at: Date.now() })}
          onAttach={() => attachTo(chatPeer)}
          onPasteFiles={(paths) => attachPaths(chatPeer, paths)}
          fileDir={fileDir(chatPeer) ?? undefined}
          onClear={() => clearChat(chatPeer)}
          onDelete={(m) => deleteMsg(chatPeer, m)}
          onBack={() => setChat(null)}
        />
      )}
      {!mobile && <CamView peers={peers} />}
      {photosPeer && <PhotosDialog peer={photosPeer} onClose={() => setPhotos(null)} />}
      {powerPeer && <PowerDialog peer={powerPeer} onClose={() => setPowerFor(null)} />}
      {quickFor && byId(quickFor) && <QuickDialog peer={byId(quickFor)!} onClose={() => setQuickFor(null)} />}
      {pcFilesFor && byId(pcFilesFor) && <PcFiles peer={byId(pcFilesFor)!} onClose={() => setPcFilesFor(null)} />}
      {docFor && byId(docFor) && <DocScan peer={byId(docFor)!} onClose={() => setDocFor(null)} />}
      {screenFor && byId(screenFor) && <PcScreen peer={byId(screenFor)!} onClose={() => setScreenFor(null)} />}
      <WebDialog open={webOpen} onOpenChange={setWebOpen} />
      {mobile && openPeer && (
        <DeviceScreen
          p={openPeer}
          mobile
          tiles={tilesFor(openPeer)}
          tilesLabel={isPhone(openPeer) ? "Use the phone" : "Use the PC"}
          perms={permsFor(openPeer)}
          onSend={() => goFiles(openPeer)}
          onAutoAccept={(on) => api.setAutoAccept(openPeer.id, on)}
          onPerm={(w, on) => setPerm(openPeer, w, on)}
          onForget={() => forget(openPeer)}
          onClose={closeDev}
          covered={!!(remotePeer || chatPeer || filesPeer || pcFilesFor || docFor || screenFor)}
        />
      )}
      {remotePeer && <Remote peer={remotePeer} initial={remote?.tab} onClose={closeRemote} />}

      <Dialog open={!!clipPeer} onOpenChange={(o) => !o && setClipFor(null)}>
        {clipPeer && (
          <DialogContent>
            <DialogHeader>
              <DialogTitle>Copy to {clipPeer.name}</DialogTitle>
              <DialogDescription>The text goes on the PC's clipboard, ready to paste.</DialogDescription>
            </DialogHeader>
            <textarea
              value={clipText}
              onChange={(e) => setClipText(e.target.value)}
              rows={4}
              aria-label="Text to copy"
              className="w-full resize-none rounded-md border bg-transparent px-3 py-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
            />
            <DialogFooter>
              <Button disabled={!clipText.trim() || !clipPeer.online} onClick={sendClip}>
                <ClipboardCopy /> Copy to PC
              </Button>
            </DialogFooter>
          </DialogContent>
        )}
      </Dialog>
      {!mobile && <MicOutDialog open={micOut} onOpenChange={setMicOut} />}

      <Toaster
        theme={dark ? "dark" : "light"}
        position={mobile ? "top-center" : "bottom-right"}
        mobileOffset={{ top: "calc(env(safe-area-inset-top) + 8px)", bottom: "calc(env(safe-area-inset-bottom) + 80px)" }}
      />
    </main>
    </div>
    </>
  );
}
