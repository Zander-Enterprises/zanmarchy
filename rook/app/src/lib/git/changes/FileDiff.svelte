<!-- The chosen file: what is not staged of it, and what is. -->
<script lang="ts">
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import type { Changes } from "./changes.svelte";
  import DiffFrame from "./DiffFrame.svelte";
  import DiffSide from "./DiffSide.svelte";
  import { nameOf } from "./words";

  let { changes }: { changes: Changes } = $props();

  const name = $derived(changes.chosen ? nameOf(changes.chosen) : "");
  const sides = $derived([changes.file?.unstaged, changes.file?.staged].filter((side) => !!side));
  const hasLines = $derived(sides.some(({ content }) => content.kind === "text" || content.kind === "raw_text"));
</script>

{#if !changes.chosen}
  <p>Choose a file to see what changed in it.</p>
{:else}
  <DiffFrame title={name} {hasLines}>
    {#snippet children(isSplit)}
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
        <div class="sides" role="group" aria-label="What changed in {name}" tabindex="0">
          {#each sides as diff (`${diff.path.id} ${diff.area}`)}
            <DiffSide {changes} {diff} {isSplit} />
          {:else}
            <p>There is nothing to show for this file.</p>
          {/each}
        </div>
      {/if}
    {/snippet}
  </DiffFrame>
{/if}

<style>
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
</style>
