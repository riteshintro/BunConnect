import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Maximize, Mic, Volume2, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { api, errMsg, type BuncEvent, type Peer, type Stream } from "@/lib/api";

/** What phones are doing with this PC right now: listening to its sound, or using it as a speaker for their mic. */
export function StreamsBar({ peers }: { peers: Peer[] }) {
  const [on, setOn] = useState<Partial<Record<Stream, string>>>({});
  const [outs, setOuts] = useState<{ list: [string, string][]; selected: string | null } | null>(null);
  useEffect(() => {
    const un = listen<BuncEvent>("bunc", ({ payload: p }) => {
      if (p.type !== "stream") return;
      setOn((s) => ({ ...s, [p.what]: p.on ? p.peer : undefined }));
      if (p.err) toast.error(`${p.what === "mic" ? "Phone mic" : "PC sound"}: ${p.err}`);
    });
    return () => void un.then((f) => f());
  }, []);
  useEffect(() => {
    if (on.mic) api.audioOutputs().then(setOuts, (e) => toast.error(errMsg(e)));
  }, [on.mic]);
  const name = (id?: string) => peers.find((p) => p.id === id)?.name ?? "A phone";
  if (!on.listen && !on.mic) return null;

  return (
    <div className="flex flex-col gap-2 rounded-lg border border-primary/40 bg-accent/40 p-3 text-sm">
      {on.listen && (
        <p className="flex items-center gap-2">
          <Volume2 className="size-4 shrink-0" />
          <span className="min-w-0 flex-1">{name(on.listen)} is playing this PC's sound.</span>
        </p>
      )}
      {on.mic && (
        <div className="flex flex-wrap items-center gap-2">
          <Mic className="size-4 shrink-0" />
          <span>{name(on.mic)}'s mic plays on</span>
          <select
            className="min-w-0 flex-1 rounded-md border bg-background px-2 py-1"
            value={outs?.selected ?? ""}
            onChange={async (e) => {
              const id = e.target.value || null;
              await api.setMicOut(id);
              setOuts((o) => o && { ...o, selected: id });
            }}
          >
            <option value="">Default speakers</option>
            {outs?.list.map(([id, n]) => (
              <option key={id} value={id}>
                {n}
              </option>
            ))}
          </select>
        </div>
      )}
      <Button size="sm" variant="outline" className="self-end" onClick={() => api.stopStreams()}>
        Stop
      </Button>
    </div>
  );
}

/** A phone's camera, full window. Use it in a call by sharing this window (or OBS window capture). */
export function CamView({ peers }: { peers: Peer[] }) {
  const [cam, setCam] = useState<{ peer: string; src: string } | null>(null);
  const hidden = useRef<string | null>(null); // closed by the user until that phone stops and starts again
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const un = listen<BuncEvent>("bunc", ({ payload: p }) => {
      if (p.type !== "cam") return;
      if (!p.d) {
        if (hidden.current === p.peer) hidden.current = null;
        return setCam((c) => (c?.peer === p.peer ? null : c));
      }
      if (hidden.current !== p.peer) setCam({ peer: p.peer, src: `data:image/jpeg;base64,${p.d}` });
    });
    return () => void un.then((f) => f());
  }, []);
  if (!cam) return null;
  const name = peers.find((p) => p.id === cam.peer)?.name ?? "Phone";

  return (
    <div ref={box} className="group fixed inset-0 z-50 flex items-center justify-center bg-black">
      <img src={cam.src} alt={`${name} camera`} className="size-full object-contain" />
      <div className="absolute top-2 right-2 flex gap-2 opacity-0 transition-opacity group-hover:opacity-100">
        <Button size="icon" variant="secondary" onClick={() => box.current?.requestFullscreen().catch(() => {})} aria-label="Full screen">
          <Maximize />
        </Button>
        <Button
          size="icon"
          variant="secondary"
          onClick={() => {
            hidden.current = cam.peer;
            setCam(null);
            if (document.fullscreenElement) void document.exitFullscreen();
          }}
          aria-label="Close"
        >
          <X />
        </Button>
      </div>
    </div>
  );
}

/** Where the phone's mic plays on this PC. A virtual cable makes it a microphone for other apps. */
export function MicOutSelect() {
  const [outs, setOuts] = useState<{ list: [string, string][]; selected: string | null } | null>(null);
  useEffect(() => {
    api.audioOutputs().then(setOuts, (e) => toast.error(errMsg(e)));
  }, []);
  return (
    <select
      aria-label="Phone mic plays on"
      className="h-10 min-w-0 rounded-md border bg-background px-2 text-sm font-normal"
      value={outs?.selected ?? ""}
      onChange={async (e) => {
        const id = e.target.value || null;
        await api.setMicOut(id);
        setOuts((o) => o && { ...o, selected: id });
      }}
    >
      <option value="">Default speakers</option>
      {outs?.list.map(([id, n]) => (
        <option key={id} value={id}>
          {n}
        </option>
      ))}
    </select>
  );
}

export function MicOutDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Phone mic</DialogTitle>
          <DialogDescription>
            Start the mic on the phone: open this PC, tap Mic. To use it in Zoom or Teams, install the free VB-Cable, pick "CABLE
            Input" here and "CABLE Output" as the microphone in the call.
          </DialogDescription>
        </DialogHeader>
        <label className="flex flex-col gap-1.5 text-sm font-medium">
          Plays on
          {open && <MicOutSelect />}
        </label>
      </DialogContent>
    </Dialog>
  );
}
