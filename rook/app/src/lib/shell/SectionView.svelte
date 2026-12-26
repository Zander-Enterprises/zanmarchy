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
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Spinner from "../components/Spinner.svelte";

  interface Props {
    section: Section;
    /** Called after "Try again", whose button goes away: move focus somewhere. */
    onretry: () => void;
    /** What the view is given; the sidebar's sections take nothing. */
    given?: Record<string, unknown>;
  }

  let { section, onretry, given = {} }: Props = $props();

  // Bumped by "Try again", so the load below runs again for the same section.
  let attempt = $state(0);

  function tryAgain() {
    attempt++;
    onretry();
  }
</script>

{#key attempt}
  {#await load(section)}
    <Spinner>Loading {section.label}…</Spinner>
  {:then module}
    <module.default {...given} />
  {:catch error}
    <ErrorPanel level={1} title="{section.label} did not load" reason={String(error)}>
      <Button onclick={tryAgain}>Try again</Button>
    </ErrorPanel>
  {/await}
{/key}
