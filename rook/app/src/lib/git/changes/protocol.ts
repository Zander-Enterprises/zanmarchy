// What the Git backend sends the Changes view, as docs/rook-git.md (G13) has it.
// Names and lines come from the owner's files, so they are only ever shown as text.

export const CHANGES_EVENT = "rook://git-changes";

/** A file or branch: `shown` is for reading only, `id` is what the commands take. */
export interface Name {
  shown: string;
  id: string;
}

export type Area = "staged" | "unstaged";
export type Kind = "added" | "modified" | "deleted" | "renamed" | "type_changed" | "untracked";
export type Conflict =
  | "both_modified"
  | "both_added"
  | "both_deleted"
  | "added_by_us"
  | "added_by_them"
  | "deleted_by_us"
  | "deleted_by_them";

export interface Change {
  path: Name;
  /** The old name, for the side that is "renamed". */
  from: Name | null;
  staged: Kind | null;
  unstaged: Kind | null;
  /** A file in conflict is neither staged nor unstaged. */
  conflict: Conflict | null;
  submodule: boolean;
}

export interface Status {
  /** Null when the repository is not on any branch. */
  branch: Name | null;
  commit: string | null;
  /** For fetch, pull and push (#108). */
  upstream: { name: Name; distance: { ahead: number; behind: number } | null } | null;
  operation: "merge" | "rebase" | "apply_patches" | "cherry_pick" | "revert" | "bisect" | null;
  /** Cut off when there are very many. */
  changes: Change[];
  /** How many there are. */
  total: number;
}

export interface Person {
  name: string;
  email: string;
}

export interface ToCommit {
  branch: Name | null;
  commit: string | null;
  /** How many files are staged; a renamed one counts twice. */
  files: number;
  author: Person;
  committer: Person;
  /** Stands for the exact content of all that is staged. */
  staged: string;
}

/** The last commit, which Amend and Undo are about. */
export interface LastCommit {
  commit: string;
  /** The branch it ends; null on no branch. */
  branch: Name | null;
  title: string;
  /** The message below the title. */
  description: string;
  /** Why it can't be amended or undone, or null. */
  off: string | null;
  /** Why it can't be amended, or null. Set whenever `off` is. */
  amend_off: string | null;
  /** How to get this commit back after an amend or undo. */
  way_back: string;
}

export interface Look {
  /** What the commands take, to act only on what was shown. */
  number: number;
  status: Status;
  to_commit: ToCommit | null;
  /** Why nothing can be committed now, if `to_commit` is null. */
  refused: string | null;
  on_default_branch: boolean;
  /** Null before the first commit. */
  last: LastCommit | null;
}

export interface Line {
  kind: "context" | "added" | "removed";
  old: number | null;
  new: number | null;
  text: string;
  windows_ending: boolean;
  /** The file ends here, without a line break. */
  no_newline: boolean;
}

export interface Hunk {
  old_start: number;
  old_lines: number;
  new_start: number;
  new_lines: number;
  lines: Line[];
  cut: boolean;
}

interface Sizes {
  old: number | null;
  new: number | null;
}

export type Content =
  | { kind: "text"; hunks: Hunk[]; cut: boolean }
  /** A file Git has no other side for. Its lines count as hunk 0. */
  | { kind: "raw_text"; lines: Line[]; cut: boolean }
  | ({ kind: "binary" | "image" | "too_large" | "lfs" } & Sizes)
  | { kind: "submodule"; old: string | null; new: string | null };

/** What a commit changed in one file; for showing only. */
export interface CommittedDiff {
  path: Name;
  from: Name | null;
  old_mode: string | null;
  new_mode: string | null;
  content: Content;
}

export interface Diff extends CommittedDiff {
  area: Area;
  /** Why it can't be staged or unstaged as a whole. */
  no_file: string | null;
  /** Why no hunk or line of it can be. */
  no_lines: string | null;
}

export interface FileView {
  number: number;
  change: Change;
  unstaged: Diff | null;
  staged: Diff | null;
}

export interface LineAt {
  hunk: number;
  line: number;
}

export type Pick = { kind: "file" } | { kind: "hunk"; hunk: number } | { kind: "lines"; lines: LineAt[] };

/** What the owner chose to discard, sent with the question and with the yes. */
export interface DiscardTarget {
  /** The number of the open file. Null for one from the list. */
  shown: number | null;
  file: string;
  area: Area;
  pick: Pick;
}

export interface DiscardFile {
  path: Name;
  /** Git has no version of it, so only the Trash copy can bring it back. */
  never_in_git: boolean;
  /** The whole file goes, not only some of its lines. */
  goes: boolean;
}

/** What the owner is asked before a discard. `files` is all of them. */
export interface DiscardQuestionView {
  description: string;
  token: string;
  files: DiscardFile[];
  /** How many changed lines a whole file loses; null otherwise, and without lines. */
  lines: number | null;
}

/** A copy of a file that is in the Trash. */
export interface Copied {
  path: Name;
  copy: Name;
}

export interface Discarded {
  files: Name[];
  copies: Copied[];
}

export interface Committed {
  commit: string | null;
  /** The commit holds something else than what was shown. */
  changed_by_hook: boolean;
  note: string | null;
}
