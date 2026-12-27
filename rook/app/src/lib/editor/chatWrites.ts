// Tells the editor when a chat has written or undone a file. The window keeps the
// focus then, so nothing else makes an open file read the disk again.
import { listen } from "@tauri-apps/api/event";
import { CHAT_EVENT, type ChatEvent } from "../chat/protocol";

/**
 * Calls `then` after each write or undo, of any chat: two can share a folder.
 * Returns a function that stops.
 */
export function onChatWrite(then: () => void): () => void {
  const report = (error: unknown) => console.error("the editor can't hear what a chat writes:", error);
  let isStopped = false;
  const listening = listen<ChatEvent>(CHAT_EVENT, ({ payload }) => {
    if (payload.type === "changed" && !isStopped) then();
  });
  listening.catch(report);
  return () => {
    isStopped = true;
    void listening.then((stop) => stop()).catch(() => {});
  };
}
