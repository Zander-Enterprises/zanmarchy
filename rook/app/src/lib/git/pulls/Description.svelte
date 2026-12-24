<!--
  A description, which is anyone's text: shown only as text, with no HTML and no
  image. A web address in it is a button that shows where it leads.
-->
<script lang="ts">
  import { partsOf, visible, visibleLine } from "../../chat/text";
  import { segmentsOf } from "./words";

  let { text, onlink }: { text: string; onlink: (url: string) => void } = $props();

  const parts = $derived(
    partsOf(text).map((part) => ({ ...part, segments: part.kind === "text" ? segmentsOf(part.text) : [] })),
  );
  const hasLinks = $derived(parts.some((part) => part.segments.some((segment) => segment.isLink)));
</script>

{#each parts as part, at (at)}
  {#if part.kind === "code"}
    <pre><code>{visible(part.text)}</code></pre>
  {:else}
    <p dir="auto">
      {#each part.segments as segment, place (place)}{#if segment.isLink}<button
            type="button"
            onclick={() => onlink(segment.text)}>{visibleLine(segment.text)}</button
          >{:else}{visible(segment.text)}{/if}{/each}
    </p>
  {/if}
{/each}
{#if hasLinks}<p>A link opens in your browser, not in Rook.</p>{/if}

<style>
  p,
  pre {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  button {
    display: inline;
    padding: 0;
    text-align: left;
    text-decoration: underline;
    cursor: pointer;
  }
</style>
