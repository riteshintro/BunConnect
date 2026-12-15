import { useEffect, useRef, useState } from "react";
import { Camera, Loader2, Mic, RefreshCw, ScanLine, Square } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { api, b64, errMsg, type Peer } from "@/lib/api";
import { scanCode } from "@/lib/scan";
import { cn } from "@/lib/utils";

type Send = (v: object) => void;

/** Scan to PC: each code is typed into whatever window is active on the PC. */
export function Scan({ send }: { send: Send }) {
  const [enter, setEnter] = useState(() => localStorage.getItem("bunc.scanEnter") !== "0");
  const [again, setAgain] = useState(() => localStorage.getItem("bunc.scanAgain") === "1");
  const [history, setHistory] = useState<string[]>([]);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => localStorage.setItem("bunc.scanEnter", enter ? "1" : "0"), [enter]);
  useEffect(() => localStorage.setItem("bunc.scanAgain", again ? "1" : "0"), [again]);

  const type = (code: string) => {
    send({ op: "text", s: code, paste: true });
    if (enter) send({ op: "key", k: "enter" });
  };

  async function run() {
    setErr(null);
    try {
      for (;;) {
        const code = await scanCode();
        if (code == null) return;
        type(code);
        setHistory((h) => [code, ...h].slice(0, 30));
        if (!again) return;
        await new Promise((r) => setTimeout(r, 700)); // don't read the same label twice
      }
    } catch (e) {
      setErr(errMsg(e));
    }
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <Button size="lg" className="h-16 text-base" onClick={run}>
        <ScanLine className="size-6" /> Scan
      </Button>
      <p className="text-center text-xs text-muted-foreground">
        Click where the code should go on the PC first (a form, a spreadsheet cell).
      </p>
      <label className="flex items-center gap-2 text-sm">
        <Switch checked={enter} onCheckedChange={setEnter} /> Press Enter after each code
      </label>
      <label className="flex items-center gap-2 text-sm">
        <Switch checked={again} onCheckedChange={setAgain} /> Keep scanning (Back to stop)
      </label>
      {err && <p className="text-sm text-destructive">{err}</p>}
      <div className="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto">
        {history.map((c, i) => (
          <div key={i} className="flex items-center gap-2 rounded-md border px-3 py-2">
            <span className="min-w-0 flex-1 truncate font-mono text-sm">{c}</span>
            <Button size="sm" variant="ghost" onClick={() => type(c)}>
              Send again
            </Button>
          </div>
        ))}
      </div>
    </div>
  );
}

// ponytail: Flash-Lite is fast and has the biggest free quota; swap for gemini-flash-latest if quality falls short.
const GEMINI = "https://generativelanguage.googleapis.com/v1beta/models/gemini-flash-lite-latest:generateContent";
const PROMPT =
  "Transcribe this dictation into clean, ready-to-send text. Fix punctuation, capitalization and grammar, remove filler " +
  "words (um, uh, like) and false starts, and apply the speaker's own corrections (\"no, I mean...\"). Keep their " +
  "language, words and meaning; don't add anything or answer it. Output only the text, nothing else. No speech: output nothing.";

/** 16-bit mono WAV, a format Gemini takes. */
function wav(chunks: Float32Array[], rate: number): ArrayBuffer {
  const n = chunks.reduce((a, c) => a + c.length, 0);
  const b = new DataView(new ArrayBuffer(44 + n * 2));
  const str = (o: number, s: string) => [...s].forEach((c, i) => b.setUint8(o + i, c.charCodeAt(0)));
  str(0, "RIFF");
  b.setUint32(4, 36 + n * 2, true);
  str(8, "WAVEfmt ");
  b.setUint32(16, 16, true);
  b.setUint16(20, 1, true); // PCM
  b.setUint16(22, 1, true); // mono
  b.setUint32(24, rate, true);
  b.setUint32(28, rate * 2, true);
  b.setUint16(32, 2, true);
  b.setUint16(34, 16, true);
  str(36, "data");
  b.setUint32(40, n * 2, true);
  let o = 44;
  for (const c of chunks) for (const x of c) (b.setInt16(o, Math.max(-1, Math.min(1, x)) * 32767, true), (o += 2));
  return b.buffer;
}

async function transcribe(key: string, audio: string): Promise<string> {
  const r = await fetch(GEMINI, {
    method: "POST",
    headers: { "Content-Type": "application/json", "x-goog-api-key": key },
    body: JSON.stringify({ contents: [{ parts: [{ text: PROMPT }, { inline_data: { mime_type: "audio/wav", data: audio } }] }] }),
  });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error?.message ?? `Gemini answered ${r.status}`);
  return (j.candidates?.[0]?.content?.parts ?? []).map((p: { text?: string }) => p.text ?? "").join("").trim();
}

/** Dictate to PC: speak on the phone, the text is typed into whatever has focus on the PC. Uses the
 * phone's own speech recognition (free, no key), or Gemini with a key, which also cleans it up. */
export function Voice({ send }: { send: Send }) {
  const [key, setKey] = useState(() => localStorage.getItem("bunc.geminiKey") ?? "");
  const [editKey, setEditKey] = useState(false);
  const [enter, setEnter] = useState(() => localStorage.getItem("bunc.voiceEnter") === "1");
  const [state, setState] = useState<"idle" | "rec" | "busy">("idle");
  const [level, setLevel] = useState(0);
  const [history, setHistory] = useState<string[]>([]);
  const [failed, setFailed] = useState<string | null>(null); // last recording, kept so a failed call can be retried
  const stop = useRef<((keep: boolean) => void) | null>(null);
  useEffect(() => localStorage.setItem("bunc.voiceEnter", enter ? "1" : "0"), [enter]);
  useEffect(() => () => stop.current?.(false), []);

  const type = (t: string, log = true) => {
    send({ op: "text", s: enter ? t : `${t} `, paste: true });
    if (enter) send({ op: "key", k: "enter" });
    if (log) setHistory((h) => [t, ...h].slice(0, 30));
  };

  /** Phone recognition: one phrase per call, ending when the speaker pauses; keeps going until stopped,
   * typing each phrase as it's done. */
  async function listen() {
    let on = true;
    let keep = true;
    stop.current = (k) => {
      on = false;
      keep = k;
      stop.current = null;
      void api.android({ op: "stt_stop" }).catch(() => {});
    };
    setState("rec");
    keepOn(true);
    try {
      while (on) {
        const t = (await api.android<string>({ op: "stt" })).trim();
        if (t && keep) type(t);
      }
    } catch (e) {
      stop.current = null;
      if (keep) toast.error(`Voice: ${errMsg(e)}`);
    }
    keepOn(false);
    if (keep) setState("idle");
  }

  async function run(audio: string) {
    setState("busy");
    setFailed(null);
    try {
      const t = await transcribe(key, audio);
      if (t) type(t);
      else toast("Didn't catch any speech");
    } catch (e) {
      setFailed(audio);
      toast.error(`Voice: ${errMsg(e)}`);
    }
    setState("idle");
  }

  /** Gemini: record until tapped again, then send it all at once. */
  async function record() {
    try {
      const s = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true } });
      const ctx = new AudioContext({ sampleRate: 16000 }); // speech needs no more; keeps uploads small
      const src = ctx.createMediaStreamSource(s);
      const proc = ctx.createScriptProcessor(4096, 1, 1);
      const chunks: Float32Array[] = [];
      let peak = 0;
      proc.onaudioprocess = (e) => {
        const f = e.inputBuffer.getChannelData(0);
        chunks.push(new Float32Array(f));
        for (const x of f) peak = Math.max(peak * 0.999, Math.abs(x));
      };
      src.connect(proc);
      proc.connect(ctx.destination);
      const t = setInterval(() => setLevel(peak), 100);
      keepOn(true);
      stop.current = (keep) => {
        clearInterval(t);
        proc.disconnect();
        s.getTracks().forEach((t) => t.stop());
        void ctx.close();
        keepOn(false);
        stop.current = null;
        setLevel(0);
        if (keep && chunks.length) void run(b64(wav(chunks, ctx.sampleRate)));
        else setState("idle");
      };
      setState("rec");
    } catch (e) {
      toast.error(`Microphone: ${errMsg(e)}`);
    }
  }

  if (editKey)
    return (
      <div className="m-auto flex w-full max-w-sm flex-col gap-3">
        <p className="font-medium">Clean up with Gemini (optional)</p>
        <p className="text-sm text-muted-foreground">
          Without a key, the phone's own speech recognition types what you say as it is. With a free Google Gemini key it also
          fixes punctuation, drops "um"s and applies your corrections. Get one at{" "}
          <span className="font-mono text-foreground">aistudio.google.com/apikey</span>. Your recordings then go to Google; the
          key stays on this phone.
        </p>
        <Input
          value={key}
          onChange={(e) => setKey(e.target.value.trim())}
          placeholder="Gemini API key"
          aria-label="Gemini API key"
          autoCapitalize="off"
          autoCorrect="off"
          className="h-12 font-mono"
        />
        <div className="flex gap-2">
          <Button
            variant="outline"
            className="flex-1"
            onClick={() => {
              localStorage.removeItem("bunc.geminiKey");
              setKey("");
              setEditKey(false);
            }}
          >
            No key
          </Button>
          <Button
            className="flex-1"
            disabled={!key}
            onClick={() => {
              localStorage.setItem("bunc.geminiKey", key);
              setEditKey(false);
            }}
          >
            Save
          </Button>
        </div>
      </div>
    );

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <button
        disabled={state === "busy"}
        onClick={() => (state === "rec" ? stop.current?.(true) : key ? record() : listen())}
        aria-label={state === "rec" ? "Stop" : "Start speaking"}
        className={cn(
          "mx-auto mt-4 flex size-40 flex-col items-center justify-center gap-1 rounded-full text-sm font-medium transition-colors",
          state === "rec" ? "bg-destructive text-white" : "bg-primary text-primary-foreground",
          state === "busy" && "opacity-60",
        )}
        style={state === "rec" ? { boxShadow: `0 0 0 ${key ? Math.min(24, level * 60) : 12}px color-mix(in oklab, var(--destructive) 30%, transparent)` } : undefined}
      >
        {state === "busy" ? <Loader2 className="size-12 animate-spin" /> : state === "rec" ? <Square className="size-12" /> : <Mic className="size-12" />}
        {state === "busy" ? "Typing…" : state === "rec" ? (key ? "Tap to type" : "Listening… tap to stop") : "Tap to speak"}
      </button>
      <p className="text-center text-xs text-muted-foreground">
        Click where the text should go on the PC first.{" "}
        {key ? "Typed when you tap again, cleaned up by Gemini." : "Each sentence is typed when you pause."}
      </p>
      {failed && state === "idle" && (
        <Button variant="outline" onClick={() => run(failed)}>
          <RefreshCw /> Try again
        </Button>
      )}
      <div className="flex items-center gap-3 text-sm">
        <label className="flex flex-1 items-center gap-2">
          <Switch checked={enter} onCheckedChange={setEnter} /> Press Enter after
        </label>
        <Button size="sm" variant="ghost" disabled={state !== "idle"} onClick={() => setEditKey(true)}>
          {key ? "Gemini: on" : "Gemini cleanup"}
        </Button>
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto">
        {history.map((t, i) => (
          <div key={i} className="flex items-center gap-2 rounded-md border px-3 py-2">
            <span className="min-w-0 flex-1 text-sm">{t}</span>
            <Button size="sm" variant="ghost" onClick={() => type(t, false)}>
              Send again
            </Button>
          </div>
        ))}
      </div>
    </div>
  );
}

const keepOn = (on: boolean) => void api.android({ op: "keep_on", on }).catch(() => {});

/** The phone's mic and camera for the PC. Runs while this screen is open. */
export function CamMic({ peer }: { peer: Peer }) {
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto">
      <MicCard peer={peer} />
      <CamCard peer={peer} />
    </div>
  );
}

function MicCard({ peer }: { peer: Peer }) {
  const [on, setOn] = useState(false);
  const [level, setLevel] = useState(0);
  const stop = useRef<(() => void) | null>(null);
  useEffect(() => () => stop.current?.(), []);

  async function start() {
    try {
      const s = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
      });
      const ctx = new AudioContext();
      const src = ctx.createMediaStreamSource(s);
      // ponytail: ScriptProcessor is deprecated but needs no extra worklet file; ~43 ms chunks.
      const proc = ctx.createScriptProcessor(2048, 1, 1);
      let peak = 0;
      proc.onaudioprocess = (e) => {
        const f = e.inputBuffer.getChannelData(0);
        const pcm = new Int16Array(f.length);
        for (let i = 0; i < f.length; i++) {
          const x = Math.max(-1, Math.min(1, f[i]));
          pcm[i] = x * 32767;
          peak = Math.max(peak * 0.999, Math.abs(x));
        }
        void api.extSend(peer.id, { op: "mic", r: ctx.sampleRate, d: b64(pcm.buffer) }).catch(() => {});
      };
      src.connect(proc);
      proc.connect(ctx.destination); // silent: we never write the output
      const t = setInterval(() => setLevel(peak), 100);
      keepOn(true);
      stop.current = () => {
        clearInterval(t);
        proc.disconnect();
        s.getTracks().forEach((t) => t.stop());
        void ctx.close();
        void api.extSend(peer.id, { op: "mic", end: true }).catch(() => {});
        keepOn(false);
        stop.current = null;
      };
      setOn(true);
    } catch (e) {
      toast.error(`Microphone: ${errMsg(e)}`);
    }
  }

  return (
    <section className="flex flex-col gap-2 rounded-lg border p-3">
      <div className="flex items-center gap-2">
        <Mic className="size-5 text-muted-foreground" />
        <p className="flex-1 font-medium">Phone as microphone</p>
        {on ? (
          <Button size="sm" variant="destructive" onClick={() => (stop.current?.(), setOn(false))}>
            <Square /> Stop
          </Button>
        ) : (
          <Button size="sm" onClick={start}>
            Start
          </Button>
        )}
      </div>
      {on && <div className="h-1.5 rounded bg-primary transition-[width]" style={{ width: `${Math.min(100, level * 140)}%` }} />}
      <p className="text-xs text-muted-foreground">
        Plays on the PC. To use it as a mic in Zoom or Teams, install the free VB-Cable on the PC and pick "CABLE Input" in Bun
        Connect there.
      </p>
    </section>
  );
}

function CamCard({ peer }: { peer: Peer }) {
  const [on, setOn] = useState(false);
  const [back, setBack] = useState(true);
  const [hd, setHd] = useState(false);
  const video = useRef<HTMLVideoElement>(null);
  const run = useRef(0); // bumps on every start/stop so old loops end
  const live = useRef(false);
  // Leaving the tab ends the stream, so the PC closes its camera view.
  useEffect(() => () => void (live.current && end()), []);

  function stopCam() {
    const s = video.current?.srcObject as MediaStream | null;
    s?.getTracks().forEach((t) => t.stop());
    if (video.current) video.current.srcObject = null;
  }

  async function start(facingBack = back, big = hd) {
    const id = ++run.current;
    stopCam();
    try {
      const h = big ? 720 : 480;
      const s = await navigator.mediaDevices.getUserMedia({
        video: { facingMode: facingBack ? "environment" : "user", height: { ideal: h }, width: { ideal: (h * 16) / 9 } },
      });
      const v = video.current!;
      v.srcObject = s;
      await v.play();
      live.current = true;
      setOn(true);
      keepOn(true);
      const canvas = document.createElement("canvas");
      const g = canvas.getContext("2d")!;
      while (run.current === id) {
        const t0 = performance.now();
        if (v.videoWidth) {
          canvas.width = v.videoWidth;
          canvas.height = v.videoHeight;
          g.drawImage(v, 0, 0);
          const d = canvas.toDataURL("image/jpeg", 0.7).slice("data:image/jpeg;base64,".length);
          // One frame in flight: the PC's answer paces us to what the link can carry.
          await api.extRequest(peer.id, { op: "cam", d });
        }
        await new Promise((r) => setTimeout(r, Math.max(0, 1000 / 24 - (performance.now() - t0))));
      }
    } catch (e) {
      if (run.current === id) {
        toast.error(`Camera: ${errMsg(e)}`);
        end();
      }
    }
  }

  function end() {
    live.current = false;
    run.current++;
    stopCam();
    setOn(false);
    keepOn(false);
    void api.extRequest(peer.id, { op: "cam", d: null }).catch(() => {});
  }

  return (
    <section className="flex flex-col gap-2 rounded-lg border p-3">
      <div className="flex items-center gap-2">
        <Camera className="size-5 text-muted-foreground" />
        <p className="flex-1 font-medium">Phone as camera</p>
        {on ? (
          <Button size="sm" variant="destructive" onClick={end}>
            <Square /> Stop
          </Button>
        ) : (
          <Button size="sm" onClick={() => start()}>
            Start
          </Button>
        )}
      </div>
      <video ref={video} muted playsInline className={on ? "w-full rounded-md bg-black" : "hidden"} />
      <div className="flex flex-wrap items-center gap-3 text-sm">
        <Button
          size="sm"
          variant="outline"
          onClick={() => {
            setBack(!back);
            if (on) start(!back, hd);
          }}
        >
          <RefreshCw /> {back ? "Back camera" : "Front camera"}
        </Button>
        <label className="flex items-center gap-2">
          <Switch
            checked={hd}
            onCheckedChange={(v) => {
              setHd(v);
              if (on) start(back, v);
            }}
          />
          HD
        </label>
      </div>
      <p className="text-xs text-muted-foreground">
        Shows in a window on the PC. Keep this screen open while streaming.
      </p>
    </section>
  );
}
