<!-- "Undo" at one finished change (#59). The backend says whether it can be done
     and what a yes would do; the yes is a click in a question that starts on Cancel. -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { tick } from "svelte";
  import Button from "../components/Button.svelte";
  import { dropRepeat } from "../git/focus";
  import Question from "../git/Question.svelte";
  import { type ChangedFile, reasonOf } from "./protocol";
  import { visible } from "./text";

  interface Props {
    session: number;
    file: ChangedFile;
    /** An answer runs in the chat, so nothing can be undone now. */
    isBusy: boolean;
    /** The ID of the file's path, read with the button. */
    describedBy: string;
  }

  let { session, file, isBusy, describedBy }: Props = $props();

  /** The backend's question, while it is open. */
  let asked = $state<{ file: string; to_trash: boolean; token: string } | null>(null);
  let isAsking = $state(false);
  /** How the last try went, or why there was none. */
  let said = $state("");
  let message = $state<HTMLElement>();

  const name = $derived(asked?.file.split("/").pop() ?? "");
  const isOffered = $derived(file.state === "written" && !file.no_undo);

  async function ask() {
    if (isAsking) return;
    isAsking = true;
    said = "";
    try {
      asked = await invoke("chat_undo_ask", { session, change: file.id });
    } catch (error) {
      // The button stays: undoing a later change can make this one possible.
      said = reasonOf(error);
    }
    isAsking = false;
  }

  async function undo(): Promise<boolean> {
    try {
      await invoke("chat_undo", { session, change: file.id, token: asked?.token });
      said = "Undone.";
    } catch (error) {
      said = reasonOf(error);
    }
    return true;
  }

  /** After a yes the button may be gone, so the focus goes to what is said. */
  async function answered(isConfirmed: boolean) {
    asked = null;
    if (!isConfirmed) return;
    await tick();
    message?.focus();
  }
</script>

<!-- The rest of a double click, and Enter held down, answer nothing. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div onclickcapture={dropRepeat} onkeydowncapture={dropRepeat}>
  {#if file.state === "written" && file.no_undo}
    <p>{file.no_undo}</p>
  {:else if isOffered && isBusy}
    <p>You can undo this once the answer has ended.</p>
  {:else if isOffered}
    <Button unavailable={isAsking} {describedBy} onclick={ask}>Undo</Button>
  {/if}
  <p bind:this={message} role="status" tabindex="-1">{visible(said)}</p>

  {#if asked}
    <Question
      title="Undo this change?"
      yes="Undo"
      byEnter={false}
      prepare={undo}
      waiting="Undoing…"
      onanswer={answered}
    >
      {#if asked.to_trash}
        <p>Rook created <bdi>{visible(name)}</bdi>. A yes moves it to the Trash.</p>
      {:else}
        <p>A yes puts back what <bdi>{visible(name)}</bdi> held before Rook's change.</p>
      {/if}
      <p><bdi>{visible(asked.file)}</bdi></p>
    </Question>
  {/if}
</div>

<style>
  div {
    color: var(--secondary);
    font-size: var(--xs);
  }
  p:empty {
    position: absolute;
  }
</style>
