<!--
  A merge that is half finished: the files still in conflict with what can be done
  with each, Abort at all times, and Finish once everything is settled.
-->
<script lang="ts" module>
  /** A message the owner has changed, kept while they look at another repository. */
  const drafts = new Map<string, { title: string; description: string }>();
</script>

<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import { count, nameOf } from "../changes/words";
  import { atCtrlEnter } from "../focus";
  import type { Merge } from "./merge.svelte";
  import type { Merging } from "./protocol";
  import { BY_HAND, choicesFor, conflictWords, markerWords, sideName } from "./words";

  let { merge, merging }: { merge: Merge; merging: Merging } = $props();

  const id = $props.id();
  const ours = $derived(sideName(merging.ours));
  const theirs = $derived(sideName(merging.theirs));
  const left = $derived(merging.files.length);
  const canFinish = $derived((merge.state?.finish ?? null) !== null);

  // The same merge for as long as this is shown.
  const place = untrack(() => `${merge.sync.repository} ${merging.ours.commit} ${merging.theirs.commit}`);
  const [first = "", ...rest] = untrack(() => merging.message.split("\n"));
  const message = $state(drafts.get(place) ?? { title: first, description: rest.join("\n").trim() });
  const why = $derived(message.title.trim() ? "" : "Write a title first.");

  function finish() {
    if (!why) void merge.finish({ ...message }, () => drafts.delete(place));
  }

  const keepDraft = () => drafts.set(place, { ...message });
  const pressed = (event: KeyboardEvent) => atCtrlEnter(event, finish);

  let section: HTMLElement;
  let counted: HTMLElement;
  /** The file whose buttons had the focus last, and its place in the list. */
  let worked: { id: string; at: number } | null = null;

  /**
   * Whether the focus was dropped: the control around this view takes it when
   * the button that had it goes away.
   */
  const isDropped = () => document.activeElement?.contains(section) ?? true;

  // A merge that has just stopped took its button's place.
  onMount(() => {
    void tick().then(() => {
      if (document.activeElement !== document.body && isDropped()) counted.focus();
    });
  });

  // A settled file leaves the list, and its buttons with it. The focus then goes
  // to the file now in its place, or to the count when none is left.
  $effect.pre(() => {
    const { files } = merging;
    const was = worked;
    if (!was || files.some((file) => file.path.id === was.id)) return;
    worked = null;
    void tick().then(() => {
      if (!isDropped()) return;
      const items = section.querySelectorAll("li");
      const next = items[Math.min(was.at, items.length - 1)]?.querySelector("button");
      (next ?? counted).focus();
    });
  });
</script>

<section bind:this={section} aria-labelledby="{id}-title">
  <h3 id="{id}-title">Merging {theirs} into {ours}</h3>
  {#if left > 0}
    <p>{BY_HAND}</p>
    <p>{markerWords(ours, theirs)}</p>
  {/if}
  <p role="status" tabindex="-1" bind:this={counted}>
    {#if left === 0 && merging.more}
      There are too many changed files to show here. Use a terminal to go on with this merge.
    {:else if left === 0}
      Nothing is in conflict any more.{canFinish ? " Check the message below and press Finish the merge." : ""}
    {:else}
      {count(left, "file")} left to settle{merging.more ? ", and more than are listed" : ""}.
    {/if}
  </p>

  {#if left > 0}
    <ul aria-label="Files in conflict">
      {#each merging.files as file, at (file.path.id)}
        {const name = $derived(nameOf(file.path))}
        <li onfocusin={() => (worked = { id: file.path.id, at })}>
          <p id="{id}-{file.path.id}">{name}: {conflictWords(file, ours, theirs)}</p>
          {#if file.submodule}
            <p>This is a repository of its own, and Rook can't settle it: use a terminal.</p>
          {:else}
            <div class="row" role="group" aria-labelledby="{id}-{file.path.id}">
              {#each choicesFor(file, ours, theirs) as { side, label } (side)}
                <Button label="{label}: {name}…" onclick={() => merge.askKeep(file, side)}>{label}…</Button>
              {/each}
              {#if file.in_ours || file.in_theirs}
                <Button label="Open in editor: {name}" onclick={() => merge.open(file)}>Open in editor</Button>
              {/if}
              <Button label="Mark as settled: {name}" onclick={() => merge.settle(file)}>Mark as settled</Button>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  <p id="{id}-abort">
    Abort goes back to {ours} as it was before this merge, at commit {merging.ours.commit.slice(0, 12)}. Rook asks first
    if anything could be lost{merging.by_rook ? "" : ", and this merge was begun outside Rook, so it asks"}.
  </p>
  <Button form="danger" describedBy="{id}-abort" onclick={() => merge.abort()}>Abort the merge…</Button>

  {#if canFinish}
    <label>
      <span>Title of the merge commit</span>
      <input
        type="text"
        autocomplete="off"
        aria-describedby="{id}-why"
        bind:value={message.title}
        oninput={keepDraft}
        onkeydown={pressed}
      />
    </label>
    <label>
      <span>Description (optional)</span>
      <textarea bind:value={message.description} oninput={keepDraft} onkeydown={pressed}></textarea>
    </label>
    <Button form="primary" disabled={why !== ""} describedBy="{id}-why" onclick={finish}>Finish the merge</Button>
    <p id="{id}-why" class="why">{why}</p>
  {:else if merge.state?.refused}
    <p class="lines">
      <span aria-hidden="true">{"! "}</span>The merge can't be finished yet: {visible(merge.state.refused)}
    </p>
  {:else if left > 0}
    <p>Finish appears once no file is in conflict.</p>
  {/if}
</section>

<style>
  section,
  label {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
  }
  /* It stands above the panes, so it scrolls by itself and leaves them room. */
  section {
    max-height: var(--git-merge);
    overflow-y: auto;
  }
  ul {
    padding: 0;
    list-style: none;
  }
  li {
    padding-bottom: var(--c);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
  p,
  h3 {
    overflow-wrap: anywhere;
  }
  .lines {
    white-space: pre-wrap;
  }
  /* Takes no room, but stays for the field that names it. */
  .why:empty {
    position: absolute;
  }
  input,
  textarea {
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  textarea {
    height: var(--field-height);
    max-height: var(--field-limit);
    resize: vertical;
  }
</style>
