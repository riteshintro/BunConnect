import { invoke } from "@tauri-apps/api/core";
import { useSyncExternalStore } from "react";

export type Theme = "system" | "light" | "dark";
const KEY = "bunc.theme";
const mq = window.matchMedia("(prefers-color-scheme: dark)");
const subs = new Set<() => void>();

export const getTheme = (): Theme => (localStorage.getItem(KEY) as Theme | null) ?? "system";
const isDark = (t: Theme) => t === "dark" || (t === "system" && mq.matches);

const android = /Android/i.test(navigator.userAgent);

function apply() {
  const dark = isDark(getTheme());
  document.documentElement.classList.toggle("dark", dark);
  // The app draws under Android's status and navigation bars: their icons must contrast with it.
  if (android) void invoke("android", { v: { op: "bars", dark } }).catch(() => {});
  subs.forEach((f) => f());
}
mq.addEventListener("change", apply);
apply();

export function setTheme(t: Theme) {
  localStorage.setItem(KEY, t);
  apply();
}

/** The chosen theme and whether the app is dark right now. */
export function useTheme() {
  const snap = useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => void subs.delete(f);
    },
    () => `${getTheme()}:${isDark(getTheme())}`,
  );
  const [theme, dark] = snap.split(":");
  return { theme: theme as Theme, dark: dark === "true" };
}
