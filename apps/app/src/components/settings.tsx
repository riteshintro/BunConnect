import { useEffect, useRef, useState, type ReactNode } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { open } from "@tauri-apps/plugin-dialog";
import { BatteryCharging, Bell, ChevronRight, FolderOpen, Monitor, Moon, Printer, RefreshCw, ShieldCheck, Sun, Wifi, X } from "lucide-react";
import { toast } from "sonner";
import { SectionLabel } from "@/components/device-view";
import { MicOutSelect } from "@/components/pc-streams";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { api, errMsg, type Info, type NotchCfg, type NotifMode } from "@/lib/api";
import { setTheme, useTheme, type Theme } from "@/lib/theme";
import { AUTO_UPDATE, autoUpdate, offerUpdate } from "@/lib/update";
import { cn, phoneFull } from "@/lib/utils";

type Props = {
  info: Info | null;
  mobile: boolean;
  onInfo: (i: Info) => void;
  modes: Record<string, NotifMode>;
  onModes: (m: Record<string, NotifMode>) => void;
  bg: boolean | null;
  onBg: (on: boolean) => void;
  onClose: () => void;
};

function Group({ title, children, className }: { title: string; children: ReactNode; className?: string }) {
  return (
    <section className={cn("flex flex-col gap-2", className)}>
      <SectionLabel>{title}</SectionLabel>
      <div className="divide-y rounded-2xl border bg-card">{children}</div>
    </section>
  );
}

function Row({ icon: Icon, title, sub, children }: { icon?: typeof Sun; title: string; sub?: ReactNode; children?: ReactNode }) {
  return (
    <div className="flex min-h-14 flex-wrap items-center gap-3 px-4 py-2.5">
      {Icon && <Icon className="size-5 shrink-0 text-muted-foreground" />}
      <div className="min-w-36 flex-1">
        <p className="text-sm font-medium">{title}</p>
        {sub && <div className="text-xs break-words text-muted-foreground">{sub}</div>}
      </div>
      {children}
    </div>
  );
}

/** A tappable row that opens something (an Android settings screen). */
function LinkRow({ icon: Icon, title, sub, onClick }: { icon: typeof Sun; title: string; sub: string; onClick: () => void }) {
  return (
    <button className="flex min-h-14 w-full items-center gap-3 px-4 py-2.5 text-left hover:bg-muted/40" onClick={onClick}>
      <Icon className="size-5 shrink-0 text-muted-foreground" />
      <span className="flex-1">
        <span className="block text-sm font-medium">{title}</span>
        <span className="block text-xs text-muted-foreground">{sub}</span>
      </span>
      <ChevronRight className="size-[18px] text-muted-foreground" />
    </button>
  );
}

const THEMES: { id: Theme; label: string; icon: typeof Sun }[] = [
  { id: "system", label: "System", icon: Monitor },
  { id: "light", label: "Light", icon: Sun },
  { id: "dark", label: "Dark", icon: Moon },
];

/** App settings: full screen on a phone, a dialog on the PC. */
export function Settings({ info, mobile, onInfo, modes, onModes, bg, onBg, onClose }: Props) {
  const { theme } = useTheme();
  const [name, setName] = useState(info?.name ?? "");
  const [ver, setVer] = useState("");
  useEffect(() => void getVersion().then(setVer, () => {}), []);
  const [store, setStore] = useState(false);
  useEffect(() => void api.fromStore().then(setStore, () => {}), []);
  const [autoUp, setAutoUp] = useState(autoUpdate);
  const [checking, setChecking] = useState(false);
  const checkNow = () => {
    setChecking(true);
    api
      .update("check")
      .then((u) => (u ? offerUpdate(u.version, mobile) : toast.success(`Bun Connect ${ver} is the latest version`)))
      .catch((e) => toast.error(`Couldn't check for updates: ${errMsg(e)}`))
      .finally(() => setChecking(false));
  };
  // PC: background behaviour. Phone: whether Android may limit the background link.
  const [keep, setKeep] = useState<boolean | null>(null);
  const [auto, setAuto] = useState<boolean | null>(null);
  const [explorer, setExplorer] = useState<boolean | null>(null);
  const [batteryFree, setBatteryFree] = useState<boolean | null>(null);
  const [notch, setNotch] = useState<NotchCfg | null>(null);
  const saveNotch = (c: Partial<NotchCfg>) => notch && api.notch({ ...notch, ...c }).then(setNotch, (e) => toast.error(errMsg(e)));
  // Dragging the position slider moves the notch live: one save at a time, always the newest spot,
  // so quick drags can't land out of order.
  const notchSave = useRef<{ busy: boolean; next?: NotchCfg }>({ busy: false });
  const moveNotch = (pos: number) => {
    if (!notch) return;
    const q = notchSave.current;
    q.next = { ...notch, pos };
    setNotch(q.next);
    if (q.busy) return;
    q.busy = true;
    void (async () => {
      for (let c = q.next; c; c = q.next) {
        q.next = undefined;
        await api.notch(c).catch((e) => toast.error(errMsg(e)));
      }
      q.busy = false;
    })();
  };
  useEffect(() => {
    if (mobile) {
      const load = () => api.android<{ battery_free: boolean }>({ op: "status" }).then((s) => setBatteryFree(s.battery_free), () => {});
      load();
      window.addEventListener("focus", load); // back from Android's battery screen
      return () => window.removeEventListener("focus", load);
    }
    api.keepRunning().then(setKeep, () => {});
    api.autostart().then(setAuto, () => {});
    api.explorerMenu().then(setExplorer, () => {});
    api.notch().then(setNotch, () => {});
  }, [mobile]);
  const pcSwitch = (call: (on: boolean) => Promise<boolean>, set: (v: boolean) => void) => (on: boolean) =>
    call(on).then(set, (e) => toast.error(errMsg(e)));
  const android = (v: object) => api.android(v).catch((e) => toast.error(errMsg(e)));

  async function saveName() {
    try {
      await api.setName(name);
      onInfo(await api.info());
      toast.success("Name saved. Paired devices see it the next time they connect.");
    } catch (e) {
      toast.error(errMsg(e));
    }
  }

  async function changeFolder() {
    const dir = await open({ directory: true });
    if (typeof dir !== "string") return;
    try {
      await api.setDownloadDir(dir);
      onInfo(await api.info());
    } catch (e) {
      toast.error(errMsg(e));
    }
  }

  async function unmute(pkg: string) {
    await api.setNotifMode(pkg, "show");
    onModes(await api.notifModes());
  }

  // PC: in the left column. Phone: last in the list.
  const about = (
        <Group title="About" className={cn(mobile && "order-last")}>
          <Row title="Bun Connect" sub={ver ? `Version ${ver}${store ? " · Microsoft Store" : ""}` : undefined}>
            {!store && <Button size="sm" variant="outline" disabled={checking} onClick={checkNow}>
              <RefreshCw className={cn("size-4", checking && "animate-spin")} />
              Check for updates
            </Button>}
          </Row>
          {!store && <label className="flex min-h-14 items-center gap-3 px-4 py-2.5">
            <span className="flex-1">
              <span className="block text-sm font-medium">Update automatically</span>
              <span className="block text-xs text-muted-foreground">
                {autoUp
                  ? mobile
                    ? "Checks GitHub for new versions and asks before installing."
                    : "Checks GitHub for new versions and installs them while the PC isn't in use."
                  : "Off: never checks. Use Check for updates."}
              </span>
            </span>
            <Switch
              checked={autoUp}
              onCheckedChange={(on) => (localStorage.setItem(AUTO_UPDATE, on ? "1" : "0"), setAutoUp(on))}
            />
          </label>}
          <Row title="Website and guide" sub="How to install, pair and use each feature">
            <span className="flex gap-2">
              <Button size="sm" variant="outline" onClick={() => api.openSite("install").catch((e) => toast.error(errMsg(e)))}>
                Guide
              </Button>
              <Button size="sm" variant="outline" onClick={() => api.openSite().catch((e) => toast.error(errMsg(e)))}>
                Website
              </Button>
            </span>
          </Row>
          <Row
            title="Device ID"
            sub={<span className="font-mono">{info?.id.slice(0, 16).match(/.{4}/g)?.join(" ")}</span>}
          />
          <p className="px-4 py-2.5 text-xs text-muted-foreground">
            Works on your Wi-Fi only. No account, no cloud, nothing leaves your network.{store ? " Updates come from the Microsoft Store." : " The only internet use is the update check."}
          </p>
        </Group>
  );

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className={cn("flex max-h-[85svh] flex-col gap-5 overflow-y-auto", mobile ? "sm:max-w-lg" : "sm:max-w-4xl", phoneFull)}>
        <DialogHeader>
          <DialogTitle>Settings</DialogTitle>
        </DialogHeader>

        {/* PC: two columns. Phone: one list (the wrappers step aside with `contents`). */}
        <div className={mobile ? "contents" : "grid grid-cols-2 items-start gap-6"}>
        <div className={mobile ? "contents" : "flex min-w-0 flex-col gap-5"}>

        <Group title="Appearance">
          <div className="p-2">
            <div role="radiogroup" aria-label="Theme" className="grid grid-cols-3 gap-1 rounded-xl bg-muted p-1">
              {THEMES.map((t) => (
                <button
                  key={t.id}
                  role="radio"
                  aria-checked={theme === t.id}
                  onClick={() => setTheme(t.id)}
                  className={cn(
                    "flex h-10 items-center justify-center gap-2 rounded-lg text-sm font-medium text-muted-foreground transition-colors",
                    theme === t.id && "bg-background text-foreground shadow-sm",
                  )}
                >
                  <t.icon className="size-4" />
                  {t.label}
                </button>
              ))}
            </div>
          </div>
        </Group>

        <Group title="This device">
          <form
            className="flex flex-col gap-2 px-4 py-3"
            onSubmit={(e) => {
              e.preventDefault();
              saveName();
            }}
          >
            <label htmlFor="device-name" className="text-sm font-medium">
              Name
            </label>
            <div className="flex gap-2">
              <Input id="device-name" value={name} maxLength={40} onChange={(e) => setName(e.target.value)} />
              <Button type="submit" disabled={!name.trim() || name.trim() === info?.name}>
                Save
              </Button>
            </div>
            <p className="text-xs text-muted-foreground">Shown on your other devices when they pair or connect.</p>
          </form>
        </Group>

        <Group title="Received files">
          <Row
            icon={FolderOpen}
            title="Saved to"
            sub={
              <span title={info?.download_dir}>
                {info?.download_dir}
                <span className="block">Each device gets its own folder inside.</span>
              </span>
            }
          >
            {!mobile && (
              <div className="flex gap-2">
                <Button size="sm" variant="outline" onClick={changeFolder}>
                  Change
                </Button>
                <Button size="sm" variant="outline" onClick={() => api.openDownloads().catch((e) => toast.error(errMsg(e)))}>
                  Open
                </Button>
              </div>
            )}
          </Row>
          {mobile && (
            <p className="px-4 py-2.5 text-xs text-muted-foreground">
              Android keeps received files in your Download folder, where every app can find them: one folder per device.
            </p>
          )}
        </Group>

        {about}
        </div>
        <div className={mobile ? "contents" : "flex min-w-0 flex-col gap-5"}>
        {mobile ? (
          <Group title="Phone">
            {bg !== null && (
              <label className="flex min-h-14 items-center gap-3 px-4 py-2.5">
                <Wifi className="size-5 shrink-0 text-muted-foreground" />
                <span className="flex-1">
                  <span className="block text-sm font-medium">Stay connected in background</span>
                  <span className="block text-xs text-muted-foreground">
                    {bg
                      ? "Your PC reaches this phone even with the app closed, and after a restart. Uses a little battery."
                      : "Off: connects only while the app is open. Saves battery."}
                  </span>
                </span>
                <Switch checked={bg} onCheckedChange={onBg} />
              </label>
            )}
            {bg && batteryFree !== null && (
              <LinkRow
                icon={BatteryCharging}
                title={batteryFree ? "Battery: no limits" : "Battery: limited by Android"}
                sub={batteryFree ? "The background link stays on." : "Android may stop the background link. Tap to allow it."}
                onClick={() => android({ op: "battery" })}
              />
            )}
            <LinkRow
              icon={Printer}
              title="Print from any app"
              sub="Turn on Bun Connect under Print services"
              onClick={() => android({ op: "print_settings" })}
            />
            <LinkRow
              icon={Bell}
              title="Notification access"
              sub="Lets your PC show this phone's notifications"
              onClick={() => android({ op: "notif_settings" })}
            />
            <LinkRow icon={ShieldCheck} title="App permissions" sub="Camera, microphone, photos" onClick={() => android({ op: "app_settings" })} />
          </Group>
        ) : (
          <>
          <Group title="On this PC">
            {keep !== null && (
              <label className="flex min-h-14 items-center gap-3 px-4 py-2.5">
                <span className="flex-1">
                  <span className="block text-sm font-medium">Keep running when closed</span>
                  <span className="block text-xs text-muted-foreground">
                    {keep ? "Stays in the tray so your devices can reach this PC." : "Off: closing the window quits Bun Connect."}
                  </span>
                </span>
                <Switch checked={keep} onCheckedChange={pcSwitch(api.keepRunning, setKeep)} />
              </label>
            )}
            {auto !== null && (
              <label className="flex min-h-14 items-center gap-3 px-4 py-2.5">
                <span className="flex-1">
                  <span className="block text-sm font-medium">Start with Windows</span>
                  <span className="block text-xs text-muted-foreground">Opens quietly in the tray when you sign in.</span>
                </span>
                <Switch checked={auto} onCheckedChange={pcSwitch(api.autostart, setAuto)} />
              </label>
            )}
            {explorer !== null && (
              <label className="flex min-h-14 items-center gap-3 px-4 py-2.5">
                <span className="flex-1">
                  <span className="block text-sm font-medium">Send from File Explorer</span>
                  <span className="block text-xs text-muted-foreground">
                    “Send with Bun Connect” when you right-click files (Windows 11: under Show more options).
                  </span>
                </span>
                <Switch checked={explorer} onCheckedChange={pcSwitch(api.explorerMenu, setExplorer)} />
              </label>
            )}
          </Group>
          {notch && (
            <Group title="Top notch">
              <label className="flex min-h-14 items-center gap-3 px-4 py-2.5">
                <span className="flex-1">
                  <span className="block text-sm font-medium">Show the notch</span>
                  <span className="block text-xs text-muted-foreground">
                    A small tab at the top of the screen with your phone's news and shortcuts. Drop files on it to send them.
                  </span>
                </span>
                <Switch checked={notch.on} onCheckedChange={(on) => saveNotch({ on })} />
              </label>
              {notch.on && (
                <>
                  <Row title="Visibility" sub={notch.always ? "The small pill stays on screen." : "Only a thin line shows until you point at it."}>
                    <div role="radiogroup" aria-label="Notch visibility" className="grid grid-cols-2 gap-1 rounded-xl bg-muted p-1">
                      {(
                        [
                          [false, "On hover"],
                          [true, "Always"],
                        ] as const
                      ).map(([always, label]) => (
                        <button
                          key={label}
                          role="radio"
                          aria-checked={notch.always === always}
                          onClick={() => saveNotch({ always })}
                          className={cn(
                            "h-8 rounded-lg px-3 text-sm font-medium text-muted-foreground transition-colors",
                            notch.always === always && "bg-background text-foreground shadow-sm",
                          )}
                        >
                          {label}
                        </button>
                      ))}
                    </div>
                  </Row>
                  <Row title="Position" sub="Slide it clear of other apps' notches.">
                    <div className="flex items-center gap-2 text-xs text-muted-foreground">
                      Left
                      <input
                        type="range"
                        min={0}
                        max={100}
                        step={5}
                        list="notch-centre"
                        value={Math.round(notch.pos * 100)}
                        onChange={(e) => moveNotch(Number(e.currentTarget.value) / 100)}
                        className="w-44 accent-primary"
                        aria-label="Notch position, left to right"
                      />
                      <datalist id="notch-centre">
                        <option value={50} />
                      </datalist>
                      Right
                    </div>
                  </Row>
                  <label className="flex min-h-14 items-center gap-3 px-4 py-2.5">
                    <span className="flex-1">
                      <span className="block text-sm font-medium">Pop out for news</span>
                      <span className="block text-xs text-muted-foreground">Notifications and transfers show for a few seconds, even when hidden.</span>
                    </span>
                    <Switch checked={notch.pop} onCheckedChange={(pop) => saveNotch({ pop })} />
                  </label>
                </>
              )}
            </Group>
          )}
          <Group title="Phone on this PC">
            <Row title="Phone mic plays on" sub='For calls, install VB-Cable and pick "CABLE Input".'>
              <MicOutSelect />
            </Row>
            <Row
              title="Quiet or hidden apps"
              sub={
                Object.keys(modes).length ? (
                  <span className="mt-1.5 flex flex-wrap gap-1.5">
                    {Object.entries(modes).map(([pkg, mode]) => (
                      <span key={pkg} className="flex items-center gap-1 rounded-full bg-muted py-0.5 pr-1 pl-2.5 text-foreground">
                        {pkg.split(".").pop()}: {mode === "silent" ? "no pop-ups" : "hidden"}
                        <button className="rounded-full p-0.5 hover:bg-background" onClick={() => unmute(pkg)} aria-label={`Show ${pkg} again`}>
                          <X className="size-3.5" />
                        </button>
                      </span>
                    ))}
                  </span>
                ) : (
                  "None. Quiet or hide an app from one of its notifications."
                )
              }
            />
          </Group>
          </>
        )}

        </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
