// What the backend sends the pull request page, as docs/rook-git.md (G10, G11)
// has it.
import type { HostTrouble } from "../frame/HostProblem.svelte";

/** Sent when an opening or a merge has ended, however it went. */
export const PULLS_EVENT = "rook://git-pulls";

/** What is on its way to a host now. */
export type Sending = "merge" | "opening";

/** Another's text, with what reorders it written out. */
export interface Text {
  text: string;
  /** The rest was left out. */
  cut: boolean;
}

export interface List<Item> {
  items: Item[];
  /** False: there may be more than Rook read. */
  whole: boolean;
}

export interface Pull {
  number: number;
  title: Text;
  description: Text;
  author: Text | null;
  source: Text;
  from_fork: boolean;
  target: Text;
  head: string | null;
  state: "open" | "closed" | "merged";
  draft: boolean;
  /** What the host says now. Null: not open, or it has not said. */
  mergeable: boolean | null;
  /** Its page on the host. */
  page: string | null;
}

export type CheckState = "passed" | "failed" | "running" | "skipped";
export type Overall = CheckState | "none_reported" | "unknown";

export interface Check {
  name: Text;
  state: CheckState;
  /** The host's own word for it. */
  word: string;
}

export interface Checks {
  commit: string;
  overall: Overall;
  checks: List<Check>;
}

export interface Commit {
  id: string;
  title: Text;
  author: Text | null;
}

export type Method = "merge" | "squash" | "rebase" | "rebase_merge" | "fast_forward";

/** Why a host gave no answer. */
export interface Failure {
  kind: HostTrouble;
  why: string;
}

/** An answer, or why the host gave none. */
export type Asked<Answer> = Answer | { problem: Failure };

export interface Listing {
  open: List<Pull>;
  closed: List<Pull>;
}

export interface PullView {
  pull: Pull;
  /** Why Rook would not merge it as it is. */
  hurdle: string | null;
  commits: List<Commit> | null;
  commits_problem: string | null;
  checks: Checks | null;
  checks_problem: string | null;
}

export interface MergeQuestion {
  pull: Pull;
  into_default: boolean;
  methods: Method[];
  /** Null: the owner has to choose one, and ask again. */
  method: Method | null;
  checks: Checks | null;
  deletes_branch: boolean;
  /** In lines, for the dialog as it is. */
  description: string;
  token: string | null;
}

export type Merged = { state: "merged" | "unknown"; message: string };

export type Opened = { state: "opened" | "existing"; pull: Pull } | { state: "unknown"; message: string };

/** What the owner wants to open. The IDs are those of the look and the branch list. */
export interface Wanted {
  branch: string;
  commit: string;
  target: string;
  title: string;
  description: string;
}
