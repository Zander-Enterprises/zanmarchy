<!--
  The sessions under their folders: Home first, then the project used last, and in
  each the session used last first. The list is one stop for Tab, however long it
  is: the arrow keys, Home and End move within it.
-->
<script lang="ts">
  import { tick, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Icon from "../components/Icon.svelte";
  import { type Group, groupsOf, noteOf, type Sessions, titleOf } from "./sessions.svelte";

  interface Props {
    sessions: Sessions;
    /** The session on the screen. */
    open: number | null;
    /** Whether a session has unsent text. */
    hasDraft: (session: number) => boolean;
    onopen: (session: number) => void;
    /** Shows the session that was started. */
    onstart: (session: number) => void;
  }

  let { sessions, open, hasDraft, onopen, onstart }: Props = $props();

  /** How many sessions are shown at first, and added by "Show more". */
  const PAGE = 50;

  let limit = $state(PAGE);
  /** The groups whose sessions are hidden. */
  const closed = new SvelteSet<string>();
  /** The button that had the focus last. */
  let visited = $state("");
  let list = $state<HTMLElement>();
  /** Why no session was started. */
  let failed = $state("");
  let isStarting = false;

  const shown = $derived(sessions.list.slice(0, limit));
  const rest = $derived(sessions.list.length - shown.length);
  const groups = $derived(groupsOf(shown));

  // What each button is known by.
  const headKey = (group: Group) => `head ${group.key}`;
  const newKey = (group: Group) => `new ${group.key}`;
  const rowKey = (session: number | null) => `session ${session}`;

  /** The buttons there are, from top to bottom. */
  const keys = $derived(
    groups.flatMap((group) => [
      headKey(group),
      ...(group.missing ? [] : [newKey(group)]),
      ...(closed.has(group.key) ? [] : group.entries.map((entry) => rowKey(entry.session))),
    ]),
  );
  /** The one that Tab goes to. */
  const stop = $derived([visited, rowKey(open)].find((key) => keys.includes(key)) ?? keys[0]);
  const tabindexOf = (key: string) => (key === stop ? 0 : -1);

  function pressed(event: KeyboardEvent) {
    if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    const all = [...(list?.querySelectorAll<HTMLElement>("button") ?? [])];
    const at = all.findIndex((button) => button === document.activeElement);
    const targets: Record<string, number | undefined> = {
      ArrowDown: at + 1,
      ArrowUp: at - 1,
      Home: 0,
      End: all.length - 1,
    };
    const to = targets[event.key];
    if (to === undefined || at < 0) return;
    event.preventDefault();
    all[to]?.focus();
  }

  /** Once the focus has left the list, Tab comes back to the open session. */
  function left(event: FocusEvent) {
    if (!(event.relatedTarget instanceof Node && list?.contains(event.relatedTarget))) visited = "";
  }

  // A new list can move the button that has the focus, which would lose it.
  $effect.pre(() => {
    void sessions.list;
    const focused = document.activeElement;
    if (!(focused instanceof HTMLElement) || !list?.contains(focused)) return;
    void tick().then(() => {
      if (document.activeElement === document.body && focused.isConnected) focused.focus();
    });
  });

  /** The folder of the open session, once the list has it. */
  const openKey = $derived(groupsOf(sessions.list.filter((entry) => entry.session === open))[0]?.key);

  // The session that comes on the screen can be seen in the list too.
  $effect.pre(() => {
    void open;
    const key = openKey;
    if (key !== undefined) untrack(() => closed.delete(key));
  });

  function toggle(group: Group) {
    if (!closed.delete(group.key)) closed.add(group.key);
  }

  async function start(group: Group) {
    if (isStarting) return;
    isStarting = true;
    failed = "";
    try {
      onstart(await sessions.start(group.pick));
    } catch (error) {
      failed = reasonOf(error);
      // The folder may have gone.
      void sessions.refresh();
    } finally {
      isStarting = false;
    }
  }

  async function showMore() {
    const first = sessions.list[limit];
    limit += PAGE;
    if (!first) return;
    const group = groups.find((group) => group.entries.includes(first));
    if (group) closed.delete(group.key);
    await tick();
    list?.querySelector<HTMLElement>(`[data-session="${first.session}"]`)?.focus();
  }
</script>

{#if sessions.problem}
  <ErrorPanel title="The sessions can't be listed" reason={visible(sessions.problem)}>
    <Button onclick={() => sessions.refresh()}>Try again</Button>
  </ErrorPanel>
{/if}
{#if failed}
  <p class="failed" role="alert"><span aria-hidden="true">{"! "}</span>No session was started: {visible(failed)}</p>
{/if}
{#if shown.length > 0}
  <!-- The keys come from the buttons inside. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    bind:this={list}
    role="group"
    aria-label="All sessions; the arrow keys move between them"
    onkeydown={pressed}
    onfocusout={left}
  >
    {#each groups as group (group.key)}
      {const isOpen = $derived(!closed.has(group.key))}
      <div>
        <div class="head">
          <button
            type="button"
            class="folder"
            tabindex={tabindexOf(headKey(group))}
            aria-expanded={isOpen}
            onfocus={() => (visited = headKey(group))}
            onclick={() => toggle(group)}
          >
            <span aria-hidden="true">{isOpen ? "▾" : "▸"}</span>
            <Icon name={group.pick.kind === "home" ? "home" : "folder"} />
            <span class="words">
              <span class="name">{group.name}</span>
              {#if group.pick.kind === "home"}<span class="note">Broad access</span>{/if}
            </span>
          </button>
          {#if !group.missing}
            <button
              type="button"
              class="new"
              tabindex={tabindexOf(newKey(group))}
              aria-label="New session in {group.name}"
              onfocus={() => (visited = newKey(group))}
              onclick={() => start(group)}
            >
              <Icon name="plus" />
            </button>
          {/if}
        </div>
        {#if isOpen}
          <ul aria-label={group.name}>
            {#each group.entries as entry (entry.session)}
              {const note = $derived(noteOf(entry, hasDraft(entry.session)))}
              <li>
                <button
                  type="button"
                  class="session"
                  data-session={entry.session}
                  tabindex={tabindexOf(rowKey(entry.session))}
                  aria-current={entry.session === open ? "true" : undefined}
                  onfocus={() => (visited = rowKey(entry.session))}
                  onclick={() => onopen(entry.session)}
                >
                  <span class="name">{titleOf(entry)}</span>
                  {#if note}<span class="note">{note}</span>{/if}
                </button>
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    {/each}
  </div>
{/if}
{#if rest > 0}
  <Button form="ghost" onclick={showMore}>Show more sessions ({rest} more)</Button>
{/if}

<style>
  ul {
    padding: 0;
    list-style: none;
  }
  .head {
    display: flex;
  }
  button {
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
  button:active,
  button[aria-current] {
    background: var(--hover);
    box-shadow: var(--chosen);
  }
  button:focus-visible {
    outline-offset: var(--ring-inset);
  }
  .folder {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--b);
    min-width: 0;
    color: var(--secondary);
    font-size: var(--sm);
  }
  .new {
    display: grid;
    place-items: center;
    width: var(--hit);
    color: var(--secondary);
  }
  .words,
  .session {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-content: center;
  }
  .words {
    flex: 1;
    min-width: 0;
  }
  .session {
    width: 100%;
    padding-left: var(--f);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    color: var(--secondary);
    font-size: var(--xs);
  }
  .failed {
    font-size: var(--xs);
    font-weight: var(--strong-weight);
    overflow-wrap: anywhere;
  }
</style>
