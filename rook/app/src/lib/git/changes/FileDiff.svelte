<!-- The chosen file: what is not staged of it, and what is. -->
<script lang="ts">
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import { type Changes, display } from "./changes.svelte";
  import DiffSide from "./DiffSide.svelte";
  import { nameOf } from "./words";

  let { changes }: { changes: Changes } = $props();

  /** In less, in pixels, two columns hold only a few letters each. */
  const WIDE_ENOUGH = 560;
  let width = $state(WIDE_ENOUGH);
  const isSplit = $derived(display.isSplit && width >= WIDE_ENOUGH);

  const sides =$derived([changes.file?.unstaged, changes.file?.staged].filter((side) => !!side));
  const hasLines = $derived(sides.some(({ content }) => content.kind === "text" || content.kind === "raw_text"));
</script>

{#if !changes.chosen}
  <p>Choose a file to see what changed in it.</p>
{:else}
  <div class="head" bind:clientWidth={width}>
    <h2>{nameOf(changes.chosen)}</h2>
    {#if hasLines}
      <label><input type="checkbox" bind:checked={display.isSplit} /> Side by side</label>
    {/if}
  </div>
  {#if hasLines && display.isSplit && !isSplit}
    <p>The window is too narrow for side by side, so this is one column.</p>
  {/if}
  {#if changes.fileProblem}
    <ErrorPanel title="This file can't be shown" reason={visible(changes.fileProblem)}>
      <Button onclick={() => changes.again()}>Try again</Button>
    </ErrorPanel>
  {:else if !changes.file}
    <Spinner>Reading the file…</Spinner>
  {:else}
    <!-- It scrolls by itself, so the commit box below is never far. Focusable,
         so that the keyboard can scroll it. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class="sides" role="group" aria-label="What changed in {nameOf(changes.chosen)}" tabindex="0">
      {#each sides as diff (`${diff.path.id} ${diff.area}`)}
        <DiffSide {changes} {diff} {isSplit} />
      {:else}
        <p>There is nothing to show for this file.</p>
      {/each}
    </div>
  {/if}
{/if}

<style>
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--b);
  }
  .sides {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--d);
    max-height: calc(var(--window) * 0.6);
    padding: var(--b);
    overflow-y: auto;
    border: var(--line);
    border-radius: var(--r);
  }
  h2 {
    min-width: 0;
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
