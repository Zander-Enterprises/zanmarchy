<!--
  The Memory page: the notes Rook keeps on this PC, to add, read, search, change
  and delete, and which of them cloud engines may get. See docs/rook-memory.md.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, tick } from "svelte";
  import { type Projects, reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Spinner from "../components/Spinner.svelte";
  import { dropRepeat } from "../git/focus";
  import Question from "../git/Question.svelte";
  import "../hub/block.css";
  import { folderName } from "../shell/location";
  import { whenOf } from "../sidebar/when";
  import { type MemoryView, type Note, NOTES_CHANGED, type Reach } from "./protocol";

  /** The filter's choices that are no folder. A folder's path starts with "/". */
  const ALL = "all";
  const EVERYWHERE = "everywhere";

  const SOURCES: Record<Note["source"], string> = {
    typed: "Typed by you",
    chat: "From a chat",
    chat_gone: "From a chat that is gone",
  };

  let memory = $state.raw<MemoryView | null>(null);
  let loadFailed = $state("");
  /** Why the last thing done to a note or the switch did not work. */
  let failed = $state("");

  let projects = $state.raw<Projects | null>(null);
  let projectsFailed = $state("");

  let draft = $state("");
  /** The project's name; empty for everywhere. */
  let draftPlace = $state("");
  let addFailed = $state("");
  let isAdding = $state(false);

  let search = $state("");
  let place = $state(ALL);
  let reach = $state.raw<Reach | null>(null);
  /** Goes up with each look, so a late reply to an older one is dropped. */
  let reachTurn = 0;

  let editing = $state<number | null>(null);
  let edited = $state("");
  let editFailed = $state("");
  let deleting = $state.raw<Note | null>(null);
  let deleteFailed = $state("");

  let list = $state<HTMLElement>();
  const id = $props.id();

  const notes = $derived(memory?.notes ?? []);
  /** The folders to filter by: the projects, and those only a note still names. */
  const folders = $derived.by(() => {
    const listed = projects ? projects.names.map((name) => `${projects?.path}/${name}`) : [];
    const noted = notes.flatMap((note) => note.project ?? []);
    return [...new Set([...listed, ...noted])].sort((a, b) => folderName(a).localeCompare(folderName(b)));
  });
  const shown = $derived.by(() => {
    const wanted = search.trim().toLowerCase();
    return notes.filter((note) => {
      const isThere = place === ALL || (note.project ?? EVERYWHERE) === place;
      return isThere && note.text.toLowerCase().includes(wanted);
    });
  });

  const count = (many: number) => (many === 1 ? "1 note" : `${many} notes`);
  const placeName = (project: string | null) => (project === null ? "Everywhere" : folderName(project));
  const length = (text: string) => [...text.trim()].length;

  async function read() {
    try {
      memory = await invoke<MemoryView>("memory_list");
      loadFailed = "";
    } catch (error) {
      loadFailed = reasonOf(error);
      return;
    }
    // A folder that only a deleted note named is no longer a choice.
    if (place !== ALL && place !== EVERYWHERE && !folders.includes(place)) place = ALL;
    await look();
  }

  /** What a chat in the chosen place would get. */
  async function look() {
    const turn = ++reachTurn;
    reach = null;
    if (place === ALL) return;
    const project = place === EVERYWHERE ? null : place;
    try {
      const found = await invoke<Reach>("memory_reach", { project });
      if (turn === reachTurn) reach = found;
    } catch (error) {
      if (turn === reachTurn) failed = reasonOf(error);
    }
  }

  function show(chosen: string) {
    place = chosen;
    void look();
  }

  async function readProjects() {
    try {
      projects = await invoke<Projects>("project_list");
    } catch (error) {
      projectsFailed = reasonOf(error);
    }
  }

  onMount(() => {
    void read();
    void readProjects();
  });

  /** One change to what is kept; the page shows what holds afterwards. */
  async function change(command: string, args: Record<string, unknown>): Promise<string> {
    let why = "";
    try {
      await invoke(command, args);
    } catch (error) {
      why = reasonOf(error);
    }
    // A chat may show a note's words.
    window.dispatchEvent(new Event(NOTES_CHANGED));
    await read();
    return why;
  }

  async function turn(event: Event & { currentTarget: HTMLInputElement }) {
    const box = event.currentTarget;
    failed = "";
    failed = await change("memory_set_on", { on: box.checked });
    box.checked = memory?.on ?? false;
  }

  async function add() {
    if (isAdding) return;
    isAdding = true;
    const text = draft;
    addFailed = await change("memory_add", { text, project: draftPlace === "" ? null : draftPlace });
    // Not what was typed meanwhile.
    if (addFailed === "" && draft === text) draft = "";
    isAdding = false;
  }

  async function allow(note: Note, event: Event & { currentTarget: HTMLInputElement }) {
    const box = event.currentTarget;
    failed = "";
    failed = await change("memory_set_cloud", { id: note.id, allowed: box.checked, seen: note.text });
    box.checked = memory?.notes.find((now) => now.id === note.id)?.cloud ?? false;
  }

  const focusOn = async (selector: string) => {
    await tick();
    list?.querySelector<HTMLElement>(selector)?.focus();
  };

  async function edit(note: Note) {
    editing = note.id;
    edited = note.text;
    editFailed = "";
    await focusOn("textarea");
  }

  async function stopEditing(note: number) {
    editing = null;
    await focusOn(`[data-note="${note}"] .row button`);
  }

  async function save(note: number) {
    editFailed = await change("memory_edit", { id: note, text: edited });
    if (editFailed === "") await stopEditing(note);
  }

  async function remove(): Promise<boolean> {
    deleteFailed = await change("memory_delete", { id: deleting?.id });
    return deleteFailed === "";
  }

  async function answered(isDeleted: boolean) {
    deleting = null;
    deleteFailed = "";
    if (!isDeleted) return;
    // The button that asked went with its note.
    await tick();
    list?.focus();
  }
</script>

<div class="memory">
  <h1>Memory</h1>
  <p>
    Short notes that Rook keeps on this PC, whichever model answers. A note is for local models only, unless you allow
    cloud engines to get it.
  </p>
  <p class="strong">
    Rook's chats use these notes: a chat gets those for everywhere and for its project, as many as fit. A message that
    begins with “remember that” or “remember:” saves one.
  </p>

  {#if loadFailed}
    <ErrorPanel title="The notes can't be read" reason={visible(loadFailed)}>
      <Button onclick={read}>Try again</Button>
    </ErrorPanel>
  {:else if memory === null}
    <Spinner>Reading the notes…</Spinner>
  {:else}
    <label class="switch">
      <input type="checkbox" checked={memory.on} aria-describedby="{id}-off" onchange={turn} />
      Memory
    </label>
    <p class="note" id="{id}-off">
      Off means that no chat gets a note or saves one. The notes stay, and you can still change them here.
    </p>
    {#if failed}
      <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(failed)}</p>
    {/if}

    <section class="hub-block" aria-labelledby="{id}-new">
      <h2 id="{id}-new">Add a note</h2>
      <label for="{id}-draft">New note</label>
      <textarea id="{id}-draft" rows="3" bind:value={draft} aria-describedby="{id}-length"></textarea>
      <p class="note" id="{id}-length">
        {length(draft)} of {memory.limit} characters. Don't write passwords, keys or tokens: Rook refuses those it
        recognises, and can't recognise all.
      </p>
      <label for="{id}-for">Where it belongs</label>
      <select id="{id}-for" value={draftPlace} onchange={(event) => (draftPlace = event.currentTarget.value)}>
        <option value="">Everywhere</option>
        {#each projects?.names ?? [] as name (name)}
          <option value={name}>{visible(name)}</option>
        {/each}
      </select>
      {#if projectsFailed}
        <p class="note">No project can be chosen: {visible(projectsFailed)}</p>
      {/if}
      <div class="row"><Button form="primary" unavailable={isAdding} onclick={add}>Add note</Button></div>
      {#if addFailed}
        <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(addFailed)}</p>
      {/if}
    </section>

    <section class="notes" aria-labelledby="{id}-notes" tabindex="-1" bind:this={list}>
      <h2 id="{id}-notes">Notes</h2>
      <div class="finding">
        <label for="{id}-search">Search</label>
        <input id="{id}-search" type="search" bind:value={search} />
        <label for="{id}-place">Show</label>
        <select id="{id}-place" value={place} onchange={(event) => show(event.currentTarget.value)}>
          <option value={ALL}>All notes</option>
          <option value={EVERYWHERE}>Everywhere</option>
          {#each folders as folder (folder)}
            <option value={folder}>{folderName(folder)}</option>
          {/each}
        </select>
      </div>
      {#if reach}
        <p class="note" role="status">
          {#if memory.on}
            A chat in {place === EVERYWHERE ? "Home" : folderName(place)} would get {count(reach.local)} with a local
            model, and {count(reach.cloud)} with a cloud engine ({reach.held_back} held back), as far as they fit.
          {:else}
            Memory is off, so a chat would get no notes.
          {/if}
        </p>
      {/if}
      {#if notes.length === 0}
        <p>There are no notes yet.</p>
      {:else if shown.length === 0}
        <p>No note matches.</p>
      {/if}
      <ul aria-label="Notes">
        {#each shown as note (note.id)}
          <li data-note={note.id}>
            {#if editing === note.id}
              <label for="{id}-edit">Note</label>
              <textarea id="{id}-edit" rows="3" bind:value={edited}></textarea>
              <p class="note">
                {length(edited)} of {memory.limit} characters.
                {#if note.cloud}A changed text is for local models only, until you allow it again.{/if}
              </p>
              <div class="row">
                <Button form="primary" onclick={() => save(note.id)}>Save</Button>
                <Button onclick={() => stopEditing(note.id)}>Cancel</Button>
              </div>
              {#if editFailed}
                <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(editFailed)}</p>
              {/if}
            {:else}
              <p class="words"><bdi>{visible(note.text)}</bdi></p>
              <p class="note">
                {placeName(note.project)} · {SOURCES[note.source]} · made {whenOf(note.created_ms)}{note.updated_ms ===
                note.created_ms
                  ? ""
                  : ` · changed ${whenOf(note.updated_ms)}`}
              </p>
              <label class="switch">
                <input type="checkbox" checked={note.cloud} onchange={(event) => allow(note, event)} />
                Cloud engines may get it
              </label>
              <div class="row">
                <Button onclick={() => edit(note)}>Edit</Button>
                <Button form="danger" onclick={() => (deleting = note)}>Delete</Button>
              </div>
            {/if}
          </li>
        {/each}
      </ul>
    </section>
  {/if}
</div>

{#if deleting}
  <!-- The rest of a double click, and Enter held down, answer nothing. -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div onclickcapture={dropRepeat} onkeydowncapture={dropRepeat}>
    <Question
      title="Delete this note?"
      yes="Delete note"
      form="danger"
      byEnter={false}
      prepare={remove}
      waiting="Deleting…"
      onanswer={answered}
    >
      <p class="words">“<bdi>{visible(deleting.text)}</bdi>”</p>
      <p>Rook can't bring it back.</p>
      {#snippet problem()}
        {#if deleteFailed}
          <p role="alert"><span aria-hidden="true">{"! "}</span>Nothing was deleted: {visible(deleteFailed)}</p>
        {/if}
      {/snippet}
    </Question>
  </div>
{/if}

<style>
  .memory,
  .notes {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--d);
    overflow-wrap: anywhere;
  }
  .strong {
    font-weight: var(--strong-weight);
  }
  .note {
    color: var(--secondary);
    font-size: var(--sm);
  }
  .switch {
    display: flex;
    align-items: center;
    gap: var(--b);
    min-height: var(--hit);
  }
  textarea,
  select,
  input[type="search"] {
    width: 100%;
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  textarea {
    resize: vertical;
  }
  .finding {
    display: grid;
    gap: var(--a);
  }
  ul {
    display: grid;
    gap: var(--c);
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--a);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
  }
  .words {
    white-space: pre-wrap;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
