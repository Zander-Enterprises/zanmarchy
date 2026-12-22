<!-- Why nothing can be sent, or what went wrong, above the text box. -->
<script lang="ts">
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import type { Conversation } from "./conversation.svelte";

  interface Props {
    conversation: Conversation;
    /** Moves focus to the text box, when the control that has it goes away. */
    toTextBox: () => void;
  }

  let { conversation, toTextBox }: Props = $props();

  function checkAgain() {
    void conversation.open();
    toTextBox();
  }

  function dismiss() {
    conversation.problem = null;
    toTextBox();
  }
</script>

{#if conversation.folder?.missing || conversation.problem}
  <div>
    {#if conversation.folder?.missing}
      <ErrorPanel title="This conversation's folder is missing" reason={conversation.folder.path}>
        <p>You can read everything here. To send again, put the folder back and check again.</p>
        <Button onclick={checkAgain}>Check again</Button>
      </ErrorPanel>
    {/if}
    {#if conversation.problem}
      <ErrorPanel title={conversation.problem.what} reason={conversation.problem.why}>
        <Button onclick={dismiss}>Close</Button>
      </ErrorPanel>
    {/if}
  </div>
{/if}

<style>
  div {
    display: grid;
    gap: var(--b);
    padding: var(--b);
  }
</style>
