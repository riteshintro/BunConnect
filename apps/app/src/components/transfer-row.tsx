import { ArrowDownToLine, ArrowUpFromLine, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { finished, fmtBytes, type Transfer } from "@/lib/api";
import { cn } from "@/lib/utils";

function status(t: Transfer) {
  const files = `${t.count} file${t.count === 1 ? "" : "s"} · ${fmtBytes(t.total)}`;
  switch (t.state) {
    case "offered":
      return "Waiting for you to accept";
    case "waiting":
      return `Waiting for ${t.peer_name} to accept · ${files}`;
    case "active":
      return `${fmtBytes(t.done)} of ${fmtBytes(t.total)}${t.speed ? ` · ${fmtBytes(t.speed)}/s` : ""}`;
    case "done":
      return t.incoming ? `Saved · ${files}` : `Sent · ${files}`;
    case "declined":
      return "Declined";
    default:
      return t.error ?? t.state;
  }
}

export function TransferRow({ t, onCancel }: { t: Transfer; onCancel: () => void }) {
  const pct = t.total ? Math.min(100, (t.done / t.total) * 100) : 100;
  const Icon = t.incoming ? ArrowDownToLine : ArrowUpFromLine;
  return (
    <div className="flex flex-col gap-2 rounded-2xl border bg-card p-3.5">
      <div className="flex items-center gap-2 text-sm">
        <Icon className="size-4 shrink-0 text-muted-foreground" />
        <span className="min-w-0 flex-1 truncate font-medium" title={t.label}>
          {t.label}
        </span>
        <span className="shrink-0 text-xs text-muted-foreground">
          {t.incoming ? "from" : "to"} {t.peer_name}
        </span>
        {!finished(t.state) && (
          <Button size="icon-sm" variant="ghost" onClick={onCancel} aria-label={`Cancel ${t.label}`}>
            <X />
          </Button>
        )}
      </div>
      {(t.state === "active" || t.state === "waiting") && <Progress value={pct} aria-label="Progress" />}
      <p
        className={cn(
          "text-xs text-muted-foreground",
          (t.state === "failed" || t.state === "cancelled") && "text-destructive",
          t.state === "done" && "text-green-600 dark:text-green-400",
        )}
      >
        {status(t)}
      </p>
    </div>
  );
}
