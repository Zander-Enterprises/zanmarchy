<!--
  The stashes of the repository on the Changes view: put all changes aside under a
  name, list them, look into one, restore it or delete it. Below the changed files,
  as GitHub Desktop shows them.
-->
<script lang="ts">
  import { tick, untrack } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { reasonOf } from "../../chat/protocol";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import { gate } from "../atWork.svelte";
  import type { Changes } from "../changes/changes.svelte";
  import type { CommittedDiff } from "../changes/protocol";
  import { nameOf } from "../changes/words";
  import { atEnter, hasNoFocus } from "../focus";
  import CommitDiff from "../history/CommitDiff.svelte";
  import PathName from "../PathName.svelte";
  import ConfirmQuestion from "../sync/ConfirmQuestion.svelte";
  import type { Question } from "../sync/protocol";
  import type { Contents, Deleted, PutResult, Restored, Stash, StashDiff, StashFile } from "./protocol";
  import { contentsWords, deletedWords, filesOf, putAsideWords, restoredWords, stashName, stashTime } from "./words";

  let { changes }: { changes: Changes } = $props();

  let section = $state<HTMLElement>();
  let stashes = $state.raw<Stash[] | null>(null);
  let problem = $state("");
  let news = $state("");
  let refusals = $state.raw<string[]>([]);
  let isBusy = $state("");

  /** The stash that is looked into, by its commit. */
  let open = $state<string | null>(null);
  let contents = $state.raw<Contents | null>(null);
  let file = $state.raw<StashDiff | null>(null);
  let fileProblem = $state("");

  let isNaming = $state(false);
  let name = $state("");
  let nameField = $state<HTMLInputElement>();
  let askedDelete = $state.raw<{ stash: Stash; question: Question } | null>(null);

  // Changes are put aside from other places too, and each new look may follow that.
  $effect(() => {
    void changes.look;
    untrack(() => void load());
  });

  async function load(): Promise<void> {
    try {
      stashes = await invoke<Stash[]>("git_stash_list", { repository: changes.repository });
      problem = "";
    } catch (error) {
      problem = reasonOf(error);
    }
  }

  /** Gives the focus back to `from`, or else to the top of the list, if it was lost. */
  async function keepFocus(from: Element | null = null): Promise<void> {
    await tick();
    if (!hasNoFocus()) return;
    if (from instanceof HTMLElement && from.isConnected) return from.focus();
    (section?.querySelector<HTMLElement>(".head button") ?? section)?.focus();
  }

  function clearMessages(): void {
    news = "";
    refusals = [];
  }

  async function beginNaming(): Promise<void> {
    isNaming = true;
    name = "";
    await tick();
    nameField?.focus();
  }

  async function cancelNaming(): Promise<void> {
    isNaming = false;
    name = "";
    await keepFocus();
  }

  async function putAside(): Promise<void> {
    if (isBusy !== "" || !(await gate.pass(changes.repository, "Put changes aside"))) return;
    isBusy = "Putting the changes aside…";
    clearMessages();
    try {
      const args = { repository: changes.repository, name };
      const done = await changes.asOwn(async () => {
        const done = await invoke<PutResult>("git_stash_put_aside", args).catch((error) => {
          changes.askForLeftovers();
          throw error;
        });
        // A file that couldn't be cleared can leave one behind.
        if (done.stayed.length > 0) changes.askForLeftovers();
        return done;
      });
      news = putAsideWords(done);
      isNaming = false;
      name = "";
    } catch (error) {
      refusals = [reasonOf(error)];
    }
    await load();
    isBusy = "";
    await keepFocus();
  }

  async function toggle(stash: Stash): Promise<void> {
    if (open === stash.commit) {
      open = null;
      contents = null;
      file = null;
      return;
    }
    open = stash.commit;
    contents = null;
    file = null;
    fileProblem = "";
    // An answer for a stash that is not open any more is dropped, or it would show as another's.
    try {
      const found = await invoke<Contents>("git_stash_contents", {
        repository: changes.repository,
        commit: stash.commit,
      });
      if (open === stash.commit) contents = found;
    } catch (error) {
      if (open !== stash.commit) return;
      open = null;
      refusals = [reasonOf(error)];
      await load();
    }
  }

  /** The newest file that was asked for. */
  let wanted = "";

  async function choose(fileInfo: StashFile, stash: Stash): Promise<void> {
    file = null;
    fileProblem = "";
    const asked = `${stash.commit} ${fileInfo.path.id}`;
    wanted = asked;
    try {
      const found = await invoke<CommittedDiff | null>("git_stash_file", {
        repository: changes.repository,
        commit: stash.commit,
        file: fileInfo.path.id,
      });
      if (wanted === asked && open === stash.commit) file = found;
    } catch (error) {
      if (wanted === asked && open === stash.commit) fileProblem = reasonOf(error);
    }
  }

  async function restore(stash: Stash): Promise<void> {
    const from = document.activeElement;
    if (isBusy !== "" || !(await gate.pass(changes.repository, "Restore stash"))) return;
    isBusy = "Restoring the stash…";
    clearMessages();
    try {
      const args = { repository: changes.repository, commit: stash.commit };
      news = restoredWords(await changes.asOwn(() => invoke<Restored>("git_stash_restore", args)));
    } catch (error) {
      refusals = [reasonOf(error)];
    }
    await load();
    isBusy = "";
    await keepFocus(from);
  }

  async function askDelete(stash: Stash): Promise<void> {
    if (isBusy !== "") return;
    clearMessages();
    try {
      const question = await invoke<Question>("git_stash_ask_delete", {
        repository: changes.repository,
        commit: stash.commit,
      });
      askedDelete = { stash, question };
    } catch (error) {
      refusals = [reasonOf(error)];
      await load();
    }
  }

  async function answerDelete(isConfirmed: boolean): Promise<void> {
    const asked = askedDelete;
    askedDelete = null;
    if (!asked || !isConfirmed) {
      await keepFocus();
      return;
    }
    isBusy = "Deleting the stash…";
    clearMessages();
    try {
      const done = await invoke<Deleted>("git_stash_delete", {
        repository: changes.repository,
        commit: asked.stash.commit,
        token: asked.question.token,
      });
      news = deletedWords(done, asked.stash);
      if (open === asked.stash.commit) {
        open = null;
        contents = null;
        file = null;
      }
    } catch (error) {
      refusals = [reasonOf(error)];
    }
    // Also after a failure: the list may not be as it was.
    await load();
    isBusy = "";
    await keepFocus();
  }
</script>

<section bind:this={section} tabindex="-1" aria-label="Stashes">
  <div class="head git-head">
    <h2>Stashes</h2>
    {#if !isNaming}
      <Button form="ghost" onclick={() => void beginNaming()}>Put changes aside…</Button>
    {/if}
  </div>

  {#if isNaming}
    <form
      class="name"
      onsubmit={(event) => {
        event.preventDefault();
        void putAside();
      }}
    >
      <label>
        <span>Stash name</span>
        <input
          type="text"
          autocomplete="off"
          spellcheck="false"
          bind:this={nameField}
          bind:value={name}
          onkeydown={(event) => atEnter(event, () => void putAside())}
        />
      </label>
      <div class="row">
        <Button form="primary" disabled={isBusy !== ""} onclick={() => void putAside()}>Put changes aside</Button>
        <Button disabled={isBusy !== ""} onclick={() => void cancelNaming()}>Cancel</Button>
      </div>
    </form>
  {/if}

  <p role="status">{news}</p>
  {#if refusals.length > 0}
    <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(refusals.join("\n"))}</p>
  {/if}
  {#if problem}
    <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(problem)}</p>
  {/if}
  {#if isBusy}<Spinner>{isBusy}</Spinner>{/if}

  {#if stashes && stashes.length === 0}
    <p class="none">No stashes.</p>
  {/if}
  {#if stashes && stashes.length > 0}
    <ul>
      {#each stashes as stash (stash.commit)}
        <li>
          <button type="button" class="stash" aria-expanded={open === stash.commit} onclick={() => void toggle(stash)}>
            <span>{stashName(stash)}</span>
            {#if stash.time !== null}<span class="when">{stashTime(stash.time)}</span>{/if}
          </button>
          {#if open === stash.commit}
            <div class="details">
              {#if contents}
                <p class="note">{contentsWords(contents)}</p>
                {#if filesOf(contents).length > 0}
                  <ul class="files">
                    {#each filesOf(contents) as entry (entry.key)}
                      <li>
                        <button type="button" class="file" onclick={() => void choose(entry.file, stash)}>
                          <PathName path={nameOf(entry.file.path)} />
                          {#if entry.isNew}<span class="mark">new</span>{/if}
                        </button>
                      </li>
                    {/each}
                  </ul>
                {/if}
                {#if fileProblem}
                  <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(fileProblem)}</p>
                {/if}
                {#if file}
                  <h3>{nameOf(file.path)}</h3>
                  <CommitDiff diff={file} isSplit={false} />
                {/if}
              {:else}
                <Spinner>Reading the stash…</Spinner>
              {/if}
              <div class="row">
                <Button form="primary" disabled={isBusy !== ""} onclick={() => void restore(stash)}>Restore stash</Button>
                <Button form="danger" disabled={isBusy !== ""} onclick={() => void askDelete(stash)}>Delete stash…</Button>
              </div>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

{#if askedDelete}
  <!-- Its own for each question, so that it starts on Cancel. -->
  {#key askedDelete.question.token}
    <ConfirmQuestion
      title="Delete this stash?"
      yes="Delete stash"
      byEnter={false}
      question={{ ...askedDelete.question, isAgain: false }}
      onanswer={(isConfirmed) => void answerDelete(isConfirmed)}
    />
  {/key}
{/if}

<style>
  section {
    display: flex;
    flex: 0 1 auto;
    flex-direction: column;
    min-height: var(--git-tabs);
    max-height: 45%;
    overflow-y: auto;
    border-top: var(--line);
    font-size: var(--sm);
  }
  .head {
    flex-wrap: wrap;
    gap: var(--b);
    padding-inline: var(--c);
  }
  h2 {
    flex: 1;
    margin: 0;
    color: var(--secondary);
    font-size: var(--xs);
    font-weight: var(--strong-weight);
  }
  .name {
    display: grid;
    gap: var(--a);
    padding: var(--a) var(--c);
  }
  .name .row {
    padding: 0;
  }
  label {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--a);
  }
  input {
    min-width: 0;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
    padding: var(--a) var(--c);
  }
  ul {
    min-height: 0;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }
  .stash,
  .file {
    display: flex;
    align-items: center;
    gap: var(--b);
    width: 100%;
    min-height: var(--git-row);
    padding: 0 var(--c);
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .stash:focus-visible,
  .file:focus-visible {
    outline-offset: var(--ring-inset);
  }
  /* The name, and under it when it was put aside. */
  .stash {
    flex-direction: column;
    align-items: flex-start;
    justify-content: center;
    gap: 0;
    padding-block: var(--a);
    overflow-wrap: anywhere;
  }
  .when,
  .mark,
  .note,
  .none {
    color: var(--secondary);
    font-size: var(--xs);
  }
  .details {
    border-top: var(--line);
  }
  .note {
    padding: var(--a) var(--c);
  }
  .files {
    border-top: var(--line);
  }
  h3 {
    margin: 0;
    padding: var(--a) var(--c);
    color: var(--secondary);
    font-size: var(--xs);
    font-weight: var(--strong-weight);
    overflow-wrap: anywhere;
  }
  p {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
</style>
