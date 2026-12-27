// What one Changes view shows: the changed files of its repository, and both
// sides of the chosen one. Every action goes by the number of what was shown, so
// the backend can refuse it when something has changed since.
import { invoke } from "@tauri-apps/api/core";
import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { kindOf, reasonOf } from "../../chat/protocol";
import { gate } from "../atWork.svelte";
import { oneAtATime } from "../oneAtATime";
import { Watched } from "../watched.svelte";
import { boxOf, type CommitBox } from "./commit.svelte";
import type { Area, DiscardQuestionView, DiscardTarget, Discarded, FileView, LastCommit, Look, Name, Pick } from "./protocol";
import {
  allStagedWords,
  allUnstagedWords,
  AREAS,
  busyWords,
  canStage,
  canUnstage,
  CLEAR_SEARCH,
  discardedWords,
  doneWords,
  nameOf,
} from "./words";

/** A discard the owner has to answer. */
export interface AskingDiscard {
  target: DiscardTarget;
  question: DiscardQuestionView;
  /** Something changed since the question before. */
  isAgain: boolean;
}

/** How diffs are shown, for every file and repository. */
export const display = $state({ isSplit: false });

/** How many files the last look of each repository found, for the tab. */
export const changeCounts = new SvelteMap<string, number>();

export class Changes extends Watched {
  /** Stays when this view goes. */
  readonly box: CommitBox;

  /** Null until the first look has come. */
  look = $state.raw<Look | null>(null);
  /** The changed files by name, so that staging one doesn't move it. */
  readonly listed = $derived(
    [...(this.look?.status.changes ?? [])].sort((a, b) =>
      a.path.shown < b.path.shown ? -1 : a.path.shown > b.path.shown ? 1 : 0,
    ),
  );
  /** What the owner searches the list for. */
  search = $state("");
  readonly found = $derived.by(() => {
    const wanted = this.search.trim().toLowerCase();
    return this.listed.filter((one) => nameOf(one.path).toLowerCase().includes(wanted));
  });
  /** The search hides some of the files. */
  readonly isNarrowed = $derived(this.found.length < this.listed.length);

  /** The chosen file. */
  chosen = $state.raw<Name | null>(null);
  /** Null until its lines have come. */
  file = $state.raw<FileView | null>(null);
  fileProblem = $state("");
  /** The discard question on the page, or null. */
  discard = $state.raw<AskingDiscard | null>(null);
  /** The marked lines of its two sides, by `keyOf`. */
  readonly marks: Record<Area, SvelteSet<string>> = { unstaged: new SvelteSet(), staged: new SvelteSet() };

  /** Why the last actions were not done. */
  refusals = $state.raw<string[]>([]);
  /** What the last action did, or what changed by itself. */
  news = $state("");
  /** That a file was opened, which can be seen but not heard. */
  opened = $state("");
  /** That marks were lost when another file was opened. */
  unmarked = $state("");

  /** The staging under way and what waits for it, each by what it does to what. */
  readonly #actions = new Set<string>();
  /** A discard question is on its way from the backend. */
  #isAskingDiscard = false;
  /** Ends with the last of them. */
  #last: Promise<void> = Promise.resolve();

  /** Files Rook seems to have left behind. */
  leftovers = $state.raw<Name[]>([]);
  leftoversProblem = $state("");
  /** There is no answer yet, or a change that can leave one behind has failed since. */
  #isLeftoversDue = true;
  /** The asking under way. It holds the repository, so Rook's actions wait for it. */
  #finding: Promise<void> = Promise.resolve();

  constructor(repository: string) {
    super(repository);
    this.box = boxOf(repository);
  }

  /** Reads everything again, by a look that starts after this call. */
  again = oneAtATime(async () => {
    await this.#readLook();
    await this.#readFile();
    // Not waited for: it reads ignored folders too, which can be slow.
    if (this.#isLeftoversDue) this.#finding = this.#findLeftovers();
  });

  #readLook = oneAtATime(() => this.#readStatus());
  #readFile = oneAtATime(() => this.#readChosen());
  #findLeftovers = oneAtATime(() => this.#readLeftovers());

  choose(name: Name): Promise<void> {
    if (this.chosen?.id !== name.id) this.#clearMessages();
    return this.#open(name);
  }

  #clearMessages(): void {
    this.refusals = [];
    this.news = "";
    this.opened = "";
    this.unmarked = "";
  }

  #clearMarks(): void {
    this.marks.unstaged.clear();
    this.marks.staged.clear();
  }

  #open(name: Name): Promise<void> {
    if (this.chosen?.id !== name.id) {
      if (this.chosen && this.marks.unstaged.size + this.marks.staged.size > 0) {
        this.unmarked = `The marks in ${nameOf(this.chosen)} are gone, because another file was opened.`;
      }
      this.#clearMarks();
      this.chosen = name;
      this.file = null;
      this.fileProblem = "";
    }
    return this.#readFile();
  }

  /**
   * Stages or unstages what was picked of the file as it is shown. It never waits
   * for another action, which could change what the picked lines are.
   */
  stage(area: Area, pick: Pick): Promise<void> {
    const { file } = this;
    if (!file || this.#isBusyFor(AREAS[area].verb)) return Promise.resolve();
    return this.#inLine("shown", null, () => this.#send(file, area, pick));
  }

  /** Stages or unstages a whole file, which is opened first if it isn't. */
  stageFile(name: Name, area: Area): Promise<void> {
    const shown = this.chosen?.id === name.id ? this.file : null;
    return this.#inLine(`${area} ${name.id}`, name, async () => {
      // An action before this one can have opened its file, and `shown` is old then.
      if (shown) this.#refuseIfOvertaken(name, area);
      await this.#send(shown ?? (await this.#opened(name, area)), area, { kind: "file" });
    });
  }

  /** Stages every file in the list, by the list and the open file as they are shown. */
  stageAll(): Promise<void> {
    if (!this.look || this.#isBusyFor("Stage all")) return Promise.resolve();
    const args = { repository: this.repository, look: this.look.number, shown: this.file?.number ?? null };
    const taken = this.listed.filter(canStage);
    return this.#inLine("all", null, async () => {
      // The search can have been typed since the press.
      if (this.isNarrowed) throw new Error(`Nothing was staged, because a search hides some files now. ${CLEAR_SEARCH}`);
      this.news = allStagedWords(taken, await invoke<Name[]>("git_changes_stage_all", args));
    });
  }

  /** Unstages every file in the list, by the list and the open file as shown. */
  unstageAll(): Promise<void> {
    if (!this.look || this.#isBusyFor("Unstage all")) return Promise.resolve();
    const args = { repository: this.repository, look: this.look.number, shown: this.file?.number ?? null };
    const taken = this.listed.filter(canUnstage);
    return this.#inLine("unstage all", null, async () => {
      if (this.isNarrowed) throw new Error(`Nothing was unstaged, because a search hides some files now. Clear the search to unstage all files.`);
      this.news = allUnstagedWords(taken, await invoke<Name[]>("git_changes_unstage_all", args));
    });
  }

  /**
   * Asks before discarding a side of a file or the open one. A whole file from
   * the list is named; from the diff the open file is used.
   */
  askDiscard(area: Area, pick: Pick, file: string | null = null, isAgain = false): Promise<void> {
    const id = file ?? this.chosen?.id ?? "";
    if (id === "" || this.#isAskingDiscard || this.#isBusyFor("Discard")) return Promise.resolve();
    // A file changed since the question is read again, so the new question is
    // about what is there now.
    const shown = isAgain || this.chosen?.id !== id ? null : (this.file?.number ?? null);
    const target: DiscardTarget = { shown, file: id, area, pick };
    this.#isAskingDiscard = true;
    return invoke<DiscardQuestionView>("git_changes_discard_ask", { repository: this.repository, target })
      .then((question) => {
        this.#clearMessages();
        this.discard = { target, question, isAgain };
      })
      .catch((error) => this.#refuse(reasonOf(error)))
      .finally(() => {
        this.#isAskingDiscard = false;
      });
  }

  /** Discards what the question was about, if the owner said yes. */
  answerDiscard(isConfirmed: boolean): Promise<void> {
    const asked = this.discard;
    this.discard = null;
    if (!asked || !isConfirmed) return Promise.resolve();
    return this.#discard(asked);
  }

  async #discard(asked: AskingDiscard): Promise<void> {
    const { target } = asked;
    let isStale = false;
    await this.#inLine("discard", null, async () => {
      try {
        const done = await invoke<Discarded>("git_changes_discard", {
          repository: this.repository,
          target,
          token: asked.question.token,
        });
        this.news = discardedWords(done, target.pick);
      } catch (error) {
        this.askForLeftovers();
        if (kindOf(error) !== "ask_again") throw error;
        isStale = true;
        // The places of a part or of lines may mean others now, so they are not asked about again.
        const next = target.pick.kind === "file" ? "" : " Choose the part or the lines again.";
        throw new Error(`Nothing was discarded. ${reasonOf(error)}${next}`);
      }
    });
    // The token is used up; a changed file needs a fresh question.
    if (isStale && target.pick.kind === "file") await this.askDiscard(target.area, target.pick, target.file, true);
  }

  /** A discard or a put aside that fails can leave a file, so the next look asks again. */
  askForLeftovers(): void {
    this.#isLeftoversDue = true;
  }

  /** Runs a change to the folder that is made elsewhere in this view, as Rook's own. */
  async asOwn<T>(work: () => Promise<T>): Promise<T> {
    await this.#finding;
    const end = this.box.beginOwn();
    let isDone = false;
    try {
      const done = await work();
      isDone = true;
      return done;
    } finally {
      end(isDone);
      await this.again();
    }
  }

  /**
   * Commits what the newest look shows as staged. It can take minutes, so other
   * actions are not held back meanwhile: the backend refuses them in words.
   */
  async commit(): Promise<void> {
    if (!this.look) return;
    const { number } = this.look;
    if (!(await gate.pass(this.repository, "Commit"))) return;
    await this.#finding;
    await this.#thenLook(this.box.commit(number));
  }

  /** `look` is the one the question was about, which may be old by now. */
  amend(look: number, token: string, last: LastCommit): Promise<void> {
    return this.#thenLook(this.box.amend(look, token, last));
  }

  undo(look: number, token: string, last: LastCommit): Promise<void> {
    return this.#thenLook(this.box.undo(look, token, last));
  }

  /** Waits for what the box does, and shows what is true after it. */
  async #thenLook(done: Promise<void>): Promise<void> {
    this.#clearMessages();
    await done;
    await this.again();
  }

  /** Fails if another file than this one is open now. */
  #refuseIfOvertaken(name: Name, area: Area): void {
    if (!this.chosen || this.chosen.id === name.id) return;
    const { verb, done } = AREAS[area];
    throw new Error(`Another file was opened first, so this one was not ${done.toLowerCase()}. Press ${verb} again.`);
  }

  /** Opens this file, and fails if the owner opens another one meanwhile. */
  async #opened(name: Name, area: Area): Promise<FileView> {
    await this.#open(name);
    this.#refuseIfOvertaken(name, area);
    if (this.fileProblem) throw new Error(this.fileProblem);
    if (!this.file) throw new Error("It has no changes any more, so nothing was done.");
    return this.file;
  }

  async #send(file: FileView, area: Area, pick: Pick): Promise<void> {
    await invoke("git_changes_stage", { repository: this.repository, shown: file.number, area, pick });
    this.news = doneWords(area, pick, file.change.path);
  }

  /** Whether another action runs. Then it says that this button did nothing. */
  #isBusyFor(button: string): boolean {
    if (this.#actions.size === 0) return false;
    this.#refuse(busyWords(button));
    return true;
  }

  /** Does the action once those before it have ended. `about` is the file it names. */
  #inLine(action: string, about: Name | null, work: () => Promise<void>): Promise<void> {
    // The same button again, before the page shows what it did.
    if (this.#actions.has(action)) return this.#last;
    if (this.#actions.size === 0) this.#clearMessages();
    this.#actions.add(action);
    const act = async () => {
      await this.#act(about, work);
      this.#actions.delete(action);
    };
    this.#last = this.#last.then(act);
    return this.#last;
  }

  /** Afterwards the page shows what is true then. */
  async #act(about: Name | null, work: () => Promise<void>): Promise<void> {
    await this.#finding;
    // What something else has staged until now is not this action's doing.
    await this.#readLook();
    const isKnown = this.problem === "";
    const end = this.box.beginOwn();
    let isDone = false;
    try {
      await work();
      isDone = true;
    } catch (error) {
      this.#refuse(about ? `${about.shown}: ${reasonOf(error)}` : reasonOf(error));
    }
    end(isDone && isKnown);
    await this.again();
  }

  /** Adds a reason to those that are shown, once. */
  #refuse(reason: string): void {
    if (!this.refusals.includes(reason)) this.refusals = [...this.refusals, reason];
  }

  async #readStatus(): Promise<void> {
    if (this.isClosed) return;
    const found = this.box.beginLook();
    try {
      const look = await invoke<Look>("git_changes_look", { repository: this.repository });
      if (this.look?.number !== look.number) this.look = look;
      changeCounts.set(this.repository, look.status.total);
      found(look.to_commit);
      this.problem = "";
    } catch (error) {
      this.problem = reasonOf(error);
    }
  }

  async #readLeftovers(): Promise<void> {
    if (this.isClosed || !this.#isLeftoversDue) return;
    try {
      const found = await invoke<Name[] | null>("git_changes_leftovers", { repository: this.repository });
      // Null while a change by Rook runs: the look after it asks again.
      if (!found) return;
      this.leftovers = found;
      this.leftoversProblem = "";
      this.#isLeftoversDue = false;
    } catch (error) {
      this.leftoversProblem = reasonOf(error);
    }
  }

  async #readChosen(): Promise<void> {
    const chosen = this.chosen;
    if (this.isClosed || !chosen) return;
    const args = { repository: this.repository, file: chosen.id };
    try {
      const file = await invoke<FileView | null>("git_changes_file", args);
      // Another file was chosen meanwhile, and its own read follows.
      if (this.chosen?.id === chosen.id) this.#show(chosen, file);
    } catch (error) {
      if (this.chosen?.id === chosen.id) this.fileProblem = reasonOf(error);
    }
  }

  #show(name: Name, file: FileView | null): void {
    this.fileProblem = "";
    if (file && file.number === this.file?.number) return;
    const isOpening = this.file === null;
    // Marks go by place, so they mean nothing in another version of the file.
    this.#clearMarks();
    this.file = file;
    if (!file) {
      this.chosen = null;
      this.opened = "";
    }
    // An action says itself what became of the file.
    if (this.#actions.size > 0) return;
    if (!file) this.news = `${nameOf(name)} has no changes any more.`;
    else if (isOpening) this.opened = `${nameOf(name)} is open below the list.`;
    else this.news = `${nameOf(name)} has changed, and Rook shows it as it is now.`;
  }
}
