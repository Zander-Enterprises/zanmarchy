<!-- Starts a session: a button that opens the choice of its folder. -->
<script lang="ts">
  import { tick } from "svelte";
  import Button from "../components/Button.svelte";
  import { type Projects, reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import ProjectSelect, { HOME, NONE } from "./ProjectSelect.svelte";
  import type { Sessions } from "./sessions.svelte";

  interface Props {
    sessions: Sessions;
    /** Shows the session that was started. */
    onstart: (session: number) => void;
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

  async function look() {
    try {
      const found = await sessions.projects();
      // Never Home in place of a project that has gone.
      if (chosen !== HOME && chosen !== NONE && !found.names.includes(chosen)) chosen = NONE;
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
    void look();
    await tick();
    select?.focus();
  }

  /** For the key: opens the choice of the folder, or goes back to one that is open. */
  export function choose() {
    if (isOpen) select?.focus();
    else void open();
  }

  async function close() {
    isOpen = false;
    await tick();
    opener?.querySelector("button")?.focus();
  }

  async function start() {
    if (chosen === NONE || isStarting) return;
    isStarting = true;
    failed = "";
    try {
      const session = await sessions.start(chosen === HOME ? { kind: "home" } : { kind: "project", name: chosen });
      isOpen = false;
      onstart(session);
    } catch (error) {
      failed = reasonOf(error);
      await look();
      select?.focus();
    } finally {
      isStarting = false;
    }
  }

  function pressed(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented) return;
    event.preventDefault();
    void close();
  }
</script>

{#if isOpen}
  <!-- Escape comes here from the controls inside. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div class="form" role="group" aria-label="New session" onkeydown={pressed}>
    <ProjectSelect bind:this={select} bind:chosen label="Folder" {projects} {problem} offersHome />
    {#if chosen === HOME}
      <p id={placeId}>Broad access: a Home session works in your whole home folder.</p>
    {:else if chosen !== NONE && projects}
      <!-- The real path, if the Projects folder is a link. -->
      <p id={placeId}>Works in {visible(`${projects.real}/${chosen}`)}.</p>
    {/if}
    {#if failed}
      <p class="failed" role="alert"><span aria-hidden="true">{"! "}</span>No session was started: {visible(failed)}</p>
    {/if}
    <div class="row">
      <Button
        form="primary"
        disabled={chosen === NONE || isStarting}
        describedBy={chosen === NONE ? undefined : placeId}
        onclick={start}>Start session</Button
      >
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
