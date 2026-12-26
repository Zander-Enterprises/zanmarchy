// What the Git backend sends for stashes, as docs/rook-git.md (G8) has it.
// Titles and file names come from the owner's files, so they are only shown as text.

import type { CommittedDiff, Copied, Name } from "../changes/protocol";

/** A stash, known by the commit Git made for it. */
export interface Stash {
  commit: string;
  /** Such as `On main: my name`. */
  title: string;
  /** In seconds since 1970, or null when Git can't read the date. */
  time: number | null;
}

export interface StashFile {
  path: Name;
  /** The old name, for a renamed file. */
  from: Name | null;
  kind: string;
  submodule: boolean;
}

export interface StashCommit {
  entry: { id: string };
  files: StashFile[];
  total: number;
}

export interface Contents {
  changed: StashCommit;
  /** Files that were new when the stash was made. */
  new: StashCommit | null;
}

/** What came of putting all changes aside. */
export interface PutResult {
  stash: Stash;
  /** Files the stash can't give back exactly, with their copy in the Trash. */
  copies: Copied[];
  /** Files only the owner could open, which a restore makes readable for others. */
  private: Name[];
  /** Files that stayed behind although the stash is there. */
  stayed: string[];
  /** Why what was staged still shows as staged, or null. */
  still_staged: string | null;
}

export interface Restored {
  /** Files to settle. Empty when everything came back. */
  conflicts: Name[];
  /** New files of the stash that did not come back. */
  missing: Name[];
  /** What was staged is staged again. If not, it came back unstaged. */
  staged_again: boolean;
}

export interface Deleted {
  commit: string;
  /** The command that brings the stash back, until Git cleans up. */
  bring_back: string;
}

export type StashDiff = CommittedDiff;
