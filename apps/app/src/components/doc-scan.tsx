import { useRef, useState } from "react";
import { Camera, ChevronLeft, FileText, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { api, errMsg, type Peer } from "@/lib/api";
import { useBack } from "@/lib/back";
import { jpegPdf } from "@/lib/pdf";

type Page = { url: string; w: number; h: number };
const MAX = 2000; // px, longest side: sharp to read, small to send

// Local time, as 2026-12-13 14-36 (Swedish dates are ISO-shaped).
const stamp = () => new Date().toLocaleString("sv-SE").slice(0, 16).replace(":", "-");

/** Phone: photograph pages, send them to a PC as one PDF. */
export function DocScan({ peer, onClose }: { peer: Peer; onClose: () => void }) {
  useBack(onClose);
  const [pages, setPages] = useState<Page[]>([]);
  const [paper, setPaper] = useState(true); // black on white, like a scanner
  const [name, setName] = useState(() => `Scan ${stamp()}`);
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  async function add(file: File) {
    try {
      const bmp = await createImageBitmap(file);
      const scale = Math.min(1, MAX / Math.max(bmp.width, bmp.height));
      const c = document.createElement("canvas");
      c.width = Math.round(bmp.width * scale);
      c.height = Math.round(bmp.height * scale);
      const g = c.getContext("2d")!;
      if (paper) g.filter = "grayscale(1) contrast(1.4) brightness(1.08)";
      g.drawImage(bmp, 0, 0, c.width, c.height);
      setPages((p) => [...p, { url: c.toDataURL("image/jpeg", 0.85), w: c.width, h: c.height }]);
    } catch (e) {
      toast.error(errMsg(e));
    }
  }

  async function send() {
    setBusy(true);
    try {
      const jpegs = pages.map((p) => ({ jpeg: Uint8Array.from(atob(p.url.split(",")[1]), (ch) => ch.charCodeAt(0)), w: p.w, h: p.h }));
      const pdf = jpegPdf(jpegs);
      let b64 = "";
      for (let i = 0; i < pdf.length; i += 0x8000) b64 += String.fromCharCode(...pdf.subarray(i, i + 0x8000));
      const path = await api.saveTemp(`${(name.trim() || "Scan").replace(/[\\/:*?"<>|]/g, "-")}.pdf`, btoa(b64));
      await api.send(peer.id, [path]);
      toast.success(`Sending ${pages.length} page${pages.length === 1 ? "" : "s"} to ${peer.name}`);
      onClose();
    } catch (e) {
      toast.error(errMsg(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="fixed inset-0 z-40 flex flex-col bg-background px-safe pt-safe pb-safe">
      <header className="flex items-center gap-1 border-b py-2">
        <Button variant="ghost" size="icon" className="size-11" onClick={onClose} aria-label="Back">
          <ChevronLeft className="size-5" />
        </Button>
        <h2 className="flex-1 truncate text-[17px] font-semibold">Scan to {peer.name}</h2>
      </header>
      <div className="flex flex-1 flex-col gap-4 overflow-y-auto py-4">
        <Input value={name} onChange={(e) => setName(e.target.value)} aria-label="File name" />
        <label className="flex items-center gap-3 text-sm">
          <span className="flex-1">
            <span className="block font-medium">Paper look</span>
            <span className="block text-xs text-muted-foreground">Black text on white, for documents. Off for photos.</span>
          </span>
          <Switch checked={paper} onCheckedChange={setPaper} />
        </label>
        {pages.length === 0 && (
          <p className="m-auto max-w-64 text-center text-sm text-muted-foreground">
            Lay the page flat in good light and take a photo. Add as many pages as you need.
          </p>
        )}
        <div className="grid grid-cols-3 gap-2">
          {pages.map((p, i) => (
            <div key={i} className="relative">
              <img src={p.url} alt={`Page ${i + 1}`} className="aspect-[3/4] w-full rounded-lg border object-cover" />
              <span className="absolute bottom-1 left-1 rounded bg-background/80 px-1.5 text-xs">{i + 1}</span>
              <button
                className="absolute top-1 right-1 rounded-full bg-background/80 p-1"
                onClick={() => setPages((l) => l.filter((_, j) => j !== i))}
                aria-label={`Remove page ${i + 1}`}
              >
                <X className="size-4" />
              </button>
            </div>
          ))}
        </div>
      </div>
      <input
        ref={input}
        type="file"
        accept="image/*"
        capture="environment"
        hidden
        onChange={(e) => {
          const f = e.currentTarget.files?.[0];
          if (f) add(f);
          e.currentTarget.value = "";
        }}
      />
      <footer className="flex gap-2 border-t py-3">
        <Button variant="outline" className="h-12 flex-1" onClick={() => input.current?.click()}>
          <Camera /> {pages.length ? "Add page" : "Take a photo"}
        </Button>
        <Button className="h-12 flex-1" disabled={!pages.length || busy || !peer.online} onClick={send}>
          <FileText /> Send PDF
        </Button>
      </footer>
    </div>
  );
}
