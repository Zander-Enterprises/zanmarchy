<!-- A status as words, with a decoration only, so meaning never rests on colour. -->
<script lang="ts">
  import Icon from "../components/Icon.svelte";
  import type { StatusWords } from "./status";

  let { status }: { status: StatusWords } = $props();
</script>

<p class="status"><Icon name={status.icon} /><span>{status.words}</span></p>
{#if status.detail}<p class="note">{status.detail}</p>{/if}

<style>
  .status {
    display: flex;
    align-items: center;
    gap: var(--b);
    font-weight: var(--strong-weight);
  }
  .note {
    color: var(--secondary);
    font-size: var(--sm);
    overflow-wrap: anywhere;
  }
</style>
