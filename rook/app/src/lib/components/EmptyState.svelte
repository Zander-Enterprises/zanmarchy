<!-- A screen with nothing in it yet: the mark, a prompt and what is true now. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import { mark } from "./icons";

  let { title, children }: { title: string; children: Snippet } = $props();
</script>

<div role="group" aria-label={title}>
  <svg viewBox="0 0 32 32" fill="currentColor" fill-rule="evenodd" aria-hidden="true"><path d={mark} /></svg>
  <h1>{title}</h1>
  <p>{@render children()}</p>
</div>

<style>
  div {
    display: grid;
    justify-items: center;
    gap: var(--d);
    padding: var(--g) var(--d);
    text-align: center;
  }
  svg {
    width: var(--mark);
    height: var(--mark);
  }
  p {
    color: var(--secondary);
    font-size: var(--sm);
  }
</style>
