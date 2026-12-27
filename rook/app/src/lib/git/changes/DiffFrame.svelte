<!--
  The name of a file above its diff, with the choice between one column and two.
  The Changes view and the history use it, and share that choice.
-->
<script lang="ts">
  import type { Snippet } from "svelte";
  import { display } from "./changes.svelte";

  interface Props {
    title: string;
    /** The title's place in the page's headings. */
    level?: 2 | 3;
    /** Whether there are lines to put side by side. */
    hasLines: boolean;
    /** The diff. It is told whether it has two columns. */
    children: Snippet<[boolean]>;
    /** How many lines it adds and removes, and the mark for what happened to the file. */
    counts?: { added: number; removed: number } | null;
    status?: string | undefined;
    /** What stands at the end of the bar. */
    actions?: Snippet;
  }

  let { title, level = 2, hasLines, children, counts = null, status, actions }: Props = $props();

  /** In less, in pixels, two columns hold only a few letters each. */
  const WIDE_ENOUGH = 560;
  let width = $state(WIDE_ENOUGH);
  const isSplit = $derived(display.isSplit && width >= WIDE_ENOUGH);
</script>

<div class="head git-head" bind:clientWidth={width}>
  {#if status}<span class="status" data-status={status} aria-hidden="true"></span>{/if}
  <svelte:element this={`h${level}`} class="title">{title}</svelte:element>
  {#if counts}
    <p class="counts">
      <span class="added" aria-hidden="true">+{counts.added}</span>
      <span class="removed" aria-hidden="true">−{counts.removed}</span>
      <span class="sr-only">{counts.added} lines added, {counts.removed} removed</span>
    </p>
  {/if}
  <div class="end">
    {#if hasLines}
      <label><input type="checkbox" bind:checked={display.isSplit} /> Side by side</label>
    {/if}
    {@render actions?.()}
  </div>
</div>
{#if hasLines && display.isSplit && !isSplit}
  <p>The window is too narrow for side by side, so this is one column.</p>
{/if}
{@render children(isSplit)}

<style>
  .head {
    flex-wrap: wrap;
  }
  .counts {
    flex: none;
    padding: 0;
    font-family: var(--mono);
  }
  .added {
    color: var(--positive);
  }
  .removed {
    color: var(--negative);
  }
  .end {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--c);
    margin-left: auto;
  }
  /* The editor's button stands in the bar, without a row of its own. */
  .end > :global(div) {
    padding: 0;
    border: 0;
  }
  /* The same look at either level. */
  .title {
    min-width: 0;
    margin: 0;
    padding-block: var(--a);
    font-size: var(--sm);
    font-weight: var(--primary-weight);
    letter-spacing: normal;
    overflow-wrap: anywhere;
  }
  label {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--a);
    color: var(--secondary);
    font-size: var(--xs);
  }
  p {
    padding: var(--a) var(--c);
    font-size: var(--xs);
  }
</style>
