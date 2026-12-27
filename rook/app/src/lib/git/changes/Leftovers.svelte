<!-- The files Rook seems to have left behind. Rook only names them, and never deletes one. -->
<script lang="ts">
  import { visibleLine } from "../../chat/text";
  import type { Changes } from "./changes.svelte";
  import { leftoverWords, nameOf } from "./words";

  let { changes }: { changes: Changes } = $props();

  const found = $derived(changes.leftovers);
</script>

<section aria-label="Files left by a stop">
  <!-- There before it is filled, so that a screen reader says it, and only once. -->
  <div role="status">
    {#if found.length > 0}
      <p><span aria-hidden="true">{"! "}</span>{leftoverWords(found.length)}</p>
    {/if}
    {#if changes.leftoversProblem}
      <p>
        <span aria-hidden="true">{"! "}</span>Rook can't look for files left by a stop: {visibleLine(changes.leftoversProblem)}
      </p>
    {/if}
  </div>
  {#if found.length > 0}
    <!-- Tab reaches it, so that a long list scrolls by keyboard. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <ul tabindex="0" aria-label="Files Rook left behind">
      {#each found as name (name.id)}
        <li>{nameOf(name)}</li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  section {
    flex: none;
    font-size: var(--xs);
    overflow-wrap: anywhere;
  }
  section:has(p, ul) {
    border-bottom: var(--line);
  }
  p {
    padding: var(--a) var(--c);
  }
  ul {
    max-height: var(--field-limit);
    margin: 0;
    padding: 0 var(--c) var(--a);
    overflow-y: auto;
    list-style: none;
  }
  /* Every space of a name shows. */
  li {
    white-space: pre-wrap;
  }
  ul:focus-visible {
    outline-offset: var(--ring-inset);
  }
</style>
