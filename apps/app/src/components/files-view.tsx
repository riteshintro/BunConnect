import { useMemo, useRef, useState } from "react";
import { ArrowDownToLine, ArrowUpFromLine, Camera, ChevronLeft, FolderOpen, FolderUp, Inbox, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { SectionLabel } from "@/components/device-view";
import { TransferRow } from "@/components/transfer-row";
import { Button } from "@/components/ui/button";
import { api, errMsg, fmtBytes, type Info, type Peer, type Transfer } from "@/lib/api";
import { useBack } from "@/lib/back";
import { dayLabel, clock, type HistoryItem } from "@/lib/history";
import { cn } from "@/lib/utils";

type Props = {
  mobile: boolean;
  info: Info | null;
  /** The device these files are with. */
  target: Peer;
  transfers: Transfer[];
  history: HistoryItem[];
  onSendFiles: (p: Peer) => void;
  onSendFolder: (p: Peer) => void;
  onAnswer: (t: Transfer, accept: boolean) => void;
  onClearHistory: () => void;
  /** Delete one entry (asks first; a received file can go to the Recycle Bin too). */
  onDeleteHistory: (h: HistoryItem) => void;
};

const FILTERS = [
  { id: "all", label: "All" },
  { id: "in", label: "Received" },
  { id: "out", label: "Sent" },
] as const;

const STATE: Record<string, string> = { failed: "Failed", declined: "Declined", cancelled: "Cancelled" };

/** Phone: a photo from the camera app, sent as "Photo 2026-12-13 17.40.05.jpg". */
async function sendPhoto(p: Peer, f: File) {
  try {
    const b64 = await new Promise<string>((ok, bad) => {
      const r = new FileReader();
      r.onload = () => ok(String(r.result).split(",")[1]);
      r.onerror = () => bad(r.error);
      r.readAsDataURL(f);
    });
    const d = new Date();
    const n = (v: number) => String(v).padStart(2, "0");
    const name = `Photo ${d.getFullYear()}-${n(d.getMonth() + 1)}-${n(d.getDate())} ${n(d.getHours())}.${n(d.getMinutes())}.${n(d.getSeconds())}.jpg`;
    await api.send(p.id, [await api.saveTemp(name, b64)]);
  } catch (e) {
    toast.error(errMsg(e));
  }
}

/** File sharing with one device: send, answer incoming files, follow progress, look back at history. */
export function FilesView(props: Props) {
  const { mobile, info, target } = props;
  const transfers = props.transfers.filter((t) => t.peer === target.id);
  const history = props.history.filter((h) => h.peer === target.id);
  const [filter, setFilter] = useState<(typeof FILTERS)[number]["id"]>("all");
  const cam = useRef<HTMLInputElement>(null);
  const waiting = transfers.filter((t) => t.incoming && t.state === "offered");
  const moving = transfers.filter((t) => !(t.incoming && t.state === "offered"));
  const shown = history.filter((h) => filter === "all" || (filter === "in") === h.incoming);
  const groups = useMemo(() => {
    const g: { day: string; items: HistoryItem[] }[] = [];
    for (const h of shown) {
      const day = dayLabel(h.at);
      if (g.at(-1)?.day === day) g.at(-1)!.items.push(h);
      else g.push({ day, items: [h] });
    }
    return g;
  }, [shown]);

  return (
    <div className="flex flex-col gap-6">
      <h2 className="text-xl font-semibold">Files with {target.name}</h2>

      <section className="flex flex-col gap-3 rounded-2xl border bg-card p-4">
        <div className="flex flex-wrap gap-2">
          <Button size="lg" className="h-12 flex-1 rounded-xl" disabled={!target.online} onClick={() => props.onSendFiles(target)}>
            <ArrowUpFromLine /> Send files
          </Button>
          {!mobile && (
            <Button size="lg" variant="outline" className="h-12 flex-1 rounded-xl" disabled={!target.online} onClick={() => props.onSendFolder(target)}>
              <FolderUp /> Send folder
            </Button>
          )}
          {mobile && (
            <Button size="lg" variant="outline" className="h-12 flex-1 rounded-xl" disabled={!target.online} onClick={() => cam.current?.click()}>
              <Camera /> Camera
            </Button>
          )}
          <input
            ref={cam}
            type="file"
            accept="image/*"
            capture="environment"
            hidden
            onChange={(e) => {
              const f = e.target.files?.[0];
              e.target.value = "";
              if (f) void sendPhoto(target, f);
            }}
          />
        </div>
        <p className="text-xs text-muted-foreground">
          {!target.online ? `${target.name} is offline.` : mobile ? "Pick files, or take a photo and send it." : "Or drop files and folders on this window."}
        </p>
      </section>

      {waiting.length > 0 && (
        <section className="flex flex-col gap-2">
          <SectionLabel>Waiting for you</SectionLabel>
          {waiting.map((t) => (
            <div key={t.job} className="flex flex-wrap items-center gap-3 rounded-2xl border border-primary/40 bg-card p-3.5">
              <Inbox className="size-5 shrink-0 text-muted-foreground" />
              <div className="min-w-40 flex-1">
                <p className="truncate text-sm font-medium">{t.label}</p>
                <p className="text-xs text-muted-foreground">
                  From {t.peer_name} · {t.count} file{t.count === 1 ? "" : "s"} · {fmtBytes(t.total)}
                </p>
              </div>
              <div className="ml-auto flex gap-2">
                <Button variant="outline" onClick={() => props.onAnswer(t, false)}>
                  Decline
                </Button>
                <Button onClick={() => props.onAnswer(t, true)}>Accept</Button>
              </div>
            </div>
          ))}
        </section>
      )}

      {moving.length > 0 && (
        <section className="flex flex-col gap-2">
          <SectionLabel>In progress</SectionLabel>
          {moving.map((t) => (
            <TransferRow key={t.job} t={t} onCancel={() => api.cancel(t.peer, t.job).catch(() => {})} />
          ))}
        </section>
      )}

      <section className="flex flex-col gap-2">
        <SectionLabel
          action={
            history.length > 0 && (
              <Button size="sm" variant="ghost" onClick={props.onClearHistory}>
                <Trash2 /> Clear history
              </Button>
            )
          }
        >
          History
        </SectionLabel>
        {history.length > 0 && (
          <div className="grid w-full max-w-sm grid-cols-3 gap-1 rounded-xl bg-muted p-1 text-sm" role="tablist" aria-label="Show">
            {FILTERS.map((f) => (
              <button
                key={f.id}
                role="tab"
                aria-selected={filter === f.id}
                onClick={() => setFilter(f.id)}
                className={cn("h-9 rounded-lg font-medium text-muted-foreground", filter === f.id && "bg-background text-foreground shadow-sm")}
              >
                {f.label}
              </button>
            ))}
          </div>
        )}
        {shown.length === 0 ? (
          <p className="rounded-2xl border border-dashed px-4 py-8 text-center text-sm text-muted-foreground">
            {history.length ? "Nothing here yet." : "Files you send and receive show up here."}
          </p>
        ) : (
          groups.map((g) => (
            <div key={g.day} className="flex flex-col gap-1.5">
              <p className="mt-1 px-1 text-xs font-medium text-muted-foreground">{g.day}</p>
              <div className="divide-y rounded-2xl border bg-card">
                {g.items.map((h) => {
                  const Icon = h.incoming ? ArrowDownToLine : ArrowUpFromLine;
                  const bad = STATE[h.state];
                  // Tap: the file itself (older history: the device's folder on the PC).
                  const open = h.state !== "done" ? null : h.path ? () => api.showFile(h.path!) : !mobile && h.incoming ? () => api.openDownloads(h.peer_name) : null;
                  return (
                    <div key={`${h.job}-${h.at}`} className="group flex items-center first:rounded-t-2xl last:rounded-b-2xl hover:bg-muted/40">
                    <button
                      type="button"
                      disabled={!open}
                      title={open ? (mobile ? "Open" : "Show in folder") : undefined}
                      onClick={() => open?.().catch((e) => toast.error(errMsg(e)))}
                      className="flex min-w-0 flex-1 items-center gap-3 py-3 pl-3.5 text-left"
                    >
                      <span className={cn("flex size-9 shrink-0 items-center justify-center rounded-xl bg-muted", bad && "text-muted-foreground")}>
                        <Icon className="size-4" />
                      </span>
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-sm font-medium" title={h.label}>
                          {h.label}
                        </p>
                        {/* The state first: on a phone the end of this line is cut off. */}
                        <p className="truncate text-xs text-muted-foreground">
                          {bad && <span className="text-red-600 dark:text-red-400">{h.error && h.state === "failed" ? `${bad}: ${h.error}` : bad} · </span>}
                          {h.incoming ? "From" : "To"} {h.peer_name} · {h.count} file{h.count === 1 ? "" : "s"} · {fmtBytes(h.total)}
                        </p>
                      </div>
                      <span className="shrink-0 text-xs text-muted-foreground">{clock(h.at)}</span>
                    </button>
                    <Button
                      size="icon-sm"
                      variant="ghost"
                      className="reveal mx-1.5 shrink-0"
                      onClick={() => props.onDeleteHistory(h)}
                      aria-label={`Delete ${h.label} from the history`}
                      title="Delete"
                    >
                      <Trash2 />
                    </Button>
                    </div>
                  );
                })}
              </div>
            </div>
          ))
        )}
      </section>

      <footer className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
        <span className="min-w-0 flex-1 truncate" title={info?.download_dir}>
          Files from {target.name} are saved in {info?.download_dir} › {target.name}
        </span>
        {!mobile && (
          <Button size="sm" variant="outline" onClick={() => api.openDownloads(target.name).catch(() => {})}>
            <FolderOpen /> Open folder
          </Button>
        )}
      </footer>
    </div>
  );
}

/** Phone: a device's Files as its own full screen; Back returns to where it was opened. */
export function PhoneFiles(props: Props & { onBack: () => void }) {
  useBack(props.onBack);
  return (
    <div className="fixed inset-0 z-40 overflow-y-auto bg-background">
      <div className="mx-auto flex max-w-2xl flex-col gap-2 px-safe pt-safe pb-safe">
        <Button variant="ghost" className="-ml-3 h-11 self-start text-[15px] text-muted-foreground" onClick={props.onBack}>
          <ChevronLeft className="size-5" /> {props.target.name}
        </Button>
        <FilesView {...props} />
      </div>
    </div>
  );
}
