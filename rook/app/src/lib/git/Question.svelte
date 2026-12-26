<!--
  The dialog of every question on the Git page, of deleting a chat, and of
  Disconnect and removing a hub app in Settings. It starts on the safe choice, and
  Escape means the same. Make a new one for each question. It is no approval card
  of an engine.
-->
<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import Button, { type ButtonForm } from "../components/Button.svelte";
  import Spinner from "../components/Spinner.svelte";

  interface Props {
    title: string;
    /** What a yes does, on its button. Null while there is nothing to say yes to. */
    yes: string | null;
    /** The safe choice. */
    no?: string;
    form?: ButtonForm;
    /** False where a wrong yes loses work: Enter then never gives it. */
    byEnter?: boolean;
    /** Has to be done before a yes counts. False keeps the question open. */
    prepare?: () => Promise<boolean>;
    /** Shown meanwhile. */
    waiting?: string;
    /** A third choice that loses nothing, between the two. */
    also?: string;
    onalso?: () => void;
    onanswer: (isConfirmed: boolean) => void;
    /** The facts, read out with the title. */
    children: Snippet;
    /** What went wrong with `prepare`. */
    problem?: Snippet;
  }

  let {
    title,
    yes,
    no = "Cancel",
    form,
    byEnter = true,
    prepare,
    waiting = "",
    also,
    onalso,
    onanswer,
    children,
    problem,
  }: Props = $props();

  const id = $props.id();
  let dialog: HTMLDialogElement;
  let safePlace: HTMLElement;
  let isBusy = $state(false);

  onMount(() => {
    dialog.showModal();
    // So Enter on a new question confirms nothing.
    safePlace.querySelector("button")?.focus({ preventScroll: true });
    // A long question is read from its top, not from the buttons under it.
    dialog.scrollTop = 0;
  });

  /** Closed first, which gives the focus back to what opened it. */
  function answer(isConfirmed: boolean) {
    dialog.close();
    onanswer(isConfirmed);
  }

  function chooseAlso() {
    if (isBusy) return;
    dialog.close();
    onalso?.();
  }

  /** Not while the yes is on its way: it would count after a "Cancel". */
  function cancel() {
    if (!isBusy) answer(false);
  }

  async function confirm() {
    if (isBusy) return;
    if (!prepare) return answer(true);
    isBusy = true;
    const isReady = await prepare();
    isBusy = false;
    if (isReady) answer(true);
  }

  /** Enter on the yes button clicks nothing where `byEnter` is off. */
  function pressedYes(event: KeyboardEvent) {
    if (!byEnter && event.key === "Enter") event.preventDefault();
  }

  /** Stops here, so that it closes nothing behind the question. */
  function pressed(event: KeyboardEvent) {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    cancel();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<dialog
  bind:this={dialog}
  aria-labelledby="{id}-title"
  aria-describedby="{id}-facts"
  onkeydown={pressed}
  oncancel={(event) => {
    event.preventDefault();
    cancel();
  }}
>
  <div class="parts">
    <h2 id="{id}-title">{title}</h2>
    <div class="parts" id="{id}-facts">
      {@render children()}
      {#if !byEnter && yes}<p>Enter does not confirm this: press Space on the button, or click it.</p>{/if}
    </div>
    {#if isBusy}<Spinner>{waiting}</Spinner>{/if}
    {@render problem?.()}
    <div class="row">
      <div bind:this={safePlace}><Button onclick={cancel}>{no}</Button></div>
      {#if also}<Button onclick={chooseAlso}>{also}</Button>{/if}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      {#if yes}<div onkeydown={pressedYes}><Button {form} onclick={confirm}>{yes}</Button></div>{/if}
    </div>
  </div>
</dialog>

<style>
  dialog {
    max-width: var(--page);
    padding: var(--d);
    border: var(--outline);
    border-radius: var(--lg);
    background: var(--surface);
    color: inherit;
    overflow-wrap: anywhere;
  }
  dialog::backdrop {
    background: var(--veil);
  }
  .parts {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--c);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
