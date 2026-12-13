import type { Transfer } from "@/lib/api";

/** A finished transfer, kept on this device so the Files screen can show past sharing. */
export type HistoryItem = Pick<Transfer, "job" | "peer" | "peer_name" | "incoming" | "label" | "count" | "total" | "state" | "error" | "dir"> & {
  /** Missing in history from before 0.1.1. */
  path?: string | null;
  at: number;
};

const KEY = "bunc.history";
const KEEP = 500;

export function loadHistory(): HistoryItem[] {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "[]");
  } catch {
    return [];
  }
}

export function saveHistory(list: HistoryItem[]) {
  localStorage.setItem(KEY, JSON.stringify(list.slice(0, KEEP)));
  return list.slice(0, KEEP);
}

export function addHistory(list: HistoryItem[], t: Transfer): HistoryItem[] {
  if (list.some((h) => h.job === t.job)) return list;
  const { job, peer, peer_name, incoming, label, count, total, state, error, dir, path } = t;
  return saveHistory([{ job, peer, peer_name, incoming, label, count, total, state, error, dir, path, at: Date.now() }, ...list]);
}

/** "Today", "Yesterday" or a short date, for grouping. */
export function dayLabel(at: number) {
  const d = new Date(at);
  const today = new Date();
  const y = new Date(today);
  y.setDate(today.getDate() - 1);
  if (d.toDateString() === today.toDateString()) return "Today";
  if (d.toDateString() === y.toDateString()) return "Yesterday";
  return d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: d.getFullYear() === today.getFullYear() ? undefined : "numeric" });
}

export const clock = (at: number) => new Date(at).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });

