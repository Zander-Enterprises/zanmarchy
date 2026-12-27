// What the memory commands answer, as src-tauri/src/memory has it.

/** Sent on the window when the Memory page has changed a note. */
export const NOTES_CHANGED = "rook:notes-changed";

export interface Note {
  id: number;
  text: string;
  /** The project folder it belongs to; null for everywhere. */
  project: string | null;
  source: "typed" | "chat" | "chat_gone";
  /** Whether cloud engines may get it. */
  cloud: boolean;
  created_ms: number;
  updated_ms: number;
}

export interface MemoryView {
  on: boolean;
  /** The longest note, in characters. */
  limit: number;
  notes: Note[];
}

/** How many notes a chat in one place would get. */
export interface Reach {
  local: number;
  cloud: number;
  held_back: number;
}
