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
  }

  let { title, level = 2, hasLines, children }: Props = $props();

  /** In less, in pixels, two columns hold only a few letters each. */
  const WIDE_ENOUGH = 560;
  let width = $state(WIDE_ENOUGH);
  const isSplit = $derived(display.isSplit && width >= WIDE_ENOUGH);
</script>

<div class="head git-head" bind:clientWidth={width}>
  <svelte:element this={`h${level}`} class="title">{title}</svelte:element>
  {#if hasLines}
    <label><input type="checkbox" bind:checked={display.isSplit} /> Side by side</label>
  {/if}
</div>
{#if hasLines && display.isSplit && !isSplit}
  <p>The window is too narrow for side by side, so this is one column.</p>
{/if}
{@render children(isSplit)}

<style>
  .head {
    justify-content: space-between;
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
