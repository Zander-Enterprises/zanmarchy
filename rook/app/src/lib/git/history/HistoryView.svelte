<!--
  The History view of the Git page: the commits of what is checked out, and what the
  chosen one changed. It only reads: undoing the last commit belongs to the Changes
  view (#111).
-->
<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import EmptyState from "../../components/EmptyState.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import { dropRepeat, hasNoFocus } from "../focus";
  import type { PlaceProps } from "../frame/places";
  import CommitDetail from "./CommitDetail.svelte";
  import { History, historyKey } from "./history.svelte";
  import RowList from "./RowList.svelte";
  import { loadedWords, marksOf, noteOf, pushedWords, serverOf, titleOf, whichHistory } from "./words";

  let { frame, id, host }: PlaceProps = $props();

  // Neither changes in a view's life.
  const history = untrack(() => new History(id, host));
  const server = $derived(serverOf(host, frame.find(id)));
  let view = $state<HTMLElement>();
  let list = $state<{ focusAt(at: number): void; focusChosen(): void }>();

  onMount(() => {
    void history.open();
    return () => history.close();
  });

  /** Tries again, and then puts the focus in the view if the button has gone. */
  async function retry() {
    await history.retry();
    await tick();
    if (hasNoFocus()) view?.focus();
  }

  /** Not after a failure: then the owner decides when to try again. */
  const nearEnd = () => (history.moreProblem ? Promise.resolve() : history.more());

  /** To the list of commits, if what had the focus has gone. */
  function rescueFocus() {
    if (hasNoFocus()) (view?.querySelector<HTMLElement>("[data-row][tabindex='0']") ?? view)?.focus();
  }

  /** It moves the focus itself, once the older commits are there. */
  let isShowingMore = false;

  /** Goes on at the first new commit, if the owner hasn't gone elsewhere meanwhile. */
  async function showMore() {
    const number = history.look?.number;
    const first = history.commits.length;
    isShowingMore = true;
    await history.more();
    await tick();
    isShowingMore = false;
    const isLonger = history.look?.number === number && history.commits.length > first;
    if (isLonger && hasNoFocus()) list?.focusAt(first);
    rescueFocus();
  }

  // A new look, a retry or a page on its way can take away what had the focus.
  $effect.pre(() => {
    void [history.look, history.problem, history.commitProblem, history.diffProblem];
    void [history.isLoading, history.moreProblem];
    if (!view?.contains(document.activeElement)) return;
    void tick().then(() => {
      if (!isShowingMore) rescueFocus();
    });
  });
</script>

<!-- Commits are made in other programs too. -->
<svelte:window onfocus={() => history.refresh()} />

{#if !history.look && history.problem}
  <ErrorPanel level={1} title="The history can't be read" reason={visible(history.problem)}>
    <Button onclick={retry}>Try again</Button>
  </ErrorPanel>
{:else if !history.look}
  <Spinner>Reading the history…</Spinner>
{:else}
  <div
    class="view"
    bind:this={view}
    tabindex="-1"
    role="group"
    aria-label="History"
    onclickcapture={dropRepeat}
    onkeydowncapture={dropRepeat}
  >
    {#if history.problem}
      <ErrorPanel title="What you see may be out of date" reason={visible(history.problem)}>
        <Button onclick={retry}>Try again</Button>
      </ErrorPanel>
    {/if}
    {#if history.commits.length === 0}
      <EmptyState title="No commits yet">
        A commit is one saved step of the work. Make the first one under Changes, and it will be listed here.
      </EmptyState>
    {:else}
      <h1>History</h1>
      <p>{whichHistory(history.look, server)}</p>
      <p>{pushedWords(history.look, server)}</p>
      <RowList
        bind:this={list}
        label="Commits; the arrow keys move between them"
        items={history.commits}
        keyOf={(commit) => commit.id}
        chosen={history.chosen?.id}
        listOf={historyKey(history.look)}
        onchoose={(commit) => history.choose(commit)}
        onend={nearEnd}
      >
        {#snippet row(commit)}
          <!-- An arrow up for what still has to go to the server. Drawn, since
               fonts differ in it; the words beside it say the same. -->
          <svg viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5">
            {#if commit.not_pushed}<path d="M8 13V3M4 7l4-4 4 4" />{/if}
          </svg>
          <span class="words">
            <span>{titleOf(commit)}</span>
            <span class="note">{noteOf(commit, server)}</span>
            {#if commit.marks.length > 0}<span class="note">{marksOf(commit)}</span>{/if}
          </span>
        {/snippet}
      </RowList>
      <p role="status">{loadedWords(history.commits.length, history.hasMore)}</p>
      {#if history.moreProblem}
        <ErrorPanel title="Older commits can't be read" reason={visible(history.moreProblem)}>
          <Button onclick={showMore}>Try again</Button>
        </ErrorPanel>
      {:else if history.isLoading}
        <Spinner>Reading older commits…</Spinner>
      {:else if history.hasMore}
        <Button form="ghost" onclick={showMore}>Show older commits</Button>
      {/if}
      <CommitDetail {history} {server} onback={() => list?.focusChosen()} />
    {/if}
    <p role="status" class="heard">{history.opened}</p>
    <!-- Stays in view at the bottom, since what it is about can be out of sight. -->
    <p role="status" class={["said", { filled: history.news }]}>{history.news}</p>
  </div>
{/if}

<style>
  .view {
    /* Keeps what is only heard inside the page that scrolls. */
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--d);
  }
  p {
    font-size: var(--sm);
    overflow-wrap: anywhere;
  }
  svg {
    flex: none;
    width: var(--d);
    height: var(--d);
  }
  .words {
    display: grid;
    flex: 1;
    min-width: 0;
  }
  .note {
    color: var(--secondary);
    font-size: var(--xs);
  }
  .heard {
    position: absolute;
    width: var(--hidden);
    height: var(--hidden);
    overflow: hidden;
    clip-path: inset(50%);
  }
  .said {
    position: sticky;
    bottom: 0;
    background: var(--canvas);
  }
  .filled {
    padding: var(--b);
    border: var(--outline);
    border-radius: var(--r);
  }
</style>
