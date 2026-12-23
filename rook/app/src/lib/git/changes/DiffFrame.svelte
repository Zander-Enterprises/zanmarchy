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

<div class="head" bind:clientWidth={width}>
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
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--b);
  }
  /* The same look at either level. */
  .title {
    min-width: 0;
    margin: 0;
    font-size: var(--lead);
    font-weight: var(--lead-weight);
    letter-spacing: var(--lead-tracking);
    overflow-wrap: anywhere;
  }
  label {
    display: flex;
    align-items: center;
    gap: var(--b);
    min-height: var(--hit);
    font-size: var(--sm);
  }
</style>
