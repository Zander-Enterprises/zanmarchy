<!-- The button and the question that remove a chat's worktree. The branch stays. -->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onDestroy } from "svelte";
  import { kindOf, reasonOf } from "../../chat/protocol";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import { unsavedBelow } from "../../editor/files.svelte";
  import Question from "../Question.svelte";
  import type { AskedToRemove, RemovedWorktree, Worktree } from "./protocol";

  interface Props {
    /** The worktree's repository. */
    repository: string;
    /** The worktree is gone. */
    onremoved: (worktree: Worktree, removed: RemovedWorktree) => void;
    /** A yes did not remove it. Said by the page, as this may be gone by then. */
    onfailed: (worktree: Worktree, why: string) => void;
  }

  let { repository, onremoved, onfailed }: Props = $props();
  /** Another repository has been chosen since. */
  let isGone = false;
  onDestroy(() => void (isGone = true));

  let asked = $state.raw<(AskedToRemove & { isAgain: boolean }) | null>(null);
  let busy = $state("");
  let failed = $state("");
  let own = $state<HTMLElement>();
  const isUnsaved = $derived(asked !== null && unsavedBelow(`/.rook-worktrees/${asked.project}/${asked.name}/`));

  async function ask(isAgain = false) {
    if (busy) return;
    busy = "Looking at the worktree…";
    failed = "";
    try {
      const found = await invoke<AskedToRemove>("git_worktree_ask_remove", { repository });
      asked = { ...found, isAgain };
    } catch (error) {
      failed = reasonOf(error);
    }
    busy = "";
  }

  async function answer(isConfirmed: boolean) {
    const question = asked;
    asked = null;
    // Said here too: a press by assistive technology leaves the dialog nothing to go back to.
    if (!isConfirmed) own?.querySelector("button")?.focus();
    if (!isConfirmed || !question) return;
    busy = "Removing the worktree…";
    // Read now: the answer may come after this has gone.
    const worktree = { id: repository, project: question.project, name: question.name };
    const [removed, notRemoved] = [onremoved, onfailed];
    let isStale = false;
    try {
      const answer = await invoke<RemovedWorktree>("git_worktree_remove", {
        repository: worktree.id,
        token: question.token,
      });
      removed(worktree, answer);
    } catch (error) {
      isStale = kindOf(error) === "ask_again";
      if (!isStale) notRemoved(worktree, reasonOf(error));
    }
    busy = "";
    if (!isStale) return;
    if (!isGone) await ask(true);
    if (isGone) notRemoved(worktree, "Something has changed since you were asked, so nothing was done.");
  }
</script>

<div class="remove" bind:this={own}>
  <Button unavailable={busy !== ""} onclick={() => void ask()}>Remove this worktree…</Button>
  {#if busy}<Spinner>{busy}</Spinner>{/if}
  {#if failed}<p role="alert"><span aria-hidden="true">{"! "}</span>{visible(failed)}</p>{/if}
</div>

{#if asked}
  <Question
    title="Remove this worktree?"
    yes={isUnsaved ? null : "Remove worktree"}
    form="danger"
    byEnter={false}
    onanswer={(isConfirmed) => void answer(isConfirmed)}
  >
    {#if asked.isAgain}
      <p><span aria-hidden="true">{"! "}</span>Something has changed since you were asked, so nothing was done. This is so now:</p>
    {/if}
    <p>The folder of the worktree “<bdi>{visible(asked.name)}</bdi>” of <bdi>{visible(asked.project)}</bdi> is deleted.</p>
    <p>
      The branch <bdi>{visible(asked.branch)}</bdi> stays, with every commit. Its last one: “<bdi>{visible(asked.title)}</bdi>”
    </p>
    {#if asked.ignored.length}
      <p>Git ignores these files and folders, and they are deleted for good:</p>
      <ul>
        {#each asked.ignored as name}<li><bdi>{visible(name)}</bdi></li>{/each}
        {#if asked.more}<li>and {asked.more} more</li>{/if}
      </ul>
    {:else}
      <p>It has no ignored files or folders.</p>
    {/if}
    {#if isUnsaved}
      <p>
        <span aria-hidden="true">{"! "}</span>The editor has text in files of this folder that you have not saved. Save or
        close them first.
      </p>
    {/if}
  </Question>
{/if}

<style>
  .remove {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
    min-width: 0;
  }
  p {
    overflow-wrap: anywhere;
  }
</style>
