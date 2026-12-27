<!-- What fills the disk. It measures and shows; it deletes and opens nothing. -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Spinner from "../components/Spinner.svelte";
  import { bytes, isOver, layout, PARTS, partsOf, sizeWords, type Part, type Usage } from "./usage";

  let usage = $state.raw<Usage>();
  let problem = $state("");
  let measuring = $state(false);
  let asList = $state(false);
  let chosen = $state<Part["kind"]>();
  let width = $state(0);
  let height = $state(0);

  const scan = $derived(usage?.scan);
  const parts = $derived(usage && scan ? partsOf(usage.used, scan) : []);
  // Before the map has a size, as in a test, it is taken to be wider than high.
  const blocks = $derived(layout(parts, width && height ? width / height : 2));
  const active = $derived(blocks.find((block) => block.kind === chosen) ?? blocks[0]);
  const said = $derived.by(() => {
    if (measuring) return "Measuring folders.";
    if (!scan) return "";
    return scan.stopped || scan.unread ? "Measured, but not all of it." : "Measured.";
  });

  /** Asks for the disk, and with `withFolders` measures the folders too. */
  async function load(withFolders: boolean) {
    problem = "";
    measuring = withFolders;
    try {
      usage = await invoke<Usage>("disk_usage", { scan: withFolders });
    } catch (error) {
      problem = reasonOf(error);
    } finally {
      measuring = false;
    }
  }

  function measure() {
    if (!measuring) void load(true);
  }

  onMount(() => void load(false));
</script>

<div class="storage">
  <header>
    <div>
      <h1>Disk usage</h1>
      {#if usage}
        <p>{bytes(usage.used)} used of {bytes(usage.total)} · {bytes(usage.free)} free</p>
      {/if}
    </div>
    {#if usage}
      <Button onclick={measure} unavailable={measuring}>{scan ? "Measure again" : "Measure folders"}</Button>
    {/if}
  </header>
  <p class="sr-only" role="status">{said}</p>

  {#if problem}
    <ErrorPanel title="Disk usage unavailable" reason={problem}>
      <Button onclick={() => load(usage !== undefined)}>Try again</Button>
    </ErrorPanel>
  {/if}
  {#if measuring}
    <Spinner silent>Measuring folders. This can take half a minute.</Spinner>
  {:else if !usage && !problem}
    <Spinner>Reading the disk…</Spinner>
  {:else if usage && !scan}
    <p class="hint">
      Measuring adds up the sizes of your Ollama models, documents, projects, videos, photos, music, downloads and caches.
      It reads sizes only: no file is opened and nothing is deleted.
    </p>
  {/if}

  {#if usage && scan}
    <ul class="notes">
      {#if scan.stopped}<li>Rook stopped at its limit, so parts marked “at least” are larger.</li>{/if}
      {#if scan.unread}<li>Some folders were not read: no permission, a link, or another drive.</li>{/if}
      {#if scan.stopped || scan.unread}<li>What was not measured is in Other.</li>{/if}
      {#if usage.btrfs}
        <li>This disk is btrfs: shared copies and compression can make the parts add up to more than it really uses.</li>
      {/if}
      {#if isOver(usage.used, scan)}
        <li>The parts add up to more than the disk uses, so Other cannot be told and is left out.</li>
      {/if}
    </ul>
    <div class="switch" role="group" aria-label="View">
      <button type="button" aria-pressed={!asList} onclick={() => (asList = false)}>Map</button>
      <button type="button" aria-pressed={asList} onclick={() => (asList = true)}>List</button>
    </div>

    {#if asList}
      <table>
        <thead>
          <tr><th scope="col">Part</th><th scope="col">What it counts</th><th scope="col">Size</th></tr>
        </thead>
        <tbody>
          {#each parts as part (part.kind)}
            <tr>
              <th scope="row"><span class="storage-kind swatch" data-kind={part.kind}></span>{PARTS[part.kind].name}</th>
              <td>{PARTS[part.kind].counts}</td>
              <td class="size">{sizeWords(part)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <div class="map" role="group" aria-label="Disk usage by size" bind:clientWidth={width} bind:clientHeight={height}>
        {#each blocks as block (block.kind)}
          <button
            type="button"
            class="storage-kind"
            data-kind={block.kind}
            aria-label="{PARTS[block.kind].name}: {sizeWords(block)}"
            title="{PARTS[block.kind].name}: {sizeWords(block)}"
            aria-pressed={block.kind === active?.kind}
            style:left="{block.left}%"
            style:top="{block.top}%"
            style:width="{block.width}%"
            style:height="{block.height}%"
            onclick={() => (chosen = block.kind)}
            onfocus={() => (chosen = block.kind)}
          >
            <span class="storage-block" aria-hidden="true">
              <span class="words"><strong>{PARTS[block.kind].name}</strong><span>{sizeWords(block)}</span></span>
            </span>
          </button>
        {/each}
      </div>
      {#if active}
        <footer>
          <span class="storage-kind swatch" data-kind={active.kind}></span>
          <strong>{PARTS[active.kind].name}</strong>
          <span>{sizeWords(active)}</span>
          <span class="counts">{PARTS[active.kind].counts}</span>
        </footer>
      {/if}
      <p class="hint">Blocks are drawn to scale, so the smallest have no words. The list has every part.</p>
    {/if}
  {/if}
</div>

<style>
  .storage {
    display: flex;
    flex-direction: column;
    gap: var(--d);
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--c);
  }
  header p,
  .hint,
  .notes,
  footer,
  table {
    font-size: var(--sm);
    color: var(--secondary);
  }
  .notes {
    margin: 0;
    padding: 0;
    list-style: none;
    color: var(--primary);
  }
  .notes:empty {
    display: none;
  }
  button {
    cursor: pointer;
  }
  .switch {
    display: flex;
    align-self: flex-end;
    gap: var(--a);
    padding: var(--a);
    border: var(--line);
    border-radius: var(--r);
  }
  .switch button {
    min-height: var(--hit);
    padding: var(--a) var(--c);
    border-radius: var(--r);
    font-size: var(--sm);
  }
  .switch button[aria-pressed="true"] {
    background: var(--hover);
    box-shadow: var(--chosen);
  }
  .map {
    position: relative;
    height: var(--storage-map);
    flex: none;
  }
  /* The gap between blocks is drawn inside them, so their sizes stay true. */
  .map button {
    position: absolute;
    margin: 0;
    padding: 0;
    overflow: hidden;
    border-radius: var(--r);
    background: var(--storage-tile);
    outline: var(--storage-gap) solid var(--canvas);
    outline-offset: calc(-1 * var(--storage-gap));
    text-align: left;
  }
  .map button:hover,
  .map button[aria-pressed="true"] {
    outline-color: var(--storage-accent);
  }
  .map button:focus-visible {
    z-index: var(--overlay);
    outline: var(--focus);
    outline-offset: var(--ring-gap);
  }
  .storage-block {
    display: block;
    width: 100%;
    height: 100%;
    container: storage-block / size;
    font-size: var(--sm);
  }
  .words {
    display: var(--storage-words);
    flex-direction: column;
    padding: var(--b) var(--c);
  }
  .words > * {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--c);
    border-top: var(--line);
    padding-top: var(--d);
  }
  footer strong {
    color: var(--primary);
  }
  .counts {
    font-family: var(--mono);
    font-size: var(--xs);
    overflow-wrap: anywhere;
  }
  .swatch {
    display: inline-block;
    flex: none;
    width: var(--c);
    height: var(--c);
    margin-right: var(--b);
    border-radius: var(--a);
    background: var(--storage-accent);
  }
  footer .swatch {
    margin-right: 0;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th,
  td {
    padding: var(--b) var(--b) var(--b) 0;
    border-bottom: var(--line);
    text-align: left;
    vertical-align: baseline;
  }
  tbody th {
    color: var(--primary);
  }
  .size {
    color: var(--primary);
    text-align: right;
    white-space: nowrap;
  }
  thead th:last-child {
    text-align: right;
  }
</style>
