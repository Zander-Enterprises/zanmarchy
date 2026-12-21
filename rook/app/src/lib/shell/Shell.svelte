<!--
  Rook's frame, unstyled: sidebar, breadcrumb, content, approvals, composer and
  status line. The look is applied later by #23; the only CSS here lays out the
  regions so the frame is usable. Later views fill the snippets:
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
    sessions,
    chat,
    approvals,
    composerTools,
    status,
  }: Props = $props();

  // A section that is no longer in the list falls back to the session.
  const section = $derived(findSection(location, sections));
  const here: Location = $derived(section ? location : { kind: "session" });
  const trail = $derived(breadcrumb(section, folder, sessionTitle));
  const page = $derived(trail[trail.length - 1]);
</script>

<div class="shell">
  <Sidebar {sections} {here} go={(to) => (location = to)} {sessions} />
  <main>
    <header>
      <Breadcrumb {trail} />
    </header>
    <section class="content" aria-label={page}>
      {#if section}
        <SectionView {section} />
      {:else}
        {@render chat?.()}
      {/if}
    </section>
    <div class="dock">
      {#if approvals}
        <section aria-label="Approvals">{@render approvals()}</section>
      {/if}
      <Composer bind:draft tools={composerTools} />
      <StatusLine {folder} {status} />
    </div>
  </main>
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: max-content 1fr;
    height: 100vh;
  }
  main {
    display: grid;
    grid-template-rows: auto 1fr auto;
    min-width: 0;
    min-height: 0;
  }
  .content {
    overflow: auto;
    min-height: 0;
  }
</style>
