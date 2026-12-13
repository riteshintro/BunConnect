import { useEffect, useState } from "react";
import { Bell, Flashlight, Vibrate } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Switch } from "@/components/ui/switch";
import { api, errMsg, type Peer } from "@/lib/api";

type Quick = { torch: boolean; has_torch: boolean; ringer: "normal" | "vibrate" | "silent"; vol: Record<string, [number, number]> };
const SOUNDS: [string, string][] = [
  ["media", "Media"],
  ["ring", "Ringtone"],
  ["alarm", "Alarm"],
];

/** PC: the phone's flashlight, ring mode and volumes. */
export function QuickDialog({ peer, onClose }: { peer: Peer; onClose: () => void }) {
  const [q, setQ] = useState<Quick | null>(null);
  const [err, setErr] = useState("");
  const load = () =>
    api.extRequest<Quick>(peer.id, { op: "quick_get" }).then(
      (v) => (setQ(v), setErr("")),
      (e) => setErr(errMsg(e)),
    );
  useEffect(() => {
    load();
  }, [peer.id]);

  async function run(v: Record<string, unknown>) {
    try {
      await api.extRequest(peer.id, v);
    } catch (e) {
      toast.error(errMsg(e));
    }
    load();
  }

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Quick actions: {peer.name}</DialogTitle>
          <DialogDescription>Changes happen on the phone right away.</DialogDescription>
        </DialogHeader>
        {err && <p className="text-sm text-red-600 dark:text-red-400">{err}</p>}
        {q && (
          <div className="flex flex-col gap-4">
            {q.has_torch && (
              <label className="flex items-center gap-3">
                <Flashlight className="size-5 text-muted-foreground" />
                <span className="flex-1 text-sm font-medium">Flashlight</span>
                <Switch checked={q.torch} onCheckedChange={(on) => run({ op: "torch", on })} />
              </label>
            )}
            <div className="flex items-center gap-3">
              <span className="flex-1 text-sm font-medium">When calls and messages come in</span>
              <div className="flex gap-1 rounded-lg bg-muted p-1">
                {(
                  [
                    ["normal", "Ring", Bell],
                    ["vibrate", "Vibrate", Vibrate],
                  ] as const
                ).map(([mode, label, Icon]) => (
                  <Button key={mode} size="sm" variant={q.ringer === mode ? "default" : "ghost"} onClick={() => run({ op: "ringer", mode })}>
                    <Icon /> {label}
                  </Button>
                ))}
              </div>
            </div>
            {q.ringer === "silent" && <p className="text-xs text-muted-foreground">The phone is on silent (Do not disturb).</p>}
            {SOUNDS.map(([key, label]) => {
              const [cur, max] = q.vol[key] ?? [0, 1];
              return (
                <label key={key} className="flex items-center gap-3">
                  <span className="w-20 text-sm font-medium">{label}</span>
                  <input
                    type="range"
                    min={0}
                    max={max}
                    value={cur}
                    onChange={(e) => {
                      const level = Number(e.currentTarget.value);
                      setQ((old) => old && { ...old, vol: { ...old.vol, [key]: [level, max] } });
                    }}
                    onPointerUp={(e) => run({ op: "volume", stream: key, level: Number(e.currentTarget.value) })}
                    onKeyUp={(e) => run({ op: "volume", stream: key, level: Number(e.currentTarget.value) })}
                    className="flex-1 accent-primary"
                    aria-label={`${label} volume`}
                  />
                  <span className="w-10 text-right text-xs text-muted-foreground tabular-nums">
                    {cur}/{max}
                  </span>
                </label>
              );
            })}
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
