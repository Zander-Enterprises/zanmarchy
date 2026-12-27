<!-- Which reads ask first in the open chat, and the switch for it (#59). -->
<script lang="ts">
  import Button from "../components/Button.svelte";
  import type { Conversation } from "./conversation.svelte";

  interface Props {
    conversation: Conversation;
    /** Moves focus to the text box, when the control that has it goes away. */
    toTextBox: () => void;
  }

  let { conversation, toTextBox }: Props = $props();

  const id = $props.id();

  const isReading = $derived(conversation.mode === "read_in_folder");
  const says = $derived.by(() => {
    if (isReading) return "Reads in this folder without asking.";
    if (conversation.folder?.kind === "home") return "Home chats always ask before a read.";
    return "Asks before each read.";
  });

  function change() {
    void conversation.setMode(isReading ? "ask_always" : "read_in_folder");
    // The button is turned off while the chat is loaded again.
    toTextBox();
  }
</script>

{#if conversation.session !== null}
  <div>
    <!-- A status, so that a screen reader is told when it changes. Not shown: the
      composer holds no sentences, and the button's tooltip says it. -->
    <p id="{id}-says" class="sr-only" role="status">{says}</p>
    {#if isReading || conversation.canReadUnasked}
      <span title={says}>
        <Button round describedBy="{id}-says" disabled={!conversation.isReady} onclick={change}>
          {isReading ? "Always ask" : "Read without asking"}
        </Button>
      </span>
    {/if}
  </div>
{/if}

<style>
  div {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
    min-width: 0;
  }
</style>
