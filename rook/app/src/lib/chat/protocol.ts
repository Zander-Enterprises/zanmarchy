// What the chat backend sends the window, as docs/rook-chat.md has it. Text in
// `text`, `problem`, `input`, `files`, `change`, `tool` and `why` can come from a
// model.
import type { Hunk } from "../git/changes/protocol";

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
  /** The notes an answer got. Left out without any. */
  notes?: NotesUsed;
  /** What became of the owner's asking to have something remembered. */
  remembered?: Remembered;
  /** Asked in the cloud, or answered there. Left out otherwise. */
  cloud?: boolean;
  created_ms: number;
  /** Since when the model has been thinking, while it does. */
  thinking_since_ms?: number;
}

/** Which notes an answer got, by number, and how many didn't fit. */
export interface NotesUsed {
  used: number[];
  left_out: number;
}

/** The note a message made, by number, or why it made none. */
export type Remembered = { saved: number } | { refused: string };

/** A tool call that waits for the owner. */
export interface Card {
  /** An answer names it, so that it can't reach another card. */
  number: number;
  tool: string;
  /** What the tool does with the files. */
  action: "read" | "write" | "search" | "shell";
  /** Null for a change, which `change` shows. */
  input: unknown;
  files: CardFile[];
  /** Files the engine reads with the call, which it doesn't name. */
  also: string[];
  /** What a change would do, from Rook's own read; null for every other call. */
  change: CardChange | null;
  /** Whether a yes can be given. The backend decides, and takes no other. */
  can_allow: boolean;
}

export type CardChange = CardLines | UnshownChange;

/** A file the chat asked to write and got a yes for, and how that went. */
export interface ChangedFile {
  /** A later word of the same change takes this one's place. */
  id: number;
  path: string;
  added: number;
  removed: number;
  /** "unknown": Rook can't tell whether it was written; "undo_unknown": nor
      whether it was undone. */
  state: "written" | "not_written" | "unknown" | "undone" | "undo_unknown";
  /** What the owner was told of it. */
  note: string | null;
  /** Why a written change can't be undone, if it can't. */
  no_undo?: string;
}

/** A change whose lines the card doesn't show, so it can only be refused. */
export interface UnshownChange {
  /** Why not, for the owner. The model isn't told. */
  why_unshown: string;
  /** The reason is that Rook could never make the change. Left out otherwise. */
  is_impossible?: boolean;
}

export interface CardLines {
  added: number;
  removed: number;
  /** Null if the file would be created. */
  before: Form | null;
  after: Form;
  /** What of the file's style Rook put back, since the engine had left it out. */
  kept: { windows_endings: boolean; start_mark: boolean };
  /** It can start programs later, as far as Rook can tell. */
  starts_programs: boolean;
  hunks: Hunk[];
}

/** What a text's lines don't show about how it is written. */
export interface Form {
  bom: boolean;
  ending: "none" | "unix" | "windows" | "mixed";
  /** Null for an empty text. */
  final_newline: boolean | null;
}

export interface CardFile {
  /** Where the named path leads, with every link followed. */
  path: string;
  kind: "file" | "folder" | "missing";
}

/** A file or folder that was read without a card. */
export interface ReadFile extends CardFile {
  /** What the tool did with it. */
  action: Card["action"];
}

export type Decision = "approve" | "deny";

/** Which tool calls of a chat ask first. */
export type Mode = "ask_always" | "read_in_folder";

export interface Refused {
  tool: string;
  why: string;
}

export type ChatEvent = { session: number; seq: number } & (
  | { type: "started"; question: Message | null; answer: Message }
  | { type: "text"; answer: number; text: string }
  | { type: "refused"; answer: number; call: Refused }
  | { type: "ask"; answer: number; card: Card }
  /** The model began to think, or stopped: then `since_ms` is null. */
  | { type: "thinking"; answer: number; since_ms: number | null }
  | { type: "answered"; answer: number; number: number }
  /** Which notes the answer's engine has, also after its answer ended. */
  | { type: "notes"; answer: number; notes: NotesUsed }
  /** The answer's model doesn't fit on the graphics card. `ended` has it too. */
  | { type: "slow"; answer: number; warning: string }
  /** Files the chat's mode let the engine read, without a card. */
  | { type: "unasked"; answer: number; files: ReadFile[] }
  | {
      type: "ended";
      answer: number;
      state: State;
      engine: string | null;
      model: string | null;
      problem: string | null;
    }
  /** How a write went, also after its answer ended. */
  | { type: "changed"; answer: number; file: ChangedFile }
  /** Words added under an answer that had ended: all of its problem now. */
  | { type: "told"; answer: number; problem: string }
);

export interface Folder {
  kind: "home" | "project";
  path: string;
  /** It isn't there, or is no project folder any more: nothing can be sent. */
  missing: boolean;
  /** Why a folder that is there can't be used. */
  problem?: string;
  /** The number of the chosen project it is; none for Home and the projects folder's own. */
  picked?: number;
  /** Set for a chat in a worktree of a project. */
  worktree?: { project: string; name: string };
}

/** One model the owner may choose, from one engine (#60). */
export interface ModelEntry {
  name: string;
  engine: string;
  /** Only the runtime's locality check says this. */
  place: "this_pc";
}

/** One session in the list. */
export interface SessionView {
  session: number;
  /** The owner's name for it, or the start of its first question; empty before there is either. Any text. */
  title: string;
  folder: Folder;
  doing: "nothing" | "answering" | "asking";
  /** When it was last used, in milliseconds since 1970. */
  used_ms: number;
}

/** A chat that a search found, with the piece of it that matched. All of it is any text. */
export interface FoundChat {
  session: number;
  title: string;
  folder: Folder;
  before: string;
  found: string;
  after: string;
}

export interface SearchResult {
  /** The one used last first. */
  found: FoundChat[];
  /** Whether more chats match than are listed. */
  more: boolean;
}

/** The folders a session can be bound to, besides Home. */
export interface Projects {
  /** The folder they are in, as a session's path begins. */
  path: string;
  /** Where that folder really is: another path if it is a link. */
  real: string;
  names: string[];
  /** How many links and unusable folders are there besides. */
  left_out: number;
  /** The folders the owner chose elsewhere that are still there. */
  picked: PickedProject[];
}

/** A folder the owner chose with the system's folder chooser, by its number. */
export interface PickedProject {
  kind: "picked";
  project: number;
  /** Its real path, to show. The backend never takes it back. */
  path: string;
}

/** What `project_choose` gives: how `session_new` is told of the chosen folder. */
export type Chosen = { kind: "project"; name: string } | PickedProject;

/** What `session_new` takes. Never a path: names in the projects folder, or a number. */
export type FolderPick =
  | { kind: "home" }
  | { kind: "project"; name: string }
  /** A folder the owner chose elsewhere. */
  | { kind: "picked"; project: number }
  /** A worktree that is there. */
  | { kind: "worktree"; project: string; name: string }
  /** Makes one, named after the task. */
  | { kind: "new_worktree"; project: string; task: string };

/** What a new worktree would start from: a branch and its last commit's title. */
export interface WorktreeStart {
  branch: string;
  title: string;
}

export interface ChatView {
  session: number;
  seq: number;
  folder: Folder;
  messages: Message[];
  card: Card | null;
  refused: Refused[];
  mode: Mode;
  /** Whether this chat can be set to `read_in_folder`. */
  can_read_unasked: boolean;
  /** What was read without a card, by answer. */
  unasked: Record<number, ReadFile[]>;
  /** The files written or tried after a yes, by answer. */
  changed: Record<number, ChangedFile[]>;
  /** The model pinned to this chat (#60). */
  pinned_model: string | null;
  /** The model chosen for every chat (#60). */
  chosen_model: string | null;
  /** Whether memory is on for all chats (#211). */
  memory_on: boolean;
  /** Whether the owner turned it off for this one. */
  memory_off: boolean;
  /** What is sent next goes to the cloud model. Left out otherwise. */
  cloud?: boolean;
}

/** How much of a chat the store holds, for the question before a delete. */
export interface Holds {
  messages: number;
  /** Notes saved from it, which stay when it is deleted. */
  notes: number;
  /** Old versions Rook keeps of files it replaced for the chat. */
  old_versions: number;
}

/** The part of a rejected command the owner reads. */
export function reasonOf(error: unknown): string {
  const message = (error as { message?: unknown } | null | undefined)?.message;
  return typeof message === "string" ? message : String(error);
}

/** The chat that an `other_chat` error is about; undefined for any other error. */
export function otherChatOf(error: unknown): number | undefined {
  const chat = (error as { chat?: unknown } | null | undefined)?.chat;
  return typeof chat === "number" ? chat : undefined;
}

/** The kind of a `ChatError`; undefined for anything else. */
export function kindOf(error: unknown): unknown {
  return (error as { kind?: unknown } | null | undefined)?.kind;
}
