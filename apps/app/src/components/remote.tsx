import { useEffect, useRef, useState } from "react";
import { ArrowLeft, AudioLines, Camera, LayoutGrid, Keyboard, MousePointer2, Music, Pencil, Plus, Presentation, ScanLine, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { MediaPanel } from "@/components/media-panel";
import { CamMic, Scan, Voice } from "@/components/phone-tools";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { api, errMsg, type Peer } from "@/lib/api";
import { useBack } from "@/lib/back";
import { cn } from "@/lib/utils";

type Send = (v: object) => void;
type Call = (v: object) => Promise<unknown>;
const TABS = [
  { id: "pad", label: "Mouse", icon: MousePointer2 },
  { id: "keys", label: "Keys", icon: Keyboard },
  { id: "voice", label: "Voice", icon: AudioLines },
  { id: "media", label: "Media", icon: Music },
  { id: "present", label: "Slides", icon: Presentation },
  { id: "deck", label: "Deck", icon: LayoutGrid },
  { id: "scan", label: "Scan", icon: ScanLine },
  { id: "cam", label: "Cam/Mic", icon: Camera },
] as const;
export type Tab = (typeof TABS)[number]["id"];

/** Full-screen phone remote for a PC, opened on `initial` (else the last tab used). */
export function Remote({ peer, initial, onClose }: { peer: Peer; initial?: Tab; onClose: () => void }) {
  const [tab, setTab] = useState<Tab>(() => initial ?? ((localStorage.getItem("bunc.tab") as Tab) || "pad"));
  const [state, setState] = useState<"wait" | "ok" | string>("wait");
  const send: Send = (v) => void api.extSend(peer.id, v).catch(() => {});
  const call: Call = (v) => api.extRequest(peer.id, v).catch((e) => toast.error(errMsg(e)));

  const check = () => {
    setState("wait");
    api.extRequest(peer.id, { op: "control" }).then(
      () => setState("ok"),
      (e) => setState(errMsg(e)),
    );
  };
  useEffect(check, [peer.id]);
  useEffect(() => localStorage.setItem("bunc.tab", tab), [tab]);

  // Android Back closes the remote instead of leaving the app.
  useBack(onClose);

  return (
    <div className="fixed inset-0 z-40 flex flex-col bg-background pt-[env(safe-area-inset-top)] pr-[env(safe-area-inset-right)] pb-[env(safe-area-inset-bottom)] pl-[env(safe-area-inset-left)]">
      <header className="flex items-center gap-2 border-b p-2">
        <Button size="icon" variant="ghost" onClick={onClose} aria-label="Back">
          <ArrowLeft />
        </Button>
        <p className="min-w-0 flex-1 truncate font-medium">{peer.name}</p>
        {!peer.online && <span className="text-xs text-destructive">Offline</span>}
      </header>

      <div className="flex min-h-0 flex-1 flex-col p-3">
        {state !== "ok" ? (
          <div className="m-auto flex max-w-xs flex-col items-center gap-3 text-center">
            <p className="text-sm text-muted-foreground">
              {state === "wait" ? "Connecting…" : `${state}`}
            </p>
            {state !== "wait" && <Button onClick={check}>Try again</Button>}
          </div>
        ) : tab === "pad" ? (
          <Touchpad send={send} />
        ) : tab === "keys" ? (
          <Keys send={send} />
        ) : tab === "voice" ? (
          <Voice send={send} />
        ) : tab === "media" ? (
          <div className="m-auto w-full max-w-xs">
            <MediaPanel peer={peer.id} />
          </div>
        ) : tab === "present" ? (
          <Slides send={send} />
        ) : tab === "scan" ? (
          <Scan send={send} />
        ) : tab === "cam" ? (
          <CamMic peer={peer} />
        ) : (
          <Deck send={send} call={call} />
        )}
      </div>

      <nav className="grid grid-cols-8 border-t">
        {TABS.map((t) => (
          <button
            key={t.id}
            onClick={() => setTab(t.id)}
            className={cn(
              "flex flex-col items-center gap-0.5 py-2 text-[10px]",
              tab === t.id ? "text-primary" : "text-muted-foreground",
            )}
          >
            <t.icon className="size-5" />
            {t.label}
          </button>
        ))}
      </nav>
    </div>
  );
}

function stored(key: string, def: number) {
  const v = Number(localStorage.getItem(key));
  return Number.isFinite(v) && v > 0 ? v : def;
}

/**
 * One finger moves, tap = click, two-finger tap = right click, two-finger drag = scroll.
 * "Air mouse" moves the pointer with the phone's gyroscope instead.
 */
function Touchpad({ send }: { send: Send }) {
  const pad = useRef<HTMLDivElement>(null);
  const [speed, setSpeed] = useState(() => stored("bunc.speed", 1.6));
  const [air, setAir] = useState(false);
  const [hold, setHold] = useState(false);
  const acc = useRef({ x: 0, y: 0, sy: 0, raf: 0 });
  const speedRef = useRef(speed);
  speedRef.current = speed;
  const sendRef = useRef(send);
  sendRef.current = send;

  // Moves are batched to one message per frame.
  const push = (dx: number, dy: number, scroll = 0) => {
    const a = acc.current;
    a.x += dx;
    a.y += dy;
    a.sy += scroll;
    if (a.raf) return;
    a.raf = requestAnimationFrame(() => {
      a.raf = 0;
      const x = Math.trunc(a.x);
      const y = Math.trunc(a.y);
      if (x || y) sendRef.current({ op: "mv", x, y });
      a.x -= x;
      a.y -= y;
      const s = Math.trunc(a.sy / 24); // ~24 px of finger per wheel notch
      if (s) sendRef.current({ op: "scroll", x: 0, y: s });
      a.sy -= s * 24;
    });
  };

  useEffect(() => {
    const el = pad.current!;
    const pts = new Map<number, { x: number; y: number }>();
    let maxPts = 0;
    let moved = 0;
    let start = 0;
    const down = (e: PointerEvent) => {
      el.setPointerCapture(e.pointerId);
      if (!pts.size) {
        moved = 0;
        start = e.timeStamp;
        maxPts = 0;
      }
      pts.set(e.pointerId, { x: e.clientX, y: e.clientY });
      maxPts = Math.max(maxPts, pts.size);
    };
    const move = (e: PointerEvent) => {
      const p = pts.get(e.pointerId);
      if (!p) return;
      const dx = e.clientX - p.x;
      const dy = e.clientY - p.y;
      p.x = e.clientX;
      p.y = e.clientY;
      moved += Math.abs(dx) + Math.abs(dy);
      if (pts.size === 1) {
        const k = speedRef.current * (Math.hypot(dx, dy) > 8 ? 1.6 : 1); // a little acceleration
        push(dx * k, dy * k);
      } else if (pts.size === 2) {
        push(0, 0, -dy / 2); // both fingers report; natural scrolling
      }
    };
    const up = (e: PointerEvent) => {
      if (!pts.delete(e.pointerId) || pts.size) return;
      if (moved < 12 && e.timeStamp - start < 300) {
        sendRef.current({ op: "btn", b: maxPts >= 2 ? "right" : "left", d: "click" });
      }
    };
    el.addEventListener("pointerdown", down);
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
    return () => {
      el.removeEventListener("pointerdown", down);
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
    };
  }, []);

  // Air mouse: turn the phone left/right and tilt it up/down, top edge pointing at the screen.
  useEffect(() => {
    if (!air) return;
    let got = false;
    const on = (e: DeviceMotionEvent) => {
      const r = e.rotationRate;
      if (!r) return;
      got = true;
      const dt = !e.interval ? 0.016 : e.interval > 1 ? e.interval / 1000 : e.interval; // spec says ms; some report s
      const k = speedRef.current * 14;
      push(-(r.alpha ?? 0) * dt * k, -(r.beta ?? 0) * dt * k);
    };
    window.addEventListener("devicemotion", on);
    const t = setTimeout(() => {
      if (!got) {
        toast.error("This phone doesn't report motion here, so air mouse can't work.");
        setAir(false);
      }
    }, 1500);
    return () => {
      window.removeEventListener("devicemotion", on);
      clearTimeout(t);
    };
  }, [air]);

  // Release a held button when leaving.
  useEffect(() => () => void (hold && sendRef.current({ op: "btn", b: "left", d: "up" })), [hold]);

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <div
        ref={pad}
        className="flex min-h-0 flex-1 touch-none items-center justify-center rounded-2xl border bg-muted/40 text-sm text-muted-foreground select-none"
      >
        {air ? "Point and turn the phone to move" : "Move · tap to click · 2 fingers: right click, scroll"}
      </div>
      <div className="grid grid-cols-3 gap-2">
        <Button variant="outline" className="h-14" onClick={() => send({ op: "btn", b: "left", d: "click" })}>
          Left
        </Button>
        <Button
          variant={hold ? "default" : "outline"}
          className="h-14"
          onClick={() => {
            send({ op: "btn", b: "left", d: hold ? "up" : "down" });
            setHold(!hold);
          }}
        >
          {hold ? "Release" : "Hold"}
        </Button>
        <Button variant="outline" className="h-14" onClick={() => send({ op: "btn", b: "right", d: "click" })}>
          Right
        </Button>
      </div>
      <div className="flex items-center gap-3 text-sm">
        <label className="flex items-center gap-2">
          <Switch checked={air} onCheckedChange={setAir} /> Air mouse
        </label>
        <label className="flex flex-1 items-center gap-2">
          Speed
          <input
            type="range"
            min={0.5}
            max={4}
            step={0.1}
            value={speed}
            onChange={(e) => {
              setSpeed(+e.target.value);
              localStorage.setItem("bunc.speed", e.target.value);
            }}
            className="flex-1 accent-primary"
          />
        </label>
      </div>
    </div>
  );
}

const MODS = ["ctrl", "alt", "shift", "win"] as const;
const KEYS: [string, string][] = [
  ["Esc", "esc"], ["Tab", "tab"], ["⌫", "backspace"], ["Del", "delete"],
  ["Home", "home"], ["↑", "up"], ["End", "end"], ["PgUp", "pageup"],
  ["←", "left"], ["↓", "down"], ["→", "right"], ["PgDn", "pagedown"],
];
const SHORTCUTS: [string, string][] = [
  ["Copy", "ctrl+c"], ["Paste", "ctrl+v"], ["Cut", "ctrl+x"], ["Undo", "ctrl+z"],
  ["Select all", "ctrl+a"], ["Alt+Tab", "alt+tab"], ["Start", "win"], ["Close", "alt+f4"],
];

/** Live typing: whatever changes in the box (incl. autocorrect) is replayed on the PC. */
/** Type what changed in a text box on the PC (phone keyboards don't send real key presses).
 * Returns a single new character instead when `combo` is on, to press with held keys. */
export function typed(send: Send, prev: string, v: string, combo = false): string | undefined {
  let i = 0;
  while (i < prev.length && i < v.length && prev[i] === v[i]) i++;
  for (let n = prev.length - i; n > 0; n--) send({ op: "key", k: "backspace" });
  const add = v.slice(i);
  if (add && combo && add.length === 1) return add;
  if (add) send({ op: "text", s: add });
}

function Keys({ send }: { send: Send }) {
  const [mods, setMods] = useState<string[]>([]);
  const [fn, setFn] = useState(false);
  const prev = useRef("");
  const box = useRef<HTMLInputElement>(null);

  const press = (k: string) => {
    send({ op: "combo", keys: [...mods, k].join("+") });
    setMods([]);
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto">
      <Input
        ref={box}
        autoFocus
        placeholder="Type here to type on the PC"
        aria-label="Type on the PC"
        autoCapitalize="off"
        autoCorrect="off"
        className="h-12 text-base"
        onInput={(e) => {
          const v = e.currentTarget.value;
          const add = typed(send, prev.current, v, !!mods.length);
          if (add) press(add);
          prev.current = v;
        }}
        onKeyDown={(e) => {
          if (e.key !== "Enter") return;
          press("enter");
          e.currentTarget.value = prev.current = "";
        }}
      />
      <div className="grid grid-cols-4 gap-2">
        {MODS.map((m) => (
          <Button
            key={m}
            variant={mods.includes(m) ? "default" : "outline"}
            onClick={() => setMods((l) => (l.includes(m) ? l.filter((x) => x !== m) : [...l, m]))}
          >
            {m[0].toUpperCase() + m.slice(1)}
          </Button>
        ))}
        {KEYS.map(([label, k]) => (
          <Button key={k} variant="secondary" onClick={() => press(k)}>
            {label}
          </Button>
        ))}
        <Button className="col-span-3" variant="secondary" onClick={() => press("space")}>
          Space
        </Button>
        <Button variant="secondary" onClick={() => press("enter")}>
          Enter
        </Button>
      </div>
      <Button variant="ghost" size="sm" onClick={() => setFn(!fn)}>
        {fn ? "Hide" : "Show"} F1–F12
      </Button>
      {fn && (
        <div className="grid grid-cols-6 gap-2">
          {Array.from({ length: 12 }, (_, i) => (
            <Button key={i} variant="outline" size="sm" onClick={() => press(`f${i + 1}`)}>
              F{i + 1}
            </Button>
          ))}
        </div>
      )}
      <div className="grid grid-cols-4 gap-2">
        {SHORTCUTS.map(([label, keys]) => (
          <Button key={keys} variant="outline" size="sm" onClick={() => send({ op: "combo", keys })}>
            {label}
          </Button>
        ))}
      </div>
    </div>
  );
}

/** Presentation clicker (PowerPoint, Google Slides, PDF viewers). */
function Slides({ send }: { send: Send }) {
  const key = (k: string) => send({ op: "combo", keys: k });
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <Button className="min-h-0 flex-[2] text-lg" onClick={() => key("right")}>
        Next ›
      </Button>
      <Button variant="secondary" className="min-h-0 flex-1 text-lg" onClick={() => key("left")}>
        ‹ Previous
      </Button>
      <div className="grid grid-cols-3 gap-2">
        <Button variant="outline" onClick={() => key("f5")}>
          Start
        </Button>
        <Button variant="outline" onClick={() => key("b")}>
          Black
        </Button>
        <Button variant="outline" onClick={() => key("esc")}>
          End
        </Button>
      </div>
    </div>
  );
}

type DeckItem = { label: string; kind: "keys" | "open" | "text"; value: string };
type DeckPage = { name: string; items: DeckItem[] };
const k = (label: string, value: string): DeckItem => ({ label, kind: "keys", value });
const DEFAULT_DECK: DeckItem[] = [
  k("Task Manager", "ctrl+shift+esc"),
  k("Desktop", "win+d"),
  k("Screenshot", "win+shift+s"),
  k("Explorer", "win+e"),
  k("Settings", "win+i"),
  k("Search", "win+s"),
  k("Mute", "mute"),
  k("Close window", "alt+f4"),
];
/** Ready-made pages; each can be edited like your own. */
const READY: DeckPage[] = [
  { name: "Media", items: [k("Play / pause", "play"), k("Previous", "prev"), k("Next", "next"), k("Volume down", "voldown"), k("Volume up", "volup"), k("Mute", "mute")] },
  {
    name: "Meetings",
    items: [
      k("Teams: mic", "ctrl+shift+m"),
      k("Teams: camera", "ctrl+shift+o"),
      k("Teams: raise hand", "ctrl+shift+k"),
      k("Zoom: mic", "alt+a"),
      k("Zoom: camera", "alt+v"),
      k("Zoom: share", "alt+s"),
      k("Meet: mic", "ctrl+d"),
      k("Meet: camera", "ctrl+e"),
      k("Meet: hand", "ctrl+alt+h"),
    ],
  },
  {
    name: "Browser",
    items: [
      k("New tab", "ctrl+t"),
      k("Close tab", "ctrl+w"),
      k("Reopen tab", "ctrl+shift+t"),
      k("Next tab", "ctrl+tab"),
      k("Back", "alt+left"),
      k("Reload", "f5"),
      k("Full screen", "f11"),
      k("Zoom in", "ctrl+="),
      k("Zoom out", "ctrl+-"),
    ],
  },
  {
    name: "Windows",
    items: [
      k("Lock", "win+l"),
      k("Task view", "win+tab"),
      k("Snap left", "win+left"),
      k("Snap right", "win+right"),
      k("Clipboard", "win+v"),
      k("Emoji", "win+."),
      k("Project", "win+p"),
      k("New desktop", "win+ctrl+d"),
      k("Next desktop", "win+ctrl+right"),
    ],
  },
];
const KIND_HINT = {
  keys: "Keys, joined with + (ctrl+shift+esc, win+d, alt+f4)",
  open: "A web address or a file/app path on the PC",
  text: "Text to type",
};

function loadPages(): DeckPage[] {
  try {
    const p = JSON.parse(localStorage.getItem("bunc.deck.pages") ?? "") as DeckPage[];
    if (Array.isArray(p) && p.length) return p;
  } catch {}
  let mine = DEFAULT_DECK;
  try {
    mine = JSON.parse(localStorage.getItem("bunc.deck") ?? "") as DeckItem[]; // before pages
  } catch {}
  return [{ name: "My buttons", items: mine }, ...READY];
}

/** A shared page, as text: {"name", "items"} with only known kinds. */
function parsePage(text: string): DeckPage | null {
  try {
    const p = JSON.parse(text.trim());
    const items = (Array.isArray(p?.items) ? p.items : []).filter(
      (d: DeckItem) => typeof d?.label === "string" && ["keys", "open", "text"].includes(d?.kind) && typeof d?.value === "string",
    );
    return typeof p?.name === "string" && items.length ? { name: p.name.slice(0, 40), items: items.slice(0, 60) } : null;
  } catch {
    return null;
  }
}

/** Pages of your own buttons: key combos, open a link/file/app on the PC, or type a snippet. */
function Deck({ send, call }: { send: Send; call: Call }) {
  const [pages, setPages] = useState<DeckPage[]>(loadPages);
  const [page, setPage] = useState(() => Math.min(Number(localStorage.getItem("bunc.deck.page")) || 0, loadPages().length - 1));
  const [editing, setEditing] = useState(false);
  const [form, setForm] = useState<(DeckItem & { i: number }) | null>(null);
  const [pageForm, setPageForm] = useState<{ name: string; text: string } | null>(null);
  const items = pages[page]?.items ?? [];
  const savePages = (next: DeckPage[], at = page) => {
    setPages(next);
    setPage(at);
    localStorage.setItem("bunc.deck.pages", JSON.stringify(next));
    localStorage.setItem("bunc.deck.page", String(at));
  };
  const save = (next: DeckItem[]) => savePages(pages.map((p, i) => (i === page ? { ...p, items: next } : p)));
  const run = (d: DeckItem) => {
    if (d.kind === "keys") send({ op: "combo", keys: d.value });
    else if (d.kind === "text") send({ op: "text", s: d.value });
    else call({ op: "open", target: d.value });
  };
  async function share() {
    try {
      await navigator.clipboard.writeText(JSON.stringify(pages[page]));
      toast.success("Page copied. Paste it into Import page on another phone.");
    } catch {
      toast.error("Could not copy");
    }
  }
  function addPage() {
    if (!pageForm) return;
    const shared = pageForm.text.trim() ? parsePage(pageForm.text) : null;
    if (pageForm.text.trim() && !shared) return toast.error("That isn't a Deck page. Copy one with Share page.");
    const next = shared ?? { name: pageForm.name.trim(), items: [] };
    savePages([...pages, next], pages.length);
    setPageForm(null);
    if (!shared) setEditing(true);
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto">
      <div className="-mx-1 flex gap-1.5 overflow-x-auto px-1 pb-1" role="tablist" aria-label="Deck pages">
        {pages.map((p, i) => (
          <Button
            key={i}
            role="tab"
            aria-selected={i === page}
            size="sm"
            variant={i === page ? "default" : "outline"}
            className="shrink-0 rounded-full"
            onClick={() => savePages(pages, i)}
          >
            {p.name}
          </Button>
        ))}
        <Button size="sm" variant="ghost" className="shrink-0 rounded-full" onClick={() => setPageForm({ name: "", text: "" })}>
          <Plus /> Page
        </Button>
      </div>
      <div className="grid grid-cols-3 gap-2">
        {items.map((d, i) => (
          <Button
            key={i}
            variant={editing ? "outline" : "secondary"}
            className="h-20 whitespace-normal"
            onClick={() => (editing ? setForm({ ...d, i }) : run(d))}
          >
            {editing && <Pencil className="size-3" />}
            {d.label}
          </Button>
        ))}
        {editing && (
          <Button
            variant="outline"
            className="h-20 border-dashed"
            onClick={() => setForm({ label: "", kind: "keys", value: "", i: -1 })}
          >
            <Plus /> Add
          </Button>
        )}
      </div>
      <div className="flex flex-wrap justify-center gap-1">
        <Button variant="ghost" size="sm" onClick={() => setEditing(!editing)}>
          {editing ? "Done" : "Edit buttons"}
        </Button>
        {!editing && (
          <Button variant="ghost" size="sm" onClick={share}>
            Share page
          </Button>
        )}
        {editing && pages.length > 1 && (
          <Button
            variant="ghost"
            size="sm"
            className="text-destructive"
            onClick={() => (savePages(pages.filter((_, i) => i !== page), Math.max(0, page - 1)), setEditing(false))}
          >
            Delete page
          </Button>
        )}
      </div>

      <Dialog open={!!pageForm} onOpenChange={(o) => !o && setPageForm(null)}>
        {pageForm && (
          <DialogContent>
            <DialogHeader>
              <DialogTitle>New page</DialogTitle>
            </DialogHeader>
            <Input placeholder="Name" value={pageForm.name} onChange={(e) => setPageForm({ ...pageForm, name: e.target.value })} />
            <p className="text-xs text-muted-foreground">Or import one: paste a page copied with Share page.</p>
            <textarea
              value={pageForm.text}
              onChange={(e) => setPageForm({ ...pageForm, text: e.target.value })}
              rows={3}
              placeholder="Paste a shared page"
              aria-label="Shared page"
              className="w-full resize-none rounded-md border bg-transparent px-3 py-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
            />
            <DialogFooter>
              <Button disabled={!pageForm.name.trim() && !pageForm.text.trim()} onClick={addPage}>
                {pageForm.text.trim() ? "Import" : "Add page"}
              </Button>
            </DialogFooter>
          </DialogContent>
        )}
      </Dialog>

      <Dialog open={!!form} onOpenChange={(o) => !o && setForm(null)}>
        {form && (
          <DialogContent>
            <DialogHeader>
              <DialogTitle>{form.i < 0 ? "New button" : "Edit button"}</DialogTitle>
            </DialogHeader>
            <Input placeholder="Label" value={form.label} onChange={(e) => setForm({ ...form, label: e.target.value })} />
            <div className="grid grid-cols-3 gap-2">
              {(["keys", "open", "text"] as const).map((k) => (
                <Button key={k} variant={form.kind === k ? "default" : "outline"} onClick={() => setForm({ ...form, kind: k })}>
                  {k === "keys" ? "Keys" : k === "open" ? "Open" : "Type"}
                </Button>
              ))}
            </div>
            <Input
              placeholder={KIND_HINT[form.kind]}
              value={form.value}
              autoCapitalize="off"
              onChange={(e) => setForm({ ...form, value: e.target.value })}
            />
            <p className="text-xs text-muted-foreground">{KIND_HINT[form.kind]}</p>
            <DialogFooter className="flex-row gap-2">
              {form.i >= 0 && (
                <Button
                  variant="ghost"
                  className="mr-auto text-destructive"
                  onClick={() => (save(items.filter((_, j) => j !== form.i)), setForm(null))}
                >
                  <Trash2 /> Delete
                </Button>
              )}
              <Button
                disabled={!form.label.trim() || !form.value.trim()}
                onClick={() => {
                  const { i, ...d } = form;
                  save(i < 0 ? [...items, d] : items.map((x, j) => (j === i ? d : x)));
                  setForm(null);
                }}
              >
                Save
              </Button>
            </DialogFooter>
          </DialogContent>
        )}
      </Dialog>
    </div>
  );
}
