// Hears which chat's notification was clicked. See docs/rook-chat.md.
import { listen } from "@tauri-apps/api/event";

const OPEN_EVENT = "rook://open-chat";

/** Calls `open` with the chat of each clicked notification. Returns a function that stops. */
export function receiveClicks(open: (session: number) => Promise<void>): () => void {
  const report = (error: unknown) => console.error("a clicked notification can't open its chat:", error);
  const listening = listen<number>(OPEN_EVENT, ({ payload }) => open(payload).catch(report));
  listening.catch(report);
  return () => void listening.then((stop) => stop()).catch(report);
}
