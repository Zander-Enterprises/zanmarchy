<!-- Chooses a server, for the Git page or the clone dialog. It never picks a repository. -->
<script lang="ts">
  import type { Host } from "./protocol";
  import { HOSTS } from "./words";

  let { value, onchange }: { value: Host; onchange: (host: Host) => void } = $props();

  const name = $props.id();
  let group: HTMLFieldSetElement;

  export function focus() {
    group.querySelector<HTMLInputElement>("input:checked")?.focus();
  }
</script>

<fieldset bind:this={group}>
  <legend>Host</legend>
  <div class="choices">
    {#each Object.entries(HOSTS) as [host, label] (host)}
      <label>
        <input type="radio" {name} value={host} checked={host === value} onchange={() => onchange(host as Host)} />
        <span>{label}</span>
      </label>
    {/each}
  </div>
</fieldset>

<style>
  fieldset {
    display: flex;
    flex-direction: column;
    justify-content: center;
    min-width: 0;
    margin: 0;
    padding: 0 var(--b);
    border: 0;
  }
  /* Floated, so that the legend is laid out as any other child. */
  legend {
    float: left;
    width: 100%;
    padding: 0;
    color: var(--secondary);
    font-size: var(--xs);
    line-height: var(--leading);
  }
  .choices {
    display: flex;
    clear: both;
    border: var(--line);
    border-radius: var(--r);
  }
  label {
    position: relative;
    flex: 1;
    min-width: 0;
  }
  input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    opacity: 0;
    cursor: pointer;
  }
  span {
    display: block;
    border-radius: var(--r);
    font-size: var(--xs);
    text-align: center;
    pointer-events: none;
  }
  input:checked + span {
    background: var(--hover);
    box-shadow: var(--chosen);
    font-weight: var(--primary-weight);
  }
  input:focus-visible + span {
    outline: var(--focus);
  }
</style>
