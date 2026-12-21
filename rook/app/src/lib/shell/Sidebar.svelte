<!-- The sidebar: the sessions slot (#68) and the section navigation. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import { sameLocation, type Location } from "./location";
  import type { Section } from "./navigation";

  interface Props {
    sections: readonly Section[];
    here: Location;
    go: (to: Location) => void;
    sessions?: Snippet;
  }

  let { sections, here, go, sessions }: Props = $props();

  const current = (to: Location) => (sameLocation(here, to) ? "page" : undefined);
</script>

<aside aria-label="Workspace">
  {#if sessions}
    <section aria-label="Sessions">{@render sessions()}</section>
  {/if}
  <nav aria-label="Sections">
    <ul>
      <li>
        <button
          type="button"
          aria-current={current({ kind: "session" })}
          onclick={() => go({ kind: "session" })}>Chat</button
        >
      </li>
      <!-- Keyed by position, so a duplicated id in the list cannot stop the app. -->
      {#each sections as section, index (index)}
        <li>
          <button
            type="button"
            aria-current={current({ kind: "section", id: section.id })}
            onclick={() => go({ kind: "section", id: section.id })}>{section.label}</button
          >
        </li>
      {/each}
    </ul>
  </nav>
</aside>
