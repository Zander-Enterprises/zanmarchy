<!--
  Send and Stop, in the composer in every location. Stop stands beside Send and
  never takes its place, so a double click on Send can't stop the answer.
-->
<script lang="ts">
  import Button from "../components/Button.svelte";
  import type { Conversation } from "./conversation.svelte";

  interface Props {
    conversation: Conversation;
    draft: string;
    send: () => void;
    /** Moves focus to the text box, when the control that has it goes away. */
    toTextBox: () => void;
  }

  let { conversation, draft, send, toTextBox }: Props = $props();

  let stop = $state<HTMLElement>();
  const canSend = $derived(conversation.isReady && draft.trim() !== "");

  // The answer can end while Stop has the focus. Before Stop is taken away.
  $effect.pre(() => {
    if (!conversation.running && stop?.contains(document.activeElement)) toTextBox();
  });

  function pressSend() {
    send();
    toTextBox();
  }

  function pressStop() {
    void conversation.stop();
    toTextBox();
  }
</script>

<!-- Said by a screen reader: that an answer begins, waits or ends, not its text. -->
<p role="status">{conversation.news}</p>
{#if conversation.running}
  <span bind:this={stop}><Button onclick={pressStop}>Stop</Button></span>
{/if}
<Button form="primary" disabled={!canSend} onclick={pressSend}>Send</Button>

<style>
  p {
    position: absolute;
    width: var(--hidden);
    height: var(--hidden);
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
