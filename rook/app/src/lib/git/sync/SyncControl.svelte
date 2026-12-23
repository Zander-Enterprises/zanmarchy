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
  import BranchMenu from "./BranchMenu.svelte";
  import ConfirmQuestion from "./ConfirmQuestion.svelte";
  import Diverged from "./Diverged.svelte";
  import OutcomeText from "./OutcomeText.svelte";
  import PromoteNote from "./PromoteNote.svelte";
  import { Sync } from "./sync.svelte";
  import { commits, doingWords, fetchLabel, lastFetchWords, nextOf, PARTS, pushLabel } from "./words";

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
    // The frame may not know yet what to ask about.
    if (!frame.find(id)?.to_confirm) await frame.look();
    const repository = frame.find(id);
    if (repository?.to_confirm) asked = repository;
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
    <p class="lines" role="alert"><span aria-hidden="true">{"! "}</span>The branch can't be read: {visible(sync.problem)}</p>
    <Button onclick={() => sync.refresh()}>Look again</Button>
  {/if}
  {#if look && step && next}
    <BranchMenu {sync} current={look.branch}>
      <p id={aboutId} class="about lines" role="status">{next.about}</p>
    </BranchMenu>
    {#if step.kind === "both_sides"}
      <Diverged {host} theirs={look.theirs} onmerge={(theirs) => merge.choose(theirs)} />
      {#if step.no_push}<p class="lines">Even after a merge, Rook does not push this to {on}. {visible(step.no_push)}</p>{/if}
    {/if}

    {#if sync.moving}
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
      <!-- Never turned off: that would take the focus from it. -->
      {#if sync.moving.can_stop}<Button onclick={() => sync.stop()}>Stop</Button>{/if}
    {:else}
      {#if tryPush}
        <p id="{aboutId}-try">
          You can also push without merging, for example after you changed a commit that was pushed before. {on} will most
          likely refuse it.
          {#if !force}
            Only if it does, Rook offers to replace the branch on {on} with yours, and asks first; never for the default
            branch.
          {/if}
        </p>
      {/if}
      <div class="row">
        {#if button}
          <Button form="primary" describedBy={aboutId} onclick={() => sync.start(button.doing)}>{button.label}</Button>
        {/if}
        {#if tryPush}
          <Button describedBy="{aboutId}-try" onclick={() => sync.push()}>{pushLabel(tryPush.here, host)}</Button>
        {/if}
        {#if canFetch}
          <Button onclick={() => sync.fetch()}>{fetchLabel(look, host)}</Button>
        {/if}
        {#if step.kind !== "no_server"}<p>{lastFetchWords(host, look.last_fetch)}</p>{/if}
      </div>
    {/if}
    <OutcomeText outcome={sync.outcome} />

    {#if force?.never}
      <p class="lines">{on} refused your push, and Rook can't replace the branch there. {visible(force.never)}</p>
    {:else if force && step.kind === "both_sides" && !sync.moving}
      <p id="{aboutId}-force">
        {on} refused your push because of what it has. Rook can also replace the branch on {on} with yours, which is called
        a force-push. That removes {commits(step.there)} from the branch on {on}. Rook shows you the facts and asks first.
      </p>
      <Button form="danger" describedBy="{aboutId}-force" onclick={() => sync.askForce()}>Replace the branch on {on}…</Button>
    {/if}
    {#if look.promote}<PromoteNote promote={look.promote} {host} />{/if}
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
        onanswer={(isConfirmed) => sync.answer(isConfirmed)}
      />
    {/key}
  {/if}
</section>

<style>
  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
    padding: var(--c);
    border: var(--outline);
    border-radius: var(--r);
    font-size: var(--sm);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
  }
  p {
    overflow-wrap: anywhere;
  }
  .about {
    flex: 1 1 50%;
  }
  /* The backend's own text can have lines. */
  .lines {
    white-space: pre-line;
  }
</style>
