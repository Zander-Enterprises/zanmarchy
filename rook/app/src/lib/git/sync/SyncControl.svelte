<!--
  The branch menu and the one control for fetch, pull and push. It shows the one
  next step, or in its place the reason why there is none, and always names the host.
-->
<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import { dropRepeat, hasNoFocus } from "../focus";
  import GitHubOnlyQuestion from "../frame/GitHubOnlyQuestion.svelte";
  import type { PlaceProps } from "../frame/places";
  import type { Repository } from "../frame/protocol";
  import { HOSTS } from "../frame/words";
  import { Merge } from "../merge/merge.svelte";
  import MergeControl from "../merge/MergeControl.svelte";
  import Reason from "../Reason.svelte";
  import Sign from "../Sign.svelte";
  import BranchMenu from "./BranchMenu.svelte";
  import ConfirmQuestion from "./ConfirmQuestion.svelte";
  import Diverged from "./Diverged.svelte";
  import OutcomeText from "./OutcomeText.svelte";
  import PromoteNote from "./PromoteNote.svelte";
  import { Sync } from "./sync.svelte";
  import { commits, doingWords, fetchedAgo, fetchLabel, lastFetchWords, nextOf, PARTS, pushLabel } from "./words";

  let { frame, id, host }: PlaceProps = $props();

  // Neither changes in a view's life.
  const sync = untrack(() => new Sync(id, host));
  const merge = new Merge(sync);
  const on = untrack(() => HOSTS[host]);
  const aboutId = $props.id();
  let control = $state<HTMLElement>();

  const look = $derived(sync.look);
  const step = $derived(look?.step);
  const progress = $derived(sync.moving?.progress);
  const next = $derived(look && nextOf(look, host, merge.state?.now === "several_branches"));
  const button = $derived(next?.button);
  const force = $derived(step?.kind === "both_sides" ? look?.force : null);
  /** With new commits on both sides: a push that the server will most likely refuse. */
  const tryPush = $derived(
    step?.kind === "both_sides" && step.no_push === null && (!force || force.never !== null) ? step : null,
  );
  /** Whether the question is about a pull, and not about a force-push. */
  const isPull = $derived(Boolean(sync.question?.shown));
  /** A fetch beside the next step, to look again at any time. */
  const canFetch = $derived(step && step.kind !== "fetch" && step.kind !== "no_server");
  /** How many commits the next step sends or gets, with its direction. */
  const waiting = $derived.by(() => {
    if (step?.kind === "pull") return `${step.commits} ↓`;
    return step?.kind === "push" && step.commits !== null ? `${step.commits} ↑` : "";
  });
  /** Where Rook does nothing until the owner does, what is so stays on the page. */
  const mustAct = $derived(
    step?.kind === "unfinished" || step?.kind === "no_branch" || step?.kind === "both_sides",
  );
  /** Why this host is not pushed to at all: that stays on the page too. */
  const isRefused = $derived(step?.kind === "no_server" || step?.kind === "not_allowed");
  /** What the GitHub-only question is about. Kept until the answer, as a yes changes the frame's. */
  let asked = $state.raw<Repository>();

  onMount(() => {
    void sync.open();
    return () => sync.close();
  });

  $effect(() => {
    if (sync.unconfirmed) untrack(() => void askGitHubOnly());
  });

  async function askGitHubOnly() {
    const repository = await frame.toConfirm(id);
    if (repository) asked = repository;
    else await sync.noGitHubOnlyQuestion();
  }

  function answerGitHubOnly(isConfirmed: boolean) {
    asked = undefined;
    void sync.answerGitHubOnly(isConfirmed);
  }

  // A button that was pressed is replaced by Stop or by the next step. The focus
  // then goes to the control, and never to a button that does something else.
  $effect.pre(() => {
    void [sync.moving, sync.look, sync.question, asked, merge.state];
    if (!control?.contains(document.activeElement)) return;
    void tick().then(() => {
      if (!hasNoFocus() || !control) return;
      control.tabIndex = -1;
      control.focus();
    });
  });
</script>

<!-- Commits are made in other programs too. -->
<svelte:window onfocus={() => sync.refresh()} />

<section
  bind:this={control}
  aria-label="Branch and {on}"
  onclickcapture={dropRepeat}
  onkeydowncapture={dropRepeat}
>
  {#if sync.problem}
    <div class="under">
      <p class="lines" role="alert"><span aria-hidden="true">{"! "}</span>The branch can't be read: {visible(sync.problem)}</p>
      <Button onclick={() => sync.refresh()}>Look again</Button>
    </div>
  {/if}
  {#if look && step && next}
    <BranchMenu {sync} current={look.branch} />
    <div class="action" title={next.about}>
      {#if sync.moving}
        <div class="moving">
          <Spinner>
            {#if sync.isStopping}Stopping…
            {:else if !sync.moving.can_stop}Git is replacing your files with the new ones, which can't be stopped halfway…
            {:else}{doingWords(sync.moving.doing, sync.moving.host)}{/if}
          </Spinner>
          {#if progress}
            <!-- Not in the status, which would read out every step. -->
            <label>
              {PARTS[progress.part]}{progress.percent === null ? "" : `: ${progress.percent}%`}
              <progress max="100" value={progress.percent ?? undefined}></progress>
            </label>
          {/if}
        </div>
        <!-- Never turned off: that would take the focus from it. -->
        {#if sync.moving.can_stop}<div class="stop"><Button onclick={() => sync.stop()}>Stop</Button></div>{/if}
      {:else}
        {#if button}
          <div class="step">
            <Sign name={button.doing} />
            <Button describedBy={aboutId} onclick={() => sync.start(button.doing)}>{button.label}</Button>
            <small aria-hidden="true">{fetchedAgo(look.last_fetch)}</small>
            {#if waiting}<span class="count" aria-hidden="true">{waiting}</span>{/if}
          </div>
        {/if}
        {#if tryPush}
          <div class="step">
            <Sign name="push" />
            <Button describedBy="{aboutId}-try" onclick={() => sync.push()}>{pushLabel(tryPush.here, host)}</Button>
            <small aria-hidden="true">{fetchedAgo(look.last_fetch)}</small>
          </div>
        {/if}
        {#if canFetch}
          <div class={["step", { slim: button || tryPush }]} title={fetchLabel(look, host)}>
            {#if !button && !tryPush}<Sign name="fetch" />{/if}
            <Button onclick={() => sync.fetch()}
              >{#if button || tryPush}<Sign name="fetch" /><span class="sr-only">{fetchLabel(look, host)}</span
                >{:else}{fetchLabel(look, host)}{/if}</Button
            >
            {#if !button && !tryPush}<small aria-hidden="true">{fetchedAgo(look.last_fetch)}</small>{/if}
          </div>
        {/if}
        <!-- Only where there is no server, so Rook can't know whether anything waits. -->
        {#if !button && !tryPush && !canFetch}<p class="idle">No server here</p>{/if}
      {/if}
      {#if step.kind !== "no_server"}<p class="sr-only">{lastFetchWords(host, look.last_fetch)}</p>{/if}
    </div>
    <!-- What is said under the bar, in a box of its own, so that a long hook's output can't push the views away. -->
    <div class={["under", { merging: step.kind === "unfinished" }]}>
      {#if isRefused}
        <div class="banner">
          <Reason id={aboutId} role="status" text={next.about} label="More about why" />
        </div>
      {:else}
        <p id={aboutId} class={mustAct ? "banner lines" : "sr-only"} role="status">{next.about}</p>
      {/if}
      {#if step.kind === "both_sides"}
        <Diverged {host} theirs={look.theirs} onmerge={(theirs) => merge.choose(theirs)} />
        {#if step.no_push}<p class="lines">Even after a merge, Rook does not push this to {on}. {visible(step.no_push)}</p>{/if}
      {/if}

      {#if tryPush && !sync.moving}
        <p id="{aboutId}-try">
          You can also push without merging, for example after you changed a commit that was pushed before. {on} will
          most likely refuse it.
          {#if !force}
            Only if it does, Rook offers to replace the branch on {on} with yours, and asks first; never for the default
            branch.
          {/if}
        </p>
      {/if}
      <OutcomeText outcome={sync.outcome} repository={sync.repository} />

      {#if force?.never}
        <p class="lines">{on} refused your push, and Rook can't replace the branch there. {visible(force.never)}</p>
      {:else if force && step.kind === "both_sides" && !sync.moving}
        <div>
          <p id="{aboutId}-force">
            {on} refused your push because of what it has. Rook can also replace the branch on {on} with yours, which is
            called a force-push. That removes {commits(step.there)} from the branch on {on}. Rook shows you the facts and
            asks first.
          </p>
          <Button form="danger" describedBy="{aboutId}-force" onclick={() => sync.askForce()}
            >Replace the branch on {on}…</Button
          >
        </div>
      {/if}
      {#if look.promote}<PromoteNote promote={look.promote} {host} />{/if}
    </div>
  {:else if !sync.problem}
    <Spinner>Reading the branch…</Spinner>
  {/if}

  <MergeControl {merge} {host} />

  {#if asked}
    <GitHubOnlyQuestion {frame} repository={asked} onanswer={answerGitHubOnly} />
  {/if}
  {#if sync.question}
    {#key sync.question.token}
      <ConfirmQuestion
        title={isPull
          ? `Pull from ${on} without asking Forgejo?`
          : `Remove ${commits(sync.question.lost)} from the branch on ${on}?`}
        question={sync.question}
        yes={isPull ? "Pull anyway" : "Replace the branch"}
        form={isPull ? "secondary" : "danger"}
        repository={isPull ? id : undefined}
        onanswer={(isConfirmed) => sync.answer(isConfirmed)}
      />
    {/key}
  {/if}
</section>

<style>
  /* The first row is the top bar, and everything else is a line under it. */
  section {
    display: flex;
    flex-wrap: wrap;
    min-width: 0;
    font-size: var(--sm);
  }
  /* It gets the focus after a step. Outside it, only one stray line of the ring would show. */
  section:focus-visible {
    outline-offset: var(--ring-inset);
  }
  /* Where the frame puts the repository. */
  section::before {
    content: "";
    flex: 0 0 var(--git-repository);
    height: var(--git-bar);
    border-bottom: var(--line);
  }
  section > :global(*:not(dialog)) {
    order: 3;
    flex: 0 0 100%;
    min-width: 0;
  }
  section > :global(*:not(dialog):not(.action):not(.segment):not(.merge-open):not(.sr-only):not(.menu):not(.under):not(:empty)),
  section :global(.under > *:not(dialog):not(.sr-only):not(:empty)) {
    padding: var(--a) var(--c);
    border-bottom: var(--line);
  }
  section :global(.under) {
    order: 3;
    flex: 0 0 100%;
    min-width: 0;
    max-height: var(--git-notes);
    overflow-y: auto;
  }
  section :global(.under.merging) {
    max-height: var(--git-merge-notes);
  }
  section > .action {
    display: flex;
    order: 2;
    /* It shares the bar with the branch, and never gets too narrow to name the host. */
    flex: 1 1 max(var(--git-segment), var(--git-push-least));
    min-width: min(100%, var(--git-push-least));
    height: var(--git-bar);
    border-bottom: var(--line);
  }
  .step {
    position: relative;
    display: grid;
    flex: 1;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-content: center;
    column-gap: var(--c);
    min-width: 0;
    padding: 0 var(--d);
    border-right: var(--line);
  }
  .step:not(.slim) > :global(.git-sign) {
    display: var(--git-segment-sign);
    grid-column: 1;
    grid-row: 1 / span 2;
    align-self: center;
  }
  /* The whole segment is the button. */
  .step > :global(button) {
    grid-column: 2;
    justify-content: flex-start;
    width: 100%;
    min-height: 0;
    padding: 0;
    border: 0;
    font-weight: var(--primary-weight);
    line-height: var(--git-leading);
    text-align: left;
  }
  .step > :global(button:hover),
  .step > :global(button:active) {
    background: none;
    box-shadow: none;
  }
  .step > :global(button::after) {
    content: "";
    position: absolute;
    inset: 0;
  }
  .step:hover {
    background: var(--hover);
  }
  .step > small {
    display: var(--git-ago);
    grid-column: 2;
    overflow: hidden;
    color: var(--secondary);
    font-size: var(--xs);
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .count {
    display: var(--git-count);
    grid-column: 3;
    grid-row: 1 / span 2;
    align-self: center;
    margin-left: var(--b);
    padding: 0 var(--b);
    border-radius: var(--pill);
    background: var(--hover);
    font-size: var(--xs);
    white-space: nowrap;
  }
  /* Beside the next step, a fetch is only its sign; its words are the button's name. */
  .step.slim {
    flex: 0 0 var(--git-slim);
    padding: 0;
  }
  .slim > :global(button) {
    grid-column: 1 / -1;
    justify-content: center;
  }
  .moving {
    display: grid;
    flex: 1;
    align-content: center;
    min-width: 0;
    padding: 0 var(--c);
    overflow: hidden;
    font-size: var(--xs);
    white-space: nowrap;
  }
  .stop {
    display: flex;
    align-items: center;
    padding: 0 var(--b);
  }
  .idle {
    align-self: center;
    padding: 0 var(--c);
    color: var(--secondary);
  }
  p {
    overflow-wrap: anywhere;
  }
  .banner {
    font-weight: var(--primary-weight);
  }
  /* The backend's own text can have lines. */
  .lines {
    white-space: pre-line;
  }
</style>
