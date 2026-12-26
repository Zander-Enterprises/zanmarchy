<!--
  The question before a discard, with every file it touches. The backend's words
  name the first of them and say how many lines; the list below names them all,
  so that a file that was never in Git is seen before the copy is all that is left.
-->
<script lang="ts">
  import { visible } from "../../chat/text";
  import Question from "../Question.svelte";
  import type { AskingDiscard } from "./changes.svelte";
  import { nameOf } from "./words";

  interface Props {
    asked: AskingDiscard;
    repository: string;
    onanswer: (isConfirmed: boolean) => void;
  }

  let { asked, repository, onanswer }: Props = $props();
</script>

<Question title="Discard changes?" yes="Discard changes" form="danger" byEnter={false} {repository} {onanswer}>
  {#if asked.isAgain}
    <p>
      <span aria-hidden="true">{"! "}</span>Something has changed since you were asked, or the answer came too late, so
      nothing was discarded. This is so now:
    </p>
  {/if}
  <p class="lines">{visible(asked.question.description)}</p>
  {#if asked.question.lines}
    <p>Changed lines that go: {asked.question.lines.toLocaleString("en")}.</p>
  {/if}
  {#if asked.question.files.length > 0}
    <ul aria-label="Files this discards">
      {#each asked.question.files as file (file.path.id)}
        <li>
          <span>{nameOf(file.path)}</span>
          {#if file.never_in_git}<span class="mark">never in Git</span>{/if}
        </li>
      {/each}
    </ul>
  {/if}
</Question>

<style>
  p,
  li {
    overflow-wrap: anywhere;
  }
  .lines {
    white-space: pre-wrap;
  }
  ul {
    max-height: var(--field-limit);
    margin: 0;
    padding-left: var(--c);
    overflow-y: auto;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
  .mark {
    color: var(--secondary);
    font-size: var(--xs);
  }
</style>
