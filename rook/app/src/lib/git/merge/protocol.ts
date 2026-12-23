// What the Git backend sends the merge view, as docs/rook-git.md (G18) has it.
import type { Conflict, Name, Person } from "../changes/protocol";
import type { Question, Switched } from "../sync/protocol";

/** One of the two sides of a merge. */
export interface Side {
  /** Null when no branch is at this commit any more. */
  branch: Name | null;
  commit: string;
}

export interface InConflict {
  path: Name;
  conflict: Conflict;
  /** Whether each side has the file. Keeping a side that has not removes it. */
  in_ours: boolean;
  in_theirs: boolean;
  submodule: boolean;
}

export interface Merging {
  ours: Side;
  theirs: Side;
  by_rook: boolean;
  /** Still in conflict. */
  files: InConflict[];
  more: boolean;
  /** Git's message for the merge commit. */
  message: string;
}

export interface MergeState {
  now: "nothing" | "several_branches" | { merging: Merging } | { other: string };
  /** What the finish command takes, once nothing is in conflict. */
  finish: number | null;
  refused: string | null;
}

/** The two commits of the merge a step is meant for. */
export interface Sides {
  ours: string;
  theirs: string;
}

export type Keep = "ours" | "theirs";

export interface MergeLook {
  /** What the commands take, to merge only what was shown. */
  number: number;
  into: Name;
  from_shown: string;
  commits: number;
  outcome: "nothing_new" | "forward" | "clean" | { conflicts: Name[] };
  is_default: boolean;
  incoming: { commits: { id: string; title: string; author: Person }[]; more: boolean };
}

export type Merged =
  | "nothing_new"
  | { done: { commits: number; is_forward: boolean; files: Switched; undo: string } }
  | { stopped: { conflicts: Name[]; note: string } };

export interface KeepQuestion {
  /** The kept side does not have the file, so it goes. */
  goes: boolean;
  question: Question;
}

/** Why a file may not be settled, and the question about it. */
export interface Doubt {
  number: number;
  message: string;
}

export interface Copied {
  path: Name;
  copy: Name;
}

export interface Kept {
  copies: Copied[];
}

export interface Aborted {
  files: Name[];
  copies: Copied[];
  stashed: boolean;
}
