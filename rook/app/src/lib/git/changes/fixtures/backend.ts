// A stand-in for the backend of the Changes view in tests, on Tauri's mockIPC,
// with made-up files. It answers what a test tells it to and sends its event.
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import {
  type Change,
  CHANGES_EVENT,
  type Content,
  type Diff,
  type FileView,
  type Hunk,
  type Line,
  type Look,
  type Name,
  type ToCommit,
} from "../protocol";

type Reply = (args: Record<string, unknown>) => unknown;

export const named = (shown: string): Name => ({ shown, id: `file-${shown}` });

/** A changed file, not staged. */
export const changeOf = (name: string, more: Partial<Change> = {}): Change => ({
  path: named(name),
  from: null,
  staged: null,
  unstaged: "modified",
  conflict: null,
  submodule: false,
  ...more,
});

const PERSON = { name: "Robin Example", email: "robin@example.com" };

/** `files` counts what `changes` say is staged, unless `more` has its own. */
export const lookOf = (changes: Change[], more: Partial<Look> = {}, commit: Partial<ToCommit> = {}): Look => ({
  number: 1,
  status: {
    branch: named("topic"),
    commit: "c0ffee",
    upstream: null,
    operation: null,
    changes,
    total: changes.length,
  },
  to_commit: {
    branch: named("topic"),
    commit: "c0ffee",
    files: changes.filter((change) => change.staged).length,
    author: PERSON,
    committer: PERSON,
    staged: changes.map((change) => `${change.path.id} ${change.staged}`).sort().join(),
    ...commit,
  },
  refused: null,
  on_default_branch: false,
  ...more,
});

/** Lines from texts such as "+new", "-old" and " same". */
export function linesFrom(texts: string[]): Line[] {
  let [old, now] = [0, 0];
  return texts.map((text) => {
    const kind = text.startsWith("+") ? "added" : text.startsWith("-") ? "removed" : "context";
    if (kind !== "added") old++;
    if (kind !== "removed") now++;
    return {
      kind,
      old: kind === "added" ? null : old,
      new: kind === "removed" ? null : now,
      text: text.slice(1),
      windows_ending: false,
      no_newline: false,
    };
  });
}

export const hunkFrom = (texts: string[]): Hunk => {
  const lines = linesFrom(texts);
  const count = (without: Line["kind"]) => lines.filter((line) => line.kind !== without).length;
  return { old_start: 1, old_lines: count("added"), new_start: 1, new_lines: count("removed"), lines, cut: false };
};

export const textOf = (...hunks: string[][]): Content => ({ kind: "text", hunks: hunks.map(hunkFrom), cut: false });

export const diffOf = (name: string, content: Content, more: Partial<Diff> = {}): Diff => ({
  path: named(name),
  from: null,
  area: "unstaged",
  old_mode: "100644",
  new_mode: "100644",
  content,
  no_file: null,
  no_lines: null,
  ...more,
});

/** The view of a file with these sides. */
export const fileOf = (number: number, unstaged: Diff | null, staged: Diff | null = null): FileView => {
  const name = (unstaged ?? staged)?.path.shown ?? "";
  return {
    number,
    change: changeOf(name, { unstaged: unstaged && "modified", staged: staged && "modified" }),
    unstaged,
    staged: staged && { ...staged, area: "staged" },
  };
};

export class ChangesBackend {
  calls: { command: string; args: Record<string, unknown> }[] = [];
  replies: Record<string, Reply> = {
    git_changes_open: () => 77,
    git_changes_stage_all: () => [],
    git_commit: () => ({ commit: "abcdef0123456789", changed_by_hook: false, note: null }),
    git_commit_stop: () => true,
  };

  constructor(look: Look) {
    this.replies.git_changes_look = () => look;
    mockIPC(
      (command, args) => {
        const given = (args ?? {}) as Record<string, unknown>;
        this.calls.push({ command, args: given });
        return this.replies[command]?.(given);
      },
      { shouldMockEvents: true },
    );
  }

  /** What a command was called with, in order. */
  given(command: string): Record<string, unknown>[] {
    return this.calls.filter((call) => call.command === command).map((call) => call.args);
  }

  /** The backend says that something may have changed. */
  tell(repository: string): Promise<void> {
    return emit(CHANGES_EVENT, { repository });
  }
}
