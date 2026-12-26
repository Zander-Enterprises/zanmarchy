<!-- Why nothing can be sent, or what went wrong, above the text box. -->
<script lang="ts">
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Relink from "../sidebar/Relink.svelte";
  import { type Sessions, titleOf } from "../sidebar/sessions.svelte";
  import type { Conversation } from "./conversation.svelte";
  import { visible } from "./text";

  interface Props {
    conversation: Conversation;
    sessions: Sessions;
    /** After a session was bound to another folder. */
    onrelink: (session: number) => void;
    /** Shows another session. */
    onopen: (session: number) => Promise<void>;
    /** Moves focus to the text box, when the control that has it goes away. */
    toTextBox: () => void;
  }

  let { conversation, sessions, onrelink, onopen, toTextBox }: Props = $props();

  let isRelinking = $state(false);
  let folderNotice = $state<HTMLElement>();
  const folder = $derived(conversation.folder?.missing ? conversation.folder : null);
  const missingPath = $derived(folder?.path);

  // Another session's folder is another matter, and so is another one of this session.
  $effect.pre(() => {
    void [conversation.session, missingPath];
    isRelinking = false;
  });

  // The folder can come back while a control in its notice has the focus.
  $effect.pre(() => {
    if (!folder && folderNotice?.contains(document.activeElement)) toTextBox();
  });

  function checkAgain() {
    void conversation.open();
    void sessions.refresh();
    toTextBox();
  }

  function dismiss() {
    conversation.problem = null;
    toTextBox();
  }

  /** The chat that stood in the way, unless it is on the screen. */
  const other = $derived.by(() => {
    const session = conversation.problem?.other;
    return session === conversation.session ? undefined : sessions.find(session ?? null);
  });

  async function goTo(session: number) {
    await onopen(session);
    toTextBox();
  }

  function cancelRelink() {
    isRelinking = false;
    toTextBox();
  }

  function relinked(session: number) {
    // The owner may have gone to another session meanwhile.
    // The form goes away once the session is shown with its new folder.
    if (conversation.session === session) toTextBox();
    onrelink(session);
  }
</script>

{#if folder || conversation.problem}
  <div class="notices">
    {#if folder}
      <div class="folder" bind:this={folderNotice}>
        {#if isRelinking && conversation.session !== null}
          <Relink
            {sessions}
            session={conversation.session}
            from={folder.path}
            ondone={relinked}
            oncancel={cancelRelink}
          />
        {:else}
          <ErrorPanel
            title={folder.problem ? "This conversation's folder can't be used" : "This conversation's folder is missing"}
            reason={visible(folder.problem ? `${folder.path}: ${folder.problem}` : folder.path)}
          >
            <p>
              {#if folder.kind === "project"}
                You can read everything here. To send again, put the folder back and check again, or relink the conversation
                if the project has moved.
              {:else if folder.problem}
                You can read everything here. To go on, start a new session.
              {:else}
                You can read everything here. To send again, put the folder back and check again.
              {/if}
            </p>
            <div class="row">
              <Button onclick={checkAgain}>Check again</Button>
              {#if folder.kind === "project"}
                <Button onclick={() => (isRelinking = true)}>Relink…</Button>
              {/if}
            </div>
          </ErrorPanel>
        {/if}
      </div>
    {/if}
    {#if conversation.problem}
      <ErrorPanel title={conversation.problemTitle ?? ""} reason={visible(conversation.problem.why)}>
        {#if other}
          <p>That chat is “{titleOf(other)}”.</p>
        {/if}
        <div class="row">
          {#if other}
            <Button onclick={() => void goTo(other.session)}>Go to that chat</Button>
          {/if}
          <Button onclick={dismiss}>Close</Button>
        </div>
      </ErrorPanel>
    {/if}
  </div>
{/if}

<style>
  .notices,
  .folder {
    display: grid;
    gap: var(--b);
  }
  .notices {
    padding: var(--b);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
