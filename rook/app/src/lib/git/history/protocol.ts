// What the Git backend sends the History view, as docs/rook-git.md (G15) has it.
// Titles, messages and names are strangers' text, so they are only ever shown as text.
import type { Change, Name, Person } from "../changes/protocol";

/** A name for a commit. */
export type Mark =
  /** What is checked out. */
  | { kind: "head" }
  | { kind: "local" | "remote" | "tag"; name: Name };

export interface Entry {
  id: string;
  /** More than one for a merge, none for the first commit. */
  parents: string[];
  author: Person;
  /** In seconds since 1970. Null when Git can't read it. */
  time: number | null;
  marks: Mark[];
  /** This copy of the repository ends here, although the history goes on. */
  is_cut_off: boolean;
  title: string;
}

export interface ListedCommit extends Entry {
  not_pushed: boolean;
}

export interface CommitsPage {
  commits: ListedCommit[];
  /** There are older ones. */
  more: boolean;
}

/** What tells whether a commit is pushed, as of the last fetch or push. */
export type Against =
  /** All of the server's branches that this copy knows; whether one has the current one's name. */
  | { kind: "branches"; has_this: boolean }
  /** Rook can't tell, so nothing is marked. */
  | { kind: "nothing"; why: string };

/** The newest commits of what is checked out. */
export interface Look extends CommitsPage {
  /** What the commands take, to go on with exactly this history. */
  number: number;
  /** Null when no branch is checked out. */
  branch: Name | null;
  /** Null without commits. `more`: there are more than `count`, which are not marked. */
  not_pushed: { against: Against; count: number; more: boolean } | null;
}

export interface CommitFile extends Pick<Change, "path" | "from" | "submodule"> {
  kind: NonNullable<Change["staged"]>;
}

export interface Commit {
  entry: Entry;
  /** By the newest look. */
  not_pushed: boolean;
  /** Who put it into the history, when that is not the author. */
  committer: Person;
  committed: number | null;
  /** All of it, the title included. */
  message: string;
  message_is_cut: boolean;
  /** Compared with its first parent. Cut off when there are very many. */
  files: CommitFile[];
  /** How many there are. */
  total: number;
}
