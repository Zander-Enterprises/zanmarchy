<!-- Chooses a server, for the Git page or the clone dialog. It never picks a repository. -->
<script lang="ts">
  import type { Host } from "./protocol";
  import { HOSTS } from "./words";

  let { value, onchange }: { value: Host; onchange: (host: Host) => void } = $props();

  let select: HTMLSelectElement;

  export function focus() {
    select.focus();
  }
</script>

<label>
  <span>Host</span>
  <select bind:this={select} {value} onchange={() => onchange(select.value as Host)}>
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
