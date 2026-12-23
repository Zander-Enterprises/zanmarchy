// What the backend sends the sync control and the branch menu, as
// docs/rook-git.md (G14) has it. The step and what may be pushed are worked out
// there; nothing here works them out again.
import type { Name } from "../changes/protocol";
import type { Host } from "../frame/protocol";

/** Progress of a fetch, pull or push, and its end. */
export const SYNC_EVENT = "rook://git-sync";

/** Sent to all windows when Rook should close during a push, which it then doesn't. */
export const CLOSING_EVENT = "rook://git-closing";

/** "ask": it gets the facts for a question, and changes nothing. */
export type Doing = "fetch" | "pull" | "push" | "ask";

export interface Progress {
  part: "preparing" | "receiving" | "sending" | "finishing";
  percent: number | null;
}

export interface SyncEvent {
  repository: string;
  host: Host;
  /** Null once it has ended. */
  doing: Doing | null;
  /** False while a pull replaces files. */
  can_stop: boolean;
  progress: Progress | null;
}

export type Step =
  | { kind: "no_server"; reason: string }
  | { kind: "no_commits" }
  /** Such as "merge" or "rebase". */
  | { kind: "unfinished"; operation: string }
  | { kind: "no_branch" }
  /** Look at the server first; no count is known. */
  | { kind: "fetch" }
  | { kind: "nothing_to_do" }
  /** Null when the server has no branch of this name yet. */
  | { kind: "push"; commits: number | null }
  | { kind: "pull"; commits: number }
  /** `no_push`: why the push rule says no, also once they are merged. */
  | { kind: "both_sides"; here: number; there: number; no_push: string | null }
  | { kind: "not_allowed"; reason: string };

export interface Promote {
  branch: Name | null;
  /** Both hosts were fetched since Rook started. */
  is_fetched: boolean;
  /** Null before that, and when one of the two has no such branch. */
  between: { only_forgejo: number; only_github: number } | null;
  /** In seconds since 1970. */
  forgejo_fetch: number | null;
  github_fetch: number | null;
  /** To run on the server. */
  command: string | null;
}

export interface SyncLook {
  branch: Name | null;
  commit: string | null;
  step: Step;
  /** With "both_sides": the command that merges the server's branch. */
  merge: string | null;
  /** The push starts with the GitHub-only question. */
  asks_first: boolean;
  last_fetch: number | null;
  /** Only after the server refused a normal push of just this commit. */
  force: { never: string | null } | null;
  promote: Promote | null;
  running: { host: Host; doing: Doing; can_stop: boolean } | null;
}

/** What a pull or push was pressed for. The backend does it only if that is still so. */
export interface Shown {
  /** The branch's ID. */
  branch: string;
  commit: string;
}

/** What a switch or a pull left to say. */
export interface Switched {
  note: string | null;
  /** Files that are not as on the branch. */
  differ: Name[];
}

/** A new branch exists either way. */
export type Created = { switched: Switched } | { not_switched: { kind: string; message: string } };

export type Pulled = "nothing_new" | { moved: { commits: number; files: Switched } };

export interface Pushed {
  branch: Name;
  now_follows: boolean;
  note: string | null;
}

export interface Question {
  /** What is lost, in the backend's words. */
  description: string;
  token: string;
  /** How many commits. */
  lost: number;
}

export interface Branch {
  name: Name;
  is_remote: boolean;
  is_current: boolean;
  is_default: boolean;
  commit: string;
  title: string;
  time: number | null;
  upstream: {
    name: Name;
    standing: { known: { ahead: number; behind: number } } | "gone" | "not_known";
  } | null;
  /** Another working folder that has it open. */
  open_in: Name | null;
  points_to: Name | null;
}

export interface Branches {
  branches: Branch[];
  more: boolean;
}

export interface Deleted {
  commit: string;
  /** The command that makes the branch again, and what to say with it. */
  bring_back: string;
  about: string;
}
