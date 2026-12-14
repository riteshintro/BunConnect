import type { ReactNode } from "react";
import {
  ArrowUpFromLine,
  BatteryCharging,
  BatteryFull,
  BatteryLow,
  BatteryMedium,
  ChevronLeft,
  ChevronRight,
  FolderUp,
  HardDrive,
  MessageSquare,
  Monitor,
  MousePointer2,
  Smartphone,
  Volume2,
  Wifi,
  WifiHigh,
  WifiLow,
  WifiZero,
  type LucideIcon,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { fmtBytes, isPhone, type Peer, type Perm, type PhoneStatus } from "@/lib/api";
import { useBack } from "@/lib/back";
import { cn } from "@/lib/utils";

export type Tile = {
  label: string;
  sub: string;
  icon: LucideIcon;
  onClick: () => void;
  badge?: number;
  /** Running right now (PC sound playing, …). */
  active?: boolean;
  /** Still useful while the device is offline (its saved files and messages). */
  offline?: boolean;
};

const KIND: Record<string, string> = { windows: "Windows PC", macos: "Mac", linux: "Linux PC", android: "Android phone", ios: "iPhone" };

export function DeviceIcon({ p, className }: { p: Peer; className?: string }) {
  const Icon = isPhone(p) ? Smartphone : Monitor;
  return (
    <span className={cn("flex shrink-0 items-center justify-center rounded-xl bg-muted", p.online ? "text-foreground" : "text-muted-foreground", className)}>
      <Icon className="size-5" />
    </span>
  );
}

export function Status({ p, kind, battery }: { p: Peer; kind?: boolean; battery?: number }) {
  return (
    <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
      <span className={cn("size-2 shrink-0 rounded-full", p.online ? "bg-green-500" : "bg-muted-foreground/40")} />
      {p.online ? "Connected" : p.unpaired ? "Not paired there anymore. Pair again." : "Offline, reconnecting…"}
      {kind && p.online && ` · ${KIND[p.platform] ?? p.platform}`}
      {p.online && battery !== undefined && battery >= 0 && ` · ${battery}%`}
    </span>
  );
}

const WIFI = [WifiZero, WifiLow, WifiHigh, Wifi, Wifi];
const WIFI_WORD = ["very weak", "weak", "fair", "good", "strong"];

/** A phone's battery, free storage and Wi-Fi, under its name on the PC. */
export function PhoneStatusLine({ s }: { s?: PhoneStatus }) {
  if (!s || s.battery < 0) return null;
  const B = s.charging ? BatteryCharging : s.battery <= 15 ? BatteryLow : s.battery >= 80 ? BatteryFull : BatteryMedium;
  const W = WIFI[s.wifi] ?? Wifi;
  const low = s.battery <= 15 && !s.charging;
  return (
    <p className="mt-1.5 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted-foreground">
      <span className={cn("flex items-center gap-1", low && "font-medium text-red-600 dark:text-red-400")}>
        <B className="size-4" />
        {s.battery}%{s.charging ? (s.battery >= 100 ? ", full" : ", charging") : ""}
      </span>
      <span className="flex items-center gap-1">
        <HardDrive className="size-4" />
        {fmtBytes(s.storage_free)} free of {fmtBytes(s.storage_total)}
      </span>
      {s.wifi >= 0 && (
        <span className="flex items-center gap-1">
          <W className="size-4" />
          Wi-Fi {WIFI_WORD[s.wifi]}
        </span>
      )}
    </p>
  );
}

export function Badge({ n, className }: { n?: number; className?: string }) {
  if (!n) return null;
  return (
    <span className={cn("min-w-5 rounded-full bg-red-600 px-1.5 text-center text-[11px] leading-5 font-semibold text-white", className)}>
      {n > 99 ? "99+" : n}
    </span>
  );
}

export function SectionLabel({ children, action }: { children: ReactNode; action?: ReactNode }) {
  return (
    <div className="flex min-h-8 items-center justify-between">
      <h2 className="text-xs font-semibold tracking-wide text-muted-foreground uppercase">{children}</h2>
      {action}
    </div>
  );
}

/** Phone home: one small card per device. Tapping it opens the device; the chips are shortcuts. */
export function DeviceCard(props: {
  p: Peer;
  unread?: number;
  listening: boolean;
  onOpen: () => void;
  onFiles: () => void;
  onChat: () => void;
  onRemote: () => void;
  onStopListen: () => void;
}) {
  const { p, unread, listening } = props;
  const chip = "h-11 flex-1 rounded-xl bg-muted text-[13px] font-medium hover:bg-muted/70";
  return (
    <div data-peer={p.id} className="flex flex-col gap-2.5 rounded-2xl border bg-card p-1.5">
      <button onClick={props.onOpen} className="flex items-center gap-3 rounded-xl p-2.5 text-left hover:bg-muted/40" aria-label={`Open ${p.name}`}>
        <DeviceIcon p={p} className="size-11" />
        <span className="min-w-0 flex-1">
          <span className={cn("block truncate font-semibold", !p.online && "text-muted-foreground")}>{p.name}</span>
          <Status p={p} />
        </span>
        <ChevronRight className="size-5 text-muted-foreground" />
      </button>
      {/* Files and Chat open the saved history even while the device is offline. */}
      <div className="flex gap-2 px-1.5 pb-1.5">
          <Button variant="ghost" className={chip} onClick={props.onFiles}>
            <ArrowUpFromLine /> Files
          </Button>
          <Button variant="ghost" className={chip} onClick={props.onChat}>
            <MessageSquare /> Chat <Badge n={unread} />
          </Button>
          {!isPhone(p) && p.online && (
            <Button variant="ghost" className={chip} onClick={props.onRemote}>
              <MousePointer2 /> Remote
            </Button>
          )}
        </div>
      {listening && (
        <div className="mx-1.5 mb-1.5 flex items-center gap-2 rounded-xl bg-blue-500/15 py-1.5 pr-1.5 pl-3 text-[13px] text-blue-700 dark:text-blue-200">
          <Volume2 className="size-4" />
          <span className="flex-1">Playing PC sound here</span>
          <Button size="sm" variant="ghost" className="h-8 bg-blue-500/20 hover:bg-blue-500/30" onClick={props.onStopListen}>
            Stop
          </Button>
        </div>
      )}
    </div>
  );
}

function TileGrid({ tiles, mobile, online }: { tiles: Tile[]; mobile: boolean; online: boolean }) {
  return (
    <div className={cn("grid gap-2.5", mobile ? "grid-cols-3" : "grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-3")}>
      {tiles.map((t) => (
        <button
          key={t.label}
          onClick={t.onClick}
          disabled={!online && !t.offline}
          className={cn(
            "relative flex min-h-24 flex-col items-start gap-2 rounded-2xl border p-3 text-left transition-colors disabled:opacity-45",
            t.active ? "border-blue-500 bg-blue-500/10" : mobile ? "bg-card hover:bg-muted/50" : "bg-background hover:bg-muted/50",
          )}
        >
          <span className={cn("flex size-9 items-center justify-center rounded-[10px]", t.active ? "bg-blue-500/20 text-blue-700 dark:text-blue-200" : "bg-muted")}>
            <t.icon className="size-[18px]" />
          </span>
          <span>
            <span className="block text-sm font-semibold">{t.label}</span>
            <span className={cn("block text-[11px] leading-[15px] sm:text-xs", t.active ? "text-blue-700 dark:text-blue-200" : "text-muted-foreground")}>
              {t.sub}
            </span>
          </span>
          <Badge n={t.badge} className="absolute top-2.5 right-2.5" />
        </button>
      ))}
    </div>
  );
}

type ViewProps = {
  p: Peer;
  mobile: boolean;
  tiles: Tile[];
  tilesLabel: string;
  perms: { what: Perm; label: string }[];
  onSend: () => void;
  onSendFolder?: () => void;
  onAutoAccept: (on: boolean) => void;
  onPerm: (what: Perm, on: boolean) => void;
  onForget: () => void;
  /** Under the name: live details such as a phone's battery. */
  status?: ReactNode;
  /** More rows in the device's settings. */
  extraSettings?: ReactNode;
  children?: ReactNode;
};

/** Everything for one device: send, its features as tiles, its settings. */
export function DeviceView(props: ViewProps) {
  const { p, mobile, tiles, tilesLabel, perms, children, ...on } = props;
  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-center gap-3.5">
        <DeviceIcon p={p} className="size-14 rounded-2xl [&_svg]:size-6" />
        <div className="min-w-40 flex-1">
          <h2 className="truncate text-xl font-semibold sm:text-2xl">{p.name}</h2>
          <Status p={p} kind />
          {props.status}
        </div>
        {!mobile && (
          <div className="flex flex-wrap gap-2">
            <Button size="lg" disabled={!p.online} onClick={on.onSend}>
              <ArrowUpFromLine /> Send files
            </Button>
            {on.onSendFolder && (
              <Button size="lg" variant="outline" disabled={!p.online} onClick={on.onSendFolder}>
                <FolderUp /> Send folder
              </Button>
            )}
          </div>
        )}
      </div>


      {tiles.length > 0 && (
        <section className="flex flex-col gap-2">
          <SectionLabel>{tilesLabel}</SectionLabel>
          <TileGrid tiles={tiles} mobile={mobile} online={p.online} />
        </section>
      )}

      {children}

      <section className="flex flex-col gap-2">
        <SectionLabel>Settings</SectionLabel>
        <div className="divide-y rounded-2xl border bg-card">
          <label className="flex min-h-14 items-center gap-3 px-4 py-2">
            <span className="flex-1 text-sm font-medium">Accept files without asking</span>
            <Switch checked={p.auto_accept} onCheckedChange={on.onAutoAccept} />
          </label>
          {perms.map((w) => (
            <label key={w.what} className="flex min-h-14 items-center gap-3 px-4 py-2">
              <span className="flex-1 text-sm font-medium">{w.label}</span>
              <Switch checked={p.allow.includes(w.what)} onCheckedChange={(v) => on.onPerm(w.what, v)} />
            </label>
          ))}
          {props.extraSettings}
          <button className="flex min-h-13 w-full items-center px-4 text-left text-sm font-medium text-red-600 dark:text-red-400" onClick={on.onForget}>
            Remove device
          </button>
        </div>
      </section>
    </div>
  );
}

/** Phone: the device view as its own full screen, with Back. */
export function DeviceScreen({ onClose, covered, ...props }: ViewProps & { onClose: () => void; covered?: boolean }) {
  useBack(onClose);
  return (
    // The border keeps scrolled content out from under the phone's status bar (padding would scroll).
    <div
      data-peer={props.p.id}
      inert={covered}
      className="fixed inset-0 z-30 overflow-y-auto border-background bg-background"
      style={{ borderTopWidth: "env(safe-area-inset-top)" }}
    >
      <div className="mx-auto flex max-w-2xl flex-col gap-4 px-safe pt-3 pb-safe">
        <Button variant="ghost" className="-ml-3 h-11 self-start text-[15px] text-muted-foreground" onClick={onClose}>
          <ChevronLeft className="size-5" /> Devices
        </Button>
        <DeviceView {...props} />
      </div>
    </div>
  );
}
