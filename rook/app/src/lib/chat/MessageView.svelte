<!--
  One message. Everything a model may have written is shown as text, an answer's drawn from its
  Markdown, each block with `dir`, so that direction marks in it can't reorder the words around it.
-->
<script lang="ts">
  import type { Snippet } from "svelte";
  import { countOf } from "../approvals/change";
  import Apart from "./Apart.svelte";
  import CopyButton from "./CopyButton.svelte";
  import Markdown from "./Markdown.svelte";
  import Names from "./Names.svelte";
  import type { ChangedFile, Message, ReadFile, Refused } from "./protocol";
  import Remembered from "./Remembered.svelte";
  import { visible, visibleLine } from "./text";
  import UndoChange from "./UndoChange.svelte";
  import UsedNotes from "./UsedNotes.svelte";
  import Waiting from "./Waiting.svelte";
  import { doingOf, modelOf, stateOf, WHY_SLOW } from "./words";

  interface Props {
    message: Message;
    /** Whether this answer waits for the owner, at its card. */
    isWaiting: boolean;
    refused: Refused[];
    /** What the chat's mode let this answer read, without a card. */
    unasked: ReadFile[];
    /** The files this answer wrote or tried to, after a yes. */
    changed: ChangedFile[];
    /** The chat, to undo one of those changes. */
    session: number | null;
    /** An answer runs in the chat. */
    isBusy: boolean;
    /** Tells a screen reader how a copy went. */
    say: (words: string) => void;
  }

  let { message, isWaiting, refused, unasked, changed, session, isBusy, say }: Props = $props();

  const OUTCOMES: Record<ChangedFile["state"], string> = {
    written: "Written.",
    not_written: "Not written.",
    unknown: "Rook can't tell whether it was written.",
    undone: "Written, then undone.",
    undo_unknown: "Written. Rook can't tell whether it was undone.",
  };

  /** What to add to a path, unless a file there was simply read. */
  function noteOf({ action, kind }: ReadFile): string {
    if (kind === "missing") return "Nothing was there.";
    if (action === "search") return `A search of this ${kind}.`;
    return kind === "folder" ? "A folder's list of files." : "";
  }

  const nameId = $props.id();
  const isAnswer = $derived(message.role === "assistant");
  const hasUsedTool = $derived(unasked.length + changed.length + refused.length > 0);
  // A warning that the model is slow says that it is loaded.
  const isThinking = $derived(message.thinking_since_ms !== undefined);
  const mayBeLoading = $derived(message.text === "" && !hasUsedTool && !message.problem && !isThinking);
</script>

<article class={{ question: !isAnswer, copyable: isAnswer }} aria-labelledby={nameId}>
  <div class="head">
    <p class="name" id={nameId}>
      {#if isAnswer}<b>Rook</b> · <span dir="auto">{modelOf(message)}</span>{:else}<b>You</b>{/if}
    </p>
    {#if isAnswer && message.text !== ""}
      <CopyButton text={message.text} label="Copy the answer" {say} />
    {/if}
  </div>

  {#if !isAnswer}
    <p class="text" dir="auto">{message.text}</p>
    {#if message.remembered}
      <Remembered remembered={message.remembered} asked={message.created_ms} />
    {/if}
  {/if}
  {#if isAnswer}
    <Markdown text={message.text} isRunning={message.state === "running"} {say} />
  {/if}

  <!-- A long list scrolls by itself, so it is focusable for the keyboard. -->
  {#snippet longList(kind: string, title: string, rows: Snippet)}
    <div class="box">
      <p id="{nameId}-{kind}">{title}</p>
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div class="long" role="group" aria-labelledby="{nameId}-{kind}" tabindex="0">
        <ul>{@render rows()}</ul>
      </div>
    </div>
  {/snippet}

  {#if unasked.length > 0}
    {#snippet reads()}
      {#each unasked as file, index (index)}
        <li>
          <code dir="ltr"><Apart text={visibleLine(file.path)} between={/(\/)/} /></code>
          <span class="note">{noteOf(file)}</span>
        </li>
      {/each}
    {/snippet}
    {@render longList("unasked", `Reads allowed without asking (${unasked.length}):`, reads)}
  {/if}

  {#if changed.length > 0}
    {#snippet writes()}
      {#each changed as file (file.id)}
        <li>
          <!-- Marked as on the card, so that a name that passes for another shows it here too. -->
          <code dir="ltr" id="{nameId}-file-{file.id}"><Names text={file.path} between={/(\/)/} /></code>
          <span class="note">{countOf(file)} {OUTCOMES[file.state]}</span>
          {#if file.note}<p class="note text" dir="auto">{visible(file.note)}</p>{/if}
          {#if session !== null}
            <UndoChange {session} {file} {isBusy} describedBy="{nameId}-file-{file.id}" />
          {/if}
        </li>
      {/each}
    {/snippet}
    {@render longList("changed", `Files changed (${changed.length}):`, writes)}
  {/if}

  {#if refused.length > 0}
    <div class="box">
      <p>Refused, so not run:</p>
      <ul>
        {#each refused as call, index (index)}
          <li><code dir="auto">{visible(call.tool)}</code> <span class="text" dir="auto">{call.why}</span></li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if isWaiting}
    <p class="note">Waiting for your permission.</p>
  {:else if isAnswer && message.state === "running"}
    <Waiting since={message.thinking_since_ms ?? message.created_ms} doing={doingOf(message, hasUsedTool)} />
    {#if mayBeLoading}<p class="note">{WHY_SLOW}</p>{/if}
  {:else if isAnswer && stateOf(message) !== ""}
    <p class="note">{stateOf(message)}</p>
  {/if}
  {#if message.problem}
    <p class="note text" dir="auto">{message.problem}</p>
  {/if}
  {#if message.notes}
    <UsedNotes notes={message.notes} asked={message.created_ms} />
  {/if}
</article>

<style>
  article {
    display: grid;
    gap: var(--b);
    min-width: 0;
  }
  /* The owner's own: to the right, in a bubble. Its name says it in words. */
  .question {
    justify-self: end;
    width: fit-content;
    max-width: 85%;
    padding: var(--c) var(--d);
    border-radius: var(--lg);
    background: var(--soft);
  }
  .text {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
    min-width: 0;
  }
  .name,
  .note {
    color: var(--secondary);
    font-size: var(--xs);
    overflow-wrap: anywhere;
  }
  b {
    color: var(--primary);
    font-weight: var(--strong-weight);
  }
  .box {
    min-width: 0;
    padding: var(--c);
    border: var(--line);
    border-radius: var(--r);
    display: grid;
    gap: var(--b);
    background: var(--surface);
    font-size: var(--sm);
    overflow-wrap: anywhere;
  }
  ul {
    padding-inline-start: var(--e);
  }
  .long {
    max-height: var(--ask-limit);
    overflow: auto;
  }
</style>
