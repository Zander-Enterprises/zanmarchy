<!--
  One message. Everything a model may have written is shown as text, each piece
  with `dir`, so that direction marks in it can't reorder the words around it.
-->
<script lang="ts">
  import type { Card, Message, Refused } from "./protocol";
  import { partsOf, visible } from "./text";
  import { modelOf, stateOf } from "./words";

  interface Props {
    message: Message;
    /** The tool call this answer waits for. */
    card: Card | null;
    refused: Refused[];
  }

  let { message, card, refused }: Props = $props();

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

  {#if refused.length > 0}
    <div class="box">
      <p>Refused by Rook's rules, so not run:</p>
      <ul>
        {#each refused as call, index (index)}
          <li><code dir="auto">{visible(call.tool)}</code> <span class="text" dir="auto">{call.why}</span></li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if card}
    <div class="box" role="group" aria-label="Waiting for permission">
      <p><b>The answer waits for permission to use a tool.</b> Rook can't give it yet. Stop ends the answer, and the tool isn't run.</p>
      <p>Tool: <code dir="auto">{visible(card.tool)}</code></p>
      {#if card.files.length > 0}
        <p>Files and folders:</p>
        <ul>
          {#each card.files as file, index (index)}
            <li><code dir="auto">{visible(file)}</code></li>
          {/each}
        </ul>
      {/if}
      <p>What it was asked to do:</p>
      <code class="input" dir="ltr">{visible(JSON.stringify(card.input, null, 2) ?? "")}</code>
    </div>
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
  }
  .code > code,
  .input {
    display: block;
  }
  ul {
    padding-inline-start: var(--e);
  }
</style>
