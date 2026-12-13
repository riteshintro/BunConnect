import { api } from "@/lib/api";

/** PC: phones whose new photos and videos are copied here. Stores the newest one saved (seconds). */
const key = (id: string) => `bunc.backup.${id}`;

export const backupOn = (id: string) => !!localStorage.getItem(key(id));

/** On: from now on (photos already on the phone stay there). */
export function setBackup(id: string, on: boolean) {
  if (on) localStorage.setItem(key(id), String(Math.floor(Date.now() / 1000)));
  else localStorage.removeItem(key(id));
}

const running = new Set<string>();

/** Save the phone's photos and videos newer than the last ones saved. */
export async function runBackup(id: string) {
  const since = Number(localStorage.getItem(key(id)));
  if (!since || running.has(id)) return;
  running.add(id);
  try {
    const uris: string[] = [];
    let newest = since;
    // Newest first: stop at the first one already saved. ponytail: 600 per run, the rest next run.
    for (let offset = 0; offset < 600; offset += 60) {
      const page = await api.extRequest<{ items: { uri: string; date: number }[] }>(id, { op: "photos", album: "", offset, limit: 60 });
      const fresh = page.items.filter((it) => it.date > since);
      for (const it of fresh) {
        uris.push(it.uri);
        newest = Math.max(newest, it.date);
      }
      if (fresh.length < page.items.length || page.items.length < 60) break;
    }
    if (!uris.length) return;
    await api.fetchPhotos(id, uris);
    if (backupOn(id)) localStorage.setItem(key(id), String(newest));
  } finally {
    running.delete(id);
  }
}
