<!--
  One message. Everything a model may have written is shown as text, each piece
  with `dir`, so that direction marks in it can't reorder the words around it.
-->
<script lang="ts">
  import type { Snippet } from "svelte";
  import { countOf } from "../approvals/change";
  import Apart from "./Apart.svelte";
  import Names from "./Names.svelte";
  import type { ChangedFile, Message, ReadFile, Refused } from "./protocol";
  import { partsOf, visible, visibleLine } from "./text";
  import { modelOf, stateOf } from "./words";

  interface Props {
    message: Message;
    /** Whether this answer waits for the owner, at its card. */
    isWaiting: boolean;
    refused: Refused[];
    /** What the chat's mode let this answer read, without a card. */
    unasked: ReadFile[];
    /** The files this answer wrote or tried to, after a yes. */
    changed: ChangedFile[];
  }

  let { message, isWaiting, refused, unasked, changed }: Props = $props();

  const OUTCOMES: Record<ChangedFile["state"], string> = {
    written: "Written.",
    not_written: "Not written.",
    unknown: "Rook can't tell whether it was written.",
  };

  /** What to add to a path, unless a file there was simply read. */
  function noteOf({ action, kind }: ReadFile): string {
    if (kind === "missing") return "Nothing was there.";
    if (action === "search") return `A search of this ${kind}.`;
    return kind === "folder" ? "A folder's list of files." : "";
  }

  const nameId = $props.id();
  const isAnswer = $derived(message.role === "assistant");
  const parts = $derived(isAnswer ? partsOf(message.text) : []);
</script>

<article class={{ question: !isAnswer }} aria-labelledby={nameId}>
  <p class="name" id={nameId}>
    {#if isAnswer}<b>Rook</b> · <span dir="auto">{modelOf(message)}</span>{:else}<b>You</b>{/if}
  </p>

  {#if !isAnswer}
    <p class="text" dir="auto">{message.text}</p>
  {/if}
  {#each parts as part, index (index)}
    {#if part.kind === "code"}
      <div class="code">
        <!-- Always Rook's own word first, so a label can't pass for one of its boxes. -->
        <p class="note">Code{#if part.label}{" · "}<span dir="auto">{visible(part.label)}</span>{/if}</p>
        <code dir="ltr">{visible(part.text)}</code>
      </div>
    {:else}
      <p class="text" dir="auto">{part.text}</p>
    {/if}
  {/each}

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
          <code dir="ltr"><Names text={file.path} between={/(\/)/} /></code>
          <span class="note">{countOf(file)} {OUTCOMES[file.state]}</span>
          {#if file.note}<p class="note text" dir="auto">{visible(file.note)}</p>{/if}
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
  {:else if isAnswer && stateOf(message) !== ""}
    <p class="note">{stateOf(message)}</p>
  {/if}
  {#if message.problem}
    <p class="note text" dir="auto">{message.problem}</p>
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
  .code,
  .box {
    min-width: 0;
    padding: var(--c);
    border: var(--line);
    border-radius: var(--r);
  }
  .box {
    display: grid;
    gap: var(--b);
    background: var(--surface);
    font-size: var(--sm);
    overflow-wrap: anywhere;
  }
  .code > code {
    display: block;
  }
  ul {
    padding-inline-start: var(--e);
  }
  .long {
    max-height: var(--ask-limit);
    overflow: auto;
  }
</style>
