// The editor's page logic for one session: its file tree and open tabs. It stays
// when the page goes, so unsaved text is kept until the owner closes or saves it.
import { untrack } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import { reasonOf } from "../chat/protocol";
import {
  type Entry,
  listFolder,
  type OpenAnswer,
  openFile,
  type SaveAnswer,
  saveFile,
} from "./protocol";

export interface Question {
  path: string;
  forWhat: "open" | "save";
}

export type CloseAnswer = "save" | "discard" | "cancel";

/** One folder as the tree knows it. */
export class Folder {
  entries = $state.raw<Entry[]>([]);
  cut = $state(false);
  problem = $state<string | null>(null);
  isLoading = $state(false);
  isOpen = $state(false);
}

/** One open file. `version` goes up when its text is replaced from outside. */
export class Tab {
  readonly path: string;
  text = $state("");
  saved = $state("");
  stamp = $state<string | null>(null);
  isSaving = $state(false);
  problem = $state<string | null>(null);
  version = $state(0);
  /** Goes up when a new version on the disk is noticed. */
  diskVersion = $state(0);
  /** The disk version noticed last: its stamp, or that it asks first. */
  diskMark = $state<string | null>(null);
  isChangedOnDisk = $state(false);
  /** The last yes for this file, sent as `confirmed`. */
  confirmed = $state<string | null>(null);
  // A getter, as is `unsavedPaths`: a derived made while the page is drawn would go with the page.
  get isUnsaved(): boolean {
    return this.text !== this.saved;
  }

  constructor(path: string) {
    this.path = path;
  }
}

type SaveOutcome = "saved" | "changed" | "ask" | "failed" | "nothing";

interface PendingAsk {
  tab: Tab;
  file: string;
  forWhat: "open" | "save";
  retry: (tab: Tab) => Promise<void>;
  closesOnNo: boolean;
}

interface TabWork {
  readSeq: number;
  checkSeq: number;
  opening: Promise<void> | null;
  active: Promise<SaveOutcome> | null;
  waiting: Promise<SaveOutcome> | null;
}

export class Files {
  readonly session: number;
  /** The folder of the chat's project. */
  readonly project: string;
  readonly tabs = $state<Tab[]>([]);
  active = $state<string | null>(null);
  question = $state<Question | null>(null);
  closing = $state<string | null>(null);
  /** The file in `closing` goes as soon as it is saved: that was the answer. */
  closeWhenSaved = $state<string | null>(null);

  get unsavedPaths(): string[] {
    return this.tabs.filter((tab) => tab.isUnsaved || tab.isSaving).map((tab) => tab.path);
  }

  #folders = new SvelteMap<string, Folder>();
  #folderSeq = new Map<string, number>();
  #loadedFolders = new Set<string>();
  #workMap = new WeakMap<Tab, TabWork>();
  #currentAsk: PendingAsk | null = null;
  #askQueue: PendingAsk[] = [];

  constructor(session: number, project = "") {
    this.session = session;
    this.project = project;
  }

  /** What is known of a folder; `""` is the project. */
  folder(path: string): Folder {
    let folder = this.#folders.get(path);
    if (!folder) {
      folder = new Folder();
      this.#folders.set(path, folder);
    }
    return folder;
  }

  /** As `folder`, but makes nothing: safe to call while the page is drawn. */
  peek(path: string): Folder | undefined {
    return this.#folders.get(path);
  }

  /** Loads the project and every open folder again; a closed one loads when it next opens. */
  async reload(): Promise<void> {
    const open = [...this.#folders].filter(([path, folder]) => path !== "" && folder.isOpen);
    this.#loadedFolders.clear();
    await Promise.all(["", ...open.map(([path]) => path)].map((path) => this.list(path)));
  }

  /** Loads a folder again; a slow older answer never replaces a newer one. */
  list(path: string): Promise<void> {
    const folder = this.folder(path);
    const seq = (this.#folderSeq.get(path) ?? 0) + 1;
    this.#folderSeq.set(path, seq);
    folder.isLoading = true;
    folder.problem = null;
    return this.#loadFolder(path, folder, seq);
  }

  async #loadFolder(path: string, folder: Folder, seq: number): Promise<void> {
    try {
      const listing = await listFolder(this.session, path);
      if (this.#folderSeq.get(path) !== seq) return;
      folder.entries = listing.entries;
      folder.cut = listing.cut;
      folder.problem = null;
      folder.isLoading = false;
      this.#loadedFolders.add(path);
    } catch (error) {
      if (this.#folderSeq.get(path) !== seq) return;
      folder.problem = reasonOf(error);
      folder.isLoading = false;
    }
  }

  closeFolders(): void {
    for (const folder of this.#folders.values()) folder.isOpen = false;
  }

  /** Opens or closes a folder, loading it the first time it opens. */
  toggle(path: string): Promise<void> {
    const folder = this.folder(path);
    folder.isOpen = !folder.isOpen;
    if (folder.isOpen && !this.#loadedFolders.has(path)) return this.list(path);
    return Promise.resolve();
  }

  /** Opens a file or shows its tab. Two quick opens make one tab. */
  open(path: string): Promise<void> {
    const existing = this.#findTab(path);
    if (existing) {
      this.active = path;
      return this.#work(existing).opening ?? Promise.resolve();
    }
    const tab = new Tab(path);
    this.tabs.push(tab);
    this.active = path;
    const work = this.#work(tab);
    const opening = this.#openInto(tab);
    work.opening = opening;
    void opening.then(() => {
      if (work.opening === opening) work.opening = null;
    });
    return opening;
  }

  /** Shows an existing tab, if there is one. */
  show(path: string): void {
    if (this.#findTab(path)) this.active = path;
  }

  async #openInto(tab: Tab): Promise<void> {
    const work = this.#work(tab);
    const token = ++work.readSeq;
    try {
      const answer = await openFile(this.session, tab.path, tab.confirmed);
      if (!this.#isOpenTab(tab) || token !== work.readSeq) return;
      if (answer.kind === "text") {
        this.#showText(tab, answer.text, answer.stamp);
        tab.isChangedOnDisk = false;
        tab.problem = null;
      } else {
        this.#ask({
          tab,
          file: answer.file,
          forWhat: "open",
          retry: (next) => this.#openInto(next),
          closesOnNo: true,
        });
      }
    } catch (error) {
      if (!this.#isOpenTab(tab) || token !== work.readSeq) return;
      tab.problem = reasonOf(error);
    }
  }

  #showText(tab: Tab, text: string, stamp: string): void {
    tab.text = text;
    tab.saved = text;
    tab.stamp = stamp;
    tab.version++;
    this.#noticeDisk(tab, stamp);
  }

  /** Notes a disk version, and counts it when it is a new one. */
  #noticeDisk(tab: Tab, mark: string): void {
    if (tab.diskMark === mark) return;
    tab.diskMark = mark;
    tab.diskVersion++;
  }

  /** What the owner types in the editor. */
  edit(path: string, text: string): void {
    const tab = this.#findTab(path);
    if (tab) tab.text = text;
  }

  save(path: string): Promise<void> {
    const tab = this.#findTab(path);
    if (!tab) return Promise.resolve();
    return this.#save(tab).then(() => {});
  }

  #save(tab: Tab): Promise<SaveOutcome> {
    const work = this.#work(tab);
    if (!this.#isOpenTab(tab) || !this.#isCurrent()) return Promise.resolve("failed");
    if (work.active !== null) {
      if (work.waiting !== null) return work.waiting;
      let waiting!: Promise<SaveOutcome>;
      waiting = (async (): Promise<SaveOutcome> => {
        const first = await work.active!;
        if (work.waiting === waiting) work.waiting = null;
        if (!this.#isOpenTab(tab)) return "failed";
        if (first === "ask" || first === "changed") {
          this.#finishSaving(tab, work);
          return first;
        }
        if (!tab.isUnsaved) {
          this.#finishSaving(tab, work);
          return "nothing";
        }
        if (tab.stamp === null || !this.#isCurrent()) {
          this.#finishSaving(tab, work);
          return "failed";
        }
        return this.#beginSave(tab, work);
      })();
      work.waiting = waiting;
      return waiting;
    }
    if (!tab.isUnsaved) return Promise.resolve("nothing");
    if (tab.stamp === null) return Promise.resolve("failed");
    return this.#beginSave(tab, work);
  }

  #beginSave(tab: Tab, work: TabWork): Promise<SaveOutcome> {
    if (!this.#isOpenTab(tab) || tab.stamp === null || !this.#isCurrent()) return Promise.resolve("failed");
    const textSent = tab.text;
    const stamp = tab.stamp;
    const confirmed = tab.confirmed;
    ++work.readSeq;
    ++work.checkSeq;
    tab.isSaving = true;
    let run!: Promise<SaveOutcome>;
    run = (async (): Promise<SaveOutcome> => {
      try {
        const answer = await saveFile(this.session, tab.path, textSent, stamp, confirmed);
        if (!this.#isOpenTab(tab)) return "failed";
        return this.#applySave(tab, textSent, answer, (next) => this.#retrySave(next));
      } catch (error) {
        if (this.#isOpenTab(tab)) tab.problem = reasonOf(error);
        return "failed";
      } finally {
        if (work.active === run) work.active = null;
        this.#finishSaving(tab, work);
      }
    })();
    work.active = run;
    return run;
  }

  #finishSaving(tab: Tab, work: TabWork): void {
    if (!this.#isOpenTab(tab)) return;
    if (work.active !== null || work.waiting !== null) return;
    tab.isSaving = false;
    this.#savingEnded(tab);
  }

  /** Updates the close question once a save has ended. */
  #savingEnded(tab: Tab): void {
    if (this.closing !== tab.path) return;
    const chose = this.closeWhenSaved === tab.path;
    if (!chose && tab.isUnsaved) return;
    this.#clearClosing();
    if (chose && !tab.isUnsaved) this.#removeTab(tab);
  }

  #clearClosing(): void {
    this.closing = null;
    this.closeWhenSaved = null;
  }

  #retrySave(tab: Tab): Promise<void> {
    return this.#save(tab).then(() => {});
  }

  #applySave(
    tab: Tab,
    textSent: string,
    answer: SaveAnswer,
    retry: (tab: Tab) => Promise<void>,
  ): SaveOutcome {
    if (!this.#isOpenTab(tab)) return "failed";
    if (answer.kind === "saved") {
      tab.saved = textSent;
      tab.stamp = answer.stamp;
      this.#noticeDisk(tab, answer.stamp);
      if (answer.file !== null) tab.confirmed = answer.file;
      tab.isChangedOnDisk = false;
      tab.problem = null;
      return "saved";
    }
    if (answer.kind === "changed") {
      tab.isChangedOnDisk = true;
      tab.diskMark = null;
      tab.diskVersion++;
      return "changed";
    }
    this.#ask({ tab, file: answer.file, forWhat: "save", retry, closesOnNo: false });
    return "ask";
  }

  /** Reads the disk's new stamp and saves the owner's text over it, once. */
  keepMine(path: string): Promise<void> {
    const tab = this.#findTab(path);
    if (!tab) return Promise.resolve();
    return this.#keepMine(tab).then(() => {});
  }

  #keepMine(tab: Tab): Promise<SaveOutcome> {
    const work = this.#work(tab);
    if (!this.#isOpenTab(tab) || !this.#isCurrent()) return Promise.resolve("failed");
    if (work.active !== null || work.waiting !== null) {
      const pending = (work.waiting ?? work.active)!;
      return pending.then(() =>
        this.#isOpenTab(tab) ? this.#keepMine(tab) : Promise.resolve<SaveOutcome>("failed"),
      );
    }
    ++work.readSeq;
    ++work.checkSeq;
    tab.isSaving = true;
    const token = work.readSeq;
    let run!: Promise<SaveOutcome>;
    run = (async (): Promise<SaveOutcome> => {
      try {
        let disk: OpenAnswer;
        try {
          disk = await openFile(this.session, tab.path, tab.confirmed);
        } catch (error) {
          if (!this.#isOpenTab(tab) || token !== work.readSeq) return "failed";
          if (this.#isMissing(error)) {
            tab.isChangedOnDisk = true;
            tab.problem = `${tab.path} is gone from the disk. Your text is still here.`;
          } else {
            tab.problem = reasonOf(error);
          }
          return "failed";
        }
        if (!this.#isOpenTab(tab) || token !== work.readSeq || !this.#isCurrent()) return "failed";
        if (disk.kind === "ask") {
          this.#noticeDisk(tab, `ask:${disk.file}`);
          this.#ask({
            tab,
            file: disk.file,
            forWhat: "save",
            retry: (next) => this.#keepMine(next).then(() => {}),
            closesOnNo: false,
          });
          return "ask";
        }
        const textSent = tab.text;
        try {
          const answer = await saveFile(this.session, tab.path, textSent, disk.stamp, tab.confirmed);
          if (!this.#isOpenTab(tab) || token !== work.readSeq) return "failed";
          return this.#applySave(tab, textSent, answer, (next) => this.#keepMine(next).then(() => {}));
        } catch (error) {
          if (!this.#isOpenTab(tab) || token !== work.readSeq) return "failed";
          tab.problem = reasonOf(error);
          return "failed";
        }
      } finally {
        if (work.active === run) work.active = null;
        this.#finishSaving(tab, work);
      }
    })();
    work.active = run;
    return run;
  }

  /** Replaces the owner's text with the disk's version. */
  takeDisk(path: string): Promise<void> {
    const tab = this.#findTab(path);
    if (!tab) return Promise.resolve();
    return this.#takeDisk(tab);
  }

  async #takeDisk(tab: Tab): Promise<void> {
    if (!this.#isOpenTab(tab) || tab.isSaving) return;
    const work = this.#work(tab);
    ++work.checkSeq;
    const token = ++work.readSeq;
    const givenUp = tab.text;
    try {
      const answer = await openFile(this.session, tab.path, tab.confirmed);
      if (!this.#isOpenTab(tab) || token !== work.readSeq) return;
      // What was typed since was not given up.
      if (tab.text !== givenUp) {
        tab.isChangedOnDisk = true;
        return;
      }
      if (answer.kind === "ask") {
        this.#noticeDisk(tab, `ask:${answer.file}`);
        this.#ask({
          tab,
          file: answer.file,
          forWhat: "open",
          retry: (next) => this.#takeDisk(next),
          closesOnNo: false,
        });
        return;
      }
      this.#showText(tab, answer.text, answer.stamp);
      tab.isChangedOnDisk = false;
      tab.problem = null;
    } catch (error) {
      if (!this.#isOpenTab(tab) || token !== work.readSeq) return;
      tab.problem = reasonOf(error);
    }
  }

  /** The disk's text for comparing; changes nothing in the tab. */
  async diskText(path: string): Promise<string | null> {
    const tab = this.#findTab(path);
    if (!tab) return null;
    try {
      const answer = await openFile(this.session, tab.path, tab.confirmed);
      return answer.kind === "text" ? answer.text : null;
    } catch {
      return null;
    }
  }

  /** Reads every open tab again when the window gets the focus. */
  async checkDisk(): Promise<void> {
    const tabs = [...this.tabs];
    await Promise.all(
      tabs.map((tab) => {
        if (tab.isSaving || tab.stamp === null) return Promise.resolve();
        return this.#checkDiskFor(tab);
      }),
    );
  }

  async #checkDiskFor(tab: Tab): Promise<void> {
    const work = this.#work(tab);
    const startStamp = tab.stamp;
    const startVersion = tab.version;
    const startDiskVersion = tab.diskVersion;
    const token = ++work.checkSeq;
    try {
      const answer = await openFile(this.session, tab.path, tab.confirmed);
      if (!this.#isOpenTab(tab) || token !== work.checkSeq) return;
      if (
        tab.isSaving ||
        tab.stamp !== startStamp ||
        tab.version !== startVersion ||
        tab.diskVersion !== startDiskVersion
      ) {
        return;
      }
      if (answer.kind === "ask") {
        this.#noticeDisk(tab, `ask:${answer.file}`);
        tab.isChangedOnDisk = true;
        return;
      }
      if (answer.stamp === tab.stamp) return;
      this.#noticeDisk(tab, answer.stamp);
      if (!tab.isUnsaved) {
        this.#showText(tab, answer.text, answer.stamp);
        tab.isChangedOnDisk = false;
        tab.problem = null;
      } else {
        tab.isChangedOnDisk = true;
      }
    } catch (error) {
      if (!this.#isOpenTab(tab) || token !== work.checkSeq) return;
      if (
        tab.isSaving ||
        tab.stamp !== startStamp ||
        tab.version !== startVersion ||
        tab.diskVersion !== startDiskVersion
      ) {
        return;
      }
      tab.problem = reasonOf(error);
    }
  }

  /** Answers the open/save question for a file that may hold secrets. */
  async answer(yes: boolean): Promise<void> {
    const pending = this.#currentAsk;
    if (!pending) return;
    this.#currentAsk = null;
    this.question = null;
    const tab = pending.tab;
    if (!this.#isOpenTab(tab)) {
      this.#showNextAsk();
      return;
    }
    if (!yes) {
      if (pending.closesOnNo) this.#removeTab(tab);
      this.#showNextAsk();
      return;
    }
    this.#showNextAsk();
    tab.confirmed = pending.file;
    await pending.retry(tab);
  }

  /** Closes a saved tab; asks first when text is unsaved or a save is on its way. */
  close(path: string): void {
    const tab = this.#findTab(path);
    if (!tab) return;
    if (tab.isUnsaved || tab.isSaving) {
      this.active = path;
      this.closing = path;
      this.closeWhenSaved = null;
      return;
    }
    this.#removeTab(tab);
  }

  /** Answers the close question: save and then close, discard, or cancel. */
  async answerClose(choice: CloseAnswer): Promise<void> {
    const path = this.closing;
    if (path === null) return;
    const tab = this.#findTab(path);
    if (!tab) {
      this.#clearClosing();
      return;
    }
    if (choice === "cancel") {
      this.#clearClosing();
      return;
    }
    if (choice === "discard") {
      if (tab.isSaving) return;
      this.#clearClosing();
      this.#removeTab(tab);
      return;
    }
    this.closeWhenSaved = path;
    await this.#save(tab);
    // Closing was asked for once more meanwhile, or the save's end has settled it.
    if (this.closing !== path || this.closeWhenSaved !== path) return;
    if (!this.#isOpenTab(tab)) {
      this.#clearClosing();
      return;
    }
    this.#clearClosing();
    if (!tab.isUnsaved && !tab.isSaving) this.#removeTab(tab);
  }

  /**
   * Takes over the unsaved tabs of the folder the chat was in, as changed on the
   * disk: a file of that name may be another one here, so writing it needs "Keep mine".
   */
  takeUnsaved(from: Files): void {
    const wanted = from.active;
    for (const tab of from.tabs.filter((one) => one.isUnsaved)) {
      const here = this.#findTab(tab.path);
      // Two unsaved texts for one name: each stays with its folder.
      if (here?.isUnsaved || here?.isSaving) continue;
      if (here) this.#removeTab(here);
      from.#removeTab(tab);
      tab.isSaving = false;
      tab.confirmed = null;
      tab.isChangedOnDisk = true;
      this.tabs.push(tab);
      if (this.active === null || tab.path === wanted) this.active = tab.path;
    }
  }

  #removeTab(tab: Tab): void {
    const index = this.tabs.indexOf(tab);
    if (index < 0) return;
    const wasActive = this.active === tab.path;
    this.tabs.splice(index, 1);
    if (wasActive) {
      const neighbour = this.tabs[index] ?? this.tabs[index - 1] ?? null;
      this.active = neighbour?.path ?? null;
    }
    if (this.closing === tab.path) this.#clearClosing();
    this.#dropQuestionsFor(tab);
  }

  #ask(pending: PendingAsk): void {
    if (!this.#isOpenTab(pending.tab)) return;
    this.#askQueue.push(pending);
    this.#showNextAsk();
  }

  #showNextAsk(): void {
    if (this.#currentAsk !== null) return;
    while (this.#askQueue.length > 0) {
      const next = this.#askQueue.shift()!;
      if (!this.#isOpenTab(next.tab)) continue;
      this.#currentAsk = next;
      this.question = { path: next.tab.path, forWhat: next.forWhat };
      return;
    }
    this.question = null;
  }

  #dropQuestionsFor(tab: Tab): void {
    this.#askQueue = this.#askQueue.filter((pending) => pending.tab !== tab);
    if (this.#currentAsk?.tab === tab) {
      this.#currentAsk = null;
      this.question = null;
      this.#showNextAsk();
    }
  }

  #findTab(path: string): Tab | undefined {
    return this.tabs.find((tab) => tab.path === path);
  }

  #isOpenTab(tab: Tab): boolean {
    return this.tabs.includes(tab);
  }

  #work(tab: Tab): TabWork {
    let work = this.#workMap.get(tab);
    if (!work) {
      work = { readSeq: 0, checkSeq: 0, opening: null, active: null, waiting: null };
      this.#workMap.set(tab, work);
    }
    return work;
  }

  #isMissing(error: unknown): boolean {
    return /does not exist|not exist|no such file/i.test(reasonOf(error));
  }

  #isCurrent(): boolean {
    const current = currentFolder.get(this.session);
    return current === undefined || current === this.project;
  }
}

// Reactive, so that what counts unsaved text sees a session that comes or goes.
const all = new SvelteMap<string, Files>();
/** The folder each chat is in now; null once the chat is gone. */
const currentFolder = new Map<number, string | null>();

/** Says which folder a chat is in now. Unsaved text comes along; the Files of its other folders save nothing. */
export function setFolder(session: number, folder: string): void {
  const before = currentFolder.get(session);
  currentFolder.set(session, folder);
  if (before === undefined || before === null || before === folder) return;
  untrack(() => filesOf(session, folder).takeUnsaved(filesOf(session, before)));
}

const keyOf = (session: number, folder: string) => `${session}\0${folder}`;

/** The Files for one chat and folder, kept after its page goes. */
export function filesOf(session: number, folder = ""): Files {
  const key = keyOf(session, folder);
  const files = all.get(key);
  if (!files) {
    const made = new Files(session, folder);
    // Svelte allows no change while a page is drawn, but nothing can show this yet.
    untrack(() => all.set(key, made));
    return made;
  }
  return files;
}

/** Whether one chat has unsaved text or a save on its way in any folder. */
export function unsavedOf(session: number): boolean {
  return [...all.values()].some((files) => files.session === session && files.unsavedPaths.length > 0);
}

/** Whether any chat has unsaved text or a save on its way in a file whose whole path holds `part`. */
export function unsavedBelow(part: string): boolean {
  return [...all.values()].some((files) => files.unsavedPaths.some((path) => `${files.project}/${path}`.includes(part)));
}

/** Drops a deleted session's tabs, unsaved text included, in every folder. */
export function forgetFiles(session: number): void {
  for (const [key, files] of [...all]) {
    if (files.session === session) all.delete(key);
  }
  currentFolder.set(session, null);
}

/** How many files, over all sessions and folders, have unsaved text or a save on their way. */
export function unsavedCount(): number {
  return [...all.values()].reduce((count, files) => count + files.unsavedPaths.length, 0);
}
