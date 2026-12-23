<!--
  Lists a host's repositories and clones one into ~/Documents/Projects. Closing
  it, also with Escape, stops a clone that is running.
-->
<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { visible } from "../../chat/text";
  import Button from "../../components/Button.svelte";
  import Spinner from "../../components/Spinner.svelte";
  import { dropRepeat, hasNoFocus } from "../focus";
  import type { Frame } from "../frame/frame.svelte";
  import HostProblem from "../frame/HostProblem.svelte";
  import HostSwitcher from "../frame/HostSwitcher.svelte";
  import { HOSTS } from "../frame/words";
  import { PARTS } from "../sync/words";
  import { Cloner } from "./clone.svelte";

  let { frame, onclose }: { frame: Frame; onclose: () => void } = $props();

  const id = $props.id();
  let dialog: HTMLDialogElement;
  let search = $state<HTMLInputElement>();
  let wanted = $state("");
  const cloner = new Cloner(
    untrack(() => frame),
    finished,
  );

  const list = $derived(cloner.lists[cloner.host]);
  const isLoading = $derived(cloner.loading[cloner.host] ?? false);
  /** Each with its place in the host's list, which the backend goes by. */
  const entries = $derived(
    list && !("problem" in list) ? list.repositories.map((entry, at) => ({ entry, at })) : [],
  );
  const found = $derived(
    entries.filter(({ entry }) => entry.full_name.toLowerCase().includes(wanted.trim().toLowerCase())),
  );
  const count = $derived.by(() => {
    if (entries.length === 0) return `${HOSTS[cloner.host]} lists no repository.`;
    if (found.length === 0) return "No repository has that in its name.";
    return found.length === 1 ? "1 repository" : `${found.length} repositories`;
  });

  onMount(() => {
    dialog.showModal();
    search?.focus();
    return () => cloner.close();
  });

  /**
   * Closing gives the focus back to what opened it. The dialog's `close` event
   * then takes it away, however it was closed, which also stops a clone.
   */
  function finished() {
    dialog.close();
  }

  /** Each step takes the focus, onto something with which Enter starts nothing. */
  const takeFocus = (node: HTMLElement) => node.focus();
  const takeFocusInside = (node: HTMLElement) => node.querySelector("button")?.focus();

  /** While cloning it stops the clone, and the dialog stays to say how that went. */
  function escape() {
    if (!cloner.cloning) finished();
    else if (!cloner.isStopping) cloner.stop();
  }

  function pressed(event: KeyboardEvent) {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    escape();
  }

  /** The button that was pressed goes once the host has answered. */
  async function retry() {
    cloner.problem = "";
    await cloner.load(cloner.host);
    await tick();
    if (hasNoFocus() || document.activeElement === dialog) search?.focus();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<dialog
  bind:this={dialog}
  aria-labelledby="{id}-title"
  onkeydown={pressed}
  onkeydowncapture={dropRepeat}
  onclickcapture={dropRepeat}
  oncancel={(event) => {
    event.preventDefault();
    escape();
  }}
  {onclose}
>
  <div class="parts">
    <h2 id="{id}-title">Clone a repository</h2>

    {#if cloner.cloned}
      <p role="status">Cloned into {cloner.cloned.target}.</p>
      <p>
        It has submodules (repositories inside it), which Rook did not fetch. To get them, run “git submodule update
        --init” in that folder in a terminal.
      </p>
      <div {@attach takeFocusInside}><Button onclick={finished}>Close</Button></div>
    {:else if cloner.cloning}
      {const offer = $derived(cloner.cloning)}
      <p tabindex="-1" {@attach takeFocus}>Cloning {offer.full_name} from {HOSTS[offer.host]} into {offer.target}.</p>
      {#if cloner.progress}
        <!-- Only the part is announced: every percent would talk over the rest. -->
        <p>
          <span role="status">{PARTS[cloner.progress.part]}</span>{cloner.progress.percent === null
            ? ""
            : `: ${cloner.progress.percent}%`}
          <progress aria-label="Progress of the clone" max="100" value={cloner.progress.percent ?? undefined}></progress>
        </p>
      {:else}
        <Spinner>Connecting…</Spinner>
      {/if}
      <p>Escape or “Stop the clone” ends it. Rook never clones in the background.</p>
      <Button onclick={() => cloner.stop()}>{cloner.isStopping ? "Stopping…" : "Stop the clone"}</Button>
    {:else if cloner.choice}
      {const { offers, unsure } = $derived(cloner.choice)}
      <!-- Read out with the name: what each host's offer is, and why one can't be cloned. -->
      {const described = $derived(offers.map((_, at) => `${id}-offer-${at}`).join(" "))}
      <h3 tabindex="-1" aria-describedby={described} {@attach takeFocus}>{offers[offers.length - 1]?.full_name}</h3>
      {#if offers.length > 1}
        <p>Forgejo has this repository too, or one of its name. Rook offers that one first.</p>
      {/if}
      {#if unsure}
        <p>
          <span aria-hidden="true">{"! "}</span>Rook can't tell whether Forgejo has this repository too: {visible(unsure)}
        </p>
      {/if}
      {#each offers as offer, at (offer.host)}
        {const form = $derived(at === 0 ? "primary" : "secondary")}
        <section aria-label="From {HOSTS[offer.host]}">
          <div id="{id}-offer-{at}">
            <!-- The one on this PC can be in a folder of another name. -->
            <p>{offer.full_name} on {HOSTS[offer.host]}.{offer.here === null ? ` Folder: ${offer.target}` : ""}</p>
            {#if offer.here !== null}
              <p>Already on this PC.</p>
            {:else if offer.refused}
              <p><span aria-hidden="true">{"! "}</span>{visible(offer.refused)}</p>
            {/if}
          </div>
          {#if offer.here !== null}
            <Button {form} onclick={() => cloner.open(offer.host, offer.here as string)}>Open {offer.full_name}</Button>
          {:else if !offer.refused}
            <Button {form} onclick={() => cloner.start(offer)}>Clone from {HOSTS[offer.host]}</Button>
          {/if}
        </section>
      {/each}
      {#if cloner.problem}
        <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(cloner.problem)}</p>
      {/if}
      <div class="row">
        <Button onclick={() => cloner.back()}>Back to the list</Button>
        <Button onclick={finished}>Cancel</Button>
      </div>
    {:else}
      <HostSwitcher value={cloner.host} onchange={(host) => cloner.show(host)} />
      <label>
        <span>Search by name</span>
        <input
          type="search"
          autocomplete="off"
          spellcheck="false"
          {@attach takeFocus}
          bind:this={search}
          bind:value={wanted}
        />
      </label>
      {#if list && "problem" in list}
        <HostProblem
          host={cloner.host}
          trouble={list.problem.kind}
          reason={list.problem.why}
          isTrying={isLoading}
          onretry={retry}
        />
      {:else if !list}
        {#if isLoading}
          <Spinner>Asking {HOSTS[cloner.host]} for its repositories…</Spinner>
        {:else}
          <Button onclick={retry}>Try again</Button>
        {/if}
      {:else}
        <p role="status">{cloner.checking ? `Checking ${cloner.checking.name}…` : count}</p>
        {#if !list.whole}
          <p>{HOSTS[cloner.host]} has more repositories than Rook read, so some may be missing here.</p>
        {/if}
        <ul aria-label="Repositories on {HOSTS[cloner.host]}">
          {#each found as { entry, at } (entry.full_name)}
            <li>
              <button type="button" onclick={() => cloner.choose(at)}>
                <span>{entry.full_name}</span>
                <span>{entry.private ? "private" : "public"}{entry.here !== null ? ", already on this PC" : ""}</span>
                {#if entry.description.text}
                  <span>{visible(entry.description.text)}{entry.description.cut ? "…" : ""}</span>
                {/if}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
      {#if cloner.problem}
        <p role="alert"><span aria-hidden="true">{"! "}</span>{visible(cloner.problem)}</p>
      {/if}
      <Button onclick={finished}>Cancel</Button>
    {/if}
  </div>
</dialog>

<style>
  dialog {
    width: min(var(--page), 100% - var(--g));
    padding: var(--d);
    border: var(--outline);
    border-radius: var(--lg);
    background: var(--surface);
    color: inherit;
    overflow-wrap: anywhere;
  }
  dialog::backdrop {
    background: var(--veil);
  }
  .parts,
  label,
  section,
  section > div,
  li button {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
  }
  .parts {
    gap: var(--c);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--b);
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
    max-height: var(--field-limit);
    padding: var(--a);
    overflow-y: auto;
    border: var(--line);
    border-radius: var(--r);
    list-style: none;
  }
  li button {
    width: 100%;
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border-radius: var(--r);
    text-align: left;
    cursor: pointer;
  }
  li button:hover {
    background: var(--hover);
  }
  /* The list cuts off what is outside it, so the ring is drawn inside. */
  li button:focus-visible {
    outline-offset: var(--ring-inset);
  }
</style>
