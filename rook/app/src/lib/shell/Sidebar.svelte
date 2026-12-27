<!-- The sidebar: the logo, Find, the pages, and the lists of the pages in a group. -->
<script lang="ts">
  import { tick } from "svelte";
  import Icon from "../components/Icon.svelte";
  import { mark } from "../components/icons";
  import Logo from "../components/Logo.svelte";
  import NavItem from "../components/NavItem.svelte";
  import type { Location } from "./location";
  import { groups, type Group, type Section } from "./navigation";

  interface Props {
    sections: readonly Section[];
    here: Location;
    go: (to: Location) => void;
    /** "Editor" was chosen. */
    oneditor: () => void;
    /** The editor has text that is not saved. */
    unsaved?: boolean;
    /** What goes on in the chats, and the words for it. */
    activity?: { mark: "waiting" | "answering" | "draft"; says: string };
  }

  let { sections, here, go, oneditor, unsaved = false, activity }: Props = $props();

  const id = $props.id();

  let aside = $state<HTMLElement>();
  let nav = $state<HTMLElement>();
  let find = $state<HTMLInputElement>();
  let query = $state("");
  let isNarrow = $state(foldsItself());
  /** What the owner chose with the button; null follows the window's width. */
  let chosen = $state<boolean | null>(null);
  /** Unfolded for a search alone, until it is over. */
  let isFinding = $state(false);

  const compact = $derived(!isFinding && (chosen ?? isNarrow));
  const current = $derived(here.kind === "section" ? here.id : here.kind);
  /** The group of the page that is open. */
  const parent = $derived(sections.find((section) => section.id === current)?.group);
  // The list that is shown: the open page's, until another is opened or left.
  let group = $derived.by(() => {
    void current;
    return parent;
  });

  const search = $derived(query.trim().toLowerCase());
  const matches = (label: string) => label.toLowerCase().includes(search);
  const isFoot = (section: Section) => section.id === "notifications";
  const listed = $derived(
    sections.filter((section) => {
      if (search) return matches(`${section.group ?? ""} ${section.label}`);
      return !isFoot(section) && section.group === group;
    }),
  );
  const foot = $derived(search ? [] : sections.filter(isFoot));
  const parents = $derived((Object.keys(groups) as Group[]).filter((name) => sections.some((s) => s.group === name)));

  /** Where focus goes when the control that had it goes away. */
  export function focusCurrent() {
    nav?.querySelector<HTMLElement>("[aria-current], [data-active]")?.focus();
  }

  function done() {
    query = "";
    isFinding = false;
  }

  function visit(section: Section) {
    done();
    group = section.group;
    go({ kind: "section", id: section.id });
  }

  function choose(to: () => void) {
    done();
    to();
  }

  async function enter(name: Group) {
    const first = sections.find((section) => section.group === name);
    if (!first) return;
    if (parent === name) group = name;
    else visit(first);
    await tick();
    focusCurrent();
  }

  async function back() {
    const from = group;
    group = undefined;
    await tick();
    nav?.querySelector<HTMLElement>(`[data-group="${from}"]`)?.focus();
  }

  async function searchPages() {
    if (compact) isFinding = true;
    await tick();
    find?.focus();
    find?.select();
  }

  /** Whether a key typed here is text, or belongs to a list that jumps by letter. */
  function takesLetters(node: EventTarget): boolean {
    if (!(node instanceof HTMLElement)) return false;
    return node.isContentEditable || node.matches("input, textarea, select, [contenteditable], [role=tree]");
  }

  /** F finds a page, from wherever it isn't a letter to type. */
  function shortcut(event: KeyboardEvent) {
    if (event.defaultPrevented || event.isComposing || event.repeat) return;
    if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    if (event.key.toLowerCase() !== "f" || document.querySelector("dialog[open]")) return;
    // Not while something lies over the sidebar.
    if (aside?.closest("[inert]") || event.composedPath().some(takesLetters)) return;
    event.preventDefault();
    void searchPages();
  }

  async function findKey(event: KeyboardEvent) {
    if (event.key === "Enter" && search) {
      event.preventDefault();
      nav?.querySelector<HTMLButtonElement>(".pages button")?.click();
      await tick();
      focusCurrent();
    }
    if (event.key !== "Escape") return;
    event.preventDefault();
    if (query) return void (query = "");
    done();
    await tick();
    focusCurrent();
  }

  // Escape in a group's list leads back to the whole list.
  function navKey(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented || !group || search) return;
    event.preventDefault();
    void back();
  }

  /** A search that was left with nothing typed folds the sidebar again. */
  function left(event: FocusEvent) {
    if (!query && !(event.relatedTarget instanceof Node && aside?.contains(event.relatedTarget))) isFinding = false;
  }

  /** A narrow window folds the sidebar by itself; tokens.css says how narrow. */
  function foldsItself() {
    return getComputedStyle(document.documentElement).getPropertyValue("--navigation-folds").trim() === "1";
  }

  // A window that crosses that width folds or unfolds again, whatever was chosen before.
  function resized() {
    const now = foldsItself();
    if (now === isNarrow) return;
    isNarrow = now;
    chosen = null;
  }
</script>

<svelte:window onkeydown={shortcut} onresize={resized} />

<aside aria-label="Workspace" class={{ compact }} bind:this={aside} onfocusout={left}>
  <div class="brand">
    {#if compact}
      <svg class="mark" viewBox="0 0 32 32" fill="currentColor" fill-rule="evenodd" role="img" aria-label="Rook"
        ><path d={mark} /></svg
      >
    {:else}
      <Logo />
    {/if}
    <button
      type="button"
      class="fold"
      title={compact ? "Expand sidebar" : "Collapse sidebar"}
      aria-label={compact ? "Expand sidebar" : "Collapse sidebar"}
      onclick={() => {
        chosen = !compact;
        done();
      }}><Icon name="panel" /></button
    >
  </div>

  {#if compact}
    <button type="button" class="seek" title="Find (F)" aria-label="Find a page" onclick={searchPages}
      ><Icon name="find" /></button
    >
  {:else}
    <label>
      <Icon name="find" />
      <input
        type="text"
        aria-label="Find a page"
        placeholder="Find"
        autocomplete="off"
        spellcheck="false"
        bind:this={find}
        bind:value={query}
        onkeydown={findKey}
      />
      {#if !query}<kbd aria-hidden="true">F</kbd>{/if}
    </label>
  {/if}

  <!-- The keys come from the buttons inside. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <nav aria-label="Sections" bind:this={nav} onkeydown={navKey}>
    <div class="pages">
      {#if group && !search}
        <button type="button" class="back" title="Back" aria-label="Back to all pages" onclick={back}>
          <Icon name="back" /><span class={{ "sr-only": compact }}>{group}</span>
        </button>
      {:else}
        {#if matches("Chat")}
          <NavItem
            label="Chat"
            icon="chat"
            {compact}
            current={current === "session"}
            mark={activity?.mark}
            describedBy={activity && `${id}-activity`}
            onclick={() => choose(() => go({ kind: "session" }))}
          />
        {/if}
        {#if matches("Editor")}
          <NavItem
            label="Editor"
            icon="editor"
            {compact}
            current={current === "files"}
            mark={unsaved ? "unsaved" : undefined}
            describedBy={unsaved ? `${id}-unsaved` : undefined}
            onclick={() => choose(oneditor)}
          />
        {/if}
      {/if}
      <!-- Keyed by position, so a duplicated id in the list cannot stop the app. -->
      {#each listed as section, index (index)}
        <NavItem
          label={section.label}
          icon={section.icon}
          {compact}
          current={current === section.id}
          onclick={() => visit(section)}
        />
      {/each}
      {#if !group && !search}
        <hr />
        {#each parents as name (name)}
          {#if name !== "Settings"}
            <NavItem
              label={name}
              icon={groups[name]}
              group={name}
              {compact}
              current={false}
              active={parent === name}
              onclick={() => enter(name)}
            />
          {/if}
        {/each}
      {:else if search && !listed.length && !matches("Chat") && !matches("Editor")}
        <p role="status">No page found</p>
      {/if}
    </div>
    <div class="foot">
      {#each foot as section (section.id)}
        <NavItem
          label={section.label}
          icon={section.icon}
          {compact}
          current={current === section.id}
          onclick={() => visit(section)}
        />
      {/each}
      {#if !search && parents.includes("Settings")}
        <NavItem
          label="Settings"
          icon={groups.Settings}
          group="Settings"
          {compact}
          current={false}
          active={parent === "Settings" && group !== "Settings"}
          onclick={() => enter("Settings")}
        />
      {/if}
    </div>
  </nav>
  <span id="{id}-activity" hidden>{activity?.says}</span>
  <span id="{id}-unsaved" hidden>Text in the editor is not saved.</span>
</aside>

<style>
  aside,
  nav {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  aside {
    gap: var(--sidebar-gap);
    padding: var(--sidebar-top) var(--b) var(--b);
    border-right: var(--line);
  }
  .brand {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding-left: var(--b);
  }
  .compact .brand {
    flex-direction: column;
    gap: var(--a);
    padding: 0;
  }
  .mark {
    width: var(--f);
    height: var(--f);
  }
  .fold,
  .seek {
    display: grid;
    flex: none;
    place-items: center;
    width: var(--hit);
    min-height: var(--hit);
    border-radius: var(--r);
    color: var(--secondary);
    cursor: pointer;
  }
  .seek {
    width: 100%;
  }
  .fold:hover,
  .seek:hover,
  .back:hover {
    background: var(--hover);
    color: var(--primary);
  }
  label {
    display: flex;
    align-items: center;
    gap: var(--b);
    min-height: var(--hit);
    padding-inline: var(--b);
    border: var(--line);
    border-radius: var(--r);
    background: var(--surface);
    color: var(--secondary);
  }
  label:focus-within {
    outline: var(--focus);
  }
  input {
    flex: 1;
    min-width: 0;
    min-height: 0;
    padding: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--primary);
    font: inherit;
    font-size: var(--navigation-font);
  }
  input::placeholder {
    color: var(--secondary);
  }
  kbd {
    padding-inline: var(--a);
    border: var(--line);
    border-radius: var(--a);
    font: var(--xs) / var(--leading) var(--mono);
  }
  nav {
    flex: 1;
  }
  /* A short window scrolls the pages; Notifications and Settings stay. */
  .pages,
  .foot {
    display: flex;
    flex-direction: column;
    gap: var(--a);
  }
  .pages {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    scrollbar-width: thin;
  }
  .foot:not(:empty) {
    padding-top: var(--b);
    border-top: var(--line);
  }
  /* The group's name stands in the middle: as much room after it as the arrow takes. */
  .back {
    display: grid;
    grid-template-columns: var(--e) minmax(0, 1fr) var(--e);
    align-items: center;
    width: 100%;
    min-height: var(--navigation-item);
    padding: var(--a) var(--nav-inset);
    border-radius: var(--r);
    color: var(--secondary);
    font-size: var(--navigation-font);
    font-weight: var(--strong-weight);
    cursor: pointer;
  }
  .compact .back {
    grid-template-columns: minmax(0, 1fr);
    justify-items: center;
    padding-inline: var(--a);
  }
  button:focus-visible {
    outline-offset: var(--ring-inset);
  }
  hr {
    width: calc(100% - 2 * var(--b));
    margin-block: var(--b);
    border: 0;
    border-top: var(--line);
  }
  p {
    padding: var(--b) var(--nav-inset);
    color: var(--secondary);
    font-size: var(--sm);
  }
</style>
