<!--
  Binds a project session whose folder has gone to the folder it is in now. Rook
  can't know that the two are the same project, so the owner sees both paths.
-->
<script lang="ts">
  import { onMount, tick } from "svelte";
  import Button from "../components/Button.svelte";
  import { type Projects, reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import ProjectSelect, { NONE } from "./ProjectSelect.svelte";
  import type { Sessions } from "./sessions.svelte";

  interface Props {
    sessions: Sessions;
    session: number;
    /** The folder that has gone. */
    from: string;
    /** After the session has its new folder. */
    ondone: (session: number) => void;
    oncancel: () => void;
  }

  let { sessions, session, from, ondone, oncancel }: Props = $props();

  const factsId = $props.id();
  let chosen = $state(NONE);
  let projects = $state.raw<Projects | null>(null);
  /** Why the projects can't be listed. */
  let problem = $state("");
  /** Why the session wasn't relinked. */
  let failed = $state("");
  let isSaving = $state(false);
  let select = $state<ReturnType<typeof ProjectSelect>>();

  const to = $derived(chosen === NONE || !projects ? "" : `${projects.path}/${chosen}`);
  const others = $derived(sessions.list.filter((entry) => entry.folder.path === to).length);

  async function look() {
    try {
      const found = await sessions.projects();
      if (!found.names.includes(chosen)) chosen = NONE;
      projects = found;
      problem = "";
    } catch (error) {
      chosen = NONE;
      projects = null;
      problem = reasonOf(error);
    }
  }

  onMount(async () => {
    void look();
    await tick();
    select?.focus();
  });

  async function relink() {
    if (chosen === NONE || isSaving) return;
    isSaving = true;
    failed = "";
    try {
      await sessions.relink(session, from, chosen);
      ondone(session);
    } catch (error) {
      failed = reasonOf(error);
      await look();
      // Null if the owner has gone to another session meanwhile.
      select?.focus();
    } finally {
      isSaving = false;
    }
  }

  function pressed(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented) return;
    event.preventDefault();
    oncancel();
  }
</script>

<!-- Escape comes here from the controls inside. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="form" role="group" aria-label="Relink the folder" onkeydown={pressed}>
  <ProjectSelect bind:this={select} bind:chosen label="Where the project is now" {projects} {problem} />
  <div class="facts" id={factsId}>
    <dl>
      <dt>Old folder</dt>
      <dd><code>{visible(from)}</code></dd>
      {#if to && projects}
        <dt>New folder</dt>
        <dd><code>{visible(to)}</code></dd>
        {#if projects.real !== projects.path}
          <dt>It is really at</dt>
          <dd><code>{visible(`${projects.real}/${chosen}`)}</code></dd>
        {/if}
      {/if}
    </dl>
    {#if to}
      <p>
        Rook can't tell whether this is the same project: it knows only the two paths. The conversation keeps its
        history, where files may still be named by their old paths, and works in the new folder from now on. Your next
        message also gives the model the newest earlier messages.
      </p>
      {#if others > 0}
        <p>{others === 1 ? "Another session works" : `${others} other sessions work`} in this folder already.</p>
      {/if}
    {/if}
  </div>
  {#if failed}
    <p class="failed" role="alert"><span aria-hidden="true">{"! "}</span>Nothing was changed: {visible(failed)}</p>
  {/if}
  <div class="row">
    <Button
      form="primary"
      disabled={chosen === NONE || isSaving}
      describedBy={factsId}
      onclick={relink}>Use the new folder</Button
    >
    <Button form="ghost" onclick={oncancel}>Cancel</Button>
  </div>
</div>

<style>
  .form,
  .facts,
  dl {
    display: grid;
    gap: var(--b);
  }
  dl {
    grid-template-columns: auto minmax(0, 1fr);
    margin: 0;
  }
  dd {
    margin: 0;
  }
  dt,
  p {
    color: var(--secondary);
    font-size: var(--sm);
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
