<!--
  The choice of a folder: Home, where it is offered, and the projects. The backend
  lists them and checks the choice again, so nothing here decides what is allowed.
-->
<script lang="ts" module>
  /** Values for what is no project. No folder's name has a slash. */
  export const HOME = "/home";
  export const NONE = "/none";

  const PICKED = "/picked/";

  /** The value for a folder the owner chose elsewhere, by its number. */
  export const pickedValue = (project: number) => `${PICKED}${project}`;

  /** What starts a session in the chosen folder of this value; undefined for any other value. */
  export function pickedOf(value: string): { kind: "picked"; project: number } | undefined {
    if (!value.startsWith(PICKED)) return undefined;
    return { kind: "picked", project: Number(value.slice(PICKED.length)) };
  }
</script>

<script lang="ts">
  import type { Projects } from "../chat/protocol";
  import { visible } from "../chat/text";

  interface Props {
    label: string;
    /** Null while they are read, or if they can't be. */
    projects: Projects | null;
    /** Why there are none; empty if there are, or while they are read. */
    problem: string;
    chosen: string;
    offersHome?: boolean;
    /** Also the folders the owner chose elsewhere, by their paths. */
    offersPicked?: boolean;
  }

  let { label, projects, problem, chosen = $bindable(), offersHome = false, offersPicked = false }: Props = $props();

  const notesId = $props.id();
  const hasNotes = $derived(projects === null || projects.names.length === 0 || projects.left_out > 0);
  let select: HTMLSelectElement;

  export function focus() {
    select.focus();
  }
</script>

<label>
  <span>{label}</span>
  <select
    bind:this={select}
    value={chosen}
    aria-describedby={hasNotes ? notesId : undefined}
    onchange={() => (chosen = select.value)}
  >
    {#if chosen === NONE}
      <option value={NONE}>Choose a folder</option>
    {/if}
    {#if offersHome}
      <option value={HOME}>Home (broad access)</option>
    {/if}
    {#each projects?.names ?? [] as name (name)}
      <option value={name}>{name}</option>
    {/each}
    {#if offersPicked}
      {#each projects?.picked ?? [] as folder (folder.project)}
        <option value={pickedValue(folder.project)}>{visible(folder.path)}</option>
      {/each}
    {/if}
  </select>
</label>
{#if hasNotes}
  <div id={notesId}>
    {#if problem}
      <p>No project can be chosen: {visible(problem)}</p>
    {:else if projects === null}
      <p>Looking for projects…</p>
    {:else}
      {#if projects.names.length === 0}
        <p>There are no folders in {visible(projects.real)}.</p>
      {/if}
      {#if projects.left_out > 0}
        <p>
          Not offered: {projects.left_out}
          {projects.left_out === 1
            ? "entry there that can't be read, or is a link, or has a name that can't be shown."
            : "entries there that can't be read, or are links, or have a name that can't be shown."}
        </p>
      {/if}
    {/if}
  </div>
{/if}

<style>
  label {
    display: grid;
    gap: var(--a);
  }
  select {
    width: 100%;
  }
  p {
    color: var(--secondary);
    font-size: var(--xs);
    overflow-wrap: anywhere;
  }
</style>
