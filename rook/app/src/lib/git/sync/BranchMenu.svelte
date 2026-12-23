<!--
  The branch menu: a button that opens a search, the list of branches to switch to,
  delete or start from, and a field to make a new one.
-->
<script lang="ts">
  import { type Snippet, tick, untrack } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import type { Name } from "../changes/protocol";
  import { count, nameOf } from "../changes/words";
  import { hasNoFocus } from "../focus";
  import { BranchList } from "./branches.svelte";
  import ConfirmQuestion from "./ConfirmQuestion.svelte";
  import OutcomeText from "./OutcomeText.svelte";
  import type { Branch } from "./protocol";
  import type { Sync } from "./sync.svelte";
  import { branchFacts, commits } from "./words";

  /** `children` stands beside the button. */
  let { sync, current, children }: { sync: Sync; current: Name | null; children: Snippet } = $props();

  // The control makes one `Sync` for its whole life.
  const menu = untrack(() => new BranchList(sync));
  const id = $props.id();
  let isOpen = $state(false);
  let wanted = $state("");
  let newName = $state("");
  /** The remote branch a new one starts at; null for the current commit. */
  let start = $state.raw<Name | null>(null);
  let opener: HTMLElement;
  let search = $state<HTMLInputElement>();
  let nameField = $state<HTMLInputElement>();

  const all = $derived(menu.list?.branches ?? []);
  const found = $derived(all.filter((one) => nameOf(one.name).toLowerCase().includes(wanted.trim().toLowerCase())));
  const groups = $derived(
    [
      { key: "here", title: "On this PC", entries: found.filter((one) => !one.is_remote) },
      { key: "there", title: "On the servers, as of the last fetch", entries: found.filter((one) => one.is_remote) },
    ].filter((group) => group.entries.length > 0),
  );
  const factsId = (one: Branch) => `${id}-${one.is_remote ? "there" : "here"}-${one.name.id}`;
  const canDelete = (one: Branch) => !one.is_remote && !one.is_current && !one.is_default;

  // Every new look of the control can mean other branches.
  $effect(() => {
    void sync.look;
    if (isOpen) untrack(() => void menu.load());
  });

  async function toggle() {
    if (isOpen) return close();
    wanted = "";
    isOpen = true;
    await tick();
    search?.focus();
  }

  function close() {
    isOpen = false;
    opener.querySelector("button")?.focus();
  }

  /** The row that was used can be gone. */
  async function keepFocus() {
    await tick();
    if (hasNoFocus()) search?.focus();
  }

  async function switchTo(branch: Branch) {
    if (branch.is_current) return close();
    if (await menu.switchTo(branch)) close();
  }

  /** Fills in the form, so that the name can still be changed. */
  function startFrom({ name }: Branch) {
    start = name;
    newName = name.shown.slice(name.shown.indexOf("/") + 1);
    nameField?.focus();
  }

  async function create(event: SubmitEvent) {
    event.preventDefault();
    const name = newName.trim();
    if (!name || !(await menu.create(name, start))) return;
    newName = "";
    start = null;
    if (menu.outcome?.isProblem) await keepFocus();
    else close();
  }

  async function answerDelete(isConfirmed: boolean) {
    await menu.answerDelete(isConfirmed);
    await keepFocus();
  }

  function pressed(event: KeyboardEvent) {
    if (event.key !== "Escape" || !isOpen || event.defaultPrevented) return;
    event.preventDefault();
    close();
  }
</script>

<!-- Escape comes here from the controls inside. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="menu" onkeydown={pressed}>
  <div class="row">
    <div bind:this={opener}>
      <Button expanded={isOpen} onclick={toggle}>Branch: {current ? nameOf(current) : "none"}</Button>
    </div>
    {@render children()}
  </div>
  <!-- Above the list, where it is seen however long the list is. -->
  {#if menu.busy}
    <Spinner>{menu.busy}</Spinner>
    {#if menu.isAsking}<Button onclick={() => menu.stopAsking()}>Stop asking</Button>{/if}
  {/if}
  <OutcomeText outcome={isOpen && menu.isOfForm ? null : menu.outcome} />
  {#if isOpen}
    <div class="choice" role="group" aria-label="Choose a branch">
      <label>
        <span>Search branches</span>
        <input type="search" autocomplete="off" spellcheck="false" bind:this={search} bind:value={wanted} />
      </label>
      {#if menu.problem}
        <p role="alert"><span aria-hidden="true">{"! "}</span>The branches can't be read: {visible(menu.problem)}</p>
      {/if}
      {#if menu.list}
        <p role="status">
          {found.length === 0 ? "No branch has that in its name." : count(found.length, "branch", "branches")}
        </p>
        {#if menu.list.more}<p>There are more branches than Rook lists.</p>{/if}
      {:else if !menu.problem}
        <Spinner>Reading the branches…</Spinner>
      {/if}
      <div class="lists">
        {#each groups as { key, title, entries } (key)}
          <p id="{id}-{key}">{title}</p>
          <ul aria-labelledby="{id}-{key}">
            {#each entries as entry (`${key} ${entry.name.id}`)}
              <li>
                {#if entry.is_remote}
                  <span>{nameOf(entry.name)}</span>
                  {#if !entry.points_to}
                    <Button
                      label="Make a branch here from {nameOf(entry.name)}"
                      describedBy={factsId(entry)}
                      onclick={() => startFrom(entry)}>Make a branch here…</Button
                    >
                  {/if}
                {:else}
                  <button
                    type="button"
                    aria-current={entry.is_current ? "true" : undefined}
                    aria-describedby={factsId(entry)}
                    onclick={() => switchTo(entry)}>{nameOf(entry.name)}</button
                  >
                  {#if canDelete(entry)}
                    <Button label="Delete {nameOf(entry.name)}…" onclick={() => menu.askDelete(entry.name)}>Delete…</Button>
                  {/if}
                {/if}
                <p id={factsId(entry)}>{branchFacts(entry)}</p>
              </li>
            {/each}
          </ul>
        {/each}
      </div>
      <form onsubmit={create}>
        <label>
          <span>Name of a new branch</span>
          <input
            type="text"
            autocomplete="off"
            spellcheck="false"
            aria-describedby="{id}-start"
            bind:this={nameField}
            bind:value={newName}
          />
        </label>
        <p id="{id}-start">
          It starts at {start ? nameOf(start) : "the commit you are on"}. Rook then switches to it.
        </p>
        <div class="row">
          <!-- A submit button, so that Enter in the field works too. -->
          <button type="submit">Create the branch and switch to it</button>
          {#if start}
            <Button
              onclick={() => {
                start = null;
                nameField?.focus();
              }}>Start at the commit you are on</Button
            >
          {/if}
        </div>
        <OutcomeText outcome={menu.isOfForm ? menu.outcome : null} />
      </form>
    </div>
  {/if}
  {#if menu.question}
    {#key menu.question.token}
      <ConfirmQuestion
        title={menu.question.lost > 0
          ? `Delete ${nameOf(menu.question.branch)}, and ${commits(menu.question.lost)} with it?`
          : `Delete ${nameOf(menu.question.branch)}?`}
        question={menu.question}
        yes="Delete the branch"
        onanswer={answerDelete}
      />
    {/key}
  {/if}
</div>

<style>
  .menu,
  .choice,
  form,
  label {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
  }
  .choice {
    padding: var(--c);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--surface);
  }
  p {
    color: var(--secondary);
    overflow-wrap: anywhere;
  }
  input,
  form button[type="submit"] {
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  form button[type="submit"] {
    width: fit-content;
    cursor: pointer;
  }
  ul {
    padding: 0;
    list-style: none;
  }
  li,
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--b);
  }
  .lists {
    max-height: var(--field-limit);
    overflow-y: auto;
  }
  /* The facts are nearer to their own branch than to the next. */
  li {
    row-gap: 0;
    padding-bottom: var(--c);
  }
  li p {
    width: 100%;
  }
  li > button {
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border-radius: var(--r);
    text-align: left;
    overflow-wrap: anywhere;
    cursor: pointer;
  }
  li > button:hover,
  li > button[aria-current] {
    background: var(--hover);
  }
  li > button[aria-current] {
    box-shadow: var(--chosen);
  }
</style>
