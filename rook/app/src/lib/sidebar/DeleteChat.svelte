<!--
  Asks before a chat is deleted. The backend refuses too while the chat answers,
  also an answer that the list doesn't show yet.
-->
<script lang="ts">
  import { reasonOf, type SessionView } from "../chat/protocol";
  import { visible } from "../chat/text";
  import { unsavedOf } from "../editor/files.svelte";
  import { dropRepeat } from "../git/focus";
  import Question from "../git/Question.svelte";
  import { folderLabel } from "../shell/location";
  import { type Sessions, titleOf } from "./sessions.svelte";

  interface Props {
    sessions: Sessions;
    /** The chat, as the list has it now. */
    entry: SessionView;
    hasDraft: boolean;
    /** Whether the chat was deleted, and what of it stays all the same. */
    onanswer: (isDeleted: boolean, stays: string | null) => void;
  }

  let { sessions, entry, hasDraft, onanswer }: Props = $props();

  /** Why the chat was not deleted. */
  let failed = $state("");
  let stays: string | null = null;
  const isAnswering = $derived(entry.doing !== "nothing");
  /** Its number alone, so that a list read again asks for no files. */
  const session = $derived(entry.session);
  /** The files Rook may have left in the folder. Null until Rook has said. */
  let kept = $state<string[] | null>(null);
  /** Why Rook couldn't say. */
  let unsaid = $state("");

  // An answer can leave a file, so they are asked for each time the chat stops
  // answering, and there is no yes until the list is in.
  $effect(() => {
    kept = null;
    unsaid = "";
    if (isAnswering) return;
    let isOld = false;
    sessions.keptFiles(session).then(
      (files) => {
        if (!isOld) kept = files;
      },
      (error) => {
        if (isOld) return;
        unsaid = reasonOf(error);
        kept = [];
      },
    );
    return () => {
      isOld = true;
    };
  });

  async function remove(): Promise<boolean> {
    failed = "";
    try {
      stays = await sessions.delete(entry.session);
      return true;
    } catch (error) {
      failed = reasonOf(error);
      return false;
    }
  }
</script>

<!-- The rest of a double click, and Enter held down, answer nothing. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div onclickcapture={dropRepeat} onkeydowncapture={dropRepeat}>
  <Question
    title="Delete this chat?"
    yes={isAnswering || !kept ? null : "Delete chat"}
    form="danger"
    byEnter={false}
    prepare={remove}
    waiting="Deleting…"
    onanswer={(isDeleted) => onanswer(isDeleted, stays)}
  >
    <!-- The title is what the owner typed or pasted: in marks, so that it can't
         read as Rook's words. The folder tells chats with one title apart. -->
    <p>“<bdi>{titleOf(entry)}</bdi>” in <bdi>{folderLabel(entry.folder)}</bdi></p>
    {#if entry.doing === "asking"}
      <p>Stop the answer first: this chat is waiting for your answer. Open it to answer or to press Stop.</p>
    {:else if isAnswering}
      <p>Stop the answer first: this chat is still answering. Open it to press Stop.</p>
    {:else}
      <p>
        Its messages are deleted, and Rook can't bring them back. So are the old versions Rook kept of files changed
        in it. The files in its folder stay as they are.
      </p>
      {#if entry.folder.worktree}<p>Its worktree stays, and you can remove it on the Git page.</p>{/if}
      {#if kept?.length}
        <p>
          Rook may have left these files there. They can hold your own text, so look before you remove them. After this
          Rook can't name them again:
        </p>
        <ul>
          {#each kept as file}<li><bdi>{visible(file)}</bdi></li>{/each}
        </ul>
      {/if}
      {#if unsaid}<p role="alert">Rook couldn't look for files it may have left there: {visible(unsaid)}</p>{/if}
      {#if hasDraft}<p>The unsent text in its box is lost too.</p>{/if}
      {#if unsavedOf(session)}<p>Changes to its files that you have not saved are lost too.</p>{/if}
    {/if}
    {#snippet problem()}
      {#if failed}
        <p role="alert"><span aria-hidden="true">{"! "}</span>Nothing was deleted: {visible(failed)}</p>
      {/if}
    {/snippet}
  </Question>
</div>
