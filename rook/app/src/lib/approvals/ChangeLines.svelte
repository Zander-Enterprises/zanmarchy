<!-- Every line a proposed change would add or remove, only to read. It takes the
  focus when it opens, so that the keyboard can scroll it. -->
<script lang="ts">
  import { tick } from "svelte";
  import { judgedLine } from "../chat/judged";
  import Names from "../chat/Names.svelte";
  import Button from "../components/Button.svelte";
  import DiffLines from "../git/changes/DiffLines.svelte";
  import type { CardLines } from "../chat/protocol";
  import { type Block, blocksOf, isMixed, LINES_AT_ONCE, linesOf } from "../git/changes/rows";
  import type { ChatPlace } from "../shell/location";
  import YesButton from "./YesButton.svelte";

  interface Props {
    change: CardLines;
    /** Where the chat is, for the yes. */
    place?: ChatPlace;
    name: string;
    /** The IDs of what to read before saying yes. */
    describedBy: string;
    /** Left out where no yes can be given. */
    onallow?: () => void;
  }

  let { change, place, name, describedBy, onallow }: Props = $props();

  const hunks = $derived(change.hunks);
  // Also when only lines that aren't shown end otherwise.
  const hasBoth = $derived([change.before, change.after].some((form) => form?.ending === "mixed"));

  let region = $state<HTMLElement>();
  let limit = $state(LINES_AT_ONCE);

  const content = $derived({ kind: "text" as const, hunks, cut: false });
  const all = $derived(linesOf(content));
  const rest = $derived(Math.max(0, all.length - limit));

  $effect(() => region?.focus());

  async function showMore() {
    limit += LINES_AT_ONCE;
    await tick();
    // The button is gone with the last lines, so the focus goes to what scrolls.
    if (rest === 0) region?.focus({ preventScroll: true });
  }
</script>

{#snippet head(block: Block)}
  <p>Part {block.hunk + 1} of {hunks.length}, {block.place}</p>
{/snippet}

<div class="lines">
  <!-- Above what scrolls: the path at the top of the card may be out of sight by now. -->
  <p class="name"><code dir="ltr"><Names text={name} between={/(\/)/} /></code></p>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div bind:this={region} class="diff" role="group" aria-label="What would change in {judgedLine(name)}" tabindex="0">
    {#if all.length === 0}
      <p>The file would be empty.</p>
    {:else}
      <DiffLines label="Lines" blocks={blocksOf(content, limit)} isSplit={false} isMixed={hasBoth || isMixed(all)} {head} isJudged />
    {/if}
    {#if rest > 0}
      <Button form="ghost" onclick={showMore}>Show more lines ({rest.toLocaleString("en")} more)</Button>
    {:else if onallow}
      <!-- Only below the very last line. The sentence above the button keeps it clear of where
        "Show more lines" stood. -->
      <YesButton isNewFile={change.before === null} {describedBy} {place} {onallow} />
    {/if}
  </div>
</div>

<style>
  .lines,
  .diff {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
  }
  .lines {
    border: var(--line);
    border-radius: var(--r);
  }
  .diff {
    gap: var(--b);
    /* Never so small, in a very short window, that the yes would be out of sight. */
    max-height: max(var(--review-limit), calc(3 * var(--hit)));
    padding: var(--b);
    overflow-y: auto;
  }
  p {
    color: var(--secondary);
  }
  .name {
    padding: var(--b) var(--b) 0;
    color: var(--primary);
  }
</style>
