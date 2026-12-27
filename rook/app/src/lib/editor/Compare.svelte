<!--
  The owner's text and the disk's, read only, side by side or one under the
  other, with the lines that only one side has marked.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import Spinner from "../components/Spinner.svelte";
  import CodeEditor from "./CodeEditor.svelte";
  import { type Compared, compareTexts } from "./protocol";

  interface Props {
    mine: string;
    /** Null if Rook could not read it without asking. */
    disk: string | null;
    /** The compared file, which says what it is coloured as. */
    path: string;
    onclose: () => void;
  }

  let { mine, disk, path, onclose }: Props = $props();

  let head = $state<HTMLElement>();
  onMount(() => head?.querySelector("button")?.focus());

  /** What the comparison found, and of which two texts. */
  let answer = $state.raw<{ mine: string; disk: string; found: Compared } | null>(null);
  $effect(() => {
    const [of, against] = [mine, disk];
    if (against === null) return;
    const keep = (found: Compared) => {
      // A slow older answer never replaces the one for the texts shown now.
      if (of === mine && against === disk) answer = { mine: of, disk: against, found };
    };
    compareTexts(of, against).then(keep, (error) => keep({ kind: "too_much", reason: reasonOf(error) }));
  });

  const found = $derived(answer?.mine === mine && answer.disk === disk ? answer.found : null);
  const marks = $derived(found?.kind === "marked" ? found : null);
  const count = (lines: number[]) => (lines.length === 1 ? "1 line" : `${lines.length} lines`);
  const said = $derived.by(() => {
    if (disk === null) return "";
    if (found === null) return "Comparing…";
    if (found.kind === "too_much") return `No line is marked: ${visible(found.reason)}.`;
    if (found.mine.length + found.disk.length === 0) return "No line differs.";
    return `+ marks a line that only one side has: ${count(found.mine)} in yours, ${count(found.disk)} on the disk.`;
  });
</script>

<section aria-label="Comparison">
  <div class="head" bind:this={head}>
    <p>Looking changes nothing.</p>
    <p role="status">{said}</p>
    <Button onclick={onclose}>Close comparison</Button>
  </div>
  {#if disk !== null && found === null}
    <Spinner>Comparing…</Spinner>
  {:else}
    <!-- Made anew for new texts, as an editor keeps what it began with. -->
    {#key found}
      <div class="sides">
        <div class="side">
          <h2>Yours, not saved</h2>
          <CodeEditor
            label="Your text"
            text={mine}
            {path}
            isReadOnly
            marked={marks ? { lines: marks.mine, words: "Only in yours:" } : undefined}
          />
        </div>
        <div class="side">
          <h2>On the disk</h2>
          {#if disk === null}
            <p class="unread">Rook can't show the disk's version: it is gone, unreadable, or asks first. "Take the disk's" asks.</p>
          {:else}
            <CodeEditor
              label="The disk's text"
              text={disk}
              {path}
              isReadOnly
              marked={marks ? { lines: marks.disk, words: "Only on the disk:" } : undefined}
            />
          {/if}
        </div>
      </div>
    {/key}
  {/if}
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
