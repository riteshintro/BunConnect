import { useEffect, useRef, useState } from "react";
import { Check, Video } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { api, errMsg, type Peer } from "@/lib/api";
import { cn } from "@/lib/utils";

type Item = { uri: string; name: string; size: number; date: number; video: boolean };
type Page = { items: Item[]; albums?: { name: string; count: number }[] };
const PAGE = 60;

/** Browse a phone's photos and videos by album, and save the picked ones to this PC. */
export function PhotosDialog({ peer, onClose }: { peer: Peer; onClose: () => void }) {
  const [albums, setAlbums] = useState<{ name: string; count: number }[]>([]);
  const [album, setAlbum] = useState("");
  const [items, setItems] = useState<Item[]>([]);
  const [more, setMore] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [thumbs, setThumbs] = useState<Record<string, string>>({});
  const gen = useRef(0); // bumps on album change/close so old thumbnail loads stop

  async function load(offset: number) {
    const g = gen.current;
    setBusy(true);
    try {
      const p = await api.extRequest<Page>(peer.id, { op: "photos", album, offset, limit: PAGE });
      if (g !== gen.current) return;
      if (p.albums) setAlbums(p.albums);
      setItems((l) => (offset ? [...l, ...p.items] : p.items));
      setMore(p.items.length === PAGE);
      setErr("");
      thumbsFor(p.items, g);
    } catch (e) {
      if (g === gen.current) setErr(errMsg(e));
    } finally {
      if (g === gen.current) setBusy(false);
    }
  }

  // A few at a time so the phone stays responsive.
  async function thumbsFor(list: Item[], g: number) {
    const queue = [...list];
    const worker = async () => {
      for (let it = queue.shift(); it && g === gen.current; it = queue.shift()) {
        const uri = it.uri;
        const b64 = await api.extRequest<string>(peer.id, { op: "thumb", uri }).catch(() => "");
        if (b64 && g === gen.current) setThumbs((m) => ({ ...m, [uri]: b64 }));
      }
    };
    await Promise.all(Array.from({ length: 4 }, worker));
  }

  useEffect(() => {
    gen.current++;
    setItems([]);
    setPicked(new Set());
    load(0);
    return () => void gen.current++;
  }, [album, peer.id]); // eslint-disable-line react-hooks/exhaustive-deps

  async function save() {
    try {
      await api.fetchPhotos(peer.id, [...picked]);
      toast(`Saving ${picked.size} item${picked.size === 1 ? "" : "s"} from ${peer.name}…`);
      setPicked(new Set());
    } catch (e) {
      toast.error(errMsg(e));
    }
  }

  // One photo (not a video): straight onto this PC's clipboard.
  const one = picked.size === 1 ? items.find((it) => picked.has(it.uri) && !it.video) : undefined;
  async function copy() {
    if (!one) return;
    try {
      await api.clipSet(await api.extRequest(peer.id, { op: "photo_png", uri: one.uri }));
      toast.success("Photo copied. Paste it anywhere on this PC.");
    } catch (e) {
      toast.error(errMsg(e));
    }
  }

  const toggle = (uri: string) =>
    setPicked((s) => {
      const n = new Set(s);
      if (!n.delete(uri)) n.add(uri);
      return n;
    });

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="flex max-h-[90svh] flex-col sm:max-w-3xl">
        <DialogHeader>
          <DialogTitle>Photos on {peer.name}</DialogTitle>
          <DialogDescription>
            Pick photos and videos to save to this PC. Only some showing? On the phone, let Bun Connect see all photos (Settings,
            App permissions).
          </DialogDescription>
        </DialogHeader>
        <select
          value={album}
          onChange={(e) => setAlbum(e.target.value)}
          className="h-9 rounded-md border bg-transparent px-2 text-sm"
          aria-label="Album"
        >
          <option value="">All photos and videos</option>
          {albums.map((a) => (
            <option key={a.name} value={a.name}>
              {a.name} ({a.count})
            </option>
          ))}
        </select>
        <div className="min-h-40 flex-1 overflow-y-auto">
          {err ? (
            <div className="flex flex-col items-center gap-2 py-10 text-center text-sm text-muted-foreground">
              {err}
              <Button variant="outline" size="sm" onClick={() => load(0)}>
                Try again
              </Button>
            </div>
          ) : (
            <div className="grid grid-cols-4 gap-1.5 sm:grid-cols-6">
              {items.map((it) => (
                <button
                  key={it.uri}
                  title={it.name}
                  onClick={() => toggle(it.uri)}
                  className={cn(
                    "relative aspect-square overflow-hidden rounded-md bg-muted outline-offset-2",
                    picked.has(it.uri) && "outline-2 outline-primary",
                  )}
                >
                  {thumbs[it.uri] && (
                    <img src={`data:image/jpeg;base64,${thumbs[it.uri]}`} alt="" className="size-full object-cover" />
                  )}
                  {it.video && <Video className="absolute bottom-1 left-1 size-4 text-white drop-shadow" />}
                  {picked.has(it.uri) && (
                    <Check className="absolute top-1 right-1 size-5 rounded-full bg-primary p-0.5 text-primary-foreground" />
                  )}
                </button>
              ))}
            </div>
          )}
          {!err && !busy && !items.length && (
            <p className="py-10 text-center text-sm text-muted-foreground">No photos here.</p>
          )}
          {more && !err && (
            <Button variant="ghost" className="mt-2 w-full" disabled={busy} onClick={() => load(items.length)}>
              {busy ? "Loading…" : "Load more"}
            </Button>
          )}
        </div>
        <DialogFooter>
          {picked.size > 0 && (
            <Button variant="ghost" onClick={() => setPicked(new Set())}>
              Clear
            </Button>
          )}
          {one && (
            <Button variant="outline" onClick={copy}>
              Copy
            </Button>
          )}
          <Button disabled={!picked.size} onClick={save}>
            Save {picked.size || ""} to this PC
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
