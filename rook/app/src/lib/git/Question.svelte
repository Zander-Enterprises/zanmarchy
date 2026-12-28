<!--
  The dialog of every question on the Git page, of deleting a chat, and of
  Disconnect and removing a hub app in Settings. It starts on the safe choice, and
  Escape means the same. Make a new one for each question. It is no approval card
  of an engine.
-->
<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import { visible } from "../chat/text";
  import Button, { type ButtonForm } from "../components/Button.svelte";
  import Spinner from "../components/Spinner.svelte";
  import { followChats, warningFor } from "./atWork.svelte";

  interface Props {
    title: string;
    /** The repository a yes changes. The question then warns while a model works there. */
    repository?: string;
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
    repository,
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
  let warning = $state("");
  /** A yes is waiting for another look at the chats. */
  let isLooking = false;

  async function lookAtChats(): Promise<string> {
    warning = repository ? await warningFor(repository) : "";
    return warning;
  }

  onMount(() => {
    dialog.showModal();
    toSafe();
    if (!repository) return;
    void lookAtChats();
    return followChats(() => void lookAtChats());
  });

  /**
   * Looks again at the moment of the yes. False if the owner has not seen the
   * warning that holds now, or has cancelled meanwhile: the yes doesn't count.
   */
  async function stillHolds(): Promise<boolean> {
    isLooking = true;
    const wasWarned = warning !== "";
    const holdsNow = await lookAtChats();
    isLooking = false;
    // Gone from the page, or closed, is a no.
    return !!dialog?.open && (wasWarned || holdsNow === "");
  }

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

  /** Focuses the safe choice, for a new question or one that now says something else. */
  export function toSafe() {
    // So Enter on it confirms nothing.
    safePlace.querySelector("button")?.focus({ preventScroll: true });
    // A long question is read from its top, not from the buttons under it.
    dialog.scrollTop = 0;
  }

  /** Not while the yes is on its way: it would count after a "Cancel". */
  function cancel() {
    if (!isBusy) answer(false);
  }

  async function confirm() {
    if (isBusy || isLooking) return;
    if (repository && !(await stillHolds())) return;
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
      {#if repository}
        <!-- There before its words, so that a screen reader is told when they come and go. -->
        <p class="warning" role="status">
          {#if warning}<span aria-hidden="true">{"! "}</span>{visible(warning)}{/if}
        </p>
      {/if}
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
    /* In a small window a margin stays at both sides. */
    max-width: min(var(--page), 100% - 2 * var(--d));
    padding: var(--d);
    border: var(--line);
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
  .warning {
    font-weight: var(--strong-weight);
  }
  /* Takes no room while there is nothing to warn of. */
  .warning:empty {
    position: absolute;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
