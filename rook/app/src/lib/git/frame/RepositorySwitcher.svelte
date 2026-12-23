<!--
  Chooses a repository of the chosen host: a button that opens a search and the
  list. It never changes the host.
-->
<script lang="ts">
  import { tick } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import type { Frame } from "./frame.svelte";
  import type { Kind } from "./protocol";
  import { HOSTS, KINDS } from "./words";

  let { frame, onclone }: { frame: Frame; onclone: () => void } = $props();

  export function focus() {
    opener.querySelector("button")?.focus();
  }

  const listId = $props.id();
  let isOpen = $state(false);
  let wanted = $state("");
  let opener: HTMLElement;
  let search = $state<HTMLInputElement>();

  const found = $derived(
    frame.listed.filter((one) => one.name.toLowerCase().includes(wanted.trim().toLowerCase())),
  );
  const groups = $derived(
    (Object.keys(KINDS) as Kind[])
      .map((kind) => ({ kind, entries: found.filter((one) => one.kind === kind) }))
      .filter((group) => group.entries.length > 0),
  );
  const count = $derived.by(() => {
    if (frame.listed.length === 0) return `No repository is listed under ${HOSTS[frame.host]}.`;
    if (found.length === 0) return "No repository has that in its name.";
    return found.length === 1 ? "1 repository" : `${found.length} repositories`;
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
    focus();
  }

  /** Closed first, so the dialog gives the focus back to the switcher. */
  function clone() {
    close();
    onclone();
  }

  function choose(id: string) {
    frame.chooseRepository(id);
    close();
  }

  function pressed(event: KeyboardEvent) {
    if (event.key !== "Escape" || !isOpen || event.defaultPrevented) return;
    event.preventDefault();
    close();
  }
</script>

<!-- Escape comes here from the controls inside. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="switcher" onkeydown={pressed}>
  <div bind:this={opener}>
    <Button expanded={isOpen} onclick={toggle}
      >Repository: {frame.repository ? visible(frame.repository.name) : "none chosen"}</Button
    >
  </div>
  {#if isOpen}
    <div class="choice" role="group" aria-label="Choose a repository">
      <label>
        <span>Search by name</span>
        <input type="search" autocomplete="off" spellcheck="false" bind:this={search} bind:value={wanted} />
      </label>
      <p role="status">{count}</p>
      {#each groups as { kind, entries } (kind)}
        <div>
          <p id="{listId}-{kind}">{KINDS[kind]}</p>
          <ul aria-labelledby="{listId}-{kind}">
            {#each entries as entry (entry.id)}
              <li>
                <button
                  type="button"
                  aria-current={entry.id === frame.repository?.id ? "true" : undefined}
                  onclick={() => choose(entry.id)}>{visible(entry.name)}</button
                >
              </li>
            {/each}
          </ul>
        </div>
      {/each}
      <Button onclick={clone}>Clone a repository…</Button>
    </div>
  {/if}
</div>

<style>
  .switcher,
  .choice,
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
  label,
  p {
    font-size: var(--sm);
  }
  p {
    color: var(--secondary);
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
  ul {
    padding: 0;
    list-style: none;
  }
  li button {
    width: 100%;
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border-radius: var(--r);
    text-align: left;
    overflow-wrap: anywhere;
    cursor: pointer;
  }
  li button:hover,
  li button[aria-current] {
    background: var(--hover);
  }
  li button[aria-current] {
    box-shadow: var(--chosen);
  }
</style>
