// What the Changes, History and Pull requests views share: the backend watches their
// repository while they are open, and they look again when it says that something changed.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { reasonOf } from "../chat/protocol";
import { CHANGES_EVENT } from "./changes/protocol";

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

export abstract class Watched {
  readonly repository: string;
  /** Why the newest look failed. The one that is shown is then older. */
  problem = $state("");

  protected isClosed = false;
  #unlisten: UnlistenFn | null = null;
  /** The backend's number for this view, once it watches the repository. */
  #view: number | null = null;

  constructor(repository: string) {
    this.repository = repository;
  }

  /** Reads everything again, by a look that starts after this call. */
  abstract again: () => Promise<void>;

  async open(): Promise<void> {
    try {
      this.#unlisten ??= await listen<{ repository: string }>(CHANGES_EVENT, ({ payload }) => {
        if (payload.repository === this.repository) void this.again();
      });
      if (this.isClosed) return this.#unlisten();
      await inTurn(async () => {
        if (this.isClosed) return;
        this.#view = await invoke<number>("git_changes_open", { repository: this.repository });
      });
    } catch (error) {
      this.problem = reasonOf(error);
      return;
    }
    await this.again();
  }

  close(): void {
    this.isClosed = true;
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
}
