// A stand-in for the chat backend in tests, on Tauri's mockIPC. It answers what
// a test tells it to and sends the events a test makes.
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import {
  CHAT_EVENT,
  type Card,
  type ChatEvent,
  type ChatView,
  type Folder,
  type Message,
  type SessionView,
} from "../protocol";

type Reply = (args: Record<string, unknown>) => unknown;
type WithoutPlace<E> = E extends unknown ? Omit<E, "session" | "seq"> : never;
/** An event without its session and number, which `Backend.tell` adds. */
export type What = WithoutPlace<ChatEvent>;

export const SESSION = 7;
export const PROJECTS = "/home/user/Documents/Projects";
export const project = (name: string, more: Partial<Folder> = {}): Folder => ({
  kind: "project",
  path: `${PROJECTS}/${name}`,
  missing: false,
  ...more,
});

export const worktree = (of: string, name: string, more: Partial<Folder> = {}): Folder => ({
  ...project(of),
  path: `${PROJECTS}/.rook-worktrees/${of}/${name}`,
  worktree: { project: of, name },
  ...more,
});

/** A session as the list has it: a Home session without a question. */
export const entryOf = (session: number, more: Partial<SessionView> = {}): SessionView => ({
  session,
  title: "",
  folder: { kind: "home", path: "/home/user", missing: false },
  doing: "nothing",
  used_ms: 0,
  ...more,
});

export const question = (id: number, text: string): Message => ({
  id,
  role: "user",
  text,
  state: "complete",
  engine: null,
  model: null,
  problem: null,
  created_ms: 0,
});

export const answer = (id: number, more: Partial<Message> = {}): Message => ({
  ...question(id, ""),
  role: "assistant",
  state: "running",
  engine: "opencode",
  ...more,
});

export const viewOf = (more: Partial<ChatView> = {}): ChatView => ({
  session: SESSION,
  seq: 0,
  folder: { kind: "home", path: "/home/user", missing: false },
  messages: [],
  card: null,
  refused: [],
  mode: "ask_always",
  can_read_unasked: false,
  unasked: {},
  changed: {},
  pinned_model: null,
  chosen_model: null,
  memory_on: true,
  memory_off: false,
  ...more,
});

/** A card for reading one file, the first one. */
export const cardOf = (more: Partial<Card> = {}): Card => ({
  number: 1,
  tool: "read",
  action: "read",
  input: { path: "note.txt" },
  files: [{ path: "/home/user/note.txt", kind: "file" }],
  also: [],
  change: null,
  // As the backend decides for a read. A test of a change says what it decides.
  can_allow: true,
  ...more,
});

export const endOf = (id: number, more: Partial<Extract<What, { type: "ended" }>> = {}): What => ({
  type: "ended",
  answer: id,
  state: "complete",
  engine: "opencode",
  model: "qwen",
  problem: null,
  ...more,
});

/** A promise that a test settles when it wants to. */
export function later<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((yes, no) => ([resolve, reject] = [yes, no]));
  return { promise, resolve, reject };
}

export class Backend {
  /** The chat's commands, in the order they came. */
  calls: { command: string; args: Record<string, unknown> }[] = [];
  seq = 0;
  replies: Record<string, Reply> = {
    app_version: () => "9.8.7",
    take_asks: () => [],
    chat_open: () => viewOf(),
    chat_stop: () => true,
    model_list: () => [],
    chat_choose_model: () => null,
    chat_pin_model: () => null,
    session_list: () => [],
    session_kept_files: () => [],
    session_holds: () => ({ messages: 2, notes: 0, old_versions: 1 }),
    project_list: () => ({ path: PROJECTS, real: PROJECTS, names: [], left_out: 0, picked: [] }),
  };
  /** The commands about sessions and folders but the two that only look. */
  changes: { command: string; args: Record<string, unknown> }[] = [];

  constructor(view: Partial<ChatView> = {}) {
    this.seq = view.seq ?? 0;
    this.replies.chat_open = () => viewOf(view);
    mockIPC(
      (command, args) => {
        const given = (args ?? {}) as Record<string, unknown>;
        if (command.startsWith("chat_")) this.calls.push({ command, args: given });
        if (["session_new", "session_relink", "session_delete", "project_forget"].includes(command)) {
          this.changes.push({ command, args: given });
        }
        return this.replies[command]?.(given);
      },
      { shouldMockEvents: true },
    );
  }

  /** How often a command came. */
  count(command: string): number {
    return this.calls.filter((call) => call.command === command).length;
  }

  /** Sends the next event of the session. */
  tell(what: What): Promise<void> {
    return this.send({ session: SESSION, seq: ++this.seq, ...what } as ChatEvent);
  }

  /** Sends an event just as it is given. */
  send(event: ChatEvent): Promise<void> {
    return emit(CHAT_EVENT, event);
  }
}
