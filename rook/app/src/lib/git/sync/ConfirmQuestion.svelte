<!-- Asks before something risky, with the backend's own description of it. -->
<script lang="ts">
  import { visible } from "../../chat/text";
  import type { ButtonForm } from "../../components/Button.svelte";
  import Question from "../Question.svelte";
  import type { Asked } from "./sync.svelte";

  interface Props {
    title: string;
    question: Asked;
    /** What a yes does, on its button. */
    yes: string;
    form?: ButtonForm;
    byEnter?: boolean;
    /** See `Question`. */
    repository?: string;
    onanswer: (isConfirmed: boolean) => void;
  }

  let { title, question, yes, form = "danger", byEnter, repository, onanswer }: Props = $props();
</script>

<Question {title} {yes} {form} {byEnter} {repository} {onanswer}>
  {#if question.isAgain}
    <p><span aria-hidden="true">{"! "}</span>Something has changed since you were asked, so nothing was done. This is so now:</p>
  {/if}
  <p class="lines">{visible(question.description)}</p>
</Question>

<style>
  .lines {
    white-space: pre-wrap;
  }
</style>
