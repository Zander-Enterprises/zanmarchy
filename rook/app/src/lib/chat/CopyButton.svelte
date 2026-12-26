<!-- Copies a text, and says how that went. Unseen until the `.copyable` around it has the
  pointer or the focus. -->
<script lang="ts">
  import { onDestroy } from "svelte";
  import Button from "../components/Button.svelte";

  interface Props {
    text: string;
    label: string;
    /** Tells a screen reader, from a live region that was there before. */
    say: (words: string) => void;
  }

  let { text, label, say }: Props = $props();

  /** How long "Copied" stays, in milliseconds. */
  const SHOWN = 2000;
  const FAILED = "Rook could not copy it. Select the text and press Ctrl+C.";

  let outcome = $state<"" | "copied" | "failed">("");
  let timer: ReturnType<typeof setTimeout> | undefined;

  onDestroy(() => clearTimeout(timer));

  async function copy() {
    clearTimeout(timer);
    outcome = "";
    // Emptied first, so that the same words are said again.
    say("");
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      outcome = "failed";
      say(FAILED);
      return;
    }
    outcome = "copied";
    say("Copied.");
    timer = setTimeout(() => (outcome = ""), SHOWN);
  }
</script>

<span class={["copy", { shown: outcome !== "" }]}>
  {#if outcome === "failed"}<span class="failed">{FAILED}</span>{/if}
  <Button form="ghost" {label} onclick={copy}>{outcome === "copied" ? "Copied" : "Copy"}</Button>
</span>

<style>
  .copy {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    align-items: center;
    gap: var(--b);
    margin-inline-start: auto;
    opacity: 0;
    transition: opacity var(--ease);
  }
  /* The head of what it copies, so that an answer's own button doesn't show those of its blocks. */
  .shown,
  :global(.copyable:hover > .head) > .copy,
  :global(.copyable:focus-within > .head) > .copy {
    opacity: 1;
  }
  /* Nothing to hover with. */
  @media (hover: none) {
    .copy {
      opacity: 1;
    }
  }
  .failed {
    color: var(--secondary);
    font-size: var(--xs);
  }
</style>
