import { useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { ChevronLeft, Copy, File, FolderOpen, Paperclip, Send, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { DeviceIcon, Status } from "@/components/device-view";
import { Button } from "@/components/ui/button";
import { api, errMsg, type ChatMsg, type Peer } from "@/lib/api";
import { useBack } from "@/lib/back";
import { clock, dayLabel } from "@/lib/history";
import { pastedFiles } from "@/lib/paste";
import { cn } from "@/lib/utils";

// The history lives in the core (chats.db, see chat.rs); a window holds the latest of it.
const SHOWN = 500;
const OLD = "bunc.chats"; // where the history was kept before chats.db

/** The latest messages with each device. `migrate` (main window only): first move what this
 * window's own storage still holds into the database. */
export async function loadChats(limit = SHOWN, migrate = false): Promise<Record<string, ChatMsg[]>> {
  const old = migrate ? localStorage.getItem(OLD) : null;
  if (old) {
    try {
      await api.chatImport(JSON.parse(old));
      localStorage.removeItem(OLD);
    } catch (e) {
      console.error("chat import", e); // kept, tried again next start
    }
  }
  return api.chatRecent(limit);
}

/** Shown in this window (the core already keeps it). */
export function addMsg(all: Record<string, ChatMsg[]>, peer: string, m: ChatMsg) {
  return { ...all, [peer]: [...(all[peer] ?? []), m].slice(-SHOWN) };
}

export function removeChat(all: Record<string, ChatMsg[]>, peer: string) {
  const { [peer]: _, ...rest } = all;
  return rest;
}

type ConvProps = {
  peer: Peer;
  msgs: ChatMsg[];
  onSent: (text: string) => void;
  onClear: () => void;
  onBack?: () => void;
  /** Pick files and send them in the chat. */
  onAttach?: () => void;
  /** Delete one message (asks first). */
  onDelete?: (m: ChatMsg) => void;
  /** Files pasted with Ctrl+V (a screenshot, or files copied in File Explorer): send them. */
  onPasteFiles?: (paths: string[]) => void;
  /** Where files from this device land here (for previews). */
  fileDir?: string;
};

const PICTURE = /\.(jpe?g|png|gif|webp|bmp|avif)$/i;

/** Files sent in a chat: names, a preview for one picture, and where they went. */
function FileCard({ m, peer, fileDir }: { m: ChatMsg; peer: Peer; fileDir?: string }) {
  const [broken, setBroken] = useState(false);
  const files = m.files ?? [];
  const local = m.me ? m.path : fileDir && files.length === 1 ? `${fileDir}/${files[0]}` : undefined;
  const preview = local && files.length === 1 && PICTURE.test(files[0]) && !local.startsWith("content:") && !broken;
  return (
    <div className={cn("flex w-64 max-w-full flex-col gap-2 rounded-2xl border p-2", m.me ? "rounded-br-md" : "rounded-bl-md")}>
      {preview && (
        <img src={convertFileSrc(local)} alt={files[0]} onError={() => setBroken(true)} className="max-h-64 w-full rounded-xl object-cover" />
      )}
      {files.slice(0, 5).map((f) => (
        <span key={f} className="flex items-center gap-2 px-1 text-sm">
          <File className="size-4 shrink-0 text-muted-foreground" />
          <span className="min-w-0 truncate">{f}</span>
        </span>
      ))}
      {files.length > 5 && <span className="px-1 text-xs text-muted-foreground">and {files.length - 5} more</span>}
      {!m.me && (
        <Button size="sm" variant="ghost" className="self-start" onClick={() => api.openDownloads(peer.name).catch((e) => toast.error(errMsg(e)))}>
          <FolderOpen /> Open folder
        </Button>
      )}
    </div>
  );
}

/** One conversation: messages by day, copy, and the message box. */
export function Conversation({ peer, msgs, onSent, onClear, onBack, onAttach, onPasteFiles, onDelete, fileDir }: ConvProps) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" }); // returns a Promise in new Chromium: keep it out of the effect
  }, [msgs.length, peer.id]);

  async function send() {
    const t = text.trim();
    if (!t) return;
    setBusy(true);
    try {
      await api.extRequest(peer.id, { op: "chat", text: t });
      onSent(t);
      setText("");
    } catch (e) {
      toast.error(errMsg(e));
    } finally {
      setBusy(false);
    }
  }

  async function copy(t: string) {
    try {
      await navigator.clipboard.writeText(t);
      toast.success("Copied");
    } catch {
      toast.error("Could not copy");
    }
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex items-center gap-2 border-b px-2 py-2.5">
        {onBack && (
          <Button variant="ghost" size="icon" className="size-11" onClick={onBack} aria-label="Back">
            <ChevronLeft className="size-5" />
          </Button>
        )}
        <DeviceIcon p={peer} className={cn("size-10", !onBack && "ml-2")} />
        <div className="min-w-0 flex-1">
          <h2 className="truncate font-semibold">{peer.name}</h2>
          <Status p={peer} />
        </div>
        {msgs.length > 0 && (
          <Button variant="ghost" size="icon" className="size-11" onClick={onClear} aria-label="Delete this chat" title="Delete this chat">
            <Trash2 className="size-5" />
          </Button>
        )}
      </header>

      <div className="flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto px-3 py-4">
        {msgs.length === 0 && <p className="m-auto max-w-60 text-center text-sm text-muted-foreground">Say hi. Messages stay on your devices.</p>}
        {msgs.map((m, i) => {
          const day = dayLabel(m.at);
          const newDay = i === 0 || dayLabel(msgs[i - 1].at) !== day;
          return (
            <div key={i} className="flex flex-col">
              {newDay && <p className="my-2 self-center rounded-full bg-muted px-3 py-0.5 text-xs text-muted-foreground">{day}</p>}
              <div className={cn("group flex max-w-[85%] items-end gap-1", m.me ? "self-end" : "self-start")}>
                <div className={cn("flex flex-col", m.me ? "order-2 items-end" : "items-start")}>
                  {m.files?.length ? <FileCard m={m} peer={peer} fileDir={fileDir} /> : null}
                  {m.text && (
                  <p
                    className={cn(
                      "rounded-2xl px-3 py-2 text-sm break-words whitespace-pre-wrap select-text",
                      m.me ? "rounded-br-md bg-primary text-primary-foreground" : "rounded-bl-md bg-muted",
                    )}
                  >
                    {m.text}
                  </p>
                  )}
                  <span className="mt-0.5 px-1 text-[11px] text-muted-foreground">{clock(m.at)}</span>
                </div>
                {/* With a mouse they show on pointing; on a phone always. */}
                <div className={cn("reveal mb-5 flex", m.me && "order-1 flex-row-reverse")}>
                  {m.text && (
                    <Button size="icon-sm" variant="ghost" onClick={() => copy(m.text)} aria-label="Copy message" title="Copy">
                      <Copy />
                    </Button>
                  )}
                  {onDelete && m.id != null && (
                    <Button size="icon-sm" variant="ghost" onClick={() => onDelete(m)} aria-label="Delete message" title="Delete">
                      <Trash2 />
                    </Button>
                  )}
                </div>
              </div>
            </div>
          );
        })}
        <div ref={end} />
      </div>

      <form
        className="flex items-end gap-2 border-t p-3"
        onSubmit={(e) => {
          e.preventDefault();
          send();
        }}
      >
        {onAttach && (
          <Button type="button" variant="ghost" size="icon" className="size-11 rounded-full" disabled={!peer.online} onClick={onAttach} aria-label="Send files" title="Send files">
            <Paperclip className="size-5" />
          </Button>
        )}
        <textarea
          value={text}
          onChange={(e) => setText(e.target.value)}
          onPaste={(e) => {
            if (!onPasteFiles || !peer.online) return;
            pastedFiles(e)?.then((p) => p.length && onPasteFiles(p), (err) => toast.error(errMsg(err)));
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              send();
            }
          }}
          rows={1}
          placeholder={peer.online ? `Message ${peer.name}` : `${peer.name} is offline`}
          aria-label="Message"
          className="max-h-32 min-h-11 min-w-0 flex-1 resize-none rounded-2xl border bg-transparent px-4 py-2.5 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
        />
        <Button type="submit" size="icon" className="size-11 rounded-full" disabled={busy || !peer.online || !text.trim()} aria-label="Send">
          <Send />
        </Button>
      </form>
    </div>
  );
}

/** Phone: a conversation as its own full screen; Back returns to the chat list. */
export function PhoneConversation(props: ConvProps & { onBack: () => void }) {
  useBack(props.onBack);
  return (
    <div className="fixed inset-0 z-40 flex flex-col bg-background pt-[env(safe-area-inset-top)] pr-[env(safe-area-inset-right)] pb-[env(safe-area-inset-bottom)] pl-[env(safe-area-inset-left)]">
      <Conversation {...props} />
    </div>
  );
}
