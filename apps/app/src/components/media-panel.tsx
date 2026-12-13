import { useCallback, useEffect, useState } from "react";
import { Music, Pause, Play, SkipBack, SkipForward, Volume1, Volume2, VolumeX } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { api, errMsg, type Media } from "@/lib/api";

/** What's playing on another device, with controls. Polls while shown. */
export function MediaPanel({ peer }: { peer: string }) {
  const [m, setM] = useState<Media | undefined>();
  const [err, setErr] = useState("");

  const refresh = useCallback(
    () =>
      api.extRequest<Media>(peer, { op: "media_get" }).then(
        (v) => (setM(v), setErr("")),
        (e) => setErr(errMsg(e)),
      ),
    [peer],
  );

  useEffect(() => {
    refresh();
    const t = setInterval(refresh, 2000);
    return () => clearInterval(t);
  }, [refresh]);

  const act = (action: string) =>
    api
      .extRequest(peer, { op: "media", action })
      .then(() => setTimeout(refresh, 400))
      .catch((e) => toast.error(errMsg(e)));

  return (
    <div className="flex flex-col items-center gap-4 text-center">
      <div className="flex size-16 items-center justify-center rounded-2xl bg-muted">
        <Music className="size-8 text-muted-foreground" />
      </div>
      <div className="min-h-12 w-full">
        {m ? (
          <>
            <p className="truncate font-medium">{m.title || "Unknown title"}</p>
            <p className="truncate text-sm text-muted-foreground">
              {[m.artist, m.app].filter(Boolean).join(" · ")}
            </p>
          </>
        ) : (
          <p className="text-sm text-muted-foreground">{err || (m === null ? "Nothing playing" : "Loading…")}</p>
        )}
      </div>
      <div className="flex items-center gap-3">
        <Button size="icon-lg" variant="outline" onClick={() => act("prev")} aria-label="Previous">
          <SkipBack />
        </Button>
        <Button size="icon-lg" className="size-14 rounded-full" onClick={() => act("toggle")} aria-label="Play or pause">
          {m?.playing ? <Pause /> : <Play />}
        </Button>
        <Button size="icon-lg" variant="outline" onClick={() => act("next")} aria-label="Next">
          <SkipForward />
        </Button>
      </div>
      <div className="flex items-center gap-2">
        <Button variant="ghost" onClick={() => act("vol_down")} aria-label="Volume down">
          <Volume1 />
        </Button>
        <Button variant="ghost" onClick={() => act("mute")} aria-label="Mute">
          <VolumeX />
        </Button>
        <Button variant="ghost" onClick={() => act("vol_up")} aria-label="Volume up">
          <Volume2 />
        </Button>
      </div>
    </div>
  );
}
