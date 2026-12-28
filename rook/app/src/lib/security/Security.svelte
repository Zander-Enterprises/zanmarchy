<!--
  The Security page: what the redacted copy of the security audit says. It fixes
  and runs nothing; a command is only shown and copied.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import { visible, visibleLine } from "../chat/text";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Icon from "../components/Icon.svelte";
  import Spinner from "../components/Spinner.svelte";
  import type { Report } from "./protocol";
  import { problemOf, RUN_AUDIT, SEE_DETAILS, STATUSES, verdict, when } from "./words";

  let report = $state.raw<Report>();
  /** Why the backend could not be asked. */
  let unread = $state("");
  let reading = $state(false);
  /** What a reading or a copy did, read out loud. */
  let said = $state("");
  /** A reading's words stand on the page already, so only a copy's are shown. */
  let isCopyNews = $state(false);

  /** An open page reads again this often, so that its age is judged anew. */
  const AGAIN = 60 * 60 * 1000;

  onMount(() => {
    void read();
    const timer = setInterval(read, AGAIN);
    return () => clearInterval(timer);
  });

  function readWhenSeen() {
    if (document.visibilityState === "visible") void read();
  }

  /** Read again, as asked: the same words are said once more. */
  function readAgain() {
    said = "";
    void read();
  }

  async function read() {
    if (reading) return;
    reading = true;
    try {
      report = await invoke<Report>("security_report");
      unread = "";
      // Unchanged words are not announced again, so the timer stays quiet.
      isCopyNews = false;
      said = report.state === "report" ? verdict(report.age, report.results) : problemOf(report).title;
    } catch (error) {
      // The last verdict must not stand under a read that failed.
      said = "";
      unread = reasonOf(error);
    } finally {
      reading = false;
    }
  }

  async function copy(command: string) {
    said = "";
    isCopyNews = true;
    try {
      await navigator.clipboard.writeText(command);
      said = "Copied.";
    } catch {
      said = "Copying did not work: mark the command and copy it by hand.";
    }
  }
</script>

{#snippet commandLine(command: string, label: string)}
  <div class="command">
    <code>{command}</code>
    <Button {label} onclick={() => copy(command)}>Copy</Button>
  </div>
{/snippet}

<svelte:window onfocus={readWhenSeen} />
<svelte:document onvisibilitychange={readWhenSeen} />

<div class="page">
  <h1>Security</h1>
  <p class="lead">
    What the last security audit of this PC found. Rook reads only the audit's redacted copy, at
    <code>/var/lib/zempire-public/status.json</code>, and runs and fixes nothing.
  </p>

  {#if unread}
    <ErrorPanel title="The copy was not read" reason={visible(unread)}>
      <Button unavailable={reading} onclick={readAgain}>Read again</Button>
    </ErrorPanel>
  {:else if !report}
    <Spinner>Reading the audit's copy…</Spinner>
  {:else}
    {#if report.state === "report"}
      <p class="verdict">{verdict(report.age, report.results)}</p>
      {#if report.age === "fresh"}
        <p class="note">Audit run {when(report.time)}.</p>
      {:else}
        <div class="card">
          <p>
            {report.age === "old"
              ? `This copy is old: the audit ran ${when(report.time)}. Things may have changed since.`
              : `This copy is dated ${when(report.time)}, which is in the future. Check this PC's clock.`}
          </p>
          {@render commandLine(RUN_AUDIT, "Copy the command that runs the audit")}
        </div>
      {/if}
      <ul class="results">
        {#each report.results as result (`${result.status} ${result.id}`)}
          <li data-status={result.status}>
            <p class="state">
              <Icon name={STATUSES[result.status].icon} />
              <span>{STATUSES[result.status].words}</span>
            </p>
            <p class="summary">{visibleLine(result.summary)}{result.count > 1 ? ` (${result.count} times)` : ""}</p>
            <p class="id">{visibleLine(result.id)}</p>
          </li>
        {/each}
      </ul>
      <div class="card">
        <p>The copy leaves out the details. To see them, run this in a terminal:</p>
        {@render commandLine(SEE_DETAILS, "Copy the command that shows the details")}
      </div>
    {:else}
      {const problem = $derived(problemOf(report))}
      <div class="card">
        <h2>{problem.title}</h2>
        <p>{problem.words}</p>
        {#if problem.command}{@render commandLine(problem.command, "Copy the command that runs the audit")}{/if}
      </div>
    {/if}
    <div class="actions">
      <Button unavailable={reading} onclick={readAgain}>{reading ? "Reading…" : "Read again"}</Button>
    </div>
  {/if}
  <p class={["said", { "sr-only": !isCopyNews }]} role="status">{said}</p>
</div>

<style>
  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--d);
  }
  .lead,
  .note {
    color: var(--secondary);
    font-size: var(--sm);
  }
  .verdict {
    font-size: var(--lead);
    font-weight: var(--lead-weight);
  }
  .results {
    display: grid;
    gap: var(--c);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .card,
  .results > li {
    display: grid;
    gap: var(--b);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
    overflow-wrap: anywhere;
  }
  .card h2 {
    font-size: var(--base);
    font-weight: var(--strong-weight);
  }
  .card p {
    font-size: var(--sm);
  }
  .state {
    display: flex;
    align-items: center;
    gap: var(--b);
    font-size: var(--sm);
  }
  [data-status="PASS"] .state {
    color: var(--positive);
  }
  [data-status="FAIL"] .state {
    color: var(--negative);
  }
  [data-status="WARN"] .state,
  [data-status="SKIP"] .state {
    color: var(--attention);
  }
  [data-status="INFO"] .state {
    color: var(--secondary);
  }
  .id {
    color: var(--secondary);
    font-family: var(--mono);
    font-size: var(--xs);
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
  }
  .said {
    color: var(--secondary);
    font-size: var(--xs);
  }
</style>
