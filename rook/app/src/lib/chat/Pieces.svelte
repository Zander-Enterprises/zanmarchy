<!-- The pieces of a judged line or name: what is marked in a box, each run of right-to-left
  letters on its own, and each run of tabs drawn. -->
<script lang="ts">
  import type { Piece } from "./judged";

  let { shown }: { shown: Piece[] } = $props();
</script>

<!-- Each run of tabs is drawn, so that it can't pass for spaces. -->
{#snippet tabbed(text: string)}{#each text.split(/(\t+)/) as part, at}{#if at % 2}<span class="tab">{part}</span>{:else}{part}{/if}{/each}{/snippet}

<!-- A marked piece has a box, and is read out as what it is. -->
{#each shown as piece}{#if piece.mark}<span class={["marked", { lookalike: piece.isLookalike }]} role="img" aria-label={piece.mark} title={piece.mark}>{@render tabbed(piece.text)}</span>{:else if piece.isApart}<bdi>{piece.text}</bdi>{:else}{@render tabbed(piece.text)}{/if}{/each}

<style>
  .marked {
    outline: var(--outline);
    background: var(--hover);
  }
  /* A line under the letter too, so that its box can't pass for a mere tint. */
  .lookalike {
    text-decoration: underline;
  }
  /* A tint as wide as the tabs, with an arrow that is no text of the line. */
  .tab {
    position: relative;
    background: var(--hover);
  }
  .tab::before {
    content: "→";
    /* Read out as what it stands for, where the engine knows how to say so. */
    content: "→" / "tab";
    position: absolute;
    left: 0;
    color: var(--secondary);
  }
</style>
