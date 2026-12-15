import { ask, message } from "@tauri-apps/plugin-dialog";

/** Ask before deleting a chat message or a history entry. When it's a received file still on this
 * PC (`files`), offer to move that to the Recycle Bin too. Null: keep it. */
export async function askDelete(what: "message" | "entry", where: "chat" | "history", files: string[]): Promise<"list" | "file" | null> {
  if (!files.length) return (await ask(`Delete this ${what} from the ${where}?`, { title: "Delete", kind: "warning", okLabel: "Delete", cancelLabel: "Cancel" })) ? "list" : null;
  const name = files.length === 1 ? `"${files[0].split(/[\\/]/).pop()}"` : `its ${files.length} files`;
  const also = "Delete the file too";
  const only = `Only from the ${where}`;
  const r = await message(`Remove this ${what} from the ${where} only, or also move ${name} to the Recycle Bin?`, {
    title: "Delete",
    kind: "warning",
    buttons: { yes: also, no: only, cancel: "Cancel" },
  });
  return r === "Yes" || r === also ? "file" : r === "No" || r === only ? "list" : null;
}
