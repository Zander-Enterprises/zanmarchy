<!--
  Takes back a folder the owner chose, after a question that names the chats bound
  to it. The backend refuses while one answers, or if the chats are other ones.
-->
<script lang="ts">
  import Button from "../components/Button.svelte";
  import { kindOf, type PickedProject, reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import { unsavedOf } from "../editor/files.svelte";
  import { dropRepeat } from "../git/focus";
  import Question from "../git/Question.svelte";
  import { type Sessions, titleOf } from "./sessions.svelte";

  interface Props {
    sessions: Sessions;
    /** The folder, as the backend listed it. */
    folder: PickedProject;
    onforgotten: () => void;
  }

  let { sessions, folder, onforgotten }: Props = $props();

  /** The folder the owner is asked about. */
  let asked = $state.raw<PickedProject | null>(null);
  /** Why it was not forgotten. */
  let failed = $state("");
  let question: ReturnType<typeof Question> | undefined = $state();

  const bound = $derived(sessions.list.filter((entry) => entry.folder.picked === asked?.project));
  const isAnswering = $derived(bound.some((entry) => entry.doing !== "nothing"));

  async function ask() {
    const about = folder;
    failed = "";
    await sessions.refresh();
    asked = about;
  }

  async function forget(): Promise<boolean> {
    failed = "";
    try {
      await sessions.forget(asked!.project, bound.map((entry) => entry.session));
      return true;
    } catch (error) {
      failed = reasonOf(error);
      await sessions.refresh();
      if (kindOf(error) === "changed") question?.toSafe();
      return false;
    }
  }

  function answered(isForgotten: boolean) {
    asked = null;
    if (isForgotten) onforgotten();
  }
</script>

<!-- The rest of a double click, and Enter held down, answer nothing. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div onclickcapture={dropRepeat} onkeydowncapture={dropRepeat}>
  <Button form="ghost" onclick={ask}>Forget this folder…</Button>
  {#if asked}
    <Question
      bind:this={question}
      title="Forget this folder?"
      yes={isAnswering ? null : "Forget folder"}
      form="danger"
      byEnter={false}
      prepare={forget}
      waiting="Forgetting…"
      onanswer={answered}
    >
      <p><code>{visible(asked.path)}</code></p>
      <p>
        No file and no chat is deleted. New chats and relinks no longer offer this folder. A Home chat, or a chat in a
        folder that holds this one, can still reach it.
      </p>
      {#if bound.length > 0}
        <p>
          These chats work there. They keep their history, but nothing can be sent in them until you choose the folder
          again or relink them:
        </p>
        <ul>
          {#each bound as entry (entry.session)}<li>“<bdi>{titleOf(entry)}</bdi>”</li>{/each}
        </ul>
        {#if isAnswering}<p>Stop the answer first: a chat there is still answering or waits for your answer.</p>{/if}
        {#if bound.some((entry) => unsavedOf(entry.session))}
          <p>Changes to files there that you have not saved can't be saved while the folder is forgotten.</p>
        {/if}
      {/if}
      {#snippet problem()}
        {#if failed}
          <p role="alert"><span aria-hidden="true">{"! "}</span>Nothing was changed: {visible(failed)}</p>
        {/if}
      {/snippet}
    </Question>
  {/if}
</div>
