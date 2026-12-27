<!-- The team's job on the Team page: the form that begins one, and how far it is. -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import { isRunning, type Job, JOB_EVENT, type Models, type TeamView } from "./job";
  import JobForm from "./JobForm.svelte";
  import JobProgress from "./JobProgress.svelte";

  let job = $state.raw<Job | null>(null);
  let models = $state.raw<Models | null>(null);
  let isRead = $state(false);
  let unread = $state("");
  let isGone = false;
  let unlisten: UnlistenFn | undefined;

  /** Listens first, so that no change falls between the look and the events. */
  async function look() {
    unread = "";
    try {
      unlisten ??= await listen<Job>(JOB_EVENT, ({ payload }) => (job = payload));
      if (isGone) return unlisten();
      const team = await invoke<TeamView>("job_look");
      job = team.job;
      models = team.models;
      isRead = true;
    } catch (error) {
      unread = reasonOf(error);
    }
  }

  onMount(() => {
    void look();
    return () => {
      isGone = true;
      unlisten?.();
    };
  });
</script>

{#if unread}
  <ErrorPanel title="The job can't be read" reason={unread}>
    <Button onclick={look}>Try again</Button>
  </ErrorPanel>
{:else if isRead}
  {#if job}
    <JobProgress {job} />
  {/if}
  {#if !isRunning(job)}
    <JobForm {models} onbegun={look} />
  {/if}
{/if}
