import { useEffect, useState } from "react";
import { Loader2, Smartphone } from "lucide-react";
import { Button } from "@/components/ui/button";
import { api, errMsg } from "@/lib/api";

/** What the phone hosts or joined (Wi-Fi Direct network names) and the networks it sees. */
type Status = { hosting?: string; clients?: number; joined?: string | null; near: string[] };

/** "DIRECT-bc-Pixel 7 1a2b" → "Pixel 7" */
const nameOf = (ssid: string) => ssid.slice(10).replace(/ [0-9a-f]{4}$/, "") || "Phone";

/**
 * Pair → "No shared Wi-Fi?". A phone here hosts a Wi-Fi Direct network and lists nearby phones
 * doing the same; a PC lists them from its Wi-Fi scan. Tap one to connect: nothing to type.
 * Then pair under Nearby as usual.
 */
export function NoWifi({ mobile, onNearby }: { mobile: boolean; onNearby: () => void }) {
  const [st, setSt] = useState<Status | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [retry, setRetry] = useState(0);

  const phone = (op: string, a: object = {}) => api.android<Status>({ op, ...a });
  const pc = async (): Promise<Status> => {
    const [joined, near] = await Promise.all([api.pcDirect(), api.pcDirect<string[]>("list")]);
    return { joined, near };
  };

  // Phone: become visible, then keep looking. PC: keep scanning.
  useEffect(() => {
    let dead = false;
    let t: ReturnType<typeof setInterval> | undefined;
    const poll = () => (mobile ? phone("direct_poll") : pc()).then((s) => !dead && setSt(s), () => {});
    setErr(null);
    (mobile ? api.info().then((i) => phone("direct_start", { name: i.name })) : pc()).then(
      (s) => {
        if (dead) return;
        setSt(s);
        t = setInterval(poll, 3000);
      },
      (e) => !dead && setErr(errMsg(e)),
    );
    return () => {
      dead = true;
      clearInterval(t);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mobile, retry]);

  async function run(label: string, f: () => Promise<Status>, thenNearby = false) {
    setBusy(label);
    setErr(null);
    try {
      const s = await f();
      setSt(s);
      if (thenNearby) onNearby();
    } catch (e) {
      setErr(errMsg(e));
    } finally {
      setBusy(null);
    }
  }

  const connect = (ssid: string) =>
    run(ssid, () => (mobile ? phone("direct_join", { ssid }) : api.pcDirect("join", ssid).then(pc)), true);
  const leave = () => run("leave", () => (mobile ? phone("direct_stop") : api.pcDirect("leave").then(pc)));

  if (!st)
    return err ? (
      <div className="flex flex-col gap-3 text-sm">
        <p className="text-destructive">{err}</p>
        <Button variant="outline" onClick={() => setRetry((n) => n + 1)}>
          Try again
        </Button>
      </div>
    ) : (
      <Loader2 className="mx-auto my-6 animate-spin text-muted-foreground" />
    );

  const near = st.near.filter((s) => s !== st.joined);
  return (
    <div className="flex flex-col gap-3 text-sm">
      {st.joined ? (
        <div className="flex items-center gap-3 rounded-lg border p-3">
          <p className="min-w-0 flex-1">
            Connected to <b>{nameOf(st.joined)}</b>.{" "}
            {!mobile && <span className="text-muted-foreground">No internet on this PC until you leave.</span>}
          </p>
          <Button size="sm" variant="outline" disabled={!!busy} onClick={leave}>
            {busy === "leave" && <Loader2 className="animate-spin" />} Leave
          </Button>
        </div>
      ) : (
        st.hosting && (
          <p className="text-center text-muted-foreground">
            Visible to nearby devices as <b className="text-foreground">{nameOf(st.hosting)}</b>
            {st.clients ? ` · ${st.clients} connected` : ""}. Keep this open until the other device connects.
          </p>
        )
      )}

      {near.length === 0 ? (
        <p className="flex items-center justify-center gap-2 py-4 text-center text-muted-foreground">
          <Loader2 className="size-4 shrink-0 animate-spin" />
          Looking… On the other phone open <b>Pair</b> → <b>No shared Wi-Fi?</b> too.
        </p>
      ) : (
        near.map((ssid) => (
          <div key={ssid} className="flex items-center gap-3 rounded-lg border p-3">
            <Smartphone className="size-5 shrink-0 text-muted-foreground" />
            <span className="min-w-0 flex-1 truncate font-medium">{nameOf(ssid)}</span>
            <Button size="sm" disabled={!!busy} onClick={() => connect(ssid)}>
              {busy === ssid ? <Loader2 className="animate-spin" /> : "Connect"}
            </Button>
          </div>
        ))
      )}

      <p className="text-center text-xs text-muted-foreground">
        {mobile
          ? "For devices with no Wi-Fi in common, like phones on mobile data. Uses Wi-Fi Direct: no internet or data needed. A PC finds this phone under the same button."
          : "For devices with no Wi-Fi in common. Connecting moves this PC off its Wi-Fi, and the internet, until you leave."}{" "}
        Once connected, pair under <b>Nearby</b>.
      </p>
      {err && <p className="text-destructive">{err}</p>}
    </div>
  );
}
