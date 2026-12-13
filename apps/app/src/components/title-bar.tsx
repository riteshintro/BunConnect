import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Globe, Minus, Plus, Settings, Square, X } from "lucide-react";
import { Button } from "@/components/ui/button";

type Props = { name?: string; onShare: () => void; onPair: () => void; onSettings: () => void };

/** The PC window's own title bar (the system one is turned off): drag it to move, double-click to maximize. */
export function TitleBar({ name, onShare, onPair, onSettings }: Props) {
  const [max, setMax] = useState(false);
  useEffect(() => {
    const w = getCurrentWindow();
    const sync = () => void w.isMaximized().then(setMax, () => {});
    sync();
    const un = w.onResized(sync);
    return () => void un.then((f) => f());
  }, []);
  const win = (f: "minimize" | "toggleMaximize" | "close") => void getCurrentWindow()[f]();
  const ctl = "flex w-11 items-center justify-center text-muted-foreground transition-colors hover:bg-muted hover:text-foreground";

  return (
    <div data-tauri-drag-region className="sticky top-0 z-40 flex h-12 shrink-0 items-center gap-2 border-b bg-background/90 pl-4 backdrop-blur select-none">
      <img src="/logo.png" alt="" draggable={false} className="pointer-events-none h-6 w-auto dark:invert" />
      <span data-tauri-drag-region className="text-sm font-semibold whitespace-nowrap">
        Bun Connect
      </span>
      {name && (
        <span data-tauri-drag-region className="hidden truncate text-xs text-muted-foreground sm:inline">
          This PC · {name}
        </span>
      )}
      <div data-tauri-drag-region className="flex-1 self-stretch" />
      <Button size="icon-sm" variant="ghost" onClick={onShare} aria-label="Share with a browser" title="Share with a browser">
        <Globe />
      </Button>
      <Button size="sm" onClick={onPair} aria-label="Pair a device" title="Pair a device">
        <Plus /> <span className="hidden sm:inline">Pair a device</span>
      </Button>
      <Button size="icon-sm" variant="ghost" onClick={onSettings} aria-label="Settings" title="Settings">
        <Settings />
      </Button>
      <div className="ml-2 flex self-stretch border-l">
        <button className={ctl} onClick={() => win("minimize")} aria-label="Minimize" title="Minimize">
          <Minus className="size-4" />
        </button>
        <button className={ctl} onClick={() => win("toggleMaximize")} aria-label={max ? "Restore" : "Maximize"} title={max ? "Restore" : "Maximize"}>
          {max ? <Copy className="size-3.5 -scale-x-100" /> : <Square className="size-3.5" />}
        </button>
        <button className={`${ctl} hover:bg-red-600 hover:text-white`} onClick={() => win("close")} aria-label="Close" title="Close">
          <X className="size-4" />
        </button>
      </div>
    </div>
  );
}
