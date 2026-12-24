// A stand-in for the backend of the pull request page in tests, with made-up pull
// requests and branches.
import { emit } from "@tauri-apps/api/event";
import { CHANGES_EVENT } from "../../changes/protocol";
import { named } from "../../changes/fixtures/backend";
import type { ScreenView } from "../../frame/protocol";
import { branchOf, SyncBackend, syncOf } from "../../sync/fixtures/backend";
import type { SyncLook } from "../../sync/protocol";
import { type Check, type Checks, type Listing, type MergeQuestion, type Pull, PULLS_EVENT, type PullView } from "../protocol";

export const HEAD = "a".repeat(40);

export const textOfAnother = (text: string) => ({ text, cut: false });

export const pullOf = (number: number, more: Partial<Pull> = {}): Pull => ({
  number,
  title: textOfAnother(`Counts moon ${number}`),
  description: textOfAnother("Why it counts moons."),
  author: textOfAnother("Moon Counter"),
  source: textOfAnother("topic"),
  from_fork: false,
  target: textOfAnother("main"),
  head: HEAD,
  state: "open",
  draft: false,
  mergeable: true,
  page: `https://forge.example.com/someone/moonseed/pulls/${number}`,
  ...more,
});

export const listOf = (open: Pull[], closed: Pull[] = []): Listing => ({
  open: { items: open, whole: true },
  closed: { items: closed, whole: true },
});

export const checkOf = (name: string, state: Check["state"]): Check => ({
  name: textOfAnother(name),
  state,
  word: state,
});

export const checksOf = (overall: Checks["overall"], items: Check[] = []): Checks => ({
  commit: HEAD,
  overall,
  checks: { items, whole: true },
});

export const viewOf = (pull: Pull, more: Partial<PullView> = {}): PullView => ({
  pull,
  hurdle: null,
  commits: { items: [{ id: HEAD, title: textOfAnother("Count the moons"), author: null }], whole: true },
  commits_problem: null,
  checks: checksOf("passed", [checkOf("build", "passed")]),
  checks_problem: null,
  ...more,
});

export const questionOf = (pull: Pull, more: Partial<MergeQuestion> = {}): MergeQuestion => ({
  pull,
  into_default: true,
  methods: ["merge", "squash"],
  method: "squash",
  checks: checksOf("passed"),
  deletes_branch: false,
  description: `Merge pull request #${pull.number} of someone/moonseed on Forgejo.\nBranch: “topic” → “main”\nCommit: aaaaaaaaaaaa`,
  token: "token-1",
  ...more,
});

export class PullsBackend extends SyncBackend {
  constructor(view: ScreenView, pulls: Pull[] = [pullOf(7)], look: SyncLook = syncOf({ kind: "nothing_to_do" })) {
    super(look, view);
    this.#checkedOut("topic");
    this.replies.git_changes_open = () => 1;
    this.replies.git_changes_close = () => null;
    this.replies.git_pull_list = () => listOf(pulls);
    this.replies.git_pull_checks = () => checksOf("passed", [checkOf("build", "passed")]);
    this.replies.git_pull_show = ({ number }) => viewOf(pulls.find((pull) => pull.number === number) ?? pullOf(9));
    this.replies.git_pull_merge_ask = ({ number }) => questionOf(pulls.find((pull) => pull.number === number) as Pull);
    this.replies.git_pull_merge = () => ({ state: "merged", message: "Pull request #7 is merged." });
    this.replies.git_pull_browse = () => null;
  }

  #checkedOut(current: string): void {
    this.replies.git_branches = () => ({
      branches: [
        branchOf(current, { is_current: true, title: "Count the moons" }),
        branchOf("origin/main", { is_remote: true, is_default: true }),
        branchOf("origin/release", { is_remote: true }),
      ],
      more: false,
    });
  }

  /** Another branch is checked out, and the watched repository says that it changed. */
  switchTo(branch: string, repository: string): Promise<void> {
    this.#checkedOut(branch);
    this.now(syncOf({ kind: "nothing_to_do" }, { branch: named(branch) }));
    return emit(CHANGES_EVENT, { repository });
  }

  /** An opening or a merge has ended. */
  ended(): Promise<void> {
    return emit(PULLS_EVENT);
  }
}
