// A stand-in for the backend of the sync control and the branch menu in tests,
// with made-up branches. It answers what a test tells it to and sends its event.
import { emit } from "@tauri-apps/api/event";
import { named } from "../../changes/fixtures/backend";
import { GitBackend } from "../../frame/fixtures/backend";
import type { ScreenView } from "../../frame/protocol";
import { type Branch, type Step, SYNC_EVENT, type SyncEvent, type SyncLook } from "../protocol";

export const syncOf = (step: Step, more: Partial<SyncLook> = {}): SyncLook => ({
  branch: named("topic"),
  commit: "c0ffee",
  step,
  theirs: null,
  asks_first: false,
  last_fetch: 1_767_000_000,
  force: null,
  promote: null,
  running: null,
  ...more,
});

export const branchOf = (name: string, more: Partial<Branch> = {}): Branch => ({
  name: named(name),
  is_remote: false,
  is_current: false,
  is_default: false,
  commit: "c0ffee",
  title: "Counts the moons",
  time: 1_767_000_000,
  upstream: null,
  open_in: null,
  points_to: null,
  ...more,
});

export class SyncBackend extends GitBackend {
  constructor(look: SyncLook, view: ScreenView) {
    super(view);
    this.now(look);
    this.replies.git_sync_fetch = () => null;
    this.replies.git_sync_stop = () => true;
    this.replies.git_branch_stop = () => true;
    this.replies.git_is_pushing = () => true;
    this.replies.git_pull_sending = () => null;
    this.replies.git_close_rook = () => null;
  }

  /** What every look finds from now on. */
  now(look: SyncLook): void {
    this.replies.git_sync_look = () => look;
  }

  /** What a command was called with, in order. */
  given(command: string): Record<string, unknown>[] {
    return this.calls.filter((call) => call.command === command).map((call) => call.args);
  }

  tell(event: SyncEvent): Promise<void> {
    return emit(SYNC_EVENT, event);
  }
}
