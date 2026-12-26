<!-- The chosen commit: who made it and when, its identifier, its message and its files. -->
<script lang="ts">
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import CommitFiles from "./CommitFiles.svelte";
  import type { History } from "./history.svelte";
  import { aboutFiles, bodyOf, committerOf, missingFrom, personAndTime, type Server, titleOf } from "./words";

  interface Props {
    history: History;
    server: Server;
    /** Goes back to the chosen commit in the list. */
    onback: () => void;
  }

  let { history, server, onback }: Props = $props();

  let identifier = $state<HTMLElement>();

  /** Copies the identifier, or else marks it, so that Ctrl+C copies it. */
  async function copy(id: string) {
    history.news = "";
    try {
      await navigator.clipboard.writeText(id);
      history.news = `Copied the identifier ${id}.`;
    } catch {
      if (!identifier || history.chosen?.id !== id) return;
      getSelection()?.selectAllChildren(identifier);
      history.news = "Rook could not copy the identifier. It is marked now: press Ctrl+C to copy it.";
    }
  }
</script>

{#if !history.chosen}
  <div class="git-empty">
    <p>Choose a commit to see what it changed.</p>
  </div>
{:else}
  <section aria-label="The chosen commit">
    <div class="head git-head">
      <h2>{titleOf(history.chosen)}</h2>
      <Button form="ghost" onclick={onback}>Back to the commits</Button>
    </div>
    {#if history.commitProblem}
      <ErrorPanel title="This commit can't be shown" reason={visible(history.commitProblem)}>
        <Button onclick={() => history.chosen && history.choose(history.chosen)}>Try again</Button>
      </ErrorPanel>
    {:else if !history.commit}
      <Spinner>Reading the commit…</Spinner>
    {:else}
      {const commit = $derived(history.commit)}
      <div class="facts">
        <p>Written by {personAndTime(commit.entry.author, commit.entry.time)}</p>
        {#if committerOf(commit)}<p>{committerOf(commit)}</p>{/if}
        {#if history.isNotPushed}<p>This commit is {missingFrom(server)} yet.</p>{/if}
        <div class="row">
          <p>Identifier: <code bind:this={identifier}>{commit.entry.id}</code></p>
          <Button form="ghost" onclick={() => copy(commit.entry.id)}>Copy identifier</Button>
        </div>
      </div>
      {#if bodyOf(commit)}
        <!-- Focusable, so that the keyboard can scroll it. -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <div class="message" role="group" aria-label="Message" tabindex="0">{bodyOf(commit)}</div>
      {/if}
      {#if commit.message_is_cut}<p>The message is very long, and its end is not shown.</p>{/if}
      {#if aboutFiles(commit)}<p>{aboutFiles(commit)}</p>{/if}
      {#key commit}
        <CommitFiles {history} {commit} />
      {/key}
    {/if}
  </section>
{/if}

<style>
  section {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
  }
  .head {
    justify-content: space-between;
  }
  .facts {
    padding: var(--a) var(--c);
    border-bottom: var(--line);
    color: var(--secondary);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--c);
  }
  h2,
  p,
  .message {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  h2 {
    font-size: var(--sm);
    font-weight: var(--primary-weight);
    letter-spacing: normal;
  }
  p,
  .message {
    font-size: var(--xs);
  }
  section > p {
    padding: var(--a) var(--c);
  }
  .message {
    flex: none;
    max-height: calc(var(--window) * 0.16);
    padding: var(--a) var(--c);
    overflow-y: auto;
    border-bottom: var(--line);
    white-space: pre-wrap;
  }
</style>
