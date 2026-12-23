<!-- The files of one commit, and what it changed in the chosen one. -->
<script lang="ts">
  import { tick } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import DiffFrame from "../changes/DiffFrame.svelte";
  import { linesOf } from "../changes/rows";
  import { nameOf } from "../changes/words";
  import CommitDiff from "./CommitDiff.svelte";
  import type { History } from "./history.svelte";
  import type { Commit } from "./protocol";
  import RowList from "./RowList.svelte";
  import { filesWords, fileWords } from "./words";

  let { history, commit }: { history: History; commit: Commit } = $props();

  /** How many files are shown at first, and added when the end is near. */
  const PAGE = 200;
  let limit = $state(PAGE);
  let list = $state<{ focusAt(at: number): void }>();

  const shown = $derived(commit.files.slice(0, limit));
  const rest = $derived(commit.files.length - shown.length);
  const hasLines = $derived(!!history.diff && linesOf(history.diff.content).length > 0);

  async function addFiles() {
    if (rest > 0) limit += PAGE;
  }

  async function showMore() {
    const first = shown.length;
    await addFiles();
    await tick();
    list?.focusAt(first);
  }
</script>

{#if commit.files.length > 0}
  <p>{filesWords(commit)}</p>
  <RowList
    bind:this={list}
    label="Files of this commit; the arrow keys move between them"
    items={shown}
    keyOf={(file) => file.path.id}
    chosen={history.file?.path.id}
    onchoose={(file) => history.chooseFile(file)}
    onend={addFiles}
  >
    {#snippet row(file)}
      <span class="words">
        <span>{nameOf(file.path)}</span>
        <span class="note">{fileWords(file)}</span>
      </span>
    {/snippet}
  </RowList>
  {#if rest > 0}
    <Button form="ghost" onclick={showMore}>Show more files ({rest.toLocaleString("en")} more)</Button>
  {/if}

  {#if !history.file}
    <p>Choose a file to see what this commit changed in it.</p>
  {:else}
    <DiffFrame title={nameOf(history.file.path)} level={3} {hasLines}>
      {#snippet children(isSplit)}
        {#if history.diffProblem}
          <ErrorPanel title="This file can't be shown" reason={visible(history.diffProblem)}>
            <Button onclick={() => history.file && history.chooseFile(history.file)}>Try again</Button>
          </ErrorPanel>
        {:else if history.diff === undefined}
          <Spinner>Reading the file…</Spinner>
        {:else if history.diff === null}
          <p>There is nothing to show for this file.</p>
        {:else}
          {#key history.diff}
            <CommitDiff diff={history.diff} {isSplit} />
          {/key}
        {/if}
      {/snippet}
    </DiffFrame>
  {/if}
{/if}

<style>
  .words {
    display: grid;
    flex: 1;
    min-width: 0;
  }
  .note {
    color: var(--secondary);
    font-size: var(--xs);
  }
  p {
    font-size: var(--sm);
  }
</style>
