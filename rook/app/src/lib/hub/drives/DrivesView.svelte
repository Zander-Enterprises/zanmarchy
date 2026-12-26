<!--
  The Drives screen: a summary line that is never better than the worst drive,
  then one card for each drive, read-only. Every rule is in docs/hub-api.md.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { visible } from "../../chat/text";
  import ReaderFrame from "../ReaderFrame.svelte";
  import { Figures } from "../reading.svelte";
  import StatusWord from "../StatusWord.svelte";
  import type { Drives } from "../protocol";
  import { backupDetails, backupStatus, mainDetails, mainStatus, summaryOf, type Detail } from "./words";

  const figures = new Figures<Drives>("hub_drives");
  onMount(() => figures.start());
</script>

{#snippet details(rows: Detail[])}
  <dl>
    {#each rows as row (row.label)}
      <div>
        <dt>{row.label}</dt>
        <dd>{row.value}</dd>
      </div>
    {/each}
  </dl>
{/snippet}

<ReaderFrame title="Drives" state={figures.state} onreload={figures.reload}>
  {#snippet children(drives)}
    <p class="summary">{summaryOf(drives)}</p>
    <div class="drives">
      <article class="drive">
        <h2>{visible(drives.main.name)}</h2>
        <StatusWord status={mainStatus(drives.main)} />
        {@render details(mainDetails(drives.main))}
      </article>
      {#each drives.backups as drive (drive.id)}
        <article class="drive">
          <h2>{visible(drive.name)}</h2>
          <StatusWord status={backupStatus(drive)} />
          {@render details(backupDetails(drive, drives.checked_at))}
        </article>
      {:else}
        <p class="note">No backup drives are set up.</p>
      {/each}
    </div>
  {/snippet}
</ReaderFrame>

<style>
  .summary {
    font-size: var(--lead);
    font-weight: var(--lead-weight);
    letter-spacing: var(--lead-tracking);
  }
  .drives {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--d);
  }
  .drive {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--c);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
  }
  .drive h2 {
    overflow-wrap: anywhere;
  }
  /* One column of labels, so that the values line up. */
  dl {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    align-items: baseline;
    gap: var(--a) var(--c);
    margin: 0;
  }
  dl > div {
    display: contents;
  }
  dt {
    color: var(--secondary);
    font-size: var(--xs);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .note {
    color: var(--secondary);
    font-size: var(--sm);
  }
</style>
