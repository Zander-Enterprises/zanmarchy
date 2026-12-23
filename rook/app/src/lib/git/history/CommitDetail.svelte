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
  <p>Choose a commit to see what it changed.</p>
{:else}
  <section aria-label="The chosen commit">
    <h2>{titleOf(history.chosen)}</h2>
    {#if history.commitProblem}
      <ErrorPanel title="This commit can't be shown" reason={visible(history.commitProblem)}>
        <Button onclick={() => history.chosen && history.choose(history.chosen)}>Try again</Button>
      </ErrorPanel>
    {:else if !history.commit}
      <Spinner>Reading the commit…</Spinner>
    {:else}
      {const commit = $derived(history.commit)}
      <p>Written by {personAndTime(commit.entry.author, commit.entry.time)}</p>
      {#if committerOf(commit)}<p>{committerOf(commit)}</p>{/if}
      {#if history.isNotPushed}<p>This commit is {missingFrom(server)} yet.</p>{/if}
      <div class="row">
        <p>Identifier: <code bind:this={identifier}>{commit.entry.id}</code></p>
        <Button onclick={() => copy(commit.entry.id)}>Copy identifier</Button>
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
    <div><Button onclick={onback}>Back to the commits</Button></div>
  </section>
{/if}

<style>
  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--b);
  }
  h2,
  p,
  .message {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  p,
  .message {
    font-size: var(--sm);
  }
  .message {
    max-height: var(--field-limit);
    padding: var(--b);
    overflow-y: auto;
    border: var(--line);
    border-radius: var(--r);
    white-space: pre-wrap;
  }
</style>
