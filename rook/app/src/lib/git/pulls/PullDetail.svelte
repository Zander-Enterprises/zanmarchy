<!-- The chosen pull request: its checks, commits and description, and what can be done with it. -->
<script lang="ts">
  import { visible, visibleLine } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import HostProblem from "../frame/HostProblem.svelte";
  import { HOSTS } from "../frame/words";
  import Description from "./Description.svelte";
  import type { PullView } from "./protocol";
  import type { Pulls } from "./pulls.svelte";
  import { authorOf, branchesOf, CHECK_WORDS, checksWords, lineOf, mergeableWords, stateOf, titleOf } from "./words";

  interface Props {
    pulls: Pulls;
    /** Whether Rook may merge on this host, and no result is still unsure. */
    canMerge: boolean;
    /** Goes back to the chosen one in the list. */
    onback: () => void;
  }

  let { pulls, canMerge, onback }: Props = $props();

  const on = $derived(HOSTS[pulls.host]);
  const retry = () => pulls.chosen !== null && pulls.show(pulls.chosen);
  const offersMerge = ({ pull, hurdle }: PullView) => canMerge && pull.state === "open" && hurdle === null;
</script>

<section aria-label="The chosen pull request">
  {#if pulls.viewFailure}
    <HostProblem
      host={pulls.host}
      trouble={pulls.viewFailure.kind}
      reason={pulls.viewFailure.why}
      isTrying={false}
      onretry={retry}
    />
  {:else if pulls.viewProblem}
    <ErrorPanel title="This pull request can't be shown" reason={visible(pulls.viewProblem)}>
      <Button onclick={retry}>Try again</Button>
    </ErrorPanel>
  {:else if !pulls.view}
    <Spinner>Asking {on} about the pull request…</Spinner>
  {:else}
    {const view = $derived(pulls.view)}
    {const pull = $derived(view.pull)}
    <h2>#{pull.number} {titleOf(pull)}</h2>
    <p>{stateOf(pull)}: {branchesOf(pull)}, by {authorOf(pull.author)}.</p>
    {#if pull.state === "open"}
      <p>{mergeableWords(pull, on)}</p>
      {#if view.hurdle}<p>Rook would not merge it now: {view.hurdle}.</p>{/if}
    {/if}

    <h3>Checks</h3>
    {#if view.checks}
      <p>{checksWords(view.checks)}.</p>
      <ul>
        {#each view.checks.checks.items as check, at (at)}
          <li>{CHECK_WORDS[check.state]}: {lineOf(check.name)} ({visibleLine(check.word)})</li>
        {/each}
      </ul>
    {:else if view.checks_problem}
      <p><span aria-hidden="true">{"! "}</span>The checks could not be read: {visible(view.checks_problem)}</p>
    {:else}
      <p>{on} names no commit for it, so there are no checks to show.</p>
    {/if}

    <h3>Commits</h3>
    {#if view.commits}
      <ul>
        {#each view.commits.items as commit (commit.id)}
          <li><code>{commit.id.slice(0, 12)}</code> {lineOf(commit.title)}, {authorOf(commit.author)}</li>
        {/each}
      </ul>
      {#if !view.commits.whole}<p>There may be more commits than these.</p>{/if}
    {:else if view.commits_problem}
      <p><span aria-hidden="true">{"! "}</span>The commits could not be read: {visible(view.commits_problem)}</p>
    {/if}

    <h3>Description</h3>
    {#if pull.description.text}
      <Description text={pull.description.text} onlink={(url) => pulls.browse(url)} />
      {#if pull.description.cut}<p>The description is very long, and its end is not shown.</p>{/if}
    {:else}
      <p>It has no description.</p>
    {/if}

    <div class="row">
      {#if offersMerge(view)}
        <!-- Never turned off while it asks: that would take the focus from it. -->
        <Button form="primary" onclick={() => pulls.ask(pull.number)}>
          {pulls.isAsking ? `Asking ${on}…` : "Merge…"}
        </Button>
      {/if}
      {#if pull.page}
        {const page = $derived(pull.page)}
        <Button describedBy="pull-page" onclick={() => pulls.browse(page)}>Open in the browser</Button>
      {/if}
    </div>
    {#if pull.page}<p id="pull-page">It leads to <code>{visibleLine(pull.page)}</code></p>{/if}
  {/if}
  <div><Button onclick={onback}>Back to the pull requests</Button></div>
</section>

<style>
  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
  }
  p,
  li,
  h2 {
    overflow-wrap: anywhere;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
