<!--
  The approval card: what one tool call will do, and the owner's answer to it. It
  is no dialog and never takes the focus, so what the owner types while it
  appears stays in the text box. Keys and focus: ../shell/interaction.md.
-->
<script lang="ts">
  import { untrack } from "svelte";
  import Apart from "../chat/Apart.svelte";
  import Button from "../components/Button.svelte";
  import type { Conversation } from "../chat/conversation.svelte";
  import type { Card, CardFile, Decision } from "../chat/protocol";
  import { visible, visibleLine } from "../chat/text";
  import { dropRepeat } from "../git/focus";

  interface Props {
    conversation: Conversation;
    /** Moves focus to the text box, when the control that has it goes away. */
    toTextBox: () => void;
  }

  let { conversation, toTextBox }: Props = $props();

  /** How long a new card takes no yes: a press already on its way would meet it. */
  const HOLD = 1000;
  const WHAT: Record<CardFile["kind"], string> = {
    file: "A file.",
    folder: "A folder: its list of files is read.",
    missing: "Nothing is there now.",
  };
  const ASKS: Record<CardFile["kind"], string> = {
    file: "Rook asks to read a file",
    folder: "Rook asks to read a folder",
    missing: "Rook asks to read a path where nothing is",
  };

  const id = $props.id();
  const card = $derived(conversation.card);
  const number = $derived(card?.number);
  // What a yes to a read leaves as it was.
  const after = $derived(
    conversation.mode === "ask_always"
      ? "The next one asks again."
      : "Reads here mostly don't ask. This one asks because something it names may hold a sign-in or personal data, or has a second name.",
  );
  let region = $state<HTMLElement>();
  let isNew = $state(true);

  // Before the card is taken away or replaced, so that the focus isn't lost, and
  // so that the next card's buttons don't get it.
  $effect.pre(() => {
    void number;
    untrack(() => {
      if (region?.contains(document.activeElement)) toTextBox();
    });
  });

  $effect.pre(() => {
    if (number === undefined) return;
    isNew = true;
    const timer = setTimeout(() => (isNew = false), HOLD);
    return () => clearTimeout(timer);
  });

  function titleOf({ action, files }: Card): string {
    if (action !== "read") return "Rook asks to use a tool";
    return ASKS[files[0]?.kind ?? "missing"];
  }

  /** What a yes lets happen besides the call. It is said beside the buttons,
   * since the list itself may be scrolled out of sight. */
  function readAlong(count: number): string {
    if (count === 0) return "";
    const files = count === 1 ? "file" : `${count} files`;
    return `, and read the ${files} listed with it`;
  }

  function answer(decision: Decision) {
    void conversation.decide(decision);
    toTextBox();
  }
</script>

{#snippet path(text: string)}
  <code dir="ltr"><Apart text={visibleLine(text)} between={/(\/)/} /></code>
{/snippet}

{#if card}
  <!-- New elements for each card, so nothing pressed on one reaches the next. -->
  {#key card.number}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div
      class="card"
      role="group"
      aria-labelledby="{id}-title"
      bind:this={region}
      onclickcapture={dropRepeat}
      onkeydowncapture={dropRepeat}
    >
      <h2 id="{id}-title">{titleOf(card)}</h2>
      <!-- Focusable, so that the keyboard can scroll it. -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div class="asked" role="group" aria-label="What it asks for" tabindex="0">
        <ul>
          {#each card.files as file, index (index)}
            <li>
              {@render path(file.path)} <span class="note">{WHAT[file.kind]}</span>
            </li>
          {/each}
        </ul>
        {#if card.also.length}
          <p id="{id}-also">With it, the engine also reads:</p>
          <ul aria-labelledby="{id}-also">
            {#each card.also as file, index (index)}
              <li>{@render path(file)}</li>
            {/each}
          </ul>
        {/if}
        <p>Tool <code dir="auto">{visibleLine(card.tool)}</code>, called with:</p>
        <code class="input" dir="ltr"
          ><Apart text={visible(JSON.stringify(card.input, null, 2) ?? "")} between={/(["\/\n])/} /></code
        >
      </div>
      <p id="{id}-effect">
        {#if card.action === "read"}
          Allowing lets this one call run{readAlong(card.also.length)}. {after}
        {:else if card.action === "search"}
          A search only reads: it changes and runs nothing. It can't be allowed here yet.
          {#if conversation.mode === "read_in_folder"}
            This one asks because a file it would go through may hold a sign-in or personal data, or has a
            second name, so a narrower search may run.
          {/if}
        {:else}
          Rook can't show yet what this would change or run, so it can't be allowed here.
        {/if}
      </p>
      <!-- Refuse is last, so that Shift+Tab from the text box reaches it first. -->
      <div class="row">
        {#if card.action === "read"}
          <Button describedBy="{id}-effect" disabled={isNew} onclick={() => answer("approve")}>Allow this once</Button>
        {/if}
        <Button form="primary" describedBy="{id}-title" onclick={() => answer("deny")}>Refuse</Button>
      </div>
    </div>
  {/key}
{/if}

<style>
  .card,
  .asked {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
  }
  .card {
    padding: var(--c);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--surface);
    font-size: var(--sm);
    overflow-wrap: anywhere;
  }
  h2 {
    font-size: var(--sm);
  }
  /* The buttons stay in view below it, however long the call is. */
  .asked {
    max-height: var(--ask-limit);
    overflow: auto;
  }
  ul {
    padding-inline-start: var(--e);
  }
  .input {
    display: block;
  }
  .note {
    color: var(--secondary);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
