<!--
  Opening a pull request from the checked-out branch. It never pushes: if the
  branch is not on the host, it says so and leads to the branch control.
-->
<script lang="ts">
  import { tick } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import { nameOf } from "../changes/words";
  import { HOSTS } from "../frame/words";
  import type { Pulls } from "./pulls.svelte";
  import { lineOf, notReady } from "./words";

  interface Props {
    pulls: Pulls;
    /** The remote of this repository that leads to the host. */
    remote: string;
    /** Goes to the branch control, to push or switch. */
    ongotosync: () => void;
    /** Shows this pull request, and scrolls to it. */
    onshow: (number: number) => void;
  }

  let { pulls, remote, ongotosync, onshow }: Props = $props();
  let whole = $state<HTMLElement>();

  const on = $derived(HOSTS[pulls.host]);
  const current = $derived(pulls.branches.find((branch) => branch.is_current && !branch.is_remote));
  const there = $derived(current && `${remote}/${current.name.shown}`);
  const targets = $derived(
    pulls.branches.filter(
      (branch) =>
        branch.is_remote &&
        !branch.points_to &&
        branch.name.shown.startsWith(`${remote}/`) &&
        branch.name.shown !== there,
    ),
  );
  const existing = $derived(
    pulls.list?.open.items.find((pull) => !pull.from_fork && pull.source.text === current?.name.shown),
  );
  const hindrance = $derived(pulls.look && notReady(pulls.look, current?.is_default ?? false, on));

  /** The button that was pressed goes away, so the focus is put where it goes on. */
  async function focusOn(selector: string) {
    await tick();
    whole?.querySelector<HTMLElement>(selector)?.focus();
  }

  function start() {
    const usual = targets.find((branch) => branch.is_default) ?? targets[0];
    const from = pulls.look?.branch?.id ?? "";
    pulls.draft = { from, target: usual?.name.id ?? "", title: current?.title ?? "", description: "" };
    void focusOn("select");
  }

  function cancel() {
    pulls.draft.from = "";
    void focusOn("button");
  }

  function send() {
    const { branch, commit } = pulls.look ?? {};
    const { target, title, description } = pulls.draft;
    if (branch && commit) void pulls.openPull({ branch: branch.id, commit, target, title, description });
  }
</script>

<div class="whole" bind:this={whole}>
  {#if pulls.branchProblem}
    <p role="alert"><span aria-hidden="true">{"! "}</span>The branch can't be read: {visible(pulls.branchProblem)}</p>
  {:else if !pulls.look}
    <Spinner>Reading the branch…</Spinner>
  {:else if existing}
    <p>This branch already has an open pull request: #{existing.number} into “{lineOf(existing.target)}”.</p>
    <div><Button onclick={() => onshow(existing.number)}>Show pull request #{existing.number}</Button></div>
  {:else if hindrance}
    <p>No pull request can be opened from here yet. {visible(hindrance.why)}</p>
    {#if hindrance.isForSync}<div><Button onclick={ongotosync}>Go to the branch control</Button></div>{/if}
  {:else if !current || !pulls.look.branch}
    <p>Rook does not find the checked-out branch in the list of branches.</p>
  {:else if pulls.draft.from !== pulls.look.branch.id}
    <div><Button onclick={start}>Open a pull request from “{nameOf(pulls.look.branch)}”…</Button></div>
  {:else}
    <section aria-label="New pull request">
      <h2>Open a pull request</h2>
      <p>
        From “{nameOf(pulls.look.branch)}”. Rook pushes nothing for this: {on} must already have the newest commit of
        the branch.
      </p>
      {#if targets.length === 0}
        <p>No other branch on {on} is known here to merge into. Fetch first.</p>
      {/if}
      <label>
        Merge into
        <select bind:value={pulls.draft.target}>
          {#each targets as branch (branch.name.id)}
            <option value={branch.name.id}>{nameOf(branch.name)}{branch.is_default ? " (default branch)" : ""}</option>
          {/each}
        </select>
      </label>
      <label>Title <input type="text" bind:value={pulls.draft.title} /></label>
      <label>Description <textarea rows="6" bind:value={pulls.draft.description}></textarea></label>
      <div class="row">
        <!-- Never turned off while it sends: that would take the focus from it. -->
        <Button form="primary" onclick={send}>Open pull request on {on}</Button>
        <Button onclick={cancel}>Cancel</Button>
      </div>
    </section>
  {/if}
</div>

<style>
  /* Its parts stay parts of the view, with the view's gaps. */
  .whole {
    display: contents;
  }
  section,
  label {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--a);
  }
  section {
    gap: var(--b);
  }
  p {
    overflow-wrap: anywhere;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
  }
  input,
  select,
  textarea {
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
</style>
