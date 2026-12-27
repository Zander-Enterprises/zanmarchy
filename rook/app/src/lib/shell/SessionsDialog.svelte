<!--
  The chats, over the page: a new one, the search and the list. What it holds is
  there also while it is closed, so that the keys can walk the list. It is no
  <dialog>: the shell makes the rest inert instead, and the list's own questions
  are real dialogs on top of it.
-->
<script lang="ts">
  import { tick, type Snippet } from "svelte";
  import Button from "../components/Button.svelte";

  let { children, isOpen = $bindable(false) }: { children: Snippet; isOpen?: boolean } = $props();

  const id = $props.id();
  let panel = $state<HTMLElement>();
  /** Opened by "Editor", to choose the chat whose files to show. */
  let isForEditor = $state(false);
  let returnTo: HTMLElement | null = null;

  export async function open(forEditor = false) {
    isForEditor = forEditor;
    if (isOpen) return;
    returnTo = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    isOpen = true;
    await tick();
    panel?.querySelector<HTMLElement>("input[type=search]")?.focus();
  }

  /** Closes, and says what it was open for; null if it was not open. */
  export function close(): { forEditor: boolean } | null {
    if (!isOpen) return null;
    const now = document.activeElement;
    const hadFocus = now === null || now === document.body || !!panel?.contains(now);
    isOpen = false;
    // Back to what had the focus, once it is no longer inert.
    if (hadFocus) void tick().then(() => returnTo?.focus());
    return { forEditor: isForEditor };
  }

  function keys(event: KeyboardEvent) {
    // A field or a question inside has its own Escape.
    if (event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
    if (event.target instanceof Element && event.target.closest("dialog")) return;
    event.preventDefault();
    close();
  }
</script>

<div class="veil" hidden={!isOpen}>
  <!-- The keys come from the controls inside. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="panel"
    bind:this={panel}
    role="dialog"
    aria-modal="true"
    aria-labelledby="{id}-title"
    tabindex="-1"
    onkeydown={keys}
  >
    <div class="head">
      <h2 id="{id}-title">Sessions</h2>
      <Button form="ghost" onclick={close}>Close sessions</Button>
    </div>
    {#if isForEditor}
      <p>The editor opens the files of a chat in a project folder. Choose such a chat, or start one.</p>
    {/if}
    <section aria-label="Sessions">{@render children()}</section>
  </div>
</div>

<style>
  .veil {
    position: fixed;
    inset: 0;
    z-index: var(--popover);
    display: grid;
    place-items: center;
    background: var(--veil);
  }
  .veil[hidden] {
    display: none;
  }
  .panel {
    width: var(--session-dialog);
    max-height: var(--session-height);
    overflow: auto;
    padding: var(--d);
    border: var(--outline);
    border-radius: var(--lg);
    background: var(--surface);
    box-shadow: var(--shadow);
    font-size: var(--sm);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: var(--c);
  }
  p {
    margin-bottom: var(--b);
    color: var(--secondary);
  }
</style>
