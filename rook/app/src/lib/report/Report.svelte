<!--
  A page over one of `zanmarchy`'s reports: it asks, says how that went and
  offers "Check again". The page draws the data.
-->
<script lang="ts" generics="Data">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, type Snippet } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import { visible } from "../chat/text";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Spinner from "../components/Spinner.svelte";
  import type { Answer } from "./protocol";

  interface Props {
    title: string;
    /** The backend command that answers. */
    command: string;
    children: Snippet<[Data]>;
  }

  let { title, command, children }: Props = $props();

  let answer = $state.raw<Answer<Data> | null>(null);
  let checking = $state(false);

  onMount(() => void look());

  async function look() {
    if (checking) return;
    checking = true;
    try {
      answer = await invoke<Answer<Data>>(command);
    } catch (error) {
      answer = { kind: "failed", why: reasonOf(error) };
    }
    checking = false;
  }
</script>

<div class="report">
  <h1>{title}</h1>
  <Button onclick={look} unavailable={checking}>Check again</Button>
  {#if checking}
    <Spinner>Asking zanmarchy…</Spinner>
  {/if}
  {#if answer?.kind === "report"}
    {#if answer.problems.length}
      <ul role="alert">
        {#each answer.problems as problem, index (index)}
          <li><span aria-hidden="true">{"! "}</span>{visible(problem.message)}</li>
        {/each}
      </ul>
    {/if}
    {@render children(answer.data)}
  {:else if answer?.kind === "missing"}
    <ErrorPanel title="zanmarchy was not found" reason="Looked on PATH and in ~/.local/bin.">
      <p>This page shows what the zanmarchy command reports. Install Zanmarchy, then check again.</p>
    </ErrorPanel>
  {:else if answer?.kind === "unknown_schema"}
    <ErrorPanel
      title="Rook doesn't know this form of report"
      reason={`zanmarchy answered with schema version ${answer.version}. Rook reads version 1.`}
    >
      <p>Bring Rook and Zanmarchy up to the same version, then check again.</p>
    </ErrorPanel>
  {:else if answer?.kind === "failed"}
    <ErrorPanel title="zanmarchy gave no report" reason={visible(answer.why)}>
      <p>Nothing was changed. You can check again.</p>
    </ErrorPanel>
  {/if}
</div>

<style>
  .report {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--d);
    overflow-wrap: anywhere;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
</style>
