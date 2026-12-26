// The merge of one repository: what is half finished, and the owner's steps on it.
// Every step names what it was shown, and the backend refuses it once that has
// changed. Only one step runs at a time.
import { invoke } from "@tauri-apps/api/core";
import { kindOf, reasonOf } from "../../chat/protocol";
import type { ButtonForm } from "../../components/Button.svelte";
import type { Committed, Name } from "../changes/protocol";
import { committedWords, nameOf } from "../changes/words";
import { gate } from "../atWork.svelte";
import { oneAtATime } from "../oneAtATime";
import type { Question } from "../sync/protocol";
import { type Asked, problemOf, type Sync } from "../sync/sync.svelte";
import type { Outcome } from "../sync/words";
import type {
  Aborted,
  Doubt,
  InConflict,
  Keep,
  KeepQuestion,
  Kept,
  Merged,
  MergeLook,
  Merging,
  MergeState,
  Sides,
} from "./protocol";
import { abortedWords, branchKey, mergedWords, sideName } from "./words";

/** A question before a step, and what a yes does. */
export interface Asking {
  title: string;
  yes: string;
  form: ButtonForm;
  question: Asked;
  confirm: () => Promise<void>;
}

/** The message of the commit that finishes a merge. */
export interface Message {
  title: string;
  description: string;
}

/** One press of "Finish the merge". */
interface Finishing {
  /** The merge it was pressed on. */
  sides: Sides;
  message: Message;
  /** Runs once the commit is made. */
  onMade: () => void;
}

const sidesOf = ({ ours, theirs }: Merging): Sides => ({ ours: ours.commit, theirs: theirs.commit });

const isMergeOf = (merge: Merging | null, { ours, theirs }: Sides) =>
  merge?.ours.commit === ours && merge.theirs.commit === theirs;

export class Merge {
  readonly sync: Sync;

  /** Null until the first answer has come. */
  state = $state.raw<MergeState | null>(null);
  /** Why the newest look at the merge failed. */
  problem = $state("");
  /** What runs, in words. */
  busy = $state("");
  asking = $state.raw<Asking | null>(null);
  /** The dialog is open, on this choice of branch, with `note` to say first. */
  choosing = $state.raw<{ chosen: string; note: string } | null>(null);

  #isClosed = false;

  constructor(sync: Sync) {
    this.sync = sync;
  }

  /** The unfinished merge. */
  get merging(): Merging | null {
    const now = this.state?.now;
    return typeof now === "object" && "merging" in now ? now.merging : null;
  }

  /** Reads the state again, by a look that starts after this call. */
  refresh = oneAtATime(async () => {
    if (this.#isClosed) return;
    try {
      this.state = await this.#invoke<MergeState>("git_merge_state");
      this.problem = "";
    } catch (error) {
      this.problem = reasonOf(error);
    }
  });

  close(): void {
    this.#isClosed = true;
  }

  /** Opens the dialog, on this server's branch if one is given. */
  choose(from: Name | null): void {
    if (this.busy) return;
    this.choosing = { chosen: from ? branchKey(true, from) : "", note: "" };
  }

  #invoke<Answer>(command: string, more: Record<string, unknown> = {}): Promise<Answer> {
    return invoke<Answer>(command, { repository: this.sync.repository, ...more });
  }

  /**
   * Runs one step, and then looks again, however it ended. What came of it is
   * shown with what came of the sync control's actions. Returns the kind of the
   * problem, if it failed with one.
   */
  async #run(busy: string, work: () => Promise<Outcome | null>): Promise<unknown> {
    if (this.#isClosed) return;
    if (this.busy || this.sync.moving) {
      this.sync.outcome = { isProblem: true, text: "Something else runs in this repository now, so nothing was done." };
      return;
    }
    this.busy = busy;
    this.sync.outcome = null;
    let kind: unknown;
    try {
      this.sync.outcome = await work();
    } catch (error) {
      kind = kindOf(error);
      this.sync.outcome = problemOf(error);
    }
    await Promise.all([this.sync.refresh(), this.refresh()]);
    this.busy = "";
    return kind;
  }

  /** The owner's answer to `asking`. */
  async answer(isConfirmed: boolean): Promise<void> {
    const { asking } = this;
    this.asking = null;
    if (isConfirmed) await asking?.confirm();
  }

  #ask(asking: Asking): void {
    if (!this.#isClosed) this.asking = asking;
  }

  /** Does the merge shown in the dialog, which was on `chosen`. Into the default branch it asks first. */
  async start(look: MergeLook, chosen: string): Promise<void> {
    if (!look.is_default) return this.#merge(look, chosen, null);
    let asked: Question | null | undefined;
    await this.#run("Getting the facts for a question…", async () => {
      asked = await this.#invoke<Question | null>("git_merge_ask", { look: look.number });
      return null;
    });
    if (asked === undefined) return;
    if (asked === null) return this.#merge(look, chosen, null);
    const into = nameOf(look.into);
    const { token } = asked;
    this.#ask({
      title: `Merge into ${into}, the default branch?`,
      yes: `Merge into ${into}`,
      form: "secondary",
      question: { ...asked, isAgain: false },
      confirm: () => this.#merge(look, chosen, token),
    });
  }

  /**
   * A start that is refused because it needs a new yes is never tried again with
   * the same look, whose facts are old: the dialog opens anew, says why, and
   * looks again. Any other refusal is only shown.
   */
  async #merge(look: MergeLook, chosen: string, token: string | null): Promise<void> {
    const kind = await this.#run("Merging…", async () =>
      mergedWords(look, await this.#invoke<Merged>("git_merge_start", { look: look.number, token })),
    );
    if (kind !== "ask_again" || this.#isClosed) return;
    const changed =
      token === null
        ? `${nameOf(look.into)} is now the default branch, or may be it, so Rook has to ask first`
        : "what you were asked about has changed, or the question was too old";
    const note = `Nothing was merged: ${changed}. Check what Rook says now, and merge again.`;
    this.sync.outcome = { isProblem: true, text: note };
    this.choosing = { chosen, note };
  }

  /** Asks before one side's version of a file is kept. */
  async askKeep(file: InConflict, side: Keep, isAgain = false): Promise<void> {
    const merge = this.merging;
    if (!merge) return;
    const step = { sides: sidesOf(merge), file: file.path.id, side };
    const name = nameOf(file.path);
    const on = sideName(merge[side]);
    let asked: KeepQuestion | undefined;
    await this.#run("Getting the facts for a question…", async () => {
      asked = await this.#invoke<KeepQuestion>("git_merge_ask_keep", step);
      return null;
    });
    if (!asked) return;
    const { goes, question } = asked;
    this.#ask({
      title: goes ? `Delete ${name}, as on ${on}?` : `Keep only ${on}'s version of ${name}?`,
      yes: goes ? "Delete the file" : "Keep that version",
      form: "danger",
      question: { ...question, isAgain },
      confirm: async () => {
        const kind = await this.#run(`Settling ${name}…`, async () => {
          const { copies } = await this.#invoke<Kept>("git_merge_keep", { ...step, token: question.token });
          const trashed = copies.map((one) => ` As it was, it is in the Trash: ${nameOf(one.copy)}`).join("");
          return { isProblem: false, text: `${name} is settled as on ${on}.${trashed}` };
        });
        if (kind === "ask_again") await this.askKeep(file, side, true);
      },
    });
  }

  /**
   * Marks a file as settled. When the backend has a doubt it asks, and a yes
   * sends the doubt's number as `accepted`.
   */
  async settle(file: InConflict, accepted: number | null = null, sides?: Sides): Promise<void> {
    const merge = this.merging;
    if (!merge) return;
    const step = { sides: sides ?? sidesOf(merge), file: file.path.id };
    const name = nameOf(file.path);
    let doubt: Doubt | null = null;
    await this.#run(`Marking ${name} as settled…`, async () => {
      doubt = await this.#invoke<Doubt | null>("git_merge_settle", { ...step, accepted });
      return doubt ? null : { isProblem: false, text: `Marked ${name} as settled.` };
    });
    if (!doubt) return;
    const { number, message } = doubt;
    this.#ask({
      title: `Mark ${name} as settled anyway?`,
      yes: "Mark as settled",
      form: "secondary",
      question: { description: message, token: `${number}`, lost: 0, isAgain: accepted !== null },
      confirm: () => this.settle(file, number, step.sides),
    });
  }

  /** Opens a file in the owner's editor. */
  async open(file: InConflict): Promise<void> {
    const merge = this.merging;
    if (!merge) return;
    const step = { sides: sidesOf(merge), file: file.path.id };
    const name = nameOf(file.path);
    await this.#run(`Opening ${name}…`, async () => {
      await this.#invoke("git_merge_open", step);
      return { isProblem: false, text: `Opened ${name} in your editor. Save it there, then press Mark as settled.` };
    });
  }

  /** Aborts, after a question if anything could be lost. */
  async abort(isAgain = false): Promise<void> {
    const merge = this.merging;
    if (!merge) return;
    const sides = sidesOf(merge);
    let asked: Question | null | undefined;
    await this.#run("Looking at what an abort would do…", async () => {
      asked = await this.#invoke<Question | null>("git_merge_ask_abort", { sides });
      return null;
    });
    if (asked === undefined) return;
    if (asked === null) {
      if (!isAgain) {
        if (await gate.pass(this.sync.repository, "Abort the merge")) await this.#abort(sides, null);
        return;
      }
      this.sync.outcome = { isProblem: true, text: "Something changed, so nothing was done. Press Abort again." };
      return;
    }
    const { token } = asked;
    this.#ask({
      title: "Abort the merge?",
      yes: "Abort the merge",
      form: "danger",
      question: { ...asked, isAgain },
      confirm: () => this.#abort(sides, token),
    });
  }

  async #abort(sides: Sides, token: string | null): Promise<void> {
    const kind = await this.#run("Aborting the merge…", async () =>
      abortedWords(await this.#invoke<Aborted>("git_merge_abort", { sides, token })),
    );
    if (kind === "ask_again") await this.abort(true);
  }

  /**
   * Commits the settled merge, after a question if nobody has been asked about
   * it yet. `onMade` runs once the commit is made.
   */
  async finish(message: Message, onMade: () => void): Promise<void> {
    const merge = this.merging;
    if (merge) await this.#askFinish({ sides: sidesOf(merge), message, onMade });
  }

  /** `isAgain`: the backend has refused this press once. */
  async #askFinish(press: Finishing, isAgain = false): Promise<void> {
    const merge = this.merging;
    // The message was written for one merge, and never goes on another.
    if (!merge || !isMergeOf(merge, press.sides)) {
      this.sync.outcome = { isProblem: true, text: "Something changed, so nothing was done." };
      return;
    }
    const finish = this.state?.finish ?? null;
    if (finish === null) return;
    let asked: Question | null | undefined;
    await this.#run("Looking at what finishing would do…", async () => {
      asked = await this.#invoke<Question | null>("git_merge_ask_finish", { finish });
      return null;
    });
    if (asked === undefined) return;
    if (asked === null) {
      if (!isAgain) {
        if (await gate.pass(this.sync.repository, "Finish the merge")) await this.#finish(press, finish, null);
        return;
      }
      this.sync.outcome = { isProblem: true, text: "Something changed, so nothing was done. Press Finish the merge again." };
      return;
    }
    const { token } = asked;
    const into = sideName(merge.ours);
    this.#ask({
      title: `Finish the merge into ${into}, the default branch?`,
      yes: `Finish the merge into ${into}`,
      form: "secondary",
      question: { ...asked, isAgain },
      confirm: () => this.#finish(press, finish, token),
    });
  }

  async #finish(press: Finishing, finish: number, token: string | null): Promise<void> {
    const kind = await this.#run("Finishing the merge…", async () => {
      const made = await this.#invoke<Committed>("git_merge_finish", { finish, ...press.message, token });
      press.onMade();
      return { isProblem: false, text: committedWords(made) };
    });
    if (kind === "ask_again") await this.#askFinish(press, true);
  }
}
