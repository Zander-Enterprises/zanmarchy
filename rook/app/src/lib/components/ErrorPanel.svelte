<!-- Something failed: what, why, and a way to recover. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    title: string;
    reason: string;
    /** The title's place in the page's headings: 1 when the panel is the page. */
    level?: 1 | 2;
    /** The way to recover, usually a Button. */
    children: Snippet;
  }

  let { title, reason, level = 2, children }: Props = $props();
</script>

<div role="alert">
  <svelte:element this={`h${level}`} class="title"><span aria-hidden="true">{"! "}</span>{title}</svelte:element>
  <code>{reason}</code>
  {@render children()}
</div>

<style>
  div {
    display: grid;
    gap: var(--d);
    padding: var(--d);
    /* The one panel that keeps a line: it says that something went wrong. */
    border: var(--outline);
    border-radius: var(--lg);
    background: var(--surface);
  }
  /* The same look at either level. */
  .title {
    font-size: var(--lead);
    font-weight: var(--lead-weight);
    letter-spacing: var(--lead-tracking);
  }
</style>
