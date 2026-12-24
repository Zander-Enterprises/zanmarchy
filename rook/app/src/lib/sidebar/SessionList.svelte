<!--
  The sessions under their folders: Home first, then the project used last, and in
  each the session used last first. The list is one stop for Tab, however long it
  is: the arrow keys, Home and End move within it, and Right leads from a session
  to its Delete button.
-->
<script lang="ts">
  import { tick, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { reasonOf, type SessionView } from "../chat/protocol";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Icon from "../components/Icon.svelte";
  import { hasNoFocus } from "../git/focus";
  import DeleteChat from "./DeleteChat.svelte";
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
    /** The question about deleting a chat opened; null once the chat is kept. */
    onasking: (session: number | null) => void;
    /** Takes a deleted chat out of the rest of the window. */
    ondeleted: (entry: SessionView) => Promise<void>;
  }

  let { sessions, open, hasDraft, onopen, onstart, onasking, ondeleted }: Props = $props();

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
  /** What the last delete left on this PC. */
  let leftover = $state("");
  /**
   * The chat the owner is asked about, its place among the sessions, and whether
   * it had unsent text when asked: what comes later is not lost.
   */
  let asked = $state.raw<{ entry: SessionView; at: number; hadDraft: boolean } | null>(null);

  const shown = $derived(sessions.list.slice(0, limit));
  const rest = $derived(sessions.list.length - shown.length);
  const groups = $derived(groupsOf(shown));

  // What each button is known by.
  const headKey = (group: Group) => `head ${group.key}`;
  const newKey = (group: Group) => `new ${group.key}`;
  const rowKey = (session: number | null) => `session ${session}`;
  const deleteKey = (session: number) => `delete ${session}`;

  /** The buttons there are, from top to bottom. */
  const keys = $derived(
    groups.flatMap((group) => [
      headKey(group),
      ...(group.missing ? [] : [newKey(group)]),
      ...(closed.has(group.key)
        ? []
        : group.entries.flatMap((entry) => [rowKey(entry.session), deleteKey(entry.session)])),
    ]),
  );
  /** The one that Tab goes to. */
  const stop = $derived([visited, rowKey(open)].find((key) => keys.includes(key)) ?? keys[0]);
  const tabindexOf = (key: string) => (key === stop ? 0 : -1);

  function pressed(event: KeyboardEvent) {
    if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    // Up and Down pass the Delete buttons, which count as their session's row.
    const all = [...(list?.querySelectorAll<HTMLElement>("button:not([data-delete])") ?? [])];
    const row = document.activeElement?.closest("li");
    const main = row ? row.querySelector("button") : document.activeElement;
    const at = all.findIndex((button) => button === main);
    const targets: Record<string, HTMLElement | null | undefined> = {
      ArrowDown: all[at + 1],
      ArrowUp: all[at - 1],
      ArrowRight: row?.querySelector<HTMLElement>("[data-delete]"),
      ArrowLeft: row?.querySelector<HTMLElement>("button"),
      Home: all[0],
      End: all[all.length - 1],
    };
    if (!(event.key in targets) || at < 0) return;
    event.preventDefault();
    targets[event.key]?.focus();
  }

  const sessionRows = () => [...(list?.querySelectorAll<HTMLElement>("[data-session]") ?? [])];

  function askToDelete(entry: SessionView) {
    const at = sessionRows().findIndex((row) => row.dataset.session === String(entry.session));
    asked = { entry, at, hadDraft: hasDraft(entry.session) };
    leftover = "";
    onasking(entry.session);
  }

  async function answered(isDeleted: boolean, stays: string | null) {
    const question = asked;
    asked = null;
    leftover = stays ?? "";
    if (!question || !isDeleted) return onasking(null);
    await ondeleted(question.entry);
    await tick();
    // To the one that took its place, unless the owner has gone elsewhere.
    const rows = sessionRows();
    if (hasNoFocus()) rows[Math.min(question.at, rows.length - 1)]?.focus();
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
{#if leftover}
  <p class="failed" role="alert"><span aria-hidden="true">{"! "}</span>{visible(leftover)}</p>
{/if}
{#if shown.length > 0}
  <!-- The keys come from the buttons inside. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    bind:this={list}
    role="group"
    aria-label="All sessions; the arrow keys move between them, Right to a chat's Delete button"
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
                <button
                  type="button"
                  class="delete"
                  data-delete
                  tabindex={tabindexOf(deleteKey(entry.session))}
                  aria-label="Delete chat: {titleOf(entry)}"
                  title="Delete chat"
                  onfocus={() => (visited = deleteKey(entry.session))}
                  onclick={() => askToDelete(entry)}
                >
                  <span aria-hidden="true">×</span>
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
{#if asked}
  <DeleteChat
    {sessions}
    entry={sessions.find(asked.entry.session) ?? asked.entry}
    hasDraft={asked.hadDraft}
    onanswer={answered}
  />
{/if}

<style>
  ul {
    padding: 0;
    list-style: none;
  }
  .head,
  li {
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
  .new,
  .delete {
    display: grid;
    flex: none;
    place-items: center;
    width: var(--hit);
    color: var(--secondary);
  }
  /* Seen on the open chat, and on a row under the pointer or with the focus. */
  .delete {
    opacity: 0;
  }
  li:hover .delete,
  li:focus-within .delete,
  .session[aria-current] + .delete {
    opacity: 1;
  }
  /* A × this large matches the drawn "+" above it. */
  .delete span {
    font-size: calc(var(--icon) * 4 / 3);
    line-height: var(--icon);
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
    flex: 1;
    min-width: 0;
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
