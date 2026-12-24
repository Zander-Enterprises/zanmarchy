<!--
  The lines of a diff, in one column or side by side, always as text and never as
  HTML. With `marked`, changed lines are buttons that can be marked: the group is
  one stop for Tab, and its keys are in shell/interaction.md. Without it, it only
  shows lines, as a commit's diff in the history.
-->
<script lang="ts">
  import type { Snippet } from "svelte";
  import type { SvelteSet } from "svelte/reactivity";
  import { type Piece, piecesOf, stretchesOf } from "../../chat/judged";
  import { visible } from "../../chat/text";
  import type { LineAt } from "./protocol";
  import { type Block, keyOf, type Pair, pairsOf, placeOf, type Row, shortened } from "./rows";
  import { SIGNS } from "./words";

  /** Side by side, the left one has the old line numbers and the right one the new. */
  type Column = "only" | "left" | "right";

  interface Props {
    label: string;
    blocks: Block[];
    isSplit: boolean;
    /** Some lines end as on Windows and some don't, so say which do. */
    isMixed: boolean;
    /** The marked lines, by `keyOf`. */
    marked?: SvelteSet<string>;
    /** S was pressed: take these lines. */
    ontake?: (lines: LineAt[]) => void;
    /** What stands above each block. */
    head?: Snippet<[Block]>;
    /** The ID of what explains the keys. */
    describedBy?: string;
    /**
     * The owner judges what would be written: the text comes as the file has it,
     * long lines are whole, and what can't be seen is marked.
     */
    isJudged?: boolean;
  }

  let { label, blocks, isSplit, isMixed, marked, ontake, head, describedBy, isJudged = false }: Props = $props();

  let region = $state<HTMLElement>();
  /** The line that had the focus last, by `keyOf`. */
  let visited = $state("");

  const pairsIn = (block: Block): Pair[] =>
    isSplit ? pairsOf(block.rows) : block.rows.map((row) => ({ left: row, right: null }));

  /** The one line that Tab goes to. */
  const stop = $derived.by(() => {
    const keys = blocks.flatMap(({ rows }) => rows.filter((row) => row.line.kind !== "context").map((row) => keyOf(row.at)));
    return keys.includes(visited) ? visited : keys[0];
  });

  /** What to know of a line that its text doesn't show. */
  function remarksOn({ line }: Row, hidden: number): string {
    const remarks = [
      hidden > 0 ? `… ${hidden.toLocaleString("en")} more characters are not shown` : "",
      isMixed && line.windows_ending ? "(Windows line break)" : "",
      line.no_newline ? "(no line break at the end of the file)" : "",
    ];
    return remarks.map((remark) => remark && ` ${remark}`).join("");
  }

  function toggle(key: string) {
    if (!marked?.delete(key)) marked?.add(key);
  }

  function pressed(event: KeyboardEvent) {
    if (!marked || event.ctrlKey || event.altKey || event.metaKey) return;
    const all = [...(region?.querySelectorAll<HTMLElement>("[data-line]") ?? [])];
    const at = all.findIndex((line) => line === document.activeElement);
    const here = all[at]?.dataset.line;
    if (here === undefined) return;

    if (event.key === "Escape" && marked.size > 0) marked.clear();
    else if (event.key.toLowerCase() === "s" && !event.shiftKey) {
      // Held down, only the first press counts.
      if (!event.repeat) ontake?.((marked.size > 0 ? [...marked] : [here]).map(placeOf));
    } else {
      const targets: Record<string, number | undefined> = {
        ArrowDown: at + 1,
        ArrowUp: at - 1,
        Home: 0,
        End: all.length - 1,
      };
      const to = targets[event.key];
      if (to === undefined) return;
      const next = all[to];
      const isMarking = event.shiftKey && event.key.startsWith("Arrow");
      if (isMarking && next?.dataset.line) marked.add(here).add(next.dataset.line);
      next?.focus();
    }
    event.preventDefault();
  }
</script>

{#snippet content(row: Row, column: Column)}
  {const text = $derived(isJudged ? { text: "", hidden: 0 } : shortened(visible(row.line.text)))}
  {#if column !== "right"}<span class="number" aria-hidden="true">{row.line.old ?? ""}</span>{/if}
  {#if column !== "left"}<span class="number" aria-hidden="true">{row.line.new ?? ""}</span>{/if}
  <span class="sign" aria-hidden="true">{SIGNS[row.line.kind].sign}</span>
  <!-- Heard with the text: the sign alone would not be. -->
  <span class="heard">{SIGNS[row.line.kind].words}, line {row.line.new ?? row.line.old}:</span>
  <code>{#if isJudged}{@render marks(row.line.text)}{:else}{text.text}{/if}<span class="note">{remarksOn(row, text.hidden)}</span></code>
{/snippet}

<!-- A marked piece has a box, and is read out as what it is. -->
{#snippet pieces(shown: Piece[])}{#each shown as piece}{#if piece.mark}<span class="marked" role="img" aria-label={piece.mark}>{piece.text}</span>{:else if piece.isApart}<bdi>{piece.text}</bdi>{:else}{piece.text}{/if}{/each}{/snippet}

<!-- A very long line is laid out in stretches, one below the other. -->
{#snippet marks(line: string)}{const stretches = $derived(stretchesOf(piecesOf(line)))}{#each stretches as stretch}<span class={{ stretch: stretches.length > 1 }}>{@render pieces(stretch)}</span>{/each}{/snippet}

{#snippet cell(row: Row | null, column: Column)}
  {#if !row}
    <div class="line empty"></div>
  {:else if marked && row.line.kind !== "context"}
    {const key = $derived(keyOf(row.at))}
    <button
      type="button"
      class={["line", row.line.kind]}
      data-line={key}
      tabindex={key === stop ? 0 : -1}
      aria-pressed={marked.has(key)}
      onfocus={() => (visited = key)}
      onclick={() => toggle(key)}
    >
      <span class="mark" aria-hidden="true">{marked.has(key) ? "✓" : ""}</span>
      {@render content(row, column)}
    </button>
  {:else}
    <div class={["line", row.line.kind]}>
      <!-- Room for the tick of a marked line, which a judged change never has. -->
      {#if !isJudged}<span class="mark" aria-hidden="true"></span>{/if}
      {@render content(row, column)}
    </div>
  {/if}
{/snippet}

<!-- The keys come from the lines inside. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div bind:this={region} role="group" aria-label={label} aria-describedby={describedBy} onkeydown={pressed}>
  {#each blocks as block (block.hunk)}
    {@render head?.(block)}
    <div class={["block", { split: isSplit }]}>
      {#each pairsIn(block) as pair, at (at)}
        {@render cell(pair.left, isSplit ? "left" : "only")}
        {#if isSplit}{@render cell(pair.right, "right")}{/if}
      {/each}
    </div>
  {/each}
</div>

<style>
  .block {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    border: var(--line);
    border-radius: var(--r);
  }
  .split {
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  }
  .line {
    position: relative;
    display: flex;
    gap: var(--b);
    min-width: 0;
    padding: 0 var(--b);
    text-align: left;
  }
  button.line {
    cursor: pointer;
    user-select: text;
  }
  button.line:hover {
    background: var(--hover);
  }
  button.line:focus-visible {
    outline-offset: var(--ring-inset);
  }
  .added,
  .removed {
    background: var(--soft);
  }
  .removed code {
    color: var(--secondary);
  }
  .line[aria-pressed="true"] {
    background: var(--hover);
    box-shadow: var(--chosen);
  }
  .number,
  .sign,
  .mark {
    flex: none;
    font: var(--xs) / var(--mono-leading) var(--mono);
  }
  .number {
    min-width: var(--f);
    color: var(--secondary);
    text-align: right;
  }
  .sign,
  .mark {
    width: var(--c);
  }
  code {
    flex: 1;
    min-width: 0;
  }
  .note {
    color: var(--secondary);
  }
  .marked {
    outline: var(--outline);
    background: var(--hover);
  }
  .stretch {
    display: block;
  }
  .heard {
    position: absolute;
    width: var(--hidden);
    height: var(--hidden);
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
