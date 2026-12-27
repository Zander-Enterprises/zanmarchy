<!--
  Search inside the open file. Enter and Shift+Enter go to the next and the
  previous place, Escape goes back to the text.
-->
<script lang="ts">
  import { onMount, untrack } from "svelte";
  import Button from "../components/Button.svelte";
  import type CodeEditor from "./CodeEditor.svelte";
  import EditorIcon from "./EditorIcon.svelte";
  import { matchesIn, matchFrom, MOST } from "./search";

  interface Props {
    editor: ReturnType<typeof CodeEditor>;
    /** The file's text, so that the count follows what is typed. */
    text: string;
    onclose: () => void;
  }

  let { editor, text, onclose }: Props = $props();

  let input: HTMLInputElement;
  // A selection of one line is what is most likely looked for.
  const selected = untrack(() => editor.selection());
  let query = $state(selected.text.includes("\n") ? "" : selected.text);
  let at = $state(0);

  const matches = $derived.by(() => {
    void text;
    return matchesIn(editor.content(), query);
  });
  const shown = $derived(Math.min(at, matches.length - 1));
  const said = $derived.by(() => {
    if (query === "") return "";
    if (matches.length === 0) return "No match";
    return `${shown + 1} of ${matches.length}${matches.length === MOST ? "+" : ""}`;
  });

  export function focus() {
    input.focus();
    input.select();
  }

  onMount(() => {
    focus();
    at = Math.max(0, matchFrom(matches, selected.from));
  });

  function show() {
    const match = matches[shown];
    if (match) editor.select(match.from, match.to);
  }

  /** From the cursor on, so that a longer word stays at the same place. */
  function typed() {
    at = Math.max(0, matchFrom(matches, editor.selection().from));
    show();
  }

  function step(by: number) {
    if (matches.length === 0) return;
    at = (shown + by + matches.length) % matches.length;
    show();
  }

  function pressed(event: KeyboardEvent) {
    if (event.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onclose();
    } else if (event.key === "Enter" && event.target === input) {
      event.preventDefault();
      step(event.shiftKey ? -1 : 1);
    }
  }
</script>

<!-- The keys come from the box and the buttons inside. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div role="search" aria-label="Find in this file" onkeydown={pressed}>
  <input
    bind:this={input}
    bind:value={query}
    oninput={typed}
    type="text"
    aria-label="Find in this file"
    autocomplete="off"
    spellcheck="false"
    placeholder="Find"
  />
  <p role="status">{said}</p>
  <Button form="ghost" square label="Previous match" unavailable={matches.length === 0} onclick={() => step(-1)}
    ><EditorIcon name="up" /></Button
  >
  <Button form="ghost" square label="Next match" unavailable={matches.length === 0} onclick={() => step(1)}
    ><EditorIcon name="down" /></Button
  >
  <Button form="ghost" square label="Close the search" onclick={onclose}><EditorIcon name="close" /></Button>
</div>

<style>
  div {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: var(--a);
    padding: var(--a) var(--b);
    border-bottom: var(--line);
    background: var(--editor-side);
  }
  input {
    flex: 1;
    min-width: 0;
    max-width: var(--editor-tab);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font-size: var(--sm);
  }
  p {
    padding-inline: var(--a);
    color: var(--secondary);
    font-size: var(--xs);
  }
</style>
