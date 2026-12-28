<!--
  The page around the Drives and Server screens: the heading, the states that are
  not a reading, and the two ways out. Nothing here changes the server.
-->
<script lang="ts" generics="T">
  import type { Snippet } from "svelte";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Spinner from "../components/Spinner.svelte";
  import { NEEDS_HTTPS, OPEN_SETTINGS } from "./protocol";
  import type { ReadingState } from "./reading.svelte";

  interface Props {
    title: string;
    state: ReadingState<T>;
    onreload: () => void;
    children: Snippet<[T]>;
    /** Stays under the heading in every state. */
    notice?: Snippet;
  }

  let { title, state, onreload, children, notice }: Props = $props();

  const id = $props.id();

  /** The sidebar owns the section list; it listens for this and opens Settings. */
  function openSettings() {
    window.dispatchEvent(new Event(OPEN_SETTINGS));
  }
</script>

<div class="page">
  <h1>{title}</h1>
  {@render notice?.()}

  {#if state.kind === "loading"}
    <Spinner>Reading the {title.toLowerCase()}…</Spinner>
  {:else if state.kind === "off"}
    <section class="card" aria-labelledby="{id}-off">
      <h2 id="{id}-off">No server connected</h2>
      <p>Rook reads this from your server. Open Settings to connect a server.</p>
      <Button form="primary" onclick={openSettings}>Open Settings</Button>
    </section>
  {:else if state.kind === "failed" && state.reason.startsWith(NEEDS_HTTPS)}
    <!-- Nothing was asked, so reading again would say the same. -->
    <ErrorPanel title="The server's address needs https://" reason={state.reason}>
      <Button onclick={openSettings}>Open Settings</Button>
    </ErrorPanel>
  {:else if state.kind === "failed"}
    <ErrorPanel title="Can't reach the server" reason={visible(state.reason)}>
      <Button onclick={onreload}>Reload</Button>
    </ErrorPanel>
  {:else if state.kind === "old"}
    <ErrorPanel
      title="These figures are out of date"
      reason="The figures are more than 2 minutes old, so Rook cleared them. Reload to read them again."
    >
      <Button onclick={onreload}>Reload</Button>
    </ErrorPanel>
  {:else}
    {@render children(state.data)}
  {/if}
</div>

<style>
  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--e);
  }
  .card {
    display: grid;
    gap: var(--d);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
    justify-items: start;
  }
</style>
