<!--
  The Changes view of the Git page: the changed files, the chosen one line by line,
  and the commit box. Discard and stash (#112) get their buttons later.
-->
<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import ErrorPanel from "../../components/ErrorPanel.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import type { PlaceProps } from "../frame/places";
  import { Changes } from "./changes.svelte";
  import CommitForm from "./CommitForm.svelte";
  import FileDiff from "./FileDiff.svelte";
  import FileList from "./FileList.svelte";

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

  function hasNoFocus(): boolean {
    const now = document.activeElement;
    return !now || now === document.body || !now.isConnected;
  }

  /** Tries again, and then puts the focus in the view if the button has gone. */
  async function retry() {
    await changes.retry();
    await tick();
    if (hasNoFocus()) view?.focus();
  }

  // After a press the same button can mean something else, such as Unstage, or the
  // next part. So the rest of a double click and Enter held down do nothing.
  function dropRepeat(event: MouseEvent | KeyboardEvent) {
    const isRepeat = event instanceof KeyboardEvent ? event.key === "Enter" && event.repeat : event.detail > 1;
    if (!isRepeat || !(event.target instanceof Element && event.target.closest("button"))) return;
    event.preventDefault();
    event.stopPropagation();
  }

  // Staging takes away the line or button that was used. The focus then goes to
  // the line that is in its place, so that the next one can follow by keyboard.
  $effect.pre(() => {
    void [changes.look, changes.file];
    const focused = document.activeElement;
    if (!(focused instanceof HTMLElement) || !view?.contains(focused)) return;
    const area = focused.closest<HTMLElement>("[data-side]")?.dataset.side;
    const at = linesIn(focused.closest("[data-side]")).indexOf(focused);
    void tick().then(() => {
      if (!hasNoFocus()) return;
      if (focused.isConnected) return focused.focus();
      const side = area && view?.querySelector<HTMLElement>(`[data-side="${area}"]`);
      const lines = at < 0 ? [] : linesIn(side || null);
      (lines[Math.min(at, lines.length - 1)] ?? (side || view))?.focus();
    });
  });
</script>

<!-- Files are changed in other programs too. -->
<svelte:window onfocus={() => changes.refresh()} />

{#if !changes.look && changes.problem}
  <ErrorPanel level={1} title="The changes can't be read" reason={visible(changes.problem)}>
    <Button onclick={retry}>Try again</Button>
  </ErrorPanel>
{:else if !changes.look}
  <Spinner>Reading the changes…</Spinner>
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
    <h1>Changes</h1>
    {#if changes.problem}
      <ErrorPanel title="What you see may be out of date" reason={visible(changes.problem)}>
        <Button onclick={retry}>Try again</Button>
      </ErrorPanel>
    {/if}
    <FileList {changes} look={changes.look} />
    <FileDiff {changes} />
    <CommitForm {changes} box={changes.box} look={changes.look} />
    <p role="status" class="heard">{changes.opened}</p>
    <!-- Stays in view at the bottom, since the button it answers can be anywhere
         in a long page. Last, so that it is drawn over the lines. -->
    <div class={["said", { filled: news || changes.refusals.length > 0 }]}>
      <p role="status">{news}</p>
      {#if changes.refusals.length > 0}
        <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(changes.refusals.join("\n"))}</p>
      {/if}
    </div>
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
  p {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
</style>
