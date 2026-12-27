<!--
  Rook's frame: sidebar, breadcrumb, content, approvals, composer and status
  line, in the accepted design (rook/design). Every colour and size comes from
  ../tokens, which also holds the narrow and short layouts. Keys and focus:
  interaction.md. The chat (conversation, approvals, composer) is mounted once:
  it is the chat page, or a tray beside any other page, and only changes place.
  Later views fill the snippets:
    sessions         the sidebar's sessions and folder picker (#68)
    chat             the chat view, shown for the open session (#58)
    approvals        approval cards, on the chat page and in the tray (#59)
    composerNotice   what stops a message from going out, above the text box (#58)
    composerTools    the model picker beside the composer (#60)
    composerActions  Send and Stop, at the end of the composer (#58)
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
  import { breadcrumb, type ChatPlace, findSection, type Location, type SessionFolder } from "./location";
  import { sections as defaultSections, filesPage, type Section } from "./navigation";
  import SectionView from "./SectionView.svelte";
  import { unheard } from "./unheard.svelte";
  import Sidebar from "./Sidebar.svelte";
  import StatusLine from "./StatusLine.svelte";

  interface Props {
    sections?: readonly Section[];
    location?: Location;
    folder?: SessionFolder | null;
    sessionTitle?: string;
    draft?: string;
    /** A note under the text box. */
    composerHint?: string;
    /** Grows the text box to show all of the draft, up to a limit. */
    showsWholeDraft?: boolean;
    /** Enter was pressed in the text box to send. */
    onsend?: () => void;
    /** Whether the tray is open beside pages other than the chat. */
    trayOpen?: boolean;
    /** An answer is being written. */
    answering?: boolean;
    /** An approval card waits for the owner. */
    waiting?: boolean;
    /** What a screen reader is told of the chat, here while the chat is out of sight. */
    news?: string;
    sessions?: Snippet;
    chat?: Snippet<[ChatPlace]>;
    approvals?: Snippet<[ChatPlace]>;
    composerNotice?: Snippet;
    composerTools?: Snippet;
    composerActions?: Snippet<[ChatPlace]>;
    status?: Snippet;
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
    draft = $bindable(""),
    composerHint,
    showsWholeDraft,
    onsend,
    trayOpen = $bindable(false),
    answering = false,
    waiting = false,
    news = "",
    sessions,
    chat,
    approvals,
    composerNotice,
    composerTools,
    composerActions,
    status,
    onfiles,
    filesUnsaved = false,
    filesGiven,
    ongit,
    gitProblem = "",
  }: Props = $props();

  let sidebar = $state<ReturnType<typeof Sidebar>>();
  let composer = $state<ReturnType<typeof Composer>>();

  /** Where focus goes when a control of the chat that had it goes away. */
  export function focusComposer() {
    composer?.focus();
  }

  /** Where it goes when a button of the header has opened a section. */
  export function focusSection() {
    sidebar?.focusCurrent();
  }

  // A section that is no longer in the list falls back to the session.
  const section = $derived(location.kind === "files" ? filesPage : findSection(location, sections));
  const here: Location = $derived(section ? location : { kind: "session" });
  const trail = $derived(breadcrumb(section, folder, sessionTitle));
  const page = $derived(trail[trail.length - 1]);
  const place: ChatPlace = $derived(!section ? "page" : trayOpen ? "tray" : "hidden");
  const mark = $derived(waiting ? "waiting" : answering ? "answering" : undefined);
  const WAITS = "Rook waits for your permission. Open the chat tray to answer.";
  // What the chat button's mark stands for.
  const marked = $derived(waiting ? WAITS : answering ? "Rook is answering." : "");
  // Said only while the tray is closed: an open one says it all itself.
  const said = unheard(
    () => (waiting ? WAITS : news),
    () => place === "hidden",
  );
  const id = $props.id();

  // A read-only screen has no way of its own to the connect settings. Its button
  // goes with its page, so the focus moves to Settings in the sidebar.
  onMount(() => {
    const openSettings = async () => {
      location = { kind: "section", id: "settings" };
      await tick();
      sidebar?.focusCurrent();
    };
    window.addEventListener(OPEN_SETTINGS, openSettings);
    return () => window.removeEventListener(OPEN_SETTINGS, openSettings);
  });

  let pane = $state<HTMLElement>();
  let toggle = $state<HTMLElement>();
  /** What had the focus before it went into the tray. */
  let returnTo: HTMLElement | null = null;

  async function openTray() {
    trayOpen = true;
    await tick();
    composer?.focus();
  }

  async function closeTray() {
    const now = document.activeElement;
    const hadFocus = now === null || now === document.body || pane?.contains(now);
    trayOpen = false;
    await tick();
    if (!hadFocus) return;
    if (returnTo !== document.body) returnTo?.focus();
    // Gone, turned off or hidden, it takes no focus.
    if (returnTo && returnTo !== document.body && document.activeElement === returnTo) return;
    toggle?.querySelector("button")?.focus();
  }

  const toggleTray = () => void (trayOpen ? closeTray() : openTray());

  async function openChatPage() {
    location = { kind: "session" };
    await tick();
    composer?.focus();
  }

  function cameIn(event: FocusEvent) {
    const from = event.relatedTarget as HTMLElement | null;
    if (!pane?.contains(from)) returnTo = from;
  }

  // Not for an Escape that something inside, such as the relink form, has used.
  function escaped(event: KeyboardEvent) {
    if (place !== "tray" || event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
    event.preventDefault();
    void closeTray();
  }

  // Ctrl+J. A dialog that is open keeps the keys.
  function shortcut(event: KeyboardEvent) {
    const isChord = event.ctrlKey && !event.shiftKey && !event.altKey && !event.metaKey;
    if (!isChord || event.key.toLowerCase() !== "j") return;
    // Also with the focus on the body. Rook's dialogs are all modal.
    if (document.querySelector("dialog[open]")) return;
    event.preventDefault();
    if (event.repeat) return;
    if (section) toggleTray();
    else composer?.focus();
  }
</script>

<svelte:window onkeydown={shortcut} />

<div class={["shell", { stripped: section }]}>
  <Sidebar bind:this={sidebar} {sections} {here} go={(to) => (location = to)} {sessions} />
  <main class={{ sectioned: section, filled: section?.fills }}>
    {#if !section?.fills}
      <header>
        <Breadcrumb {trail} />
        {#if !section && (onfiles || ongit)}
          <div class="files">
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
      <section class="content" aria-label={page}>
        <SectionView
          {section}
          given={location.kind === "files" ? filesGiven : undefined}
          onretry={() => sidebar?.focusCurrent()}
        />
      </section>
    {/if}
    <!-- One element in both places, so that nothing in it is made anew. -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class={["pane", place]}
      role={section ? "region" : undefined}
      aria-label={section ? "Chat tray" : undefined}
      bind:this={pane}
      onkeydown={escaped}
      onfocusin={cameIn}
    >
      {#if section}
        <div class="tray-head">
          <div class="about">
            <h2>{sessionTitle}</h2>
            <StatusLine {folder} />
          </div>
          <Button form="ghost" label="Open as the chat page" onclick={openChatPage}>Full page</Button>
          <Button form="ghost" label="Close chat tray" square onclick={closeTray}><span class="cross">×</span></Button>
        </div>
      {/if}
      <section class="content" aria-label={section ? sessionTitle : page}>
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
            showsAll={showsWholeDraft}
            {place}
            {onsend}
            notice={composerNotice}
            tools={composerTools}
            actions={composerActions}
          />
        </div>
        {#if !section}
          <StatusLine {folder} {status} />
        {/if}
      </div>
    </div>
  </main>
  {#if section}
    <div class="strip">
      <div class="toggle" data-mark={mark} title="Chat (Ctrl+J)" bind:this={toggle}>
        <Button
          form={waiting ? "primary" : "ghost"}
          label="Chat tray"
          describedBy="{id}-mark"
          expanded={trayOpen}
          square
          onclick={toggleTray}><Icon name="chat" /></Button
        >
        {#if mark}
          <span class="mark" aria-hidden="true">{waiting ? "!" : ""}</span>
        {/if}
      </div>
      <span id="{id}-mark" hidden>{marked}</span>
      <p class="said" role="status">{said()}</p>
    </div>
  {/if}
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: var(--sidebar) minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr);
    height: var(--window);
    overflow: clip;
  }
  .stripped {
    grid-template-columns: var(--sidebar) minmax(0, 1fr) var(--strip);
  }
  main {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) minmax(0, auto);
    grid-template-columns: minmax(0, 1fr);
    min-width: 0;
    min-height: 0;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    min-height: var(--bar-height);
    padding: var(--b) var(--bar-inset);
    border-bottom: var(--line);
  }
  .git-problem {
    flex: 0 0 100%;
    font-size: var(--sm);
    overflow-wrap: anywhere;
  }
  .files {
    display: flex;
    gap: var(--b);
    flex: none;
    margin-left: auto;
    padding-left: var(--c);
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
  /* Another page, with the tray's column to its right. */
  .sectioned {
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-rows: auto minmax(0, 1fr);
  }
  .sectioned > header,
  .sectioned > .content {
    grid-column: 1;
  }
  /* What a page stacks inside itself stays under a tray that lies over it. */
  .sectioned > .content {
    isolation: isolate;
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
  /* Beside the page, or over it in a narrower window: see tokens.css. */
  .pane.tray {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) minmax(0, auto);
    grid-template-columns: minmax(0, 1fr);
    grid-column: 2;
    grid-row: 1 / -1;
    position: var(--tray-position);
    top: 0;
    right: var(--strip);
    bottom: 0;
    z-index: var(--overlay);
    width: var(--tray);
    min-height: 0;
    border-left: var(--line);
    background: var(--canvas);
    box-shadow: var(--tray-shadow);
    animation: arrive var(--ease);
  }
  @keyframes arrive {
    from {
      transform: translateX(var(--g));
      opacity: 0;
    }
  }
  .tray-head {
    display: flex;
    gap: var(--a);
    /* Its line meets the page header's. */
    min-height: var(--bar-height);
    padding: var(--a) var(--b) var(--a) var(--c);
    align-items: center;
    border-bottom: var(--line);
  }
  .cross {
    font-size: var(--lead);
  }
  .about {
    flex: 1;
    min-width: 0;
  }
  h2 {
    overflow: hidden;
    font-size: var(--sm);
    letter-spacing: normal;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* The folder and its access stay in sight where the card is answered. */
  .about > :global(footer) {
    min-height: 0;
  }
  .tray > .content {
    padding: var(--c);
    scrollbar-width: thin;
  }
  .tray > .dock {
    width: auto;
    margin: 0;
    padding: var(--a) var(--c) var(--c);
    font-size: var(--sm);
  }
  .strip {
    position: relative;
    z-index: var(--popover);
    display: flex;
    flex-direction: column;
    align-items: center;
    padding-top: var(--b);
    border-left: var(--line);
    background: var(--canvas);
  }
  .toggle {
    position: relative;
  }
  .mark {
    position: absolute;
    top: 0;
    right: 0;
    width: var(--b);
    height: var(--b);
    border-radius: var(--pill);
    background: var(--secondary);
    pointer-events: none;
  }
  [data-mark="waiting"] > .mark {
    top: calc(-1 * var(--a));
    right: calc(-1 * var(--a));
    display: grid;
    place-items: center;
    width: var(--d);
    height: var(--d);
    border: var(--outline);
    background: var(--canvas);
    color: var(--primary);
    font-size: var(--xs);
    font-weight: var(--danger-weight);
  }
  .said {
    position: absolute;
    width: var(--hidden);
    height: var(--hidden);
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .dock {
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
    grid-template-columns: minmax(0, 1fr);
    min-height: 0;
    width: min(100% - 2 * var(--gutter), var(--page));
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
  /* No card, no region. */
  .controls > section:not(:has(:global(*))) {
    display: none;
  }
</style>
