<!--
  The conversation in the shell's content area. It follows an answer as it is
  written until the reader scrolls up, and shows long histories a page at a time.
-->
<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import Button from "../components/Button.svelte";
  import EmptyState from "../components/EmptyState.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Spinner from "../components/Spinner.svelte";
  import type { ChatPlace } from "../shell/location";
  import type { Conversation } from "./conversation.svelte";
  import MessageView from "./MessageView.svelte";

  interface Props {
    conversation: Conversation;
    /** Where the chat is. Out of sight it has no size, so nothing is read from it then. */
    place?: ChatPlace;
    /** Moves focus to the text box, when the control that has it goes away. */
    toTextBox: () => void;
  }

  let { conversation, place = "page", toTextBox }: Props = $props();

  /** How many messages are shown at first, and added by "Show earlier". */
  const PAGE = 100;
  // Rounding can leave a scrolled area this many pixels from its end.
  const ROUNDING = 2;

  let region: HTMLElement;
  let jump = $state<HTMLElement>();
  /** The first message shown. */
  let from = $state(0);
  let isFollowing = $state(true);
  let lastTop = 0;
  /** The top message in view and how far from the top it stands, while not following. Pixels
   * alone would lead elsewhere once the text wraps anew. */
  let anchor: { item: Element; offset: number } | undefined;
  let seenAsks = untrack(() => conversation.asks);
  let seenSession = untrack(() => conversation.session);

  const shown = $derived(conversation.messages.slice(from));

  // Before the messages are drawn, so a long history is never drawn whole.
  $effect.pre(() => {
    if (conversation.session === null) return;
    from = Math.max(0, untrack(() => conversation.messages.length) - PAGE);
  });

  /** The shell's content area, which is what scrolls. */
  const scroller = () => region.parentElement as HTMLElement;

  function follow(on: boolean) {
    // The button goes away, so focus moves to the text it led to.
    if (on && jump?.contains(document.activeElement)) region.focus({ preventScroll: true });
    isFollowing = on;
  }

  function toEnd() {
    if (place === "hidden") return;
    const area = scroller();
    area.scrollTop = area.scrollHeight;
    lastTop = area.scrollTop;
  }

  /** Notes where the reader is. Only moving up ends the following. */
  function look() {
    if (place === "hidden") return;
    const area = scroller();
    const top = area.scrollTop;
    if (area.scrollHeight - area.clientHeight - top <= ROUNDING) follow(true);
    else if (top < lastTop) follow(false);
    lastTop = top;
    anchor = isFollowing ? undefined : topMessage(area);
  }

  /** How far below the top of the area an element begins. */
  const offsetIn = (area: Element, item: Element) => item.getBoundingClientRect().top - area.getBoundingClientRect().top;

  function topMessage(area: Element) {
    const top = area.getBoundingClientRect().top;
    const item = [...region.querySelectorAll(":scope > ol > li")].find((li) => li.getBoundingClientRect().bottom > top);
    return item && { item, offset: offsetIn(area, item) };
  }

  /** Puts the reader back where they were, after the area changed its width. */
  function goBack() {
    const area = scroller();
    if (anchor?.item.isConnected) area.scrollTop += offsetIn(area, anchor.item) - anchor.offset;
    else area.scrollTop = lastTop;
    lastTop = area.scrollTop;
  }

  /** After the content or the area changed its size. */
  function keepUp() {
    // The reader may have scrolled since, before the event about it came.
    look();
    if (isFollowing) toEnd();
  }

  function jumpToEnd() {
    follow(true);
    toEnd();
  }

  $effect(() => {
    // Every event counts `seq` up, and a new view may bring messages without.
    void [conversation.seq, conversation.messages.length];
    const { asks, session } = conversation;
    untrack(() => {
      // Another session begins at its end, wherever the reader was in the last.
      if (asks === seenAsks && session === seenSession) return keepUp();
      seenAsks = asks;
      seenSession = session;
      jumpToEnd();
    });
  });

  // Back into sight: the same place in the conversation
  // as before, before the scroll event of the new size can be taken for the reader's.
  $effect(() => {
    void place;
    untrack(() => {
      if (place === "hidden") return;
      if (isFollowing) return toEnd();
      goBack();
    });
  });

  onMount(() => {
    const area = scroller();
    area.addEventListener("scroll", look);
    const resized = new ResizeObserver(keepUp);
    resized.observe(area);
    resized.observe(region);
    return () => {
      area.removeEventListener("scroll", look);
      resized.disconnect();
    };
  });

  /** Adds a page above and leaves what is being read where it is. */
  async function showEarlier() {
    const area = scroller();
    const below = area.scrollHeight - area.scrollTop;
    follow(false);
    from = Math.max(0, from - PAGE);
    await tick();
    area.scrollTop = area.scrollHeight - below;
    lastTop = area.scrollTop;
    if (from === 0) region.focus({ preventScroll: true });
  }

  function askAgain() {
    void conversation.retry();
    toTextBox();
  }

  function openAgain() {
    void conversation.open();
    toTextBox();
  }
</script>

<!-- Focusable, so that the keyboard can scroll it: WebKit has no other way. It
  is no live region, or a screen reader would read out every piece of an answer;
  SendControls says when one begins and ends. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div class="conversation" bind:this={region} role="group" aria-label="Messages" tabindex="0">
  {#if from > 0}
    <Button form="ghost" onclick={showEarlier}>Show earlier messages ({from} more)</Button>
  {/if}

  {#if shown.length > 0}
    <ol>
      {#each shown as message (message.id)}
        <li>
          <MessageView
            {message}
            isWaiting={message === conversation.running && conversation.card !== null}
            refused={conversation.refused[message.id] ?? []}
            unasked={conversation.unasked[message.id] ?? []}
            changed={conversation.changed[message.id] ?? []}
            session={conversation.session}
            isBusy={conversation.running !== undefined}
            say={(words) => (conversation.news = words)}
          />
        </li>
      {/each}
    </ol>
  {:else if conversation.session !== null}
    <EmptyState title="What would you like to do?">
      {#if conversation.folder?.kind === "home"}
        This is a Home session: it works in your home folder, with broad access to your files.
      {:else}
        This session works in the {conversation.folder?.worktree ? "worktree" : "project folder"}
        {conversation.folder?.path}.
      {/if}
    </EmptyState>
  {:else if conversation.opening}
    <Spinner>Opening the conversation…</Spinner>
  {/if}

  {#if conversation.isUnanswered}
    <div class="again">
      <Button disabled={!conversation.isReady} onclick={askAgain}>Ask again</Button>
      <p>Sends your last question once more and keeps this answer.</p>
    </div>
  {/if}

  {#if conversation.openProblem}
    <ErrorPanel title="The conversation could not be opened" reason={conversation.openProblem}>
      <Button onclick={openAgain}>Try again</Button>
    </ErrorPanel>
  {/if}

  {#if !isFollowing}
    <div class="jump" bind:this={jump}>
      <Button onclick={jumpToEnd}>Go to the newest message</Button>
    </div>
  {/if}
</div>

<style>
  .conversation {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--e);
  }
  ol {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--e);
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
  }
  .again {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
    font-size: var(--sm);
  }
  /* Not on the button too: in grey it looks turned off. */
  .again p {
    color: var(--secondary);
  }
  /* Stays at the bottom of the area while the text moves behind it. */
  .jump {
    position: sticky;
    bottom: 0;
    justify-self: center;
    border-radius: var(--r);
    background: var(--canvas);
  }
</style>
