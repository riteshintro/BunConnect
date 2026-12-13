import { errMsg } from "@/lib/api";

/** True while the camera scanner is up, so other Back handlers leave it to the scanner. */
export const scanState = { on: false };

/** Scan one QR code or barcode with the phone camera. null if the user backed out. */
export async function scanCode(qrOnly = false): Promise<string | null> {
  // The camera covers the whole screen with no buttons: make Back close it instead of the app.
  let back: { unregister(): Promise<void> } | undefined;
  scanState.on = true;
  try {
    const { scan, cancel, Format, requestPermissions } = await import("@tauri-apps/plugin-barcode-scanner");
    if ((await requestPermissions()) !== "granted") throw new Error("Allow camera access to scan.");
    const { onBackButtonPress } = await import("@tauri-apps/api/app");
    back = await onBackButtonPress(() => void cancel());
    const r = await scan({ formats: qrOnly ? [Format.QRCode] : Object.values(Format) });
    return r.content;
  } catch (e) {
    if (/cancel/i.test(errMsg(e))) return null;
    throw e;
  } finally {
    await back?.unregister();
    setTimeout(() => (scanState.on = false), 400); // the Back press can reach others late
  }
}
