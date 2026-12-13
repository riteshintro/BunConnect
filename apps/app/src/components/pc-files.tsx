import { useEffect, useState } from "react";
import { Check, ChevronLeft, Download, File, Folder, HardDrive } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { api, errMsg, fmtBytes, type Peer } from "@/lib/api";
import { useBack } from "@/lib/back";
import { cn } from "@/lib/utils";

type Entry = { name: string; path: string; dir: boolean; size: number; modified: number; place?: boolean };
type Listing = { path: string; parent: string | null; entries: Entry[] };

/** Phone: browse a PC's folders and download files from it. */
export function PcFiles({ peer, onClose }: { peer: Peer; onClose: () => void }) {
  const [at, setAt] = useState<Listing | null>(null);
  const [path, setPath] = useState(""); // "": the PC's main folders and drives
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  useBack(() => (at?.parent != null ? setPath(at.parent) : onClose()));

  useEffect(() => {
    let live = true;
    setBusy(true);
    api.extRequest<Listing>(peer.id, { op: "ls", path }).then(
      (l) => live && (setAt(l), setErr("")),
      (e) => live && setErr(errMsg(e)),
    ).finally(() => live && setBusy(false));
    return () => void (live = false);
  }, [peer.id, path]);

  async function download() {
    try {
      await api.fetchFiles(peer.id, [...picked]);
      toast(`Downloading ${picked.size} item${picked.size === 1 ? "" : "s"} to Download › Bun Connect › ${peer.name}`, { duration: 6000 });
      setPicked(new Set());
    } catch (e) {
      toast.error(errMsg(e));
    }
  }
  const toggle = (p: string) =>
    setPicked((s) => {
      const n = new Set(s);
      if (!n.delete(p)) n.add(p);
      return n;
    });
  const title = at?.path ? at.path.split(/[\\/]/).filter(Boolean).pop() ?? at.path : `${peer.name}`;

  return (
    <div className="fixed inset-0 z-40 flex flex-col bg-background px-safe pt-safe pb-safe">
      <header className="flex items-center gap-1 border-b py-2">
        <Button variant="ghost" size="icon" className="size-11" onClick={() => (at?.parent != null ? setPath(at.parent) : onClose())} aria-label="Back">
          <ChevronLeft className="size-5" />
        </Button>
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-[17px] font-semibold">{title}</h2>
          <p className="truncate text-xs text-muted-foreground">{at?.path || "Folders on the PC"}</p>
        </div>
      </header>
      <div className="flex-1 overflow-y-auto py-2">
        {err && <p className="p-4 text-sm text-red-600 dark:text-red-400">{err}</p>}
        {!err && busy && !at && <p className="p-4 text-sm text-muted-foreground">Loading…</p>}
        {at && !at.entries.length && <p className="p-4 text-sm text-muted-foreground">This folder is empty.</p>}
        {at?.entries.map((e) => {
          const Icon = e.dir ? (/^[A-Z]:\\?$/i.test(e.path) ? HardDrive : Folder) : File;
          const on = picked.has(e.path);
          return (
            <button
              key={e.path}
              className={cn("flex min-h-14 w-full items-center gap-3 rounded-xl px-3 py-2 text-left active:bg-muted", on && "bg-primary/10")}
              onClick={() => (e.dir ? setPath(e.path) : toggle(e.path))}
              onContextMenu={(ev) => (ev.preventDefault(), toggle(e.path))}
            >
              <Icon className={cn("size-6 shrink-0", e.dir ? "text-primary" : "text-muted-foreground")} />
              <span className="min-w-0 flex-1">
                <span className="block truncate text-[15px]">{e.name}</span>
                {!e.place && (
                  <span className="block text-xs text-muted-foreground">
                    {e.dir ? "Folder" : fmtBytes(e.size)}
                    {e.modified > 0 && ` · ${new Date(e.modified * 1000).toLocaleDateString()}`}
                  </span>
                )}
              </span>
              {on && <Check className="size-5 text-primary" />}
            </button>
          );
        })}
      </div>
      <footer className="flex items-center gap-2 border-t py-2">
        <p className="flex-1 text-xs text-muted-foreground">
          {picked.size ? `${picked.size} picked` : "Tap files to pick them. Hold a folder to pick it whole."}
        </p>
        {picked.size > 0 && (
          <Button variant="ghost" onClick={() => setPicked(new Set())}>
            Clear
          </Button>
        )}
        <Button disabled={!picked.size} onClick={download}>
          <Download /> Download
        </Button>
      </footer>
    </div>
  );
}
