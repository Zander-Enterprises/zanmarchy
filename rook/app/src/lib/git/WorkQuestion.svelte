<!-- The question of `gate` in ./atWork, on the Git page. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { gate } from "./atWork.svelte";
  import Question from "./Question.svelte";

  onMount(() => {
    gate.isShown = true;
    return () => {
      gate.isShown = false;
      gate.question?.answer(false);
    };
  });
</script>

{#if gate.question}
  {const asked = $derived(gate.question)}
  <Question
    title="{asked.what}?"
    yes={asked.what}
    byEnter={false}
    repository={asked.repository}
    onanswer={(isConfirmed) => asked.answer(isConfirmed)}
  >
    <p>Rook asks because a model was at work in this folder when you pressed the button.</p>
  </Question>
{/if}
