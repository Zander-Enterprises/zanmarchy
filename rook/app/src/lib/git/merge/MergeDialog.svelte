<!--
  Choose a branch, and see what merging it would bring and whether it would
  conflict, before anything starts.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, untrack } from "svelte";
  import { reasonOf } from "../../chat/protocol";
  import { visible } from "../../chat/text";
  import Spinner from "../../components/Spinner.svelte";
  import { count, nameOf } from "../changes/words";
  import type { Host } from "../frame/protocol";
  import { oneAtATime } from "../oneAtATime";
  import Question from "../Question.svelte";
  import type { Branch, Branches } from "../sync/protocol";
  import type { MergeLook } from "./protocol";
  import { branchKey } from "./words";

  interface Props {
    repository: string;
    host: Host;
    /** The branch to start on, as `branchKey` has it. Empty for none. */
    start: string;
    /** Why the dialog is open again. */
    note: string;
    /** The look to merge, or null when the dialog is left, and the branch it is on. */
    onanswer: (look: MergeLook | null, chosen: string) => void;
  }

  let { repository, host, start, note, onanswer }: Props = $props();
  const id = $props.id();

  /** Keys that change a closed list's choice one step at a time. */
  const STEPS = ["ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"];

  let branches = $state.raw<Branch[] | null>(null);
  let chosen = $state(untrack(() => start));
  let isStepping = false;
  /** What the merge of `of` would do. */
  let shown = $state.raw<{ of: string; look: MergeLook } | null>(null);
  let problem = $state("");
  /** The choice whose look runs. */
  let lookingAt = $state("");

  const isLooking = $derived(lookingAt !== "");
  const look = $derived(shown?.of === chosen ? shown.look : null);
  const conflicts = $derived(look && typeof look.outcome === "object" ? look.outcome.conflicts : []);
  const canMerge = $derived(look !== null && look.outcome !== "nothing_new");
  const groups = $derived(
    [
      { title: "On this PC", entries: branches?.filter((one) => !one.is_remote && !one.is_current) ?? [] },
      {
        title: "On the servers, as of the last fetch",
        entries: branches?.filter((one) => one.is_remote && !one.points_to) ?? [],
      },
    ].filter((group) => group.entries.length > 0),
  );

  // One at a time, so that the backend's newest look is the one on screen.
  const lookAgain = oneAtATime(async () => {
    const of = chosen;
    if (!of) return;
    lookingAt = of;
    problem = "";
    shown = null;
    const [where, branch] = of.split(" ");
    try {
      const found = await invoke<MergeLook>("git_merge_look", { repository, branch, remote: where === "there" });
      shown = { of, look: found };
    } catch (error) {
      if (of === chosen) problem = reasonOf(error);
    }
    lookingAt = "";
  });

  onMount(() => {
    void invoke<Branches>("git_branches", { repository, host }).then(
      (found) => (branches = found.branches),
      (error) => (problem = reasonOf(error)),
    );
    void lookAgain();
  });

  // Opened with no branch chosen, the first thing to do is to choose one. Only
  // when the list appears, so that no later choice moves the focus.
  function startHere(list: HTMLSelectElement) {
    if (!untrack(() => chosen)) list.focus();
  }

  // No look while the owner steps through the list: each could ask a server.
  function pressed(event: KeyboardEvent) {
    if (event.key === "Enter") stopped();
    // A letter jumps to the next branch that starts with it.
    else if (STEPS.includes(event.key) || (event.key.length === 1 && event.key !== " ")) isStepping = true;
  }

  // Looks at the choice, unless its answer is here or on its way.
  function stopped() {
    isStepping = false;
    if (chosen && !problem && shown?.of !== chosen && lookingAt !== chosen) void lookAgain();
  }

  function picked(value: string) {
    chosen = value;
    problem = "";
    if (!isStepping) void lookAgain();
  }
</script>

<Question
  title="Merge a branch"
  {repository}
  yes={canMerge && look ? `Merge into ${nameOf(look.into)}` : null}
  form="primary"
  onanswer={(isConfirmed) => onanswer(isConfirmed ? look : null, chosen)}
>
  {#if note}<p role="alert"><span aria-hidden="true">{"! "}</span>{note}</p>{/if}
  {#if branches}
    <label>
      <span>Branch to merge into yours</span>
      <select
        {@attach startHere}
        value={chosen}
        onchange={(event) => picked(event.currentTarget.value)}
        onkeydown={pressed}
        onpointerdown={() => (isStepping = false)}
        onblur={stopped}
      >
        <option value="">Choose a branch</option>
        {#each groups as { title, entries } (title)}
          <optgroup label={title}>
            {#each entries as one (branchKey(one.is_remote, one.name))}
              <option value={branchKey(one.is_remote, one.name)}>{nameOf(one.name)}</option>
            {/each}
          </optgroup>
        {/each}
      </select>
    </label>
  {:else if !problem}
    <Spinner>Reading the branches…</Spinner>
  {/if}

  {#if isLooking}<Spinner>Looking at what the merge would do…</Spinner>{/if}
  {#if problem}<p class="lines" role="alert"><span aria-hidden="true">{"! "}</span>{visible(problem)}</p>{/if}
  <div class="parts" role="status">
    {#if look}
      {const coming = $derived(visible(look.from_shown))}
      {const into = $derived(nameOf(look.into))}
      {#if look.outcome === "nothing_new"}
        <p>{coming} has nothing that {into} does not, so there is nothing to merge.</p>
      {:else}
        <p>{coming} brings {count(look.commits, "commit")} into {into}.</p>
        {#if look.outcome === "forward"}
          <p>No conflicts. {into} has nothing of its own, so it only moves forward, with no merge commit.</p>
        {:else if look.outcome === "clean"}
          <p>No conflicts: both sides fit together. Git makes a merge commit with its usual message.</p>
        {:else}
          <p>
            It will conflict: both sides changed the same places in {count(conflicts.length, "file")}. The merge stops
            there, and you settle these:
          </p>
          <ul aria-label="Files that will conflict">
            {#each conflicts as file (file.id)}<li>{nameOf(file)}</li>{/each}
          </ul>
        {/if}
        {#if look.is_default}
          <p>
            <span aria-hidden="true">{"! "}</span>{into} is the default branch, or may be it, so Rook asks once more
            before it merges.
          </p>
        {/if}
      {/if}
    {:else if chosen && !isLooking && !problem}
      <p>Press Enter to see what merging this branch would bring.</p>
    {/if}
  </div>

  {#if look && look.incoming.commits.length > 0}
    <p id="{id}-incoming">What comes in, the newest first:</p>
    <!-- Focusable, so that the keyboard can scroll it. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <ul class="incoming" aria-labelledby="{id}-incoming" tabindex="0">
      {#each look.incoming.commits as commit (commit.id)}
        <li>{visible(commit.title)} ({visible(commit.author.name)})</li>
      {/each}
      {#if look.incoming.more}<li>and older ones</li>{/if}
    </ul>
  {/if}
</Question>

<style>
  label,
  .parts {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
  }
  select {
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  p {
    overflow-wrap: anywhere;
  }
  .lines {
    white-space: pre-wrap;
  }
  .incoming {
    max-height: var(--field-limit);
    overflow-y: auto;
  }
</style>
