<!--
  The open file's functions and types under the tree. One stop for Tab: Up, Down,
  Home and End move, Enter goes to the item, Escape goes back to the text.
-->
<script lang="ts">
  import { visible } from "../chat/text";
  import EditorIcon from "./EditorIcon.svelte";
  import type { Outline, OutlineItem } from "./outline";

  interface Props {
    outline: Outline;
    onjump: (item: OutlineItem) => void;
    /** Back to the text. */
    onleave: () => void;
  }

  let { outline, onjump, onleave }: Props = $props();

  const id = $props.id();
  let list = $state<HTMLElement>();
  let isOpen = $state(true);
  let visited = $state(0);
  const stop = $derived(Math.min(visited, outline.items.length - 1));

  function pressed(event: KeyboardEvent) {
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    if (event.key === "Escape") {
      event.preventDefault();
      return onleave();
    }
    const targets: Record<string, number> = {
      ArrowDown: stop + 1,
      ArrowUp: stop - 1,
      Home: 0,
      End: outline.items.length - 1,
    };
    const to = targets[event.key];
    if (to === undefined) return;
    event.preventDefault();
    list?.querySelectorAll("button")[to]?.focus();
  }
</script>

<section aria-label="Outline">
  <h2>
    <button type="button" class="title" aria-expanded={isOpen} aria-controls={id} onclick={() => (isOpen = !isOpen)}>
      <EditorIcon name={isOpen ? "down" : "right"} />Outline
    </button>
  </h2>
  {#if isOpen}
    <!-- The keys come from the buttons inside. -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <ul {id} bind:this={list} onkeydown={pressed}>
      {#each outline.items as item, at (item.from)}
        <li>
          <button
            type="button"
            style:padding-left="calc({item.level} * var(--d) + var(--c))"
            tabindex={at === stop ? 0 : -1}
            onfocus={() => (visited = at)}
            onclick={() => onjump(item)}
          >
            <EditorIcon name={item.kind === "function" ? "function" : "type"} />
            <span class="name">{visible(item.name)}</span>
            <span class="line"><span class="sr-only">, line </span>{item.line}</span>
          </button>
        </li>
      {/each}
    </ul>
    {#if outline.isCut}
      <p>Only the start of this file is listed.</p>
    {/if}
  {/if}
</section>

<style>
  section {
    display: flex;
    flex: none;
    flex-direction: column;
    max-height: var(--editor-outline-limit);
    border-top: var(--line);
    font-size: var(--sm);
  }
  h2 {
    font-size: var(--sm);
    letter-spacing: normal;
  }
  ul {
    min-height: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }
  button {
    display: flex;
    align-items: center;
    gap: var(--b);
    width: 100%;
    min-height: var(--editor-row);
    padding-right: var(--c);
    text-align: left;
    white-space: nowrap;
    cursor: pointer;
  }
  button:hover {
    background: var(--hover);
  }
  button:focus-visible {
    outline-offset: var(--ring-inset);
  }
  .title {
    padding-left: var(--b);
    font-weight: var(--primary-weight);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .line,
  p {
    color: var(--secondary);
    font-size: var(--xs);
  }
  p {
    padding: var(--a) var(--c);
  }
</style>
