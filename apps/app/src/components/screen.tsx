import { useEffect, useRef, useState } from "react";
import { ChevronLeft, CornerDownLeft, Delete, Keyboard, Minimize2, Undo2, ZoomIn, ZoomOut } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { typed } from "@/components/remote";
import { api, errMsg, type Peer } from "@/lib/api";
import { useBack } from "@/lib/back";
import { cn } from "@/lib/utils";

type Pt = { x: number; y: number };
type View = { z: number; x: number; y: number }; // zoom and shift of the picture on the phone
const dist = (a: Pt, b: Pt) => Math.hypot(a.x - b.x, a.y - b.y);
const mid = (a: Pt, b: Pt) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));
const HOLD_MS = 550; // hold this long without moving: right click
const SLOP = 8; // px a finger may wander and still tap

type Chunk = { k: boolean; t: number; d: string };
const bytes = (b64: string) => Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
/** The decoder name for H.264 video, from its SPS: e.g. "avc1.42c028". */
function avc(d: Uint8Array) {
  for (let i = 0; i + 6 < d.length; i++)
    if (d[i] === 0 && d[i + 1] === 0 && d[i + 2] === 1 && (d[i + 3] & 0x1f) === 7)
      return "avc1." + [d[i + 4], d[i + 5], d[i + 6]].map((n) => n.toString(16).padStart(2, "0")).join("");
  return "";
}

/** Phone: the PC screen, live, used like the PC itself: tap to click, drag to drag or draw (with
 * the PC app's own pens), hold to right click, pinch to zoom in, two fingers to scroll. */
export function PcScreen({ peer, onClose }: { peer: Peer; onClose: () => void }) {
  useBack(onClose);
  // src: a JPEG picture, for phones that can't play the video; otherwise the video draws on a canvas
  const [frame, setFrame] = useState<{ src?: string; w: number; h: number } | null>(null);
  const [err, setErr] = useState("");
  const [boxSize, setBoxSize] = useState({ w: 0, h: 0 });
  const [view, setViewState] = useState<View>({ z: 1, x: 0, y: 0 });
  const viewRef = useRef(view);
  const [keys, setKeys] = useState(false);
  const [hint, setHint] = useState(true);
  const box = useRef<HTMLDivElement>(null);
  const pic = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const prevText = useRef("");
  const send = (v: object) => api.extSend(peer.id, v).catch(() => {});

  // The picture fills the space, keeping its shape.
  const s = frame ? Math.min(boxSize.w / frame.w, boxSize.h / frame.h) : 0;
  const fit = { w: Math.floor((frame?.w ?? 0) * s), h: Math.floor((frame?.h ?? 0) * s) };
  const fitRef = useRef(fit);
  fitRef.current = fit;
  const setView = (v: View) => {
    const { w, h } = fitRef.current;
    const z = clamp(v.z, 1, 5);
    const next = { z, x: clamp(v.x, w * (1 - z), 0), y: clamp(v.y, h * (1 - z), 0) };
    viewRef.current = next;
    setViewState(next);
  };

  useEffect(() => {
    const el = box.current!;
    const ro = new ResizeObserver(() => {
      setBoxSize({ w: el.clientWidth, h: el.clientHeight });
      setView({ z: 1, x: 0, y: 0 }); // turned the phone: start from the whole screen
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Live video of the PC screen (H.264, played by the phone's own decoder); JPEG pictures one
  // after another if this phone can't play it.
  useEffect(() => {
    let live = true;
    const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

    async function video() {
      let dec: VideoDecoder | null = null;
      let key = true; // ask for a whole picture: at the start, and after anything goes wrong
      let fails = 0;
      let skip = false; // fell behind: wait for the next whole picture
      // Pictures go on screen as image bitmaps: drawing a video frame on a 2D canvas takes ~40 ms
      // on some phones, too slow for 30 a second.
      const show = (f: VideoFrame) => {
        const c = canvas.current;
        if (!c || !live) return f.close();
        createImageBitmap(f)
          .then((bm) => {
            if (c.width !== bm.width || c.height !== bm.height) [c.width, c.height] = [bm.width, bm.height];
            c.getContext("bitmaprenderer")!.transferFromImageBitmap(bm);
          }, () => {})
          .finally(() => f.close());
      };
      try {
        while (live) {
          let r: { w: number; h: number; chunks: Chunk[] };
          try {
            r = await api.extRequest(peer.id, { op: "video", w: 1920, key });
          } catch (e) {
            if (!live) break;
            setErr(errMsg(e));
            key = true;
            await wait(2000);
            continue;
          }
          if (!live) break;
          key = false;
          setErr("");
          if (r.w) setFrame((f) => (f && !f.src && f.w === r.w && f.h === r.h ? f : { w: r.w, h: r.h }));
          for (const c of r.chunks) {
            const data = bytes(c.d);
            // A slow phone skips ahead to the next whole picture instead of falling further behind.
            if (c.k) skip = false;
            else if (dec?.state === "configured" && dec.decodeQueueSize > 3) skip = true;
            if (skip) {
              key = true;
              continue;
            }
            if (dec?.state !== "configured") {
              if (!c.k) {
                key = true; // can't start in the middle: wait for a whole picture
                continue;
              }
              const codec = avc(data);
              if (fails >= 3 || !codec || !(await VideoDecoder.isConfigSupported({ codec })).supported) return false;
              dec = new VideoDecoder({ output: show, error: () => fails++ }); // closes itself on error
              dec.configure({ codec, optimizeForLatency: true });
            }
            dec.decode(new EncodedVideoChunk({ type: c.k ? "key" : "delta", timestamp: c.t, data }));
          }
        }
      } finally {
        if (dec && dec.state !== "closed") dec.close();
      }
      return true;
    }

    async function pictures() {
      while (live) {
        try {
          const r = await api.extRequest<{ jpg: string; w: number; h: number }>(peer.id, { op: "screen", w: 2560 });
          if (!live) break;
          setFrame({ src: `data:image/jpeg;base64,${r.jpg}`, w: r.w, h: r.h });
          setErr("");
          await wait(60);
        } catch (e) {
          if (!live) break;
          setErr(errMsg(e));
          await wait(2000);
        }
      }
    }

    (async () => {
      if (!("VideoDecoder" in window) || !(await video())) await pictures();
    })();
    return () => {
      live = false;
    };
  }, [peer.id]);

  /** Where a finger is, as a spot of the PC screen (0 to 1 each way). */
  function to(p: Pt) {
    const r = pic.current!.getBoundingClientRect();
    send({ op: "to", x: clamp((p.x - r.left) / r.width, 0, 1), y: clamp((p.y - r.top) / r.height, 0, 1) });
  }

  // One gesture at a time: one finger clicks or drags, two zoom or scroll.
  const g = useRef({
    pts: new Map<number, Pt>(),
    start: null as Pt | null,
    drag: false,
    done: false,
    timer: 0,
    two: null as null | { d: number; mid: Pt; last: Pt; view: View; mode: "" | "zoom" | "scroll"; sy: number },
  });

  function down(e: React.PointerEvent) {
    const G = g.current;
    e.currentTarget.setPointerCapture(e.pointerId);
    setHint(false);
    const p = { x: e.clientX, y: e.clientY };
    G.pts.set(e.pointerId, p);
    if (G.pts.size === 1) {
      Object.assign(G, { start: p, drag: false, done: false });
      G.timer = window.setTimeout(() => {
        if (G.drag || !G.start || G.pts.size !== 1) return;
        to(G.start);
        send({ op: "btn", b: "right" });
        G.done = true;
        navigator.vibrate?.(20);
      }, HOLD_MS);
    } else if (G.pts.size === 2) {
      clearTimeout(G.timer);
      if (G.drag) send({ op: "btn", d: "up" }); // a second finger ends a drag
      G.drag = false;
      G.done = true;
      const [a, b] = [...G.pts.values()];
      G.two = { d: dist(a, b), mid: mid(a, b), last: mid(a, b), view: viewRef.current, mode: "", sy: 0 };
    }
  }

  function move(e: React.PointerEvent) {
    const G = g.current;
    if (!G.pts.has(e.pointerId)) return;
    const p = { x: e.clientX, y: e.clientY };
    G.pts.set(e.pointerId, p);
    if (G.pts.size === 1 && G.start && !G.done) {
      if (!G.drag && dist(p, G.start) > SLOP) {
        clearTimeout(G.timer);
        G.drag = true;
        to(G.start);
        send({ op: "btn", d: "down" });
      }
      if (G.drag) to(p);
    } else if (G.pts.size === 2 && G.two) {
      const t = G.two;
      const [a, b] = [...G.pts.values()];
      const d = dist(a, b);
      const m = mid(a, b);
      // Pinching, or moving a zoomed-in picture, zooms; moving both fingers together scrolls.
      if (!t.mode && (Math.abs(d - t.d) > 24 || (t.view.z > 1 && dist(m, t.mid) > 12))) t.mode = "zoom";
      else if (!t.mode && dist(m, t.mid) > 12) {
        t.mode = "scroll";
        to(t.mid);
      }
      if (t.mode === "zoom") {
        const r = box.current!.getBoundingClientRect();
        const o = { x: r.left + pic.current!.offsetLeft, y: r.top + pic.current!.offsetTop };
        const z = clamp((t.view.z * d) / t.d, 1, 5);
        // The spot first under the fingers stays under them.
        const cx = (t.mid.x - o.x - t.view.x) / t.view.z;
        const cy = (t.mid.y - o.y - t.view.y) / t.view.z;
        setView({ z, x: m.x - o.x - cx * z, y: m.y - o.y - cy * z });
      } else if (t.mode === "scroll") {
        t.sy -= m.y - t.last.y;
        const n = Math.trunc(t.sy / 24); // ~24 px of finger per wheel notch
        if (n) send({ op: "scroll", x: 0, y: n });
        t.sy -= n * 24;
      }
      t.last = m;
    }
  }

  function up(e: React.PointerEvent) {
    const G = g.current;
    const p = G.pts.get(e.pointerId);
    if (!p) return;
    G.pts.delete(e.pointerId);
    if (G.pts.size > 0) {
      G.two = null; // the other finger does nothing until both are up
      return;
    }
    clearTimeout(G.timer);
    if (G.drag) {
      to(p);
      send({ op: "btn", d: "up" });
    } else if (!G.done && G.start) {
      to(G.start);
      send({ op: "btn" });
    }
    Object.assign(G, { start: null, drag: false, two: null });
  }

  const bar = "size-11 text-white hover:bg-white/10";
  const tools = [
    { label: "Keyboard", icon: Keyboard, on: keys, run: () => setKeys(!keys) },
    { label: "Undo (Ctrl+Z)", icon: Undo2, run: () => send({ op: "combo", keys: "ctrl+z" }) },
    { label: "Zoom out in the app (Ctrl+−)", icon: ZoomOut, run: () => send({ op: "combo", keys: "ctrl+-" }) },
    { label: "Zoom in in the app (Ctrl+=)", icon: ZoomIn, run: () => send({ op: "combo", keys: "ctrl+=" }) },
  ];

  return (
    <div className="fixed inset-0 z-40 flex flex-col bg-black px-safe pt-safe pb-safe text-white">
      <header className="flex items-center gap-1 py-1">
        <Button variant="ghost" size="icon" className={bar} onClick={onClose} aria-label="Back">
          <ChevronLeft className="size-5" />
        </Button>
        <h2 className="flex-1 truncate text-[15px] font-semibold">{peer.name}</h2>
        {view.z > 1 && (
          <Button variant="ghost" size="sm" className="text-white hover:bg-white/10" onClick={() => setView({ z: 1, x: 0, y: 0 })}>
            <Minimize2 /> Whole screen
          </Button>
        )}
      </header>
      <div
        ref={box}
        className="relative min-h-0 flex-1 touch-none overflow-hidden"
        onPointerDown={down}
        onPointerMove={move}
        onPointerUp={up}
        onPointerCancel={up}
      >
        {frame && (
          <div
            ref={pic}
            className="absolute origin-top-left"
            style={{
              left: (boxSize.w - fit.w) / 2,
              top: (boxSize.h - fit.h) / 2,
              width: fit.w,
              height: fit.h,
              transform: `translate(${view.x}px, ${view.y}px) scale(${view.z})`,
            }}
          >
            {frame.src ? (
              <img src={frame.src} alt="" className="h-full w-full select-none" draggable={false} />
            ) : (
              <canvas ref={canvas} className="h-full w-full" />
            )}
          </div>
        )}
        {(!frame || err) && (
          <p className="absolute inset-x-0 top-2 mx-auto w-fit max-w-72 rounded bg-black/70 px-2 py-1 text-center text-sm text-white/80">
            {err || `Connecting to ${peer.name}…`}
          </p>
        )}
        {frame && hint && (
          <p className="pointer-events-none absolute inset-x-0 bottom-2 mx-auto w-fit max-w-80 rounded bg-black/70 px-3 py-1.5 text-center text-xs text-white/90">
            Tap to click · drag to drag or draw · hold to right-click · pinch to zoom · two fingers to scroll
          </p>
        )}
      </div>
      {keys && (
        <div className="flex items-center gap-1 pt-2">
          <Input
            autoFocus
            placeholder="Type on the PC"
            aria-label="Type on the PC"
            autoCapitalize="off"
            autoCorrect="off"
            className="h-11 flex-1 border-white/20 bg-white/10 text-base text-white"
            onInput={(e) => {
              typed(send, prevText.current, e.currentTarget.value);
              prevText.current = e.currentTarget.value;
            }}
            onKeyDown={(e) => {
              if (e.key !== "Enter") return;
              send({ op: "key", k: "enter" });
              e.currentTarget.value = prevText.current = "";
            }}
          />
          <Button variant="ghost" size="icon" className={bar} onClick={() => send({ op: "key", k: "backspace" })} aria-label="Backspace">
            <Delete className="size-5" />
          </Button>
          <Button variant="ghost" size="icon" className={bar} onClick={() => send({ op: "key", k: "enter" })} aria-label="Enter">
            <CornerDownLeft className="size-5" />
          </Button>
        </div>
      )}
      <footer className="flex items-center justify-center gap-1 pt-2">
        {tools.map((t) => (
          <Button
            key={t.label}
            variant="ghost"
            size="icon"
            className={cn(bar, t.on && "bg-white/20")}
            onClick={t.run}
            aria-label={t.label}
            aria-pressed={t.on}
            title={t.label}
          >
            <t.icon className="size-5" />
          </Button>
        ))}
        <Button variant="ghost" size="sm" className="h-11 text-white hover:bg-white/10" onClick={() => send({ op: "key", k: "esc" })}>
          Esc
        </Button>
      </footer>
    </div>
  );
}
