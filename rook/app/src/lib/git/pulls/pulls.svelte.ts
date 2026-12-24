// What the pull request page shows for one repository on one host, and what the
// owner does there. A host is asked only when the page opens, on Refresh, and for
// what the owner then chooses or does. An answer for something else than what is
// shown by then is dropped.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { SvelteMap } from "svelte/reactivity";
import { kindOf, reasonOf } from "../../chat/protocol";
import type { Host } from "../frame/protocol";
import { HOSTS } from "../frame/words";
import { oneAtATime } from "../oneAtATime";
import { type Branch, type Branches, SYNC_EVENT, type SyncEvent, type SyncLook } from "../sync/protocol";
import { problemOf } from "../sync/sync.svelte";
import type { Outcome } from "../sync/words";
import { Watched } from "../watched.svelte";
import {
  type Asked,
  type Checks,
  type Failure,
  type Listing,
  type Merged,
  type MergeQuestion,
  type Method,
  type Opened,
  PULLS_EVENT,
  type PullView,
  type Sending,
  type Wanted,
} from "./protocol";
import { busyWords, CHECKS_READ, openedWords } from "./words";

/** A refusal that is only true while something is under way: what that is. */
type Passing = "question" | "write";

/** `isUnsure`: nobody knows yet whether it was done, so it is not offered again. */
export type PullOutcome = Outcome & { isUnsure?: boolean; waitsFor?: Passing };

/**
 * What came of the newest opening or merge, by host and repository. It lives
 * outside the page, so that a result that comes after the owner left is not lost.
 */
export const outcomes = new SvelteMap<string, PullOutcome>();

/** The form for a new pull request. `from` is the ID of its branch; empty, there is none. */
const noDraft = () => ({ from: "", target: "", title: "", description: "" });

/** Reads the branch again when the repository changes, as Changes and History do. */
class BranchWatch extends Watched {
  again: () => Promise<void>;

  constructor(repository: string, again: () => Promise<void>) {
    super(repository);
    this.again = again;
  }
}

export class Pulls {
  readonly repository: string;
  readonly host: Host;
  readonly #key: string;
  /** Its `problem`: why switches made elsewhere in Rook are not noticed. */
  readonly watch: BranchWatch;

  /** Null until it has come. */
  list = $state.raw<Listing | null>(null);
  listFailure = $state.raw<Failure | null>(null);
  listProblem = $state("");
  isListing = $state(false);
  /**
   * By pull request number. A text says why they are not known, and null that
   * they are read only once the owner chooses it.
   */
  readonly checks = new SvelteMap<number, Checks | string | null>();

  chosen = $state<number | null>(null);
  view = $state.raw<PullView | null>(null);
  viewFailure = $state.raw<Failure | null>(null);
  viewProblem = $state("");

  /** The checked-out branch and the branch list, as the sync control has them. */
  look = $state.raw<SyncLook | null>(null);
  branches = $state.raw<Branch[]>([]);
  branchProblem = $state("");

  draft = $state(noDraft());

  /** `changed`: why the question before this one counted no more. */
  question = $state.raw<(MergeQuestion & { changed: string }) | null>(null);
  isAsking = $state(false);
  sending = $state<Sending | null>(null);
  /** A write that an earlier view of the page started and that has not ended. */
  earlier = $state<Sending | null>(null);
  /** Why it is not known whether there is one. */
  sendingProblem = $state("");
  /** What waits for the answer to the GitHub-only question. */
  unconfirmed = $state.raw<(() => Promise<void>) | null>(null);
  /** An address that was not opened, shown so that the owner can copy it. */
  refused = $state.raw<{ url: string; why: string } | null>(null);

  #isClosed = false;
  #unlisten: UnlistenFn[] = [];

  constructor(repository: string, host: Host) {
    this.repository = repository;
    this.host = host;
    this.#key = `${host} ${repository}`;
    this.watch = new BranchWatch(repository, () => this.readBranch());
  }

  get outcome(): PullOutcome | null {
    return outcomes.get(this.#key) ?? null;
  }

  set outcome(outcome: PullOutcome | null) {
    // A view that has been left never replaces a result that nobody knows yet.
    if (this.#isClosed && this.outcome?.isUnsure) return;
    if (outcome) outcomes.set(this.#key, outcome);
    else outcomes.delete(this.#key);
  }

  async open(): Promise<void> {
    void this.reload();
    void this.watch.open();
    try {
      // After a push the branch can be ready. This reads only this PC.
      await this.#listen<SyncEvent>(SYNC_EVENT, ({ repository, doing }) => {
        if (repository === this.repository && doing === null) void this.readBranch();
      });
      await this.#listen(PULLS_EVENT, () => void this.#readSending());
    } catch (error) {
      this.branchProblem = reasonOf(error);
    }
    await this.#readSending();
  }

  close(): void {
    // Without a list, nothing was on screen yet. An unknown result stays until Refresh.
    if (this.list && !this.outcome?.isUnsure) this.outcome = null;
    this.#isClosed = true;
    for (const unlisten of this.#unlisten) unlisten();
    this.watch.close();
  }

  /** The owner pressed Refresh. */
  refresh(): Promise<void> {
    if (this.outcome?.isUnsure) this.outcome = null;
    return this.reload();
  }

  async reload(): Promise<void> {
    await Promise.all([this.#readList(), this.readBranch(), this.#readChosen()]);
  }

  readBranch = oneAtATime(() => this.#readLook());
  #readSending = oneAtATime(() => this.#askSending());
  #readList = oneAtATime(() => this.#readPulls());
  // So that never more than one of these calls is under way, whatever is pressed.
  #readListChecks = oneAtATime(() => this.#readChecks());
  #readChosen = oneAtATime(() => this.#readPull());

  show(number: number): Promise<void> {
    if (this.chosen !== number) this.#choose(number);
    return this.#readChosen();
  }

  #choose(number: number): void {
    this.chosen = number;
    this.view = null;
    this.viewFailure = null;
    this.viewProblem = "";
    this.refused = null;
  }

  #invoke<Answer>(command: string, more: Record<string, unknown> = {}): Promise<Answer> {
    return invoke<Answer>(command, { repository: this.repository, host: this.host, ...more });
  }

  async #listen<Payload>(event: string, then: (payload: Payload) => void): Promise<void> {
    const unlisten = await listen<Payload>(event, ({ payload }) => then(payload));
    if (this.#isClosed) unlisten();
    else this.#unlisten.push(unlisten);
  }

  /** Once a write of an earlier view has ended, all is read again. */
  async #askSending(): Promise<void> {
    if (this.#isClosed) return;
    try {
      const sending = await invoke<Sending | null>("git_pull_sending");
      this.sendingProblem = "";
      // This view knows of its own write.
      if (this.#isClosed || this.sending) return;
      const hasEnded = this.earlier !== null && sending === null;
      this.earlier = sending;
      if (!hasEnded) return;
      this.#noLonger("write");
      await this.reload();
    } catch (error) {
      this.sendingProblem = reasonOf(error);
    }
  }

  async #readPulls(): Promise<void> {
    if (this.#isClosed) return;
    this.isListing = true;
    try {
      const answer = await this.#invoke<Asked<Listing>>("git_pull_list");
      if (this.#isClosed) return;
      this.listProblem = "";
      this.listFailure = "problem" in answer ? answer.problem : null;
      this.list = "problem" in answer ? null : answer;
      this.checks.clear();
      for (const { number } of this.list?.open.items.slice(CHECKS_READ) ?? []) this.checks.set(number, null);
      void this.#readListChecks();
    } catch (error) {
      this.listProblem = reasonOf(error);
      this.listFailure = null;
      this.list = null;
    }
    this.isListing = false;
  }

  /** One after the other, and only while the same list is shown. */
  async #readChecks(): Promise<void> {
    const listing = this.list;
    for (const { number, head } of listing?.open.items.slice(0, CHECKS_READ) ?? []) {
      if (!head) continue;
      const found = await this.#checksOf(head);
      if (this.#isClosed || this.list !== listing) return;
      this.checks.set(number, found);
    }
  }

  async #checksOf(commit: string): Promise<Checks | string> {
    try {
      const answer = await this.#invoke<Asked<Checks>>("git_pull_checks", { commit });
      return "problem" in answer ? answer.problem.why : answer;
    } catch (error) {
      return reasonOf(error);
    }
  }

  async #readPull(): Promise<void> {
    const number = this.chosen;
    if (this.#isClosed || number === null) return;
    const isStale = () => this.#isClosed || this.chosen !== number;
    try {
      const answer = await this.#invoke<Asked<PullView>>("git_pull_show", { number });
      if (isStale()) return;
      this.viewProblem = "";
      this.viewFailure = "problem" in answer ? answer.problem : null;
      this.view = "problem" in answer ? null : answer;
      if (this.view?.checks) this.checks.set(number, this.view.checks);
    } catch (error) {
      if (isStale()) return;
      this.viewProblem = reasonOf(error);
      this.viewFailure = null;
      this.view = null;
    }
  }

  async #readLook(): Promise<void> {
    if (this.#isClosed) return;
    try {
      const [look, found] = await Promise.all([
        this.#invoke<SyncLook>("git_sync_look"),
        this.#invoke<Branches>("git_branches"),
      ]);
      this.look = look;
      this.branches = found.branches;
      this.branchProblem = "";
    } catch (error) {
      this.branchProblem = reasonOf(error);
    }
  }

  openPull(wanted: Wanted): Promise<void> {
    // Its question would arrive while this is sent, and a yes to it would find the way taken.
    if (this.isAsking) {
      this.#tell(undefined, "Rook is still asking about a merge. Press the button again in a moment.", "question");
      return Promise.resolve();
    }
    return this.#send(
      "opening",
      async () => {
        const opened = await this.#invoke<Opened>("git_pull_open", { wanted });
        if (opened.state === "unknown") return { isProblem: true, isUnsure: true, text: opened.message };
        // One begun on another branch meanwhile stays.
        if (this.draft.from === wanted.branch) this.draft = noDraft();
        this.#choose(opened.pull.number);
        return { isProblem: false, text: openedWords(opened) };
      },
      { confirmed: () => this.openPull(wanted) },
    );
  }

  /** Asks the backend what a merge would do now. It merges nothing. */
  async ask(number: number, method: Method | null = null, changed = ""): Promise<void> {
    // The button says that Rook is asking.
    if (this.isAsking) return this.#tell(number, changed);
    const underWay = this.sending ?? this.earlier;
    // Why the question before counted no more stays true when the write has ended.
    if (underWay && changed) return this.#tell(number, changed);
    if (underWay) return this.#tell(number, busyWords(underWay), "write");
    this.isAsking = true;
    this.question = null;
    this.outcome = null;
    try {
      const question = await this.#invoke<MergeQuestion>("git_pull_merge_ask", { number, method });
      // Not for one the owner has left.
      if (!this.#isClosed && this.chosen === number) this.question = { ...question, changed };
      else this.#tell(number, changed);
    } catch (error) {
      if (kindOf(error) === "confirm_github_only" && !this.#isClosed) {
        // Stays, should the owner say no.
        this.#tell(number, changed);
        this.unconfirmed = () => this.ask(number, method, changed);
      } else this.#refuse(number, problemOf(error));
    }
    this.isAsking = false;
    this.#noLonger("question");
  }

  /** Why nothing was asked or sent, or why the last yes merged nothing. */
  #tell(number: number | undefined, why: string, waitsFor?: Passing): void {
    if (why) this.#refuse(number, { isProblem: true, text: why, waitsFor });
  }

  /** Takes back a refusal once what it waited for has ended. */
  #noLonger(ended: Passing): void {
    if (this.outcome?.waitsFor === ended) this.outcome = null;
  }

  /** Says a refusal, and names its pull request where the owner may have moved on from it. */
  #refuse(number: number | undefined, refusal: PullOutcome): void {
    const hasMovedOn = number !== undefined && (this.#isClosed || this.chosen !== number);
    this.outcome = hasMovedOn ? { ...refusal, text: `Pull request #${number}. ${refusal.text}` } : refusal;
  }

  decline(): void {
    this.question = null;
  }

  /** The owner's yes to `question`. */
  merge({ pull, method, token }: MergeQuestion): Promise<void> {
    this.question = null;
    if (method === null || token === null) return Promise.resolve();
    const askAgain = (why: string) => this.ask(pull.number, method, why);
    return this.#send(
      "merge",
      async () => {
        const merged = await this.#invoke<Merged>("git_pull_merge", { number: pull.number, method, token });
        const isUnsure = merged.state === "unknown";
        return { isProblem: isUnsure, isUnsure, text: merged.message };
      },
      // The yes is used up either way, so this leads to a new question.
      { number: pull.number, confirmed: () => askAgain(""), askAgain },
    );
  }

  /** Sends one opening or merge at a time, and never the same one twice by itself. */
  async #send(
    doing: Sending,
    work: () => Promise<PullOutcome>,
    then: { number?: number; confirmed: () => Promise<void>; askAgain?: (why: string) => Promise<void> },
  ): Promise<void> {
    if (this.sending) return this.#tell(then.number, busyWords(this.sending), "write");
    this.sending = doing;
    this.outcome = null;
    let changed = "";
    try {
      this.outcome = await work();
    } catch (error) {
      const kind = kindOf(error);
      // A view that has been left can't ask, so it keeps the reason.
      if (kind === "confirm_github_only" && !this.#isClosed) this.unconfirmed = then.confirmed;
      else if (kind === "ask_again" && then.askAgain && !this.#isClosed) changed = reasonOf(error);
      else this.#refuse(then.number, problemOf(error));
    }
    this.sending = null;
    this.#noLonger("write");
    const askedAgain = changed ? then.askAgain?.(changed) : undefined;
    // After "unknown" the owner looks first, and presses Refresh.
    if (!this.outcome?.isUnsure) await this.reload();
    await askedAgain;
  }

  async answerGitHubOnly(isConfirmed: boolean): Promise<void> {
    const waiting = this.unconfirmed;
    this.unconfirmed = null;
    if (isConfirmed) await waiting?.();
  }

  /** The repositories have nothing to ask about any more. */
  noGitHubOnlyQuestion(): void {
    this.unconfirmed = null;
    this.outcome = {
      isProblem: true,
      text: `Nothing was sent to ${HOSTS[this.host]}: Rook wanted to ask you whether this repository is only there, but what it knows of that has changed. Press the button again.`,
    };
  }

  async browse(url: string): Promise<void> {
    this.refused = null;
    try {
      await invoke("git_pull_browse", { url });
    } catch (error) {
      this.refused = { url, why: reasonOf(error) };
    }
  }
}
