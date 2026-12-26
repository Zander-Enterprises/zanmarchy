<!-- The owner's text and the disk's, read only, side by side or one under the other. -->
<script lang="ts">
  import { onMount } from "svelte";
  import Button from "../components/Button.svelte";
  import CodeEditor from "./CodeEditor.svelte";

  interface Props {
    mine: string;
    /** Null if Rook could not read it without asking. */
    disk: string | null;
    isRust: boolean;
    onclose: () => void;
  }

  let { mine, disk, isRust, onclose }: Props = $props();

  let head = $state<HTMLElement>();
  onMount(() => head?.querySelector("button")?.focus());
</script>

<section aria-label="Comparison">
  <div class="head" bind:this={head}>
    <p>Looking changes nothing.</p>
    <Button onclick={onclose}>Close comparison</Button>
  </div>
  <div class="sides">
    <div class="side">
      <h2>Yours, not saved</h2>
      <CodeEditor label="Your text" text={mine} {isRust} isReadOnly />
    </div>
    <div class="side">
      <h2>On the disk</h2>
      {#if disk === null}
        <p class="unread">Rook can't show the disk's version: it is gone, unreadable, or asks first. "Take the disk's" asks.</p>
      {:else}
        <!-- Made anew for a new text, as the editor keeps the one it began with. -->
        {#key disk}
          <CodeEditor label="The disk's text" text={disk} {isRust} isReadOnly />
        {/key}
      {/if}
    </div>
  </div>
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--b);
    padding: var(--a) var(--c);
    border-bottom: var(--line);
    color: var(--secondary);
    font-size: var(--xs);
  }
  .sides {
    display: grid;
    flex: 1;
    /* Side by side where each gets its least, else one under the other. */
    grid-template-columns: repeat(auto-fit, minmax(min(var(--editor-side-least), 100%), 1fr));
    grid-auto-rows: minmax(0, 1fr);
    gap: var(--hidden);
    min-height: 0;
    background: var(--edge);
  }
  .side {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
    grid-template-columns: minmax(0, 1fr);
    min-height: 0;
    background: var(--surface);
  }
  h2 {
    padding: var(--a) var(--c);
    border-bottom: var(--line);
    font-size: var(--sm);
    letter-spacing: normal;
  }
  .unread {
    padding: var(--c);
    color: var(--secondary);
    font-size: var(--sm);
  }
</style>
