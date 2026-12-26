<!--
  The text box and the places around it. What sending does belongs to the chat
  (../chat), which fills `notice` and `actions`; the model picker (#60) goes in
  `tools`.
-->
<script lang="ts">
  import type { Snippet } from "svelte";
  import type { ChatPlace } from "./location";

  interface Props {
    draft?: string;
    /** Where the chat is, so that the box is sized again when it comes back into sight. */
    place?: ChatPlace;
    /** What to know before typing; read out with the text box. */
    hint?: string;
    /** Grows the text box to show all of its text, up to a limit. */
    showsAll?: boolean;
    /** Enter was pressed to send. Without it, Enter makes a new line. */
    onsend?: () => void;
    /** Shown above the text box. */
    notice?: Snippet;
    tools?: Snippet;
    /** The buttons at the end of the row. */
    actions?: Snippet<[ChatPlace]>;
  }

  let { draft = $bindable(""), place = "page", hint, showsAll = false, onsend, notice, tools, actions }: Props = $props();

  const hintId = $props.id();
  let box: HTMLTextAreaElement;

  export function focus() {
    box.focus();
  }

  // Runs after the text is in the box. While it shows all, the box only grows:
  // even a moment of less height moves the chat above and ends its following.
  $effect(() => {
    void [draft, place];
    box.style.height = showsAll ? `${box.scrollHeight}px` : "";
  });

  function pressed(event: KeyboardEvent) {
    if (!onsend || event.key !== "Enter" || event.shiftKey) return;
    // This Enter picks an input method's word. WebKit sends it after the
    // composition has ended, and then only the key code 229 tells.
    if (event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    // Held down, only the first press counts.
    if (!event.repeat) onsend();
  }
</script>

<section aria-label="Composer">
  {@render notice?.()}
  <label>
    <span>Message</span>
    <textarea
      bind:this={box}
      bind:value={draft}
      onkeydown={pressed}
      placeholder="Ask Rook"
      aria-describedby={hint ? hintId : undefined}
    ></textarea>
  </label>
  {#if hint}
    <p id={hintId}>{hint}</p>
  {/if}
  {#if tools || actions}
    <div class="row">
      {#if tools}
        <div class="tools">{@render tools()}</div>
      {/if}
      {#if actions}
        <div class="actions">{@render actions(place)}</div>
      {/if}
    </div>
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
    min-height: var(--field-height);
    max-height: var(--field-limit);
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
  .row,
  .actions {
    display: flex;
    align-items: center;
    gap: var(--b);
  }
  .row {
    justify-content: space-between;
  }
  .tools {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
    min-width: 0;
  }
  .actions {
    margin-inline-start: auto;
    /* The tools wrap instead: a squeezed button breaks its word. */
    flex-shrink: 0;
  }
</style>
