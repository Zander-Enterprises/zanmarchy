<!--
  The folder notice is always shown, whatever else is on the line: a Home
  session has broad access, and the plan requires that to be visible at all
  times.
-->
<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "../components/Icon.svelte";
  import { folderNoticeParts, type SessionFolder } from "./location";

  interface Props {
    folder: SessionFolder | null;
    status?: Snippet;
    /** The folder was pressed, to choose another one. With it the folder is a button. */
    onfolder?: () => void;
  }

  let { folder, status, onfolder }: Props = $props();

  // The design sets the path in the code font.
  const notice = $derived(folderNoticeParts(folder));
</script>

{#snippet where()}
  <Icon name="folder" />{#if notice.path}<code>{notice.path}</code>{/if}<span>{notice.rest}</span>
{/snippet}

<footer aria-label="Status">
  <p data-folder-notice={folder?.kind ?? "none"}>
    {#if onfolder}
      <!-- The folder of this chat never changes: another folder is another chat. -->
      <button type="button" title="Choose another folder, for a new chat there" onclick={onfolder}
        >{@render where()}</button
      >
    {:else}
      {@render where()}
    {/if}
  </p>
  {@render status?.()}
</footer>

<style>
  footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--b);
    min-height: var(--status-height);
    color: var(--secondary);
    font-size: var(--xs);
  }
  p,
  button {
    display: flex;
    align-items: center;
    gap: var(--b);
    min-width: 0;
  }
  button {
    padding: var(--a) var(--b);
    border-radius: var(--r);
    cursor: pointer;
    transition: background var(--ease);
  }
  button:hover {
    background: var(--hover);
  }
  /* The design's icons stay white beside grey text. */
  p :global(svg) {
    color: var(--primary);
  }
</style>
