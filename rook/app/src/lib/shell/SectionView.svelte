<!-- Loads a section's view on first use, and says so if it fails to load. -->
<script lang="ts" module>
  import type { Component } from "svelte";
  import type { Section } from "./navigation";

  // Module-level, so the cache outlives one SectionView: leaving a section and
  // coming back does not load its view again.
  const loaded = new WeakMap<Section["view"], Promise<{ default: Component }>>();

  function load(section: Section) {
    let view = loaded.get(section.view);
    if (!view) {
      view = section.view();
      loaded.set(section.view, view);
      // A failed load is not kept, so the next attempt loads again.
      view.catch(() => loaded.delete(section.view));
    }
    return view;
  }
</script>

<script lang="ts">
  let { section }: { section: Section } = $props();

  // Bumped by "Try again", so the load below runs again for the same section.
  let attempt = $state(0);
</script>

{#key attempt}
  {#await load(section)}
    <p>Loading {section.label}…</p>
  {:then module}
    <module.default />
  {:catch error}
    <div role="alert">
      <p>{section.label} did not load: {error}</p>
      <button type="button" onclick={() => attempt++}>Try again</button>
    </div>
  {/await}
{/key}
