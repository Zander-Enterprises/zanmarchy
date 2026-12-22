<!--
  The changed files, each with what happened to it, how much of it is staged and a
  button to stage or unstage it. The list is one stop for Tab: Up, Down, Home and
  End move between files, Left and Right between a file and its button.
-->
<script lang="ts">
  import { tick } from "svelte";
  import Button from "../../components/Button.svelte";
  import type { Changes } from "./changes.svelte";
  import type { Change, Look } from "./protocol";
  import {
    canStage,
    CLEAR_SEARCH,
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

  const all = $derived(changes.listed);
  const found = $derived(changes.found);
  const shown = $derived(found.slice(0, limit));
  const rest = $derived(found.length - shown.length);
  /** How many files "Stage all" takes, shown or not. */
  const stageable = $derived(all.filter(canStage).length);

  // The search stays once the list was long, or one that was typed can't be cleared.
  $effect.pre(() => {
    if (all.length > PAGE) hasSearch = true;
  });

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
      ArrowRight: [at, 1],
      ArrowLeft: [at, 0],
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
</script>

<!-- An empty, a half and a full circle. Drawn, since fonts differ in the half one. -->
{#snippet mark(howMuch: Stagedness)}
  <svg viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5">
    {#if howMuch === "conflict"}
      <path d="M8 3v6M8 11.5V13" />
    {:else}
      <circle cx="8" cy="8" r="5" />
      {#if howMuch === "partly"}<path d="M8 3a5 5 0 0 0 0 10z" fill="currentColor" />{/if}
      {#if howMuch === "fully"}<circle cx="8" cy="8" r="5" fill="currentColor" />{/if}
    {/if}
  </svg>
{/snippet}

<section aria-label="Changed files">
  <div class="head">
    <p>{look.status.total === 0 ? "Nothing has changed." : `${files(look.status.total)} changed`}</p>
    {#if stageable > 0 && changes.isNarrowed}
      <p>{CLEAR_SEARCH}</p>
    {:else if stageable > 0}
      <Button onclick={() => changes.stageAll()}>{rest > 0 ? `Stage all ${files(stageable)}` : "Stage all"}</Button>
    {/if}
  </div>
  {#if look.status.total > all.length}
    <p>
      <span aria-hidden="true">{"! "}</span>Only {all.length.toLocaleString("en")} of them are listed, and “Stage all” takes only those.
    </p>
  {/if}
  {#if hasSearch}
    <label>
      <span>Search by name</span>
      <input type="search" autocomplete="off" spellcheck="false" bind:value={changes.search} />
    </label>
    <p role="status">{changes.isNarrowed ? `${files(found.length)} found` : ""}</p>
  {/if}
  {#if shown.length > 0}
    <!-- The keys come from the buttons inside. -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <ul bind:this={list} aria-label="Files; the arrow keys move between them" onkeydown={pressed}>
      {#each shown as change (change.path.id)}
        {const name = $derived(nameOf(change.path))}
        {const howMuch = $derived(stagednessOf(change))}
        {const action = $derived(rowAction(change))}
        <li class={howMuch}>
          <button
            type="button"
            class="file"
            tabindex={tabindexOf(nameKey(change))}
            aria-current={change.path.id === changes.chosen?.id ? "true" : undefined}
            onfocus={() => (visited = nameKey(change))}
            onclick={() => changes.choose(change.path)}
          >
            {@render mark(howMuch)}
            <span class="words">
              <span>{name}</span>
              <span class="note">{STAGEDNESS[howMuch]}: {whatHappened(change)}</span>
            </span>
          </button>
          {#if action}
            <button
              type="button"
              class="act"
              tabindex={tabindexOf(actKey(change))}
              aria-label="{action.label}: {name}"
              onfocus={() => (visited = actKey(change))}
              onclick={() => changes.stageFile(change.path, action.area)}>{action.label}</button
            >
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
  section,
  label {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
    font-size: var(--sm);
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--b);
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
    max-height: var(--field-limit);
    padding: var(--a);
    overflow-y: auto;
    border: var(--line);
    border-radius: var(--r);
    list-style: none;
  }
  li {
    display: flex;
    align-items: start;
    gap: var(--b);
  }
  li button {
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border-radius: var(--r);
    cursor: pointer;
  }
  li button:hover,
  li button[aria-current] {
    background: var(--hover);
  }
  li button[aria-current] {
    box-shadow: var(--chosen);
  }
  li button:focus-visible {
    outline-offset: var(--ring-inset);
  }
  .file {
    display: flex;
    flex: 1;
    gap: var(--b);
    min-width: 0;
    text-align: left;
    overflow-wrap: anywhere;
  }
  .act {
    flex: none;
    border: var(--outline);
  }
  /* What is only partly staged asks for a second look. */
  .partly .act {
    border-style: dashed;
  }
  svg {
    flex: none;
    width: var(--d);
    height: var(--d);
  }
  .words {
    display: grid;
    flex: 1;
    min-width: 0;
  }
  .note {
    color: var(--secondary);
    font-size: var(--xs);
  }
</style>
