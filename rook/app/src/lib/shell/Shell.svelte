<!--
  Rook's frame: sidebar, breadcrumb, content, approvals, composer and status
  line, in the accepted design (rook/design). Every colour and size comes from
  ../tokens, which also holds the narrow and short layouts. Keys and focus:
  interaction.md. Later views fill the snippets:
    sessions       the sidebar's sessions and folder picker (#68)
    chat           the chat view, shown for the open session (#58)
    approvals      approval cards, shown in every location (#59)
    composerTools  the model picker beside the composer (#60)
    status         more items for the status line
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
    sessions?: Snippet;
    chat?: Snippet;
    approvals?: Snippet;
    composerTools?: Snippet;
    status?: Snippet;
  }

  let {
    sections = defaultSections,
    location = $bindable({ kind: "session" }),
    folder = null,
    sessionTitle = "New session",
    draft = $bindable(""),
    composerHint,
    sessions,
    chat,
    approvals,
    composerTools,
    status,
  }: Props = $props();

  let sidebar = $state<ReturnType<typeof Sidebar>>();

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
      {#if approvals}
        <section aria-label="Approvals">{@render approvals()}</section>
      {/if}
      <Composer bind:draft hint={composerHint} tools={composerTools} />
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
    grid-template-rows: auto minmax(0, 1fr) auto;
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
    width: min(100% - 2 * var(--gutter), var(--page));
    margin-inline: auto;
    padding-top: var(--a);
    font-size: var(--dock-text);
  }
  .dock > section {
    margin-bottom: var(--b);
  }
</style>
