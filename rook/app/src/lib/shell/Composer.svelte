<!--
  Takes text only. Sending, stopping and streaming belong to the chat backend
  (#50) and the chat view (#58); the model picker (#60) goes in `tools`.
-->
<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    draft?: string;
    /** What to know before typing; read out with the text box. */
    hint?: string;
    tools?: Snippet;
  }

  let { draft = $bindable(""), hint, tools }: Props = $props();

  const hintId = $props.id();
</script>

<section aria-label="Composer">
  <label>
    <span>Message</span>
    <textarea
      bind:value={draft}
      placeholder="Ask Rook"
      aria-describedby={hint ? hintId : undefined}
    ></textarea>
  </label>
  {#if hint}
    <p id={hintId}>{hint}</p>
  {/if}
  {#if tools}
    <div>{@render tools()}</div>
  {/if}
</section>

<style>
  section {
    padding: var(--b);
    border: var(--outline);
    border-radius: var(--lg);
    background: var(--surface);
  }
  label {
    display: block;
    position: relative;
  }
  /* Read out, not shown: the design names the box by its placeholder. */
  span {
    position: absolute;
    width: var(--hidden);
    height: var(--hidden);
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  textarea {
    display: block;
    width: 100%;
    height: var(--field-height);
    padding: var(--b);
    border-radius: var(--r);
    resize: none;
  }
  textarea::placeholder {
    color: var(--secondary);
    opacity: 1;
  }
  /* The space above keeps the text box's focus ring off the words. */
  p {
    padding: var(--a) var(--b);
    color: var(--secondary);
    font-size: var(--xs);
  }
  div {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--b);
  }
</style>
