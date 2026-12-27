<!--
  How far GitHub is behind Forgejo, and the command that brings it there. Rook only
  shows that command: the owner runs it on the server. On the Git page the command
  is behind a Promote button in the top row.
-->
<script lang="ts">
  import { getContext } from "svelte";
  import Button from "../../components/Button.svelte";
  import type { Host } from "../frame/protocol";
  import { PROMOTE_PLACE, type PromotePlace } from "../frame/top";
  import type { Promote } from "./protocol";
  import { commits, lastFetchWords, waitingWords } from "./words";

  /** `host`: the one that is shown. */
  let { promote, host }: { promote: Promote; host: Host } = $props();

  const place = getContext<PromotePlace | undefined>(PROMOTE_PLACE);
  const onlyGitHub = $derived(promote.between?.only_github ?? 0);
  const waiting = $derived(promote.between?.only_forgejo ?? 0);
  const isWaiting = $derived(waiting > 0);
  const words = $derived(waitingWords(promote, host));
  let copied = $state("");

  async function copy() {
    try {
      await navigator.clipboard.writeText(promote.command ?? "");
      copied = "Copied.";
    } catch {
      copied = "Copying did not work: mark the command and copy it by hand.";
    }
  }

  function toTop(details: HTMLElement) {
    const slot = place?.();
    if (!slot) return;
    slot.append(details);
    // It is no longer where Svelte would take it away with the rest.
    return () => details.remove();
  }

  /** Escape closes what the button opened, and goes back to it. */
  function pressed(event: KeyboardEvent & { currentTarget: HTMLDetailsElement }) {
    const details = event.currentTarget;
    if (!place || event.key !== "Escape" || !details.open) return;
    event.preventDefault();
    details.open = false;
    details.querySelector("summary")?.focus();
  }
</script>

<!-- With nothing to do, it is only read out. -->
<div
  class={["note", { "sr-only": promote.is_fetched && !isWaiting && onlyGitHub === 0 }]}
  role="group"
  aria-label="From Forgejo to GitHub"
>
  {#if onlyGitHub > 0}
    <p>
      <span aria-hidden="true">{"! "}</span>GitHub has {commits(onlyGitHub)} that Forgejo doesn't have. “promote” then stops
      and shows how to bring them to Forgejo first.
    </p>
  {/if}
  <!-- Folded, it leaves the room to the view below. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <details class={{ top: place }} open={!place && host === "github"} onkeydown={pressed} {@attach toTop}>
    <summary class={{ waiting: place && isWaiting }}>
      {#if place}
        <span aria-hidden="true">Promote</span>
        {#if isWaiting}<span class="count" aria-hidden="true">{waiting}</span>{/if}
        <span class="sr-only">Promote: {words}</span>
      {:else}
        {words}
      {/if}
    </summary>
    <div class="about">
      {#if place}<p aria-hidden="true">{words}</p>{/if}
      {#if isWaiting && promote.command}
        <p>To promote them, run this in a terminal on the server that Forgejo runs on. Rook doesn't run it.</p>
        <p><code>{promote.command}</code></p>
        <Button onclick={copy}>Copy the command</Button>
      {:else if isWaiting}
        <p>Promote them with “promote” on the server that Forgejo runs on. Rook can't write out the command for this name.</p>
      {/if}
      <p role="status">{copied}</p>
      <p class="fetched">{lastFetchWords("forgejo", promote.forgejo_fetch)} {lastFetchWords("github", promote.github_fetch)}</p>
    </div>
  </details>
</div>

<style>
  .note {
    display: grid;
    gap: var(--a);
  }
  /* With the button gone to the top row, often nothing is left here. */
  .note:not(:has(p, details)) {
    display: none;
  }
  p,
  summary {
    overflow-wrap: anywhere;
  }
  summary {
    cursor: pointer;
  }
  .about {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    column-gap: var(--c);
    row-gap: var(--a);
    padding-top: var(--a);
  }
  .fetched {
    width: 100%;
    color: var(--secondary);
    font-size: var(--xs);
  }
  p:empty {
    display: none;
  }
  code {
    user-select: text;
  }

  /* The button in the top row, and what opens under it. */
  .top {
    position: relative;
    font-size: var(--sm);
  }
  .top > summary {
    display: flex;
    align-items: center;
    gap: var(--b);
    min-height: var(--hit);
    padding: 0 var(--c);
    /* As a plain button: a fill and no line. */
    border-radius: var(--r);
    background: var(--hover);
    font-weight: var(--primary-weight);
    list-style: none;
  }
  .top > summary::-webkit-details-marker {
    display: none;
  }
  .top > summary.waiting {
    border-color: var(--primary);
    background: var(--primary);
    color: var(--canvas);
  }
  .count {
    padding: 0 var(--b);
    border-radius: var(--pill);
    background: var(--edge);
    color: var(--primary);
    font-size: var(--xs);
  }
  .top > .about {
    position: absolute;
    top: 100%;
    right: 0;
    z-index: var(--popover);
    width: var(--git-popover);
    max-height: var(--field-limit);
    margin-top: var(--a);
    overflow-y: auto;
    padding: var(--c);
    border: var(--line);
    border-radius: var(--r);
    background: var(--surface);
    box-shadow: var(--shadow);
  }
</style>
