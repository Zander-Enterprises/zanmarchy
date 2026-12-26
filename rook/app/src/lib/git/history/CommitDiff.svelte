<!-- The lines a commit changed in one file, by the Changes view's display, only to read. -->
<script lang="ts">
  import { tick } from "svelte";
  import Button from "../../components/Button.svelte";
  import DiffLines from "../changes/DiffLines.svelte";
  import type { CommittedDiff } from "../changes/protocol";
  import { type Block, blocksOf, isMixed, LINES_AT_ONCE, linesOf } from "../changes/rows";
  import { nameOf, noticesOf } from "../changes/words";

  let { diff, isSplit }: { diff: CommittedDiff; isSplit: boolean } = $props();

  let region = $state<HTMLElement>();
  let limit = $state(LINES_AT_ONCE);

  const name = $derived(nameOf(diff.path));
  const all = $derived(linesOf(diff.content));
  const rest = $derived(Math.max(0, all.length - limit));

  async function showMore() {
    limit += LINES_AT_ONCE;
    await tick();
    // The lines can't have the focus, but what scrolls them can.
    if (rest === 0) region?.focus({ preventScroll: true });
  }
</script>

{#snippet head(block: Block)}
  {#if block.place}<p>Part {block.hunk + 1}, {block.place}</p>{/if}
{/snippet}

<!-- Focusable, so that the keyboard can scroll it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div bind:this={region} class="diff" role="group" aria-label="What changed in {name}" tabindex="0">
  {#each noticesOf(diff, "after") as notice (notice)}<p>{notice}</p>{/each}
  {#if all.length > 0}
    <DiffLines label="Lines" blocks={blocksOf(diff.content, limit)} {isSplit} isMixed={isMixed(all)} {head} />
  {/if}
  {#if rest > 0}
    <Button form="ghost" onclick={showMore}>Show more lines ({rest.toLocaleString("en")} more)</Button>
  {/if}
</div>

<style>
  .diff {
    display: grid;
    flex: 1;
    grid-template-columns: minmax(0, 1fr);
    align-content: start;
    min-height: 0;
    overflow-y: auto;
  }
  .diff:focus-visible {
    outline-offset: var(--ring-inset);
  }
  p {
    padding: var(--a) var(--c);
    color: var(--secondary);
    font-size: var(--xs);
    overflow-wrap: anywhere;
  }
  .diff :global([role="group"] > p) {
    background: var(--soft);
    color: var(--info);
    font-family: var(--mono);
  }
</style>
