<!-- How far the team's job is: each task with who does it, and what came of it. -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import { dropRepeat } from "../git/focus";
  import { isRunning, type Job, type Task } from "./job";

  let { job }: { job: Job } = $props();

  const id = $props.id();
  let failed = $state("");

  const runs = $derived(isRunning(job));
  const said = $derived(sayOf(job));

  function sayOf(job: Job): string {
    if (job.phase === "failed") return `The job failed: ${visible(job.why)}`;
    if (runs && job.is_stopped) return "Stopping…";
    if (runs && job.is_paused) return "Paused. What was begun is finished first.";
    if (job.phase === "planning") return "The manager is splitting the job into tasks…";
    const done = job.tasks.filter((task) => task.state === "done").length;
    const count = `${done} of ${job.tasks.length} ${job.tasks.length === 1 ? "task" : "tasks"} done.`;
    if (runs) return count;
    return `${job.is_stopped ? "Stopped" : "Ended"}. ${count}`;
  }

  function stateOf(task: Task): string {
    switch (task.state) {
      case "waiting":
        return runs ? "Waiting" : "Not done";
      case "coding":
        return `${visible(task.source)} works on it`;
      case "checking":
        return "Being reviewed";
      case "done":
        return `Done by ${visible(task.source)}`;
      case "stuck":
        return "Needs you";
    }
  }

  async function ask(command: string, what: Record<string, unknown> = {}) {
    if (job.is_stopped) return;
    failed = "";
    try {
      await invoke(command, what);
    } catch (error) {
      failed = reasonOf(error);
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section aria-labelledby="{id}-title" onkeydowncapture={dropRepeat} onclickcapture={dropRepeat}>
  <h2 id="{id}-title">Job in {visible(job.project)}</h2>
  <p class="text">{visible(job.asked)}</p>
  <p role="status">{said}</p>
  {#if job.tasks.length > 0}
    <ol aria-label="Tasks">
      {#each job.tasks as task (task.name)}
        <li>
          <strong>{visible(task.name)}</strong>
          <span>{stateOf(task)}</span>
          <p class="text">{visible(task.change)}</p>
          <p class="note">{task.files.map(visible).join(", ")}</p>
          {#if task.state === "stuck"}
            <p class="text">{visible(task.why)}</p>
          {/if}
        </li>
      {/each}
    </ol>
  {/if}
  {#each job.lost as lost (lost.source)}
    <p>{visible(lost.source)} could not go on: {visible(lost.why)}</p>
  {/each}
  {#if job.branch}
    <p>What is done is on the branch <code>{visible(job.branch)}</code>.</p>
  {/if}
  {#if job.left}
    <p>Unfinished work is in <code>{visible(job.left)}</code>.</p>
  {/if}
  {#if runs}
    <div class="row">
      <Button unavailable={job.is_stopped} onclick={() => ask("job_pause", { paused: !job.is_paused })}>
        {job.is_paused ? "Go on" : "Pause"}
      </Button>
      <Button unavailable={job.is_stopped} onclick={() => ask("job_stop")}>Stop</Button>
    </div>
  {/if}
  {#if failed}
    <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(failed)}</p>
  {/if}
</section>

<style>
  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--c);
    padding: var(--d);
    border: var(--line);
    border-radius: var(--lg);
    background: var(--surface);
    overflow-wrap: anywhere;
  }
  .text {
    white-space: pre-wrap;
  }
  ol {
    display: grid;
    gap: var(--c);
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    gap: var(--a);
    padding-block-start: var(--c);
    border-block-start: var(--line);
  }
  .note {
    color: var(--secondary);
    font-size: var(--sm);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
