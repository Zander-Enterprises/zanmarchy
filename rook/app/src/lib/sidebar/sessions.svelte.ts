// The list of sessions, as the backend has it. It is read again when an answer
// begins, waits or ends in any session, so it also shows what goes on in one that
// isn't on the screen.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  CHAT_EVENT,
  type ChatEvent,
  type Chosen,
  type Folder,
  type FolderPick,
  type Holds,
  type Projects,
  reasonOf,
  type SearchResult,
  type SessionView,
  type WorktreeStart,
} from "../chat/protocol";
import { visible } from "../chat/text";
import { folderLabel } from "../shell/location";

const report = (error: unknown) => console.error("the list of sessions can't follow the chat:", error);

export class Sessions {
  /** The one used last first. */
  list = $state.raw<readonly SessionView[]>([]);
  /** Why the list could not be read; empty if it could. */
  problem = $state("");

  /** Goes up with each `refresh`, so a late reply to an older one is dropped. */
  #turn = 0;
  #onlist: (list: readonly SessionView[]) => void;
  #drafts: () => number[];

  /** `onlist` gets every new list. `drafts` gives the sessions with unsent text. */
  constructor(onlist: (list: readonly SessionView[]) => void, drafts: () => number[]) {
    this.#onlist = onlist;
    this.#drafts = drafts;
  }

  /** Reads the list again. */
  async refresh(): Promise<void> {
    const turn = ++this.#turn;
    try {
      const list = [...(await invoke<SessionView[]>("session_list"))];
      if (turn !== this.#turn) return;
      this.list = list;
      this.problem = "";
      this.#onlist(list);
    } catch (error) {
      if (turn === this.#turn) this.problem = reasonOf(error);
    }
  }

  /** Follows the chat's events. Returns a function that ends it. */
  follow(): () => void {
    const listening = listen<ChatEvent>(CHAT_EVENT, ({ payload }) => {
      if (payload.type !== "text" && payload.type !== "refused") void this.refresh();
    });
    listening.catch(report);
    return () => {
      this.#turn++;
      listening.then((stop) => stop()).catch(report);
    };
  }

  find(session: number | null): SessionView | undefined {
    return this.list.find((entry) => entry.session === session);
  }

  /** The chats whose title, folder name or messages hold `text`. */
  search(text: string): Promise<SearchResult> {
    return invoke<SearchResult>("session_search", { text });
  }

  /** Gives a chat a name; with "" it is named after its first question again. */
  async rename(session: number, name: string): Promise<void> {
    await invoke<void>("session_rename", { session, name });
    await this.refresh();
  }

  /** The folders a session can be bound to, besides Home. */
  projects(): Promise<Projects> {
    return invoke<Projects>("project_list");
  }

  /** What a new worktree of this project would start from. */
  worktreeStart(project: string): Promise<WorktreeStart> {
    return invoke<WorktreeStart>("worktree_start", { project });
  }

  /**
   * Opens the system's folder chooser. What the owner picks there becomes a project;
   * null if it was closed. The backend reads the folder from the chooser itself.
   */
  choose(): Promise<Chosen | null> {
    return invoke<Chosen | null>("project_choose");
  }

  /** Takes back a chosen folder; `bound` are the chats the owner was told work there. */
  async forget(project: number, bound: number[]): Promise<void> {
    await invoke<void>("project_forget", { project, bound });
    // Its chats now show that their folder can't be used.
    await this.refresh();
  }

  /** Has the owner choose a folder and starts a session there. Null if the chooser was closed. */
  async startChosen(): Promise<number | null> {
    const folder = await this.choose();
    if (folder === null) return null;
    return this.start(folder.kind === "picked" ? { kind: "picked", project: folder.project } : folder);
  }

  /**
   * Starts a session in exactly this folder and returns its ID. It can be one that
   * nothing was done with yet, so the backend is told which ones hold unsent text.
   */
  start(folder: FolderPick): Promise<number> {
    return invoke<number>("session_new", { folder, drafts: this.#drafts() });
  }

  /** The files Rook may have left in the folder of a session. */
  keptFiles(session: number): Promise<string[]> {
    return invoke<string[]>("session_kept_files", { session });
  }

  /** How many messages a chat holds, and how many notes were saved from it. */
  holds(session: number): Promise<Holds> {
    return invoke<Holds>("session_holds", { session });
  }

  /**
   * Deletes a chat that still holds the `messages` the owner was asked about,
   * and takes it off the list at once. Says what of it stays.
   */
  async delete(session: number, messages: number): Promise<string | null> {
    const stays = await invoke<string | null>("session_delete", { session, messages });
    // A list that is on its way may still have it.
    this.#turn++;
    this.list = this.list.filter((entry) => entry.session !== session);
    return stays;
  }

  /** Binds a session whose folder has gone from there to the project `folder`. */
  relink(session: number, from: string, folder: FolderPick): Promise<void> {
    return invoke<void>("session_relink", { session, from, folder });
  }
}

/** A session's name. It is what the owner typed or pasted, so only ever text. */
export const titleOf = (entry: { title: string }): string =>
  entry.title === "" ? "New session" : visible(entry.title);

/** The sessions of one folder. */
export interface Group {
  /** The folder's path, or "home". */
  key: string;
  name: string;
  /** What starts a session there. */
  pick: Exclude<FolderPick, { kind: "new_worktree" }>;
  /** Whether no session can start there now. */
  missing: boolean;
  entries: SessionView[];
}

/**
 * What starts another session in the folder of this one: a worktree by its project and
 * name, a chosen project by its number, one in the projects folder by its name.
 */
export function pickOf({ kind, path, worktree, picked }: Folder): Group["pick"] {
  if (kind === "home") return { kind };
  if (worktree) return { kind: "worktree", ...worktree };
  if (picked !== undefined) return { kind: "picked", project: picked };
  return { kind, name: path.slice(path.lastIndexOf("/") + 1) };
}

/**
 * The project a folder belongs to; "" for Home, which no project's name is. A chosen
 * folder is its own, under a key with a slash, which no project's name has either.
 */
function projectOf(pick: Group["pick"]): string {
  if (pick.kind === "home") return "";
  if (pick.kind === "picked") return `/picked/${pick.project}`;
  return pick.kind === "worktree" ? pick.project : pick.name;
}

/**
 * The sessions by folder: Home, then the projects, each followed by its worktrees.
 * Otherwise the list's order: last use.
 */
export function groupsOf(list: readonly SessionView[]): Group[] {
  const groups = new Map<string, Group>();
  for (const entry of list) {
    const { kind, path, missing } = entry.folder;
    const key = kind === "home" ? kind : path;
    let group = groups.get(key);
    if (!group) {
      const name = folderLabel(entry.folder);
      // A new Home session is in today's home folder, also if an old one's is gone.
      group = { key, name, pick: pickOf(entry.folder), missing: kind === "project" && missing, entries: [] };
      groups.set(key, group);
    }
    group.entries.push(entry);
  }
  const all = [...groups.values()];
  const projects = [...new Set(["", ...all.map((group) => projectOf(group.pick))])];
  const placeOf = (group: Group) => projects.indexOf(projectOf(group.pick));
  const isWorktree = (group: Group) => Number(group.pick.kind === "worktree");
  return all.sort((one, other) => placeOf(one) - placeOf(other) || isWorktree(one) - isWorktree(other));
}

/** What else to know about a session; empty if nothing. */
export function noteOf(entry: SessionView, hasDraft: boolean): string {
  const notes: string[] = [];
  if (entry.folder.missing) notes.push(entry.folder.problem ? "Folder can't be used" : "Folder missing");
  if (entry.doing === "answering") notes.push("Answering");
  if (entry.doing === "asking") notes.push("Waits for permission");
  if (hasDraft) notes.push("Unsent text");
  return notes.join(" · ");
}
