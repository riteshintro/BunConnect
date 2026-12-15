import { api } from "@/lib/api";

/** Ctrl+V of files, to send them: files copied in File Explorer (sent from where they are), or a
 * picture such as a screenshot (saved as a file first). Null for a text paste, which the field
 * handles itself. */
export function pastedFiles(e: ClipboardEvent | React.ClipboardEvent): Promise<string[]> | null {
  const d = e.clipboardData;
  const files = Array.from(d?.files ?? []);
  if (!files.length && d?.getData("text")) return null;
  e.preventDefault();
  return (async () => {
    const copied = await api.clipFiles().catch(() => []);
    if (copied.length) return copied;
    // Local time, the way Windows names its own screenshots: "Screenshot 2026-12-14 213850".
    const n = new Date();
    const p2 = (v: number) => String(v).padStart(2, "0");
    const stamp = `${n.getFullYear()}-${p2(n.getMonth() + 1)}-${p2(n.getDate())} ${p2(n.getHours())}${p2(n.getMinutes())}${p2(n.getSeconds())}`;
    return Promise.all(
      files.map(async (f, i) => {
        // A screenshot comes as "image.png": give it a name worth keeping.
        const name = !f.name || f.name === "image.png" ? `Screenshot ${stamp}${files.length > 1 ? `-${i + 1}` : ""}.png` : f.name;
        return api.saveTemp(name, await base64(f));
      }),
    );
  })();
}

function base64(f: Blob): Promise<string> {
  return new Promise((ok, fail) => {
    const r = new FileReader();
    r.onload = () => ok(String(r.result).split(",")[1] ?? "");
    r.onerror = () => fail(r.error);
    r.readAsDataURL(f);
  });
}
