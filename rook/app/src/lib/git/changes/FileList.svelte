<!--
  The changed files, each with what happened to it, how much of it is staged and a
  button to stage or unstage it. The list is one stop for Tab: Up, Down, Home and
  End move between files, Left and Right between a file and its button.
-->
<script lang="ts">
  import { tick } from "svelte";
  import Button from "../../components/Button.svelte";
  import PathName from "../PathName.svelte";
  import type { Changes } from "./changes.svelte";
  import Checkbox from "./Checkbox.svelte";
  import type { Change, Look } from "./protocol";
  import {
    canStage,
    canUnstage,
    CLEAR_SEARCH,
    count,
    files,
    nameOf,
    rowAction,
    type Stagedness,
    STAGEDNESS,
    stagednessOf,
    whatHappened,
  } from "./words";

  let { changes, look }: { changes: Changes; look: Look } = $props();

  /** How many files are shown at first, and added by "Show more". */
  const PAGE = 200;

  let limit = $state(PAGE);
  let hasSearch = $state(false);
  let list = $state<HTMLElement>();
  /** The button that had the focus last. */
  let visited = $state("");

  /** The discard menu, open on one file. */
  let menu = $state<{ id: string; change: Change } | null>(null);
  let menuElement = $state<HTMLElement>();
  let menuOpener: HTMLElement | null = null;

  const all = $derived(changes.listed);
  const found = $derived(changes.found);
  const shown = $derived(found.slice(0, limit));
  const rest = $derived(found.length - shown.length);
  /** How many files "Stage all" takes, shown or not. */
  const stageable = $derived(all.filter(canStage).length);
  /** How many files "Unstage all" takes. */
  const unstageable = $derived(all.filter(canUnstage).length);
  /** What the box over the list shows: all, some or none of the files are in the commit. */
  const inCommit = $derived.by((): Stagedness => {
    if (all.some((one) => stagednessOf(one) === "fully")) return stageable === 0 ? "fully" : "partly";
    return all.some((one) => stagednessOf(one) === "partly") ? "partly" : "none";
  });

  // The search stays once the list was long, or one that was typed can't be cleared.
  $effect.pre(() => {
    if (all.length > PAGE) hasSearch = true;
  });

  /** Which mark stands at the right of a file's row. */
  function statusOf(change: Change): string {
    if (change.conflict) return "conflicted";
    const kind = change.staged ?? change.unstaged;
    if (kind === "added" || kind === "untracked") return "new";
    return kind === "deleted" || kind === "renamed" ? kind : "changed";
  }

  // What each button is known by.
  const nameKey = (change: Change) => `name ${change.path.id}`;
  const actKey = (change: Change) => `act ${change.path.id}`;

  /** The one button that Tab goes to. */
  const stop = $derived.by(() => {
    const isThere = shown.some((one) => visited === nameKey(one) || (visited === actKey(one) && rowAction(one)));
    if (isThere) return visited;
    const chosen = shown.find((one) => one.path.id === changes.chosen?.id) ?? shown[0];
    return chosen ? nameKey(chosen) : "";
  });
  const tabindexOf = (key: string) => (key === stop ? 0 : -1);

  function pressed(event: KeyboardEvent) {
    if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    const rows = [...(list?.children ?? [])].map((row) => [...row.querySelectorAll<HTMLElement>("button")]);
    const at = rows.findIndex((row) => row.some((button) => button === document.activeElement));
    const column = rows[at]?.findIndex((button) => button === document.activeElement) ?? 0;
    const targets: Record<string, [number, number]> = {
      ArrowDown: [at + 1, column],
      ArrowUp: [at - 1, column],
      // The box is drawn left of the name.
      ArrowLeft: [at, 1],
      ArrowRight: [at, 0],
      Home: [0, column],
      End: [rows.length - 1, column],
    };
    const to = targets[event.key];
    if (!to || at < 0) return;
    event.preventDefault();
    const row = rows[to[0]];
    // A file in conflict has no second button.
    (row?.[to[1]] ?? row?.[0])?.focus();
  }

  async function showMore() {
    const first = shown.length;
    limit += PAGE;
    await tick();
    list?.children[first]?.querySelector("button")?.focus();
  }

  /** What a file's menu offers: one entry for each side it changed on. */
  function discardItems(change: Change): { area: "staged" | "unstaged"; label: string }[] {
    const both = change.staged !== null && change.unstaged !== null;
    const items: { area: "staged" | "unstaged"; label: string }[] = [];
    if (change.unstaged) {
      items.push({ area: "unstaged", label: both ? "Discard not staged changes…" : "Discard changes…" });
    }
    if (change.staged) {
      items.push({ area: "staged", label: both ? "Discard staged changes…" : "Discard changes…" });
    }
    return items;
  }

  function openMenu(event: Event, change: Change, opener: HTMLElement | null) {
    if (discardItems(change).length === 0) return;
    event.preventDefault();
    menuOpener = opener;
    menu = { id: change.path.id, change };
    void tick().then(() => menuElement?.querySelector<HTMLElement>("button")?.focus());
  }

  function closeMenu(refocus = true) {
    menu = null;
    if (refocus && menuOpener?.isConnected) menuOpener.focus();
  }

  function discardFromMenu(area: "staged" | "unstaged") {
    const change = menu?.change;
    const opener = menuOpener;
    menu = null;
    if (opener?.isConnected) opener.focus();
    if (change) void changes.askDiscard(area, { kind: "file" }, change.path.id);
  }

  /** Shift+F10 and the Context Menu key open a file's menu, as a right click does. */
  function pressedFile(event: KeyboardEvent, change: Change) {
    if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
      openMenu(event, change, event.currentTarget as HTMLElement);
    }
  }

  function menuPressed(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closeMenu();
      return;
    }
    if (event.key === "Tab") {
      closeMenu(false);
      return;
    }
    const items = [...(menuElement?.querySelectorAll<HTMLElement>("button") ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    const targets: Record<string, number> = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: items.length - 1 };
    const to = targets[event.key];
    if (to === undefined || items.length === 0) return;
    event.preventDefault();
    event.stopPropagation();
    items[(to + items.length) % items.length]?.focus();
  }
</script>

<svelte:window onclick={() => menu && closeMenu(false)} />

<section aria-label="Changed files">
  <div class="head git-head">
    {#if stageable > 0 && !changes.isNarrowed}
      {const label = $derived(rest > 0 ? `Stage all ${files(stageable)}` : "Stage all")}
      <button type="button" class="all" title={label} onclick={() => changes.stageAll()}
        ><Checkbox state={inCommit} /><span class="sr-only">{label}</span></button
      >
    {:else}
      <!-- Nothing left to add: a file is taken out by its own box. -->
      <span class="all"><Checkbox state={inCommit} /></span>
    {/if}
    <p>{count(look.status.total, "changed file")}</p>
    {#if unstageable > 0 && !changes.isNarrowed}
      <Button form="ghost" onclick={() => changes.unstageAll()}>Unstage all</Button>
    {/if}
  </div>
  {#if stageable > 0 && changes.isNarrowed}
    <p class="note-line">{CLEAR_SEARCH}</p>
  {/if}
  {#if look.status.total > all.length}
    <p class="note-line">
      <span aria-hidden="true">{"! "}</span>Only {all.length.toLocaleString("en")} of them are listed, and “Stage all” takes only those.
    </p>
  {/if}
  {#if hasSearch}
    <label>
      <span>Search by name</span>
      <input type="search" autocomplete="off" spellcheck="false" bind:value={changes.search} />
    </label>
    <p class="note-line" role="status">{changes.isNarrowed ? `${files(found.length)} found` : ""}</p>
  {/if}
  {#if shown.length > 0}
    <!-- The keys come from the buttons inside. -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <ul bind:this={list} aria-label="Files; the arrow keys move between them" onkeydown={pressed}>
      {#each shown as change (change.path.id)}
        {const name = $derived(nameOf(change.path))}
        {const howMuch = $derived(stagednessOf(change))}
        {const action = $derived(rowAction(change))}
        <li oncontextmenu={(event) => openMenu(event, change, event.currentTarget.querySelector<HTMLElement>("button.file"))}>
          <button
            type="button"
            class="file"
            tabindex={tabindexOf(nameKey(change))}
            aria-current={change.path.id === changes.chosen?.id ? "true" : undefined}
            title="{name}&#10;{STAGEDNESS[howMuch]}: {whatHappened(change)}"
            onfocus={() => (visited = nameKey(change))}
            onkeydown={(event) => pressedFile(event, change)}
            onclick={() => changes.choose(change.path)}
          >
            <PathName path={name} />
            <span class="note sr-only">{STAGEDNESS[howMuch]}: {whatHappened(change)}</span>
            <span class="status" data-status={statusOf(change)} aria-hidden="true"></span>
          </button>
          <!-- Drawn before the name, but after it here: the arrow keys start at the name. -->
          {#if action}
            <button
              type="button"
              class="act"
              tabindex={tabindexOf(actKey(change))}
              aria-label="{action.label}: {name}"
              title="{action.label}: {name}"
              onfocus={() => (visited = actKey(change))}
              onclick={() => changes.stageFile(change.path, action.area)}
              ><Checkbox state={howMuch} /><span class="sr-only">{action.label}</span></button
            >
          {:else}
            <span class="act"><Checkbox state={howMuch} /></span>
          {/if}
          {#if menu?.id === change.path.id}
            <!-- Opened by a right click or Shift+F10, and apart from the box that stages. -->
            <div
              class="menu"
              role="menu"
              tabindex="-1"
              aria-label="Discard changes in {name}"
              bind:this={menuElement}
              onkeydown={menuPressed}
              onclick={(event) => event.stopPropagation()}
            >
              {#each discardItems(change) as item (item.area)}
                <button type="button" role="menuitem" class="item" onclick={() => discardFromMenu(item.area)}>
                  {item.label}
                </button>
              {/each}
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  {#if rest > 0}
    <Button form="ghost" onclick={showMore}>Show more files ({rest} more)</Button>
  {/if}
</section>

<style>
  section {
    display: flex;
    flex: 1;
    flex-direction: column;
    /* Never so low that no file shows. */
    min-height: calc(var(--git-tabs) + var(--git-row) * 3);
    font-size: var(--sm);
  }
  /* In a narrow list "Unstage all" takes a line of its own. */
  .head {
    flex-wrap: wrap;
    gap: var(--b);
    padding: var(--a) var(--c);
  }
  .head p {
    flex: 1;
    white-space: nowrap;
  }
  .note-line {
    padding: var(--a) var(--c);
    color: var(--secondary);
    font-size: var(--xs);
  }
  label {
    display: grid;
    padding: var(--a) var(--b);
  }
  input {
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  ul {
    flex: 1;
    min-height: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }
  li {
    position: relative;
    display: flex;
    align-items: stretch;
    padding-left: var(--c);
    border-bottom: var(--line);
  }
  li:hover {
    background: var(--soft);
  }
  li:has(.file[aria-current]) {
    background: var(--hover);
  }
  button {
    cursor: pointer;
  }
  button:focus-visible {
    outline-offset: var(--ring-inset);
  }
  .file {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--b);
    min-width: 0;
    min-height: var(--git-row);
    padding: 0 var(--c) 0 var(--b);
    text-align: left;
  }
  .file > :global(.path) {
    flex: 1;
  }
  .act {
    display: grid;
    flex: none;
    order: -1;
    place-items: center;
    width: var(--d);
    padding: 0;
  }
  .all {
    display: grid;
    flex: none;
    place-items: center;
    width: var(--d);
    padding: 0;
  }
  .menu {
    position: absolute;
    top: 100%;
    right: var(--b);
    z-index: var(--popover);
    display: grid;
    padding: var(--a);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--surface);
    box-shadow: var(--shadow);
  }
  .item {
    padding: var(--a) var(--b);
    border: 0;
    border-radius: var(--a);
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .item:hover,
  .item:focus-visible {
    background: var(--hover);
  }
  .status {
    display: grid;
    flex: none;
    place-items: center;
    width: var(--d);
    height: var(--d);
    border: var(--line);
    border-color: currentcolor;
    border-radius: var(--a);
    font-family: var(--mono);
    font-size: var(--xs);
    font-weight: var(--primary-weight);
  }
  /* A dot, drawn so that it stands in the middle in every font. */
  .status::after {
    content: "";
    width: var(--a);
    height: var(--a);
    border-radius: var(--pill);
    background: currentcolor;
  }
  .status[data-status]:not([data-status="changed"])::after {
    width: auto;
    height: auto;
    background: none;
  }
  .status[data-status="new"]::after {
    content: "+";
  }
  .status[data-status="deleted"]::after {
    content: "−";
  }
  .status[data-status="renamed"]::after {
    content: "→";
  }
  .status[data-status="conflicted"]::after {
    content: "!";
  }
</style>
