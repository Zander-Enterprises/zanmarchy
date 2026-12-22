// What one Changes view shows: the changed files of its repository, and both
// sides of the chosen one. Every action goes by the number of what was shown, so
// the backend can refuse it when something has changed since.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { SvelteSet } from "svelte/reactivity";
import { reasonOf } from "../../chat/protocol";
import { oneAtATime } from "../oneAtATime";
import { boxOf, type CommitBox } from "./commit.svelte";
import { type Area, CHANGES_EVENT, type FileView, type Look, type Name, type Pick } from "./protocol";
import { allStagedWords, AREAS, busyWords, canStage, CLEAR_SEARCH, doneWords, nameOf } from "./words";

/** How diffs are shown, for every file and repository. */
export const display = $state({ isSplit: false });

/**
 * The backend watches one repository. Views tell it to begin and to end in this
 * order, so that a slow answer can't leave it at a repository that has gone.
 */
let turns: Promise<unknown> = Promise.resolve();
function inTurn(work: () => Promise<void>): Promise<void> {
  const done = turns.then(work);
  turns = done.catch(() => {});
  return done;
}

export class Changes {
  readonly repository: string;
  /** Stays when this view goes. */
  readonly box: CommitBox;

  /** Null until the first look has come. */
  look = $state.raw<Look | null>(null);
  /** Why the newest look failed. `look` is then an older one. */
  problem = $state("");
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
  /** Ends with the last of them. */
  #last: Promise<void> = Promise.resolve();
  #isClosed = false;
  #unlisten: UnlistenFn | null = null;
  /** The backend's number for this view, once it watches the repository. */
  #view: number | null = null;

  constructor(repository: string) {
    this.repository = repository;
    this.box = boxOf(repository);
  }

  /** Reads everything again, by a look that starts after this call. */
  again = oneAtATime(async () => {
    await this.#readLook();
    await this.#readFile();
  });

  #readLook = oneAtATime(() => this.#readStatus());
  #readFile = oneAtATime(() => this.#readChosen());

  async open(): Promise<void> {
    try {
      this.#unlisten ??= await listen<{ repository: string }>(CHANGES_EVENT, ({ payload }) => {
        if (payload.repository === this.repository) void this.again();
      });
      if (this.#isClosed) return this.#unlisten();
      await inTurn(async () => {
        if (this.#isClosed) return;
        this.#view = await invoke<number>("git_changes_open", { repository: this.repository });
      });
    } catch (error) {
      this.problem = reasonOf(error);
      return;
    }
    await this.again();
  }

  close(): void {
    this.#isClosed = true;
    this.#unlisten?.();
    void inTurn(async () => {
      if (this.#view !== null) await invoke("git_changes_close", { view: this.#view });
    }).catch(() => {});
  }

  /** The owner pressed Try again. */
  retry(): Promise<void> {
    return this.#view === null ? this.open() : this.again();
  }

  /** The window has the focus again. The backend's event then brings a look. */
  refresh(): void {
    invoke("git_changes_refresh", { repository: this.repository }).catch(() => {});
  }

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

  /**
   * Commits what the newest look shows as staged. It can take minutes, so other
   * actions are not held back meanwhile: the backend refuses them in words.
   */
  async commit(): Promise<void> {
    if (!this.look) return;
    this.#clearMessages();
    await this.box.commit(this.look.number);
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
    if (this.#isClosed) return;
    const found = this.box.beginLook();
    try {
      const look = await invoke<Look>("git_changes_look", { repository: this.repository });
      if (this.look?.number !== look.number) this.look = look;
      found(look.to_commit);
      this.problem = "";
    } catch (error) {
      this.problem = reasonOf(error);
    }
  }

  async #readChosen(): Promise<void> {
    const chosen = this.chosen;
    if (this.#isClosed || !chosen) return;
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
