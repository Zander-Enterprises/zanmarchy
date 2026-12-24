// The commit box of each repository. It lives outside the view, which goes away
// with every other repository, host or failed look: no draft, commit under way or
// note about what is staged may go with it. Closing Rook loses them.
import { invoke } from "@tauri-apps/api/core";
import { reasonOf } from "../../chat/protocol";
import { visible } from "../../chat/text";
import type { Question } from "../sync/protocol";
import type { Committed, LastCommit, ToCommit } from "./protocol";
import { amendedWords, committedWords } from "./words";

/** The new message of the last commit, while the owner writes it. */
export interface Amending {
  /** The commit whose message it began with. */
  commit: string;
  title: string;
  description: string;
}

export class CommitBox {
  title = $state("");
  description = $state("");
  amending = $state<Amending | null>(null);
  isRunning = $state(false);
  /** Says what runs, while something does. */
  doing = $state("");
  /** A commit and an amend run hooks, and can be stopped. */
  canStop = $state(false);
  /** Whether the owner asked it to stop. */
  isStopping = $state(false);
  /** Why the last commit, amend or undo was not done, with all that hooks and Git said. */
  failure = $state("");
  /** Whether that was an amend, which the amend form tells and not the commit box. */
  isAmendFailure = $state(false);
  /** What became of the last one that was done. */
  done = $state("");
  /** How often something else changed what is staged since the owner said they looked. */
  stagedElsewhere = $state(0);

  readonly #repository: string;
  /** What the last look that could tell found staged; null before the first. */
  #staged: string | null = null;
  /** How many of Rook's own actions that change it are running. */
  #running = 0;
  /** Goes up when one begins or ends, to know the looks that overlap it. */
  #turn = 0;
  /** An own action is done, and the next look shows what it left staged. */
  #isOwnDue = false;

  constructor(repository: string) {
    this.#repository = repository;
  }

  /** Commits what the look with this number showed as staged. */
  commit(look: number): Promise<void> {
    const { title, description } = this;
    return this.#run("Committing…", true, async () => {
      const made = await invoke<Committed>("git_commit", { repository: this.#repository, look, title, description });
      this.title = "";
      this.description = "";
      this.stagedElsewhere = 0;
      return committedWords(made);
    });
  }

  /** The question before `amend` or `undo`, or null with the reason in `failure`. */
  async ask(look: number, what: "amend" | "undo"): Promise<Question | null> {
    this.failure = "";
    this.isAmendFailure = what === "amend";
    const message = what === "amend" ? this.#newMessage() : {};
    try {
      return await invoke<Question>(`git_${what}_ask`, { repository: this.#repository, look, ...message });
    } catch (error) {
      this.failure = reasonOf(error);
      return null;
    }
  }

  /** Replaces the last commit, with the message in `amending`, after a yes. */
  amend(look: number, token: string, last: LastCommit): Promise<void> {
    const args = { repository: this.#repository, look, ...this.#newMessage(), token };
    const work = async () => {
      const made = await invoke<Committed>("git_amend", args);
      this.amending = null;
      this.stagedElsewhere = 0;
      return amendedWords(made, last.way_back);
    };
    return this.#run("Amending…", true, work, true);
  }

  /** Leaves the amend form, and drops what it said went wrong. */
  stopAmending(): void {
    this.amending = null;
    if (this.isAmendFailure) this.failure = "";
  }

  /** Takes the last commit off, after a yes. Its message comes back into an empty box. */
  undo(look: number, token: string, last: LastCommit): Promise<void> {
    return this.#run("Undoing…", false, async () => {
      await invoke("git_undo", { repository: this.#repository, look, token });
      // What the owner has typed since stays.
      if (this.title === "" && this.description === "") {
        this.title = last.title;
        this.description = last.description;
      }
      return `Undid the commit “${visible(last.title)}”. What it changed is staged.\n${visible(last.way_back)}`;
    });
  }

  #newMessage(): { title: string; description: string } {
    return { title: this.amending?.title ?? "", description: this.amending?.description ?? "" };
  }

  /** One at a time. `work` returns what to say once it is done. */
  async #run(doing: string, canStop: boolean, work: () => Promise<string>, isAmend = false): Promise<void> {
    if (this.isRunning) return;
    this.isRunning = true;
    this.doing = doing;
    this.canStop = canStop;
    this.failure = "";
    this.isAmendFailure = isAmend;
    this.done = "";
    const end = this.beginOwn();
    let isDone = false;
    try {
      this.done = await work();
      isDone = true;
    } catch (error) {
      this.failure = reasonOf(error);
    }
    end(isDone);
    this.isRunning = false;
    this.isStopping = false;
  }

  /**
   * One of Rook's own actions begins to change what is staged. Call what it returns
   * at the end, with whether the change is known to be Rook's.
   */
  beginOwn(): (isOwn: boolean) => void {
    this.#running++;
    this.#turn++;
    return (isOwn) => {
      this.#running--;
      this.#turn++;
      if (isOwn) this.#isOwnDue = true;
    };
  }

  /** Call this when a look begins, and what it returns with what a commit would hold. */
  beginLook(): (found: ToCommit | null) => void {
    const turn = this.#turn;
    return (found) => {
      // It may show what was there before, during or after an own action.
      if (this.#running > 0 || turn !== this.#turn) return;
      // While nothing can be committed, what was staged before stays the measure.
      if (found === null) return;
      const isChanged = this.#staged !== null && this.#staged !== found.staged;
      // With nothing staged there is nothing left to look at.
      if (found.files === 0) this.stagedElsewhere = 0;
      else if (isChanged && !this.#isOwnDue) this.stagedElsewhere++;
      this.#staged = found.staged;
      this.#isOwnDue = false;
    };
  }

  async stop(): Promise<void> {
    if (!this.isRunning || this.isStopping) return;
    this.isStopping = true;
    try {
      const isAsked = await invoke<boolean>("git_commit_stop", { repository: this.#repository });
      // It has not begun yet, or has just ended. The owner can press again.
      if (!isAsked) this.isStopping = false;
    } catch {
      this.isStopping = false;
    }
  }
}

const boxes = new Map<string, CommitBox>();

/** The one box of the repository with this ID. */
export function boxOf(repository: string): CommitBox {
  const box = boxes.get(repository) ?? new CommitBox(repository);
  boxes.set(repository, box);
  return box;
}
