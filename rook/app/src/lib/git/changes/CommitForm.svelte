<!--
  Title, description and the button that commits what is staged, with the branch and
  the name it goes under. Stop stands beside Commit, so a double click on Commit
  can't stop it. The last commit, to amend or undo (#111), gets its place below.
-->
<script lang="ts">
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import type { Changes } from "./changes.svelte";
  import type { CommitBox } from "./commit.svelte";
  import type { Look } from "./protocol";
  import { branchOf, nameOf, personOf, toCommitWords, whyNoCommit } from "./words";

  let { changes, box, look }: { changes: Changes; box: CommitBox; look: Look } = $props();

  const id = $props.id();
  let title: HTMLInputElement;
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
  /** The first line says what went wrong, and the rest what hooks and Git wrote. */
  const failure = $derived.by(() => {
    const [first = "", ...rest] = box.failure.split("\n");
    return { first, output: rest.join("\n").trimEnd() };
  });

  // The commit can end while Stop has the focus. Before Stop is taken away.
  $effect.pre(() => {
    if (!box.isRunning && stop?.contains(document.activeElement)) title.focus();
  });

  function commit() {
    if (why || box.isRunning) return;
    void changes.commit();
    // The button is turned off now.
    title.focus();
  }

  function hasLooked() {
    box.stagedElsewhere = 0;
    // The button goes away now.
    title.focus();
  }

  function pressed(event: KeyboardEvent) {
    if (event.key !== "Enter" || !event.ctrlKey) return;
    // This Enter picks an input method's word; see Composer.svelte.
    if (event.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    if (!event.repeat) commit();
  }
</script>

<section aria-label="Commit">
  <label>
    <span>Title</span>
    <input
      type="text"
      autocomplete="off"
      bind:this={title}
      bind:value={box.title}
      readonly={box.isRunning}
      aria-describedby={whyId}
      onkeydown={pressed}
    />
  </label>
  <label>
    <span>Description (optional)</span>
    <textarea
      bind:value={box.description}
      readonly={box.isRunning}
      aria-describedby={whyId}
      onkeydown={pressed}
    ></textarea>
  </label>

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
    {#if box.isRunning}
      <span bind:this={stop}><Button describedBy="{id}-stop" onclick={() => box.stop()}>Stop</Button></span>
    {/if}
  </div>
  {#if box.isRunning}
    <p id="{id}-stop">
      A hook that is stopped can leave files where it has moved them. Look at your files after a stop.
    </p>
  {:else if why}
    <p id={whyId} class="why">{visible(why)}</p>
  {/if}

  <p role="status" class="done">
    {#if box.isStopping}Stopping…{:else if box.isRunning}Committing…{:else}{box.done}{/if}
  </p>
  {#if box.failure}
    <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(failure.first)}</p>
    {#if failure.output}
      <!-- Focusable, so that the keyboard can scroll it. -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div class="output" role="group" aria-label="What Git and the hooks wrote" tabindex="0">
        <code>{visible(failure.output)}</code>
      </div>
    {/if}
  {/if}
</section>

<style>
  section,
  label {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
    font-size: var(--sm);
  }
  section {
    padding: var(--c);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--surface);
  }
  input,
  textarea {
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  textarea {
    height: var(--field-height);
    max-height: var(--field-limit);
    resize: vertical;
  }
  [readonly] {
    border-style: dotted;
    color: var(--secondary);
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
  .output {
    max-height: var(--field-limit);
    padding: var(--b);
    overflow-y: auto;
    border: var(--line);
    border-radius: var(--r);
  }
</style>
