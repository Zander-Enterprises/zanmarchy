<!-- What came of an action: read out, whole, and with the files it is about. -->
<script lang="ts">
  import { visible } from "../../chat/text";
  import { nameOf } from "../changes/words";
  import SwitchRefused from "./SwitchRefused.svelte";
  import type { Outcome } from "./words";

  let { outcome, repository = "" }: { outcome: Outcome | null; repository?: string } = $props();
</script>

<!-- Always there, or a screen reader could miss its first text. -->
<p role="status">{visible((outcome?.isProblem ? outcome.done : outcome?.text) ?? "")}</p>
{#if outcome?.isProblem}
  {#if outcome.kind === "local_changes" || outcome.kind === "in_the_way"}
    <!-- A new one for each refusal: what was put aside for the last one is not said again. -->
    {#key outcome}
      <SwitchRefused kind={outcome.kind} message={outcome.text} isPull={outcome.doing === "pull"} {repository} />
    {/key}
  {:else}
    <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(outcome.text)}</p>
  {/if}
  {#if outcome.later}<p>{outcome.later}</p>{/if}
{/if}
{#if outcome?.differ?.length}
  <p><span aria-hidden="true">{"! "}</span>These files are not as they are on the branch:</p>
  <ul>
    {#each outcome.differ as file (file.id)}
      <li>{nameOf(file)}</li>
    {/each}
  </ul>
{/if}
{#if outcome?.note}
  <p><code>{visible(outcome.note)}</code></p>
{/if}

<style>
  p,
  li {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  p:empty {
    display: none;
  }
</style>
