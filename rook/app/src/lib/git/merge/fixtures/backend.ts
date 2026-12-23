// A stand-in for the backend of the merge view in tests, with made-up branches
// and files.
import { named } from "../../changes/fixtures/backend";
import { MOONSEED, screenOf } from "../../frame/fixtures/backend";
import { branchOf, SyncBackend, syncOf } from "../../sync/fixtures/backend";
import type { SyncLook } from "../../sync/protocol";
import type { InConflict, Merging, MergeLook, MergeState } from "../protocol";

export const OURS = "a".repeat(40);
export const THEIRS = "b".repeat(40);
/** What every step on the unfinished merge sends. */
export const SIDES = { ours: OURS, theirs: THEIRS };

export const lookOf = (more: Partial<MergeLook> = {}): MergeLook => ({
  number: 1,
  into: named("topic"),
  from_shown: "sprout",
  commits: 2,
  outcome: "clean",
  is_default: false,
  incoming: {
    commits: [{ id: "c1", title: "Names the craters", author: { name: "Robin Example", email: "robin@example.com" } }],
    more: true,
  },
  ...more,
});

export const fileOf = (name: string, more: Partial<InConflict> = {}): InConflict => ({
  path: named(name),
  conflict: "both_modified",
  in_ours: true,
  in_theirs: true,
  submodule: false,
  ...more,
});

export const mergingOf = (files: InConflict[], more: Partial<Merging> = {}): Merging => ({
  ours: { branch: named("topic"), commit: OURS },
  theirs: { branch: named("sprout"), commit: THEIRS },
  by_rook: true,
  files,
  more: false,
  message: "Merge branch 'sprout'\n\nNames the craters.",
  ...more,
});

export const NOTHING: MergeState = { now: "nothing", finish: null, refused: null };

export const stateOf = (merging: Merging, more: Partial<MergeState> = {}): MergeState => ({
  now: { merging },
  finish: null,
  refused: null,
  ...more,
});

export class MergeBackend extends SyncBackend {
  constructor(state: MergeState, look: SyncLook = syncOf({ kind: "nothing_to_do" })) {
    super(look, screenOf([MOONSEED], "forgejo", MOONSEED));
    this.state(state);
    const branches = [
      branchOf("topic", { is_current: true }),
      branchOf("sprout"),
      branchOf("origin/topic", { is_remote: true }),
    ];
    this.replies.git_branches = () => ({ branches, more: false });
    // A finish needs no question unless a test says so.
    this.replies.git_merge_ask_finish = () => null;
  }

  /** What every look at the merge finds from now on. */
  state(state: MergeState): void {
    this.replies.git_merge_state = () => state;
  }
}
