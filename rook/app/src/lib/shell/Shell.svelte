<!--
  Rook's frame: sidebar, breadcrumb, content, approvals, composer and status
  line, in the accepted design (rook/design). Every colour and size comes from
  ../tokens, which also holds the narrow and short layouts. Keys and focus:
  interaction.md. Later views fill the snippets:
    sessions         the sidebar's sessions and folder picker (#68)
    chat             the chat view, shown for the open session (#58)
    approvals        approval cards, shown in every location (#59)
    composerNotice   what stops a message from going out, above the text box (#58)
    composerTools    the model picker beside the composer (#60)
    composerActions  Send and Stop, at the end of the composer (#58)
    status           more items for the status line
-->
<script lang="ts">
  import type { Snippet } from "svelte";
  import Breadcrumb from "./Breadcrumb.svelte";
  import Composer from "./Composer.svelte";
  import { breadcrumb, findSection, type Location, type SessionFolder } from "./location";
  import { sections as defaultSections, type Section } from "./navigation";
  import SectionView from "./SectionView.svelte";
  import Sidebar from "./Sidebar.svelte";
  import StatusLine from "./StatusLine.svelte";

  interface Props {
    sections?: readonly Section[];
    location?: Location;
    folder?: SessionFolder | null;
    sessionTitle?: string;
    draft?: string;
    /** A note under the text box, in every location. */
    composerHint?: string;
    /** Grows the text box to show all of the draft, up to a limit. */
    showsWholeDraft?: boolean;
    /** Enter was pressed in the text box to send. */
    onsend?: () => void;
    sessions?: Snippet;
    chat?: Snippet;
    approvals?: Snippet;
    composerNotice?: Snippet;
    composerTools?: Snippet;
    composerActions?: Snippet;
    status?: Snippet;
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
    sessions,
    chat,
    approvals,
    composerNotice,
    composerTools,
    composerActions,
    status,
  }: Props = $props();

  let sidebar = $state<ReturnType<typeof Sidebar>>();
  let composer = $state<ReturnType<typeof Composer>>();

  /** Where focus goes when a control of the chat that had it goes away. */
  export function focusComposer() {
    composer?.focus();
  }

  // A section that is no longer in the list falls back to the session.
  const section = $derived(findSection(location, sections));
  const here: Location = $derived(section ? location : { kind: "session" });
  const trail = $derived(breadcrumb(section, folder, sessionTitle));
  const page = $derived(trail[trail.length - 1]);
</script>

<div class="shell">
  <Sidebar bind:this={sidebar} {sections} {here} go={(to) => (location = to)} {sessions} />
  <main>
    <header>
      <Breadcrumb {trail} />
    </header>
    <section class="content" aria-label={page}>
      {#if section}
        <SectionView {section} onretry={() => sidebar?.focusCurrent()} />
      {:else}
        {@render chat?.()}
      {/if}
    </section>
    <div class="dock">
      <div class="controls">
        {#if approvals}
          <section aria-label="Approvals">{@render approvals()}</section>
        {/if}
        <Composer
          bind:this={composer}
          bind:draft
          hint={composerHint}
          showsAll={showsWholeDraft}
          {onsend}
          notice={composerNotice}
          tools={composerTools}
          actions={composerActions}
        />
      </div>
      <StatusLine {folder} {status} />
    </div>
  </main>
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: var(--sidebar) minmax(0, 1fr);
    height: var(--window);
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
    align-items: center;
    min-height: var(--bar-height);
    padding: var(--b) var(--bar-inset);
    border-bottom: var(--line);
  }
  /* Padding instead of a wrapper centres the page column and keeps the
     scrollbar at the window's edge. */
  .content {
    min-height: 0;
    padding-block: var(--page-top);
    padding-inline: max(var(--gutter), (100% - var(--page)) / 2);
    overflow: auto;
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
