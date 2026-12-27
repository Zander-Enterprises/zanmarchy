<!--
  The line under an owner's message that asked Rook to remember something: the note it made, to
  delete here, or why there is none. The chat keeps the note's number only.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { tick } from "svelte";
  import Button from "../components/Button.svelte";
  import { dropRepeat } from "../git/focus";
  import Question from "../git/Question.svelte";
  import { type Note, NOTES_CHANGED } from "../memory/protocol";
  import { noteReader } from "./noteReader.svelte";
  import { type Remembered, reasonOf } from "./protocol";
  import { visible } from "./text";

  interface Props {
    remembered: Remembered;
    /** When the message was sent, to say if the note has changed since. */
    asked: number;
  }

  let { remembered, asked }: Props = $props();

  const reader = noteReader(() => "saved" in remembered);
  const note = $derived(
    "saved" in remembered ? reader.kept?.find((note) => note.id === remembered.saved) : undefined,
  );
  const textId = $props.id();
  /** The note the question is about, held while the notes are read again. */
  let deleting = $state.raw<Note | null>(null);
  let deleteFailed = $state("");
  let line = $state<HTMLElement>();

  async function remove(): Promise<boolean> {
    deleteFailed = "";
    try {
      await invoke("memory_delete", { id: deleting?.id });
    } catch (error) {
      deleteFailed = reasonOf(error);
    }
    window.dispatchEvent(new Event(NOTES_CHANGED));
    return deleteFailed === "";
  }

  async function answered(isDeleted: boolean) {
    deleting = null;
    deleteFailed = "";
    if (!isDeleted) return;
    // The button that asked goes with its note.
    await tick();
    line?.focus();
  }
</script>

<div class="remembered" tabindex="-1" bind:this={line}>
  {#if "refused" in remembered}
    <p><span aria-hidden="true">{"! "}</span>Not saved to memory: {visible(remembered.refused)}</p>
  {:else if reader.failed}
    <p role="alert">
      <span aria-hidden="true">{"! "}</span>Saved to memory, but the note can't be read: {visible(reader.failed)}
    </p>
  {:else if reader.kept === null}
    <p>Saved to memory. Reading the note…</p>
  {:else if !note}
    <p>The note saved from this message is deleted.</p>
  {:else}
    <p id={textId}>
      Saved to memory for {note.project === null ? "everywhere" : "this project"}:
      <bdi class="words">{visible(note.text)}</bdi>
      {#if note.updated_ms > asked}<span>(changed since)</span>{/if}
    </p>
    <Button form="danger" describedBy={textId} onclick={() => (deleting = note)}>Delete</Button>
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
      <p>“<bdi>{visible(deleting.text)}</bdi>”</p>
      <p>Rook can't bring it back. Your message stays in the chat.</p>
      {#snippet problem()}
        {#if deleteFailed}
          <p role="alert"><span aria-hidden="true">{"! "}</span>Nothing was deleted: {visible(deleteFailed)}</p>
        {/if}
      {/snippet}
    </Question>
  </div>
{/if}

<style>
  .remembered {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
    min-width: 0;
    color: var(--secondary);
    font-size: var(--xs);
    overflow-wrap: anywhere;
  }
  p {
    min-width: 0;
  }
  .words {
    white-space: pre-wrap;
  }
</style>
