// The commit box of each repository. It lives outside the view, which goes away
// with every other repository, host or failed look: no draft, commit under way or
// note about what is staged may go with it. Closing Rook loses them.
import { invoke } from "@tauri-apps/api/core";
import { reasonOf } from "../../chat/protocol";
import type { Committed, ToCommit } from "./protocol";
import { committedWords } from "./words";

export class CommitBox {
  title = $state("");
  description = $state("");
  isRunning = $state(false);
  /** Whether the owner asked it to stop. */
  isStopping = $state(false);
  /** Why the last commit was not made, with all that hooks and Git said. */
  failure = $state("");
  /** What became of the last commit that was made. */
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
  async commit(look: number): Promise<void> {
    if (this.isRunning) return;
    this.isRunning = true;
    this.failure = "";
    this.done = "";
    const { title, description } = this;
    const end = this.beginOwn();
    let isMade = false;
    try {
      const made = await invoke<Committed>("git_commit", { repository: this.#repository, look, title, description });
      this.done = committedWords(made);
      this.title = "";
      this.description = "";
      this.stagedElsewhere = 0;
      isMade = true;
    } catch (error) {
      this.failure = reasonOf(error);
    }
    end(isMade);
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
