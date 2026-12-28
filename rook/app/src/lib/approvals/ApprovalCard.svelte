<!--
  The approval card: what one tool call will do, and the owner's answer to it. It
  is no dialog and never takes the focus, so what the owner types while it
  appears stays in the text box. Keys and focus: ../shell/interaction.md.
-->
<script lang="ts">
  import { tick, untrack } from "svelte";
  import Apart from "../chat/Apart.svelte";
  import Button from "../components/Button.svelte";
  import type { Conversation } from "../chat/conversation.svelte";
  import Names from "../chat/Names.svelte";
  import type { Card, CardFile, Decision } from "../chat/protocol";
  import { visible, visibleLine } from "../chat/text";
  import { dropRepeat } from "../git/focus";
  import type { ChatPlace } from "../shell/location";
  import { countOf, HOLD, isUnchanged, keptNotes, nameNotes, notesOn } from "./change";
  import ChangeLines from "./ChangeLines.svelte";

  interface Props {
    conversation: Conversation;
    /** Where the chat is. A card that moves or comes into sight waits again, as a new one does. */
    place?: ChatPlace;
    /** Moves focus to the text box, when the control that has it goes away. */
    toTextBox: () => void;
  }

  let { conversation, place = "page", toTextBox }: Props = $props();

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
  let row = $state<HTMLElement>();
  let isNew = $state(true);
  /** The number of the card whose whole change is open. */
  let reviewed = $state<number>();
  const isReviewing = $derived(number !== undefined && reviewed === number);
  // A change as Rook can show it, or why the card doesn't.
  const shown = $derived(card?.change && "hunks" in card.change ? card.change : null);
  const unshown = $derived(card?.change && "why_unshown" in card.change ? card.change : null);
  const whyUnshown = $derived(unshown?.why_unshown);
  // Also said by "Review changes", as the box it tells of is easy to miss.
  const nameSaid = $derived(card?.change ? nameNotes(card.files[0]?.path ?? "") : []);
  // A change with something to review.
  const hasLines = $derived(Boolean(shown && !isUnchanged(shown)));
  // What the yes below a change's lines tells of.
  const described = $derived(
    [
      nameSaid.length ? `${id}-name` : "",
      `${id}-change`,
      shown?.starts_programs ? `${id}-warning` : "",
      `${id}-effect`,
    ]
      .filter(Boolean)
      .join(" "),
  );

  // Before the card is taken away or replaced, so that the focus isn't lost, and
  // so that the next card's buttons don't get it.
  $effect.pre(() => {
    void number;
    untrack(() => {
      if (region?.contains(document.activeElement)) toTextBox();
    });
  });

  $effect.pre(() => {
    void place;
    if (number === undefined) return;
    isNew = true;
    const timer = setTimeout(() => (isNew = false), HOLD);
    return () => clearTimeout(timer);
  });

  function titleOf({ action, files, change }: Card): string {
    if (change && "why_unshown" in change) {
      if (change.is_impossible) return "Rook can't make this change";
      return "Rook asks to write a file but can't show the change";
    }
    if (change && isUnchanged(change)) return "Rook asks to write a file without changing it";
    if (change) return change.before ? "Rook asks to change a file" : "Rook asks to create a file";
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

  /** What a yes to a read in a cloud answer sends off this PC (#253). */
  function sentOff({ files, also }: Card): string {
    const named = { file: "this file", folder: "this folder's list of files", missing: "what is at this path" };
    const along = also.length === 1 ? "file" : `${also.length} files`;
    const listed = also.length === 0 ? "" : ` and the ${along} listed with it`;
    return `${named[files[0]?.kind ?? "missing"]}${listed}`;
  }

  function answer(decision: Decision) {
    void conversation.decide(decision);
    toTextBox();
  }

  /** The last part of a path. */
  const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1);

  // In a short window the dock scrolls (.controls in Shell.svelte). Scrolling it by what the card
  // grew or shrank keeps Refuse, and Stop below it, where they are on the screen.
  async function keepingRow(change: () => void) {
    const top = () => row?.getBoundingClientRect().top ?? 0;
    const before = top();
    change();
    await tick();
    const dock = row?.closest(".controls");
    if (dock) dock.scrollTop += top() - before;
  }

  async function closeReview() {
    await keepingRow(() => (reviewed = undefined));
    // Back is gone, so the focus goes to "Review changes", the row's first button.
    row?.querySelector("button")?.focus();
  }
</script>

{#snippet path(text: string)}
  <code dir="ltr"><Names {text} between={/(\/)/} /></code>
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
              {@render path(file.path)}
              {#if !card.change || (whyUnshown && file.kind === "missing")}
                <span class="note">{WHAT[file.kind]}</span>
              {:else if shown && hasLines}
                <span class="note">{shown.before ? "It would be changed." : "It would be created."}</span>
              {/if}
            </li>
          {/each}
        </ul>
        {#each nameSaid as note (note)}<p id="{id}-name">{note}</p>{/each}
        {#if card.also.length}
          <p id="{id}-also">With it, the engine also reads:</p>
          <ul aria-labelledby="{id}-also">
            {#each card.also as file, index (index)}
              <li>{@render path(file)}</li>
            {/each}
          </ul>
        {/if}
        {#if whyUnshown}
          <!-- It names the file. -->
          <p>Why: <Names text={whyUnshown} between={/(["\/])/} isSentence /></p>
        {:else if shown && !hasLines}
          <p>The file already holds exactly what would be written, so nothing would change.</p>
          {#each keptNotes(shown) as note (note)}<p>{note}</p>{/each}
        {:else if shown}
          <div id="{id}-change">
            <p>{countOf(shown)}</p>
            {#each notesOn(shown) as note (note)}<p>{note}</p>{/each}
          </div>
        {:else}
          <p>Tool <code dir="auto">{visibleLine(card.tool)}</code>, called with:</p>
          <code class="input" dir="ltr"
            ><Apart text={visible(JSON.stringify(card.input, null, 2) ?? "")} between={/(["\/\n])/} /></code
          >
        {/if}
      </div>
      {#if shown && isReviewing}
        <!-- Up here: nothing may take the place of "Review changes" in the row below. -->
        <div><Button form="ghost" onclick={closeReview}>Back</Button></div>
        <ChangeLines
          change={shown}
          name={nameOf(card.files[0]?.path ?? "")}
          describedBy={described}
          {place}
          onallow={card.can_allow ? () => answer("approve") : undefined}
        />
      {/if}
      <!-- Outside what scrolls, so that it is never out of sight. -->
      <!-- Beside the lines the warning is shorter, or a short window would have no room for them. -->
      {#if shown?.starts_programs}
        <p id="{id}-warning" class="warning">
          Warning: this file can start programs later{#if isReviewing}.{:else}, for example when you build,
            commit or open the folder. Rook warns about the files it knows, and that list is not complete.{/if}
        </p>
      {/if}
      <p id="{id}-effect">
        {#if unshown?.is_impossible}
          Nothing has been changed. You can only refuse this. The model isn't told the reason.
        {:else if whyUnshown}
          Nothing has been changed. Rook only lets you refuse a change it can't show. The model isn't told the reason.
        {:else if shown && !card.can_allow}
          Nothing has been changed. There is nothing to write, so this can only be refused.
        {:else if shown && isReviewing}
          A yes below the last line lets Rook write exactly what the lines show{readAlong(card.also.length)}.
          {#if shown.before}Rook keeps the old version until you delete this chat.{/if}
        {:else if shown}
          Nothing has been changed. To say yes, press "Review changes": the button is below the last line.
        {:else if card.action === "read" && conversation.running?.cloud}
          Allowing sends {sentOff(card)} to DeepSeek. {after}
        {:else if card.action === "read"}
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
      <div class="row" bind:this={row}>
        <!-- A change is allowed below its last line only. -->
        {#if card.can_allow && !card.change}
          <Button describedBy="{id}-effect" disabled={isNew} onclick={() => answer("approve")}>Allow this once</Button>
        {/if}
        {#if shown && hasLines}
          <!-- Hidden in the review but still in its place, so that Refuse stays where it is and no
            other button comes under a pointer that has just pressed this one. -->
          <span style:visibility={isReviewing ? "hidden" : null}>
            <Button
              form="primary"
              describedBy={described}
              disabled={isNew}
              onclick={() => keepingRow(() => (reviewed = card.number))}>Review changes</Button
            >
          </span>
        {/if}
        <Button
          form={hasLines ? "secondary" : "primary"}
          describedBy="{id}-title"
          onclick={() => answer("deny")}>Refuse</Button
        >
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
    /* As the composer below it: a soft box with no line. */
    border-radius: var(--lg);
    background: var(--soft);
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
  .warning {
    font-weight: var(--danger-weight);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
