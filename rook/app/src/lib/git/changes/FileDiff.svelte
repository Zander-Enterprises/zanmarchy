<!-- The chosen file: what is not staged of it, and what is. -->
<script lang="ts">
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import OpenInEditor from "../../editor/OpenInEditor.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import type { Changes } from "./changes.svelte";
  import DiffFrame from "./DiffFrame.svelte";
  import DiffSide from "./DiffSide.svelte";
  import { lineCounts, nameOf, statusOf } from "./words";

  /** `total`: how many files have changes. */
  let { changes, total }: { changes: Changes; total: number } = $props();

  const name = $derived(changes.chosen ? nameOf(changes.chosen) : "");
  const sides = $derived([changes.file?.unstaged, changes.file?.staged].filter((side) => !!side));
  const hasLines = $derived(sides.some(({ content }) => content.kind === "text" || content.kind === "raw_text"));
  const change = $derived(changes.look?.status.changes.find(({ path }) => path.id === changes.chosen?.id));
  const counts = $derived(lineCounts(sides.map((side) => side.content)));
</script>

{#if !changes.chosen}
  <div class="git-empty">
    {#if total === 0}
      <strong>No local changes</strong>
      <p>Nothing has changed.</p>
    {:else}
      <p>Choose a file to see what changed in it.</p>
    {/if}
  </div>
{:else}
  <DiffFrame title={name} {hasLines} {counts} status={change && statusOf(change)}>
    {#snippet actions()}
      <OpenInEditor repository={changes.repository} {change} />
    {/snippet}
    {#snippet children(isSplit)}
      {#if changes.fileProblem}
        <ErrorPanel title="This file can't be shown" reason={visible(changes.fileProblem)}>
          <Button onclick={() => changes.again()}>Try again</Button>
        </ErrorPanel>
      {:else if !changes.file}
        <Spinner>Reading the file…</Spinner>
      {:else}
        <!-- It scrolls by itself. Focusable, so that the keyboard can scroll it. -->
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
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .sides:focus-visible {
    outline-offset: var(--ring-inset);
  }
</style>
