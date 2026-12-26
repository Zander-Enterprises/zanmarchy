<!--
  A list to choose one thing from, for the commits and for a commit's files. It is
  one stop for Tab; Up, Down, Home and End move in it. When its end is near, by
  scrolling or by keyboard, it asks for more.
-->
<script lang="ts" generics="Item">
  import { type Snippet, tick, untrack } from "svelte";

  interface Props {
    label: string;
    items: Item[];
    keyOf: (item: Item) => string;
    /** The key of the chosen one. */
    chosen: string | undefined;
    /** What the list is of. With another, it starts at the top again. */
    listOf?: string;
    /** Opens the item below the list, and ends once it is there. */
    onchoose: (item: Item) => Promise<void>;
    /** Adds more items, if there are any, and ends once they are there. */
    onend: () => Promise<void>;
    /** What is in an item's button. */
    row: Snippet<[Item]>;
  }

  let { label, items, keyOf, chosen, listOf, onchoose, onend, row }: Props = $props();

  let list = $state<HTMLElement>();
  /** The key of the one that had the focus last. */
  let visited = $state<string>();

  // Derived, so that only another value moves the list, and no new rows do.
  const source = $derived(listOf);
  /** The list had the focus before its rows changed, which can take it away. */
  let hadFocus = false;

  $effect.pre(() => {
    void source;
    hadFocus = Boolean(list?.contains(document.activeElement));
  });

  $effect(() => {
    void source;
    if (!list) return;
    list.scrollTop = 0;
    // To the first row too, or the focus would be out of sight or gone.
    if (hadFocus) untrack(() => focusAt(0));
  });

  const keys = $derived(new Set(items.map(keyOf)));
  /** The one that Tab goes to. */
  const stop = $derived(
    [visited, chosen].find((key) => key !== undefined && keys.has(key)) ?? keys.values().next().value,
  );

  export function focusAt(at: number): void {
    list?.children[at]?.querySelector("button")?.focus();
  }

  /** To the chosen item, or the one that Tab goes to if the list doesn't have it. */
  export function focusChosen(): void {
    const key = chosen !== undefined && keys.has(chosen) ? chosen : stop;
    focusAt(items.findIndex((item) => keyOf(item) === key));
  }

  /** Chooses the item, and brings the list to the top so that what opens below it is seen. */
  async function choose(item: Item) {
    // Not always the item: a click need not focus a button in WebKit.
    const focused = document.activeElement;
    await onchoose(item);
    await tick();
    // The owner has chosen another one or gone elsewhere meanwhile.
    if (chosen !== keyOf(item) || document.activeElement !== focused) return;
    list?.scrollIntoView({ block: "start" });
  }

  async function pressed(event: KeyboardEvent) {
    if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    const here = document.activeElement;
    const rows = [...(list?.children ?? [])];
    const at = rows.findIndex((one) => one.contains(here));
    const targets: Record<string, number | undefined> = {
      ArrowDown: at + 1,
      ArrowUp: at - 1,
      Home: 0,
      End: rows.length - 1,
    };
    const to = targets[event.key];
    if (to === undefined || at < 0) return;
    event.preventDefault();
    if (to === rows.length) {
      await onend();
      await tick();
      // The owner has gone elsewhere meanwhile.
      if (document.activeElement !== here) return;
    }
    focusAt(to);
  }

  function scrolled() {
    if (!list) return;
    const below = list.scrollHeight - list.scrollTop - list.clientHeight;
    if (below < list.clientHeight) void onend();
  }
</script>

<!-- The keys come from the buttons inside. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<ul bind:this={list} aria-label={label} onkeydown={pressed} onscroll={scrolled}>
  {#each items as item (keyOf(item))}
    {const key = $derived(keyOf(item))}
    <li>
      <button
        type="button"
        data-row={key}
        tabindex={key === stop ? 0 : -1}
        aria-current={key === chosen ? "true" : undefined}
        onfocus={() => (visited = key)}
        onclick={() => choose(item)}>{@render row(item)}</button
      >
    </li>
  {/each}
</ul>

<style>
  ul {
    max-height: var(--field-limit);
    padding: var(--a);
    overflow-y: auto;
    border: var(--line);
    border-radius: var(--r);
    list-style: none;
  }
  /* In a pane, the list takes the room that is there and scrolls by itself. */
  :global(.git-rows) > ul {
    flex: 1;
    min-height: 0;
    max-height: none;
    padding: 0;
    border: 0;
    border-radius: 0;
  }
  :global(.git-rows) button {
    border-bottom: var(--line);
    border-radius: 0;
  }
  /* What is out of sight isn't laid out, so thousands of rows still scroll well. */
  li {
    content-visibility: auto;
    contain-intrinsic-size: auto var(--hit);
  }
  button {
    display: flex;
    gap: var(--b);
    width: 100%;
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border-radius: var(--r);
    font-size: var(--sm);
    text-align: left;
    overflow-wrap: anywhere;
    cursor: pointer;
  }
  button:hover,
  button[aria-current] {
    background: var(--hover);
  }
  button[aria-current] {
    box-shadow: var(--chosen);
  }
  button:focus-visible {
    outline-offset: var(--ring-inset);
  }
</style>
