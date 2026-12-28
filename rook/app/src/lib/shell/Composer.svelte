<!--
  The text box and the places around it, as one soft box with no line around it
  until the text box has the focus. What stands in them belongs to the chat
  (../chat): `notice`, `tools` at the start of the row and `actions` at its end.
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
    /** What holds for everything typed here, above the hint; read out too. */
    standing?: string;
    /** Enter was pressed to send. Without it, Enter makes a new line. */
    onsend?: () => void;
    /** Escape was pressed in the text box. Without it, Escape is left alone. */
    onescape?: () => void;
    /** Shown above the text box. */
    notice?: Snippet;
    tools?: Snippet;
    /** The buttons at the end of the row. */
    actions?: Snippet<[ChatPlace]>;
  }

  let { draft = $bindable(""), place = "page", hint, standing, onsend, onescape, notice, tools, actions }: Props =
    $props();

  const hintId = $props.id();
  const standingId = `${hintId}-standing`;
  const described = $derived([standing && standingId, hint && hintId].filter(Boolean).join(" ") || undefined);
  let box: HTMLTextAreaElement;

  export function focus() {
    box.focus();
  }

  // Runs after the text is in the box, which grows to show all of it, up to a
  // limit. Until it is emptied the box only grows: even a moment of less height
  // moves the chat above and ends its following.
  $effect(() => {
    void [draft, place];
    if (draft === "") box.style.height = "";
    else if (box.scrollHeight > box.clientHeight) box.style.height = `${box.scrollHeight}px`;
  });

  function pressed(event: KeyboardEvent) {
    // This key belongs to an input method's word. WebKit sends it after the
    // composition has ended, and then only the key code 229 tells.
    if (event.isComposing || event.keyCode === 229) return;
    if (onescape && event.key === "Escape") {
      event.preventDefault();
      return onescape();
    }
    if (!onsend || event.key !== "Enter" || event.shiftKey) return;
    event.preventDefault();
    // Held down, only the first press counts.
    if (!event.repeat) onsend();
  }
</script>

<section aria-label="Composer">
  <div class="box">
    {@render notice?.()}
    <label>
      <span>Message</span>
      <textarea
        bind:this={box}
        bind:value={draft}
        onkeydown={pressed}
        placeholder="Ask Rook"
        aria-describedby={described}
      ></textarea>
    </label>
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
  </div>
  <!-- Under the box, not in it: the box holds only what is typed and pressed. -->
  {#if standing}
    <p id={standingId} class="standing">{standing}</p>
  {/if}
  {#if hint}
    <p id={hintId}>{hint}</p>
  {/if}
</section>

<style>
  .box {
    padding: var(--b);
    /* Always there, so that nothing moves when it shows. */
    border: var(--outline);
    border-color: transparent;
    border-radius: var(--box);
    background: var(--soft);
    transition: border-color var(--ease);
  }
  /* The focus ring of the text box, drawn around the whole box. */
  .box:has(textarea:focus-visible) {
    border-color: var(--control);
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
    /* The box around it is the field: it has the fill and the line of the focus. */
    border: none;
    background: transparent;
    resize: none;
  }
  textarea::placeholder {
    color: var(--secondary);
    opacity: 1;
  }
  p {
    padding: var(--a) var(--b);
    color: var(--secondary);
    font-size: var(--xs);
  }
  /* Stronger than the hint: it says where the text goes. */
  .standing {
    color: var(--primary);
    font-weight: var(--strong-weight);
  }
  .row,
  .actions {
    display: flex;
    align-items: center;
    gap: var(--b);
  }
  .row {
    flex-wrap: wrap;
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
    flex-wrap: wrap;
    justify-content: flex-end;
    margin-inline-start: auto;
    min-width: 0;
  }
</style>
