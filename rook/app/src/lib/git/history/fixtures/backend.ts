// A stand-in for the backend of the History view in tests, on Tauri's mockIPC,
// with made-up commits. It answers what a test tells it to and sends its event.
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import { named } from "../../changes/fixtures/backend";
import { CHANGES_EVENT, type CommittedDiff, type Content } from "../../changes/protocol";
import type { Commit, CommitFile, ListedCommit, Look } from "../protocol";

type Reply = (args: Record<string, unknown>) => unknown;

const PERSON = { name: "Robin Example", email: "robin@example.com" };
const TIME = 1_700_000_000;

/** A pushed commit with one parent. Its ID comes from its title. */
export const commitOf = (title: string, more: Partial<ListedCommit> = {}): ListedCommit => ({
  id: `id-${title}`,
  parents: ["parent"],
  author: PERSON,
  time: TIME,
  marks: [],
  is_cut_off: false,
  title,
  not_pushed: false,
  ...more,
});

/** `count` commits, from "<name> <from>" on. */
export const commitsFrom = (name: string, from: number, count: number): ListedCommit[] =>
  Array.from({ length: count }, (_, at) => commitOf(`${name} ${from + at}`));

export const historyOf = (commits: ListedCommit[], more: Partial<Look> = {}): Look => ({
  number: 1,
  branch: named("topic"),
  commits,
  more: false,
  not_pushed: {
    against: { kind: "branches", has_this: true },
    count: commits.filter((commit) => commit.not_pushed).length,
    more: false,
  },
  ...more,
});

export const fileOf = (name: string, more: Partial<CommitFile> = {}): CommitFile => ({
  path: named(name),
  from: null,
  kind: "modified",
  submodule: false,
  ...more,
});

/** What opening `listed` gives. */
export function openedOf(listed: ListedCommit, files: CommitFile[], more: Partial<Commit> = {}): Commit {
  const { not_pushed, ...entry } = listed;
  return {
    entry,
    not_pushed,
    committer: entry.author,
    committed: entry.time,
    message: `${entry.title}\n`,
    message_is_cut: false,
    files,
    total: files.length,
    ...more,
  };
}

export const committedDiffOf = (name: string, content: Content): CommittedDiff => ({
  path: named(name),
  from: null,
  old_mode: "100644",
  new_mode: "100644",
  content,
});

export class HistoryBackend {
  calls: { command: string; args: Record<string, unknown> }[] = [];
  replies: Record<string, Reply> = { git_changes_open: () => 77 };

  constructor(look: Look) {
    this.replies.git_history_look = () => look;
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
