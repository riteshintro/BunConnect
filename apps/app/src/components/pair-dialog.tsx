import { useEffect, useRef, useState } from "react";
import { Loader2, Monitor, ScanLine, Smartphone } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { NoWifi } from "@/components/no-wifi";
import { api, errMsg, isPhone, type Nearby, type Peer } from "@/lib/api";
import { scanCode } from "@/lib/scan";
import { cn } from "@/lib/utils";

const APK_URL = "https://github.com/riteshintro/BunConnect/releases/latest/download/Bun-Connect-Android.apk";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; mobile: boolean; peers: Peer[] };

export function PairDialog({ open, onOpenChange, mobile, peers }: Props) {
  const [mode, setMode] = useState<"near" | "show" | "enter" | "net">("near");
  const [near, setNear] = useState<Nearby[] | null>(null);
  const [asking, setAsking] = useState<{ n: Nearby; code: string } | null>(null);
  const [code, setCode] = useState<{ uri: string; svg: string; code: string } | null>(null);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [apkQr, setApkQr] = useState("");
  const known = useRef(new Set<string>());

  // Fresh one-time code on open; renewed before the 3-minute expiry.
  useEffect(() => {
    if (!open) return;
    known.current = new Set(peers.map((p) => p.id));
    setMode("near");
    setNear(null);
    setAsking(null);
    setErr(null);
    setInput("");
    const load = () => api.pairCode().then(setCode, (e) => setErr(errMsg(e)));
    load();
    const t = setInterval(load, 150_000);
    return () => clearInterval(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  // PC: QR for the Android app's download, for phones that don't have it yet.
  useEffect(() => {
    if (open && !mobile && !apkQr) api.qr(APK_URL).then(setApkQr, () => {});
  }, [open, mobile, apkQr]);

  // Phone: stop being visible over Wi-Fi Direct once closed, unless a device connected over it.
  useEffect(() => {
    if (!open && mobile) void api.android({ op: "direct_idle" }).catch(() => {});
  }, [open, mobile]);

  // Look for devices every few seconds while the Nearby tab is open.
  useEffect(() => {
    if (!open || mode !== "near") return;
    let dead = false;
    const look = () => api.nearby().then((l) => !dead && setNear(l), (e) => !dead && setErr(errMsg(e)));
    look();
    const t = setInterval(look, 3000);
    return () => {
      dead = true;
      clearInterval(t);
    };
  }, [open, mode]);

  async function pairNear(n: Nearby) {
    setErr(null);
    try {
      setAsking({ n, code: await api.confirmCode(n.id) });
      const p = await api.pairNearby(n);
      toast.success(`Paired with ${p.name}`, { id: `paired-${p.id}` });
      onOpenChange(false);
    } catch (e) {
      setErr(errMsg(e));
    } finally {
      setAsking(null);
    }
  }

  // The other device scanned our code: close.
  useEffect(() => {
    if (!open) return;
    const fresh = peers.find((p) => !known.current.has(p.id));
    if (fresh) {
      toast.success(`Paired with ${fresh.name}`, { id: `paired-${fresh.id}` });
      onOpenChange(false);
    }
  }, [peers, open, onOpenChange]);

  /** A scanned QR (bunc://...) or the 6 digits typed from the other device's screen. */
  async function pair(text: string) {
    setBusy(true);
    setErr(null);
    try {
      const t = text.trim();
      const p = t.startsWith("bunc://") ? await api.pairWith(t) : await api.pairWithCode(t);
      toast.success(`Paired with ${p.name}`, { id: `paired-${p.id}` });
      onOpenChange(false);
    } catch (e) {
      setErr(errMsg(e));
    } finally {
      setBusy(false);
    }
  }

  async function scanQr() {
    setErr(null);
    try {
      const code = await scanCode(true);
      if (code) await pair(code);
    } catch (e) {
      setErr(errMsg(e));
    }
  }

  const newCode = () => api.pairCode().then(setCode, (e) => setErr(errMsg(e)));

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>Pair a device</DialogTitle>
          <DialogDescription>Both devices must be on the same Wi-Fi or hotspot.</DialogDescription>
        </DialogHeader>

        <div className="grid grid-cols-3 gap-1 rounded-lg bg-muted p-1 text-sm" role="tablist">
          {(["near", "show", "enter"] as const).map((m) => (
            <button
              key={m}
              role="tab"
              aria-selected={mode === m}
              onClick={() => {
                setMode(m);
                setErr(null);
              }}
              className={cn(
                "rounded-md px-1.5 py-1.5 font-medium whitespace-nowrap text-muted-foreground transition-colors",
                mode === m && "bg-background text-foreground shadow-sm",
              )}
            >
              {m === "near" ? "Nearby" : m === "show" ? "My code" : "Enter code"}
            </button>
          ))}
        </div>

        {mode === "near" ? (
          asking ? (
            <div className="flex flex-col items-center gap-3 py-2 text-center">
              <p className="text-sm text-muted-foreground">Check that {asking.n.name} shows this code, then tap Allow there.</p>
              <p className="font-mono text-4xl font-semibold tracking-widest">{asking.code}</p>
              <Loader2 className="animate-spin text-muted-foreground" />
            </div>
          ) : (
            <div className="flex flex-col gap-2">
              {near === null ? (
                <p className="flex items-center justify-center gap-2 py-6 text-sm text-muted-foreground">
                  <Loader2 className="size-4 animate-spin" /> Looking for devices…
                </p>
              ) : near.length === 0 ? (
                <p className="py-4 text-center text-sm text-muted-foreground">
                  No devices found yet. Open Bun Connect on the other device. If it never shows up, the Wi-Fi may block
                  this: use <b>My code</b> instead.
                </p>
              ) : (
                near.map((n) => {
                  const Icon = isPhone(n) ? Smartphone : Monitor;
                  return (
                    <div key={n.id} className="flex items-center gap-3 rounded-lg border p-3">
                      <Icon className="size-5 shrink-0 text-muted-foreground" />
                      <span className="min-w-0 flex-1 truncate font-medium">{n.name}</span>
                      <Button size="sm" disabled={n.paired} onClick={() => pairNear(n)}>
                        {n.paired ? "Paired" : "Pair"}
                      </Button>
                    </div>
                  );
                })
              )}
              <Button variant="link" size="sm" className="self-center text-muted-foreground" onClick={() => setMode("net")}>
                No shared Wi-Fi?
              </Button>
              {!mobile && apkQr && (
                <details open={peers.length === 0} className="text-center text-xs text-muted-foreground">
                  <summary className="cursor-pointer select-none">Phone doesn't have Bun Connect yet?</summary>
                  <img
                    src={`data:image/svg+xml;utf8,${encodeURIComponent(apkQr)}`}
                    alt="QR code to download the Android app"
                    className="mx-auto mt-2 size-36 rounded-lg bg-white p-2"
                  />
                  <p className="mt-1">Scan with the phone camera to download the Android app (needs internet once).</p>
                </details>
              )}
            </div>
          )
        ) : mode === "net" ? (
          <NoWifi mobile={mobile} onNearby={() => setMode("near")} />
        ) : mode === "show" ? (
          <div className="flex flex-col items-center gap-3">
            <p className="text-center text-sm text-muted-foreground">
              On the other device open <b>Pair</b> → <b>Enter code</b> and type:
            </p>
            {code ? (
              <p className="font-mono text-5xl font-semibold tracking-[0.15em] select-all" aria-label={`Pairing code ${code.code}`}>
                {code.code}
              </p>
            ) : (
              <div className="h-12 w-56 animate-pulse rounded-lg bg-muted" />
            )}
            <p className="text-xs text-muted-foreground">Works once, for 3 minutes.</p>
            <details className="w-full text-center text-xs text-muted-foreground">
              <summary className="cursor-pointer select-none">Or scan a QR code</summary>
              {code && (
                <img
                  src={`data:image/svg+xml;utf8,${encodeURIComponent(code.svg)}`}
                  alt="Pairing QR code"
                  className="mx-auto mt-2 size-44 rounded-lg bg-white p-2"
                />
              )}
            </details>
            <Button variant="ghost" size="sm" onClick={newCode}>
              New code
            </Button>
          </div>
        ) : (
          <div className="flex flex-col gap-3">
            {mobile && (
              <Button size="lg" onClick={scanQr} disabled={busy}>
                <ScanLine /> Scan QR code
              </Button>
            )}
            <form
              className="flex flex-col gap-3"
              onSubmit={(e) => {
                e.preventDefault();
                pair(input);
              }}
            >
              <p className="text-center text-sm text-muted-foreground">
                Type the 6-digit code shown on the other device under <b>Pair</b> → <b>My code</b>.
              </p>
              <Input
                placeholder="000 000"
                value={input}
                inputMode="numeric"
                autoComplete="one-time-code"
                maxLength={7}
                onChange={(e) => {
                  const v = e.target.value.replace(/[^0-9]/g, "").slice(0, 6);
                  setInput(v.length > 3 ? `${v.slice(0, 3)} ${v.slice(3)}` : v);
                  if (v.length === 6 && !busy) pair(v);
                }}
                aria-label="6-digit pairing code"
                className="h-14 text-center font-mono text-3xl tracking-[0.2em]"
              />
              <Button type="submit" size="lg" disabled={busy || input.replace(/ /g, "").length !== 6}>
                {busy ? <Loader2 className="animate-spin" /> : "Pair"}
              </Button>
            </form>
          </div>
        )}

        {err && <p className="text-sm text-destructive">{err}</p>}
      </DialogContent>
    </Dialog>
  );
}
