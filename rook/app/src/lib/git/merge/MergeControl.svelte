<!--
  Merging in this repository: the button that opens the dialog, or what is half
  finished, and the questions before a step.
-->
<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import type { Host } from "../frame/protocol";
  import ConfirmQuestion from "../sync/ConfirmQuestion.svelte";
  import { SEVERAL_BRANCHES, unfinishedWords } from "../sync/words";
  import type { Merge } from "./merge.svelte";
  import MergeDialog from "./MergeDialog.svelte";
  import type { MergeLook } from "./protocol";
  import Unfinished from "./Unfinished.svelte";

  let { merge, host }: { merge: Merge; host: Host } = $props();

  const now = $derived(merge.state?.now);
  /** What else is half finished, which Rook only shows. */
  const other = $derived(
    now === "several_branches"
      ? SEVERAL_BRANCHES
      : typeof now === "object" && "other" in now
        ? now.other
        : "",
  );

  /** Whether the sync control already says why nothing can be merged. */
  const isSaid = $derived(merge.sync.look?.step.kind === "unfinished");

  onMount(() => () => merge.close());

  // Every new look of the control can mean that a merge began or ended, here or
  // in a terminal.
  $effect(() => {
    void merge.sync.look;
    untrack(() => void merge.refresh());
  });

  function chosen(look: MergeLook | null, branch: string) {
    merge.choosing = null;
    if (look) void merge.start(look, branch);
  }
</script>

{#if merge.problem}
  <p class="lines" role="alert">
    <span aria-hidden="true">{"! "}</span>Rook can't tell whether a merge is under way: {visible(merge.problem)}
  </p>
{/if}
{#if merge.merging}
  {#key `${merge.merging.ours.commit} ${merge.merging.theirs.commit}`}
    <Unfinished {merge} merging={merge.merging} />
  {/key}
{:else if now === "nothing"}
  <!-- A sign in the top bar; its words are the button's name. -->
  <div class="merge-open" title="Merge a branch…">
    <Button onclick={() => merge.choose(null)}>Merge a branch…</Button>
  </div>
{:else if other && !isSaid}
  <p>{unfinishedWords(other, "Rook doesn't merge now")}</p>
{/if}
{#if merge.busy}<Spinner>{merge.busy}</Spinner>{/if}

{#if merge.choosing}
  <MergeDialog
    repository={merge.sync.repository}
    {host}
    start={merge.choosing.chosen}
    note={merge.choosing.note}
    onanswer={chosen}
  />
{/if}
{#if merge.asking}
  {#key merge.asking.question.token}
    <ConfirmQuestion
      title={merge.asking.title}
      question={merge.asking.question}
      yes={merge.asking.yes}
      form={merge.asking.form}
      byEnter={false}
      repository={merge.sync.repository}
      onanswer={(isConfirmed) => merge.answer(isConfirmed)}
    />
  {/key}
{/if}

<style>
  p {
    overflow-wrap: anywhere;
  }
  .merge-open {
    display: flex;
    order: 2;
    flex: 0 0 var(--git-slim);
    height: var(--git-bar);
    border-right: var(--line);
    border-bottom: var(--line);
  }
  .merge-open > :global(button) {
    width: 100%;
    min-height: 0;
    padding: 0;
    border: 0;
    border-radius: 0;
    font-size: 0;
  }
  .merge-open > :global(button)::before {
    content: "⑂" / "";
    font-size: var(--lead);
  }
  .lines {
    white-space: pre-wrap;
  }
</style>
