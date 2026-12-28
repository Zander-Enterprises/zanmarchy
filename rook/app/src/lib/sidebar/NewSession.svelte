<!-- Starts a session: a button that opens the choice of its folder, or of a new worktree. -->
<script lang="ts">
  import { tick } from "svelte";
  import Button from "../components/Button.svelte";
  import { type FolderPick, type Projects, reasonOf, type WorktreeStart } from "../chat/protocol";
  import { visible } from "../chat/text";
  import { atEnter, isForInputMethod } from "../git/focus";
  import ForgetFolder from "./ForgetFolder.svelte";
  import ProjectSelect, { HOME,NONE, offeredBy, pickedOf, pickedValue } from "./ProjectSelect.svelte";
  import type { Sessions } from "./sessions.svelte";

  interface Props {
    sessions: Sessions;
    /** Shows the session that was started; `words` are for its text box. */
    onstart: (session: number, words: string) => void;
  }

  let { sessions, onstart }: Props = $props();

  const placeId = $props.id();
  let isOpen = $state(false);
  let chosen = $state(HOME);
  let projects = $state.raw<Projects | null>(null);
  /** Why the projects can't be listed. */
  let problem = $state("");
  /** Why no session was started. */
  let failed = $state("");
  let isStarting = $state(false);
  let opener = $state<HTMLElement>();
  let select = $state<ReturnType<typeof ProjectSelect>>();
  let isNewWorktree = $state(false);
  /** What the new worktree is for. */
  let task = $state("");
  /** What it would start from; null while unknown. */
  let from = $state.raw<WorktreeStart | null>(null);
  /** Why none can be made. */
  let fromProblem = $state("");
  let field = $state<HTMLInputElement>();

  /** A folder the owner chose elsewhere, if that is what the list has. No worktree is made of one. */
  const picked = $derived(pickedOf(chosen));
  const pickedFolder = $derived(projects?.picked.find((folder) => pickedValue(folder.project) === chosen));
  const project = $derived(chosen === HOME || chosen === NONE || picked ? "" : chosen);
  const worktreeOf = $derived(isNewWorktree ? project : "");
  /** What Start would ask for; null while it can't start. */
  const pick = $derived.by((): FolderPick | null => {
    if (chosen === NONE) return null;
    if (chosen === HOME) return { kind: "home" };
    if (picked) return picked;
    if (!isNewWorktree) return { kind: "project", name: chosen };
    const words = task.trim();
    return words && from ? { kind: "new_worktree", project: chosen, task: words } : null;
  });

  $effect(() => {
    const asked = worktreeOf;
    from = null;
    fromProblem = "";
    if (!asked) return;
    // An answer for a project that is no longer chosen is dropped.
    let isLate = false;
    sessions.worktreeStart(asked).then(
      (found) => {
        if (!isLate) from = found;
      },
      (error) => {
        if (!isLate) fromProblem = reasonOf(error);
      },
    );
    return () => (isLate = true);
  });

  async function look() {
    try {
      const found = await sessions.projects();
      // Never Home in place of a project that has gone.
      if (chosen !== HOME && chosen !== NONE && !offeredBy(found).includes(chosen)) chosen = NONE;
      projects = found;
      problem = "";
    } catch (error) {
      if (chosen !== HOME) chosen = NONE;
      projects = null;
      problem = reasonOf(error);
    }
  }

  async function open() {
    isOpen = true;
    chosen = HOME;
    projects = null;
    problem = "";
    failed = "";
    isNewWorktree = false;
    task = "";
    void look();
    await tick();
    select?.focus();
  }

  /** For the key: opens the choice of the folder, or goes back to one that is open. */
  export function choose() {
    if (isOpen) select?.focus();
    else void open();
  }

  async function forgotten() {
    await look();
    select?.focus();
  }

  async function close() {
    isOpen = false;
    await tick();
    opener?.querySelector("button")?.focus();
  }

  /**
   * Shows the session that `starting` gives, with `words` for its text box. With null
   * none was started and the form stays.
   */
  async function begin(starting: () => Promise<number | null>, words: string) {
    if (isStarting) return;
    isStarting = true;
    failed = "";
    try {
      const session = await starting();
      if (session === null) return;
      isOpen = false;
      onstart(session, words);
    } catch (error) {
      failed = reasonOf(error);
      await look();
      (field ?? select)?.focus();
    } finally {
      isStarting = false;
    }
  }

  /** In what the form has. */
  function start() {
    const asked = pick;
    if (!asked) return;
    void begin(() => sessions.start(asked), asked.kind === "new_worktree" ? asked.task : "");
  }

  /** In a folder from the system's folder chooser, which becomes a project. */
  function chooseFolder() {
    void begin(() => sessions.startChosen(), "");
  }

  function pressed(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented || isForInputMethod(event)) return;
    event.preventDefault();
    void close();
  }
</script>

{#if isOpen}
  <!-- Escape comes here from the controls inside. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div class="form" role="group" aria-label="New session" onkeydown={pressed}>
    <ProjectSelect bind:this={select} bind:chosen label="Folder" {projects} {problem} offersHome offersPicked />
    {#if chosen === HOME}
      <p id={placeId}>Broad access: a Home session works in your whole home folder.</p>
    {:else if picked && projects}
      <!-- No choice of a worktree here: one is made only of a project of the projects folder. -->
      <p id={placeId}>Works in {visible(pickedFolder?.path ?? "")}.</p>
      {#if pickedFolder}
        <ForgetFolder {sessions} folder={pickedFolder} onforgotten={forgotten} />
      {/if}
    {:else if chosen !== NONE && projects}
      <fieldset>
        <legend>Where it works</legend>
        <label class="choice">
          <input type="radio" name="{placeId}-where" value={false} bind:group={isNewWorktree} />
          In the project folder
        </label>
        <label class="choice">
          <input type="radio" name="{placeId}-where" value={true} bind:group={isNewWorktree} />
          In a new worktree
        </label>
      </fieldset>
      {#if !isNewWorktree}
        <!-- The real path, if the Projects folder is a link. -->
        <p id={placeId}>Works in {visible(`${projects.real}/${chosen}`)}.</p>
      {:else}
        <label class="task">
          <span>What should be done?</span>
          <input
            type="text"
            autocomplete="off"
            readonly={isStarting}
            aria-describedby={placeId}
            bind:this={field}
            bind:value={task}
            onkeydown={(event) => atEnter(event, start)}
          />
        </label>
        <div id={placeId}>
          {#if fromProblem}
            <p class="failed" role="alert"><span aria-hidden="true">{"! "}</span>{visible(fromProblem)}</p>
          {:else if from}
            <p>Starts from {visible(from.branch)}: {visible(from.title)}.</p>
            <p>Your uncommitted changes and ignored files, such as .env, are not in it.</p>
          {:else}
            <p>Looking where it would start…</p>
          {/if}
        </div>
      {/if}
    {/if}
    {#if failed}
      <p class="failed" role="alert"><span aria-hidden="true">{"! "}</span>No session was started: {visible(failed)}</p>
    {/if}
    <div class="row">
      <Button
        form="primary"
        disabled={!pick || isStarting}
        describedBy={chosen === NONE ? undefined : placeId}
        onclick={start}>Start session</Button
      >
      <!-- The system's own folder chooser. The folder picked there becomes a project. -->
      <Button disabled={isStarting} onclick={chooseFolder}>Choose a folder…</Button>
      <Button form="ghost" onclick={close}>Cancel</Button>
    </div>
  </div>
{:else}
  <div class="opener" title="New session (Ctrl+N)" bind:this={opener}><Button onclick={open}>New session</Button></div>
{/if}

<style>
  .form,
  .opener {
    margin-bottom: var(--b);
  }
  .form {
    display: grid;
    gap: var(--b);
  }
  fieldset {
    min-width: 0;
    margin: 0;
    padding: 0;
    border: none;
  }
  legend {
    padding: 0;
  }
  .choice {
    display: flex;
    align-items: center;
    gap: var(--a);
    min-height: var(--hit);
  }
  .task {
    display: grid;
    gap: var(--a);
  }
  input[type="text"] {
    width: 100%;
  }
  p {
    color: var(--secondary);
    font-size: var(--xs);
    overflow-wrap: anywhere;
  }
  .failed {
    color: var(--primary);
    font-weight: var(--strong-weight);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
