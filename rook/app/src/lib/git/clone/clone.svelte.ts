// What one opening of the clone dialog knows and does: the hosts' lists, the
// chosen repository and the clone of it.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { reasonOf } from "../../chat/protocol";
import type { Frame } from "../frame/frame.svelte";
import type { Host } from "../frame/protocol";
import { CLONE_EVENT, type Choice, type CloneProgress, type Done, type Listed, type Offer } from "./protocol";

/** Numbers each clone, so that a stop names the one it means, also after a reload. */
let attempts = Date.now();

export class Cloner {
  host = $state<Host>("forgejo");
  lists = $state.raw<Partial<Record<Host, Listed>>>({});
  loading = $state.raw<Partial<Record<Host, boolean>>>({});
  choice = $state.raw<Choice | null>(null);
  /** The repository whose choice the backend is asked for. */
  checking = $state.raw<{ name: string } | null>(null);
  /** The clone that is running. */
  cloning = $state.raw<Offer | null>(null);
  progress = $state.raw<CloneProgress | null>(null);
  isStopping = $state(false);
  /** A finished clone that has something to say before the dialog closes. */
  cloned = $state.raw<Offer | null>(null);
  problem = $state("");

  #frame: Frame;
  #onfinished: () => void;
  #attempt = 0;
  #isClosed = false;
  #unlisten: Promise<() => void>;

  constructor(frame: Frame, onfinished: () => void) {
    this.#frame = frame;
    this.#onfinished = onfinished;
    this.#unlisten = listen<CloneProgress>(CLONE_EVENT, ({ payload }) => {
      if (this.cloning) this.progress = payload;
    });
    this.show(frame.host);
  }

  /** The dialog is gone: a clone under way is stopped with it. */
  close(): void {
    this.#isClosed = true;
    if (this.cloning) this.stop();
    void this.#unlisten.then((unlisten) => unlisten());
  }

  /** Switches to a host's list, which is read the first time. */
  show(host: Host): void {
    this.host = host;
    this.problem = "";
    // An answer about the other host's repository is not wanted any more.
    this.checking = null;
    if (!this.lists[host]) void this.load(host);
  }

  /** Asks `host` for its repositories. The other host's list stays as it is. */
  async load(host: Host): Promise<void> {
    if (this.loading[host]) return;
    this.loading = { ...this.loading, [host]: true };
    try {
      const list = await invoke<Listed>("git_clone_list", { host });
      this.lists = { ...this.lists, [host]: list };
    } catch (error) {
      this.problem = reasonOf(error);
    }
    this.loading = { ...this.loading, [host]: false };
  }

  /** Opens the repository at `index` if it is on this PC, or else offers to clone it. */
  async choose(index: number): Promise<void> {
    const host = this.host;
    const list = this.lists[host];
    if (this.checking || !list || "problem" in list) return;
    const entry = list.repositories[index];
    if (!entry) return;
    if (entry.here !== null) return this.open(host, entry.here);
    const asked = { name: entry.full_name };
    this.checking = asked;
    this.problem = "";
    try {
      const choice = await invoke<Choice>("git_clone_choose", { host, list: list.number, index });
      if (this.checking === asked) this.choice = choice;
    } catch (error) {
      if (this.checking === asked) {
        this.problem = reasonOf(error);
        // The list may be out of date.
        await this.load(host);
      }
    }
    if (this.checking === asked) this.checking = null;
  }

  back(): void {
    this.choice = null;
    this.problem = "";
  }

  /** Shows a repository that is on this PC, and closes the dialog. */
  async open(host: Host, id: string): Promise<void> {
    if (this.#isClosed) return;
    await this.#frame.showRepository(host, id);
    this.#onfinished();
  }

  async start(offer: Offer): Promise<void> {
    const number = this.choice?.number;
    if (this.cloning || number === undefined) return;
    this.cloning = offer;
    this.progress = null;
    this.isStopping = false;
    this.problem = "";
    this.#attempt = ++attempts;
    try {
      const done = await invoke<Done>("git_clone_start", { number, host: offer.host, attempt: this.#attempt });
      if (!done.has_submodules) await this.open(offer.host, done.repository);
      else if (!this.#isClosed) {
        await this.#frame.showRepository(offer.host, done.repository);
        this.cloned = offer;
      }
    } catch (error) {
      this.problem = reasonOf(error);
    }
    this.cloning = null;
  }

  stop(): void {
    this.isStopping = true;
    void invoke("git_clone_stop", { attempt: this.#attempt }).catch((error) => (this.problem = reasonOf(error)));
  }
}
