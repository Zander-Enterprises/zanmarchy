<!--
  The last commit, with Amend and Undo, or why they are off. Both ask first. What
  runs shows in the commit box above, and so does its end, but an amend that was
  not done is told here, in its form.
-->
<script lang="ts">
  import { tick } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import { atCtrlEnter } from "../focus";
  import Reason from "../Reason.svelte";
  import ConfirmQuestion from "../sync/ConfirmQuestion.svelte";
  import type { Question } from "../sync/protocol";
  import type { Changes } from "./changes.svelte";
  import type { CommitBox } from "./commit.svelte";
  import Failure from "./Failure.svelte";
  import MessageFields from "./MessageFields.svelte";
  import type { LastCommit, Look } from "./protocol";
  import { files, shortId } from "./words";

  let { changes, box, look }: { changes: Changes; box: CommitBox; look: Look } = $props();

  const id = $props.id();
  let section = $state<HTMLElement>();
  let titleField = $state<HTMLInputElement>();
  let isAsking = false;
  /** The question on the page, with the look it was asked about. */
  let asked = $state.raw<{ what: "amend" | "undo"; look: number; last: LastCommit; question: Question } | null>(null);

  const last = $derived(look.last);
  const why = $derived(last?.off ?? "");
  const whyNoAmend = $derived(last?.amend_off ?? "");
  const staged = $derived(look.to_commit?.files ?? 0);
  const adds = $derived(
    staged > 0
      ? `${files(staged)} staged: amending adds what is staged to the commit.`
      : "Nothing is staged, so only what you changed in the message goes in.",
  );
  /** Why the button that ends the form is off. */
  const whyNotYet = $derived(whyNoAmend || (box.amending?.title.trim() ? "" : "A commit needs a title."));
  /** Where that is written. */
  const whyNotYetId = $derived(whyNoAmend ? `${id}-why` : whyNotYet ? `${id}-title` : undefined);

  async function begin() {
    if (!last) return;
    box.amending = { commit: last.commit, title: last.title, description: last.description };
    await tick();
    titleField?.focus();
  }

  /** Back to the two buttons: on the first, or on the section while that one is off. */
  async function leave() {
    box.stopAmending();
    await tick();
    // The first of the two.
    const amend = section?.querySelector<HTMLButtonElement>("button.ghost");
    (amend?.disabled ? section : amend)?.focus();
  }

  async function ask(what: "amend" | "undo") {
    // A second press would replace the question that the first one brings.
    if (!last || isAsking || box.isRunning) return;
    isAsking = true;
    const shown = { what, look: look.number, last };
    const form = box.amending;
    const question = await box.ask(shown.look, what);
    isAsking = false;
    if (!question) await changes.again();
    // Only if the amend form was not closed, or opened, while the question came.
    else if (box.amending === form) asked = { ...shown, question };
  }

  function answer(isConfirmed: boolean) {
    const yes = asked;
    asked = null;
    if (!yes || !isConfirmed) return;
    // The buttons are turned off now.
    section?.focus();
    if (yes.what === "amend") void changes.amend(yes.look, yes.question.token, yes.last);
    else void changes.undo(yes.look, yes.question.token, yes.last);
  }

  function pressed(event: KeyboardEvent) {
    atCtrlEnter(event, () => {
      if (!whyNotYet) void ask("amend");
    });
  }
</script>

{#if last}
  <section aria-label="Last commit" tabindex="-1" bind:this={section}>
    <div class="row one">
      <p class="named" title="{visible(last.title)} ({shortId(last.commit)})">
        <span class="sr-only">{"Last commit: "}</span>{visible(last.title)} <code>{shortId(last.commit)}</code>
      </p>
      {#if !box.amending}
        <Button
          form="ghost"
          disabled={whyNoAmend !== "" || box.isRunning}
          describedBy={whyNoAmend ? `${id}-why` : `${id}-what`}
          onclick={begin}>Amend</Button
        >
        <Button
          form="ghost"
          disabled={why !== "" || box.isRunning}
          describedBy={why ? `${id}-why` : `${id}-what`}
          onclick={() => ask("undo")}>Undo</Button
        >
      {/if}
    </div>
    {#if why || whyNoAmend}
      <Reason
        id="{id}-why"
        text={why ? visible(why) : `Amend is off: ${visible(whyNoAmend)}`}
        label={why ? "Why Amend and Undo are off" : "Why Amend is off"}
      />
    {/if}

    {#if box.amending}
      <p role="status">
        {#if box.amending.commit !== last.commit}
          <span aria-hidden="true">{"! "}</span>The last commit has changed since you began writing. Your text is kept:
          check that it still fits.
        {/if}
      </p>
      <MessageFields
        titleLabel="New title"
        descriptionLabel="New description (optional)"
        titleHint="New summary (required)"
        descriptionHint="New description"
        bind:title={box.amending.title}
        bind:description={box.amending.description}
        bind:field={titleField}
        readonly={box.isRunning}
        describedBy={whyNotYetId}
        onkeydown={pressed}
      />
      <p id="{id}-adds">{adds}</p>
      {#if whyNotYet && !whyNoAmend}<p id="{id}-title">{whyNotYet}</p>{/if}
      <div class="row">
        <Button
          form="primary"
          disabled={whyNotYet !== "" || box.isRunning}
          describedBy={whyNotYetId ?? `${id}-adds`}
          onclick={() => ask("amend")}>Amend commit</Button
        >
        <Button disabled={box.isRunning} onclick={leave}>Keep the commit</Button>
      </div>
      <Failure failure={box.isAmendFailure ? box.failure : ""} />
    {:else if !why}
      <p id="{id}-what" class="sr-only">
        Amend replaces it with a corrected commit. Undo removes it, keeps your files, and leaves its changes staged.
      </p>
    {/if}
  </section>
{/if}

{#if asked}
  <!-- Its own for each question, so that it starts on Cancel. -->
  {#key asked}
    <ConfirmQuestion
      title={asked.what === "amend" ? "Amend the last commit?" : "Undo the last commit?"}
      yes={asked.what === "amend" ? "Yes, amend" : "Yes, undo"}
      form="primary"
      repository={changes.repository}
      question={{ ...asked.question, isAgain: false }}
      onanswer={answer}
    />
  {/key}
{/if}

<style>
  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
    padding: var(--a) var(--b) var(--a) var(--c);
    border-top: var(--line);
    font-size: var(--xs);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
  .one {
    flex-wrap: nowrap;
    align-items: center;
    gap: var(--a);
  }
  .named {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    color: var(--secondary);
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  p {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  /* Takes no room, but is there, so that a screen reader hears what comes into it. */
  p:empty {
    position: absolute;
  }
</style>
