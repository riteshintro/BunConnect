import { useEffect, useRef, useState } from "react";
import { Camera, Mic, RefreshCw, ScanLine, Square } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { api, b64, errMsg, type Peer } from "@/lib/api";
import { scanCode } from "@/lib/scan";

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
    send({ op: "text", s: code });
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
