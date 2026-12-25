<!-- Work in progress: the ring is decoration, the text says what is happening. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  /** `silent` where a live region that was there before says the same. */
  let { children, silent = false }: { children: Snippet; silent?: boolean } = $props();
</script>

<p role={silent ? undefined : "status"}><span aria-hidden="true"></span>{@render children()}</p>

<style>
  p {
    display: flex;
    align-items: center;
    gap: var(--b);
  }
  span {
    flex: none;
    width: var(--spinner);
    height: var(--spinner);
    border: var(--outline);
    border-top: var(--focus);
    border-radius: 50%;
    animation: turn var(--turn) linear infinite;
  }
  @keyframes turn {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    span {
      animation: none;
    }
  }
</style>
