// What the Git screen is on: the host and the repository, each chosen on its
// own, and what the backend says about them.
import { invoke } from "@tauri-apps/api/core";
import { kindOf, reasonOf } from "../../chat/protocol";
import { oneAtATime } from "../oneAtATime";
import type { Wanted } from "./chats";
import type{ Host, RemovedWorktree, Repository, ScreenView, Worktree } from "./protocol";

export class Frame {
  /** Null until the first look has come. */
  view = $state.raw<ScreenView | null>(null);
  /** Why the repositories can't be shown. */
  problem = $state.raw<{ isGit: boolean; why: string } | null>(null);
  host = $state<Host>("forgejo");
  /** The owner's choice, kept while the host doesn't list it. */
  #chosen = $state.raw<{ id: string; name: string } | null>(null);

  /** Whether Forgejo is being asked for its repositories. */
  asking = $state(false);
  /** Why Forgejo's answer could not be kept. */
  askProblem = $state("");
  /** Why the last choice may not come back after a restart. */
  unsaved = $state("");
  /** What came of the last removal of a worktree: the branch that stays, or why it failed. */
  removal = $state.raw<(Worktree & ({ branch: string } | { why: string })) | null>(null);

  /** The repositories of the chosen host. */
  listed = $derived(this.view?.repositories.filter((one) => one[this.host].listed) ?? []);
  repository = $derived<Repository | undefined>(this.listed.find((one) => one.id === this.#chosen?.id));
  /** The chosen repository while the host doesn't list it, and whether it is gone from the PC too. */
  missing = $derived(
    this.#chosen && !this.repository ? { name: this.#chosen.name, isGone: !this.find(this.#chosen.id) } : null,
  );

  /** The repository used last, to suggest while the page was opened on none. */
  #lastUsed = $state("");
  suggestion = $derived(this.#chosen ? undefined : this.listed.find((one) => one.id === this.#lastUsed));

  #wanted: Wanted | null;
  #isClosed = false;
  /** Choices are saved one after the other, so the last one stays. */
  #saving: Promise<void> = Promise.resolve();

  /** `wanted`: a chat asked for this repository, or for none. */
  constructor(wanted: Wanted | null = null) {
    this.#wanted = wanted;
  }

  /** The repository with this ID as the last look saw it, on whichever host. */
  find(id: string): Repository | undefined {
    return this.view?.repositories.find((one) => one.id === id);
  }

  close(): void {
    this.#isClosed = true;
  }

  /**
   * Reads the repositories again, by a look that starts after this call. It
   * contacts no server; only the first one that succeeds then asks Forgejo.
   */
  look = oneAtATime(() => this.#read());

  async #read(): Promise<void> {
    if (this.#isClosed) return;
    try {
      const view = await invoke<ScreenView>("git_look");
      if (this.#isClosed) return;
      const isFirst = this.view === null;
      // Only the first one: later the owner may have chosen something else.
      if (isFirst) {
        this.host = view.last.host ?? this.host;
        this.#chosen = view.repositories.find((one) => one.id === view.last.repository) ?? null;
      }
      this.view = view;
      this.problem = null;
      if (isFirst) this.#openOnWanted(view.last.repository);
      if (isFirst) void this.askForgejo();
    } catch (error) {
      this.problem = { isGit: kindOf(error) === "no_git", why: reasonOf(error) };
    }
  }

  /** A chat's repository is shown on the other host if this one doesn't list it. */
  #openOnWanted(lastUsed: string | null): void {
    const wanted = this.#wanted;
    if (!wanted) return;
    if (wanted.repository === null) {
      this.#chosen = null;
      this.#lastUsed = lastUsed ?? "";
      return;
    }
    const found = this.find(wanted.repository);
    // Gone since: never another repository in its place.
    if (!found) {
      this.#chosen = null;
      return;
    }
    if (!found[this.host].listed) this.host = this.host === "forgejo" ? "github" : "forgejo";
    this.#chosen = found;
    this.#save();
  }

  /** Asks Forgejo for its repositories. A second call meanwhile does nothing. */
  async askForgejo(): Promise<void> {
    if (this.asking || this.#isClosed) return;
    this.asking = true;
    this.askProblem = "";
    try {
      await invoke("git_ask_forgejo");
    } catch (error) {
      this.askProblem = reasonOf(error);
    }
    await this.look();
    this.asking = false;
  }

  /** Says that the worktree has gone, and shows its project if the owner is still on it. */
  async removedWorktree(worktree: Worktree, { repository, branch }: RemovedWorktree): Promise<void> {
    await this.look();
    if (this.#chosen?.id === worktree.id) {
      const project = this.find(repository);
      if (project && !project[this.host].listed) this.host = this.host === "forgejo" ? "github" : "forgejo";
      this.chooseRepository(repository);
    }
    this.removal = { ...worktree, branch };
  }

  /** Says why a worktree was not removed, and looks at what is left. */
  async failedToRemove(worktree: Worktree, why: string): Promise<void> {
    this.removal = { ...worktree, why };
    await this.look();
  }

  /** Changes the host, and keeps the repository if the new host has it too. */
  chooseHost(host: Host): void {
    if (host === this.host) return;
    this.host = host;
    this.#save();
  }

  /** Changes the repository, never the host. */
  chooseRepository(id: string): void {
    const chosen = this.listed.find((one) => one.id === id);
    if (!chosen) return;
    this.removal = null;
    this.#chosen = chosen;
    this.#save();
  }

  /** Looks again, and shows a repository that may be new on this PC, on `host`. */
  async showRepository(host: Host, id: string): Promise<void> {
    await this.look();
    this.chooseHost(host);
    this.chooseRepository(id);
  }

  /**
   * The repository as the one-time GitHub-only question is about it, after a
   * look if this frame does not know it yet. Undefined if nothing is to be asked.
   */
  async toConfirm(id: string): Promise<Repository | undefined> {
    if (!this.find(id)?.to_confirm) await this.look();
    const repository = this.find(id);
    return repository?.to_confirm ? repository : undefined;
  }

  /**
   * The owner's answer to the one-time question: Forgejo has no copy of the
   * repository with the addresses it was `asked` about. The backend asks
   * Forgejo again, and this throws its reason if it refuses.
   */
  async confirmGitHubOnly(id: string, asked: string): Promise<void> {
    try {
      await invoke("git_confirm_github_only", { repository: id, asked });
    } finally {
      // Also after a refusal, which can mean that something has changed.
      await this.look();
    }
  }

  #save(): void {
    const choice = { host: this.host, repository: this.repository?.id ?? null };
    this.#saving = this.#saving
      .then(() => invoke<void>("git_remember", choice))
      .then(
        () => void (this.unsaved = ""),
        (error) => void (this.unsaved = reasonOf(error)),
      );
  }
}
