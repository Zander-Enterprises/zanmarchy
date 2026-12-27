<!--
  The Doctor page: a line for each program Rook relies on, its state in words
  and one next step. A command is only shown and copied, never run.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Icon from "../components/Icon.svelte";
  import Spinner from "../components/Spinner.svelte";
  import type { Check } from "./protocol";
  import { PROGRAMS, stateView, stillWorks } from "./words";

  let checks = $state.raw<Check[] | null>(null);
  /** Why the whole check could not be read. */
  let unread = $state("");
  let checking = $state(false);
  /** What the newest copy did, read out loud. */
  let copied = $state("");

  onMount(() => void check());

  async function check() {
    if (checking) return;
    checking = true;
    copied = "";
    try {
      checks = await invoke<Check[]>("doctor_check");
      unread = "";
    } catch (error) {
      checks = null;
      unread = reasonOf(error);
    } finally {
      checking = false;
    }
  }

  async function copy(command: string) {
    try {
      await navigator.clipboard.writeText(command);
      copied = "Copied.";
    } catch {
      copied = "Copying did not work: mark the command and copy it by hand.";
    }
  }
</script>

<div class="page">
  <h1>Overview</h1>
  <p class="lead">Each program Rook relies on, what Rook needs it for, and what to do if it is missing.</p>

  {#if unread}
    <ErrorPanel title="The check did not finish" reason={visible(unread)}>
      <Button unavailable={checking} onclick={check}>Check again</Button>
    </ErrorPanel>
  {:else if !checks}
    <Spinner>Checking the programs Rook relies on…</Spinner>
  {:else}
    <ul class="checks">
      {#each checks as check (check.program)}
        {const info = $derived(PROGRAMS[check.program])}
        {const view = $derived(stateView(check.program, check.state))}
        {const still = $derived(stillWorks(check.program, check.state))}
        <li data-program={check.program} data-tone={view.tone}>
          <div class="about">
            <h2>{info.name}</h2>
            <p class="purpose">{info.purpose}</p>
          </div>
          <p class="state">
            <Icon name={view.icon} />
            <span>{view.words}</span>
            {#if info.optional}<span class="optional">Optional</span>{/if}
          </p>
          <div class="next">
            <p>{view.next}</p>
            {#if still}<p>{still}</p>{/if}
            {#if view.command}
              <div class="command">
                <code>{view.command}</code>
                <Button label={`Copy the command for ${info.name}`} onclick={() => copy(view.command ?? "")}>Copy</Button>
              </div>
            {/if}
          </div>
        </li>
      {/each}
    </ul>
    <div class="actions">
      <Button unavailable={checking} onclick={check}>{checking ? "Checking…" : "Check again"}</Button>
      <p class="copied" role="status">{copied}</p>
    </div>
  {/if}
</div>

<style>
  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--d);
  }
  .lead {
    color: var(--secondary);
    font-size: var(--sm);
  }
  .checks {
    display: grid;
    gap: var(--c);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  /* A long state goes under the name; beside it, it would squeeze the name away. */
  .checks > li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b) var(--d);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
    overflow-wrap: anywhere;
  }
  .about {
    display: grid;
    flex: 1 1 auto;
    gap: var(--a);
  }
  .about h2 {
    font-size: var(--base);
    font-weight: var(--strong-weight);
  }
  .purpose,
  .next p {
    color: var(--secondary);
    font-size: var(--sm);
  }
  .state {
    display: flex;
    align-items: center;
    gap: var(--b);
    font-size: var(--sm);
  }
  [data-tone="ok"] .state {
    color: var(--positive);
  }
  [data-tone="problem"] .state {
    color: var(--negative);
  }
  [data-tone="quiet"] .state {
    color: var(--secondary);
  }
  [data-tone="note"] .state {
    color: var(--attention);
  }
  .optional {
    padding: var(--a) var(--b);
    border: var(--line);
    border-radius: var(--pill);
    color: var(--secondary);
    font-size: var(--xs);
    white-space: nowrap;
  }
  .next {
    display: grid;
    flex-basis: 100%;
    gap: var(--b);
  }
  .command {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
  }
  .command code {
    white-space: pre-wrap;
    user-select: text;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
  }
  .copied {
    color: var(--secondary);
    font-size: var(--xs);
  }
  .copied:empty {
    display: none;
  }
</style>
