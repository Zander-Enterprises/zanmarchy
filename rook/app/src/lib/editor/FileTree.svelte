<!--
  The project's files as an ARIA tree. One stop for Tab: Up, Down, Home and End
  move, Right and Left open and close folders, Enter opens, a letter jumps.
-->
<script lang="ts">
  import { tick } from "svelte";
  import { visible } from "../chat/text";
  import EditorIcon from "./EditorIcon.svelte";
  import type { Files } from "./files.svelte";
  import { iconOf } from "./icons";
  import { folderOf, type Row, rowsOf } from "./tree";

  interface Props {
    files: Files;
    /** A file was chosen. */
    onopen: (path: string) => void;
  }

  let { files, onopen }: Props = $props();

  const REFUSED = "Rook doesn't open this: it may hold a sign-in, lead outside the project, or have a name Rook can't show.";

  const rows = $derived(rowsOf(files));
  /** The row that had the focus last. */
  let visited = $state("");
  let tree = $state<HTMLElement>();
  /** The one row that Tab goes to. */
  const stop = $derived(
    [visited, files.active ?? ""].find((key) => rows.some((row) => row.key === key)) ?? rows[0]?.key,
  );
  const focusedRefusal = $derived(rows.find((row) => row.key === stop)?.entry?.refused ?? false);

  const items = () => [...(tree?.querySelectorAll<HTMLElement>("[role=treeitem]") ?? [])];

  export function focus() {
    items()[rows.findIndex((row) => row.key === stop)]?.focus();
  }

  function choose(row: Row) {
    const { entry } = row;
    if (!entry || entry.refused) return;
    if (entry.kind === "folder") void files.toggle(entry.path);
    else onopen(entry.path);
  }

  const isClosedFolder = (row: Row) => row.entry?.kind === "folder" && !row.entry.refused && !row.isOpen;

  /** Where a key leads from the row at `at`, as a place in the list. */
  function target(key: string, at: number): number {
    const row = rows[at]!;
    if (key === "ArrowDown") return at + 1;
    if (key === "ArrowUp") return at - 1;
    if (key === "Home") return 0;
    if (key === "End") return rows.length - 1;
    // Into an open folder, or out to the folder that holds this row.
    if (key === "ArrowRight") return row.isOpen ? at + 1 : at;
    const parent = folderOf(row.key.split("\0")[0]!);
    return rows.findIndex((one) => one.entry && one.key === (row.note ? row.key.split("\0")[0] : parent));
  }

  /** The next name after `at` that begins with the letter. */
  function jumpTo(letter: string, at: number): number {
    const order = [...rows.keys()].map((step) => (at + 1 + step) % rows.length);
    return order.find((one) => rows[one]!.entry?.name.toLowerCase().startsWith(letter)) ?? at;
  }

  async function pressed(event: KeyboardEvent) {
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    // Enter held down would open and close a folder over and over.
    if (event.key === "Enter" && event.repeat) return event.preventDefault();
    const at = items().indexOf(document.activeElement as HTMLElement);
    const row = rows[at];
    if (!row) return;
    const { key } = event;
    const isToggle = (key === "ArrowRight" && isClosedFolder(row)) || (key === "ArrowLeft" && row.isOpen);
    if (isToggle) {
      event.preventDefault();
      return void files.toggle(row.entry!.path);
    }
    const isMove = ["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight", "Home", "End"].includes(key);
    if (!isMove && !(key.length === 1 && key !== " ")) return;
    event.preventDefault();
    const to = isMove ? target(key, at) : jumpTo(key.toLowerCase(), at);
    await tick();
    items()[to]?.focus();
  }
</script>

<!-- The keys come from the rows inside. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div bind:this={tree} role="tree" aria-label="Files of this project" tabindex="-1" onkeydown={pressed}>
  {#each rows as row (row.key)}
    {const entry = $derived(row.entry)}
    <button
      type="button"
      role="treeitem"
      class={{ note: row.note, refused: entry?.refused }}
      style:padding-left="calc({row.level} * var(--d) - var(--b))"
      tabindex={row.key === stop ? 0 : -1}
      aria-level={row.level}
      aria-posinset={row.place}
      aria-setsize={row.siblings}
      aria-expanded={entry?.kind === "folder" && !entry.refused ? row.isOpen : undefined}
      aria-selected={entry?.kind === "file" && entry.path === files.active}
      aria-disabled={entry?.refused || row.note ? "true" : undefined}
      title={entry?.refused ? REFUSED : entry ? visible(entry.path) : undefined}
      onfocus={() => (visited = row.key)}
      onclick={() => choose(row)}
    >
      <span class="caret" aria-hidden="true">
        {#if entry?.kind === "folder"}<EditorIcon name={row.isOpen ? "down" : "right"} />{/if}
      </span>
      {#if entry}<EditorIcon name={entry.kind === "folder" ? "folder" : iconOf(entry.name)} />{/if}
      <span class="name">{entry ? visible(entry.name) : visible(row.note ?? "")}</span>
      {#if entry?.refused}
        <span class="mark" aria-hidden="true">⊘</span>
        <span class="sr-only">{REFUSED}</span>
      {/if}
    </button>
  {/each}
</div>
{#if focusedRefusal}
  <p class="why">{REFUSED}</p>
{/if}

<style>
  [role="tree"] {
    flex: 1;
    min-height: 0;
    padding-block: var(--a);
    overflow: auto;
    font-size: var(--sm);
  }
  button {
    display: flex;
    align-items: center;
    gap: var(--a);
    width: 100%;
    min-height: var(--editor-row);
    padding-right: var(--b);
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
  button[aria-selected="true"] {
    background: var(--hover);
    box-shadow: var(--chosen);
  }
  .caret {
    display: flex;
    flex: none;
    width: var(--editor-icon);
    color: var(--secondary);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* Dimmed and marked, not only dimmed. */
  .refused {
    color: var(--secondary);
    font-style: italic;
    cursor: not-allowed;
  }
  .mark {
    margin-left: auto;
  }
  .note {
    color: var(--secondary);
    font-size: var(--xs);
    white-space: normal;
    cursor: default;
  }
  .note:hover {
    background: transparent;
  }
  .why {
    flex: none;
    padding: var(--a) var(--c);
    border-top: var(--line);
    color: var(--secondary);
    font-size: var(--xs);
  }
</style>
