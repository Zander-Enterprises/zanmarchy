<!--
  How far GitHub is behind Forgejo, and the command that brings it there. Rook only
  shows that command: the owner runs it on the server.
-->
<script lang="ts">
  import Button from "../../components/Button.svelte";
  import type { Host } from "../frame/protocol";
  import type { Promote } from "./protocol";
  import { commits, lastFetchWords, waitingWords } from "./words";

  /** `host`: the one that is shown. */
  let { promote, host }: { promote: Promote; host: Host } = $props();

  const onlyGitHub = $derived(promote.between?.only_github ?? 0);
  const isWaiting = $derived((promote.between?.only_forgejo ?? 0) > 0);
  let copied = $state("");

  async function copy() {
    try {
      await navigator.clipboard.writeText(promote.command ?? "");
      copied = "Copied.";
    } catch {
      copied = "Copying did not work: mark the command and copy it by hand.";
    }
  }
</script>

<!-- With nothing to do, it is only read out. -->
<div
  class={{ "sr-only": promote.is_fetched && !isWaiting && onlyGitHub === 0 }}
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
  <details open={host === "github"}>
    <summary>{waitingWords(promote, host)}</summary>
    {#if isWaiting && promote.command}
      <p>To promote them, run this in a terminal on the server that Forgejo runs on. Rook doesn't run it.</p>
      <p><code>{promote.command}</code></p>
      <Button onclick={copy}>Copy the command</Button>
    {:else if isWaiting}
      <p>Promote them with “promote” on the server that Forgejo runs on. Rook can't write out the command for this name.</p>
    {/if}
    <p role="status">{copied}</p>
    <p>{lastFetchWords("forgejo", promote.forgejo_fetch)} {lastFetchWords("github", promote.github_fetch)}</p>
  </details>
</div>

<style>
  div {
    display: grid;
    gap: var(--a);
  }
  p,
  summary {
    overflow-wrap: anywhere;
  }
  summary {
    cursor: pointer;
  }
  details > p {
    margin-top: var(--a);
  }
  /* Opened, the command and its button share a line where there is room. */
  details[open] {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    column-gap: var(--c);
  }
  details[open] > summary {
    flex-basis: 100%;
  }
  details > p:last-child {
    color: var(--secondary);
    font-size: var(--xs);
  }
  p:empty {
    display: none;
  }
  code {
    user-select: text;
  }
</style>
