import { getCurrentWindow } from "@tauri-apps/api/window";
import { toast } from "sonner";
import { api, errMsg } from "@/lib/api";

/** Settings switch: look for updates on GitHub on its own (the only time Bun Connect uses the internet). */
export const AUTO_UPDATE = "bunc.autoUpdate";
export const autoUpdate = () => localStorage.getItem(AUTO_UPDATE) !== "0";

/** A found update: the PC restarts into it (a few seconds), the phone opens Android's installer. */
export function offerUpdate(version: string, mobile: boolean) {
  toast(`Bun Connect ${version} is ready`, {
    id: "update",
    duration: Infinity,
    description: mobile ? "Tap Install, then Update on Android's screen." : "Restarts in a few seconds.",
    action: {
      label: mobile ? "Install" : "Restart",
      onClick: () => void api.update("install").catch((e) => toast.error(errMsg(e))),
    },
  });
}

/** The automatic check. The PC installs at once while nobody uses it: window hidden, no device connected. */
export async function autoCheck(mobile: boolean, unused: () => boolean) {
  if (!autoUpdate()) return;
  const u = await api.update("check");
  if (!u) return;
  if (!mobile && unused() && !(await getCurrentWindow().isVisible())) return void (await api.update("install"));
  offerUpdate(u.version, mobile);
}
