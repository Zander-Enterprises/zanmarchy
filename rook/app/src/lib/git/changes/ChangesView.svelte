<!--
  The Changes view of the Git page: the changed files, the chosen one line by line,
  the commit box, the last commit and the stashes.
-->
<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import { dropRepeat, hasNoFocus } from "../focus";
  import type { PlaceProps } from "../frame/places";
  import { Changes } from "./changes.svelte";
  import CommitForm from "./CommitForm.svelte";
  import DiscardQuestion from "./DiscardQuestion.svelte";
  import FileDiff from "./FileDiff.svelte";
  import FileList from "./FileList.svelte";
  import LastCommit from "./LastCommit.svelte";
  import Leftovers from "./Leftovers.svelte";
  import Stashes from "../stash/Stashes.svelte";

  let { id }: PlaceProps = $props();

  // `id` never changes in a view's life.
  const changes = untrack(() => new Changes(id));
  let view = $state<HTMLElement>();
  const news = $derived([changes.news, changes.unmarked].filter(Boolean).join("\n"));

  onMount(() => {
    void changes.open();
    return () => changes.close();
  });

  const linesIn = (side: Element | null | undefined) => [...(side?.querySelectorAll<HTMLElement>("[data-line]") ?? [])];

  /** Tries again, and then puts the focus in the view if the button has gone. */
  async function retry() {
    await changes.retry();
    await tick();
    if (hasNoFocus()) view?.focus();
  }

  const namesIn = () => [...(view?.querySelectorAll<HTMLElement>("li > button.file") ?? [])];

  // Staging and discarding take away the line, button or file that was used. The
  // focus then goes to what is in its place, so that the next one can follow by keyboard.
  $effect.pre(() => {
    void [changes.look, changes.file];
    const focused = document.activeElement;
    if (!(focused instanceof HTMLElement) || !view?.contains(focused)) return;
    const area = focused.closest<HTMLElement>("[data-side]")?.dataset.side;
    const at = linesIn(focused.closest("[data-side]")).indexOf(focused);
    const row = namesIn().findIndex((name) => name.parentElement === focused.closest("li"));
    void tick().then(() => {
      if (!hasNoFocus()) return;
      if (focused.isConnected) return focused.focus();
      const side = area && view?.querySelector<HTMLElement>(`[data-side="${area}"]`);
      const lines = at < 0 ? [] : linesIn(side || null);
      const names = row < 0 ? [] : namesIn();
      (lines[Math.min(at, lines.length - 1)] ?? names[Math.min(row, names.length - 1)] ?? (side || view))?.focus();
    });
  });
</script>

<!-- Files are changed in other programs too. -->
<svelte:window onfocus={() => changes.refresh()} />

{#if !changes.look && changes.problem}
  <div class="git-waiting">
    <ErrorPanel level={1} title="The changes can't be read" reason={visible(changes.problem)}>
      <Button onclick={retry}>Try again</Button>
    </ErrorPanel>
  </div>
{:else if !changes.look}
  <div class="git-waiting"><Spinner>Reading the changes…</Spinner></div>
{:else}
  <div
    class="view"
    bind:this={view}
    tabindex="-1"
    role="group"
    aria-label="Changes"
    onclickcapture={dropRepeat}
    onkeydowncapture={dropRepeat}
  >
    <h1 class="sr-only">Changes</h1>
    <div class="problem">
      {#if changes.problem}
        <ErrorPanel title="What you see may be out of date" reason={visible(changes.problem)}>
          <Button onclick={retry}>Try again</Button>
        </ErrorPanel>
      {/if}
    </div>
    <div class="files">
      <Leftovers {changes} />
      <FileList {changes} look={changes.look} />
      <Stashes {changes} />
    </div>
    <div class="diff"><FileDiff {changes} total={changes.look.status.total} /></div>
    <div class="commit"><CommitForm {changes} box={changes.box} look={changes.look} /></div>
    <div class="last"><LastCommit {changes} box={changes.box} look={changes.look} /></div>
    <p role="status" class="sr-only">{changes.opened}</p>
    <!-- Under the diff, where what a box or button did is seen. -->
    <div class={["said", { filled: news || changes.refusals.length > 0 }]}>
      <p role="status">{news}</p>
      {#if changes.refusals.length > 0}
        <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(changes.refusals.join("\n"))}</p>
      {/if}
    </div>
  </div>
{/if}

{#if changes.discard}
  <!-- Its own for each question, so that it starts on Cancel. -->
  {#key changes.discard.question.token}
    <DiscardQuestion
      asked={changes.discard}
      repository={id}
      onanswer={(isConfirmed) => changes.answerDiscard(isConfirmed)}
    />
  {/key}
{/if}

<style>
  /* The list and the commit box on the left, under the tabs; the diff on the right. */
  .view {
    position: relative;
    display: grid;
    grid-template-columns: var(--git-side) minmax(0, 1fr);
    /* The list keeps its room; the commit box and the last commit give way and scroll. */
    grid-template-rows: var(--git-tabs) auto minmax(var(--git-files-least), 1fr) minmax(0, auto) minmax(0, auto);
    height: 100%;
    min-height: 0;
    overflow: clip;
  }
  .view > :global(:is(.problem, .files, .commit, .last)) {
    grid-column: 1;
    min-width: 0;
    border-right: var(--line);
  }
  .problem {
    grid-row: 2;
  }
  .files {
    grid-row: 3;
    display: flex;
    flex-direction: column;
    min-height: 0;
    /* In a low window the files and the stashes scroll together. */
    overflow-y: auto;
  }
  .commit {
    grid-row: 4;
  }
  .last {
    grid-row: 5;
  }
  /* A long failure or the amend form scrolls in its own place. */
  .commit,
  .last {
    min-height: 0;
    max-height: calc(var(--window) * 0.45);
    overflow-y: auto;
  }
  .diff {
    display: flex;
    flex-direction: column;
    grid-column: 2;
    grid-row: 1 / 5;
    min-width: 0;
    min-height: 0;
    overflow: clip;
  }
  .said {
    grid-column: 2;
    grid-row: 5;
    align-self: end;
    max-height: var(--field-limit);
    overflow-y: auto;
    font-size: var(--xs);
  }
  .filled {
    padding: var(--a) var(--c);
    border-top: var(--line);
  }
  p {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
</style>
