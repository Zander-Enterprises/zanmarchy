// What the chat backend sends the window, as docs/rook-chat.md has it. Text in
// `text`, `problem`, `input`, `files`, `tool` and `why` can come from a model.

export const CHAT_EVENT = "rook://chat";

export type State = "running" | "complete" | "stopped" | "failed" | "interrupted";

export interface Message {
  id: number;
  role: "user" | "assistant";
  text: string;
  state: State;
  engine: string | null;
  /** As the engine reported it; null if it didn't, or not yet. */
  model: string | null;
  /** Why it ended early. */
  problem: string | null;
  created_ms: number;
}

/** A tool call that waits for the owner. */
export interface Card {
  tool: string;
  input: unknown;
  files: string[];
}

export interface Refused {
  tool: string;
  why: string;
}

export type ChatEvent = { session: number; seq: number } & (
  | { type: "started"; question: Message | null; answer: Message }
  | { type: "text"; answer: number; text: string }
  | { type: "refused"; answer: number; call: Refused }
  | { type: "ask"; answer: number; card: Card }
  | {
      type: "ended";
      answer: number;
      state: State;
      engine: string | null;
      model: string | null;
      problem: string | null;
    }
);

export interface Folder {
  kind: "home" | "project";
  path: string;
  missing: boolean;
}

export interface ChatView {
  session: number;
  seq: number;
  folder: Folder;
  messages: Message[];
  card: Card | null;
  refused: Refused[];
}

/** The part of a rejected command the owner reads. */
export function reasonOf(error: unknown): string {
  const message = (error as { message?: unknown } | null | undefined)?.message;
  return typeof message === "string" ? message : String(error);
}

/** The kind of a `ChatError`; undefined for anything else. */
export function kindOf(error: unknown): unknown {
  return (error as { kind?: unknown } | null | undefined)?.kind;
}
