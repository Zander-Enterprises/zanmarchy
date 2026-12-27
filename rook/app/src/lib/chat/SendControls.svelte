<!--
  Send and Stop, in the composer, on the chat page: round buttons with a drawing, whose word is
  read out and not shown. Stop stands beside Send and never takes its place, so a double click on
  Send can't stop the answer.
-->
<script lang="ts">
  import Button from "../components/Button.svelte";
  import Icon from "../components/Icon.svelte";
  import type { ChatPlace } from "../shell/location";
  import { unheard } from "../shell/unheard.svelte";
  import type { Conversation } from "./conversation.svelte";

  interface Props {
    conversation: Conversation;
    /** Where the chat is. Out of sight, the shell says the news in its place. */
    place?: ChatPlace;
    draft: string;
    send: () => void;
    /** Moves focus to the text box, when the control that has it goes away. */
    toTextBox: () => void;
  }

  let { conversation, place = "page", draft, send, toTextBox }: Props = $props();

  const news = unheard(
    () => conversation.news,
    () => place !== "hidden",
  );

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
<p role="status">{news()}</p>
{#if conversation.running}
  <span bind:this={stop} title="Stop the answer (Ctrl+Shift+S)"><Button square round onclick={pressStop}><Icon name="stop" /><span class="sr-only">Stop</span></Button></span
  >
{/if}
<span title="Send (Enter)"
  ><Button form="primary" square round disabled={!canSend} onclick={pressSend}
    ><Icon name="send" /><span class="sr-only">Send</span></Button
  ></span
>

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
