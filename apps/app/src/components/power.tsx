import { useEffect, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { Lock, Moon, Power, RotateCcw, Sunrise, type LucideIcon } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { api, errMsg, type Peer } from "@/lib/api";

const macsKey = (id: string) => `bunc.macs.${id}`;

type Action = { what: string; label: string; icon: LucideIcon; confirm?: string };

/** Phone: lock, sleep, restart or shut down a PC, and wake it while it's off. */
export function PowerDialog({ peer, onClose }: { peer: Peer; onClose: () => void }) {
  const [macs, setMacs] = useState<string[]>(() => JSON.parse(localStorage.getItem(macsKey(peer.id)) ?? "[]"));
  const [busy, setBusy] = useState("");

  // Learn the PC's network addresses while it's on, for waking it later.
  useEffect(() => {
    if (!peer.online) return;
    api.extRequest<string[]>(peer.id, { op: "macs" }).then(
      (m) => {
        localStorage.setItem(macsKey(peer.id), JSON.stringify(m));
        setMacs(m);
      },
      () => {},
    );
  }, [peer.id, peer.online]);

  const actions: Action[] = [
    { what: "lock", label: "Lock", icon: Lock },
    { what: "sleep", label: "Sleep", icon: Moon },
    { what: "restart", label: "Restart", icon: RotateCcw, confirm: `Restart ${peer.name} now? Anything not saved there will be lost.` },
    { what: "shutdown", label: "Shut down", icon: Power, confirm: `Shut down ${peer.name} now? Anything not saved there will be lost.` },
  ];

  async function run(a: Action) {
    if (a.confirm && !(await ask(a.confirm, { title: a.label, kind: "warning", okLabel: a.label, cancelLabel: "Cancel" }))) return;
    setBusy(a.what);
    try {
      await api.extRequest(peer.id, { op: "power", what: a.what });
      toast.success(`${peer.name}: ${a.label.toLowerCase()} done`);
      onClose();
    } catch (e) {
      toast.error(errMsg(e));
    } finally {
      setBusy("");
    }
  }

  async function wake() {
    setBusy("wake");
    try {
      await api.wake(macs);
      toast.success(`Wake signal sent. ${peer.name} connects when it's up, usually within a minute.`, { duration: 8000 });
    } catch (e) {
      toast.error(errMsg(e));
    } finally {
      setBusy("");
    }
  }

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Power: {peer.name}</DialogTitle>
          <DialogDescription>
            {peer.online
              ? "Restart and Shut down ask first."
              : "The PC is off or asleep. Wake works when it's on a cable, or its Wi-Fi supports waking."}
          </DialogDescription>
        </DialogHeader>
        {peer.online && (
          <div className="grid grid-cols-2 gap-3">
            {actions.map((a) => (
              <Button key={a.what} variant="outline" className="h-20 flex-col gap-1.5 rounded-2xl" disabled={!!busy} onClick={() => run(a)}>
                <a.icon className="size-6" />
                {a.label}
              </Button>
            ))}
          </div>
        )}
        {!peer.online && (
          <Button className="h-14 rounded-2xl" disabled={!!busy || !macs.length} onClick={wake}>
            <Sunrise className="size-5" /> Wake {peer.name}
          </Button>
        )}
        {!peer.online && !macs.length && (
          <p className="text-xs text-muted-foreground">Open Power once while the PC is on, so this phone learns how to wake it.</p>
        )}
      </DialogContent>
    </Dialog>
  );
}
