<!--
  The pull requests view of the Git page: those of the chosen host, open ones
  first, one of them in full, and opening and merging. It asks the host when it
  opens and on Refresh, and never by itself.
-->
<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { visible, visibleLine } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import EmptyState from "../../components/EmptyState.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import { dropRepeat, hasNoFocus } from "../focus";
  import GitHubOnlyQuestion from "../frame/GitHubOnlyQuestion.svelte";
  import HostProblem from "../frame/HostProblem.svelte";
  import type { PlaceProps } from "../frame/places";
  import type { Repository } from "../frame/protocol";
  import { HOSTS } from "../frame/words";
  import RowList from "../history/RowList.svelte";
  import OutcomeText from "../sync/OutcomeText.svelte";
  import MergeDialog from "./MergeDialog.svelte";
  import OpenForm from "./OpenForm.svelte";
  import PullDetail from "./PullDetail.svelte";
  import { Pulls } from "./pulls.svelte";
  import { authorOf, branchesOf, checksWords, stateOf, titleOf } from "./words";

  let { frame, id, host }: PlaceProps = $props();

  // Neither changes in a view's life.
  const pulls = untrack(() => new Pulls(id, host));
  const on = untrack(() => HOSTS[host]);
  const side = $derived(frame.find(id)?.[host]);
  const canWrite = $derived(side?.access === "write" || side?.access === "asks_first");
  /** Nobody knows yet what came of the last one, so nothing is offered again. */
  const isHeld = $derived(pulls.outcome?.isUnsure === true);
  /** Nor while an earlier one is still on its way. */
  const offersWrites = $derived(canWrite && !isHeld && pulls.earlier === null);
  const hasNews = $derived(
    Boolean(pulls.outcome || pulls.sending || pulls.earlier || pulls.sendingProblem || pulls.refused),
  );
  const items = $derived(pulls.list ? [...pulls.list.open.items, ...pulls.list.closed.items] : []);
  const isWhole = $derived(Boolean(pulls.list?.open.whole && pulls.list.closed.whole));
  /** What the GitHub-only question is about. */
  let asked = $state.raw<Repository>();
  let view = $state<HTMLElement>();
  let list = $state<{ focusChosen(): void }>();

  onMount(() => {
    if (side?.remote) void pulls.open();
    return () => pulls.close();
  });

  $effect(() => {
    if (pulls.unconfirmed) untrack(() => void askGitHubOnly());
  });

  async function askGitHubOnly() {
    const repository = await frame.toConfirm(id);
    if (repository) asked = repository;
    else pulls.noGitHubOnlyQuestion();
  }

  function answerGitHubOnly(isConfirmed: boolean) {
    asked = undefined;
    void pulls.answerGitHubOnly(isConfirmed);
  }

  // A button that goes away takes the focus with it, which then goes to the view,
  // and never to a button that does something else.
  $effect.pre(() => {
    void [pulls.list, pulls.view, pulls.question, pulls.sending, pulls.earlier, pulls.draft.from, pulls.outcome, asked];
    if (!view?.contains(document.activeElement)) return;
    void tick().then(() => {
      if (hasNoFocus()) view?.focus();
    });
  });

  /** For a button outside the list, which would else open one out of sight. */
  async function showBelow(number: number) {
    await pulls.show(number);
    await tick();
    if (pulls.chosen !== number) return;
    view?.querySelector("[aria-label='The chosen pull request']")?.scrollIntoView({ block: "start" });
  }

  /** To the Push or Pull button of the branch control above, or to the control. */
  function goToSync() {
    const control = document.querySelector<HTMLElement>(`section[aria-label="Branch and ${on}"]`);
    const buttons = [...(control?.querySelectorAll("button") ?? [])];
    const next = buttons.find((button) => /^(Push|Pull) /.test(button.textContent?.trim() ?? ""));
    if (control && !next) control.tabIndex = -1;
    (next ?? control)?.focus();
  }
</script>

<!-- Commits are made in other programs too. This reads only this PC. -->
<svelte:window onfocus={() => side?.remote && pulls.readBranch()} />

<div
  class="view"
  bind:this={view}
  tabindex="-1"
  role="group"
  aria-label="Pull requests"
  onclickcapture={dropRepeat}
  onkeydowncapture={dropRepeat}
>
  <h1>Pull requests</h1>
  {#if !side?.remote}
    <p>{visible(side?.reason ?? `This repository has no remote on ${on}.`)}</p>
  {:else}
    {#if !canWrite && side.reason}
      <p>You can read them here, but Rook neither opens nor merges one. {visible(side.reason)}</p>
    {/if}
    {#if pulls.watch.problem}
      <p>
        <span aria-hidden="true">{"! "}</span>A switch of branch is not noticed here, so press Refresh after one:
        {visible(pulls.watch.problem)}
      </p>
    {/if}
    <div>
      <Button onclick={() => pulls.refresh()}>{pulls.isListing ? `Asking ${on}…` : "Refresh"}</Button>
    </div>

    {#if pulls.listFailure}
      <HostProblem
        {host}
        trouble={pulls.listFailure.kind}
        reason={pulls.listFailure.why}
        isTrying={pulls.isListing}
        onretry={() => pulls.refresh()}
      />
    {:else if pulls.listProblem}
      <ErrorPanel title="The pull requests can't be shown" reason={visible(pulls.listProblem)}>
        <Button onclick={() => pulls.refresh()}>Try again</Button>
      </ErrorPanel>
    {:else if !pulls.list}
      <Spinner>Asking {on} for the pull requests…</Spinner>
    {:else}
      {#if offersWrites}
        <OpenForm {pulls} remote={side.remote} ongotosync={goToSync} onshow={showBelow} />
      {/if}
      {#if items.length === 0}
        <EmptyState title="No pull requests">{on} lists none for this repository, open or closed.</EmptyState>
      {:else}
        <RowList
          bind:this={list}
          label="Pull requests on {on}; the arrow keys move between them"
          {items}
          keyOf={(pull) => String(pull.number)}
          chosen={pulls.chosen === null ? undefined : String(pulls.chosen)}
          onchoose={(pull) => pulls.show(pull.number)}
          onend={() => Promise.resolve()}
        >
          {#snippet row(pull)}
            <span class="words">
              <span>#{pull.number} {titleOf(pull)}</span>
              <span>{stateOf(pull)}: {branchesOf(pull)}, by {authorOf(pull.author)}</span>
              {#if pull.state === "open" && pull.head}<span>{checksWords(pulls.checks.get(pull.number))}</span>{/if}
            </span>
          {/snippet}
        </RowList>
      {/if}
      {#if !isWhole}<p>There may be more pull requests than these. All of them are on {on}.</p>{/if}
      <p role="status" class="heard">{pulls.view ? `Pull request #${pulls.view.pull.number} is shown below the list.` : ""}</p>
      {#if pulls.chosen !== null}
        <PullDetail {pulls} canMerge={offersWrites} onback={() => list?.focusChosen()} />
      {/if}
    {/if}

    <!-- Stays in view at the bottom: the button that it is about can be far up or down. -->
    <div class={["said", { filled: hasNews }]}>
      <OutcomeText outcome={pulls.outcome} repository={pulls.repository} />
      {#if isHeld}<p>Look at the pull requests on {on} to see what happened. Then press Refresh.</p>{/if}
      {#if pulls.outcome?.kind === "not_pushed"}
        <div><Button onclick={goToSync}>Go to the branch control</Button></div>
      {/if}
      {#if pulls.sending}
        <Spinner>{pulls.sending === "merge" ? "Merging" : "Opening the pull request"} on {on}…</Spinner>
      {/if}
      {#if pulls.earlier}
        <Spinner>
          Rook is still finishing {pulls.earlier === "merge" ? "a merge" : "opening a pull request"} you started, in this
          or another repository. It merges and opens nothing else until that has ended.
        </Spinner>
      {/if}
      {#if pulls.sendingProblem}
        <p role="alert">
          <span aria-hidden="true">{"! "}</span>Rook can't tell whether a merge or an opening is still on its way:
          {visible(pulls.sendingProblem)}
        </p>
      {/if}
      {#if pulls.refused}
        <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(pulls.refused.why)}</p>
        <p>The address, to copy: <code class="copied">{visibleLine(pulls.refused.url)}</code></p>
      {/if}
    </div>
  {/if}
  {#if asked}
    <GitHubOnlyQuestion {frame} repository={asked} onanswer={answerGitHubOnly} />
  {/if}
  {#if pulls.question}
    {#key pulls.question}
      <MergeDialog {pulls} question={pulls.question} />
    {/key}
  {/if}
</div>

<style>
  /* One column that scrolls, under the tabs, so that the form, the list and the
     chosen request keep their order. */
  .view {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, var(--git-read));
    align-content: start;
    /* Or the list, which can scroll, is squeezed to nothing by what follows it. */
    grid-auto-rows: max-content;
    gap: var(--c);
    /* The scrolling area starts below the tabs, so nothing passes behind them. */
    height: calc(100% - var(--git-tabs));
    min-height: 0;
    margin-top: var(--git-tabs);
    padding: var(--c) var(--d) var(--d);
    overflow-y: auto;
  }
  p {
    font-size: var(--sm);
    overflow-wrap: anywhere;
  }
  .words {
    display: grid;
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
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
    max-height: var(--field-limit);
    overflow-y: auto;
    background: var(--canvas);
  }
  .filled {
    padding: var(--b);
    border: var(--outline);
    border-radius: var(--r);
  }
  .copied {
    user-select: text;
  }
</style>
