<!-- The form that begins a job: the project, what to do, and which model does what. -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, untrack } from "svelte";
  import { type ModelEntry, type Projects, reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import { dropRepeat } from "../git/focus";
  import ProjectSelect, { NONE } from "../sidebar/ProjectSelect.svelte";
  import { drafts } from "./drafts.svelte";
  import type { Models, Size } from "./job";

  interface Props {
    /** Those of the last job. */
    models: Models | null;
    onbegun: () => void;
  }

  let { models, onbegun }: Props = $props();

  const id = $props.id();
  let projects = $state.raw<Projects | null>(null);
  let noProjects = $state("");
  let installed = $state.raw<string[] | null>(null);
  let noModels = $state("");
  let project = $state(NONE);
  let manager = $state("");
  let reviewer = $state("");
  /** The largest task each model gets. One that isn't here is no coder. */
  let codes = $state<Record<string, Size>>({});
  let isStarting = $state(false);
  let failed = $state("");

  const asked = $derived(drafts.job ?? "");
  const coders = $derived((installed ?? []).filter((name) => codes[name]));
  const isReady = $derived(project !== NONE && asked.trim() !== "" && manager !== "" && coders.length > 0);

  async function readProjects() {
    try {
      projects = await invoke<Projects>("project_list");
    } catch (error) {
      noProjects = reasonOf(error);
    }
  }

  /** Begins with the models of the last job, or else with the best one for all. */
  async function readModels() {
    try {
      const names = (await invoke<ModelEntry[]>("model_list")).map((model) => model.name);
      const last = untrack(() => models);
      const best = names[0] ?? "";
      const known = (name = "") => (names.includes(name) ? name : best);
      manager = known(last?.manager);
      reviewer = known(last?.reviewer);
      const before = last?.coders.filter((coder) => names.includes(coder.model)) ?? [];
      codes = Object.fromEntries(before.map((coder) => [coder.model, coder.suits]));
      if (before.length === 0 && best) codes[best] = "large";
      installed = names;
    } catch (error) {
      noModels = reasonOf(error);
    }
  }

  function choose(name: string, what: string) {
    if (what === "small" || what === "large") codes[name] = what;
    else delete codes[name];
  }

  async function start() {
    if (isStarting || !isReady) return;
    isStarting = true;
    failed = "";
    const chosen: Models = {
      manager,
      reviewer,
      coders: coders.map((model) => ({ model, suits: codes[model] as Size })),
    };
    try {
      await invoke("job_start", { project, asked, models: chosen });
      delete drafts.job;
      onbegun();
    } catch (error) {
      failed = reasonOf(error);
    }
    isStarting = false;
  }

  onMount(() => {
    void readProjects();
    void readModels();
  });
</script>

{#snippet names()}
  {#each installed ?? [] as name (name)}
    <option value={name}>{visible(name)}</option>
  {/each}
{/snippet}

<!-- The rest of a double click and Enter held down do nothing on a button. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section aria-labelledby="{id}-title" onkeydowncapture={dropRepeat} onclickcapture={dropRepeat}>
  <h2 id="{id}-title">Give the team a job</h2>
  <ProjectSelect label="Project" {projects} problem={noProjects} bind:chosen={project} />

  <label for="{id}-asked">What should be done?</label>
  <textarea
    id="{id}-asked"
    rows="5"
    value={asked}
    readonly={isStarting}
    oninput={(event) => (drafts.job = event.currentTarget.value)}></textarea>

  {#if noModels}
    <p>No model can be chosen: {visible(noModels)}</p>
  {:else if installed === null}
    <p>Looking for models…</p>
  {:else if installed.length === 0}
    <p>No model that can do this is installed.</p>
  {:else}
    <div class="models">
      <label for="{id}-manager">Manager</label>
      <select id="{id}-manager" value={manager} onchange={(event) => (manager = event.currentTarget.value)}>
        {@render names()}
      </select>
      <label for="{id}-reviewer">Reviewer</label>
      <select id="{id}-reviewer" value={reviewer} onchange={(event) => (reviewer = event.currentTarget.value)}>
        {@render names()}
      </select>
    </div>
    <h3>Coders</h3>
    <div class="models">
      {#each installed as name, at (name)}
        <label for="{id}-coder-{at}">{visible(name)}</label>
        <select
          id="{id}-coder-{at}"
          value={codes[name] ?? "none"}
          onchange={(event) => choose(name, event.currentTarget.value)}
        >
          <option value="large">Any task</option>
          <option value="small">Small tasks</option>
          <option value="none">Not a coder</option>
        </select>
      {/each}
    </div>
  {/if}

  <p id="{id}-yes" class="note">
    Start is your yes for the whole job. The team works in copies of its own, beginning at your last commit, and commits
    what passes the review to a new branch. Your folder stays as it is, and nothing is pushed or merged. Rook doesn't
    run the project's tests yet.
  </p>
  <Button form="primary" unavailable={isStarting || !isReady} describedBy="{id}-yes" onclick={start}>Start</Button>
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
  h3,
  label,
  .note {
    font-size: var(--sm);
  }
  .note {
    color: var(--secondary);
  }
  .models {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    align-items: center;
    gap: var(--b);
  }
  textarea,
  select {
    width: 100%;
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  textarea {
    max-height: var(--field-limit);
    resize: vertical;
  }
</style>
