<!--
  "Apps" in Settings: the web apps the connected server hosts, each with its
  address, and adding, changing and removing them. Make a new one for each server.
-->
<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, tick } from "svelte";
  import { reasonOf } from "../chat/protocol";
  import Button from "../components/Button.svelte";
  import ErrorPanel from "../components/ErrorPanel.svelte";
  import Icon from "../components/Icon.svelte";
  import Spinner from "../components/Spinner.svelte";
  import { dropRepeat, hasNoFocus } from "../git/focus";
  import Question from "../git/Question.svelte";
  import AppForm from "./AppForm.svelte";
  import type { App } from "./protocol";
  import "./block.css";

  const id = $props.id();
  /** Null until read. */
  let apps = $state.raw<App[] | null>(null);
  /** Why the list can't be read. */
  let unread = $state("");
  /** The form that is open, named as the button that opened it: "add" or "edit:<ID>". */
  let open = $state("");
  /** The app whose removal is asked about. */
  let asked = $state.raw<App | null>(null);
  let isRemoving = $state(false);
  /** Why the newest removal failed. */
  let failed = $state("");
  /** Said by a screen reader: that a save or a removal runs, and that it is done. */
  let news = $state("");

  let section = $state<HTMLElement>();
  let heading = $state<HTMLElement>();

  onMount(() => void load());

  async function load() {
    try {
      apps = await invoke<App[]>("hub_apps");
      unread = "";
    } catch (error) {
      apps = null;
      unread = reasonOf(error);
    }
  }

  /** The button that `opens` names, such as "add" or "remove:<ID>". */
  const opener = (opens: string) => section?.querySelector<HTMLElement>(`[data-opens="${opens}"] button`);

  /** What had the focus can be gone: it then goes to the button named, or the heading. */
  async function keepFocus(opens = "") {
    await tick();
    if (hasNoFocus()) (opener(opens) ?? heading)?.focus();
  }

  async function retry() {
    await load();
    await keepFocus();
  }

  function show(form: string) {
    if (isRemoving) return;
    failed = "";
    news = "";
    open = form;
  }

  async function cancel() {
    const closed = open;
    open = "";
    await tick();
    opener(closed)?.focus();
  }

  /** The form stays until the list shows what it saved. */
  async function saved(name: string) {
    const closed = open;
    await load();
    open = "";
    news = `${name.trim()} saved.`;
    await keepFocus(closed);
  }

  function ask(app: App) {
    if (isRemoving) return;
    failed = "";
    news = "";
    asked = app;
  }

  async function answer(isConfirmed: boolean) {
    const app = asked;
    if (!app) return;
    asked = null;
    // The question has closed: back to what asked it.
    opener(`remove:${app.id}`)?.focus();
    if (isConfirmed) await remove(app);
  }

  async function remove(app: App) {
    isRemoving = true;
    news = "Removing…";
    const place = apps?.findIndex((one) => one.id === app.id) ?? 0;
    let done = `${app.name} removed.`;
    try {
      await invoke("hub_app_remove", { id: app.id });
    } catch (error) {
      failed = reasonOf(error);
      done = "";
    }
    await load();
    isRemoving = false;
    news = done;
    // To the app now in its place, or else to adding one.
    const next = apps?.[Math.min(place, apps.length - 1)];
    await keepFocus(next ? `edit:${next.id}` : "add");
  }
</script>

{#snippet address(app: App)}
  {#if app.problem}
    <p><span aria-hidden="true">{"! "}</span>{app.problem}</p>
    <p class="note">
      {app.address === null
        ? "The saved address isn't shown, as it may hold a name or password. Edit the app to replace it."
        : `Saved address: ${app.address}`}
    </p>
  {:else}
    <p class="note">{app.has_address ? `Address: ${app.address}` : "No address yet."}</p>
  {/if}
{/snippet}

{#snippet row(app: App)}
  <Icon app={app.icon} />
  <div class="about">
    <p>{app.name}</p>
    {@render address(app)}
  </div>
  <!-- One thing at a time: an open form is saved or cancelled first. -->
  {#if !open}
    <div class="row">
      <div data-opens="edit:{app.id}">
        <Button label="Edit {app.name}" unavailable={isRemoving} onclick={() => show(`edit:${app.id}`)}>Edit…</Button>
      </div>
      <div data-opens="remove:{app.id}">
        <Button label="Remove {app.name}" form="danger" unavailable={isRemoving} onclick={() => ask(app)}>
          Remove…
        </Button>
      </div>
    </div>
  {/if}
{/snippet}

<!-- The rest of a double click and Enter held down do nothing on a button. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section
  class="hub-block"
  aria-labelledby="{id}-title"
  bind:this={section}
  onkeydowncapture={dropRepeat}
  onclickcapture={dropRepeat}
>
  <h2 id="{id}-title" tabindex="-1" bind:this={heading}>Apps</h2>

  {#if unread}
    <ErrorPanel title="The app list can't be read" reason={unread}>
      <Button onclick={retry}>Try again</Button>
    </ErrorPanel>
  {:else if !apps}
    <Spinner>Reading the app list…</Spinner>
  {:else}
    <p>Rook's list of apps for your server.</p>
    <ul>
      {#each apps as app (app.id)}
        <li>
          {#if open === `edit:${app.id}`}
            <AppForm {app} onsaved={saved} oncancel={cancel} onnews={(words) => (news = words)} />
          {:else}
            {@render row(app)}
          {/if}
        </li>
      {:else}
        <li class="note">No apps in the list.</li>
      {/each}
    </ul>
    {#if open === "add"}
      <AppForm app={null} onsaved={saved} oncancel={cancel} onnews={(words) => (news = words)} />
    {:else if !open}
      <div data-opens="add">
        <Button unavailable={isRemoving} onclick={() => show("add")}>Add an app…</Button>
      </div>
    {/if}
    {#if isRemoving}<Spinner silent>Removing…</Spinner>{/if}
  {/if}

  {#if failed}
    <p role="alert"><span aria-hidden="true">{"! "}</span>{failed}</p>
  {/if}

  {#if asked}
    <Question title="Remove {asked.name}?" yes="Remove app" form="danger" onanswer={answer}>
      <p>Only Rook's entry for it goes, with any address saved in it. Nothing on your server is deleted.</p>
    </Question>
  {/if}

  <!-- There before its words change, or they would not be said. -->
  <p role="status" class="heard">{news}</p>
</section>

<style>
  ul {
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--c);
    padding-block: var(--c);
    border-top: var(--line);
  }
  /* Where the words would get less than this, the buttons move below them. */
  .about {
    flex: 1 1 var(--app-words);
    min-width: 0;
  }
</style>
