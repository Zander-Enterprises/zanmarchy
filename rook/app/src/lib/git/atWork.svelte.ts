// Whether a model works where a Git action would, and the question before such
// an action while one does. It warns and never blocks.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { CHAT_EVENT, type ChatEvent, reasonOf } from "../chat/protocol";

export const WARNING =
  "A model is writing an answer or waits at a permission card in this folder, or in one above or below it. It can change files while you do this. You can go on, or wait until it is done.";

/** The warning for this repository now; empty if no model works there. */
export async function warningFor(repository: string): Promise<string> {
  try {
    return (await invoke<boolean>("git_model_works", { repository })) ? WARNING : "";
  } catch (error) {
    return `Rook can't tell whether a model works in this folder: ${reasonOf(error)}`;
  }
}

/** Looks again at every step of a chat but its text. Returns what ends it. */
export function followChats(look: () => void): () => void {
  const report = (error: unknown) => console.error("the warning can't follow the chats:", error);
  const listening = listen<ChatEvent>(CHAT_EVENT, ({ payload }) => {
    if (payload.type !== "text" && payload.type !== "refused") look();
  });
  listening.catch(report);
  return () => void listening.then((stop) => stop()).catch(report);
}

/** The question before an action that would otherwise ask none. */
interface Asked {
  repository: string;
  /** What the action does, for the title and the yes. */
  what: string;
  answer: (isConfirmed: boolean) => void;
}

class Gate {
  question = $state.raw<Asked | null>(null);
  /** Set by the page that can show the question. */
  isShown = false;
  #isBusy = false;

  /**
   * True if the action may run: at once while no model works there, else after a
   * yes. A second press meanwhile does nothing.
   */
  async pass(repository: string, what: string): Promise<boolean> {
    if (this.#isBusy) return false;
    this.#isBusy = true;
    try {
      if (!(await warningFor(repository))) return true;
      // The page was left while Rook looked, so nobody can be asked.
      if (!this.isShown) return false;
      return await new Promise<boolean>((answer) => (this.question = { repository, what, answer }));
    } finally {
      this.question = null;
      this.#isBusy = false;
    }
  }
}

export const gate = new Gate();
