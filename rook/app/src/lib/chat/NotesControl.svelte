<!-- Whether the open chat gets and saves notes, and the switch for it (#211). -->
<script lang="ts">
  import { onMount } from "svelte";
  import Button from "../components/Button.svelte";
  import { NOTES_CHANGED } from "../memory/protocol";
  import type { Conversation } from "./conversation.svelte";

  interface Props {
    conversation: Conversation;
    /** Moves focus to the text box, when the control that has it goes away. */
    toTextBox: () => void;
  }

  let { conversation, toTextBox }: Props = $props();

  const id = $props.id();

  const says = $derived(
    conversation.memoryOff
      ? "This chat doesn't use your notes, and saves none."
      : "This chat uses your notes.",
  );

  onMount(() => {
    const look = () => void conversation.lookAtMemory();
    window.addEventListener(NOTES_CHANGED, look);
    return () => window.removeEventListener(NOTES_CHANGED, look);
  });

  function change() {
    void conversation.setMemory(conversation.memoryOff);
    // The button is turned off while the chat is loaded again.
    toTextBox();
  }
</script>

{#if conversation.session !== null && conversation.memoryOn}
  <div>
    <!-- As in ModeControl: a status for screen readers, and the button's tooltip. -->
    <p id="{id}-says" class="sr-only" role="status">{says}</p>
    <span title={says}>
      <Button round describedBy="{id}-says" disabled={!conversation.isReady} onclick={change}>
        {conversation.memoryOff ? "Use notes" : "Don't use notes"}
      </Button>
    </span>
  </div>
{/if}

<style>
  div {
    min-width: 0;
  }
</style>
