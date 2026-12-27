<!-- The Appearance page: the size of everything, and the keys that work anywhere. -->
<script lang="ts">
  import { onMount } from "svelte";
  import Button from "../components/Button.svelte";
  import "../hub/block.css";
  import { changeSize, readSize, textSize } from "./textSize.svelte";

  const id = $props.id();

  // As interaction.md has them.
  const KEYS = [
    ["Send", "Enter"],
    ["New line", "Shift+Enter"],
    ["Go to the chat", "Ctrl+J"],
    ["Sessions", "Ctrl+K"],
    ["New session", "Ctrl+N"],
    ["Stop the answer", "Ctrl+Shift+S"],
    ["Next or previous chat", "Alt+PageDown, Alt+PageUp"],
    ["Find a page", "F"],
  ] as const;

  onMount(() => void readSize());
</script>

<div class="page">
  <h1>Appearance</h1>
  <section class="hub-block" aria-labelledby="{id}-size">
    <h2 id="{id}-size">Size</h2>
    <p role="status">Size of everything: {textSize.percent === null ? "…" : `${textSize.percent} %`}</p>
    <div class="row" role="group" aria-label="Size of everything">
      <Button onclick={() => void changeSize("smaller")}>Smaller</Button>
      <Button onclick={() => void changeSize("larger")}>Larger</Button>
      <Button onclick={() => void changeSize("normal")}>Normal size</Button>
    </div>
    <p class="note">Also with Ctrl and minus, plus or 0. From 80 to 200 %.</p>
    {#if textSize.failed}
      <p role="alert"><span aria-hidden="true">{"! "}</span>{textSize.failed}</p>
    {/if}
  </section>
  <section class="hub-block" aria-labelledby="{id}-keys">
    <h2 id="{id}-keys">Keyboard shortcuts</h2>
    <dl>
      {#each KEYS as [does, key] (does)}
        <div>
          <dt>{does}</dt>
          <dd><kbd>{key}</kbd></dd>
        </div>
      {/each}
    </dl>
  </section>
</div>

<style>
  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--e);
  }
  dl {
    margin: 0;
    font-size: var(--sm);
  }
  dl > div {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: var(--b);
    padding-block: var(--b);
    border-top: var(--line);
  }
  dd {
    margin: 0;
  }
  kbd {
    padding-inline: var(--b);
    border: var(--line);
    border-radius: var(--r);
    font: var(--xs) / var(--leading) var(--mono);
  }
</style>
