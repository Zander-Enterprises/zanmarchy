// What one History view shows: the commits of what is checked out, page by page,
// and the chosen one with its files. It only reads. Every answer is checked
// against what is chosen by then, so a late one is never shown under another.
import { invoke } from "@tauri-apps/api/core";
import { reasonOf } from "../../chat/protocol";
import type { CommittedDiff } from "../changes/protocol";
import { nameOf } from "../changes/words";
import type { Host } from "../frame/protocol";
import { oneAtATime } from "../oneAtATime";
import { Watched } from "../watched.svelte";
import type { Commit, CommitFile, CommitsPage, ListedCommit, Look } from "./protocol";
import { changedWords, titleOf } from "./words";

/** Which commits a look lists, in one string. Marks, and names on them, can differ. */
export const historyKey = (look: Look) => `${look.branch?.id} ${look.commits[0]?.id}`;

const isSameHistory = (one: Look, other: Look) => historyKey(one) === historyKey(other);

export class History extends Watched {
  /** The repository and the host, as every command takes them. */
  readonly #place: { repository: string; host: Host };

  /** Null until the first look has come. */
  look = $state.raw<Look | null>(null);
  /** The commits of the look that were loaded so far. */
  commits = $state.raw<ListedCommit[]>([]);
  hasMore = $state(false);
  isLoading = $state(false);
  /** Why the next page did not come. */
  moreProblem = $state("");

  /** The chosen commit. */
  chosen = $state.raw<ListedCommit | null>(null);
  /** Null until it has come. */
  commit = $state.raw<Commit | null>(null);
  /** Whether the server lacks it, by the newest look. The list may not have it any more. */
  isNotPushed = $state(false);
  commitProblem = $state("");

  /** The chosen file of the commit. */
  file = $state.raw<CommitFile | null>(null);
  /** Undefined until it has come, null when Git finds no change in the file. */
  diff = $state.raw<CommittedDiff | null | undefined>(undefined);
  diffProblem = $state("");

  /** What changed by itself, or what a button did. */
  news = $state("");
  /** That something was opened, which can be seen but not heard. */
  opened = $state("");

  /** The page on its way. */
  #loading: Promise<void> | null = null;

  constructor(repository: string, host: Host) {
    super(repository);
    this.#place = { repository, host };
  }

  /** Looks again, by a look that starts after this call. */
  again = oneAtATime(() => this.#readLook());
  #readCommit = oneAtATime(() => this.#readChosen());
  #readDiff = oneAtATime(() => this.#readFile());

  /** Loads the next page. Calls made meanwhile wait for the same one. */
  more(): Promise<void> {
    if (!this.hasMore) return Promise.resolve();
    this.#loading ??= this.#readPage().finally(() => {
      this.#loading = null;
    });
    return this.#loading;
  }

  choose(commit: ListedCommit): Promise<void> {
    if (this.chosen?.id !== commit.id) {
      this.#clearChoice();
      this.chosen = commit;
    }
    this.news = "";
    return this.commit ? Promise.resolve() : this.#readCommit();
  }

  chooseFile(file: CommitFile): Promise<void> {
    if (this.file?.path.id !== file.path.id) {
      this.#clearFile();
      this.file = file;
    }
    this.news = "";
    return this.diff === undefined ? this.#readDiff() : Promise.resolve();
  }

  #clearChoice(): void {
    this.chosen = null;
    this.commit = null;
    this.commitProblem = "";
    this.opened = "";
    this.#clearFile();
  }

  #clearFile(): void {
    this.file = null;
    this.diff = undefined;
    this.diffProblem = "";
  }

  async #readLook(): Promise<void> {
    if (this.isClosed) return;
    try {
      const look = await invoke<Look>("git_history_look", { ...this.#place });
      // The same number means that nothing has changed: the loaded pages stay.
      if (look.number !== this.look?.number) this.#begin(look, await this.#beginningOf(look));
      this.problem = "";
    } catch (error) {
      this.problem = reasonOf(error);
    }
  }

  /** Its first page, or as many commits as are listed now if they are the same ones. */
  async #beginningOf(look: Look): Promise<CommitsPage> {
    let { commits, more } = look;
    const isShorter = () =>
      this.look !== null && isSameHistory(this.look, look) && commits.length < this.commits.length;
    while (!this.isClosed && more && isShorter()) {
      const page = await this.#pageAfter(commits.length, look.number);
      commits = [...commits, ...page.commits];
      more = page.more;
    }
    return { commits, more };
  }

  #pageAfter(after: number, look: number | undefined): Promise<CommitsPage> {
    return invoke<CommitsPage>("git_history_page", { ...this.#place, look, after });
  }

  /** Begins the list anew with this look. */
  #begin(look: Look, { commits, more }: CommitsPage): void {
    const before = this.look;
    this.look = look;
    this.commits = commits;
    this.hasMore = more;
    this.moreProblem = "";
    if (!before) return;
    if (!isSameHistory(before, look)) this.news = changedWords(before, look);
    if (!this.chosen) return;
    // It is read again for its mark.
    if (this.#isStillIn(look, before, this.chosen)) return void this.#readCommit();
    this.news += ` ${titleOf(this.chosen)} is closed, because it may not be part of this history.`;
    this.#clearChoice();
  }

  /** Whether a commit of the look before is for certain part of this one too. */
  #isStillIn(look: Look, before: Look, commit: ListedCommit): boolean {
    const newest = before.commits[0]?.id;
    // All that was in the history before comes after what was its newest commit.
    return look.commits.some(({ id }) => id === commit.id || id === newest);
  }

  async #readPage(): Promise<void> {
    const number = this.look?.number;
    this.isLoading = true;
    this.moreProblem = "";
    try {
      const page = await this.#pageAfter(this.commits.length, number);
      // Another look came meanwhile, and its list began anew.
      if (this.look?.number !== number) return;
      this.commits = [...this.commits, ...page.commits];
      this.hasMore = page.more;
    } catch (error) {
      if (this.look?.number !== number) return;
      this.moreProblem = reasonOf(error);
      // The history may have changed. Then the new look clears the problem.
      void this.again();
    } finally {
      this.isLoading = false;
    }
  }

  async #readChosen(): Promise<void> {
    const chosen = this.chosen;
    if (this.isClosed || !chosen) return;
    const isMeant = () => this.chosen?.id === chosen.id;
    this.commitProblem = "";
    try {
      const commit = await invoke<Commit>("git_history_commit", { ...this.#place, commit: chosen.id });
      if (!isMeant()) return;
      this.isNotPushed = commit.not_pushed;
      // Nothing else of a commit ever changes.
      if (this.commit) return;
      this.commit = commit;
      this.opened = `${titleOf(chosen)} is open below the list.`;
    } catch (error) {
      if (isMeant() && !this.commit) this.commitProblem = reasonOf(error);
    }
  }

  async #readFile(): Promise<void> {
    const { chosen, file } = this;
    if (this.isClosed || !chosen || !file) return;
    // Two commits can have changed the same file.
    const isMeant = () => this.chosen?.id === chosen.id && this.file?.path.id === file.path.id;
    this.diffProblem = "";
    try {
      const args = { ...this.#place, commit: chosen.id, file: file.path.id };
      const diff = await invoke<CommittedDiff | null>("git_history_diff", args);
      if (!isMeant()) return;
      this.diff = diff;
      this.opened = `${nameOf(file.path)} is open below the files.`;
    } catch (error) {
      if (isMeant()) this.diffProblem = reasonOf(error);
    }
  }
}
