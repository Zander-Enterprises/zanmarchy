// What the sync control shows for one repository on one host: the next step, what
// is running and what came of it. The backend decides the step, and decides again
// at every action what is allowed.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { SvelteMap } from "svelte/reactivity";
import { kindOf, reasonOf } from "../../chat/protocol";
import { CHANGES_EVENT, type Name } from "../changes/protocol";
import { nameOf } from "../changes/words";
import type { Host } from "../frame/protocol";
import { gate } from "../atWork.svelte";
import { oneAtATime } from "../oneAtATime";
import {
  type Doing,
  type Progress,
  type Pulled,
  type Pushed,
  type Question,
  type Shown,
  SYNC_EVENT,
  type SyncEvent,
  type SyncLook,
} from "./protocol";
import { type Outcome, pulledWords, pushedWords } from "./words";

export interface Moving {
  host: Host;
  doing: Doing;
  can_stop: boolean;
  progress: Progress | null;
}

/** A question to the owner. `isAgain`: something changed since the last one. */
export type Asked = Question & { isAgain: boolean };

export const problemOf = (error: unknown): Outcome => {
  const kind = kindOf(error);
  // The owner's own Stop is no fault.
  return { isProblem: kind !== "stopped", kind, text: reasonOf(error) };
};

/**
 * What came of the newest action, by host and repository. It lives outside the
 * control, which goes away with every other page, host or repository, while a
 * push can fail minutes later. What a control has shown is dropped when it
 * closes, so only an unseen result comes back. Closing Rook loses it.
 */
export const outcomes = new SvelteMap<string, Outcome>();

/** For an answer that would need a question, when the owner is not there to ask. */
const UNASKED: Outcome = {
  isProblem: true,
  text: "Nothing was pulled, pushed or replaced, because Rook had a question for you after you had left. Press the button again.",
};

export class Sync {
  readonly repository: string;
  readonly host: Host;
  /** The place of this control's outcome in `outcomes`. */
  readonly #place: string;

  /** Null until the first look has come. */
  look = $state.raw<SyncLook | null>(null);
  /** Why the newest look failed. `look` is then an older one. */
  problem = $state("");
  /** What runs in this repository, also on the other host. */
  moving = $state.raw<Moving | null>(null);
  isStopping = $state(false);
  /** The question before a force-push, or before the pull of what was `shown`. */
  question = $state.raw<(Asked & { shown: Shown | null }) | null>(null);
  /** The push that waits for the answer to the GitHub-only question. */
  unconfirmed = $state.raw<Shown | null>(null);

  /** The action that runs was started here. */
  #isOwn = false;
  #isClosed = false;
  #unlisten: UnlistenFn[] = [];

  constructor(repository: string, host: Host) {
    this.repository = repository;
    this.host = host;
    this.#place = `${host} ${repository}`;
  }

  get outcome(): Outcome | null {
    return outcomes.get(this.#place) ?? null;
  }

  set outcome(outcome: Outcome | null) {
    if (outcome) outcomes.set(this.#place, outcome);
    else outcomes.delete(this.#place);
  }

  /** Reads the state again, by a look that starts after this call. */
  refresh = oneAtATime(() => this.#read());

  /** Looks, and then fetches once if nothing is known of the server yet. */
  async open(): Promise<void> {
    try {
      await this.#listenTo<SyncEvent>(SYNC_EVENT, (event) => this.#receive(event));
      await this.#listenTo<{ repository: string }>(CHANGES_EVENT, ({ repository }) => {
        if (repository === this.repository) void this.refresh();
      });
    } catch (error) {
      // Without events it still works, but shows no progress.
      this.outcome = problemOf(error);
    }
    await this.refresh();
    // A fetch would clear why a pull or push failed, which has not been read yet.
    const failed = this.outcome?.isProblem ? this.outcome.doing : undefined;
    const isUnread = failed !== undefined && failed !== "fetch";
    if (!this.#isClosed && this.look?.step.kind === "fetch" && !isUnread) await this.fetch();
  }

  close(): void {
    // Without a look, nothing was on screen yet.
    if (this.look) this.outcome = null;
    this.#isClosed = true;
    for (const unlisten of this.#unlisten) unlisten();
  }

  async #listenTo<Payload>(name: string, receive: (payload: Payload) => void): Promise<void> {
    const unlisten = await listen<Payload>(name, ({ payload }) => receive(payload));
    if (this.#isClosed) return unlisten();
    this.#unlisten.push(unlisten);
  }

  #receive({ repository, host, doing, can_stop, progress }: SyncEvent): void {
    if (repository !== this.repository) return;
    if (doing) this.moving = { host, doing, can_stop, progress };
    else if (!this.#isOwn) void this.refresh();
  }

  async #read(): Promise<void> {
    if (this.#isClosed) return;
    try {
      const look = await invoke<SyncLook>("git_sync_look", { repository: this.repository, host: this.host });
      this.look = look;
      this.problem = "";
      if (this.#isOwn) return;
      this.moving = look.running && { ...look.running, progress: this.moving?.progress ?? null };
    } catch (error) {
      this.problem = reasonOf(error);
      if (!this.#isOwn) this.moving = null;
    }
    if (!this.moving) this.isStopping = false;
  }

  /**
   * Runs one action at a time. What runs stays shown until the next step is known.
   * True if it failed with the kind `toAsk`: the caller then asks the owner.
   */
  async #run(doing: Doing, work: () => Promise<Outcome | null>, toAsk = ""): Promise<boolean> {
    if (this.moving || this.#isClosed) return false;
    this.moving = { host: this.host, doing, can_stop: true, progress: null };
    this.isStopping = false;
    this.outcome = null;
    this.#isOwn = true;
    const branch = this.look?.branch;
    let mustAsk = false;
    try {
      this.#report(doing, branch, await work());
    } catch (error) {
      mustAsk = kindOf(error) === toAsk;
      if (!mustAsk) this.#report(doing, branch, problemOf(error));
    }
    this.#isOwn = false;
    await this.refresh();
    if (mustAsk && this.#isClosed) this.#report(doing, branch, UNASKED);
    return mustAsk && !this.#isClosed;
  }

  /**
   * Keeps what came of an action. After `close()` the next control shows it, so
   * it names its branch: another one can be checked out by then.
   */
  #report(doing: Doing, branch: Name | null | undefined, outcome: Outcome | null): void {
    if (!this.#isClosed) this.outcome = outcome && { ...outcome, doing };
    else if (outcome) {
      const about = branch && doing !== "fetch" ? `On branch ${nameOf(branch)}: ` : "";
      this.outcome = { ...outcome, doing, text: about + outcome.text };
    }
  }

  /** The branch and commit of the look that the buttons are for. */
  #shown(): Shown {
    return { branch: this.look?.branch?.id ?? "", commit: this.look?.commit ?? "" };
  }

  /** An answer can come when something else runs by then. Says so. */
  #isBusy(): boolean {
    if (this.moving) this.outcome = { isProblem: true, text: "Something else runs in this repository now, so nothing was done." };
    return this.moving !== null;
  }

  #invoke<Answer>(command: string, more: Record<string, unknown> = {}): Promise<Answer> {
    return invoke<Answer>(command, { repository: this.repository, host: this.host, ...more });
  }

  start(doing: Exclude<Doing, "ask">): Promise<void> {
    if (doing === "fetch") return this.fetch();
    return doing === "pull" ? this.pull() : this.push();
  }

  async fetch(): Promise<void> {
    await this.#run("fetch", async () => {
      await this.#invoke("git_sync_fetch");
      return null;
    });
  }

  async pull(): Promise<void> {
    if (this.moving) return;
    const shown = this.#shown();
    if (await gate.pass(this.repository, "Pull")) await this.#pull(shown);
  }

  /** The backend wants a yes, with its `token`, when Forgejo gives it no answer. */
  async #pull(shown: Shown, token?: string): Promise<void> {
    const work = async () => pulledWords(await this.#invoke<Pulled>("git_sync_pull", { ...shown, token }), this.host);
    if (await this.#run("pull", work, "ask_again")) await this.#ask(shown, token !== undefined);
  }

  async push(): Promise<void> {
    if (this.moving) return;
    if (this.look?.asks_first) this.unconfirmed = this.#shown();
    else await this.#push(this.#shown());
  }

  async #push(shown: Shown): Promise<void> {
    const work = async () => pushedWords(await this.#invoke<Pushed>("git_sync_push", { ...shown }), this.host);
    // Set only now, so that nothing of this holds up what the answer starts.
    if (await this.#run("push", work, "confirm_github_only")) this.unconfirmed = shown;
  }

  /** The owner's answer to the GitHub-only question. */
  async answerGitHubOnly(isConfirmed: boolean): Promise<void> {
    const shown = this.unconfirmed;
    this.unconfirmed = null;
    if (!isConfirmed || !shown) return this.refresh();
    if (!this.#isBusy()) await this.#push(shown);
  }

  /** The repositories have nothing to ask about any more, although the look had. */
  async noGitHubOnlyQuestion(): Promise<void> {
    this.unconfirmed = null;
    await this.refresh();
    this.outcome = {
      isProblem: true,
      text: "Nothing was pushed: Rook wanted to ask you whether this repository is only on GitHub, but what it knows of that has changed. Look at the next step again.",
    };
  }

  /** Gets the facts for a question: before a pull of what was `shown`, or before a force-push. */
  async #ask(shown: Shown | null, isAgain: boolean): Promise<void> {
    const found: Question[] = [];
    await this.#run("ask", async () => {
      const command = shown ? "git_sync_ask_pull" : "git_sync_ask_force";
      found.push(await this.#invoke<Question>(command, { ...shown }));
      return null;
    });
    if (!found[0]) return;
    if (this.#isClosed) return this.#report(shown ? "pull" : "push", this.look?.branch, UNASKED);
    // Only now, so that nothing of this holds up what the answer starts.
    this.question = { ...found[0], isAgain, shown };
  }

  askForce(): Promise<void> {
    return this.#ask(null, false);
  }

  /** The owner's answer to `question`. If something has changed, it is asked again. */
  async answer(isConfirmed: boolean): Promise<void> {
    const { question } = this;
    this.question = null;
    if (!isConfirmed || !question || this.#isBusy()) return;
    const { shown, token } = question;
    await (shown ? this.#pull(shown, token) : this.#forcePush(token));
  }

  async #forcePush(token: string): Promise<void> {
    const work = async () => pushedWords(await this.#invoke<Pushed>("git_sync_force_push", { token }), this.host);
    if (await this.#run("push", work, "ask_again")) await this.#ask(null, true);
  }

  /** Stops what runs in this repository, on whichever host. */
  async stop(): Promise<void> {
    this.isStopping = true;
    try {
      this.isStopping = await invoke<boolean>("git_sync_stop", { repository: this.repository });
    } catch (error) {
      this.isStopping = false;
      this.outcome = problemOf(error);
    }
  }
}
