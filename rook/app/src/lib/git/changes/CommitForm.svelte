<!--
  Title, description and the button that commits what is staged, with the branch and
  the name it goes under. Stop stands beside Commit, so a double click on Commit
  can't stop it. How an amend or undo of the last commit goes is told here too, but
  not why an amend failed: its form does that.
-->
<script lang="ts">
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import { atCtrlEnter } from "../focus";
  import type { Changes } from "./changes.svelte";
  import type { CommitBox } from "./commit.svelte";
  import Failure from "./Failure.svelte";
  import MessageFields from "./MessageFields.svelte";
  import type { Look } from "./protocol";
  import { branchOf, nameOf, personOf, toCommitWords, whyNoCommit } from "./words";

  let { changes, box, look }: { changes: Changes; box: CommitBox; look: Look } = $props();

  const id = $props.id();
  let titleField = $state<HTMLInputElement>();
  let stop = $state<HTMLElement>();

  const branch = $derived(branchOf(look));
  const people = $derived(look.to_commit);
  const author = $derived(people && personOf(people.author));
  const committer = $derived(people && personOf(people.committer));
  /** Why the button is off. While a commit runs, the text beside Stop says so. */
  const why = $derived(box.isRunning ? "" : whyNoCommit(look, box.title));
  const whyId = $derived(why ? `${id}-why` : undefined);
  const holds = $derived(toCommitWords(look));
  /** Only of interest while there is something to commit. */
  const isStagedElsewhere = $derived(box.stagedElsewhere > 0 && holds !== "");
  const again = $derived(box.stagedElsewhere > 1 ? ` again, ${box.stagedElsewhere} times in all` : "");
  /** All to know before pressing Commit. */
  const beforeCommit = $derived(
    [whyId, holds && `${id}-holds`, isStagedElsewhere && `${id}-elsewhere`].filter(Boolean).join(" "),
  );
  /** An amend's form tells its failure, unless it is closed or there is no last commit now. */
  const failure = $derived(box.isAmendFailure && box.amending && look.last ? "" : box.failure);

  const canStop = $derived(box.isRunning && box.canStop);

  // The commit can end while Stop has the focus. Before Stop is taken away.
  $effect.pre(() => {
    if (!box.isRunning && stop?.contains(document.activeElement)) titleField?.focus();
  });

  function commit() {
    if (why || box.isRunning) return;
    void changes.commit();
    // The button is turned off now.
    titleField?.focus();
  }

  function hasLooked() {
    box.stagedElsewhere = 0;
    // The button goes away now.
    titleField?.focus();
  }

  const pressed = (event: KeyboardEvent) => atCtrlEnter(event, commit);
</script>

<section aria-label="Commit">
  <MessageFields
    titleLabel="Title"
    descriptionLabel="Description (optional)"
    bind:title={box.title}
    bind:description={box.description}
    bind:field={titleField}
    readonly={box.isRunning}
    describedBy={whyId}
    onkeydown={pressed}
  />

  {#if author}
    <p>As {author}{committer === author ? "" : `, committed by ${committer}`}</p>
  {/if}
  {#if !branch}
    <p>
      <span aria-hidden="true">{"! "}</span>You are on no branch. Git can lose a commit made here once you go to a branch.
    </p>
  {:else if look.on_default_branch}
    <p>{nameOf(branch)} is the default branch here. You may commit to it directly.</p>
  {/if}

  {#if holds}<p id="{id}-holds">{holds}</p>{/if}
  <p id="{id}-elsewhere" role="status">
    {#if isStagedElsewhere}
      <span aria-hidden="true">{"! "}</span>What is staged was changed{again}, probably by another program. Look at the
      staged files before you commit.
    {/if}
  </p>
  {#if isStagedElsewhere}
    <div class="row"><Button describedBy="{id}-elsewhere" onclick={hasLooked}>I have looked</Button></div>
  {/if}
  <div class="row">
    <Button form="primary" disabled={why !== "" || box.isRunning} describedBy={beforeCommit || undefined} onclick={commit}
      >{branch ? `Commit to ${nameOf(branch)}` : "Commit to no branch"}</Button
    >
    {#if canStop}
      <span bind:this={stop}><Button describedBy="{id}-stop" onclick={() => box.stop()}>Stop</Button></span>
    {/if}
  </div>
  {#if canStop}
    <p id="{id}-stop">
      A hook that is stopped can leave files where it has moved them. Look at your files after a stop.
    </p>
  {:else if why}
    <p id={whyId} class="why">{visible(why)}</p>
  {/if}

  <p role="status" class="done">
    {#if box.isStopping}Stopping…{:else if box.isRunning}{box.doing}{:else}{box.done}{/if}
  </p>
  <Failure {failure} />
</section>

<style>
  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
    padding: var(--c);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--surface);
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
  .why,
  .done {
    white-space: pre-wrap;
  }
  /* Takes no room, but is there, so that a screen reader hears what comes into it. */
  p:empty {
    position: absolute;
  }
</style>
