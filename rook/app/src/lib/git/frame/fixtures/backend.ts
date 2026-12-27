// A stand-in for the Git backend in tests, on Tauri's mockIPC, with made-up
// repositories. It answers what a test tells it to.
import { mockIPC } from "@tauri-apps/api/mocks";
import type { Host, Repository, ScreenView, Side } from "../protocol";

type Reply = (args: Record<string, unknown>) => unknown;

const sideOf = (more: Partial<Side> = {}): Side => ({
  listed: true,
  remote: null,
  access: "no_network",
  reason: "This repository is on neither Forgejo nor GitHub, and Rook pushes only to those.",
  ...more,
});

const repositoryOf = (name: string, more: Partial<Repository>): Repository => ({
  id: `id-${name}`,
  name,
  path: `/home/user/Documents/Projects/${name}`,
  is_worktree: false,
  kind: "this_pc",
  forgejo: sideOf(),
  github: sideOf(),
  origin_warning: null,
  to_confirm: null,
  ...more,
});

const MAY_WRITE = { access: "write", reason: null } as const;

export const MOONSEED = repositoryOf("Moonseed", {
  kind: "forgejo_first",
  forgejo: sideOf({ remote: "origin", ...MAY_WRITE }),
  github: sideOf({ remote: "github", access: "read_only", reason: "GitHub is only updated with `promote`." }),
});
/** On Forgejo, in a copy without a GitHub remote. */
export const PEBBLE = repositoryOf("Pebble Lab", {
  kind: "forgejo_first",
  forgejo: sideOf({ remote: "origin", ...MAY_WRITE }),
  github: sideOf({ reason: "This copy has no GitHub remote." }),
});
export const PLANET = repositoryOf("Paper Planet", {
  kind: "github_only",
  forgejo: sideOf({ listed: false, reason: "This repository is not on Forgejo." }),
  github: sideOf({ remote: "origin", access: "asks_first", reason: "Confirm once." }),
  to_confirm: "https://***@github.com/o/planet\nhttps://***@github.com/o/planet",
});
export const ORCHARD = repositoryOf("Night Orchard", {});
export const ELSEWHERE = repositoryOf("Third Host", { kind: "elsewhere" });
export const UNKNOWN = repositoryOf("Riddle", {
  kind: "unknown",
  forgejo: sideOf({ reason: "Rook cannot tell whether Forgejo has a copy." }),
  github: sideOf({ remote: "origin", access: "read_only", reason: "Rook cannot tell whether Forgejo has a copy." }),
});

export const screenOf = (
  repositories: Repository[],
  host: Host | null = null,
  chosen: Repository | null = null,
  forgejo: Partial<ScreenView["forgejo"]> = {},
): ScreenView => ({
  repositories,
  forgejo: { reached: true, problem: null, ...forgejo },
  last: { host, repository: chosen?.id ?? null },
});

export class GitBackend {
  calls: { command: string; args: Record<string, unknown> }[] = [];
  replies: Record<string, Reply> = { git_ask_forgejo: () => null, git_remember: () => null };

  constructor(view: ScreenView) {
    this.replies.git_look = () => view;
    // The views and the sync control go on waiting, unless a test is about them.
    this.replies.git_changes_look = () => new Promise(() => {});
    this.replies.git_history_look = () => new Promise(() => {});
    this.replies.git_pull_list = () => new Promise(() => {});
    this.replies.git_sync_look = () => new Promise(() => {});
    this.replies.git_merge_state = () => new Promise(() => {});
    mockIPC(
      (command, args) => {
        const given = (args ?? {}) as Record<string, unknown>;
        this.calls.push({ command, args: given });
        return this.replies[command]?.(given);
      },
      { shouldMockEvents: true },
    );
  }

  count(command: string): number {
    return this.calls.filter((call) => call.command === command).length;
  }

  /** The choices that were saved, in order. */
  get saved(): Record<string, unknown>[] {
    return this.calls.filter((call) => call.command === "git_remember").map((call) => call.args);
  }
}
