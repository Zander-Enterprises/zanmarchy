<!--
  Binds a project session whose folder has gone to the folder it is in now. Rook
  can't know that the two are the same project, so the owner sees both paths.
-->
<script lang="ts">
  import { onMount, tick } from "svelte";
  import Button from "../components/Button.svelte";
  import { type PickedProject, type Projects, reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import ForgetFolder from "./ForgetFolder.svelte";
  import ProjectSelect, { NONE,offeredBy, pickedOf, pickedValue } from "./ProjectSelect.svelte";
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
  /** Waiting for the system's chooser, or for the relink. */
  let isBusy = $state(false);
  let select = $state<ReturnType<typeof ProjectSelect>>();
  /** A folder just chosen outside the projects folder. */
  let other = $state.raw<PickedProject>();

  /** The chosen folder, if it is one kept outside the projects folder. */
  const picked = $derived(
    [other, ...(projects?.picked ?? [])].find((folder) => folder && pickedValue(folder.project) === chosen),
  );
  const to = $derived(picked?.path ?? (chosen === NONE || !projects ? "" : `${projects.path}/${chosen}`));
  const others = $derived(sessions.list.filter((entry) => entry.folder.path === to).length);

  async function look() {
    try {
      const found = await sessions.projects();
      if (!offeredBy(found).includes(chosen)) chosen = NONE;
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
    if (!to || isBusy) return;
    isBusy = true;
    failed = "";
    try {
      await sessions.relink(session, from, pickedOf(chosen) ?? { kind: "project", name: chosen });
      ondone(session);
    } catch (error) {
      failed = reasonOf(error);
      // It stays chosen only if the list still has it.
      other = undefined;
      await look();
      // Null if the owner has gone to another session meanwhile.
      select?.focus();
    } finally {
      isBusy = false;
    }
  }

  /** With the system's folder chooser. It only picks: the owner still sees both paths first. */
  async function choose() {
    if (isBusy) return;
    isBusy = true;
    failed = "";
    try {
      const folder = await sessions.choose();
      if (!folder) return;
      other = folder.kind === "picked" ? folder : undefined;
      await look();
      // A name the list has lost meanwhile would show as nothing at all.
      if (folder.kind === "picked") chosen = pickedValue(folder.project);
      else chosen = projects?.names.includes(folder.name) ? folder.name : NONE;
    } catch (error) {
      failed = reasonOf(error);
    } finally {
      isBusy = false;
      select?.focus();
    }
  }

  async function forgotten() {
    other = undefined;
    await look();
    select?.focus();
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
  <ProjectSelect
    bind:this={select}
    bind:chosen
    label="Where the project is now"
    {projects}
    {problem}
    offersPicked
    {other}
  />
  {#if picked}
    <ForgetFolder {sessions} folder={picked} onforgotten={forgotten} />
  {/if}
  <div class="facts" id={factsId}>
    <dl>
      <dt>Old folder</dt>
      <dd><code>{visible(from)}</code></dd>
      {#if to}
        <dt>New folder</dt>
        <dd><code>{visible(to)}</code></dd>
        {#if !picked && projects && projects.real !== projects.path}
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
      disabled={!to || isBusy}
      describedBy={factsId}
      onclick={relink}>Use the new folder</Button
    >
    <Button disabled={isBusy} onclick={choose}>Choose a folder…</Button>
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
