<!--
  Title, description and the button that commits what is staged, with the branch and
  the name it goes under. Stop stands beside Commit, so a double click on Commit
  can't stop it. How an amend or undo of the last commit goes is told here too, but
  not why an amend failed: its form does that.
-->
<script lang="ts">
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import { mark } from "../../components/icons";
  import { atCtrlEnter } from "../focus";
  import type { Changes } from "./changes.svelte";
  import type { CommitBox } from "./commit.svelte";
  import Failure from "./Failure.svelte";
  import MessageFields from "./MessageFields.svelte";
  import type { Look } from "./protocol";
  import { branchOf, nameOf, NO_TITLE, personOf, stagednessOf, toCommitWords, whyNoCommit } from "./words";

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
  /** The ordinary reasons, which the empty list and fields show by themselves. */
  const isPlain = $derived(
    look.to_commit !== null && (look.status.total === 0 || look.to_commit.files === 0 || why === NO_TITLE),
  );
  const holds = $derived(toCommitWords(look));
  /** Whether everything that changed goes into the commit. */
  const isAllStaged = $derived(
    look.status.total === look.status.changes.length &&
      look.status.changes.every((change) => stagednessOf(change) === "fully"),
  );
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
  <div class="message">
    <!-- Decoration: whose commit it is stands below. -->
    <svg viewBox="0 0 32 32" aria-hidden="true" fill="currentColor"><path d={mark} /></svg>
    <MessageFields
      titleLabel="Title"
      descriptionLabel="Description (optional)"
      titleHint="Summary (required)"
      descriptionHint="Description"
      bind:title={box.title}
      bind:description={box.description}
      bind:field={titleField}
      readonly={box.isRunning}
      describedBy={whyId}
      onkeydown={pressed}
    />
  </div>

  {#if author}
    <p class="note">As {author}{committer === author ? "" : `, committed by ${committer}`}</p>
  {/if}
  {#if !branch}
    <p>
      <span aria-hidden="true">{"! "}</span>You are on no branch. Git can lose a commit made here once you go to a branch.
    </p>
  {:else if look.on_default_branch}
    <p class="sr-only">{nameOf(branch)} is the default branch here. You may commit to it directly.</p>
  {/if}

  <!-- On the page only when the commit would leave something out. -->
  {#if holds}<p id="{id}-holds" class={isAllStaged ? "sr-only" : "note"}>{holds}</p>{/if}
  <p id="{id}-elsewhere" role="status">
    {#if isStagedElsewhere}
      <span aria-hidden="true">{"! "}</span>What is staged was changed{again}, probably by another program. Look at the
      staged files before you commit.
    {/if}
  </p>
  {#if isStagedElsewhere}
    <div class="row"><Button describedBy="{id}-elsewhere" onclick={hasLooked}>I have looked</Button></div>
  {/if}
  <!-- What the commit would hold and in whose name, for the pointer. -->
  <div class="row go" title={[visible(why), holds, author && `As ${author}`].filter(Boolean).join("\n")}>
    <Button form="primary" disabled={why !== "" || box.isRunning} describedBy={beforeCommit || undefined} onclick={commit}
      >{branch ? `Commit to ${nameOf(branch)}` : "Commit to no branch"}</Button
    >
    {#if canStop}
      <span bind:this={stop}><Button describedBy="{id}-stop" onclick={() => box.stop()}>Stop</Button></span>
    {/if}
  </div>
  {#if canStop}
    <p id="{id}-stop" class="note">
      A hook that is stopped can leave files where it has moved them. Look at your files after a stop.
    </p>
  {:else if why}
    <p id={whyId} class={["why", { "sr-only": isPlain }]}>{visible(why)}</p>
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
    border-top: var(--line);
    font-size: var(--sm);
  }
  /* The avatar beside the summary; the description has the whole width. */
  .message {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: var(--b);
    align-items: center;
  }
  .message > :global(label:last-of-type) {
    grid-column: 1 / -1;
  }
  svg {
    width: var(--git-avatar);
    height: var(--git-avatar);
    padding: var(--a);
    border: var(--line);
    border-radius: var(--pill);
  }
  .go > :global(button) {
    flex: 1;
    width: auto;
  }
  .note,
  .why,
  .done {
    color: var(--secondary);
    font-size: var(--xs);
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
