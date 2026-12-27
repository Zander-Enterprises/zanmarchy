// What the Git backend sends the frame, as docs/rook-git.md (G12) has it. The
// kinds, accesses and reasons are the backend's push rule; nothing here works
// them out again.

export type Host = "forgejo" | "github";

export type Kind = "forgejo_first" | "github_only" | "this_pc" | "elsewhere" | "unknown";

/** What one host's side can do with a repository, by what is known now. */
export type Access = "write" | "asks_first" | "read_only" | "no_network";

export interface Side {
  /** Whether the repository is listed under this host. */
  listed: boolean;
  /** The remote this side uses. */
  remote: string | null;
  access: Access;
  /** Why it isn't "write". Null too while Forgejo was never reached. */
  reason: string | null;
}

export interface Repository {
  /** What the commands take. */
  id: string;
  name: string;
  path: string;
  /** A chat's worktree, which the page offers to remove. */
  is_worktree: boolean;
  kind: Kind;
  forgejo: Side;
  github: Side;
  /** `origin` leads to GitHub: what to do. */
  origin_warning: string | null;
  /** What the GitHub-only question is about: the addresses, one per line. */
  to_confirm: string | null;
}

/** What the owner is asked before a chat's worktree is removed. */
export interface AskedToRemove {
  token: string;
  project: string;
  name: string;
  branch: string;
  /** The last commit's title. */
  title: string;
  /** The first ignored files and folders, which are deleted. */
  ignored: string[];
  more: number;
}

/** Which worktree a removal is of: its repository's ID, its project and its name. */
export interface Worktree {
  id: string;
  project: string;
  name: string;
}

export interface RemovedWorktree {
  /** The ID of the project's own repository. */
  repository: string;
  /** The branch, which stays. */
  branch: string;
}

export type Trouble =
  | "not_asked"
  | "not_installed"
  | "not_set_up"
  | "not_signed_in"
  | "no_answer"
  | "bad_answer"
  | "stopped"
  | "not_saved";

export interface ScreenView {
  repositories: Repository[];
  forgejo: {
    /** Whether Rook has ever reached it. */
    reached: boolean;
    problem: { kind: Trouble; why: string } | null;
  };
  /** What the screen showed last. */
  last: { host: Host | null; repository: string | null };
}
