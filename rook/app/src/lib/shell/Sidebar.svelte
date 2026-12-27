<!-- The sidebar: the logo, the sessions slot (#68) and the section navigation. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import Logo from "../components/Logo.svelte";
  import NavItem from "../components/NavItem.svelte";
  import { sameLocation, type Location } from "./location";
  import type { Section } from "./navigation";

  interface Props {
    sections: readonly Section[];
    here: Location;
    go: (to: Location) => void;
    sessions?: Snippet;
  }

  let { sections, here, go, sessions }: Props = $props();

  let nav: HTMLElement;

  const isHere = (to: Location) => sameLocation(here, to);

  /** Where the handoff sends focus when the control that had it goes away. */
  export function focusCurrent() {
    nav.querySelector<HTMLElement>("[aria-current]")?.focus();
  }
</script>

<aside aria-label="Workspace">
  <div class="logo"><Logo /></div>
  {#if sessions}
    <section aria-label="Sessions">{@render sessions()}</section>
  {/if}
  <nav aria-label="Sections" bind:this={nav}>
    <ul>
      <li>
        <NavItem
          label="Chat"
          icon="chat"
          current={isHere({ kind: "session" })}
          onclick={() => go({ kind: "session" })}
        />
      </li>
      <!-- Keyed by position, so a duplicated id in the list cannot stop the app. -->
      {#each sections as section, index (index)}
        <li>
          <NavItem
            label={section.label}
            icon={section.icon}
            current={isHere({ kind: "section", id: section.id })}
            onclick={() => go({ kind: "section", id: section.id })}
          />
        </li>
      {/each}
    </ul>
  </nav>
</aside>

<style>
  aside {
    display: flex;
    flex-direction: column;
    gap: var(--sidebar-gap);
    min-height: 0;
    padding: var(--sidebar-top) var(--c) var(--b);
    overflow-y: auto;
    border-right: var(--line);
  }
  .logo {
    padding: var(--a) var(--nav-inset);
  }
  /* Takes the free height, which puts the sections at the bottom as designed. In
     a short window it keeps room for a few chats and the sidebar scrolls. */
  section {
    flex: 1;
    min-height: calc(var(--hit) * 4);
    padding: var(--a);
    overflow: auto;
    font-size: var(--sm);
    scrollbar-width: thin;
  }
  section + nav {
    padding-top: var(--b);
    border-top: var(--line);
  }
  ul {
    padding: 0;
    list-style: none;
  }
</style>
