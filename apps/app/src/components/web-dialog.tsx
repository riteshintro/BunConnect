import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { api, errMsg } from "@/lib/api";

/**
 * Browser fallback for phones without the app: they scan the QR, then send files here and
 * download the ones picked. Runs only while this dialog is open.
 */
export function WebDialog({ open: isOpen, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const [share, setShare] = useState<{ urls: string[]; svg: string } | null>(null);
  const [files, setFiles] = useState<string[]>([]);
  const [err, setErr] = useState("");

  // Stop when closed; changing the shared files keeps the same link.
  useEffect(() => {
    if (!isOpen) return;
    return () => {
      api.webStop();
      setShare(null);
      setFiles([]);
    };
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    let live = true;
    api.webStart(files).then(
      (s) => live && (setShare(s), setErr("")),
      (e) => live && setErr(errMsg(e)),
    );
    return () => void (live = false);
  }, [isOpen, files]);

  async function pick() {
    const p = await open({ multiple: true });
    if (p?.length) {
      setFiles(p);
      toast(`Sharing ${p.length} file${p.length === 1 ? "" : "s"}. The page shows them after a refresh.`);
    }
  }

  return (
    <Dialog open={isOpen} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Share with a browser</DialogTitle>
          <DialogDescription>
            For phones without Bun Connect. On the same Wi-Fi, scan this with the camera and open the link.
          </DialogDescription>
        </DialogHeader>
        {err ? (
          <p className="text-sm text-destructive">{err}</p>
        ) : share ? (
          <div className="flex flex-col items-center gap-3">
            <div
              className="w-56 rounded-lg bg-white p-2 [&>svg]:h-auto [&>svg]:w-full"
              dangerouslySetInnerHTML={{ __html: share.svg }}
            />
            {share.urls.map((u) => (
              <code key={u} className="max-w-full rounded bg-muted px-2 py-1 text-xs break-all select-all">
                {u}
              </code>
            ))}
            <p className="text-center text-xs text-muted-foreground">
              Files they send are saved to your Bun Connect folder. The link stops working when you close this.
            </p>
          </div>
        ) : (
          <p className="text-sm text-muted-foreground">Starting…</p>
        )}
        <Button variant="outline" onClick={pick}>
          {files.length ? `Sharing ${files.length} file${files.length === 1 ? "" : "s"} · change` : "Share files with them too"}
        </Button>
      </DialogContent>
    </Dialog>
  );
}
