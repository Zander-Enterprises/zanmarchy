<!--
  Why a switch or a pull was refused because of files here, and what the owner can
  do. With uncommitted changes as the reason, the changes can be put aside.
-->
<script lang="ts">
  import { tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { reasonOf } from "../../chat/protocol";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import { gate } from "../atWork.svelte";
  import { atEnter, hasNoFocus } from "../focus";
  import type { PutResult } from "../stash/protocol";
  import { putAsideWords } from "../stash/words";

  interface Props {
    kind: "local_changes" | "in_the_way";
    /** The backend's words, with the files. */
    message: string;
    isPull?: boolean;
    /** The repository the changes belong to. Without it, nothing is offered. */
    repository?: string;
  }

  let { kind, message, isPull = false, repository = "" }: Props = $props();

  let place = $state<HTMLElement>();
  let isNaming = $state(false);
  let name = $state("");
  let field = $state<HTMLInputElement>();
  let busy = $state("");
  let done = $state("");
  let problem = $state("");

  async function begin(): Promise<void> {
    isNaming = true;
    name = "";
    await tick();
    field?.focus();
  }

  /** To the button that is there now, or else to what was said. */
  async function keepFocus(): Promise<void> {
    await tick();
    if (hasNoFocus()) (place?.querySelector<HTMLElement>("button") ?? place)?.focus();
  }

  async function cancel(): Promise<void> {
    isNaming = false;
    name = "";
    await keepFocus();
  }

  async function putAside(): Promise<void> {
    if (busy !== "" || repository === "" || !(await gate.pass(repository, "Put changes aside"))) return;
    busy = "Putting the changes aside…";
    problem = "";
    try {
      const result = await invoke<PutResult>("git_stash_put_aside", { repository, name });
      done = putAsideWords(result);
      isNaming = false;
      name = "";
    } catch (error) {
      problem = reasonOf(error);
    }
    busy = "";
    await keepFocus();
  }
</script>

<div role="alert">
  <p class="lines"><span aria-hidden="true">{"! "}</span>{visible(message)}</p>
  {#if isPull && kind === "local_changes"}
    <!-- What to do is in the backend's words. -->
    <p>
      Git keeps one version of each file in the folder, so a pull would replace your changes. Rook never throws them
      away by itself. The Changes view is where you commit them.
    </p>
  {:else if isPull}
    <p>
      Git has no copy of these files, so it could not bring them back. You can move or rename them in a file manager and
      pull again. Or the pull can wait.
    </p>
  {:else if kind === "local_changes"}
    <p>
      Git keeps one version of each file in the folder, so going on would replace your changes. You can commit them on
      this branch, in the Changes view, and try again. Or stay on this branch. Rook never throws them away by itself.
    </p>
  {:else}
    <p>
      Git has no copy of these files, so it could not bring them back. You can move or rename them in a file manager and
      try again. Or stay on this branch.
    </p>
  {/if}
</div>

{#if kind === "local_changes" && repository !== ""}
  <!-- Outside the alert, which would read the form out again at every change. -->
  <div bind:this={place} tabindex="-1">
    <p role="status" class="lines">{done}</p>
    {#if problem}
      <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(problem)}</p>
    {/if}
    {#if busy}<Spinner>{busy}</Spinner>{/if}
    {#if isNaming}
      <form
        onsubmit={(event) => {
          event.preventDefault();
          void putAside();
        }}
      >
        <label>
          <span>Stash name</span>
          <input
            type="text"
            autocomplete="off"
            spellcheck="false"
            bind:this={field}
            bind:value={name}
            onkeydown={(event) => atEnter(event, () => void putAside())}
          />
        </label>
        <div class="row">
          <Button form="primary" disabled={busy !== ""} onclick={() => void putAside()}>Put changes aside</Button>
          <Button disabled={busy !== ""} onclick={() => void cancel()}>Cancel</Button>
        </div>
      </form>
    {:else if !done}
      <div class="row"><Button onclick={() => void begin()}>Put changes aside…</Button></div>
    {/if}
  </div>
{/if}

<style>
  div,
  form {
    display: grid;
    gap: var(--b);
  }
  p {
    overflow-wrap: anywhere;
  }
  p:empty {
    display: none;
  }
  .lines {
    white-space: pre-line;
  }
  label {
    display: grid;
    gap: var(--a);
  }
  input {
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
</style>
