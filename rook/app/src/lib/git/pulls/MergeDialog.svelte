<!--
  The question before a merge, with the backend's own description of it. Enter
  never merges, and another way of merging asks again.
-->
<script lang="ts">
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import Question from "../Question.svelte";
  import type { Pulls } from "./pulls.svelte";
  import { METHOD_WORDS } from "./words";

  let { pulls, question }: { pulls: Pulls; question: NonNullable<Pulls["question"]> } = $props();

  const others = $derived(question.methods.filter((method) => method !== question.method));
</script>

<Question
  title="Merge pull request #{question.pull.number}?"
  yes={question.token ? "Merge" : null}
  form="danger"
  byEnter={false}
  onanswer={(isConfirmed) => (isConfirmed ? pulls.merge(question) : pulls.decline())}
>
  <!-- The backend says why, and that nothing was merged. -->
  {#if question.changed}
    <p><span aria-hidden="true">{"! "}</span>{visible(question.changed)} This is so now:</p>
  {/if}
  <p class="lines">{visible(question.description)}</p>
  {#if others.length > 0}
    <p>{question.method ? "Other ways to merge it, each of which asks again:" : "Choose how to merge it:"}</p>
    <div class="row" role="group" aria-label="Ways to merge">
      {#each others as method (method)}
        <Button onclick={() => pulls.ask(question.pull.number, method)}>{METHOD_WORDS[method]}</Button>
      {/each}
    </div>
  {/if}
</Question>

<style>
  .lines {
    white-space: pre-wrap;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
