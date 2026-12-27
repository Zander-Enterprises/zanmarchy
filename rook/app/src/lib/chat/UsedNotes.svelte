<!--
  The quiet line under an answer that got notes, which opens to show them. Their words are read
  when it opens, and again when the Memory page has changed one, so that a deleted note's are
  gone here too.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { type MemoryView, type Note, NOTES_CHANGED } from "../memory/protocol";
  import { type NotesUsed, reasonOf } from "./protocol";
  import { visible } from "./text";

  interface Props {
    notes: NotesUsed;
    /** When the question was asked, to say which notes have changed since. */
    asked: number;
  }

  let { notes, asked }: Props = $props();

  /** Null while it is closed or being read. */
  let kept = $state.raw<Note[] | null>(null);
  let failed = $state("");
  /** Goes up with each opening and closing, so a late reply is dropped. */
  let turn = 0;

  const count = (many: number) => (many === 1 ? "1 note" : `${many} notes`);
  const leftOut = $derived(`${count(notes.left_out)} didn't fit and ${notes.left_out === 1 ? "was" : "were"} left out`);
  const line = $derived.by(() => {
    if (notes.used.length === 0) return leftOut;
    return `Used ${count(notes.used.length)}${notes.left_out > 0 ? ` · ${leftOut}` : ""}`;
  });

  let box = $state<HTMLDetailsElement>();

  async function look() {
    const mine = ++turn;
    kept = null;
    failed = "";
    if (!box?.open) return;
    try {
      const memory = await invoke<MemoryView>("memory_list");
      if (mine === turn) kept = memory.notes;
    } catch (error) {
      if (mine === turn) failed = reasonOf(error);
    }
  }

  /** What is shown: each note the answer got, with what is kept of it now. */
  const rows = $derived(notes.used.map((number) => ({ number, note: kept?.find((note) => note.id === number) })));

  onMount(() => {
    window.addEventListener(NOTES_CHANGED, look);
    return () => window.removeEventListener(NOTES_CHANGED, look);
  });
</script>

{#if notes.used.length === 0}
  <p>{line}.</p>
{:else}
  <details bind:this={box} ontoggle={look}>
    <summary>{line}</summary>
    {#if failed}
      <p role="alert"><span aria-hidden="true">{"! "}</span>The notes can't be read: {visible(failed)}</p>
    {:else if kept === null}
      <p>Reading the notes…</p>
    {:else}
      <ul>
        {#each rows as { number, note } (number)}
          <li>
            {#if note}
              <bdi class="words">{visible(note.text)}</bdi>
              {#if note.updated_ms > asked}<span>(changed since you asked)</span>{/if}
            {:else}
              <i>a note that is deleted</i>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </details>
{/if}

<style>
  p,
  details {
    min-width: 0;
    color: var(--secondary);
    font-size: var(--xs);
    overflow-wrap: anywhere;
  }
  summary {
    min-height: var(--hit);
    align-content: center;
    cursor: pointer;
  }
  ul {
    padding-inline-start: var(--e);
  }
  .words {
    white-space: pre-wrap;
  }
</style>
