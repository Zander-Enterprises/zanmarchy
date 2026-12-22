// Puts text from `rook --ask` in the message box. It never sends it: any
// program can run `rook --ask`, so the owner reads it and decides.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

const ASK_EVENT = "rook://ask";

/** Adds `texts` to what is already in the box, each in its own paragraph. */
export function addToDraft(draft: string, texts: readonly string[]): string {
  return [draft, ...texts].filter((part) => part !== "").join("\n\n");
}

const report = (error: unknown) => console.error("rook --ask text can't reach the message box:", error);

/**
 * Calls `put` with every `--ask` text the backend holds, now and whenever more
 * arrive. Returns a function that stops listening.
 */
export function receiveAsks(put: (texts: string[]) => void): () => void {
  const take = async () => {
    const texts = await invoke<string[]>("take_asks");
    if (texts.length > 0) put(texts);
  };
  // Listen first, so text that arrives in between is not missed.
  const listening = listen(ASK_EVENT, () => take().catch(report));
  listening.then(take).catch(report);
  return () => void listening.then((stop) => stop()).catch(report);
}
