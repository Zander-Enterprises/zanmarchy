<!-- The drawing of a file's checkbox: ticked in the commit, a dash for part of it. -->
<script lang="ts">
  import type { Stagedness } from "./words";

  let { state }: { state: Stagedness } = $props();
</script>

<svg viewBox="0 0 16 16" aria-hidden="true">
  {#if state === "conflict"}
    <path d="M8 3v6M8 11.5V13" />
  {:else if state === "none"}
    <rect x="1.5" y="1.5" width="13" height="13" rx="2.5" />
  {:else}
    <rect class="filled" x="1.5" y="1.5" width="13" height="13" rx="2.5" />
    <path class="tick" d={state === "fully" ? "M4.5 8.5l2.5 2.5 4.5-5.5" : "M4.5 8h7"} />
  {/if}
</svg>

<style>
  svg {
    flex: none;
    width: var(--d);
    height: var(--d);
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
  }
  rect {
    stroke: var(--control);
  }
  .filled {
    fill: var(--info);
    stroke: var(--info);
  }
  .tick {
    stroke: var(--canvas);
    stroke-width: 2;
  }
</style>
