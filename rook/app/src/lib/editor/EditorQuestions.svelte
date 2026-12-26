<!-- The editor's two questions: a file that may hold secrets, and closing unsaved text. -->
<script lang="ts">
  import { visible } from "../chat/text";
  import { dropRepeat } from "../git/focus";
  import Question from "../git/Question.svelte";
  import type { CloseAnswer, Files } from "./files.svelte";

  interface Props {
    files: Files;
    /** An answer was given; focus may need a place. */
    onanswered: () => void;
  }

  let { files, onanswered }: Props = $props();

  // Once "when saved" is the answer, there is nothing more to ask.
  const closing = $derived(
    files.closeWhenSaved === null ? files.tabs.find((tab) => tab.path === files.closing) : undefined,
  );

  // The question also goes by itself, when the save it was about has ended.
  $effect(() => {
    if (closing) return () => onanswered();
  });

  async function ask(yes: boolean) {
    await files.answer(yes);
    onanswered();
  }

  async function close(choice: CloseAnswer) {
    await files.answerClose(choice);
    onanswered();
  }
</script>

<!-- The rest of a double click, and Enter held down, answer nothing. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div onclickcapture={dropRepeat} onkeydowncapture={dropRepeat}>
  {#if files.question}
    {#key files.question}
      {const isSave = $derived(files.question?.forWhat === "save")}
      <Question
        title="{isSave ? 'Save' : 'Open'} a file that may hold secrets?"
        yes={isSave ? "Save it" : "Open it"}
        onanswer={ask}
      >
        <p><bdi>{visible(files.question.path)}</bdi></p>
        <p>
          It may hold a password, key or token. {isSave
            ? "Saving writes your text over it."
            : "Opening shows its text on the screen."}
        </p>
      </Question>
    {/key}
  {/if}

  {#if closing}
    {#key `${closing.path}:${closing.isSaving}`}
      {#if closing.isSaving}
        <Question
          title="Close while it is being saved?"
          yes={null}
          also="Close when saved"
          onalso={() => close("save")}
          onanswer={() => close("cancel")}
        >
          <p><bdi>{visible(closing.path)}</bdi> is being saved. Close it when the save ends, or cancel.</p>
        </Question>
      {:else}
        <Question
          title="Close without saving?"
          yes="Discard changes"
          form="danger"
          byEnter={false}
          also="Save and close"
          onalso={() => close("save")}
          onanswer={(isDiscard) => close(isDiscard ? "discard" : "cancel")}
        >
          <p><bdi>{visible(closing.path)}</bdi> has changes that are not on the disk. Discarding loses them.</p>
        </Question>
      {/if}
    {/key}
  {/if}
</div>
