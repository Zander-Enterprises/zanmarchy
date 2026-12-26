<!--
  One side of the chosen file, not staged or staged, with what can be done to all
  of it, to a part or to single lines. A button that can't work isn't there, and
  the reason stands in its place.
-->
<script lang="ts">
  import { tick } from "svelte";
  import Button from "../../components/Button.svelte";
  import Info from "../Info.svelte";
  import type { Changes } from "./changes.svelte";
  import DiffLines from "./DiffLines.svelte";
  import type { Diff, LineAt } from "./protocol";
  import { type Block, blocksOf, isMixed, LINES_AT_ONCE, linesOf, placeOf } from "./rows";
  import { AREAS, lines, nameOf, noticesOf } from "./words";

  let { changes, diff, isSplit }: { changes: Changes; diff: Diff; isSplit: boolean } = $props();

  const hintId = $props.id();
  let side = $state<HTMLElement>();
  let limit = $state(LINES_AT_ONCE);

  const marked = $derived(changes.marks[diff.area]);
  const words = $derived(AREAS[diff.area]);
  const all = $derived(linesOf(diff.content));
  const blocks = $derived(blocksOf(diff.content, limit));
  const rest = $derived(Math.max(0, all.length - limit));
  const canPick = $derived(all.length > 0 && diff.no_lines === null);

  function take(picked: LineAt[]) {
    void changes.stage(diff.area, { kind: "lines", lines: picked });
  }

  async function showMore() {
    const before = side?.querySelectorAll("[data-line]").length ?? 0;
    limit += LINES_AT_ONCE;
    await tick();
    // There may be no line that can have the focus.
    (side?.querySelectorAll<HTMLElement>("[data-line]")[before] ?? side)?.focus();
  }
</script>

{#snippet head(block: Block)}
  {#if block.place}
    <div class="row hunk">
      <p>Part {block.hunk + 1}, {block.place}</p>
      {#if canPick && block.isWhole}
        <div class="actions">
          <Button form="ghost" onclick={() => changes.stage(diff.area, { kind: "hunk", hunk: block.hunk })}
            >{words.verb} part {block.hunk + 1}</Button
          >
          <Button form="ghost" onclick={() => changes.askDiscard(diff.area, { kind: "hunk", hunk: block.hunk })}
            >Discard part {block.hunk + 1}…</Button
          >
        </div>
      {:else if canPick}
        <p>Show the rest of this part to {words.verb.toLowerCase()} it as one.</p>
      {/if}
    </div>
  {/if}
{/snippet}

<section bind:this={side} data-side={diff.area} tabindex="-1" aria-label="{words.title}: {nameOf(diff.path)}">
  <div class="row title">
    <h3>{words.title}</h3>
    {#if diff.no_file === null}
      <Button form="ghost" onclick={() => changes.stage(diff.area, { kind: "file" })}>{words.verb} file</Button>
      <Button form="ghost" onclick={() => changes.askDiscard(diff.area, { kind: "file" })}>Discard file…</Button>
    {/if}
    {#if all.length > 0 && diff.no_lines === null}
      <div class="keys">
        <Info label="How to choose lines">
          <p id={hintId}>
            A click or Space marks a line, Shift with Up or Down marks more. S {words.verb.toLowerCase()}s the marked lines,
            or the current line if none is marked. Escape clears the marks.
          </p>
        </Info>
      </div>
    {/if}
  </div>
  {#if diff.no_file !== null}<p>{diff.no_file}</p>{/if}
  {#each noticesOf(diff) as notice (notice)}<p>{notice}</p>{/each}

  {#if all.length > 0}
    {#if diff.no_lines !== null && diff.no_lines !== diff.no_file}
      <p>{diff.no_lines}</p>
    {/if}
    <DiffLines
      label="Lines, {words.title.toLowerCase()}"
      {blocks}
      {isSplit}
      isMixed={isMixed(all)}
      marked={canPick ? marked : undefined}
      ontake={take}
      {head}
      describedBy={canPick ? hintId : undefined}
    />
    {#if marked.size > 0}
      <!-- Stays in view while the lines scroll. -->
      <div class="row picked">
        <Button form="primary" onclick={() => take([...marked].map(placeOf))}>{words.verb} {lines(marked.size)}</Button>
        <Button
          form="ghost"
          onclick={() => changes.askDiscard(diff.area, { kind: "lines", lines: [...marked].map(placeOf) })}
          >Discard {lines(marked.size)}…</Button
        >
      </div>
    {/if}
    {#if rest > 0}
      <Button form="ghost" onclick={showMore}>Show more lines ({rest.toLocaleString("en")} more)</Button>
    {/if}
  {/if}
</section>

<style>
  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-content: start;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--b);
    padding: 0 var(--c);
  }
  .title {
    justify-content: flex-start;
    border-bottom: var(--line);
  }
  .keys {
    margin-left: auto;
  }
  .hunk {
    min-height: var(--git-row);
    border-bottom: var(--line);
    background: var(--soft);
  }
  .actions {
    display: flex;
    gap: var(--b);
  }
  .picked {
    position: sticky;
    bottom: 0;
    justify-content: flex-end;
    padding-block: var(--b);
    border-top: var(--line);
    background: var(--surface);
  }
  h3 {
    margin: 0;
    color: var(--secondary);
    font-size: var(--xs);
    font-weight: var(--strong-weight);
  }
  section > p {
    padding: var(--a) var(--c);
  }
  p {
    color: var(--secondary);
    font-size: var(--xs);
    overflow-wrap: anywhere;
  }
  .hunk p {
    color: var(--info);
    font-family: var(--mono);
  }
</style>
