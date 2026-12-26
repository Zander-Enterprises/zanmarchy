<!--
  The search box over the chats. While something is typed in it, what was found
  stands in place of the list. Nothing typed or found is kept anywhere.
-->
<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import { reasonOf, type SearchResult } from "../chat/protocol";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import { folderLabel } from "../shell/location";
  import { type Sessions, titleOf } from "./sessions.svelte";

  interface Props {
    sessions: Sessions;
    /** The session on the screen. */
    open: number | null;
    onopen: (session: number) => void;
    /** The whole list, hidden while there is a search. */
    children: Snippet;
  }

  let { sessions, open, onopen, children }: Props = $props();

  /** How long typing rests before the chats are searched. */
  const WAIT = 200;

  let query = $state("");
  let result = $state.raw<SearchResult | null>(null);
  /** Why the chats could not be searched. */
  let problem = $state("");
  let root = $state<HTMLElement>();
  let input = $state<HTMLInputElement>();
  /** Goes up with each change of the text, so a late answer to an older one is dropped. */
  let turn = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const isSearching = $derived(query.trim() !== "");
  const count = $derived.by(() => {
    if (problem !== "") return "";
    if (result === null) return "Searching…";
    const found = result.found.length;
    if (found === 0) return "No chat found";
    if (result.more) return `The first ${found} chats that match; there are more`;
    return found === 1 ? "1 chat found" : `${found} chats found`;
  });

  onMount(() => () => clearTimeout(timer));

  function typed(text: string) {
    query = text;
    const mine = ++turn;
    clearTimeout(timer);
    problem = "";
    if (text.trim() === "") result = null;
    else timer = setTimeout(() => void search(text, mine), WAIT);
  }

  async function search(text: string, mine: number) {
    try {
      const found = await sessions.search(text);
      if (mine === turn) result = found;
    } catch (error) {
      if (mine !== turn) return;
      result = null;
      problem = reasonOf(error);
    }
  }

  function showAll() {
    typed("");
    input?.focus();
  }

  function pressed(event: KeyboardEvent) {
    if (event.key === "Escape" && query !== "") {
      event.preventDefault();
      showAll();
      return;
    }
    if (!isSearching || (event.key !== "ArrowDown" && event.key !== "ArrowUp")) return;
    const stops = [input, ...(root?.querySelectorAll<HTMLElement>("[data-found]") ?? [])];
    const at = stops.findIndex((stop) => stop === document.activeElement);
    if (at < 0) return;
    event.preventDefault();
    stops[at + (event.key === "ArrowDown" ? 1 : -1)]?.focus();
  }
</script>

<!-- The keys come from the box and the buttons inside. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div bind:this={root} onkeydown={isSearching ? pressed : undefined}>
  <input
    bind:this={input}
    type="search"
    aria-label="Search messages or projects"
    placeholder="Search messages or projects"
    autocomplete="off"
    spellcheck="false"
    maxlength="200"
    value={query}
    oninput={(event) => typed(event.currentTarget.value)}
  />
  {#if isSearching}
    <p class="count" role="status">{count}</p>
    {#if problem}
      <p class="failed" role="alert"><span aria-hidden="true">{"! "}</span>The chats can't be searched: {visible(problem)}</p>
    {/if}
    {#if result}
      <ul aria-label="Chats found">
        {#each result.found as one (one.session)}
          <li>
            <button
              type="button"
              data-found={one.session}
              aria-current={one.session === open ? "true" : undefined}
              onclick={() => onopen(one.session)}
            >
              <span class="name">{folderLabel(one.folder)} / {titleOf(one)}</span>
              <span class="piece">{visible(one.before)}<mark>{visible(one.found)}</mark>{visible(one.after)}</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    <Button form="ghost" onclick={showAll}>Show all chats</Button>
  {/if}
</div>
<div hidden={isSearching}>{@render children()}</div>

<style>
  input {
    width: 100%;
    min-height: var(--hit);
    margin-bottom: var(--b);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  input::placeholder {
    color: var(--secondary);
  }
  ul {
    padding: 0;
    list-style: none;
  }
  button {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    width: 100%;
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border-radius: var(--r);
    text-align: left;
    cursor: pointer;
    transition: background var(--ease);
  }
  button:hover {
    background: var(--hover);
  }
  button[aria-current] {
    background: var(--hover);
    box-shadow: var(--chosen);
  }
  button:focus-visible {
    outline-offset: var(--ring-inset);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .piece,
  .count {
    color: var(--secondary);
    font-size: var(--xs);
    overflow-wrap: anywhere;
  }
  mark {
    background: transparent;
    color: var(--primary);
    font-weight: var(--strong-weight);
    text-decoration: underline;
  }
  .failed {
    font-size: var(--xs);
    font-weight: var(--strong-weight);
    overflow-wrap: anywhere;
  }
</style>
