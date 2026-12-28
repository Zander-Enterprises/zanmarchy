<!--
  Rook's frame: sidebar, breadcrumb, content, approvals, composer and status
  line, in the design that rook/design/README.md names. Every colour and size comes
  from ../tokens. Keys and focus: interaction.md. The chat (conversation, approvals,
  composer) is mounted once. Another page hides it, and the editor's page can
  have it beside the code: only its styles change, never its place in the page.
  Later views fill the snippets:
    sessions         the new session, the search and the list, in a dialog
    chat             the chat view, shown for the open session (#58)
    approvals        approval cards, on the chat page (#59)
    composerNotice   what stops a message from going out, above the text box (#58)
    composerTools    what stands at the start of the composer
    composerActions  the model picker, Send and Stop, at its end (#58, #60)
    status           more items for the status line
-->
<script lang="ts">
  import { onMount, tick, type Snippet } from "svelte";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import Icon from "../components/Icon.svelte";
  import { OPEN_SETTINGS } from "../hub/protocol";
  import Breadcrumb from "./Breadcrumb.svelte";
  import Composer from "./Composer.svelte";
  import {
    type BesideChat,
    breadcrumb,
    type ChatPlace,
    findSection,
    type Location,
    type SessionFolder,
    TO_CODE,
  } from "./location";
  import { sections as defaultSections, filesPage, type Section } from "./navigation";
  import SectionView from "./SectionView.svelte";
  import SessionsDialog from "./SessionsDialog.svelte";
  import { unheard } from "./unheard.svelte";
  import Sidebar from "./Sidebar.svelte";
  import StatusLine from "./StatusLine.svelte";

  interface Props {
    sections?: readonly Section[];
    location?: Location;
    folder?: SessionFolder | null;
    sessionTitle?: string;
    /** The heading over the conversation; empty for none. */
    heading?: string;
    draft?: string;
    /** A note under the text box. */
    composerHint?: string;
    /** A note that stays above it, about everything sent from this chat. */
    composerStanding?: string;
    /** Enter was pressed in the text box to send. */
    onsend?: () => void;
    /** An answer is being written, in any chat. */
    answering?: boolean;
    /** An approval card waits for the owner, in the open chat. */
    waiting?: boolean;
    /** Another chat waits for the owner's permission. */
    waitingElsewhere?: { title: string; open: () => void };
    /** A chat has text that was not sent. */
    drafted?: boolean;
    /** What a screen reader is told of the chat, here while the chat is out of sight. */
    news?: string;
    sessions?: Snippet;
    chat?: Snippet<[ChatPlace]>;
    approvals?: Snippet<[ChatPlace]>;
    composerNotice?: Snippet;
    composerTools?: Snippet;
    composerActions?: Snippet<[ChatPlace]>;
    status?: Snippet;
    /** The folder under the composer was pressed, to choose another one. */
    onfolder?: () => void;
    /** "Editor" was chosen while the open chat has no files to show. */
    onnoeditor?: () => void;
    /** Opens the chat's files; the chat page's header has a button for it then. */
    onfiles?: () => void;
    /** Some of those files have text that is not saved. */
    filesUnsaved?: boolean;
    /** Opens the Git page from the chat; the header has a button for it then. */
    ongit?: () => void;
    /** Why that did nothing. */
    gitProblem?: string;
    /** What the files page is given. */
    filesGiven?: Record<string, unknown>;
  }

  let {
    sections = defaultSections,
    location = $bindable({ kind: "session" }),
    folder = null,
    sessionTitle = "New session",
    heading = "",
    draft = $bindable(""),
    composerHint,
    composerStanding,
    onsend,
    answering = false,
    waiting = false,
    waitingElsewhere,
    drafted = false,
    news = "",
    sessions,
    chat,
    approvals,
    composerNotice,
    composerTools,
    composerActions,
    status,
    onfolder,
    onnoeditor,
    onfiles,
    filesUnsaved = false,
    filesGiven,
    ongit,
    gitProblem = "",
  }: Props = $props();

  let sidebar = $state<ReturnType<typeof Sidebar>>();
  let composer = $state<ReturnType<typeof Composer>>();
  let dialog = $state<ReturnType<typeof SessionsDialog>>();
  let isChoosing = $state(false);

  /** The least window, in CSS pixels, that has room for the chat beside the code. */
  const BESIDE_LEAST = 1100;
  let windowWidth = $state(window.innerWidth);
  const isWide = $derived(windowWidth >= BESIDE_LEAST);
  /** Only the owner opens it; it lasts while Rook runs. */
  let isChatOpen = $state(false);
  let pane = $state<HTMLElement>();

  /** Where focus goes when a control of the chat that had it goes away. */
  export function focusComposer() {
    composer?.focus();
  }

  /** Where it goes when a button of the header has opened a section. */
  export function focusSection() {
    sidebar?.focusCurrent();
  }

  /** Opens the chats' dialog; `forEditor` when "Editor" asks for a chat. */
  export function showSessions(forEditor = false) {
    dialog?.open(forEditor);
  }

  /** Closes it, and says what it was open for; null if it was not open. */
  export function closeSessions() {
    return dialog?.close() ?? null;
  }

  // A section that is no longer in the list falls back to the session.
  const section = $derived(location.kind === "files" ? filesPage : findSection(location, sections));
  const here: Location = $derived(section ? location : { kind: "session" });
  const trail = $derived(breadcrumb(section, folder));
  const place: ChatPlace = $derived.by(() => {
    if (!section) return "page";
    return location.kind === "files" && isChatOpen && isWide ? "beside" : "hidden";
  });
  const besideChat: BesideChat = $derived({
    isOpen: isWide ? isChatOpen : undefined,
    toggle: () => void toggleChat(),
    hasFocus: () => pane?.contains(document.activeElement) ?? false,
  });
  const WAITS = "Rook waits for your permission. Open the chat to answer.";
  // What the mark on Chat stands for. A card that waits wins.
  const activity = $derived.by(() => {
    if (waiting || waitingElsewhere) return { mark: "waiting" as const, says: WAITS };
    if (answering) return { mark: "answering" as const, says: "Rook is answering." };
    // Where the chat is in sight, so is the text.
    if (drafted && place === "hidden") return { mark: "draft" as const, says: "Text in the chat was not sent." };
    return undefined;
  });
  // Said only while the chat is out of sight: its page says it all itself.
  const said = unheard(
    () => (waiting ? WAITS : news),
    () => place === "hidden",
  );
  const elsewhere = $derived(
    waitingElsewhere ? `Rook waits for your permission in the chat “${waitingElsewhere.title}”.` : "",
  );
  // The bar over every page without the chat. Its button only shows the chat; it answers nothing.
  const banner = $derived.by(() => {
    if (waiting && place === "hidden") {
      const says = `Rook waits for your permission in “${sessionTitle}”.`;
      return { says, button: "Open the chat", open: openChatPage };
    }
    if (!waitingElsewhere) return undefined;
    return { says: elsewhere, button: "Open that chat", open: waitingElsewhere.open };
  });

  // A read-only screen has no way of its own to the connect settings. Its button
  // goes with its page, so the focus moves to the page's line in the sidebar.
  onMount(() => {
    const openSettings = async () => {
      location = { kind: "section", id: "settings" };
      await tick();
      sidebar?.focusCurrent();
    };
    window.addEventListener(OPEN_SETTINGS, openSettings);
    return () => window.removeEventListener(OPEN_SETTINGS, openSettings);
  });

  async function openChatPage() {
    closeSessions();
    location = { kind: "session" };
    await tick();
    composer?.focus();
  }

  function openEditor() {
    if (onfiles) onfiles();
    else onnoeditor?.();
  }

  const toCode = () => window.dispatchEvent(new Event(TO_CODE));

  /** A window that gets too narrow hides the column. A chat in use then goes to its page, where typing goes on. */
  function resized() {
    const wasBeside = place === "beside";
    windowWidth = window.innerWidth;
    const isInUse = pane?.contains(document.activeElement) || pane?.querySelector("dialog[open]");
    if (wasBeside && !isWide && isInUse) location = { kind: "session" };
  }

  /** Opens or closes the chat beside the code. Opening goes to the text box, never to a card. */
  async function toggleChat() {
    if (!isWide) return openChatPage();
    const hadFocus = pane?.contains(document.activeElement);
    isChatOpen = !isChatOpen;
    await tick();
    if (isChatOpen) composer?.focus();
    else if (hadFocus) toCode();
  }

  // Ctrl+J, and with Shift the chat beside the code. A dialog that is open keeps the keys.
  function shortcut(event: KeyboardEvent) {
    const isChord = event.ctrlKey && !event.altKey && !event.metaKey;
    if (!isChord || event.key.toLowerCase() !== "j") return;
    // Also with the focus on the body. Rook's dialogs are all modal.
    if (document.querySelector("dialog[open]")) return;
    // The sessions panel is no dialog, and what it covers takes no focus.
    if (event.shiftKey && (location.kind !== "files" || isChoosing)) return;
    event.preventDefault();
    if (event.repeat) return;
    void (event.shiftKey ? toggleChat() : openChatPage());
  }
</script>

<svelte:window onresize={resized} onkeydown={shortcut} />

<div class="shell">
  <!-- First, so that its search and questions are met before what it covers. -->
  {#if sessions}
    <SessionsDialog bind:this={dialog} bind:isOpen={isChoosing}>{@render sessions()}</SessionsDialog>
  {/if}
  <!-- Out of reach while the chats' panel lies over it. -->
  <div class="behind" inert={isChoosing}>
  <Sidebar
    bind:this={sidebar}
    {sections}
    {here}
    go={(to) => (location = to)}
    oneditor={openEditor}
    unsaved={filesUnsaved}
    {activity}
  />
  <div class="column">
    {#if banner}
      <div class="banner" role="group" aria-label="Waiting for your permission">
        <p><span aria-hidden="true">{"! "}</span>{banner.says}</p>
        <Button form="primary" onclick={banner.open}>{banner.button}</Button>
      </div>
    {/if}
    <main class={{ filled: section?.fills, split: place === "beside" }}>
      {#if !section?.fills}
        <header>
          <Breadcrumb {trail} />
          {#if !section && (sessions || onfiles || ongit)}
            <div class="tools">
              {#if sessions}
                <span title="Sessions (Ctrl+K)"><Button onclick={() => showSessions()}>Sessions</Button></span>
              {/if}
              {#if ongit}<Button onclick={ongit}>Git</Button>{/if}
              {#if onfiles}
                <Button onclick={onfiles}
                  ><Icon name="folder" />Files{#if filesUnsaved}<span class="unsaved">· unsaved</span>{/if}</Button
                >
              {/if}
            </div>
          {/if}
          {#if !section && gitProblem}
            <p class="git-problem" role="alert"><span aria-hidden="true">{"! "}</span>{visible(gitProblem)}</p>
          {/if}
        </header>
      {/if}
      {#if section}
        <section class="content" aria-label={section.label}>
          <SectionView
            {section}
            given={location.kind === "files" ? { ...filesGiven, chat: besideChat } : undefined}
            onretry={() => sidebar?.focusCurrent()}
          />
        </section>
      {/if}
      <!-- Always there, so that nothing in it is made anew. -->
      <div class={["pane", place]} bind:this={pane}>
        <section class="content" aria-label={sessionTitle}>
          {#if heading}<h1>{heading}</h1>{/if}
          {@render chat?.(place)}
        </section>
        <div class="dock">
          <div class="controls">
            {#if approvals}
              <section aria-label="Approvals">{@render approvals(place)}</section>
            {/if}
            <Composer
              bind:this={composer}
              bind:draft
              hint={composerHint}
              standing={composerStanding}
              {place}
              {onsend}
              onescape={place === "beside" ? toCode : undefined}
              notice={composerNotice}
              tools={composerTools}
              actions={composerActions}
            />
          </div>
          <StatusLine {folder} {status} {onfolder} />
        </div>
      </div>
    </main>
    <!-- Always there: a live region has to be there before its words change. -->
    <p class="sr-only said" role="status">{said()}</p>
    <p class="sr-only elsewhere" role="status">{elsewhere}</p>
  </div>
  </div>
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: var(--navigation) minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr);
    height: var(--window);
    overflow: clip;
  }
  .shell:has(:global(aside.compact)) {
    grid-template-columns: var(--navigation-rail) minmax(0, 1fr);
  }
  .behind {
    display: contents;
  }
  .column {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .banner {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--b);
    padding: var(--b) var(--bar-inset);
    border-bottom: var(--focus);
    background: var(--hover);
    font-weight: var(--strong-weight);
  }
  .banner p {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  main {
    display: grid;
    flex: 1;
    grid-template-rows: auto minmax(0, 1fr) minmax(0, auto);
    grid-template-columns: minmax(0, 1fr);
    min-width: 0;
    min-height: 0;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
    min-height: var(--bar-height);
    padding: var(--b) var(--bar-inset);
    border-bottom: var(--line);
  }
  .git-problem {
    flex: 0 0 100%;
    font-size: var(--sm);
    overflow-wrap: anywhere;
  }
  .tools {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
    margin-left: auto;
  }
  .unsaved {
    color: var(--secondary);
  }
  /* Padding instead of a wrapper centres the page column and keeps the
     scrollbar at the window's edge. */
  .content {
    min-height: 0;
    padding-block: var(--page-top);
    padding-inline: max(var(--gutter), (100% - var(--page)) / 2);
    overflow: auto;
  }
  h1 {
    margin-bottom: var(--e);
    overflow-wrap: anywhere;
  }
  /* A view that fills has the space to itself and scrolls its own parts. */
  .filled {
    grid-template-rows: minmax(0, 1fr);
  }
  .filled > .content {
    padding: 0;
    overflow: hidden;
  }
  /* On the chat page the chat's parts are the page's own rows. */
  .pane {
    display: contents;
  }
  .pane.hidden {
    display: none;
  }
  .dock {
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
    grid-template-columns: minmax(0, 1fr);
    min-height: 0;
    width: min(100% - 2 * var(--gutter), var(--composer-width));
    margin-inline: auto;
    padding-top: var(--a);
    font-size: var(--dock-text);
  }
  /* In a window too short for all of it, this scrolls, and the status line, which
     names the folder and its access, stays in view. Positioned, so that the text
     only a screen reader gets scrolls with it. */
  .controls {
    position: relative;
    min-height: 0;
    overflow: auto;
  }
  .controls > section {
    margin-bottom: var(--b);
  }
  /* The chat beside the code: a column of its own, the conversation over the composer. */
  main.split {
    grid-template-columns: minmax(0, 1fr) var(--editor-chat);
  }
  .pane.beside {
    display: grid;
    grid-template-rows: minmax(0, 1fr) minmax(0, auto);
    grid-template-columns: minmax(0, 1fr);
    min-width: 0;
    min-height: 0;
    border-left: var(--line);
  }
  .beside > .content {
    padding: var(--c);
  }
  .beside h1 {
    font-size: var(--lead);
  }
  .beside > .dock {
    width: auto;
    margin: 0;
    padding: var(--a) var(--b) 0;
    font-size: var(--sm);
  }
  /* No card, no region. */
  .controls > section:not(:has(:global(*))) {
    display: none;
  }
</style>
