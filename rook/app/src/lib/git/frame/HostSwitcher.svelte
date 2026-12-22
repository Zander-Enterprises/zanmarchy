<!-- Chooses the server the Git page works with. It never picks a repository. -->
<script lang="ts">
  import type { Frame } from "./frame.svelte";
  import type { Host } from "./protocol";
  import { HOSTS } from "./words";

  let { frame }: { frame: Frame } = $props();

  let select: HTMLSelectElement;

  export function focus() {
    select.focus();
  }
</script>

<label>
  <span>Host</span>
  <select bind:this={select} value={frame.host} onchange={() => frame.chooseHost(select.value as Host)}>
    {#each Object.entries(HOSTS) as [host, name] (host)}
      <option value={host}>{name}</option>
    {/each}
  </select>
</label>

<style>
  label {
    display: flex;
    align-items: center;
    gap: var(--b);
    font-size: var(--sm);
  }
  select {
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--surface);
    color: inherit;
    font: inherit;
  }
</style>
