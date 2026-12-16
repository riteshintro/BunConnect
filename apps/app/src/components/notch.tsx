import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { convertFileSrc } from "@tauri-apps/api/core";
import { open as pickFiles } from "@tauri-apps/plugin-dialog";
import { AppWindow, BatteryMedium, ChevronLeft, Copy, File, FolderOpen, MessageCircle, Monitor, Paperclip, Pin, Send, Smartphone, Upload, X } from "lucide-react";
import { addMsg, loadChats } from "@/components/chat-view";
import { api, errMsg, finished, fmtBytes, isPhone, type BuncEvent, type ChatMsg, type NotchCfg, type Notif, type NotifMode, type Peer, type PhoneStatus, type Transfer } from "@/lib/api";
import { clock, loadHistory, type HistoryItem } from "@/lib/history";
import { pastedFiles } from "@/lib/paste";
import { cn } from "@/lib/utils";

const POP_MS = 6000;
const tile = "flex h-14 flex-col items-center justify-center gap-1 rounded-2xl bg-zinc-900 text-[11px] text-zinc-300 transition-colors hover:bg-zinc-800 hover:text-white";

/** PC: the notch window, a small black tab at the top of the screen (Settings → Top notch, which also moves it).
 * Resting it's a thin line (or a small pill); pointing at it opens the device panel, news and
 * transfers slide out, and files dragged onto it go to a device. The window is resized to fit. */
export function Notch() {
  const [cfg, setCfg] = useState<NotchCfg | null>(null);
  const [peers, setPeers] = useState<Peer[]>([]);
  const [battery, setBattery] = useState<Record<string, number>>({});
  const [hover, setHover] = useState(false);
  const [drop, setDrop] = useState(false);
  const [notif, setNotif] = useState<Notif | null>(null); // the latest, shown in the open panel
  const [popping, setPopping] = useState(false); // it slides out on its own for a few seconds
  const [xfer, setXfer] = useState<Transfer | null>(null);
  const [closing, setClosing] = useState(false); // shrinking back into the pill
  const [pinned, setPinned] = useState(false); // double-clicked open: stays until double-clicked again
  const [files, setFiles] = useState(false); // the Received view: recent files, to open or drag out
  const draggingOut = useRef(false); // a file is being dragged out of here: not a drop to send
  const [err, setErr] = useState<string | null>(null); // a send that failed, shown for a moment
  // Chat right here: the conversation with `chatWith` replaces the panel's buttons. The history is
  // the core's (chats.db); this shows the latest of it.
  const [chats, setChats] = useState<Record<string, ChatMsg[]>>({});
  const [chatWith, setChatWith] = useState<string | null>(null);
  const [chatPop, setChatPop] = useState<{ peer: string; text: string } | null>(null); // a message that just came in
  const [draft, setDraft] = useState("");
  const [sending, setSending] = useState(false);
  const chatRef = useRef(chatWith);
  chatRef.current = chatWith;
  const draftRef = useRef(draft);
  draftRef.current = draft;
  const picking = useRef(false); // the file picker has the focus: the chat stays
  const enterT = useRef(0);
  const errT = useRef(0);
  const lastTap = useRef(0);
  const box = useRef<HTMLDivElement>(null);
  const peersRef = useRef(peers);
  peersRef.current = peers;
  const hoverRef = useRef(false);
  hoverRef.current = hover;
  const leaveT = useRef(0);
  const closeT = useRef(0);
  const popT = useRef(0);
  const rate = useRef({ job: -1, done: 0, at: 0, speed: 0 });
  const sent = useRef(new Set<number>()); // jobs dropped or picked here: shown even with pop-outs off

  /** Play the shrink animation, then hide what was showing. While pointed at, the open panel stays. */
  const shrink = (then: () => void) => {
    if (hoverRef.current) return then();
    setClosing(true);
    clearTimeout(closeT.current);
    closeT.current = window.setTimeout(() => (then(), setClosing(false)), 200);
  };
  const fail = (msg: string) => {
    setErr(msg);
    clearTimeout(errT.current);
    errT.current = window.setTimeout(() => shrink(() => setErr(null)), 3500);
  };
  const send = (peer: string, paths: string[]) =>
    void api.send(peer, paths).then((job) => void sent.current.add(job), (e) => fail(errMsg(e)));

  useEffect(() => {
    api.notch().then(setCfg);
    api.peers().then(setPeers);
    const pop = () => {
      setPopping(true);
      clearTimeout(popT.current);
      popT.current = window.setTimeout(() => shrink(() => setPopping(false)), POP_MS);
    };
    const un = [
      listen<NotchCfg>("notch_cfg", (e) => setCfg(e.payload)),
      listen<BuncEvent>("bunc", ({ payload: p }) => {
        if (p.type === "peers") return setPeers(p.peers);
        if (p.type === "phone_status") return setBattery((m) => ({ ...m, [p.peer]: p.status.battery }));
        if (p.type === "chat_me") return setChats((c) => addMsg(c, p.peer, p.msg));
        if (p.type === "chat_del") {
          const { id, peer } = p;
          return setChats((c) => (peer ? { ...c, [peer]: [] } : Object.fromEntries(Object.entries(c).map(([k, l]) => [k, l.filter((m) => m.id !== id)]))));
        }
        if (p.type === "chat") {
          const files = p.files?.length ?? 0;
          setChatPop({ peer: p.peer, text: p.text || `${files} file${files === 1 ? "" : "s"}` });
          setChats((c) => addMsg(c, p.peer, { id: p.id, me: false, text: p.text, files: p.files, at: p.at ?? Date.now() }));
          return pop();
        }
        if (p.type === "notif") {
          const { type: _, ...n } = p;
          setNotif(n);
          setChatPop(null);
          // Apps set to "no pop-ups" stay quiet here too.
          return void api.notifModes().then((m: Record<string, NotifMode>) => !m[n.pkg] && pop(), () => {});
        }
        if (p.type !== "transfer") return;
        const { type: _, ...t } = p;
        const r = rate.current;
        const now = performance.now();
        if (r.job !== t.job) Object.assign(r, { job: t.job, done: t.done, at: now, speed: 0 });
        else if (now - r.at > 250) {
          const inst = ((t.done - r.done) * 1000) / (now - r.at);
          r.speed = r.speed ? r.speed * 0.7 + inst * 0.3 : inst;
          Object.assign(r, { done: t.done, at: now });
        }
        // Finished: show how it ended for a moment, then shrink away.
        setXfer((cur) => (finished(t.state) && cur?.job !== t.job ? cur : { ...t, speed: r.speed }));
        if (finished(t.state))
          setTimeout(() => shrink(() => setXfer((cur) => (cur?.job === t.job && finished(cur.state) ? null : cur))), 1800);
      }),
      getCurrentWebview().onDragDropEvent(({ payload: d }) => {
        if (draggingOut.current) return;
        if (d.type === "enter" || d.type === "over") return setDrop(true);
        setDrop(false);
        if (d.type !== "drop") return;
        const dpr = window.devicePixelRatio || 1;
        const el = document.elementFromPoint(d.position.x / dpr, d.position.y / dpr)?.closest<HTMLElement>("[data-peer]");
        const online = peersRef.current.filter((p) => p.online);
        const id = el?.dataset.peer ?? (online.length === 1 ? online[0].id : undefined);
        if (id) send(id, d.paths);
        else fail(online.length ? "Drop the files onto one of your devices" : "No device is connected");
      }),
      // Clicking elsewhere ends a chat with nothing typed in it.
      getCurrentWindow().onFocusChanged(({ payload: focused }) => {
        if (focused || picking.current || !chatRef.current || draftRef.current.trim()) return;
        setChatWith(null);
        hoverRef.current = false;
        shrink(() => setHover(false));
      }),
    ];
    loadChats(40).then(setChats, () => {});
    return () => un.forEach((u) => void u.then((f) => f()));
  }, []);

  // The window is exactly as big as what it shows, so the rest of the screen stays clickable.
  const ready = cfg !== null;
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const fit = () => void api.notchFit(Math.ceil(el.offsetWidth), Math.ceil(el.offsetHeight)).catch(() => {});
    fit();
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    return () => ro.disconnect();
  }, [ready]);

  const online = peers.filter((p) => p.online);
  const dev = online.find(isPhone) ?? online[0];
  const level = dev ? battery[dev.id] : undefined;
  // The pill shows the battery from the start, not only after the phone's next change.
  const phoneId = dev && isPhone(dev) ? dev.id : null;
  useEffect(() => {
    if (phoneId) api.extRequest<PhoneStatus>(phoneId, { op: "phone_status" }).then((s) => setBattery((m) => ({ ...m, [phoneId]: s.battery })), () => {});
  }, [phoneId]);

  // Closed: next time it opens on its buttons again.
  useEffect(() => {
    if (!hover) setFiles(false);
  }, [hover]);

  if (!cfg) return null;

  const open = () => {
    clearTimeout(enterT.current);
    clearTimeout(leaveT.current);
    clearTimeout(closeT.current);
    setClosing(false);
    if (hoverRef.current) return;
    hoverRef.current = true;
    setHover(true);
    if (dev && isPhone(dev))
      api.extRequest<PhoneStatus>(dev.id, { op: "phone_status" }).then((s) => setBattery((m) => ({ ...m, [dev.id]: s.battery })), () => {});
  };
  // A short wait, so a pointer passing by on its way to a tab or menu doesn't pop it open.
  const enter = () => {
    clearTimeout(leaveT.current);
    clearTimeout(enterT.current);
    enterT.current = window.setTimeout(open, 150);
  };
  /** Double-click: keep it open; again: back to its resting size. */
  const togglePin = () => {
    if (!pinned) return (setPinned(true), open());
    setPinned(false);
    hoverRef.current = false;
    shrink(() => setHover(false));
  };
  // Two clicks in a row pin or unpin. Counted here, not with dblclick: the first click opens the
  // panel, which replaces what was clicked, so the browser never sees a double-click.
  const tap = (e: React.MouseEvent) => {
    if ((e.target as Element).closest("[data-chat]")) return; // clicks and selecting text in the chat
    const b = (e.target as Element).closest("button");
    if (b && !b.dataset.tap) return; // the panel's own buttons
    const now = Date.now();
    if (now - lastTap.current < 450) {
      lastTap.current = 0;
      togglePin();
    } else {
      lastTap.current = now;
      open();
    }
  };
  const leave = () => {
    clearTimeout(enterT.current);
    if (pinned || chatWith) return; // a chat stays open while you type
    leaveT.current = window.setTimeout(() => {
      hoverRef.current = false;
      shrink(() => setHover(false));
    }, 300);
  };
  const chatPeer = peers.find((p) => p.id === chatWith);
  const startChat = (peer: string) => {
    clearTimeout(popT.current);
    setPopping(false);
    setChatWith(peer);
    open();
  };
  const endChat = () => {
    setChatWith(null);
    if (pinned) return;
    hoverRef.current = false;
    shrink(() => setHover(false));
  };
  /** Pick files and send them in the chat, as the app's paperclip does. */
  const attach = async () => {
    picking.current = true;
    const picked = await pickFiles({ multiple: true }).catch(() => null);
    picking.current = false;
    await attachPaths(picked ?? []);
  };
  const attachPaths = async (picked: string[]) => {
    if (!chatPeer || !picked.length) return;
    try {
      const files = await api.itemNames(picked);
      const job = await api.send(chatPeer.id, picked);
      sent.current.add(job); // its progress shows here
      await api.extRequest(chatPeer.id, { op: "chat", text: "", files });
      await api.chatAdd(chatPeer.id, { me: true, text: "", files, path: picked.length === 1 ? picked[0] : undefined, at: Date.now() });
    } catch (e) {
      fail(errMsg(e));
    }
  };
  const sendChat = async () => {
    const text = draft.trim();
    if (!text || !chatPeer || sending) return;
    setSending(true);
    try {
      await api.extRequest(chatPeer.id, { op: "chat", text });
      setDraft("");
      await api.chatAdd(chatPeer.id, { me: true, text, at: Date.now() }); // shows up here as `chat_me`
    } catch (e) {
      fail(errMsg(e));
    } finally {
      setSending(false);
    }
  };
  /** Drag a received file out of the notch into any app; a press without a move opens it. */
  const dragOut = (path: string) => {
    draggingOut.current = true;
    void api
      .dragOut([path])
      .catch((e) => fail(errMsg(e)))
      .finally(() => (draggingOut.current = false));
  };
  const sendFiles = async (p: Peer) => {
    const paths = await pickFiles({ multiple: true }).catch(() => null);
    if (paths?.length) send(p.id, paths);
  };

  const showXfer = xfer && (cfg.pop || sent.current.has(xfer.job));
  const view = drop
    ? "drop"
    : hover
      ? "open"
      : err
        ? "err"
        : cfg.pop && popping && chatPop
          ? "chatpop"
          : cfg.pop && popping && notif
            ? "notif" : showXfer ? "transfer" : cfg.always ? "pill" : "line";
  const shell = cn("rounded-b-[26px] bg-black px-4 pt-2.5 pb-3.5", closing ? "notch-out" : "notch-in");

  return (
    <div ref={box} onMouseEnter={enter} onMouseLeave={leave} onClick={tap} className="flex w-max flex-col items-center font-sans text-sm text-zinc-50 select-none">
      {view === "line" && (
        // Nearly see-through, not fully: the strip catches the pointer. Only a little wider than the
        // bar, so passing beside it doesn't open it. Same size as the window starts at (lib.rs).
        <button aria-label="Open Bun Connect" title="Double-click to keep it open" data-tap="1" className="flex h-3.5 w-24 justify-center bg-black/[0.01]">
          <span className="h-[5px] w-14 rounded-b-md bg-zinc-900/80 ring-1 ring-white/25" />
        </button>
      )}

      {view === "pill" && (
        <button aria-label="Open Bun Connect" title="Double-click to keep it open" data-tap="1" className="flex h-[34px] w-[220px] items-center gap-2 rounded-b-[18px] bg-black px-3.5 text-xs">
          <DevIcon p={dev} className="size-3.5" />
          <span className={cn("size-1.5 rounded-full", dev ? "bg-green-500" : "bg-zinc-600")} />
          <span className="flex-1" />
          {level !== undefined && <span className="text-zinc-400">{level}%</span>}
          {level !== undefined && <BatteryMedium className="size-4 text-zinc-400" />}
        </button>
      )}

      {view === "open" && (
        <div className={cn(shell, "flex w-[560px] flex-col gap-3 rounded-b-[28px] pb-4")}>
          <div
            className="flex h-7 items-center gap-2.5"
            title={pinned ? "Double-click to close" : "Double-click to keep it open"}
          >
            <DevIcon p={dev} className="size-4" />
            <span className="truncate font-semibold">{dev?.name ?? "No device connected"}</span>
            <span className="text-xs whitespace-nowrap text-zinc-400">{dev ? "Connected" : "Open Bun Connect to pair or reconnect"}</span>
            <span className="flex-1" />
            {level !== undefined && (
              <span className="flex items-center gap-1 text-xs text-zinc-400">
                {level}% <BatteryMedium className="size-4" />
              </span>
            )}
            <button
              aria-label={pinned ? "Unpin" : "Pin open"}
              aria-pressed={pinned}
              title={pinned ? "Unpin: close when the pointer leaves" : "Pin: stay open"}
              onClick={togglePin}
              className={cn(
                "flex size-7 items-center justify-center rounded-full transition-colors",
                pinned ? "bg-zinc-50 text-zinc-950 hover:bg-zinc-200" : "bg-zinc-900 text-zinc-400 hover:bg-zinc-800 hover:text-white",
              )}
            >
              <Pin className={cn("size-3.5", pinned && "fill-current")} />
            </button>
          </div>
          {/* The chat shows its own; elsewhere in the open panel an error goes here. */}
          {err && !chatPeer && <p className="text-center text-xs text-red-300">{err}</p>}
          {files && !chatPeer ? (
            <FilesPane onBack={() => setFiles(false)} onDrag={dragOut} onFail={fail} onSend={dev ? () => sendFiles(dev) : undefined} />
          ) : chatPeer ? (
            <>
            {xfer && !finished(xfer.state) && <XferRow t={xfer} />}
            <ChatPane
              peer={chatPeer}
              msgs={chats[chatPeer.id] ?? []}
              draft={draft}
              onDraft={setDraft}
              sending={sending}
              err={err}
              onSend={sendChat}
              onAttach={attach}
              onPasteFiles={attachPaths}
              onBack={() => setChatWith(null)}
              onClose={endChat}
            />
            </>
          ) : (
          <>
          {notif && (
            <NotifCard n={notif} peers={peers} />
          )}
          {xfer && <XferRow t={xfer} />}
          <div className="grid grid-cols-4 gap-2">
            {dev && (
              <button className={tile} onClick={() => sendFiles(dev)}>
                <Upload className="size-[18px] text-white" />
                Send files
              </button>
            )}
            <button className={tile} onClick={() => setFiles(true)}>
              <FolderOpen className="size-[18px] text-white" />
              Received
            </button>
            {dev && (
              <button className={tile} onClick={() => setChatWith(dev.id)}>
                <MessageCircle className="size-[18px] text-white" />
                Chat
              </button>
            )}
            <button className={tile} onClick={() => void api.openMain(dev?.id)}>
              <AppWindow className="size-[18px] text-white" />
              Open app
            </button>
          </div>
          </>
          )}
        </div>
      )}

      {view === "chatpop" && chatPop && (
        <div className={cn(shell, "w-[440px]")}>
          <div className="flex items-center gap-3">
            <span className="flex size-10 shrink-0 items-center justify-center rounded-full bg-blue-600">
              <MessageCircle className="size-[18px]" aria-hidden />
            </span>
            <span className="min-w-0 flex-1">
              <span className="block truncate text-[13px] font-semibold">{peers.find((p) => p.id === chatPop.peer)?.name ?? "Message"}</span>
              <span className="block truncate text-[13px] text-zinc-400">{chatPop.text}</span>
            </span>
            <button className="h-8 shrink-0 rounded-full bg-zinc-50 px-3.5 text-xs font-semibold text-zinc-950" onClick={() => startChat(chatPop.peer)}>
              Reply
            </button>
          </div>
        </div>
      )}

      {view === "notif" && notif && (
        <div className={cn(shell, "w-[440px]")}>
          <NotifCard n={notif} peers={peers} bare />
        </div>
      )}

      {view === "err" && <div className={cn(shell, "w-[360px] text-center text-[13px] text-red-300")}>{err}</div>}

      {view === "transfer" && xfer && (
        <div className={cn(shell, "w-[400px] rounded-b-3xl")}>
          <XferRow t={xfer} bare />
        </div>
      )}

      {view === "drop" && (
        <div className={cn(shell, "flex w-[480px] flex-col gap-2.5 rounded-b-[28px]")}>
          <p className="text-center text-xs text-zinc-400">{online.length ? "Drop to send" : "No device is connected"}</p>
          {online.length > 0 && (
            <div className={cn("grid gap-2.5", online.length > 1 ? "grid-cols-2" : "grid-cols-1")}>
              {online.slice(0, 4).map((p) => (
                <div
                  key={p.id}
                  data-peer={p.id}
                  className="flex h-[76px] flex-col items-center justify-center gap-1.5 rounded-2xl border-[1.5px] border-dashed border-zinc-600 font-medium text-zinc-200"
                >
                  <DevIcon p={p} className="size-5 text-zinc-400" />
                  {p.name}
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/** A conversation inside the notch: the latest messages and a reply box. */
function ChatPane(props: {
  peer: Peer;
  msgs: ChatMsg[];
  draft: string;
  onDraft: (t: string) => void;
  sending: boolean;
  err: string | null;
  onSend: () => void;
  onBack: () => void;
  onAttach: () => void;
  onPasteFiles: (paths: string[]) => void;
  onClose: () => void;
}) {
  const { peer, msgs, draft, sending } = props;
  const list = useRef<HTMLDivElement>(null);
  const last = msgs.slice(-40);
  useEffect(() => {
    list.current?.scrollTo({ top: list.current.scrollHeight });
  }, [last.length]);
  return (
    <div data-chat className="flex flex-col gap-2.5 select-text">
      <div ref={list} className="flex max-h-56 min-h-16 flex-col gap-1.5 overflow-y-auto pr-1">
        {last.length === 0 && <p className="m-auto text-xs text-zinc-500">No messages yet. Say hi to {peer.name}.</p>}
        {last.map((m, i) => (
          <div
            key={i}
            title={clock(m.at)}
            className={cn(
              "max-w-[80%] rounded-2xl px-3 py-1.5 text-[13px] break-words whitespace-pre-wrap",
              m.me ? "self-end rounded-br-md bg-blue-600 text-white" : "self-start rounded-bl-md bg-zinc-800 text-zinc-100",
            )}
          >
            {m.text ||
              (m.files?.length ? (
                <span className="flex items-center gap-1.5">
                  <File className="size-3.5 shrink-0" aria-hidden />
                  <span className="truncate">{m.files.join(", ")}</span>
                </span>
              ) : null)}
          </div>
        ))}
      </div>
      {props.err && <p className="text-xs text-red-300">{props.err}</p>}
      <form
        className="flex items-end gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          props.onSend();
        }}
      >
        <button type="button" aria-label="Back" onClick={props.onBack} className="flex size-9 shrink-0 items-center justify-center rounded-full bg-zinc-900 hover:bg-zinc-800">
          <ChevronLeft className="size-4" />
        </button>
        <button
          type="button"
          aria-label="Send files"
          title="Send files"
          disabled={!peer.online}
          onClick={props.onAttach}
          className="flex size-9 shrink-0 items-center justify-center rounded-full bg-zinc-900 hover:bg-zinc-800 disabled:opacity-40"
        >
          <Paperclip className="size-4" />
        </button>
        {/* A textarea, not an input: an input turns pasted line breaks into spaces. Enter sends,
            Shift+Enter starts a new line, and the box grows with the text. */}
        <textarea
          autoFocus
          rows={1}
          value={draft}
          onChange={(e) => props.onDraft(e.target.value)}
          onPaste={(e) => pastedFiles(e)?.then((p) => p.length && props.onPasteFiles(p), () => {})}
          onKeyDown={(e) => {
            if (e.key === "Escape") props.onClose();
            else if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              e.currentTarget.form?.requestSubmit();
            }
          }}
          placeholder={`Message ${peer.name}`}
          aria-label={`Message ${peer.name}`}
          maxLength={4000}
          className="max-h-28 min-h-9 min-w-0 flex-1 resize-none rounded-2xl bg-zinc-900 px-4 py-2 text-[13px] leading-5 text-zinc-50 outline-none [field-sizing:content] placeholder:text-zinc-500 focus:ring-1 focus:ring-zinc-600"
        />
        <button
          type="submit"
          aria-label="Send"
          disabled={!draft.trim() || sending}
          className="flex size-9 shrink-0 items-center justify-center rounded-full bg-blue-600 text-white transition-opacity disabled:opacity-40"
        >
          <Send className="size-4" />
        </button>
      </form>
    </div>
  );
}

const PICTURE = /\.(jpe?g|png|gif|webp|bmp|avif)$/i;
const SHOWN_FILES = 12;

/** Received files, newest first: drag one out into any app, or click to open it. */
function FilesPane(props: { onBack: () => void; onDrag: (path: string) => void; onFail: (msg: string) => void; onSend?: () => void }) {
  const [list, setList] = useState<HistoryItem[]>(() => received());
  // The main window writes the history; follow it.
  useEffect(() => {
    const reload = (e: StorageEvent) => e.key === "bunc.history" && setList(received());
    window.addEventListener("storage", reload);
    return () => window.removeEventListener("storage", reload);
  }, []);
  const press = useRef<{ x: number; y: number; path: string } | null>(null);
  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex items-center gap-2">
        <button aria-label="Back" onClick={props.onBack} className="flex size-8 shrink-0 items-center justify-center rounded-full bg-zinc-900 hover:bg-zinc-800">
          <ChevronLeft className="size-4" />
        </button>
        <span className="text-[13px] font-semibold">Received</span>
        <span className="truncate text-xs text-zinc-500">Drag a file into any app, or click to open it</span>
        <span className="flex-1" />
        <button
          onClick={() => void api.openDownloads().catch((e) => props.onFail(errMsg(e)))}
          className="h-8 shrink-0 rounded-full bg-zinc-900 px-3 text-xs text-zinc-300 hover:bg-zinc-800 hover:text-white"
        >
          Folder
        </button>
        {props.onSend && (
          <button onClick={props.onSend} className="flex h-8 shrink-0 items-center gap-1.5 rounded-full bg-zinc-50 px-3 text-xs font-semibold text-zinc-950">
            <Upload className="size-3.5" /> Send
          </button>
        )}
      </div>
      {list.length === 0 ? (
        <p className="py-6 text-center text-xs text-zinc-500">Nothing received yet. Files sent to this PC show up here.</p>
      ) : (
        <div className="grid max-h-64 grid-cols-2 gap-1.5 overflow-y-auto pr-1">
          {list.map((h) => (
            <button
              key={h.job}
              title={h.path ?? undefined}
              onMouseDown={(e) => (press.current = e.button === 0 && h.path ? { x: e.clientX, y: e.clientY, path: h.path } : null)}
              onMouseMove={(e) => {
                const p = press.current;
                if (!p || !(e.buttons & 1) || Math.hypot(e.clientX - p.x, e.clientY - p.y) < 5) return;
                press.current = null;
                props.onDrag(p.path);
              }}
              onMouseUp={() => {
                const p = press.current;
                press.current = null;
                if (p) void api.openFile(p.path).catch((e) => props.onFail(errMsg(e)));
              }}
              className="flex h-14 min-w-0 cursor-grab items-center gap-2.5 rounded-xl bg-zinc-900 px-2 text-left hover:bg-zinc-800 active:cursor-grabbing"
            >
              <Thumb h={h} />
              <span className="min-w-0 flex-1">
                <span className="block truncate text-[13px] font-medium">{h.label}</span>
                <span className="block truncate text-[11px] text-zinc-400">
                  {h.peer_name} · {clock(h.at)}
                </span>
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

function received() {
  return loadHistory()
    .filter((h) => h.incoming && h.state === "done" && h.path)
    .slice(0, SHOWN_FILES);
}

function Thumb({ h }: { h: HistoryItem }) {
  const [broken, setBroken] = useState(false);
  if (h.count === 1 && h.path && PICTURE.test(h.path) && !broken)
    return <img src={convertFileSrc(h.path)} alt="" draggable={false} onError={() => setBroken(true)} className="size-10 shrink-0 rounded-lg object-cover" />;
  const I = h.count > 1 ? FolderOpen : File;
  return (
    <span className="flex size-10 shrink-0 items-center justify-center rounded-lg bg-zinc-800">
      <I className="size-4 text-zinc-300" aria-hidden />
    </span>
  );
}

function DevIcon({ p, className }: { p?: Peer; className?: string }) {
  const I = p && !isPhone(p) ? Monitor : Smartphone;
  return <I className={className} aria-hidden />;
}

/** One phone notification: opens Bun Connect on click; a one-time code (already copied) can be copied again. */
function NotifCard({ n, peers, bare }: { n: Notif; peers: Peer[]; bare?: boolean }) {
  const from = peers.find((p) => p.id === n.peer)?.name;
  return (
    <div className={cn("flex items-center gap-3", !bare && "rounded-2xl bg-zinc-900 px-3 py-2.5")}>
      <button className="flex min-w-0 flex-1 items-center gap-3 text-left" onClick={() => void api.openMain(n.peer)}>
        <span className="flex size-10 shrink-0 items-center justify-center rounded-xl bg-blue-900 text-base font-semibold text-blue-100">
          {(n.app || "?").slice(0, 1).toUpperCase()}
        </span>
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13px] font-semibold">
            {n.title || n.app} <span className="font-normal text-zinc-400">· {n.app}{from ? ` · ${from}` : ""}</span>
          </span>
          <span className="block truncate text-[13px] text-zinc-400">{n.text}</span>
        </span>
      </button>
      {n.code && (
        <button
          className="flex h-8 shrink-0 items-center gap-1.5 rounded-full bg-zinc-50 px-3 text-xs font-semibold text-zinc-950"
          onClick={() => void api.clipSet(n.code).catch(() => {})}
        >
          <Copy className="size-3.5" /> Copy {n.code}
        </button>
      )}
    </div>
  );
}

function XferRow({ t, bare }: { t: Transfer; bare?: boolean }) {
  const pct = t.total ? Math.min(100, (t.done / t.total) * 100) : 0;
  const left = t.speed ? Math.max(0, Math.round((t.total - t.done) / t.speed)) : null;
  const over = finished(t.state);
  // Before it starts the other side must accept (unless it always accepts from here).
  const note =
    t.state === "done"
      ? t.incoming ? "Received" : "Sent"
      : over
        ? (t.error ?? `${t.state[0].toUpperCase()}${t.state.slice(1)}`)
        : t.state !== "active"
          ? t.incoming ? "Accept it in Bun Connect" : `Waiting for ${t.peer_name} to accept`
          : null;
  return (
    <div className={cn("flex flex-col gap-2", !bare && "rounded-2xl bg-zinc-900 px-3 py-2.5")}>
      <div className="flex items-center gap-2">
        <File className="size-4 shrink-0" aria-hidden />
        <span className="min-w-0 flex-1 truncate text-[13px] font-semibold">{t.label}</span>
        <span className="text-xs whitespace-nowrap text-zinc-400">
          {t.incoming ? "from" : "to"} {t.peer_name}
        </span>
        {!over && (
          <button
            aria-label="Cancel transfer"
            className="flex size-6 shrink-0 items-center justify-center rounded-full bg-zinc-800 hover:bg-zinc-700"
            onClick={() => void api.cancel(t.peer, t.job).catch(() => {})}
          >
            <X className="size-3" />
          </button>
        )}
      </div>
      <div className="h-1 overflow-hidden rounded-full bg-zinc-800">
        <div
          className={cn("h-full transition-[width] duration-300", t.state === "done" ? "bg-green-500" : over ? "bg-red-500" : "bg-blue-400")}
          style={{ width: `${t.state === "done" ? 100 : pct}%` }}
        />
      </div>
      <div className="flex gap-2 text-[11px] text-zinc-400">
        <span className="truncate">{note ?? `${fmtBytes(t.done)} of ${fmtBytes(t.total)}`}</span>
        <span className="flex-1" />
        {t.speed && t.state === "active" ? (
          <span>
            {fmtBytes(t.speed)}/s{left !== null ? ` · ${left} s left` : ""}
          </span>
        ) : null}
      </div>
    </div>
  );
}
