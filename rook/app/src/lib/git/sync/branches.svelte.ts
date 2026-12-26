// The branches in the branch menu, and what the owner does with them. One action
// at a time; the backend refuses what isn't safe, in words.
import { invoke } from "@tauri-apps/api/core";
import { reasonOf } from "../../chat/protocol";
import type { Name } from "../changes/protocol";
import { nameOf } from "../changes/words";
import { gate } from "../atWork.svelte";
import { oneAtATime } from "../oneAtATime";
import type { Branch, Branches, Created, Deleted, Question, Switched } from "./protocol";
import { type Asked, problemOf, type Sync } from "./sync.svelte";
import { createdWords, type Outcome, switchedWords } from "./words";

export class BranchList {
  readonly sync: Sync;

  /** Null until they have come. */
  list = $state.raw<Branches | null>(null);
  problem = $state("");
  /** What runs, in words. */
  busy = $state("");
  /** It asks the servers, and can be stopped. */
  isAsking = $state(false);
  outcome = $state.raw<Outcome | null>(null);
  /** `outcome` is of the form for a new branch, and shown there. */
  isOfForm = $state(false);
  /** The question before a branch is deleted. */
  question = $state.raw<(Asked & { branch: Name }) | null>(null);

  constructor(sync: Sync) {
    this.sync = sync;
  }

  load = oneAtATime(async () => {
    try {
      this.list = await this.#invoke<Branches>("git_branches", { host: this.sync.host });
      this.problem = "";
    } catch (error) {
      this.problem = reasonOf(error);
    }
  });

  #invoke<Answer>(command: string, more: Record<string, unknown>): Promise<Answer> {
    return invoke<Answer>(command, { repository: this.sync.repository, ...more });
  }

  /** True if it was done. The control's new look then brings a new list. */
  async #run(busy: string, work: () => Promise<Outcome | null>): Promise<boolean> {
    if (this.busy) return false;
    this.busy = busy;
    this.outcome = null;
    this.isOfForm = false;
    let isDone = false;
    try {
      this.outcome = await work();
      isDone = true;
    } catch (error) {
      this.outcome = problemOf(error);
    }
    await this.sync.refresh();
    this.busy = "";
    this.isAsking = false;
    return isDone;
  }

  async switchTo({ name }: Branch): Promise<boolean> {
    if (this.busy || !(await gate.pass(this.sync.repository, "Switch branch"))) return false;
    return this.#run(`Switching to ${nameOf(name)}…`, async () =>
      switchedWords(name, await this.#invoke<Switched>("git_branch_switch", { branch: name.id })),
    );
  }

  /**
   * Makes a branch at the remote branch `start`, or at the current commit, and
   * switches to it. True if it exists, even if the switch was refused.
   */
  async create(name: string, start: Name | null): Promise<boolean> {
    if (this.busy || !(await gate.pass(this.sync.repository, "Create the branch and switch"))) return false;
    return this.#run("Creating the branch…", async () => {
      this.isOfForm = true;
      const created = await this.#invoke<Created>("git_branch_create", { name, start: start?.id ?? null });
      if ("switched" in created) return createdWords(name, created.switched);
      const { branch } = this.sync.look ?? {};
      const where = branch ? `You are still on ${nameOf(branch)}.` : "You are still on no branch.";
      return {
        ...problemOf(created.not_switched),
        done: `Created ${name}, but the switch to it was refused. ${where}`,
        later: "To switch to it later, choose it in the list above.",
      };
    });
  }

  /** Gets the facts for the question. That asks the servers, for up to 20 seconds. */
  async askDelete(branch: Name, isAgain = false): Promise<void> {
    if (this.busy) return;
    this.isAsking = true;
    const found: Question[] = [];
    await this.#run(`Asking the servers what they have of ${nameOf(branch)}. This can take 20 seconds…`, async () => {
      found.push(await this.#invoke<Question>("git_branch_ask_delete", { branch: branch.id }));
      return null;
    });
    // Only now, so that nothing of this holds up what the answer starts.
    if (found[0]) this.question = { ...found[0], isAgain, branch };
  }

  /** The owner's answer. If something has changed, it is asked again. */
  async answerDelete(isConfirmed: boolean): Promise<void> {
    const { question } = this;
    this.question = null;
    if (!isConfirmed || !question) return;
    const { branch, token } = question;
    await this.#run(`Deleting ${nameOf(branch)}…`, async () => {
      const deleted = await this.#invoke<Deleted>("git_branch_delete", { branch: branch.id, token });
      return { isProblem: false, text: `Deleted ${nameOf(branch)}. ${deleted.about}`, note: deleted.bring_back };
    });
    if (this.outcome?.kind === "ask_again") await this.askDelete(branch, true);
  }

  async stopAsking(): Promise<void> {
    try {
      await this.#invoke("git_branch_stop", {});
    } catch (error) {
      this.outcome = problemOf(error);
    }
  }
}
