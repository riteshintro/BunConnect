import { useState } from "react";
import { BellOff, EyeOff, Send, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { api, errMsg, type Notif, type NotifMode } from "@/lib/api";
import { clock, dayLabel } from "@/lib/history";

const KEY = "bunc.notifs";
const KEEP = 300;

/** Mirrored notifications, kept across restarts. */
export function loadNotifs(): Notif[] {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "[]");
  } catch {
    return [];
  }
}

export function saveNotifs(list: Notif[]) {
  const kept = list.slice(0, KEEP);
  localStorage.setItem(KEY, JSON.stringify(kept));
  return kept;
}

type Props = {
  list: Notif[];
  modes: Record<string, NotifMode>;
  onModes: (m: Record<string, NotifMode>) => void;
  /** Remove one (its key), all of an app ("pkg:<package>"), or everything (undefined). */
  onClear: (key?: string) => void;
};

/** Phone notifications on this PC, by day: reply, copied codes, and per app Silent or Hide. */
export function Notifs({ list, modes, onModes, onClear }: Props) {
  if (!list.length && !Object.keys(modes).length) return null;
  const appName = (pkg: string) => list.find((n) => n.pkg === pkg)?.app ?? pkg.split(".").pop() ?? pkg;
  const setMode = async (pkg: string, mode: NotifMode | "show") => {
    try {
      await api.setNotifMode(pkg, mode);
      onModes(await api.notifModes());
      if (mode === "hide") onClear(`pkg:${pkg}`);
    } catch (e) {
      toast.error(errMsg(e));
    }
  };
  const days: { day: string; items: Notif[] }[] = [];
  for (const n of list) {
    const day = dayLabel(n.when);
    if (days.at(-1)?.day === day) days.at(-1)!.items.push(n);
    else days.push({ day, items: [n] });
  }

  return (
    <Card>
      <CardHeader className="flex flex-row items-center justify-between">
        <CardTitle>Phone notifications</CardTitle>
        {list.length > 0 && (
          <Button size="sm" variant="ghost" onClick={() => onClear()}>
            Clear
          </Button>
        )}
      </CardHeader>
      <CardContent className="flex flex-col gap-2">
        {days.map((d) => (
          <div key={d.day} className="flex flex-col gap-2">
            <p className="px-1 text-xs font-medium text-muted-foreground">{d.day}</p>
            {d.items.map((n) => (
              <Item
                key={n.key + n.when}
                n={n}
                silent={modes[n.pkg] === "silent"}
                onSilent={() => setMode(n.pkg, modes[n.pkg] === "silent" ? "show" : "silent")}
                onHide={() => setMode(n.pkg, "hide")}
                onDone={() => onClear(n.key)}
              />
            ))}
          </div>
        ))}
        {Object.keys(modes).length > 0 && (
          <div className="flex flex-wrap items-center gap-1.5 pt-1 text-xs text-muted-foreground">
            {Object.entries(modes).map(([pkg, mode]) => (
              <span key={pkg} className="flex items-center gap-1 rounded-full bg-muted py-0.5 pr-1 pl-2.5 text-foreground">
                {appName(pkg)}: {mode === "silent" ? "no pop-ups" : "hidden"}
                <button className="rounded-full p-0.5 hover:bg-background" onClick={() => setMode(pkg, "show")} aria-label={`Show ${appName(pkg)} again`}>
                  <X className="size-3.5" />
                </button>
              </span>
            ))}
          </div>
        )}
      </CardContent>
    </Card>
  );
}

type ItemProps = { n: Notif; silent: boolean; onSilent: () => void; onHide: () => void; onDone: () => void };

function Item({ n, silent, onSilent, onHide, onDone }: ItemProps) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  async function reply() {
    setBusy(true);
    try {
      await api.extRequest(n.peer, { op: "notif_reply", key: n.key, text });
      toast.success("Reply sent");
      onDone();
    } catch (e) {
      toast.error(errMsg(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="flex flex-col gap-2 rounded-lg border p-3">
      <div className="flex items-start gap-1">
        <div className="min-w-0 flex-1">
          <p className="text-xs text-muted-foreground">
            {n.app} · {clock(n.when)}
          </p>
          {n.title && <p className="truncate font-medium">{n.title}</p>}
          <p className="text-sm break-words whitespace-pre-line">{n.text}</p>
          {n.code && (
            <p className="mt-1 text-xs">
              Code <span className="rounded bg-primary/10 px-1.5 py-0.5 font-mono font-semibold">{n.code}</span> copied (cleared from the
              clipboard after 2 minutes)
            </p>
          )}
        </div>
        <Button
          size="icon-sm"
          variant={silent ? "secondary" : "ghost"}
          onClick={onSilent}
          aria-label={silent ? `Show pop-ups from ${n.app}` : `No pop-ups from ${n.app}`}
          title={silent ? `Show pop-ups from ${n.app}` : `No pop-ups from ${n.app}`}
        >
          <BellOff />
        </Button>
        <Button size="icon-sm" variant="ghost" onClick={onHide} aria-label={`Hide ${n.app}`} title={`Hide ${n.app}`}>
          <EyeOff />
        </Button>
        <Button size="icon-sm" variant="ghost" onClick={onDone} aria-label="Dismiss">
          <X />
        </Button>
      </div>
      {n.reply && (
        <form
          className="flex gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            if (text.trim()) reply();
          }}
        >
          <Input value={text} onChange={(e) => setText(e.target.value)} placeholder="Reply" className="h-8" />
          <Button size="icon-sm" type="submit" disabled={busy || !text.trim()} aria-label="Send reply">
            <Send />
          </Button>
        </form>
      )}
    </div>
  );
}
