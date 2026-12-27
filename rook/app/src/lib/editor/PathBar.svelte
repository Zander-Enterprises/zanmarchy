<!-- Where the open file is, which item the cursor is in, and the way to search in it. -->
<script lang="ts">
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import EditorIcon from "./EditorIcon.svelte";
  import type { OutlineItem } from "./outline";

  interface Props {
    path: string;
    /** The function or type the cursor is in. */
    item: OutlineItem | undefined;
    onjump: (item: OutlineItem) => void;
    /** Not given while there is no text to search. */
    onsearch: (() => void) | undefined;
  }

  let { path, item, onjump, onsearch }: Props = $props();

  const parts = $derived(path.split("/"));
</script>

<div class="crumbs">
  <!-- A long path loses its start, so the file's name stays. -->
  <p class="path" title={visible(path)}>
    <bdi dir="ltr">
      {#each parts as part, at (at)}
        {#if at > 0}<span class="between"><span class="sr-only">/</span><EditorIcon name="right" /></span>{/if}<bdi
          >{visible(part)}</bdi
        >
      {/each}
    </bdi>
  </p>
  {#if item}
    <button type="button" class="item" title="Go to where it starts" onclick={() => onjump(item)}>
      <EditorIcon name="right" />
      <EditorIcon name={item.kind === "function" ? "function" : "type"} />
      <span>{visible(item.name)}</span>
    </button>
  {/if}
  {#if onsearch}
    <div class="search">
      <Button form="ghost" square label="Find in this file (Ctrl+F)" onclick={onsearch}
        ><EditorIcon name="search" /></Button
      >
    </div>
  {/if}
</div>

<style>
  .crumbs {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--a);
    height: var(--editor-crumbs);
    padding-left: var(--c);
    color: var(--secondary);
    font-size: var(--xs);
    white-space: nowrap;
  }
  .path {
    min-width: 0;
    overflow: hidden;
    direction: rtl;
    text-align: left;
    text-overflow: ellipsis;
  }
  .between {
    display: inline-block;
    padding-inline: var(--a);
    vertical-align: middle;
  }
  .item {
    display: flex;
    align-items: center;
    gap: var(--a);
    min-width: 0;
    overflow: hidden;
    cursor: pointer;
  }
  .item:hover {
    color: var(--primary);
  }
  .item span {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .search {
    flex: none;
    margin-left: auto;
  }
  /* The row is lower than a button elsewhere. */
  .search > :global(button) {
    width: var(--editor-crumbs);
    min-height: var(--editor-row);
  }
</style>
